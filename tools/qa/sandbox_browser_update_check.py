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
SERVE = r'''import http.server, ssl, sys, time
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
        # slower than a loopback, as in the portable check: "checking" and the percentages get time to be seen
        if name == "update.json":
            time.sleep(4)
        self.send_response(200)
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        try:
            for i in range(0, len(data), 1 << 20):
                self.wfile.write(data[i:i + (1 << 20)])
                if name.endswith(".exe"):
                    time.sleep(1 / 30)          # about 30 MB a second
        except OSError:
            pass


import base64, os, select, socket, socketserver, struct, threading
PROXY_LOG = Path(r"C:\ThoronTest\out\proxy.txt")
UPSTREAM = int(sys.argv[1])


def proxy_note(text):
    # what happened, never what was in it: an NTLM answer holds the account's name and a hash of its password
    with PROXY_LOG.open("a", encoding="utf-8") as log:
        log.write(time.strftime("%H:%M:%S") + " " + text + "\n")


def challenge():
    """An NTLM challenge (MS-NLMP 2.2.1.2) for a made-up domain, so that Windows answers with its account."""
    def av(av_id, value):
        return struct.pack("<HH", av_id, len(value)) + value
    name = "THORONTEST".encode("utf-16-le")
    stamp = struct.pack("<Q", int((time.time() + 11644473600) * 10000000))
    info = (av(2, name) + av(1, "PROXY".encode("utf-16-le")) + av(4, "thoron.test".encode("utf-16-le"))
            + av(3, "proxy.thoron.test".encode("utf-16-le")) + av(7, stamp) + av(0, b""))
    flags = 0xE2898205
    head = 56
    return (b"NTLMSSP\0" + struct.pack("<I", 2) + struct.pack("<HHI", len(name), len(name), head)
            + struct.pack("<I", flags) + os.urandom(8) + b"\0" * 8
            + struct.pack("<HHI", len(info), len(info), head + len(name))
            + bytes([10, 0, 0x61, 0x4A, 0, 0, 0, 15]) + name + info)


class Proxy(socketserver.BaseRequestHandler):
    """CONNECT github.com:443 only, and only after an NTLM sign-in on the same connection."""

    def handle(self):
        conn = self.request
        conn.settimeout(60)
        buffered = b""
        while True:
            while b"\r\n\r\n" not in buffered:
                block = conn.recv(4096)
                if not block:
                    return
                buffered += block
            head, buffered = buffered.split(b"\r\n\r\n", 1)
            lines = head.decode("latin-1").split("\r\n")
            parts = lines[0].split()
            if len(parts) != 3 or parts[0] != "CONNECT" or parts[1] != "github.com:443":
                proxy_note(f"refused {parts[:2]}")
                conn.sendall(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")
                return
            auth = next((l.split(":", 1)[1].strip() for l in lines[1:] if l.lower().startswith("proxy-authorization:")), "")
            if not auth.startswith("NTLM "):
                proxy_note("asked for an NTLM sign-in")
                conn.sendall(b"HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: NTLM\r\n"
                             b"Content-Length: 0\r\nProxy-Connection: keep-alive\r\n\r\n")
                continue
            message = base64.b64decode(auth[5:])
            kind = struct.unpack("<I", message[8:12])[0] if message[:8] == b"NTLMSSP\0" else 0
            proxy_note(f"NTLM message {kind}")
            if kind == 1:
                conn.sendall(b"HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: NTLM "
                             + base64.b64encode(challenge()) + b"\r\nContent-Length: 0\r\nProxy-Connection: keep-alive\r\n\r\n")
                continue
            if kind != 3:
                conn.sendall(b"HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\n\r\n")
                return
            break
        proxy_note("tunnel to github.com:443")
        upstream = socket.create_connection(("127.0.0.1", UPSTREAM))
        conn.sendall(b"HTTP/1.1 200 Connection established\r\n\r\n")
        if buffered:
            upstream.sendall(buffered)
        try:
            while True:
                ready, _, _ = select.select([conn, upstream], [], [], 120)
                if not ready:
                    return
                for s in ready:
                    data = s.recv(65536)
                    if not data:
                        return
                    (upstream if s is conn else conn).sendall(data)
        except OSError:
            return
        finally:
            upstream.close()


class ThreadedProxy(socketserver.ThreadingTCPServer):
    daemon_threads = True
    allow_reuse_address = True


if len(sys.argv) > 2 and sys.argv[2] == "ntlm":
    proxy = ThreadedProxy(("127.0.0.1", 3128), Proxy)
    threading.Thread(target=proxy.serve_forever, daemon=True).start()

httpd = http.server.ThreadingHTTPServer(("127.0.0.1", UPSTREAM), Handler)
context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain(r"C:\ThoronTest\in\tls\server.crt", r"C:\ThoronTest\in\tls\server.key")
httpd.socket = context.wrap_socket(httpd.socket, server_side=True)
httpd.serve_forever()
'''

