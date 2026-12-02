#!/usr/bin/env python3
# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""Carry an edit made in a built Chromium tree into the patch of the series it belongs to (ROADMAP P2.28).

A built tree carries the whole series, Thoron's identity step and the vendored crates, so one patch cannot be made
again from the tree alone: a file can hold the changes of several patches and of the identity step. Instead:

    snapshot   records the tree as it is (every file git does not ignore, tracked or new) under
               refs/thoron/<name>; HEAD, the index and the working tree are not touched
    push       takes what changed in the tree since the snapshot (or only the --file paths), merges that change
               into each file as the series has it right after --patch (three ways: the file in the snapshot,
               in the tree now, and after the patch), checks that every later patch of the series still applies,
               then writes the patch again (its header kept) and moves the snapshot on for those files only
               (another edit, not pushed yet, stays one)

Only a patch that applies in the Chromium checkout itself is handled (not one for v8 or ffmpeg), and the series
state is made as `rebase_merge.py` makes it (upstream's overlay files, then the patches in order), on temporary
indexes. A file that is not there right after the patch (a later patch or step makes it) is refused.

    py -3 -I tools/build/patch_edit.py snapshot --src <chromium src> [--name built]
    py -3 -I tools/build/patch_edit.py push --src <chromium src> --tree <series tree> --patch <series path>
        [--file <path>]... [--name built] [--condition raspi] [--dry-run]
Exit status 0 when the patch was written (or, with --dry-run, would be); 1 when nothing was written.
"""
from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

if __package__ in (None, ""):  # running as a script under `py -3 -I`: make `tools` importable
    sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from tools.build import rebase_merge as rm  # noqa: E402
from tools.build import rebase_report as rr  # noqa: E402

# the bytes on disk, whatever this PC's git says (Git for Windows turns core.autocrlf on)
RAW = ["-c", "core.autocrlf=false", "-c", "core.safecrlf=false"]


class EditError(Exception):
    pass


def _git(src: Path, args: list[str], env: dict | None = None, data: bytes | None = None) -> bytes:
    done = subprocess.run(["git", *RAW, *args], cwd=src, env=env, input=data, capture_output=True)
    if done.returncode != 0:
        raise EditError(f"git {args[0]}: {done.stderr.decode('utf-8', 'replace').strip()[:300]}")
    return done.stdout


def ref_of(name: str) -> str:
    if not name or any(c in name for c in " ~^:?*[\\") or name.startswith("-"):
        raise EditError(f"not a usable name: {name!r}")
    return f"refs/thoron/{name}"


def tree_state(src: Path, tmp: Path) -> str:
    """A git tree of the working tree as it is: a copy of the real index (for its file times, so only changed
    files are read), then every change and new file added to the copy."""
    git_dir = Path(_git(src, ["rev-parse", "--absolute-git-dir"]).decode().strip())
    index = tmp / "index-state"
    if (git_dir / "index").is_file():
        # copy2 keeps the index file's time: git re-reads every entry written in the same second as the index,
        # and a newer time would make it trust a same-size change of that second (racy git)
        shutil.copy2(git_dir / "index", index)
    env = dict(os.environ, GIT_INDEX_FILE=str(index))
    if not index.is_file():
        _git(src, ["read-tree", "HEAD"], env)
    _git(src, ["add", "-A", "--", "."], env)
    return _git(src, ["write-tree"], env).decode().strip()


def record(src: Path, name: str, tree: str) -> str:
    commit = _git(src, ["commit-tree", tree, "-p", "HEAD", "-m", f"Thoron patch_edit snapshot {name}"],
                  dict(os.environ, GIT_AUTHOR_NAME="thoron", GIT_AUTHOR_EMAIL="thoron@example.org",
                       GIT_COMMITTER_NAME="thoron", GIT_COMMITTER_EMAIL="thoron@example.org")).decode().strip()
    _git(src, ["update-ref", ref_of(name), commit])
    return commit


def snapshot(src: Path, name: str) -> str:
    with tempfile.TemporaryDirectory(prefix="thoron-patch-edit-") as t:
        tree = tree_state(src, Path(t))
    return record(src, name, tree)


def moved_snapshot(src: Path, before: str, now: str, paths: list[str], tmp: Path) -> str:
    """The snapshot with only `paths` as they are now: an edit that was not pushed stays an edit."""
    env = dict(os.environ, GIT_INDEX_FILE=str(tmp / "index-moved"))
    _git(src, ["read-tree", before], env)
    for path in paths:
        listed = _git(src, ["ls-tree", now, "--", path]).decode().split()
        if listed:
            _git(src, ["update-index", "--add", "--cacheinfo", f"{listed[0]},{listed[2]},{path}"], env)
        else:
            _git(src, ["update-index", "--force-remove", "--", path], env)
    return _git(src, ["write-tree"], env).decode().strip()


def blob_at(src: Path, tree: str, path: str) -> bytes | None:
    done = subprocess.run(["git", "rev-parse", "--verify", "--quiet", f"{tree}:{path}"], cwd=src,
                          capture_output=True)
    sha = done.stdout.decode().strip()
    return _git(src, ["cat-file", "blob", sha]) if sha else None


def mode_at(src: Path, tree: str, path: str) -> str | None:
    listed = _git(src, ["ls-tree", tree, "--", path]).decode().split()
    return listed[0] if listed else None


def changed_paths(src: Path, before: str, after: str) -> list[str]:
    out = _git(src, ["diff-tree", "-r", "-z", "--no-renames", "--name-only", before, after])
    return sorted(p for p in out.decode("utf-8").split("\0") if p)


def merge_edit(base: bytes | None, edited: bytes | None, series: bytes | None, tmp: Path) -> tuple[bytes | None, bool]:
    """The edit (base -> edited) put on the series' file: (the result, whether it is clean)."""
    if edited == base:
        return series, True
    if base is None:                 # a file the edit adds
        return edited, series is None or series == edited
    if edited is None:               # a file the edit removes
        return None, series == base
    if series is None:
        return None, False
    files = []
    for name, content in (("series", series), ("base", base), ("edited", edited)):
        f = tmp / f"edit-{name}"
        f.write_bytes(content)
        files.append(str(f))
    done = subprocess.run(["git", "merge-file", "-p", "-L", "the series", "-L", "the snapshot", "-L", "the tree",
                           *files], capture_output=True)
    return done.stdout, done.returncode == 0


def push(src: Path, tree: Path, patch: str, name: str, only: list[str], conditions: set[str],
         dry_run: bool = False) -> dict:
    src, tree = src.resolve(), tree.resolve()
    ref = ref_of(name)
    done = subprocess.run(["git", "rev-parse", "--verify", "--quiet", f"{ref}^{{tree}}"], cwd=src,
                          capture_output=True)
    before = done.stdout.decode().strip()
    if not before:
        raise EditError(f"there is no snapshot {name!r}: run `snapshot` before editing the tree")
    entries = rr.select(rr.parse_series((tree / "patch_scripts/series/series").read_text(encoding="utf-8")),
                        {c.lower() for c in conditions})
    position = next((i for i, e in enumerate(entries) if e.patch == patch), None)
    if position is None:
        raise EditError(f"{patch} is not in the series")
    if entries[position].root != ".":
        raise EditError(f"{patch} applies in {entries[position].root}, another repository: not handled")
    with tempfile.TemporaryDirectory(prefix="thoron-patch-edit-") as t:
        tmp = Path(t)
        now = tree_state(src, tmp)
        paths = changed_paths(src, before, now)
        if only:
            wanted = [p.replace("\\", "/").strip("/") for p in only]
            missing = [p for p in wanted if p not in paths]
            if missing:
                raise EditError(f"not changed since the snapshot: {', '.join(missing)}")
            paths = wanted
        if not paths:
            raise EditError("nothing changed since the snapshot")
        scratch = rm.Scratch(src, tmp, "series", tree)
        for e in entries[:position]:
            if e.root == "." and not scratch.apply(tree / e.patch, ".", []):
                raise EditError(f"{e.patch}, before {patch}, does not apply: the series is not this tree's")
        tree_before = scratch.write_tree()
        text = (tree / patch).read_text(encoding="utf-8", errors="replace")
        if not scratch.apply(tree / patch, ".", []):
            raise EditError(f"{patch} does not apply where the series has it")
        conflicts, missing_after = [], []
        for path in paths:
            series = scratch.blob(path)
            base, edited = blob_at(src, before, path), blob_at(src, now, path)
            if series is None and base is not None:
                missing_after.append(path)
                continue
            merged, clean = merge_edit(base, edited, series, tmp)
            if not clean:
                conflicts.append(path)
                continue
            # a file the edit adds takes its mode from the tree; one the series has keeps the series' mode
            scratch.put(path, merged, None if series is not None else mode_at(src, now, path))
        if missing_after:
            raise EditError(f"not there right after {patch} (a later patch or step makes it): "
                            + ", ".join(missing_after))
        if conflicts:
            raise EditError(f"the edit does not merge into {patch}: " + ", ".join(conflicts))
        tree_after = scratch.write_tree()
        later = [e.patch for e in entries[position + 1:] if e.root == "." and not scratch.apply(tree / e.patch, ".", [])]
        if later:
            raise EditError("a later patch no longer applies: " + ", ".join(later))
        diff = scratch.git(["diff-tree", "-p", "--full-index", "--no-renames", tree_before, tree_after]).stdout
        new_text = rm.header(text).encode("utf-8") + diff
        if not dry_run:
            (tree / patch).write_bytes(new_text)
            record(src, name, moved_snapshot(src, before, now, paths, tmp))
        return {"patch": patch, "files": paths, "sections": new_text.count(b"\ndiff --git ") +
                new_text.startswith(b"diff --git "), "written": not dry_run}


def main(argv: list[str]) -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="command", required=True)
    s = sub.add_parser("snapshot")
    s.add_argument("--src", type=Path, required=True)
    s.add_argument("--name", default="built")
    q = sub.add_parser("push")
    q.add_argument("--src", type=Path, required=True)
    q.add_argument("--tree", type=Path, required=True)
    q.add_argument("--patch", required=True, help="the patch's path in the series, e.g. other/ks-native-adblock-hook.patch")
    q.add_argument("--file", action="append", default=[], help="only this changed file (repeatable)")
    q.add_argument("--name", default="built")
    q.add_argument("--condition", action="append", default=[])
    q.add_argument("--dry-run", action="store_true")
    a = p.parse_args(argv)
    try:
        if a.command == "snapshot":
            print(f"patch edit: snapshot {a.name} recorded ({snapshot(a.src.resolve(), a.name)[:12]})")
            return 0
        r = push(a.src, a.tree, a.patch, a.name, a.file, set(a.condition), a.dry_run)
    except (EditError, RuntimeError, OSError) as exc:
        print(f"patch edit: nothing written: {exc}")
        return 1
    print(f"patch edit: {r['patch']} {'written' if r['written'] else 'would be written'} "
          f"({len(r['files'])} file(s) of the edit, {r['sections']} file section(s) in the patch)")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
