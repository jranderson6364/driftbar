# T13: Slice step 3, option B's two-piece clip (spike, continues T12)

Milestone 2, phase V. Done by the T12 builder on its branch (`claude/feat-t12-0986d8`), behind the same `DRIFTBAR_GLIDE_SPIKE=1` switch.

- **Spec section:** `docs/SPEC-M2.md` #4 and #6, Vertical slice step 3; `docs/STYLE.md` "Vertical dock" (option B, DECISIONS #34).
- **Owns:** the T12 files (`src-tauri/src/glide.rs`, `src-tauri/src/backdrop.rs`, `src-tauri/src/lib.rs`, `src/routes/+page.svelte`), plus test files beside them.
- **Needs:** T12's branch. Merge main into it first, since main has docs-only commits since then.

## Goal
Prove that the vertical dock can be **two capsules**, each with real blur and nothing between them:
- an info island 56 × about 177 px on top,
- an 8 px gap,
- the main capsule 56 × about 577 px below.

It must glide and morph with the same smoothness as T12's single capsule.

## Do
1. **Two-part shape.**
   - The window region is the union of two round rects (`CombineRgn` RGN_OR).
   - The backdrop clip covers both: a `CompositionGeometricClip` over a path or `CompositionContainerShape`, or two backdrop sprites, one per capsule. Pick and measure.
   - The 8 px gap shows the desktop, unblurred.
2. **Spike sequence:**
   - Add the right-edge spot as the B pair, then the same pair on the left edge.
   - Morph: the horizontal bottom dock **splits** into the two capsules during the glide, as in STYLE.md: the island grows out and moves up.
   - Also run the vertical pill → B expand: the pill is the main capsule only, and the island grows out of it and slides up.
3. **Measure as in T12:** frame times, mismatches (each capsule's region box against its clip), CPU during morphs and at rest, and RAM against about 105–117 MB.

## Rules
As in T12: `DRIFTBAR_NO_TAKEOVER=1` only, single instance, close promptly, no registry or admin changes. With the switch off, nothing changes.

## Done when
- [ ] `npm test` and `npm run check` pass (show the output).
- [ ] Numbers for the split morph and the pill expand. If the clip approaches differed, a recommendation.
- [ ] NOT verified (Lead with Jason): by eye, there's no blur in the gap, the capsule ends stay round, and nothing flickers during the split.

## Handoff
Append a "T13" section to `tasks/handoff/T12.md` with exact run steps for the Lead.
