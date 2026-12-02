# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""The parts of sandbox_chrome_passwords_check.py that run without Windows Sandbox."""
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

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
            cc.prepare(installer, work, installer)
            for name in ("guide_run.py", "click.ps1", "setpw.ps1", "run.ps1", "known.txt",
                         "install/" + installer.name, "thoron-chrome-passwords.exe"):
                self.assertTrue((work / "in" / name).is_file(), name)
            first = (work / "in/known.txt").read_text(encoding="ascii")
            self.assertTrue((work / cc.WSB).is_file())
            cc.prepare(installer, work, installer)                    # a work folder of this check is made again
            self.assertNotEqual((work / "in/known.txt").read_text(encoding="ascii"), first)
            self.assertTrue((work / "in/run.ps1").read_bytes().startswith(b"\xef\xbb\xbf"))

    def test_a_folder_of_something_else_is_not_emptied(self):
        with tempfile.TemporaryDirectory() as tmp:
            installer = Path(tmp) / "thoron_mini_installer.exe"
            installer.write_bytes(b"MZ")
            work = Path(tmp) / "Documents"
            (work / "sub").mkdir(parents=True)
            kept = work / "sub" / "letter.txt"
            kept.write_text("mine", encoding="utf-8")
            with self.assertRaises(cc.NotAWorkFolder) as caught:
                cc.prepare(installer, work, installer)
            self.assertIn(cc.WSB, str(caught.exception))
            self.assertEqual(kept.read_text(encoding="utf-8"), "mine")
            self.assertEqual(sorted(p.name for p in work.iterdir()), ["sub"])
            with self.assertRaises(cc.NotAWorkFolder):     # a file is not a folder to fill either
                cc.prepare(installer, kept, installer)
            self.assertTrue(kept.is_file())


class StartTests(unittest.TestCase):
    """main() starts nothing when Windows Sandbox is off or one is open already (its end would close that one)."""

    def main_with(self, sandbox: str, running: bool) -> tuple[int, mock.Mock]:
        with mock.patch.object(cc.sb, "SANDBOX", sandbox), \
                mock.patch.object(cc.sb, "_sandbox_running", return_value=running), \
                mock.patch.object(cc, "prepare") as prepare, mock.patch.object(cc, "run") as run, \
                mock.patch("builtins.print") as said:
            code = cc.main(["--installer", "setup.exe", "--tool", "tool.exe", "--work", "work"])
        self.assertFalse(prepare.called)
        self.assertFalse(run.called)
        return code, said

    def test_no_sandbox_starts_when_it_is_off(self):
        code, said = self.main_with(str(Path(__file__).parent / "no-WindowsSandbox.exe"), False)
        self.assertEqual(code, 1)
        self.assertIn("Windows Sandbox is not on", said.call_args.args[0])

    def test_no_sandbox_starts_when_one_is_open(self):
        code, said = self.main_with(__file__, True)
        self.assertEqual(code, 1)
        self.assertIn("open already", said.call_args.args[0])

    def test_a_folder_of_something_else_stops_the_check(self):
        with mock.patch.object(cc.sb, "SANDBOX", __file__), \
                mock.patch.object(cc.sb, "_sandbox_running", return_value=False), \
                mock.patch.object(cc, "prepare", side_effect=cc.NotAWorkFolder("not ours")), \
                mock.patch.object(cc, "run") as run, mock.patch("builtins.print") as said:
            self.assertEqual(cc.main(["--installer", "setup.exe", "--tool", "tool.exe", "--work", "work"]), 1)
        self.assertFalse(run.called)
        self.assertIn("NOT STARTED (not ours)", said.call_args.args[0])


class InsideTests(unittest.TestCase):
    """The scripts that run inside the Sandbox install Chrome, change the account's password, copy a profile over
    Chrome's own and shut the PC down: they stop at once anywhere else."""
    INSIDE = Path(cc.__file__).resolve().parent / "sandbox_chrome_passwords"

    def test_run_ps1_checks_the_account_first(self):
        lines = (self.INSIDE / "run.ps1").read_text(encoding="utf-8").splitlines()
        first = next(line for line in lines if line.strip() and not line.lstrip().startswith("#"))
        self.assertEqual(first, "if ($env:USERNAME -ne 'WDAGUtilityAccount') { 'only inside Windows Sandbox'; exit 1 }")

    def test_guide_run_checks_the_account_before_it_reads_anything(self):
        text = (self.INSIDE / "guide_run.py").read_text(encoding="utf-8")
        guard = text.index('if os.environ.get("USERNAME", "").casefold() != "wdagutilityaccount":')
        self.assertLess(guard, text.index("known.txt"))
        self.assertLess(guard, text.index("from tools.qa import cdp"))

    @unittest.skipUnless(sys.platform == "win32", "the script is for Windows")
    @unittest.skipIf(Path(r"C:\ThoronTest\in").exists(), "a Sandbox work folder is mapped at the script's own path")
    def test_guide_run_refuses_another_account(self):
        # without C:\ThoronTest\in the script could not get past its imports even with a broken check
        env = dict(os.environ, USERNAME="someone")
        r = subprocess.run([sys.executable, "-I", str(self.INSIDE / "guide_run.py")], capture_output=True,
                           text=True, env=env, timeout=60)
        self.assertEqual(r.returncode, 1)
        self.assertEqual(r.stderr.strip(), "only inside Windows Sandbox")
        self.assertEqual(r.stdout, "")


if __name__ == "__main__":
    unittest.main()
