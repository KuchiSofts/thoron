#!/usr/bin/env python3
# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""The Windows SSE4 build on an emulated processor without AVX (ROADMAP P2.7). Windows only.

In Windows Sandbox with no network, the browser of each build (the installer's `Chrome-bin`, read-only) runs
headless with its child processes, first as it is and then under Intel SDE emulating an Intel Westmere (2010:
SSE4.2, no AVX). SDE follows every child process; it logs each instruction the emulated processor lacks into one
file per process and lets the process go on (`-chip_check_die 0`), so no process can die of one unseen.

    sse4, native    the SSE4 browser draws a local page (a screenshot) on the real processor
    sse4, Westmere  every process the SSE4 browser starts under the emulation logs no invalid instruction
    avx2, control   the AVX2 browser under the same emulation logs invalid instructions: the emulation refuses AVX

The SSE4 browser does not get to draw the page under SDE: in every child process, and under the emulation of a
Haswell (with AVX2) as well, SDE reports an access fault at one address outside the browser's modules (checked
2026-11-23), so it is the emulator's, not the build's. On Linux, QEMU's Westmere draws the page
(`tools/qa/linux_sse4_smoke_check.py`).

Intel SDE (free for any use under the Intel Simplified Software License) comes from Intel's download page; check
its SHA-256 there and unpack it as data. It only ever runs inside the Sandbox.

    py -3 -I tools/qa/sandbox_sse4_sde_check.py --sde <sde-external-...-win folder>
        --sse4 <SSE4 build's Chrome-bin> --avx2 <AVX2 build's Chrome-bin> [--timeout 3600]
