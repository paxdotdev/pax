#!/usr/bin/env python3
"""Build a private vendor-based development image in the existing SSM-only lab."""
import argparse
from datetime import datetime, timezone
import hashlib
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import time
import uuid
import zipfile

from build_image import check_expiry
from session import Lab, deadline, guest_for, now, require_idle, UTC_FORMAT

ROOT = Path(__file__).resolve().parents[1]
PINS = ROOT / "pins"
TEMPLATE = ROOT / "packer/candidate"


def read(path):
    return json.loads(path.read_bytes())


def save(path, data):
    path.write_text(json.dumps(data, indent=2) + "\n")


def recipe(os_name, bucket):
    pins = read(PINS / "vendor-candidates.json")
    dev = read(PINS / "development.json")
    os_recipe = dev[os_name]
    os_recipe["driver"] = pins[os_name]["driver"]
    os_recipe["vendor_image_pin"] = "vendor-candidates.json#" + os_name
    os_recipe["wasm_archives"] = read(PINS / "wasm-tools.json")[os_name]
    if os_name == "linux":
        frozen = PINS / "ubuntu-21.1-transaction.json"
        if frozen.is_file():
            transaction = read(frozen)
            if transaction["ami"] != pins["linux"]["ami_id"]:
                raise ValueError("Frozen APT transaction belongs to a different vendor image")
            os_recipe["apt_transaction"] = transaction
        del os_recipe["apt_transactions"], os_recipe["kernel"]
    artifacts = read(PINS / "artifacts.json")
    selected = {"rustup": artifacts["rustup-" + os_name], "dcv": artifacts["dcv-" + os_name]}
    names = []
    if os_name == "windows":
        selected.update({key: artifacts[key] for key in ("git", "vc_redist", "winappsdk")})
        vs = read(PINS / "vs-layout-dev.json")
        selected["vs_layout"] = dict(vs, uri=f"s3://{bucket}/inputs/{vs['sha256']}/vs-layout.zip")
        names = ["setup-windows.ps1", "buildtools.vsconfig", "candidate-windows.ps1"]
    else:
        names = ["setup-linux-pilot.sh", "linux-pilot-packages.py", "candidate-linux.sh"]
    inputs = dict(schema=1, guest_os=os_name, rust_version=dev["rust"], driver=pins[os_name]["driver"],
                  ami=pins[os_name]["ami_id"], artifacts=selected)
    files = {name: (ROOT / "guest" / name).read_bytes() for name in names}
    files.update({"inputs.json": json.dumps(inputs, sort_keys=True).encode(),
                  "development.json": json.dumps(dev, sort_keys=True).encode()})
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w") as archive:
        for name, data in sorted(files.items()):
            info = zipfile.ZipInfo(name)
            info.create_system = 3
            info.external_attr = 0o100644 << 16
            archive.writestr(info, data, compress_type=zipfile.ZIP_DEFLATED)
    payload = buffer.getvalue()
    digest = hashlib.sha256(payload).hexdigest()
    identity = hashlib.sha256((digest + hashlib.sha256((TEMPLATE / "image.pkr.hcl").read_bytes()).hexdigest()
                               + hashlib.sha256(Path(__file__).read_bytes()).hexdigest()).encode()).hexdigest()
    return identity, digest, payload


def parked_key(instance):
    return "native-gpu-lab/control/parked/" + instance + ".json"


def parked_inventory(lab):
    inventory = lab.instances()
    require_idle(inventory)
    for lane in lab.config["lanes"]:
        guest_for(lab, lane, inventory)
    parked = {}
    for instance in set(inventory) - {v["instance"] for v in lab.config["lanes"].values()}:
        guest = inventory[instance]
        lane = guest["os"]
        if (guest["purpose"] != "development-task" or lane in parked or lane not in lab.config["lanes"]
                or guest["lab"] != lab.config["lanes"][lane]["lab"] or guest["type"] != "g4dn.xlarge"):
            raise ValueError("Reconcile unexpected retained guests or temporary builders before starting")
        record, _ = lab.read_lease(parked_key(instance))
        if not record or (record.get("instance"), record.get("id"), record.get("ami"), record.get("recipe")) != (
                instance, guest["session"], guest["ami"], guest["recipe"]) or not record.get("access_revoked") or not record.get("evidence"):
            raise ValueError("Retained guest lacks a matching verified parking receipt")
        parked[lane] = instance
    return parked


def check_lane_available(lab, os_name, expires, resuming=None):
    deadline(expires, now())
    parked = parked_inventory(lab)
    if os_name in parked and parked[os_name] != resuming:
        raise ValueError("This OS lane already has a retained task guest")
    lane = lab.config["lanes"][os_name]
    check_expiry(lab.aws, lane["lab"], now())


