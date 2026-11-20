# T21 probe: save Claude Code's status-line `rate_limits` to a small file Driftbar can read.
#
# Claude Code pipes a JSON object to the status-line command on every refresh. Since 2.1.x it holds
#   rate_limits.five_hour = { used_percentage, resets_at (unix s) }
#   rate_limits.seven_day = { used_percentage, resets_at (unix s) }
# (confirmed from the 2.1.290 binary; Jason's statusline.ps1 already reads five_hour). Nothing on disk
# keeps it, so this tee writes only those numbers to:
#   $env:DRIFTBAR_CLAUDE_USAGE, or %LOCALAPPDATA%\Driftbar\claude-usage.json
#
# Opt-in (Jason's call, NOT done by T21): one line in ~/.claude/statusline.ps1, right after `$raw = ...`:
#   try { & 'C:\Users\jande\Projects\Driftbar\tasks\handoff\T21\claude_usage_tee.ps1' -Json $raw } catch {}
# It runs in the same PowerShell process (no extra process), and it never prints anything.
#
# Merge rule (several Claude Code windows each re-send their own last numbers every 15 s): per window,
# the later resets_at wins; for the same resets_at, the higher used_percentage wins (usage only rises
# inside a window). So an idle window can't overwrite fresher numbers from an active one.
# Write is atomic (temp file, then rename) so a reader never sees half a file.
param([string]$Json)
$ErrorActionPreference = 'Stop'
if (-not $Json) { $Json = [Console]::In.ReadToEnd() }
$in = $Json | ConvertFrom-Json
if ($null -eq $in.rate_limits) { return }

$out = if ($env:DRIFTBAR_CLAUDE_USAGE) { $env:DRIFTBAR_CLAUDE_USAGE } else { Join-Path $env:LOCALAPPDATA 'Driftbar\claude-usage.json' }
$dir = Split-Path $out
if (-not (Test-Path $dir)) { New-Item -ItemType Directory -Force $dir | Out-Null }

$old = $null
if (Test-Path $out) { try { $old = Get-Content $out -Raw | ConvertFrom-Json } catch { $old = $null } }

$now = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
$result = [ordered]@{ version = 1; seen_at = $now; windows = [ordered]@{} }
foreach ($name in 'five_hour', 'seven_day') {
    $n = $in.rate_limits.$name
    $o = if ($old) { $old.windows.$name } else { $null }
    $pick = $o
    if ($null -ne $n -and $null -ne $n.resets_at) {
        if ($null -eq $o -or [long]$n.resets_at -gt [long]$o.resets_at -or
            ([long]$n.resets_at -eq [long]$o.resets_at -and [double]$n.used_percentage -ge [double]$o.used_percentage)) {
            $pick = $n
        }
    }
    if ($null -ne $pick) {
        $result.windows[$name] = [ordered]@{ used_percentage = [double]$pick.used_percentage; resets_at = [long]$pick.resets_at }
    }
}

$tmp = "$out.$PID.tmp"
[System.IO.File]::WriteAllText($tmp, ($result | ConvertTo-Json -Depth 4 -Compress), (New-Object System.Text.UTF8Encoding $false))
Move-Item -Force $tmp $out
