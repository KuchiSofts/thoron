#!/usr/bin/env python3
# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""What happens to a portable copy on a USB drive that is write-protected, or pulled out while Thoron runs
(ROADMAP P2.8, P3.12). Windows only, as an administrator, and only in a throwaway Windows: it makes, attaches and
detaches a virtual disk with diskpart. tools/qa/sandbox_portable_drive_check.py runs it in Windows Sandbox.

The package is built from a build and unpacked to a virtual disk formatted FAT32 (drive letter W:); started once
through its launcher, a setting changed, closed normally. Then:

    protected   the disk attached again write-protected, and the launcher started: it must refuse with its
                message (exit 4) and start nothing, and nothing may be written on the computer instead (the
                computer's own Thoron folders are compared)
    pulled      the disk writable again; Thoron started, a setting changed, and the disk detached while Thoron
                runs: its drive letter must be gone. Whether Thoron then ended is looked at by process number
                for 30 s and reported, not judged. The browser is closed, the disk attached again, and before
                Thoron starts again the profile must still read (Local State and Preferences are whole JSON) and
                hold the key it had before the pull; then Thoron starts on it and finds a setting from before

The disk is made with diskpart, and diskpart's exit status and the file system Windows reports for W: tell that
it worked. diskpart's words are never read: they are in Windows' language.

People run the Rust program that does the same, thoron-qa-portable portable-drive-events (crates/qa-portable,
ROADMAP R track); this module stays while sandbox_portable_drive_check.py runs it inside Windows Sandbox and its
tests import it, until they move to Rust.
    py -3 -I tools/qa/portable_drive_events.py --chrome-bin <Chrome-bin> --launcher <thoron_launcher.exe>
        --updater <thoron_update.exe> --work <scratch dir on the system drive>
Exit status 0 only when every step passes.
"""
from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import time
from pathlib import Path

if __package__ in (None, ""):  # running as a script under `py -3 -I`: make `tools` importable
    sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from tools.qa import portable_check as pc  # noqa: E402
from tools.release import portable as po  # noqa: E402

LETTER = "W"
SANDBOX_ACCOUNT = "WDAGUtilityAccount"        # the account of Windows Sandbox
REFUSED = 4                                   # the launcher's kStartFailed: it said why and started nothing
VHD = Path(r"C:\usb-events.vhdx")
PULL_WAIT_S = 30                              # how long after the pull the check looks whether Thoron ended
FILES = ("Local State", "Default/Preferences")
KEPT = "the same as before the pull"


def in_sandbox() -> bool:
    return os.name == "nt" and os.environ.get("USERNAME") == SANDBOX_ACCOUNT


def diskpart(*lines: str) -> int:
    """The lines run as a diskpart script; diskpart's exit status (0: every line worked)."""
    script = Path(os.environ.get("TEMP", r"C:\Windows\Temp")) / "thoron-diskpart.txt"
    script.write_text("\r\n".join(lines) + "\r\n", encoding="ascii", newline="")      # no \r\r\n on Windows
    done = subprocess.run(["diskpart", "/s", str(script)], capture_output=True, text=True, errors="replace")
    return done.returncode


def file_system(letter: str) -> str:
    """The file system Windows reports for a drive ("FAT32", "exFAT", "NTFS"), "" when there is no such drive.
    These names are the same in every Windows language."""
    import ctypes
    from ctypes import wintypes
    k = ctypes.WinDLL("kernel32", use_last_error=True)
    k.GetVolumeInformationW.restype = wintypes.BOOL
    k.GetVolumeInformationW.argtypes = [wintypes.LPCWSTR, wintypes.LPWSTR, wintypes.DWORD, wintypes.LPDWORD,
                                        wintypes.LPDWORD, wintypes.LPDWORD, wintypes.LPWSTR, wintypes.DWORD]
    name = ctypes.create_unicode_buffer(261)
    if not k.GetVolumeInformationW(f"{letter}:\\", None, 0, None, None, None, name, len(name)):
        return ""
    return name.value


def letter_there() -> bool:
    return Path(f"{LETTER}:\\").exists()


def attach(readonly: bool = False) -> bool:
    diskpart(f"select vdisk file={VHD}", "attach vdisk" + (" readonly" if readonly else ""))
    for _ in range(30):
        if letter_there():
            return True
        diskpart(f"select vdisk file={VHD}", "select partition 1", f"assign letter={LETTER}")
        time.sleep(1)
    return False


def detach() -> bool:
    """The disk detached: True once its drive letter is gone."""
    diskpart(f"select vdisk file={VHD}", "detach vdisk")
    for _ in range(30):
        if not letter_there():
            return True
        time.sleep(1)
    return not letter_there()


def make_disk() -> bool:
    VHD.unlink(missing_ok=True)
    code = diskpart(f"create vdisk file={VHD} maximum=4000 type=expandable", "attach vdisk",
                    "create partition primary", "format fs=fat32 quick label=THORONUSB", f"assign letter={LETTER}")
    return code == 0 and file_system(LETTER) == "FAT32"


def whole_json(path: Path) -> bool:
    try:
        json.loads(path.read_text(encoding="utf-8"))
        return True
    except (OSError, ValueError):
        return False


def encrypted_key(local_state: Path) -> str | None:
    """The profile's key as Local State keeps it (os_crypt.encrypted_key); None when it cannot be read. It is
    only compared, never printed."""
    try:
        return json.loads(local_state.read_text(encoding="utf-8"))["os_crypt"]["encrypted_key"] or None
    except (OSError, ValueError, KeyError, TypeError):
        return None


def hold(pids) -> list:
    """Each process held by its number (pc.Started), so the check sees when it ends: once its drive is gone, a
    process's program path no longer opens. One that already ended is left out."""
    held = []
    for pid in pids:
        try:
            held.append(pc.Started(pid))
        except OSError:
            pass
    return held


def ended(process) -> bool:
    try:
        process.wait(timeout=0)
        return True
    except subprocess.TimeoutExpired:
        return False


def ended_within(held: list, limit_s: float) -> float | None:
    """Seconds until every held process had ended; None when one still ran `limit_s` seconds on."""
    began = time.monotonic()
    while True:
        waited = time.monotonic() - began
        if all(ended(process) for process in held):
            return round(waited, 1)
        if waited >= limit_s:
            return None
        time.sleep(0.5)


def fate(seen: dict) -> str:
    """What became of Thoron at the pull, as the step reports it."""
    if seen.get("detached") is None:
        return "the drive was not pulled"
    if not seen["detached"]:
        return f"the drive was not detached ({LETTER}: was still there)"
    if seen.get("ended_s") is None:
        return f"the drive detached; Thoron still ran {PULL_WAIT_S} s after"
    return f"the drive detached; Thoron ended {seen['ended_s']:g} s after"


def pulled_problems(seen: dict) -> list[str]:
    """What is wrong in what the pulled step saw (see pulled())."""
    found = []
    if seen.get("detached") is False:
        found.append(f"the drive was not detached ({LETTER}: was still there), so nothing was pulled from under "
                     "Thoron")
    if not seen.get("back"):
        return found + ["the drive was not attached again"]
    for name, whole in (seen.get("whole") or {}).items():
        if not whole:
            found.append(f"{name} is not whole JSON after the pull")
    if seen.get("key") != KEPT:
        found.append(f"the profile's key in Local State is {seen.get('key') or 'not known'}")
    again = seen.get("again") or {}
    if again.get("error"):
        found.append(f"the next start: {again['error']}")
    if again.get("before") not in (21, 33):
        found.append(f"the setting reads {again.get('before')!r}, neither the one from before nor the new one")
    return found


def pulled(package: Path, working: Path, temp: Path, belongs) -> tuple[list[str], str]:
    """The disk detached while Thoron runs, attached again, and Thoron started on it: (problems, what was seen)."""
    detach()
    if not attach():
        return [f"the disk was not attached writable again on {LETTER}:"], ""
    found: list[str] = []
    seen: dict = {"detached": None, "ended_s": None}
    changed = None
    held: list = []
    profile = package / po.PROFILE_DIR
    key_before = encrypted_key(profile / "Local State")          # compared after the pull, never printed
    (profile / "DevToolsActivePort").unlink(missing_ok=True)
    env = dict(os.environ, TEMP=str(temp), TMP=str(temp), THORON_LAUNCHER_MESSAGE_FILE=str(temp.parent / pc.SAID))
    launcher_proc = subprocess.Popen(pc.start_line(package), cwd=working, env=env, stdin=subprocess.DEVNULL,
                                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                     creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
    try:
        launcher_proc.wait(timeout=pc.LAUNCHER_S)
        port = pc.devtools_port(profile)
        ws = pc.WebSocket(pc._open(port, "chrome://settings/")["webSocketDebuggerUrl"])
        pc.wait_for(ws, pc.READY_JS, bool)
        pc.evaluate(ws, pc.SET_JS % 33)
        changed = pc.evaluate(ws, pc.GET_JS)
        ws.close()
        time.sleep(3)
        held = hold(pid for pid, _ in pc.own_processes(belongs))
        if not held:
            raise RuntimeError("no Thoron process ran from the drive before the pull")
        seen["detached"] = detach()                              # pulled out, Thoron still running
        if seen["detached"]:
            seen["ended_s"] = ended_within(held, PULL_WAIT_S)
    except Exception as e:                                       # noqa: BLE001 - recorded as the step's problem
        found.append(f"{type(e).__name__}: {e}")
    finally:
        pc.stop_own(belongs, temp, patience_s=5)
        # processes of a detached drive are matched by their program path, which no longer opens: stop by name
        subprocess.run(["taskkill", "/F", "/IM", po.PROGRAM], capture_output=True)
        for process in held:
            process.close()
    seen["back"] = attach()
    if seen["back"]:
        # read before Thoron starts again: its next start rewrites both files
        seen["whole"] = {name: whole_json(profile / name) for name in FILES}
        key_after = encrypted_key(profile / "Local State")
        seen["key"] = ("not there before the pull" if key_before is None else KEPT if key_after == key_before
                       else "not the one from before the pull")
        seen["again"] = pc.one_start(package, working, temp, None, belongs)
    found += pulled_problems(seen)
    whole = all(seen["whole"].values()) if seen["back"] else None
    detail = (f"setting 33 set ({changed}), {len(held)} Thoron processes ran; {fate(seen)}; attached again: "
              f"{seen['back']}; before the next start Local State and Preferences whole: {whole}, the key "
              f"{seen.get('key')}; the next start read setting {(seen.get('again') or {}).get('before')!r}")
    return found, detail


def run(chrome_bin: Path, launcher: Path, updater: Path, work: Path, variant: str) -> list[str]:
    if not in_sandbox():
        # it makes and detaches disks and stops every thoron.exe after a pull: never on a person's own PC
        return ["refused: it runs only in Windows Sandbox"]
    problems: list[str] = []

    def step(name: str, found: list[str], detail: str) -> None:
        print(f"{'PASS' if not found else 'FAIL'}  {name}: {detail}" + "".join(f" | {p}" for p in found), flush=True)
        problems.extend(f"{name}: {p}" for p in found)

    work.mkdir(parents=True, exist_ok=True)
    working, temp = work / "working directory", work / "temp"
    working.mkdir(exist_ok=True)
    temp.mkdir(exist_ok=True)
    if not make_disk():
        step("disk", ["the FAT32 virtual disk was not made"], f"{LETTER}: ({file_system(LETTER) or 'no drive'})")
        return problems
    made = po.build(chrome_bin, work / "dist", variant, launcher, updater)
    place = Path(f"{LETTER}:\\portable")              # a drive's root holds System Volume Information too
    place.mkdir()
    bad = pc.unpack(made["zip"], place, made["package"])
    package = place / po.FOLDER
    belongs = lambda image: os.path.normcase(image).startswith(os.path.normcase(f"{LETTER}:\\"))
    first = pc.one_start(package, working, temp, 21, belongs)
    step("first", bad + ([first["error"]] if first.get("error") else []) + ([] if first.get("after") == 21 else
         ["the setting was not changed"]),
         f"started from {LETTER}: (FAT32), setting {first.get('before')} -> {first.get('after')}, closed")

    # write-protected: the same disk, attached read-only; the launcher started as a double click starts it
    before = pc.names_in(pc.real_places())
    detach()
    attached = attach(readonly=True)
    writable = True
    try:
        (package / "probe.txt").write_text("x")
    except OSError:
        writable = False
    said_file = temp.parent / pc.SAID
    said_file.unlink(missing_ok=True)
    env = dict(os.environ, TEMP=str(temp), TMP=str(temp), THORON_LAUNCHER_MESSAGE_FILE=str(said_file))
    code = running = None
    if attached:
        proc = subprocess.Popen(pc.start_line(package), cwd=working, env=env, stdin=subprocess.DEVNULL,
                                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            code = proc.wait(timeout=pc.LAUNCHER_S)
        except subprocess.TimeoutExpired:
            proc.kill()
        time.sleep(10)
        running = len(pc.own_processes(belongs))
        pc.stop_own(belongs, temp, patience_s=5)
    said = said_file.read_text(encoding="utf-16-le", errors="replace") if said_file.is_file() else ""
    after = pc.names_in(pc.real_places())
    found = []
    if not attached or writable:
        found.append(f"the disk was not write-protected (attached {attached}, writable {writable})")
    if running:
        found.append(f"{running} Thoron processes ran on a profile they cannot write")
    if code != REFUSED or "write-protected" not in said:
        found.append(f"the launcher did not refuse with its message (exit {code!r})")
    found += pc.host_problems(before, after)
    step("protected", found, f"launcher exit {code!r}, it said {said.strip()!r:.200}; Thoron processes after 10 s: "
                             f"{running}; nothing new in the computer's own Thoron folders: "
                             f"{not pc.host_problems(before, after)}")

    # pulled out while Thoron runs
    found, detail = pulled(package, working, temp, belongs)
    step("pulled", found, detail)
    detach()
    return problems


def main(argv: list[str]) -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--chrome-bin", type=Path, required=True)
    p.add_argument("--launcher", type=Path, required=True)
    p.add_argument("--updater", type=Path, required=True)
    p.add_argument("--work", type=Path, required=True)
    p.add_argument("--variant", default="win-x64-avx2", choices=po.VARIANTS)
    a = p.parse_args(argv)
    if os.name != "nt":
        print("PORTABLE DRIVE EVENTS: does not apply here (the package is for Windows)")
        return 0
    if not in_sandbox():
        # it makes and detaches disks and stops every thoron.exe after a pull: never on a person's own PC
        print("PORTABLE DRIVE EVENTS: refused, it runs only in Windows Sandbox")
        return 2
    if hasattr(sys.stdout, "reconfigure"):                # not under a test's captured output
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    problems = run(a.chrome_bin, a.launcher, a.updater, a.work, a.variant)
    print("PORTABLE DRIVE EVENTS: PASSED" if not problems else f"PORTABLE DRIVE EVENTS: FAILED ({len(problems)} problem(s))")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
