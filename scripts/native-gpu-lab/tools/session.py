#!/usr/bin/env python3
"""Operate bounded sessions on the lab's retained Windows and Linux EC2 guests."""

import argparse
from datetime import datetime, timedelta, timezone
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import uuid

from build_image import check_expiry
from session_source import file_hash

LEASE_KEY = "native-gpu-lab/control/execution.json"
UTC_FORMAT = "%Y-%m-%dT%H:%M:%SZ"


def now():
    return datetime.now(timezone.utc)


def deadline(value, current):
    end = datetime.strptime(value, UTC_FORMAT).replace(tzinfo=timezone.utc)
    if not current < end <= current + timedelta(hours=4):
        raise ValueError("Choose a fresh UTC deadline within the next four hours")
    return end


class Lab:
    def __init__(self, config, executable):
        self.config = config
        self.cli = [executable, "--no-cli-pager", "--profile", "pax", "--region", "us-west-2"]
        if self.aws("sts", "get-caller-identity")["Account"] != config["account_id"]:
            raise ValueError("AWS profile and operator account differ")

    def aws(self, *args):
        result = subprocess.run(self.cli + ["--output", "json", *args], capture_output=True, check=True)
        return json.loads(result.stdout or b"{}")

    def instances(self):
        rows = self.aws("ec2", "describe-instances", "--filters",
                        "Name=tag:ManagedBy,Values=pax-gpu-lab",
                        "Name=instance-state-name,Values=pending,running,stopping,stopped,shutting-down")
        inventory = {}
        for reservation in rows["Reservations"]:
            for guest in reservation["Instances"]:
                tags = {t["Key"]: t["Value"] for t in guest["Tags"]}
                inventory[guest["InstanceId"]] = {
                    "lab": tags.get("PaxGpuLab"), "os": tags.get("PaxGuestOS"),
                    "state": guest["State"]["Name"], "ami": guest["ImageId"],
                    "type": guest["InstanceType"], "expires": tags.get("PaxExpiresAt"),
                    "purpose": tags.get("PaxPurpose"), "session": tags.get("PaxSession"),
                    "recipe": tags.get("PaxRecipeSHA256"),
                }
        return inventory

    def storage(self, key=LEASE_KEY):
        return ["--bucket", self.config["state_bucket"], "--key", key,
                "--expected-bucket-owner", self.config["account_id"]]

    def read_lease(self, key=LEASE_KEY):
        with tempfile.TemporaryDirectory() as tmp:
            file = Path(tmp) / "lease"
            try:
                props = self.aws("s3api", "get-object", *self.storage(key), str(file))
            except subprocess.CalledProcessError as e:
                if b"(NoSuchKey)" in e.stderr:
                    return None, None
                raise
            return json.loads(file.read_text()), props["ETag"]

    def write_lease(self, record, etag, key=LEASE_KEY):
        with tempfile.TemporaryDirectory() as tmp:
            file = Path(tmp) / "lease"
            file.write_text(json.dumps(record))
            condition = ["--if-match", etag] if etag else ["--if-none-match", "*"]
            self.aws("s3api", "put-object", *self.storage(key), *condition, "--body", str(file))

    def verify_evidence(self, session, key, expected):
        if not key.startswith(f"runs/{session['issue']}/{session['id']}/") or not re.fullmatch("[0-9a-f]{64}", expected):
            raise ValueError("Supply the task evidence key and its guest-side SHA256")
        bucket = self.config["lanes"][session["os"]]["artifact_bucket"]
        def version():
            return self.aws("s3api", "head-object", "--bucket", bucket, "--key", key,
                            "--expected-bucket-owner", self.config["account_id"])["VersionId"]
        initial = version()
        digest = hashlib.sha256()
        with subprocess.Popen(self.cli + ["s3", "cp", f"s3://{bucket}/{key}", "-", "--only-show-errors"],
                              stdout=subprocess.PIPE) as proc:
            for chunk in iter(lambda: proc.stdout.read(1024 * 1024), b""):
                digest.update(chunk)
            if proc.wait():
                raise ValueError("Evidence download did not finish")
        if digest.hexdigest() != expected or version() != initial:
            raise ValueError("Evidence bytes or S3 object version changed")
        return {"key": key, "version": initial, "sha256": expected}


