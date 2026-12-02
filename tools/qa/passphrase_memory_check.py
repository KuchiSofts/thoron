#!/usr/bin/env python3
# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""Is a portable copy's passphrase left in the browser's memory once the copy is open? (ROADMAP P4.9; E8 and E9 of
docs/security/THREAT_MODEL.md, residual 5). Windows only.

A portable layout is made around the given build, as tools/qa/portable_passphrase_check.py makes it, and locked on
chrome://thoron-portable with a passphrase made for this run. That browser is closed. The next start shows the
unlock window; the passphrase is typed into it as a keyboard types (one WM_CHAR message a character, posted to the
edit field, so no whole copy of it crosses from this process) and OK is pressed. Once the browser runs, every
readable page of the browser process (the one that showed the window) is read and searched for the passphrase,
as UTF-16 (the window's own text) and as UTF-8:

    unlocked   the copy opened with the passphrase
    memory     the passphrase is in none of the process's memory, in neither encoding
    recovery   the same with the recovery key, typed as a person might (small letters, no dashes) after the
               window's switch to it; searched for as typed, as shown and without its dashes
    control    a marker the browser process surely holds (the address of a page it then opens) is found by the
               same search, so that "nowhere" means the search read that process's memory

    py -3 -I tools/qa/passphrase_memory_check.py --browser <out>\\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes. Prints where a found copy lies (the kind of memory and its protection), never
the memory around it.
"""
from __future__ import annotations

import argparse
import ctypes
import os
import secrets
import shutil
import subprocess
import sys
import time
from ctypes import wintypes
from pathlib import Path

if __package__ in (None, ""):  # running as a script under `py -3 -I`: make `tools` importable
    sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from tools.qa import portable_passphrase_check as pp  # noqa: E402

WM_CHAR = 0x0102
MEM_COMMIT, MEM_PRIVATE, MEM_MAPPED, MEM_IMAGE = 0x1000, 0x20000, 0x40000, 0x1000000
PAGE_NOACCESS, PAGE_GUARD = 0x01, 0x100
PROCESS_QUERY_INFORMATION, PROCESS_VM_READ = 0x0400, 0x0010
KINDS = {MEM_PRIVATE: "private", MEM_MAPPED: "mapped", MEM_IMAGE: "image"}


class MemoryInfo(ctypes.Structure):
    _fields_ = [("BaseAddress", ctypes.c_uint64), ("AllocationBase", ctypes.c_uint64),
                ("AllocationProtect", wintypes.DWORD), ("PartitionId", wintypes.WORD), ("_pad1", wintypes.WORD),
                ("RegionSize", ctypes.c_uint64), ("State", wintypes.DWORD), ("Protect", wintypes.DWORD),
                ("Type", wintypes.DWORD), ("_pad2", wintypes.DWORD)]


def find_in_process(pid: int, needles: dict[str, bytes]) -> list[str]:
    """Where each needle lies in the readable memory of `pid`: one line a copy, the memory itself never kept."""
    k32 = ctypes.WinDLL("kernel32", use_last_error=True)
    k32.OpenProcess.restype = wintypes.HANDLE
    k32.VirtualQueryEx.argtypes = [wintypes.HANDLE, ctypes.c_uint64, ctypes.POINTER(MemoryInfo), ctypes.c_size_t]
    k32.VirtualQueryEx.restype = ctypes.c_size_t
    k32.ReadProcessMemory.argtypes = [wintypes.HANDLE, ctypes.c_uint64, ctypes.c_void_p, ctypes.c_size_t,
                                      ctypes.POINTER(ctypes.c_size_t)]
    k32.CloseHandle.argtypes = [wintypes.HANDLE]
    psapi = ctypes.WinDLL("psapi", use_last_error=True)
    psapi.GetMappedFileNameW.argtypes = [wintypes.HANDLE, ctypes.c_uint64, wintypes.LPWSTR, wintypes.DWORD]
    handle = k32.OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, False, pid)
    if not handle:
        raise OSError(f"the browser process could not be opened ({ctypes.get_last_error()})")
    found: list[str] = []
    try:
        address, info = 0, MemoryInfo()
        while k32.VirtualQueryEx(handle, address, ctypes.byref(info), ctypes.sizeof(info)):
            size = info.RegionSize
            readable = (info.State == MEM_COMMIT and not info.Protect & (PAGE_NOACCESS | PAGE_GUARD)
                        and info.Protect != 0)
            if readable and size <= 1 << 30:
                buffer = ctypes.create_string_buffer(size)
                got = ctypes.c_size_t()
                if k32.ReadProcessMemory(handle, info.BaseAddress, buffer, size, ctypes.byref(got)):
                    data = buffer.raw[:got.value]
                    for name, needle in needles.items():
                        at = data.find(needle)
                        while at >= 0:
                            module = ""
                            if info.Type in (MEM_IMAGE, MEM_MAPPED):
                                # the file the memory belongs to (a program or library, by its name only)
                                name_buffer = ctypes.create_unicode_buffer(1024)
                                if psapi.GetMappedFileNameW(handle, info.BaseAddress, name_buffer, 1024):
                                    module = f" of {name_buffer.value.rsplit(chr(92), 1)[-1]}"
                            found.append(f"{name} in {KINDS.get(info.Type, hex(info.Type))} memory{module} "
                                         f"(protection {info.Protect:#x}) at offset {at:#x} of a {size:#x}-byte region")
                            at = data.find(needle, at + 1)
                    del data
                del buffer
            next_address = info.BaseAddress + size
            if next_address <= address:
                break
            address = next_address
    finally:
        k32.CloseHandle(handle)
    return found


def type_into(win: pp.Win32, dialog: int, item: int, text: str) -> None:
    """The text as a keyboard gives it to the field: a WM_CHAR message a character, posted."""
    control = win.user32.GetDlgItem(dialog, item)
    for c in text:
        win.user32.PostMessageW(control, WM_CHAR, ord(c), 1)
        time.sleep(0.02)


def run(browser: Path, work: Path) -> list[str]:
    if os.name != "nt":
        return ["this check runs on Windows only"]
    win = pp.Win32()
    problems: list[str] = []
    passphrase = f"scan {secrets.token_hex(5)} ember {secrets.token_hex(5)}"
    exe, user_data = pp.make_layout(browser, work)
    root = user_data.parent
    session = None
    proc = None
    try:
        session = pp.Session(pp.launch(exe, user_data), user_data)
        session.go(pp.PAGE_URL, 3)
        session.page(f"""document.getElementById('pass').value = {passphrase!r};
                         document.getElementById('repeat').value = {passphrase!r};
                         document.getElementById('with-recovery').checked = true;
                         document.getElementById('next').click();""")
        time.sleep(1.5)
        recovery = session.run("document.getElementById('recovery-key').textContent") or ""
        session.page(f"""document.getElementById('last-group').value = {recovery[-4:]!r};
                         document.getElementById('lock').click();""")
        said = session.wait_text("message", "locked with your passphrase")
        session.close()
        session = None
        if "locked with your passphrase" not in said:
            return [f"lock: the copy was not locked ({said!r})"]

        def unlock_and_search(what: str, typed: str, forms: list[str], recovery: bool):
            """A start unlocked with `typed` in the window, then the process searched for each of `forms`."""
            nonlocal proc
            (user_data / "DevToolsActivePort").unlink(missing_ok=True)
            proc = pp.launch(exe, user_data)
            dialog = win.wait_dialog(proc.pid, pp.EDIT)
            if recovery:
                win.press(dialog, pp.SWITCH)
                time.sleep(0.8)
            type_into(win, dialog, pp.EDIT, typed)
            time.sleep(0.5)
            win.press(dialog, pp.IDOK)
            end = time.time() + 90
            while time.time() < end and not (user_data / "DevToolsActivePort").exists():
                time.sleep(0.3)
            opened = (user_data / "DevToolsActivePort").exists()
            print(f"{'PASS' if opened else 'FAIL'}  unlocked with the {what}: "
                  f"{'the copy opened' if opened else 'the copy did not open'}")
            if not opened:
                problems.append(f"unlocked: the copy did not open with the {what}")
                return
            time.sleep(5)                               # the start settles; nothing else is typed
            needles = {}
            for i, form in enumerate(dict.fromkeys(forms)):
                needles[f"form {i + 1} UTF-16"] = form.encode("utf-16-le")
                needles[f"form {i + 1} UTF-8"] = form.encode("utf-8")
            found = find_in_process(proc.pid, needles)
            print(f"{'PASS' if not found else 'FAIL'}  memory after the {what}: "
                  f"{f'the {what} is nowhere in the browser process' if not found else f'{len(found)} copies'}")
            for line in found[:20]:
                print(f"      {line}")
            if found:
                problems.append(f"memory: {len(found)} copies of the {what} in the browser process")

        unlock_and_search("passphrase", passphrase, [passphrase], recovery=False)
        if proc is None or problems:
            return problems
        pp._close_browser(pp._devtools_port(user_data), proc)
        proc = None
        # the recovery key as a person might type it (small letters, no dashes); searched for as typed, as shown,
        # and without its dashes
        typed = recovery.replace("-", "").lower()
        unlock_and_search("recovery key", typed, [typed, recovery, recovery.replace("-", "")], recovery=True)
        if proc is None:
            return problems
        session = pp.Session(proc, user_data)
        proc = None
        # the control: a text the browser process surely holds (the address of the page it opens) is found by the
        # same search, so "nowhere" above means the search read that process's memory
        marker = f"thoroncontrol{secrets.token_hex(6)}"
        session.go(f"about:blank#{marker}", 2)
        control = find_in_process(session.proc.pid, {"UTF-16": marker.encode("utf-16-le"),
                                                     "UTF-8": marker.encode("utf-8")})
        print(f"{'PASS' if control else 'FAIL'}  control: "
              f"{f'a marker the browser holds was found ({len(control)} copies)' if control else 'the marker was not found'}")
        if not control:
            problems.append("control: the search did not find a text the browser process holds")
    finally:
        if session is not None:
            session.close()
        elif proc is not None:
            proc.kill()
        time.sleep(2)
        # the junction to the build goes first, by itself: removing the folder must never reach the build
        subprocess.run(["cmd", "/c", "rmdir", str(root / "App" / "v")], capture_output=True)
        if not (root / "App" / "v").exists():
            shutil.rmtree(root, ignore_errors=True)
    return problems


def main(argv: list[str]) -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--browser", type=Path, required=True)
    p.add_argument("--work", type=Path, required=True)
    a = p.parse_args(argv)
    a.work.mkdir(parents=True, exist_ok=True)
    found = run(a.browser.resolve(), a.work.resolve())
    print(f"PASSPHRASE MEMORY CHECK: {'PASSED' if not found else f'FAILED ({len(found)} problem(s))'}")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
