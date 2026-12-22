#!/usr/bin/env python3
"""Plan and launch a development or runtime-only task guest in the existing lab."""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import time
import uuid

from candidate import ROOT, check_lane_available, guard, parked_key, read, save, task_network
from plan_resume import inspect_plan
from session import Lab, deadline, now, publish_source, require_idle, UTC_FORMAT
from session_source import file_hash

DEFAULT_INSTANCE_TYPE = "g4dn.xlarge"
WINDOWS_TRIAL_TYPE = "g4dn.2xlarge"


def task_instance_type(task):
    # Older saved plans and their leases predate an explicit size.
    size = task.get("instance_type", DEFAULT_INSTANCE_TYPE)
    if size != DEFAULT_INSTANCE_TYPE and not (
            size == WINDOWS_TRIAL_TYPE and task.get("os") == "windows"
            and task.get("promoted") is True and task.get("vendor_runtime") is None):
        raise ValueError("Only --promoted windows development tasks may opt in to g4dn.2xlarge")
    return size


def plan_instance_type(args):
    if args.promoted and (args.runtime_only or args.reconcile_image):
        raise ValueError("--runtime-only and --reconcile-image apply only to --candidate plans")
    return task_instance_type(dict(instance_type=args.instance_type, os=args.promoted, promoted=bool(args.promoted)))


def terraform(directory, executable, *args, capture=False):
    env = dict(os.environ, TF_DATA_DIR=str(directory / ".terraform"), TF_IN_AUTOMATION="1", AWS_PROFILE="pax")
    with (directory / "terraform.log").open("a") as log:
        proc = subprocess.run([executable, "-chdir=" + str(directory), *args], env=env, check=True,
                              stdout=subprocess.PIPE if capture else log, stderr=log)
    return json.loads(proc.stdout) if capture else None


def inspect(tfplan, task, retiring=None):
    if tfplan.get("errored") or tfplan.get("complete") is False or tfplan.get("deferred_changes"):
        raise ValueError("Incomplete task plan")
    changes = [r for r in tfplan["resource_changes"] if r["change"]["actions"] not in (["read"], ["no-op"])]
    if len(changes) != 1 or changes[0]["address"] != "aws_instance.task":
        raise ValueError("Expected one task instance change")
    change = changes[0]["change"]
    if retiring:
        if change["actions"] != ["delete"] or change["before"]["id"] != retiring:
            raise ValueError("Retirement must remove only the specified task instance")
        return
    after = change["after"]
    if task.get("vendor_runtime") and (task.get("source") or task["ami"] != task["parent"]
            or after["tags_all"].get("PaxTaskMode") != "runtime-only"):
        raise ValueError("A runtime-only launch requires the tagged vendor parent and no checkout")
    if (change["actions"] != ["create"] or after["ami"] != task["ami"] or after["instance_type"] != task_instance_type(task)
            or after["subnet_id"] != task["subnet"] or after["vpc_security_group_ids"] != [task["group"]]
            or after["iam_instance_profile"] != task["profile"] or after["tags"]["PaxExpiresAt"] != task["expires"]
            or after["tags_all"]["PaxSession"] != task["id"] or after["metadata_options"][0]["http_tokens"] != "required"
            or not after["root_block_device"][0]["encrypted"] or not after["root_block_device"][0]["delete_on_termination"]):
        raise ValueError("Task launch differs from the reviewed image, size, network, storage or lease")


