# Status: Driftbar

Only the Lead edits this file. Updated: 2026-11-19

**Lead:** Claude Code · **Operator:** Codex · **Rules:** docs/RULES.md

## Phase
| Phase | Gate met | Date |
|---|---|---|
| F Frame (VISION.md) | Yes, approved by Jason | 2026-11-16 |
| S Spec (SPEC.md + acceptance) | Yes, approved by Jason | 2026-11-16 |
| K Skeleton (run, test, secrets) | Yes: `scripts\dev.ps1` opens the window; `npm test` 3 web + 1 Rust pass; `npm run check` clean | 2026-11-16 |
| V Vertical slice on target | Yes: dock, pill and taskbar takeover verified on Jason's PC (T01, ba7fa5b). Open: 60 fps reveal recording; blur parked (no DWM blur on this PC) | 2026-11-17 |
| W Waves (milestone 1) | Yes: takeover-on device test with Jason passed on both monitors after T08 (taskbars hidden, pill, fullscreen, status clicks, quit restores; darker dock, softer rim, 300 ms collapse approved by eye) | 2026-11-17 |
| H Harden (review, regressions) | | |
| R Ship + retro | | |

## Milestone 2 (moving dock, docs/SPEC-M2.md)
| Phase | Gate met | Date |
|---|---|---|
| S Spec | Yes, approved by Jason | 2026-11-17 |
| K Style board (vertical dock) | Yes: Jason picked B Split (DECISIONS #34) | 2026-11-17 |
| V Slice (borderless capture, glide, vertical capsule) | Yes: capture (T10), glide incl. monitor crossing (T12) and B's two-capsule split (T13) passed; glide and split approved by Jason by eye | 2026-11-17 |
| W Waves (T14 → T15/T16 → T17) | All waves merged; T18 magnetic drag approved by Jason by eye (2026-11-19). Left for gate W: reduced motion by eye (optional) | |
| H Harden | Fresh review done (no blockers); T19 merged (e25e332). Takeover-on idle on the e25e332 + 0a54a54 build: 0.14% of one core, 132 MB private working set over 8 processes (under 150; above the old 99–122 band). Side search panel approved by Jason by eye (2026-11-19). Left: the drag edge hysteresis by eye, next time both monitors are connected | |

## Milestone 3 (glances, docs/SPEC-M3.md)
Runs alongside M2 hardening: the spec and the slice touch no file T19 owns. Waves wait for T19 to merge (they need `+page.svelte`, `tokens.css`).
| Phase | Gate met | Date |
|---|---|---|
| S Spec | Yes, approved by Jason (DECISIONS #40) | 2026-11-19 |
| K Style board (glances, usage mark on the Claude/Codex icons) | Yes: Jason picked usage B, event D, task B (DECISIONS #41, STYLE "Glances") | 2026-11-19 |
| V Slice (AI usage sources, Google sign-in that stays, one real event + task) | Step 1 (T21): Codex readable from local logs (probe run, 81% / 97% left); Claude via an opt-in status-line tee, opt-in line added to `~/.claude/statusline.ps1` 2026-11-19 (backup `statusline.ps1.bak-driftbar`; dry run with synthetic input passed). **Claude verified 2026-11-19 21:48:** after one terminal Claude Code message the tee wrote 5 h 20% used, resets 1:50am, matching `/usage` exactly. Only the 5 h window comes through (Enterprise plan: no `seven_day`). The file is written only after an API response, and this desktop Code tab session wrote none (it probably doesn't run the status line). Reader rule: never fall back to the desktop app's `plan-usage-history.json` for the number (it said 100% left while `/usage` said 80%); show "last seen" instead. Codex not yet compared with its usage page. Steps 2-3 (T22): sign-in persists (refresh ok in a new process, token in Credential Manager); 3 next events and the task lists match Google Calendar and Tasks (checked by the Lead in Chrome; the probe's #1 event was from a hidden calendar, hence DECISIONS #43). **Open: Testing-status tokens expire after 7 days** (token issued 2026-11-19 22:30; day-8 check 2026-11-27); the Personal user type is **not offered** for Jason's Gmail (tried 2026-11-19: only Internal / External; the empty project `driftbar-personal` was left unconfigured). **Published 2026-11-19 (DECISIONS #44):** home and privacy pages on https://jranderson6364.github.io/ (public repo `jranderson6364/jranderson6364.github.io`, verified in Search Console by meta tag), set on Branding with that authorized domain; the app is **In production**, unverified (1/100 users). Jason re-consented under production: new token issued **2026-11-19 22:48**, `--status` gives refresh ok in a new process. **Day-8 check on or after 2026-11-27:** `cargo run --example google_probe -- --status` (T22 worktree `src-tauri/`); refresh ok there closes gate V | |
| W Waves (T23 → T24/T25/T26) | Plan approved by Jason 2026-11-19; All waves merged 2026-11-22 plus Lead integration da7125d (card hold seam, Chrome links, mock badges, stale wording): 160 + 328 tests, check clean. No-takeover run on real data: glance connected (3 calendars, 23 tasks), both usage badges set, card window ready. Takeover-on device test with Jason 2026-11-22 (release build of 5ae573f): found the vertical clock clipped and the dock still too big on m1 (T27); Alt+Space was taken by Gemini, moved Gemini to Alt+Shift+Space (DECISIONS #45). T27 merged 2026-11-22 (DECISIONS #46: dock scale from the screen height; vertical pair centred): 162 + 330 tests, check clean; release rebuilt for the device check. Jason checked T27 on the device: "Looks right". **Left for gate W: the rest of the device checklist** | |

## Current wave
| Task | Owner (session) | Branch | Owns | State | Notes |
|---|---|---|---|---|---|
| T01 slice (riskiest-assumption spike) | `t01-slice` (done) | merged to main as ba7fa5b (squash of 4fbd7d9) | see tasks/T01-slice.md | **merged** 2026-11-17 | npm test 13 + 22 and check pass on main. Not verified live: review fixes, baked `--disable-gpu`. Handoff: tasks/handoff/T01.md |
| T02 Seams (wave 1) | `t02-seams` (done) | merged to main as 9f4b9df (squash of 6d48061) | tasks/T02-seams.md | **merged** 2026-11-17 | Reviewed read-only; npm test 14 + 54, check clean. Seam reference: tasks/handoff/T02.md |
| T03 Apps + windows (wave 2) | background builder (done) | merged to main (squash of 200f4c1) | tasks/T03-apps-windows.md | **merged** 2026-11-17 | Reviewed; 48 + 122 tests. Not verified live: takeover-on, hung app, elevated windows. Notes: shared host exes, AUMID spoofing |
| T05 Widgets (wave 2) | background builder (done) | merged to main (squash of 31d1826) | tasks/T05-widgets.md | **merged** 2026-11-17 | Reviewed; 31 + 107 tests. Not verified live: now playing with real media, volume/mute timing, takeover-on. Request: pill 'playing' glyph (Lead) |
| T06 System (wave 2) | background builder (done) | merged to main (squash of aded9b5) | tasks/T06-system.md | **merged** 2026-11-17 | Reviewed; 14 + 92 tests. Not verified live: autostart, real YouTube/game, takeover-on (check Codex, Spotify, VS Code maximized give the pill) |
| T04 Search (wave 3) | background builder (done) | merged to main (squash of 22e9906) | tasks/T04-search.md | **merged** 2026-11-17 | Reviewed; 58 + 143 tests. Alt+Space registers. Not verified live: any real power action, opening a file result, takeover-on |
| T07 Harden (wave 4) | background builder (done) | merged to main as 3522e86 (squash of 9f4a186) | tasks/T07-harden.md | **merged** 2026-11-17 | Reviewed; 64 + 168 tests. Not verified: takeover-on recovery |
| T08 Takeover feedback (wave 4) | `t08-feedback` (done) | squash of claude/feat-t08-5620f9 (633e0e9) | tasks/T08-takeover-feedback.md | **merged** 2026-11-17 | Reviewed (restore-vs-tick race and per-kind re-hide budget fixed); 68 + 183 tests. Not verified: takeover-on on both monitors, tint and rim by eye, light theme |
| T09 Polish (wave 5) | `t09-polish` (done) | squash of claude/feat-t09-3b9c5b (173646a) | tasks/T09-polish.md | **merged** 2026-11-17 | 81 + 183 tests. **Feel and stacked clock approved by Jason by eye** (takeover on). Not verified: 60 fps recording, reduced motion live |
| T10 Capture spike (M2 slice step 1) | `t10-capture` (done) | squash of claude/feat-t10-ed8d26 (a901ab1) | tasks/T10-capture-spike.md | **merged** 2026-11-17 | Passed: GDI half-size, 7.8/16.4 ms, +0 MB, no border possible (DECISIONS #33) |
| T11 Vertical style board (M2 K) | `t11-board` (done) | branch claude/feat-t11-8b3888 (bedfc9d), not merged | tasks/T11-vertical-board.md | **done** | Jason picked B; written into STYLE.md |
| T12 Glide spike (M2 slice steps 2–3) | `t12-glide` (done) | branch claude/feat-t12-0986d8 (9b891d3), not merged | tasks/T12-glide-spike.md | **done** | (a) SetWindowPos: 120 Hz, 0 frames > 25 ms, 105–117 MB. **Jason watched: smooth, including the monitor crossing** (plain move, no fade needed). Open: B's two-part clip |
| T13 Split clip (M2 slice step 3) | `t12-glide` (done) | claude/feat-t12-0986d8 (e1d5b9e), not merged | tasks/T13-split-clip.md | **done** | Two backdrop sprites + union region: 0 mismatches, ≤ 14.5 ms frames, 104–120 MB. **Jason: looks right** (gap sharp, ends round, split clean) |
| T14 Foundation (M2 wave 1) | `t14-foundation` (done) | squash of claude/feat-t14-2535bf (8dc349f) | tasks/T14-foundation.md | **merged** 2026-11-17 | 89 + 225 tests; place test 0 mismatches; resting RAM 107–119 MB (per-orientation box). Lead fix: search opens beside the capsule. Not verified by eye: the orientation-change resize |
| T15 Placement (M2 wave 2) | `t15-placement` (done) | squash of claude/feat-t15-f7ca9f (8ee7072) | tasks/T15-placement.md | **merged** 2026-11-17 | Idle 99 MB; m1 pair 122 MB. Gaps listed in handoff. Not verified: choices by eye |
| T16 Vertical layout (M2 wave 2) | `t16-vertical` (done) | squash of claude/feat-t16-685050 (91f1b4b) | tasks/T16-vertical-layout.md | **merged** 2026-11-17 | Plus teleport (#36), 0.8× on m1 (#37), compact music (#38). Not verified by eye |
| Lead fixes after wave 2 | Lead + `t16-vertical` | main 336a9cc (search beside the expanded dock), f579ab8 (teleport decides the mode first) | | **merged, verified by Jason** | Both bugs from Jason's first run fixed and checked live |
| T17 Drag and menu (M2 wave 3) | `t17-drag` (done) | squash of claude/feat-t17-13b695 (cf33906) as 1dd3c15 | tasks/T17-drag-menu.md | **merged** 2026-11-18 | 112 + 256 tests. Drag overlay lives only during a drag. Jason tried it: drag and Auto placement work; outlines to be replaced by T18 |
| T18 Magnetic drag (M2 follow-up) | `t18-magnetic-drag` (done) | squash of claude/feat-t18-dba34c (521a277) as 02f9748 | tasks/T18-magnetic-drag.md | **merged** 2026-11-18 | 112 + 263 tests. Overlay removed. **Drag feel approved by Jason** (plus a 1 s hold before the shrink after a drop, fd9389d). Gaps in handoff |
| T19 Harden M2 (phase H) | `t19-harden-milestone-2` (done) | squash of claude/festive-boyd-c00908 (43dd1d8) as e25e332 | tasks/T19-harden-m2.md | **merged** 2026-11-19 | Fresh review 2026-11-19: no blockers; one cheap drag-loop hardening plus six known gaps |
| T20 Glance style board (M3 K) | `t20-glance-board` | claude/feat-t20-019501 (c4778f8), not merged | tasks/T20-glance-board.md | **done** | Jason picked B / D / B; written into STYLE.md |
| T21 AI usage spike (M3 V step 1) | `t21-ai-usage` (done) | squash of claude/feat-t21-a4f4aa (b2af3cb) as b2a7679 | tasks/T21-ai-usage-spike.md | **merged** 2026-11-19 | Codex: rollout logs via `state_5.sqlite`. Claude: status-line tee, verified against `/usage`. 5-hour window only (DECISIONS #42) |
| T22 Google sign-in spike (M3 V steps 2–3) | `t22-google-signin` (done) | claude/feat-t22-14ba6e (54d6441), not merged | tasks/T22-google-signin-spike.md | **done** | Probe `src-tauri/examples/google_probe.rs`, 9 tests, clippy clean. 7-day expiry per docs; options in tasks/handoff/T22.md |
| T23 Glance seams (M3 wave 1) | `t23-glance-seams` (done) | squash of claude/feat-t23-229169 (09cb106) | tasks/T23-glance-seams.md | **merged** 2026-11-21 | Freezes lib.rs, Cargo, config, tokens, +page.svelte, the card window, event types |
| T24 Google + glance backend (M3 wave 2) | `t24-google-glance` (done) | squash of claude/feat-t24-837d74 (44448de) as dcc919e | tasks/T24-google-glance.md | **merged** 2026-11-22 | Port of the T22 probe; refresh, override, offline |
| T25 AI usage (M3 wave 2) | `t25-ai-usage` (done) | squash of claude/feat-t25-81b357 (bece562) as be14ffa | tasks/T25-ai-usage.md | **merged** 2026-11-22 | Codex + Claude 5-hour readers, gauge badge on the two pins |
| T26 Glance UI (M3 wave 2) | `t26-glance-ui` (done) | squash of claude/feat-t26-0d71c4 (3e82b60) as 918fcfb | tasks/T26-glance-ui.md | **merged** 2026-11-22 | Now stack, vertical tiles, hover cards in a new `card` window |
| T27 M3 device-test fixes | `t27-device-fixes` | own worktree | tasks/T27-device-fixes.md | **merged** 2026-11-22 | Vertical clock clipped; dock still too big on m1 (second report, B2). Fixed, DECISIONS #46; Jason: "Looks right" on the device |

## Builds on device
| Tag | Date | What changed | Test result |
|---|---|---|---|
| (untagged) main 6796360, release, **takeover ON** | 2026-11-17 | T08: second taskbar, 300 ms collapse, darker dock, softer rim | Both monitors: no taskbar (log: secondary taskbars hidden=1; re-hide summaries, nothing skipped); new look and collapse approved by Jason ("Looks great") |
| (untagged) main 3522e86, release, **takeover ON** | 2026-11-17 | Device test with Jason | Main monitor: taskbar never appeared (bottom edge, Win key); Codex, Spotify, VS Code maximized gave the pill; YouTube fullscreen hid the dock and pill; all four status clicks opened the right place; quit restored auto-hide. Log re-hid the tray about every 5 s during the flyout clicks, not seen by Jason. **Other monitor: taskbar still visible** (T08) |
| (untagged) main 3522e86, release, no-takeover | 2026-11-17 | M1 + T07 hardening | 5 min idle: **105.4 MB**, **0.000% CPU**; Backdrop glass; dock ready 114 ms (deadline 5 s, takeover kept); Alt+Space registered; taskbar untouched. Takeover-on NOT tested |
| (untagged) main 5aaece8, release, no-takeover | 2026-11-17 | All of M1 (T01–T06) integrated | 10 min idle: **108.6 MB** private WS across 8 processes, **0.000% CPU**/60 s; glass Backdrop (real blur); dock shown 117 ms after launch; hotkey Alt+Space registered; 223-app index in 600 ms; taskbar untouched. Takeover-on NOT tested |

## Overnight run (2026-11-17)
The advisor is gpt-6-astra via Codex CLI (read-only); questions and answers go in the Lead's scratchpad. Rules: DECISIONS #22. Plan: merge T02 → start T03/T05/T06 → review and merge each → start T04 → review and merge → integrated no-takeover build plus backdrop RAM/CPU → morning report.

## Blocked on Jason
- **Read tasks/MORNING-2026-11-17.md first.** Takeover-on device test (gate W), startup-failure test, Lock, the start-at-sign-in toggle, the 60 fps recording, resetting runs.log, and confirming the advisor's decisions #23–#26.
