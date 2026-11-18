# Spec: milestone 1, "I can hide the taskbar"

Goal: Driftbar fully replaces the Windows taskbar and Start menu for daily use on the primary monitor, so the 14-day test in VISION.md can begin. Glance widgets (calendar, tasks, AI usage) are milestone 2, and notifications are milestone 3.

All UI follows `docs/STYLE.md` (written in phase K from the variation board). Theme follows Windows light/dark.

| # | Feature | Acceptance criterion (user-visible, testable) | Task |
|---|---|---|---|
| 1 | **Floating glass dock** | A translucent, blurred dock floats bottom center on the primary monitor, rounded and not touching the screen edge, always on top of normal windows. Idle usage in Task Manager is < 1% CPU and < 150 MB RAM total (Driftbar + its WebView2 processes), measured after 10 min idle. | |
| 2 | **Pill mode** | When the foreground window on the primary monitor is maximized or fullscreen, the dock collapses to a small pill within 300 ms. Hovering the pill, or pressing the hotkey, starts expanding the dock on the first frame and settles in about 250 ms with no flicker (DECISIONS #31) (checked on a 60 fps screen recording). Moving the mouse away collapses it again after 300 ms (DECISIONS #29). With no maximized window, or on the desktop, the full dock stays visible. | |
| 3 | **Fullscreen safety** | During fullscreen video (YouTube fullscreen in Chrome) or a fullscreen game, neither the dock nor the pill is drawn over the content; hover at the bottom edge does nothing. The hotkey still works. | |
| 4 | **Pinned apps** | Chrome, File Explorer, Codex, Claude, Spotify and Terminal show in that order. Clicking a closed one launches it. An open one shows a dot under its icon. Pins are stored in config and can be reordered by drag and unpinned or pinned from the right-click menu; the change survives a restart. | |
| 5 | **Open windows** | The dock's set of open apps matches the Alt+Tab list (no tool windows, hidden UWP frames or Driftbar's own windows). Every such app appears in the dock (unpinned ones after a divider), one icon per app. Click: brings that app's most recent window to the front, or minimizes it if it is already in front. Hover or right-click: lists the app's windows by title, and clicking one focuses or restores it. The dock updates within 500 ms of a window opening or closing. | |
| 6 | **Search / Start** | The hotkey or the dock's search button opens a search bar in ≤ 100 ms. **Local mode** finds Start menu apps (Win32 and Store), Settings pages ("bluetooth" → Bluetooth settings) and files (Windows search index). App results show first, and each of the 6 pinned apps is the top result within 3 keystrokes. File results appear within 500 ms. **Web mode** (toggle button, or Tab) runs a Google search in Chrome on Enter. Up/Down and Enter work, and Esc closes the bar. | |
| 7 | **Power and Settings** | The search panel has Lock, Sleep, Restart, Shut down and Sign out (Restart, Shut down and Sign out ask for confirmation) plus a Settings button. Each one does what it says. | |
| 8 | **Clock** | The dock shows the time stacked over the date (the full date on hover; the pill shows the time only) and updates within 1 s of each minute change. Clicking it opens the Windows calendar/notification flyout. | |
| 9 | **Status indicators** | Wi-Fi (connected or not, signal strength), volume (level or muted) and battery (percent, charging) show as small icons and reflect a change within 2 s. Clicking Wi-Fi opens the Wi-Fi list in Quick Settings and battery opens Settings > Power & battery (DECISIONS #25); clicking volume opens the volume flyout (*not verified that Windows 11 allows this; the fallback is Quick Settings*). | |
| 10 | **Now playing** | When anything plays through Windows media controls (Spotify, YouTube in Chrome), the dock shows the title, artist and art, plus play/pause, next and previous buttons that work. A track change shows within 1 s. With nothing playing, the widget hides. | |
| 11 | **Taskbar takeover** | While Driftbar runs, the primary-monitor Windows taskbar never appears: with a maximized window, moving the mouse to the bottom edge, or pressing Win, shows Driftbar (or nothing), never the Windows taskbar. The work area doesn't reserve space for it. The secondary monitor's taskbar is hidden too (DECISIONS #28); you switch apps there with the main dock or Alt+Tab. *Mechanism (auto-hide plus hiding the taskbar window) is not verified until the slice.* On quit, from the dock menu or any app's right-click menu (no tray icon, DECISIONS #26), your original setting is restored. If Driftbar crashed, the next launch restores the saved original before applying again. "Quit and restore taskbar" is always one right-click away on the dock. | |
| 12 | **Start at login, daily log** | Driftbar starts at sign-in (toggle in its menu) and the dock is visible ≤ 5 s after the desktop appears. On each day it runs, it appends one line (`YYYY-MM-DD running`) to `%APPDATA%\Driftbar\runs.log`, and every "Quit and restore taskbar" appends `YYYY-MM-DD HH:MM quit-restore`. The metric then measures itself: 14 days of `running` with no `quit-restore`. | |

## Architecture
- **Shell:** Tauri v2 (Rust backend, WebView2 front end). Front end: Svelte + TypeScript + Vite. Two windows:
  - **dock:** transparent, undecorated, always on top, skip-taskbar, acrylic blur. It resizes between pill and full dock.
  - **search:** opened on demand above the dock, closes on blur.
- **Rust modules** (`src-tauri/src/`), each one owned by one task, exposing Tauri commands and events:
  - `taskbar`: auto-hide via `SHAppBarMessage` plus hiding every taskbar window (`Shell_TrayWnd` and each `Shell_SecondaryTrayWnd`, DECISIONS #28) while running (explorer is never killed). Save and restore the original state; crash recovery on the next launch.
  - `windows`: enumerate top-level app windows (EnumWindows plus filtering), group them by app (AUMID or exe path), WinEvent hooks for create/destroy/foreground/move, a maximized/fullscreen check on the primary monitor, focus, minimize, restore.
  - `dock_state`: the full/pill/hidden state machine, fed by `windows`, hover and the hotkey.
  - `apps`: index Start menu apps (Start menu `.lnk` folders plus `shell:AppsFolder` for Store apps), icon extraction to PNG, launching.
  - `search`: fuzzy match over apps, a static Settings table (`ms-settings:` URIs plus keywords), and file search through the Windows Search index (SystemIndex OLE DB query, run asynchronously).
  - `media`: Windows `GlobalSystemMediaTransportControlsSessionManager` for now playing and controls.
  - `status`: Wi-Fi (WLAN API), volume (Core Audio endpoint volume, change callbacks), battery (`GetSystemPowerStatus` plus a power broadcast).
  - `power`: lock, sleep, restart, shut down, sign out.
  - `config`: load and save the config file, and the daily run log.
  - Plugins: `global-shortcut` (hotkey), `autostart`, `single-instance`.
- **Front end** (`src/`): `Dock.svelte`, `Pill.svelte`, `Search.svelte`, and widgets in `src/widgets/` (Clock, Status, NowPlaying), plus `src/lib/ipc.ts` as the only place that calls Tauri.
- **Data model:**
  - `%APPDATA%\Driftbar\config.json`: `{ version, pins: [{ id, name, launch, icon }], hotkey, autostart, originalTaskbarAutoHide, theme: "system" }`
  - `%APPDATA%\Driftbar\runs.log`: one line per day.
  - App/window item (IPC): `{ appId, name, iconPath, pinned, windows: [{ hwnd, title, isForeground, isMinimized }] }`
  - Media (IPC): `{ title, artist, artUrl?, status: "playing"|"paused", canNext, canPrev }`
- **External services, and where their keys live:** none in milestone 1 (web search just opens a Chrome URL). Milestone 2 brings calendar, tasks and AI usage credentials, which go in `.env` or the OS credential store, never in config.json or git.

## Vertical slice (phase V) = the riskiest-assumption spike
The `dock` window as an acrylic pill that expands to an empty dock on hover, plus the `search` window created (hidden), plus the taskbar takeover (#11). Measured on this PC: reveal time from a 60 fps recording, and CPU/RAM in Task Manager with **both** WebView2 windows alive. If it misses < 150 MB / < 1% CPU / ≤ 150 ms, stop and revisit the stack before Waves.

## Out of scope for this milestone
Calendar countdown, tasks and AI usage (M2). Phone Link notifications and tapping Win alone (M3). Secondary-monitor dock, third-party tray icons, weather, screen time, focus timer, sharing or release (parking lot). Multiple virtual desktops are only tracked for windows on the current desktop.
