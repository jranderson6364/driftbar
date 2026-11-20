# T23: Glance seams (M3 wave 1)

Milestone 3, wave 1. Worktree of its own, one builder. Freezes every shared file M3 needs, so the three wave 2 builders never touch the same file.

- **Spec section:** `docs/SPEC-M3.md` (all), "Architecture changes". Style: `docs/STYLE.md` "Glances".
- **Owns (only files it may edit):** `src-tauri/src/lib.rs`, `src-tauri/Cargo.toml` and `Cargo.lock`, `src-tauri/tauri.conf.json`, `src-tauri/src/config.rs`, `src-tauri/src/search.rs` (only to share the "beside the dock" placement, below), `src/styles/tokens.css`, `src/routes/+page.svelte`, `src/lib/ipc/index.ts`, and these new files: `src-tauri/src/{google,ics,glance,ai_usage,card}.rs`, `src/lib/ipc/{glance,usage}.ts`, `src/lib/dock/NowStack.svelte`, `src/routes/card/+page.svelte`, tests beside them, `tasks/handoff/T23.md`.
- **Don't touch:** `Apps.svelte`, the other slot components, `glide.rs`, `placement.rs`, `drag.rs`, `taskbar.rs`, `docs/*`, `STATUS.md`.
- **Needs:** main at the commit that adds this file, or later. Read `tasks/handoff/T21.md`, `tasks/handoff/T22.md` (the probe is `src-tauri/examples/google_probe.rs` on branch `claude/feat-t22-14ba6e`; read it with `git show`), and `tasks/handoff/T20.md` ("Proposed tokens").

## Do
1. **Modules and routes.** Add `google`, `ics`, `glance`, `ai_usage` and `card` as registered modules following the `lib.rs` pattern: an `init(&AppHandle)` that does nothing yet, a `handler()`, and prefixes `google_`, `glance_`, `ai_usage_`, `card_` in `ROUTES` (`ics` has no commands). Keep the ROUTES prefix-overlap test passing.
2. **Shared types and events, frozen here.** In the stubs, define the payloads wave 2 builds against, with serde and TS mirrors in `src/lib/ipc/glance.ts` and `src/lib/ipc/usage.ts`:
   - `glance` event: `{ connected: "yes" | "no" | "offline", event: NextEvent | null, upcoming: NextEvent[] (≤3), task: TaskView | null, runnersUp: TaskView[] (≤3), pick: "auto" | "chosen" }`. `NextEvent = { id, title, start, end, calendar, htmlLink }`. `TaskView = { id, title, due: string | null (local ISO), importance, estimateMin, formatOk: boolean, list }`.
   - `ai-usage` event: `{ app: "claude" | "codex", state: "ok" | "unavailable", leftPct?, resetsAt?, seenAt?, stale?, resetSince? }` (5-hour window only, DECISIONS #42).
   - Commands as stubs returning "not implemented": `glance_get`, `glance_choose_task(taskId)`, `glance_back_to_auto`, `glance_refresh`, `google_connect`, `google_disconnect`, `ai_usage_get`, `card_show(kind: "event" | "task", anchor)`, `card_hide`.
3. **Config keys** in `config.rs` (read and write helpers only, each its own top-level key): `glance: { calendars: "visible" | [ids], icsFeeds: [urls], taskOverride: { taskId } | null }` (default `"visible"`, DECISIONS #43). Feed URLs never logged in full.
4. **Crates:** add what wave 2 needs, matching the probe where it applies: `reqwest` (blocking or async, rustls), `keyring` 3 (windows-native), `sha2`, `base64`, `chrono`, an `.ics` parser (pick one and say why), `rusqlite` (bundled) for the Codex `state_5.sqlite`, and `dotenvy` or a build-time env read for the Google client values from `.env` (decide, and say how a release build gets them; never commit them).
5. **Card window.** A third window `card` in `tauri.conf.json` (transparent, no decorations, always on top, hidden, not focused, skip taskbar), like `search`. Its route `src/routes/card/+page.svelte` renders "card" for now. Make the "beside the dock" placement in `search.rs` (`place` and `panel_side`) callable from `card.rs` (move it into a small shared function, or make it `pub(crate)` with the window size as a parameter). Search must behave exactly as before; its tests stay green.
6. **Dock slots.** In `+page.svelte`, mount `NowStack.svelte` (a stub that renders nothing yet) right after the clock in the horizontal dock, and in the vertical info island under the clock (STYLE "Glances"). Report its size like the other slots so the capsule grows. With the stub empty, the dock must look exactly as today.
7. **Tokens.** Add every token from `tasks/handoff/T20.md` "Proposed tokens" that STYLE "Glances" uses (`--soon` light and dark, `--usage-track`, `--usage-low`, `--usage-badge`, `--glance-stack-w`, `--glance-glyph`, `--glance-card-w`, `--imp-dot`), with a comment naming STYLE "Glances".
8. **Dock menu.** "Connect Google" / "Disconnect Google" in the dock menu, calling `google::connect` / `google::disconnect` (stubs). The label follows a stub `google::connected()`.

## Done when
- [ ] `npm test` and `npm run check` pass. Show the output.
- [ ] A `DRIFTBAR_NO_TAKEOVER=1` run: the dock looks as before (screenshot), search opens beside the dock as before, the menu shows "Connect Google".
- [ ] `tasks/handoff/T23.md`: the frozen types and commands (copy them in), the crates and why, how release builds get the Google client values, and NOT verified.
