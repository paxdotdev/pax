#!/usr/bin/env bash
# Runs only on the fresh vendor builder through its normal SSM instance role.
set -euo pipefail
source_dir=$(cd "$(dirname "$0")" && pwd)
root=/opt/pax-lab
install -d -m 755 "$root" "$root/downloads"
export source_dir root
python3 - <<'PY'
import os,json,pathlib,subprocess
d=pathlib.Path(os.environ['source_dir']); out=pathlib.Path(os.environ['root'])/'downloads'
inputs=json.loads((d/'inputs.json').read_text());recipe=json.loads((d/'development.json').read_text())
for name,item in [('rustup-init',inputs['artifacts']['rustup']),('dcv',inputs['artifacts']['dcv']),('node',dict(uri=recipe['linux']['node_archive'],sha256=recipe['linux']['node_sha256']))]:
 path=out/name
 subprocess.run(['curl','-fsSL','--proto','=https','--proto-redir','=https','--retry','2','-o',path,item['uri']],check=True)
 import hashlib
 with path.open('rb') as f: assert hashlib.file_digest(f,'sha256').hexdigest()==item['sha256']
PY
tar -xzf "$root/downloads/dcv" --directory "$root/downloads" --no-same-owner
packages=("$root"/downloads/*/nice-dcv-server_*_amd64.ubuntu2404.deb)
[[ ${#packages[@]} == 1 && -f ${packages[0]} ]]
# Install the pinned server separately; its distribution dependencies enter the
# same APT simulation and archive as the GPU desktop and compiler prerequisites.
dpkg-deb -f "${packages[0]}" Depends | python3 -c '
import re,sys
for group in sys.stdin.read().strip().split(","):
 name=group.split("|")[0].strip().split()[0].split(":")[0]
 if not re.fullmatch(r"[a-z0-9][a-z0-9+.-]*",name): raise SystemExit("Unsupported DCV dependency: "+group)
 print(name)' > "$source_dir/dcv-dependencies.txt"
# For qualified parents replay the captured S3 object version and signed APT transaction.
python3 - <<'FROZEN'
import boto3, hashlib, json, os, pathlib
root = pathlib.Path(os.environ['root'])
recipe = json.loads((pathlib.Path(os.environ['source_dir'])/'development.json').read_text())
pin = recipe['linux'].get('apt_transaction')
if pin:
    key = 'inputs/' + pin['sha256'] + '/development-transaction.tar.gz'
    archive = root/'development-transaction.tar.gz'
    boto3.client('s3', region_name='us-west-2').download_file(
        os.environ['PAX_CANDIDATE_BUCKET'], key, str(archive), ExtraArgs={'VersionId': pin['version']})
    with archive.open('rb') as f:
        if archive.stat().st_size != pin['bytes'] or hashlib.file_digest(f, 'sha256').hexdigest() != pin['sha256']:
            raise ValueError('Frozen APT archive checksum mismatch')
    (root/'apt-receipt.json').write_text(json.dumps(pin) + '\n')
FROZEN
if [[ -f $root/apt-receipt.json ]]; then
    export PAX_FROZEN_APT="$root/development-transaction.tar.gz"
fi
PAX_PILOT_ROOT="$root/apt" bash "$source_dir/setup-linux-pilot.sh" --development-candidate
setup=("$root"/apt/setup.*)
[[ ${#setup[@]} == 1 ]]
if [[ -z ${PAX_FROZEN_APT:-} ]]; then
python3 "$source_dir/linux-pilot-packages.py" bundle "${setup[0]}" "$root/development-transaction.tar.gz"
python3 - <<'PY'
import boto3,hashlib,json,os,pathlib
root=pathlib.Path(os.environ['root']);p=root/'development-transaction.tar.gz'
with p.open('rb') as f: digest=hashlib.file_digest(f,'sha256').hexdigest()
key='runs/PAX-1078/'+os.environ['PAX_CANDIDATE_RUN']+'/development-transaction.tar.gz'
s3=boto3.client('s3',region_name='us-west-2')
s3.upload_file(str(p),os.environ['PAX_CANDIDATE_BUCKET'],key,ExtraArgs={'Metadata':{'sha256':digest}})
bucket=os.environ['PAX_CANDIDATE_BUCKET']
receipt=json.dumps(dict(key=key,sha256=digest,bytes=p.stat().st_size))+'\n'
(root/'apt-receipt.json').write_text(receipt)
s3.put_object(Bucket=bucket,Key=key.rsplit('/',1)[0]+'/apt-receipt.json',Body=receipt.encode())
PY
fi
dpkg --install "${packages[0]}"
[[ -z $(dpkg --audit) ]]
systemctl enable dcvserver
tar -xJf "$root/downloads/node" --directory "$root" --no-same-owner
node=$(find "$root" -maxdepth 1 -type d -name 'node-v*-linux-x64')
[[ -x $node/bin/node ]]
for name in node npm npx; do ln -s "$node/bin/$name" "/usr/local/bin/$name"; done
chmod 755 "$root/downloads/rustup-init"
toolchain=$(python3 -c 'import json,sys;print(json.load(open(sys.argv[1]))["rust"])' "$source_dir/development.json")
runuser -u pax -- env HOME=/home/pax "$root/downloads/rustup-init" -y --profile minimal --default-toolchain "$toolchain"
python3 - <<'WASM'
import hashlib, json, os, pathlib, subprocess, tarfile
root = pathlib.Path(os.environ['root'])
recipe = json.loads((pathlib.Path(os.environ['source_dir'])/'development.json').read_text())
for name, pin in recipe['linux']['wasm_archives'].items():
    archive = root/'downloads'/(name + '.tar.gz')
    subprocess.run(['curl','-fsSL','--proto','=https','--proto-redir','=https','--retry','2','-o',archive,pin['url']], check=True)
    with archive.open('rb') as f:
        if hashlib.file_digest(f,'sha256').hexdigest() != pin['sha256']:
            raise ValueError('Wasm tool archive checksum mismatch: ' + name)
    with tarfile.open(archive, 'r:gz') as f:
        f.extractall(root, filter='data')
    for exe in (root/pin['directory']).iterdir():
        if exe.name.startswith('wasm') and exe.is_file():
            (pathlib.Path('/usr/local/bin')/exe.name).symlink_to(exe)
WASM
runuser -u pax -- env source_dir="$source_dir" HOME=/home/pax bash -se <<'PAX'
source /home/pax/.cargo/env
rustup target add wasm32-unknown-unknown
rustup toolchain install 1.95.0 --profile minimal
version=$(python3 -c 'import json,sys;print(json.load(open(sys.argv[1]))["cargo_tools"]["wasm_split_cli_support"])' "$source_dir/development.json")
CARGO_BUILD_JOBS=3 cargo +1.95.0 install --locked --version "$version" wasm_split_cli_support --features build-binary
wasm-split-cli --help >/dev/null
PAX
cp "$source_dir"/{inputs,development}.json "$root/"
dpkg-query -W -f='${binary:Package}\t${Version}\n' > "$root/packages.tsv"
nvidia-smi --query-gpu=name,driver_version --format=csv > "$root/gpu.txt"
uname -r > "$root/kernel.txt"
python3 - <<'IDENTITY'
import json,pathlib
root=pathlib.Path('/opt/pax-lab');p=root/'development.json';r=json.loads(p.read_bytes())
r['linux']['kernel']=(root/'kernel.txt').read_text().strip()
r['linux']['apt_transaction']=json.loads((root/'apt-receipt.json').read_bytes())
p.write_text(json.dumps(r,indent=2)+'\n')
IDENTITY
systemctl stop dcvserver
rm -f -- /etc/dcv/dcv.pem /etc/dcv/dcv.key /var/lib/dcv/.config/NICE/dcv.pem /var/lib/dcv/.config/NICE/dcv.key
rm -rf -- "$root/downloads" "$root/apt" "$root/development-transaction.tar.gz" /opt/pax-candidate
cloud-init clean --logs --machine-id
rm -f /etc/ssh/ssh_host_* /home/ubuntu/.ssh/authorized_keys /root/.ssh/authorized_keys
