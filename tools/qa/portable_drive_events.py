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
                runs; the browser is closed, the disk attached again, and Thoron started: it runs on its profile,
                which still reads (Local State and Preferences are whole JSON) and holds a setting from before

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


def diskpart(*lines: str) -> str:
    script = Path(os.environ.get("TEMP", r"C:\Windows\Temp")) / "thoron-diskpart.txt"
    script.write_text("\r\n".join(lines) + "\r\n", encoding="ascii")
    done = subprocess.run(["diskpart", "/s", str(script)], capture_output=True, text=True, errors="replace")
    return done.stdout


def attach(readonly: bool = False) -> bool:
    diskpart(f"select vdisk file={VHD}", "attach vdisk" + (" readonly" if readonly else ""))
    for _ in range(30):
        if Path(f"{LETTER}:\\").exists():
            return True
        diskpart(f"select vdisk file={VHD}", "select partition 1", f"assign letter={LETTER}")
        time.sleep(1)
    return False


def detach() -> None:
    diskpart(f"select vdisk file={VHD}", "detach vdisk")
    for _ in range(30):
        if not Path(f"{LETTER}:\\").exists():
            return
        time.sleep(1)


def make_disk() -> bool:
    VHD.unlink(missing_ok=True)
    said = diskpart(f"create vdisk file={VHD} maximum=4000 type=expandable", "attach vdisk",
                    "create partition primary", "format fs=fat32 quick label=THORONUSB", f"assign letter={LETTER}")
    return "successfully formatted" in said and Path(f"{LETTER}:\\").exists()


def whole_json(path: Path) -> bool:
    try:
        json.loads(path.read_text(encoding="utf-8"))
        return True
    except (OSError, ValueError):
        return False


def run(chrome_bin: Path, launcher: Path, updater: Path, work: Path, variant: str) -> list[str]:
    problems: list[str] = []

    def step(name: str, found: list[str], detail: str) -> None:
        print(f"{'PASS' if not found else 'FAIL'}  {name}: {detail}" + "".join(f" | {p}" for p in found), flush=True)
        problems.extend(f"{name}: {p}" for p in found)

    work.mkdir(parents=True, exist_ok=True)
    working, temp = work / "working directory", work / "temp"
    working.mkdir(exist_ok=True)
    temp.mkdir(exist_ok=True)
    if not make_disk():
        step("disk", ["the FAT32 virtual disk was not made"], f"{LETTER}:")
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
    detach()
    attach()
    found, detail = [], ""
    profile = package / po.PROFILE_DIR
    (profile / "DevToolsActivePort").unlink(missing_ok=True)
    env = dict(os.environ, TEMP=str(temp), TMP=str(temp), THORON_LAUNCHER_MESSAGE_FILE=str(temp.parent / pc.SAID))
    launcher_proc = subprocess.Popen(pc.start_line(package), cwd=working, env=env, stdin=subprocess.DEVNULL,
                                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                     creationflags=subprocess.CREATE_NO_WINDOW)
    try:
        launcher_proc.wait(timeout=pc.LAUNCHER_S)
        port = pc.devtools_port(profile)
        ws = pc.WebSocket(pc._open(port, "chrome://settings/")["webSocketDebuggerUrl"])
        pc.wait_for(ws, pc.READY_JS, bool)
        pc.evaluate(ws, pc.SET_JS % 33)
        changed = pc.evaluate(ws, pc.GET_JS)
        ws.close()
        time.sleep(3)
        detach()                                         # pulled out, Thoron still running
        time.sleep(10)
        alive = len(pc.own_processes(belongs))
        detail = f"setting 33 set ({changed}), the disk detached while {alive} Thoron processes ran"
    except Exception as e:                               # noqa: BLE001 - recorded as the step's problem
        found.append(f"{type(e).__name__}: {e}")
    finally:
        pc.stop_own(belongs, temp, patience_s=5)
        # processes of a detached drive are matched by their program path, which no longer opens: stop by name
        subprocess.run(["taskkill", "/F", "/IM", po.PROGRAM], capture_output=True)
    back = attach()
    again = pc.one_start(package, working, temp, None, belongs) if back else {"error": "not attached again"}
    if again.get("error"):
        found.append(f"the next start: {again['error']}")
    if again.get("before") not in (21, 33):
        found.append(f"the setting reads {again.get('before')!r}, neither the one from before nor the new one")
    for name in ("Local State", "Default/Preferences"):
        if not whole_json(profile / name):
            found.append(f"{name} is not whole JSON")
    step("pulled", found, f"{detail}; attached again: {back}; the next start ran on its profile, setting "
                          f"{again.get('before')!r}; Local State and Preferences whole")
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
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    if os.name != "nt":
        print("PORTABLE DRIVE EVENTS: does not apply here (the package is for Windows)")
        return 0
    if os.environ.get("USERNAME") != SANDBOX_ACCOUNT:
        # it makes and detaches disks and stops every thoron.exe after a pull: never on a person's own PC
        print("PORTABLE DRIVE EVENTS: refused, it runs only in Windows Sandbox")
        return 2
    problems = run(a.chrome_bin, a.launcher, a.updater, a.work, a.variant)
    print("PORTABLE DRIVE EVENTS: PASSED" if not problems else f"PORTABLE DRIVE EVENTS: FAILED ({len(problems)} problem(s))")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
