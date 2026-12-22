# Windows and Linux GPU test sessions

The workstation holds a Git checkout, a short source patch and private operator
configuration. The 80 GiB Linux and 100 GiB Windows roots, native compiler
outputs and Cargo caches live on EBS. A session uses the existing Oregon lab.
Its current admission checks cover the pinned NVIDIA guests. See the [foundation
runbook](README.md) for access and image provisioning.

Use Python 3.11+ for the operator shell (`python3` below). Older macOS Python
3.9 cannot parse the UTC offset in the expiry function's AWS timestamp.
Use Git and the AWS CLI and Terraform versions in
[pins/toolchain.json](pins/toolchain.json). Copy
[the configuration example](examples/session.example.json) into a private
directory outside Git. Set both instance identities from the authoritative
lab state, the artifact bucket for each OS, and the paths to each lab's
backend config and last applied tfvars. Preserve the foundation approval
reference in those files. All operators must use the **same state bucket**
for the single shared execution lease. The guest role cannot write the lease.

## Approved Windows and Linux test images

Use these private EC2 development AMIs for Pax desktop changes in Oregon
(`us-west-2`). Both were qualified with NVIDIA vGPU 21.1 on a T4
(`g4dn.xlarge`). Review [task sizing](#task-sizing-and-build-concurrency)
before planning.

| Target | Promoted development AMI | Qualified desktop |
| --- | --- | --- |
| Windows Server 2022 | `ami-0911e3bc49c94cbd1` | NVIDIA 621.40, DX12/WinUI 3, connected DCV standard user with Windows App Runtime 1.8 |
| Ubuntu 24.04 | `ami-00da964cdd606a703` | NVIDIA 620.73.04, authenticated Xorg, GTK 4 |

The planner reads the exact AMI, vendor parent and recipe digest from the
[promoted image pins](pins/promoted-images.json). Each image passed two
independent first boots and the native build, input and reload checks.
Separate runtime guests rendered both test applications offline in Debug and baked
Release. The [acceptance record](https://linear.app/paxdev/issue/PAX-1078#comment-82ca12b3-b7e2-4e2c-9fe4-d3d53d033c3c)
identifies the builds and evidence.

From the repository root, set `os` to `windows` or `linux`, `private` to
an operator-owned directory and `task_directory` to a new directory under it.
Set `issue` and `owner` for the task, and `utc_deadline` to a UTC timestamp
within the next four hours. Prepare the checkout and review the source receipt
before planning. The [source preparation notes](#prepare-a-session) cover
unpublished commits and new files.

```bash
config="$private/session.local.json"
published=$(git merge-base HEAD origin/HEAD)
python3 -B scripts/native-gpu-lab/tools/session_source.py "$private/source" --repo . --upstream "$published"
task() {
    python3 -B scripts/native-gpu-lab/tools/task_instance.py \
        --config "$config" --directory "$task_directory" "$@"
}
task plan --promoted "$os" --issue "$issue" --owner "$owner" \
    --expires "$utc_deadline" --source "$private/source/source.json"
```

An existing provider mirror can be selected by adding
`--plugin-dir "$installed_providers"` to the plan command. Review
the one-instance plan, printed AMI and instance type before `task launch`. Then run
`task upload-source "$private/source"`, [stage the checkout](#stage-the-checkout-on-the-guest), and follow
[build, inspect and export](#build-inspect-and-export).
The [Windows probes](../../tests/src/native-platform-probes/windows/README.md)
need a connected DCV desktop for input. The
[Linux probes](../../tests/src/native-platform-probes/linux/README.md)
use the authenticated NVIDIA Xorg session.
Use the [task retirement procedure](#stop-park-or-retire-a-task-guest)
after exporting and verifying the evidence.

GitHub Actions runs the [Cargo native-entry matrix](../../.github/workflows/rust.yml)
on GitHub-hosted runners. Use an operator-run GPU session for rendering, desktop
input and offline package acceptance. The lab shares one execution lease across
both operating systems. For distribution checks, follow the
[clean runtime guest procedure](#verify-a-relocated-distribution-on-a-clean-runtime-guest).

### Task sizing and build concurrency

The default is `g4dn.xlarge` (4 vCPUs, 16 GiB). For a cold
[published-channel check](../RELEASING.md#published-channel-acceptance),
use a fresh promoted guest, omit `--source` and skip checkout staging.
Run the public installer and generated project as the build user.
Set Cargo jobs in each build shell, including separate SSM commands,
not in the AMI or global Cargo config.

- **Linux:** start with `export CARGO_BUILD_JOBS=3` on the default size.
  Try 4 on a comparable cold run if CPU is still available and memory and disk
  are not limiting. Two jobs used about half the CPU during 0.39.4 acceptance.
- **Windows:** the three-job baseline on the default size reached 94–99% CPU
  during Web and native builds. For the next approved sizing trial, add
  `--instance-type g4dn.2xlarge` to `task plan --promoted windows` and set
  `$env:CARGO_BUILD_JOBS = '6'`. This gives 8 vCPUs and 32 GiB with the same
  T4. Try 7 only if measurements show headroom. On the default size use 3.

Get explicit approval for the larger guest, its price and retirement before
planning. Check the current Oregon Windows rate, available G-family vCPU
quota and instance offering in the task subnet's zone. If unavailable, review
a new default-size plan. Never resize a guest in place. The single execution
lease and four-hour maximum still apply. The larger size is disposable only:
export evidence, stop and retire it. Parking, resuming, image builds, candidate
qualification and runtime-only checks stay on the original size.

For each install, Web build and native package, capture elapsed time, CPU,
available memory, paging and disk waits alongside the AMI, instance type,
job count, toolchain, version and cache state. Compare like-for-like cold
runs, including total billed runtime and cost. Keep warm rebuilds separate.
Reserve at least 15 minutes for evidence and shutdown.

## Prepare a session

Use this sequence when resuming one of the retained fallback guests.

From this directory, in an operator shell:

```bash
umask 077
cfg="$private/session.local.json"
session() { python3 tools/session.py --config "$cfg" "$@"; }
session status
published=$(git merge-base HEAD origin/HEAD)
python3 tools/session_source.py "$private/source" --repo ../.. --upstream "$published"
session prepare --os linux --issue PAX-123 --owner my-task \
  --expires "$utc_deadline" --source "$private/source/source.json" "$private/session.json"
python3 tools/plan_resume.py --config "$cfg" --plugin-dir "$installed_providers" \
  "$private/session.json" "$private/plan"
```

Set `private` to an operator-owned directory (mode 700), and `utc_deadline` to
the session's agreed absolute UTC deadline, formatted `YYYY-MM-DDTHH:MM:SSZ`.
Use a fresh output directory for each bundle or plan. `installed_providers`
can point at an earlier initialized lab's `.terraform/providers` directory,
which avoids another local copy of the large AWS provider. Without a local
mirror, omit `--plugin-dir` to let Terraform install the locked providers.

Review the staged paths and binary patch. Source includes working-tree
edits to tracked files and staged additions/deletions. Add a reviewed
untracked file with `--include checkout/relative/file`. Ignored caches stay
on their respective machines. Choose a guest-fetchable ancestor for
`--upstream` when HEAD has unpublished commits. This creates a small Git
bundle of the intervening history; **review those commits as well**.
A published HEAD only needs its patch. Each receipt records the base commit,
resulting Git tree, patch SHA-256, and any history bundle identity.

Prepare checks EC2 ownership, the global lease, the deadline and a recent
successful expiry invocation. The planner uses read-only cloud access and an
isolated local Terraform directory. Its reviewed plan must show one in-place
change to the selected guest's deadline tags. A retained instance can still
refer to a deprecated, discoverable vendor AMI. The resume lookup includes
deprecated AMIs while retaining the exact owner, AMI, name and product-code
filters. New launches use ordinary image discovery. A deregistered AMI needs
separate investigation.

## Start and stage

After reviewing the execution scope, price and `review.json`, claim the lease,
apply the saved plan under the backend state lock and start the same guest:

```bash
session claim "$private/session.json"
terraform -chdir="$private/plan/terraform/lab" apply "$private/plan/resume.tfplan"
session start "$private/session.json"
session upload-source "$private/session.json" "$private/source"
```

Use the same pinned Terraform binary, AWS profile and private plan directory
used for preview. Before applying, compare the saved plan SHA-256 with the
review receipt. An expired deadline requires a fresh plan. The conditional
S3 write grants one task ownership across both OSes. Expiry stops compute
while preserving ownership until evidence and shutdown have been reconciled.
The lease is cooperative across trusted operators. Inspect `session status`
before manual operations or Packer work. Build images only in an idle lab
using the [existing builder guard](tools/build_image.py).

### Stage the checkout on the guest

Wait for EC2 running and SSM Online. Confirm the adapter, driver, remaining
disk and session identity on every start. Through SSM, download the objects
listed by `upload-source` from its private prefix to the guest: use the
instance role with AWS CLI/Boto3 on Linux or AWS Tools for PowerShell on
Windows. Compare the helper's SHA-256 to the value printed by the operator.
Keep this input directory outside the task checkout. In Bash or Git Bash,
using the fields from the trusted local receipt:

```bash
git init task-checkout
cd task-checkout
git -c core.autocrlf=false fetch --depth=1 https://github.com/paxdotdev/pax.git "$published_commit"
# Only for an unpublished base: verify the receipt's bundle_sha256, then:
# git fetch "$inputs/commits.bundle" HEAD
git -c core.autocrlf=false switch --detach "$base"
bash "$inputs/stage-source.sh" "$base" "$tree" "$patch_sha256" "$inputs/source.patch"
```

Here `published_commit` is the upstream SHA (or the base if no upstream was
given). On Windows use a task checkout configured to support the repository's
symlinks. The staging helper verifies the patch digest and materialized Git
tree and preserves unrelated guest files and build caches. A retry of the
same delivery is safe. Subsequent reviewed patches for the same base can be
applied using the same helper. Unstaged guest edits or conflicting paths
must be reconciled first. Keep writable Cargo/npm/build caches private to
the task's development user and record the per-task dependency lockfiles.

## Build, inspect and export

The [development manifest](pins/development.json) records the audited tool
versions shared by the two retained guests and each OS's native requirements.
Run `node scripts/native-gpu-lab/guest/dev-inventory.cjs` in the build user's
environment to record selected tools, installed versions and mismatches.
A task resolving another wasm-bindgen version needs its matching CLI. Compare
the task lockfile before a web build. Record Binaryen separately when testing
optimization. A successful inventory precedes native input and packaging tests.

Use the checkout-built CLI and `examples/fixtures/native-desktop-smoke`.
A foreground Debug run observes a saved Pax edit in the same process;
rebuild and restart after Rust edits. A release packaging check needs its
own run. Follow the [native contributor loop](../../pax-docs/book/src/developer-workflow.md#native-contributor-loop).

On Linux, use the [authenticated NVIDIA Xorg setup](guest/start-linux-pilot-xorg.sh)
when appropriate and its freshly generated session environment. Run
`bash scripts/native-gpu-lab/guest/linux-session-smoke.sh "$evidence_dir"`
from the task checkout as the development user. Choose a new evidence path
outside the checkout. The probe builds the CLI and fixture, drives real
input, checks template reload, rebuilds after a Rust edit, and checks the
restarted program's execution marker. It retains timings and the dependency
lockfile on the guest. Keep two Cargo jobs on the retained pilot; use the
[cold-build settings](#task-sizing-and-build-concurrency) for fresh release
checks. Inspect free space before adding another build profile.

On the retained Ubuntu guest, set `session_root` to a new directory on EBS
for this session's desktop and evidence. Set `checkout` to the verified task
checkout. In the root SSM shell:

```bash
install -d -m 755 "$session_root" "$session_root/desktop"
install -d -o pax -g pax -m 700 "$session_root/evidence" "/run/user/$(id -u pax)"
PAX_PILOT_ROOT="$session_root/desktop" bash "$checkout/scripts/native-gpu-lab/guest/start-linux-pilot-xorg.sh"
runuser -u pax -- env session_root="$session_root" checkout="$checkout" bash -se <<'PAX'
set -o pipefail
source /home/pax/.cargo/env
export PATH="/opt/pax1062/node-v22.22.3-linux-x64/bin:$PATH"
source "$session_root"/desktop/xorg.*/session.env
export DISPLAY XAUTHORITY XDG_RUNTIME_DIR="/run/user/$(id -u)"
export CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
cd "$checkout"
bash scripts/native-gpu-lab/guest/linux-session-smoke.sh "$session_root/evidence/native"
PAX
```

The Node path belongs to this retained guest's installed toolchain. A rebuilt
image should expose its pinned Node installation on the development user's
`PATH`. The two-job Debug build above omits Rust debug symbols to conserve
EBS space. At closeout, stop the `pax-pilot-xorg` service started by this
session and remove its `Xauthority` file from `$session_root/desktop/xorg.*`.
Keep the authority file out of evidence archives.

On Windows, build via SSM using the task user's MSVC environment. Register
WinAppSDK for that user and connect DCV via the SSM tunnel immediately before
running the [interactive checks](../../tests/src/native-platform-probes/windows/README.md).
Verify foreground/input in the connected desktop. Reconnect after an idle
disconnect.

Run the [Windows session probe](guest/windows-session-smoke.ps1) from the
verified checkout in two phases. Set `$taskProof` to an unused directory
on the guest outside the checkout. The build phase uses the task's Cargo
cache and an x64 MSVC developer shell with Rust, Git Bash and Node on
`PATH`. It keeps both Debug packages so the desktop checks can run after
the cold build and Rust rebuild finish.

Check that a scheduled build actually started. Windows may accept task
registration while denying the account a batch logon (security event 4625,
logon type 4, status `0xc000015b`). For headless packaging, SSM can run the
build phase with task-private `CARGO_HOME` and `CARGO_TARGET_DIR` paths.
Record that build identity. Check the Windows App Runtime registration
again in the signed-in desktop user's context before testing input. On the
retained Server 2022 guest, even the fixture's `--prepare-drop` diagnostic
exited at the per-monitor-v2 DPI check in SSM session zero.

The interactive probe checks the console session ID and active DCV client
count before sending input. If the desktop disconnects, reconnect and rerun
the interactive phase against the saved packages. Each attempt writes a
separate evidence directory. See [Amazon DCV session inspection](https://docs.aws.amazon.com/dcv/latest/adminguide/managing-sessions-lifecycle-view.html).

```powershell
.\scripts\native-gpu-lab\guest\windows-session-smoke.ps1 -Phase Build -SessionDirectory $taskProof
# In the connected development user's desktop, with the same tool environment:
.\scripts\native-gpu-lab\guest\windows-session-smoke.ps1 -Phase Interactive -SessionDirectory $taskProof -DcvSession $sessionId
```

On Server 2022, DCV session inspection can require administrator access
even for the owner of a connected console. For a standard development user,
run the following from an administrative SSM command using a trusted copy of
the [DCV observer](guest/windows-dcv-observation.ps1). Choose a duration
within the remaining lease. Keep that command running during the input tests.

```powershell
.\windows-dcv-observation.ps1 -Session $sessionId -PublishSeconds 900
```

Add `-UseDcvObservation` to the interactive smoke command in the signed-in
desktop. The observer publishes the current DCV connection count, console
number, owner, and time under Program Files every two seconds. The probe
requires the same owner and console, a connected client, and an observation
at most ten seconds old.

Upload allowlisted logs, checks, timings, source/recipe identities, artifact
hashes and captures to the guest's private artifact bucket under
`runs/<issue>/<session-id>/`. Calculate the archive SHA-256 **on the guest**.
Checkpoint while work is in progress. Keep full archives in S3 and download
only evidence needed for inspection. Reserve at least 15 minutes for closeout.
Revoke temporary desktop access, remove session tasks/cookies, and close tunnels.

```bash
session stop "$private/session.json"
session close "$private/session.json" --access-revoked \
  --evidence-key "$evidence_key" --sha256 "$guest_sha256"
```

Stop the guest even if an export failed. The execution lease survives failed
export, ambiguous cloud requests, a stalled stop, and workstation loss.
`close` verifies stopped state again, streams the S3 archive through SHA-256
with bounded local memory and checks its version before releasing ownership.
If a start request timed out, inspect EC2/CloudTrail for that exact instance
before recovering. If startup was never submitted or the session has no
exportable evidence, the operator can record a small failure receipt in the
task's evidence prefix. Reconcile any ambiguous in-flight start and current
lease generation before manually recovering a stranded claim. Keep the
versioned history. The [retirement procedure](README.md#expiry-and-cleanup)
covers final EBS deletion after the retention decision.

## Keep installation archives in S3

Hash the completed installer archive on the guest and upload it under
`runs/<issue>/<session-id>/inputs/` with its SHA-256 in object metadata.
For archives within S3's single-copy size limit (5 GiB), an operator can
then copy the exact source version into `inputs/<sha256>/<filename>`
inside the same bucket. A server-side copy keeps the payload in AWS.

```bash
aws s3api copy-object --bucket "$bucket" --key "$input_key" \
  --copy-source "$versioned_source" --copy-source-if-match "$source_etag" \
  --if-none-match '*' --checksum-algorithm SHA256 \
  --expected-source-bucket-owner "$account" --expected-bucket-owner "$account"
aws s3api head-object --bucket "$bucket" --key "$input_key" \
  --expected-bucket-owner "$account" --checksum-mode ENABLED
```

Set `versioned_source` to the URL-encoded `bucket/key?versionId=...` copy
source, preserving the separators. Read the source ETag, length, version
and digest metadata with `head-object` before copying. Verify the destination
length and compare S3's Base64 `ChecksumSHA256` with the guest's digest
bytes. Record the verified version in the run receipt. A pre-existing
destination needs the same independent verification. An ETag or a copy
of user-supplied digest metadata alone cannot establish the full-file hash.

The retained Ubuntu 24.04.4 guest uses two archived APT transactions.
The first installed 228 packages for the native desktop. The second added
six contributor packages. The [development manifest](pins/development.json)
lists the archives in installation order, with their byte counts and SHA-256
digests. Each is in the private Linux artifact bucket at
`inputs/<sha256>/<file>`. The contributor archive includes its original
package manifest, package indexes and three signed Ubuntu InRelease files.
These inputs apply to the pinned vGPU 20.2 image. A different parent image
requires resolving and qualifying its own package transaction.

## Retention and refresh

The pilot allows one running GPU guest or builder across both OSes. Check
elapsed time against the approved per-OS allowance before each start.
The session deadline is a maximum of four hours. Stopping a guest ends
compute use and preserves its billable EBS root. Count stopped roots,
snapshots, S3 object versions, IPv4 time and logs when estimating cost.

Review an exported task instance after seven idle days. Review raw session
evidence after 30 days and promoted acceptance evidence after 90 days. If
using cache seeds, retain up to two dependency-lock identities per OS for
up to 14 days. Preserve the verified installation inputs needed to rebuild
every retained image. Retirement requires an owner decision and confirmation
of the exact instances, volumes, images, snapshot references and evidence
affected.

Review the image inputs monthly and when a driver, OS security update,
required toolchain or SDK changes. Run `session images` to see the retained
pins, their deprecation dates, and current images from the same Marketplace
publisher and product. Choose a candidate before updating pins or the
package transaction. Record the base AMI, recipe digest and
installed manifest for each candidate. Validate two independent fresh
launches, unique machine identities and removal of builder access before
requesting promotion. Keep the previous promoted image for a 30-day rollback
window. A retained-guest smoke run qualifies the contributor loop on that
guest. Fresh-launch acceptance supplies the evidence for image promotion.
On owner approval, mark the verified AMI and its root snapshot
`PaxImageStage=promoted`, update the promoted image pins and table above,
and verify a `task plan --promoted` for the affected OS. Fallback guest
retirement has its own retention review.

## Build and launch a private development image

The candidate recipe uses the exact NVIDIA vGPU 21.1 parent from
[vendor-candidates.json](pins/vendor-candidates.json), the retained lane's
subnet, its zero-ingress runtime group, and its SSM instance profile.
Packer runs one encrypted EBS builder in Oregon. The Windows recipe uses
the verified private VS layout. The Linux recipe replays the
[Ubuntu transaction for this parent](pins/ubuntu-21.1-transaction.json).
Both install the Rust and Node versions in the development manifest, the
[checksummed Wasm release archives](pins/wasm-tools.json), and the locked
splitter crate with its binary feature enabled.

Use Packer 1.16.1 with the Amazon plugin 1.8.3, the lab's Terraform provider
lock, the operator configuration described above, and a fresh private
directory for each build. Set `os` to `windows` or `linux` and choose a
deadline that leaves time for imaging and cleanup.

```bash
candidate() { python3 -B scripts/native-gpu-lab/tools/candidate.py "$@"; }
candidate plan --config "$config" --os "$os" --expires "$utc_deadline" --directory "$build"
packer validate -var "plan=$build/plan.json" scripts/native-gpu-lab/packer/candidate
candidate build --config "$config" --directory "$build" --packer "$(command -v packer)"
```

The build receipt contains the parent, network, recipe SHA-256, and payload
SHA-256. A successful build writes `packer-manifest.json` beside it. After
an interrupted build, check that its tagged builder has terminated and the
retained guests are stopped, then run `candidate reconcile --config "$config"
--directory "$build"`. Keep these receipts and the environment-private
Packer log outside the checkout.

If Packer timed out waiting for the registered AMI, inspect its provisioning
and shutdown logs. When EC2 finishes the snapshot, supply the observed AMI
ID to `task plan` with `--reconcile-image ami-...`. The planner checks the
private image against the builder session, recipe, parent and completed
encrypted root snapshot. It writes the EC2 provenance to
`ec2-image-receipt.json` in the task directory. Preserve the failed Packer log
alongside the original build plan.

The task module uses a separate state key for each launch. Its saved plan
owns one instance and its encrypted root. For a contributor run, add
`--source "$private/source/source.json"` to the plan and run
`task upload-source "$private/source"` once the guest is running. Use the
returned source prefix with the staging procedure above.

```bash
task() {
    python3 -B scripts/native-gpu-lab/tools/task_instance.py \
        --config "$config" --directory "$task_directory" "$@"
}
task plan --candidate "$build" --owner "$owner" --issue "$issue" --expires "$utc_deadline"
task launch
python3 -B scripts/native-gpu-lab/tools/check_fresh_guest.py --config "$config" --directory "$task_directory"
task stop
```

### Stop, park or retire a task guest

Inspect the instance ID from `task launch` and retain the evidence under
`runs/<issue>/<task-id>/`. Export evidence, revoke task access and close
tunnels before stopping. Run `task stop` even if export fails; it verifies
EC2 shutdown and keeps the lease. Reconcile the export before retirement.
For an approved disposable guest, including a larger Windows trial, retire
the exact stopped instance and release its lease:

```bash
task retire --instance "$instance_id" --evidence-key "$evidence_key" --sha256 "$evidence_sha256"
```

To keep a stopped `g4dn.xlarge` guest for the same task, verify its export
and park it. The receipt allows another OS lane to use the GPU. Keep the task
directory and its backend key. For a later approved session, select a new
deadline and inspect the saved in-place tag update before starting.

```bash
task park --access-revoked --evidence-key "$evidence_key" --sha256 "$evidence_sha256"
task plan-resume --expires "$new_utc_deadline"
task resume
```

To exercise the AWS expiry guard, use a parked disposable guest with a
verified export and revoked desktop access. Plan a short future deadline
and resume the same instance. Observe EC2 until it reaches `stopped` while
leaving shutdown to the schedule. Correlate the instance ID with the
`Stop requested` event in `/aws/lambda/<lab>-expiry` and verify that the
task still holds the execution lease. Record the deadline, transition times
and log event before retiring the guest. A timeout requires reconciliation
of the instance and lease.

Use a new task directory and saved plan for the independent second launch.
Pass `--previous "$first_task_directory/first-boot.json"` to the fresh-guest
check on the second launch. It verifies the new instance's machine identity,
desktop certificate, and SSH host key or Windows machine SID, then exports
the receipt. Record source identity and native results for each contributor run.
Promotion and fallback retirement remain owner decisions.

### Verify a relocated distribution on a clean runtime guest

Export the built distribution, its font lock, the matching probe and any
precompiled measurement helper under the build task's private evidence prefix.
Record the object version, byte length and SHA-256. With the operator role,
copy that exact S3 version to `inputs/<sha256>/<filename>` in the OS artifact
bucket. Record the destination version for the guest. This keeps the guest
role's read access scoped to published inputs and the transfer inside AWS.
Use a new task directory and the build plan for the OS that produced the distribution.

```bash
task plan --runtime-only --candidate "$build" --owner "$owner" --issue "$issue" --expires "$utc_deadline"
task launch
```

This plan selects the exact NVIDIA Marketplace parent in the
[vendor pins](pins/vendor-candidates.json). It uses the same execution lease,
expiry guard and encrypted task disk as a development guest. Record the
guest's image ID, driver, system fonts and development-tool inventory before
installing runtime prerequisites. Download the distribution by its recorded
object version, verify its digest and unpack it in a fresh directory.

* **Windows.** Copy the pinned Windows recipe's `inputs.json` to
  `C:\Windows\Temp\pax-lab-inputs.json`. Run
  `setup-windows.ps1 -RuntimeOnly -VendorDevelopment` and start `dcvserver`.
  Register the staged Windows App Runtime for the temporary standard user
  at desktop sign-in. Use the [WinUI font probe](../../tests/src/native-platform-probes/windows/check-native-font-sources.ps1)
  with an outbound block on each distribution executable and on the
  separate Increment control. Keep the packaged originals intact.
* **Linux.** Retrieve the S3 object version in the
  [frozen APT transaction](pins/ubuntu-21.1-transaction.json). Place
  [the runtime installer](guest/setup-linux-runtime.sh) beside
  [its package verification helper](guest/linux-pilot-packages.py) and run
  `bash setup-linux-runtime.sh vendor-candidates.json ubuntu-21.1-transaction.json "$archive" "$new_receipt_directory"`.
  It verifies the parent, driver, archive digest and signed release metadata,
  then installs the runtime subset from the reviewed transaction. Create the
  standard user `pax` with video/render access. Start
  `start-linux-pilot-xorg.sh --expected-driver "$pinned_driver"`. Run the
  [Pango font probe](../../tests/src/native-platform-probes/linux/check-native-font-sources.py)
  as that user on the authenticated NVIDIA display in a loopback-only network namespace.

Check Increment and the multi-face fixture in both Debug and Release. Export
the observed faces, font and notice hashes, executable identities, network
restrictions and machine inventory. Close desktop access, verify the export
and retire the guest using the task's ordinary stop and retirement commands.
