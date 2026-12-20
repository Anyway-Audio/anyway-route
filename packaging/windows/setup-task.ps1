# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Run by the MSI (anyway-route.wxs), elevated, from the folder it installed into:
#   setup-task.ps1 install   adds the scheduled task "Anyway Route": at the sign-in of any user
#                            (the Users group), in that user's session and with that user's
#                            rights, it runs route-loop.ps1 hidden; and starts it now, which
#                            Task Scheduler does in the session of the user signed in at the
#                            console (seen on Windows 11: session 1, as that user), unless
#                            -NoStart (the MSI's NOSTART=1);
#   setup-task.ps1 remove    stops every copy of the program run from this folder (and the loops
#                            that start it again), and removes the task.
#
# Why a task and not a Windows service: the program has no service entry point yet
# (docs/service.md), and the engine plays to the signed-in user's sound devices and keeps that
# user's patch in %APPDATA%; a service runs in session 0 as another account. The firewall rule
# is the MSI's own (the WiX firewall extension), not made here.

param(
    [Parameter(Mandatory = $true)][ValidateSet('install', 'remove')][string]$Action,
    [switch]$NoStart
)

$ErrorActionPreference = 'Stop'
$taskName = 'Anyway Route'
$dir = $PSScriptRoot.TrimEnd('\')
$loop = Join-Path $dir 'route-loop.ps1'

function Stop-Route {
    # The loops first, so that none starts the program again.
    Get-CimInstance Win32_Process -Filter "Name = 'powershell.exe'" -ErrorAction SilentlyContinue |
        Where-Object { $_.CommandLine -and $_.CommandLine.Contains($loop) } |
        ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
    Get-CimInstance Win32_Process -Filter "Name = 'anyway-route.exe'" -ErrorAction SilentlyContinue |
        Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith("$dir\", [StringComparison]::OrdinalIgnoreCase) } |
        ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
}

if ($Action -eq 'remove') {
    if (Get-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue) {
        Stop-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
        Unregister-ScheduledTask -TaskName $taskName -Confirm:$false
    }
    Stop-Route
    exit 0
}

$ps = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
$taskAction = New-ScheduledTaskAction -Execute $ps `
    -Argument "-NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -File `"$loop`""
$trigger = New-ScheduledTaskTrigger -AtLogOn
# S-1-5-32-545 is BUILTIN\Users, whatever the system's language calls it.
$principal = New-ScheduledTaskPrincipal -GroupId 'S-1-5-32-545' -RunLevel Limited
# No time limit (the default is 72 hours); one copy per user (route-loop.ps1 holds a mutex per
# session, so Parallel lets each signed-in user have theirs).
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
    -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances Parallel
Register-ScheduledTask -TaskName $taskName -Action $taskAction -Trigger $trigger -Settings $settings `
    -Principal $principal -Description 'Anyway Route engine and routing page, for each user at sign-in' `
    -Force | Out-Null
if (-not $NoStart) {
    # Nobody signed in (a remote or unattended install): it starts at the next sign-in.
    Start-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
}
exit 0
