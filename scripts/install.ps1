# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

<#
.SYNOPSIS
Installs Anyway Route (the program anyway-route, which serves the routing page) on Windows
from a GitHub release, and starts it at each logon.

.DESCRIPTION
Windows is not supported yet: the program is built and tested on loopback only and has not
been run on a real network. This script is for trying it.

What it does, in order:
  1. downloads the .zip for Windows x86-64 and the release's SHA256SUMS, and checks the one
     against the other (nothing is installed if they differ);
  2. unpacks it into InstallDir (default: %LOCALAPPDATA%\Programs\Anyway Route);
  3. asks Windows once (a User Account Control prompt) to let the program through the
     firewall on private networks;
  4. adds a scheduled task, "Anyway Route", that starts the program hidden at your logon and
     starts it again a few seconds after it ends, and starts it now;
  5. says where the routing page is.

Run it from PowerShell:
  irm https://raw.githubusercontent.com/Anyway-Audio/anyway-route/main/scripts/install.ps1 -OutFile install-anyway-route.ps1
  powershell -ExecutionPolicy Bypass -File .\install-anyway-route.ps1

.PARAMETER Version
The release to install, e.g. 0.1.0-alpha.1. Default: the newest release, pre-releases
included, that has a build for Windows.

.PARAMETER InstallDir
Where to put the program. Default: %LOCALAPPDATA%\Programs\Anyway Route.

.PARAMETER NoTask
Install only: no scheduled task, nothing started.

.PARAMETER NoFirewall
Do not ask to add the firewall rule (Windows then asks by itself the first time the program
listens: allow it on private networks).

.PARAMETER Uninstall
Stop the program, remove the task, the firewall rule and the program. The patch file (your
routing, in %APPDATA%\Anyway Route) is kept.

.NOTES
ANYWAY_ROUTE_RELEASES_DIR, when set, is a local folder laid out as a release's download
folder (v<version>\<files>), read in place of GitHub (for a test).
#>
[CmdletBinding()]
param(
    [string]$Version = $env:ANYWAY_ROUTE_VERSION,
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA 'Programs\Anyway Route'),
    [switch]$NoTask,
    [switch]$NoFirewall,
    [switch]$Uninstall
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$repo = 'Anyway-Audio/anyway-route'
$target = 'x86_64-pc-windows-msvc'
$taskName = 'Anyway Route'
$ruleName = 'Anyway Route'
$exe = Join-Path $InstallDir 'anyway-route.exe'

function Say([string]$text) { Write-Host $text }

function Test-Version([string]$v) {
    return $v -match '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z]+(\.[0-9A-Za-z-]+)*)?$'
}

function Stop-Route {
    if (Get-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue) {
        Stop-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
    }
    Get-Process -Name 'anyway-route' -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -eq $exe } |
        Stop-Process -Force -ErrorAction SilentlyContinue
}

# Runs a PowerShell command elevated (one User Account Control prompt); true if it ran.
function Invoke-Elevated([string]$command) {
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($command))
    try {
        $p = Start-Process -FilePath 'powershell.exe' -Verb RunAs -Wait -PassThru -WindowStyle Hidden `
            -ArgumentList @('-NoProfile', '-NonInteractive', '-EncodedCommand', $encoded)
        return $p.ExitCode -eq 0
    } catch {
        return $false
    }
}

if ($Uninstall) {
    Stop-Route
    if (Get-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue) {
        Unregister-ScheduledTask -TaskName $taskName -Confirm:$false
    }
    if (Get-NetFirewallRule -DisplayName $ruleName -ErrorAction SilentlyContinue) {
        Say 'Removing the firewall rule (Windows asks for permission)...'
        [void](Invoke-Elevated "Remove-NetFirewallRule -DisplayName '$ruleName'")
    }
    if (Test-Path $InstallDir) { Remove-Item -Recurse -Force $InstallDir }
    Say "Removed Anyway Route: the task, the program and $InstallDir."
    Say "Kept: your patch file (the routing), in $(Join-Path $env:APPDATA 'Anyway Route')."
    return
}

if ($env:PROCESSOR_ARCHITECTURE -ne 'AMD64' -and $env:PROCESSOR_ARCHITEW6432 -ne 'AMD64') {
    throw "No prebuilt program for Windows on $($env:PROCESSOR_ARCHITECTURE) (x86-64 only)."
}

$localDir = $env:ANYWAY_ROUTE_RELEASES_DIR
if ($Version) { $Version = $Version.TrimStart('v') }
if ($Version -and -not (Test-Version $Version)) { throw "'$Version' is not a version (want e.g. 0.1.0-alpha.1)" }

if (-not $Version) {
    if ($localDir) { throw 'With ANYWAY_ROUTE_RELEASES_DIR, give -Version.' }
    $list = Invoke-RestMethod -Uri "https://api.github.com/repos/$repo/releases?per_page=30" `
        -Headers @{ Accept = 'application/vnd.github+json'; 'User-Agent' = 'anyway-route-install' }
    foreach ($r in $list) {
        $a = $r.assets | Where-Object { $_.name -like "anyway-route-*-$target.zip" } | Select-Object -First 1
        if ($a) { $Version = $r.tag_name.TrimStart('v'); break }
    }
    if (-not $Version) { throw "No release of Anyway Route has a build for Windows yet." }
    if (-not (Test-Version $Version)) { throw "The release list gave '$Version', which is not a version." }
}

