# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

<#
.SYNOPSIS
The real app on the real engine, on a throwaway Windows runner with a desktop. For
.github/workflows/msi-features-try.yml; not for a computer in use.

.DESCRIPTION
Engine on loopback only (--interface 127.0.0.1 --card null --ptp never, no announce, SAP discovery:
no PTP, nothing leaves the machine). Dark mode on. Steps, each with a picture: engine up and app
started (it finds the engine by itself); engine stopped; engine back. Then: is a toast sent
(PushNotification log and wpndatabase.db), and the tray's overflow opened by UI Automation.
#>
param(
    [Parameter(Mandatory = $true)][string]$App,
    [Parameter(Mandatory = $true)][string]$Engine,
    [Parameter(Mandatory = $true)][string]$Shots
)
$ErrorActionPreference = 'Continue'
New-Item -ItemType Directory -Force -Path $Shots | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, UIAutomationClient, UIAutomationTypes

function Save-Shot([string]$name) {
    $b = [System.Windows.Forms.SystemInformation]::VirtualScreen
    $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($b.X, $b.Y, 0, 0, $bmp.Size)
    $bmp.Save((Join-Path $Shots "$name.png"), [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
    Write-Host "picture $name.png ($($b.Width) x $($b.Height))"
}
function Show-App([string]$what) {
    Write-Host "--- $what"
    foreach ($p in @(Get-Process -Name anyway-desktop -ErrorAction SilentlyContinue)) {
        Write-Host "  app pid $($p.Id) responding=$($p.Responding) title='$($p.MainWindowTitle)'"
    }
    Write-Host "  msedgewebview2 processes: $(@(Get-Process -Name msedgewebview2 -ErrorAction SilentlyContinue).Count)"
}
function Wait-Port([int]$port, [int]$seconds) {
    for ($i = 0; $i -lt $seconds; $i++) {
        if (Get-NetTCPConnection -State Listen -LocalPort $port -ErrorAction SilentlyContinue) { return $true }
        Start-Sleep -Seconds 1
    }
    return $false
}
$state = Join-Path $env:RUNNER_TEMP 'real-engine-state'
New-Item -ItemType Directory -Force -Path $state | Out-Null
$log = Join-Path $env:RUNNER_TEMP 'real-engine.log'
function Start-Engine {
    $a = @('run', '--interface', '127.0.0.1', '--no-announce', '--discovery', 'sap', '--card', 'null', '--ptp', 'never', '--state-dir', $state)
    $p = Start-Process -FilePath $Engine -ArgumentList $a -PassThru -WindowStyle Hidden -RedirectStandardOutput $log -RedirectStandardError "$log.err"
    $up = Wait-Port 65000 40
    Write-Host "engine pid $($p.Id): AES70 port 65000 listening=$up; page port 8080 listening=$(Wait-Port 8080 10)"
    return $p
}

# dark mode, and the notification log on
$pers = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
New-Item -Path $pers -Force | Out-Null
Set-ItemProperty $pers -Name AppsUseLightTheme -Value 0 -Type DWord
Set-ItemProperty $pers -Name SystemUsesLightTheme -Value 0 -Type DWord
Write-Host "dark mode set (apps and system)"
& wevtutil sl 'Microsoft-Windows-PushNotification-Platform/Operational' /e:true 2>&1 | Write-Host
$t0 = Get-Date
Start-Sleep -Seconds 3
Save-Shot 'real-0-desktop'

$eng = Start-Engine
Get-Content $log -ErrorAction SilentlyContinue | Select-Object -First 15 | ForEach-Object { Write-Host "  engine: $_" }

$appProc = Start-Process -FilePath $App -ArgumentList '--engine', '127.0.0.1' -PassThru
Start-Sleep -Seconds 20
Show-App 'engine up, app started with --engine 127.0.0.1'
Save-Shot 'real-1-engine-up'

# tray overflow by UI Automation
try {
    $root = [System.Windows.Automation.AutomationElement]::RootElement
    $tb = $root.FindFirst('Children', (New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ClassNameProperty, 'Shell_TrayWnd')))
    if ($tb) {
        $btns = $tb.FindAll('Descendants', (New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)))
        Write-Host "taskbar buttons: $(($btns | ForEach-Object { $_.Current.Name }) -join ' | ')"
        $chev = $btns | Where-Object { $_.Current.Name -match 'hidden icons|Notification Chevron' } | Select-Object -First 1
        if ($chev) {
            $chev.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
            Start-Sleep -Seconds 2
            Save-Shot 'real-2-tray-overflow'
            $all = $root.FindAll('Descendants', (New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)))
            Write-Host "buttons with Anyway in the name: $(($all | Where-Object { $_.Current.Name -match 'Anyway' } | ForEach-Object { $_.Current.Name }) -join ' | ')"
            [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
        } else { Write-Host 'no overflow chevron found' }
    } else { Write-Host 'no taskbar found' }
} catch { Write-Host "tray step failed: $($_.Exception.Message)" }

# engine stops
Stop-Process -Id $eng.Id -Force
Start-Sleep -Seconds 12
Show-App 'engine stopped, 12 s later'
Save-Shot 'real-3-engine-stopped-12s'
Start-Sleep -Seconds 30
Show-App 'engine stopped, 42 s later'
Save-Shot 'real-4-engine-stopped-42s'

# engine returns
$eng = Start-Engine
Start-Sleep -Seconds 20
Show-App 'engine back, 20 s later'
Save-Shot 'real-5-engine-back'

# toast evidence
Write-Host '--- PushNotification-Platform log since start'
Get-WinEvent -FilterHashtable @{ LogName = 'Microsoft-Windows-PushNotification-Platform/Operational'; StartTime = $t0 } -ErrorAction SilentlyContinue |
    ForEach-Object { Write-Host "  $($_.TimeCreated.ToString('HH:mm:ss')) id $($_.Id): $(($_.Message -split "`n")[0])" }
Write-Host '--- wpndatabase.db'
$db = Join-Path $env:LOCALAPPDATA 'Microsoft\Windows\Notifications\wpndatabase.db'
if (Test-Path $db) {
    $copy = Join-Path $env:RUNNER_TEMP 'wpn'
    New-Item -ItemType Directory -Force -Path $copy | Out-Null
    Get-ChildItem "$db*" | ForEach-Object { Copy-Item $_.FullName $copy -ErrorAction SilentlyContinue }
    $py = @"
import sqlite3,sys
c=sqlite3.connect(sys.argv[1])
for t in ('Notification','NotificationHandler'):
    try:
        cur=c.execute('select * from '+t); cols=[d[0] for d in cur.description]
        rows=cur.fetchall(); print(t,len(rows),'rows')
        for r in rows[:20]:
            d=dict(zip(cols,r))
            for k in ('Payload','PrimaryId','HandlerType','ArrivalTime'):
                if k in d: print('  ',k,'=',str(d[k])[:300])
    except Exception as e: print(t,'error',e)
"@
    Set-Content (Join-Path $copy 'q.py') $py
    python -I (Join-Path $copy 'q.py') (Join-Path $copy 'wpndatabase.db') 2>&1 | ForEach-Object { Write-Host "  $_" }
} else { Write-Host "  no database at $db" }

foreach ($id in @($appProc.Id, $eng.Id)) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
Get-Content "$log.err" -ErrorAction SilentlyContinue | Select-Object -Last 10 | ForEach-Object { Write-Host "  engine err: $_" }
