import copy
import hashlib
from concurrent.futures import ThreadPoolExecutor
from datetime import timedelta
from pathlib import Path
import subprocess
import tempfile
from threading import Barrier, Lock
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from plan_resume import inspect_plan
from candidate import parked_inventory
from session import Lab, UTC_FORMAT, claim, close, image_inventory, now, start
from session_source import pack
from task_instance import check_network, identity, inspect, main as task_cli, plan as plan_task, recover_image

STAGE = Path(__file__).resolve().parents[1] / "guest/stage-source.sh"


class ImageTests(unittest.TestCase):
    def test_promoted_launch_checks_the_qualified_image_independently_of_vendor_discovery(self):
        lab = Mock()
        network = dict(account="owner", os="windows", lab="lab", vpc="vpc", subnet="subnet", group="sg", profile="profile")
        task = dict(network, ami="qualified-image", parent="qualified-parent", recipe="recipe", promoted=True, expires="deadline")
        with patch("task_instance.check_lane_available") as available, patch("task_instance.task_network", return_value=network):
            lab.aws.return_value = {"Images": [{"SourceImageId": "qualified-parent"}]}
            check_network(lab, task)
            available.assert_called_once_with(lab, "windows", "deadline", None)
            filters = lab.aws.call_args.args
            for value in ("owner", "qualified-image", "Name=tag:PaxImageStage,Values=promoted", "Name=is-public,Values=false",
                          "Name=tag:PaxRecipeSHA256,Values=recipe"):
                self.assertIn(value, filters)
            for images in ([], [{"SourceImageId": "other"}]):
                lab.aws.return_value = {"Images": images}
                with self.subTest(images=images), self.assertRaisesRegex(ValueError, "provenance"):
                    check_network(lab, task)

    def test_runtime_only_rejects_checkout_and_unpinned_parent_before_planning(self):
        with tempfile.TemporaryDirectory() as directory:
            candidate = Path(directory)
            folder = candidate / "new-task"
            lab = Mock(config={"lanes": {"linux": {}}})
            args = SimpleNamespace(candidate=candidate, promoted=None, runtime_only=True, source=None,
                                   instance_type="g4dn.xlarge")
            vendor = {"linux": {"ami_id": "reviewed"}}
            for parent, source in [("other", None), ("reviewed", Path("source.json"))]:
                args.source = source
                with self.subTest(parent=parent, source=source), patch("task_instance.read",
                        side_effect=[{"os": "linux", "ami": parent}, vendor]), self.assertRaisesRegex(
                            ValueError, "pinned vendor parent and no checkout"):
                    plan_task(lab, args, folder)
                self.assertFalse(folder.exists())

    def test_wait_timeout_recovery_verifies_parent_and_finished_encrypted_root(self):
        build = dict(account="owner", ami="parent", id="build", recipe="hash")
        image = dict(SourceImageId="parent", SourceInstanceId="builder", RootDeviceName="/dev/sda1",
                     BlockDeviceMappings=[{"DeviceName": "/dev/sda1", "Ebs": {"SnapshotId": "root"}}])
        def verify(parent, state, encrypted):
            lab = Mock()
            lab.aws.side_effect = [{"Images": [dict(image, SourceImageId=parent)]},
                                   {"Snapshots": [{"Encrypted": encrypted, "State": state}]}]
            result = recover_image(lab, build, "candidate")
            filters = lab.aws.call_args_list[0].args
            for value in ("owner", "candidate", "Name=is-public,Values=false", "Name=tag:PaxSession,Values=build",
                          "Name=tag:PaxRecipeSHA256,Values=hash"):
                self.assertIn(value, filters)
            return result
        self.assertEqual(verify("parent", "completed", True)["snapshot"], "root")
        for invalid in [("other", "completed", True), ("parent", "pending", True), ("parent", "completed", False)]:
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                verify(*invalid)

    def test_deprecated_pin_does_not_enter_fresh_discovery(self):
        pin = {"ami_id": "old", "owner_id": "vendor", "name": "driver-1", "product_code": "same-product",
               "architecture": "x86_64"}
        def aws(*args):
            self.assertIn("Name=product-code,Values=same-product", args)
            self.assertIn("vendor", args)
            if "--include-deprecated" in args:
                self.assertIn("old", args)
                self.assertIn("Name=name,Values=driver-1", args)
                return {"Images": [{"ImageId": "old", "Name": "driver-1", "CreationDate": "2025",
                                    "DeprecationTime": "2026"}]}
            self.assertNotIn("--image-ids", args)
            return {"Images": [{"ImageId": "new", "Name": "driver-2", "CreationDate": "2026"}]}
        lab = SimpleNamespace(aws=aws, config={"lanes": {"linux": {"ami": "old"}}})
        images = image_inventory(lab, {"linux": pin})["linux"]
        self.assertEqual(images["retained"][0]["deprecates"], "2026")
        self.assertEqual([x["ami"] for x in images["fresh_candidates"]], ["new"])
        lab.config["lanes"]["linux"]["ami"] = "different"
        with self.assertRaises(ValueError):
            image_inventory(lab, {"linux": pin})


