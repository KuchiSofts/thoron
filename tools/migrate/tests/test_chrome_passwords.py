# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""Guided import of Chrome's passwords (ROADMAP P3.17): the file is checked, then overwritten and deleted."""
import os
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from tools.migrate import chrome_passwords as cp

CSV = ("name,url,username,password,note\r\n"
       "bank.example,https://bank.example/login,someone@example.com,s3cret-pass-value,\r\n"
       "mail.example,https://mail.example/,me@example.org,another-secret,\r\n")
OTHER = "date,payee,amount\r\n2026-01-01,shop,12.00\r\n"


def setUpModule():
    # every file of these tests is in the system's temporary folder: here it stands for the person's own folders
    patcher = mock.patch.object(cp, "own_folders", lambda: Path(tempfile.gettempdir()))
    patcher.start()
    unittest.addModuleCleanup(patcher.stop)


class FileTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        self.chrome = self.write("Programs/chrome.exe", "MZ")
        self.thoron = self.write("Programs/thoron.exe", "MZ")

    def tearDown(self):
        self.tmp.cleanup()

    def write(self, rel: str, text: str = CSV) -> Path:
        path = self.root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8", newline="")
        return path

    def guide(self, answers, said=None, open_browser=None) -> int:
        answers = iter(answers)

        def ask(_):
            answer = next(answers)
            if isinstance(answer, BaseException):
                raise answer
            return answer

        with mock.patch.object(cp, "_open_browser", open_browser or mock.Mock()):
            return cp.guide(self.chrome, self.thoron, ask=ask, say=(said if said is not None else []).append)

    def test_chrome_s_file_is_counted_without_reading_values(self):
        self.assertEqual(cp.check_file(self.write("Downloads/Chrome Passwords.csv")), 2)

    def test_another_file_is_refused(self):
        for text in ("a,b,c\r\n1,2,3\r\n", "name,url,username,password\r\n", ""):
            with self.assertRaises(cp.PasswordFileError):
                cp.check_file(self.write("Downloads/x.csv", text))
        with self.assertRaises(cp.PasswordFileError):
            cp.check_file(self.root / "none.csv")

    def test_a_synced_folder_is_refused(self):
        for folder in ("OneDrive", "OneDrive - Company", "Google Drive/My Drive", "Dropbox", "iCloud Drive"):
            path = self.write(f"{folder}/Chrome Passwords.csv")
            with self.assertRaises(cp.PasswordFileError) as caught:
                cp.check_file(path)
            self.assertIn("cloud", str(caught.exception))
        self.assertIsNone(cp.synced_folder(self.root / "Downloads" / "x.csv"))

    def test_more_synced_folders_are_refused(self):
        for folder in ("iCloudDrive", "Proton Drive", "Proton Drive/someone", "Nextcloud"):
            with self.assertRaises(cp.PasswordFileError, msg=folder) as caught:
                cp.check_file(self.write(f"{folder}/Chrome Passwords.csv"))
            self.assertIn("cloud", str(caught.exception))

    def test_a_file_outside_the_person_s_own_folders_is_refused(self):
        path = self.write("Public/Chrome Passwords.csv")
        home = self.root / "Users" / "someone"
        with mock.patch.object(cp, "own_folders", lambda: home):
            with self.assertRaises(cp.PasswordFileError) as caught:
                cp.check_file(path)
            self.assertIn("own folders", str(caught.exception))
            # it names where to move it: the person's own folders, not Downloads (which may be on another drive)
            self.assertIn(f"into a folder under {home}", str(caught.exception))
            self.assertIn("such as Documents", str(caught.exception))
            self.assertNotIn("Downloads", str(caught.exception))
            inside = self.write("Users/someone/Downloads/Chrome Passwords.csv")
            self.assertEqual(cp.check_file(inside), 2)
        self.assertTrue(path.is_file())                    # a refused file is left as it is

    def test_the_file_is_overwritten_before_it_is_deleted(self):
        path = self.write("Downloads/Chrome Passwords.csv")
        size = path.stat().st_size
        seen = {}
        real_unlink = Path.unlink

        def unlink(self_path, *args, **kwargs):
            data = self_path.read_bytes()
            seen["size"] = len(data)
            seen["data"] = data
            return real_unlink(self_path, *args, **kwargs)

        with mock.patch.object(Path, "unlink", unlink):
            self.assertTrue(cp.wipe(path))
        self.assertFalse(path.exists())
        # what was on the disk just before the delete: nothing left of the content
        self.assertEqual(seen["size"], 0)
        self.assertGreater(size, 0)

    def test_the_overwrite_replaces_every_byte(self):
        path = self.write("Downloads/Chrome Passwords.csv")
        before = path.read_bytes()
        # the file as it is after the first flush to the disk, before it is cut to nothing
        calls = []
        real_fsync = os.fsync

        def fsync(fd):
            real_fsync(fd)
            if not calls:
                calls.append(path.read_bytes())

        with mock.patch.object(os, "fsync", fsync):
            cp.wipe(path)
        overwritten = calls[0]
        self.assertEqual(len(overwritten), len(before))
        self.assertNotIn(b"s3cret-pass-value", overwritten)
        self.assertNotIn(b"someone@example.com", overwritten)
        self.assertNotEqual(overwritten, before)

    def test_copies_beside_it_go_too(self):
        path = self.write("Downloads/Chrome Passwords.csv")
        copy = self.write("Downloads/Chrome Passwords (1).csv")
        other = self.write("Downloads/Other.csv", "x")
        self.assertEqual(cp.leftovers(path), [copy])
        said = []
        self.assertEqual(self.guide([str(path), ""], said), 0)
        self.assertFalse(path.exists())
        self.assertFalse(copy.exists())
        self.assertTrue(other.exists())
        self.assertTrue(any("2 saved password(s)" in s for s in said))
        self.assertTrue(any("overwritten and deleted (2 file(s))" in s for s in said))
        # a browser drops a chrome:// page from its command line, so the person is told the address to type
        self.assertTrue(any(s.startswith("1. Chrome opens. Type chrome://password-manager/settings") for s in said))
        self.assertTrue(any(s.startswith("3. Thoron opens. Type chrome://password-manager/settings") for s in said))
        self.assertFalse(any("s3cret" in s or "@example" in s for s in said))

    def test_given_a_numbered_copy_the_original_goes_too(self):
        original = self.write("Downloads/Chrome Passwords.csv")
        given = self.write("Downloads/Chrome Passwords (1).csv")
        second = self.write("Downloads/Chrome Passwords (2).csv")
        self.assertCountEqual(cp.leftovers(given), [original, second])
        self.assertEqual(self.guide([str(given), ""]), 0)
        for path in (original, given, second):
            self.assertFalse(path.exists(), path.name)

    def test_only_chrome_s_copies_are_wiped(self):
        path = self.write("Downloads/export.csv")
        statement = self.write("Downloads/export (bank statement).csv")
        numbered = self.write("Downloads/export (2).csv", OTHER)      # the right name, other columns
        longer = self.write("Downloads/export old.csv")
        folder = self.root / "Downloads" / "export (3).csv"
        folder.mkdir()
        self.assertEqual(cp.leftovers(path), [])
        self.assertEqual(self.guide([str(path), ""]), 0)
        self.assertFalse(path.exists())
        self.assertEqual(statement.read_bytes(), CSV.encode())
        self.assertEqual(numbered.read_bytes(), OTHER.encode())
        self.assertTrue(longer.exists())
        self.assertTrue(folder.is_dir())

    def test_a_name_with_brackets_is_matched_as_it_is(self):
        path = self.write("Downloads/pw [old].csv")
        copy = self.write("Downloads/pw [old] (1).csv")
        lookalike = self.write("Downloads/pw o (1).csv")              # what [old] would match as a pattern
        self.assertEqual(cp.leftovers(path), [copy])
        self.assertTrue(lookalike.exists())

    def test_a_link_beside_it_is_not_followed(self):
        path = self.write("Downloads/Chrome Passwords.csv")
        target = self.write("Elsewhere/kept.csv")
        link = self.root / "Downloads" / "Chrome Passwords (1).csv"
        try:
            os.symlink(target, link)
        except (OSError, NotImplementedError) as exc:
            self.skipTest(f"no symbolic link can be made here: {exc}")
        self.assertEqual(cp.leftovers(path), [])
        self.assertEqual(self.guide([str(path), ""]), 0)
        self.assertFalse(path.exists())
        self.assertEqual(target.read_bytes(), CSV.encode())
        self.assertTrue(link.is_symlink())

    def test_a_refused_file_is_left_for_the_person(self):
        path = self.write("OneDrive/Chrome Passwords.csv")
        self.assertEqual(self.guide([str(path)]), 1)
        self.assertTrue(path.exists())

    def test_a_program_that_is_not_there_is_named_before_anything_starts(self):
        missing = self.root / "Program Files" / "Thoron" / "Application" / "thoron.exe"
        said, opened = [], mock.Mock()
        with mock.patch.object(cp, "_open_browser", opened):
            code = cp.guide(self.chrome, missing, ask=lambda _: self.fail("asked"), say=said.append)
        self.assertEqual(code, 1)
        self.assertFalse(opened.called)
        self.assertIn(str(missing), said[0])
        self.assertIn("--thoron", said[0])
        with mock.patch.object(cp, "_open_browser", opened):
            code = cp.guide(self.root / "chrome.exe", self.thoron, ask=lambda _: self.fail("asked"), say=said.append)
        self.assertEqual(code, 1)
        self.assertIn("--chrome", said[1])

    def test_the_file_is_wiped_when_thoron_cannot_start(self):
        path = self.write("Downloads/Chrome Passwords.csv")
        opened = mock.Mock(side_effect=[None, FileNotFoundError("thoron.exe")])
        with self.assertRaises(FileNotFoundError):
            self.guide([str(path)], open_browser=opened)
        self.assertEqual(opened.call_count, 2)
        self.assertFalse(path.exists())

    def test_the_file_is_wiped_when_the_guide_is_stopped(self):
        for stop in (KeyboardInterrupt(), EOFError()):
            path = self.write("Downloads/Chrome Passwords.csv")
            with self.assertRaises(type(stop)):
                self.guide([str(path), stop])
            self.assertFalse(path.exists(), type(stop).__name__)

    def test_a_file_that_cannot_be_wiped_is_named_with_the_command(self):
        path = self.write("Downloads/Chrome Passwords.csv")
        copy = self.write("Downloads/Chrome Passwords (1).csv")
        real_wipe = cp.wipe

        def wipe(file, *args, **kwargs):
            if file == path:
                raise PermissionError("open in another program")
            return real_wipe(file, *args, **kwargs)

        said = []
        with mock.patch.object(cp, "wipe", wipe):
            self.assertEqual(self.guide([str(path), ""], said), 1)
        self.assertTrue(path.exists())
        self.assertFalse(copy.exists())                    # one failure does not stop the others
        left = [s for s in said if "still there" in s]
        self.assertEqual(len(left), 1)
        self.assertIn(str(path), left[0])
        self.assertIn(f"--wipe \"{path}\"", left[0])
        self.assertIn("chrome_passwords.py", left[0])

    def test_the_browsers_are_started_without_a_page_they_would_drop(self):
        with mock.patch.object(cp.subprocess, "Popen") as popen:
            cp._open_browser(Path("chrome.exe"))
        self.assertEqual(popen.call_args.args[0], ["chrome.exe"])

    def test_wipe_from_the_command_line(self):
        path = self.write("Downloads/p.csv")
        self.assertEqual(cp.main(["--wipe", str(path)]), 0)
        self.assertFalse(path.exists())
        self.assertTrue(cp.wipe(path))


if __name__ == "__main__":
    unittest.main()
