#!/usr/bin/env python3
# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""The portable package on drives formatted as USB drives are: exFAT and FAT32 (ROADMAP P2.8, P3.12). Windows only.

A USB drive brings its own file system (FAT32 or exFAT: no Windows permissions, no links, coarser times, a
4 GB limit for a file on FAT32) and another drive letter. In Windows Sandbox (a clean Windows, gone when it closes;
its network off; its logon script runs as an administrator) the script makes two virtual disks with diskpart, one
formatted exFAT and one FAT32, each with a drive letter of its own, and runs on each, with the scratch folder on
that drive:

    portable    tools/qa/portable_check.py: the package unpacked into folders with spaces, several scripts and
                hard characters, started through its launcher, the profile in the folder, started again, the
                folder moved, nothing left beside it, and the package as the root of a drive letter
    update      tools/qa/portable_update_check.py: an older portable copy updated by its own updater from the
                release's package, the setting kept, the status, the refusals and the rollback with the profile
                put back byte for byte

and then tools/qa/portable_drive_events.py on a FAT32 disk of its own: the drive write-protected, and the drive
pulled out while Thoron runs.

A disk counts as made when diskpart ends with 0 and Windows reports the file system asked for on its letter;
diskpart's words are never read (the Sandbox shows the host's Windows language). The script that runs in the
Sandbox stops at once under any other account. The check refuses to start while a Windows Sandbox already runs
(only one can, and it closes its own at the end), and deletes --work only when that holds nothing but what it
writes there itself (in, out and a .wsb file).

What a virtual disk does not show of a real USB drive: its speed (docs/release/PORTABLE.md, section 4.2).

    py -3 -I tools/qa/sandbox_portable_drive_check.py --chrome-bin <Chrome-bin> --launcher <thoron_launcher.exe>
        --updater <thoron_update.exe> --work <scratch dir>
