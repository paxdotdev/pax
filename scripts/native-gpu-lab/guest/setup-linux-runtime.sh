#!/usr/bin/env bash
# Install only the desktop libraries used by relocated Linux distributions.
set -euo pipefail
if [[ $# -ne 4 ]]; then
    echo 'Usage: setup-linux-runtime.sh VENDOR-PINS TRANSACTION-PIN ARCHIVE NEW-RECEIPT-DIR' >&2
    exit 2
fi
pins=$1
transaction=$2
archive=$3
receipt=$4
helper=$(dirname "$0")/linux-pilot-packages.py
[[ $EUID -eq 0 && $(uname -m) == x86_64 && $(cat /sys/class/dmi/id/sys_vendor) == 'Amazon EC2' ]]
source /etc/os-release
[[ $ID == ubuntu && $VERSION_ID == 24.04 ]]
mkdir -m 755 "$receipt"
python3 - "$pins" "$transaction" "$archive" "$receipt" <<'PY'
import hashlib, json, pathlib, subprocess, sys, urllib.request
pins, transaction, archive, receipt = map(pathlib.Path, sys.argv[1:])
vendor = json.loads(pins.read_bytes())["linux"]
pin = json.loads(transaction.read_bytes())
base = "http://169.254.169.254/latest/"
token_request = urllib.request.Request(base + "api/token", method="PUT", headers={"X-aws-ec2-metadata-token-ttl-seconds": "60"})
token = urllib.request.urlopen(token_request, timeout=5).read().decode()
request = urllib.request.Request(base + "dynamic/instance-identity/document", headers={"X-aws-ec2-metadata-token": token})
identity = json.load(urllib.request.urlopen(request, timeout=5))
driver = subprocess.check_output(["nvidia-smi", "--query-gpu=driver_version", "--format=csv,noheader"], text=True).strip()
if identity["imageId"] != vendor["ami_id"] or pin["ami"] != identity["imageId"] or driver != vendor["driver"]:
    raise ValueError("Unexpected runtime image or vendor driver")
with archive.open("rb") as stream:
    if archive.stat().st_size != pin["bytes"] or hashlib.file_digest(stream, "sha256").hexdigest() != pin["sha256"]:
        raise ValueError("Frozen APT input does not match the pin")
(receipt / "instance.json").write_text(json.dumps(identity, indent=2) + "\n")
PY
cloud-init status --wait
export LC_ALL=C DEBIAN_FRONTEND=noninteractive NEEDRESTART_MODE=l
uname -r > "$receipt/kernel.before"
nvidia-smi --query-gpu=name,uuid,pci.bus_id,driver_version --format=csv,noheader > "$receipt/gpu.before"
python3 "$helper" restore "$archive" "$receipt"
install -d "$receipt/lists/partial" "$receipt/cache/archives/partial"
options=(-o "Dir::Etc::sourcelist=$receipt/ubuntu.sources" -o Dir::Etc::sourceparts=-
    -o "Dir::State::lists=$receipt/lists" -o "Dir::Cache=$receipt/cache"
    -o Dir::Cache::pkgcache= -o Dir::Cache::srcpkgcache=)
packages=(libgtk-4-1 libepoxy0 libjson-glib-1.0-0 fontconfig libpangoft2-1.0-0
    libvulkan1 libegl1 libgl1 xserver-xorg-core xauth x11-utils mesa-utils dbus-x11 fonts-dejavu-core)
apt-get "${options[@]}" --simulate --no-install-recommends --no-remove install "${packages[@]}" > "$receipt/runtime-plan.txt"
python3 "$helper" plan "$receipt/runtime-plan.txt" "$receipt/runtime-transaction.json" > "$receipt/runtime-packages.txt"
python3 - "$receipt" <<'PY'
import json, pathlib, sys
receipt = pathlib.Path(sys.argv[1])
def changes(name):
    return json.loads((receipt / name).read_bytes())["changes"]
frozen = changes("frozen-transaction.json")
for row in changes("runtime-transaction.json"):
    if row not in frozen:
        raise ValueError(f"Runtime package change absent from reviewed transaction: {row}")
PY
mapfile -t exact < "$receipt/runtime-packages.txt"
if [[ ${#exact[@]} -gt 0 ]]; then
    apt-get "${options[@]}" --no-download --no-install-recommends --no-remove -y install "${exact[@]}"
fi
uname -r | cmp "$receipt/kernel.before" -
nvidia-smi --query-gpu=name,uuid,pci.bus_id,driver_version --format=csv,noheader | cmp "$receipt/gpu.before" -
