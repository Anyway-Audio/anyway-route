# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

<#
.SYNOPSIS
Writes what an Anyway installer could leave on this computer, one sorted line each, to a file.

.DESCRIPTION
run-tests.ps1 takes one before and one after its tests and compares them: the computer must be
as it was. By hand: snapshot.ps1 -Out before.txt, install, remove, snapshot.ps1 -Out after.txt,
then compare the two files. It reads and writes nothing else. Elevated or not, it sees the
signed-in user's folders and registry (HKCU) only.
#>
param([Parameter(Mandatory = $true)][string]$Out)

$ErrorActionPreference = 'SilentlyContinue'
$lines = New-Object System.Collections.Generic.List[string]
function Add-Line([string]$kind, [string]$text) { $lines.Add("$kind`t$text") }

foreach ($root in $env:ProgramFiles, ${env:ProgramFiles(x86)}) {
    Get-ChildItem -LiteralPath $root -Directory | ForEach-Object { Add-Line 'dir' $_.FullName }
}
foreach ($pat in 'Anyway*') {
    foreach ($root in $env:ProgramFiles, ${env:ProgramFiles(x86)}) {
        Get-ChildItem -LiteralPath $root -Filter $pat -Directory | ForEach-Object {
            Get-ChildItem -LiteralPath $_.FullName -Recurse -Force | ForEach-Object { Add-Line 'file' "$($_.FullName) $($_.Length)" }
        }
    }
}
foreach ($base in $env:APPDATA, $env:LOCALAPPDATA, $env:ProgramData) {
    Get-ChildItem -LiteralPath $base -Directory -Filter '*nyway*' | ForEach-Object {
        Add-Line 'dir' $_.FullName
        Get-ChildItem -LiteralPath $_.FullName -Recurse -Force | ForEach-Object { Add-Line 'file' "$($_.FullName) $($_.Length)" }
    }
    Get-ChildItem -LiteralPath $base -Directory -Filter 'audio.*' | ForEach-Object { Add-Line 'dir' $_.FullName }
}
foreach ($menu in (Join-Path $env:ProgramData 'Microsoft\Windows\Start Menu\Programs'), (Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs')) {
    Get-ChildItem -LiteralPath $menu -Recurse -Force | ForEach-Object { Add-Line 'start' $_.FullName }
}
Get-ItemProperty 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*', 'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*', 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*' |
    Where-Object DisplayName | ForEach-Object { Add-Line 'apps' "$($_.DisplayName) $($_.DisplayVersion)" }
Get-ScheduledTask | ForEach-Object { Add-Line 'task' "$($_.TaskPath)$($_.TaskName)" }
Get-Service | ForEach-Object { Add-Line 'service' $_.Name }
Get-NetFirewallRule | ForEach-Object { Add-Line 'firewall' $_.DisplayName }
foreach ($k in 'HKLM:\SOFTWARE', 'HKLM:\SOFTWARE\WOW6432Node', 'HKCU:\SOFTWARE', 'HKLM:\SOFTWARE\Classes\AppUserModelId', 'HKCU:\SOFTWARE\Classes\AppUserModelId') {
    Get-ChildItem -Path $k | ForEach-Object { Add-Line 'regkey' $_.Name }
}
foreach ($k in 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run', 'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run') {
    $p = Get-ItemProperty -Path $k
    $p.PSObject.Properties | Where-Object { $_.Name -notlike 'PS*' } | ForEach-Object { Add-Line 'run' "$k $($_.Name)=$($_.Value)" }
}
Get-Process | Where-Object { $_.Path -like "$env:ProgramFiles\Anyway*" } | ForEach-Object { Add-Line 'process' "$($_.Name) $($_.Id)" }
$inst = New-Object -ComObject WindowsInstaller.Installer
foreach ($p in $inst.ProductsEx('', '', 7)) { Add-Line 'product' "$($p.ProductCode) $($p.InstallProperty('ProductName'))" }

$pend = (Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager' -Name PendingFileRenameOperations).PendingFileRenameOperations
foreach ($x in $pend) { if ($x -match 'Anyway') { Add-Line 'pending-rename' $x } }
$lines | Sort-Object -Unique | Set-Content -LiteralPath $Out -Encoding UTF8
Write-Host "snapshot: $($lines.Count) lines in $Out"
