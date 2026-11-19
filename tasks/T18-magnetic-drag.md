# T18: Magnetic drag, no outlines (M2 follow-up)

One builder, in its own worktree. This task replaces the T17 outline overlay with a dock that follows the pointer and snaps to spots like a magnet.

- **Spec section:** `docs/SPEC-M2.md` #7 (amended) and DECISIONS #39. Jason's words after trying T17: rather than highlighting, "let me drag it", and when it gets close to a spot it "does the animation to be there". Make it look seamless.
- **Owns:**
  - `src-tauri/src/drag.rs`
  - `src-tauri/src/glide.rs` (a new follow path, plus anything the snap needs)
  - `src-tauri/src/lib.rs` (only the drag command wiring)
  - `src/routes/+page.svelte` (only the drag parts)
  - `src/lib/dock/dragHandle.ts`
  - `src/lib/ipc/drag.ts`
  - `src/styles/tokens.css` (new tokens)
  - test files beside them
- **Don't touch:** `taskbar.rs`, `capture.rs`, `search.rs`, `placement.rs` (except calls), the slot components, `docs/*`, `STATUS.md`, `tasks/*` (except your handoff).
- **Needs:** main at 36daecf or later. Read `tasks/handoff/T17.md` first: the drag thread, guard, `set_drag`, Fixed save and the menu all stay.

## Do
1. **Remove the overlay.** Delete the layered outline window, its region painting and its colour constants. Nothing drawn outside the dock.
2. **The dock follows the pointer.**
   - From the drag start, the dock moves with the cursor, keeping the grab offset (the point you pressed stays under the pointer).
   - It keeps its current orientation and size while free.
   - Use the glide engine's window path (SetWindowPos plus the region and backdrop clip the glide already keeps in step). Pace frames like the glide does (DwmFlush), so movement is smooth at 120 Hz on m0, not tied to a 60 Hz poll.
   - Keep the window box inside the pointer's monitor (clamp it), so the dock never hangs half off a screen.
3. **The magnet.**
   - **Snap:** when the free dock's centre comes within a snap radius of a spot's rest position (about 120 logical px, a token or constant), it glides into that spot with the normal glide (350 ms, morphing to vertical on the sides) and holds there.
   - **Release:** while it holds, the pointer can wander. When the pointer pulls beyond a release radius (larger than the snap radius, for hysteresis), it lets go. It catches back up to the pointer with a short ease (about 120–150 ms, no jump), then follows again, staying in the orientation it had.
   - A snap that starts while a catch-up or glide is running retargets smoothly (the engine already replays nested calls).
   - Side spots count only where the pair fits (as T17's `allowed_spots`).
4. **Other monitor.** When the pointer crosses to the other monitor, the dock teleports (the existing shrink-and-grow) to that monitor's nearest spot to the pointer, held there. From then on, the magnet logic runs on that monitor. This avoids dragging a window across a DPI change.
5. **Drop, cancel.**
   - **Drop while held:** it stays; save Fixed for that monitor (as now).
   - **Drop while free:** it glides to the nearest allowed spot, then saves Fixed.
   - **Esc or right-click:** it glides back to where the drag began; nothing is saved.
   - `set_drag(false)` and the page's `dock-drag end` still fire on every path, through the guard.
6. **Reduced motion** (animation effects off): following the pointer stays (it's under the user's hand). Snaps, catch-ups and the drop are instant jumps, no glide.

## Rules
- `DRIFTBAR_NO_TAKEOVER=1` launches only. Single instance: **Jason's Driftbar is probably running. Never stop it.** If it's running, do the unit tests and report; the Lead checks live with him.
- At rest nothing new is alive. Idle stays in the 99–122 MB band. During a drag, nothing ticks once the pointer is still and the dock is settled, if that's easy.
- Only blockers matter. List low-risk gaps in the handoff instead of polishing.

## Done when
- [ ] `npm test` and `npm run check` pass (show the output), with pure tests for:
  - follow with the grab offset and the clamp on both monitors (scaled);
  - snap and release with hysteresis;
  - the nearest allowed spot on a free drop;
  - the cross-monitor teleport target;
  - cancel returning home;
  - the reduced-motion plan.
- [ ] A no-takeover check if a slot is free; otherwise NOT verified.
- [ ] NOT verified (Lead with Jason): the feel by eye.

## Handoff
Write `tasks/handoff/T18.md`: changed, verified, NOT verified, requests, low-risk gaps.
