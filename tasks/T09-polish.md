# T09: Polish (softer expand, stacked clock)

Wave 5 (Harden). Worktree of its own, one builder.

- **Spec section:** SPEC #2 (expand animation; see DECISIONS #31) and SPEC #8 (clock), STYLE "Motion".
- **Owns (only files it may edit):** `src/routes/+page.svelte`, `src/lib/dockState.ts`, `src/lib/dock/Clock.svelte`, `src/lib/dock/clockFormat.ts`, `src/lib/clock.ts`, `src/styles/tokens.css`, plus test files beside them.
- **Don't touch:** `docs/*`, `STATUS.md`, `tasks/*` (except your handoff), the manifests, everything in `src-tauri/`, and the other dock slots. Request anything else in the handoff, including the STYLE.md wording.
- **Needs:** main at e562895 or later.

## Goal
Jason, after the two-monitor test: "the current expand animation just seems a tiny bit harsh. I kind of wanted to look a little bit nicer", and "I think we can stack the time and the date."

## Do
1. **Softer expand (and collapse).**
   - **Find what reads as harsh first, and write it down.** Suspects:
     - `animateTo` sets *both* contents to opacity 0 at the start, so there's a blank middle and then a pop.
     - The fast `cubic-bezier(.2,.8,.2,1)` ease, which does most of the move in the first frames.
     - The 150 ms duration.
     - The window region (`setDockShape`, SetWindowRgn) stepping every frame. It is aliased and lags one IPC hop behind the CSS.
   - **Then make it smooth.** For example:
     - A crossfade where the outgoing content fades out over the first part while the incoming fades in, so there's never a fully blank capsule.
     - A gentler ease-out (e.g. `cubic-bezier(.32,.72,0,1)`).
     - About 220–260 ms for expand, with the first frame still moving at once.
     - A slightly quicker collapse.
     - The pill's text and glyph sliding a few px, not just fading.
   - **Rules:**
     - No spring or bounce (STYLE "Never").
     - Keep reduced motion as an opacity-only crossfade.
     - Keep "nothing ticks at rest".
     - All values go in tokens.
   - **Region stepping:** if it is visibly stepping or lagging, look at whether the region can lead the CSS, for example by setting it to the target's bounding size once at the start of an expand. Region code in Rust is not yours: request it in the handoff, with evidence.
2. **Stacked clock.**
   - The time goes on top and the date below it, in smaller `--text-dim` type. The separator between them goes.
   - Both lines are centred in the dock height. The time uses tabular numbers, and the width stays fixed across minute changes, so the dock never changes width.
   - Hover, the tooltip and the calendar click are unchanged.
   - New size tokens if needed (e.g. `--fs-clock-stacked`, `--fs-date-stacked`).
   - The pill's clock stays as it is, unless the stacked version fits the pill height cleanly. Say which you chose.

## Rules
- **Only `DRIFTBAR_NO_TAKEOVER=1` launches.** Single instance: check no other `driftbar.exe` is running first, and close yours promptly.
- Idle CPU and RAM must not regress: about 105–112 MB and 0% CPU at rest.

## Done when
- [ ] `npm test` and `npm run check` pass (show the output), with tests for any new pure timing or format logic (crossfade curve, clock width).
- [ ] Release exe, no-takeover: dock and pill look right, and the debug log has no errors. Write down the old and new animation values.
- [ ] NOT verified (Lead with Jason): the feel of the animation by eye, and the 60 fps recording (no blank or white frame).

## Handoff
Write `tasks/handoff/T09.md`: what changed, what you verified (commands and output), what you did NOT verify, and requests for files you don't own.
