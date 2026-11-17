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
| T01 slice (riskiest-assumption spike) | Claude Code builder `t01-slice` (local_2c283f90) | `claude/feat-t01-2f4c37` (handoff at b6d33dc) | see tasks/T01-slice.md | in progress: takeover and pill verified; **RAM 363 MB vs < 150 target** (WebView2 GPU process 284 MB); GPU-flag A/B running | Measured on a release build, including WebView2 children. The 60 fps recording needs Jason or the Operator |

## Builds on device
| Tag | Date | What changed | Test result |
|---|---|---|---|

## Blocked on Jason
- Turn on Settings > Personalization > Colors > Transparency effects yourself (a builder can't act on relayed approval for a system setting). T01 is watching for it.
