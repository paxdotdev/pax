"""Plan the production runtime upload offline. --publish uploads only immutable files and verifies them."""
import argparse
import hashlib
import json
import os
import re
from pathlib import Path
import subprocess
from typing import NamedTuple


ROOT = "/_pax/releases/v2/"
IMMUTABLE = "public, max-age=31536000, immutable"
MODULES = ("pax-cartridge_bg.wasm", "split_application.wasm")
ENCODINGS = {name + suffix: coding for name in MODULES for suffix, coding in ((".br", "br"), (".gz", "gzip"))}
RUNTIME = {
    "pax-interface-web.js", "pax-interface-web.css", "pax-cartridge.js", "__wasm_split.js",
    "pax-split-loader.js", "pax-fonts.json", "pax-web-config.json", *MODULES, *ENCODINGS,
}


GRAPH = "pax-modules.json"


def delivery_files(directory):
    """Limit runtime URLs and encodings to members of one generated program."""
    path = directory / GRAPH
    if path.is_symlink():
        raise ValueError("Refusing a linked module graph")
    if not path.is_file():
        return MODULES, ENCODINGS, RUNTIME
    graph = json.loads(path.read_bytes())
    if not isinstance(graph, dict) or not graph:
        raise ValueError("Empty or invalid Web module graph")
    names = [MODULES[0]]
    shared = set()
    used = set()
    for key, row in graph.items():
        if not isinstance(row, list) or len(row) != 3:
            raise ValueError(f"Invalid module declaration for {key}")
        name, size, dependencies = row
        if (type(size) is not int or size < 1 or not isinstance(dependencies, list)
                or any(not isinstance(dep, str) for dep in dependencies)
                or len(set(dependencies)) != len(dependencies)):
            raise ValueError(f"Invalid module declaration for {key}")
        if re.fullmatch(r"__chunk_[0-9]+", key) and not dependencies:
            expected = key[2:] + ".wasm"
            shared.add(key)
        elif re.fullmatch(r"application|pax_[0-9]+", key):
            expected = "split_" + key + ".wasm"
        else:
            raise ValueError(f"Invalid split module {key}")
        if name != expected:
            raise ValueError(f"Invalid module declaration for {key}")
        member = directory / name
        if member.is_symlink() or not member.is_file() or member.stat().st_size != size:
            raise ValueError(f"Incomplete runtime or wrong size for {name}")
        used.update(dependencies)
        names.append(name)
    if shared != used:
        raise ValueError("Missing or unused shared Wasm dependency")
    encodings = {name + suffix: coding for name in names for suffix, coding in ((".br", "br"), (".gz", "gzip"))}
    files = RUNTIME.difference(MODULES, ENCODINGS).union(names, encodings, [GRAPH])
    for member in directory.iterdir():
        if re.fullmatch(r"(?:chunk_[0-9]+|split_[a-z0-9_]+)\.wasm(?:\.gz|\.br)?", member.name) and member.name not in files:
            raise ValueError(f"Unexpected runtime path: {member.name}")
    return tuple(names), encodings, files


def runtime_prefix(runtime):
    """Hash the whole delivery set, including nested import paths and encoded bytes."""
    modules, _, files = delivery_files(runtime)
    missing = sorted(name for name in files if not (runtime / name).is_file())
    if missing:
        raise ValueError(f"Incomplete runtime, rebuild with --release --precompress. Missing {missing}")
    hashes = []
    for path in sorted(runtime.rglob("*")):
        key = path.relative_to(runtime)
        if path.is_symlink() or (key.as_posix() not in files and key.parts[0] != "snippets"):
            raise ValueError(f"Unexpected runtime path: {key}")
        if path.is_file():
            hashes.append((key.as_posix(), hashlib.sha256(path.read_bytes()).hexdigest()))
    # A package may come from a different checkout. Verify the actual snapshot.
    subprocess.run(["node", Path(__file__).with_name("check-variants.cjs"), runtime, *modules], check=True)
    digest = hashlib.sha256(json.dumps(hashes, separators=(",", ":")).encode()).hexdigest()
    return f"{ROOT}{digest}/"


def runtime_objects(runtime):
    modules, encodings, _ = delivery_files(runtime)
    for path in sorted(runtime.rglob("*")):
        if not path.is_file():
            continue
        name = path.relative_to(runtime).as_posix()
        obj = {"name": name, "cacheControl": IMMUTABLE}
        if name in modules or name in encodings or name.endswith(".wasm"):
            obj["contentType"] = "application/wasm"
        if name in encodings:
            obj["contentEncoding"] = encodings[name]
        yield obj


class Site(NamedTuple):
    name: str
    environment: str
    hostname: str
    region: str


STAGING = Site("staging", "STAGING", "staging.pax.dev", "us-east-1")
PRODUCTION = Site("production", "WEBSITE", "www.pax.dev", "us-west-2")


def website_target(site):
    """Resolve the deployment identifiers only during an authorized upload."""
    key = f"PAX_{site.environment}_CLOUDFRONT_DISTRIBUTION_ID"
    distribution = os.environ.get(key, "").strip()
    if not distribution:
        raise ValueError(f"Set {key} before publishing")
    bucket = os.environ.get(f"PAX_{site.environment}_S3_BUCKET", site.hostname)
    result = subprocess.run([
        "aws", "--profile", "pax", "--region", site.region, "cloudfront", "get-distribution-config",
        "--id", distribution, "--output", "json",
    ], check=True, text=True, stdout=subprocess.PIPE)
    cfg = json.loads(result.stdout)["DistributionConfig"]
    origins = cfg["Origins"]["Items"]
    if (site.hostname not in cfg["Aliases"]["Items"] or len(origins) != 1 or origins[0]["OriginPath"]
            or origins[0]["DomainName"] != f"{bucket}.s3-website-{site.region}.amazonaws.com"):
        raise ValueError(f"{site.hostname} alias or origin changed, refusing to publish")
    return bucket, distribution


def publish_runtime(runtime, prefix, bucket, site):
    for obj in runtime_objects(runtime):
        name = obj["name"]
        args = ["aws", "--profile", "pax", "--region", site.region, "s3", "cp", str(runtime / name),
                f"s3://{bucket}{prefix}{name}", "--acl", "public-read", "--cache-control", obj["cacheControl"],
                "--no-follow-symlinks", "--only-show-errors"]
        if "contentType" in obj:
            args.extend(["--content-type", obj["contentType"]])
        if "contentEncoding" in obj:
            args.extend(["--content-encoding", obj["contentEncoding"]])
        subprocess.run(args, check=True)
    # Verify the real cache and negotiation before any route can point here.
    subprocess.run([os.environ.get("PAX_CLI", "pax-cli"), "web", "verify", "--dir", str(runtime),
                    "--base-url", f"https://{site.hostname}{prefix}", "--require-br"], check=True)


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
        bucket, _ = website_target(PRODUCTION)
        publish_runtime(runtime, prefix, bucket, PRODUCTION)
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
