#!/usr/bin/env python3
# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""An installed Thoron updated by its own updater, on a clean Windows (ROADMAP P3.20, P3.6). Windows only.

In Windows Sandbox (a clean Windows, gone when it closes, networking off) the older build is installed for the
user. github.com, where the updater looks, is a server on the Sandbox's own 127.0.0.1 (`--host-resolver-rules`,
every other name unresolvable) with a certificate made for this run and trusted by this browser only
(`--ignore-certificate-errors-spki-list`); it serves an update manifest, signed on this PC as `release.py` signs a
release's, that names the newer build's installer as the package of an installed copy. Then, as a person would:

    first start  Thoron starts, makes its profile and is closed; a file is put into the profile, and
                 tools/qa/profile_check.py takes its snapshot
    update       Thoron starts again and its About page is opened, which asks the updater to look: the line
                 says "checking", then "updating" with its percentage, then asks for a relaunch; the installer
                 ran while Thoron was running (Chromium's in-use update: new_thoron.exe beside thoron.exe)
    relaunch     Thoron is closed and started again: thoron.exe is the newer build, new_thoron.exe is gone, the
                 About page says it is up to date
    profile      the file is still there, and profile_check.py finds the profile 1:1

The build must trust the key the manifest is signed with: a release build holds Thoron's key, so give its private
half with `--manifest-key` (the file the key ceremony unlocked; never printed); a build that trusts the published
test key needs none.

    py -3 -I tools/qa/sandbox_browser_update_check.py --installer <older thoron_AVX2_mini_installer.exe>
        --newer <newer thoron_AVX2_mini_installer.exe> --work <scratch dir> [--manifest-key <file>]
Exit status 0 only when every step passes. Nothing is installed on the PC itself.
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
from tools.qa.about_updater_check import READ_STATUS  # noqa: E402
from tools.qa.sandbox_import_guide_check import copy_python  # noqa: E402
from tools.update import manifest as mf  # noqa: E402

REPO = Path(__file__).resolve().parents[2]
PORT = 4443
DEVTOOLS = 9335
NEWER_THORON = "0.1.2"

# the stand-in for github.com, inside the Sandbox: the files of in\www by their names, under the release paths
SERVE = r'''import http.server, ssl, sys
from pathlib import Path
WWW = Path(r"C:\ThoronTest\in\www")
LOG = Path(r"C:\ThoronTest\out\served.txt")


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def do_GET(self):
        name = self.path.rsplit("/", 1)[-1]
        f = WWW / name
        found = self.path.startswith("/KuchiSofts/thoron/releases/") and f.is_file() and f.parent == WWW
        with LOG.open("a", encoding="utf-8") as log:
            log.write(f"{200 if found else 404} {self.path}\n")
        if not found:
            self.send_response(404)
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        data = f.read_bytes()
        self.send_response(200)
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        try:
            self.wfile.write(data)
        except OSError:
            pass


httpd = http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), Handler)
context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain(r"C:\ThoronTest\in\tls\server.crt", r"C:\ThoronTest\in\tls\server.key")
httpd.socket = context.wrap_socket(httpd.socket, server_side=True)
httpd.serve_forever()
'''

RUN = r"""$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
$out = 'C:\ThoronTest\out'
$r = [ordered]@{}
function Save { $r | ConvertTo-Json -Depth 6 | Set-Content -Encoding utf8 (Join-Path $out 'results.json') }
function Trace($text) { Add-Content -Encoding utf8 -Path (Join-Path $out 'trace.txt') -Value "$(Get-Date -Format HH:mm:ss) $text" }
function Mark($step) { $r.reached = $step; Save; Trace "step: $step" }
$python = 'C:\ThoronTest\in\python\python.exe'
$tools = 'C:\ThoronTest\in\thoron-main'
$port = @DEVTOOLS@
$app = Join-Path $env:LOCALAPPDATA 'Thoron\Application'
$exe = Join-Path $app 'thoron.exe'
$data = Join-Path $env:LOCALAPPDATA 'Thoron\User Data'
$read = Get-Content 'C:\ThoronTest\in\read_status.js' -Raw
$flags = @('--no-first-run', '--no-default-browser-check', "--remote-debugging-port=$port",
           '"--host-resolver-rules=MAP github.com 127.0.0.1:@PORT@, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1"',
           '--ignore-certificate-errors-spki-list=@SPKI@')
function Tabs { try { @((Invoke-RestMethod "http://127.0.0.1:$port/json/list" -TimeoutSec 10) | Where-Object { $_.type -eq 'page' }) } catch { @() } }
function Cdp($target, $method, $params) {
  $ws = New-Object System.Net.WebSockets.ClientWebSocket
  $none = [Threading.CancellationToken]::None
  [void]$ws.ConnectAsync([Uri]$target.webSocketDebuggerUrl, $none).Wait(10000)
  $msg = @{ id = 1; method = $method; params = $params } | ConvertTo-Json -Compress -Depth 6
  $bytes = [Text.Encoding]::UTF8.GetBytes($msg)
  [void]$ws.SendAsync((New-Object 'ArraySegment[byte]' (,$bytes)), 'Text', $true, $none).Wait(10000)
  $buffer = New-Object byte[] 1048576
  $got = $ws.ReceiveAsync((New-Object 'ArraySegment[byte]' (,$buffer)), $none)
  [void]$got.Wait(30000)
  $text = [Text.Encoding]::UTF8.GetString($buffer, 0, $got.Result.Count)
  $ws.Dispose()
  return $text
}
function Evaluate($tab, $expression) {
  $text = Cdp $tab 'Runtime.evaluate' @{ expression = $expression; returnByValue = $true }
  try { return (($text | ConvertFrom-Json).result.result.value) } catch { return $null }
}
function Running { [bool](Get-Process thoron -ErrorAction SilentlyContinue) }
function Start-Thoron {
  Trace "start $exe"
  Start-Process $exe -ArgumentList $flags | Out-Null
  $end = (Get-Date).AddSeconds(90)
  while (-not (Tabs) -and (Get-Date) -lt $end) { Start-Sleep -Seconds 2 }
  return [bool](Tabs)
}
function Stop-Thoron {
  # a normal exit of the whole browser through DevTools, as from its menu
  try { $browser = Invoke-RestMethod "http://127.0.0.1:$port/json/version" -TimeoutSec 10; [void](Cdp $browser 'Browser.close' @{}) } catch {}
  $end = (Get-Date).AddSeconds(90)
  while ((Running) -and (Get-Date) -lt $end) { Start-Sleep -Seconds 1 }
  $left = Running
  Start-Sleep -Seconds 5
  return -not $left
}
function Line($tab) {
  $v = Evaluate $tab $read
  try { $s = $v | ConvertFrom-Json; if ($s.shown) { return [string]$s.text } } catch {}
  return ''
}
function Snapshot($name) {
  $o = Join-Path $out "profile-$name.txt"
  $p = Start-Process $python -ArgumentList '-I', 'tools\qa\profile_check.py', 'snapshot', ('"' + $data + '"'), '--out', ('"' + (Join-Path $out "profile-$name.json") + '"') `
         -RedirectStandardOutput $o -RedirectStandardError (Join-Path $out "profile-$name-err.txt") -NoNewWindow -PassThru -WorkingDirectory $tools
  $null = $p.Handle
  if (-not $p.WaitForExit(300000)) { Stop-Process -Id $p.Id -Force; return 'timeout' }
  return $p.ExitCode
}
try {
  Mark 'install'
  $copy = Join-Path $env:TEMP 'installer.exe'
  Copy-Item (Get-ChildItem 'C:\ThoronTest\in\install' -Filter '*.exe' | Select-Object -First 1).FullName $copy
  $p = Start-Process $copy -ArgumentList '--silent', '--do-not-launch-chrome' -PassThru
  $null = $p.WaitForExit(300000)
  $r.install_exit = $p.ExitCode
  $r.installed_version = if (Test-Path $exe) { (Get-Item $exe).VersionInfo.FileVersion } else { '' }

  Mark 'server'
  $server = Start-Process $python -ArgumentList '-I', 'C:\ThoronTest\in\serve.py', '@PORT@' -PassThru -WindowStyle Hidden
  Start-Sleep -Seconds 3
  $r.server_running = -not $server.HasExited

  Mark 'first start'
  $r.first_start = Start-Thoron
  Start-Sleep -Seconds 10
  $r.first_closed = Stop-Thoron
  Set-Content -Encoding utf8 (Join-Path $data 'Default\update-marker.txt') 'kept?'
  $r.snapshot_before = Snapshot 'before'

  Mark 'update'
  $r.second_start = Start-Thoron
  $tab = Tabs | Select-Object -First 1
  [void](Cdp $tab 'Page.navigate' @{ url = 'chrome://settings/help' })
  $texts = New-Object System.Collections.ArrayList
  $end = (Get-Date).AddSeconds(900)
  while ((Get-Date) -lt $end) {
    Start-Sleep -Milliseconds 700
    $tab = Tabs | Where-Object { $_.url -like 'chrome://settings*' } | Select-Object -First 1
    if (-not $tab) { continue }
    $text = Line $tab
    if ($text -and ($texts.Count -eq 0 -or $texts[$texts.Count - 1] -ne $text)) { [void]$texts.Add($text); $r.texts = @($texts); Save }
    if ($text -match 'relaunch') { break }
  }
  $r.texts = @($texts)
  $r.new_exe_waiting = Test-Path (Join-Path $app 'new_thoron.exe')
  $r.folders_after_update = @(Get-ChildItem $app -Directory | ForEach-Object { $_.Name })

  Mark 'relaunch'
  $r.second_closed = Stop-Thoron
  $r.third_start = Start-Thoron
  $r.running_version = (Get-Item $exe).VersionInfo.FileVersion
  $r.new_exe_left = Test-Path (Join-Path $app 'new_thoron.exe')
  $tab = Tabs | Select-Object -First 1
  [void](Cdp $tab 'Page.navigate' @{ url = 'chrome://settings/help' })
  $after = ''
  $end = (Get-Date).AddSeconds(60)
  while ((Get-Date) -lt $end -and $after -notmatch 'up to date') {
    Start-Sleep -Seconds 1
    $tab = Tabs | Where-Object { $_.url -like 'chrome://settings*' } | Select-Object -First 1
    if ($tab) { $after = Line $tab }
  }
  $r.text_after = $after
  $r.third_closed = Stop-Thoron

  Mark 'profile'
  $r.marker_kept = Test-Path (Join-Path $data 'Default\update-marker.txt')
  $r.snapshot_after = Snapshot 'after'
  $o = Join-Path $out 'profile-compare.txt'
  $p = Start-Process $python -ArgumentList '-I', 'tools\qa\profile_check.py', 'compare', ('"' + (Join-Path $out 'profile-before.json') + '"'), ('"' + (Join-Path $out 'profile-after.json') + '"') `
         -RedirectStandardOutput $o -RedirectStandardError (Join-Path $out 'profile-compare-err.txt') -NoNewWindow -PassThru -WorkingDirectory $tools
  $null = $p.Handle
  if (-not $p.WaitForExit(300000)) { Stop-Process -Id $p.Id -Force }
  $r.compare_exit = $p.ExitCode
  $r.compare = "$(Get-Content $o -Raw -ErrorAction SilentlyContinue)"
} catch {
  $r.error = "$_"
}
$r.done = $true
Save
Stop-Computer -Force
"""


def file_version(path: Path) -> str:
    """The Windows file version of a program (the build number of a Thoron installer)."""
    done = subprocess.run(["powershell", "-NoProfile", "-Command", f"(Get-Item -LiteralPath '{path}').VersionInfo.FileVersion"],
                          capture_output=True, text=True)
    return done.stdout.strip()


def problems(r: dict, older: str, newer: str) -> list[str]:
    out = []
    if r.get("error"):
        out.append(f"the script stopped: {r['error']}")
    if r.get("installed_version") != older:
        out.append(f"install: the installed version is {r.get('installed_version')!r}, not {older}")
    if not r.get("server_running"):
        out.append("the stand-in for github.com did not start")
    if not (r.get("first_start") and r.get("first_closed")):
        out.append("first start: Thoron did not start and close")
    if r.get("snapshot_before") != 0:
        out.append(f"first start: the profile snapshot failed ({r.get('snapshot_before')})")
    texts = [t for t in sb._folders(r.get("texts"))]
    if not any(st.CHECKING.search(t) for t in texts):
        out.append(f"update: the line never said 'checking' ({texts})")
    percents = [int(m.group(1)) for t in texts for m in [st.UPDATING.search(t)] if m]
    if not percents:
        out.append(f"update: the line never showed the download's percentage ({texts})")
    if not texts or not st.RELAUNCH.search(texts[-1]):
        out.append(f"update: the line never asked for a relaunch ({texts})")
    if any("Chromium" in t for t in texts):
        out.append("update: a line names Chromium")
    if newer not in sb._folders(r.get("folders_after_update")):
        out.append(f"update: no {newer} folder after the update ({r.get('folders_after_update')})")
    if not r.get("new_exe_waiting"):
        out.append("update: new_thoron.exe was not waiting beside the running thoron.exe (no in-use update)")
    if not (r.get("second_closed") and r.get("third_start")):
        out.append("relaunch: Thoron did not close and start again")
    if r.get("running_version") != newer:
        out.append(f"relaunch: thoron.exe is {r.get('running_version')!r}, not {newer}")
    if r.get("new_exe_left"):
        out.append("relaunch: new_thoron.exe is still there")
    if not re.search(r"up to date", r.get("text_after") or "", re.I):
        out.append(f"relaunch: the About page said {r.get('text_after')!r}, not up to date")
    if not r.get("marker_kept"):
        out.append("profile: the file put into it is gone")
    if r.get("compare_exit") != 0:
        out.append(f"profile: profile_check.py found a difference: {(r.get('compare') or '').strip()[-400:]}")
    return out


def prepare(installer: Path, newer_installer: Path, work: Path, key: bytes, older: str, newer: str,
            with_python: bool = True) -> str:
    """The Sandbox's folders: the older installer, the stand-in's files (the newer installer, the signed manifest,
    the certificate), Python and the repository's tools, the script. Returns the certificate's SPKI hash."""
    if work.exists():
        shutil.rmtree(work)
    for name in ("in/install", "in/www", "in/tls", "out"):
        (work / name).mkdir(parents=True)
    shutil.copy2(installer, work / "in/install" / installer.name)
    package = work / "in/www" / f"thoron-{newer}-{st.VARIANT}-installer.exe"
    shutil.copy2(newer_installer, package)
    entry = {st.VARIANT: {"installed": {"full": st.entry(package, f"v{NEWER_THORON}")}}}
    raw, sig = st.signed(newer, entry, min_updater=older, thoron_version=NEWER_THORON, key=key)
    (work / "in/www/update.json").write_bytes(raw)
    (work / "in/www/update.json.sig").write_bytes(sig)
    _, _, spki = st.certificate(work / "in/tls")          # server.key and server.crt, which serve.py reads
    (work / "in/serve.py").write_text(SERVE, encoding="utf-8")
    (work / "in/read_status.js").write_text(READ_STATUS, encoding="utf-8")
    if with_python:
        copy_python(work / "in/python")
    shutil.copytree(REPO / "tools", work / "in/thoron-main/tools", ignore=shutil.ignore_patterns("__pycache__", "*.pyc"))
    script = RUN.replace("@DEVTOOLS@", str(DEVTOOLS)).replace("@PORT@", str(PORT)).replace("@SPKI@", spki)
    (work / "in/run.ps1").write_text(script, encoding="utf-8-sig", newline="\r\n")
    (work / "thoron-test.wsb").write_text(sb.wsb(work), encoding="utf-8")
    return spki


def run(installer: Path, newer_installer: Path, work: Path, key: bytes, timeout: float) -> tuple[dict, str, str]:
    older, newer = file_version(installer), file_version(newer_installer)
    if not older or not newer or older == newer:
        raise ValueError(f"the two installers must be two builds ({older!r}, {newer!r})")
    prepare(installer, newer_installer, work, key, older, newer)
    subprocess.Popen([sb.SANDBOX, str(work / "thoron-test.wsb")])
    results = work / "out/results.json"
    end = time.monotonic() + timeout
    found = sb.read_results(results)
    while time.monotonic() < end and not found.get("done"):
        time.sleep(5)
        found = sb.read_results(results)
    if not found.get("done"):
        found["error"] = f"no end within {timeout:g} s; it got as far as: {found.get('reached', 'nothing')}"
    sb.close_sandbox()
    return found, older, newer


def main(argv: list[str]) -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--installer", type=Path, required=True, help="the older build's installer, installed first")
    p.add_argument("--newer", type=Path, required=True, help="the newer build's installer, offered as the update")
    p.add_argument("--work", type=Path, required=True, help="a scratch folder; shared with the Sandbox")
    p.add_argument("--manifest-key", type=Path, help="sign with this private key (a release build trusts Thoron's)")
    p.add_argument("--timeout", type=float, default=1800)
    a = p.parse_args(argv)
    if sys.platform != "win32":
        print("SANDBOX BROWSER UPDATE CHECK: not on Windows, nothing to check")
        return 0
    key = st.TEST_KEY
    if a.manifest_key is not None:
        try:
            key = mf.read_private_key(a.manifest_key)
        except (OSError, ValueError) as exc:
            print(f"SANDBOX BROWSER UPDATE CHECK: the key could not be read ({type(exc).__name__})")
            return 1
    try:
        r, older, newer = run(a.installer.resolve(), a.newer.resolve(), a.work.resolve(), key, a.timeout)
    except (OSError, ValueError) as exc:
        print(f"SANDBOX BROWSER UPDATE CHECK: FAILED ({exc})")
        return 1
    found = problems(r, older, newer)
    print(json.dumps({k: v for k, v in r.items() if k not in ("compare",)}, indent=1)[:3000])
    for problem in found:
        print(f"FAIL  {problem}")
    print(f"SANDBOX BROWSER UPDATE CHECK ({older} to {newer}): "
          f"{'PASSED' if not found else f'FAILED ({len(found)} problem(s))'}")
    return 1 if found else 0


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    sys.exit(main(sys.argv[1:]))
