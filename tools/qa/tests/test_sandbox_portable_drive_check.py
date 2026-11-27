# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""The parts of sandbox_portable_drive_check.py that run without Windows Sandbox."""
import unittest

from tools.qa import sandbox_portable_drive_check as pd

PASSED = {"done": True, "exfat_disk": "0", "exfat_formatted": True, "exfat_letter": True, "portable_exfat": "0",
          "update_exfat": "0", "fat32_disk": "0", "fat32_formatted": True, "fat32_letter": True,
          "portable_fat32": "0", "update_fat32": "0", "events": "0"}
LOGS = {"portable-exfat": "...\nPORTABLE CHECK: PASSED\n", "update-exfat": "PORTABLE UPDATE CHECK: PASSED",
        "portable-fat32": "PORTABLE CHECK: PASSED", "update-fat32": "PORTABLE UPDATE CHECK: PASSED",
        "events": "PASS  first: ...\nPORTABLE DRIVE EVENTS: PASSED"}


class ProblemTests(unittest.TestCase):
    def test_both_checks_on_both_drives_pass(self):
        self.assertEqual(pd.problems(PASSED, LOGS), [])

    def test_a_failed_check_is_named_with_its_last_lines(self):
        logs = dict(LOGS, **{"update-fat32": "rollback: the profile differs\nPORTABLE UPDATE CHECK: FAILED (1 problem(s))"})
        found = pd.problems(dict(PASSED, update_fat32="1"), logs)
        self.assertEqual(len(found), 1)
        self.assertTrue(found[0].startswith("update on fat32: exit 1; rollback: the profile differs"))

    def test_a_disk_that_was_not_made_skips_its_checks(self):
        found = pd.problems(dict(PASSED, exfat_disk="1", exfat_formatted=False), LOGS)
        self.assertEqual(found, ["exfat: the virtual disk was not made on U: (diskpart '1')"])

    def test_an_exit_0_without_the_pass_line_is_not_a_pass(self):
        found = pd.problems(PASSED, dict(LOGS, **{"portable-exfat": "PORTABLE CHECK: does not apply here"}))
        self.assertEqual(len(found), 1)


class EventsTests(unittest.TestCase):
    def test_a_failed_event_is_named(self):
        logs = dict(LOGS, events="FAIL  protected: a browser ran on a profile it cannot write\n"
                                 "PORTABLE DRIVE EVENTS: FAILED")
        self.assertEqual(pd.problems(dict(PASSED, events="1"), logs),
                         ["events: protected: a browser ran on a profile it cannot write"])

    def test_the_events_refuse_outside_windows_sandbox(self):
        import os
        from unittest import mock
        from tools.qa import portable_drive_events as ev
        with mock.patch.dict(os.environ, {"USERNAME": "someone"}), mock.patch("builtins.print"), \
                mock.patch.object(ev, "run") as run:
            code = ev.main(["--chrome-bin", "c", "--launcher", "l", "--updater", "u", "--work", "w"])
        self.assertEqual(code, 2 if os.name == "nt" else 0)
        run.assert_not_called()


if __name__ == "__main__":
    unittest.main()