# inside the Sandbox: the browser's About page through DevTools, with real socket time limits (PowerShell's own
# sockets hung there twice); `update` waits for the relaunch request, `after` for "up to date", `close` ends the
# browser as from its menu. Each writes what it saw to the JSON file it is given.
DRIVE = r'''import json, sys, time, urllib.request
from pathlib import Path
sys.path.insert(0, r"C:\ThoronTest\in\thoron-main")
from tools.qa.cdp import WebSocket

what, port, out = sys.argv[1], int(sys.argv[2]), Path(sys.argv[3])
READ = Path(r"C:\ThoronTest\in\read_status.js").read_text(encoding="utf-8")
APP = Path.home() / "AppData/Local/Thoron/Application"
TRACE = Path(r"C:\ThoronTest\out\trace.txt")
found = {"texts": [], "beats": [], "errors": []}


def save():
    out.write_text(json.dumps(found, indent=1), encoding="utf-8")


def trace(text):
    with TRACE.open("a", encoding="utf-8") as f:
        f.write(time.strftime("%H:%M:%S") + " drive: " + text + "\n")


def targets(kind="page"):
    with urllib.request.urlopen(f"http://127.0.0.1:{port}/json/list", timeout=10) as r:
        return [t for t in json.load(r) if t.get("type") == kind]


def settings_tab():
    for t in targets():
        if t.get("url", "").startswith("chrome://settings"):
            return t
    return None


def line():
    tab = settings_tab()
    if not tab:
        return ""
    ws = WebSocket(tab["webSocketDebuggerUrl"], timeout=20)
    try:
        value = ws.call("Runtime.evaluate", expression=READ, returnByValue=True)["result"].get("value") or "{}"
    finally:
        ws.close()
    status = json.loads(value)
    if not status.get("shown") and len(found["errors"]) < 3:
        found["errors"].append(f"line not shown: {value[:300]}")
    return status.get("text", "") if status.get("shown") else ""


def open_about():
    tab = targets()[0]
    ws = WebSocket(tab["webSocketDebuggerUrl"], timeout=20)
    try:
        ws.call("Page.navigate", url="chrome://settings/help")
    finally:
        ws.close()
    time.sleep(0.5)


def wait(seconds, done):
    end, beat = time.time() + seconds, 0
    while time.time() < end:
        try:
            text = line()
        except Exception as e:  # a page that is reloading or a browser that is restarting
            text = ""
            if len(found["errors"]) < 10:
                found["errors"].append(f"{type(e).__name__}: {e}")
        if text and (not found["texts"] or found["texts"][-1] != text):
            found["texts"].append(text)
            trace(f"line: {text}")
            save()
        if time.time() >= beat:
            folders = sorted(p.name for p in APP.iterdir() if p.is_dir()) if APP.is_dir() else []
            found["beats"].append({"at": time.strftime("%H:%M:%S"), "line": text, "folders": folders,
                                   "new_exe": (APP / "new_thoron.exe").is_file()})
            save()
            beat = time.time() + 30
        if text and done(text):
            return text
        time.sleep(0.7)
    return ""


try:
    if what == "update":
        open_about()
        found["last"] = wait(900, lambda t: "relaunch" in t.lower())
    elif what == "after":
        open_about()
        found["last"] = wait(90, lambda t: "up to date" in t.lower())
    elif what == "close":
        with urllib.request.urlopen(f"http://127.0.0.1:{port}/json/version", timeout=10) as r:
            ws = WebSocket(json.load(r)["webSocketDebuggerUrl"], timeout=20)
        try:
            ws.call("Browser.close")
        except Exception as e:
            found["errors"].append(f"close: {type(e).__name__}: {e}")
except Exception as e:
    found["errors"].append(f"{what}: {type(e).__name__}: {e}")
save()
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
# --lang: the Sandbox takes this PC's display language, and the update line is read in English
$flags = @('--no-first-run', '--no-default-browser-check', '--lang=en-US', "--remote-debugging-port=$port",
           @ROUTE@,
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
  # an answer that does not come in time is no answer: reading .Result of an unfinished receive waits for ever
  if (-not $got.Wait(30000)) { Trace "no answer to $method"; try { $ws.Abort() } catch {}; $ws.Dispose(); return '' }
  $text = [Text.Encoding]::UTF8.GetString($buffer, 0, $got.Result.Count)
  $ws.Dispose()
  return $text
}
function Beat($text) {
  # every 30 s while waiting: what the line says, which programs run, which version folders there are
  $names = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Name -match 'thoron|setup|installer' } | ForEach-Object { $_.Name }) | Sort-Object -Unique
  $folders = @(Get-ChildItem $app -Directory -ErrorAction SilentlyContinue | ForEach-Object { $_.Name })
  Trace "waiting: line '$text'; running $($names -join ','); folders $($folders -join ','); new_thoron.exe $(Test-Path (Join-Path $app 'new_thoron.exe'))"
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
function Drive($what, $seconds) {
  # drive.py with a hard limit: whatever it saw is in its JSON file, also when it had to be stopped
  $file = Join-Path $out "drive-$what.json"
  Trace "drive $what"
  $p = Start-Process $python -ArgumentList '-I', 'C:\ThoronTest\in\drive.py', $what, "$port", ('"' + $file + '"') `
         -NoNewWindow -PassThru -RedirectStandardError (Join-Path $out "drive-$what-err.txt")
  $null = $p.Handle
  if (-not $p.WaitForExit(($seconds + 60) * 1000)) { Trace "drive $what stopped after $($seconds + 60) s"; Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
  try { return (Get-Content $file -Raw -Encoding utf8 | ConvertFrom-Json) } catch { return $null }
}
function Stop-Thoron {
  # a normal exit of the whole browser through DevTools, as from its menu
  $null = Drive 'close' 30
  $end = (Get-Date).AddSeconds(90)
  while ((Running) -and (Get-Date) -lt $end) { Start-Sleep -Seconds 1 }
  $left = Running
  Start-Sleep -Seconds 5
  return -not $left
}
$script:told = 0
function Line($tab) {
  $raw = Cdp $tab 'Runtime.evaluate' @{ expression = $read; returnByValue = $true }
  $v = $null
  try { $v = ($raw | ConvertFrom-Json).result.result.value } catch {}
  try { $s = $v | ConvertFrom-Json; if ($s.shown) { return [string]$s.text } } catch {}
  # the first few empty readings are kept as they came, so a reader that does not fit the page shows why
  if ($script:told -lt 3) { $script:told++; Trace "line not read: $($raw.Substring(0, [Math]::Min(600, $raw.Length)))" }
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
  $server = Start-Process $python -ArgumentList '-I', 'C:\ThoronTest\in\serve.py', '@PORT@', '@MODE@' -PassThru -WindowStyle Hidden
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
  $d = Drive 'update' 900
  $r.texts = @($d.texts)
  $r.update_errors = @($d.errors)
  $r.new_exe_waiting = Test-Path (Join-Path $app 'new_thoron.exe')
  $r.folders_after_update = @(Get-ChildItem $app -Directory | ForEach-Object { $_.Name })

  Mark 'relaunch'
  $r.second_closed = Stop-Thoron
  $r.third_start = Start-Thoron
  $r.running_version = (Get-Item $exe).VersionInfo.FileVersion
  $r.new_exe_left = Test-Path (Join-Path $app 'new_thoron.exe')
  $d = Drive 'after' 90
  $r.text_after = if ($d -and $d.texts) { [string]@($d.texts)[-1] } else { '' }
  $r.after_errors = @($d.errors)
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
  $r.proxy = @(Get-Content (Join-Path $out 'proxy.txt') -ErrorAction SilentlyContinue | ForEach-Object { [string]$_ })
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


def problems(r: dict, older: str, newer: str, ntlm_proxy: bool = False) -> list[str]:
    out = []
    if ntlm_proxy:
        # plain lines, or the objects PowerShell makes of Get-Content lines ({"value": ...})
        log = " | ".join(str(x.get("value", "")) if isinstance(x, dict) else str(x) for x in sb._folders(r.get("proxy")))
        for step in ("asked for an NTLM sign-in", "NTLM message 1", "NTLM message 3", "tunnel to github.com:443"):
            if step not in log:
                out.append(f"proxy: no '{step}' ({log[:300]})")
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
            with_python: bool = True, ntlm_proxy: bool = False) -> str:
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
    (work / "in/drive.py").write_text(DRIVE, encoding="utf-8")
    (work / "in/read_status.js").write_text(READ_STATUS, encoding="utf-8")
    if with_python:
        copy_python(work / "in/python")
    shutil.copytree(REPO / "tools", work / "in/thoron-main/tools", ignore=shutil.ignore_patterns("__pycache__", "*.pyc"))
    # github.com is the stand-in: mapped to it, or reached only through the sign-in proxy (no direct route)
    route = ("'--proxy-server=http://127.0.0.1:3128', '\"--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1\"'"
             if ntlm_proxy else "'\"--host-resolver-rules=MAP github.com 127.0.0.1:@PORT@, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1\"'")
    script = (RUN.replace("@ROUTE@", route).replace("@MODE@", "ntlm" if ntlm_proxy else "direct")
              .replace("@DEVTOOLS@", str(DEVTOOLS)).replace("@PORT@", str(PORT)).replace("@SPKI@", spki))
    (work / "in/run.ps1").write_text(script, encoding="utf-8-sig", newline="\r\n")
    (work / "thoron-test.wsb").write_text(sb.wsb(work), encoding="utf-8")
    return spki


def run(installer: Path, newer_installer: Path, work: Path, key: bytes, timeout: float,
        ntlm_proxy: bool = False) -> tuple[dict, str, str]:
    older, newer = file_version(installer), file_version(newer_installer)
    if not older or not newer or older == newer:
        raise ValueError(f"the two installers must be two builds ({older!r}, {newer!r})")
    prepare(installer, newer_installer, work, key, older, newer, ntlm_proxy=ntlm_proxy)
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


def report_text(installer_name: str, older: str, newer: str, ntlm_proxy: bool, found: list[str]) -> str:
    """For release.py prepare --installed-update-check (THREAT_MODEL U14): which build the installed copy of
    which release updated itself to, and whether every step passed."""
    lines = ["Installed update check (tools/qa/sandbox_browser_update_check.py)", f"Build: {newer}", f"From: {older}",
             f"Previous installer: {installer_name}",
             "Route: " + ("a proxy that asks for a Windows (NTLM) sign-in" if ntlm_proxy else "direct")]
    lines += [f"Problem: {f}" for f in found]
    lines.append(f"SANDBOX BROWSER UPDATE CHECK: {'PASSED' if not found else 'FAILED'}")
    return "\n".join(lines) + "\n"


def main(argv: list[str]) -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--installer", type=Path, required=True, help="the older build's installer, installed first")
    p.add_argument("--newer", type=Path, required=True, help="the newer build's installer, offered as the update")
    p.add_argument("--work", type=Path, required=True, help="a scratch folder; shared with the Sandbox")
    p.add_argument("--manifest-key", type=Path, help="sign with this private key (a release build trusts Thoron's)")
    p.add_argument("--through-ntlm-proxy", action="store_true",
                   help="every request through a proxy that asks for a Windows (NTLM) sign-in (ROADMAP P4.3)")
    p.add_argument("--report", type=Path, help="write the result for release.py prepare --installed-update-check")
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
        r, older, newer = run(a.installer.resolve(), a.newer.resolve(), a.work.resolve(), key, a.timeout,
                              a.through_ntlm_proxy)
    except (OSError, ValueError) as exc:
        print(f"SANDBOX BROWSER UPDATE CHECK: FAILED ({exc})")
        return 1
    found = problems(r, older, newer, a.through_ntlm_proxy)
    print(json.dumps({k: v for k, v in r.items() if k not in ("compare",)}, indent=1)[:3000])
    for problem in found:
        print(f"FAIL  {problem}")
    verdict = "PASSED" if not found else f"FAILED ({len(found)} problem(s))"
    print(f"SANDBOX BROWSER UPDATE CHECK ({older} to {newer}): {verdict}")
    if a.report:
        a.report.write_text(report_text(a.installer.name, older, newer, a.through_ntlm_proxy, found), encoding="utf-8")
    return 1 if found else 0


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    sys.exit(main(sys.argv[1:]))
