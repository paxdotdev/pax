#!/usr/bin/env bash
# Read-only first-boot checks on a freshly launched private development image.
set -euo pipefail
python3 - <<'PY'
import hashlib, json, pathlib, re, subprocess

def command(*args):
    return subprocess.check_output(args, text=True, timeout=30).strip()

def digest(path):
    return hashlib.sha256(pathlib.Path(path).read_bytes()).hexdigest()

root = pathlib.Path('/opt/pax-lab')
recipe = json.loads((root/'development.json').read_text())
lane = recipe['linux']
gpu, driver = (v.strip() for v in command('nvidia-smi','--query-gpu=name,driver_version','--format=csv,noheader').split(','))
if 'T4' not in gpu or driver != lane['driver'] or command('uname','-r') != lane['kernel']:
    raise ValueError('Fresh guest differs from the baked GPU/kernel manifest')
for user in ('pax','ubuntu','root'):
    home = pathlib.Path(command('getent','passwd',user).split(':')[5])
    keys = home/'.ssh/authorized_keys'
    if keys.exists() and any(line.strip() and not line.lstrip().startswith('#') for line in keys.read_text().splitlines()):
        raise ValueError('Unexpected baked SSH authorization for ' + user)
if not command('passwd','-S','pax').split()[1] in ('L','LK'):
    raise ValueError('The baked development user must start with a locked password')
endpoint = json.loads(command('dcv','list-endpoints','-j'))
# Only the server's public certificate is fingerprinted locally. Desktop trust
# and sign-in stay in the operator's client.
public_cert = subprocess.run(['openssl','s_client','-connect','127.0.0.1:8443','-servername','localhost'],
                             input=b'', stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, timeout=15, check=True).stdout
leaf = subprocess.check_output(['openssl','x509','-outform','DER'], input=public_cert)
def as_pax(executable, *args):
    return command('runuser','-u','pax','--','env','HOME=/home/pax','PATH=/home/pax/.cargo/bin:/usr/local/bin:/usr/bin:/bin',executable,*args)
tools = {exe: as_pax(exe,'--version') for exe in ('rustc','cargo','node','wasm-pack','wasm-bindgen')}
as_pax('wasm-split-cli','--help')
if not tools['rustc'].startswith('rustc '+recipe['rust']+' ') or tools['node'] != 'v'+recipe['node']:
    raise ValueError('Fresh guest tool versions differ from the image recipe')
print(json.dumps(dict(gpu=gpu,driver=driver,kernel=lane['kernel'],tools=tools,endpoints=endpoint,
                      machine=digest('/etc/machine-id'),host_key=digest('/etc/ssh/ssh_host_ed25519_key.pub'),
                      desktop_cert=hashlib.sha256(leaf).hexdigest(),builder_access_absent=True,
                      transaction=lane['apt_transaction']['sha256'])))
PY
