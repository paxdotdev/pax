"""Build and publish the Pax website, or validate a prepared release offline."""

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
from urllib.parse import quote
from urllib.request import urlopen

from publish_runtime import PRODUCTION, STAGING, delivery_files, publish_runtime, runtime_prefix, website_target

WEBSITE = Path(__file__).resolve().parents[1]
SITES = {site.name: site for site in (STAGING, PRODUCTION)}
MUTABLE = "public, max-age=0, must-revalidate"
RESERVED = {"www", "build", "288", "_pax"}


def rewrite_entry(html, prefix, key):
    # Match the CLI-generated bootstrap only. Abort before uploading if its contract changes.
    if re.search(r'<link\b[^>]*pax-interface-web\.css', html, re.IGNORECASE):
        raise ValueError(f"{key}: entry already references the runtime stylesheet; check its URL before publishing")
    # A body stylesheet lets the inline preview paint while the CSS downloads.
    # The following classic script still waits for the stylesheet before mounting.
    script = '<script src="pax-interface-web.js"'
    body = html.partition("<body>")[2].partition("</body>")[0]
    if not re.search(re.escape(script) + r'\s*></script>', body):
        raise ValueError(f"{key}: expected the generated interface script in the body")
    replacements = {
        script: (f'<link rel="stylesheet" href="{prefix}pax-interface-web.css">\n'
                 f'        <script src="{prefix}pax-interface-web.js"'),
        'new URL("pax-cartridge", document.baseURI)': f'new URL("{prefix}pax-cartridge", document.baseURI)',
    }
    for before, after in replacements.items():
        if html.count(before) != 1:
            raise ValueError(f"{key}: expected exactly one {before!r}; check the generated web entry")
        html = html.replace(before, after)
    return html


def prepare(web, work):
    """Snapshot the build into separate upload phases. Never edit the CLI's output."""
    missing = sorted(k for k in ("index.html", "route-metadata.json") if not (web / k).is_file())
    if missing:
        raise ValueError(f"Incomplete website release at {web}: missing {', '.join(missing)}")
    catalog = json.loads((web / "route-metadata.json").read_text())
    _, _, runtime_files = delivery_files(web)
    routes = {"index.html"}
    documents = set()
    for route in catalog["routes"]:
        path = route["concrete_path"]
        if path:
            group = documents if (route.get("metadata") or {}).get("markdown") else routes
            group.add((Path(path.strip("/")) / "index.html").as_posix())

    entries = []
    public = []
    for source in sorted(web.rglob("*")):
        key = source.relative_to(web)
        top = key.parts[0]
        # The blog and the Rust film have their own publishers on this origin.
        if top in {"blog", "site-analytics"} or key.parts[:2] == ("apps", "rust"):
            continue
        if any(part.startswith(".") for part in key.parts):
            continue
        if source.is_symlink() or top in RESERVED or top == "__reloads__":
            raise ValueError(f"Unexpected path in website release: {key}")
        if not source.is_file() or source.name.endswith((".d.ts", ".map")) or source.name == "package.json":
            continue
        name = key.as_posix()
        if name in runtime_files or top == "snippets":
            group = "runtime"
        elif name in routes:
            group = "entries"
            entries.append(name)
        else:
            if key.suffix == ".html" and 'Pax.init_web' in source.read_text():
                raise ValueError(f"Unrecognized Pax entry: {key}; refusing to publish an unversioned bootstrap")
            group = "public"
            public.append(name)
        dest = work / group / key
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, dest)

    if documents - set(public):
        raise ValueError(f"Missing generated Markdown documents: {sorted(documents - set(public))}")
    if routes != set(entries):
        raise ValueError(f"Missing generated route entries: {sorted(routes - set(entries))}")
    prefix = runtime_prefix(work / "runtime")
    # wasm-bindgen may add or rename snippets without changing their import style.
    for module in ("pax-cartridge.js", "__wasm_split.js"):
        for ref in re.findall(r"""\bfrom\s+['"](\./[^'"]+)['"]""", (work / "runtime" / module).read_text()):
            if not (work / "runtime" / ref).is_file():
                raise ValueError(f"{module}: missing runtime import {ref}")
    for key in entries:
        entry = work / "entries" / key
        entry.write_text(rewrite_entry(entry.read_text(), prefix, key))
    # Both release packagers consume this snapshot. Local CLI output stays untagged.
    analytics = (WEBSITE.parent / "pax-website-blog/static/analytics.js").read_text()
    head = f"<script>\n{analytics}</script>\n"
    for group, names in (("entries", entries), ("public", public)):
        for key in names:
            if key.endswith(".html"):
                path = work / group / key
                html = path.read_text()
                if html.count("</head>") != 1 or "googletagmanager.com/gtag/js" in html or "site-analytics/consent.js" in html:
                    raise ValueError(f"Unexpected document head in {key}")
                path.write_text(html.replace("</head>", head + "</head>"))
    return prefix, entries, public


