# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""Tests of the parts of sandbox_browser_update_check.py that need no Sandbox (ROADMAP P3.20, P3.6)."""
import json
import re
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


class ReportTests(unittest.TestCase):
    def test_the_report_passes_release_prepares_gate(self):
        # the lines thoron-release release prepare --installed-update-check reads; its own test of the gate
        # (test_the_report_of_the_sandbox_browser_update_check_passes) holds this report as report_text writes it
        text = bu.report_text(f"thoron_{OLDER}_AVX2_mini_installer.exe", OLDER, NEWER, False, [])
        self.assertRegex(text, rf"(?m)^Build: {re.escape(NEWER)}$")
        self.assertRegex(text, rf"(?m)^From: {re.escape(OLDER)}$")
        self.assertRegex(text, r"(?m)^Previous installer: \S+\.exe$")
        self.assertRegex(text, r"(?m)^SANDBOX BROWSER UPDATE CHECK: PASSED$")
        failed = bu.report_text("x.exe", OLDER, NEWER, True, ["update: no relaunch"])
        self.assertNotRegex(failed, r"(?m)^SANDBOX BROWSER UPDATE CHECK: PASSED$")


class NtlmProxyTests(unittest.TestCase):
    """ROADMAP P4.3: the stand-in proxy that asks for a Windows (NTLM) sign-in."""

    def challenge(self) -> bytes:
        import base64, os, re, struct, time  # noqa: F401  (the function's own imports)
        source = re.search(r"\ndef challenge\(\):.*?\n(?=\n\nclass )", bu.SERVE, re.S).group(0)
        space = {"struct": struct, "time": time, "os": os}
        exec(source, space)
        return space["challenge"]()

    def test_the_challenge_is_a_well_formed_ntlm_type_2(self):
        import struct
        msg = self.challenge()
        self.assertEqual(msg[:8], b"NTLMSSP\0")
        self.assertEqual(struct.unpack("<I", msg[8:12])[0], 2)
        name_len, _, name_off = struct.unpack("<HHI", msg[12:20])
        info_len, _, info_off = struct.unpack("<HHI", msg[40:48])
        self.assertEqual(msg[name_off:name_off + name_len].decode("utf-16-le"), "THORONTEST")
        self.assertEqual(info_off + info_len, len(msg))
        flags = struct.unpack("<I", msg[20:24])[0]
        self.assertTrue(flags & 0x00800000 and flags & 0x00000200)       # target info, NTLM
        # the target info ends with MsvAvEOL
        self.assertEqual(msg[-4:], b"\0\0\0\0")

    def test_the_proxy_findings(self):
        good = dict(GOOD, proxy=["10:00:00 asked for an NTLM sign-in", "10:00:00 NTLM message 1",
                                 "10:00:00 NTLM message 3", "10:00:00 tunnel to github.com:443"])
        self.assertEqual(bu.problems(good, OLDER, NEWER, ntlm_proxy=True), [])
        no_sign_in = dict(GOOD, proxy=["10:00:00 tunnel to github.com:443"])
        self.assertTrue(any("NTLM message 3" in f for f in bu.problems(no_sign_in, OLDER, NEWER, ntlm_proxy=True)))

    def test_the_log_never_holds_what_the_sign_in_sent(self):
        # the NTLM answer carries the account's name: the proxy notes only which message came
        self.assertNotIn("proxy_note(message", bu.SERVE)
        self.assertNotIn("proxy_note(auth", bu.SERVE)


class PrepareTests(unittest.TestCase):
    def test_through_the_sign_in_proxy_there_is_no_direct_route(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            older, newer = d / "older.exe", d / "newer.exe"
            older.write_bytes(b"o")
            newer.write_bytes(b"n")
            bu.prepare(older, newer, d / "work", st.TEST_KEY, OLDER, NEWER, with_python=False, ntlm_proxy=True)
            run = (d / "work/in/run.ps1").read_text(encoding="utf-8-sig")
            self.assertIn("--proxy-server=http://127.0.0.1:3128", run)
            self.assertNotIn("MAP github.com", run)
            self.assertIn("'ntlm'", run)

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
