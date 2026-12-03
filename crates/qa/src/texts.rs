// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The long texts of the Python modules, word for word: their docstrings (the programs' help), the scripts the
//! checks run in Windows Sandbox and on the Ubuntu test machines, and the pages and scripts they give the browser.

/// tools/qa/cdp.py's docstring: the help of `thoron-qa cdp`
pub const CDP_DOC: &str = r#"Minimal DevTools client for checking WebUI pages in a test build (ROADMAP P2.23).

Starts the browser headless on a throwaway profile with DevTools on 127.0.0.1 (random port), opens a
chrome:// page in a new tab and returns its text (shadow DOM included) and a PNG screenshot. Standard
library only: a small WebSocket client is enough for request/response DevTools calls.
    py -3 -I tools/qa/cdp.py --browser <out>\thoron.exe --work <scratch> --page chrome://settings/help
        --png about.png [--text about.txt]
"#;

/// The page's text, walking open shadow roots (settings pages are web components).
pub const TEXT_JS: &str = r#"(() => { const out = []; const walk = (n) => {
  if (n.nodeType === 3) { const t = n.textContent.trim(); if (t) out.push(t); return; }
  if (n.shadowRoot) walk(n.shadowRoot);
  for (const c of n.childNodes) walk(c);
}; walk(document.body); return out.join('\n'); })()"#;

/// tools/qa/bench.py's docstring: the help of `thoron-qa bench`
pub const BENCH_DOC: &str = r#"Offline benchmark harness (ROADMAP Q.1): start-up time, memory (private bytes) with 1 and 20 tabs, idle CPU.

