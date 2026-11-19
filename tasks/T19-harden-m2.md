# T19: Harden milestone 2 (phase H)

One builder, in its own worktree. This task fixes what the fresh review found blocking, and the known gaps worth fixing, before Driftbar becomes Jason's daily taskbar. **Only what's listed here.** List anything else you notice as a gap; don't fix it.

- **Spec:** `docs/SPEC-M2.md`, DECISIONS #32–#39. Gate H (`docs/RULES.md` §2): a fresh review is done, every repeat bug has a regression test, and nothing on the daily path is "not verified on device".
- **Owns:**
  - `src-tauri/src/placement.rs`
  - `src-tauri/src/drag.rs`
  - `src-tauri/src/glide.rs` (only for the items below)
  - `src-tauri/Cargo.toml` (the stale example only)
  - `src/routes/+page.svelte` (only the drag and menu parts)
  - `src/styles/tokens.css` (new tokens)
  - test files beside them
  - any file named in a review blocker below
- **Don't touch:** `taskbar.rs` (unless a blocker below names it), `capture.rs` (unless named), `search.rs`, the slot components, `docs/*`, `STATUS.md`, `tasks/*` (except your handoff).
- **Needs:** main at the commit that adds this file, or later. Read `tasks/handoff/T15.md` (Gaps), `T17.md` and `T18.md` (Low-risk gaps).

## Do
### A. Review blockers
See the "Review blockers" section at the end (filled in by the Lead). Fix each one, with a test that fails before the fix.

### B. Known gaps worth fixing
1. **Monitor-boundary hysteresis in a drag** (T18 gap 1). A pointer jittering across the m0/m1 edge re-teleports each time. Require the pointer to be a small distance past the edge (about 24 logical px), or on the new monitor for about 150 ms, before the cross-monitor teleport. Test it.
2. **Debounce max-wait** (T15 gap 1). Under a continuous stream of window events, still evaluate at least every 2 s (a max-wait cap). The 3 s cooldown between moves stays. Test it with fake time.
3. **Re-evaluate when a block clears** (T15 gap 2). When the pointer leaves the dock or search closes on the dock's monitor, and a trigger arrived while it was blocked, evaluate once (debounced as usual). No new timers at rest. Test it.
4. **Long right-press cancel opens the menu** (T17 gap 6). A right-button cancel of a drag must not open the dock menu on button-up, however long the press. Test it in the pure logic if possible.
5. **Tokens for the placement timings** (T15 request 1). Add `--t-place-cooldown: 3000ms` and `--t-monitor-follow: 1500ms` to `tokens.css`, with a comment that they mirror `placement::COOLDOWN` and `FOLLOW_DWELL`. Add a test that the constants and tokens match: read `tokens.css` at test time from Rust, or have a web test read both.
6. **The stale capture spike example in `Cargo.toml`** (T15 gap 9). Remove it if nothing uses it.

### C. Measure (no fix unless it's a blocker)
- Idle with no window activity for 5 min, no takeover: CPU and private RAM (the budget is < 1% and < 150 MB; the band today is 99–122 MB).
- CPU while the mouse moves for 20 s on m0, compared with main at 48540aa built the same way, to see whether the cursor hook costs more than M1 did (T15 gap 6). Report the numbers only.

## Rules
- `DRIFTBAR_NO_TAKEOVER=1` launches only. Single instance: **Jason's Driftbar is probably running. Never stop it.** If it holds the slot, run the unit tests, skip the live steps and mark them NOT verified. The Lead measures with Jason.
- No registry, theme or admin changes. Never save or show screen pixels.
- No polish. One pass: fix, test, hand off.

## Done when
- [ ] `npm test` and `npm run check` pass (show the output), with a new test for every item in A and B.
- [ ] The measurements in C, or NOT verified with the reason.
- [ ] `tasks/handoff/T19.md`: changed, verified, NOT verified, gaps.

## Review blockers
The fresh read-only review (2026-11-19) found **no blockers**: taskbar restore, stuck states, threads at rest, config writes and privacy are all clean. Fix this one cheap hardening it raised:

1. **The drag thread's `DwmFlush` has no upper bound** (`drag.rs` around line 374). The 60 s `MAX_DRAG` is checked after it. If the flush ever blocked indefinitely, `DRAGGING` would stay set. That would freeze auto placement and disable the dock menu, including "Quit and restore taskbar". Check `MAX_DRAG` (and the button state) before the flush, and when there are no frames to post, sleep about 8 ms instead of flushing. Test the loop's decision logic in pure form.

Context only, no fix: a drag that starts during a placement capture can have `place()` end its follow. It recovers: the follow restarts after the glide, and the drop saves the right spot.