def guest_for(lab, os_name, inventory):
    lane = lab.config["lanes"][os_name]
    guest = inventory.get(lane["instance"])
    if not guest or (guest["lab"], guest["os"], guest["ami"], guest["type"]) != (
            lane["lab"], os_name, lane["ami"], "g4dn.xlarge"):
        raise ValueError(f"{os_name}: EC2 identity differs from the configured retained guest")
    return guest


def image_inventory(lab, pins):
    results = {}
    for os_name, pin in pins.items():
        if lab.config["lanes"][os_name]["ami"] != pin["ami_id"]:
            raise ValueError(f"{os_name}: the retained guest differs from the checked-in vendor pin")
        # A vendor product keeps the same product code when its driver changes.
        # Query ordinary discovery separately to show what a fresh build would see.
        query = ["ec2", "describe-images", "--owners", pin["owner_id"], "--filters",
                 "Name=product-code,Values=" + pin["product_code"],
                 "Name=architecture,Values=" + pin["architecture"], "Name=state,Values=available"]
        retained = lab.aws(*query, "Name=name,Values=" + pin["name"],
                           "--image-ids", pin["ami_id"], "--include-deprecated")["Images"]
        available = lab.aws(*query)["Images"]
        def summarize(row):
            return {"ami": row["ImageId"], "name": row["Name"], "created": row["CreationDate"],
                    "deprecates": row.get("DeprecationTime")}
        results[os_name] = {
            "retained": [summarize(row) for row in retained],
            "fresh_candidates": [summarize(row) for row in sorted(available, key=lambda x: x["CreationDate"], reverse=True)],
        }
    return results


def prepare(lab, args):
    source = json.loads(args.source.read_text())
    for key, width in [("base", 40), ("tree", 40), ("patch_sha256", 64)]:
        if not re.fullmatch(f"[0-9a-f]{{{width}}}", source[key]):
            raise ValueError("Invalid source receipt")
    if not re.fullmatch(r"[A-Za-z0-9_-]+", args.issue) or not args.owner.strip():
        raise ValueError("Supply an issue identifier and owner")
    current = now()
    deadline(args.expires, current)
    inventory = lab.instances()
    guest = guest_for(lab, args.os, inventory)
    require_idle(inventory)
    prior, _ = lab.read_lease()
    if prior and prior["phase"] != "released":
        raise ValueError(f"GPU lease is held by {prior['owner']} for {prior['issue']}")
    check_expiry(lab.aws, guest["lab"], current)
    data = {"id": uuid.uuid4().hex, "issue": args.issue, "owner": args.owner, "os": args.os,
            "instance": lab.config["lanes"][args.os]["instance"], "ami": guest["ami"],
            "account": lab.config["account_id"], "state_bucket": lab.config["state_bucket"],
            "source": source, "expires": args.expires, "prepared": current.strftime(UTC_FORMAT)}
    with args.receipt.open("x") as f:
        json.dump(data, f, indent=2)
    return data


def require_idle(inventory):
    active = [key for key, value in inventory.items() if value["state"] != "stopped"]
    if active:
        raise ValueError("Wait for verified stopping of all lab guests: " + ", ".join(active))


def validate_session(lab, session):
    lane = lab.config["lanes"][session["os"]]
    if (session["account"], session["state_bucket"], session["instance"], session["ami"]) != (
            lab.config["account_id"], lab.config["state_bucket"], lane["instance"], lane["ami"]):
        raise ValueError("Prepared receipt and operator configuration differ")