Every run uses a throwaway profile of its own in --work (for start-up, a copy of a profile that one earlier start
made, as a returning person's is), the sandbox stays on, and every page comes from a
local server on 127.0.0.1, so nothing leaves the machine and no real profile is touched. Each value is
measured --runs times (start-up --startup-runs times, 30 unless given), after --warmup runs that are measured and dropped (the first start of a series
reads the program from disk and is much slower than the rest; on a PC in use it doubled the start-up time
and the memory of 20 tabs); the report gives the median and the spread ((max - min) / median), and marks a
value repeatable when the spread is within 3 %. Idle CPU is a value near 0, and 3 % of 0.1 % of the
processor is less than one timer of the browser adds, so it counts as repeatable when its runs are within
0.1 points of the whole processor (REPEATABLE_FLOOR). The online suites (Speedometer 3, JetStream 2,
MotionMark) are `thoron-qa-browser online-bench`.

With --series N the whole measurement is made N times, one series after the other, and each measure also gets
the median of each series and their spread ((max - min) / median of the medians): the suite is repeatable when
the medians of its series agree within 3 % (or within the floor), whatever single runs did. The release gate
(thoron-perf-gate) compares medians, so that is the repeatability it needs; a single run on a PC in use can
still be thrown off by other work, and the per-run spread stays in the report beside it. The overall median and
per-run spread are then those of every run of every series. The baseline is measured in series, so a release
benchmark for the gate is too (--series 3); the gate refuses one in single runs.
    py -3 -I tools/qa/bench.py --browser <out>\thoron.exe --work C:\thoron-build\bench --runs 5 --warmup 1
        --series 3 --out docs/perf/<name>.json --md docs/perf/<name>.md
"#;

/// tools/qa/sandbox_install_check.py's docstring: the help of `thoron-qa sandbox-install-check`
pub const SANDBOX_INSTALL_DOC: &str = r#"Thoron's installer on a clean Windows, in Windows Sandbox (ROADMAP P2.8, Q.6): install, first start, uninstall.

Nothing runs on this PC itself. A Windows Sandbox starts (a clean Windows every time, gone when it closes) with
networking off, the installer in a folder it may only read and an empty folder it writes its findings to. A
script inside it:

    install    runs the installer for the user (`--silent --do-not-launch-chrome`, from the Sandbox's own disk):
               Thoron's program, its version folder and its entry among the installed programs are there
    task       the daily update task (P3.10): a per-user install registers it in Task Scheduler for the user
               (the installed version's ThoronSetup.exe --scheduled, with the user's own rights); started, its
               run waits in the queue for a network (the Sandbox has none), and ThoronSetup --scheduled run
               directly ends with 4 (no network); switched off by hand (with another
               program in it) and installed again, it is Thoron's task again and still off; the uninstall
               removes it; an install for every user has none
    start      starts Thoron once with its window and closes the window as a person would: Thoron ends by
               itself within 30 s and has made its profile (`User Data`)
    delta      (with --installed-delta, --delta-updater and --delta-to) applies an installed copy's delta
               with the updater (`--apply-installed-delta`, P4.1): the newer version's folder is there, the
               staged files are gone, and Thoron starts on the newer version with the profile kept
    update     (with --update) starts Thoron again and, while it runs, installs the newer build over it
               (Chromium's in-use update, status 30): new_thoron.exe waits beside thoron.exe; after the window
               is closed and Thoron started again it runs from the newer version folder, new_thoron.exe is
               gone and the profile is kept. For every user of the PC the installer ends the running browser
               and updates in place instead (status 2; Thorium's installer patch)
    uninstall  runs Thoron's own uninstaller (`--uninstall --force-uninstall`, no question asked): the program
               and its entry are gone, and the profile, with a file put into it, is kept, as it is by default

With --system-level every step is the one for all users of the PC: the installer and uninstaller get
`--system-level`, the program goes to Program Files and its entry to the PC's list; the profile stays the
user's own. Then the script shuts the Sandbox down. Windows Sandbox must be on (Windows 11 Pro; it opens a
window for a few minutes).
    py -3 -I tools/qa/sandbox_install_check.py --installer <out>\thoron_AVX2_mini_installer.exe --work <scratch>
        [--update <newer build>\thoron_AVX2_mini_installer.exe] [--system-level] [--timeout 900]
"#;

/// The script inside Windows Sandbox (written as run.ps1, UTF-8 with a BOM and CRLF line ends).
pub const RUN: &str = r#"$ErrorActionPreference = 'Continue'
$r = [ordered]@{}
$out = 'C:\ThoronTest\out'
# for every user of the PC (needs an administrator; the Sandbox's own account is one) or for this user
$system = Test-Path 'C:\ThoronTest\in\system-level'
$level = @(); if ($system) { $level = @('--system-level') }
$r.system_level = $system
$app = if ($system) { Join-Path $env:ProgramFiles 'Thoron\Application' } else { Join-Path $env:LOCALAPPDATA 'Thoron\Application' }
$uninstallKey = if ($system) { 'HKLM:' } else { 'HKCU:' }
$exe = Join-Path $app 'thoron.exe'
$data = Join-Path $env:LOCALAPPDATA 'Thoron\User Data'
$marker = Join-Path $data 'Default\sandbox-marker.txt'
function Save { $r | ConvertTo-Json -Depth 5 | Set-Content -Encoding utf8 (Join-Path $out 'results.json') }
# the findings so far are saved before each step, so a run that hangs still says how far it got
function Mark($step) { $r.reached = $step; Save; Trace "step: $step" }
function Trace($text) {
  # what the script does, line by line with the time, so a step that hangs shows where
  Add-Content -Encoding utf8 -Path (Join-Path $out 'trace.txt') -Value "$(Get-Date -Format HH:mm:ss) $text"
}
function Busy {
  # the installer's and the browser's processes that are running, with their command lines
  @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue |
    Where-Object { $_.Name -match 'setup|installer|thoron' } |
    ForEach-Object { "$($_.ProcessId) $($_.Name) $($_.CommandLine)" }) -join ' | '
}
function Timed($file, $arguments, $seconds) {
  # a program that shows a dialog would wait for ever: it gets $seconds, then it is stopped
  Trace "run $file $($arguments -join ' ')"
  $proc = Start-Process $file -ArgumentList $arguments -PassThru
  $until = (Get-Date).AddSeconds($seconds)
  $next = (Get-Date).AddSeconds(30)
  while (-not $proc.HasExited -and (Get-Date) -lt $until) {
    Start-Sleep -Seconds 2
    if ((Get-Date) -ge $next) { Trace "still running: $(Busy)"; $next = (Get-Date).AddSeconds(30) }
  }
  if (-not $proc.HasExited) {
    Trace "stopped after $seconds s: $(Busy)"
    Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
    return 'timeout'
  }
  Trace "ended with $($proc.ExitCode)"
  return $proc.ExitCode
}
function Install($folder) {
  # from the Sandbox's own disk: the installer unpacks into a folder next to itself, and the shared folder is
  # read-only (it ends with 109, UNABLE_TO_GET_WORK_DIRECTORY, there); --silent: without it the installer
  # waits for its Install and OK buttons
  $shared = Get-ChildItem (Join-Path 'C:\ThoronTest\in' $folder) -Filter '*.exe' | Select-Object -First 1
  $copy = Join-Path $env:TEMP ($folder + '-' + $shared.Name)
  Trace "copy $($shared.Name) to the Sandbox's disk"
  Copy-Item $shared.FullName $copy
  return Timed $copy (@('--silent', '--do-not-launch-chrome', '--verbose-logging') + $level) 300
}
function Entry {
  # Chromium writes a system install's entry in the 32-bit view of the registry (WOW6432Node)
  @("$($uninstallKey)\Software\Microsoft\Windows\CurrentVersion\Uninstall",
    "$($uninstallKey)\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall") |
    ForEach-Object { Get-ChildItem $_ -ErrorAction SilentlyContinue } |
    ForEach-Object { Get-ItemProperty $_.PsPath } | Where-Object { $_.DisplayName -like '*Thoron*' } |
    Select-Object -First 1
}
function InstallerStatus {
  # the status the installer kept for its last run, wherever the build's registry key is
  # read with reg.exe and a time limit: PowerShell's own registry reader hung on HKLM\Software\Thoron
  # after an update of an install for every user
  $hive = if ($system) { 'HKLM' } else { 'HKCU' }
  foreach ($view in @('/reg:64', '/reg:32')) {
    $file = Join-Path $env:TEMP "status$($view -replace '\W', '').txt"
    Trace "status: reg query $hive\Software\Thoron $view"
    $q = Start-Process reg.exe -ArgumentList @('query', "$hive\Software\Thoron", '/s', '/v', 'InstallerError', $view) `
           -RedirectStandardOutput $file -NoNewWindow -PassThru
    if (-not $q.WaitForExit(30000)) { Stop-Process -Id $q.Id -Force -ErrorAction SilentlyContinue; Trace "status: reg.exe hung"; continue }
    $line = Get-Content $file -ErrorAction SilentlyContinue | Where-Object { $_ -match 'InstallerError' } | Select-Object -First 1
    if ($line -and ($line -match 'InstallerError\s+REG_DWORD\s+0x([0-9a-fA-F]+)')) {
      Trace "status: $($line.Trim())"
      return [Convert]::ToInt32($Matches[1], 16)
    }
  }
  Trace "status: none kept"
  return $null
}
function Schtasks($arguments, $label) {
  # schtasks.exe with a time limit: its exit code and what it printed
  $file = Join-Path $out "schtasks-$label.txt"
  $q = Start-Process schtasks.exe -ArgumentList $arguments -RedirectStandardOutput $file `
         -RedirectStandardError (Join-Path $out "schtasks-$label-error.txt") -NoNewWindow -PassThru
  $null = $q.Handle
  if (-not $q.WaitForExit(30000)) { Stop-Process -Id $q.Id -Force -ErrorAction SilentlyContinue; return @{ exit = 'timeout'; text = '' } }
  return @{ exit = $q.ExitCode; text = "$(Get-Content $file -Raw -ErrorAction SilentlyContinue)" }
}
$taskName = 'ThoronUpdateTaskUser' + [System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value
function Task($label) {
  # the update task as Task Scheduler keeps it
  Trace "task: query ($label)"
  $q = Schtasks @('/Query', '/TN', $taskName, '/XML') $label
  $t = [ordered]@{ found = ($q.exit -eq 0) }
  foreach ($field in @('Command', 'Arguments', 'LogonType', 'RunLevel', 'StartWhenAvailable', 'Enabled')) {
    if ($q.text -match "<$field>([^<]*)</$field>") { $t[$field] = $Matches[1] }
  }
  return $t
}
function RunTask {
  # the task started as Task Scheduler starts it, and how its program ended
  Trace 'task: run'
  $q = Schtasks @('/Run', '/TN', $taskName) 'run'
  $until = (Get-Date).AddSeconds(120)
  do {
    Start-Sleep -Seconds 5
    # "HostName","TaskName","Next Run Time","Status","Logon Mode","Last Run Time","Last Result",...
    $v = Schtasks @('/Query', '/TN', $taskName, '/V', '/FO', 'CSV', '/NH') 'state'
    $fields = @($v.text.Trim().Trim('"') -split '","')
    $status = if ($fields.Count -gt 6) { $fields[3] } else { '' }
    $last = if ($fields.Count -gt 6) { $fields[6] } else { '' }
  } while ($status -eq 'Running' -and (Get-Date) -lt $until)
  # the same as Task Scheduler's own PowerShell commands see it
  $info = Get-ScheduledTaskInfo -TaskName $taskName -ErrorAction SilentlyContinue
  Trace "task: $status, last result $last, $($info.LastTaskResult)"
  return [ordered]@{ run_exit = $q.exit; status = $status; last_result = $last;
                     last_task_result = $info.LastTaskResult; last_run = "$($info.LastRunTime)" }
}
function Versions {
  @(Get-ChildItem $app -Directory -ErrorAction SilentlyContinue |
    Where-Object { $_.Name -match '^\d+\.\d+\.\d+\.\d+$' } | ForEach-Object { $_.Name })
}
function Windows { Get-Process thoron -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } }
function Started {
  # a normal start with a window (headless would use a throwaway profile in TEMP)
  $b = Start-Process $exe -ArgumentList '--no-first-run', 'about:blank' -PassThru
  Start-Sleep -Seconds 25
  return [bool](Windows)
}
function Loaded {
  # the version folder the browser window's process runs from
  foreach ($w in @(Windows)) {
    foreach ($m in @($w.Modules)) {
      if ($m.FileName -match '\\Application\\(\d+\.\d+\.\d+\.\d+)\\') { return $Matches[1] }
    }
  }
  return ''
}
function Close {
  # the way a person closes it, so Thoron writes its profile as it does for them
  Windows | ForEach-Object { [void]$_.CloseMainWindow() }
  $closing = (Get-Date).AddSeconds(30)
  while ((Get-Process thoron -ErrorAction SilentlyContinue) -and (Get-Date) -lt $closing) { Start-Sleep -Seconds 1 }
  $byItself = -not (Get-Process thoron -ErrorAction SilentlyContinue)
  Get-Process thoron -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep -Seconds 3
  return $byItself
}
try {
  Mark 'install'
  $r.install_exit = Install 'install'
  $r.program = Test-Path $exe
  $r.version_folders = @(Versions)
  $e = Entry
  $r.entry = [bool]$e
  if ($e) { $r.entry_name = "$($e.DisplayName)"; $r.entry_version = "$($e.DisplayVersion)" }
  Mark 'task'
  $r.task = Task 'install'
  if ($r.task.found) {
    $r.task_run = RunTask
    # ThoronSetup's daily look run directly, for its exit code
    $r.task_direct = Timed $r.task.Command @('--scheduled', '--variant=win-x64-avx2') 120
    # a person switches the task off (and something changed it); installing again keeps it off
    Mark 'task: switched off, installed again'
    try {
      Set-ScheduledTask -TaskName $taskName -Action (New-ScheduledTaskAction -Execute 'C:\Windows\System32\where.exe') -ErrorAction Stop | Out-Null
      Disable-ScheduledTask -TaskName $taskName -ErrorAction Stop | Out-Null
      $r.task_switched_off = 0
    } catch {
      $r.task_switched_off = "$_"
    }
    $r.task_install_again = Install 'install'
    $r.task_again = Task 'again'
  }
  Mark 'start'
  $r.started = Started
  $r.window = $r.started
  Mark 'close'
  $r.closed_by_itself = Close
  $r.profile = Test-Path (Join-Path $data 'Local State')
  New-Item -ItemType Directory -Force (Join-Path $data 'Default') | Out-Null
  Set-Content -Path $marker -Value 'kept'
  if (Test-Path 'C:\ThoronTest\in\delta') {
    # an installed copy's next version from a delta (P4.1): the updater makes it from the Application folder
    # and the newer setup.exe the delta made installs it
    Mark 'delta: apply'
    $d = Get-ChildItem 'C:\ThoronTest\in\delta' -Filter '*.delta' | Select-Object -First 1
    $tool = Join-Path $env:TEMP 'thoron_update.exe'
    Copy-Item 'C:\ThoronTest\in\delta\thoron_update.exe' $tool
    $deltaCopy = Join-Path $env:TEMP $d.Name
    Copy-Item $d.FullName $deltaCopy
    $to = (Get-Content 'C:\ThoronTest\in\delta\to.txt' -Raw).Trim()
    $r.delta_from = (@(Versions))[0]
    $r.delta_to = $to
    # Chromium's command line: --name=value
    $r.delta_exit = Timed $tool @("--root=$app", "--apply-installed-delta=$deltaCopy", "--from=$($r.delta_from)",
                                  "--version=$to") 600
    $r.delta_folders = @(Versions)
    $r.delta_staging_left = [bool](Get-ChildItem (Join-Path (Split-Path $app) 'Update') -Filter '*.staging' -ErrorAction SilentlyContinue)
    Mark 'delta: start'
    $r.delta_started = Started
    $r.delta_runs = Loaded
    [void](Close)
    $r.delta_marker_kept = Test-Path $marker
    $r.delta_task = Task 'delta'
  }
  if (Test-Path 'C:\ThoronTest\in\update') {
    # the newer build installed while the older one runs: Chromium leaves new_thoron.exe beside thoron.exe
    # and swaps them when the browser closes (or at its next start)
    Mark 'update: start the older version'
    $r.update_started = Started
    $r.update_from = Loaded
    $r.update_browser_before = @(Get-Process thoron -ErrorAction SilentlyContinue).Count
    Trace "before the update: $(Busy)"
    Mark 'update: install the newer version'
    $r.update_exit = Install 'update'
    $r.update_browser_after = @(Get-Process thoron -ErrorAction SilentlyContinue).Count
    Trace "after the update: $(Busy)"
    # how the browser last ended, as it wrote it: "SessionEnded" when it saved its session and exited,
    # "Crashed" while it runs or when it was ended from outside
    try {
      $prefs = Get-Content (Join-Path $data 'Default\Preferences') -Raw -ErrorAction Stop | ConvertFrom-Json
      $r.update_exit_type = "$($prefs.profile.exit_type)"
    } catch { $r.update_exit_type = $null }
    Trace "exit type after the update: $($r.update_exit_type)"
    $r.update_status = InstallerStatus
    Trace "look for new_thoron.exe"
    $r.update_new_exe_while_running = Test-Path (Join-Path $app 'new_thoron.exe')
    Trace "list the version folders"
    $r.update_folders_while_running = @(Versions)
    Mark 'update: close the older version'
    $r.update_closed_by_itself = Close
    $r.update_new_exe_after_close = Test-Path (Join-Path $app 'new_thoron.exe')
    Mark 'update: start again'
    $r.update_restarted = Started
    $r.update_to = Loaded
    Mark 'update: close again'
    [void](Close)
    $r.update_new_exe_after = Test-Path (Join-Path $app 'new_thoron.exe')
    $r.update_folders_after = @(Versions)
    $r.update_marker_kept = Test-Path $marker
    $r.update_local_state = Test-Path (Join-Path $data 'Local State')
    $r.update_task = Task 'update'
  }
  $setup = Get-ChildItem $app -Recurse -Filter 'setup.exe' -ErrorAction SilentlyContinue | Select-Object -First 1
  $r.setup_found = [bool]$setup
  Mark 'uninstall'
  if ($setup) {
    $r.uninstall_exit = Timed $setup.FullName (@('--uninstall', '--force-uninstall', '--verbose-logging') + $level) 300
  }
  Start-Sleep -Seconds 5
  $r.program_after = Test-Path $exe
  $r.entry_after = [bool](Entry)
  $r.profile_after = Test-Path $marker
  $r.local_state_after = Test-Path (Join-Path $data 'Local State')
  $r.task_after = (Task 'uninstall').found
} catch {
  $r.error = "$_"
}
# the installer's logs, wherever it wrote them, and what the temporary folder holds, for a failure
foreach ($dir in @($env:TEMP, (Join-Path $env:WINDIR 'Temp'), (Join-Path $env:WINDIR 'SystemTemp'),
                   (Join-Path $env:LOCALAPPDATA 'Thoron'), (Join-Path $env:ProgramFiles 'Thoron'))) {
  Get-ChildItem $dir -Recurse -Filter '*.log' -ErrorAction SilentlyContinue | Select-Object -First 20 |
    ForEach-Object { Copy-Item $_.FullName (Join-Path $out ("log-" + $_.Name)) -ErrorAction SilentlyContinue }
}
$r.temp_listing = @(Get-ChildItem $env:TEMP -ErrorAction SilentlyContinue | Select-Object -First 40 |
                    ForEach-Object { "$($_.Name) $($_.Length)" })
$r.done = $true
Save
Stop-Computer -Force
"#;

/// thoron-qa wsl-test-vm's docstring: the help of `thoron-qa wsl-test-vm`
pub const WSL_VM_DOC: &str = r#"Ubuntu test machines that go back to a clean state in one step (ROADMAP Q.6), as WSL distributions.

Each test machine is its own WSL distribution named `thoron-test-<release>` (Ubuntu 24.04 and 26.04 LTS from
Microsoft's store images), with a plain user `tester` who may use sudo, and nothing else installed. Its clean
state is a snapshot made right after that (`wsl --export`). `restore` throws the machine away and imports the
snapshot again: one step, a minute or so, whatever a test did to it. Only distributions whose name starts with
`thoron-test-` are ever touched; a person's own distributions are never named, stopped or changed.

    py -3 -I tools/qa/wsl_test_vm.py list --root <folder with clean\ and the machines' folders>
    py -3 -I tools/qa/wsl_test_vm.py restore --root <folder> --name thoron-test-2404
    py -3 -I tools/qa/wsl_test_vm.py run --root <folder> --name thoron-test-2604 -- <command and arguments>

What WSL is not: it has no AppArmor by default (so the AppArmor side of Chromium's sandbox, P2.9 and S.5, is not
what a desktop Ubuntu has), and its desktop is WSLg (Wayland and X11 windows, no GNOME or KDE session).
"#;

/// tools/qa/linux_package_check.py's docstring: the help of `thoron-qa linux-package-check`
pub const LINUX_PACKAGE_DOC: &str = r#"Thoron's Linux package on clean Ubuntu machines (ROADMAP P2.4, P2.9, P2.21, P2.6, S.5). Run on Windows.

On each test machine of thoron-qa wsl-test-vm (Ubuntu 24.04 and 26.04, WSL distributions put back to their
clean state first; networking on for apt and, with --online, for the Widevine step) this check, as root and as
the plain user `tester`:

    install      installs the .deb with apt, which brings what it depends on; its files are listed
    names        no installed file or folder is named after Thorium, no Widevine module is in it, and none of
                 upstream's extras (thoron-release package-audit's rules)
    coexists     upstream's thorium-browser .deb installs beside it: no file belongs to both, `thoron` and
                 `thorium-browser` are both there with a desktop entry each, each opens on the machine's
                 display (WSLg) for 20 s, and each keeps its profile in its own folder (~/.config/thoron,
                 ~/.config/thorium)
    sandbox      chrome://sandbox, read through DevTools (thoron-qa cdp), reports the sandbox as on: the
                 Seccomp-BPF layer and the namespace layer; the page's text is kept as the release's evidence
    lintian      lintian finds no error in the package, with the tags Chromium's own lint step accepts for its
                 packages (installed into /opt, libraries linked in, a set-user-id sandbox helper)
    upgrade      (the profile made by a headless start into ~/.config/thoron when no window could make it)
                 the same package with a higher version installs over it and leaves the profile byte for
                 byte as it was; Thoron opens it again afterwards
    remove       `apt remove` takes the program and its command away and leaves the person's profile
    widevine     (--online) thoron-qa-linux widevine-check on the installed browser: the module is fetched when
                 asked for and a page gets Widevine keys (no playback: the machine has no sound)
    network      (--netlog) thoron-qa-linux netlog-hosts on the installed browser: the hosts a fresh profile
                 contacts on its own, written next to the results (hosts.md) for docs/security/NETWORK.md

With `--ozone x11` the browsers use WSLg's X11 display instead of its Wayland one: after WSLg restarted, its
Wayland can stall every Chromium-based browser at the start (158 and 159 alike) until WSL starts again.

What WSL is not: it has no AppArmor (so chrome://sandbox runs without the AppArmor profile a desktop Ubuntu
needs for user namespaces; the .deb's profile is installed but not loaded) and no GNOME or KDE session.

    py -3 -I tools/qa/linux_package_check.py --deb <thoron-browser_*.deb> --upstream <thorium-browser_*.deb>
        --root <test machines folder> --work <scratch> [--machine thoron-test-2404] [--online]
Exit status 0 only when every step passes on every machine.
"#;

/// The script each Ubuntu test machine runs as root (written as check.sh, LF line ends).
pub const SCRIPT: &str = r#"#!/bin/bash
# Other work may share this WSL machine: if memory runs out, the kernel ends this check's processes first.
echo 1000 > /proc/self/oom_score_adj 2>/dev/null
# Run as root inside a clean test machine: $1 work folder, $2 Thoron's .deb, $3 upstream's .deb, $4 tools, $5 online,
# $6 network log
set -u
W="$1"; DEB="$2"; UP="$3"; TOOLS="$4"; ONLINE="$5"; NETLOG="$6"; OZONE="${7:-wayland}"
out="$W/out"; rm -rf "$out"; mkdir -p "$out"
export DEBIAN_FRONTEND=noninteractive
step() { echo "$1" > "$out/reached"; }
as_tester() { runuser -u tester -- env HOME=/home/tester DISPLAY=:0 WAYLAND_DISPLAY=wayland-0 \
  XDG_RUNTIME_DIR=/mnt/wslg/runtime-dir PULSE_SERVER=/mnt/wslg/PulseServer "$@"; }
opens() {  # $1 program, $2 name for the files: opens on the display for 20 s, then closes
  # WSLg's display sometimes is not there at all: then the browser starts without one (headless), which still
  # shows it starts and runs; the file "$2-mode" says which
  local how="--ozone-platform=$OZONE"
  [ -S /mnt/wslg/runtime-dir/wayland-0 ] || how="--headless=new --remote-debugging-port=0"
  echo "$how" > "$out/$2-mode"
  as_tester bash -c "'$1' --no-first-run --no-default-browser-check $how about:blank > '$out/$2-run.txt' 2>&1 & p=\$!; sleep 20; \
    if kill -0 \$p 2>/dev/null; then echo running > '$out/$2-ran'; kill -TERM \$p; sleep 5; kill -KILL \$p 2>/dev/null; fi; true"
}
cp "$DEB" /tmp/thoron.deb; cp "$UP" /tmp/upstream.deb
step install
apt-get update -qq > "$out/apt-update.txt" 2>&1
apt-get install -y -qq /tmp/thoron.deb > "$out/apt-install.txt" 2>&1; echo $? > "$out/install_exit"
dpkg -L thoron-browser > "$out/files.txt" 2>&1
while read -r f; do [ -f "$f" ] && echo "$f"; done < "$out/files.txt" > "$out/regular-files.txt"
dpkg-query -W -f='${Version}' thoron-browser > "$out/version.txt" 2>&1
# the machine's display (WSLg's Wayland; its X11 socket is not always there) comes up a little after the
# machine starts
for i in $(seq 90); do [ -S /mnt/wslg/runtime-dir/wayland-0 ] && break; sleep 1; done
[ -S /mnt/wslg/runtime-dir/wayland-0 ] && echo yes > "$out/display" || echo no > "$out/display"
step coexists
apt-get install -y -qq /tmp/upstream.deb > "$out/apt-upstream.txt" 2>&1; echo $? > "$out/upstream_exit"
dpkg -L thorium-browser > "$out/upstream-files.txt" 2>&1
while read -r f; do [ -f "$f" ] && echo "$f"; done < "$out/upstream-files.txt" > "$out/upstream-regular-files.txt"
command -v thoron-browser > "$out/which-thoron.txt"; command -v thorium-browser > "$out/which-thorium.txt"
ls /usr/share/applications > "$out/desktop.txt"
opens thoron-browser thoron
opens thorium-browser thorium
ls -A /home/tester/.config > "$out/config-dirs.txt" 2>&1
step sandbox
as_tester "$TOOLS/thoron-qa" cdp --browser /usr/bin/thoron-browser --work /tmp/cdp --page chrome://sandbox \
  --png /tmp/sandbox.png --text "$out/sandbox.txt" > "$out/cdp.txt" 2>&1
step lintian
apt-get install -y -qq lintian > "$out/apt-lintian.txt" 2>&1
# with the tags Chromium's own lint step accepts for its packages (chrome/installer/linux/debian/lint_package.py):
# a browser that is no distribution's package installs into /opt, links some libraries in, and its sandbox helper
# is set-user-id
lintian --tag-display-limit 0 --suppress-tags dir-or-file-in-opt,embedded-library,setuid-binary \
  /tmp/thoron.deb > "$out/lintian.txt" 2>&1; echo $? > "$out/lintian_exit"
step upgrade
# the profile the upgrade and the removal must keep: when the display let no window make it, a headless start
# pointed at the person's own profile folder makes it (headless otherwise keeps a folder of its own)
if [ ! -d /home/tester/.config/thoron/Default ]; then
  as_tester timeout 90 /usr/bin/thoron-browser --headless=new --no-first-run --no-default-browser-check \
    --user-data-dir=/home/tester/.config/thoron --dump-dom about:blank > "$out/headless-profile.txt" 2>&1
  echo headless > "$out/profile-by"
  # the launcher script can return before the browser has written the profile
  for i in $(seq 30); do [ -d /home/tester/.config/thoron/Default ] && break; sleep 1; done
fi
[ -d /home/tester/.config/thoron/Default ] && echo yes > "$out/profile-made"
before=$(cd /home/tester/.config/thoron && find . -type f -print0 | sort -z | xargs -0 sha256sum | sha256sum)
rm -rf /tmp/up && dpkg-deb -R /tmp/thoron.deb /tmp/up
sed -i "s/^Version: \(.*\)$/Version: \1+upgradetest1/" /tmp/up/DEBIAN/control
dpkg-deb -Zgzip -z1 -b /tmp/up /tmp/thoron-up.deb > "$out/repack.txt" 2>&1
apt-get install -y -qq /tmp/thoron-up.deb > "$out/apt-upgrade.txt" 2>&1; echo $? > "$out/upgrade_exit"
dpkg-query -W -f='${Version}' thoron-browser > "$out/version-after.txt" 2>&1
after=$(cd /home/tester/.config/thoron && find . -type f -print0 | sort -z | xargs -0 sha256sum | sha256sum)
[ "$before" = "$after" ] && echo same > "$out/profile-kept" || echo changed > "$out/profile-kept"
opens thoron-browser thoron-again
if [ "$ONLINE" = 1 ]; then
  step widevine
  as_tester "$TOOLS/thoron-qa-linux" widevine-check --browser /usr/bin/thoron-browser --work /tmp/widevine --no-playback \
    > "$out/widevine.txt" 2>&1; echo $? > "$out/widevine_exit"
fi
if [ "$NETLOG" = 1 ]; then
  step network
  as_tester "$TOOLS/thoron-qa-linux" netlog-hosts --browser /usr/bin/thoron-browser --work /tmp/netlog --seconds 240 --runs 2 \
    --label "Thoron 158 on Linux" --md "$out/hosts.md" --json "$out/hosts.json" > "$out/netlog.txt" 2>&1
  echo $? > "$out/netlog_exit"
fi
step remove
apt-get remove -y -qq thoron-browser > "$out/apt-remove.txt" 2>&1; echo $? > "$out/remove_exit"
{ [ -e /opt/kuchisofts/thoron ] && echo program; [ -e /usr/bin/thoron-browser ] && echo command
  [ -d /home/tester/.config/thoron/Default ] && echo profile; } > "$out/after-remove.txt"
step done
"#;

/// The warm-up page of the ad blocking checks: it reports nothing and frames nothing.
pub const WARM_HTML: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>Thoron cosmetic check, warm-up</title></head><body><p>warm-up</p></body></html>"#;

/// UI Automation: the small buttons of the process $env:THORON_PID, as JSON (adblock_icon_check.py's UIA_ALL).
pub const UIA_BUTTONS: &str = r#"
[Console]::OutputEncoding = [Text.Encoding]::UTF8
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$root = [System.Windows.Automation.AutomationElement]::RootElement
$mine = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::ProcessIdProperty, [int]$env:THORON_PID)
ConvertTo-Json -Compress -InputObject @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $mine) |
  Where-Object { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Button' -and
                 $_.Current.BoundingRectangle.Height -lt 50 -and $_.Current.BoundingRectangle.Width -gt 0 } |
  ForEach-Object { $r = $_.Current.BoundingRectangle
    @{ name = $_.Current.Name; x = [int]$r.X; y = [int]$r.Y; w = [int]$r.Width; h = [int]$r.Height } })
"#;

/// UI Automation: the names of the menu items of the process $env:THORON_PID, waited for (adblock_context_check.py's LIST).
pub const UIA_MENU_ITEMS: &str = r#"
[Console]::OutputEncoding = [Text.Encoding]::UTF8
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$root = [System.Windows.Automation.AutomationElement]::RootElement
$mine = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::ProcessIdProperty, [int]$env:THORON_PID)
$items = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
    [System.Windows.Automation.ControlType]::MenuItem)
