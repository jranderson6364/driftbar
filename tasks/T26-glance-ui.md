# T26: Now stack and hover cards (M3 wave 2)

Milestone 3, wave 2. Worktree of its own, one builder.

- **Spec section:** `docs/SPEC-M3.md` #2, #3, #5 (the UI parts). Style: `docs/STYLE.md` "Glances" (event D + task B "Now stack", cards, vertical tiles, "Doesn't fit"). The board is `docs/style/glance-board.html` on branch `claude/feat-t20-019501`; copy its look, not its code structure.
- **Owns (only files it may edit):** `src/lib/dock/NowStack.svelte`, new glance components under `src/lib/dock/glance/`, `src-tauri/src/card.rs`, `src/routes/card/+page.svelte`, `src/lib/dock/devMock.ts` (add glance mock data), tests beside them, `tasks/handoff/T26.md`.
- **Don't touch:** `+page.svelte` (T23 mounted the slot), `Apps.svelte`, `lib.rs`, `glance.rs`, `google.rs`, `tokens.css` (request changes).
- **Needs:** T23 merged. Build against the frozen `glance` event and commands from T23. T24 builds the backend at the same time, so use the dev mock until the Lead integrates.

## Do
1. **Now stack** (`--glance-stack-w` 176 px, fixed width in every state): two 11.5 px lines with 12 px glyphs. The event line shows "Lecture · 25m", "in 2 h 10 min", "Thu 9:00" or "now · ends in 15 min", with `--soon` from 10 minutes before and while the event is on. The task line shows "Problem set 6 · 17:00". Empty states: "No events", "No tasks", "Connect Google", and "offline" after 15 minutes. Long titles end in an ellipsis. Countdown text updates once a minute, on the minute, with no animation loop (#7).
2. **Vertical tiles:** two 40 px tiles in the info island, under the clock. The event tile is a glyph over "25m" / "now" / "Thu" / "—". The task tile is a glyph over a title cut to about 6 characters.
3. **Cards in the `card` window** (`--glance-card-w` 300 px, the dock's glass, `--tip-r`, rows `--row-h`). Hovering a line or tile calls `card_show(kind, anchor)`. `card.rs` positions the window beside the dock with T23's shared placement and shows it without stealing focus. It hides after the same collapse delay when the pointer leaves both the line and the card. Moving the pointer from the line into the card keeps it open. Opening a card sends `glance_refresh`.
   - **Event card:** the next three events (time, title, relative time). A click opens `htmlLink` in Chrome.
   - **Task card:** "Now" with an Auto / Chosen chip; the active task (due · importance as 5 `--imp-dot` dots · estimate); "Up next" with three runner-ups, each with Choose on hover and "format?" when `formatOk` is false; Back to auto when Chosen. Choose and Back to auto call the T23 commands.
   - The card window clips to its rounded rect like the search panel, with no rectangle around it.
4. **Size:** the horizontal dock grows by about 188 px (STYLE). Check that the "doesn't fit" rule holds in the vertical dock: when the pair with the tiles is taller than the work area minus 2 × `--dock-offset`, the tiles drop out first. If that needs a change outside your files, write it as a request.

## Rules
- Tokens only (`docs/STYLE.md`). Placeholder titles in screenshots, never Jason's real ones.
- `DRIFTBAR_NO_TAKEOVER=1` launches only. Never stop Jason's Driftbar.

## Done when
- [ ] `npm test` and `npm run check` pass, with tests for the countdown text (each state, minute rollover), truncation and the card's show/hide timing.
- [ ] A no-takeover run with the dev mock: screenshots of the horizontal and vertical docks in every state, both cards open, light and dark, and Choose / Back to auto working against the mock.
- [ ] `tasks/handoff/T26.md`: changed, verified, NOT verified, requests (for example the vertical fit rule).
