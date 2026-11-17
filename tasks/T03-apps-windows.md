# T03: Pinned apps and open windows

Wave 2. Own worktree and branch.

- **Spec section:** SPEC #4 (pinned apps), #5 (open windows). STYLE.md "App icons", "Running indicator".
- **Owns:** `src-tauri/src/apps.rs`, `src-tauri/src/window_list.rs`, `src/lib/dock/Apps.svelte`, `src/lib/ipc/apps.ts`, plus new test files beside them (e.g. `src/lib/dock/apps.test.ts`).
- **Don't touch:** everything else, especially `lib.rs`, manifests, `+page.svelte`, `windows.rs`, `config.rs`, `tokens.css`.
- **Needs:** T02 merged. Use the stub names from `tasks/handoff/T02.md`.

## Goal
The dock shows your 6 pins (Chrome, File Explorer, Codex, Claude, Spotify, Terminal), then a divider, then other open apps, one icon per app. Clicks focus, minimize or launch exactly as SPEC #4/#5 say. `apps.rs` also exposes the **app index** (Start menu Win32 and Store apps with name, launch target and icon) as a public Rust API, because T04 search reuses it.

## Steps (suggested)
1. `apps.rs`: index the Start menu (`.lnk` in both Start Menu folders, plus `shell:AppsFolder` for Store apps), extract icons to PNG in `%APPDATA%\Driftbar\icons\`, and launch by target or AUMID. Pins live under the config key `pins` (via `config::get/set`); seed the default 6 on first run, matched by AUMID or exe.
2. `window_list.rs`: enumerate top-level windows that match the **Alt+Tab rules** (visible, not cloaked, not a tool window, owner rules, not our own process) and group them by app (AUMID, else exe path). Push changes as events from WinEvent hooks (create, destroy, show, hide, name change, foreground), with no polling. Commands: focus or restore a window, minimize, list an app's windows.
3. `Apps.svelte`: pins, divider, unpinned running apps. Running dot or foreground bar per STYLE. Click: most recent window, minimize if already in front, launch if not running. Hover or right-click: the window list by title. Right-click menu: pin/unpin. Drag to reorder pins, saved to config.
4. Unit-test the pure parts: the Alt+Tab filter decision, grouping, the click rule (launch / focus / minimize), and the pin merge and order.

## Done when
- [ ] `npm test` and `npm run check` pass (show the output), with tests for each pure rule above.
- [ ] No-takeover run (`DRIFTBAR_NO_TAKEOVER=1`): screenshot of the dock with the 6 pins in order, dots on the open ones, and an unpinned open app after the divider (crop personal content).
- [ ] Open and close Notepad: its icon appears and disappears within 500 ms (show how you timed it).
- [ ] The dock's app set equals the Alt+Tab list: show both lists for the same moment.
- [ ] Click rules demonstrated on Notepad: launch, focus, minimize when in front, restore. Window list via hover.
- [ ] Pin reorder survives a restart (show the config key before and after).
- [ ] NOT verified on the taskbar-takeover path; the Lead's integrated device test covers that.

## Handoff
`tasks/handoff/T03.md`. Include the public `apps.rs` index API (signatures) for T04.
