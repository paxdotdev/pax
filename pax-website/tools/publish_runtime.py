"""Plan the production runtime upload offline. --publish uploads only immutable files and verifies them."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess


ROOT = "/_pax/releases/v2/"
IMMUTABLE = "public, max-age=31536000, immutable"
MODULES = ("pax-cartridge_bg.wasm", "split_application.wasm")
ENCODINGS = {name + suffix: coding for name in MODULES for suffix, coding in ((".br", "br"), (".gz", "gzip"))}
RUNTIME = {
    "pax-interface-web.js", "pax-interface-web.css", "pax-cartridge.js", "__wasm_split.js",
    "pax-split-loader.js", "pax-fonts.json", "pax-web-config.json", *MODULES, *ENCODINGS,
}


def runtime_prefix(runtime):
    """Hash the whole delivery set, including nested import paths and encoded bytes."""
    missing = sorted(name for name in RUNTIME if not (runtime / name).is_file())
    if missing:
        raise ValueError(f"Incomplete runtime, rebuild with --release --precompress. Missing {missing}")
    hashes = []
    for path in sorted(runtime.rglob("*")):
        key = path.relative_to(runtime)
        if path.is_symlink() or (key.as_posix() not in RUNTIME and key.parts[0] != "snippets"):
            raise ValueError(f"Unexpected runtime path: {key}")
        if path.is_file():
            hashes.append((key.as_posix(), hashlib.sha256(path.read_bytes()).hexdigest()))
    # A package may come from a different checkout. Verify the actual snapshot.
    subprocess.run(["node", Path(__file__).with_name("check-variants.cjs"), runtime, *MODULES], check=True)
    digest = hashlib.sha256(json.dumps(hashes, separators=(",", ":")).encode()).hexdigest()
    return f"{ROOT}{digest}/"


def runtime_objects(runtime):
    for path in sorted(runtime.rglob("*")):
        if not path.is_file():
            continue
        name = path.relative_to(runtime).as_posix()
        obj = {"name": name, "cacheControl": IMMUTABLE}
        if name in MODULES or name in ENCODINGS or name.endswith(".wasm"):
            obj["contentType"] = "application/wasm"
        if name in ENCODINGS:
            obj["contentEncoding"] = ENCODINGS[name]
        yield obj


def publish_runtime(runtime, prefix, bucket, region):
    for obj in runtime_objects(runtime):
        name = obj["name"]
        args = ["aws", "--profile", "pax", "--region", region, "s3", "cp", str(runtime / name),
                f"s3://{bucket}{prefix}{name}", "--acl", "public-read", "--cache-control", obj["cacheControl"],
                "--no-follow-symlinks", "--only-show-errors"]
        if "contentType" in obj:
            args.extend(["--content-type", obj["contentType"]])
        if "contentEncoding" in obj:
            args.extend(["--content-encoding", obj["contentEncoding"]])
        subprocess.run(args, check=True)
    # Verify the real cache and negotiation before any route can point here.
    subprocess.run([os.environ.get("PAX_CLI", "pax-cli"), "web", "verify", "--dir", str(runtime),
                    "--base-url", f"https://{bucket}{prefix}", "--require-br"], check=True)


def production(package, publish=False):
    root = package / ROOT.strip("/")
    releases = list(root.iterdir())
    if len(releases) != 1 or releases[0].is_symlink() or not releases[0].is_dir():
        raise ValueError(f"Expected a single packaged release under {root}")
    runtime = releases[0]
    prefix = runtime_prefix(runtime)
    if runtime != package / prefix.strip("/"):
        raise ValueError("Runtime contents do not match the packaged release hash")
    if publish:
        publish_runtime(runtime, prefix, "www.pax.dev", "us-west-2")
    return {"prefix": prefix, "objects": list(runtime_objects(runtime))}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("package", type=Path, help="output directory from prepare_production.py")
    parser.add_argument("--publish", action="store_true", help="upload immutable production runtime and verify HTTPS")
    args = parser.parse_args()
    try:
        print(json.dumps(production(args.package, args.publish), indent=2))
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"{error}\n")