def guard(lab, os_name, expires, resuming=None):
    check_lane_available(lab, os_name, expires, resuming)
    pin = read(PINS / "vendor-candidates.json")[os_name]
    images = lab.aws("ec2", "describe-images", "--owners", pin["owner_id"], "--image-ids", pin["ami_id"],
                     "--filters", "Name=name,Values=" + pin["name"], "Name=product-code,Values=" + pin["product_code"],
                     "Name=state,Values=available", "Name=architecture,Values=x86_64")["Images"]
    if len(images) != 1:
        raise ValueError("The exact selected vendor image is unavailable")
    return dict(task_network(lab, os_name), ami=pin["ami_id"], expires=expires,
                bucket=lab.config["lanes"][os_name]["artifact_bucket"])


def task_network(lab, os_name):
    lane = lab.config["lanes"][os_name]
    guest = lab.aws("ec2", "describe-instances", "--instance-ids", lane["instance"])["Reservations"][0]["Instances"][0]
    group, = guest["SecurityGroups"]
    sg = lab.aws("ec2", "describe-security-groups", "--group-ids", group["GroupId"])["SecurityGroups"][0]
    tags = {t["Key"]: t["Value"] for t in sg["Tags"]}
    if sg["IpPermissions"] or sg["OwnerId"] != lab.config["account_id"] or tags.get("PaxGpuLab") != lane["lab"] or sg["VpcId"] != guest["VpcId"]:
        raise ValueError("Candidate requires the existing lab-owned runtime security group with zero ingress")
    return dict(account=lab.config["account_id"], os=os_name, lab=lane["lab"],
                subnet=guest["SubnetId"], vpc=guest["VpcId"], group=group["GroupId"],
                profile=guest["IamInstanceProfile"]["Arn"].split("/")[-1])


