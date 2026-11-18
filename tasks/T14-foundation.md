# T14: Foundation for the moving dock (M2 wave 1)

Milestone 2, wave 1. Worktree of its own, one builder. T15 and T16 start after this merges, so freeze the seams they need (below).

- **Spec section:** `docs/SPEC-M2.md` #1 (monitor model and display-change re-layout), #4 (the two-capsule shape), #6 (glide); STYLE "Vertical dock" and "Motion"; DECISIONS #33–#35.
- **Owns (only files it may edit):**
  - `src-tauri/src/lib.rs`, `src-tauri/Cargo.toml` and `Cargo.lock`
  - new `src-tauri/src/glide.rs`, `src-tauri/src/backdrop.rs`, `src-tauri/src/dock_state.rs`, `src-tauri/src/windows.rs`, `src-tauri/src/config.rs`
  - new stub `src-tauri/src/placement.rs`
  - `src/lib/ipc/*`, `src/routes/+page.svelte`, `src/lib/dockState.ts`
  - test files beside them
- **Don't touch:** `docs/*`, `STATUS.md`, `tasks/*` (except your handoff), `taskbar.rs`, `capture.rs`, `src/lib/dock/*` (T16), `tokens.css` (request new tokens), and the other modules.
- **Needs:** main at 4dcc2a6 or later. **Reference code:** the spike on `claude/feat-t12-0986d8` (`glide.rs`, the `backdrop.rs` sprites, the `+page.svelte` hook). Read its handoff `tasks/handoff/T12.md`, including the T13 section. Rebuild it properly; don't copy the spike's switch or its `eval` hook.

## Goal
The real machinery that lets one dock live at any spot on either monitor and glide between them, horizontal or vertical (option B). The dock still behaves exactly as today until something asks it to move: bottom middle of the primary monitor, same pill and fullscreen rules. T15 then decides *where*, T16 draws the vertical layout, and T17 adds drag.

## Do
1. **Placement state** (`dock_state.rs`).
   - Add `{ monitor, spot, orientation }` alongside full, pill and hidden.
   - `Spot` is the eight spots from SPEC-M2 #2. Reuse `capture.rs`'s `Spot`, or move it here and request the change.
   - A single command, `place(monitor, spot)`, glides there.
   - Mode changes (pill and hidden) work at any spot.
   - Generalize "primary monitor" in `windows.rs` to "the dock's monitor" for the pill and fullscreen checks (M1 #2 and #3). Keep DECISIONS #23.
2. **Monitor model** (`placement.rs` stub plus `windows.rs` or `lib.rs`).
   - A list of monitors: id, work area, DPI scale, primary flag.
   - It refreshes on WM_DISPLAYCHANGE and WM_DPICHANGED, and on settings changes.
   - On a change, the dock re-lays out within 2 s and never ends up off-screen. If its monitor is gone, it falls back to the primary monitor's bottom middle.
3. **Glide** (`glide.rs`), production version of T12's approach (a):
   - SetWindowPos per frame, with a fixed logical window box that holds the largest capsule at the largest scale ratio.
   - Frames are paced with DwmFlush, on the main thread, at most one queued.
   - `--t-glide` 400 ms max (request the token; 350 ms in the spike) on `--ease-morph`.
   - Region and clip change only when the shape changes.
   - The DPI switch is re-applied in the same tick, with the content hidden around it.
   - At rest the box stays inside the dock's monitor (T13).
   - Nothing ticks at rest.
4. **Two-capsule shape** (`backdrop.rs`, `lib.rs`).
   - Two host-backdrop sprites with rounded-rect clips under one container, and a window region that is the RGN_OR union (DECISIONS #35).
   - The shape API takes one capsule *or* the B pair, so the front end can drive the split, collapse, expand and merge.
5. **The seam for T16** (`src/lib/ipc/*`, `+page.svelte`).
   - A real event in place of the spike's `eval`, for example `onPlacement({ monitor, spot, orientation, phase, progress })`, and a `setDockShapes` that takes one or two capsules.
   - `+page.svelte` gets an `orientation` it passes to the slots, but keeps the horizontal layout. T16 builds the vertical slot layouts.
   - Document the contract in your handoff.
6. **The seam for T15** (`placement.rs` stub).
   - The pure interface T15 fills in, for example `fn choose(monitors, windows, scores, current, now) -> Option<(monitor, spot)>`, plus a `placement_` command prefix in the router.
7. **Config** (`config.rs`).
   - The `placement` key: `{ [monitorId]: { mode: "auto" | "fixed", spot } }`.
   - A stable monitor id across restarts (device name plus position, or similar). Say what you chose.
8. **Debug switch.** `DRIFTBAR_PLACE_TEST=1` cycles through the spots like the spike did, using the real code, so the Lead can watch it. Off by default.

## Rules
- **Only `DRIFTBAR_NO_TAKEOVER=1` launches.** Single instance: check first, and close yours promptly. No registry, theme or admin changes.
- With nothing asking it to move, the dock must look and behave exactly as on main today: idle 96–112 MB, 0% CPU, pill and fullscreen rules, hotkey, search.

## Done when
- [ ] `npm test` and `npm run check` pass (show the output), with tests for the placement state, the monitor model (a display change, a monitor removed), glide frame maths, the region union, and the config key.
- [ ] Release, no-takeover:
  - With no switch: the dock is unchanged, and RAM and CPU are measured.
  - With `DRIFTBAR_PLACE_TEST=1`: one cycle across spots, the B pair and both monitors, with 0 mismatches. Show the log.
- [ ] NOT verified (Lead with Jason): by eye, and with the takeover on.

## Handoff
Write `tasks/handoff/T14.md`: changed, verified, NOT verified, **the seam contracts for T15 and T16**, and requests (tokens, STYLE).
