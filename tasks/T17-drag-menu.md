# T17: Drag to place, the Auto placement menu, reduced motion (M2 wave 3)

Wave 3, the last M2 build task. Worktree of its own, one builder.

- **Spec section:** `docs/SPEC-M2.md` #7 (drag it and it stays) and the reduced-motion part of #6 (fade out, then in at the new spot, for glides and teleports).
- **Owns:**
  - `src-tauri/src/lib.rs` (the dock menu and new commands)
  - `src-tauri/src/placement.rs` (only `set_drag` use and Fixed-mode reads)
  - `src-tauri/src/glide.rs` (reduced-motion path only)
  - `src-tauri/src/config.rs` (only if `set_monitor_placement` needs a change)
  - `src/routes/+page.svelte`, a new `src/lib/dock/DragOverlay.svelte` (or a similar name)
  - `src/lib/ipc/*` (new calls only)
  - `src/styles/tokens.css` (new tokens)
  - test files beside them
- **Don't touch:** `taskbar.rs`, `capture.rs`, `search.rs`, the slot components' existing behaviour (`Apps.svelte` drag-reorder must keep working), `docs/*`, `STATUS.md`, `tasks/*` (except your handoff).
- **Needs:** main at f579ab8 or later. Read `tasks/handoff/T14.md`, `T15.md` and `T16.md` for the seams: `dockPlace(monitor, spot)`, `config::set_monitor_placement`, `placement::set_drag`, `onPlacement`.

## Do
1. **Drag the dock.**
   - Press on the dock's empty background or the clock, not an icon (icons drag to reorder pins), and move past a small threshold.
   - Call `placement::set_drag(true)`, so no automatic move happens during the drag.
   - Show the **eight spot targets** on the dock's current monitor as soft outlines, with the nearest one highlighted. Showing them needs a way to draw outside the dock's clipped window. Pick the cheapest that works: for example, a transient full-monitor transparent overlay window that is created only during a drag and destroyed after it, or the dock window's region opened temporarily. Say what you chose and its RAM cost. Nothing may stay alive at rest.
   - Drop on another monitor too, if the pointer is there.
   - **On drop:** snap with `dockPlace(monitor, spot)` (glide or teleport as usual), save `{ mode: "fixed", spot }` for that monitor, then `set_drag(false)`.
   - **Esc or right-click** cancels the drag.
2. **Right-click menu:**
   - Add **Auto placement** (a checkmark, per the dock's current monitor). Checking it sets that monitor's mode back to `auto`, and T15 re-evaluates on the next trigger. Evaluate once right away if that's cheap.
   - Show the current state. When Fixed, the item reads, for example, "Auto placement (fixed at bottom right)".
3. **Reduced motion** (Windows "Animation effects" off): glides and teleports fade out, jump, then fade in, opacity only, with no shape morph across the move. The hover expand already follows reduced motion (T09).

## Rules
- `DRIFTBAR_NO_TAKEOVER=1` launches only. Single instance: **Jason's own Driftbar may be running. Never stop it.** If it's running, do the unit tests and report; the Lead checks live with him. Close your own copy promptly.
- With no drag, nothing changes and nothing new is alive at rest. Idle stays in the 99–122 MB band.

## Done when
- [ ] `npm test` and `npm run check` pass (show the output), with tests for the nearest-spot pick (both monitors, scaled), the drag threshold and icon exclusion, the saved Fixed config, Auto placement clearing it, the menu label, and the reduced-motion plan.
- [ ] A no-takeover check if a slot is free; otherwise NOT verified.
- [ ] NOT verified (Lead with Jason): the drag feel and look by eye.

## Handoff
Write `tasks/handoff/T17.md`: changed, verified, NOT verified, requests. List low-risk gaps instead of polishing.