$cond = New-Object System.Windows.Automation.AndCondition($mine, $items)
$names = @()
for ($i = 0; $i -lt 24 -and $names.Count -eq 0; $i++) {
  $names = @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $cond) | ForEach-Object { $_.Current.Name })
  if ($names.Count -eq 0) { Start-Sleep -Milliseconds 250 }
}
$names -join "`n"
"#;

/// UI Automation: presses the button $env:THORON_BUTTON of the process $env:THORON_PID (password_check.py's UIA_PRESS).
pub const UIA_PRESS: &str = r#"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$A = [System.Windows.Automation.AutomationElement]
$mine = New-Object System.Windows.Automation.PropertyCondition($A::ProcessIdProperty, [int]$env:THORON_PID)
$done = 'absent'
for ($i = 0; $i -lt [int]$env:THORON_TRIES -and $done -eq 'absent'; $i++) {
  $button = $A::RootElement.FindAll([System.Windows.Automation.TreeScope]::Descendants, $mine) |
      Where-Object { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Button' -and
                     $_.Current.Name -eq $env:THORON_BUTTON } | Select-Object -First 1
  if ($button) {
    $button.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
    $done = 'pressed'
  } else { Start-Sleep -Milliseconds 500 }
}
$done
"#;

/// about_updater_check.py: reads the About page's update line.
pub const READ_STATUS: &str = r#"
(() => {
  const all = [];
  const walk = (root) => {
    for (const el of root.querySelectorAll('*')) {
      all.push(el);
      if (el.shadowRoot) walk(el.shadowRoot);
    }
  };
  walk(document);
  const leaf = all.find(el => el.children.length === 0 && /^Based on /.test((el.textContent || '').trim()));
  const based = leaf ? leaf.textContent.trim().slice(0, 80) : '';
  const line = all.find(el => el.id === 'updateStatusMessage');
  if (!line) return JSON.stringify({found: false, based});
  const box = line.getBoundingClientRect();
  const shown = !line.hidden && box.width > 0 && box.height > 0 &&
      getComputedStyle(line).display !== 'none' && getComputedStyle(line).visibility !== 'hidden';
  return JSON.stringify({found: true, shown, text: (line.innerText || '').trim().slice(0, 300), based});
})()
"#;

