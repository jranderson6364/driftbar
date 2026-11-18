# T15: Placement, deciding where the dock goes (M2 wave 2)

Wave 2, in parallel with T16. Worktree of its own, one builder. Rust only.

- **Spec section:** `docs/SPEC-M2.md` #1 (follow the mouse), #2 (eight spots, freest wins, hysteresis), #3 (capture, privacy, cost), #5 (window changes only, cooldown); DECISIONS #32, #33.
- **Owns:** `src-tauri/src/placement.rs`, `src-tauri/src/capture.rs`, `src-tauri/Cargo.toml` (to drop the T10 D3D/WGC features gdi2 doesn't need, and add any it does), new `src/lib/ipc/placement.ts` if the page needs anything, plus test files beside them.
- **Don't touch:** `glide.rs`, `dock_state.rs`, `windows.rs`, `lib.rs`, `+page.svelte`, `src/lib/dock/*` (T16), `docs/*`, `STATUS.md`, `tasks/*` (except your handoff). Request anything else.
- **Needs:** main at 9d0e5de or later. **The seam contract for T15 is in `tasks/handoff/T14.md`**: move the dock only with `dock_state::place`, read `windows::monitors()`, `glide::snapshot()` and `config::placement()`.

## Do
1. **Capture** (`capture.rs`): move T10's gdi2 grab (StretchBlt to half size) behind `capture_monitor(&Monitor) -> Option<Thumbnail>`. Run it on a worker thread, never the UI or WinEvent thread. Frames stay in memory only. Exclude Driftbar's windows from the capture with `WDA_EXCLUDEFROMCAPTURE` on the dock and search windows (request the one-line `lib.rs` change if needed). Use `dock_state::Spot` instead of capture's own `Spot`.
2. **Busy score** (`placement.rs`, pure): per spot, combine the capture score with **window overlap** (the visible top-level windows on that monitor against the spot's real rect, from `glide::layout`/`rest_frame`, with option B's pair on the sides). Black protected video counts as busy through the overlap. Retune `ScoreParams` against gdi2 frames.
3. **Choose** (`placement::choose`, pure): the lowest score wins, with ties and a fully busy screen going to bottom middle. Move only if the new spot beats the current one by a clear margin (hysteresis). Respect `config::placement()`: `Fixed` means never move on that monitor.
4. **Triggers** (`placement::init`):
   - WinEvent create, destroy, move/size end and foreground on the dock's monitor. **Never a timer.**
   - Debounce 300 ms, then evaluate.
   - At least 3 s between moves (`--t-place-cooldown` from tokens if you can read it; otherwise a constant, and say so).
5. **Follow the mouse:** the pointer stays on another monitor for 1.5 s, and the dock goes to that monitor's chosen spot (or its Fixed spot). Poll the cursor only while the pointer is off the dock's monitor (for example, on a low-cost timer that starts when it leaves and stops when it returns), or use a mouse-move hook. Whichever you pick, nothing may tick while the pointer is on the dock's monitor. Measure it.
6. **Never move** while the pointer is over the dock (compare against `glide::capsule_on_screen()`), the search panel is open, or a drag is running (T17 will set a flag: expose `placement::set_drag(bool)`).
7. **Debug log:** one line per evaluation (trigger, the 8 scores, the choice, and why it stayed or moved). Never pixels.

## Rules
- `DRIFTBAR_NO_TAKEOVER=1` launches only. Single instance: check first, and close yours promptly. No registry or admin changes. Never save or show a screenshot of Jason's screen.
- Idle cost: with no window activity, 0% CPU and RAM in the 96–119 MB band.

## Done when
- [ ] `npm test` and `npm run check` pass (show the output), with tests for the score, choose and hysteresis, the cooldown, the dwell, Fixed mode, and the never-move rules.
- [ ] Release, no takeover: open, move and maximize some windows (your own Notepad), and show the log of evaluations and moves. Also a mouse dwell on m1 (a scripted cursor move is fine), and the measured idle CPU and RAM.
- [ ] NOT verified (Lead with Jason): whether the choices feel right.

## Handoff
Write `tasks/handoff/T15.md` (changed, verified, NOT verified, requests), with no full-review loop: list low-risk gaps instead of fixing them all.
