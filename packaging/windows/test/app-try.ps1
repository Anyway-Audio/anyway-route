# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

<#
.SYNOPSIS
Starts the real app on a throwaway Windows runner that has a desktop, on a stand-in page served on
loopback, and takes pictures. For .github/workflows/msi-features-try.yml; not for a computer in use.

.DESCRIPTION
1. a page on 127.0.0.1:18080 (python), the app started with --engine 127.0.0.1:18080: does a window
   open, is the page asked for, what is the window's title, is a WebView2 process there;
2. the same with WebView2 made unfindable (WEBVIEW2_BROWSER_EXECUTABLE_FOLDER names an empty
   folder): what the app does and shows.
Pictures go to -Shots (made-up names only). What this cannot show: see the workflow's last step.
#>
param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [Parameter(Mandatory = $true)][string]$Shots
)
$ErrorActionPreference = 'Continue'
New-Item -ItemType Directory -Force -Path $Shots | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing

function Save-Shot([string]$name) {
    $b = [System.Windows.Forms.SystemInformation]::VirtualScreen
    $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($b.X, $b.Y, 0, 0, $bmp.Size)
    $bmp.Save((Join-Path $Shots "$name.png"), [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
    Write-Host "picture $name.png ($($b.Width) x $($b.Height))"
}
function Show-State([string]$what) {
    Write-Host "--- $what"
    $ps = @(Get-Process -Name anyway-desktop -ErrorAction SilentlyContinue)
    Write-Host "anyway-desktop processes: $($ps.Count)"
    foreach ($p in $ps) { Write-Host "  pid $($p.Id) responding=$($p.Responding) window='$($p.MainWindowTitle)' handle=$($p.MainWindowHandle)" }
    $wv = @(Get-Process -Name msedgewebview2 -ErrorAction SilentlyContinue)
    Write-Host "msedgewebview2 processes: $($wv.Count)"
    Write-Host "session id of this script: $((Get-Process -Id $PID).SessionId); interactive: $([Environment]::UserInteractive)"
    Get-WinEvent -FilterHashtable @{ LogName = 'Application'; StartTime = (Get-Date).AddMinutes(-3) } -ErrorAction SilentlyContinue |
        Where-Object { $_.Message -match 'anyway-desktop' } | ForEach-Object { Write-Host "  event $($_.Id) $($_.ProviderName): $(($_.Message -split "`n")[0])" }
}

# the stand-in page
$site = Join-Path $env:RUNNER_TEMP 'stand-in-page'
New-Item -ItemType Directory -Force -Path $site | Out-Null
Set-Content (Join-Path $site 'index.html') '<!doctype html><title>Stand-in engine page</title><body style="font:32px sans-serif"><h1>Stand-in engine page</h1><p>If you see this inside the Anyway window, the window loaded a page from an engine address.</p></body>'
$srvLog = Join-Path $env:RUNNER_TEMP 'page-server.log'
$srv = Start-Process python -ArgumentList '-m', 'http.server', '18080', '--bind', '127.0.0.1' -WorkingDirectory $site -PassThru -WindowStyle Hidden -RedirectStandardError $srvLog
Start-Sleep -Seconds 2
Save-Shot 'desktop-before-app'

# 1. the app on that page
$app = Start-Process -FilePath $Exe -ArgumentList '--engine', '127.0.0.1:18080' -PassThru
Start-Sleep -Seconds 20
Show-State 'app started with --engine 127.0.0.1:18080'
Save-Shot 'app-on-stand-in-page'
Write-Host "app exited: $($app.HasExited)$(if ($app.HasExited) { ' code ' + $app.ExitCode })"
Write-Host '--- the page server saw:'
Get-Content $srvLog -ErrorAction SilentlyContinue | Select-Object -Last 8 | ForEach-Object { Write-Host "  $_" }
Stop-Process -Id $app.Id -Force -ErrorAction SilentlyContinue
Start-Sleep -Seconds 2

# 2. WebView2 not findable
$empty = Join-Path $env:RUNNER_TEMP 'no-webview2'
New-Item -ItemType Directory -Force -Path $empty | Out-Null
$env:WEBVIEW2_BROWSER_EXECUTABLE_FOLDER = $empty
$app2 = Start-Process -FilePath $Exe -ArgumentList '--engine', '127.0.0.1:18080' -PassThru
Start-Sleep -Seconds 15
Show-State 'app started with WebView2 not findable'
Save-Shot 'app-without-webview2'
Write-Host "app exited: $($app2.HasExited)$(if ($app2.HasExited) { ' code ' + $app2.ExitCode })"
Stop-Process -Id $app2.Id -Force -ErrorAction SilentlyContinue
Remove-Item Env:WEBVIEW2_BROWSER_EXECUTABLE_FOLDER
Stop-Process -Id $srv.Id -Force -ErrorAction SilentlyContinue
