# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

<#
.SYNOPSIS
Tests the Windows installer's features, updates and removal, with stand-in programs.

.DESCRIPTION
Builds two stand-ins (stub-engine.rs, stub-app.rs: no sound, no network port, no window) with
`rustc`, builds MSIs from them with build-msi.ps1, and installs, changes, updates and removes
those MSIs (and, with -Beta6Msi, the released beta.6 MSI, which is only installed, updated and
removed). Needs an elevated PowerShell on Windows, `wix` with the firewall, util and UI
extensions (build-msi.ps1), and `rustc`.

Every msiexec here runs with /norestart REBOOT=ReallySuppress: a silent run restarts the computer by itself otherwise (exit 1641; it did, once, on 2026-12-25). Safe to run on a computer that is used: it stops at once if an Anyway product, task, rule or
program folder is already there, installs and removes nothing else, and takes a snapshot of what
an installer could leave (snapshot.ps1) before and after, and fails if they differ. The engine
that runs in it is the stand-in: nothing in these tests sends a packet.

  ./packaging/windows/test/run-tests.ps1 -Wix wix -Beta6Msi anyway-route-0.1.0-beta.6-x86_64-pc-windows-msvc.msi

-TryBeta6Repair repairs the released beta.6 MSI with its engine running: on 2026-12-25 that made the computer restart, with and without /norestart; never on a computer that is in use.

-StartByTask also lets the installer start the engine through its scheduled task, which needs a
user signed in at the screen (a flash of a hidden window may show): without it every install is
NOSTART=1 and the test starts the stand-in itself. -AppExe takes a real anyway-desktop.exe in
place of the stand-in (its --version is not looked at). Nothing here touches the sound card:
that feature is never built.
#>
param(
    [string]$Wix = 'wix',
    [string]$Rustc = 'rustc',
    [string]$Beta6Msi,
    [string]$AppExe,
    [Parameter(Mandatory = $true)][string]$AppNotices,
    [string]$RepoRoot,
    [string]$WorkDir = (Join-Path $env:TEMP 'anyway-msi-tests'),
    [switch]$StartByTask,
    [switch]$TryBeta6Repair,
    [switch]$KeepWork
)

$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$win = Split-Path $here -Parent
if (-not $RepoRoot) { $RepoRoot = Split-Path (Split-Path $win -Parent) -Parent }
if ($Beta6Msi) { $Beta6Msi = (Resolve-Path $Beta6Msi).Path }
$engineDir = Join-Path $env:ProgramFiles 'Anyway Route'
$appDir = Join-Path $env:ProgramFiles 'Anyway'
$routes = Join-Path $env:APPDATA 'Anyway Route'
$appRoaming = Join-Path $env:APPDATA 'audio.anyway.desktop'
$appLocal = Join-Path $env:LOCALAPPDATA 'audio.anyway.desktop'
$engineLocal = Join-Path $env:LOCALAPPDATA 'Anyway Route'
$upgradeCode = '{447DFC8E-BC97-41A9-8DE1-32A7389B7514}'
$startMenu = Join-Path $env:ProgramData 'Microsoft\Windows\Start Menu\Programs'

$script:fail = New-Object System.Collections.Generic.List[string]
$script:passed = 0
function Check([bool]$ok, [string]$what) {
    if ($ok) { $script:passed++; Write-Host "  ok    $what" }
    else { $script:fail.Add($what); Write-Host "  FAIL  $what" -ForegroundColor Red }
}
function Section([string]$t) { Write-Host "`n== $t" }

