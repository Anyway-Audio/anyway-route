# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

<#
.SYNOPSIS
Builds the Anyway Route MSI with WiX Toolset 5 (anyway-route.wxs).

.DESCRIPTION
Needs the `wix` command (dotnet tool install --global wix --version 5.0.2) and its firewall
and util extensions (wix extension add -g WixToolset.Firewall.wixext/5.0.2
WixToolset.Util.wixext/5.0.2). release.yml installs them; by hand, the same two lines.

An MSI version is three numbers, MAJOR.MINOR.BUILD (at most 255.255.65535), and Windows
Installer compares only those, so a SemVer pre-release is folded into BUILD, keeping the order
of releases: BUILD = PATCH * 1000 + 100 + N for alpha.N, 300 + N for beta.N, 500 + N for
rc.N, 900 for the release itself. 0.1.0-alpha.3 is 0.1.103; 0.1.0 is 0.1.900; 0.1.1-beta.2 is
0.1.1302. Any other pre-release part is refused.

.EXAMPLE
./packaging/windows/build-msi.ps1 -Version 0.1.0-alpha.3 -BinDir target/x86_64-pc-windows-msvc/release -DocDir . -Out out/anyway-route-0.1.0-alpha.3-x86_64-pc-windows-msvc.msi
#>
param(
    [Parameter(Mandatory = $true)][string]$Version,
    [Parameter(Mandatory = $true)][string]$BinDir,
    [Parameter(Mandatory = $true)][string]$DocDir,
    [Parameter(Mandatory = $true)][string]$Out,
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
Write-Host "Anyway Route $Version as MSI version $msiVersion"
& $Wix build (Join-Path $scriptDir 'anyway-route.wxs') -arch x64 `
    -ext WixToolset.Firewall.wixext -ext WixToolset.Util.wixext `
    -d "Version=$Version" -d "MsiVersion=$msiVersion" `
    -d "BinDir=$((Resolve-Path $BinDir).Path)" -d "DocDir=$((Resolve-Path $DocDir).Path)" `
    -d "ScriptDir=$scriptDir" -o $Out
if ($LASTEXITCODE -ne 0) { throw "wix build failed ($LASTEXITCODE)" }
Write-Host "Built $Out"
