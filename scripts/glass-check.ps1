# Checks whether real blur can work on this PC, then shows the dock with the capsule blur layer (route B).
# Usage (after the driver update and a restart):
#   powershell -ExecutionPolicy Bypass -File scripts\glass-check.ps1
# It opens a colorful test page in Chrome, maximized, so the pill sits over color, launches Driftbar with
# DRIFTBAR_GLASS=backdrop, saves a screenshot of the bottom of the screen, then quits Driftbar and
# restores your taskbar (auto-hide ON).
# -Root: the checkout to test (default this repo). Before T01 merges, pass the T01 worktree:
#   -Root C:\Users\jande\Projects\Driftbar\.claude\worktrees\feat-t01-2f4c37
param(
  [string]$Root = (Split-Path $PSScriptRoot -Parent),
  [string]$Out = (Join-Path $env:TEMP 'driftbar-glass-check.png'),
  [int]$Seconds = 8
)
$ErrorActionPreference = 'Stop'
$root = $Root
$Exe = Join-Path $root 'src-tauri\target\release\driftbar.exe'

Write-Host '--- PC state'
$gpu = Get-CimInstance Win32_VideoController | Where-Object Name -like '*Intel*' | Select-Object -First 1
$major = [int]($gpu.DriverVersion -split '\.')[0]
Write-Host ("Graphics: {0}  driver {1}  ({2})" -f $gpu.Name, $gpu.DriverVersion, $(if ($major -ge 31) { 'updated' } else { 'STILL THE 2022 DRIVER' }))
$t = (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize').EnableTransparency
Write-Host ("Transparency effects: {0}" -f $(if ($t -eq 1) { 'on' } else { 'OFF (turn it on in Settings > Personalization > Colors)' }))

if (-not (Test-Path $Exe)) {
  Write-Host "--- Building the release exe (first run takes a few minutes)"
  $env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User')
  Push-Location $root; npm run tauri build -- --no-bundle; Pop-Location
}

Write-Host '--- Test page'
$page = Join-Path $env:TEMP 'driftbar-glass-test.html'
@'
<!doctype html><title>Glass test</title><style>html,body{margin:0;height:100%}
body{background:repeating-linear-gradient(90deg,#ff3b30 0 40px,#ffcc00 40px 80px,#34c759 80px 120px,#007aff 120px 160px,#af52de 160px 200px,#ffffff 200px 240px)}</style>
'@ | Set-Content -Encoding utf8 $page
$chrome = @("$env:ProgramFiles\Google\Chrome\Application\chrome.exe", "${env:ProgramFiles(x86)}\Google\Chrome\Application\chrome.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if ($chrome) { Start-Process $chrome "--new-window --start-maximized `"$page`"" } else { Start-Process $page }
Start-Sleep -Seconds 3

Write-Host '--- Driftbar with capsule blur (route B)'
$env:DRIFTBAR_GLASS = 'backdrop'
$p = Start-Process $Exe -PassThru
Start-Sleep -Seconds $Seconds

Add-Type -AssemblyName System.Drawing, System.Windows.Forms
$b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$h = 140
$bmp = New-Object System.Drawing.Bitmap $b.Width, $h
[System.Drawing.Graphics]::FromImage($bmp).CopyFromScreen($b.X, $b.Bottom - $h, 0, 0, $bmp.Size)
$bmp.Save($Out)
Write-Host "Screenshot: $Out"
Write-Host 'Look at the pill: you should see the color stripes BLURRED through it. Solid black, gray or white = no blur.'

Write-Host '--- Cleanup'
Stop-Process -Id $p.Id -ErrorAction SilentlyContinue
Start-Sleep -Seconds 1
& (Join-Path $root 'scripts\restore-taskbar.ps1') -AutoHide On -Force
Start-Process $Out