def claim(lab, session):
    validate_session(lab, session)
    deadline(session["expires"], now())
    old, etag = lab.read_lease()
    if old and old["id"] == session["id"]:
        if old == dict(session, phase="claimed"):
            return old
        raise ValueError("This session has advanced or its receipt was edited")
    if old and old["phase"] == "released" and session["prepared"] <= old["closed"]:
        raise ValueError("Prepare a fresh session after the last verified close")
    if old and old["phase"] != "released":
        raise ValueError(f"GPU lease is held by {old['owner']} for {old['issue']}")
    inventory = lab.instances()
    guest = guest_for(lab, session["os"], inventory)
    require_idle(inventory)
    check_expiry(lab.aws, guest["lab"], now())
    record = dict(session, phase="claimed")
    lab.write_lease(record, etag)
    return record


def require_owner(lab, session):
    validate_session(lab, session)
    record, etag = lab.read_lease()
    if not record or record["id"] != session["id"] or any(record.get(k) != v for k, v in session.items()):
        raise ValueError("This receipt does not own the current lease")
    return record, etag


def upload_source(lab, session, bundle):
    record, _ = require_owner(lab, session)
    deadline(session["expires"], now())
    if record["phase"] not in ("claimed", "started"):
        raise ValueError("Source upload requires an active task lease")
    return publish_source(lab, session, bundle)


def publish_source(lab, session, bundle):
    """Upload a fingerprinted checkout after the caller has verified its session lease."""
    source = session["source"]
    if json.loads((bundle / "source.json").read_text()) != source:
        raise ValueError("Bundle differs from the prepared source receipt")
    files = {"source.patch": source["patch_sha256"]}
    if "bundle_sha256" in source:
        files["commits.bundle"] = source["bundle_sha256"]
    helper = Path(__file__).resolve().parents[1] / "guest/stage-source.sh"
    bucket = lab.config["lanes"][session["os"]]["artifact_bucket"]
    prefix = f"inputs/{session['issue']}/{session['id']}"
    paths = [(bundle / name, digest) for name, digest in files.items()] + [(helper, file_hash(helper))]
    for path, digest in paths:
        if file_hash(path) != digest:
            raise ValueError(f"{path.name}: source digest mismatch")
    # Upload the receipt last so an interrupted upload is never marked ready.
    for path, digest in paths + [(bundle / "source.json", file_hash(bundle / "source.json"))]:
        lab.aws("s3api", "put-object", "--bucket", bucket, "--key", prefix + "/" + path.name,
                "--body", str(path.resolve()), "--expected-bucket-owner", lab.config["account_id"],
                "--metadata", "sha256=" + digest)
    return {"prefix": prefix, "stage_script_sha256": paths[-1][1], "source": source}


def start(lab, session):
    record, etag = require_owner(lab, session)
    if record["phase"] != "claimed":
        raise ValueError("Start was already attempted; inspect EC2 and the current lease")
    inventory = lab.instances()
    target = guest_for(lab, session["os"], inventory)
    require_idle(inventory)
    if target["expires"] != session["expires"]:
        raise ValueError("Apply the reviewed deadline-only Terraform plan first")
    check_expiry(lab.aws, target["lab"], now())
    deadline(target["expires"], now())
    # Reserve the transition before the EC2 call. An ambiguous timeout needs
    # inspection; blindly repeating a start could reopen an expiring session.
    lab.write_lease(dict(record, phase="starting"), etag)
    lab.aws("ec2", "start-instances", "--instance-ids", session["instance"])
    started, started_etag = require_owner(lab, session)
    if started["phase"] != "starting":
        raise ValueError("Lease changed during start; inspect EC2")
    lab.write_lease(dict(started, phase="started"), started_etag)
    return {"start_requested": session["instance"], "expires": target["expires"]}


