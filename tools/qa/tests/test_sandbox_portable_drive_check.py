# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""The parts of sandbox_portable_drive_check.py and portable_drive_events.py that run without Windows Sandbox."""
import io
import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from tools.qa import portable_drive_events as ev
from tools.qa import sandbox_portable_drive_check as pd

PASSED = {"done": True, "exfat_disk": "0", "exfat_fs": "exFAT", "exfat_letter": True, "portable_exfat": "0",
          "update_exfat": "0", "fat32_disk": "0", "fat32_fs": "FAT32", "fat32_letter": True,
          "portable_fat32": "0", "update_fat32": "0", "events": "0"}
LOGS = {"portable-exfat": "...\nPORTABLE CHECK: PASSED\n", "update-exfat": "PORTABLE UPDATE CHECK: PASSED",
        "portable-fat32": "PORTABLE CHECK: PASSED", "update-fat32": "PORTABLE UPDATE CHECK: PASSED",
        "events": "PASS  first: ...\nPORTABLE DRIVE EVENTS: PASSED"}
GUARD = "if ($env:USERNAME -ne 'WDAGUtilityAccount') { 'only inside Windows Sandbox'; exit 2 }"
EVENTS_ARGS = ["--chrome-bin", "c", "--launcher", "l", "--updater", "u", "--work", "w"]


class ProblemTests(unittest.TestCase):
    def test_both_checks_on_both_drives_pass(self):
        self.assertEqual(pd.problems(PASSED, LOGS), [])

    def test_a_failed_check_is_named_with_its_last_lines(self):
        logs = dict(LOGS, **{"update-fat32": "rollback: the profile differs\nPORTABLE UPDATE CHECK: FAILED (1 problem(s))"})
        found = pd.problems(dict(PASSED, update_fat32="1"), logs)
        self.assertEqual(len(found), 1)
        self.assertTrue(found[0].startswith("update on fat32: exit 1; rollback: the profile differs"))

    def test_a_disk_that_was_not_made_skips_its_checks(self):
        found = pd.problems(dict(PASSED, exfat_disk="1", exfat_fs=""), LOGS)
        self.assertEqual(found, ["exfat: the virtual disk was not made on U: (diskpart '1', file system none)"])

    def test_a_disk_needs_the_file_system_asked_for_not_only_diskparts_exit_0(self):
        found = pd.problems(dict(PASSED, fat32_fs="NTFS"), LOGS)
        self.assertEqual(found, ["fat32: the virtual disk was not made on V: (diskpart '0', file system NTFS)"])

    def test_the_sandbox_script_never_reads_diskparts_words(self):
        self.assertNotIn("successfully", pd.RUN)
        self.assertNotIn("Out-String", pd.RUN)
        self.assertIn('$r["${fs}_disk"] = "$LASTEXITCODE"', pd.RUN)
        self.assertIn("(New-Object System.IO.DriveInfo $letter).DriveFormat", pd.RUN)

    def test_an_exit_0_without_the_pass_line_is_not_a_pass(self):
        found = pd.problems(PASSED, dict(LOGS, **{"portable-exfat": "PORTABLE CHECK: does not apply here"}))
        self.assertEqual(len(found), 1)


class PrepareTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        self.work = self.root / "work"
        (self.root / "Chrome-bin").mkdir()
        (self.root / "Chrome-bin" / "thoron.exe").write_bytes(b"browser")
        (self.root / "repo" / "tools").mkdir(parents=True)
        (self.root / "repo" / "tools" / "x.py").write_text("", encoding="utf-8")
        for name in ("thoron_launcher.exe", "thoron_update.exe"):
            (self.root / name).write_bytes(b"program")

    def tearDown(self):
        self.tmp.cleanup()

    def prepare(self):
        with mock.patch.object(pd, "REPO", self.root / "repo"), mock.patch.object(pd, "copy_python") as python:
            pd.prepare(self.root / "Chrome-bin", self.root / "thoron_launcher.exe", self.root / "thoron_update.exe",
                       self.work)
        python.assert_called_once_with(self.work / "in/python")

    def test_the_sandbox_script_stops_outside_the_sandbox_account(self):
        self.prepare()
        script = (self.work / "in" / "run.ps1").read_text(encoding="utf-8-sig")
        self.assertEqual(script.splitlines()[0], GUARD)

    def test_a_work_folder_with_other_files_is_not_deleted(self):
        (self.work / "out").mkdir(parents=True)
        (self.work / "photos").mkdir()
        (self.work / "old.wsb").mkdir()                       # named as the check's file, but a folder
        with self.assertRaisesRegex(ValueError, r"holds more than this check writes there \(old.wsb, photos\)"):
            self.prepare()
        self.assertTrue((self.work / "photos").is_dir())

    def test_a_work_folder_of_an_earlier_run_is_made_again(self):
        (self.work / "in" / "Chrome-bin").mkdir(parents=True)
        (self.work / "out").mkdir()
        (self.work / "out" / "events.txt").write_text("old", encoding="utf-8")
        (self.work / "portable-drives.wsb").write_text("<Configuration/>", encoding="utf-8")
        self.prepare()
        self.assertEqual(sorted(p.name for p in self.work.iterdir()), ["in", "out"])
        self.assertEqual(list((self.work / "out").iterdir()), [])
        self.assertTrue((self.work / "in" / "Chrome-bin" / "thoron.exe").is_file())


class SandboxGuardTests(unittest.TestCase):
    ARGS = ["--chrome-bin", "c", "--launcher", "l", "--updater", "u", "--work", "w"]

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.sandbox = Path(self.tmp.name) / "WindowsSandbox.exe"
        self.sandbox.write_bytes(b"")

    def tearDown(self):
        self.tmp.cleanup()

    def test_a_sandbox_that_already_runs_is_not_touched(self):
        with mock.patch.object(pd.sb, "SANDBOX", str(self.sandbox)), \
                mock.patch.object(pd.sb, "_sandbox_running", return_value=True), \
                mock.patch.object(pd, "prepare") as prepare, mock.patch.object(pd.subprocess, "Popen") as popen, \
                mock.patch.object(pd.sb, "close_sandbox") as close, mock.patch("builtins.print") as said:
            self.assertEqual(pd.main(self.ARGS), 2)
            self.assertIn("already runs", pd.run(Path(self.tmp.name), 1)["error"])
        prepare.assert_not_called()
        popen.assert_not_called()
        close.assert_not_called()
        self.assertTrue(said.call_args_list[0].args[0].startswith("PORTABLE DRIVE CHECK: refused (a Windows Sandbox"))

    def test_nothing_starts_without_windows_sandbox(self):
        with mock.patch.object(pd.sb, "SANDBOX", str(Path(self.tmp.name) / "missing.exe")), \
                mock.patch.object(pd.sb, "_sandbox_running") as running, mock.patch.object(pd, "prepare") as prepare, \
                mock.patch("builtins.print") as said:
            self.assertEqual(pd.main(self.ARGS), 2)
        running.assert_not_called()
        prepare.assert_not_called()
        said.assert_called_once_with("PORTABLE DRIVE CHECK: refused (Windows Sandbox is not on)")

    def test_a_refused_work_folder_ends_the_check(self):
        with mock.patch.object(pd.sb, "SANDBOX", str(self.sandbox)), \
                mock.patch.object(pd.sb, "_sandbox_running", return_value=False), \
                mock.patch.object(pd, "prepare", side_effect=ValueError("--work w holds more")), \
                mock.patch.object(pd, "run") as run, mock.patch("builtins.print") as said:
            self.assertEqual(pd.main(self.ARGS), 2)
        run.assert_not_called()
        said.assert_called_once_with("PORTABLE DRIVE CHECK: refused (--work w holds more)")


