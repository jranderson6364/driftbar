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
