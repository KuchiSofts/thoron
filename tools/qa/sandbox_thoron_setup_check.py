#!/usr/bin/env python3
# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""ThoronSetup installs real Thoron releases, one after the other, on a clean Windows (ROADMAP P3.19). Windows only.

tools/qa/thoron_setup_check.py runs ThoronSetup's build for tests on this PC with a stand-in for the installer.
This check gives it the real installers of two builds, in Windows Sandbox (a clean Windows, gone when it closes,
its network off). The releases are made and signed here with the published test key, the only key the build for
tests trusts; it reads a release from a folder (`--from-folder`) and says its outcome in a file
(`--message-file`). Then the same thoron_setup_for_tests.exe:

    first     with nothing installed, release A: Setup checks A's installer against the signed manifest and runs
              it: exit 0, and A's version folder is installed
    next      release B, a newer build (--next must be newer than --first): the same Setup installs it over A:
              exit 0, B's folder is there
    changed   a newer release whose installer differs by one byte from what its signed manifest names: the
              download is deleted and never run (exit 5); the version folders stay as they were after "next"
    forged    a manifest changed after it was signed: Setup cannot verify it (exit 2, bad_signature); the version
              folders stay as they were after "next"

After every step Setup's download folder (%TEMP%\\ThoronSetup in the Sandbox) must be empty.

It needs an x64 host with AVX2: the releases are the win-x64-avx2 build, and the Sandbox has the host's
processor. Elsewhere Setup finds no installer for this computer (exit 3) and the check fails.

The script that runs in the Sandbox stops at once under any other account. The check refuses to start while a
Windows Sandbox already runs (only one can, and it closes its own at the end), and deletes --work only when that
holds nothing but what it writes there itself (in, out and a .wsb file).

The shipped ThoronSetup.exe differs from this build only by the key it trusts and by the switches for tests,
which it does not have (thoron_setup_check.py --shipped checks that, and release.py before a release). It cannot
be pointed at another server, so its own run with Thoron's key waits for the first published release: in the
Sandbox neither a hosts file entry nor Windows' proxy setting reached its HTTP client (measured 2026-11-27).

    py -3 -I tools/qa/sandbox_thoron_setup_check.py --setup <out>\\thoron_setup_for_tests.exe
        --first <installer of release A> --next <installer of release B> --work <scratch dir>
