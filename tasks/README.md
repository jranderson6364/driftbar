# Milestone 1 task plan

Milestone 1 = SPEC.md "I can hide the taskbar". T01 (vertical slice) is merged. The remaining features ship in three waves. Within a wave, no two tasks share a file.

```
 Wave 1            Wave 2 (parallel, 3 builders)            Wave 3
 ┌──────────┐      ┌───────────────────────────────┐        ┌─────────────────────────────┐
 │ T02      │ ───► │ T03 Apps + open windows (#4,#5)│ ─────► │ T04 Search/Start, power,    │
 │ Seams    │      │ T05 Widgets (#8,#9,#10)        │        │     hotkey (#6,#7)          │
 │ (shared  │ ───► │ T06 Fullscreen + login +       │        │  needs T03's app index      │
 │  files)  │      │     daily log (#3,#12)         │        └─────────────────────────────┘
 └──────────┘      └───────────────────────────────┘
      │                     ▲
      └── Lead: STYLE.md / tokens.css legibility fix (CSS glass over white) before wave 2 starts
```

| Task | Wave | SPEC | Owns (summary; exact list in the task file) | Needs |
|---|---|---|---|---|
| T02 Seams | 1 | (enables all) | `lib.rs`, `Cargo.toml`/`Cargo.lock`, `package.json`/lock, `tauri.conf.json`, capabilities, `+page.svelte`, `ipc` split, new `config.rs`, `backdrop.rs`, stub files for every wave-2/3 module | T01 |
| T03 Apps + windows | 2 | #4, #5 | `apps.rs`, `window_list.rs`, `src/lib/dock/Apps.svelte`, `src/lib/ipc/apps.ts` (+ tests) | T02 |
| T05 Widgets | 2 | #8, #9, #10 | `status.rs`, `media.rs`, `src/lib/dock/{Clock,Status,NowPlaying}.svelte`, `src/lib/ipc/widgets.ts` (+ tests) | T02 |
| T06 System | 2 | #3, #12 | `windows.rs`, `dock_state.rs`, `autostart.rs`, `runlog.rs`, `src/lib/ipc/system.ts` (+ tests) | T02 |
| T04 Search | 3 | #6, #7 | `search.rs`, `power.rs`, `hotkey.rs`, `src/routes/search/+page.svelte`, `src/lib/dock/SearchButton.svelte`, `src/lib/ipc/search.ts` (+ tests) | T02, T03 |

## Rules for every builder in this milestone
- **Never take over Jason's taskbar while testing.** Run with `DRIFTBAR_NO_TAKEOVER=1` (added by T02): the dock runs, the taskbar is untouched. Builders verify with unit tests plus a no-takeover run. The Lead runs **one integrated device test per wave**, after merging, with Jason (gate W).
- Only one Driftbar can run at a time (single instance). Close yours when you're done.
- A missing crate, `windows` feature, plugin or permission is a **handoff request**, not an edit. T02 pre-adds what the plan needs.
- Config: read and write only your own top-level key through `config.rs` (`config::get(key)` / `config::set(key, value)`). Never rewrite the whole file.
- UI: tokens only (`src/styles/tokens.css`, docs/STYLE.md). Request token changes in the handoff.
- End with `tasks/handoff/Txx.md`: changed, verified (commands and output), NOT verified, requests.