class TaskSizingTests(unittest.TestCase):
    def setUp(self):
        self.legacy = dict(os="windows", promoted=True, ami="ami", id="session", lab="lab",
                           subnet="subnet", group="sg", profile="profile", expires="deadline")
        self.trial = dict(self.legacy, instance_type="g4dn.2xlarge")

    def cli(self, *args):
        with tempfile.TemporaryDirectory() as directory, patch("sys.argv", [
                "task_instance.py", "--config", "config.json", "--directory", directory, *args]):
            task_cli()

    def assert_rejected_before_connecting(self, *args):
        with self.subTest(args=args), patch("task_instance.Lab") as lab, patch("sys.stderr"):
            with self.assertRaises(SystemExit) as exc:
                self.cli(*args)
            self.assertEqual(exc.exception.code, 2)
            lab.assert_not_called()

    def test_cli_requires_explicit_windows_opt_in_before_connecting(self):
        plan = ["plan", "--issue", "offline", "--owner", "test", "--expires", "deadline"]
        larger = ["--instance-type", "g4dn.2xlarge"]
        with patch("task_instance.Lab"), patch("task_instance.read"), patch("task_instance.plan") as run:
            for os in ("linux", "windows"):
                self.cli(*plan, "--promoted", os)
                self.assertEqual(run.call_args.args[1].instance_type, "g4dn.xlarge")
            self.cli(*plan, "--promoted", "windows", *larger)
            self.assertEqual(run.call_args.args[1].instance_type, "g4dn.2xlarge")
        for flags in [["--promoted", "linux"], ["--candidate", "build"],
                      ["--candidate", "build", "--runtime-only"], ["--promoted", "windows", "--runtime-only"]]:
            self.assert_rejected_before_connecting(*plan, *flags, *larger)

    def test_trial_guests_cannot_be_parked_or_resumed(self):
        with patch("task_instance.read", return_value={"task": self.trial}):
            self.assert_rejected_before_connecting("park", "--access-revoked", "--evidence-key", "key", "--sha256", "hash")
            self.assert_rejected_before_connecting("plan-resume", "--expires", "deadline")
            self.assert_rejected_before_connecting("resume")

    def test_launch_requires_an_approved_size_and_exact_task_match(self):
        def check(task, size):
            after = dict(ami="ami", instance_type=size, subnet_id="subnet", vpc_security_group_ids=["sg"],
                         iam_instance_profile="profile", tags={"PaxExpiresAt": "deadline"},
                         tags_all={"PaxSession": "session"}, metadata_options=[{"http_tokens": "required"}],
                         root_block_device=[{"encrypted": True, "delete_on_termination": True}])
            change = {"address": "aws_instance.task", "change": {"actions": ["create"], "after": after}}
            inspect({"resource_changes": [change]}, task)

        check(self.legacy, "g4dn.xlarge")
        check(dict(self.legacy, os="linux"), "g4dn.xlarge")
        check(self.trial, "g4dn.2xlarge")
        for task, size in [(self.legacy, "g4dn.2xlarge"), (self.trial, "g4dn.xlarge"),
                           (dict(self.trial, os="linux"), "g4dn.2xlarge"),
                           (dict(self.trial, promoted=False), "g4dn.2xlarge"),
                           (dict(self.trial, instance_type="g4dn.4xlarge"), "g4dn.4xlarge")]:
            with self.subTest(task=task, size=size), self.assertRaises(ValueError):
                check(task, size)

    def test_live_guest_must_match_both_image_and_size(self):
        tags = {"PaxSession": "session", "PaxPurpose": "development-task", "PaxGpuLab": "lab"}
        guest = dict(ImageId="ami", InstanceType="g4dn.2xlarge", State={"Name": "running"},
                     Tags=[{"Key": k, "Value": v} for k, v in tags.items()])
        lab = Mock()
        lab.aws.return_value = {"Reservations": [{"Instances": [guest]}]}
        self.assertEqual(identity(lab, self.trial, "i-test"), "running")
        with self.assertRaises(ValueError):
            identity(lab, self.legacy, "i-test")
        with patch.dict(guest, ImageId="other"), self.assertRaises(ValueError):
            identity(lab, self.trial, "i-test")
        with patch.dict(guest, InstanceType="g4dn.xlarge"):
            self.assertEqual(identity(lab, self.legacy, "i-test"), "running")


