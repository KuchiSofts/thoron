# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""Moving the series to a newer Chromium (ROADMAP P2.28): applied, merged, conflict and its resolution, deferred,
a file the newer Chromium removed, and a file the patch must now change too. Small git repositories stand in for
the two Chromium checkouts."""
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

from tools.build import rebase_merge as rm

OLD = {"a.txt": "one\ntwo\nthree\nfour\nfive\nsix\nseven\n", "gone.txt": "x\n"}
NEW = {"a.txt": "zero\none\ntwo\nthree\nfour\nfive\nsix\nseven\neight\n", "b.txt": "b\n"}


def repo(path: Path, files: dict) -> Path:
    path.mkdir(parents=True)
    for name, text in files.items():
        (path / name).write_text(text, encoding="utf-8", newline="\n")
    for args in (["init", "-q"], ["add", "-A"], ["-c", "user.name=t", "-c", "user.email=t@example.org",
                                                 "commit", "-q", "-m", "base"]):
        subprocess.run(["git", *args], cwd=path, check=True, capture_output=True)
    return path


def patch_of(before: str, after: str, name: str) -> str:
    """A git diff of one file, made by git itself."""
    with tempfile.TemporaryDirectory() as t:
        a, b = Path(t) / "a" / name, Path(t) / "b" / name
        a.parent.mkdir(); b.parent.mkdir()
        a.write_text(before, encoding="utf-8", newline="\n")
        b.write_text(after, encoding="utf-8", newline="\n")
        done = subprocess.run(["git", "diff", "--no-index", "--no-prefix", f"a/{name}", f"b/{name}"], cwd=t,
                              capture_output=True, text=True)
        return done.stdout


class MergeTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(tempfile.mkdtemp(prefix="rebase-merge-"))
        self.addCleanup(lambda: shutil.rmtree(self.root, ignore_errors=True))
        self.old = repo(self.root / "old", OLD)
        self.new = repo(self.root / "new", NEW)
        self.tree = self.root / "tree"
        (self.tree / "patch_scripts" / "series").mkdir(parents=True)
        (self.tree / "other").mkdir()
        self.out = self.root / "out"

    def series(self, patches: dict) -> None:
        for name, text in patches.items():
            (self.tree / "other" / name).write_text("Origin: test\n\n" + text, encoding="utf-8", newline="\n")
        (self.tree / "patch_scripts" / "series" / "series").write_text(
            "".join(f"other/{n}\n" for n in patches), encoding="utf-8")

    def run_merge(self):
        return rm.run(self.tree, self.old, self.new, self.out, set())

    def test_an_exact_patch_and_one_that_needs_a_merge(self):
        exact = patch_of(OLD["a.txt"], OLD["a.txt"].replace("four", "FOUR"), "a.txt")
        self.series({"1.patch": exact})
        rows = self.run_merge()
        self.assertIn(rows[0]["status"], ("applied", "fuzz"))
        refreshed = (self.out / "series" / "other" / "1.patch").read_text(encoding="utf-8")
        self.assertTrue(refreshed.startswith("Origin: test\n\n"))
        self.assertIn("+FOUR", refreshed)
        self.assertTrue((self.out / "series" / "patch_scripts" / "series" / "series").is_file())

    def test_a_conflict_stops_and_its_resolution_goes_on(self):
        # the newer Chromium changed the very line the patch changes
        new = self.root / "new2"
        repo(new, {"a.txt": NEW["a.txt"].replace("four", "four (newer)"), "b.txt": "b\n"})
        self.new = new
        self.series({"1.patch": patch_of(OLD["a.txt"], OLD["a.txt"].replace("four", "FOUR"), "a.txt")})
        rows = self.run_merge()
        self.assertEqual(rows[-1]["status"], "conflict")
        marked = (self.out / "conflicts" / "1" / "a.txt").read_text(encoding="utf-8")
        self.assertIn("<<<<<<< newer Chromium", marked)
        resolved = self.out / "resolved" / "1" / "a.txt"
        resolved.parent.mkdir(parents=True)
        resolved.write_text(NEW["a.txt"].replace("four", "FOUR (newer)"), encoding="utf-8", newline="\n")
        rows = self.run_merge()
        self.assertEqual(rows[-1]["status"], "resolved")
        self.assertIn("+FOUR (newer)", (self.out / "series" / "other" / "1.patch").read_text(encoding="utf-8"))

    def test_new_content_keeps_the_file_mode(self):
        # a merged or resolved script stays runnable (a Linux package's wrapper and maintainer scripts)
        tmp = self.root / "scratch"
        tmp.mkdir()
        scratch = rm.Scratch(self.old, tmp, "t", None)
        self.assertEqual(scratch.mode("a.txt"), "100644")
        scratch.git(["update-index", "--chmod=+x", "a.txt"])
        scratch.put("a.txt", b"changed\n")
        self.assertEqual(scratch.mode("a.txt"), "100755")
        scratch.put("new.txt", b"new\n")
        self.assertEqual(scratch.mode("new.txt"), "100644")
        scratch.put("tool.sh", b"#!/bin/sh\n", mode="100755")
        self.assertEqual(scratch.mode("tool.sh"), "100755")

    def test_a_deferred_patch_is_left_out_and_the_rest_goes_on(self):
        self.series({"1.patch": patch_of(OLD["a.txt"], OLD["a.txt"].replace("two", "TWO"), "a.txt"),
                     "2.patch": patch_of(OLD["a.txt"], OLD["a.txt"].replace("six", "SIX"), "a.txt")})
        self.out.mkdir()
        (self.out / "DEFERRED").write_text("other/1.patch\tported later\n", encoding="utf-8")
        rows = self.run_merge()
        self.assertEqual([r["status"] for r in rows][0], "deferred")
        self.assertIn(rows[1]["status"], ("applied", "fuzz", "merged"))
        self.assertFalse((self.out / "series" / "other" / "1.patch").exists())

    def test_a_file_the_newer_chromium_removed_can_stay_removed(self):
        self.series({"1.patch": patch_of(OLD["gone.txt"], "y\n", "gone.txt")})
        rows = self.run_merge()
        self.assertEqual(rows[-1]["status"], "conflict")
        (self.out / "resolved" / "1").mkdir(parents=True)
        (self.out / "resolved" / "1" / "gone.txt.ABSENT").write_bytes(b"")
        rows = self.run_merge()
        self.assertEqual(rows[-1]["status"], "resolved")

    def test_an_extra_file_goes_into_the_refreshed_patch(self):
        self.series({"1.patch": patch_of(OLD["a.txt"], OLD["a.txt"].replace("two", "TWO"), "a.txt")})
        (self.out / "extra" / "1").mkdir(parents=True)
        (self.out / "extra" / "1" / "b.txt").write_text("b moved here\n", encoding="utf-8", newline="\n")
        self.run_merge()
        refreshed = (self.out / "series" / "other" / "1.patch").read_text(encoding="utf-8")
        self.assertIn("+b moved here", refreshed)
        self.assertIn("+TWO", refreshed)


if __name__ == "__main__":
    unittest.main()
