# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""The parts of sandbox_thoron_setup_check.py that run without Windows Sandbox."""
import hashlib
import json
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from tools.qa import about_updater_states_check as st
from tools.qa import sandbox_thoron_setup_check as sc
from tools.update import manifest as mf

PASSED = {"done": True,
          "first": {"exit": "0", "said": "Thoron 0.1.1 is installed.", "folders": "159.0.8154.3400",
                    "temp_left": "0"},
          "next": {"exit": "0", "said": "Thoron 0.1.2 is installed.", "folders": "159.0.8154.3401", "temp_left": "0"},
          "changed": {"exit": "5", "said": "The download is not the installer Thoron's signed release names, so it "
                                           "was deleted and nothing was installed.", "folders": "159.0.8154.3401",
                      "temp_left": "0"},
          "forged": {"exit": "2", "said": "Thoron Setup cannot verify the release (bad_signature).",
                     "folders": "159.0.8154.3401", "temp_left": "0"}}
VERSIONS = {"first": "159.0.8154.3400", "next": "159.0.8154.3401", "newer": "159.0.8154.3402"}
FIRST, NEXT = "thoron_159.0.8154.3400_AVX2_mini_installer.exe", "thoron_159.0.8154.3401_AVX2_mini_installer.exe"


class StepFolderTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.www = Path(self.tmp.name)
        self.public = mf.public_key_of(st.TEST_KEY)

    def tearDown(self):
        self.tmp.cleanup()

    def load(self, step):
        folder = self.www / step
        raw, sig = (folder / mf.MANIFEST_NAME).read_bytes(), (folder / mf.SIGNATURE_NAME).read_bytes()
        return raw, sig, folder

    def test_a_release_names_its_installer_and_holds_its_signature(self):
        sc.step_folder(self.www, "first", "159.0.8154.3400", "0.1.1", b"installer A", "a.exe", st.TEST_KEY,
                       "159.0.8154.3400")
        raw, sig, folder = self.load("first")
        self.assertTrue(mf.signature_holds(raw, sig, self.public))
        entry = json.loads(raw)["packages"][sc.VARIANT]["installed"]["full"]
        self.assertEqual(entry["sha256"], hashlib.sha256(b"installer A").hexdigest())
        self.assertEqual(entry["url"], "https://github.com/KuchiSofts/thoron/releases/download/v0.1.1/a.exe")
        self.assertEqual(sorted(p.name for p in folder.iterdir()), ["a.exe", mf.MANIFEST_NAME, mf.SIGNATURE_NAME])

    def test_a_changed_installer_differs_from_what_the_signed_manifest_names(self):
        sc.step_folder(self.www, "changed", "159.0.8154.3402", "0.1.3", b"installer B!", "b.exe", st.TEST_KEY,
                       "159.0.8154.3400", named=b"installer B.")
        raw, sig, folder = self.load("changed")
        self.assertTrue(mf.signature_holds(raw, sig, self.public))
        entry = json.loads(raw)["packages"][sc.VARIANT]["installed"]["full"]
        self.assertEqual(entry["size"], (folder / "b.exe").stat().st_size)
        self.assertNotEqual(entry["sha256"], hashlib.sha256((folder / "b.exe").read_bytes()).hexdigest())

    def test_a_forged_manifest_does_not_hold_its_signature(self):
        sc.step_folder(self.www, "forged", "159.0.8154.3402", "0.1.3", b"installer B", "b.exe", st.TEST_KEY,
                       "159.0.8154.3400", forge=True)
        raw, sig, _ = self.load("forged")
        self.assertFalse(mf.signature_holds(raw, sig, self.public))


class ProblemTests(unittest.TestCase):
    def test_a_run_where_every_step_did_what_it_should_passes(self):
        self.assertEqual(sc.problems(PASSED, VERSIONS), [])

    def test_each_wrong_outcome_is_named(self):
        bad = json.loads(json.dumps(PASSED))
        bad["changed"] = {"exit": "0", "folders": "159.0.8154.3401,159.0.8154.3402", "said": "is installed",
                          "temp_left": "0"}
        bad["next"] = {"exit": "4", "folders": "159.0.8154.3401", "said": "could not reach", "temp_left": "0"}
        bad["forged"]["said"] = "something else"
        found = sc.problems(bad, VERSIONS)
        self.assertEqual(len(found), 4, found)
        self.assertIn("changed: the version folders are ['159.0.8154.3401', '159.0.8154.3402'], not "
                      "['159.0.8154.3401'] as after next", found)
        self.assertTrue(any("could not reach" in f for f in found))
        self.assertIn("forged: Setup's message does not say 'cannot verify the release (bad_signature)': "
                      "'something else'", found)

    def test_forged_needs_a_bad_signature_not_any_failed_verification(self):
        bad = json.loads(json.dumps(PASSED))
        bad["forged"]["said"] = "Thoron Setup cannot verify the release (expired)."
        self.assertEqual(sc.problems(bad, VERSIONS),
                         ["forged: Setup's message does not say 'cannot verify the release (bad_signature)': "
                          "'Thoron Setup cannot verify the release (expired).'"])

    def test_changed_and_forged_may_not_remove_a_version_either(self):
        bad = json.loads(json.dumps(PASSED))
        bad["forged"]["folders"] = ""
        self.assertEqual(sc.problems(bad, VERSIONS),
                         ["forged: the version folders are [], not ['159.0.8154.3401'] as after next"])

    def test_a_download_left_in_setups_folder_is_named(self):
        bad = json.loads(json.dumps(PASSED))
        bad["changed"]["temp_left"] = "1"
        del bad["forged"]["temp_left"]
        self.assertEqual(sc.problems(bad, VERSIONS),
                         ["changed: Setup's download folder (%TEMP%\\ThoronSetup) is not empty after it ('1' left)",
                          "forged: Setup's download folder (%TEMP%\\ThoronSetup) is not empty after it (None left)"])

    def test_the_sandbox_script_records_what_setup_left_behind(self):
        self.assertIn("temp_left = \"$left\"", sc.RUN)
        self.assertIn("Join-Path $env:TEMP 'ThoronSetup'", sc.RUN)

    def test_the_version_comes_from_the_installers_name(self):
        self.assertEqual(sc.installer_version(Path("thoron_159.0.8154.3401_AVX2_mini_installer.exe")),
                         "159.0.8154.3401")
        with self.assertRaises(ValueError):
            sc.installer_version(Path("mini_installer.exe"))


class PrepareTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        self.work = self.root / "work"
        self.setup = self.root / "thoron_setup_for_tests.exe"
        self.setup.write_bytes(b"setup")
        for name in (FIRST, NEXT):
            (self.root / name).write_bytes(b"installer " + name.encode())

    def tearDown(self):
        self.tmp.cleanup()

    def prepare(self, first=FIRST, nxt=NEXT):
        return sc.prepare(self.work, self.setup, self.root / first, self.root / nxt)

    def test_the_sandbox_script_stops_outside_the_sandbox_account(self):
        self.assertEqual(self.prepare(), VERSIONS)
        script = (self.work / "in" / "run.ps1").read_text(encoding="utf-8-sig")
        self.assertEqual(script.splitlines()[0],
                         "if ($env:USERNAME -ne 'WDAGUtilityAccount') { 'only inside Windows Sandbox'; exit 2 }")

    def test_next_must_be_newer_than_first(self):
        (self.work / "keep").mkdir(parents=True)
        for first, nxt in ((FIRST, FIRST), (NEXT, FIRST)):
            with self.subTest(first=first, next=nxt), self.assertRaisesRegex(ValueError, "is not newer than"):
                self.prepare(first, nxt)
        self.assertTrue((self.work / "keep").is_dir())          # refused before anything was deleted

    def test_a_work_folder_with_other_files_is_not_deleted(self):
        self.work.mkdir()
        (self.work / "notes.txt").write_text("mine", encoding="utf-8")
        (self.work / "in").mkdir()
        with self.assertRaisesRegex(ValueError, r"holds more than this check writes there \(notes.txt\)"):
            self.prepare()
        self.assertEqual((self.work / "notes.txt").read_text(encoding="utf-8"), "mine")

    def test_a_work_folder_that_is_a_file_is_refused(self):
        self.work.write_text("a file", encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "is not a folder"):
            self.prepare()
        self.assertTrue(self.work.is_file())

    def test_a_work_folder_of_an_earlier_run_is_made_again(self):
        (self.work / "out").mkdir(parents=True)
        (self.work / "out" / "results.json").write_text("{}", encoding="utf-8")
        (self.work / "in").mkdir()
        (self.work / "thoron-setup.wsb").write_text("<Configuration/>", encoding="utf-8")
        self.prepare()
        self.assertEqual(sorted(p.name for p in self.work.iterdir()), ["in", "out"])
        self.assertEqual(list((self.work / "out").iterdir()), [])


class SandboxGuardTests(unittest.TestCase):
    ARGS = ["--setup", "s.exe", "--first", FIRST, "--next", NEXT, "--work", "w"]

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.sandbox = Path(self.tmp.name) / "WindowsSandbox.exe"
        self.sandbox.write_bytes(b"")

    def tearDown(self):
        self.tmp.cleanup()

    def test_a_sandbox_that_already_runs_is_not_touched(self):
        with mock.patch.object(sc.sb, "SANDBOX", str(self.sandbox)), \
                mock.patch.object(sc.sb, "_sandbox_running", return_value=True), \
                mock.patch.object(sc, "prepare") as prepare, mock.patch.object(sc.subprocess, "Popen") as popen, \
                mock.patch.object(sc.sb, "close_sandbox") as close, mock.patch("builtins.print") as said:
            self.assertEqual(sc.main(self.ARGS), 2)
            self.assertEqual(sc.run(Path(self.tmp.name), 1)["error"],
                             "a Windows Sandbox already runs; only one can, and this check closes its own at the end")
        prepare.assert_not_called()
        popen.assert_not_called()
        close.assert_not_called()
        self.assertIn("refused", said.call_args_list[0].args[0])

    def test_nothing_starts_without_windows_sandbox(self):
        with mock.patch.object(sc.sb, "SANDBOX", str(Path(self.tmp.name) / "missing.exe")), \
                mock.patch.object(sc.sb, "_sandbox_running") as running, mock.patch.object(sc, "prepare") as prepare, \
                mock.patch("builtins.print"):
            self.assertEqual(sc.main(self.ARGS), 2)
        running.assert_not_called()
        prepare.assert_not_called()

    def test_a_refused_work_folder_ends_the_check(self):
        with mock.patch.object(sc.sb, "SANDBOX", str(self.sandbox)), \
                mock.patch.object(sc.sb, "_sandbox_running", return_value=False), \
                mock.patch.object(sc, "prepare", side_effect=ValueError("--work w holds more")), \
                mock.patch.object(sc, "run") as run, mock.patch("builtins.print") as said:
            self.assertEqual(sc.main(self.ARGS), 2)
        run.assert_not_called()
        said.assert_called_once_with("THORON SETUP CHECK: refused (--work w holds more)")


if __name__ == "__main__":
    unittest.main()