# ---- helpers ---------------------------------------------------------------------------------
$installer = New-Object -ComObject WindowsInstaller.Installer
function Get-Products { @($installer.RelatedProducts($upgradeCode)) }
function Get-Apps {
    @(Get-ItemProperty 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*' -ErrorAction SilentlyContinue |
        Where-Object { $_.DisplayName -in 'Anyway', 'Anyway Route' })
}
function Get-FeatureState([string]$feature) {
    $p = @(Get-Products)
    if ($p.Count -ne 1) { return 'no-product' }
    try { return $installer.FeatureState($p[0], $feature) } catch { return 'none' }
}
function Invoke-Msi([string]$name, [string[]]$msiArgs) {
    $log = Join-Path $WorkDir "logs\$name.log"
    $p = Start-Process msiexec.exe -ArgumentList (@($msiArgs) + @('/qn', '/norestart', 'REBOOT=ReallySuppress', '/l*v', "`"$log`"")) -Wait -PassThru
    return [pscustomobject]@{ Code = $p.ExitCode; Log = $log }
}
function Get-LogText($r) { if (Test-Path $r.Log) { Get-Content -Raw -LiteralPath $r.Log } else { '' } }
function Get-Procs([string]$name, [string]$dir) {
    @(Get-Process -Name $name -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith("$dir\", 'OrdinalIgnoreCase') })
}
function Wait-Until([scriptblock]$cond, [int]$seconds = 20) {
    $end = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $end) { if (& $cond) { return $true }; Start-Sleep -Milliseconds 300 }
    return [bool](& $cond)
}
function Start-Stub([string]$exe, [string[]]$a) {
    if ($a.Count) { $p = Start-Process -FilePath $exe -ArgumentList $a -WindowStyle Hidden -PassThru }
    else { $p = Start-Process -FilePath $exe -WindowStyle Hidden -PassThru }
    Start-Sleep -Milliseconds 500
    return $p
}
function Get-Rules { @(Get-NetFirewallRule -DisplayName 'Anyway Route (*' -ErrorAction SilentlyContinue) }
function Get-Task { Get-ScheduledTask -TaskName 'Anyway Route' -ErrorAction SilentlyContinue }
function Test-Clean([string]$why) {
    Check (@(Get-Products).Count -eq 0) "$why`: no product"
    Check (@(Get-Apps).Count -eq 0) "$why`: no entry in Apps"
    Check (-not (Test-Path $engineDir)) "$why`: no engine folder"
    Check (-not (Test-Path $appDir)) "$why`: no app folder"
    Check (-not (Get-Task)) "$why`: no task"
    Check (@(Get-Rules).Count -eq 0) "$why`: no firewall rule"
    Check (-not (Test-Path (Join-Path $startMenu 'Anyway Route.lnk'))) "$why`: no engine link"
    Check (-not (Test-Path (Join-Path $startMenu 'Anyway.lnk'))) "$why`: no app entry"
    Check (-not (Test-Path 'HKLM:\SOFTWARE\Anyway Audio')) "$why`: no key under Software\Anyway Audio"
    Check (-not (Test-Path 'HKLM:\SOFTWARE\Classes\AppUserModelId\audio.anyway.desktop')) "$why`: no AppUserModelId key"
    Check ((Get-Procs 'anyway-route' $engineDir).Count -eq 0 -and (Get-Procs 'anyway-desktop' $appDir).Count -eq 0) "$why`: no program running"
}
function Get-InstalledVersion([string]$exe) { (& $exe --version 2>$null) -join '' }

# ---- safety: nothing of ours may be there -------------------------------------------------------------
Section 'Before anything: is an Anyway product already here?'
$already = @()
if (@(Get-Products).Count) { $already += 'an MSI product with the upgrade code' }
if (Get-Apps) { $already += 'an entry in Apps' }
if (Test-Path $engineDir) { $already += $engineDir }
if (Test-Path $appDir) { $already += $appDir }
if (Get-Task) { $already += 'the scheduled task Anyway Route' }
if (Get-Rules) { $already += 'a firewall rule Anyway Route (...)' }
if (Test-Path (Join-Path $startMenu 'Anyway Route.lnk')) { $already += 'the Start-menu link' }
if (Test-Path 'HKLM:\SOFTWARE\Anyway Audio') { $already += 'HKLM\Software\Anyway Audio' }
if ($already.Count) { throw "stopped, nothing installed: this computer already has $($already -join '; ')" }
$principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'stopped: run this in an elevated PowerShell' }
Write-Host '  none found'
foreach ($d in $routes, $appRoaming, $appLocal, $engineLocal) {
    if (Test-Path $d) { throw "stopped, nothing installed: $d exists already (it would be removed by an uninstall test)" }
}

New-Item -ItemType Directory -Force -Path (Join-Path $WorkDir 'logs'), (Join-Path $WorkDir 'docs'), (Join-Path $WorkDir 'out') | Out-Null
$before = Join-Path $WorkDir 'snapshot-before.txt'
$after = Join-Path $WorkDir 'snapshot-after.txt'
& (Join-Path $here 'snapshot.ps1') -Out $before | Out-Null

try {
    # ---- build ---------------------------------------------------------------------------------
    Section 'Build the stand-ins and the MSIs'
    foreach ($f in 'LICENSE', 'README.md', 'CHANGELOG.md', 'COMMERCIAL.md', 'TRADEMARKS.md') {
        Copy-Item -LiteralPath (Join-Path $RepoRoot $f) -Destination (Join-Path $WorkDir "docs\$f") -Force
    }
    Set-Content -LiteralPath (Join-Path $WorkDir 'docs\THIRD-PARTY-NOTICES.txt') -Value 'stand-in notices for a test'
    function New-Stub([string]$src, [string]$ver, [string]$dir, [string]$exeName) {
        New-Item -ItemType Directory -Force -Path $dir | Out-Null
        $env:STUB_VERSION = $ver
        & $Rustc --edition 2024 -O (Join-Path $here $src) -o (Join-Path $dir $exeName) 2>&1 | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "rustc failed for $src" }
        Remove-Item Env:STUB_VERSION
    }
    function New-Msi([string]$ver, [bool]$withApp) {
        $bin = Join-Path $WorkDir "bin-$ver"
        New-Stub 'stub-engine.rs' $ver $bin 'anyway-route.exe'
        $argsB = @{ Version = $ver; BinDir = $bin; DocDir = (Join-Path $WorkDir 'docs'); Wix = $Wix }
        $name = if ($withApp) { "full-$ver.msi" } else { "engine-$ver.msi" }
        $argsB.Out = Join-Path $WorkDir "out\$name"
        if ($withApp) {
            if ($AppExe) { $argsB.AppExe = $AppExe }
            $argsB.AppNotices = $AppNotices
            else {
                New-Stub 'stub-app.rs' $ver (Join-Path $WorkDir "app-$ver") 'anyway-desktop.exe'
                $argsB.AppExe = Join-Path $WorkDir "app-$ver\anyway-desktop.exe"
            }
        }
        & (Join-Path $win 'build-msi.ps1') @argsB | Out-Null
        return $argsB.Out
    }
    $full7 = New-Msi '0.1.0-beta.7' $true
    $full8 = New-Msi '0.1.0-beta.8' $true
    $full8b = Join-Path $WorkDir 'out\full-0.1.0-beta.8b.msi'
    & (Join-Path $win 'build-msi.ps1') -Version 0.1.0-beta.8 -BinDir (Join-Path $WorkDir 'bin-0.1.0-beta.8') -DocDir (Join-Path $WorkDir 'docs') `
        -AppExe $(if ($AppExe) { $AppExe } else { Join-Path $WorkDir 'app-0.1.0-beta.8\anyway-desktop.exe' }) -AppNotices $AppNotices -Wix $Wix -Out $full8b | Out-Null
    $eng7 = New-Msi '0.1.0-beta.7' $false
    Check ((Test-Path $full7) -and (Test-Path $full8) -and (Test-Path $full8b) -and (Test-Path $eng7)) 'four MSIs built (the second of beta.8 has its own product code)'

    # ---- what is in the tables ------------------------------------------------------------------
    Section 'The MSI as built'
    function Query-Msi([string]$msi, [string]$sql) {
        $db = $installer.OpenDatabase($msi, 0)
        try { $v = $db.OpenView($sql) } catch { return }   # no such table: no rows
        $v.Execute() | Out-Null
        $rows = @()
        $n = (($sql -split ' FROM ')[0] -split ',').Count
        while ($r = $v.Fetch()) {
            $cols = @(); for ($i = 1; $i -le $n; $i++) { $cols += $r.StringData($i) }
            $rows += , ($cols -join '|')
        }
        $v.Close() | Out-Null
        $v = $null; $db = $null; [GC]::Collect(); [GC]::WaitForPendingFinalizers()
        return $rows
    }
    $feat = @(Query-Msi $full7 'SELECT Feature, Level, Display FROM Feature') | Sort-Object
    Check ($feat.Count -eq 2 -and $feat[0] -like 'App|1|1' -and $feat[1] -like 'Engine|1|2') "features App and Engine, both level 1 (on by default): $($feat -join ' ; ')"
    Check (-not ($feat -match 'SoundCard')) 'no sound card feature in the MSI'
    $aumid = @(Query-Msi $full7 'SELECT PropertyKey, PropertyValue FROM MsiShortcutProperty')
    if ($aumid.Count) { Check ($aumid -contains 'System.AppUserModel.ID|audio.anyway.desktop') "the app's Start entry carries the AppUserModelID audio.anyway.desktop: $($aumid -join ' ; ')" }
    else { Write-Host '  info  (the shortcut-property table could not be read; Windows is asked below instead)' }
    $run = @(Query-Msi $full7 "SELECT ``Root``, ``Key`` FROM Registry WHERE ``Key`` LIKE '%Run%'")
    Check ($run.Count -eq 0) 'the MSI writes no start-at-sign-in entry'
    $featE = @(Query-Msi $eng7 'SELECT Feature FROM Feature')
    Check ($featE.Count -eq 1 -and $featE[0] -eq 'Engine') 'the engine-only MSI has one feature'
    Check (@(Query-Msi $eng7 "SELECT Dialog FROM Dialog").Count -eq 0) 'the engine-only MSI has no dialogs'
    $dlg = @(Query-Msi $full7 'SELECT Dialog FROM Dialog')
    Check ($dlg -contains 'InstallChoiceDlg' -and $dlg -contains 'CustomizeDlg') 'the full MSI has the Install/Customize dialog and the feature list'

    # ---- the sound card is refused, and compiles only when asked --------------------------------
    Section 'Sound card: not built, not installable unsigned'
    $cardDir = Join-Path $WorkDir 'card'
    New-Item -ItemType Directory -Force -Path $cardDir | Out-Null
    foreach ($f in 'AnywayCard.inf', 'anywaycard.cat', 'AnywayCard.sys') { Set-Content -LiteralPath (Join-Path $cardDir $f) -Value 'not a driver' }
    $refused = $false
    try {
        & (Join-Path $win 'build-msi.ps1') -Version 0.1.0-beta.7 -BinDir (Join-Path $WorkDir 'bin-0.1.0-beta.7') -DocDir (Join-Path $WorkDir 'docs') `
            -AppExe $(if ($AppExe) { $AppExe } else { Join-Path $WorkDir 'app-0.1.0-beta.7\anyway-desktop.exe' }) -AppNotices $AppNotices -CardDir $cardDir -Wix $Wix -Out (Join-Path $WorkDir 'out\card.msi') | Out-Null
    } catch { $refused = "$_" -match 'not signed by Microsoft' }
    Check ($refused -and -not (Test-Path (Join-Path $WorkDir 'out\card.msi'))) 'build-msi.ps1 refuses a card whose catalog is not signed by Microsoft'
    # The source with the card block compiles (looked at, never installed): wix build on its own.
    $cardMsi = Join-Path $WorkDir 'out\card-source-only.msi'
    & $Wix build (Join-Path $win 'anyway-route.wxs') (Join-Path $win 'anyway-ui.wxs') -arch x64 -ext WixToolset.Firewall.wixext -ext WixToolset.Util.wixext -ext WixToolset.UI.wixext `
        -loc (Join-Path $win 'anyway-en-us.wxl') -d Version=0.1.0-beta.7 -d MsiVersion=0.1.307 -d "BinDir=$(Join-Path $WorkDir 'bin-0.1.0-beta.7')" -d "DocDir=$(Join-Path $WorkDir 'docs')" `
        -d "ScriptDir=$win" -d "AppExe=$(if ($AppExe) { $AppExe } else { Join-Path $WorkDir 'app-0.1.0-beta.7\anyway-desktop.exe' })" -d WithCard=1 -d "CardDir=$cardDir" -o $cardMsi 2>&1 | Out-Null
    if (Test-Path $cardMsi) {
        $cf = @(Query-Msi $cardMsi "SELECT Feature, Level, Display FROM Feature WHERE Feature = 'SoundCard'")
        Check ($cf.Count -eq 1 -and $cf[0] -like 'SoundCard|2|*') "with WithCard the feature is level 2 (not on by default) and hidden: $($cf -join ' ; ')"
        Remove-Item -LiteralPath $cardMsi -Force -ErrorAction SilentlyContinue
    } else { Check $false 'the card source did not compile' }

    # ---- WebView2, outside an install -------------------------------------------------------------
    Section 'WebView2 step (anyway-setup.ps1 webview2)'
    $setup = Join-Path $win 'anyway-setup.ps1'
    $ps = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
    function Run-Setup([string[]]$a) {
        $o = & $ps -NoProfile -NonInteractive -ExecutionPolicy Bypass -File $setup @a 2>&1 | Out-String
        return [pscustomobject]@{ Code = $LASTEXITCODE; Out = $o }
    }
    $r = Run-Setup @('webview2', '-Force', '-Url', 'http://example.invalid/x.exe')
    Check ($r.Code -eq 0 -and $r.Out -match 'not an https address' -and $r.Out -match 'NOT installed') 'a non-https address is refused, the install goes on (exit 0)'
    $r = Run-Setup @('webview2', '-Force', '-Url', 'https://anyway-test.invalid/x.exe')
    Check ($r.Code -eq 0 -and $r.Out -match 'fetch 2 of 2 failed' -and $r.Out -match 'could not be fetched' -and $r.Out -match 'developer.microsoft.com/microsoft-edge/webview2') 'no connection: two tries, a plain message with where to get it, exit 0'
    $r = Run-Setup @('webview2', '-Force', '-Url', 'https://github.com/Anyway-Audio/anyway-route/raw/main/LICENSE')
    Check ($r.Code -eq 0 -and $r.Out -match 'not signed by Microsoft' -and $r.Out -notmatch 'installed$') 'a file not signed by Microsoft is not run'
    $have = $null
    foreach ($k in 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}') { $have = (Get-ItemProperty $k -ErrorAction SilentlyContinue).pv }
    if ($have) {
        $r = Run-Setup @('webview2')
        Check ($r.Code -eq 0 -and $r.Out -match "WebView2 Runtime $([regex]::Escape($have)) is installed; nothing to fetch") "WebView2 $have is there: nothing is fetched"
    } else { Write-Host '  (WebView2 is not on this computer: the fetch itself is tested by the install below)' }

    # ---- full install, default --------------------------------------------------------------------------
    Section 'Install, default features (App and Engine), no start by the installer'
    $r = Invoke-Msi 'install-full7' @('/i', "`"$full7`"", 'NOSTART=1')
    Check ($r.Code -eq 0) "msiexec /i exit $($r.Code)"
    Check (@(Get-Apps).Count -eq 1 -and @(Get-Apps)[0].DisplayName -eq 'Anyway' -and @(Get-Apps)[0].DisplayVersion -eq '0.1.307') 'one entry in Apps: Anyway 0.1.307'
    Check ((Test-Path "$engineDir\anyway-route.exe") -and (Test-Path "$engineDir\setup-task.ps1") -and (Test-Path "$engineDir\LICENSE")) 'engine files'
    Check ((Test-Path "$appDir\anyway-desktop.exe") -and (Test-Path "$appDir\anyway.ico") -and (Test-Path "$appDir\LICENSE")) 'app files'
    Check ((Test-Path (Join-Path $startMenu 'Anyway.lnk')) -and -not (Test-Path (Join-Path $startMenu 'Anyway Route.lnk'))) 'one Start-menu entry, Anyway: the page link Anyway Route only appears without the app'
    # The Start menu's index takes a few seconds to see a new entry.
    [void](Wait-Until { @(Get-StartApps -ErrorAction SilentlyContinue | Where-Object { $_.Name -eq 'Anyway' }).Count -gt 0 } 30)
    $sa = @(Get-StartApps -ErrorAction SilentlyContinue | Where-Object { $_.Name -eq 'Anyway' })
    Check ($sa.Count -eq 1 -and $sa[0].AppID -eq 'audio.anyway.desktop') "Windows lists the app with AppUserModelID: $($sa | ForEach-Object AppID)"
    $reg = Get-ItemProperty 'HKLM:\SOFTWARE\Classes\AppUserModelId\audio.anyway.desktop' -ErrorAction SilentlyContinue
    Check ($reg -and $reg.DisplayName -eq 'Anyway' -and $reg.IconUri -eq "$appDir\anyway.ico") 'AppUserModelId registered with name and icon'
    Check ((Get-FeatureState 'App') -eq 3 -and (Get-FeatureState 'Engine') -eq 3) 'both features installed locally'
    $t = Get-Task
    Check ($t -and $t.Principal.GroupId -in 'Users', 'BUILTIN\Users', 'S-1-5-32-545' -and $t.Triggers[0].CimClass.CimClassName -eq 'MSFT_TaskLogonTrigger') 'the engine task: at sign-in, for Users'
    Check (@(Get-Rules).Count -eq 2) 'two firewall rules'
    $runKeys = (Get-ItemProperty 'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run', 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run' -ErrorAction SilentlyContinue).PSObject.Properties |
        Where-Object { $_.Value -is [string] -and $_.Value -like '*Anyway*' }
    Check (-not $runKeys) 'nothing starts at sign-in but the engine task (the app only if its user chooses)'
    $log = Get-LogText $r
    Check ($log -match 'anyway-setup: (WebView2 Runtime \S+ is installed; nothing to fetch|WebView2 Runtime \S+ installed|WebView2 Runtime NOT installed)') 'the WebView2 step ran and said what it did'
    Check ((Get-InstalledVersion "$engineDir\anyway-route.exe") -eq 'anyway-route 0.1.0-beta.7') 'engine is this version'

    # ---- routes and settings, then the features one by one ---------------------------------------------
    Section 'Remove and add one feature: the other goes on running'
    New-Item -ItemType Directory -Force -Path $routes, $appRoaming, $appLocal | Out-Null
    Set-Content -LiteralPath (Join-Path $routes 'test-route.txt') -Value 'route 1 -> out 2'
    Set-Content -LiteralPath (Join-Path $appRoaming 'settings.json') -Value '{"engine":"here"}'
    $routesHash = (Get-FileHash (Join-Path $routes 'test-route.txt')).Hash
    $settingsHash = (Get-FileHash (Join-Path $appRoaming 'settings.json')).Hash
    $eng = Start-Stub "$engineDir\anyway-route.exe" @('run')
    $app = Start-Stub "$appDir\anyway-desktop.exe" @()
    Check ($eng -and -not $eng.HasExited -and $app -and -not $app.HasExited) 'engine and app are running'

    $r = Invoke-Msi 'remove-app' @('/i', "`"$full7`"", 'REMOVE=App')
    Check ($r.Code -eq 0) "REMOVE=App exit $($r.Code)"
    Check (-not (Test-Path "$appDir\anyway-desktop.exe") -and -not (Test-Path (Join-Path $startMenu 'Anyway.lnk'))) 'app files and entry gone'
    Check (-not (Test-Path 'HKLM:\SOFTWARE\Classes\AppUserModelId\audio.anyway.desktop')) 'the notification identity gone with the app'
    Check ($app.HasExited) 'the app was closed before its file went'
    Check ((-not $eng.HasExited) -and ($eng.Id -eq (Get-Procs 'anyway-route' $engineDir)[0].Id)) 'the engine is the same process, still running'
    Check ((Get-Task) -and @(Get-Rules).Count -eq 2 -and (Test-Path "$engineDir\anyway-route.exe")) 'engine task, rules and files untouched'
    Check ((Get-FeatureState 'App') -ne 3 -and (Get-FeatureState 'Engine') -eq 3) 'Engine installed, App not'
    Check (@(Get-Apps).Count -eq 1) 'still one entry in Apps'
    Check ((Get-FileHash (Join-Path $appRoaming 'settings.json')).Hash -eq $settingsHash) "the app's settings are kept when only the app is removed"
    Check ((Test-Path (Join-Path $startMenu 'Anyway Route.lnk')) -and -not (Test-Path (Join-Path $startMenu 'Anyway.lnk'))) 'engine without the app: the Anyway Route link is there'

    $r = Invoke-Msi 'add-app' @('/i', "`"$full7`"", 'ADDLOCAL=App')
    Check ($r.Code -eq 0) "ADDLOCAL=App exit $($r.Code)"
    Check ((Test-Path "$appDir\anyway-desktop.exe") -and (Test-Path (Join-Path $startMenu 'Anyway.lnk')) -and -not (Test-Path (Join-Path $startMenu 'Anyway Route.lnk'))) 'app back, and the Anyway Route link is gone again'
    Check ((-not $eng.HasExited) -and (Get-Procs 'anyway-route' $engineDir).Count -eq 1) 'the engine was not restarted and not doubled'
    Check (@(Get-Rules).Count -eq 2 -and @(Get-ScheduledTask -TaskName 'Anyway Route').Count -eq 1) 'two rules, one task'
    $app = Start-Stub "$appDir\anyway-desktop.exe" @()

    $r = Invoke-Msi 'remove-engine' @('/i', "`"$full7`"", 'REMOVE=Engine')
    Check ($r.Code -eq 0) "REMOVE=Engine exit $($r.Code)"
    Check ($eng.HasExited -and (Get-Procs 'anyway-route' $engineDir).Count -eq 0) 'the engine was stopped when its own feature was removed'
    Check (-not (Get-Task) -and @(Get-Rules).Count -eq 0 -and -not (Test-Path "$engineDir\anyway-route.exe") -and -not (Test-Path (Join-Path $startMenu 'Anyway Route.lnk'))) 'engine task, rules, files and link gone'
    Check ((-not $app.HasExited) -and (Test-Path "$appDir\anyway-desktop.exe")) 'the app is the same process, still running'
    Check ((Test-Path "$engineDir\anyway-setup.ps1")) 'the shared script stays for the app'
    Check ((Get-FileHash (Join-Path $routes 'test-route.txt')).Hash -eq $routesHash) 'routes kept'

    $r = Invoke-Msi 'add-engine' @('/i', "`"$full7`"", 'ADDLOCAL=Engine', 'NOSTART=1')
    Check ($r.Code -eq 0) "ADDLOCAL=Engine exit $($r.Code)"
    Check ((Get-Task) -and @(Get-Rules).Count -eq 2 -and (Test-Path "$engineDir\anyway-route.exe") -and -not (Test-Path (Join-Path $startMenu 'Anyway Route.lnk'))) 'engine back: task, rules, files (no page link: the app is there)'
    Check (-not $app.HasExited) 'the app was not touched'
    Check (@(Get-Apps).Count -eq 1) 'still one entry in Apps'

    # Repair: with the engine running, the engine is stopped and put back, once.
    $eng = Start-Stub "$engineDir\anyway-route.exe" @('run')
    if ($app.HasExited) { $app = Start-Stub "$appDir\anyway-desktop.exe" @() }
    $r = Invoke-Msi 'repair' @('/i', "`"$full7`"", 'REINSTALL=ALL', 'REINSTALLMODE=vamus', 'NOSTART=1')
    Check ($r.Code -eq 0) "repair with engine and app running: exit $($r.Code) (1641 would be a restart, 3010 one asked for)"
    Check ($eng.HasExited -and @(Get-Rules).Count -eq 2 -and @(Get-ScheduledTask -TaskName 'Anyway Route').Count -eq 1) 'repair replaced the engine file (stopped it) and left one task and two rules'

    # ---- update to the next build, with both running ---------------------------------------------------
    Section 'Update to the next build while both run'
    $eng = Start-Stub "$engineDir\anyway-route.exe" @('run')
    if ($app.HasExited) { $app = Start-Stub "$appDir\anyway-desktop.exe" @() }
    $r = Invoke-Msi 'update-full8' @('/i', "`"$full8`"", 'NOSTART=1')
    Check ($r.Code -eq 0) "msiexec /i (newer) exit $($r.Code)"
    Check (@(Get-Apps).Count -eq 1 -and @(Get-Apps)[0].DisplayVersion -eq '0.1.308') 'one entry in Apps, 0.1.308'
    Check ((Get-InstalledVersion "$engineDir\anyway-route.exe") -eq 'anyway-route 0.1.0-beta.8' -and ($AppExe -or (Get-InstalledVersion "$appDir\anyway-desktop.exe") -eq 'anyway-desktop 0.1.0-beta.8')) 'engine and app files are the new ones'
    Check ($eng.HasExited -and $app.HasExited) 'the old programs were stopped so their files could be replaced'
    Check ((Get-Procs 'anyway-route' $engineDir).Count -eq 0) 'no engine is running by itself (NOSTART): nothing doubled'
    Check (@(Get-Rules).Count -eq 2 -and @(Get-ScheduledTask -TaskName 'Anyway Route').Count -eq 1) 'two rules, one task'
    Check ((Get-FileHash (Join-Path $routes 'test-route.txt')).Hash -eq $routesHash -and (Get-FileHash (Join-Path $appRoaming 'settings.json')).Hash -eq $settingsHash) 'routes and settings kept, byte for byte'
    Check ((Get-FeatureState 'App') -eq 3 -and (Get-FeatureState 'Engine') -eq 3) 'both features installed'
    # A user's choice to start the app at sign-in survives an update.
    $runName = 'AnywayTestAutostart'
    Set-ItemProperty 'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run' -Name $runName -Value "`"$appDir\anyway-desktop.exe`" --hidden"
    $r = Invoke-Msi 'update-same-version' @('/i', "`"$full8b`"", 'NOSTART=1')
    Check ($r.Code -eq 0 -and @(Get-Apps).Count -eq 1 -and (Get-ItemProperty 'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run' -Name $runName -ErrorAction SilentlyContinue)) 'a rebuilt MSI of the same version replaces it (one entry), and the start at sign-in the user chose is still there'
    $r = Invoke-Msi 'remove-app-autostart' @('/i', "`"$full8b`"", 'REMOVE=App')
    Check ($r.Code -eq 0 -and -not (Get-ItemProperty 'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run' -Name $runName -ErrorAction SilentlyContinue)) 'removing the app removes its start at sign-in'
    $r = Invoke-Msi 'add-app-2' @('/i', "`"$full8b`"", 'ADDLOCAL=App')

    # ---- uninstall: only routes stay ------------------------------------------------------------------------
    Section 'Uninstall: only the routes stay, and a note says so'
    New-Item -ItemType Directory -Force -Path $appLocal, $engineLocal | Out-Null
    Set-Content -LiteralPath (Join-Path $appLocal 'cache.bin') -Value 'cache'
    Set-Content -LiteralPath (Join-Path $engineLocal 'output.log') -Value 'log'
    Set-ItemProperty 'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run' -Name $runName -Value "`"$appDir\anyway-desktop.exe`" --hidden"
    $eng = Start-Stub "$engineDir\anyway-route.exe" @('run')
    $app = Start-Stub "$appDir\anyway-desktop.exe" @()
    $r = Invoke-Msi 'uninstall-full8' @('/x', "`"$full8b`"")
    Check ($r.Code -eq 0) "msiexec /x exit $($r.Code)"
    Test-Clean 'after uninstall'
    foreach ($left in @($appRoaming, $appLocal, $engineLocal)) { if (Test-Path $left) { Write-Host "  left: $left -> $((Get-ChildItem $left -Recurse -Force -ErrorAction SilentlyContinue | Select-Object -First 5 | ForEach-Object { $_.FullName }) -join '; ')" } }
    Check (-not (Test-Path $appRoaming) -and -not (Test-Path $appLocal) -and -not (Test-Path $engineLocal)) "the app's settings and cache and the engine's log are gone"
    Check (-not (Get-ItemProperty 'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run' -Name $runName -ErrorAction SilentlyContinue)) 'the start at sign-in is gone'
    Check ((Test-Path (Join-Path $routes 'test-route.txt')) -and (Get-FileHash (Join-Path $routes 'test-route.txt')).Hash -eq $routesHash) 'the routes are still there, unchanged'
    $left = @(Get-ChildItem -LiteralPath $routes -Force | ForEach-Object Name | Sort-Object)
    Check (($left -join ',') -eq 'KEPT-BY-ANYWAY.txt,test-route.txt') "the routes folder holds the routes and the note: $($left -join ', ')"
    Check ((Get-LogText $r) -match 'kept your routes') 'the log says the routes were kept'
    Check ((Get-Procs 'anyway-route' $engineDir).Count -eq 0 -and $eng.HasExited -and $app.HasExited) 'both programs stopped'
    Remove-Item -LiteralPath $routes -Recurse -Force

    # ---- engine-only MSI (what release.yml builds until the app is in it) -----------------------------
    Section 'Engine-only MSI: as the releases before the app'
    $r = Invoke-Msi 'install-engine7' @('/i', "`"$eng7`"", 'NOSTART=1')
    Check ($r.Code -eq 0) "install exit $($r.Code)"
    Check (@(Get-Apps).Count -eq 1 -and @(Get-Apps)[0].DisplayName -eq 'Anyway Route') 'entry in Apps: Anyway Route'
    Check ((Test-Path (Join-Path $startMenu 'Anyway Route.lnk')) -and (Get-Task) -and @(Get-Rules).Count -eq 2 -and -not (Test-Path $appDir)) 'link, task, two rules, no app'
    New-Item -ItemType Directory -Force -Path $engineLocal | Out-Null
    Set-Content -LiteralPath (Join-Path $engineLocal 'output.log') -Value 'the engine said this'
    $r = Invoke-Msi 'uninstall-engine7' @('/x', "`"$eng7`"")
    Check ($r.Code -eq 0) "uninstall exit $($r.Code)"
    Test-Clean 'engine-only removal'
    Check (Test-Path (Join-Path $engineLocal 'output.log')) "engine-only removal: the engine's log is left, as before"
    Remove-Item -LiteralPath $engineLocal -Recurse -Force -ErrorAction SilentlyContinue

    # ---- from beta.6 ----------------------------------------------------------------------------------------------
    if ($Beta6Msi) {
        Section 'Update from the released beta.6 MSI'
        Check ((Get-FileHash $Beta6Msi).Hash.Length -gt 0) "using $(Split-Path $Beta6Msi -Leaf)"
        # beta.6's real engine would listen on the network: its file is replaced by the stand-in
        # right after the install, so that its task, scripts, rules and removal steps are the real ones.
        $stub6 = Join-Path $WorkDir 'bin-0.1.0-beta.6'
        New-Stub 'stub-engine.rs' '0.1.0-beta.6' $stub6 'anyway-route.exe'
        $r = Invoke-Msi 'install-beta6' @('/i', "`"$Beta6Msi`"", 'NOSTART=1')
        Check ($r.Code -eq 0) "beta.6 install exit $($r.Code)"
        Check (@(Get-Apps).Count -eq 1 -and @(Get-Apps)[0].DisplayVersion -eq '0.1.306') 'beta.6: one entry, 0.1.306'
        Copy-Item -LiteralPath (Join-Path $stub6 'anyway-route.exe') -Destination "$engineDir\anyway-route.exe" -Force
        New-Item -ItemType Directory -Force -Path $routes | Out-Null
        Set-Content -LiteralPath (Join-Path $routes 'test-route.txt') -Value 'route 1 -> out 2'
        Set-Content -LiteralPath (Join-Path $routes 'patch.log') -Value 'history'
        $routesHash = (Get-FileHash (Join-Path $routes 'test-route.txt')).Hash
        $eng = Start-Stub "$engineDir\anyway-route.exe" @('run')
        # (msiexec /f takes no properties: /qn and /norestart after it were ignored on 2026-12-25 and the
        # computer restarted; a repair is /i with REINSTALL=ALL.) Does beta.6 itself restart a computer when it is repaired with the engine running? (Only
        # the command line says no restart; the exit code says whether it wanted one: 3010.)
        if ($TryBeta6Repair) {
        $r = Invoke-Msi 'repair-beta6' @('/i', "`"$Beta6Msi`"", 'REINSTALL=ALL', 'REINSTALLMODE=vamus', 'NOSTART=1')
        Write-Host "  info  beta.6 repaired with the engine running: exit $($r.Code) (0 no restart wanted; 3010 beta.6 wants one, 1641 it would have done it)"
        }
        Copy-Item -LiteralPath (Join-Path $stub6 'anyway-route.exe') -Destination "$engineDir\anyway-route.exe" -Force -ErrorAction SilentlyContinue
        if ($eng.HasExited) { $eng = Start-Stub "$engineDir\anyway-route.exe" @('run') }
        # The loop runs it again if it ends: start it the way the task does, when asked.
        $noStart = if ($StartByTask) { @() } else { @('NOSTART=1') }
        $r = Invoke-Msi 'update-from-beta6' (@('/i', "`"$full7`"") + $noStart)
        Check ($r.Code -in 0, 3010 -and $r.Code -ne 1641) "update from beta.6 with the engine running: exit $($r.Code) (never 1641)"
        Check (@(Get-Products).Count -eq 1 -and @(Get-Apps).Count -eq 1 -and @(Get-Apps)[0].DisplayVersion -eq '0.1.307') 'one product, one entry in Apps, 0.1.307: nothing doubled'
        Check ($eng.HasExited) 'the beta.6 engine was stopped for its file to be replaced (the old MSI does that)'
        Check ((Get-InstalledVersion "$engineDir\anyway-route.exe") -eq 'anyway-route 0.1.0-beta.7') 'the engine file is the new one'
        Check (-not (Test-Path $appDir) -and (Get-FeatureState 'App') -ne 3 -and (Get-FeatureState 'Engine') -eq 3) 'the update brought only the engine, as beta.6 had: no app unasked'
        Check (@(Get-ScheduledTask -TaskName 'Anyway Route').Count -eq 1 -and @(Get-Rules).Count -eq 2) 'one task, two firewall rules'
        Check ((Test-Path (Join-Path $startMenu 'Anyway Route.lnk')) -and -not (Test-Path (Join-Path $startMenu 'Anyway.lnk'))) 'Start menu: the one Anyway Route link, once'
        $r2 = Invoke-Msi 'add-app-to-updated' @('/i', "`"$full7`"", 'ADDLOCAL=App')
        Check ($r2.Code -eq 0 -and (Test-Path "$appDir\anyway-desktop.exe") -and (Test-Path (Join-Path $startMenu 'Anyway.lnk')) -and -not (Test-Path (Join-Path $startMenu 'Anyway Route.lnk'))) 'the app can be added afterwards; its entry takes the place of the link'
        Check ((Get-FileHash (Join-Path $routes 'test-route.txt')).Hash -eq $routesHash -and (Test-Path (Join-Path $routes 'patch.log'))) 'routes and history kept'
        if ($StartByTask) {
            Check (Wait-Until { (Get-Procs 'anyway-route' $engineDir).Count -eq 1 }) 'the task started exactly one engine'
        }
        $r = Invoke-Msi 'uninstall-after-beta6' @('/x', "`"$full7`"")
        Check ($r.Code -eq 0) "uninstall exit $($r.Code)"
        Test-Clean 'after beta.6 then removal'
        Check ((Test-Path (Join-Path $routes 'test-route.txt'))) 'routes kept'
        Remove-Item -LiteralPath $routes -Recurse -Force -ErrorAction SilentlyContinue
    }

    # ---- WebView2 inside an install --------------------------------------------------------------------------
    Section 'WebView2 inside an install: no connection does not fail the install'
    $r = Invoke-Msi 'install-no-internet' @('/i', "`"$full7`"", 'NOSTART=1', 'WEBVIEW2FORCE=1', 'WEBVIEW2URL=https://anyway-test.invalid/x.exe')
    Check ($r.Code -eq 0) "install with no connection to the fetch address: exit $($r.Code)"
    $log = Get-LogText $r
    Check ($log -match 'WebView2 Runtime NOT installed' -and $log -match 'Anyway is installed') 'the log says the runtime was not fetched and that Anyway is installed'
    Check ((Test-Path "$appDir\anyway-desktop.exe") -and (Test-Path "$engineDir\anyway-route.exe")) 'both features are installed all the same'
    $r = Invoke-Msi 'uninstall-no-internet' @('/x', "`"$full7`"")
    Test-Clean 'after the no-connection install'

    if ($StartByTask) {
        Section 'Install that starts the engine by its task (a user is signed in at the screen)'
        $r = Invoke-Msi 'install-start' @('/i', "`"$full7`"")
        Check ($r.Code -eq 0) "exit $($r.Code)"
        Check (Wait-Until { (Get-Procs 'anyway-route' $engineDir).Count -eq 1 } 30) 'the task started one engine'
        $first = (Get-Procs 'anyway-route' $engineDir)[0]
        $r = Invoke-Msi 'start-remove-app' @('/i', "`"$full7`"", 'REMOVE=App')
        Check ($r.Code -eq 0 -and (Get-Procs 'anyway-route' $engineDir).Count -eq 1 -and (Get-Procs 'anyway-route' $engineDir)[0].Id -eq $first.Id) 'removing the app left that engine running, the same process'
        $r = Invoke-Msi 'start-uninstall' @('/x', "`"$full7`"")
        Test-Clean 'after the started install'
    }
}
finally {
    # Whatever happened: our own MSIs out, our own stand-ins stopped, our own test folders gone.
    foreach ($m in 'full-0.1.0-beta.7.msi', 'full-0.1.0-beta.8.msi', 'full-0.1.0-beta.8b.msi', 'engine-0.1.0-beta.7.msi') {
        $p = Join-Path $WorkDir "out\$m"
        if ((Test-Path $p) -and @(Get-Products).Count) { Start-Process msiexec.exe -ArgumentList '/x', "`"$p`"", '/qn', '/norestart' -Wait | Out-Null }
    }
    if (@(Get-Products).Count -and $Beta6Msi) { Start-Process msiexec.exe -ArgumentList '/x', "`"$Beta6Msi`"", '/qn', '/norestart' -Wait | Out-Null }
    foreach ($d in $routes, $appRoaming, $appLocal, $engineLocal) { if (Test-Path $d) { Remove-Item -LiteralPath $d -Recurse -Force -ErrorAction SilentlyContinue } }
    Remove-ItemProperty 'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run' -Name 'AnywayTestAutostart' -ErrorAction SilentlyContinue
    # A file in use (the beta.6 repair) can leave a replace-at-restart entry for our own folder:
    # take out those pairs, so that no file of ours comes back at the next restart.
    $sm = 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager'
    $pend = @((Get-ItemProperty $sm -Name PendingFileRenameOperations -ErrorAction SilentlyContinue).PendingFileRenameOperations)
    if ($pend.Count -and ($pend -match 'Program Files\\Anyway')) {
        $keep = New-Object System.Collections.Generic.List[string]
        for ($i = 0; $i + 1 -lt $pend.Count; $i += 2) {
            if (($pend[$i] + $pend[$i + 1]) -notmatch 'Program Files\\Anyway') { $keep.Add($pend[$i]); $keep.Add($pend[$i + 1]) }
        }
        Write-Host "  note  removed $(($pend.Count - $keep.Count) / 2) replace-at-restart entries of ours"
        if ($keep.Count) { Set-ItemProperty $sm -Name PendingFileRenameOperations -Value $keep.ToArray() -Type MultiString }
        else { Remove-ItemProperty $sm -Name PendingFileRenameOperations }
    }
}

Section 'The computer afterwards'
& (Join-Path $here 'snapshot.ps1') -Out $after | Out-Null
$diff = @(Compare-Object (Get-Content $before) (Get-Content $after))
if ($diff.Count) { $diff | ForEach-Object { Write-Host "  differs: $($_.SideIndicator) $($_.InputObject)" } }
Check ($diff.Count -eq 0) 'before and after snapshots are equal'
if (-not $KeepWork -and -not $script:fail.Count) { Remove-Item -LiteralPath $WorkDir -Recurse -Force -ErrorAction SilentlyContinue }

Write-Host "`n$script:passed checks passed, $($script:fail.Count) failed"
if ($script:fail.Count) { $script:fail | ForEach-Object { Write-Host "  FAILED: $_" }; exit 1 }