def close(lab, session, args):
    record, etag = require_owner(lab, session)
    if record["phase"] == "released":
        return record
    if record["phase"] != "stopped":
        raise ValueError("Run stop and verify the stopped state before closing")
    if not args.access_revoked:
        raise ValueError("Revoke task access and close the tunnel before releasing ownership")
    inventory = lab.instances()
    guest_for(lab, session["os"], inventory)
    require_idle(inventory)
    evidence = lab.verify_evidence(session, args.evidence_key, args.sha256)
    result = dict(record, phase="released", evidence=evidence, closed=now().strftime(UTC_FORMAT))
    lab.write_lease(result, etag)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--config", type=Path, required=True)
    parser.add_argument("--aws", default="aws")
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("status")
    sub.add_parser("images", help="Inspect pinned vendor images and currently discoverable candidates")
    plan = sub.add_parser("prepare", help="Read-only cloud preflight; write a new local receipt")
    plan.add_argument("--os", choices=("linux", "windows"), required=True)
    for name in ("issue", "owner", "expires"):
        plan.add_argument("--" + name, required=True)
    plan.add_argument("--source", type=Path, required=True)
    plan.add_argument("receipt", type=Path)
    for name in ("claim", "start", "stop", "close", "upload-source"):
        op = sub.add_parser(name)
        op.add_argument("receipt", type=Path)
        if name == "upload-source":
            op.add_argument("bundle", type=Path)
        if name == "close":
            op.add_argument("--access-revoked", action="store_true")
            op.add_argument("--evidence-key", required=True)
            op.add_argument("--sha256", required=True)
    args = parser.parse_args()
    lab = Lab(json.loads(args.config.read_text()), args.aws)
    if args.command == "images":
        pins = Path(__file__).resolve().parents[1] / "pins/vendor-images.json"
        result = image_inventory(lab, json.loads(pins.read_text()))
    elif args.command == "status":
        inventory = lab.instances()
        for os_name in lab.config["lanes"]:
            guest_for(lab, os_name, inventory)
        lease, _ = lab.read_lease()
        brief = {k: lease.get(k) for k in ("id", "issue", "owner", "os", "instance", "phase", "expires")} if lease else None
        result = {"instances": inventory, "lease": brief}
    elif args.command == "prepare":
        result = prepare(lab, args)
    else:
        session = json.loads(args.receipt.read_text())
        if args.command == "claim":
            result = claim(lab, session)
        elif args.command == "upload-source":
            result = upload_source(lab, session, args.bundle)
        elif args.command == "start":
            result = start(lab, session)
        elif args.command == "stop":
            record, etag = require_owner(lab, session)
            if record["phase"] == "released":
                raise ValueError("Lease already released")
            target = guest_for(lab, session["os"], lab.instances())
            if record["phase"] == "starting" and target["state"] == "stopped":
                raise ValueError("Ambiguous start; reconcile the in-flight request before closing")
            lab.write_lease(dict(record, phase="stopping"), etag)
            if target["state"] != "stopped":
                lab.aws("ec2", "stop-instances", "--instance-ids", session["instance"])
                lab.aws("ec2", "wait", "instance-stopped", "--instance-ids", session["instance"])
            observed = guest_for(lab, session["os"], lab.instances())["state"]
            if observed != "stopped":
                raise ValueError(f"Observed {observed}; lease retained")
            stopping, stopping_etag = require_owner(lab, session)
            if stopping["phase"] != "stopping":
                raise ValueError("Lease changed during stop verification")
            lab.write_lease(dict(stopping, phase="stopped"), stopping_etag)
            result = {"instance": session["instance"], "verified": observed}
        else:
            result = close(lab, session, args)
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    os.umask(0o077)
    try:
        main()
    except subprocess.CalledProcessError as error:
        # CLI arguments can contain operational material. Show only the service's
        # error code, not the command/response or a Terraform payload.
        match = re.search(rb"\(([A-Za-z0-9.]+)\)", error.stderr or b"")
        sys.exit("AWS command failed: " + (match[1].decode() if match else str(error.returncode)))
    except (ValueError, KeyError, OSError) as error:
        sys.exit(str(error))