class SourceTests(unittest.TestCase):
    def test_roundtrip_updates_in_a_separate_checkout(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            repo, guest = root / "repo", root / "guest"

            def git(repo, *args):
                return subprocess.check_output(["git", "-C", repo, *args], stderr=subprocess.PIPE)

            repo.mkdir()
            git(repo, "init", "-q")
            (repo / ".gitignore").write_text("target\n")
            (repo / "file").write_text("old\n")
            (repo / "gone").write_text("remove me\n")
            git(repo, "add", ".")
            git(repo, "-c", "user.name=Test", "-c", "user.email=t@example.org", "commit", "-qm", "base")
            subprocess.run(["git", "clone", "-q", "--local", repo, guest], check=True)
            git(guest, "switch", "-q", "--detach")
            (repo / "file").write_text("new\n")
            (repo / "gone").unlink()
            (repo / "extra file").write_bytes(b"\x00\x01\xff")
            (repo / "private").write_text("excluded")
            git(repo, "add", "file")
            before = git(repo, "diff", "--cached")
            first = pack(repo, root / "first", ["extra file"])
            self.assertEqual(before, git(repo, "diff", "--cached"))

            def stage(receipt, path, success=True):
                result = subprocess.run(["bash", STAGE, receipt["base"], receipt["tree"], receipt["patch_sha256"],
                                         root / path / "source.patch"], cwd=guest, capture_output=True)
                self.assertEqual(result.returncode == 0, success, result.stderr)
            # Guest-side edits survive a failed delivery, including an untracked collision.
            (guest / "extra file").write_text("guest only")
            stage(first, "first", False)
            self.assertEqual((guest / "extra file").read_text(), "guest only")
            (guest / "extra file").unlink()
            stage(dict(first, patch_sha256="0" * 64), "first", False)
            stage(dict(first, tree="1" * 40), "first", False)
            self.assertEqual((guest / "file").read_text(), "old\n")
            stage(first, "first")
            stage(first, "first")
            self.assertFalse((guest / "private").exists())
            self.assertFalse((guest / "gone").exists())
            self.assertEqual((guest / "extra file").read_bytes(), b"\x00\x01\xff")
            (guest / "target").write_text("cache")
            (repo / "file").write_text("updated again")
            second = pack(repo, root / "second", [])
            (guest / "file").write_text("guest edit")
            stage(second, "second", False)
            self.assertEqual((guest / "file").read_text(), "guest edit")
            git(guest, "restore", "--worktree", "file")
            stage(second, "second")
            self.assertEqual((guest / "file").read_text(), "updated again")
            self.assertFalse((guest / "extra file").exists())
            self.assertEqual((guest / "target").read_text(), "cache")

            # A local release commit may not be fetchable on either guest.
            published = first["base"]
            git(repo, "-c", "user.name=Test", "-c", "user.email=t@example.org", "commit", "-qm", "unpublished")
            third = pack(repo, root / "third", [], published)
            self.assertEqual(third["upstream"], published)
            git(guest, "fetch", root / "third" / "commits.bundle", "HEAD")
            self.assertEqual(git(guest, "rev-parse", "FETCH_HEAD").decode().strip(), third["base"])



class LeaseStore:
    """The S3 conditional-write contract, shared by two competing operators."""

    def __init__(self):
        self.config = {"account_id": "test", "state_bucket": "shared", "lanes": {}}
        self.inventory = {}
        for os in ["linux", "windows"]:
            self.config["lanes"][os] = {"instance": os, "ami": "ami", "lab": os}
            self.inventory[os] = {"state": "stopped", "lab": os, "ami": "ami", "os": os, "type": "g4dn.xlarge",
                                  "expires": "2000-01-01T00:00:00Z"}
        self.value = None
        self.etag = None
        self.mutex = Lock()
        self.barrier = None

    def read_lease(self):
        with self.mutex:
            value = copy.deepcopy(self.value), self.etag
        if self.barrier:
            self.barrier.wait(timeout=5)
        return value

    def write_lease(self, record, etag):
        with self.mutex:
            if etag != self.etag:
                raise ValueError("precondition failed")
            self.value = copy.deepcopy(record)
            self.etag = str(int(self.etag or 0) + 1)

    def instances(self):
        return self.inventory

    def aws(self, *args):
        raise AssertionError(f"Unexpected call {args}")

    def verify_evidence(self, session, key, digest):
        raise ValueError("Evidence bytes or S3 object version changed")


def session(os):
    return {"os": os, "id": os, "owner": os, "issue": "PAX-test", "instance": os, "ami": "ami",
            "account": "test", "state_bucket": "shared", "expires": (now() + timedelta(hours=1)).strftime(UTC_FORMAT)}


class LeaseTests(unittest.TestCase):
    def test_only_exported_stopped_task_disks_can_share_the_fallback_inventory(self):
        lab = LeaseStore()
        extra = dict(lab.inventory["linux"], purpose="development-task", session="abc",
                     recipe="recipe", ami="candidate")
        lab.inventory["new"] = extra
        receipt = {"instance": "new", "id": "abc", "recipe": "recipe", "ami": "candidate",
                   "access_revoked": True, "evidence": {"version": "verified"}}
        with patch.object(lab, "read_lease", return_value=(receipt, "etag")):
            self.assertEqual(parked_inventory(lab), {"linux": "new"})
            for field, value in [("state", "running"), ("session", "unknown"), ("purpose", "image-build")]:
                with self.subTest(field=field), patch.dict(extra, {field: value}), self.assertRaises(ValueError):
                    parked_inventory(lab)
            with patch.dict(lab.inventory, {"second": dict(extra)}), self.assertRaises(ValueError):
                parked_inventory(lab)
            with patch.dict(receipt, access_revoked=False), self.assertRaises(ValueError):
                parked_inventory(lab)

    @patch("session.check_expiry")
    def test_two_os_claims_have_exactly_one_winner(self, _):
        lab = LeaseStore()
        lab.barrier = Barrier(2)
        with ThreadPoolExecutor(2) as pool:
            jobs = [pool.submit(claim, lab, session(os)) for os in lab.inventory]
        self.assertEqual(sum(f.exception() is None for f in jobs), 1)
        self.assertEqual(str(next(f.exception() for f in jobs if f.exception())), "precondition failed")

    @patch("session.check_expiry")
    def test_expired_and_missing_deadline_cannot_start(self, _):
        lab = LeaseStore()
        item = session("windows")
        with self.assertRaisesRegex(ValueError, "deadline"):
            claim(lab, dict(item, expires="2000-01-01T00:00:00Z"))
        claim(lab, item)
        with self.assertRaisesRegex(ValueError, "deadline"):
            start(lab, item)
        self.assertEqual(lab.value["phase"], "claimed")

    def test_unverified_export_or_shutdown_retains_lease(self):
        lab = LeaseStore()
        item = session("linux")
        lab.value = dict(item, phase="stopped")
        options = SimpleNamespace(access_revoked=True, evidence_key="key", sha256="bad")
        lab.inventory["linux"]["state"] = "stopping"
        with self.assertRaisesRegex(ValueError, "stopping"):
            close(lab, item, options)
        lab.inventory["linux"]["state"] = "stopped"
        with self.assertRaisesRegex(ValueError, "Evidence"):
            close(lab, item, options)
        self.assertEqual(lab.value["phase"], "stopped")


class EvidenceTests(unittest.TestCase):
    def test_hash_and_version_match_the_guest_receipt(self):
        # Exercise the actual streaming verifier with an object larger than
        # its buffer. A bad digest or replaced object must prevent release.
        with tempfile.TemporaryDirectory() as tmp:
            cli = Path(tmp) / "s3-copy"
            cli.write_text("#!/usr/bin/env python3\nimport sys\nsys.stdout.buffer.write(b'x' * 1500000)\n")
            cli.chmod(0o700)
            lab = Lab.__new__(Lab)
            lab.cli = [str(cli)]
            lab.config = {"account_id": "test", "lanes": {"linux": {"artifact_bucket": "bucket"}}}
            item = session("linux")
            key = "runs/PAX-test/linux/evidence.tgz"
            digest = hashlib.sha256(b"x" * 1500000).hexdigest()
            with patch.object(lab, "aws", return_value={"VersionId": "v1"}):
                self.assertEqual(lab.verify_evidence(item, key, digest)["version"], "v1")
                with self.assertRaisesRegex(ValueError, "Evidence bytes"):
                    lab.verify_evidence(item, key, "0" * 64)
            with patch.object(lab, "aws", side_effect=[{"VersionId": "v1"}, {"VersionId": "v2"}]):
                with self.assertRaisesRegex(ValueError, "S3 object version"):
                    lab.verify_evidence(item, key, digest)


class PlanTests(unittest.TestCase):
    def test_replacement_hidden_unknown_and_unrelated_changes_are_rejected(self):
        item = session("linux")
        before = {"id": "linux", "ami": "ami", "tags": {"PaxExpiresAt": "old"}, "tags_all": {"PaxExpiresAt": "old"}}
        after = copy.deepcopy(before)
        for k in ("tags", "tags_all"):
            after[k]["PaxExpiresAt"] = item["expires"]
        change = {"actions": ["update"], "before": before, "after": after}
        plan = {"resource_changes": [{"address": "aws_instance.machine[0]", "change": change}]}
        self.assertEqual(inspect_plan(plan, item)["change"], 1)
        for override in [{"actions": ["delete", "create"]}, {"after": dict(after, ami="other")},
                         {"after_unknown": {"root_block_device": [{"volume_size": True}]}}]:
            with self.subTest(override=override), self.assertRaises(ValueError):
                inspect_plan({"resource_changes": [dict(plan["resource_changes"][0], change=dict(change, **override))]}, item)