Exit status 0 only when every step passes.
"""
from __future__ import annotations

import argparse
import json
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from xml.sax.saxutils import escape

SANDBOX = Path(r"C:\Windows\System32\WindowsSandbox.exe")
INVALID = "not valid for specified chip"
PAGE = ("<!doctype html><title>t</title><body><script>let s = 0; for (let i = 0; i < 200000; i++) s = (s + i * 7) "
        "% 1000003; document.body.textContent = 'sse4 smoke ' + s;</script></body>")

RUN = r"""$ErrorActionPreference = 'Continue'
$r = [ordered]@{ done = $false }
function Save { $r | ConvertTo-Json -Depth 3 | Set-Content -Encoding utf8 C:\Check\out\results.json }
foreach ($step in @(@('sse4', 'native'), @('sse4', 'sde'), @('avx2', 'sde'))) {
  $b, $mode = $step
  $shot = "C:\Check\out\$b-$mode.png"
  $flags = @('--no-sandbox', '--headless=new', '--disable-gpu', '--no-first-run', "--user-data-dir=C:\prof-$b-$mode",
             "--screenshot=$shot", '--window-size=480,200', 'file:///C:/Check/in/page.html')
  if ($mode -eq 'sde') {
    $prog = 'C:\Check\sde\sde.exe'
    $a = @('-wsm', '-chip_check_die', '0', '-chip_check_emit_file', '1', '-chip_check_file',
           "C:\Check\out\$b-chip-check.txt", '--', "C:\Check\$b\thoron.exe") + $flags
  } else { $prog = "C:\Check\$b\thoron.exe"; $a = $flags }
  $p = Start-Process $prog -ArgumentList $a -PassThru -NoNewWindow -RedirectStandardOutput "C:\Check\out\$b-$mode-out.txt" `
       -RedirectStandardError "C:\Check\out\$b-$mode-err.txt"
  $limit = if ($b -eq 'avx2') { 300000 } else { 1200000 }
  $ended = $p.WaitForExit($limit)
  if (-not $ended) { Stop-Process -Id $p.Id -Force; Get-Process thoron -ErrorAction SilentlyContinue | Stop-Process -Force }
  Start-Sleep -Seconds 3
  $r["$b-$mode-png"] = if (Test-Path $shot) { (Get-Item $shot).Length } else { 0 }
  Save
}
$r.done = $true
Save
Stop-Computer -Force
"""


def wsb(read_only: dict[str, Path], out: Path) -> str:
    folders = "".join(f"<MappedFolder><HostFolder>{escape(str(host))}</HostFolder><SandboxFolder>C:\\Check\\{name}"
                      "</SandboxFolder><ReadOnly>true</ReadOnly></MappedFolder>" for name, host in read_only.items())
    folders += (f"<MappedFolder><HostFolder>{escape(str(out))}</HostFolder><SandboxFolder>C:\\Check\\out"
                "</SandboxFolder><ReadOnly>false</ReadOnly></MappedFolder>")
    return ("<Configuration><Networking>Disable</Networking><VGpu>Disable</VGpu><MemoryInMB>5120</MemoryInMB>"
            "<ClipboardRedirection>Disable</ClipboardRedirection><PrinterRedirection>Disable</PrinterRedirection>"
            f"<MappedFolders>{folders}</MappedFolders><LogonCommand><Command>powershell.exe -NoProfile "
            "-ExecutionPolicy Bypass -File C:\\Check\\in\\run.ps1</Command></LogonCommand></Configuration>")


def problems(found: dict, out: Path) -> dict[str, list[str]]:
    """Each step's problems, from the results and the chip-check reports in `out`."""
    def reports(build: str) -> list[Path]:
        return sorted(out.glob(f"{build}-chip-check*.txt"))
    sse4 = reports("sse4")
    avx2 = reports("avx2")
    sse4_invalid = sum(f.read_text(encoding="utf-8", errors="replace").count(INVALID) for f in sse4)
    avx2_invalid = sum(f.read_text(encoding="utf-8", errors="replace").count(INVALID) for f in avx2)
    steps = {"sse4, native": [], "sse4, Westmere": [], "avx2, control": []}
    if not found.get("done"):
        steps["sse4, native"].append("the Sandbox's script did not finish")
    if found.get("sse4-native-png", 0) <= 1000:
        steps["sse4, native"].append("the SSE4 browser drew no page on the real processor")
    if len(sse4) < 3:
        steps["sse4, Westmere"].append(f"only {len(sse4)} process report(s): the emulation did not follow the browser")
    if sse4_invalid:
        steps["sse4, Westmere"].append(f"{sse4_invalid} instruction(s) a Westmere lacks")
    if not avx2_invalid:
        steps["avx2, control"].append("the emulation let the AVX2 build run: it refuses nothing")
    return steps


def run(sde: Path, sse4: Path, avx2: Path, timeout: float) -> tuple[dict, dict[str, list[str]], int]:
    for folder, name in ((sde, "sde.exe"), (sse4, "thoron.exe"), (avx2, "thoron.exe")):
        if not (folder / name).is_file():
            raise SystemExit(f"{folder} has no {name}")
    if subprocess.run(["tasklist", "/FI", "IMAGENAME eq WindowsSandboxClient.exe"], capture_output=True,
                      text=True).stdout.count("WindowsSandboxClient.exe"):
        raise SystemExit("a Windows Sandbox is open; close it first (only one can run)")
    work = Path(tempfile.mkdtemp(prefix="sse4-sde-"))
    try:
        (work / "in").mkdir()
        (work / "out").mkdir()
        (work / "in" / "page.html").write_text(PAGE, encoding="utf-8")
        (work / "in" / "run.ps1").write_text(RUN, encoding="utf-8-sig", newline="\r\n")
        (work / "check.wsb").write_text(wsb({"in": work / "in", "sde": sde, "sse4": sse4, "avx2": avx2}, work / "out"),
                                        encoding="utf-8")
        subprocess.Popen([str(SANDBOX), str(work / "check.wsb")])
        end, found = time.monotonic() + timeout, {}
        while time.monotonic() < end and not found.get("done"):
            time.sleep(10)
            try:
                found = json.loads((work / "out" / "results.json").read_text(encoding="utf-8-sig"))
            except (OSError, ValueError):
                found = {}
        grace = time.monotonic() + 90
        while time.monotonic() < grace and "WindowsSandboxClient.exe" in subprocess.run(
                ["tasklist", "/FI", "IMAGENAME eq WindowsSandboxClient.exe"], capture_output=True, text=True).stdout:
            time.sleep(3)
        for name in ("WindowsSandboxClient.exe", "WindowsSandbox.exe"):
            subprocess.run(["taskkill", "/IM", name, "/F"], capture_output=True)
        count = len(list((work / "out").glob("sse4-chip-check*.txt")))
        return found, problems(found, work / "out"), count
    finally:
        shutil.rmtree(work, ignore_errors=True)


def main(argv: list[str]) -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--sde", type=Path, required=True)
    p.add_argument("--sse4", type=Path, required=True)
    p.add_argument("--avx2", type=Path, required=True)
    p.add_argument("--timeout", type=float, default=3600)
    a = p.parse_args(argv)
    found, steps, count = run(a.sde.resolve(), a.sse4.resolve(), a.avx2.resolve(), a.timeout)
    failed = 0
    for step, issues in steps.items():
        print(f"{'PASS' if not issues else 'FAIL'}  {step}")
        for issue in issues:
            print(f"      {issue}")
        failed += len(issues)
    print(f"({count} SSE4 process report(s); the page under SDE: drawn {found.get('sse4-sde-png', 0) > 1000})")
    print(f"WINDOWS SSE4 SDE CHECK: {'PASSED' if not failed else f'FAILED ({failed} problem(s))'}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