class EventsTests(unittest.TestCase):
    def test_a_failed_event_is_named(self):
        logs = dict(LOGS, events="FAIL  protected: a browser ran on a profile it cannot write\n"
                                 "PORTABLE DRIVE EVENTS: FAILED")
        self.assertEqual(pd.problems(dict(PASSED, events="1"), logs),
                         ["events: protected: a browser ran on a profile it cannot write"])

    def test_the_events_refuse_outside_windows_sandbox(self):
        with mock.patch.dict(os.environ, {"USERNAME": "someone"}), mock.patch("builtins.print"), \
                mock.patch.object(ev, "run") as run:
            code = ev.main(EVENTS_ARGS)
        self.assertEqual(code, 2 if os.name == "nt" else 0)
        run.assert_not_called()

    def test_run_itself_refuses_outside_windows_sandbox(self):
        with mock.patch.dict(os.environ, {"USERNAME": "someone"}), mock.patch.object(ev, "make_disk") as make, \
                mock.patch.object(ev, "diskpart") as diskpart:
            found = ev.run(Path("c"), Path("l"), Path("u"), Path("w"), "win-x64-avx2")
        self.assertEqual(found, ["refused: it runs only in Windows Sandbox"])
        make.assert_not_called()
        diskpart.assert_not_called()

    @unittest.skipUnless(os.name == "nt", "the events run on Windows only")
    def test_main_works_when_its_output_cannot_be_reconfigured(self):
        captured = io.StringIO()                              # as under `unittest -b`: no reconfigure()
        with mock.patch.dict(os.environ, {"USERNAME": ev.SANDBOX_ACCOUNT}), \
                mock.patch.object(ev, "run", return_value=[]) as run, mock.patch("sys.stdout", captured):
            self.assertEqual(ev.main(EVENTS_ARGS), 0)
        run.assert_called_once()
        self.assertIn("PORTABLE DRIVE EVENTS: PASSED", captured.getvalue())


class DiskTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def test_diskpart_tells_its_exit_status_and_its_words_are_not_read(self):
        done = subprocess.CompletedProcess(["diskpart"], 0, stdout="DiskPart hat das Volume erfolgreich formatiert.")
        with mock.patch.dict(os.environ, {"TEMP": str(self.root)}), \
                mock.patch.object(ev.subprocess, "run", return_value=done) as run:
            self.assertEqual(ev.diskpart("select vdisk file=x", "detach vdisk"), 0)
            run.return_value = subprocess.CompletedProcess(["diskpart"], 2, stdout="successfully formatted")
            self.assertEqual(ev.diskpart("list disk"), 2)
        self.assertEqual((self.root / "thoron-diskpart.txt").read_bytes(), b"list disk\r\n")

    def test_a_disk_is_made_when_diskpart_ends_with_0_and_windows_reports_fat32(self):
        with mock.patch.object(ev, "VHD", self.root / "usb.vhdx"), mock.patch.object(ev, "diskpart") as diskpart, \
                mock.patch.object(ev, "file_system") as fs:
            for code, name, made in ((0, "FAT32", True), (0, "NTFS", False), (0, "", False), (1, "FAT32", False)):
                with self.subTest(code=code, file_system=name):
                    diskpart.return_value, fs.return_value = code, name
                    self.assertEqual(ev.make_disk(), made)
        fs.assert_called_with(ev.LETTER)

    def test_detach_says_whether_the_drive_letter_went(self):
        with mock.patch.object(ev, "diskpart", return_value=0), mock.patch.object(ev.time, "sleep"):
            with mock.patch.object(ev, "letter_there", return_value=True):
                self.assertFalse(ev.detach())                 # diskpart did nothing: the letter stays
            with mock.patch.object(ev, "letter_there", side_effect=[True, True, False]):
                self.assertTrue(ev.detach())

    @unittest.skipUnless(os.name == "nt", "GetVolumeInformationW is Windows'")
    def test_the_file_system_is_read_from_windows(self):
        self.assertTrue(ev.file_system(os.environ.get("SystemDrive", "C:")[0]))
        free = ev.pc.free_letter()
        if free:
            self.assertEqual(ev.file_system(free), "")


