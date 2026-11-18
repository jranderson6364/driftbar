# T16: Vertical layout, option B on screen (M2 wave 2)

Wave 2, in parallel with T15. Worktree of its own, one builder. Front end only.

- **Spec section:** `docs/SPEC-M2.md` #4 (vertical dock) and #6 (split, merge, morph); `docs/STYLE.md` "Vertical dock" and "Motion"; the picked design is option **B** in `docs/style/vertical-board.html` and `docs/style/vertical/B-*.png` (branch `claude/feat-t11-8b3888`; read them with `git show`).
- **Owns:** `src/lib/dock/*` (all slots), `src/lib/Pill.svelte`, `src/routes/+page.svelte`, `src/lib/dockState.ts`, `src/styles/tokens.css`, plus test files beside them.
- **Don't touch:** all of `src-tauri/`, `src/lib/ipc/*` (request changes), `src/routes/search/*`, `docs/*`, `STATUS.md`, `tasks/*` (except your handoff).
- **Needs:** main at 9d0e5de or later. **The seam contract for T16 is in `tasks/handoff/T14.md`**: the orientation context, `setDockShapes(orientation, { main, island, gap })`, `layoutCapsules`, `onPlacement` phases (layout, start, move, end) and `SeqGate`.

## Do
1. **Tokens:** add the board's values that B uses (`--dock-w-vertical` 56px, `--dock-pad-vertical`, `--pill-w-vertical` 28px, `--pill-pad-vertical`, `--clock-date-w-vertical` 6ch, `--island-gap` 8px, `--tip-r`, `--tip-gap`, `--tip-pad`) and `--t-glide: 350ms` (it must equal `glide.rs` `GLIDE_MS`).
2. **Vertical slot layouts,** driven by the orientation context:
   - **The info island:** the stacked clock ("Nov 17", with the weekday in the tooltip), then Wi-Fi, volume, battery %.
   - **The main capsule:** the pins, a divider, open apps, album art with play/pause (title and artist in a tooltip), search.
   - Run dots go on the inner side, and the foreground bar is 4 × 12 px.
   - Tooltips and window menus open on the inner side, for both left and right.
   - Drag-reorder works in the column.
3. **Shapes:** report the island and main sizes with `setDockShapes("vertical", …)`. When horizontal, keep today's single capsule exactly.
4. **Vertical pill and expand:** the pill is the main capsule only (28 px wide, hour over minutes, playing bars). On expand, the island grows out of the top of the main capsule and slides up, using the existing crossfade and timing tokens. Collapse reverses it.
5. **Split and merge during a glide:** follow the `start`/`move`/`end` events. Contents crossfade between the horizontal and vertical layouts as the backend morphs the shapes, and are hidden on crossings by `contentOpacity`.
6. **Horizontal is untouched:** the bottom dock and pill look and behave exactly as on main.

## How to see it
- Use `DRIFTBAR_PLACE_TEST=1` (T14) to cycle through the spots, including the B pair on both edges and both monitors.
- In a plain browser (`npm run dev`), a debug query such as `?orientation=vertical` can force the layout. Keep it dev-only.

## Rules
- `DRIFTBAR_NO_TAKEOVER=1` launches only. Single instance: check first, and close yours promptly.
- Tokens only. No hardcoded colors or sizes.

## Done when
- [ ] `npm test` and `npm run check` pass (show the output), with tests for any new pure layout or timing logic.
- [ ] Release, no takeover, a `DRIFTBAR_PLACE_TEST=1` cycle: the log shows the vertical shapes, with 0 mismatches. A browser screenshot of the vertical layout (CSS glass) for the handoff.
- [ ] NOT verified (Lead with Jason): by eye, with the real blur.

## Handoff
Write `tasks/handoff/T16.md` (changed, verified, NOT verified, requests), with no full-review loop: list low-risk gaps instead of fixing them all.
