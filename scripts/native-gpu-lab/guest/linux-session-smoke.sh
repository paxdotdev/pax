#!/usr/bin/env bash
# Run as the task's development user in its staged checkout and live NVIDIA Xorg session.
set -euo pipefail
out=${1:?Supply a new evidence directory outside the checkout}
out=$(realpath -m "$out")
cd "$(git rev-parse --show-toplevel)"
[[ $out != "$PWD" && $out != "$PWD/"* && ! -e $out && $(id -u) != 0 ]]
git diff --quiet || { echo 'Preserve unstaged task edits before running the probe' >&2; exit 1; }
mkdir -m 700 -- "$out"
export GSK_RENDERER=ngl
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-"$PWD/target"}
project=examples/fixtures/native-desktop-smoke
app="$project/.pax/build/debug/linux/native-desktop-smoke"
probes=tests/src/native-platform-probes/linux
native_main="$project/src/main.rs"

node scripts/native-gpu-lab/guest/dev-inventory.cjs > "$out/development.json"
nvidia-smi --query-gpu=name,uuid,driver_version --format=csv > "$out/gpu.csv"
glxinfo -B > "$out/gl.txt"
grep -q 'OpenGL vendor string: NVIDIA' "$out/gl.txt"
pkg-config --modversion gtk4 epoxy json-glib-1.0 fontconfig pangoft2 openssl > "$out/native-libraries.txt"
rustc -Vv > "$out/rust.txt"
df -h . > "$out/disk.txt"
# Preserve the task's dependency resolution for comparisons across resume/rebuild.
if [[ ! -e Cargo.lock ]]; then cargo generate-lockfile; fi
cp Cargo.lock "$out/"
git rev-parse HEAD > "$out/base.txt"
git write-tree > "$out/tree.txt"
/usr/bin/time -p cargo build -p pax-cli --locked > "$out/cli-build.log" 2>&1
cli="$CARGO_TARGET_DIR/debug/pax-cli"
/usr/bin/time -p "$cli" build --libdev --path "$project" --target linux > "$out/native-build.log" 2>&1
python3 "$probes/check-native-app.py" "$app" --output "$out/baseline"
python3 "$probes/check-native-reload.py" "$cli" "$project" --output "$out/template-reload"

# Emit the marker at execution, so stale binaries cannot pass a rebuild check.
backup=$(mktemp)
cp -- "$native_main" "$backup"
trap 'cat "$backup" > "$native_main"; rm -f -- "$backup"' EXIT
python3 - "$native_main" <<'PYCODE'
import pathlib, sys
p = pathlib.Path(sys.argv[1])
data = p.read_bytes()
needle = b'    let options = pax_kit::host::InitOptions'
if data.count(needle) != 1:
    raise SystemExit('Expected one native main initializer in the staged smoke fixture')
p.write_bytes(data.replace(needle, b'    eprintln!("PAX_LAB_EDIT_OBSERVED");\n' + needle))
PYCODE
sha256sum "$app" > "$out/baseline-app.sha256"
/usr/bin/time -p "$cli" build --libdev --path "$project" --target linux > "$out/rust-rebuild.log" 2>&1
python3 "$probes/check-native-app.py" "$app" --output "$out/restarted"
grep -Fxq 'PAX_LAB_EDIT_OBSERVED' "$out/restarted/app.log"
sha256sum "$app" > "$out/restarted-app.sha256"