def publish(site, work, prefix, entries, public):
    bucket, distribution = website_target(site)

    def aws(*args, capture=False):
        return subprocess.run(["aws", "--profile", "pax", "--region", site.region, *map(str, args)],
                              check=True, text=True, stdout=subprocess.PIPE if capture else None).stdout

    def upload(source, key, cache, *options):
        aws("s3", "cp", source, f"s3://{bucket}/{key}", "--acl", "public-read", "--cache-control", cache,
            "--no-follow-symlinks", "--only-show-errors", *options)

    # Old HTML must continue to work during and after a cut. Never sync --delete
    # at the bucket root, or overwrite the old unversioned runtime used by older tabs.
    publish_runtime(work / "runtime", prefix, bucket, site)
    upload(work / "public", "", MUTABLE, "--recursive")
    for key in sorted(entries, key=lambda key: (key == "index.html", key)):
        upload(work / "entries" / key, key, MUTABLE, "--content-type", "text/html; charset=utf-8")

    # CloudFront can separately cache the S3 website directory alias and its index object.
    paths = {"/" + quote(key) for key in entries + public}
    for path in list(paths):
        if path.endswith("/index.html"):
            directory = path[:-len("index.html")]
            paths.update((directory, directory.rstrip("/") or "/"))
    invalidation = aws("cloudfront", "create-invalidation", "--distribution-id", distribution,
                       "--paths", *sorted(paths), "--query", "Invalidation.Id", "--output", "text", capture=True).strip()
    print(f"Waiting for {site.name} invalidation {invalidation}…", flush=True)
    aws("cloudfront", "wait", "invalidation-completed", "--distribution-id", distribution, "--id", invalidation)


def verify_blog(site):
    """Check the independently published blog through CloudFront, not the build tree."""
    origin = f"https://{site.hostname}/blog/"
    with urlopen(origin, timeout=15) as response:
        html = response.read()
        if (response.headers.get_content_type() != "text/html"
                or b"data-pax-header-mount" not in html or b"pax-header.js" not in html):
            raise ValueError(f"{origin}: expected the blog index, not a website fallback")
    with urlopen(origin + "pax-header.js", timeout=15) as response:
        if response.headers.get_content_type() not in {"application/javascript", "text/javascript"}:
            raise ValueError(f"{origin}pax-header.js: expected JavaScript")
    with urlopen(origin + "_pax/header/pax-cartridge_bg.wasm", timeout=15) as response:
        if response.headers.get_content_type() != "application/wasm" or response.read(4) != b"\x00asm":
            raise ValueError(f"{origin}: expected a Wasm header cartridge")


def matching_bindgen():
    # Different worktrees can resolve different schemas. Check the executable
    # itself rather than inferring compatibility from a wasm-pack cache name.
    tree = subprocess.check_output([
        "cargo", "tree", "--manifest-path", WEBSITE / "Cargo.toml", "--target", "wasm32-unknown-unknown",
        "--depth", "1", "--edges", "normal", "--prefix", "none",
    ], text=True)
    match = re.search(r"^wasm-bindgen v(\S+)", tree, re.MULTILINE)
    if not match:
        raise ValueError("Cannot determine the website's wasm-bindgen version. Set PAX_WASM_BINDGEN.")
    version = match[1]
    home = Path.home()
    candidates = [shutil.which("wasm-bindgen")]
    for root in (home / "Library/Caches", home / ".cache", home):
        candidates.append(root / ".wasm-pack" / f"wasm-bindgen-cargo-install-{version}" / "wasm-bindgen")
    for path in candidates:
        if path and os.access(path, os.X_OK):
            result = subprocess.run([path, "--version"], text=True, capture_output=True)
            if result.returncode == 0 and result.stdout.strip() == f"wasm-bindgen {version}":
                return str(path)
    raise ValueError(f"Install wasm-bindgen-cli {version} or set PAX_WASM_BINDGEN to its executable.")


def build_release():
    env = dict(os.environ, PAX_WORKSPACE_ROOT=str(WEBSITE.parent))
    if not env.get("PAX_WASM_BINDGEN"):
        env["PAX_WASM_BINDGEN"] = matching_bindgen()
    subprocess.run([
        env.get("PAX_CLI", "pax-cli"), "build", "--target", "web", "--release", "--precompress",
        f"--path={WEBSITE}", "--libdev",
    ], env=env, check=True)


def main(site, argv=None):
    prog = "deploy.prod.sh" if site == PRODUCTION else "deploy.staging.sh"
    parser = argparse.ArgumentParser(
        prog=prog, allow_abbrev=False,
        description=f"Build and publish to {site.hostname} or validate a prepared release offline.",
    )
    parser.add_argument("--web-dir", type=Path, help="use an existing release directory and skip the build")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--dry-run", action="store_true", help="validate an existing release offline (default)")
    mode.add_argument("--publish", action="store_true",
                      help=f"build a precompressed Web release unless --web-dir is set, then publish to {site.hostname}")
    args = parser.parse_args(argv)
    if args.web_dir is None:
        if args.publish:
            build_release()
        args.web_dir = WEBSITE / ".pax/build/release/web"
    with tempfile.TemporaryDirectory(prefix=f"pax-{site.name}-") as temp:
        work = Path(temp)
        prefix, entries, public = prepare(args.web_dir, work)
        print(f"{site.name.capitalize()} runtime: {prefix}\nPax entries: {', '.join(entries)}", flush=True)
        if args.publish:
            publish(site, work, prefix, entries, public)
            print(f"Website published. Checking the existing blog on {site.hostname}…", flush=True)
            verify_blog(site)
            print("Blog index, bootstrap and header Wasm are reachable.")
        else:
            print("Dry run complete. No AWS calls were made.")


if __name__ == "__main__":
    # The public launchers fix the destination before any user-supplied flags.
    if len(sys.argv) < 2 or sys.argv[1] not in SITES:
        raise SystemExit("Use deploy.staging.sh or deploy.prod.sh.")
    try:
        main(SITES[sys.argv[1]], sys.argv[2:])
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error))