def command(lab, plan, instance, script, waits_for_shutdown=False):
    seconds = int((deadline(plan["expires"], now()) - now()).total_seconds()) - 120
    if seconds < 30:
        raise ValueError("Candidate build lacks time for cleanup")
    document = "AWS-RunPowerShellScript" if plan["os"] == "windows" else "AWS-RunShellScript"
    response = lab.aws("ssm", "send-command", "--document-name", document, "--instance-ids", instance,
                       "--comment", "PAX-1078 candidate provisioning", "--parameters",
                       json.dumps({"commands": [script], "executionTimeout": [str(seconds)]}))
    command_id = response["Command"]["CommandId"]
    print("SSM", command_id, flush=True)
    for _ in range(seconds // 10):
        time.sleep(10)
        state = lab.aws("ssm", "get-command-invocation", "--command-id", command_id, "--instance-id", instance)
        if waits_for_shutdown and state["Status"] in ("Pending", "InProgress", "Delayed"):
            guest = lab.aws("ec2", "describe-instances", "--instance-ids", instance)["Reservations"][0]["Instances"][0]
            if guest["State"]["Name"] in ("stopping", "stopped"):
                return
        if state["Status"] == "Success":
            return
        if state["Status"] not in ("Pending", "InProgress", "Delayed"):
            raise ValueError(f"Guest command {command_id}: {state['Status']}; inspect its installation log")
    raise TimeoutError("Candidate command timed out")


def provision(lab, plan):
    lease, _ = lab.read_lease()
    if not lease or (lease["id"], lease["recipe"], lease["phase"]) != (plan["id"], plan["recipe"], "building"):
        raise ValueError("Candidate does not own the active execution lease")
    for _ in range(100):
        rows = lab.aws("ec2", "describe-instances", "--filters", "Name=tag:PaxSession,Values=" + plan["id"],
                       "Name=instance-state-name,Values=running")["Reservations"]
        guests = [i for r in rows for i in r["Instances"]]
        if len(guests) == 1:
            guest = guests[0]
            if (guest["ImageId"], guest["SubnetId"], guest["InstanceType"]) != (plan["ami"], plan["subnet"], "g4dn.xlarge"):
                raise ValueError("Unexpected candidate instance")
            instance = guest["InstanceId"]
            agents = lab.aws("ssm", "describe-instance-information", "--filters", "Key=InstanceIds,Values=" + instance)
            if any(a["PingStatus"] == "Online" for a in agents["InstanceInformationList"]):
                break
        elif len(guests) > 1:
            raise ValueError("Ambiguous builder identity")
        time.sleep(6)
    else:
        raise TimeoutError("Candidate failed to enter SSM")
    print("Provisioning", instance, flush=True)
    key = f"inputs/{plan['payload']}/development.zip"
    if plan["os"] == "windows":
        script = rf"""$ErrorActionPreference='Stop'
$d='C:\PaxCandidate'
New-Item -ItemType Directory $d | Out-Null
Read-S3Object -BucketName '{plan["bucket"]}' -Key '{key}' -File "$d\recipe.zip" -Region us-west-2 | Out-Null
if ((Get-FileHash "$d\recipe.zip").Hash.ToLowerInvariant() -ne '{plan["payload"]}') {{ throw 'Recipe digest mismatch' }}
Expand-Archive "$d\recipe.zip" "$d\source"
& "$d\source\candidate-windows.ps1"
"""
    else:
        script = f"""set -eu
install -d -m 755 /opt/pax-candidate
cd /opt/pax-candidate
python3 - <<'GUEST'
import boto3,hashlib,zipfile
p='recipe.zip'
boto3.client('s3',region_name='us-west-2').download_file('{plan["bucket"]}','{key}',p)
assert hashlib.sha256(open(p,'rb').read()).hexdigest()=='{plan["payload"]}'
zipfile.ZipFile(p).extractall('source')
GUEST
PAX_CANDIDATE_BUCKET='{plan["bucket"]}' PAX_CANDIDATE_RUN='{plan["id"]}' bash source/candidate-linux.sh
"""
    command(lab, plan, instance, script)
    if plan["os"] == "windows":
        # EC2Launch schedules shutdown after generalization. Wait for AWS confirmation
        # before letting Packer snapshot the machine.
        shutdown = r"""$ErrorActionPreference='Stop'
Remove-Item -LiteralPath 'C:\PaxCandidate' -Recurse -Force
$tool="$env:ProgramFiles\Amazon\EC2Launch\EC2Launch.exe"
& $tool status --block
if ($LASTEXITCODE -ne 0) {throw 'EC2Launch startup did not complete successfully'}
& $tool sysprep --shutdown
if ($LASTEXITCODE -ne 0) {throw 'EC2Launch Sysprep failed'}
"""
        command(lab, plan, instance, shutdown, waits_for_shutdown=True)
        lab.aws("ec2", "wait", "instance-stopped", "--instance-ids", instance)


def release(lab, plan):
    parked_inventory(lab)
    owned, etag = lab.read_lease()
    if not owned or owned["id"] != plan["id"] or owned["recipe"] != plan["recipe"]:
        raise ValueError("Candidate lease changed")
    if owned["phase"] != "released":
        lab.write_lease(dict(owned, phase="released", closed=now().strftime(UTC_FORMAT)), etag)



def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["plan", "build", "provision", "reconcile"])
    parser.add_argument("--config", type=Path)
    parser.add_argument("--aws", default="aws")
    parser.add_argument("--packer", default="packer")
    parser.add_argument("--os", choices=["windows", "linux"])
    parser.add_argument("--expires")
    parser.add_argument("--directory", type=Path)
    args = parser.parse_args()
    if args.action == "provision":
        plan = read(Path(os.environ["PAX_CANDIDATE_PLAN"]))
        return provision(Lab(read(Path(plan["config"])), plan["aws"]), plan)
    folder = args.directory.resolve()
    lab = Lab(read(args.config), args.aws)
    if args.action == "plan":
        folder.mkdir(parents=True, exist_ok=False)
        plan = guard(lab, args.os, args.expires)
        identity, digest, payload = recipe(args.os, plan["bucket"])
        plan.update(id=uuid.uuid4().hex, issue="PAX-1078", owner="development-image", recipe=identity,
                    payload=digest, config=str(args.config.resolve()), aws=args.aws)
        (folder / "development.zip").write_bytes(payload)
        (folder / "controller.py").write_bytes(Path(__file__).read_bytes())
        (folder / "image.pkr.hcl").write_bytes((TEMPLATE / "image.pkr.hcl").read_bytes())
        save(folder / "plan.json", plan)
        print(plan["os"], plan["ami"], "one g4dn.xlarge, encrypted gp3, zero ingress, private AMI", identity)
        return
    plan = read(folder / "plan.json")
    if args.action == "reconcile":
        return release(lab, plan)
    checked = guard(lab, plan["os"], plan["expires"])
    if any(plan[k] != v for k, v in checked.items()):
        raise ValueError("Saved plan no longer matches the live lab")
    identity, digest, payload = recipe(plan["os"], plan["bucket"])
    if (identity, digest, payload) != (plan["recipe"], plan["payload"], (folder / "development.zip").read_bytes()):
        raise ValueError("Recipe changed since review")
    prior, etag = lab.read_lease()
    if prior and prior["phase"] != "released":
        raise ValueError("The global execution lease is in use")
    lab.write_lease(dict(plan, phase="building"), etag)
    try:
        lab.aws("s3api", "put-object", "--bucket", plan["bucket"], "--expected-bucket-owner", plan["account"],
                "--key", "inputs/" + digest + "/development.zip", "--body", str(folder / "development.zip"))
        subprocess.run([args.packer, "build", "-parallel-builds=1", "-on-error=cleanup",
                        "-var", "plan=" + str(folder / "plan.json"), str(TEMPLATE)], check=True)
    finally:
        release(lab, plan)


if __name__ == "__main__":
    os.umask(0o077)
    main()
