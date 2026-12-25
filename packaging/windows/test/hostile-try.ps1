# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

<#
.SYNOPSIS
Try only (branch try/desktop-win2): the real app, on a throwaway Windows runner with a desktop.
-Part lives: real engine on loopback; the page's web process ended (renderer, then browser); a second
start. -Part hostile: an engine's page that does its worst (hostile-server.py on 8080, the real engine
beside it on loopback, its own page port taken); the page's port stopped while the engine lives.
The app runs inside a job object with a memory limit.
#>
param(
    [Parameter(Mandatory = $true)][ValidateSet('lives', 'hostile')][string]$Part,
    [Parameter(Mandatory = $true)][string]$App,
    [Parameter(Mandatory = $true)][string]$Engine,
    [Parameter(Mandatory = $true)][string]$Shots,
    [int]$LimitMB = 1500
)
$ErrorActionPreference = 'Continue'
New-Item -ItemType Directory -Force -Path $Shots | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, UIAutomationClient, UIAutomationTypes
Add-Type -Language CSharp -TypeDefinition @'
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class W {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  public static string[] Windows(uint pid) {
    var l = new List<string>();
    EnumWindows((h, _) => { uint p; GetWindowThreadProcessId(h, out p); if (p == pid) {
      var t = new StringBuilder(256); var c = new StringBuilder(256); GetWindowText(h, t, 256); GetClassName(h, c, 256);
      l.Add(h.ToInt64() + "|" + c + "|" + t + "|visible=" + IsWindowVisible(h) + "|iconic=" + IsIconic(h)); } return true; }, IntPtr.Zero);
    return l.ToArray();
  }
  public static void Click(int x, int y) { SetCursorPos(x, y); System.Threading.Thread.Sleep(150); mouse_event(2, 0, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(80); mouse_event(4, 0, 0, 0, UIntPtr.Zero); }
}
public static class J {
  [StructLayout(LayoutKind.Sequential)] struct BASIC { public long a, b; public uint Flags; public UIntPtr c, d; public uint e; public UIntPtr f; public uint g, h; }
  [StructLayout(LayoutKind.Sequential)] struct IO { public ulong a, b, c, d, e, f; }
  [StructLayout(LayoutKind.Sequential)] struct EXT { public BASIC Basic; public IO Io; public UIntPtr Process, Job, PeakP, PeakJ; }
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern IntPtr CreateJobObject(IntPtr a, string n);
  [DllImport("kernel32.dll")] static extern bool SetInformationJobObject(IntPtr j, int c, ref EXT i, int n);
  [DllImport("kernel32.dll")] static extern bool AssignProcessToJobObject(IntPtr j, IntPtr p);
  // Every process of the job together may use `bytes` at most; one that asks for more is refused.
  public static string Limit(IntPtr process, ulong bytes) {
    var job = CreateJobObject(IntPtr.Zero, null);
    var e = new EXT(); e.Basic.Flags = 0x200; e.Job = new UIntPtr(bytes);
    if (!SetInformationJobObject(job, 9, ref e, System.Runtime.InteropServices.Marshal.SizeOf(typeof(EXT)))) return "limit not set: " + Marshal.GetLastWin32Error();
    if (!AssignProcessToJobObject(job, process)) return "not in the job: " + Marshal.GetLastWin32Error();
    return "in a job limited to " + (bytes >> 20) + " MB";
  }
}
'@

function Save-Shot([string]$name) {
    $b = [System.Windows.Forms.SystemInformation]::VirtualScreen
    $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($b.X, $b.Y, 0, 0, $bmp.Size)
    $bmp.Save((Join-Path $Shots "$name.png"), [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
    Write-Host "picture $name.png"
}
function Wait-Port([int]$port, [int]$seconds) {
    for ($i = 0; $i -lt $seconds; $i++) {
        if (Get-NetTCPConnection -State Listen -LocalPort $port -ErrorAction SilentlyContinue) { return $true }
        Start-Sleep -Seconds 1
    }
    return $false
}
function Wins($p) { if ($p -and -not $p.HasExited) { [W]::Windows([uint32]$p.Id) } else { @() } }
function Show-Wins([string]$what, $p) {
    Write-Host "--- $what"
    $w = @(Wins $p)
    Write-Host "  windows of the app: $($w.Count)"
    foreach ($x in $w) { Write-Host "    $x" }
    Write-Host "  app alive: $(-not $p.HasExited)"
}
function Starts {
    # Programs started since the last call, by anything, from the process-start events.
    $e = @(Get-Event -SourceIdentifier ps -ErrorAction SilentlyContinue)
    $e | ForEach-Object { $n = $_.SourceEventArgs.NewEvent; [pscustomobject]@{ Name = $n.ProcessName; Pid = $n.ProcessID; Parent = $n.ParentProcessID } }
    $e | Remove-Event -ErrorAction SilentlyContinue
}
function Mem($p) {
    $app = [math]::Round((Get-Process -Id $p.Id -ErrorAction SilentlyContinue).WorkingSet64 / 1MB)
    $wv = [math]::Round((@(Get-Process -Name msedgewebview2 -ErrorAction SilentlyContinue) | Measure-Object WorkingSet64 -Sum).Sum / 1MB)
    return @($app, $wv)
}
function Watch-Mem($p, [int]$seconds) {
    # The app's own working set and all web view processes together, every 250 ms.
    $max = @(0, 0); $first = $null; $last = $null
    $end = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $end -and -not $p.HasExited) {
        $m = Mem $p
        if ($null -eq $first) { $first = $m }
        $last = $m
        if ($m[0] -gt $max[0]) { $max[0] = $m[0] }
        if ($m[1] -gt $max[1]) { $max[1] = $m[1] }
        Start-Sleep -Milliseconds 250
    }
    Write-Host "  memory (MB): app start $($first[0]) max $($max[0]) end $($last[0]); web view processes start $($first[1]) max $($max[1]) end $($last[1])"
}
function Start-App([string[]]$more = @('--engine', '127.0.0.1')) {
    $p = Start-Process -FilePath $App -ArgumentList $more -PassThru
    if ($Part -eq 'hostile') { Write-Host "  app pid $($p.Id): $([J]::Limit($p.Handle, [uint64]$LimitMB * 1MB))" }
    return $p
}
function Stop-App($p) {
    if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
    $p.WaitForExit(8000) | Out-Null
    Start-Sleep -Seconds 2
}
function Focus($p) { $h = (Get-Process -Id $p.Id).MainWindowHandle; if ($h -ne 0) { [void][W]::SetForegroundWindow($h) }; return $h }

try { Register-CimIndicationEvent -ClassName Win32_ProcessStartTrace -SourceIdentifier ps | Out-Null } catch { Write-Host "no process-start events: $($_.Exception.Message)" }
$pers = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
New-Item -Path $pers -Force | Out-Null
Set-ItemProperty $pers -Name AppsUseLightTheme -Value 0 -Type DWord
Set-ItemProperty $pers -Name SystemUsesLightTheme -Value 0 -Type DWord
$state = Join-Path $env:RUNNER_TEMP "engine-state-$Part"
New-Item -ItemType Directory -Force -Path $state | Out-Null
$elog = Join-Path $env:RUNNER_TEMP "engine-$Part.log"
function Start-Engine {
    $a = @('run', '--interface', '127.0.0.1', '--no-announce', '--discovery', 'sap', '--card', 'null', '--ptp', 'never', '--state-dir', $state)
    $p = Start-Process -FilePath $Engine -ArgumentList $a -PassThru -WindowStyle Hidden -RedirectStandardOutput $elog -RedirectStandardError "$elog.err"
    Write-Host "engine pid $($p.Id): 65000 listening=$(Wait-Port 65000 40) 8080 listening=$(Wait-Port 8080 8)"
    return $p
}
$wvProcs = { Get-CimInstance Win32_Process -Filter "Name = 'msedgewebview2.exe'" -ErrorAction SilentlyContinue | Where-Object { $_.CommandLine -match 'audio\.anyway\.desktop' } }

if ($Part -eq 'lives') {
    $eng = Start-Engine
    $app = Start-App
    Start-Sleep -Seconds 20
    Show-Wins 'engine up, app started' $app
    Save-Shot 'w2-1-up'

    Write-Host '=== the page''s web process ended: the renderer'
    $r = @(& $wvProcs | Where-Object { $_.CommandLine -match '--type=renderer' })
    Write-Host "  renderers of the app: $($r.Count): $(($r | ForEach-Object { $_.ProcessId }) -join ',')"
    foreach ($x in $r) { Stop-Process -Id $x.ProcessId -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Seconds 2
    Show-Wins 'renderer ended, 2 s later' $app
    Save-Shot 'w2-2-renderer-ended'
    Start-Sleep -Seconds 12
    Show-Wins 'renderer ended, 14 s later' $app
    Save-Shot 'w2-3-renderer-again'
    Write-Host "  renderers now: $(@(& $wvProcs | Where-Object { $_.CommandLine -match '--type=renderer' }).Count)"

    Write-Host '=== the web engine''s browser process ended'
    $b = @(& $wvProcs | Where-Object { $_.CommandLine -notmatch '--type=' })
    Write-Host "  browser processes of the app: $($b.Count): $(($b | ForEach-Object { $_.ProcessId }) -join ',')"
    $old = @(Wins $app)
    foreach ($x in $b) { Stop-Process -Id $x.ProcessId -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Seconds 3
    Show-Wins 'browser process ended, 3 s later' $app
    Save-Shot 'w2-4-browser-ended'
    Start-Sleep -Seconds 20
    Show-Wins 'browser process ended, 23 s later' $app
    Save-Shot 'w2-5-browser-again'
    Write-Host "  window before: $(($old | ForEach-Object { ($_ -split '\|')[0] }) -join ','); after: $(@(Wins $app | ForEach-Object { ($_ -split '\|')[0] }) -join ',')"

    Write-Host '=== a second start'
    $h = (Get-Process -Id $app.Id).MainWindowHandle
    Write-Host "  first window handle $h"
    if ($h -ne 0) { [void][W]::ShowWindow($h, 6) }
    Start-Sleep -Seconds 2
    Write-Host "  first window minimized: $([W]::IsIconic($h))"
    Save-Shot 'w2-6-minimized'
    $second = Start-Process -FilePath $App -ArgumentList '--engine', '127.0.0.1' -PassThru
    $second.WaitForExit(15000) | Out-Null
    Start-Sleep -Seconds 2
    Write-Host "  second start ended: $($second.HasExited)$(if ($second.HasExited) { ' code ' + $second.ExitCode })"
    Write-Host "  anyway-desktop processes: $(@(Get-Process -Name anyway-desktop -ErrorAction SilentlyContinue).Count)"
    Write-Host "  first window minimized now: $([W]::IsIconic($h)); visible: $([W]::IsWindowVisible($h))"
    $fg = [W]::GetForegroundWindow(); $fp = [uint32]0; [void][W]::GetWindowThreadProcessId($fg, [ref]$fp)
    Write-Host "  foreground window belongs to pid $fp (the app is $($app.Id))"
    Save-Shot 'w2-7-second-start'
    Stop-App $app
    Stop-Process -Id $eng.Id -Force -ErrorAction SilentlyContinue
    Get-Content "$elog.err" -ErrorAction SilentlyContinue | Select-Object -Last 5 | ForEach-Object { Write-Host "  engine err: $_" }
    exit 0
}

# ---- hostile ----
$site = Join-Path $env:RUNNER_TEMP 'hostile'
New-Item -ItemType Directory -Force -Path $site | Out-Null
$scene = Join-Path $site 'scene.txt'
$slog = Join-Path $site 'server.log'
$server = Start-Process python -ArgumentList '-I', (Join-Path $PSScriptRoot 'hostile-server.py'), $scene, $slog -PassThru -WindowStyle Hidden
for ($i = 0; $i -lt 20 -and -not (Select-String -Path $slog -Pattern 'ready' -Quiet -ErrorAction SilentlyContinue); $i++) { Start-Sleep -Milliseconds 500 }
Write-Host "stand-in server pid $($server.Id): 8080 $(Wait-Port 8080 5), 8081 $(Wait-Port 8081 5)"
$eng = Start-Engine   # its own page port 8080 is taken by the stand-in: it goes on without a page
Get-Content $elog -ErrorAction SilentlyContinue | Select-String 'web' | Select-Object -First 4 | ForEach-Object { Write-Host "  engine: $_" }
$suspect = '^(powershell|pwsh|cmd|conhost|wscript|cscript|mshta|rundll32)$'

function Scene([string]$name, [int]$seconds, [scriptblock]$during = $null) {
    Write-Host "=== scene $name"
    Set-Content $scene $name
    Clear-Content $slog -ErrorAction SilentlyContinue
    [void](Starts)
    $app = Start-App
    for ($i = 0; $i -lt 40 -and -not (Select-String -Path $slog -Pattern 'engine GET /$|engine GET / ' -Quiet -ErrorAction SilentlyContinue); $i++) { Start-Sleep -Milliseconds 500 }
    Write-Host "  the page was asked for: $(Select-String -Path $slog -Pattern 'engine GET /$|engine GET / ' -Quiet -ErrorAction SilentlyContinue)"
    Start-Sleep -Seconds 3
    if ($during) { & $during $app }
    Watch-Mem $app $seconds
    Show-Wins "after $name" $app
    $heard = @(Get-Content $slog -ErrorAction SilentlyContinue | Where-Object { $_ -match 'report|other GET|POST' })
    Write-Host "  heard by the page's server: $(($heard | ForEach-Object { ($_ -split ' ', 2)[1] } | Select-Object -Unique | Select-Object -First 8) -join ' ; ')"
    $s = @(Starts)
    $bad = @($s | Where-Object { $_.Name -replace '\.exe$', '' -match $suspect })
    Write-Host "  programs started meanwhile: $((($s | ForEach-Object { $_.Name }) | Group-Object | ForEach-Object { "$($_.Name) x$($_.Count)" }) -join ', ')"
    Write-Host "  shells among them: $(if ($bad) { ($bad | ForEach-Object { "$($_.Name) (parent $($_.Parent))" }) -join ', ' } else { 'none' }) (the app is $($app.Id))"
    Save-Shot "w2-h-$name"
    $alive = -not $app.HasExited
    Stop-App $app
    return $alive
}

[void](Scene 'quiet' 5)
[void](Scene 'nav' 8)
[void](Scene 'frame' 6)
[void](Scene 'close' 6)
[void](Scene 'alert' 8)
[void](Scene 'print' 8)
[void](Scene 'post' 12)
[void](Scene 'requests' 12)
[void](Scene 'long' 10)
[void](Scene 'titles' 10)

# a link that leads elsewhere: asked, with the whole address; No, then Yes
[void](Scene 'link' 1 {
    param($app)
    $h = Focus $app
    $r = New-Object W+RECT
    [void][W]::GetWindowRect($h, [ref]$r)
    $x = [int](($r.L + $r.R) / 2); $y = [int](($r.T + $r.B) / 2) + 40
    Write-Host "  window $($r.L),$($r.T) - $($r.R),$($r.B); clicking at $x,$y"
    foreach ($answer in @('n', 'y')) {
        [void](Starts)
        [W]::Click($x, $y)
        Start-Sleep -Seconds 3
        $dlg = @(Wins $app | Where-Object { $_ -match '\|#32770\|' })
        Write-Host "  dialogs after the click: $($dlg.Count): $($dlg -join ' ; ')"
        try {
            $root = [System.Windows.Automation.AutomationElement]::RootElement
            $c = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ClassNameProperty, '#32770')
            $d = $root.FindFirst('Children', $c)
            if ($d) {
                $t = $d.FindAll('Descendants', [System.Windows.Automation.Condition]::TrueCondition) | ForEach-Object { $_.Current.Name } | Where-Object { $_ }
                Write-Host "  dialog text: $($t -join ' | ')"
            }
        } catch { Write-Host "  could not read the dialog: $($_.Exception.Message)" }
        Save-Shot "w2-h-link-asked-$answer"
        [System.Windows.Forms.SendKeys]::SendWait($answer)
        Start-Sleep -Seconds 4
        $st = @(Starts)
        Write-Host "  answered '$answer'; programs started: $((($st | ForEach-Object { $_.Name }) | Group-Object | ForEach-Object { "$($_.Name) x$($_.Count)" }) -join ', ')"
        Write-Host "  shells among them: $(if (@($st | Where-Object { $_.Name -replace '\.exe$', '' -match $suspect })) { 'SOME: ' + (($st | Where-Object { $_.Name -replace '\.exe$', '' -match $suspect } | ForEach-Object { $_.Name }) -join ', ') } else { 'none' })"
        Save-Shot "w2-h-link-answered-$answer"
        Get-Process -Name msedge -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowTitle } | ForEach-Object { Write-Host "  browser window: $($_.MainWindowTitle)" }
    }
    foreach ($e in @(Get-Process -Name msedge -ErrorAction SilentlyContinue)) { Stop-Process -Id $e.Id -Force -ErrorAction SilentlyContinue }
})

# the page's port stopped while the engine lives
Write-Host '=== the page''s port stopped while the engine lives'
Set-Content $scene 'quiet'
$app = Start-App
Start-Sleep -Seconds 15
Show-Wins 'engine lives, page served' $app
Save-Shot 'w2-p-1-page'
Stop-Process -Id $server.Id -Force
Start-Sleep -Seconds 1
Write-Host "  8080 listening after the server stopped: $([bool](Get-NetTCPConnection -State Listen -LocalPort 8080 -ErrorAction SilentlyContinue)); engine 65000: $([bool](Get-NetTCPConnection -State Listen -LocalPort 65000 -ErrorAction SilentlyContinue))"
$h = Focus $app
[System.Windows.Forms.SendKeys]::SendWait('^r')
Start-Sleep -Seconds 4
Show-Wins 'port stopped, reloaded, 4 s' $app
Save-Shot 'w2-p-2-reloaded'
Start-Sleep -Seconds 30
Show-Wins 'port stopped, 34 s' $app
Save-Shot 'w2-p-3-later'
Stop-App $app
Stop-Process -Id $eng.Id -Force -ErrorAction SilentlyContinue
exit 0
