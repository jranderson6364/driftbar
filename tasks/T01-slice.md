# T01: Vertical slice, the riskiest-assumption spike

Wave 0 (the slice, phase V). Worktree `wt/T01`, branch `feat/T01`.

- **Spec section:** SPEC.md "Vertical slice", plus #1 (glass dock), #2 (pill mode) and #11 (taskbar takeover). Style: docs/STYLE.md (Halo), values from `src/styles/tokens.css` only.
- **Owns (only files it may edit):**
  - `src-tauri/tauri.conf.json`, `src-tauri/capabilities/default.json`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`
  - `src-tauri/src/lib.rs`, `src-tauri/src/taskbar.rs` (new), `src-tauri/src/dock_state.rs` (new), `src-tauri/src/windows.rs` (new, only the maximized/fullscreen check is needed now)
  - `src/routes/+page.svelte` (the dock), `src/routes/search/+page.svelte` (new, empty placeholder), `src/lib/ipc.ts`, `src/lib/Pill.svelte` (new), `src/lib/dockState.ts` + test (new)
  - `scripts/restore-taskbar.ps1` (new), `package.json` (scripts only)
- **Don't touch:** `docs/*`, `STATUS.md`, `AGENTS.md`, `tasks/*` except your handoff, `src/styles/tokens.css` (request token changes in the handoff).
- **Needs:** nothing (Skeleton `19c406f` is on `main`).

## Goal
Prove or disprove the riskiest assumption in VISION.md: that a Tauri/WebView2 dock can look like floating Halo glass and still feel instant and light. Build the smallest real version. The dock window shows the Halo surface (clock only is fine). It collapses to the pill when a maximized window is in front, expands on hover, and takes over the Windows taskbar safely. Don't build apps, search or widgets yet.

## Steps (in this order)
1. **Write `scripts/restore-taskbar.ps1` first, before any code hides the taskbar.** It turns auto-hide back off and shows `Shell_TrayWnd` without needing Driftbar to launch. Test it by hand once.
2. `dock` window: transparent, undecorated, always on top, skip taskbar, no shadow from Windows, acrylic via the `window-vibrancy` crate (or Tauri's built-in effects), positioned bottom center of the primary monitor's work area, 12 px above the bottom edge. `search` window: created at startup, hidden.
3. Pill mode (SPEC #2): a foreground-window watcher (WinEvent hook, `EVENT_SYSTEM_FOREGROUND` + location changes) decides full or pill. Hover on the pill expands it. Collapse 600 ms after the pointer leaves. Timings come from the tokens.
4. Taskbar takeover (SPEC #11): save the original auto-hide state to `%APPDATA%\Driftbar\config.json`, set auto-hide, hide the primary `Shell_TrayWnd`, and restore everything on quit. On launch, if the saved state says a previous run didn't exit cleanly, restore first and then apply. Re-hide after explorer restarts (listen for the `TaskbarCreated` registered message; **confirm this behavior yourself**, don't assume it). Add a "Quit and restore taskbar" right-click menu item on the dock.
5. Unit-test the pure logic (the full/pill decision from window state, saving and restoring the original state) in Rust and/or vitest.

## Done when
- [ ] `npm test` and `npm run check` pass (show the output).
- [ ] `scripts/restore-taskbar.ps1` brings the taskbar back when Driftbar is **not** running (show the command and the result).
- [ ] With Driftbar running, nothing is maximized: the Halo dock is visible bottom center, translucent with blur, and the Windows taskbar is not visible. Screenshot attached in the handoff.
- [ ] Maximize Chrome: the dock becomes the pill within 300 ms. Moving to the bottom edge shows the pill/dock, **never the Windows taskbar**. Screenshot.
- [ ] Kill test 1: end `driftbar.exe` in Task Manager, relaunch. The original taskbar state is restored before being re-applied, and quitting restores it fully.
- [ ] Kill test 2: restart `explorer.exe` while Driftbar runs. The taskbar does not come back (it gets re-hidden).
- [ ] **Measured on a release build** (`npm run tauri build`, then run the built exe, not `tauri dev`): after 10 min idle with both windows alive, Task Manager's total for Driftbar **including all its `msedgewebview2.exe` children** is < 150 MB RAM and < 1% CPU. Show the numbers and how you summed them.
- [ ] **Needs Jason or the Operator at the screen (don't mark it verified yourself):** a 60 fps screen recording of pill → dock on hover shows ≤ 150 ms and no flicker or white frame. Leave a clear "please record" note in the handoff.

If the RAM/CPU or reveal numbers miss, **stop and report**. Don't optimize past the spike; the Lead decides whether to revisit the stack.

## Handoff
Write `tasks/handoff/T01.md`: what changed, what you verified (commands and output, screenshots), what you did NOT verify (at least the 60 fps recording), the measured numbers, and requests for files you don't own (e.g. token changes).
