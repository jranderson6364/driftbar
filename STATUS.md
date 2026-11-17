# Status: Driftbar

Only the Lead edits this file. Updated: 2026-11-16

**Lead:** Claude Code · **Operator:** Codex · **Rules:** docs/RULES.md

## Phase
| Phase | Gate met | Date |
|---|---|---|
| F Frame (VISION.md) | Yes, approved by Jason | 2026-11-16 |
| S Spec (SPEC.md + acceptance) | Yes, approved by Jason | 2026-11-16 |
| K Skeleton (run, test, secrets) | Yes: `scripts\dev.ps1` opens the window; `npm test` 3 web + 1 Rust pass; `npm run check` clean | 2026-11-16 |
| V Vertical slice on target | Yes: dock, pill and taskbar takeover verified on Jason's PC (T01, ba7fa5b). Open: 60 fps reveal recording; blur parked (no DWM blur on this PC) | 2026-11-17 |
| W Waves (milestone 1) | | |
| H Harden (review, regressions) | | |
| R Ship + retro | | |

## Current wave
| Task | Owner (session) | Branch | Owns | State | Notes |
|---|---|---|---|---|---|
| T01 slice (riskiest-assumption spike) | `t01-slice` (done) | merged to main as ba7fa5b (squash of 4fbd7d9) | see tasks/T01-slice.md | **merged** 2026-11-17 | npm test 13 + 22 and check pass on main. Not verified live: review fixes, baked `--disable-gpu`. Handoff: tasks/handoff/T01.md |
| T02 Seams (wave 1) | `t02-seams` (done) | merged to main as 9f4b9df (squash of 6d48061) | tasks/T02-seams.md | **merged** 2026-11-17 | Reviewed read-only; npm test 14 + 54, check clean. Seam reference: tasks/handoff/T02.md |
| T03 Apps + windows (wave 2) | background builder (done) | merged to main (squash of 200f4c1) | tasks/T03-apps-windows.md | **merged** 2026-11-17 | Reviewed; 48 + 122 tests. Not verified live: takeover-on, hung app, elevated windows. Notes: shared host exes, AUMID spoofing |
| T05 Widgets (wave 2) | background builder (done) | merged to main (squash of 31d1826) | tasks/T05-widgets.md | **merged** 2026-11-17 | Reviewed; 31 + 107 tests. Not verified live: now playing with real media, volume/mute timing, takeover-on. Request: pill 'playing' glyph (Lead) |
| T06 System (wave 2) | background builder (done) | merged to main (squash of aded9b5) | tasks/T06-system.md | **merged** 2026-11-17 | Reviewed; 14 + 92 tests. Not verified live: autostart, real YouTube/game, takeover-on (check Codex, Spotify, VS Code maximized give the pill) |
| T04 Search (wave 3) | background builder (done) | merged to main (squash of 22e9906) | tasks/T04-search.md | **merged** 2026-11-17 | Reviewed; 58 + 143 tests. Alt+Space registers. Not verified live: any real power action, opening a file result, takeover-on |
| T07 Harden (wave 4) | background subagent builder (Lead session) | own worktree, from main | tasks/T07-harden.md | in progress (2026-11-17) | M1 integration findings 1–4 (DECISIONS #27) |

## Builds on device
| Tag | Date | What changed | Test result |
|---|---|---|---|
| (untagged) main 5aaece8, release, no-takeover | 2026-11-17 | All of M1 (T01–T06) integrated | 10 min idle: **108.6 MB** private WS across 8 processes, **0.000% CPU**/60 s; glass Backdrop (real blur); dock shown 117 ms after launch; hotkey Alt+Space registered; 223-app index in 600 ms; taskbar untouched. Takeover-on NOT tested |

## Overnight run (2026-11-17)
The advisor is gpt-6-astra via Codex CLI (read-only); questions and answers go in the Lead's scratchpad. Rules: DECISIONS #22. Plan: merge T02 → start T03/T05/T06 → review and merge each → start T04 → review and merge → integrated no-takeover build plus backdrop RAM/CPU → morning report.

## Blocked on Jason
- 60 fps reveal recording: release build, maximize a window, record the bottom center at 60 fps, hover the pill 3 times (≤ 9 frames, no white frame).
