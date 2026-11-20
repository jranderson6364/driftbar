# T25: AI usage reader and badge (M3 wave 2)

Milestone 3, wave 2. Worktree of its own, one builder.

- **Spec section:** `docs/SPEC-M3.md` #6 (AI usage on the app icons, 5-hour window only, DECISIONS #42) and #7. Style: `docs/STYLE.md` "Glances", usage mark B "Gauge badge".
- **Owns (only files it may edit):** `src-tauri/src/ai_usage.rs`, `src/lib/ipc/usage.ts` (implementations only; the types are frozen by T23), `src/lib/dock/Apps.svelte`, new `src/lib/dock/UsageBadge.svelte`, tests beside them, `tasks/handoff/T25.md`.
- **Don't touch:** `lib.rs`, `config.rs`, `Cargo.toml`, `tokens.css` (request changes), `+page.svelte`, other components.
- **Needs:** T23 merged. Read `tasks/handoff/T21.md` (sources, freshness, the reader sketch) and its probes in `tasks/handoff/T21/`.

## Do
1. **Codex reader:** open `~/.codex/state_5.sqlite` read-only, take the 10 most recently updated threads' `rollout_path`, tail each from a remembered byte offset, and keep the newest `token_count` event with `rate_limits.limit_id == "codex"`, by its own `timestamp`. Use the **300-minute window** only. Fall back to the last 8 date folders if the database is missing or locked. Poll; don't rely on file times or a directory watch (T21: mtimes lag).
2. **Claude reader:** parse `%LOCALAPPDATA%\Driftbar\claude-usage.json`, written by the status-line tee, `five_hour` only. **Never** use the desktop app's `plan-usage-history.json` for the number (T21 and STATUS: it was wrong).
3. **State:** emit the T23 `ai-usage` event per app every 5 minutes and on wake: `leftPct = 100 − used`. A window whose `resetsAt` has passed shows as about 100% with `resetSince: true`. Set `stale` when `seenAt` is over 5 minutes old. `unavailable` when there is no file, nothing parses, or there is no window. Never guess.
4. **Badge (STYLE "Glances", B):** a `--usage-badge` glass chip on the top outer corner of the pinned Claude and Codex icons, with a 10 px donut filled by the share left, `--usage-low` at ≤ 20%, an empty track at 0%, and no chip when unavailable. The same corner in the vertical dock. It must never take clicks from the icon. The tooltip gets a second line: "About 60% left · resets in 2 h", "About 100% left · reset since last seen", "Last seen 4 h ago" when stale, or "Usage unavailable". Match pins by their config identity (the Claude and Codex pins), not by window title.
5. Implement `ai_usage_get`.

## Rules
- Privacy (T21): read only the usage fields. Never copy conversation content, IDs or tokens anywhere. Open nothing under `~/.codex` or `~/.claude` for writing.
- `DRIFTBAR_NO_TAKEOVER=1` launches only. Never stop Jason's Driftbar.

## Done when
- [ ] `npm test` and `npm run check` pass, with tests for both parsers (fixtures with replaced values), reset-since, stale, unavailable, and the badge states (80 / 35 / 15 / 0 / unavailable).
- [ ] A no-takeover run shows the badges with Jason's real numbers, and they match `python -I tasks/handoff/T21/codex_usage.py` and `claude_usage.py` run at the same time. Show both, plus screenshots of the horizontal and vertical docks.
- [ ] Idle stays < 1% CPU over 5 minutes with the poll running.
- [ ] `tasks/handoff/T25.md`: changed, verified, NOT verified, requests.