class FakeProcess:
    """A held process: ends after `runs` looks (None: never)."""

    def __init__(self, runs=0):
        self.runs, self.closed = runs, False

    def wait(self, timeout=None):
        if self.runs is None or self.runs > 0:
            self.runs = self.runs if self.runs is None else self.runs - 1
            raise subprocess.TimeoutExpired("thoron", timeout)
        return 0

    def close(self):
        self.closed = True


class PulledTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.package = Path(self.tmp.name) / "ThoronPortable"
        self.profile = self.package / ev.po.PROFILE_DIR
        (self.profile / "Default").mkdir(parents=True)
        self.write_key("S3CRET-KEY-1")
        (self.profile / "Default" / "Preferences").write_text("{}", encoding="utf-8")
        self.held = []

    def tearDown(self):
        self.tmp.cleanup()

    def write_key(self, key):
        (self.profile / "Local State").write_text(json.dumps({"os_crypt": {"encrypted_key": key}}), encoding="utf-8")

    def started(self, pid):
        process = FakeProcess(runs=None)
        self.held.append(process)
        return process

    def pull(self, detached=True, processes=((101, 1), (102, 101)), ended_s=None, again=None, on_start=None):
        """pulled() with the drive, the browser and the processes stood in for."""
        events = []

        def one_start(*_args):
            events.append(("start", (self.profile / "Default" / "Preferences").read_text(encoding="utf-8")))
            (self.profile / "Default" / "Preferences").write_text("{}", encoding="utf-8")   # a start rewrites it
            return again if again is not None else {"before": 21}

        with mock.patch.object(ev, "detach", side_effect=[True, detached]) as detach, \
                mock.patch.object(ev, "attach", return_value=True), \
                mock.patch.object(ev, "ended_within", return_value=ended_s) as ended_within, \
                mock.patch.object(ev.subprocess, "Popen", side_effect=on_start), \
                mock.patch.object(ev.subprocess, "run") as run, mock.patch.object(ev.time, "sleep"), \
                mock.patch.object(ev.pc, "devtools_port", return_value=9222), \
                mock.patch.object(ev.pc, "_open", return_value={"webSocketDebuggerUrl": "ws://x"}), \
                mock.patch.object(ev.pc, "WebSocket"), mock.patch.object(ev.pc, "wait_for"), \
                mock.patch.object(ev.pc, "evaluate", return_value=33), \
                mock.patch.object(ev.pc, "own_processes", return_value=list(processes)), \
                mock.patch.object(ev.pc, "Started", side_effect=self.started), \
                mock.patch.object(ev.pc, "stop_own") as stop_own, \
                mock.patch.object(ev.pc, "one_start", side_effect=one_start):
            found, detail = ev.pulled(self.package, Path(self.tmp.name), Path(self.tmp.name) / "temp", lambda _: True)
        return found, detail, {"detach": detach, "ended_within": ended_within, "run": run, "stop_own": stop_own,
                               "events": events}

    def test_a_pull_thoron_outlives_is_reported_not_judged(self):
        found, detail, seen = self.pull(ended_s=None)
        self.assertEqual(found, [])
        self.assertIn("2 Thoron processes ran; the drive detached; Thoron still ran 30 s after", detail)
        self.assertIn("the key the same as before the pull", detail)
        self.assertEqual(seen["ended_within"].call_args.args, (self.held, ev.PULL_WAIT_S))
        self.assertTrue(all(p.closed for p in self.held))
        seen["run"].assert_called_with(["taskkill", "/F", "/IM", ev.po.PROGRAM], capture_output=True)

    def test_a_pull_thoron_ends_is_reported(self):
        found, detail, _ = self.pull(ended_s=2.5)
        self.assertEqual(found, [])
        self.assertIn("the drive detached; Thoron ended 2.5 s after", detail)

    def test_a_drive_that_was_not_detached_fails(self):
        found, detail, seen = self.pull(detached=False)
        self.assertIn(f"the drive was not detached ({ev.LETTER}: was still there), so nothing was pulled from under "
                      "Thoron", found)
        self.assertIn(f"the drive was not detached ({ev.LETTER}: was still there)", detail)
        seen["ended_within"].assert_not_called()

    def test_with_no_thoron_running_nothing_is_pulled(self):
        found, detail, seen = self.pull(processes=())
        self.assertIn("RuntimeError: no Thoron process ran from the drive before the pull", found)
        self.assertEqual(seen["detach"].call_count, 1)        # only the one before the start
        self.assertIn("the drive was not pulled", detail)

    def test_the_profile_files_are_read_before_thoron_starts_again(self):
        def break_preferences(*_args, **_kwargs):             # the pull leaves Preferences cut short
            (self.profile / "Default" / "Preferences").write_text('{"webkit": ', encoding="utf-8")
            return mock.MagicMock()

        found, detail, seen = self.pull(on_start=break_preferences)
        self.assertEqual(seen["events"], [("start", '{"webkit": ')])          # the next start saw it broken
        self.assertEqual(found, ["Default/Preferences is not whole JSON after the pull"])
        self.assertIn("Local State and Preferences whole: False", detail)

    def test_a_key_changed_by_the_pull_fails_and_is_never_printed(self):
        def change_key(*_args, **_kwargs):
            self.write_key("S3CRET-KEY-2")
            return mock.MagicMock()

        found, detail, _ = self.pull(on_start=change_key)
        self.assertEqual(found, ["the profile's key in Local State is not the one from before the pull"])
        for text in [detail, *found]:
            self.assertNotIn("S3CRET-KEY-1", text)
            self.assertNotIn("S3CRET-KEY-2", text)

    def test_a_profile_without_a_key_fails(self):
        (self.profile / "Local State").write_text("{}", encoding="utf-8")
        found, _, _ = self.pull()
        self.assertEqual(found, ["the profile's key in Local State is not there before the pull"])

    def test_the_next_start_must_read_a_setting_from_before(self):
        found, _, _ = self.pull(again={"before": 16, "error": "the launcher started nothing"})
        self.assertEqual(found, ["the next start: the launcher started nothing",
                                 "the setting reads 16, neither the one from before nor the new one"])


