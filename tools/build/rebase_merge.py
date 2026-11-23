#!/usr/bin/env python3
# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""Move the patch series to a newer Chromium (ROADMAP P2.28; the method of P2.1, docs/build/M158_REBASE.md).

The series applies exactly to the older Chromium (`--old-src`). Each patch, in series order, goes onto the newer
Chromium (`--new-src`) on a temporary git index, so neither checkout's working tree or real index is touched:

    applied      it applies exactly
    fuzz         it applies with less context (git apply -C1)
    merged       it does not apply, but a three-way merge of each of its files does: the file in the older
                 Chromium before the patch (the base), after it (theirs), and in the newer Chromium so far (ours)
    conflict     a merge leaves conflicts: the file with conflict markers is written to <out>/conflicts/<n>/, and
                 the run stops there; once the file is resolved (in <out>/resolved/<n>/, the same path), the next
                 run takes it and goes on

A patch listed in <out>/DEFERRED (one series path a line, with the reason after a tab) is left out of the newer
Chromium for now (status "deferred") and the run goes on; it is to be ported before the series is used for what it
builds. A patch whose files Chromium moved or rewrote is ported by hand: <out>/override/<patch path> is then what goes
on the newer Chromium (status "ported"), while the original still goes on the older one. An empty
<out>/resolved/<n>/<path>.ABSENT says a file the newer Chromium removed stays removed, and
<out>/extra/<n>/<path> is a file the patch must now change as well, because Chromium moved that code there.

