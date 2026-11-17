# Decisions

Append-only. One entry per decision that shouldn't be relitigated.

| # | Time | Decision | Why | Alternatives rejected |
|---|---|---|---|---|
| 1 | 2026-11-16 | Milestones: M1 = replace the taskbar and Start; M2 = calendar, tasks, AI usage; M3 = Phone Link notifications and stretch goals | The 14-day test needs M1 from day one, and notifications are the least certain technically | Everything in one V1 milestone |
| 2 | 2026-11-16 | Tauri v2 + Svelte + TypeScript | Tauri was chosen in VISION; Svelte has a small runtime, which helps the 150 MB / 1% CPU target | React (heavier), WinUI/C# (not the chosen stack) |
| 3 | 2026-11-16 | Media through Windows Global System Media Transport Controls | One API covers Spotify, Chrome/YouTube and others, with no Spotify account or API key | Spotify Web API (OAuth, Spotify only) |
| 4 | 2026-11-16 | Driftbar sets taskbar auto-hide **and hides the primary taskbar window** while running; restores both on quit, and on the next launch after a crash. Secondary-monitor taskbar stays on auto-hide | Auto-hide alone still slides the taskbar up at the bottom edge, right where the pill is. You're never left without a taskbar. Not verified until the slice | Auto-hide only (taskbar collides with the pill); killing explorer.exe (fragile) |
| 5 | 2026-11-16 | Search is one bar with a mode toggle: Local (apps, Settings, files) and Web (Google in Chrome). No in-dock AI answers | Jason's call: "one search bar that changes in functionality on button press" | A separate AI search; in-dock LLM answers (API cost) |
| 6 | 2026-11-16 | Dock: pinned apps first, then other open apps after a divider, one icon per app. Click = most recent window, or minimize if it's already in front; hover or right-click = window list | Jason chose option (c); minimize-on-click matches taskbar muscle memory (default, Jason didn't object) | Cycle on each click; always showing a picker |
| 7 | 2026-11-16 | **PENDING Jason:** default hotkey. VISION says Win+Space; Lead proposes Alt+Space | Win+Space is likely taken by Windows' input-language switch (not verified that it can't be registered); Alt+Space works but replaces the window system menu in every app (PowerToys Run does the same). Configurable either way | Tapping Win alone (needs a low-level hook, M3 stretch) |
| 8 | 2026-11-16 | Style picked from a generated variation board, then written to STYLE.md before any UI task | Rule D3; Jason chose option (b) | Builders styling ad hoc |
| 9 | 2026-11-16 | Theme follows Windows light/dark | Default, Jason didn't specify | Dark only |
| 10 | 2026-11-16 | Package manager: npm | Already installed; one less tool | pnpm (not installed) |
| 11 | 2026-11-16 | Default hotkey is **Alt+Space** (resolves #7), configurable in config | Jason's call; avoids the likely Win+Space input-language conflict | Win+Space (VISION's original default) |
| 12 | 2026-11-16 | Style: **C Halo** (clear glass, bright rim). D Islands and E Slab kept as alternatives | Jason liked C, D and E; "go with C for now", change later is allowed. All values live in tokens so switching is a token swap | A Frost, B Smoke, F Ember, G Quiet, H Two-tier |
| 13 | 2026-11-16 | Front end is SvelteKit in SPA mode (adapter-static), from the official create-tauri-app svelte-ts template; each window can be its own route (`/` dock now, `/search` later) | Official Tauri template; routes map cleanly to the dock and search windows | Plain Svelte + Vite (would need hand-rolled multi-page setup) |
| 14 | 2026-11-16 | Tests: vitest 5.0.5 for TS, `cargo test` for Rust, one `npm test` runs both; `npm run check` = svelte-check + clippy with warnings as errors | One command each (gate K) | Separate commands per language |
| 15 | 2026-11-16 | Windows Transparency effects stay ON on Jason's PC (the T01 builder turns it on) | With it off, Windows draws acrylic/blur as a solid box and ignores the capsule clip, so Halo can't render. Jason: "Yes, keep it on" | Keep it off and design a solid daily look |