def check_network(lab, task, resuming=None):
    task_instance_type(task)
    if task.get("promoted"):
        check_lane_available(lab, task["os"], task["expires"], resuming)
        live = task_network(lab, task["os"])
        images = lab.aws("ec2", "describe-images", "--owners", live["account"], "--image-ids", task["ami"],
                         "--filters", "Name=state,Values=available", "Name=is-public,Values=false",
                         "Name=tag:PaxImageStage,Values=promoted", "Name=tag:PaxRecipeSHA256,Values=" + task["recipe"])["Images"]
        if len(images) != 1 or images[0].get("SourceImageId") != task["parent"]:
            raise ValueError("The approved image or its build provenance changed after planning")
    else:
        live = guard(lab, task["os"], task["expires"], resuming)
        if live["ami"] != task["parent"]:
            raise ValueError("Vendor parent changed after planning")
    if any(task[k] != live[k] for k in ("account", "lab", "vpc", "subnet", "group", "profile")):
        raise ValueError("The task network or instance profile changed after planning")


def recover_image(lab, build, image_id):
    """Identify an image that EC2 completed after Packer stopped waiting."""
    images = lab.aws("ec2", "describe-images", "--owners", build["account"], "--image-ids", image_id,
                     "--filters", "Name=state,Values=available", "Name=is-public,Values=false",
                     "Name=tag:PaxSession,Values=" + build["id"], "Name=tag:PaxImageStage,Values=candidate,promoted",
                     "Name=tag:PaxRecipeSHA256,Values=" + build["recipe"])["Images"]
    if len(images) != 1 or images[0].get("SourceImageId") != build["ami"]:
        raise ValueError("EC2 cannot corroborate the candidate build and its vendor parent")
    image = images[0]
    root, = (m["Ebs"] for m in image["BlockDeviceMappings"] if m["DeviceName"] == image["RootDeviceName"])
    snapshot, = lab.aws("ec2", "describe-snapshots", "--owner-ids", build["account"],
                        "--snapshot-ids", root["SnapshotId"])["Snapshots"]
    if not snapshot["Encrypted"] or snapshot["State"] != "completed":
        raise ValueError("The recovered candidate requires a completed encrypted root snapshot")
    return dict(origin="EC2", image=image_id, builder=image["SourceInstanceId"], parent=build["ami"],
                recipe=build["recipe"], session=build["id"], snapshot=root["SnapshotId"])


def candidate_task(lab, args):
    build = read(args.candidate / "plan.json")
    manifest = args.candidate / "packer-manifest.json"
    recovered = None
    if args.runtime_only:
        pin = read(ROOT / "pins/vendor-candidates.json")[build["os"]]
        if args.source or build["ami"] != pin["ami_id"]:
            raise ValueError("Runtime-only qualification requires the pinned vendor parent and no checkout")
        image_id = pin["ami_id"]
    elif args.reconcile_image:
        image_id = args.reconcile_image
        if manifest.exists() or not re.fullmatch(r"ami-[0-9a-f]{17}", image_id):
            raise ValueError("Reconciliation requires a missing Packer manifest and an exact AMI ID")
        recovered = recover_image(lab, build, image_id)
    else:
        result = read(manifest)["builds"][-1]["artifact_id"]
        if not re.fullmatch(r"us-west-2:ami-[0-9a-f]{17}", result):
            raise ValueError("Expected an Oregon AMI in the Packer receipt")
        image_id = result.split(":")[1]
    task = {k: build[k] for k in ("account", "lab", "os", "vpc", "subnet", "group", "profile", "recipe")}
    task.update(parent=build["ami"], ami=image_id)
    if args.runtime_only:
        task["vendor_runtime"] = {key: pin[key] for key in ("owner_id", "name", "product_code")}
    return task, recovered


