# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""Tests of the parts of linux_browser_update_check.py that run on this PC (ROADMAP P3.23)."""
import io
import json
import tarfile
import tempfile
import unittest
from pathlib import Path

from tools.qa import about_updater_states_check as st
from tools.qa import linux_browser_update_check as lb
from tools.update import manifest as mf

OLDER, NEWER = "159.0.8154.1300", "159.0.8154.1301"


def package(path: Path, link: bool = True) -> Path:
    """A small stand-in for the portable package: the launcher, `current`, one version folder with a link."""
    with tarfile.open(path, "w:xz") as t:
        def add(name, data=b"", mode=0o644):
            info = tarfile.TarInfo(name)
            info.size, info.mode = len(data), mode
            t.addfile(info, io.BytesIO(data))
        add("ThoronPortable/thoron", b"#!/bin/sh\n", 0o755)
        add("ThoronPortable/Application/current", f"{OLDER}\n".encode())
        folder = tarfile.TarInfo(f"ThoronPortable/Application/{OLDER}")
        folder.type = tarfile.DIRTYPE
        t.addfile(folder)
        add(f"ThoronPortable/Application/{OLDER}/thoron", b"\x7fELF", 0o755)
        if link:                                          # the real package has none; the rename keeps one
            hard = tarfile.TarInfo(f"ThoronPortable/Application/{OLDER}/thoron-link")
            hard.type, hard.linkname = tarfile.LNKTYPE, f"ThoronPortable/Application/{OLDER}/thoron"
            t.addfile(hard)
    return path


GOOD = {
    "deps_exit": "0", "unpack_exit": "0", "current-before.txt": OLDER, "first-started": "yes", "first-closed": "yes",
    "snapshot-before_exit": "0",
    "drive-update.json": json.dumps({"texts": ["Checking for updates", "Updating Thoron (40%)",
                                              "Nearly up to date! Relaunch Thoron to finish updating."]}),
    "folders-after-update.txt": f"{OLDER}\n{NEWER}\ncurrent", "second-closed": "yes", "third-started": "yes",
    "current-after.txt": NEWER, "running-exe.txt": f"/home/tester/p/ThoronPortable/Application/{NEWER}/thoron",
    "compare_exit": "0", "root-asked.txt": "",
}


class ArchiveTests(unittest.TestCase):
    def test_the_next_version_is_the_same_files_under_its_folder(self):
        with tempfile.TemporaryDirectory() as d:
            src = package(Path(d) / "old.tar.xz")
            self.assertEqual(lb.archive_version(src), OLDER)
            new = lb.renamed_archive(src, OLDER, NEWER, Path(d) / "new.tar.xz")
            with tarfile.open(new, "r:xz") as t:
                names = t.getnames()
                self.assertIn(f"ThoronPortable/Application/{NEWER}/thoron", names)
                self.assertFalse(any(f"/{OLDER}" in n for n in names))
                self.assertEqual(t.extractfile(f"ThoronPortable/Application/{NEWER}/thoron").read(), b"\x7fELF")
                self.assertEqual(t.getmember(f"ThoronPortable/Application/{NEWER}/thoron-link").linkname,
                                 f"ThoronPortable/Application/{NEWER}/thoron")
                self.assertEqual(t.getmember("ThoronPortable/thoron").mode & 0o777, 0o755)

    def test_the_machine_folder_has_a_manifest_for_the_next_version(self):
        with tempfile.TemporaryDirectory() as d:
            src = package(Path(d) / "old.tar.xz", link=False)
            older, newer, spki = lb.prepare(src, Path(d) / "m", st.TEST_KEY)
            self.assertEqual((older, newer), (OLDER, NEWER))
            www = Path(d) / "m/www"
            data = mf.verify((www / "update.json").read_bytes(), (www / "update.json.sig").read_bytes(),
                             mf.public_key_of(st.TEST_KEY), allowed_hosts=mf.DEFAULT_HOSTS)
            self.assertEqual(data["version"], NEWER)
            self.assertTrue(data["packages"][lb.VARIANT]["portable"]["full"]["url"].endswith(
                f"thoron-{NEWER}-{lb.VARIANT}-update.zip"))       # the .zip the browser's updater takes
            import zipfile
            with zipfile.ZipFile(www / f"thoron-{NEWER}-{lb.VARIANT}-update.zip") as z:
                self.assertIn(f"ThoronPortable/Application/{NEWER}/thoron", z.namelist())
            script = (Path(d) / "m/check.sh").read_bytes()
            self.assertNotIn(b"@PORT@", script)
            self.assertNotIn(b"\r\n", script)
            self.assertTrue(spki)


class ProblemTests(unittest.TestCase):
    def test_a_good_run_passes(self):
        self.assertEqual(lb.problems(lambda n: GOOD.get(n, ""), OLDER, NEWER), [])

    def test_each_failure_is_named(self):
        cases = {
            "current-after.txt": (OLDER, "current names"),
            "running-exe.txt": (f"/home/tester/p/ThoronPortable/Application/{OLDER}/thoron", "ran from"),
            "compare_exit": ("1", "profile_check.py"),
            "root-asked.txt": ("123 pkexec", "asked for root"),
            "folders-after-update.txt": (OLDER, "folder after the update"),
        }
        for field, (value, words) in cases.items():
            found = lb.problems(lambda n: {**GOOD, field: value}.get(n, ""), OLDER, NEWER)
            self.assertTrue(any(words in f for f in found), (field, found))


    def test_a_scheduled_run_needs_no_page_but_must_end_by_itself(self):
        good = {**GOOD, "drive-update.json": "", "per-user_exit": "0", "scheduled_exit": "0",
                "scheduled-command.txt": '"/home/tester/.local/share/thoron/thoron" --headless=new '
                                         "--thoron-scheduled-update"}
        self.assertEqual(lb.problems(lambda n: good.get(n, ""), OLDER, NEWER, per_user=True, scheduled=True), [])
        hung = lb.problems(lambda n: {**good, "scheduled_exit": "124"}.get(n, ""), OLDER, NEWER, True, True)
        self.assertTrue(any("did not end by itself" in f for f in hung), hung)
        failed = lb.problems(lambda n: {**good, "per-user_exit": "4"}.get(n, ""), OLDER, NEWER, True, True)
        self.assertTrue(any("per-user install failed" in f for f in failed), failed)

    def test_the_script_runs_the_timers_own_command(self):
        self.assertIn("sed -n 's/^ExecStart=//p' /home/tester/.config/systemd/user/thoron-update.service", lb.SCRIPT)
        self.assertIn("install-for-this-user", lb.SCRIPT)


if __name__ == "__main__":
    unittest.main()