$zipName = "anyway-route-$Version-$target.zip"
$tmp = Join-Path ([IO.Path]::GetTempPath()) ("anyway-route-install-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
    Say "Anyway Route $Version for Windows x86-64 (not supported yet: for trying it)"
    $sums = Join-Path $tmp 'SHA256SUMS'
    $zip = Join-Path $tmp $zipName
    if ($localDir) {
        Copy-Item (Join-Path $localDir "v$Version\SHA256SUMS") $sums
        Copy-Item (Join-Path $localDir "v$Version\$zipName") $zip
    } else {
        $base = "https://github.com/$repo/releases/download/v$Version"
        Say "  from $base/"
        Invoke-WebRequest -UseBasicParsing -Uri "$base/SHA256SUMS" -OutFile $sums
        Invoke-WebRequest -UseBasicParsing -Uri "$base/$zipName" -OutFile $zip
    }

    $want = $null
    foreach ($line in Get-Content $sums) {
        $parts = $line -split '\s+', 2
        if ($parts.Count -eq 2 -and ($parts[1] -eq $zipName -or $parts[1] -eq "*$zipName")) { $want = $parts[0].ToLower(); break }
    }
    if (-not $want) { throw "SHA256SUMS has no line for $zipName" }
    $got = (Get-FileHash -Algorithm SHA256 -Path $zip).Hash.ToLower()
    if ($got -ne $want) { throw "Checksum mismatch for ${zipName}: got $got, SHA256SUMS says $want. Nothing was installed." }
    Say "  checksum ok: $got"

    Expand-Archive -Path $zip -DestinationPath $tmp -Force
    $src = Join-Path $tmp "anyway-route-$Version-$target"
    if (-not (Test-Path (Join-Path $src 'anyway-route.exe'))) { throw "$zipName does not hold anyway-route.exe" }

    Stop-Route
    New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
    Copy-Item -Recurse -Force (Join-Path $src '*') $InstallDir
} finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}

Say "Installed $exe"
& $exe --version

if (-not $NoFirewall -and -not $NoTask) {
    Say ''
    Say 'Letting Anyway Route through the Windows firewall on private networks'
    Say '(Windows asks for permission once)...'
    $escaped = $exe.Replace("'", "''")
    $rule = "Remove-NetFirewallRule -DisplayName '$ruleName' -ErrorAction SilentlyContinue; " +
        "New-NetFirewallRule -DisplayName '$ruleName' -Direction Inbound -Action Allow " +
        "-Program '$escaped' -Profile Private,Domain | Out-Null"
    if (Invoke-Elevated $rule) { Say '  done.' } else {
        Say '  not done: Windows will ask the first time the program runs. Allow it on private networks.'
    }
}

if (-not $NoTask) {
    # Hidden PowerShell that starts the program again 2 s after it ends (a crash, or its own
    # watchdog). Its lines go to the history log beside the patch file.
    $quoted = $exe.Replace("'", "''")
    $loop = "while (`$true) { & '$quoted' run *> `$null; Start-Sleep -Seconds 2 }"
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($loop))
    $action = New-ScheduledTaskAction -Execute 'powershell.exe' `
        -Argument "-NoProfile -NonInteractive -WindowStyle Hidden -EncodedCommand $encoded"
    $trigger = New-ScheduledTaskTrigger -AtLogOn -User "$env:USERDOMAIN\$env:USERNAME"
    $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
        -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew
    $principal = New-ScheduledTaskPrincipal -UserId "$env:USERDOMAIN\$env:USERNAME" -LogonType Interactive -RunLevel Limited
    Register-ScheduledTask -TaskName $taskName -Action $action -Trigger $trigger -Settings $settings `
        -Principal $principal -Description 'Anyway Route engine and routing page' -Force | Out-Null
    Start-ScheduledTask -TaskName $taskName
    Say ''
    Say 'Started Anyway Route; it starts again at each logon.'
    $addr = Get-NetIPConfiguration -ErrorAction SilentlyContinue |
        Where-Object { $_.IPv4DefaultGateway -and $_.NetAdapter.Status -eq 'Up' } |
        ForEach-Object { $_.IPv4Address.IPAddress } | Select-Object -First 1
    Say ''
    Say 'The routing page, in a browser on this network, within a few seconds:'
    if ($addr) { Say "  http://${addr}:8080/" }
    Say '  http://anyway.local:8080/   (whichever Anyway Route engine holds the name)'
    Say "What it is doing: the history log, patch.log, in $(Join-Path $env:APPDATA 'Anyway Route')"
} else {
    Say "Start it with: & '$exe'   (it prints the routing page's address)"
}
Say 'Remove it with: powershell -ExecutionPolicy Bypass -File .\install-anyway-route.ps1 -Uninstall'
