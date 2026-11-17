# Brings the Windows taskbar back without launching Driftbar (SPEC #11 safety net, T01 step 1).
# - Shows every Shell_TrayWnd / Shell_SecondaryTrayWnd window that Driftbar may have hidden.
# - Puts auto-hide back to your original setting: the one Driftbar saved in %APPDATA%\Driftbar\config.json
#   (originalTaskbarAutoHide), or OFF when nothing was saved. Override with -AutoHide On|Off.
# - Marks the takeover as no longer active in config.json, but only once the taskbar reads back as restored
#   (tray visible, auto-hide = target). Otherwise it stays active, so Driftbar's next launch restores again.
# - Refuses to run while driftbar.exe is running (it would hide the taskbar again); -Force overrides.
# Explorer is never killed or restarted.
#
# Usage: powershell -ExecutionPolicy Bypass -File scripts\restore-taskbar.ps1 [-AutoHide Saved|On|Off] [-Force]
param(
    [ValidateSet('Saved', 'On', 'Off')]
    [string]$AutoHide = 'Saved',
    [switch]$Force
)
$ErrorActionPreference = 'Stop'

Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class DriftbarRestore {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int l, t, r, b; }
    [StructLayout(LayoutKind.Sequential)] public struct APPBARDATA {
        public int cbSize; public IntPtr hWnd; public uint uCallbackMessage; public uint uEdge; public RECT rc; public IntPtr lParam;
    }
    [DllImport("shell32.dll")] static extern UIntPtr SHAppBarMessage(uint msg, ref APPBARDATA d);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string cls, string name);
    [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr h, int cmd);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    const uint ABM_GETSTATE = 4, ABM_SETSTATE = 10; const int SW_SHOWNA = 8;
    static APPBARDATA Data(IntPtr h) { var d = new APPBARDATA(); d.cbSize = Marshal.SizeOf(d); d.hWnd = h; return d; }
    public static IntPtr Tray() { return FindWindowEx(IntPtr.Zero, IntPtr.Zero, "Shell_TrayWnd", null); }
    public static bool GetAutoHide() { var d = Data(Tray()); return ((uint)SHAppBarMessage(ABM_GETSTATE, ref d) & 1) != 0; }
    public static void SetAutoHide(bool on) {
        var d = Data(Tray()); uint s = (uint)SHAppBarMessage(ABM_GETSTATE, ref d);
        d.lParam = (IntPtr)(on ? (s | 1) : (s & ~1u)); SHAppBarMessage(ABM_SETSTATE, ref d);
    }
    public static int ShowAll() {
        int n = 0;
        foreach (var cls in new[] { "Shell_TrayWnd", "Shell_SecondaryTrayWnd" }) {
            IntPtr h = IntPtr.Zero;
            while ((h = FindWindowEx(IntPtr.Zero, h, cls, null)) != IntPtr.Zero) { ShowWindow(h, SW_SHOWNA); n++; }
        }
        return n;
    }
}
'@

$configPath = Join-Path $env:APPDATA 'Driftbar\config.json'
$config = $null
if (Test-Path $configPath) {
    try { $config = Get-Content -Raw -Path $configPath | ConvertFrom-Json } catch { Write-Warning "Couldn't read $configPath ($_); using -AutoHide default." }
}

$running = Get-Process -Name driftbar -ErrorAction SilentlyContinue
if ($running -and -not $Force) {
    Write-Host 'driftbar.exe is running, and it would hide the taskbar again. Quit it first:'
    Write-Host '  right-click the dock -> "Quit and restore taskbar" (that restores the taskbar by itself), or'
    Write-Host '  Task Manager -> driftbar.exe -> End task, then run this script again.'
    Write-Host 'To restore anyway while it runs, add -Force.'
    exit 1
}
if ($running) { Write-Warning 'driftbar.exe is still running (-Force); it may hide the taskbar again.' }

switch ($AutoHide) {
    'On' { $target = $true }
    'Off' { $target = $false }
    default {
        if ($config -and $null -ne $config.originalTaskbarAutoHide) { $target = [bool]$config.originalTaskbarAutoHide; $source = 'saved in config.json' }
        else { $target = $false; $source = 'nothing saved, defaulting to off' }
    }
}

$before = [DriftbarRestore]::GetAutoHide()
$shown = [DriftbarRestore]::ShowAll()
[DriftbarRestore]::SetAutoHide($target)
# Explorer toggles the tray's visibility for a moment after a state change; let it settle, then show again.
Start-Sleep -Milliseconds 600
$null = [DriftbarRestore]::ShowAll()
$after = [DriftbarRestore]::GetAutoHide()
$tray = [DriftbarRestore]::Tray()
$verified = ($tray -ne [IntPtr]::Zero) -and [DriftbarRestore]::IsWindowVisible($tray) -and ($after -eq $target)

if ($config -and ($config.PSObject.Properties.Name -contains 'takeoverActive')) {
    if ($verified) {
        $config.takeoverActive = $false
        # Atomic: temp file, then replace. UTF-8 without a BOM, so Driftbar's JSON parser reads it back.
        $tmp = "$configPath.tmp"
        [IO.File]::WriteAllText($tmp, ($config | ConvertTo-Json -Depth 10), (New-Object Text.UTF8Encoding $false))
        Move-Item -Force $tmp $configPath
    } else {
        Write-Warning 'Taskbar did not read back as restored; leaving takeoverActive=true so Driftbar restores it on its next launch.'
    }
}

$label = if ($source) { " ($source)" } else { '' }
Write-Host "Taskbar windows shown: $shown"
Write-Host "Auto-hide: $before -> $after$label"
Write-Host "Primary taskbar visible: $([DriftbarRestore]::IsWindowVisible([DriftbarRestore]::Tray()))"
Write-Host "Restore verified: $verified"
