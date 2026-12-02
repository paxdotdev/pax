#!/usr/bin/env python3
"""Save and inspect a deadline-only Terraform plan for a retained task guest."""

import argparse
import copy
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

from session import deadline, now, validate_session, Lab
from session_source import file_hash


def inspect_plan(plan, session, address="aws_instance.machine[0]"):
    if plan.get("errored") or plan.get("complete") is False or plan.get("deferred_changes"):
        raise ValueError("Incomplete Terraform plan")
    changed = [r for r in plan["resource_changes"] if r["change"]["actions"] not in (["no-op"], ["read"])]
    if len(changed) != 1 or changed[0]["address"] != address:
        raise ValueError("Expected exactly one change to the retained machine")
    change = changed[0]["change"]
    if change["actions"] != ["update"]:
        raise ValueError("Resume must update the guest in place")
    before, after = change["before"], change["after"]
    if before["id"] != session["instance"] or before["ami"] != session["ami"]:
        raise ValueError("Terraform state and session guest differ")
    expected = copy.deepcopy(before)
    for name in ("tags", "tags_all"):
        expected[name]["PaxExpiresAt"] = session["expires"]
    if after != expected or any_unknown(change.get("after_unknown", {})):
        raise ValueError("Resume would change more than the deadline")
    if any(v["actions"] != ["no-op"] for v in plan.get("output_changes", {}).values()):
        raise ValueError("Unexpected Terraform output changes")
    return {"instance": after["id"], "before": before["tags"]["PaxExpiresAt"],
            "after": session["expires"], "add": 0, "change": 1, "destroy": 0}


def any_unknown(value):
    if isinstance(value, dict):
        return any(any_unknown(v) for v in value.values())
    if isinstance(value, list):
        return any(any_unknown(v) for v in value)
    return value is True


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--config", type=Path, required=True)
    p.add_argument("--terraform", default="terraform")
    p.add_argument("--aws", default="aws")
    p.add_argument("--plugin-dir", type=Path, help="Reuse an installed Terraform providers directory")
    p.add_argument("receipt", type=Path)
    p.add_argument("directory", type=Path, help="New private directory outside the checkout")
    args = p.parse_args()
    session = json.loads(args.receipt.read_text())
    config = json.loads(args.config.read_text())
    validate_session(Lab(config, args.aws), session)
    deadline(session["expires"], now())
    lane = config["lanes"][session["os"]]
    inputs = json.loads(Path(lane["tfvars"]).read_text())
    if (inputs["account_id"], inputs["lab_name"], inputs["machine"]["ami_id"], inputs["machine"]["os"],
        inputs["artifact_bucket_name"]) != (
            config["account_id"], lane["lab"], lane["ami"], session["os"], lane["artifact_bucket"]):
        raise ValueError("Retained Terraform inputs and session configuration differ")
    inputs["machine"]["expires_at"] = session["expires"]
    inputs["retained_guest_resume"] = True
    directory = args.directory.resolve()
    root = Path(__file__).resolve().parents[1]
    if directory.is_relative_to(root.parents[1]):
        raise ValueError("Store private plan material outside the checkout")
    directory.mkdir(mode=0o700, parents=True, exist_ok=False)
    module = directory / "terraform" / "lab"
    module.mkdir(parents=True)
    for name in ("main.tf", "expiry.tf", "versions.tf", "variables.tf", ".terraform.lock.hcl"):
        shutil.copy2(root / "terraform/lab" / name, module / name)
    (directory / "tools").mkdir()
    shutil.copy2(root / "tools/expire_instances.py", directory / "tools")
    (directory / "pins").mkdir()
    shutil.copy2(root / "pins/vendor-images.json", directory / "pins")
    (directory / "resume.tfvars.json").write_text(json.dumps(inputs))
    tf = [args.terraform, "-chdir=" + str(module)]
    env = dict(os.environ, TF_DATA_DIR=str(module / ".terraform"), TF_IN_AUTOMATION="1", AWS_PROFILE="pax")
    init = ["init", "-input=false", "-lockfile=readonly", "-backend-config=" + str(Path(lane["backend"]).resolve())]
    if args.plugin_dir:
        init.append("-plugin-dir=" + str(args.plugin_dir.resolve()))
    candidate = directory / "unchecked.tfplan"
    saved = directory / "resume.tfplan"
    with (directory / "terraform.log").open("w") as log:
        subprocess.run(tf + init, check=True, env=env, stdout=log, stderr=subprocess.STDOUT)
        # Preview only. A real apply uses the backend's normal state lock and
        # Terraform's saved-plan serial check. Never acquire a cloud lock here.
        subprocess.run(tf + ["plan", "-lock=false", "-input=false", "-var-file=" + str(directory / "resume.tfvars.json"),
                             "-out=" + str(candidate)], check=True, env=env, stdout=log, stderr=subprocess.STDOUT)
        proc = subprocess.run(tf + ["show", "-json", str(candidate)], check=True, env=env, stdout=subprocess.PIPE, stderr=log)
    try:
        summary = inspect_plan(json.loads(proc.stdout), session)
    except Exception:
        candidate.unlink()
        raise
    candidate.rename(saved)
    summary["plan_sha256"] = file_hash(saved)
    (directory / "review.json").write_text(json.dumps(summary, indent=2) + "\n")
    print(json.dumps(summary, indent=2))


if __name__ == "__main__":
    os.umask(0o077)
    try:
        main()
    except (ValueError, KeyError, OSError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
