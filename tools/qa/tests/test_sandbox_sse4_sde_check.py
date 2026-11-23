# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""The Windows SSE4 check under Intel SDE (ROADMAP P2.7): what passes and what fails, from made-up results and
chip-check reports (the real run is in Windows Sandbox)."""
import shutil
import tempfile
import unittest
from pathlib import Path

from tools.qa import sandbox_sse4_sde_check as sc

GOOD = {"done": True, "sse4-native-png": 1846, "sse4-sde-png": 0, "avx2-sde-png": 0}
ERROR = "TID 0 SDE-ERROR: Executed instruction not valid for specified chip (WESTMERE): 0x1: vxorps xmm0, xmm0, xmm0\n"


class CheckTests(unittest.TestCase):
    def setUp(self):
        self.out = Path(tempfile.mkdtemp())
        self.addCleanup(lambda: shutil.rmtree(self.out, True))

    def reports(self, build, texts):
        for n, text in enumerate(texts):
            (self.out / f"{build}-chip-check.{n}.txt").write_text(text, encoding="utf-8")

    def test_a_clean_sse4_build_and_a_refused_avx2_build_pass(self):
        self.reports("sse4", ["# $eof\n"] * 5)
        self.reports("avx2", [ERROR])
        self.assertEqual(sc.problems(GOOD, self.out), {"sse4, native": [], "sse4, Westmere": [], "avx2, control": []})

    def test_one_invalid_instruction_in_any_process_fails(self):
        self.reports("sse4", ["# $eof\n"] * 4 + [ERROR])
        self.reports("avx2", [ERROR])
        self.assertIn("1 instruction(s) a Westmere lacks", sc.problems(GOOD, self.out)["sse4, Westmere"])

    def test_an_emulation_that_refuses_nothing_or_follows_no_child_fails(self):
        self.reports("sse4", ["# $eof\n"])
        self.reports("avx2", ["# $eof\n"])
        found = sc.problems(GOOD, self.out)
        self.assertTrue(found["avx2, control"])
        self.assertTrue(found["sse4, Westmere"])

    def test_no_page_on_the_real_processor_fails(self):
        self.reports("sse4", ["# $eof\n"] * 5)
        self.reports("avx2", [ERROR])
        self.assertTrue(sc.problems(dict(GOOD, **{"sse4-native-png": 0}), self.out)["sse4, native"])

    def test_the_sandbox_has_no_network_and_reads_the_builds_only(self):
        config = sc.wsb({"in": Path(r"C:\w\in"), "sde": Path(r"C:\sde"), "sse4": Path(r"C:\a"),
                         "avx2": Path(r"C:\b")}, Path(r"C:\o"))
        self.assertIn("<Networking>Disable</Networking>", config)
        self.assertEqual(config.count("<ReadOnly>true</ReadOnly>"), 4)
        self.assertEqual(config.count("<ReadOnly>false</ReadOnly>"), 1)


if __name__ == "__main__":
    unittest.main()
