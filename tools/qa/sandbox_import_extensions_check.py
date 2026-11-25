#!/usr/bin/env python3
# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""Extensions in Settings' import from another browser, on a clean Windows (ROADMAP P3.14; I5 of
docs/security/THREAT_MODEL.md). Windows only.

In Windows Sandbox (a clean Windows, gone when it closes; networking on, since the extension comes from the
Chrome Web Store) Thoron is installed for the user. The script makes a Thorium profile the way Thorium would
(Thoron's own program started on `%LOCALAPPDATA%\\Thorium\\User Data`, then closed) and writes into its
`Preferences` one extension as Chromium records one installed from the store: Dark Reader, a well-known
extension, by its store ID. Thoron is then started (`--lang=en-US`) on a profile of its own with its DevTools
port open on 127.0.0.1, and the script uses Settings' import dialog as a person would, by its element ids:

    import      Thorium is chosen, every box ticked (the extensions' box among them): the import ends with
                success, and its report counts the extension to install from the store
    installed   the extension comes from the store into Thoron's profile (chrome://extensions lists it)
    off         it stays off: Thoron's profile records it disabled for a remote install (Chromium's
                DISABLE_REMOTE_INSTALL, 1 << 11), the person's own decision still to make
    named       Thoron's menu names it: an entry "<its name> was added remotely" (read through UI Automation,
                never from the screen), where Enable shows the access it asks for and Remove takes it away
    the source  Thorium's profile still lists it, unchanged

    py -3 -I tools/qa/sandbox_import_extensions_check.py --installer <thoron_AVX2_mini_installer.exe> --work <scratch>
