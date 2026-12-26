# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Runs Anyway Route for the signed-in user, hidden, and starts it again 2 s after it ends (a
# crash, or its own watchdog, status 70). Started by the scheduled task "Anyway Route" at each
# sign-in, and by the Start-menu link (open-page.ps1) when it is not running. One per Windows
# session: a second copy sees the first one's mutex and ends.
#
# The program's output (the routing page's address among it) goes to
# %LOCALAPPDATA%\Anyway Route\output.log, replaced at each start, so it stays small; its history
# log, patch.engine.log, is beside the patch file in %APPDATA%\Anyway Route, as without this script.

$ErrorActionPreference = 'Stop'
$created = $false
$mutex = New-Object System.Threading.Mutex($true, 'Local\AnywayRouteEngine', [ref]$created)
if (-not $created) { exit 0 }

$exe = Join-Path $PSScriptRoot 'anyway-route.exe'
$logDir = Join-Path $env:LOCALAPPDATA 'Anyway Route'
New-Item -ItemType Directory -Force -Path $logDir | Out-Null
$out = Join-Path $logDir 'output.log'
$err = Join-Path $logDir 'error.log'

try {
    while ($true) {
        try {
            Start-Process -FilePath $exe -ArgumentList 'run' -NoNewWindow -Wait `
                -RedirectStandardOutput $out -RedirectStandardError $err | Out-Null
        } catch {
            # The program could not be started (removed, or a log file held): try again.
        }
        Start-Sleep -Seconds 2
    }
} finally {
    $mutex.ReleaseMutex()
}
