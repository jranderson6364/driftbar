# T05: Clock, status indicators, now playing

Wave 2. Own worktree and branch.

- **Spec section:** SPEC #8 (clock), #9 (Wi-Fi, volume and battery indicators), #10 (now playing). STYLE.md "Now playing", "Round buttons", the semantic colors.
- **Owns:** `src-tauri/src/status.rs`, `src-tauri/src/media.rs`, `src/lib/dock/Clock.svelte`, `src/lib/dock/Status.svelte`, `src/lib/dock/NowPlaying.svelte`, `src/lib/ipc/widgets.ts`, plus test files beside them. You may read `src/lib/clock.ts`, but put any new clock logic in `Clock.svelte` or a new `src/lib/dock/clockFormat.ts` you own.
- **Don't touch:** everything else (`lib.rs`, manifests, `+page.svelte`, `tokens.css`, `config.rs`).
- **Needs:** T02 merged.

## Goal
The three widgets work as SPEC #8–#10 say, are event-driven (no polling loops that would break < 1% CPU idle), and keep a fixed width so the dock never jumps.

## Steps (suggested)
1. `Clock.svelte`: time, plus the date on hover. Updates within 1 s of each minute change (reuse `msUntilNextMinute`). Click opens the Windows calendar/notification flyout (Win+N equivalent; find the supported way and document it).
2. `status.rs`: Wi-Fi connected state and signal (WLAN API notifications), volume level and mute (Core Audio endpoint volume callback), battery percent and charging (`GetSystemPowerStatus` + `WM_POWERBROADCAST`/power-setting notifications). Push events within 2 s of a change. Clicks: Wi-Fi/battery → Quick Settings, volume → the volume flyout if Windows 11 allows it, else Quick Settings (SPEC marks this not verified; report which works).
3. `media.rs`: GlobalSystemMediaTransportControlsSessionManager. Current session title, artist, art (as a data URL or a cached file), playing/paused, and can-next/can-prev. Events on change. Commands play/pause, next, previous. The widget hides when there's no session.
4. Fixed widths per STYLE (title/artist ellipsized at 160 px) and tabular numbers.
5. Unit-test the pure mapping: battery → icon and color (≥ 20% normal, < 20% warn, < 10% bad), signal → bars, media state → view model.

## Done when
- [ ] `npm test` and `npm run check` pass (show the output).
- [ ] No-takeover run: screenshot of all three widgets (crop personal content).
- [ ] Change the volume and toggle mute: the indicator updates within 2 s (show the timing method).
- [ ] Play a track in Spotify (or YouTube in Chrome): title, artist and art show within 1 s of a track change, and play/pause, next and previous work. Stop all media: the widget hides.
- [ ] Unplug or replug the charger, or simulate it: battery state changes within 2 s. If simulated, mark it NOT verified on hardware.
- [ ] Idle CPU with media paused stays < 1% over 60 s (descendant-tree method from T01).

## Handoff
`tasks/handoff/T05.md`. Say which flyout launch method works for each click.
