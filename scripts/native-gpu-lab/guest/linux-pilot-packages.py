#!/usr/bin/env python3
"""Freeze an APT pilot transaction without changing the vendor graphics stack."""
import datetime
import gzip
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import tempfile


def parse_plan(text):
    changes = []
    for line in text.splitlines():
        if line.startswith("Remv "):
            raise ValueError(f"Package removals are forbidden: {line}")
        if not line.startswith("Inst "):
            continue
        match = re.fullmatch(r"Inst (\S+) (?:\[([^\]]+)\] )?\((\S+) .+\)(?: \[[^\]]*\])?", line)
        if not match:
            raise ValueError(f"Unrecognized installation record: {line}")
        package, previous, version = match.groups()
        base = package.split(":")[0]
        if ("nvidia" in base or "cuda" in base or base == "dkms"
                or re.match(r"linux-(image|modules|headers|generic|aws|virtual|tools|firmware)", base)):
            raise ValueError(f"Vendor driver/kernel transaction forbidden: {line}")
        changes.append({"package": package, "previous_version": previous, "version": version})
    return changes


def archive_manifest(transaction, archives):
    expected = {(c["package"].split(":")[0], c["version"]) for c in transaction["changes"]}
    records = []
    for path in sorted(archives.glob("*.deb")):
        values = subprocess.check_output(["dpkg-deb", "-f", str(path), "Package", "Version", "Architecture"], text=True)
        fields = dict(line.split(": ", 1) for line in values.splitlines())
        records.append({"file": path.name, "package": fields["Package"], "version": fields["Version"],
                        "architecture": fields["Architecture"], "bytes": path.stat().st_size,
                        "sha256": hashlib.sha256(path.read_bytes()).hexdigest()})
    actual = {(r["package"], r["version"]) for r in records}
    if actual != expected:
        raise ValueError(f"Downloaded transaction differs: missing={expected - actual}, extra={actual - expected}")
    return records


def bundle_transaction(source, destination):
    """Freeze the retained package bytes and their original signed APT indexes."""
    manifest = json.loads((source / "transaction.json").read_text())
    packages = source / "cache/archives"
    if archive_manifest(manifest, packages) != manifest["archives"]:
        raise ValueError("Package bytes or metadata differ from the original transaction")
    lists = source / "lists"
    releases = sorted(lists.glob("*_InRelease"))
    indexes = sorted(path for path in lists.glob("*_Packages*") if path.is_file())
    if not releases or not indexes:
        raise ValueError("Original signed repository metadata and package indexes are required")
    for path in releases:
        subprocess.run(["gpgv", "--keyring", "/usr/share/keyrings/ubuntu-archive-keyring.gpg", path], check=True)
    members = [source / name for name in ("transaction.json", "requested-packages.txt", "ubuntu.sources", "apt-plan.txt")]
    members += releases + indexes + [packages / item["file"] for item in manifest["archives"]]
    with tempfile.NamedTemporaryFile(dir=destination.parent) as tmp:
        # Timestamps, uid and guest-specific paths do not identify a package input.
        with gzip.GzipFile(filename="", fileobj=tmp, mode="wb", compresslevel=1, mtime=0) as compressed:
            with tarfile.open(fileobj=compressed, mode="w|") as archive:
                for path in sorted(members):
                    if path.is_symlink() or not path.is_file():
                        raise ValueError(f"Expected a regular package input: {path.name}")
                    info = tarfile.TarInfo(path.relative_to(source).as_posix())
                    info.size = path.stat().st_size
                    info.mode = 0o644
                    with path.open("rb") as stream:
                        archive.addfile(info, stream)
        tmp.flush()
        os.link(tmp.name, destination)


def restore_transaction(archive, directory):
    with tarfile.open(archive, "r:gz") as stream:
        members = stream.getmembers()
        if any(not member.isfile() for member in members):
            raise ValueError("Expected only regular APT input files")
        stream.extractall(directory, members=members, filter="data")
    (directory / "transaction.json").rename(directory / "frozen-transaction.json")
    frozen = json.loads((directory / "frozen-transaction.json").read_text())
    if archive_manifest(frozen, directory / "cache/archives") != frozen["archives"]:
        raise ValueError("Frozen package bytes differ from the captured transaction")
    releases = sorted((directory / "lists").glob("*_InRelease"))
    if not releases:
        raise ValueError("Missing signed Ubuntu release metadata")
    for release in releases:
        subprocess.run(["gpgv", "--keyring", "/usr/share/keyrings/ubuntu-archive-keyring.gpg", release], check=True)


def main():
    mode, source, destination = sys.argv[1:]
    if mode == "plan":
        output = {"schema_version": 1, "source": "official-live-ubuntu-resolved-transaction",
                  "snapshot_reproducible": False,
                  "resolved_at": datetime.datetime.now(datetime.timezone.utc).isoformat(),
                  "changes": parse_plan(Path(source).read_text())}
        Path(destination).write_text(json.dumps(output, indent=2) + "\n")
        for change in output["changes"]:
            print(f'{change["package"]}={change["version"]}')
    elif mode == "archive":
        path = Path(source)
        output = json.loads(path.read_text())
        output["archives"] = archive_manifest(output, Path(destination))
        path.write_text(json.dumps(output, indent=2) + "\n")
    elif mode == "restore":
        restore_transaction(Path(source), Path(destination))
    elif mode == "bundle":
        bundle_transaction(Path(source), Path(destination))
    else:
        raise ValueError("Expected plan, archive, or bundle")


if __name__ == "__main__":
    main()
