# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""Tests of passphrase_memory_check.py's memory search, on this test's own process (Windows only)."""
import ctypes
import os
import secrets
import subprocess
import sys
import time
import unittest

from tools.qa import passphrase_memory_check as pm


@unittest.skipUnless(os.name == "nt", "the memory search reads a Windows process")
class FindTests(unittest.TestCase):
    def test_a_string_in_this_process_is_found_and_only_its_place_is_told(self):
        planted = f"planted {secrets.token_hex(8)}"
        keep = ctypes.create_unicode_buffer(planted)          # UTF-16, as a window's text is
        found = pm.find_in_process(os.getpid(), {"UTF-16": planted.encode("utf-16-le")})
        self.assertTrue(found, "the planted text was not found")
        self.assertTrue(all("UTF-16 in " in line for line in found), found)
        self.assertFalse(any(planted in line for line in found), "a found line holds the text itself")
        del keep

    def test_a_string_another_process_never_had_is_not_found_there(self):
        # this process holds the needle itself, so the search looks into an idle child that never saw it
        child = subprocess.Popen([sys.executable, "-I", "-c", "import time; time.sleep(30)"])
        try:
            time.sleep(1)
            needle = f"absent {secrets.token_hex(8)}"
            found = pm.find_in_process(child.pid, {"UTF-16": needle.encode("utf-16-le"),
                                                   "UTF-8": needle.encode("utf-8")})
            self.assertEqual(found, [])
        finally:
            child.kill()
            child.wait()


if __name__ == "__main__":
    unittest.main()
