#!/usr/bin/env python3
"""Check the actual Pango glyph faces in an offline Increment or multi-face desktop package."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def verify(report, lock, expected, package):
    checked = []
    for sample in expected:
        text, family, style, weight = (sample[k] for k in ("text", "family", "style", "weight"))
        node, = [n for n in report["nodes"] if n.get("text") == text]
        face, = [f for s in lock["sources"] if s["source"]["family"] == family for f in s["faces"]
                 if f["style"] == style and f["weight"][0] <= weight <= f["weight"][1]]
        actual = Path(node["resolvedFontFile"]).resolve(strict=True)
        if not actual.is_relative_to(package):
            raise ValueError(f"{text} loaded a font outside the relocated package: {actual}")
        if (node["resolvedFont"], node["resolvedFontWeight"], node["resolvedFontSlant"],
                node["textLayout"]["unknownGlyphs"]) != (family, weight, {"normal": 0, "italic": 2}[style], 0):
            raise ValueError(f"Unexpected Pango shaping for {text}: {node['resolvedFontDescription']}")
        if digest(actual) != face["sha256"]:
            raise ValueError(f"Resolved glyph file differs from the locked face: {actual}")
        notice = actual.parent / ("LICENSE-" + face["license_sha256"] + ".txt")
        if digest(notice) != face["license_sha256"]:
            raise ValueError(f"Missing or different notice for {text}")
        checked.append(dict(text=text, family=family, style=style, weight=weight, sha256=face["sha256"],
                            file=str(actual.relative_to(package)), license_sha256=face["license_sha256"]))
    return checked


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("fixture", choices=("increment", "native-font-sources"))
    parser.add_argument("executable", type=Path)
    parser.add_argument("lock", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    # Read the process's own network namespace, including when invoked by a system service.
    interfaces = {line.split(":")[0].strip() for line in Path("/proc/net/dev").read_text().splitlines()[2:]}
    if interfaces != {"lo"}:
        raise ValueError("Launch the probe in a private network namespace with only loopback")
    app = args.executable.resolve(strict=True)
    package = app.parent
    if not (package / "pax-app.json").is_file():
        raise ValueError("Supply the executable from the relocated CLI distribution")
    cases = Path(__file__).resolve().parents[1] / "font-source-cases.json"
    expected = json.loads(cases.read_text())[args.fixture]
    lock = json.loads(args.lock.read_text())
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    state = output / "state.json"
    environment = dict(os.environ, GSK_RENDERER="ngl", PAX_NATIVE_TEST_REPORT=str(state))
    with (output / "app.log").open("w") as log:
        proc = subprocess.Popen([str(app)], cwd=output, env=environment, stdout=log, stderr=log)
        try:
            end = time.monotonic() + 90
            while time.monotonic() < end:
                if proc.poll() is not None:
                    raise RuntimeError(f"Application exited with status {proc.returncode}; see {log.name}")
                try:
                    value = json.loads(state.read_text())
                except (FileNotFoundError, json.JSONDecodeError):
                    value = {}
                observed = {n.get("text") for n in value.get("nodes", []) if "resolvedFontFile" in n}
                if value.get("frames", 0) > 0 and all(row["text"] in observed for row in expected):
                    break
                time.sleep(0.1)
            else:
                raise TimeoutError("Timed out waiting for the authored text and actual font files")
            faces = verify(value, lock, expected, package)
            result = dict(fixture=args.fixture, frames=value["frames"], executable_sha256=digest(app),
                          network_interfaces=sorted(interfaces), faces=faces)
            (output / "faces.json").write_text(json.dumps(result, indent=2) + "\n")
        finally:
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=15)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()
    print(f"{args.fixture}: verified {len(expected)} packaged faces on Pango with external networking disabled")


if __name__ == "__main__":
    main()
