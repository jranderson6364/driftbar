# T20: Style board for the glances (M3 phase K)

Milestone 3. Worktree of its own, one builder. Design only: no app code.

- **Spec section:** `docs/SPEC-M3.md` #2 (next event), #3 and #5 (one task, its card, the override), #6 (AI usage on the Claude and Codex icons).
- **Owns (only files it may edit):** `docs/style/glance-board.html` (new), any images under `docs/style/glance/`, and `tasks/handoff/T20.md`.
- **Don't touch:** everything else, including `docs/STYLE.md`, `src/` and `STATUS.md`. The Lead writes the chosen options into STYLE.md.
- **Needs:** main at the commit that adds this file, or later.

## Goal
One self-contained HTML board that Jason opens in a browser and picks from, the same way he picked the vertical dock from `docs/style/vertical-board.html` on branch `claude/feat-t11-8b3888` (read it with `git show claude/feat-t11-8b3888:docs/style/vertical-board.html` and reuse its setup: the CSS blur stand-in for the native backdrop and the light/dark wallpaper toggle). Match today's real dock:
- the tokens in `src/styles/tokens.css` (dark frosted glass, soft rim, sizes, motion);
- `docs/STYLE.md`, including "Vertical dock" (option B Split: info island above the main capsule);
- the compact now playing (DECISIONS #38) and the per-monitor scale (#37). The dock is already dense, so the glances must earn their space.

## The board has three sections, each with 3–4 options (A, B, C…)
1. **Usage mark on the Claude and Codex icons** (SPEC-M3 #6). Ideas: a thin bar under the icon, a ring around it, a small arc, a fill level inside the icon's tile. Show each at 80%, 35%, 15% (warning colour) and 0% left, and the "unavailable" state (no mark). Show the hover text ("Claude: about 60% left · resets in 2 h") with the existing tooltip look. Make sure it can't be confused with the run dot or the foreground bar under app icons. Show it in the horizontal and the vertical dock.
2. **Next event** (SPEC-M3 #2): where it sits (beside the clock, in the info island, its own small segment), the normal state ("Physics 61 · in 25 min"), the highlighted state from 10 min before, "now · ends in 15 min", "No events", and the hover card with the next three events. Long titles truncate.
3. **One task** (SPEC-M3 #3–#5): the dock form, "No tasks", and the hover card with the active task plus three runner-ups (due, importance, estimate), the "Auto / Chosen" indicator, "Back to auto", and a "format?" note on one task. Horizontal and vertical forms.

Then **one combined frame** per orientation: the full dock with your recommended pick from each section, so Jason can judge the total width/height. State the width the horizontal dock grows by.

Each option has a one-line caption: what's different, and the trade-off.

## Rules
- Use tokens or values from `tokens.css` wherever they exist. Name any new value you invent, for example "proposes `--usage-bar-h: 2px`".
- No web fonts or network assets except the Segoe UI Variable system font. Simple inline SVG icons.
- Nothing personal: generic event and task titles, placeholder album art.

## Done when
- [ ] `docs/style/glance-board.html` opens offline in the in-app browser with no console errors. Show a screenshot of each section and the combined frames, light and dark.
- [ ] Every option has its caption, and the hover cards open on hover.

## Handoff
Write `tasks/handoff/T20.md`: the options, their trade-offs, your recommendation for each section, the dock size change, and any new tokens proposed.
