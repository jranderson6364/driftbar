# Driftbar

A floating glass dock that replaces the Windows 11 taskbar and Start menu. Besides your apps, it shows the things I check all day: the time, my next calendar event, my most pressing task, what's playing, and how much of my Claude and Codex usage is left.

![Driftbar horizontal dock](docs/screenshots/dock-horizontal.png)

*Horizontal dock with placeholder data. App icons are shown as letters in the dev mock.*

<p>
  <img src="docs/screenshots/dock-vertical-real.png" alt="Vertical dock on a real desktop" height="420">
  <img src="docs/screenshots/event-card.png" alt="Next events hover card" width="300">
  <img src="docs/screenshots/task-card.png" alt="Tasks hover card" width="300">
</p>

*Left: the vertical dock running on my desktop. Right: hover cards for upcoming events and tasks (placeholder data).*

## What it does

- **Replaces the taskbar.** Hides the Windows taskbar on every monitor while it runs and restores your original setting on quit, or on the next launch if it crashed. Explorer is never killed.
- **Gets out of the way.** With a maximized window the dock shrinks to a small pill; hover or press Alt+Space to expand it. During fullscreen video or games it isn't drawn at all.
- **Moves.** Drag it to any screen edge and it snaps there, turning vertical on the sides. Auto placement picks the freest edge and glides there.
- **Apps and windows.** Pinned apps plus every open window in the Alt+Tab list, with per-app window lists.
- **Search.** Start menu apps (Win32 and Store), Settings pages and files from the Windows Search index, plus a web mode and power actions.
- **Glances.**
  - Next event from Google Calendar (or ICS feeds) with a countdown.
  - Most pressing task from Google Tasks, with an override.
  - Now playing with media controls.
  - A usage gauge on the Claude and Codex icons.
  - Wi-Fi, volume and battery.

## Measured

Release build with the taskbar takeover on, after idling:

| | Target | Measured |
|---|---|---|
| CPU at idle | < 1% | 0.14% of one core |
| Memory | < 150 MB | 132 MB private working set across 8 processes (Driftbar + WebView2) |
| Dock visible after launch | ≤ 5 s | 114 ms |
| Window move (glide) | smooth | 120 Hz, 0 frames over 25 ms |

The test suite has about 160 front-end tests (Vitest) and 330 Rust tests.

## Stack

- [Tauri 2](https://tauri.app): a Rust backend and a WebView2 front end.
- Svelte 5 and TypeScript for the UI.
- Win32 calls for the system work: taskbar, window hooks, media controls (GSMTC), Core Audio, WLAN, power and the Windows Search index.

The main modules are in `src-tauri/src/`: `taskbar.rs`, `windows.rs`, `dock_state.rs`, `placement.rs`, `glide.rs`, `search.rs`, `media.rs`, `glance.rs` and `ai_usage.rs`.

## Build and run

You need Windows 11, Node 20+ and a Rust toolchain (MSVC).

```powershell
npm install
npm run start          # dev build (or: scripts\dev.ps1)
npm test               # Vitest + cargo test
npx tauri build        # release build
```

If the taskbar is ever left hidden, `scripts\restore-taskbar.ps1` brings it back without launching Driftbar.

Calendar and Tasks need your own Google OAuth desktop client. Copy `.env.example` to `.env` and fill it in. Everything else works without it.

## How it was built

This is a personal tool, built for my own PC and daily use. It is not a supported release.

I designed it, set the specs and acceptance tests, and tested every milestone on my own machine. Most of the code was written by AI coding agents (Claude Code and Codex) working from those specs. The process is all in the repo:

- `docs/VISION.md`: the problem and the success metric.
- `docs/SPEC*.md`: the specs for each milestone.
- `docs/DECISIONS.md`: the decision log.
- `tasks/`: one brief and one handoff report per task, with screenshots.

## License

[MIT](LICENSE)
