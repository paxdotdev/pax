#!/usr/bin/env python3
"""Verify a fresh task guest through SSM, then export its first-boot evidence."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time

from candidate import ROOT, read, save
from session import Lab, deadline, now
from task_instance import identity, owned


def fingerprints(value):
    """The DCV API exposes certificate fingerprints on its endpoint records."""
    found = set()
    if isinstance(value, dict):
        for key, child in value.items():
            if "fingerprint" in key.lower() and isinstance(child, str):
                found.add(child.lower())
            else:
                found.update(fingerprints(child))
    elif isinstance(value, list):
        for child in value:
            found.update(fingerprints(child))
    return found


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--config", type=Path, required=True)
    parser.add_argument("--aws", default="aws")
    parser.add_argument("--directory", type=Path, required=True)
    parser.add_argument("--previous", type=Path, help="first-boot.json from the first independent launch")
    args = parser.parse_args()
    task = read(args.directory / "task.auto.tfvars.json")["task"]
    lab = Lab(read(args.config), args.aws)
    lease, _ = owned(lab, task)
    instance = lease["instance"]
    end = deadline(task["expires"], now())
    if identity(lab, task, instance) != "running":
        raise ValueError("This fresh task guest must be running")
    for _ in range(90):
        if now() >= end:
            raise TimeoutError("The task deadline has elapsed")
        agents = lab.aws("ssm", "describe-instance-information", "--filters", "Key=InstanceIds,Values=" + instance)
        if any(row["PingStatus"] == "Online" for row in agents["InstanceInformationList"]):
            break
        time.sleep(6)
    else:
        raise TimeoutError("Fresh guest did not enter SSM")
    windows = task["os"] == "windows"
    name = "check-image-windows.ps1" if windows else "check-image-linux.sh"
    script = (ROOT / "guest" / name).read_text()
    if not windows:
        script = "bash -se <<'PAX_CHECK_FRESH'\n" + script + "\nPAX_CHECK_FRESH"
    res = lab.aws("ssm", "send-command", "--document-name", "AWS-RunPowerShellScript" if windows else "AWS-RunShellScript",
                  "--instance-ids", instance, "--comment", "PAX-1078 fresh development image inventory",
                  "--parameters", json.dumps({"commands": [script], "executionTimeout": ["120"]}))
    command = res["Command"]["CommandId"]
    for _ in range(60):
        time.sleep(3)
        try:
            result = lab.aws("ssm", "get-command-invocation", "--command-id", command, "--instance-id", instance)
        except subprocess.CalledProcessError as error:
            if b"InvocationDoesNotExist" in (error.stderr or b""):
                continue
            raise
        if result["Status"] == "Success":
            break
        if result["Status"] not in ("Pending", "InProgress", "Delayed"):
            raise ValueError("Fresh-boot check failed. Inspect SSM command " + command)
    else:
        raise TimeoutError("Fresh-boot inventory timed out")
    observed = json.loads(result["StandardOutputContent"].strip())
    if windows:
        certificates = fingerprints(observed["endpoints"])
        if not certificates:
            raise ValueError("DCV did not report its certificate fingerprints")
        observed["desktop_cert"] = sorted(certificates)
    receipt = {k: task[k] for k in ("ami", "parent", "recipe", "id", "os")}
    receipt.update(instance=instance, command=command, completed=result["ExecutionEndDateTime"], observed=observed)
    if args.previous:
        first = read(args.previous)
        if any(first[k] != receipt[k] for k in ("ami", "parent", "recipe", "os")) or first["instance"] == instance:
            raise ValueError("Supply the first independent launch of the same image")
        for field in ("machine", "desktop_cert", "machine_sid" if windows else "host_key"):
            before, after = first["observed"][field], observed[field]
            if before == after or (isinstance(before, list) and not set(before).isdisjoint(after)):
                raise ValueError("Cloned first-boot identity: " + field)
        receipt["independent_of"] = first["instance"]
    output = args.directory / "first-boot.json"
    save(output, receipt)
    digest = hashlib.sha256(output.read_bytes()).hexdigest()
    key = f"runs/{task['issue']}/{task['id']}/first-boot.json"
    lab.aws("s3api", "put-object", "--bucket", lab.config["lanes"][task["os"]]["artifact_bucket"],
            "--expected-bucket-owner", task["account"], "--key", key, "--body", str(output), "--metadata", "sha256=" + digest)
    print(json.dumps(lab.verify_evidence(task, key, digest), indent=2))


if __name__ == "__main__":
    os.umask(0o077)
    main()
