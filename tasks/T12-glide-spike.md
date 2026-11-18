# T12: Slice steps 2–3, glide the backdrop dock and a vertical capsule (spike)

Milestone 2, phase V. Worktree of its own, one builder. This is a spike behind a switch. With the switch off, the app behaves exactly as it does today.

- **Spec section:** `docs/SPEC-M2.md` #6 (smooth glide, ≤ 400 ms, no flicker) and #4 (vertical capsule); Vertical slice steps 2 and 3.
- **Owns (only files it may edit):** `src-tauri/src/lib.rs`, `src-tauri/src/backdrop.rs`, `src/routes/+page.svelte`, a new `src-tauri/src/glide.rs`, plus test files beside them.
- **Don't touch:** `docs/*`, `STATUS.md`, `tasks/*` (except your handoff), `tokens.css`, the manifests, `taskbar.rs`, `capture.rs` and the other modules.
- **Needs:** main at 94b69e2 or later.

## Goal
Prove, on Jason's PC with `--disable-gpu`, that the real dock window can move smoothly between spots and monitors:
- with the composition backdrop blur, the capsule clip and the window region all intact;
- with no flicker, blank frame, white flash, or blur showing outside the capsule;
- and that a vertical capsule clips correctly.

If it can't be made smooth, say what breaks and what would fix it. That is a valid result.

## Do
1. **The `DRIFTBAR_GLIDE_SPIKE=1` switch.** When it's set, the dock cycles through test moves every 3 s:
   - bottom middle → bottom right → top middle → right edge (vertical) → bottom middle;
   - then once to the other monitor and back.
   - Use a fixed spot table for the spike. It's not the real placement.
2. **Glide.**
   - Animate the window position from Rust, on a timer at the display refresh or on DwmFlush, using the same curve as the front end, `cubic-bezier(.3,.7,.4,1)`, in about 350 ms.
   - Move the window, region and backdrop clip together each frame, so the blur never lags the capsule.
   - Compare at least two approaches and measure each:
     - (a) `SetWindowPos` per frame;
     - (b) a window sized to cover the whole path, with only the region and backdrop clip moving (the window stays still). This can't cross monitors, so say how a monitor change is handled.
   - Also consider DeferWindowPos and the composition visual's own offset animation, if available.
3. **Vertical capsule.** On the right-edge spot, the window and clip become a vertical capsule, about 56 px wide and as tall as the content (a placeholder column is fine). The morph between horizontal and vertical happens during the glide.
4. **Across monitors.** Between m0 (1920×1080 at 100%) and m1 (2880×1800 at 175%), handle the DPI change, so there's no wrong-size frame and no jump on arrival.
5. **Measure.** Collect:
   - the frame times during a glide (from your timer);
   - any frame where the region or the backdrop disagrees with the window position (log it);
   - CPU during a glide and at rest (still about 0% at rest);
   - RAM against about 96–112 MB.

## Rules
- **Only `DRIFTBAR_NO_TAKEOVER=1` launches**, plus `DRIFTBAR_GLIDE_SPIKE=1`. Single instance: check no other `driftbar.exe` is running, and close yours promptly.
- GDI capture can't see the backdrop. Visual smoothness is judged by Jason. Make the spike easy to watch, and tell the Lead exactly what to look for.
- With the switch off, behaviour and tests are unchanged.

## Done when
- [ ] `npm test` and `npm run check` pass (show the output).
- [ ] A table per approach: frame times, mismatches, CPU, and cross-monitor behaviour. A recommendation.
- [ ] NOT verified (Lead with Jason): smoothness and flicker by eye; a 60 fps recording if possible.

## Handoff
Write `tasks/handoff/T12.md`: changed, verified (commands and output), NOT verified, the recommendation, and exactly how the Lead runs it for Jason.
