# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""The parts of sandbox_chrome_passwords_check.py that run without Windows Sandbox."""
import json
import tempfile
import unittest
from pathlib import Path

from tools.qa import sandbox_chrome_passwords_check as cc

PASSED = {"finished": True, "seed": "added", "export_pressed": True, "password_question": True,
          "password_answered": True, "saved": True, "import_pressed": True, "open_dialog": True, "tool_exit": 0,
          "file_left": False,
          "tool_said": "2. The file holds 1 saved password(s).\n4. The file was overwritten and deleted (1 file(s)).",
          "thoron_logins": [["https://example.org/login", "guide-check"]]}


class ProblemTests(unittest.TestCase):
    def test_a_run_that_followed_every_step_passes(self):
        self.assertEqual(cc.problems(PASSED), [])

    def test_each_missed_step_is_named(self):
        bad = json.loads(json.dumps(PASSED))
        bad.update(password_answered=False, file_left=True, thoron_logins=[], tool_exit=1)
        found = cc.problems(bad)
        self.assertIn("password: Windows' password question was not answered", found)
        self.assertIn("wiped: the password file was left", found)
        self.assertIn("tool: the tool ended with 1", found)
        self.assertIn("thoron: the made-up login is not in its password store (0 login(s))", found)
        self.assertEqual(len(found), 4)

    def test_a_run_that_stopped_says_why(self):
        found = cc.problems({"error": "OSError: x"})
        self.assertEqual(found[0], "the script stopped: OSError: x")
        self.assertIn("tool: it did not count the 1 password", found)


class PrepareTests(unittest.TestCase):
    def test_the_sandbox_gets_the_scripts_and_a_password_of_its_own(self):
        with tempfile.TemporaryDirectory() as tmp:
            installer = Path(tmp) / "thoron_159.0.8154.3401_AVX2_mini_installer.exe"
            installer.write_bytes(b"MZ")
            work = Path(tmp) / "work"
            cc.prepare(installer, work)
            for name in ("guide_run.py", "click.ps1", "setpw.ps1", "run.ps1", "known.txt",
                         "install/" + installer.name, "thoron-main/tools/migrate/chrome_passwords.py"):
                self.assertTrue((work / "in" / name).is_file(), name)
            first = (work / "in/known.txt").read_text(encoding="ascii")
            cc.prepare(installer, work)
            self.assertNotEqual((work / "in/known.txt").read_text(encoding="ascii"), first)
            self.assertTrue((work / "in/run.ps1").read_bytes().startswith(b"\xef\xbb\xbf"))


if __name__ == "__main__":
    unittest.main()