Exit status 0 only when every step passes.
"""
from __future__ import annotations

import argparse
import json
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

if __package__ in (None, ""):  # running as a script under `py -3 -I`: make `tools` importable
    sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from tools.qa import about_updater_states_check as st  # noqa: E402
from tools.qa import sandbox_install_check as sb  # noqa: E402
from tools.update import manifest as mf  # noqa: E402

VARIANT = "win-x64-avx2"
STEPS = ("first", "next", "changed", "forged")
# the exit status and the words of Setup's message each step should end with
WANT = {"first": (0, "is installed"), "next": (0, "is installed"), "changed": (5, "is not the installer"),
        "forged": (2, "cannot verify the release (bad_signature)")}
_INSTALLER_VERSION = re.compile(r"\d+\.\d+\.\d+\.\d+")
GUARD = "if ($env:USERNAME -ne 'WDAGUtilityAccount') { 'only inside Windows Sandbox'; exit 2 }"
OWN = ("in", "out")         # what prepare() makes in --work, beside the Sandbox's .wsb file

RUN = GUARD + r"""
$ErrorActionPreference = 'Continue'
$in = 'C:\ThoronTest\in'
$out = 'C:\ThoronTest\out'
$r = [ordered]@{}
function Save { $r | ConvertTo-Json -Depth 5 | Set-Content -Encoding utf8 (Join-Path $out 'results.json') }
function Trace($text) { Add-Content -Encoding utf8 -Path (Join-Path $out 'trace.txt') -Value "$(Get-Date -Format HH:mm:ss) $text" }
$app = Join-Path $env:LOCALAPPDATA 'Thoron\Application'
# The installer Setup runs asks a person first and shows its result (Windows task dialogs, mini_installer.cc):
# its buttons are pressed by their IDs with TDM_CLICK_BUTTON, so no button's text (Windows' language) is needed.
Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class Dialogs {
  public delegate bool EnumProc(IntPtr window, IntPtr data);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc proc, IntPtr data);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder name, int size);
  [DllImport("user32.dll")] static extern IntPtr SendMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
  public static IntPtr Find(uint pid) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((window, data) => {
      uint owner; GetWindowThreadProcessId(window, out owner);
      var name = new StringBuilder(64); GetClassName(window, name, 64);
      if (owner == pid && IsWindowVisible(window) && name.ToString() == "#32770") { found = window; return false; }
      return true;
    }, IntPtr.Zero);
    return found;
  }
  // TDM_CLICK_BUTTON (WM_USER + 102)
  public static void Click(IntPtr dialog, int button) { SendMessage(dialog, 0x0400 + 102, (IntPtr)button, IntPtr.Zero); }
}
'@
function RunSetup($step) {
  $copy = Join-Path $env:TEMP 'thoron_setup_for_tests.exe'
  Copy-Item (Join-Path $in 'thoron_setup_for_tests.exe') $copy -Force
  $message = Join-Path $out "message-$step.txt"
  $p = Start-Process $copy -ArgumentList "--from-folder=$(Join-Path $in "www\$step")", "--message-file=$message" -PassThru
  $asked = @{}
  $until = (Get-Date).AddMinutes(10)
  while (-not $p.HasExited -and (Get-Date) -lt $until) {
    Start-Sleep -Seconds 1
    # Setup runs the installer from %TEMP%\ThoronSetup\<start of its SHA-256>.exe
    foreach ($installer in @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Path -like '*\ThoronSetup\*.exe' })) {
      $dialog = [Dialogs]::Find([uint32]$installer.Id)
      if ($dialog -eq [IntPtr]::Zero) { continue }
      if (-not $asked.ContainsKey($installer.Id)) {
        [Dialogs]::Click($dialog, 6)          # IDYES: Install
        $asked[$installer.Id] = Get-Date
        Trace "step $step installer asked, Install pressed"
      } elseif (((Get-Date) - $asked[$installer.Id]).TotalSeconds -gt 5) {
        [Dialogs]::Click($dialog, 1)          # IDOK: the result's OK, once the install has run
      }
    }
  }
  if (-not $p.HasExited) { $p.Kill(); $code = 'timeout' } else { $code = $p.ExitCode }
  # a Thoron the installer started is closed again, so the next step updates a copy that is not running
  Get-Process thoron -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | ForEach-Object { try { [void]$_.CloseMainWindow() } catch {} }
  Start-Sleep -Seconds 8
  Get-Process thoron -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
  $folders = @(Get-ChildItem $app -Directory -ErrorAction SilentlyContinue | Where-Object { $_.Name -match '^\d+\.\d+\.\d+\.\d+$' } | ForEach-Object { $_.Name })
  $said = if (Test-Path $message) { (Get-Content -Raw -Encoding utf8 $message).Trim() } else { '' }
  # Setup deletes its download once it has run it, or once it found it is not the installer the release names
  $left = @(Get-ChildItem (Join-Path $env:TEMP 'ThoronSetup') -Force -ErrorAction SilentlyContinue).Count
  $r[$step] = [ordered]@{ exit = "$code"; said = $said; folders = ($folders -join ','); temp_left = "$left" }
  Save
  Trace "step $step exit $code; folders $($folders -join ','); left in ThoronSetup $left"
}
try {
  foreach ($step in @('first', 'next', 'changed', 'forged')) { RunSetup $step }
} catch {
  $r.error = "$_"
}
$r.done = $true
Save
Trace 'done'
Stop-Computer -Force
"""


def installer_version(installer: Path) -> str:
    """The build version a Thoron installer holds (its name says it: thoron_<version>_AVX2_mini_installer.exe)."""
    m = _INSTALLER_VERSION.search(installer.name)
    if not m:
        raise ValueError(f"{installer.name} does not name its version")
    return m.group(0)


def step_folder(www: Path, step: str, version: str, thoron: str, installer: bytes, name: str, key: bytes,
                min_updater: str, named: bytes | None = None, forge: bool = False) -> None:
    """A step's release: the installer and the manifest that names it (or names `named` when the file given
    differs from it), signed; `forge` changes the manifest after it was signed."""
    folder = www / step
    folder.mkdir(parents=True)
    (folder / name).write_bytes(installer)
    listed = folder / f".named-{name}"
    listed.write_bytes(named if named is not None else installer)
    entry = mf.file_entry(listed, f"https://github.com/{st.GH_REPO}/releases/download/v{thoron}/{name}")
    listed.unlink()
    raw, sig = st.signed(version, {VARIANT: {"installed": {"full": entry}}}, min_updater=min_updater,
                         thoron_version=thoron, key=key)
    if forge:
        raw = raw.replace(b'"stable"', b'"stablE"', 1) if b'"stable"' in raw else raw + b" "
    (folder / mf.MANIFEST_NAME).write_bytes(raw)
    (folder / mf.SIGNATURE_NAME).write_bytes(sig)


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


def prepare(work: Path, setup: Path, first: Path, nxt: Path, key: bytes = st.TEST_KEY) -> dict:
    """The Sandbox's input in `work`. ValueError, before anything is deleted, when --next is not newer than --first
    or `work` holds more than this check writes there."""
    a, b = installer_version(first), installer_version(nxt)
    if sb._version(b) <= sb._version(a):
        raise ValueError(f"--next ({b}) is not newer than --first ({a})")
    refused = work_refusal(work)
    if refused:
        raise ValueError(refused)
    if work.exists():
        shutil.rmtree(work, ignore_errors=True)
    for name in OWN:
        (work / name).mkdir(parents=True)
    newer = st.bump(b, 1)
    www = work / "in" / "www"
    first_bytes, next_bytes = first.read_bytes(), nxt.read_bytes()
    step_folder(www, "first", a, "0.1.1", first_bytes, first.name, key, a)
    step_folder(www, "next", b, "0.1.2", next_bytes, nxt.name, key, a)
    changed = bytearray(next_bytes)
    changed[len(changed) // 2] ^= 0xFF
    later = f"thoron_{newer}_AVX2_mini_installer.exe"
    step_folder(www, "changed", newer, "0.1.3", bytes(changed), later, key, a, named=next_bytes)
    step_folder(www, "forged", newer, "0.1.3", next_bytes, later, key, a, forge=True)
    shutil.copy2(setup, work / "in" / "thoron_setup_for_tests.exe")
    (work / "in" / "run.ps1").write_text(RUN, encoding="utf-8-sig", newline="\r\n")
    return {"first": a, "next": b, "newer": newer}


def problems(r: dict, versions: dict) -> list[str]:
    out = []
    if r.get("error"):
        out.append(f"the script stopped: {r['error']}")
    for step in STEPS:
        got = r.get(step) or {}
        code, words = WANT[step]
        if str(got.get("exit")) != str(code):
            out.append(f"{step}: Setup ended with {got.get('exit')!r}, not {code} ({got.get('said') or 'no message'})")
        elif words not in str(got.get("said", "")):
            out.append(f"{step}: Setup's message does not say {words!r}: {got.get('said')!r}")
        if str(got.get("temp_left")) != "0":
            out.append(f"{step}: Setup's download folder (%TEMP%\\ThoronSetup) is not empty after it "
                       f"({got.get('temp_left')!r} left)")
    folders = lambda step: sorted(f for f in str((r.get(step) or {}).get("folders", "")).split(",") if f)
    if versions["first"] not in folders("first"):
        out.append(f"first: {versions['first']} is not installed ({folders('first')})")
    if versions["next"] not in folders("next"):
        out.append(f"next: {versions['next']} is not installed ({folders('next')})")
    for step in ("changed", "forged"):
        if folders(step) != folders("next"):
            out.append(f"{step}: the version folders are {folders(step)}, not {folders('next')} as after next")
    return out


def run(work: Path, timeout: float) -> dict:
    refused = sandbox_refusal()
    if refused:
        return {"error": refused}
    config = work / "thoron-setup.wsb"
    config.write_text(sb.wsb(work), encoding="utf-8")
    subprocess.Popen([sb.SANDBOX, str(config)])
    results = work / "out" / "results.json"
    end = time.monotonic() + timeout
    found = sb.read_results(results)
    while time.monotonic() < end and not found.get("done"):
        time.sleep(5)
        found = sb.read_results(results)
    sb.close_sandbox()
    return found


def main(argv: list[str]) -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--setup", type=Path, required=True, help="thoron_setup_for_tests.exe")
    p.add_argument("--first", type=Path, required=True, help="the installer of release A")
    p.add_argument("--next", type=Path, required=True, help="the installer of release B, a newer build")
    p.add_argument("--work", type=Path, required=True)
    p.add_argument("--timeout", type=float, default=2400)
    a = p.parse_args(argv)
    refused = sandbox_refusal()
    if not refused:
        try:
            versions = prepare(a.work.resolve(), a.setup.resolve(), a.first.resolve(), a.next.resolve())
        except ValueError as e:
            refused = str(e)
    if refused:
        print(f"THORON SETUP CHECK: refused ({refused})")
        return 2
    found = run(a.work.resolve(), a.timeout)
    print(json.dumps({k: found.get(k) for k in STEPS}, indent=1))
    if not found.get("done"):
        print(f"THORON SETUP CHECK: NOT FINISHED ({found.get('error', '')})")
        return 1
    issues = problems(found, versions)
    for issue in issues:
        print(f"FAIL  {issue}")
    print(f"THORON SETUP CHECK ({versions['first']} then {versions['next']}): "
          f"{'PASSED' if not issues else f'FAILED ({len(issues)} problem(s))'}")
    return 1 if issues else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
