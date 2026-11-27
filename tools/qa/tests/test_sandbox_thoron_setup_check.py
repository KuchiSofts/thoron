# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""The parts of sandbox_thoron_setup_check.py that run without Windows Sandbox."""
import hashlib
import json
import tempfile
import unittest
from pathlib import Path

from tools.qa import about_updater_states_check as st
from tools.qa import sandbox_thoron_setup_check as sc
from tools.update import manifest as mf

PASSED = {"done": True,
          "first": {"exit": "0", "said": "Thoron 0.1.1 is installed.", "folders": "159.0.8154.3400"},
          "next": {"exit": "0", "said": "Thoron 0.1.2 is installed.", "folders": "159.0.8154.3401"},
          "changed": {"exit": "5", "said": "The download is not the installer Thoron's signed release names, so it "
                                           "was deleted and nothing was installed.", "folders": "159.0.8154.3401"},
          "forged": {"exit": "2", "said": "Thoron Setup cannot verify the release (bad_signature).",
                     "folders": "159.0.8154.3401"}}
VERSIONS = {"first": "159.0.8154.3400", "next": "159.0.8154.3401", "newer": "159.0.8154.3402"}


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
        bad["changed"] = {"exit": "0", "folders": "159.0.8154.3401,159.0.8154.3402", "said": "is installed"}
        bad["next"] = {"exit": "4", "folders": "159.0.8154.3400", "said": "could not reach"}
        bad["forged"]["said"] = "something else"
        found = sc.problems(bad, VERSIONS)
        self.assertEqual(len(found), 5, found)
        self.assertTrue(any(f.startswith("changed: 159.0.8154.3402 was installed") for f in found))
        self.assertTrue(any("could not reach" in f for f in found))
        self.assertIn("forged: Setup's message does not say 'cannot verify the release': 'something else'", found)

    def test_the_version_comes_from_the_installers_name(self):
        self.assertEqual(sc.installer_version(Path("thoron_159.0.8154.3401_AVX2_mini_installer.exe")),
                         "159.0.8154.3401")
        with self.assertRaises(ValueError):
            sc.installer_version(Path("mini_installer.exe"))


if __name__ == "__main__":
    unittest.main()