class EndedTests(unittest.TestCase):
    def test_processes_that_end_are_seen_ending(self):
        with mock.patch.object(ev.time, "sleep"), mock.patch.object(ev.time, "monotonic", side_effect=[0, 0, 0.5, 1]):
            self.assertEqual(ev.ended_within([FakeProcess(0), FakeProcess(2)], 30), 1)

    def test_a_process_that_still_runs_is_reported(self):
        with mock.patch.object(ev.time, "sleep"), mock.patch.object(ev.time, "monotonic", side_effect=[0, 0, 31]):
            self.assertIsNone(ev.ended_within([FakeProcess(0), FakeProcess(None)], 30))

    def test_a_process_is_held_by_its_number(self):
        def started(pid):
            if pid == 7:
                raise OSError("process 7 is not there any more")
            return FakeProcess()

        with mock.patch.object(ev.pc, "Started", side_effect=started) as held:
            self.assertEqual(len(ev.hold([5, 7, 9])), 2)
        self.assertEqual([c.args[0] for c in held.call_args_list], [5, 7, 9])

    def test_the_problems_of_a_good_pull(self):
        seen = {"detached": True, "ended_s": None, "back": True,
                "whole": {"Local State": True, "Default/Preferences": True}, "key": ev.KEPT, "again": {"before": 33}}
        self.assertEqual(ev.pulled_problems(seen), [])
        self.assertEqual(ev.pulled_problems(dict(seen, back=False)), ["the drive was not attached again"])


if __name__ == "__main__":
    unittest.main()
