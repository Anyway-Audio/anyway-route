# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Run by the MSI (anyway-route.wxs), elevated, from the folder it installed into. One action
# per run:
#   engine-link on|off <engine folder>  makes or removes the Start-menu link "Anyway Route" (opens the
#                             routing page in the browser): there only while the engine is
#                             installed without the app, whose own entry is then the one.
#   stop-app <folder>         closes anyway-desktop.exe run from <folder> (and no other program):
#                             the window first, then the process. The engine is the engine's own
#                             business and is never touched here.
#   webview2 [-Force] [-Url]  makes sure Microsoft's WebView2 Runtime is on this computer, which
#                             the app's window needs (Windows 11 has it; Windows 10 may not):
#                             fetched from Microsoft's own bootstrapper, checked to be signed by
#                             Microsoft, run silently. It never fails the install: without a
#                             connection it says so in the log, and the app says so when it opens.
#   forget-autostart <folder> removes the start-at-sign-in entry of the app from every user, the
#                             one the app makes when its user chooses it (any entry in a user's
#                             Run key that starts a program from <folder>).
#   forget-data               every user's logs, caches and settings of Anyway are removed, and
#                             only their routes stay (%APPDATA%\Anyway Route), with a note that
#                             says so.
#   card-install <folder>     (only with a sound card in the MSI, not built today) installs the
#   card-remove               driver in <folder>, and only if Microsoft has signed it.
#
# Where it needs a user's folders it reads the list of profiles, not the signed-in user: it
# runs as SYSTEM.

param(
    [Parameter(Mandatory = $true, Position = 0)]
    [ValidateSet('engine-link', 'stop-app', 'webview2', 'forget-autostart', 'forget-data', 'card-install', 'card-remove')]
    [string]$Action,
    [Parameter(Position = 1)][string]$Folder,
    [Parameter(Position = 2)][string]$EngineFolder,
    [switch]$Force,
    [string]$Url = 'https://go.microsoft.com/fwlink/p/?LinkId=2124703'
)

