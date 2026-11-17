# T04: Search / Start, power actions, hotkey

Wave 3. Own worktree and branch. Starts after T03 merges (it uses T03's app index).

- **Spec section:** SPEC #6 (search / Start), #7 (power and Settings), and the hotkey from #2. STYLE.md "Search panel".
- **Owns:** `src-tauri/src/search.rs`, `src-tauri/src/power.rs`, `src-tauri/src/hotkey.rs`, `src/routes/search/+page.svelte`, `src/lib/dock/SearchButton.svelte`, `src/lib/ipc/search.ts`, plus test files beside them.
- **Don't touch:** everything else, including `apps.rs` (call its public index API; request changes in the handoff).
- **Needs:** T02, T03 merged.

## Goal
Alt+Space or the dock's search button opens the search panel above the dock in ≤ 100 ms. Local mode finds apps, Settings pages and files. Web mode (toggle button or Tab) runs a Google search in Chrome. The panel also has the power actions and Settings.

## Steps (suggested)
1. `hotkey.rs`: register **Alt+Space** (configurable under the config key `hotkey`) with the global-shortcut plugin. **PowerToys (Preview) is installed on Jason's PC, and PowerToys Run may already own Alt+Space.** Show whether registration succeeds. If it fails, log a clear error and report it in the handoff. Don't change PowerToys settings. The hotkey opens search and calls T06's force-expand.
2. `search.rs`: fuzzy-match over T03's app index (apps first, with each of the 6 pins as the top result within 3 keystrokes), a static Settings table (`ms-settings:` URIs plus keywords, at least 40 common pages), and files via the Windows Search index (SystemIndex, async; results within 500 ms, never blocking app results). Web mode opens `https://www.google.com/search?q=…` in Chrome.
3. `power.rs`: Lock, Sleep, Restart, Shut down, Sign out. Restart, Shut down and Sign out ask for confirmation in the panel. Plus a Settings button.
4. Search window UI: Halo panel per STYLE, keyboard-first (type, Up/Down, Enter, Tab toggles the mode, Esc closes, closes on blur).
5. Unit-test the pure parts: ranking (pins within 3 keystrokes for each of the 6), the Settings table lookups ("bluetooth" → `ms-settings:bluetooth`), the mode toggle, and the web URL encoding.

## Done when
- [ ] `npm test` and `npm run check` pass (show the output).
- [ ] The hotkey registers on this PC, or the conflict is reported with evidence.
- [ ] No-takeover run: the panel opens in ≤ 100 ms from hotkey to first painted frame (show the method), apps, Settings and files appear, and web mode opens Chrome with the query.
- [ ] Power actions: **do NOT run any of them live, including Lock** (overnight rule, DECISIONS #22). Verify them by unit test or dry run (the command builder and confirmation flow), and mark all of them NOT verified live.

## Handoff
`tasks/handoff/T04.md`.
