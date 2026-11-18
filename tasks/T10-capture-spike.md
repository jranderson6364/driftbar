# T10: Slice step 1, borderless screen capture and busy score (spike)

Milestone 2, phase V. Worktree of its own, one builder. Runs while T09 is in progress (no shared files).

- **Spec section:** `docs/SPEC-M2.md` #3 (and the busy score behind #2). This is slice step 1, "borderless capture cost".
- **Owns (only files it may edit):**
  - `src-tauri/src/capture.rs` (new) and its tests.
  - `src-tauri/examples/capture_spike.rs` (new).
  - `src-tauri/Cargo.toml`, only to add `windows` crate features or dev-dependencies the capture needs.
  - `src-tauri/src/lib.rs`, only a `mod capture;` line, plus `#[allow(dead_code)]` if clippy needs it. Nothing calls it from the app yet.
- **Don't touch:** `docs/*`, `STATUS.md`, `tasks/*` (except your handoff), the front end (T09 is working there), and every other Rust module.
- **Needs:** main at 75e563b or later.

## Goal
Find out, on Jason's PC, whether Driftbar can capture one monitor, shrink it to a small grayscale thumbnail and score the eight spots:
- **without** Windows drawing its yellow capture border,
- **without** a consent prompt each time,
- **cheaply** (SPEC-M2 #3: ≤ 20 ms CPU per evaluation).

This decides how M2 places the dock. Answer it with numbers, not guesses.

## Do
1. **Try the candidate APIs:**
   - Windows.Graphics.Capture for a monitor (`GraphicsCaptureItem` for an HMONITOR via `IGraphicsCaptureItemInterop::CreateForMonitor`), one frame, with `GraphicsCaptureSession.IsBorderRequired = false`. Note what `GraphicsCaptureAccess::RequestAccessAsync(Borderless)` does on build 26300.
   - DXGI Desktop Duplication (`IDXGIOutput1::DuplicateOutput`), one frame.
   - Optionally, GDI `BitBlt` as a baseline. GDI can't see the backdrop, which is fine here because the dock is excluded anyway.
   - Record for each:
     - whether a border or prompt can appear,
     - the time to the first frame, and the time per frame once set up,
     - the CPU time and the memory added,
     - whether it works under `--disable-gpu` conditions (the capture is separate from WebView2; say so).
2. **Shrink and score.**
   - Shrink to about 64×36 grayscale. For each of the eight spot rectangles (bottom L/M/R, top L/M/R, left and right middle; the dock is about 560×56 horizontal, rotated on the sides), compute a busy score: edge density plus variance.
   - Make the scorer a pure function in `capture.rs`, with tests on synthetic images: a flat image is free, text-like stripes are busy, a busy region is localized correctly.
3. **Exclusion.**
   - Check that `SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)` on a test window of your own keeps it out of the frame with each API.
   - Don't change the real dock.
4. **Spike binary.** `cargo run --release --example capture_spike` captures the primary monitor (and the second, if present) 20 times with each API, prints a timing table and the eight scores, and writes **nothing** to disk except an optional `--dump` debug thumbnail.
   - **Never run with `--dump`** on Jason's screen without his OK.

## Rules
- **Privacy:**
  - Frames stay in memory, and nothing is saved, logged as pixels or sent anywhere.
  - The handoff reports numbers only, never screenshots of Jason's screen.
- **Consent:** if any API shows a Windows prompt (capture access), do **not** click it. Record exactly what appeared, then stop that path.
- Don't launch Driftbar itself (T09 may be testing). The spike is a separate exe.
- No registry, policy or admin changes.

## Done when
- [ ] `npm test` and `npm run check` pass (show the output), including the new scorer tests.
- [ ] A timing and border table per API from the spike (commands and output). The choice you recommend, with numbers.
- [ ] NOT verified (Lead with Jason): watching for the yellow border by eye while the spike runs (you can't be sure a border didn't flash). The Lead will run the spike while Jason watches.

## Handoff
Write `tasks/handoff/T10.md`: what changed, what you verified, what you did NOT verify, the recommendation, and requests.
