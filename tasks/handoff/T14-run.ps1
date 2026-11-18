# T14 runner: launches the release build with DRIFTBAR_NO_TAKEOVER=1 (always) and measures it.
#   -PlaceTest        also sets DRIFTBAR_PLACE_TEST=1 and DRIFTBAR_PLACE_TEST_CYCLES=$Cycles; waits for it to quit.
#   (default)         no switch: settles $Settle s, samples $Seconds s of RAM and CPU, then stops the process.
# The variables live only in this script's process. Refuses to start if a driftbar.exe is already running.
#   -Exe <path>       another build (a baseline); default: this worktree's release build.
param([switch]$PlaceTest, [int]$Cycles = 1, [int]$Settle = 20, [int]$Seconds = 60, [string]$Exe = "")
$ErrorActionPreference = "Stop"
$exe = if ($Exe) { Resolve-Path $Exe } else { Join-Path $PSScriptRoot "..\..\src-tauri\target\release\driftbar.exe" | Resolve-Path }
if (Get-Process driftbar -ErrorAction SilentlyContinue) { Write-Output "driftbar is already running: not starting (single instance)."; exit 1 }
$log = Join-Path $env:APPDATA "Driftbar\debug.log"
$offset = if (Test-Path $log) { (Get-Item $log).Length } else { 0 }

$env:DRIFTBAR_NO_TAKEOVER = "1"
if ($PlaceTest) { $env:DRIFTBAR_PLACE_TEST = "1"; $env:DRIFTBAR_PLACE_TEST_CYCLES = "$Cycles" } else { Remove-Item Env:DRIFTBAR_PLACE_TEST -ErrorAction SilentlyContinue }
$p = Start-Process -FilePath $exe -PassThru
Write-Output ("launched pid {0}, mode {1}" -f $p.Id, $(if ($PlaceTest) { "DRIFTBAR_PLACE_TEST=1, cycles $Cycles" } else { "no switch" }))

function Get-Tree([int]$root) {
  $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId
  $ids = @($root); $grew = $true
  while ($grew) { $grew = $false; foreach ($q in $all) { if ($ids -contains $q.ParentProcessId -and -not ($ids -contains $q.ProcessId)) { $ids += $q.ProcessId; $grew = $true } } }
  $ids
}
function Sample([int]$root) {
  $ids = Get-Tree $root
  $procs = foreach ($i in $ids) { Get-Process -Id $i -ErrorAction SilentlyContinue }
  [pscustomobject]@{ T = Get-Date; CpuMs = (($procs | ForEach-Object { $_.TotalProcessorTime.TotalMilliseconds }) | Measure-Object -Sum).Sum; N = @($procs).Count }
}
function PrivateWs([int]$root) {
  $ids = Get-Tree $root
  $sum = 0.0
  foreach ($i in $ids) {
    $w = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$i" -ErrorAction SilentlyContinue
    if ($w) { $sum += [double]$w.WorkingSetPrivate }
  }
  $sum / 1MB
}

$samples = @()
if ($PlaceTest) {
  $deadline = (Get-Date).AddMinutes(5)
  while (-not $p.HasExited -and (Get-Date) -lt $deadline) {
    try { $samples += [pscustomobject]@{ T = Get-Date; Ws = (PrivateWs $p.Id) } } catch {}
    Start-Sleep -Milliseconds 1500
  }
  if (-not $p.HasExited) { Write-Output "did not quit within 5 min: stopping"; Stop-Process -Id $p.Id }
  if ($samples.Count) { Write-Output ("private working set (driftbar tree) during the run: max {0:N1} MB, last {1:N1} MB, {2} samples" -f ($samples.Ws | Measure-Object -Maximum).Maximum, $samples[-1].Ws, $samples.Count) }
} else {
  Start-Sleep -Seconds $Settle
  $a = Sample $p.Id
  Start-Sleep -Seconds $Seconds
  $b = Sample $p.Id
  $ws = PrivateWs $p.Id
  $cores = [Environment]::ProcessorCount
  $cpu = ($b.CpuMs - $a.CpuMs) / (($b.T - $a.T).TotalMilliseconds)
  Write-Output ("idle {0} s after {1} s: driftbar tree {2} processes, private working set {3:N1} MB, CPU {4:N3}% of all {5} CPUs ({6:N2}% of one core)" -f $Seconds, $Settle, $b.N, $ws, (100 * $cpu / $cores), $cores, (100 * $cpu))
  Stop-Process -Id $p.Id
  $p.WaitForExit(5000) | Out-Null
}
Start-Sleep -Milliseconds 500
Write-Output ("driftbar still running: {0}" -f [bool](Get-Process driftbar -ErrorAction SilentlyContinue))
Write-Output "--- debug.log (this run) ---"
$fs = [IO.File]::Open($log, 'Open', 'Read', 'ReadWrite'); $fs.Seek($offset, 'Begin') | Out-Null
$text = (New-Object IO.StreamReader($fs)).ReadToEnd(); $fs.Close()
$text -split "`r?`n" | Where-Object { $_ -match "launch|NO_TAKEOVER|glass|backdrop|placement|glide|place test|dock (shown|mode|ready)|startup|window ready|hotkey|ERROR|panic" }
