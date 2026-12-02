# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
param([string]$Password)
# Windows' password question ("Windows Security", a XAML dialog): the password set into its PasswordBox with UI
# Automation and OK invoked by its automation ID; no keystrokes, no button text.
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$AE = [System.Windows.Automation.AutomationElement]
$Scope = [System.Windows.Automation.TreeScope]
$cond = New-Object System.Windows.Automation.PropertyCondition($AE::ClassNameProperty, 'Credential Dialog Xaml Host')
$win = $AE::RootElement.FindFirst($Scope::Children, $cond)
if (-not $win) { 'no dialog'; exit 1 }
$all = @($win.FindAll($Scope::Descendants, [System.Windows.Automation.Condition]::TrueCondition))
$box = $all | Where-Object { $_.Current.IsPassword } | Select-Object -First 1
if (-not $box) { 'no password box'; exit 2 }
try { $box.SetFocus() } catch {}
$box.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).SetValue($Password)
Start-Sleep -Milliseconds 700
$ok = $all | Where-Object { $_.Current.AutomationId -eq 'OkButton' } | Select-Object -First 1
if (-not $ok) { 'no OkButton'; exit 3 }
$ok.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
'password set, OK invoked'
