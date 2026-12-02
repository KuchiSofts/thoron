# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""Tests of what sandbox_import_extensions_check.py makes of the Sandbox's results (I5 of the threat model)."""
import ast
import json
import unittest

from tools.qa import sandbox_import_extensions_check as ie

GOOD = {
    "installed": True, "done": True,
    "thorium_before": json.dumps({"listed": True, "disable_reasons": None, "state": 1}),
    "status": "succeeded",
    "report": json.dumps({"format": 1, "source": "Thorium", "imported": {"extensions_to_install_from_the_store": 1},
                          "left_out": {}}),
    "extension": json.dumps([{"name": "Dark Reader", "state": "DISABLED", "location": "FROM_STORE"}]),
    "thoron_after": json.dumps({"listed": True, "disable_reasons": [ie.REMOTE_INSTALL], "state": None}),
    "menu": ["Dark Reader was added remotely"], "bubble": [],
    "thorium_after": json.dumps({"listed": True, "disable_reasons": None, "state": 1}),
}


def failures(changes: dict) -> list[str]:
    return [f for issues in ie.problems({**GOOD, **changes}).values() for f in issues]


class ProblemTests(unittest.TestCase):
    def test_a_good_run_passes(self):
        self.assertEqual(failures({}), [])

    def test_an_extension_that_is_on_fails(self):
        found = failures({"extension": json.dumps([{"name": "Dark Reader", "state": "ENABLED"}])})
        self.assertTrue(any("not off" in f for f in found), found)

    def test_another_disable_reason_is_not_enough(self):
        found = failures({"thoron_after": json.dumps({"listed": True, "disable_reasons": [1 << 2]})})
        self.assertTrue(any("remote install" in f for f in found), found)

    def test_the_menu_must_name_the_extension(self):
        found = failures({"menu": ["Other was added remotely"], "bubble": "Settings"})
        self.assertTrue(any("no menu entry names 'Dark Reader'" in f for f in found), found)
        self.assertEqual(failures({"menu": [], "bubble": "Dark Reader was added remotely"}), [])

    def test_no_extension_from_the_store_and_no_count_fail(self):
        found = failures({"extension": "[]", "report": json.dumps({"imported": {}})})
        self.assertTrue(any("did not come from the store" in f for f in found), found)
        self.assertTrue(any("counts no extension" in f for f in found), found)

    def test_the_source_must_keep_it(self):
        found = failures({"thorium_after": json.dumps({"listed": False})})
        self.assertTrue(any("Thorium's profile no longer lists" in f for f in found), found)


class ScriptTests(unittest.TestCase):
    def test_the_data_script_parses_and_the_run_names_the_extension(self):
        ast.parse(ie.DATA)
        self.assertIn(ie.EXTENSION, ie.RUN)
        self.assertNotIn("@EXTENSION@", ie.RUN)
        self.assertIn("--lang=en-US", ie.RUN)


if __name__ == "__main__":
    unittest.main()