def plan(lab, args, folder):
    size = plan_instance_type(args)
    recovered = None
    if args.promoted:
        pin = read(ROOT / "pins/promoted-images.json")[args.promoted]
        task = dict(task_network(lab, args.promoted), **pin, promoted=True)
    else:
        task, recovered = candidate_task(lab, args)
    lane = lab.config["lanes"][task["os"]]
    task.update(id=uuid.uuid4().hex, issue=args.issue, owner=args.owner, expires=args.expires, instance_type=size)
    if args.source:
        task["source"] = read(args.source)
    # Preparing the isolated saved plan consumes no GPU. Recheck the live
    # execution lease, expiry guard, and network immediately before apply.
    deadline(task["expires"], now())
    folder.mkdir(mode=0o700, parents=True, exist_ok=False)
    if recovered:
        save(folder / "ec2-image-receipt.json", recovered)
    for name in ("main.tf", ".terraform.lock.hcl"):
        shutil.copy2(ROOT / "terraform/task" / name, folder / name)
    save(folder / "task.auto.tfvars.json", {"task": task})
    key = "native-gpu-lab/tasks/" + task["id"] + "/terraform.tfstate"
    init = ["init", "-input=false", "-lockfile=readonly", "-backend-config=" + str(Path(lane["backend"]).resolve()),
            "-backend-config=key=" + key]
    if args.plugin_dir:
        init.append("-plugin-dir=" + str(args.plugin_dir.resolve()))
    terraform(folder, args.terraform, *init)
    terraform(folder, args.terraform, "plan", "-input=false", "-out=launch.tfplan")
    inspect(terraform(folder, args.terraform, "show", "-json", "launch.tfplan", capture=True), task)
    save(folder / "review.json", {"backend_key": key, "sha256": file_hash(folder / "launch.tfplan"),
                                  "task_sha256": file_hash(folder / "task.auto.tfvars.json")})
    print(task["id"], task["ami"], size, "1 create, 0 updates, 0 removals")


def owned(lab, task):
    lease, etag = lab.read_lease()
    if not lease or any(lease.get(k) != v for k, v in task.items()):
        raise ValueError("This task does not own the active execution lease")
    return lease, etag