/// linux_keyring_check.py: the KDE machine's set-up, as root.
pub const KDE_SCRIPT: &str = r#"#!/bin/bash
# Other work may share this WSL machine: if memory runs out, the kernel ends this check's processes first.
echo 1000 > /proc/self/oom_score_adj 2>/dev/null
# As root inside a clean test machine: $1 work folder, $2 Thoron's .deb, $3 upstream's .deb, $4 tools, $5 the
# check whose probe runs in the KDE session (a command of thoron-qa-linux)
set -u
W="$1"; DEB="$2"; UP="$3"; TOOLS="$4"; CHECK="${5:-linux-keyring-check}"
out="$W/out"; rm -rf "$out"; mkdir -p "$out"; chmod 777 "$out"
export DEBIAN_FRONTEND=noninteractive
cp "$DEB" /tmp/thoron.deb; cp "$UP" /tmp/upstream.deb
apt-get update -qq > "$out/apt-update.txt" 2>&1
# KWallet 6 where Ubuntu has it (26.04), KWallet 5 otherwise (24.04)
if apt-cache show kwallet6 > /dev/null 2>&1; then kde=6; wallet="kwallet6"; else kde=5; wallet="libkf5wallet-bin"; fi
echo "$kde" > "$out/kde"
apt-get install -y -qq /tmp/thoron.deb /tmp/upstream.deb $wallet dbus-x11 libglib2.0-bin xvfb x11-utils sqlite3 openssl \
  > "$out/apt-install.txt" 2>&1
