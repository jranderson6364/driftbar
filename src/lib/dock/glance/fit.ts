// STYLE "Glances", "Doesn't fit" (DECISIONS #41), owned by T26: in the vertical dock the two glance tiles drop out
// first when the pair with them is taller than the work area minus 2 × --dock-offset. Only if the pair still doesn't
// fit are the side spots skipped, which the backend decides (glide.rs `pair_fits`, with its reference pair height).

/** glide.rs `PAIR_H`: option B's reference pair height without the tiles (island 177 + gap 8 + main 577), logical px. */
export const REF_PAIR_H = 762;

/** What the tiles add to the info island (T20's board: 172 → 285), logical px. A constant, not a measurement: the
 *  tiles measure 0 once they've dropped out, which would flip the decision back. */
export const TILES_H = 113;

/** True if the pair with the tiles fits a work area `workH` logical px tall, with `offset` (--dock-offset) above and
 *  below, when the dock is drawn at scale `k` (--dock-k, DECISIONS #37: 0.8 on hi-DPI monitors). `glide::pair_fits`
 *  (the side-spot skip) ignores `k`; the tiles use the size the pair is really drawn at. */
export function tilesFit(workH: number, offset: number, k = 1): boolean {
  return (REF_PAIR_H + TILES_H) * k + 2 * offset <= workH + 1e-9;
}
