# Runs Driftbar in dev mode (B3: automates the "cargo not found in an old terminal" toil).
# Usage: powershell -ExecutionPolicy Bypass -File scripts\dev.ps1
$ErrorActionPreference = 'Stop'
$env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User')
Set-Location (Split-Path $PSScriptRoot -Parent)
if (-not (Test-Path node_modules)) { npm install }
Write-Host "Driftbar dev: the app opens as a desktop window (no LAN URL; it's a Windows app). Front end: http://127.0.0.1:1420"
npm run start
