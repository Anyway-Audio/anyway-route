# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# The Start-menu link "Anyway Route": starts Anyway Route for this user if it is not running
# (route-loop.ps1, hidden), then opens the routing page in the default browser, by the address
# the program printed (%LOCALAPPDATA%\Anyway Route\output.log), which always works where a
# .local name may not.

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms

$exe = Join-Path $PSScriptRoot 'anyway-route.exe'
$loop = Join-Path $PSScriptRoot 'route-loop.ps1'
$out = Join-Path $env:LOCALAPPDATA 'Anyway Route\output.log'
$session = (Get-Process -Id $PID).SessionId

function Get-PageUrl {
    if (-not (Test-Path $out)) { return $null }
    $text = $null
    try {
        # Read while the program holds the file open for writing.
        $fs = [IO.File]::Open($out, 'Open', 'Read', 'ReadWrite')
        try { $text = (New-Object IO.StreamReader($fs)).ReadToEnd() } finally { $fs.Close() }
    } catch { return $null }
    $m = [regex]::Matches($text, 'web: (http://[0-9.]+:[0-9]+/) \(the routing page by address')
    if ($m.Count -gt 0) { return $m[$m.Count - 1].Groups[1].Value }
    return $null
}

$running = Get-Process -Name 'anyway-route' -ErrorAction SilentlyContinue |
    Where-Object { $_.SessionId -eq $session }
if (-not $running) {
    if (Test-Path $out) { Remove-Item -Force $out -ErrorAction SilentlyContinue }
    $ps = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
    Start-Process -FilePath $ps -WindowStyle Hidden -ArgumentList @(
        '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-WindowStyle', 'Hidden',
        '-File', "`"$loop`"")
}

$url = $null
for ($i = 0; $i -lt 20 -and -not $url; $i++) {
    $url = Get-PageUrl
    if (-not $url) { Start-Sleep -Milliseconds 500 }
}
if ($url) {
    Start-Process $url
} else {
    [void][System.Windows.Forms.MessageBox]::Show(
        "Anyway Route has not said where its routing page is yet. It may be waiting for a network connection.`n`nWhat it says is in:`n$out",
        'Anyway Route')
}
