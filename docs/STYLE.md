# Style: "Halo" (variation C)

Picked 2026-11-16 from `docs/style/variations.html`. D (Islands) and E (Slab) are kept on file as alternatives. Switching later should be a token swap, so **every value below lives in `src/styles/tokens.css`, and components never hardcode a color, radius, size or duration.**

- **Reference image(s):** `docs/style/halo-blur-capsule.png` (the real dock with capsule blur, 2026-11-17), and `docs/style/variations.html`, card **C Halo** (open it in a browser; toggle the light/dark wallpaper). This mock uses CSS blur; the real dock uses Windows acrylic, so match the *feel*, not the pixels.
- **Concept:** dark frosted glass with a soft top highlight (DECISIONS #30; was "nearly clear glass with a bright rim"). The blur does the work; the edge is a highlight, not a drawn line.

## Palette (theme follows Windows light/dark)
| Token | Light theme | Dark theme | Use |
|---|---|---|---|
| `--dock-glass-top` | `rgba(255,255,255,.78)` | `rgba(28,30,38,.74)` | The dock's surface over the capsule blur: the search panel's darker look (DECISIONS #30) |
| `--dock-glass-bottom` | `rgba(246,247,250,.70)` | `rgba(18,20,26,.66)` | Bottom of the dock's gradient |
| `--glass-top` | `rgba(255,255,255,.22)` | `rgba(255,255,255,.14)` | Top of the native-glass surface gradient (in practice the search panel always uses the CSS-fallback tint: it has no backdrop) |
| `--glass-bottom` | `rgba(255,255,255,.06)` | `rgba(255,255,255,.04)` | Bottom of the surface gradient |
| `--rim` | `rgba(255,255,255,.22)` | `rgba(255,255,255,.08)` | 1 px outer border, nearly clear: it sits on the aliased window-region cut. One rim for the dock and panel in every glass mode |
| `--rim-inner` | `rgba(255,255,255,.55)` | `rgba(255,255,255,.16)` | 1 px top inner highlight; carries the edge |
| `--text` | `#10131a` | `#ffffff` | All text and glyphs |
| `--text-dim` | `rgba(16,19,26,.65)` | `rgba(255,255,255,.70)` | Secondary lines (artist, date) |
| `--separator` | `rgba(0,0,0,.14)` | `rgba(255,255,255,.25)` | 1 px dividers |
| `--control` | `rgba(0,0,0,.07)` | `rgba(255,255,255,.14)` | Round button fill (media, search) |
| `--hover` | `rgba(255,255,255,.35)` | `rgba(255,255,255,.18)` | Circular hover highlight behind an icon |
| `--shadow` | `0 8px 28px rgba(0,0,0,.12)` | `0 8px 28px rgba(0,0,0,.35)` | **Not used on the dock:** the window is clipped to the capsule, so an outer shadow is cut off (T01). Reserved for the search panel |
| `--ok` | `#1f9d57` | `#34c46c` | Charging, connected, "playing" |
| `--warn` | `#c27c0e` | `#f5b544` | Battery < 20% |
| `--bad` | `#c9372c` | `#ff6b5e` | Battery < 10%, no network |

**CSS-glass fallback** (no native blur): `:root[data-glass="css"]` in tokens.css raises the tint to 0.76–0.86 so text stays readable over white. The dock sets `data-glass` from the backend's glass choice; in this mode the dock equals the search panel (`--dock-glass-* = --glass-*`).

**Legibility guard:** clear glass over a busy wallpaper can make the text unreadable. If the contrast of `--text` against the sampled wallpaper behind the dock is below 4.5:1, raise the glass tint (`--glass-top`/`--glass-bottom` +0.15) rather than changing the text color. Text legibility always wins over transparency.

## Type
- **Font:** Segoe UI Variable (bundled with Windows 11; no web fonts, so nothing loads over the network). Text optical size for labels, Display for the clock.
- **Sizes:** clock 15 px semibold · primary labels 13 px medium · secondary 11.5 px regular · status percent 11.5 px medium. **Minimum 11 px**, nothing smaller.
- **Numbers:** `font-variant-numeric: tabular-nums` everywhere digits change (clock, battery, progress), so nothing shifts.

## Shapes and spacing (8 px grid)
- **Dock:** height 56 px, radius 28 px (a full capsule), padding 8 px 12 px, floating 12 px above the bottom edge of the work area. Never touches a screen edge.
- **Groups:** 14 px between groups (clock · apps · media · status), with a 1 px `--separator` between them, inset 6 px top and bottom.
- **App icons:** the app's real icon at 32 px, unmasked, inside a 40 px circular hit area; 8 px between icons. Hover shows a circular `--hover` fill.
- **Running indicator:** 4 px dot, 4 px below the icon. Foreground app: 12 × 4 px bar instead.
- **Status glyphs** (Wi-Fi, volume, battery): 18 px (`--status-icon`).
- **Round buttons** (media controls, search): 28 px circles filled `--control`; the search button is 32 px.
- **Now playing:** 32 px album art, radius 8 px; title and artist ellipsized at a fixed max width of 160 px, so the dock never changes width when the track changes.
- **Pill:** height 28 px, fully round, padding 4 px 12 px. Contents: clock · a 3-bar "playing" glyph when media plays · an 8 px dot when something needs attention.
- **Search panel:** same glass, radius 20 px, width 560 px, opens 12 px above the dock; result rows 40 px tall.

## Vertical dock (milestone 2, option B "Split", DECISIONS #34)
Picked 2026-11-17 from `docs/style/vertical-board.html` (branch `claude/feat-t11-8b3888`, screenshots in `docs/style/vertical/`). On the left and right middle spots the dock is **two capsules, 8 px apart** (`--island-gap`), both `--dock-w-vertical` 56 px wide:
- **Info island (top):** the stacked clock (time over "Nov 17"; `--clock-date-w-vertical` 6ch, the weekday moves to the tooltip), then Wi-Fi, volume, battery % stacked.
- **Main capsule (below):** the six pins, a divider, open apps, album art with play/pause (title and artist in a tooltip), search.
- Padding `--dock-pad-vertical` 12 px 8 px. The screen-side edge stays at `--dock-offset`; the pair is centred vertically in the work area.
- Run dots on the inner side, centred on the icon; the foreground bar becomes 4 × 12 px. Tooltips open on the inner side (`--tip-gap` 8 px, `--tip-r` 12 px, `--tip-pad` 8 px 12 px, same glass).
- **Vertical pill:** the main capsule only, `--pill-w-vertical` 28 px wide (hour over minutes, playing bars below). On expand, the info island grows out of it and moves up; on the bottom-to-side morph, the bottom dock splits in two the same way.
- **Doesn't fit** (the pair, about 762 px, is taller than the work area minus 2 × `--dock-offset`): the side spots are skipped on that monitor.

## Glances (milestone 3, DECISIONS #41)
Picked 2026-11-19 from `docs/style/glance-board.html` (branch `claude/feat-t20-019501`, screenshots in `docs/style/glance/`): **usage B, event D, task B**. Token values are in `tasks/handoff/T20.md` ("Proposed tokens"); the build adds the ones used here to `tokens.css`.
- **Usage mark (B "Gauge badge"):** on the pinned Claude and Codex icons, a `--usage-badge` 14 px glass chip (the `--np-badge` chip) on the icon's top outer corner, holding a 10 px donut: the filled part is the share **left**, the empty part `--usage-track`, the fill `--usage-low` (`--warn`) at ≤ 20% left, an empty track at 0%. No chip when usage is unavailable. Same corner and size in the vertical dock. The tooltip adds a second line, "About 60% left · resets in 2 h" (`--warn` at ≤ 20%), or "Usage unavailable".
- **Now stack (event D + task B):** one `--glance-stack-w` 176 px slot right after the clock, two 11.5 px lines with a 12 px glyph each: the next event ("Lecture · 25m"), then the active task ("Problem set 6 · 17:00"). Fixed width in every state; long titles truncate with an ellipsis. From 10 min before an event, and while it's on, the event line uses `--soon`. Empty states: "No events", "No tasks", "Connect Google".
- **Cards:** hovering each line opens its own card (`--glance-card-w` 300 px, same glass, `--tip-r`, rows `--row-h`). Event card: the next three events, opens in Google Calendar on click. Task card: "Now" with an **Auto / Chosen** chip, the active task (due · importance as 5 `--imp-dot` dots · estimate), "Up next" with three runner-ups (Choose on hover, "format?" where the notes line didn't parse), and **Back to auto** when Chosen.
- **Vertical (B Split):** the info island gains two 40 px tiles under the clock: the event (glyph over "25m" / "now" / "Thu" / "—") and the task (glyph over the title cut to about 6 characters). Titles show in the cards.
- **Size:** the horizontal dock grows 188 px (762 → 950 at scale 1.0, +150 at 0.8). The vertical pair grows 113 px (729 → 842). **Doesn't fit:** if the pair with the glance tiles is taller than the work area minus 2 × `--dock-offset`, the two glance tiles drop out of the vertical dock first (the cards stay reachable from the pill's hover); only if it still doesn't fit are the side spots skipped (Lead's default, DECISIONS #41).

## Motion and sound
- **Expand (pill → dock):** 240 ms, `--ease-morph` `cubic-bezier(.3,.7,.4,1)`, width and height together from the pill's centre, moving from the first frame. The pill and dock contents **crossfade** (outgoing over the first 55%, incoming from 10% to 65%), so the capsule is never blank. Both stay centred in the capsule, so the pill's clock rides up as it grows (T09, DECISIONS #31).
- **Collapse:** starts 300 ms (DECISIONS #29) after the pointer leaves, takes 200 ms on the same curve.
- **Icon hover:** scale 1.00 → 1.08 in 120 ms. No bounce or spring, ever.
- **Reduced motion** (Windows "Animation effects" off): the shape snaps and the contents crossfade over 120 ms; opacity only, no scale.
- **Sound:** none.

## Never
- Flicker, a blank frame or a white flash on reveal, expand or theme change (the "jank" complaint, measured on a 60 fps recording).
- Layout shift when content changes: fixed widths for text slots, tabular numbers.
- Animations longer than 250 ms (exceptions: the pill → dock expand at 240 ms, DECISIONS #31, and the glide between spots, `--t-glide` ≤ 400 ms, DECISIONS #34), bounces, springs or overshoot.
- Emoji as icons, or generic gradient blobs as decoration.
- Heavy or stacked shadows. One soft shadow only.
- Text below 11 px, or text that fails the legibility guard.
- Hardcoded colors or sizes in components (tokens only).
- Copying Lumabar or the macOS dock pixel for pixel. Driftbar's look is its own.
