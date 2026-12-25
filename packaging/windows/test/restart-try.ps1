# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

<#
.SYNOPSIS
One stage of the "does an install, repair, update, change or removal ask for a restart" try, for a
throwaway Windows machine (the workflow .github/workflows/msi-restart-try.yml). Not for a computer
in use: it installs and removes Anyway, and a restart there is possible.

.DESCRIPTION
-Stage prep      builds the stand-ins and two MSIs (the app too with -WithApp), fetches the released beta.6 MSI
-Stage b6a       beta.6 installed, its engine running, repaired with the right flags (/norestart): exit?
-Stage b6b       the same, repaired as a person would (/qn only): exit? A restart ends the machine here.
-Stage install | repair | update | change | uninstall
                 ours, with the engine (and the app) running, as a person would run them: /qn only.
Every msiexec call prints its exit code and the lines of its log about files in use and restarts.
msiexec /f is not used: it takes no properties, so /qn and /norestart after it are ignored.
#>
param(
    [Parameter(Mandatory = $true)][ValidateSet('prep', 'b6a', 'b6b', 'install', 'repair', 'update', 'change', 'uninstall')][string]$Stage,
    [switch]$WithApp,
    [string]$State = (Join-Path $env:RUNNER_TEMP 'msi-try')
)
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$win = Split-Path $here -Parent
$repo = Split-Path (Split-Path $win -Parent) -Parent
$engineDir = Join-Path $env:ProgramFiles 'Anyway Route'
$appDir = Join-Path $env:ProgramFiles 'Anyway'
$logs = Join-Path $State 'logs'
$b6 = Join-Path $State 'beta6.msi'
$msiA = Join-Path $State 'a.msi'
$msiB = Join-Path $State 'b.msi'

