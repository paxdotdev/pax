"""Prepare the scrollable Web release. Only --publish writes to the Rust app prefix."""
import argparse
import gzip
import hashlib
import json
import os
import shutil
import subprocess
import tempfile
from pathlib import Path

WEB = Path(__file__).resolve().parent / ".pax/build/release/web"
SITE = "www.pax.dev"
PREFIX = "apps/rust"
RUNTIME = {"pax-interface-web.js", "pax-interface-web.css", "pax-cartridge.js",
           "pax-cartridge_bg.wasm", "pax-web-config.json", "pax-fonts.json", "route-metadata.json"}
SCREENS = {"art", "redo", "calculator", "scope"}

# Only the packaged site uses the bundled open typeface for the film titles.
# Give it the same line lengths as the locally installed capture face.
HEAD = """<link rel="stylesheet" href="pax-interface-web.css">
<link rel="icon" href="assets/rust-logo.svg" type="image/svg+xml">
<link rel="canonical" href="https://www.pax.dev/apps/rust/">
<meta name="description" content="Scroll through an interactive Pax app for Rust, from the first page of code to a live interface.">
<meta name="author" content="Pax">
<link rel="license" href="https://creativecommons.org/licenses/by/4.0/" title="Rust logo by the Rust Project, recolored ivory with a scalable viewBox">
<link rel="author" href="https://github.com/rust-lang/rust-artwork/tree/main/logo" title="Rust logo source">
<style>
@font-face {font-family:"Real Head Pro"; src:url("assets/fonts/Manrope.ttf") format("truetype"); font-weight:400; size-adjust:92%; font-display:swap}
#loading {position:fixed; inset:0; display:grid; place-content:center; gap:16px; text-align:center; background:#111013; color:#faf8f2; font:500 20px system-ui}
#loading a {color:#e0dcd7; font-size:15px}
</style>
</head>"""
LOADING = """<div id="loading" role="status">Loading Pax for Rust…
<a href="https://pax.dev/">Explore Pax ↗</a></div>"""


def prepare(directory):
    required = RUNTIME | {"index.html", "assets/fonts/Manrope.ttf", "assets/rust-logo.svg"}
    required.update(f"assets/devices/{name}.{ext}" for name in SCREENS for ext in ("jpg", "mp4"))
    missing = sorted(name for name in required if not (WEB / name).is_file())
    if missing:
        raise ValueError(f"Missing Web release files: {missing}")
    if b"NativeVideoUpdate" not in (WEB / "pax-interface-web.js").read_bytes():
        raise ValueError("Rebuild the Web interface with NativeVideo support")
    app = directory / PREFIX
    release = app / "runtime"
    release.mkdir(parents=True)
    digest = hashlib.sha256()
    for source in sorted(WEB.rglob("*")):
        item = source.relative_to(WEB)
        if item.as_posix() not in RUNTIME and item.parts[0] not in {"assets", "snippets"}:
            continue
        if source.is_symlink() or any(part.startswith(".") for part in item.parts):
            raise ValueError(f"Unexpected release path {item}")
        if not source.is_file() or source.name.endswith((".map", ".d.ts", "prompts.json")):
            continue
        # The live tablet uses thumbnails for all cards, but opens only two full images.
        if item.parent == Path("assets/stills") and item.name not in {"the-last-signal.jpg", "wildflower-summer.jpg"}:
            continue
        dest = release / item
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, dest)
        digest.update(item.as_posix().encode())
        digest.update(hashlib.sha256(dest.read_bytes()).digest())
    version = digest.hexdigest()[:24]
    release.rename(app / version)
    html = (WEB / "index.html").read_text()
    for before, after in (
        ('<base href="/">', f'<base href="/{PREFIX}/{version}/">'),
        ("</head>", HEAD),
        ("<body>", "<body>" + LOADING),
        ("window.paxApp = app;", 'window.paxApp = app; document.getElementById("loading").remove();'),
        ('console.error("Pax initialization failed", error);',
         'document.getElementById("loading").firstChild.textContent = "Pax could not start. Please reload."; console.error(error);'),
    ):
        if html.count(before) != 1:
            raise ValueError(f"Check bootstrap markup for {before}")
        html = html.replace(before, after)
    (app / "index.html").write_text(html)
    return version


def aws(*args):
    return subprocess.check_output(["aws", "--profile", "pax", "--region", "us-west-2", *map(str, args)],
                                   text=True)


def publish(directory, version):
    distribution = os.environ.get("PAX_WEBSITE_CLOUDFRONT_DISTRIBUTION_ID", "").strip()
    if not distribution:
        raise ValueError("Set PAX_WEBSITE_CLOUDFRONT_DISTRIBUTION_ID before publishing")
    bucket = os.environ.get("PAX_WEBSITE_S3_BUCKET", SITE)
    cfg = json.loads(aws("cloudfront", "get-distribution-config", "--id", distribution,
                         "--output", "json"))["DistributionConfig"]
    origins = cfg["Origins"]["Items"]
    if (SITE not in cfg["Aliases"]["Items"] or len(origins) != 1 or origins[0]["OriginPath"]
            or origins[0]["DomainName"] != f"{bucket}.s3-website-us-west-2.amazonaws.com"):
        raise ValueError("Check production origin before publishing")
    # Upload only the vetted snapshot. Keep previous versions available to open tabs.
    app = directory / PREFIX
    immutable = "public, max-age=31536000, immutable"
    mutable = "public, max-age=0, must-revalidate"
    dest = f"s3://{bucket}/{PREFIX}"
    cp = ["s3", "cp", "--acl", "public-read", "--no-follow-symlinks", "--only-show-errors"]
    aws(*cp, app / version, f"{dest}/{version}/", "--recursive", "--exclude", "*.wasm",
        "--cache-control", immutable)
    with tempfile.TemporaryDirectory() as tmp:
        wasm = Path(tmp) / "pax-cartridge_bg.wasm"
        wasm.write_bytes(gzip.compress((app / version / wasm.name).read_bytes(), mtime=0))
        aws(*cp, wasm, f"{dest}/{version}/{wasm.name}", "--content-type", "application/wasm",
            "--content-encoding", "gzip", "--cache-control", immutable)
    # S3 website hosting resolves both the slash form and the directory index.
    aws(*cp, app / "index.html", f"{dest}/index.html", "--content-type", "text/html; charset=utf-8",
        "--cache-control", mutable)
    result = aws("cloudfront", "create-invalidation", "--distribution-id", distribution,
                 "--paths", f"/{PREFIX}", f"/{PREFIX}/", f"/{PREFIX}/index.html",
                 "--query", "Invalidation.Id", "--output", "text")
    print("Invalidating the Rust app entry", result.strip(), flush=True)
    aws("cloudfront", "wait", "invalidation-completed", "--distribution-id", distribution,
        "--id", result.strip())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="New directory for the local package")
    parser.add_argument("--publish", action="store_true", help="Upload only this build to www.pax.dev/apps/rust/")
    options = parser.parse_args()
    options.directory.mkdir()
    release_id = prepare(options.directory)
    print(f"Prepared /{PREFIX}/ with runtime {release_id}", flush=True)
    if options.publish:
        publish(options.directory, release_id)
