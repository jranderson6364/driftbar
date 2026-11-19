# Vision: Driftbar

- **Problem:** The Windows 11 taskbar is a flat block that holds my apps and little else. The things I glance at all day (my Claude/ChatGPT usage, my next class or event and how long until it starts, my pressing tasks, what's playing on Spotify, the time) each take extra clicks or a switch to another app or tab. Every switch breaks my focus. Phone Link notifications from my iPhone look bad, and the taskbar itself looks bad. I want one floating, glassy dock where all of that can be seen at a glance, so I never leave the window I'm working in just to check something.
- **User:** Me (Jason). A Stanford student on Windows 11 with one big primary monitor (sometimes a secondary one), who lives in Chrome, File Explorer, Codex, Claude, Spotify and Terminal, and who uses an iPhone through Phone Link.
- **Success metric:** **I keep the Windows taskbar auto-hidden for 14 consecutive days, with Driftbar as my only dock, and never bring the taskbar back or open a separate app or tab just to check AI usage, my next event, or what's playing.** Measured by a once-a-day "running" log line from Driftbar, plus my own note of any day I gave up.
- **Non-goals (V1):**
  - Third-party tray icons (Discord, OneDrive…). Wi-Fi, volume and battery show as indicators only; clicking one opens the Windows flyout.
  - A dock on the secondary monitor (primary only for now).
  - Weather, screen time, focus timer (later).
  - Fast-refreshing AI usage. A rough "how much is left" indicator is enough.
  - Sharing, releasing or supporting other users. This is a personal tool.
  - Rebuilding Windows settings panels. Driftbar links to them.
- **Why now / why me:** Lumabar has the right idea but costs money, and I don't want to pay for it. I want to be faster and more focused at my computer now, and I can build my own with Claude Code and Codex, with an original name and design.
- **Riskiest assumption** and the cheapest test of it: **A Tauri (WebView2) dock can look like floating glass (transparent, blurred, always on top) and still feel instant and light** (reveal ≤ 150 ms with no flicker, < 1% CPU idle, < 150 MB RAM). If it can't, I'll bring the taskbar back and the metric fails. *Cheapest test:* a spike with a transparent, acrylic, always-on-top Tauri pill that expands on hover, measured in Task Manager. Runner-up risk: whether Phone Link notifications can be read by an unpackaged app (the notification-listener API may need MSIX packaging; not verified).

## V1 shape (detail and acceptance criteria go in SPEC.md)
- **Dock:** floating glass dock on the primary monitor, bottom center.
  - No maximized or fullscreen window → full dock visible.
  - A window is maximized or fullscreen → collapses to a small floating pill. Expands on hover or a shortcut (default Alt+Space; "tap Win" is a stretch goal).
- **Apps:** pinned Chrome, File Explorer, Codex, Claude, Spotify, Terminal; plus open windows, to switch to and restore.
- **Start replacement:** app search (type to launch), power actions (sleep, restart, shut down), links to Settings and files.
- **Widgets:** clock; next calendar event with a countdown; pressing tasks; now playing with Spotify/media controls; AI usage indicator (Claude, ChatGPT).
- **Notifications:** Phone Link / iPhone notifications, restyled to match Driftbar.
- **Status:** Wi-Fi, volume, battery indicators that open the Windows flyouts.

### "Seamless" means (V1 targets)
| Moment | Target |
|---|---|
| Dock/pill reveal | ≤ 150 ms, no flicker |
| App search | Opens in ≤ 100 ms; my top apps found in ≤ 3 keystrokes |
| Media after a track change | Updates in ≤ 1 s |
| AI usage | No more than 5 min stale |
| Background cost | < 1% CPU idle, < 150 MB RAM |
| Fullscreen video/games | Dock never covers content |
| Startup | Running at login |

## Decision log
| Date | Change to the vision | Why |
|---|---|---|
| 2026-11-16 | First version, from the Lead interview | Frame phase |
| 2026-11-16 | Weather, screen time, focus timer moved out of V1 | Not among my real daily glances |
| 2026-11-16 | AI usage downgraded to a rough indicator | Jason: not worried about it, low refresh is fine |
| 2026-11-16 | Default hotkey Win+Space changed to Alt+Space | Win+Space likely conflicts with the input-language switch; Jason approved |
| 2026-11-17 | "14 consecutive days" read as 14 days of use without reverting (days the PC is off don't break it), DECISIONS #23 | Overnight advisor ruling; Jason to confirm |

## Parking lot (new ideas wait here until a phase gate)
| Date | Idea | Reviewed at gate? |
|---|---|---|
| 2026-11-16 | Dock on the secondary monitor | |
| 2026-11-16 | Tapping the Win key alone opens Driftbar (needs a low-level keyboard hook) | |
| 2026-11-16 | Weather, screen time, focus timer widgets | |
| 2026-11-16 | Hosting real tray icons | |
| 2026-11-16 | Sharing or releasing Driftbar to others | |
| 2026-11-17 | **Dock follows the active monitor:** when Jason is actively working on the other monitor, the dock moves there (with a smooth move animation) | |
| 2026-11-17 | **Smart placement:** each time a window opens or moves, pick the freest spot for the dock (bottom middle, bottom left/right, the right side, or the top), with a smooth move animation. Jason suggested a tiny ML model; a heuristic on window rectangles may do it (to decide at Spec) | |
| 2026-11-17 | Softer expand animation (the current one "seems a tiny bit harsh") | |
| 2026-11-17 | Clock: stack the time over the date | |
| 2026-11-17 | Condense the status side further (Wi-Fi, volume, battery): Jason "doesn't know if it needs to change"; think about it after seeing the compact now playing | |
| 2026-11-18 | **Jarvis: ask the dock anything.** A prompt on the dock (voice or typed) sends a request ("open this", "get this ready") to an agent session that acts on the PC. Jason thinks Codex is best for this, since its computer use is strongest; Claude Code is the other option. Likely its own milestone (which agent, permissions and safety, where answers show) | |
| 2026-11-18 | **For M3 glance widgets: one task and one event.** The dock shows only the single most pressing task and the next event. "Most pressing" combines importance (how much it affects a grade or his life), how soon it happens or is due, and how long it will take. Use a scoring formula or ask an LLM (to decide at Spec). Hover or click shows more, including the runner-ups, and Jason can change which task is active (override the pick). It should represent what he needs to be doing now | |
| 2026-11-16 | Fallback surface when Windows Transparency effects are off (detect `EnableTransparency=0`, draw a solid token surface instead of a broken box) | |
| 2026-11-17 | Real blur: DWM draws no blur anywhere on this PC (Start menu solid) even after the Intel driver update to 32.0.101.7092, a restart, and Power mode Balanced. Suspects: leftover Windows10Debloater / WinUtil damage. Ruled out 2026-11-17: WinUtil/Windows10Debloater visual, overlay, policy and service tweaks (all at defaults), activation, energy saver, remote session, DWM GPU use (3D engine active). Next tries, in order: Win+Ctrl+Shift+B graphics reset; a clean test user account (per-user vs system-wide); `sfc /scannow` + `DISM /Online /Cleanup-Image /RestoreHealth`; Windows Update repair-reinstall. Then `scripts\glass-check.ps1`. The capsule backdrop (route B) is built and opt-in via `DRIFTBAR_GLASS=backdrop` | Resolved 2026-11-17: Jason fixed system blur; capsule backdrop verified by eye (DECISIONS #20) |
