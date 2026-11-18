# T15 runner: the release build with DRIFTBAR_NO_TAKEOVER=1 (always, set only in this process), then:
#   1. idle: settle $Settle s, then $Seconds s with no input from this script: CPU, private working set;
#   2. the pointer circling on m0 (the dock's monitor) for 20 s: CPU, and no placement line expected;
#   3. our own test window (WinForms, this process; not anyone's app): right half of m0, left half, bottom, maximized, closed;
#   4. a mouse dwell: the cursor parked on m1 for 4 s (the dock should follow), RAM at rest on m1, then back to m0.
# Refuses to start if a driftbar.exe is already running (single instance). Stops only the pid it started, and puts
# the cursor back where it was. Prints counts, timings and the placement log lines; never pixels or screenshots.
param([int]$Settle = 20, [int]$Seconds = 60, [string]$Exe = "")
$ErrorActionPreference = "Stop"
$exe = if ($Exe) { Resolve-Path $Exe } else { Join-Path $PSScriptRoot "..\..\src-tauri\target\release\driftbar.exe" | Resolve-Path }
if (Get-Process driftbar -ErrorAction SilentlyContinue) { Write-Output "driftbar is already running: not starting (single instance)."; exit 1 }
Add-Type -AssemblyName System.Windows.Forms
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class T15 {
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p);
  public struct POINT { public int X; public int Y; }
}
"@
$log = Join-Path $env:APPDATA "Driftbar\debug.log"
$offset = if (Test-Path $log) { (Get-Item $log).Length } else { 0 }
$p0 = New-Object T15+POINT; [T15]::GetCursorPos([ref]$p0) | Out-Null

$env:DRIFTBAR_NO_TAKEOVER = "1"
Remove-Item Env:DRIFTBAR_PLACE_TEST -ErrorAction SilentlyContinue
$p = Start-Process -FilePath $exe -PassThru
Write-Output ("launched pid {0} at {1:HH:mm:ss}" -f $p.Id, (Get-Date))