## Lead work between waves
- **Before wave 2:** STYLE.md / tokens.css legibility fix for CSS glass (a stronger no-blur tint, dark and light), and drop `--shadow` (the clipped window cuts it off). Check it with Jason over a white page.
- **After wave 2:** a small integration commit for the `lib.rs` requests in the handoffs (the dock menu's autostart toggle, wiring the quit-restore log, any missing registrations), then the integrated device test with Jason, with the takeover on.
- **After wave 3:** the same, then gate W and the Harden phase (fresh review, the 60 fps recording).

# Milestone 2 waves: the moving dock (`docs/SPEC-M2.md`, approved 2026-11-17)
Slice done: T10 (capture, DECISIONS #33), T12 (glide, #34), T13 (two-capsule clip, #35). The spike code is on `claude/feat-t12-0986d8` (unmerged, reference only).

| Task | Wave | SPEC-M2 | Owns (summary; exact list in the task file) | Needs |
|---|---|---|---|---|
| T14 Foundation | 1 | #1 (monitor model, re-layout), #6 (glide), #4 (two-capsule clip) | `lib.rs`, `Cargo.toml`/lock, new `glide.rs`, `backdrop.rs`, `dock_state.rs`, `windows.rs`, `config.rs`, `src/lib/ipc/*`, `+page.svelte`, new stub `placement.rs` | slice |
| T15 Placement | 2 | #1 (follow the mouse), #2, #3, #5 | `placement.rs`, `capture.rs`, `src/lib/ipc/placement.ts` (+ tests) | T14 |
| T16 Vertical layout | 2 | #4, #6 (split and merge) | `src/lib/dock/*`, `src/routes/+page.svelte`, `tokens.css` (+ tests) | T14 |
| T17 Drag and menu | 3 | #7, reduced motion for #6 | per task file | T15, T16 |

Same builder rules as milestone 1 (above). Then one takeover-on device test with Jason on both monitors (gate W), then Harden.

# Milestone 3 waves: glances (`docs/SPEC-M3.md`, approved 2026-11-19)
Slice done: T21 (AI usage sources, merged), T22 (Google sign-in and reads, probe on `claude/feat-t22-14ba6e`, reference only). Style: STYLE "Glances" (usage B, Now stack D+B, DECISIONS #41). Open from the slice: the Google token day-8 check on 2026-11-27 (Lead).

```
 Wave 1             Wave 2 (parallel, 3 builders)
 ┌──────────┐       ┌───────────────────────────────────────────────┐
 │ T23      │ ────► │ T24 Google + glance backend (#1–#5, #7)       │
 │ Glance   │ ────► │ T25 AI usage reader + badge on icons (#6)     │
 │ seams    │ ────► │ T26 Now stack + hover cards UI (#2, #3, #5)   │
 └──────────┘       └───────────────────────────────────────────────┘
                     then Lead: integration, one takeover-on device test with Jason (gate W), Harden
```

| Task | Wave | SPEC-M3 | Owns (summary; exact list in the task file) | Needs |
|---|---|---|---|---|
| T23 Glance seams | 1 | (enables all) | `lib.rs`, `Cargo.toml`/lock, `tauri.conf.json` (card window), `config.rs`, `tokens.css`, `+page.svelte`, `src/lib/ipc/index.ts`, `search.rs` (one function made shared), stubs: `google.rs`, `ics.rs`, `glance.rs`, `ai_usage.rs`, `card.rs`, `src/lib/ipc/{glance,usage}.ts`, `src/lib/dock/NowStack.svelte`, `src/routes/card/+page.svelte` | slice |
| T24 Google + glance backend | 2 | #1, #2, #3, #4, #5, #7 | `google.rs`, `ics.rs`, `glance.rs` (+ tests), `src/lib/ipc/glance.ts` | T23 |
| T25 AI usage | 2 | #6, #7 | `ai_usage.rs` (+ tests), `src/lib/ipc/usage.ts`, `src/lib/dock/Apps.svelte`, new `src/lib/dock/UsageBadge.svelte` | T23 |
| T26 Glance UI | 2 | #2, #3, #5 (UI), STYLE "Glances" | `src/lib/dock/NowStack.svelte`, new glance components, `card.rs`, `src/routes/card/+page.svelte`, `src/lib/dock/devMock.ts` | T23 |

Same builder rules as milestones 1 and 2 (above). Wave 2 builders code against the T23 types: T24 and T25 emit events, T26 draws from the dev mock until the Lead integrates. One takeover-on device test with Jason after the merge.
