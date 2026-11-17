# T07: Harden the integrated M1 (startup fallback, search close, force-expand release, startup race)

Wave 4 (Harden prep). Own worktree and branch. One builder.

- **Spec section:** SPEC #1, #2, #3, #6 and #11, plus the integration review of main 5aaece8 (findings 1–4; DECISIONS #25 and #26 record the other dispositions).
- **Owns:** `src-tauri/src/lib.rs`, `src-tauri/src/taskbar.rs`, `src-tauri/src/dock_state.rs`, `src-tauri/src/windows.rs`, `src-tauri/src/hotkey.rs`, `src/routes/+page.svelte`, `src/routes/search/+page.svelte`, `src/lib/ipc/index.ts`, `src/lib/ipc/search.ts`, `src/lib/dockState.ts`, plus test files beside them.
- **Don't touch:** `docs/*`, `STATUS.md`, `tasks/*` (except your handoff), `tokens.css`, the manifests, and the other modules (`apps`, `window_list`, `status`, `media`, `search.rs`, `power.rs`, `autostart`, `runlog`, `config.rs`). Request anything else in the handoff.
- **Needs:** main at 5aaece8 or later.

## Fix, in this order
1. **Dock readiness deadline (blocker for the 14-day test).** Today only the front end calls `dock_ready`. If `layoutDock`, `getGlass` or `getDockMode` fails, or the page never reports ready, the taskbar is already taken over and the dock never shows, so the user has no taskbar and no dock. Add a backend deadline (e.g. 5 s from launch, matching SPEC #12): if the dock hasn't reported ready, or the front end reports a startup error, **restore the taskbar and abort the takeover** (log it; keep running as a plain dock if it can still show). Blindly showing an uninitialized window isn't enough. Make the decision a pure function and test: an error before ready → restore; no ready by the deadline → restore; ready late but before the deadline → keep; ready after a restore → stay restored, no re-takeover.
2. **Search panel close.** Alt+F4 (CloseRequested) on the `search` window currently destroys it. Intercept it: prevent the close, then hide and reset instead. Verify that repeated Alt+F4 followed by the hotkey reopens a working panel, with search and the power controls intact.
3. **Release force-expand on every panel dismissal.** The hotkey calls `force_expand`; the foreground watcher skips our own process. If the dock gets activated when the panel hides, the pill may never return over a maximized window, or the dock stays over fullscreen video. **Reproduce first** (no-takeover, over a maximized window and a fullscreen test page), then make every dismissal path (Esc, blur, Alt+F4, hotkey toggle, launching a result) release the forced expansion and reconcile with the current foreground (re-run the classification on the real foreground window). Keep DECISIONS #23: an unknown foreground stays hidden if it was hidden. Test the state machine.
4. **Startup snapshot/subscription race.** `+page.svelte` reads the mode, then listens, so a change in between is lost. Subscribe first, then read, and make sure an older snapshot can't overwrite a newer event (sequence numbers or the latest-wins rule). Add a deterministic regression test.

## Rules
- **Only `DRIFTBAR_NO_TAKEOVER=1` launches.** Test the takeover decision logic with mocks: a fake takeover/restore behind a trait. Never take over Jason's taskbar tonight (DECISIONS #22).
- Before any scripted input, check that the running `driftbar.exe` path is yours. Close your instance promptly.
- No live power actions; the power dry run only (`DRIFTBAR_POWER_DRY_RUN=1`) if you touch the panel.

## Done when
- [ ] `npm test` and `npm run check` pass (show the output), with new tests for each of 1–4.
- [ ] Release exe, no-takeover: (2) Alt+F4 ×3 then the hotkey reopens the panel; (3) over a maximized Notepad, hotkey open then Esc gives the pill back, and over fullscreen Chrome, hotkey open then Esc keeps the dock hidden; (1) simulate a startup failure (e.g. an env var that makes the front end report an error) and show the log saying the takeover was aborted or would have been restored.
- [ ] NOT verified: the takeover-on recovery (held for Jason).

## Handoff
`tasks/handoff/T07.md`: branch name, changed, verified (commands and output), NOT verified, requests.
