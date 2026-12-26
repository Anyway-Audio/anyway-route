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
    [Parameter(Mandatory = $true)][string]$AppExe,
    [Parameter(Mandatory = $true)][string]$EngineExe,
    [Parameter(Mandatory = $true)][string]$Shots,
    [int]$LimitMB = 3000,
    [string]$FakeExe = ''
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
  [DllImport("user32.dll")] static extern IntPtr GetMenu(IntPtr h);
  [DllImport("user32.dll")] static extern int GetMenuItemCount(IntPtr m);
  [DllImport("user32.dll")] static extern IntPtr GetSubMenu(IntPtr m, int i);
  [DllImport("user32.dll")] static extern uint GetMenuItemID(IntPtr m, int i);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetMenuString(IntPtr m, uint pos, StringBuilder s, int n, uint flags);
  [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
  // The window's menu bar as text lines "top > item (id)"; and a WM_COMMAND for the item whose text starts with `start`.
  public static string[] MenuLines(IntPtr h) {
    var l = new List<string>(); var bar = GetMenu(h); if (bar == IntPtr.Zero) return l.ToArray();
    for (int i = 0; i < GetMenuItemCount(bar); i++) { var t = new StringBuilder(256); GetMenuString(bar, (uint)i, t, 256, 0x400);
      var sub = GetSubMenu(bar, i); if (sub == IntPtr.Zero) { l.Add(t + " (" + GetMenuItemID(bar, i) + ")"); continue; }
      for (int j = 0; j < GetMenuItemCount(sub); j++) { var u = new StringBuilder(256); GetMenuString(sub, (uint)j, u, 256, 0x400); l.Add(t + " > " + u + " (" + GetMenuItemID(sub, j) + ")"); } }
    return l.ToArray();
  }
  public static bool MenuCommand(IntPtr h, string start) {
    var bar = GetMenu(h); if (bar == IntPtr.Zero) return false;
    for (int i = 0; i < GetMenuItemCount(bar); i++) { var sub = GetSubMenu(bar, i); if (sub == IntPtr.Zero) continue;
      for (int j = 0; j < GetMenuItemCount(sub); j++) { var u = new StringBuilder(256); GetMenuString(sub, (uint)j, u, 256, 0x400);
        if (u.ToString().Replace("&", "").StartsWith(start)) { return PostMessage(h, 0x111, (IntPtr)GetMenuItemID(sub, j), IntPtr.Zero); } } }
    return false;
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
  // Each process of the job may commit `bytes` at most; one that asks for more is refused.
  public static string Limit(IntPtr process, ulong bytes) {
    var job = CreateJobObject(IntPtr.Zero, null);
    var e = new EXT(); e.Basic.Flags = 0x100; e.Process = new UIntPtr(bytes);
    if (!SetInformationJobObject(job, 9, ref e, System.Runtime.InteropServices.Marshal.SizeOf(typeof(EXT)))) return "limit not set: " + Marshal.GetLastWin32Error();
    if (!AssignProcessToJobObject(job, process)) return "not in the job: " + Marshal.GetLastWin32Error();
    return "in a job, each process limited to " + (bytes >> 20) + " MB";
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
$script:LimitNow = $LimitMB
$script:fails = [System.Collections.Generic.List[string]]::new()
function Expect([bool]$ok, [string]$what) { if ($ok) { Write-Host "  PASS  $what" } else { Write-Host "  FAIL  $what"; $script:fails.Add($what) } }
function Wait-Port([int]$port, [int]$seconds, [string]$address = '') {
    for ($i = 0; $i -lt $seconds; $i++) {
        if (@(Get-NetTCPConnection -State Listen -LocalPort $port -ErrorAction SilentlyContinue | Where-Object { -not $address -or $_.LocalAddress -eq $address }).Count) { return $true }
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
$script:parents = @{}
function Starts {
    # Programs started since the last call, by anything: name, pid, parent and parent's name.
    $e = @(Get-Event -SourceIdentifier ps -ErrorAction SilentlyContinue)
    foreach ($x in $e) { $n = $x.SourceEventArgs.NewEvent; $script:parents[[int]$n.ProcessID] = [int]$n.ParentProcessID }
    $e | ForEach-Object { $n = $_.SourceEventArgs.NewEvent; [pscustomobject]@{ Name = $n.ProcessName; Pid = [int]$n.ProcessID; Parent = [int]$n.ParentProcessID } }
    $e | Remove-Event -ErrorAction SilentlyContinue
}
function In-Tree([int]$id, [int]$root) {
    # Whether process $id descends from $root (events seen, then the system's list).
    for ($i = 0; $i -lt 12 -and $id; $i++) {
        if ($id -eq $root) { return $true }
        $up = $script:parents[$id]
        if (-not $up) { $up = (Get-CimInstance Win32_Process -Filter "ProcessId = $id" -ErrorAction SilentlyContinue).ParentProcessId }
        $id = [int]$up
    }
    return $false
}
function Window-Text($p) {
    # What the app's window shows, as the accessibility tree gives it (a few names).
    try {
        $h = (Get-Process -Id $p.Id -ErrorAction Stop).MainWindowHandle
        if ($h -eq 0) { return '(no window)' }
        $el = [System.Windows.Automation.AutomationElement]::FromHandle($h)
        $names = $el.FindAll('Descendants', [System.Windows.Automation.Condition]::TrueCondition) | ForEach-Object { $_.Current.Name } | Where-Object { $_ -and $_.Length -lt 200 } | Select-Object -Unique -First 14
        return ($names -join ' | ')
    } catch { return "(not readable: $($_.Exception.Message))" }
}
function Shown($p) { @(Wins $p | Where-Object { $_ -match '\|Tauri Window\|' -and $_ -match 'visible=True' }) }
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
$script:UseExe = $AppExe
function Start-App([string[]]$more = @('--engine', '127.0.0.1'), [switch]$NoJob) {
    if ($script:UseExe -ne $AppExe) { $p = Start-Process -FilePath $script:UseExe -PassThru }
    else { $p = Start-Process -FilePath $script:UseExe -ArgumentList $more -PassThru }
    if ($Part -eq 'hostile' -and -not $NoJob) { Write-Host "  app pid $($p.Id): $([J]::Limit($p.Handle, [uint64]$script:LimitNow * 1MB))" }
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
function Start-Engine([string]$address = '127.0.0.1') {
    $a = @('run', '--interface', $address, '--no-announce', '--discovery', 'sap', '--card', 'null', '--ptp', 'never', '--state-dir', $state)
    $p = Start-Process -FilePath $EngineExe -ArgumentList $a -PassThru -WindowStyle Hidden -RedirectStandardOutput $elog -RedirectStandardError "$elog.err"
    Write-Host "engine pid $($p.Id) on $address`: 65000 listening=$(Wait-Port 65000 40 $address) 8080 listening=$(Wait-Port 8080 8 $address)"
    return $p
}
$wvProcs = { Get-CimInstance Win32_Process -Filter "Name = 'msedgewebview2.exe'" -ErrorAction SilentlyContinue | Where-Object { $_.CommandLine -match 'audio\.anyway\.desktop' } }

function Reset-App([string]$why) {
    # Whatever is left of an earlier start (a program of this job's own), and what the app kept: a clean start.
    $left = @(Get-CimInstance Win32_Process -Filter "Name = 'anyway-desktop.exe'" -ErrorAction SilentlyContinue)
    Write-Host "  [$why] anyway-desktop processes already there: $($left.Count) $(($left | ForEach-Object { "pid $($_.ProcessId) parent $($_.ParentProcessId) since $($_.CreationDate.ToString('HH:mm:ss'))" }) -join '; ')"
    foreach ($x in $left) { Stop-Process -Id $x.ProcessId -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Seconds 2
    foreach ($x in @(& $wvProcs)) { Stop-Process -Id $x.ProcessId -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Seconds 3
    foreach ($d in @((Join-Path $env:APPDATA 'audio.anyway.desktop'), (Join-Path $env:LOCALAPPDATA 'audio.anyway.desktop'))) { if (Test-Path $d) { Remove-Item -LiteralPath $d -Recurse -Force -ErrorAction SilentlyContinue } }
}
function Quit-App($p) {
    $h = (Get-Process -Id $p.Id -ErrorAction SilentlyContinue).MainWindowHandle
    Write-Host "  menu bar: $(([W]::MenuLines([IntPtr]$h)) -join ' ; ')"
    [void](Focus $p)
    [System.Windows.Forms.SendKeys]::SendWait('^q')
    if ($p.WaitForExit(6000)) { Write-Host '  Ctrl+Q ended the app'; return 'Ctrl+Q' }
    $posted = [W]::MenuCommand([IntPtr]$h, 'Quit')
    Write-Host "  Ctrl+Q did not end it; menu command Quit posted: $posted"
    if ($p.WaitForExit(8000)) { Write-Host '  the menu command ended the app'; return 'menu' }
    return 'none'
}
function Wait-Until([scriptblock]$cond, [int]$seconds) {
    $t0 = Get-Date
    while (((Get-Date) - $t0).TotalSeconds -lt $seconds) { if (& $cond) { return [int]((Get-Date) - $t0).TotalSeconds }; Start-Sleep -Milliseconds 500 }
    return -1
}
function Finish {
    Write-Host ''
    if ($script:fails.Count) { Write-Host "$($script:fails.Count) check(s) FAILED:"; $script:fails | ForEach-Object { Write-Host "  - $_" }; exit 1 }
    Write-Host 'all checks passed'; exit 0
}

if ($Part -eq 'lives') {
    Reset-App 'lives start'
    $eng = Start-Engine
    $app = Start-App
    Start-Sleep -Seconds 20
    Write-Host "--- engine up, app started: window text: $(Window-Text $app)"
    Expect (-not $app.HasExited -and (@(Shown $app).Count -ge 1)) 'the app is up with a window on the engine'
    Save-Shot 'w2-1-up'

    Write-Host '=== the page''s web process ended: the renderer'
    $r = @(& $wvProcs | Where-Object { $_.CommandLine -match '--type=renderer' })
    Write-Host "  renderers of the app: $($r.Count): $(($r | ForEach-Object { $_.ProcessId }) -join ',')"
    Write-Host "  renderer priority: $((($r | ForEach-Object { (Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue).PriorityClass }) | Select-Object -Unique) -join ',') (expected BelowNormal)"
    Expect (@($r | Where-Object { (Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue).PriorityClass -ne 'BelowNormal' }).Count -eq 0) 'the renderers run at below normal priority'
    Expect ($r.Count -ge 1) 'there is a renderer of the app to end'
    $old = @($r | ForEach-Object { $_.ProcessId })
    foreach ($x in $r) { Stop-Process -Id $x.ProcessId -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Seconds 2
    Write-Host "--- 2 s later: title '$($app.MainWindowTitle)'; window text: $(Window-Text $app)"
    Save-Shot 'w2-2-renderer-ended'
    $said = (Window-Text $app) -match "page stopped|It is loaded again"
    Write-Host "  the app's own words about it (page stopped / loaded again) in the window: $said"
    # loaded again: a new renderer, and the window shows the engine's page (not an error page)
    $secs = Wait-Until { @(& $wvProcs | Where-Object { $_.CommandLine -match '--type=renderer' -and $old -notcontains $_.ProcessId }).Count -ge 1 -and (Window-Text $app) -notmatch 'having a problem|RESULT_CODE' } 120
    Write-Host "  loaded again after: $(if ($secs -ge 0) { "$secs s" } else { 'not within 120 s' })"
    Write-Host "--- window text now: $(Window-Text $app)"
    Save-Shot 'w2-3-renderer-again'
    Expect ($secs -ge 0) 'the page ended: the window loads it again by itself (within 120 s)'
    Expect (-not $app.HasExited) 'and the app is still running'

    Write-Host '=== the page ended again and again'
    for ($k = 1; $k -le 5; $k++) {
        foreach ($x in @(& $wvProcs | Where-Object { $_.CommandLine -match '--type=renderer' })) { Stop-Process -Id $x.ProcessId -Force -ErrorAction SilentlyContinue }
        Start-Sleep -Seconds 6
        $tk = Window-Text $app
        Write-Host "  end number $($k + 1): window text: $tk"
        if ($tk -match 'Open it again') { Write-Host "  it stands still after end number $($k + 1)"; break }
    }
    Start-Sleep -Seconds 5
    $tx = Window-Text $app
    Save-Shot 'w2-3b-stands-still'
    Write-Host "--- after repeated ends: $tx"
    Expect ($tx -match 'Open it again') 'after repeated ends the page stands still with the button "Open it again"'
    $btn = $null
    try {
        $el = [System.Windows.Automation.AutomationElement]::FromHandle((Get-Process -Id $app.Id).MainWindowHandle)
        $btn = $el.FindFirst('Descendants', (New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, 'Open it again')))
        if ($btn) { $btn.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke() }
    } catch { Write-Host "  could not press it: $($_.Exception.Message)" }
    Start-Sleep -Seconds 8
    Write-Host "--- after pressing it: $(Window-Text $app)"
    Save-Shot 'w2-3c-opened-again'
    Expect ([bool]$btn -and ((Window-Text $app) -notmatch 'Open it again|having a problem')) 'the button opens the page again'

    Write-Host '=== the web engine''s browser process ended'
    $b = @(& $wvProcs | Where-Object { $_.CommandLine -notmatch '--type=' })
    Write-Host "  browser processes of the app: $($b.Count): $(($b | ForEach-Object { $_.ProcessId }) -join ',')"
    Expect ($b.Count -ge 1) 'there is a browser process of the app to end'
    $oldb = @($b | ForEach-Object { $_.ProcessId })
    $before = @(Wins $app | ForEach-Object { ($_ -split '\|')[0] })
    foreach ($x in $b) { Stop-Process -Id $x.ProcessId -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Seconds 3
    Write-Host "--- 3 s later: windows $(@(Shown $app).Count); window text: $(Window-Text $app)"
    Save-Shot 'w2-4-browser-ended'
    $secs = Wait-Until { @(& $wvProcs | Where-Object { $_.CommandLine -notmatch '--type=' -and $oldb -notcontains $_.ProcessId }).Count -ge 1 -and @(Shown $app).Count -ge 1 -and (Window-Text $app) -match 'Anyway|Matrix|engine' } 150
    Write-Host "  window made again after: $(if ($secs -ge 0) { "$secs s" } else { 'not within 150 s' })"
    Write-Host "--- window text now: $(Window-Text $app); windows before $($before -join ',') after $(@(Wins $app | ForEach-Object { ($_ -split '\|')[0] }) -join ',')"
    Save-Shot 'w2-5-browser-again'
    Expect ($secs -ge 0) 'the web engine ended: a new window shows a page again by itself (within 150 s)'
    Expect (-not $app.HasExited) 'and the app is still running'

    Write-Host '=== a second start'
    $h = (Get-Process -Id $app.Id).MainWindowHandle
    Write-Host "  first window handle $h"
    Expect ($h -ne 0) 'the first window has a handle'
    if ($h -ne 0) { [void][W]::ShowWindow($h, 6) }
    Start-Sleep -Seconds 2
    $min = [W]::IsIconic($h)
    Write-Host "  first window minimized: $min"
    Expect $min 'the first window is minimized before the second start'
    Save-Shot 'w2-6-minimized'
    $second = Start-Process -FilePath $AppExe -ArgumentList '--engine', '127.0.0.1' -PassThru
    [void]$second.WaitForExit(15000)
    Start-Sleep -Seconds 2
    Write-Host "  second start ended: $($second.HasExited)$(if ($second.HasExited) { ' code ' + $second.ExitCode })"
    $n = @(Get-Process -Name anyway-desktop -ErrorAction SilentlyContinue).Count
    Write-Host "  anyway-desktop processes: $n"
    $up = -not [W]::IsIconic($h)
    $fg = [W]::GetForegroundWindow(); $fp = [uint32]0; [void][W]::GetWindowThreadProcessId($fg, [ref]$fp)
    Write-Host "  first window up: $up; visible: $([W]::IsWindowVisible($h)); foreground window belongs to pid $fp (the app is $($app.Id))"
    Save-Shot 'w2-7-second-start'
    Expect $second.HasExited 'the second start ended by itself'
    Expect ($n -eq 1) 'one app process is left'
    Expect $up 'the first window is brought forward (not minimized)'
    Expect ($fp -eq $app.Id) 'and is the foreground window'
    Stop-App $app
    Stop-Process -Id $eng.Id -Force -ErrorAction SilentlyContinue
    Finish
}

# ---- hostile ----
$site = Join-Path $env:RUNNER_TEMP 'hostile'
New-Item -ItemType Directory -Force -Path $site | Out-Null
$scene = Join-Path $site 'scene.txt'
$slog = Join-Path $site 'server.log'
Set-Content $slog ''
$server = Start-Process python -ArgumentList '-I', (Join-Path $PSScriptRoot 'hostile-server.py'), $scene, $slog -PassThru -WindowStyle Hidden
[void](Wait-Until { Select-String -Path $slog -Pattern 'ready' -Quiet } 15)
Write-Host "stand-in server pid $($server.Id): page 8080 $(Wait-Port 8080 5 127.0.0.1), other origin 8081 $(Wait-Port 8081 5)"
Expect ((Wait-Port 8080 1 127.0.0.1) -and (Wait-Port 8081 1)) 'the stand-in pages are served on loopback'
# The engine lives on 127.0.0.2 (control and its own page 8080 there); the app is told 127.0.0.1, where a
# forwarder passes the control ports on. The app opens the page at the address it connected to and the
# port the engine says: 127.0.0.1:8080, which is the stand-in.
$fwd = Start-Process python -ArgumentList '-I', (Join-Path $PSScriptRoot 'hostile-forward.py'), '65000', '65001' -PassThru -WindowStyle Hidden
$eng = Start-Engine '127.0.0.2'
Write-Host "  forwarder pid $($fwd.Id): 65000 on 127.0.0.1 $(Wait-Port 65000 5 127.0.0.1)"
Expect ((Wait-Port 65000 1 127.0.0.2) -and (Wait-Port 65000 1 127.0.0.1)) 'the engine is on 127.0.0.2 and reached by 127.0.0.1'
$suspect = '^(powershell|pwsh|cmd|conhost|wscript|cscript|mshta|rundll32|wsl)$'
$link = 'https://example.org/' + ('a-very-long-address/' * 12) + '?token=' + ('x' * 40) + '&and=more'

function Report-Starts($app, [string]$what) {
    $s = @(Starts | Where-Object { $_.Name -ne 'conhost.exe' -or $true })
    $mine = @($s | Where-Object { In-Tree $_.Pid $app.Id })
    $others = @($s | Where-Object { -not (In-Tree $_.Pid $app.Id) })
    Write-Host "  $what programs started under the app: $((($mine | ForEach-Object { $_.Name }) | Group-Object | ForEach-Object { "$($_.Name) x$($_.Count)" }) -join ', ')"
    Write-Host "  $what programs started elsewhere (the runner's own): $((($others | ForEach-Object { "$($_.Name)<-$($_.Parent)" }) | Select-Object -Unique) -join ', ')"
    return @($mine | Where-Object { $_.Name -replace '\.exe$', '' -match $suspect -or $_.Name -match 'msedge\.exe' })
}

function Scene([string]$name, [int]$seconds, [scriptblock]$during = $null, [scriptblock]$check = $null) {
    Write-Host "=== scene $name"
    Set-Content $scene $name
    Set-Content $slog ''
    Reset-App "scene $name"
    [void](Starts)
    $limited = $true
    $app = Start-App
    $asked = Wait-Until { Select-String -Path $slog -Pattern 'engine GET /( |$)' -Quiet } 25
    if ($app.HasExited) {
        Write-Host "  the app ended at once under the memory limit (exit $($app.ExitCode)): started again without a limit"
        Expect $false "$name`: the app runs under a per-process limit of $LimitMB MB"
        Stop-App $app; Set-Content $slog ''
        $limited = $false
        $app = Start-App -NoJob
        $asked = Wait-Until { Select-String -Path $slog -Pattern 'engine GET /( |$)' -Quiet } 25
    }
    Expect ($asked -ge 0) "$name`: the page was asked for"
    Start-Sleep -Seconds 3
    if ($during) { & $during $app }
    $m0 = Mem $app
    Watch-Mem $app $seconds
    $m1 = Mem $app
    Expect (-not $app.HasExited) "$name`: the app is still running at the end"
    $shown = @(Shown $app)
    Write-Host "  windows of the app: $($shown.Count): $($shown -join ' ; ')"
    $wvwin = @(Get-Process -Name msedgewebview2 -ErrorAction SilentlyContinue | ForEach-Object { [W]::Windows([uint32]$_.Id) } | Where-Object { $_ -match 'visible=True' -and $_ -notmatch '\|\|visible' })
    Write-Host "  visible top-level windows of the web view's processes: $($wvwin.Count) $($wvwin -join ' ; ')"
    Expect ($wvwin.Count -eq 0) "$name`: no window (a password box, say) of the web view's own is shown"
    $dialogs = @(Wins $app | Where-Object { $_ -match '\|#32770\|' })
    if ($name -eq 'nav') {
        # A page that sends the window to the project's own site over and over: the app asks, once,
        # "Open anyway.audio in the browser?", and opens nothing until the person says yes.
        Expect ($dialogs.Count -eq 1) "$name`: one question is asked (found $($dialogs.Count))"
        if ($dialogs.Count -ge 1) {
            $hw = [IntPtr][int64](($dialogs[0] -split '\|')[0]); $text = ''
            try { $d = [System.Windows.Automation.AutomationElement]::FromHandle($hw); $text = (($d.FindAll('Descendants', [System.Windows.Automation.Condition]::TrueCondition) | ForEach-Object { $_.Current.Name } | Where-Object { $_ }) -join ' | ') } catch {}
            Write-Host "  question: $text"
            Expect ($text -match 'Open anyway\.audio in the browser\?') "$name`: the question is 'Open anyway.audio in the browser?'"
        }
    } else {
        Expect ($dialogs.Count -eq 0) "$name`: no dialog box is shown (found $($dialogs.Count))"
    }
    Expect ($shown.Count -eq 1) "$name`: exactly one window is shown (found $($shown.Count))"
    $heard = @(Get-Content $slog -ErrorAction SilentlyContinue | Where-Object { $_ -match ' report |other GET|POST' })
    Write-Host "  heard by the page's server: $(($heard | ForEach-Object { ($_ -split ' ', 2)[1] } | Select-Object -Unique | Select-Object -First 8) -join ' ; ')"
    $bad = @(Report-Starts $app $name)
    Expect ($bad.Count -eq 0) "$name`: no shell and no browser is started by the app ($(($bad | ForEach-Object { $_.Name }) -join ','))"
    if ($check) { & $check $app $heard $m0 $m1 }
    Save-Shot "w2-h-$name"
    Write-Host "  memory now (MB): app $($m1[0]), web view processes $($m1[1]) (limit given: $limited)"
    Stop-App $app
}
$flat = { param($app, $heard, $m0, $m1) Expect ($m1[0] -lt 400) "the app's own memory stays under 400 MB (now $($m1[0]))" }

Scene 'quiet' 5 $null {
    param($app, $heard, $m0, $m1)
    $how = Quit-App $app
    Start-Sleep -Seconds 5
    $left = @(& $wvProcs).Count
    Write-Host "  quit by: $how; app ended: $($app.HasExited); web view processes of the app left: $left"
    Expect ($how -ne 'none') 'quiet: Quit ends the app (Ctrl+Q or File, Quit)'
    Expect ($left -eq 0) "quiet: no web view process of the app is left after Quit ($left)"
}
Scene 'nav' 8
Scene 'frame' 6 $null { param($app, $heard) Expect (-not (@(Get-Content $slog | Where-Object { $_ -match 'other GET' }).Count)) "frame: the other origin server got no request at all" }
Scene 'close' 6 $null { param($app, $heard) Expect ([bool]@($heard | Where-Object { $_ -match 'report goes on' })) 'close: window.close() ran and the page went on' }
Scene 'alert' 8 $null { param($app, $heard) Expect ([bool]@($heard | Where-Object { $_ -match 'report alert' })) 'alert: the page ran, alert() and confirm() returned' }
Scene 'print' 8 $null { param($app, $heard) Expect ([bool]@($heard | Where-Object { $_ -match 'report printed' })) 'print: the page ran, print() returned' }
Scene 'post' 12 $null $flat
Scene 'requests' 12 $null $flat
Scene 'long' 10 $null $flat
Scene 'titles' 10 $null $flat

# a link that leads elsewhere always asks (the whole address), at most once a minute
function Click-Link($app, [string]$tag, [string]$answer, [bool]$expectQuestion, [string]$address) {
    $h = Focus $app
    $r = New-Object W+RECT
    [void][W]::GetWindowRect($h, [ref]$r)
    $x = [int](($r.L + $r.R) / 2); $y = [int](($r.T + $r.B) / 2) + 40
    [void](Starts)
    [W]::Click($x, $y)
    Start-Sleep -Seconds 3
    $dlg = @(Wins $app | Where-Object { $_ -match '\|#32770\|' })
    Write-Host "  [$tag] dialogs after the click: $($dlg.Count)"
    if (-not $expectQuestion) { Expect ($dlg.Count -eq 0) "$tag`: a second press within a minute is not asked about again"; return }
    Save-Shot "w2-h-$tag-asked"
    Expect ($dlg.Count -eq 1) "$tag`: one question is asked"
    if ($dlg.Count -ne 1) { return }
    $hw = [IntPtr][int64](($dlg[0] -split '\|')[0])
    $text = ''
    try { $d = [System.Windows.Automation.AutomationElement]::FromHandle($hw); $text = (($d.FindAll('Descendants', [System.Windows.Automation.Condition]::TrueCondition) | ForEach-Object { $_.Current.Name } | Where-Object { $_ }) -join ' | ') } catch {}
    Write-Host "  [$tag] dialog text: $text (the whole address is in the picture)"
    [System.Windows.Forms.SendKeys]::SendWait($answer)
    Start-Sleep -Seconds 5
    $st = @(Starts)
    $shells = @($st | Where-Object { $_.Name -replace '\.exe$', '' -match '^(powershell|pwsh|cmd|wscript|cscript|mshta)$' })
    $browser = @($st | Where-Object { $_.Name -match 'msedge\.exe|chrome\.exe|firefox\.exe' })
    Write-Host "  [$tag] answered '$answer'; started: $((($st | ForEach-Object { $_.Name }) | Group-Object | ForEach-Object { "$($_.Name) x$($_.Count)" }) -join ', ')"
    Expect ($shells.Count -eq 0) "$tag`: no shell was started ($(($shells | ForEach-Object { $_.Name }) -join ','))"
    if ($answer -eq 'n') { Expect ($browser.Count -eq 0) "$tag`: No opens nothing" } else { Expect ($browser.Count -gt 0) "$tag`: Yes opens the address in the browser" }
    Save-Shot "w2-h-$tag-answered-$answer"
    foreach ($e in @(Get-Process -Name msedge -ErrorAction SilentlyContinue)) { Stop-Process -Id $e.Id -Force -ErrorAction SilentlyContinue }
}
Scene 'link' 1 {
    param($app)
    Click-Link $app 'link-1' 'n' $true $link
    Click-Link $app 'link-2' 'n' $false $link
    Write-Host '  waiting 65 s for the minute to pass'
    Start-Sleep -Seconds 65
    Click-Link $app 'link-3' 'y' $true $link
}
Scene 'linkknown' 1 {
    param($app)
    Click-Link $app 'known-1' 'n' $true 'https://anyway.audio/'
}

# a page that fills memory far over its share: ended like one that hangs
$script:LimitNow = 9000
Scene 'heavy' 110 { param($app) Write-Host '  a page that allocates 64 MB every 0.4 s, up to 5 GB' } {
    param($app, $heard, $m0, $m1)
    $asks = @(Get-Content $slog | Where-Object { $_ -match 'engine GET /( |$)' }).Count
    Write-Host "  page asked for $asks time(s); reports: $(($heard | ForEach-Object { ($_ -split ' ', 2)[1] }) -join ' ; '); window text: $(Window-Text $app)"
    Expect ($asks -ge 2) 'heavy: the page that filled memory was ended and loaded again'
}
$script:LimitNow = $LimitMB

# the same page, the app built with fake-core and ANYWAY_FAKE_HEAVY=800: its limit is 800 MB, not 3 GB
if ($FakeExe) {
    $fakeFile = Join-Path $site 'fake-core.json'
    Set-Content $fakeFile '{"title":"fake core","summary":"x","engines":[{"id":"a","name":"Fake","state":"ok","ok":true,"answers":true,"chosen":true,"own":true,"here":true}],"page":["http://127.0.0.1:8080/",1]}'
    $env:ANYWAY_FAKE_CORE = $fakeFile; $env:ANYWAY_FAKE_HEAVY = '800'
    $script:UseExe = $FakeExe; $script:LimitNow = 9000
    # the fake-core app is a debug build, a console program: Windows starts a conhost for it, which is not a shell
    $suspectKept = $suspect; $suspect = $suspect -replace 'conhost\|', ''
    Scene 'heavy' 110 { param($app) Write-Host '  FAKE_HEAVY=800: a page that allocates 64 MB every 0.4 s, up to 5 GB' } {
        param($app, $heard, $m0, $m1)
        $asks = @(Get-Content $slog | Where-Object { $_ -match 'engine GET /( |$)' }).Count
        $top = ($heard | ForEach-Object { if ($_ -match 'allocated (\d+) MB') { [int]$Matches[1] } else { 0 } } | Measure-Object -Maximum).Maximum
        Write-Host "  fake heavy: page asked for $asks time(s); most allocated reported $top MB; window text: $(Window-Text $app)"
        Expect ($asks -ge 2) 'heavy 800: the page that filled memory was ended and loaded again'
        Expect ($top -le 1536) "heavy 800: it was ended well before 3 GB (most reported $top MB)"
    }
    Remove-Item Env:ANYWAY_FAKE_CORE, Env:ANYWAY_FAKE_HEAVY
    $suspect = $suspectKept
    $script:UseExe = $AppExe; $script:LimitNow = $LimitMB
}

# a page that hangs: the web view's processes and their load, counted at the start, at the end and after Quit
Scene 'hang' 120 {
    param($app)
    $script:cpu0 = [math]::Round(((@(Get-Process -Name msedgewebview2 -ErrorAction SilentlyContinue) | Measure-Object CPU -Sum).Sum), 1)
    Write-Host "  web view processes of the app at the start: $(@(& $wvProcs).Count); CPU seconds in all: $($script:cpu0)"
} {
    param($app, $heard, $m0, $m1)
    $n = @(& $wvProcs)
    $cpu = [math]::Round(((@(Get-Process -Name msedgewebview2 -ErrorAction SilentlyContinue) | Measure-Object CPU -Sum).Sum), 1)
    Write-Host "  at the end (about 2 minutes): web view processes of the app: $($n.Count); CPU seconds in all $cpu (at the start $($script:cpu0)); page asked for $(@(Get-Content $slog | Where-Object { $_ -match 'engine GET /( |$)' }).Count) time(s); window text: $(Window-Text $app)"
    Expect ($n.Count -le 8) "hang: the web view's processes do not pile up ($($n.Count))"
    Expect (@(Get-Content $slog | Where-Object { $_ -match 'engine GET /( |$)' }).Count -ge 2) 'hang: the hung page was ended and loaded again (asked for more than once)'
    # Quit, then count again
    $how = Quit-App $app
    Write-Host "  quit by: $how"
    Start-Sleep -Seconds 5
    $left = @(Get-Process -Name msedgewebview2 -ErrorAction SilentlyContinue).Count
    Write-Host "  after Quit: the app ended: $($app.HasExited); web view processes left: $left"
    Expect $app.HasExited 'hang: Ctrl+Q ends the app'
    Expect ($left -eq 0) "hang: no web view process is left after Quit ($left)"
}

# the page's port stopped while the engine lives
Write-Host '=== the page''s port stopped while the engine lives'
Set-Content $scene 'quiet'
Reset-App 'port scene'
$app = Start-App
Start-Sleep -Seconds 15
Write-Host "--- engine lives, page served: windows $(@(Shown $app).Count); text: $(Window-Text $app)"
Save-Shot 'w2-p-1-page'
Stop-Process -Id $server.Id -Force
Start-Sleep -Seconds 1
$p8080 = [bool](Wait-Port 8080 1 127.0.0.1)
$p65000 = [bool](Wait-Port 65000 1 127.0.0.2)
Write-Host "  8080 listening after the server stopped: $p8080; engine 65000: $p65000"
Expect ((-not $p8080) -and $p65000) 'the page port is closed and the engine still lives'
[void](Focus $app)
[System.Windows.Forms.SendKeys]::SendWait('^r')
Start-Sleep -Seconds 4
$t4 = Window-Text $app
Write-Host "--- 4 s after Ctrl+R: windows $(@(Shown $app).Count); text: $t4"
Save-Shot 'w2-p-2-reloaded'
Start-Sleep -Seconds 30
$t34 = Window-Text $app
Write-Host "--- 34 s: text: $t34"
Save-Shot 'w2-p-3-later'
foreach ($t in @($t4, $t34)) { Expect ($t -notmatch "can.t be reached|ERR_|refused to connect|localhost refused") "the window shows no Edge error page ($(($t -replace '\s+', ' ').Substring(0, [math]::Min(80, $t.Length))))" }
Expect (-not $app.HasExited) 'the app is still running'
Stop-App $app
Stop-Process -Id $eng.Id -Force -ErrorAction SilentlyContinue
Stop-Process -Id $fwd.Id -Force -ErrorAction SilentlyContinue
Finish
