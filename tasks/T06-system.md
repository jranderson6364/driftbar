# T06: Fullscreen safety, start at login, daily log

Wave 2. Own worktree and branch.

- **Spec section:** SPEC #3 (fullscreen safety), #12 (start at login, daily run log).
- **Owns:** `src-tauri/src/windows.rs`, `src-tauri/src/dock_state.rs`, `src-tauri/src/autostart.rs`, `src-tauri/src/runlog.rs`, `src/lib/ipc/system.ts`, plus test files beside them.
- **Don't touch:** everything else (`lib.rs`, manifests, `+page.svelte`, `taskbar.rs`, `config.rs`, `tokens.css`).
- **Needs:** T02 merged.

## Goal
In fullscreen video or games, neither the dock nor the pill ever draws over content, and the hotkey path still works (T04 wires the hotkey itself; you expose the "force expand" state). Driftbar starts at sign-in and writes the daily log that measures the 14-day metric.

## Steps (suggested)
1. `windows.rs` + `dock_state.rs`: add a third state `hidden` for a true fullscreen foreground window (covers the whole monitor including the taskbar area, `SHQueryUserNotificationState` = busy/presentation/D3D fullscreen, or a borderless window that fills the monitor). In `hidden`, the dock is not drawn and bottom-edge hover does nothing. Keep T01's maximized → pill behavior. Expose a "force expand" input that the hotkey (T04) will call. Unit-test the classification with fixtures for YouTube fullscreen in Chrome, a maximized Chrome window and a borderless game.
2. `autostart.rs`: start at sign-in through the autostart plugin (added in T02), with the toggle stored under the config key `autostart`. Add a toggle command for the dock menu; the menu item itself is a request in your handoff, since `lib.rs` is T02's.
3. `runlog.rs`: on each day it runs, append `YYYY-MM-DD running` once to `%APPDATA%\Driftbar\runs.log`, and on "Quit and restore taskbar" append `YYYY-MM-DD HH:MM quit-restore`. Provide a pure function and its tests: given the log text, count consecutive running days with no quit-restore (the 14-day metric). Expose `runlog::quit_restore()` for the quit path; wiring it into the menu is a handoff request.

## Done when
- [ ] `npm test` and `npm run check` pass (show the output), with classification fixtures and the 14-day counter tests.
- [ ] No-takeover run: YouTube fullscreen in Chrome → the dock and pill are not drawn (screenshot of the bottom edge; crop the video). Exit fullscreen → the pill returns. A maximized window still gives the pill.
- [ ] Autostart: **do NOT enable autostart on Jason's PC** (overnight rule, DECISIONS #22). Verify the toggle logic and the config key by unit test, with the plugin call behind a trait/mock. Live registration is NOT verified; it's left for Jason's morning check. **Don't sign out to test.** "Dock visible ≤ 5 s after sign-in" is NOT verified here; the Lead's device test covers it.
- [ ] `runs.log` gets exactly one `running` line per day across two launches on the same day (show the file).

## Handoff
`tasks/handoff/T06.md`. Include the requests for `lib.rs` wiring: the menu items, and the quit-restore hook.
