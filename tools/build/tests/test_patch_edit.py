# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""Carrying an edit of a built tree into its patch (ROADMAP P2.28): the edit goes into the named patch and nothing
else does (not a later patch's change, not a later step's), a later patch that would no longer apply stops it, a
new file goes in, and a file only a later patch makes is refused. A small git repository stands in for Chromium."""
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

from tools.build import patch_edit as pe
from tools.build.tests.test_rebase_merge import patch_of, repo

LINES = "".join(f"{w}\n" for w in "one two three four five six seven eight nine ten eleven twelve".split())


class PatchEditTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(tempfile.mkdtemp(prefix="patch-edit-"))
        self.addCleanup(lambda: shutil.rmtree(self.root, ignore_errors=True))
        self.src = repo(self.root / "src", {"a.txt": LINES, "b.txt": "b\n"})
        self.tree = self.root / "tree"
        (self.tree / "patch_scripts" / "series").mkdir(parents=True)
        (self.tree / "other").mkdir()
        after1 = LINES.replace("two\n", "TWO\n")
        patches = {"1.patch": patch_of(LINES, after1, "a.txt"),
                   "2.patch": patch_of(after1, after1.replace("nine\n", "NINE\n"), "a.txt")
                   + "diff --git a/d.txt b/d.txt\nnew file mode 100644\n--- /dev/null\n+++ b/d.txt\n"
                     "@@ -0,0 +1 @@\n+made by patch 2\n"}
        for name, text in patches.items():
            (self.tree / "other" / name).write_text("Origin: test\n\n" + text, encoding="utf-8", newline="\n")
        (self.tree / "patch_scripts" / "series" / "series").write_text("other/1.patch\nother/2.patch\n",
                                                                       encoding="utf-8")
        for name in patches:
            subprocess.run(["git", "apply", str(self.tree / "other" / name)], cwd=self.src, check=True)
        # a later step (as Thoron's identity step) changes the same file
        a = self.src / "a.txt"
        a.write_text(a.read_text(encoding="utf-8").replace("twelve\n", "TWELVE\n"), encoding="utf-8", newline="\n")
        pe.snapshot(self.src, "built")

    def edit(self, old: str, new: str, name: str = "a.txt") -> None:
        f = self.src / name
        f.write_text(f.read_text(encoding="utf-8").replace(old, new), encoding="utf-8", newline="\n")

    def patch1(self) -> str:
        return (self.tree / "other" / "1.patch").read_text(encoding="utf-8")

    def test_the_edit_goes_into_its_patch_and_nothing_else(self):
        self.edit("four\n", "FOUR\n")
        before2 = (self.tree / "other" / "2.patch").read_bytes()
        r = pe.push(self.src, self.tree, "other/1.patch", "built", [], set())
        self.assertEqual(r["files"], ["a.txt"])
        text = self.patch1()
        self.assertTrue(text.startswith("Origin: test\n\n"))
        self.assertIn("+TWO", text)
        self.assertIn("+FOUR", text)
        self.assertNotIn("NINE", text)
        self.assertNotIn("TWELVE", text)
        self.assertEqual((self.tree / "other" / "2.patch").read_bytes(), before2)
        # the snapshot moved: nothing is left to push
        with self.assertRaises(pe.EditError):
            pe.push(self.src, self.tree, "other/1.patch", "built", [], set())

    def test_an_edit_not_pushed_stays_an_edit(self):
        # two files edited, one pushed with --file: the other is still there to push, into another patch
        self.edit("four\n", "FOUR\n")
        self.edit("b\n", "b, edited\n", "b.txt")
        pe.push(self.src, self.tree, "other/1.patch", "built", ["a.txt"], set())
        self.assertNotIn("b, edited", self.patch1())
        r = pe.push(self.src, self.tree, "other/1.patch", "built", ["b.txt"], set())
        self.assertEqual(r["files"], ["b.txt"])
        self.assertIn("+b, edited", self.patch1())
        self.assertIn("+FOUR", self.patch1())

    def test_a_dry_run_writes_nothing(self):
        self.edit("four\n", "FOUR\n")
        before = self.patch1()
        r = pe.push(self.src, self.tree, "other/1.patch", "built", [], set(), dry_run=True)
        self.assertFalse(r["written"])
        self.assertEqual(self.patch1(), before)

    def test_an_edit_a_later_patch_cannot_take_is_refused(self):
        self.edit("six\n", "SIX\n")           # merges into patch 1, but it is patch 2's context
        before = self.patch1()
        with self.assertRaises(pe.EditError) as e:
            pe.push(self.src, self.tree, "other/1.patch", "built", [], set())
        self.assertIn("other/2.patch", str(e.exception))
        self.assertEqual(self.patch1(), before)

    def test_a_new_file_goes_into_the_patch(self):
        (self.src / "c.txt").write_text("new\n", encoding="utf-8", newline="\n")
        pe.push(self.src, self.tree, "other/1.patch", "built", ["c.txt"], set())
        self.assertIn("+++ b/c.txt", self.patch1())

    def test_a_file_only_a_later_patch_makes_is_refused(self):
        self.edit("made by patch 2\n", "changed\n", "d.txt")
        with self.assertRaises(pe.EditError) as e:
            pe.push(self.src, self.tree, "other/1.patch", "built", [], set())
        self.assertIn("d.txt", str(e.exception))

    def test_it_needs_a_snapshot_and_a_patch_of_the_series(self):
        self.edit("four\n", "FOUR\n")
        with self.assertRaises(pe.EditError):
            pe.push(self.src, self.tree, "other/1.patch", "other-name", [], set())
        with self.assertRaises(pe.EditError):
            pe.push(self.src, self.tree, "other/3.patch", "built", [], set())
        with self.assertRaises(pe.EditError):
            pe.ref_of("bad name")


if __name__ == "__main__":
    unittest.main()