function Get-Tree([int]$root) {
  $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId
  $ids = @($root); $grew = $true
  while ($grew) { $grew = $false; foreach ($q in $all) { if ($ids -contains $q.ParentProcessId -and -not ($ids -contains $q.ProcessId)) { $ids += $q.ProcessId; $grew = $true } } }
  $ids
}
function Sample([int]$root) {
  $ids = Get-Tree $root
  $procs = foreach ($i in $ids) { Get-Process -Id $i -ErrorAction SilentlyContinue }
  $main = Get-Process -Id $root -ErrorAction SilentlyContinue
  [pscustomobject]@{ T = Get-Date; CpuMs = (($procs | ForEach-Object { $_.TotalProcessorTime.TotalMilliseconds }) | Measure-Object -Sum).Sum; MainMs = $main.TotalProcessorTime.TotalMilliseconds; N = @($procs).Count }
}
function PrivateWs([int]$root) {
  $sum = 0.0
  foreach ($i in (Get-Tree $root)) {
    $w = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$i" -ErrorAction SilentlyContinue
    if ($w) { $sum += [double]$w.WorkingSetPrivate }
  }
  $sum / 1MB
}
function Report([string]$what, $a, $b) {
  $cores = [Environment]::ProcessorCount
  $ms = ($b.T - $a.T).TotalMilliseconds
  $cpu = ($b.CpuMs - $a.CpuMs) / $ms
  $main = ($b.MainMs - $a.MainMs) / $ms
  Write-Output ("{0}: {1:N0} s, driftbar tree {2} processes, private working set {3:N1} MB, CPU {4:N3}% of all {5} CPUs ({6:N2}% of one core; driftbar.exe alone {7:N2}% of one core)" -f $what, ($ms / 1000), $b.N, (PrivateWs $p.Id), (100 * $cpu / $cores), $cores, (100 * $cpu), (100 * $main))
}
function Pump([int]$ms) {
  $end = (Get-Date).AddMilliseconds($ms)
  while ((Get-Date) -lt $end) { [System.Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 15 }
}
function LogLines {
  $fs = [IO.File]::Open($log, 'Open', 'Read', 'ReadWrite'); $fs.Seek($offset, 'Begin') | Out-Null
  $text = (New-Object IO.StreamReader($fs)).ReadToEnd(); $fs.Close()
  $text -split "`r?`n"
}
function Park { [T15]::SetCursorPos(960, 300) | Out-Null } # keeps the dock on m0 during the window steps
function Mark([string]$what) { Write-Output ("--- {0:HH:mm:ss.fff} {1}" -f (Get-Date), $what) }

try {
  # 0. start with the pointer (and so the dock) on m0, wherever Jason's cursor was
  Start-Sleep -Seconds 3
  Mark "cursor parked on m0 (960,300) so the dock starts there"
  [T15]::SetCursorPos(960, 300) | Out-Null
  # 1. idle
  Start-Sleep -Seconds $Settle
  $n0 = @(LogLines | Where-Object { $_ -match "placement: eval" }).Count
  Mark "idle (no input from this script)"
  $a = Sample $p.Id; Start-Sleep -Seconds $Seconds; $b = Sample $p.Id
  Report "idle" $a $b
  $n1 = @(LogLines | Where-Object { $_ -match "placement: eval" }).Count
  Write-Output ("placement evaluations during idle: {0} (Jason's own window activity would count here)" -f ($n1 - $n0))

  # 2. pointer circling on m0, away from the dock
  Mark "pointer circling on m0 for 20 s"
  $a = Sample $p.Id
  $t0 = Get-Date; $k = 0
  while (((Get-Date) - $t0).TotalSeconds -lt 20) {
    $ang = $k * 0.05; $k++
    [T15]::SetCursorPos([int](960 + 250 * [Math]::Cos($ang)), [int](420 + 180 * [Math]::Sin($ang))) | Out-Null
    Start-Sleep -Milliseconds 8
  }
  $b = Sample $p.Id
  Report ("pointer moving on m0 ({0} cursor moves)" -f $k) $a $b
  $n2 = @(LogLines | Where-Object { $_ -match "placement: eval" }).Count
  Write-Output ("placement evaluations while the pointer moved on m0: {0}" -f ($n2 - $n1))

  # 3. our own test window on m0
  $f = New-Object System.Windows.Forms.Form
  $f.Text = "T15 test window"; $f.TopMost = $true; $f.StartPosition = "Manual"; $f.Location = New-Object Drawing.Point(940, 20); $f.Size = New-Object Drawing.Size(970, 1010)
  $tb = New-Object System.Windows.Forms.TextBox; $tb.Multiline = $true; $tb.Dock = "Fill"; $tb.Font = New-Object Drawing.Font("Consolas", 10)
  $tb.Text = ((1..60) | ForEach-Object { "line $_ : the quick brown fox jumps over the lazy dog 0123456789 ABCDEFGHIJKLMNOPQRSTUVWXYZ" }) -join "`r`n"
  $f.Controls.Add($tb)
  Park; Start-Sleep -Seconds 4
  Mark "test window shown on the right half of m0 (940,20 970x1010)"
  Park; $f.Show(); $f.Activate(); Pump 4500
  Mark "test window moved to the left half of m0 (10,20)"
  Park; $f.Location = New-Object Drawing.Point(10, 20); Pump 4500
  Mark "test window moved to the bottom of m0 (200,560 1500x500)"
  Park; $f.Location = New-Object Drawing.Point(200, 560); $f.Size = New-Object Drawing.Size(1500, 500); Pump 4500
  Mark "test window maximized"
  Park; $f.WindowState = "Maximized"; Pump 4500
  Mark "test window closed"
  Park; $f.Close(); $f.Dispose(); Pump 4500

  # 4. mouse dwell on m1, rest there, then back
  Mark "cursor parked on m1 (-1440,465) for 4 s"
  [T15]::SetCursorPos(-1440, 465) | Out-Null
  Start-Sleep -Seconds 4
  Mark "resting on m1: 25 s settle, then 30 s sample"
  Start-Sleep -Seconds 25
  $a = Sample $p.Id; Start-Sleep -Seconds 30; $b = Sample $p.Id
  Report "at rest on m1" $a $b
  Mark "cursor short crossing to m0 for 0.8 s, then back to m1 (no follow expected)"
  [T15]::SetCursorPos(960, 300) | Out-Null; Start-Sleep -Milliseconds 800; [T15]::SetCursorPos(-1440, 465) | Out-Null; Start-Sleep -Seconds 3
  Mark "cursor back on m0 (960,300) for 4 s"
  [T15]::SetCursorPos(960, 300) | Out-Null
  Start-Sleep -Seconds 4
}
finally {
  [T15]::SetCursorPos($p0.X, $p0.Y) | Out-Null
  if (-not $p.HasExited) { Stop-Process -Id $p.Id; $p.WaitForExit(5000) | Out-Null }
}
Start-Sleep -Milliseconds 500
Write-Output ("cursor restored to ({0},{1}); driftbar still running: {2}" -f $p0.X, $p0.Y, [bool](Get-Process driftbar -ErrorAction SilentlyContinue))
Write-Output "--- debug.log (this run) ---"
LogLines | Where-Object { $_ -match "launch|NO_TAKEOVER|placement|glide:|dock mode|startup|ERROR|panic" }
