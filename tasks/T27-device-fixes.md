# T27: M3 device-test fixes (clipped vertical clock, dock too big on the big monitor)

Milestone 3, after the merge. Worktree of its own, one builder. Two bugs from Jason's takeover-on device test on 2026-11-22.

- **Spec section:** `docs/SPEC-M2.md` #4 (vertical dock), DECISIONS #37 (per-monitor dock scale), `docs/STYLE.md` "Vertical dock" and "Glances".
- **Owns (only files it may edit):** `src/lib/dock/Clock.svelte`, `src/lib/dock/NowStack.svelte` (only if it causes the clipping), `src/lib/dockState.ts` (`dockScaleFor` and its tests), `src/routes/+page.svelte` (only where it computes the dock scale), `src/styles/tokens.css` (the scale and clock tokens), tests beside them, `tasks/handoff/T27.md`.
- **Don't touch:** `glide.rs`, `placement.rs`, the backend, `docs/*`, `STATUS.md`.
- **Needs:** main at the commit that adds this file, or later.

## Bugs
1. **The time is clipped in the vertical dock.** Jason: "The time is getting clipped off in the vertical one." The info island at the top of the B Split pair cuts off the clock. Find out why: is it only two-digit hours ("10:44", "12:05"), the AM/PM, the dock scale on m1 (0.8 × 56 px), or the new glance tiles changing the island's width? Check whether main before M3 (`32f7892`) clips the same time too. **Rule B2 applies only to bug 2**, but still write a test that fails before the fix (a width check at the worst-case time string, for example "12:59", at both scales).
2. **Second report: the dock still looks far too big on the big monitor** (m1, 2880×1800 at 175%), and fine on the small one (m0, 1080p at 100%). DECISIONS #37 tried a fixed 0.8× on monitors at ≥ 1.5 scaling; Jason says it "still looks way too big". **This is a second report (rule B2):** reproduce it as numbers first (the dock's physical size and its share of the screen on each monitor), state the root cause in one sentence, write a failing test, then fix it.
   - Likely root cause to confirm or reject: the scale is a fixed step chosen by the scaling factor, not by how big the dock looks next to the screen. The fix should size the dock so it looks about the same on both monitors (for example, the same share of the work-area height as on m0, or the same physical size computed from the monitor's DPI and pixel size), still from tokens, and still tunable.
   - Report the physical sizes before and after for both monitors (dock height and width in mm or in screen-percent), so the Lead and Jason can judge.

## Rules
- Tokens only. No polish beyond these two bugs.
- `DRIFTBAR_NO_TAKEOVER=1` launches only. **Jason's Driftbar is running with the takeover on. Never stop it.** Single instance means your launch will exit; if you need a live run, use the scratch-identifier trick from `tasks/handoff/T24.md` (a `--config` override with another identifier and dev port), or read the real dock's DOM over WebView2 remote debugging as T25 and T26 did. The dock excludes itself from screen capture.
- My own tools see a stale copy of `%APPDATA%\Driftbar`. If yours do too, read `debug.log` through a terminal command.

## Done when
- [ ] `npm test` and `npm run check` pass, with a test for each bug that fails on main.
- [ ] Bug 1: the vertical clock shows the full time at "12:59" at scale 1.0 and at the m1 scale. Show measurements or screenshots.
- [ ] Bug 2: the numbers before and after on both monitors, the root cause in one sentence, and the new rule.
- [ ] `tasks/handoff/T27.md`: changed, verified, NOT verified.
