# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

<#
.SYNOPSIS
Builds the Anyway MSI with WiX Toolset 5 (anyway-route.wxs).

.DESCRIPTION
Needs the `wix` command (dotnet tool install --global wix --version 5.0.2) and its firewall,
util and UI extensions (wix extension add -g WixToolset.Firewall.wixext/5.0.2
WixToolset.Util.wixext/5.0.2 WixToolset.UI.wixext/5.0.2). release.yml installs the first two;
by hand, the same lines. The UI extension is needed only with -AppExe.

Without -AppExe the MSI is the engine alone, with no dialogs, as in the releases before the
app. With -AppExe (the full path of anyway-desktop.exe, the app's program) it has the features
App and Engine, both on by default, and the dialogs with Install and Customize.

-CardDir is for a sound-card driver folder (AnywayCard.inf, anywaycard.cat, AnywayCard.sys) and
is refused unless its catalog is signed by Microsoft: the driver is not (docs/packaging/windows.md,
"The sound card"), so today nothing passes it. The feature it adds is not shown and not on by
default.

An MSI version is three numbers, MAJOR.MINOR.BUILD (at most 255.255.65535), and Windows
Installer compares only those, so a SemVer pre-release is folded into BUILD, keeping the order
of releases: BUILD = PATCH * 1000 + 100 + N for alpha.N, 300 + N for beta.N, 500 + N for
rc.N, 900 for the release itself. 0.1.0-alpha.3 is 0.1.103; 0.1.0 is 0.1.900; 0.1.1-beta.2 is
0.1.1302. Any other pre-release part is refused.

.EXAMPLE
./packaging/windows/build-msi.ps1 -Version 0.1.0-alpha.3 -BinDir target/x86_64-pc-windows-msvc/release -DocDir . -Out out/anyway-route-0.1.0-alpha.3-x86_64-pc-windows-msvc.msi

.EXAMPLE
./packaging/windows/build-msi.ps1 -Version 0.1.0-beta.7 -BinDir target/x86_64-pc-windows-msvc/release -AppExe apps/desktop/target/release/anyway-desktop.exe -DocDir . -Out out/anyway-0.1.0-beta.7-x86_64-pc-windows-msvc.msi
#>
param(
    [Parameter(Mandatory = $true)][string]$Version,
    [Parameter(Mandatory = $true)][string]$BinDir,
    [Parameter(Mandatory = $true)][string]$DocDir,
    [Parameter(Mandatory = $true)][string]$Out,
    [string]$AppExe,
    [string]$AppNotices,
    [string]$CardDir,
    [string]$Wix = 'wix'
)

$ErrorActionPreference = 'Stop'

function ConvertTo-MsiVersion([string]$v) {
    if ($v -notmatch '^(\d+)\.(\d+)\.(\d+)(?:-(alpha|beta|rc)\.(\d+))?$') {
        throw "'$v' cannot be made an MSI version (want MAJOR.MINOR.PATCH, or with -alpha.N, -beta.N or -rc.N)"
    }
    $major = [int]$Matches[1]; $minor = [int]$Matches[2]; $patch = [int]$Matches[3]
    $rank = 900
    if ($Matches[4]) {
        $n = [int]$Matches[5]
        if ($n -gt 99) { throw "pre-release number $n is over 99" }
        $rank = @{ alpha = 100; beta = 300; rc = 500 }[$Matches[4]] + $n
    }
    if ($major -gt 255 -or $minor -gt 255 -or $patch -gt 64) { throw "'$v' is out of the MSI version's range" }
    return "$major.$minor.$($patch * 1000 + $rank)"
}

$msiVersion = ConvertTo-MsiVersion $Version
$scriptDir = $PSScriptRoot
$sources = @((Join-Path $scriptDir 'anyway-route.wxs'))
$exts = @('-ext', 'WixToolset.Firewall.wixext', '-ext', 'WixToolset.Util.wixext')
$defs = @('-d', "Version=$Version", '-d', "MsiVersion=$msiVersion",
    '-d', "BinDir=$((Resolve-Path $BinDir).Path)", '-d', "DocDir=$((Resolve-Path $DocDir).Path)",
    '-d', "ScriptDir=$scriptDir")
$extra = @()
if ($AppExe) {
    if (-not (Test-Path -LiteralPath $AppExe -PathType Leaf)) { throw "-AppExe $AppExe is not a file" }
    if ((Split-Path $AppExe -Leaf) -ne 'anyway-desktop.exe') { throw "-AppExe must be anyway-desktop.exe, not $(Split-Path $AppExe -Leaf)" }
    $sources += Join-Path $scriptDir 'anyway-ui.wxs'
    $exts += @('-ext', 'WixToolset.UI.wixext')
    $defs += @('-d', "AppExe=$((Resolve-Path $AppExe).Path)")
    # The app's own notices (scripts/third-party-notices.py --manifest-path apps/desktop/Cargo.toml
    # --package anyway-desktop --target x86_64-pc-windows-msvc): required, never the engine's file.
    if (-not $AppNotices) { throw '-AppExe needs -AppNotices: the notices of the app (scripts/third-party-notices.py --manifest-path apps/desktop/Cargo.toml --package anyway-desktop)' }
    if (-not (Test-Path -LiteralPath $AppNotices -PathType Leaf) -or (Get-Item -LiteralPath $AppNotices).Length -eq 0) { throw "-AppNotices $AppNotices is not a file, or is empty" }
    $defs += @('-d', "AppNotices=$((Resolve-Path $AppNotices).Path)")
    $extra += @('-loc', (Join-Path $scriptDir 'anyway-en-us.wxl'))
}
if ($CardDir) {
    if (-not $AppExe) { throw '-CardDir needs -AppExe: the sound card is a feature of the full installer' }
    foreach ($f in 'AnywayCard.inf', 'anywaycard.cat', 'AnywayCard.sys') {
        if (-not (Test-Path -LiteralPath (Join-Path $CardDir $f))) { throw "$CardDir has no $f" }
    }
    # Never ship an unsigned driver, and never switch on test signing: a catalog that Microsoft
    # has not signed stops the build here.
    $sig = Get-AuthenticodeSignature -LiteralPath (Join-Path $CardDir 'anywaycard.cat')
    if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch 'Microsoft Windows Hardware Compatibility Publisher') {
        throw "the sound card's catalog is not signed by Microsoft ($($sig.Status)): the card is not put in the installer"
    }
    $defs += @('-d', 'WithCard=1', '-d', "CardDir=$((Resolve-Path $CardDir).Path)")
}
Write-Host "Anyway $Version as MSI version $msiVersion ($(if ($AppExe) { 'with the app' } else { 'engine only' }))"
& $Wix build @sources -arch x64 @exts @defs @extra -o $Out
if ($LASTEXITCODE -ne 0) { throw "wix build failed ($LASTEXITCODE)" }
Write-Host "Built $Out"
