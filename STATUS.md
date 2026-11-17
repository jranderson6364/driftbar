# Status: Driftbar

Only the Lead edits this file. Updated: 2026-11-16

**Lead:** Claude Code · **Operator:** Codex · **Rules:** docs/RULES.md

## Phase
| Phase | Gate met | Date |
|---|---|---|
| F Frame (VISION.md) | Yes, approved by Jason | 2026-11-16 |
| S Spec (SPEC.md + acceptance) | Yes, approved by Jason | 2026-11-16 |
| K Skeleton (run, test, secrets) | Yes: `scripts\dev.ps1` opens the window; `npm test` 3 web + 1 Rust pass; `npm run check` clean | 2026-11-16 |
| V Vertical slice on target | | |
| W Waves (milestone 1) | | |
| H Harden (review, regressions) | | |
| R Ship + retro | | |

## Current wave
| Task | Owner (session) | Branch | Owns | State | Notes |
|---|---|---|---|---|---|
| T01 slice (riskiest-assumption spike) | Claude Code builder `t01-slice` (local_2c283f90) | `claude/feat-t01-2f4c37` (at 4fbd7d9) | see tasks/T01-slice.md | **ready to merge** (4fbd7d9): review fixes in; squash test-merge onto main passes `npm test` (13 + 22) and `npm run check` | Takeover, pill, CPU pass. RAM passes with `--disable-gpu` (82.5 MB). Blur blocked by this PC (DWM renders none; old Intel driver?). 60 fps recording still pending |

## Builds on device
| Tag | Date | What changed | Test result |
|---|---|---|---|

## Blocked on Jason
- **Resume here after the restart (2026-11-17):** the Intel driver was updated to 32.0.101.7092 (from the 2022 driver). Before the restart, blur was still solid (`glass: Backdrop` attached, the dock drew solid). After the restart: open Start and check for blur, then run `scripts\glass-check.ps1 -Root <T01 worktree>` and look at the dock yourself (screen captures don't see the backdrop layer). Then decide on merging T01 (ready at 4fbd7d9).
- **Next (Jason chose driver first):** update the Intel Iris Xe graphics driver (current 30.0.101.1368, Jan 2022), reboot, then check that the Start menu shows blur. T01 merge waits for the blur re-test.
- Say "merge T01" (held for the driver check, per Jason).
- 60 fps reveal recording (after T01 merges).
- After the driver install + restart: `scripts\glass-check.ps1` (works once T01 is merged). Also try Power mode = Balanced (currently Best power efficiency).