echo $? > "$out/install_exit"
install -d -m 700 -o tester -g tester /tmp/xdg-tester
cp "$W/kde-session.sh" /tmp/kde-session.sh; chmod 755 /tmp/kde-session.sh
runuser -u tester -- env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE HOME=/home/tester XDG_RUNTIME_DIR=/tmp/xdg-tester \
  DISPLAY=:77 QT_QPA_PLATFORM=xcb XDG_CURRENT_DESKTOP=KDE KDE_SESSION_VERSION=$kde \
  dbus-run-session -- bash /tmp/kde-session.sh "$out" "$TOOLS" "$kde" "$CHECK"
echo done > "$out/reached"
"#;

/// linux_keyring_check.py: the KDE session the probe runs in, as the user tester.
pub const KDE_SESSION: &str = r#"#!/bin/bash
# Other work may share this WSL machine: if memory runs out, the kernel ends this check's processes first.
echo 1000 > /proc/self/oom_score_adj 2>/dev/null
# As the user tester in a D-Bus session: $1 results folder, $2 tools, $3 KWallet's version (5 or 6), $4 the check
out="$1"; TOOLS="$2"; kde="$3"; CHECK="$4"
call() { gdbus call --session --dest "$1" --object-path "$2" --method "org.kde.KWallet.$3" "${@:4}" 2>&1; }
Xvfb :77 -screen 0 1280x800x24 -nolisten tcp > "$out/xvfb.txt" 2>&1 &
for i in $(seq 20); do xdpyinfo > /dev/null 2>&1 && break; sleep 0.5; done
mkdir -p ~/.config ~/.local/share/kwalletd
printf '[Wallet]\nEnabled=true\nFirst Use=false\nUse One Wallet=true\nDefault Wallet=kdewallet\nClose When Idle=false\nPrompt on Open=false\n' \
  > ~/.config/kwalletrc
