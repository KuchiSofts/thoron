# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
param([string]$Process, [string]$Id, [int]$Seconds = 60)
# A control of a browser page found by its HTML id (Chromium gives it as the UI Automation ID) in any top-level
# window of `$Process`, and pressed: Invoke, or focus and Enter when it has no Invoke.
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms
$AE = [System.Windows.Automation.AutomationElement]
$Scope = [System.Windows.Automation.TreeScope]
$cond = New-Object System.Windows.Automation.PropertyCondition($AE::AutomationIdProperty, $Id)
function Windows {
  $ids = @(Get-Process $Process -ErrorAction SilentlyContinue | ForEach-Object { $_.Id })
  @($AE::RootElement.FindAll($Scope::Children, [System.Windows.Automation.Condition]::TrueCondition) |
    Where-Object { $ids -contains $_.Current.ProcessId })
}
$until = (Get-Date).AddSeconds($Seconds)
$tries = 0
while ((Get-Date) -lt $until) {
  $tries++
  foreach ($win in (Windows)) {
    try { $e = $win.FindFirst($Scope::Descendants, $cond) } catch { $e = $null }
    if ($e) {
      $kind = $e.Current.ControlType.ProgrammaticName
      try {
        $e.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
        "invoked $Id ($kind) after $tries tries"; exit 0
      } catch {
        try { $e.SetFocus(); Start-Sleep -Milliseconds 300; [System.Windows.Forms.SendKeys]::SendWait('{ENTER}'); "focused $Id ($kind), Enter, after $tries tries"; exit 0 }
        catch { "found $Id ($kind) but could not press it: $($_.Exception.Message)"; exit 2 }
      }
    }
  }
  Start-Sleep -Seconds 2
}
$any = New-Object System.Windows.Automation.NotCondition((New-Object System.Windows.Automation.PropertyCondition($AE::AutomationIdProperty, '')))
$report = @()
foreach ($win in (Windows)) {
  try { $report += "[$(@($win.FindAll($Scope::Descendants, $any) | ForEach-Object { $_.Current.AutomationId } | Select-Object -First 25) -join ',')]" } catch {}
}
"not found: $Id after $tries tries; windows: $($report -join ' ')"
exit 1
