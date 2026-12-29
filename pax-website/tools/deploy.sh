#!/usr/bin/env bash
set -euo pipefail

site=$1
shift
case "$site" in
    staging) distribution=PAX_STAGING_CLOUDFRONT_DISTRIBUTION_ID ;;
    production) distribution=PAX_WEBSITE_CLOUDFRONT_DISTRIBUTION_ID ;;
    *) echo "Unknown website target: $site" >&2; exit 2 ;;
esac

website_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)"
repo_root="$(dirname -- "$website_dir")"
publisher=(python3 "$website_dir/tools/deploy_website.py" "$site")

# Keep help and offline packaging independent of Cargo, Terraform and AWS.
publish=false
for arg in "$@"; do
    case "$arg" in
        --publish) publish=true ;;
        --dry-run|-h|--help) exec "${publisher[@]}" "$@" ;;
    esac
done
if [[ "$publish" == false ]]; then
    exec "${publisher[@]}" "$@"
fi

if [[ -z "${!distribution:-}" ]]; then
    infra_dir="${PAX_INFRA_DIR:-}"
    if [[ -z "$infra_dir" ]]; then
        # Linked worktrees share the primary checkout's .git directory.
        common_dir="$(git -C "$repo_root" rev-parse --path-format=absolute --git-common-dir)"
        infra_dir="$(dirname -- "$(dirname -- "$common_dir")")/pax-infra"
    fi
    if [[ ! -x "$infra_dir/with-site" ]]; then
        echo "Missing $infra_dir/with-site. Set PAX_INFRA_DIR or $distribution." >&2
        exit 1
    fi
    publisher=("$infra_dir/with-site" "$site" "${publisher[@]}")
fi

# Use the same CLI for the release build and the HTTPS check. The publisher
# decides whether to build after parsing --web-dir. Check support before any upload.
if [[ -z "${PAX_CLI:-}" ]]; then
    (cd -- "$repo_root" && cargo build --package pax-cli --target-dir "$repo_root/target")
    export PAX_CLI="$repo_root/target/debug/pax-cli"
fi
if ! "$PAX_CLI" web verify --help | grep -q -- '--require-br'; then
    echo "The $site verifier needs 'web verify --require-br'. Check PAX_CLI or unset it to build this checkout's CLI." >&2
    exit 1
fi

exec "${publisher[@]}" "$@"
