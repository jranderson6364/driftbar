# T11: Style board for the vertical dock (M2 phase K)

Milestone 2. Worktree of its own, one builder. Design only: no app code.

- **Spec section:** `docs/SPEC-M2.md` #4 (vertical dock on the side edges), plus the horizontal-to-vertical morph look from #6.
- **Owns (only files it may edit):** `docs/style/vertical-board.html` (new) and any images it needs under `docs/style/vertical/`.
- **Don't touch:** everything else, including `docs/STYLE.md` and `src/`. The Lead writes the chosen option into STYLE.md.
- **Needs:** main at 94b69e2 or later.

## Goal
One self-contained HTML board that Jason opens in a browser and picks a vertical dock from. It has 3–4 clearly different options (A, B, C…), each on the same left- or right-edge wallpaper scene. Match the real dock's current look:
- the tokens in `src/styles/tokens.css`: dark frosted glass (`--dock-glass-*`), the soft rim, the stacked clock, the sizes;
- the Halo style in `docs/STYLE.md`;
- the reference image `docs/style/halo-blur-capsule.png`.

Reuse the setup of `docs/style/variations.html`: a CSS blur stand-in for the native backdrop, and a light/dark wallpaper toggle.

## Each option shows
1. **The full vertical dock** on the right edge, about 56 px wide. It holds:
   - the stacked clock (time over date, or a rotated or compact variant);
   - the six pins and two open apps after a divider, with run dots on the inner side;
   - now playing as album art, with play/pause, and title/artist in a hover tooltip;
   - the stacked status icons (Wi-Fi, volume, battery %);
   - the search button.
2. **The vertical pill** (collapsed), plus a hover-expand demo: a button or hover that runs the real expand timing (`--t-expand` 240 ms, `--ease-morph`, the crossfade from STYLE "Motion").
3. **One frame of the morph** from the horizontal bottom dock into the vertical one, or a "play morph" button. A rough sketch is fine; it only has to show the idea.
4. A one-line caption: what's different about this option, and the trade-off.

## Option ideas (go beyond these if you have better ones)
- **A Column:** everything in one capsule, top to bottom: clock, apps, media, status, search.
- **B Split:** apps in the main capsule; clock and status in a small separate capsule above it (like D Islands in `variations.html`).
- **C Rail:** a thinner rail with icons only. Clock and status show as a compact top cap, and the date shows on hover.
- **D** Your own.

## Rules
- Use tokens or values from `tokens.css` wherever they exist. Name any new value you invent, for example "proposes `--dock-w-vertical: 56px`".
- Use no web fonts or network assets except the Segoe UI Variable system font. Draw icons as simple inline SVG.
- Nothing personal: placeholder album art and generic titles.

## Done when
- [ ] `docs/style/vertical-board.html` opens offline in the in-app browser with no console errors. Show a screenshot of each option at 1920×1080, light and dark.
- [ ] Each option has its caption and a working pill-expand demo.

## Handoff
Write `tasks/handoff/T11.md`: the options, their trade-offs, your recommendation, and any new tokens proposed.