if [ "$kde" = 6 ]; then
  ksecretd > "$out/ksecretd.txt" 2>&1 &           # KWallet 6 keeps the wallets; kwalletd6 is its front
  store=org.kde.ksecretd; store_path=/ksecretd; front=org.kde.kwalletd6; front_path=/modules/kwalletd6
else
  kwalletd5 > "$out/kwalletd.txt" 2>&1 &
  store=org.kde.kwalletd5; store_path=/modules/kwalletd5; front=$store; front_path=$store_path
fi
for i in $(seq 30); do call $store $store_path isEnabled > /dev/null 2>&1 && break; sleep 1; done
# what KDE's PAM module does at sign-in: the wallet is opened with a 56-byte hash of the password (made up here)
hash="@ay [$(for i in $(seq 56); do printf '0x%02x, ' $((i * 7 % 256)); done | sed 's/, $//')]"
call $store $store_path pamOpen kdewallet "$hash" 0 > "$out/pamopen.txt"
call $store $store_path isOpen kdewallet > "$out/wallet-open.txt"
if [ "$kde" = 6 ]; then
  kwalletd6 > "$out/kwalletd.txt" 2>&1 &
  for i in $(seq 30); do call $front $front_path isEnabled > /dev/null 2>&1 && break; sleep 1; done
fi
"$TOOLS/thoron-qa-linux" "$CHECK" probe --tools "$TOOLS" --out "$out/probe.json" --store desktop > "$out/probe.txt" 2>&1
handle=$(call $front $front_path open kdewallet 0 thoron-keyring-check | tr -dc '0-9-')
call $front $front_path folderList "$handle" thoron-keyring-check > "$out/wallet-folders.txt"
call $front $front_path entryList "$handle" 'Chromium Keys' thoron-keyring-check > "$out/wallet-chromium-keys.txt"
"#;

/// adblock_update_check.py: the test page.
pub const UPDATE_PAGE: &str = r#"<!doctype html>
<meta charset="utf-8"><title>Thoron list update check</title>
<script>
let n = 0;
setInterval(() => {
  const i = n++;
  fetch("/tick?n=" + i).catch(() => {});
  const s = document.createElement("script");
  s.src = "http://%(host)s/probe.js?n=" + i;
  document.head.appendChild(s);
}, %(interval)d);
</script>
"#;