"""
from __future__ import annotations

import argparse
import json
import shutil
import subprocess
import sys
import time
from pathlib import Path

if __package__ in (None, ""):  # running as a script under `py -3 -I`: make `tools` importable
    sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from tools.qa import sandbox_import_guide_check as ig  # noqa: E402
from tools.qa import sandbox_install_check as sb  # noqa: E402

EXTENSION = "eimadpbcbfnmbkopoojfekhnkhdbieeh"      # Dark Reader, on the Chrome Web Store
REMOTE_INSTALL = 1 << 11                            # extensions::disable_reason::DISABLE_REMOTE_INSTALL

# The Thorium profile's extension entry, and the look into both profiles afterwards (Python's standard library,
# in the Sandbox).
DATA = r'''import json, sys
from pathlib import Path

EXTENSION = "%s"
mode, profile = sys.argv[1], Path(sys.argv[2]) / "Default"
prefs = profile / "Preferences"
data = json.loads(prefs.read_text(encoding="utf-8")) if prefs.is_file() else {}
if mode == "write":
    settings = data.setdefault("extensions", {}).setdefault("settings", {})
    # as Chromium records an extension the person installed from the store
    settings[EXTENSION] = {"location": 1, "from_webstore": True, "state": 1, "was_installed_by_default": False,
                           "creation_flags": 9, "path": EXTENSION + "/4.9.0_0"}
    prefs.write_text(json.dumps(data), encoding="utf-8")
    print("written")
else:
    # on Windows Chromium keeps the extensions' settings in Secure Preferences; a written entry is in Preferences
    entry = None
    for name in ("Secure Preferences", "Preferences"):
        f = profile / name
        if entry is None and f.is_file():
            entry = json.loads(f.read_text(encoding="utf-8")).get("extensions", {}).get("settings", {}).get(EXTENSION)
    print(json.dumps({"listed": entry is not None,
                      "disable_reasons": (entry or {}).get("disable_reasons"),
                      "state": (entry or {}).get("state")}))
''' % EXTENSION

RUN = r"""$ErrorActionPreference = 'Continue'
$out = 'C:\ThoronTest\out'
$r = [ordered]@{}
function Save { $r | ConvertTo-Json -Depth 5 | Set-Content -Encoding utf8 (Join-Path $out 'results.json') }
function Trace($text) { Add-Content -Encoding utf8 -Path (Join-Path $out 'trace.txt') -Value "$(Get-Date -Format HH:mm:ss) $text" }
function Mark($step) { $r.reached = $step; Save; Trace "step: $step" }
$python = 'C:\ThoronTest\in\python\python.exe'
$port = 9334
$extension = '@EXTENSION@'
function Tabs { try { @((Invoke-RestMethod "http://127.0.0.1:$port/json/list" -TimeoutSec 10) | Where-Object { $_.type -eq 'page' }) } catch { @() } }
function Cdp($tab, $method, $params) {
  $ws = New-Object System.Net.WebSockets.ClientWebSocket
  $none = [Threading.CancellationToken]::None
  [void]$ws.ConnectAsync([Uri]$tab.webSocketDebuggerUrl, $none).Wait(10000)
  $msg = @{ id = 1; method = $method; params = $params } | ConvertTo-Json -Compress -Depth 6
  $bytes = [Text.Encoding]::UTF8.GetBytes($msg)
  [void]$ws.SendAsync((New-Object 'ArraySegment[byte]' (,$bytes)), 'Text', $true, $none).Wait(10000)
  $buffer = New-Object byte[] 1048576
  $got = $ws.ReceiveAsync((New-Object 'ArraySegment[byte]' (,$buffer)), $none)
  [void]$got.Wait(20000)
  $text = [Text.Encoding]::UTF8.GetString($buffer, 0, $got.Result.Count)
  $ws.Dispose()
  return $text
}
function Evaluate($tab, $expression) {
  # the value of an expression (a promise is waited for), which the page makes JSON itself
  $text = Cdp $tab 'Runtime.evaluate' @{ expression = $expression; returnByValue = $true; awaitPromise = $true }
  try { return (($text | ConvertFrom-Json).result.result.value) } catch { return $text }
}
$dialog = "const deep = (root, s) => { const f = root.querySelector(s); if (f) return f; for (const e of root.querySelectorAll('*')) if (e.shadowRoot) { const g = deep(e.shadowRoot, s); if (g) return g; } return null; }; const d = deep(document, 'settings-import-data-dialog');"
function Python($arguments) { (& $python -I @arguments 2>&1 | Out-String).Trim() }
function Ours { @(Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'thoron.exe' -and $_.CommandLine -like '*Import test*' } | ForEach-Object { [int]$_.ProcessId }) }
function CloseAll {
  Get-Process thoron -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | ForEach-Object { try { [void]$_.CloseMainWindow() } catch {} }
  $end = (Get-Date).AddSeconds(30); while ((Get-Process thoron -ErrorAction SilentlyContinue) -and (Get-Date) -lt $end) { Start-Sleep -Seconds 1 }
  Get-Process thoron -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep -Seconds 3
}
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName System.Windows.Forms
function Named($words) {
  # the names of every element of Thoron's windows (its menus are windows of their own) that hold these words
  $ids = Ours
  $root = [System.Windows.Automation.AutomationElement]::RootElement
  $tops = @($root.FindAll([System.Windows.Automation.TreeScope]::Children, [System.Windows.Automation.Condition]::TrueCondition) | Where-Object { $ids -contains $_.Current.ProcessId })
  $found = @()
  foreach ($top in $tops) {
    foreach ($e in $top.FindAll([System.Windows.Automation.TreeScope]::Subtree, [System.Windows.Automation.Condition]::TrueCondition)) {
      $name = $e.Current.Name
      if ($name -and $name -like "*$words*") { $found += $name }
    }
  }
  @($found | Select-Object -Unique)
}
$app = Join-Path $env:LOCALAPPDATA 'Thoron\Application'
$thorium = "$env:LOCALAPPDATA\Thorium\User Data"
$thoron = Join-Path $env:LOCALAPPDATA 'Thoron\Import test'
try {
  Mark 'install'
  $copy = Join-Path $env:TEMP 'installer.exe'
  Copy-Item (Get-ChildItem 'C:\ThoronTest\in\install' -Filter '*.exe' | Select-Object -First 1).FullName $copy
  $p = Start-Process $copy -ArgumentList '--silent', '--do-not-launch-chrome' -PassThru
  $null = $p.WaitForExit(300000)
  $r.installed = Test-Path (Join-Path $app 'thoron.exe')
  $r.store_reachable = try { (Invoke-WebRequest 'https://clients2.google.com/service/update2/crx' -UseBasicParsing -TimeoutSec 20).StatusCode } catch { "$($_.Exception.Message)" }

  Mark 'a Thorium profile with a store extension'
  Start-Process (Join-Path $app 'thoron.exe') -ArgumentList "--user-data-dir=`"$thorium`"", '--no-first-run', '--lang=en-US', 'about:blank' | Out-Null
  Start-Sleep -Seconds 20
  CloseAll
  $r.written = Python @('C:\ThoronTest\in\data.py', 'write', "`"$thorium`"")
  $r.thorium_before = Python @('C:\ThoronTest\in\data.py', 'read', "`"$thorium`"")

  Mark 'Settings import'
  Start-Process (Join-Path $app 'thoron.exe') -ArgumentList "--user-data-dir=`"$thoron`"", '--no-first-run', '--lang=en-US', "--remote-debugging-port=$port" | Out-Null
  Start-Sleep -Seconds 25
  $first = Tabs | Select-Object -First 1
  if ($first) { [void](Evaluate $first "location.href = 'chrome://settings/importData'; 'going'") }
  Start-Sleep -Seconds 8
  $tab = Tabs | Where-Object { $_.url -like 'chrome://settings*' } | Select-Object -First 1
  if ($tab) {
    $r.chosen = Evaluate $tab "(() => { $dialog if (!d) return -2; const s = d.shadowRoot.getElementById('browserSelect'); const i = Array.from(s.options).findIndex(o => o.textContent.trim().startsWith('Thorium')); if (i < 0) return -1; s.selectedIndex = i; s.dispatchEvent(new Event('change')); return i; })()"
    Start-Sleep -Seconds 2
    $r.boxes = Evaluate $tab "(() => { $dialog const boxes = Array.from(d.shadowRoot.querySelectorAll('settings-checkbox')).filter(c => !c.hidden); boxes.forEach(c => c.checked = true); return JSON.stringify(boxes.map(c => c.id)); })()"
    $r.import_pressed = Evaluate $tab "(() => { $dialog d.shadowRoot.getElementById('import').click(); return 'pressed'; })()"
    $end = (Get-Date).AddSeconds(120)
    do { Start-Sleep -Seconds 3; $status = Evaluate $tab "(() => { $dialog return String(d.importStatus_); })()" } while ($status -notmatch 'succeeded|failed' -and (Get-Date) -lt $end)
    $r.status = $status
  }

  Mark 'the extension from the store'
  try { [void](Invoke-RestMethod -Method Put "http://127.0.0.1:$port/json/new?chrome://extensions/" -TimeoutSec 10) } catch {}
  Start-Sleep -Seconds 5
  $page = Tabs | Where-Object { $_.url -like 'chrome://extensions*' } | Select-Object -First 1
  $end = (Get-Date).AddSeconds(240)
  do {
    Start-Sleep -Seconds 5
    $info = if ($page) { Evaluate $page "chrome.developerPrivate.getExtensionsInfo({includeDisabled: true, includeTerminated: true}).then(l => JSON.stringify(l.filter(e => e.id === '$extension').map(e => ({name: e.name, state: e.state, location: e.location}))))" } else { '' }
  } while ($info -notmatch '"name"' -and (Get-Date) -lt $end)
  $r.extension = $info

  Mark 'the menu'
  $window = [System.Windows.Automation.AutomationElement]::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, [System.Windows.Automation.Condition]::TrueCondition) | Where-Object { (Ours) -contains $_.Current.ProcessId } | Select-Object -First 1
  try { $window.SetFocus() } catch {}
  Start-Sleep -Seconds 1
  $r.bubble = @(Named 'added remotely')
  [System.Windows.Forms.SendKeys]::SendWait('%f')
  Start-Sleep -Seconds 3
  $r.menu = @(Named 'added remotely')
  [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
  Start-Sleep -Seconds 1

  Mark 'the profiles'
  $r.report = "$(Get-Content (Join-Path $thoron 'Default\Thoron import report.json') -Raw -ErrorAction SilentlyContinue)"
  CloseAll
  $r.thoron_after = Python @('C:\ThoronTest\in\data.py', 'read', "`"$thoron`"")
  $r.thorium_after = Python @('C:\ThoronTest\in\data.py', 'read', "`"$thorium`"")
} catch {
  $r.error = "$_"
}
$r.done = $true
Save
Trace 'done'
Stop-Computer -Force
""".replace("@EXTENSION@", EXTENSION)


def _json(value, default):
    if isinstance(value, str):
        try:
            return json.loads(value)
        except ValueError:
            return default
    return value if value is not None else default


def _names(value) -> list[str]:
    return [value] if isinstance(value, str) else list(value or [])


def problems(r: dict) -> dict[str, list[str]]:
    out: dict[str, list[str]] = {}

    def check(step: str, ok: bool, text: str) -> None:
        out.setdefault(step, [])
        if not ok:
            out[step].append(text)

    if r.get("error"):
        check("script", False, f"it stopped: {r['error']}")
    before = _json(r.get("thorium_before"), {})
    check("setup", bool(r.get("installed")) and before.get("listed") is True,
          f"Thoron was not installed, or the Thorium profile does not list the extension: {r.get('thorium_before')!r}")
    report = _json(r.get("report"), {})
    imported = report.get("imported") or {}
    check("import", "succeeded" in str(r.get("status")), f"the import ended with {r.get('status')!r}")
    check("import", imported.get("extensions_to_install_from_the_store", 0) >= 1,
          f"the import report counts no extension: {str(r.get('report'))[:200]!r}")
    found = _json(r.get("extension"), [])
    found = found if isinstance(found, list) else []
    check("installed", len(found) == 1 and bool(found[0].get("name")),
          f"the extension did not come from the store into Thoron (store answered {r.get('store_reachable')!r}): "
          f"{r.get('extension')!r}")
    after = _json(r.get("thoron_after"), {})
    reasons = after.get("disable_reasons")
    reasons = reasons if isinstance(reasons, list) else ([reasons] if isinstance(reasons, int) else [])
    bits = 0
    for value in reasons:
        bits |= value if isinstance(value, int) else 0
    check("off", bool(found) and found[0].get("state") == "DISABLED",
          f"the extension is not off in Thoron: {r.get('extension')!r}")
    check("off", bool(bits & REMOTE_INSTALL) or REMOTE_INSTALL in reasons,
          f"Thoron's profile does not record it disabled for a remote install: {r.get('thoron_after')!r}")
    name = found[0].get("name", "") if found else ""
    seen = _names(r.get("menu")) + _names(r.get("bubble"))
    check("named", bool(name) and any(name in s and "added remotely" in s for s in seen),
          f"no menu entry names {name!r} as added remotely: {seen}")
    check("the source", _json(r.get("thorium_after"), {}).get("listed") is True,
          f"Thorium's profile no longer lists the extension: {r.get('thorium_after')!r}")
    return out


def run(installer: Path, work: Path, timeout: float) -> dict:
    if work.exists():
        shutil.rmtree(work, ignore_errors=True)
    for name in ("in/install", "out"):
        (work / name).mkdir(parents=True, exist_ok=True)
    shutil.copy2(installer, work / "in/install" / installer.name)
    ig.copy_python(work / "in/python")
    (work / "in/data.py").write_text(DATA, encoding="utf-8")
    (work / "in/run.ps1").write_text(RUN, encoding="utf-8-sig", newline="\r\n")
    config = work / "thoron-import-extensions.wsb"
    # the extension comes from the Chrome Web Store: the one check with the Sandbox's network on
    config.write_text(sb.wsb(work).replace("<Networking>Disable</Networking>", "<Networking>Enable</Networking>"),
                      encoding="utf-8")
    subprocess.Popen([sb.SANDBOX, str(config)])
    results = work / "out/results.json"
    end = time.monotonic() + timeout
    found = sb.read_results(results)
    while time.monotonic() < end and not found.get("done"):
        time.sleep(5)
        found = sb.read_results(results)
    sb.close_sandbox()
    return found


def main(argv: list[str]) -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--installer", type=Path, required=True)
    p.add_argument("--work", type=Path, required=True)
    p.add_argument("--timeout", type=float, default=1500)
    a = p.parse_args(argv)
    found = run(a.installer.resolve(), a.work.resolve(), a.timeout)
    if not found.get("done"):
        print(f"IMPORT EXTENSIONS CHECK: NOT FINISHED (reached {found.get('reached')}; {found.get('error', '')})")
        return 1
    found_problems = problems(found)
    for step, issues in found_problems.items():
        print(f"{'PASS' if not issues else 'FAIL'}  {step}")
        for issue in issues:
            print(f"      {issue}")
    count = sum(len(v) for v in found_problems.values())
    print(f"IMPORT EXTENSIONS CHECK: {'PASSED' if not count else f'FAILED ({count} problem(s))'}")
    return 1 if count else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