function Invoke-Msi([string]$name, [string[]]$msiArgs) {
    $log = Join-Path $logs "$name.log"
    $p = Start-Process msiexec.exe -ArgumentList (@($msiArgs) + @('/l*v', "`"$log`"")) -Wait -PassThru
    $text = if (Test-Path $log) { Get-Content -Raw -Encoding Unicode -LiteralPath $log } else { '' }
    Write-Host "MSI $name`: exit $($p.ExitCode)  (args: $($msiArgs -join ' '))"
    foreach ($l in ($text -split "`r?`n")) {
        if ($l -match 'held in use|files in use|REBOOT|ScheduleReboot|requires a system restart|You must restart|Scheduling reboot|MsiSystemRebootPending|Command Line:') { Write-Host "    log: $($l.Trim())" }
    }
    if ($p.ExitCode -in 1641, 3010) { Write-Host "::warning::$name asked for a restart (exit $($p.ExitCode))" }
    return $p.ExitCode
}
function Start-Stub([string]$exe, [string[]]$a) {
    if ($a.Count) { $p = Start-Process -FilePath $exe -ArgumentList $a -WindowStyle Hidden -PassThru }
    else { $p = Start-Process -FilePath $exe -WindowStyle Hidden -PassThru }
    Start-Sleep -Milliseconds 700
    Write-Host "running: $(Split-Path $exe -Leaf) pid $($p.Id)"
}
function Start-Programs {
    if (Test-Path "$engineDir\anyway-route.exe") { Start-Stub "$engineDir\anyway-route.exe" @('run') }
    if ($WithApp -and (Test-Path "$appDir\anyway-desktop.exe")) { Start-Stub "$appDir\anyway-desktop.exe" @() }
}
function New-Stub([string]$src, [string]$ver, [string]$dir, [string]$exe) {
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    $env:STUB_VERSION = $ver
    & rustc --edition 2024 -O (Join-Path $here $src) -o (Join-Path $dir $exe)
    if ($LASTEXITCODE -ne 0) { throw "rustc failed for $src" }
    Remove-Item Env:STUB_VERSION
}

New-Item -ItemType Directory -Force -Path $logs | Out-Null
Write-Host "stage $Stage, boot time $((Get-CimInstance Win32_OperatingSystem).LastBootUpTime)"

switch ($Stage) {
    'prep' {
        Invoke-WebRequest -UseBasicParsing -Uri 'https://github.com/Anyway-Audio/anyway-route/releases/download/v0.1.0-beta.6/anyway-route-0.1.0-beta.6-x86_64-pc-windows-msvc.msi' -OutFile $b6
        $docs = Join-Path $State 'docs'
        New-Item -ItemType Directory -Force -Path $docs | Out-Null
        foreach ($f in 'LICENSE', 'README.md', 'CHANGELOG.md', 'COMMERCIAL.md', 'TRADEMARKS.md') { Copy-Item (Join-Path $repo $f) $docs }
        Set-Content (Join-Path $docs 'THIRD-PARTY-NOTICES.txt') 'stand-in'
        foreach ($v in @(@('0.1.0-beta.7', $msiA), @('0.1.0-beta.8', $msiB))) {
            $bin = Join-Path $State "bin-$($v[0])"
            New-Stub 'stub-engine.rs' $v[0] $bin 'anyway-route.exe'
            $a = @{ Version = $v[0]; BinDir = $bin; DocDir = $docs; Out = $v[1] }
            if ($WithApp) { New-Stub 'stub-app.rs' $v[0] "$bin-app" 'anyway-desktop.exe'; $a.AppExe = "$bin-app\anyway-desktop.exe"; $a.AppNotices = Join-Path $docs 'THIRD-PARTY-NOTICES.txt' }
            & (Join-Path $win 'build-msi.ps1') @a | Out-Null
        }
        New-Stub 'stub-engine.rs' '0.1.0-beta.6' (Join-Path $State 'bin-beta6') 'anyway-route.exe'
        Get-ChildItem $State -Filter *.msi | ForEach-Object { Write-Host "built $($_.Name) $($_.Length)" }
    }
    { $_ -in 'b6a', 'b6b' } {
        # beta.6 as released; its real engine file is replaced by the stand-in so that nothing listens.
        if (-not (Get-ItemProperty 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*' | Where-Object DisplayName -eq 'Anyway Route')) {
            [void](Invoke-Msi 'b6-install' @('/i', "`"$b6`"", 'NOSTART=1', '/qn', '/norestart'))
        }
        if (-not (Get-Process -Name anyway-route -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$engineDir\*" })) {
            Copy-Item (Join-Path $State 'bin-beta6\anyway-route.exe') "$engineDir\anyway-route.exe" -Force
            Start-Stub "$engineDir\anyway-route.exe" @('run')
        } else { Write-Host 'the engine from the step before is still running' }
        if ($Stage -eq 'b6a') {
            [void](Invoke-Msi 'b6a-repair-flags' @('/i', "`"$b6`"", 'REINSTALL=ALL', 'REINSTALLMODE=vamus', 'NOSTART=1', '/qn', '/norestart', 'REBOOT=ReallySuppress'))
        } else {
            Write-Host 'next: the repair as a person would run it; a restart here ends this machine (the log above is then the answer)'
            [void](Invoke-Msi 'b6b-repair-plain' @('/i', "`"$b6`"", 'REINSTALL=ALL', 'REINSTALLMODE=vamus', 'NOSTART=1', '/qn'))
            [void](Invoke-Msi 'b6-uninstall' @('/x', "`"$b6`"", '/qn', '/norestart'))
        }
    }
    'install' { [void](Invoke-Msi 'install' @('/i', "`"$msiA`"", 'NOSTART=1', '/qn')) }
    'repair' {
        Start-Programs
        [void](Invoke-Msi 'repair' @('/i', "`"$msiA`"", 'REINSTALL=ALL', 'REINSTALLMODE=vamus', 'NOSTART=1', '/qn'))
    }
    'update' {
        Start-Programs
        [void](Invoke-Msi 'update' @('/i', "`"$msiB`"", 'NOSTART=1', '/qn'))
    }
    'change' {
        if ($WithApp) {
            Start-Programs
            [void](Invoke-Msi 'change-remove-app' @('/i', "`"$msiB`"", 'REMOVE=App', '/qn'))
            Start-Programs
            [void](Invoke-Msi 'change-add-app' @('/i', "`"$msiB`"", 'ADDLOCAL=App', '/qn'))
            [void](Invoke-Msi 'change-remove-engine' @('/i', "`"$msiB`"", 'REMOVE=Engine', '/qn'))
            [void](Invoke-Msi 'change-add-engine' @('/i', "`"$msiB`"", 'ADDLOCAL=Engine', 'NOSTART=1', '/qn'))
        } else { Write-Host 'no features in the engine-only MSI: nothing to change' }
    }
    'uninstall' {
        Start-Programs
        [void](Invoke-Msi 'uninstall' @('/x', "`"$msiB`"", '/qn'))
        Write-Host "left: engine folder $(Test-Path $engineDir), app folder $(Test-Path $appDir)"
    }
}
