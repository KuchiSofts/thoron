# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
# The logon script of tools/qa/sandbox_chrome_passwords_check.py. It installs Chrome, sets the account's password
# and shuts the PC down, so it stops at once anywhere but in Windows Sandbox (whose account is WDAGUtilityAccount).
if ($env:USERNAME -ne 'WDAGUtilityAccount') { 'only inside Windows Sandbox'; exit 1 }
$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
$in = 'C:\ThoronTest\in'
$out = 'C:\ThoronTest\out'
$python = Join-Path $in 'python\python.exe'
# not `R`: that is PowerShell's alias of Invoke-History, which wins over a function of the same name
function Write-Reached($text) { Add-Content -Encoding utf8 (Join-Path $out 'reached.txt') "$(Get-Date -Format HH:mm:ss) $text" }
Write-Reached 'start'
# Thoron for this user, from the Sandbox's own disk (the installer stops with 109 from a read-only folder)
$installer = Get-ChildItem (Join-Path $in 'install') -Filter '*.exe' | Select-Object -First 1
$copy = Join-Path $env:TEMP $installer.Name
Copy-Item $installer.FullName $copy
$p = Start-Process $copy -ArgumentList '--silent', '--do-not-launch-chrome' -PassThru
$null = $p.WaitForExit(600000)
Write-Reached "thoron install exit $($p.ExitCode); thoron.exe: $(Test-Path (Join-Path $env:LOCALAPPDATA 'Thoron\Application\thoron.exe'))"
# Chrome from Google's own address
for ($i = 0; $i -lt 150; $i++) { try { [void][System.Net.Dns]::GetHostAddresses('dl.google.com'); break } catch { Start-Sleep -Seconds 2 } }
$msi = Join-Path $env:TEMP 'chrome.msi'
for ($try = 1; $try -le 3; $try++) {
  try { Invoke-WebRequest -UseBasicParsing 'https://dl.google.com/dl/chrome/install/googlechromestandaloneenterprise64.msi' -OutFile $msi -ErrorAction Stop; break }
  catch { Write-Reached "download try ${try}: $_"; Start-Sleep -Seconds 10 }
}
$p = Start-Process msiexec.exe -ArgumentList '/i', ('"' + $msi + '"'), '/qn', '/norestart' -PassThru
$null = $p.WaitForExit(900000)
Write-Reached "chrome msiexec exit $($p.ExitCode); chrome.exe: $(Test-Path 'C:\Program Files\Google\Chrome\Application\chrome.exe')"
# a known password for the Sandbox's own account, which Windows asks for before Chrome exports passwords
$known = (Get-Content (Join-Path $in 'known.txt')).Trim()
net user $env:USERNAME $known | Out-Null
Write-Reached "account password set: $LASTEXITCODE"
$p = Start-Process $python -ArgumentList '-I', (Join-Path $in 'guide_run.py') -PassThru -NoNewWindow -RedirectStandardError (Join-Path $out 'guide-err.txt')
$null = $p.WaitForExit(1200000)
Write-Reached 'done'
Start-Sleep -Seconds 2
shutdown.exe /s /t 0
