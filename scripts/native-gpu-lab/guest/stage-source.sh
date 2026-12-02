#!/usr/bin/env bash
# Run in a task-owned detached checkout, using Bash or Git Bash.
set -euo pipefail
if [[ $# != 4 ]]; then
    echo "usage: stage-source.sh BASE_COMMIT SOURCE_TREE PATCH_SHA256 PATCH_FILE" >&2
    exit 2
fi
base=$1 tree=$2 digest=$3 patch=$4
[[ $base =~ ^[0-9a-f]{40}$ && $tree =~ ^[0-9a-f]{40}$ && $digest =~ ^[0-9a-f]{64}$ ]]
[[ $(git rev-parse HEAD) == "$base" && -z $(git symbolic-ref --quiet HEAD || true) ]] || {
    echo 'Use a detached task checkout at the receipt commit' >&2; exit 1;
}
actual=$(sha256sum < "$patch")
[[ ${actual%% *} == "$digest" ]] || { echo 'Source patch hash mismatch' >&2; exit 1; }
git diff --quiet || { echo 'Preserve unstaged guest edits before staging' >&2; exit 1; }
# The previous receipt distinguishes our staged tree from another editor's index.
prior=$(git rev-parse "$base^{tree}")
marker=$(git rev-parse --git-path pax-staged-tree)
if [[ -f $marker ]]; then read -r prior < "$marker"; fi
current=$(git write-tree)
[[ $current == "$prior" || $current == "$tree" ]] || { echo 'Unexpected staged guest edits' >&2; exit 1; }
if [[ $current != "$tree" ]]; then
    tmp=$(mktemp -d)
    trap 'rm -rf -- "$tmp"' EXIT
    GIT_INDEX_FILE="$tmp/index" git read-tree "$base"
    if [[ -s $patch ]]; then GIT_INDEX_FILE="$tmp/index" git apply --binary --cached --whitespace=nowarn -- "$patch"; fi
    [[ $(GIT_INDEX_FILE="$tmp/index" git write-tree) == "$tree" ]] || { echo 'Source tree identity mismatch' >&2; exit 1; }
    # Keep unrelated files/caches and reject untracked path collisions, including
    # ignored files that a normal checkout is allowed to overwrite.
    git read-tree -u -m "$current" "$tree"
fi
[[ $(git write-tree) == "$tree" ]]
printf '%s\n' "$tree" > "$marker.tmp"
mv -- "$marker.tmp" "$marker"
printf 'Staged source tree %s at %s\n' "$tree" "$base"
