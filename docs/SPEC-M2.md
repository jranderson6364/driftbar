# Spec: milestone 2, "The dock moves to where I am"

**Status:** approved by Jason (2026-11-17). Order per DECISIONS #31–#32: this milestone comes after M1 and T09. Glance widgets (calendar, tasks, AI usage) move to M3, and notifications to M4.

Goal: one dock that goes to the monitor you're using and to the freest spot on it, gliding between spots. You can always drag it where you want and it stays there.

All M1 behaviour still holds at every spot:
- The taskbar takeover stays on both monitors.
- The pill shows over maximized windows, and nothing is drawn in fullscreen.
- Alt+Space, search, status clicks and quit-restore keep working.

All UI follows `docs/STYLE.md`. The vertical layout gets a style board (a mockup) that Jason picks from before any build.

## Features
| # | Feature | Acceptance criterion (user-visible, testable) |
|---|---|---|
| 1 | **Follows your mouse between monitors** | After the pointer has stayed on another monitor for 1.5 s (`--t-monitor-follow`, tunable), the dock glides to that monitor and takes its spot there (#2, or the spot you dragged it to there, #6). Crossing a monitor for less than 1.5 s does nothing. It never moves while the pointer is over the dock, while the search panel is open, or during a drag. Each monitor is handled at its own scaling (DPI) and work area. Plugging in or unplugging a monitor, or changing its scaling, re-lays the dock out within 2 s, and the dock never ends up off-screen. |
| 2 | **Eight spots, freest one wins** | Spots on each monitor: bottom left / middle / right, top left / middle / right, and the middle of the left and right edges. On the edges the dock is vertical (#4). The dock takes the spot with the lowest **busy score**: on-screen content from #3, combined with how much the windows overlap that spot. Ties and a fully busy screen fall back to bottom middle. It moves only when the new spot beats the current one by a clear margin (hysteresis), so it doesn't flip back and forth. |
| 3 | **Looks at the screen, lightly and privately** | The busy score comes from one capture of that monitor, shrunk to a thumbnail (about 64×36 px; plain margins score as free, text and images as busy). Driftbar's own windows are excluded from the capture. The frame lives only in memory, is never written to disk or sent anywhere, and is dropped right after scoring. One evaluation costs ≤ 20 ms of CPU. **Windows shows no capture border** (yellow outline) or prompt during normal use. *Not verified that this is possible without a border: the slice decides.* Protected video that captures as black counts as busy. |
| 4 | **Vertical dock on the side edges** | On a left or right spot the dock is a vertical capsule: pinned and open app icons in a column, the clock stacked, status icons stacked, the search button. Now playing shrinks to album art with play/pause, and the title and artist show on hover. The vertical pill is a short vertical capsule. Hover expands and collapses it like the horizontal one, with the same timing tokens. Window menus, pin, unpin and drag-reorder all work in the column. |
| 5 | **Moves on window changes only** | Placement is re-checked when a window opens, closes, moves, resizes or comes to the front on the dock's monitor (WinEvent hooks, as M1 already does), and never on a timer. A move waits at least 3 s after the previous move (`--t-place-cooldown`). At rest nothing is captured, and idle stays < 1% CPU and < 150 MB total, measured as in M1 #1. |
| 6 | **Smooth glide, teleport between monitors** | Moving to a new spot **on the same monitor** glides in ≤ 400 ms with a gentle ease and no flicker, blank or white frame (checked on a 60 fps recording); changing between horizontal and vertical morphs the shape during the glide. Moving **to the other monitor teleports** (DECISIONS #36): the dock shrinks to nothing where it is, then grows out of nothing at its spot on the other monitor, about 200 ms each way, never flying across the screens. Reduced motion: it fades out and back in at the new spot. The blur and rim stay correct throughout. |
| 7 | **Drag it, and it stays** | Dragging the dock by its empty background or clock (not an icon, since icons drag to reorder) moves the dock with the pointer. No outlines show. When it comes close to one of the eight spots, it glides into that spot as a magnet; pull further and it lets go and follows the pointer again. Dropping it settles at the spot it holds (or glides to the nearest one), and the dock stays there (DECISIONS #39): automatic placement pauses for that monitor. The choice is saved in config and survives a restart. Right-click → **Auto placement** turns automatic moves back on for that monitor, and the menu shows which mode is active. |

## Architecture changes
- **New Rust module `placement`:**
  - Monitor geometry (per-monitor DPI and work area).
  - The eight spot rectangles for a dock size and orientation.
  - The busy score: window overlap combined with the capture score.
  - Hysteresis and cooldown.
  - It is pure and tested, fed by `windows` events.
- **New Rust module `capture`:**
  - A one-shot monitor capture to a small grayscale thumbnail, with the busy score per spot (edge density and variance).
  - The candidate APIs are Windows.Graphics.Capture (`IsBorderRequired = false`) and DXGI Desktop Duplication. The slice picks one.
  - Driftbar's windows use `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)` so they never score themselves.
- **`dock_state`:** adds `{ monitor, spot, orientation }` alongside full, pill and hidden, and the follow-the-mouse timer. It moves the window for the target spot and re-applies the backdrop clip and window region.
- **Front end:** a vertical layout for every dock slot (`orientation` prop), the glide and morph animation (rAF only while moving), and the drag (the dock follows the pointer; no overlay).
- **Config:** `placement: { [monitorId]: { mode: "auto" | "fixed", spot } }`.
- **Display-change re-layout** (deferred from DECISIONS #27, item 7) becomes required here.

## Vertical slice (phase V) = the riskiest-assumption spike
On Jason's PC, in this order:
1. **Borderless capture cost:** capture one monitor, shrink it to a thumbnail and score the 8 spots. Measure the time and memory per evaluation, and confirm no yellow border or prompt appears. If a border can't be avoided, stop and decide with Jason: window positions only, or accept the border.
2. **Glide with the backdrop:** move the clipped backdrop dock between two spots, and once across monitors, in ≤ 400 ms with no flicker, with `--disable-gpu`.
3. **The vertical dock** with the backdrop clip: option B is two capsules (DECISIONS #34), so the window region and backdrop clip must be a two-part shape. T12 proved one vertical capsule only.

If 1 fails, or 2 can't avoid flicker, revisit before Waves.

## Out of scope for this milestone
- A learned model: placement uses a fixed score. Learning Jason's preferences waits in the parking lot.
- Periodic re-checks.
- A second dock (there is always one dock, and it moves).
- Different spots per app.
- Glances (M3) and notifications (M4).