Exit status 0 only when both checks pass on both drives.
"""
from __future__ import annotations

import argparse
import json
import os
import shutil
import stat
import subprocess
import sys
import time
from pathlib import Path

if __package__ in (None, ""):  # running as a script under `py -3 -I`: make `tools` importable
    sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from tools.qa import sandbox_install_check as sb  # noqa: E402
from tools.qa.sandbox_import_guide_check import copy_python  # noqa: E402

REPO = Path(__file__).resolve().parents[2]
DRIVES = (("exfat", "U"), ("fat32", "V"))
CHECKS = (("portable", "portable_check.py", "PORTABLE CHECK: PASSED"),
          ("update", "portable_update_check.py", "PORTABLE UPDATE CHECK: PASSED"))

GUARD = "if ($env:USERNAME -ne 'WDAGUtilityAccount') { 'only inside Windows Sandbox'; exit 2 }"
OWN = ("in", "out")         # what prepare() makes in --work, beside the Sandbox's .wsb file

RUN = GUARD + r"""
$ErrorActionPreference = 'Continue'
$in = 'C:\ThoronTest\in'
$out = 'C:\ThoronTest\out'
$python = Join-Path $in 'python\python.exe'
$r = [ordered]@{}
function Save { $r | ConvertTo-Json -Depth 5 | Set-Content -Encoding utf8 (Join-Path $out 'results.json') }
function Trace($text) { Add-Content -Encoding utf8 -Path (Join-Path $out 'trace.txt') -Value "$(Get-Date -Format HH:mm:ss) $text" }
try {
  foreach ($drive in @(@('exfat', 'U'), @('fat32', 'V'))) {
    $fs, $letter = $drive
    $script = "create vdisk file=C:\usb-$fs.vhdx maximum=8000 type=expandable`r`nattach vdisk`r`ncreate partition primary`r`nformat fs=$fs quick label=THORONUSB`r`nassign letter=$letter`r`n"
    Set-Content -Encoding ascii "C:\dp-$fs.txt" $script
    $null = diskpart /s "C:\dp-$fs.txt" 2>&1
    $r["${fs}_disk"] = "$LASTEXITCODE"
    # the file system Windows reports for the letter (GetVolumeInformation), never diskpart's words: those are
    # in Windows' language
    $r["${fs}_fs"] = ''
    try { $r["${fs}_fs"] = (New-Object System.IO.DriveInfo $letter).DriveFormat } catch {}
    $r["${fs}_letter"] = Test-Path "${letter}:\"
    Save
    Trace "$fs disk on ${letter}: $($r["${fs}_letter"]), file system $($r["${fs}_fs"])"
    foreach ($check in @(@('portable', 'portable_check.py'), @('update', 'portable_update_check.py'))) {
      $name, $file = $check
      $log = Join-Path $out "$name-$fs.txt"
      $p = Start-Process $python -ArgumentList '-I', (Join-Path $in "thoron-main\tools\qa\$file"), '--chrome-bin', (Join-Path $in 'Chrome-bin'), '--launcher', (Join-Path $in 'thoron_launcher.exe'), '--updater', (Join-Path $in 'thoron_update.exe'), '--work', "${letter}:\$name" -NoNewWindow -PassThru -RedirectStandardOutput $log -RedirectStandardError (Join-Path $out "$name-$fs-err.txt")
      $null = $p.Handle                 # held now, or PowerShell reports no exit code once the process has ended
      if (-not $p.WaitForExit(2400000)) { $p.Kill(); $code = 'timeout' } else { $code = $p.ExitCode }
      $r["${name}_$fs"] = "$code"
      Save
      Trace "$name on $fs exit $code"
    }
  }
  # write protection and pulling the drive out, on a disk of their own (portable_drive_events.py)
  $log = Join-Path $out 'events.txt'
  $p = Start-Process $python -ArgumentList '-I', (Join-Path $in 'thoron-main\tools\qa\portable_drive_events.py'), '--chrome-bin', (Join-Path $in 'Chrome-bin'), '--launcher', (Join-Path $in 'thoron_launcher.exe'), '--updater', (Join-Path $in 'thoron_update.exe'), '--work', 'C:\events' -NoNewWindow -PassThru -RedirectStandardOutput $log -RedirectStandardError (Join-Path $out 'events-err.txt')
  $null = $p.Handle
  if (-not $p.WaitForExit(2400000)) { $p.Kill(); $code = 'timeout' } else { $code = $p.ExitCode }
  $r.events = "$code"
  Save
  Trace "events exit $code"
} catch {
  $r.error = "$_"
}
$r.done = $true
Save
Trace 'done'
Stop-Computer -Force
"""


def _writable(func, path, _exc) -> None:
    os.chmod(path, stat.S_IWRITE)
    func(path)


def work_refusal(work: Path) -> str | None:
    """Why --work may not be deleted; None when it is not there or holds only what this check writes there."""
    if not work.exists():
        return None
    if not work.is_dir():
        return f"--work {work} is not a folder"
    others = sorted(p.name for p in work.iterdir()
                    if not ((p.name in OWN and p.is_dir()) or (p.suffix.lower() == ".wsb" and p.is_file())))
    if others:
        return (f"--work {work} holds more than this check writes there ({', '.join(others[:5])}); "
                "give it an empty or a new folder")
    return None


def sandbox_refusal() -> str | None:
    """Why Windows Sandbox cannot be started for this check; None when it can."""
    if not Path(sb.SANDBOX).is_file():
        return "Windows Sandbox is not on"
    if sb._sandbox_running():
        return "a Windows Sandbox already runs; only one can, and this check closes its own at the end"
    return None


def prepare(chrome_bin: Path, launcher: Path, updater: Path, work: Path) -> None:
    refused = work_refusal(work)
    if refused:
        raise ValueError(refused)
    if work.exists():
        shutil.rmtree(work, onexc=_writable)
    for name in ("in", "out"):
        (work / name).mkdir(parents=True)
    shutil.copytree(chrome_bin, work / "in" / "Chrome-bin")
    shutil.copy2(launcher, work / "in" / "thoron_launcher.exe")
    shutil.copy2(updater, work / "in" / "thoron_update.exe")
    shutil.copytree(REPO / "tools", work / "in/thoron-main/tools", ignore=shutil.ignore_patterns("__pycache__", "*.pyc"))
    copy_python(work / "in/python")
    (work / "in/run.ps1").write_text(RUN, encoding="utf-8-sig", newline="\r\n")


def problems(r: dict, logs: dict[str, str]) -> list[str]:
    out = []
    if r.get("error"):
        out.append(f"the script stopped: {r['error']}")
    for fs, letter in DRIVES:
        made = str(r.get(f"{fs}_fs") or "")
        if str(r.get(f"{fs}_disk")) != "0" or made.lower() != fs or not r.get(f"{fs}_letter"):
            out.append(f"{fs}: the virtual disk was not made on {letter}: (diskpart {r.get(f'{fs}_disk')!r}, "
                       f"file system {made or 'none'})")
            continue
        for name, _, passed in CHECKS:
            code, said = str(r.get(f"{name}_{fs}")), logs.get(f"{name}-{fs}", "")
            if code != "0" or passed not in said:
                last = [line for line in said.splitlines() if line.strip()][-3:]
                out.append(f"{name} on {fs}: exit {code}; " + " | ".join(last))
    said = logs.get("events", "")
    if str(r.get("events")) != "0" or "PORTABLE DRIVE EVENTS: PASSED" not in said:
        out += [f"events: {line[6:]}" for line in said.splitlines() if line.startswith("FAIL  ")] or                [f"events: exit {r.get('events')!r}"]
    return out


def run(work: Path, timeout: float) -> dict:
    refused = sandbox_refusal()
    if refused:
        return {"error": refused}
    config = work / "portable-drives.wsb"
    config.write_text(sb.wsb(work), encoding="utf-8")
    subprocess.Popen([sb.SANDBOX, str(config)])
    results = work / "out" / "results.json"
    end = time.monotonic() + timeout
    found = sb.read_results(results)
    while time.monotonic() < end and not found.get("done"):
        time.sleep(10)
        found = sb.read_results(results)
    sb.close_sandbox()
    return found


def main(argv: list[str]) -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--chrome-bin", type=Path, required=True)
    p.add_argument("--launcher", type=Path, required=True)
    p.add_argument("--updater", type=Path, required=True)
    p.add_argument("--work", type=Path, required=True)
    p.add_argument("--timeout", type=float, default=10800)
    a = p.parse_args(argv)
    if hasattr(sys.stdout, "reconfigure"):    # the checks' folder names are in several scripts
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    work = a.work.resolve()
    refused = sandbox_refusal()
    if not refused:
        try:
            prepare(a.chrome_bin.resolve(), a.launcher.resolve(), a.updater.resolve(), work)
        except ValueError as e:
            refused = str(e)
    if refused:
        print(f"PORTABLE DRIVE CHECK: refused ({refused})")
        return 2
    found = run(work, a.timeout)
    logs = {}
    for fs, _ in DRIVES:
        for name, _, _ in CHECKS:
            f = work / "out" / f"{name}-{fs}.txt"
            logs[f"{name}-{fs}"] = f.read_text(encoding="utf-8", errors="replace") if f.exists() else ""
    events = work / "out" / "events.txt"
    logs["events"] = events.read_text(encoding="utf-8", errors="replace") if events.exists() else ""
    print(json.dumps({k: v for k, v in found.items()}, indent=1))
    if not found.get("done"):
        print(f"PORTABLE DRIVE CHECK: NOT FINISHED ({found.get('error', '')})")
        return 1
    issues = problems(found, logs)
    for issue in issues:
        print(f"FAIL  {issue}")
    print(f"PORTABLE DRIVE CHECK (exFAT and FAT32): {'PASSED' if not issues else f'FAILED ({len(issues)} problem(s))'}")
    return 1 if issues else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