$ErrorActionPreference = 'Stop'
# A folder ends in a backslash in the MSI's command line, and a backslash before the closing quote
# is read as part of the quote: take both off.
if ($Folder) { $Folder = $Folder.Trim('"').TrimEnd('\') }
if ($EngineFolder) { $EngineFolder = $EngineFolder.Trim('"').TrimEnd('\') }

# What the app keeps for each user, by its identifier (audio.anyway.desktop, as in tauri.conf.json),
# and what the engine's scripts keep. The routes are NOT in this list: %APPDATA%\Anyway Route.
$AppIdentifier = 'audio.anyway.desktop'
$RoamingForgotten = @($AppIdentifier)
$LocalForgotten = @($AppIdentifier, 'Anyway Route')
$RoutesFolder = 'Anyway Route'

function Get-Profiles {
    # Every real user's profile folder (not the system's), loaded or not.
    Get-CimInstance Win32_UserProfile -ErrorAction SilentlyContinue |
        Where-Object { -not $_.Special -and $_.LocalPath -and (Test-Path -LiteralPath $_.LocalPath) }
}

# ---- engine-link ----------------------------------------------------------------------------
if ($Action -eq 'engine-link') {
    $lnk = Join-Path $env:ProgramData 'Microsoft\Windows\Start Menu\Programs\Anyway Route.lnk'
    if ($Folder -eq 'on') {
        $dir = $EngineFolder.TrimEnd('\')
        $sh = New-Object -ComObject WScript.Shell
        $l = $sh.CreateShortcut($lnk)
        $l.TargetPath = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
        $l.Arguments = "-NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -File `"$dir\open-page.ps1`""
        $l.WorkingDirectory = $dir
        $l.Description = 'Open the routing page (and start Anyway Route if it is not running)'
        $l.WindowStyle = 7
        if (Test-Path -LiteralPath "$dir\anyway.ico") { $l.IconLocation = "$dir\anyway.ico,0" }
        $l.Save()
        Write-Host 'anyway-setup: Start-menu link Anyway Route made'
    } else {
        Remove-Item -LiteralPath $lnk -Force -ErrorAction SilentlyContinue
        Write-Host 'anyway-setup: Start-menu link Anyway Route not there'
    }
    exit 0
}

# ---- stop-app -----------------------------------------------------------------------------
if ($Action -eq 'stop-app') {
    $dir = $Folder.TrimEnd('\')
    $mine = @(Get-CimInstance Win32_Process -Filter "Name = 'anyway-desktop.exe'" -ErrorAction SilentlyContinue |
        Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith("$dir\", [StringComparison]::OrdinalIgnoreCase) })
    foreach ($p in $mine) {
        $proc = Get-Process -Id $p.ProcessId -ErrorAction SilentlyContinue
        if ($proc) { [void]$proc.CloseMainWindow() }
    }
    $deadline = (Get-Date).AddSeconds(5)
    while ((Get-Date) -lt $deadline -and ($mine | Where-Object { Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue })) {
        Start-Sleep -Milliseconds 250
    }
    foreach ($p in $mine) { Stop-Process -Id $p.ProcessId -Force -ErrorAction SilentlyContinue }
    Write-Host "anyway-setup: stopped $($mine.Count) copy of the app in $dir"
    exit 0
}

# ---- webview2 -----------------------------------------------------------------------------
function Get-WebView2Version {
    $guid = '{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
    foreach ($key in @(
            "HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\$guid",
            "HKLM:\SOFTWARE\Microsoft\EdgeUpdate\Clients\$guid",
            "HKCU:\SOFTWARE\Microsoft\EdgeUpdate\Clients\$guid")) {
        $pv = (Get-ItemProperty -Path $key -Name pv -ErrorAction SilentlyContinue).pv
        if ($pv -and $pv -ne '0.0.0.0') { return $pv }
    }
    return $null
}

if ($Action -eq 'webview2') {
    try {
        $have = Get-WebView2Version
        if ($have -and -not $Force) {
            Write-Host "anyway-setup: WebView2 Runtime $have is installed; nothing to fetch"
            exit 0
        }
        $uri = [Uri]$Url
        if ($uri.Scheme -ne 'https') { throw "'$Url' is not an https address" }
        [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
        $tmp = Join-Path $env:TEMP ('anyway-webview2-' + [Guid]::NewGuid().ToString('N') + '.exe')
        try {
            $ok = $false
            foreach ($try in 1, 2) {
                try {
                    Invoke-WebRequest -UseBasicParsing -Uri $uri -OutFile $tmp -TimeoutSec 20
                    $ok = $true; break
                } catch {
                    Write-Host "anyway-setup: fetch $try of 2 failed: $($_.Exception.Message)"
                    Start-Sleep -Seconds 2
                }
            }
            if (-not $ok) { throw 'could not be fetched (is the computer online?)' }
            $sig = Get-AuthenticodeSignature -LiteralPath $tmp
            if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch '(^|, )O=Microsoft Corporation(,|$)') {
                throw "the file fetched is not signed by Microsoft (signature: $($sig.Status)); not run"
            }
            $p = Start-Process -FilePath $tmp -ArgumentList '/silent', '/install' -Wait -PassThru
            $now = Get-WebView2Version
            if (-not $now) { throw "Microsoft's installer ended with $($p.ExitCode) and the runtime is not there" }
            Write-Host "anyway-setup: WebView2 Runtime $now installed"
        } finally {
            Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue
        }
    } catch {
        Write-Host "anyway-setup: WebView2 Runtime NOT installed: $($_.Exception.Message)"
        Write-Host 'anyway-setup: Anyway is installed. Its window needs the runtime: connect this computer and install it from https://developer.microsoft.com/microsoft-edge/webview2/ (Evergreen Bootstrapper), then open Anyway.'
    }
    exit 0
}

# ---- forget-autostart / forget-data -------------------------------------------------------
function Invoke-WithUserHive {
    # Runs $Block with the registry root of a profile: its own hive if loaded, else its
    # NTUSER.DAT loaded for a moment.
    param($Profile, [scriptblock]$Block)
    $sid = $Profile.SID
    if (Test-Path "Registry::HKEY_USERS\$sid") {
        & $Block "Registry::HKEY_USERS\$sid"
        return
    }
    $dat = Join-Path $Profile.LocalPath 'NTUSER.DAT'
    if (-not (Test-Path -LiteralPath $dat)) { return }
    $tmpKey = 'AnywayRemoveTmp'
    & reg.exe load "HKU\$tmpKey" $dat *> $null
    if ($LASTEXITCODE -ne 0) { Write-Host "anyway-setup: could not load $dat"; return }
    try { & $Block "Registry::HKEY_USERS\$tmpKey" }
    finally {
        [GC]::Collect(); [GC]::WaitForPendingFinalizers()
        for ($i = 0; $i -lt 5; $i++) {
            & reg.exe unload "HKU\$tmpKey" *> $null
            if ($LASTEXITCODE -eq 0) { break }
            Start-Sleep -Milliseconds 400
        }
    }
}

function Remove-AutostartEntries([string]$dir) {
    foreach ($profile in Get-Profiles) {
        Invoke-WithUserHive $profile {
            param($root)
            $run = "$root\Software\Microsoft\Windows\CurrentVersion\Run"
            if (-not (Test-Path $run)) { return }
            $item = Get-ItemProperty -Path $run
            foreach ($name in $item.PSObject.Properties.Name) {
                if ($name -like 'PS*') { continue }
                $data = [string]$item.$name
                if ($data -and $data.IndexOf($dir, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
                    Remove-ItemProperty -Path $run -Name $name -ErrorAction SilentlyContinue
                    Write-Host "anyway-setup: removed the start at sign-in '$name' of $($profile.LocalPath)"
                }
            }
        }
    }
}

if ($Action -eq 'forget-autostart') {
    Remove-AutostartEntries $Folder.TrimEnd('\')
    exit 0
}

function Remove-Folder([string]$d) {
    # The app's web view runs in helper programs of its own that can outlive the app for a moment
    # and hold files in its data folder: stop those that name this folder, then try again a few
    # times. What is still there at the end is said, not hidden.
    if (-not (Test-Path -LiteralPath $d)) { return }
    for ($i = 0; $i -lt 10; $i++) {
        Get-CimInstance Win32_Process -Filter "Name = 'msedgewebview2.exe'" -ErrorAction SilentlyContinue |
            Where-Object { $_.CommandLine -and $_.CommandLine.IndexOf($d, [StringComparison]::OrdinalIgnoreCase) -ge 0 } |
            ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
        Remove-Item -LiteralPath $d -Recurse -Force -ErrorAction SilentlyContinue
        if (-not (Test-Path -LiteralPath $d)) { return }
        Start-Sleep -Milliseconds 500
    }
    Write-Host "anyway-setup: could not remove $d (a program still holds files in it)"
}

if ($Action -eq 'forget-data') {
    # The app's start at sign-in has its own step when the app alone is removed; the app's
    # folder is not known here, so every Run entry that names Anyway's program files goes.
    $pf = [Environment]::GetFolderPath('ProgramFiles')
    Remove-AutostartEntries (Join-Path $pf 'Anyway')
    foreach ($profile in Get-Profiles) {
        $roaming = Join-Path $profile.LocalPath 'AppData\Roaming'
        $local = Join-Path $profile.LocalPath 'AppData\Local'
        foreach ($n in $RoamingForgotten) {
            $d = Join-Path $roaming $n
            Remove-Folder $d
        }
        foreach ($n in $LocalForgotten) {
            $d = Join-Path $local $n
            Remove-Folder $d
        }
        $routes = Join-Path $roaming $RoutesFolder
        if (Test-Path -LiteralPath $routes) {
            @(
                'Your routes from Anyway are kept in this folder.',
                'Anyway was uninstalled and removed everything else it had for you.',
                'Delete this folder to remove your routes too.',
                '',
                ('Written ' + (Get-Date -Format 'yyyy-MM-dd') + ' by the uninstaller.')
            ) | Set-Content -LiteralPath (Join-Path $routes 'KEPT-BY-ANYWAY.txt') -Encoding UTF8
            Write-Host "anyway-setup: kept your routes in $routes (a note is in it)"
        }
    }
    exit 0
}

# ---- card-install / card-remove -------------------------------------------------------------
# Not built into any MSI today (see docs/packaging/windows.md, "The sound card"). A driver is
# installed only when Microsoft has signed its catalog; a test-signed or unsigned one is refused,
# and test signing is never switched on.
if ($Action -eq 'card-install') {
    $cat = Join-Path $Folder 'anywaycard.cat'
    $sig = Get-AuthenticodeSignature -LiteralPath $cat
    if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch 'Microsoft Windows Hardware Compatibility Publisher') {
        throw "the sound card's catalog is not signed by Microsoft ($($sig.Status)): not installed"
    }
    & pnputil.exe /add-driver (Join-Path $Folder 'AnywayCard.inf') /install
    if ($LASTEXITCODE -notin 0, 3010) { throw "pnputil ended with $LASTEXITCODE" }
    exit 0
}
if ($Action -eq 'card-remove') {
    $text = & pnputil.exe /enum-drivers | Out-String
    foreach ($m in [regex]::Matches($text, '(?im)^\s*Published Name:\s*(oem\d+\.inf)\s*\r?\n\s*Original Name:\s*anywaycard\.inf')) {
        & pnputil.exe /delete-driver $m.Groups[1].Value /uninstall /force
    }
    exit 0
}
