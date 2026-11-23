# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""Tests of the parts of sandbox_browser_update_check.py that need no Sandbox (ROADMAP P3.20, P3.6)."""
import json
import tempfile
import unittest
from pathlib import Path

from tools.qa import about_updater_states_check as st
from tools.qa import sandbox_browser_update_check as bu
from tools.update import manifest as mf

OLDER, NEWER = "159.0.8154.1300", "159.0.8154.1301"
GOOD = {
    "installed_version": OLDER, "server_running": True, "first_start": True, "first_closed": True,
    "snapshot_before": 0, "texts": ["Checking for updates", "Updating Thoron (40%)", "Updating Thoron (100%)",
                                    "Nearly up to date! Relaunch Thoron to finish updating."],
    "folders_after_update": [OLDER, NEWER], "new_exe_waiting": True, "second_closed": True, "third_start": True,
    "running_version": NEWER, "new_exe_left": False, "text_after": "Thoron is up to date", "marker_kept": True,
    "compare_exit": 0, "done": True,
}


class ProblemTests(unittest.TestCase):
    def test_a_good_run_passes(self):
        self.assertEqual(bu.problems(GOOD, OLDER, NEWER), [])

    def test_each_failure_is_named(self):
        cases = {
            "installed_version": ("", "install:"),
            "texts": (["Checking for updates"], "relaunch"),
            "new_exe_waiting": (False, "in-use update"),
            "running_version": (OLDER, "relaunch: thoron.exe"),
            "new_exe_left": (True, "still there"),
            "text_after": ("Thoron could not update", "not up to date"),
            "marker_kept": (False, "profile: the file"),
            "compare_exit": (1, "profile_check.py"),
        }
        for field, (value, words) in cases.items():
            r = dict(GOOD, **{field: value})
            found = bu.problems(r, OLDER, NEWER)
            self.assertTrue(any(words in f for f in found), (field, found))

    def test_a_line_naming_chromium_is_a_problem(self):
        r = dict(GOOD, texts=["Chromium is up to date"] + GOOD["texts"])
        self.assertTrue(any("Chromium" in f for f in bu.problems(r, OLDER, NEWER)))


class PrepareTests(unittest.TestCase):
    def test_the_manifest_names_the_newer_installer_for_an_installed_copy(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            older, newer = d / "older.exe", d / "newer.exe"
            older.write_bytes(b"older installer")
            newer.write_bytes(b"newer installer")
            spki = bu.prepare(older, newer, d / "work", st.TEST_KEY, OLDER, NEWER, with_python=False)
            www = d / "work/in/www"
            raw, sig = (www / "update.json").read_bytes(), (www / "update.json.sig").read_bytes()
            data = mf.verify(raw, sig, mf.public_key_of(st.TEST_KEY), allowed_hosts=mf.DEFAULT_HOSTS)
            self.assertEqual(data["version"], NEWER)
            self.assertEqual(data["min_updater_version"], OLDER)
            full = data["packages"][st.VARIANT]["installed"]["full"]
            self.assertTrue(full["url"].endswith(f"/v{bu.NEWER_THORON}/thoron-{NEWER}-{st.VARIANT}-installer.exe"))
            self.assertEqual((www / f"thoron-{NEWER}-{st.VARIANT}-installer.exe").read_bytes(), b"newer installer")
            run = (d / "work/in/run.ps1").read_text(encoding="utf-8-sig")
            self.assertIn(spki, run)
            self.assertNotIn("@", run.replace("@(", "").replace("@{", ""))      # every placeholder filled
            self.assertTrue((d / "work/in/tls/server.crt").is_file())
            self.assertIn("server.crt", (d / "work/in/serve.py").read_text(encoding="utf-8"))
            self.assertIn("<Networking>Disable</Networking>", (d / "work/thoron-test.wsb").read_text(encoding="utf-8"))
            json.loads(raw)


if __name__ == "__main__":
    unittest.main()