def identity(lab, task, instance):
    size = task_instance_type(task)
    raw = lab.aws("ec2", "describe-instances", "--instance-ids", instance)["Reservations"][0]["Instances"][0]
    tags = {t["Key"]: t["Value"] for t in raw["Tags"]}
    if (tags.get("PaxSession"), tags.get("PaxPurpose"), tags.get("PaxGpuLab"), raw["ImageId"], raw["InstanceType"]) != (
            task["id"], "development-task", task["lab"], task["ami"], size):
        raise ValueError("Refusing to operate on an instance outside this task")
    return raw["State"]["Name"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--config", type=Path, required=True)
    parser.add_argument("--aws", default="aws")
    parser.add_argument("--terraform", default="terraform")
    parser.add_argument("--directory", type=Path, required=True)
    commands = parser.add_subparsers(dest="action", required=True)
    create = commands.add_parser("plan")
    image = create.add_mutually_exclusive_group(required=True)
    image.add_argument("--promoted", choices=("windows", "linux"), help="Use the approved private AMI for this OS")
    image.add_argument("--candidate", type=Path, help="Use the build directory of an image under qualification")
    image_mode = create.add_mutually_exclusive_group()
    image_mode.add_argument("--runtime-only", action="store_true",
                            help="Launch the exact NVIDIA vendor parent to check prebuilt packages without a checkout")
    image_mode.add_argument("--reconcile-image", help="Recover the exact EC2 image after a Packer image-wait timeout")
    create.add_argument("--instance-type", choices=(DEFAULT_INSTANCE_TYPE, WINDOWS_TRIAL_TYPE), default=DEFAULT_INSTANCE_TYPE,
                        help="Default: g4dn.xlarge. Use g4dn.2xlarge only for approved disposable --promoted windows trials.")
    create.add_argument("--expires", required=True)
    create.add_argument("--issue", required=True)
    create.add_argument("--owner", required=True)
    create.add_argument("--plugin-dir", type=Path)
    create.add_argument("--source", type=Path, help="Checkout source.json for a contributor task")
    commands.add_parser("launch")
    commands.add_parser("stop")
    park = commands.add_parser("park")
    park.add_argument("--access-revoked", action="store_true", required=True)
    park.add_argument("--evidence-key", required=True)
    park.add_argument("--sha256", required=True)
    resume = commands.add_parser("plan-resume")
    resume.add_argument("--expires", required=True)
    commands.add_parser("resume")
    upload = commands.add_parser("upload-source")
    upload.add_argument("bundle", type=Path)
    retire = commands.add_parser("retire")
    retire.add_argument("--instance", required=True)
    retire.add_argument("--evidence-key", required=True)
    retire.add_argument("--sha256", required=True)
    args = parser.parse_args()
    folder = args.directory.resolve()
    if folder.is_relative_to(ROOT.parents[1]):
        raise ValueError("Store private task plans outside the checkout")
    if args.action == "plan":
        # Reject unsupported requests before Lab checks the AWS account.
        try:
            plan_instance_type(args)
        except ValueError as error:
            parser.error(str(error))
        return plan(Lab(read(args.config), args.aws), args, folder)
    task = read(folder / "task.auto.tfvars.json")["task"]
    size = task_instance_type(task)
    if size != DEFAULT_INSTANCE_TYPE and args.action in ("park", "plan-resume", "resume"):
        parser.error("A g4dn.2xlarge trial cannot be parked or resumed; export evidence, stop and retire it")
    lab = Lab(read(args.config), args.aws)
    if args.action in ("plan-resume", "resume"):
        instance = terraform(folder, args.terraform, "output", "-json", "machine_id", capture=True)
        if identity(lab, task, instance) != "stopped":
            raise ValueError("The retained task guest must be stopped before resume")
        parked, _ = lab.read_lease(parked_key(instance))
        if not parked or parked["id"] != task["id"] or parked["instance"] != instance or not parked["access_revoked"]:
            raise ValueError("Resume requires this task's verified parking receipt")
        if args.action == "plan-resume":
            updated = dict(task, expires=args.expires)
            check_network(lab, updated, resuming=instance)
            save(folder / "resume.tfvars.json", {"task": updated})
            terraform(folder, args.terraform, "plan", "-input=false", "-var-file=resume.tfvars.json", "-out=resume.tfplan")
            changes = inspect_plan(terraform(folder, args.terraform, "show", "-json", "resume.tfplan", capture=True),
                                   dict(updated, instance=instance), address="aws_instance.task")
            save(folder / "resume-review.json", dict(changes, sha256=file_hash(folder / "resume.tfplan")))
            print(instance, "in-place deadline update", args.expires)
            return
        updated = read(folder / "resume.tfvars.json")["task"]
        if (updated != dict(task, expires=updated["expires"])
                or file_hash(folder / "resume.tfplan") != read(folder / "resume-review.json")["sha256"]):
            raise ValueError("The reviewed resume inputs changed")
        check_network(lab, updated, resuming=instance)
        prior, etag = lab.read_lease()
        if not prior or prior["phase"] != "released":
            raise ValueError("GPU execution lease in use")
        lab.write_lease(dict(updated, phase="resuming", instance=instance), etag)
        # An interrupted apply/start leaves the new lease held for reconciliation.
        terraform(folder, args.terraform, "apply", "-input=false", "resume.tfplan")
        save(folder / "task.auto.tfvars.json", {"task": updated})
        observed = lab.instances()[instance]
        if observed["state"] != "stopped" or observed["expires"] != updated["expires"]:
            raise ValueError("EC2 state or deadline differed after the resume apply")
        deadline(updated["expires"], now())
        lab.aws("ec2", "start-instances", "--instance-ids", instance)
        _, etag = owned(lab, updated)
        lab.write_lease(dict(updated, phase="started", instance=instance), etag)
        print(instance)
        return
    if args.action == "launch":
        check_network(lab, task)
        review = read(folder / "review.json")
        if (file_hash(folder / "launch.tfplan") != review["sha256"]
                or file_hash(folder / "task.auto.tfvars.json") != review.get("task_sha256")):
            raise ValueError("Saved task plan changed")
        lease, etag = lab.read_lease()
        if lease and lease["phase"] != "released":
            raise ValueError("GPU execution lease in use")
        lab.write_lease(dict(task, phase="launching"), etag)
        # A partial apply retains the lease. Recover the exact task from this isolated state.
        terraform(folder, args.terraform, "apply", "-input=false", "launch.tfplan")
        instance = terraform(folder, args.terraform, "output", "-json", "machine_id", capture=True)
        identity(lab, task, instance)
        _, etag = owned(lab, task)
        lab.write_lease(dict(task, phase="started", instance=instance), etag)
        print(instance)
        return
    instance = terraform(folder, args.terraform, "output", "-json", "machine_id", capture=True)
    state = identity(lab, task, instance)
    if args.action == "retire":
        if args.instance != instance or state != "stopped":
            raise ValueError("Retire requires the exact stopped task instance ID")
        prior, etag = lab.read_lease()
        if prior and prior["phase"] == "released":
            parked, _ = lab.read_lease(parked_key(instance))
            if not parked or parked["id"] != task["id"] or not parked["access_revoked"]:
                raise ValueError("Retirement of a parked task requires its verified parking receipt")
            require_idle(lab.instances())
            lab.write_lease(dict(task, phase="retiring", instance=instance), etag)
    lease, etag = owned(lab, task)
    if args.action == "upload-source":
        deadline(task["expires"], now())
        if state != "running" or lease["phase"] != "started" or not task.get("source"):
            raise ValueError("Source staging requires the running task and a planned source receipt")
        print(json.dumps(publish_source(lab, task, args.bundle), indent=2))
        return
    if args.action == "stop":
        if state in ("running", "pending"):
            lab.aws("ec2", "stop-instances", "--instance-ids", instance)
        lab.aws("ec2", "wait", "instance-stopped", "--instance-ids", instance)
        print(instance, identity(lab, task, instance))
        return
    if args.action == "park":
        if state != "stopped":
            raise ValueError("Stop and verify the task guest before parking")
        require_idle(lab.instances())
        evidence = lab.verify_evidence(task, args.evidence_key, args.sha256)
        closed = dict(lease, phase="released", closed=now().strftime(UTC_FORMAT),
                      evidence=evidence, access_revoked=True)
        key = parked_key(instance)
        _, receipt_etag = lab.read_lease(key)
        lab.write_lease(closed, receipt_etag, key)
        lab.write_lease(closed, etag)
        print(instance, "parked, export verified and execution lease released")
        return
    evidence = lab.verify_evidence(task, args.evidence_key, args.sha256)
    raw = lab.aws("ec2", "describe-instances", "--instance-ids", instance)["Reservations"][0]["Instances"][0]
    root, = [disk["Ebs"] for disk in raw["BlockDeviceMappings"] if disk["DeviceName"] == raw["RootDeviceName"]]
    if not root["DeleteOnTermination"]:
        raise ValueError("Task root is no longer set to delete on termination")
    terraform(folder, args.terraform, "plan", "-destroy", "-input=false", "-out=retire.tfplan")
    inspect(terraform(folder, args.terraform, "show", "-json", "retire.tfplan", capture=True), task, retiring=instance)
    terraform(folder, args.terraform, "apply", "-input=false", "retire.tfplan")
    lab.aws("ec2", "wait", "instance-terminated", "--instance-ids", instance)
    for _ in range(60):
        volumes = lab.aws("ec2", "describe-volumes", "--filters", "Name=volume-id,Values=" + root["VolumeId"])
        if not volumes["Volumes"]:
            break
        time.sleep(3)
    else:
        raise ValueError("The task root still exists after instance termination")
    require_idle(lab.instances())
    _, etag = owned(lab, task)
    lab.write_lease(dict(lease, phase="released", closed=now().strftime(UTC_FORMAT), evidence=evidence), etag)
    print(instance, "terminated, root deleted, export verified and lease released")


if __name__ == "__main__":
    os.umask(0o077)
    main()