Every patch that went on is written again for the newer Chromium to <out>/series/ (its header kept, the diff
made from the newer Chromium's index before and after it), with the series file, so <out>/series replaces the
tree's `other/` patches. A report of every patch is <out>/REPORT.md.

    py -3 -I tools/build/rebase_merge.py --tree <series tree> --old-src <older chromium src>
        --new-src <newer chromium src> --out <work folder> [--condition raspi]
Exit status 0 when every patch went on, 1 at the first conflict or a missing file.
"""
from __future__ import annotations

import argparse
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

if __package__ in (None, ""):  # running as a script under `py -3 -I`: make `tools` importable
    sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from tools.build import rebase_report as rr  # noqa: E402

DIFF_PATH = re.compile(r"^diff --git a/(\S+) b/(\S+)$", re.M)


class Scratch:
    """A temporary index of a repository's HEAD, with new objects in a scratch store."""

    def __init__(self, repo: Path, tmp: Path, name: str, tree: Path | None):
        self.repo = repo
        git_dir = rr._git(["rev-parse", "--absolute-git-dir"], repo).stdout.strip()
        objects = tmp / f"objects-{name}"
        objects.mkdir()
        self.env = dict(os.environ, GIT_INDEX_FILE=str(tmp / f"index-{name}"), GIT_OBJECT_DIRECTORY=str(objects),
                        GIT_ALTERNATE_OBJECT_DIRECTORIES=str(Path(git_dir) / "objects"))
        if self.git(["read-tree", "HEAD"]).returncode != 0:
            raise RuntimeError(f"cannot read HEAD of {repo}")
        if tree is not None:
            rr._add_overlay(tree, repo, self.env)

    def git(self, args: list[str], data: bytes | None = None) -> subprocess.CompletedProcess:
        return subprocess.run(["git", *args], cwd=self.repo, env=self.env, input=data, capture_output=True)

    def apply(self, patch: Path, rel: str, extra: list[str]) -> bool:
        args = ["apply", "--cached", *extra] + ([f"--directory={rel}"] if rel != "." else []) + [str(patch)]
        return self.git(args).returncode == 0

    def check(self, patch: Path, rel: str, extra: list[str]) -> bool:
        return self.apply(patch, rel, ["--check", *extra])

    def blob(self, path: str) -> bytes | None:
        """The file in the index, or None when it is not there."""
        sha = self.git(["rev-parse", "--verify", "--quiet", f":{path}"]).stdout.decode().strip()
        return self.git(["cat-file", "blob", sha]).stdout if sha else None

    def mode(self, path: str) -> str | None:
        """The file's mode in the index (100644, or 100755 for a program), or None when it is not there."""
        listed = self.git(["ls-files", "-s", "--", path]).stdout.decode().split()
        return listed[0] if listed else None

    def put(self, path: str, content: bytes | None, mode: str | None = None) -> None:
        """A file's new content; it keeps its mode (a script stays runnable) unless one is given."""
        if content is None:
            self.git(["update-index", "--force-remove", "--", path])
            return
        mode = mode or self.mode(path) or "100644"
        sha = self.git(["hash-object", "-w", "--no-filters", "--stdin"], content).stdout.decode().strip()
        self.git(["update-index", "--add", "--cacheinfo", f"{mode},{sha},{path}"])

    def write_tree(self) -> str:
        return self.git(["write-tree"]).stdout.decode().strip()


def patch_files(text: str, rel: str) -> list[str]:
    """The repository paths a patch touches (its own paths, under `rel` when it applies in a subfolder)."""
    paths = []
    for a, b in DIFF_PATH.findall(text):
        for p in (a, b):
            full = p if rel == "." else f"{rel}/{p}"
            if p != "/dev/null" and full not in paths:
                paths.append(full)
    return paths


def merge(base: bytes | None, theirs: bytes | None, ours: bytes | None, tmp: Path) -> tuple[bytes | None, bool]:
    """git merge-file: (the merged file, whether it is clean). A file the patch adds or removes merges when ours
    is what theirs is, or (for an add) when ours is absent."""
    if base is None and ours is None:
        return theirs, True
    if theirs is None:
        return (None, True) if ours == base else (ours, False)
    if ours is None:
        return theirs, False
    files = []
    for name, content in (("ours", ours), ("base", base or b""), ("theirs", theirs)):
        f = tmp / f"merge-{name}"
        f.write_bytes(content)
        files.append(str(f))
    done = subprocess.run(["git", "merge-file", "-p", "-L", "newer Chromium", "-L", "older Chromium",
                           "-L", "the patch", *files], capture_output=True)
    return done.stdout, done.returncode == 0


def header(text: str) -> str:
    """The lines before the first diff: Thoron's Origin, Author, License and Source lines."""
    i = text.find("diff --git")
    return text[:i] if i > 0 else ""


def run(tree: Path, old_src: Path, new_src: Path, out: Path, conditions: set[str]) -> list[dict]:
    tree, old_src, new_src, out = (p.resolve() for p in (tree, old_src, new_src, out))
    entries = rr.select(rr.parse_series((tree / "patch_scripts" / "series" / "series").read_text(encoding="utf-8")),
                        {c.lower() for c in conditions})
    (out / "series").mkdir(parents=True, exist_ok=True)
    rows = []
    with tempfile.TemporaryDirectory(prefix="thoron-rebase-merge-") as t:
        tmp = Path(t)
        scratch: dict[tuple[str, str], Scratch] = {}

        def index_of(side: str, src: Path, root: str) -> tuple[Scratch, str]:
            apply_dir = src / root
            repo = Path(rr._git(["rev-parse", "--show-toplevel"], apply_dir).stdout.strip()).resolve()
            key = (side, str(repo))
            if key not in scratch:
                scratch[key] = Scratch(repo, tmp, f"{side}-{len(scratch)}", tree if repo == src else None)
            return scratch[key], apply_dir.resolve().relative_to(repo).as_posix()

        deferred_file = out / "DEFERRED"
        deferred = dict(line.split("	", 1) if "	" in line else (line, "")
                        for line in (deferred_file.read_text(encoding="utf-8").splitlines()
                                     if deferred_file.is_file() else []) if line.strip())
        for n, e in enumerate(entries, 1):
            row = {"n": n, "patch": e.patch, "root": e.root, "status": "", "detail": ""}
            rows.append(row)
            patch = tree / e.patch
            if not patch.is_file() or not (old_src / e.root).is_dir() or not (new_src / e.root).is_dir():
                row.update(status="missing", detail="the patch or the folder it applies in is not there")
                break
            text = patch.read_text(encoding="utf-8", errors="replace")
            old, rel = index_of("old", old_src, e.root)
            new, new_rel = index_of("new", new_src, e.root)
            files = patch_files(text, rel)
            before_old = {f: old.blob(f) for f in files}
            if not old.apply(patch, rel, []):
                row.update(status="missing", detail="it does not apply to the older Chromium either")
                break
            after_old = {f: old.blob(f) for f in files}
            if e.patch in deferred:
                row.update(status="deferred", detail=deferred[e.patch])
                continue
            tree_before = new.write_tree()
            override = out / "override" / e.patch
            if override.is_file():
                if not new.apply(override, new_rel, []):
                    row.update(status="conflict", detail=f"the override {override.name} does not apply")
                    break
                row["status"] = "ported"
                text = override.read_text(encoding="utf-8", errors="replace")
            elif new.apply(patch, new_rel, []):
                row["status"] = "applied"
            elif new.apply(patch, new_rel, ["-C1"]):
                row["status"] = "fuzz"
            else:
                resolved_dir = out / "resolved" / str(n)
                conflicts = []
                for f in files:
                    ours = new.blob(f)
                    resolved = resolved_dir / f
                    if resolved.is_file():
                        new.put(f, resolved.read_bytes())
                        continue
                    if (resolved_dir / f"{f}.ABSENT").is_file():  # the newer Chromium removed it: nothing to change
                        new.put(f, None)
                        continue
                    merged, clean = merge(before_old[f], after_old[f], ours, tmp)
                    if clean:
                        new.put(f, merged)
                    else:
                        conflicts.append(f)
                        target = out / "conflicts" / str(n) / f
                        target.parent.mkdir(parents=True, exist_ok=True)
                        target.write_bytes(merged or b"")
                if conflicts:
                    row.update(status="conflict", detail=", ".join(conflicts))
                    break
                row["status"] = "merged" if not resolved_dir.is_dir() else "resolved"
            extra_dir = out / "extra" / str(n)   # files the patch must now change too (Chromium moved the code there)
            if extra_dir.is_dir():
                for f in sorted(x for x in extra_dir.rglob("*") if x.is_file()):
                    new.put(f.relative_to(extra_dir).as_posix(), f.read_bytes())
            diff = new.git(["diff-tree", "-p", "--full-index", "--no-renames", tree_before, new.write_tree()]).stdout
            if new_rel != ".":
                diff = diff.replace(f"a/{new_rel}/".encode(), b"a/").replace(f"b/{new_rel}/".encode(), b"b/")
            target = out / "series" / e.patch
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(header(text).encode("utf-8") + diff)
    (out / "REPORT.md").write_text(render(rows, len(entries)), encoding="utf-8", newline="\n")
    series_copy = out / "series" / "patch_scripts" / "series" / "series"
    series_copy.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(tree / "patch_scripts" / "series" / "series", series_copy)
    return rows


def render(rows: list[dict], total: int) -> str:
    counts: dict[str, int] = {}
    for r in rows:
        counts[r["status"]] = counts.get(r["status"], 0) + 1
    lines = ["# Rebase merge", "", "Summary: " + ", ".join(f"{k}: {v}" for k, v in counts.items()) +
             f" ({len(rows)} of {total} reached)", "", "| # | Patch | Status | Detail |", "|---|---|---|---|"]
    lines += [f"| {r['n']} | `{r['patch']}` | {r['status']} | {r['detail'][:200]} |" for r in rows]
    return "\n".join(lines) + "\n"


def main(argv: list[str]) -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--tree", type=Path, required=True)
    p.add_argument("--old-src", type=Path, required=True)
    p.add_argument("--new-src", type=Path, required=True)
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--condition", action="append", default=[])
    a = p.parse_args(argv)
    rows = run(a.tree, a.old_src, a.new_src, a.out, set(a.condition))
    last = rows[-1] if rows else {"status": "none"}
    counts: dict[str, int] = {}
    for r in rows:
        counts[r["status"]] = counts.get(r["status"], 0) + 1
    print("rebase merge: " + ", ".join(f"{k}: {v}" for k, v in counts.items()) + f" -> {a.out / 'REPORT.md'}")
    if last["status"] in ("conflict", "missing"):
        print(f"stopped at {last['n']} {last['patch']}: {last['status']} {last['detail']}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
