#!/usr/bin/env python3
"""Package a Pax checkout as an exact commit and a binary Git patch."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile


def git(repo, *args, env=None, **kwargs):
    return subprocess.run(["git", "-C", str(repo), *args], env=env, check=True, **kwargs)


def output(repo, *args):
    return git(repo, *args, stdout=subprocess.PIPE).stdout.decode().strip()


def file_hash(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def pack(repo, destination, includes, upstream=None):
    repo = Path(output(repo, "rev-parse", "--show-toplevel")).resolve()
    destination = destination.resolve()
    if destination == repo or repo in destination.parents:
        raise ValueError("Choose an output directory outside the checkout")
    if git(repo, "ls-files", "-u", "-z", stdout=subprocess.PIPE).stdout:
        raise ValueError("Resolve the checkout's merge conflicts before staging")
    if output(repo, "config", "--bool", "--default", "false", "--get", "core.sparseCheckout") == "true":
        raise ValueError("Use a full checkout to capture the working tree")

    # A private index starts with the user's staged paths (including additions
    # and deletions). Updating it captures working-tree edits without staging them
    # in the real checkout. New blobs exist only in the temporary object store.
    objects = Path(output(repo, "rev-parse", "--path-format=absolute", "--git-path", "objects"))
    base = output(repo, "rev-parse", "HEAD")
    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=destination.parent) as tmp:
        tmp = Path(tmp)
        local_objects = tmp / "objects"
        (local_objects / "info").mkdir(parents=True)
        (local_objects / "info" / "alternates").write_text(str(objects) + "\n")
        env = dict(os.environ, GIT_INDEX_FILE=str(tmp / "index"), GIT_OBJECT_DIRECTORY=str(local_objects))
        entries = git(repo, "ls-files", "--stage", "-z", stdout=subprocess.PIPE).stdout
        git(repo, "update-index", "-z", "--index-info", env=env, input=entries)
        git(repo, "add", "-u", "--", ".", env=env)
        for name in includes:
            path = Path(name)
            if path.is_absolute() or ".." in path.parts or (repo / path).is_dir():
                raise ValueError("--include requires one checkout-relative file per argument")
            git(repo, "--literal-pathspecs", "add", "--", str(path), env=env)
        tree = git(repo, "write-tree", env=env, stdout=subprocess.PIPE).stdout.decode().strip()
        bundle = tmp / "bundle"
        bundle.mkdir(mode=0o700)
        patch = bundle / "source.patch"
        with patch.open("wb") as stream:
            git(repo, "diff", "--no-ext-diff", "--no-textconv", "--no-renames", "--binary",
                "--full-index", "--src-prefix=a/", "--dst-prefix=b/", base, tree, env=env, stdout=stream)
        receipt = {"base": base, "tree": tree, "patch_sha256": file_hash(patch), "patch_bytes": patch.stat().st_size}
        if upstream:
            # The guest fetches this exact ancestor publicly. The bundle only
            # carries unpublished commits and objects after that ancestor.
            published = output(repo, "rev-parse", "--verify", "--end-of-options", upstream + "^{commit}")
            git(repo, "merge-base", "--is-ancestor", published, base)
            receipt["upstream"] = published
            if published != base:
                history = bundle / "commits.bundle"
                git(repo, "bundle", "create", str(history), "HEAD", "^" + published)
                if output(repo, "bundle", "list-heads", str(history), "HEAD").split()[0] != base:
                    raise ValueError("HEAD changed while packaging source")
                receipt["bundle_sha256"] = file_hash(history)
                receipt["bundle_bytes"] = history.stat().st_size
        (bundle / "source.json").write_text(json.dumps(receipt, indent=2) + "\n")
        if destination.exists():
            raise ValueError("Choose a new bundle directory")
        bundle.rename(destination)
        return receipt


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("destination", type=Path)
    p.add_argument("--repo", type=Path, default=Path.cwd())
    p.add_argument("--include", action="append", default=[], help="Additional reviewed, untracked file")
    p.add_argument("--upstream", help="Guest-accessible ancestor for an unpublished checkout commit")
    a = p.parse_args()
    print(json.dumps(pack(a.repo, a.destination, a.include, a.upstream), indent=2))
