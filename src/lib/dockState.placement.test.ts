import { describe, expect, it } from "vitest";
import { columnMax, layoutCapsules, lerpShapes, pinnedStyle, pinOf, sameShapes, SeqGate, VERTICAL_FULL, VERTICAL_PILL, type Anchor } from "./dockState";

// The same fixtures as src-tauri/src/glide.rs `layout_rule_fixtures`: the two copies of the layout rule can't drift.
describe("layoutCapsules (twin of glide.rs layout)", () => {
  it("bottom middle: centred, bottom edge on the anchor", () => {
    const a: Anchor = { x: 802.5, y: 770, h: "center", v: "end" };
    expect(layoutCapsules(a, { main: { w: 900, h: 56 } })).toEqual({ main: { x: 352.5, y: 714, w: 900, h: 56 }, island: null });
  });
  it("right edge: option B's pair, island 8 px above the main capsule", () => {
    const a: Anchor = { x: 1597, y: 389, h: "end", v: "center" }; // T27: the pair's centre
    expect(layoutCapsules(a, VERTICAL_FULL)).toEqual({ main: { x: 1541, y: 193, w: 56, h: 577 }, island: { x: 1541, y: 8, w: 56, h: 177 } });
  });
  it("left edge: no island, the main capsule's centre; a negative gap tucks the island in", () => {
    const a: Anchor = { x: 8, y: 389, h: "start", v: "center" };
    expect(layoutCapsules(a, VERTICAL_PILL).main).toEqual({ x: 8, y: 333, w: 28, h: 112 });
    const grow = { main: { w: 56, h: 300 }, island: { w: 40, h: 40 }, gap: -20 };
    // The pair is 300 + 20 tall (the island reaches 20 above the main capsule): top 229, main at 249.
    expect(layoutCapsules(a, grow).main).toEqual({ x: 8, y: 249, w: 56, h: 300 });
    expect(layoutCapsules(a, grow).island).toEqual({ x: 8, y: 229, w: 40, h: 40 });
    expect(layoutCapsules(a, { main: { w: 500, h: 56 }, island: { w: 0, h: 0 } }).island).toBeNull();
  });
  it("top left", () => {
    expect(layoutCapsules({ x: 8, y: 8, h: "start", v: "start" }, { main: { w: 500, h: 56 } }).main).toEqual({ x: 8, y: 8, w: 500, h: 56 });
  });
});

// T27 bug 1: a vertical-centre anchor (the side spots) is the pair's centre, so M3's taller island (295 with the glance
// tiles, not M2's 177) can't leave the top of the box. glide.rs `the_vertical_pair_is_centred_and_stays_in_the_box`
// checks the same cases.
describe("the vertical pair (T27)", () => {
  it("is centred on the anchor and stays inside the box at k 1 and 0.8, up to the column cap", () => {
    const box = 778; // glide.rs box_logical: PAIR_H 762 + 2 x BOX_PAD
    const a: Anchor = { x: 64, y: box / 2, h: "end", v: "center" }; // glide.rs anchor_in_box
    for (const k of [1, 0.8]) {
      const island = 295 * k;
      const gap = 8 * k;
      for (const main of [400, columnMax(box, island, gap)]) {
        const r = layoutCapsules(a, { main: { w: 56 * k, h: main }, island: { w: 56 * k, h: island }, gap, reach: island + gap });
        expect(r.island!.y, `k ${k}, main ${main}: island top`).toBeGreaterThanOrEqual(0);
        expect(r.main.y + r.main.h, `k ${k}, main ${main}: main bottom`).toBeLessThanOrEqual(box);
        expect((r.island!.y + r.main.y + r.main.h) / 2).toBeCloseTo(box / 2, 9);
      }
    }
  });
});

describe("lerpShapes", () => {
  it("grows the island out of nothing and lands exactly on the target", () => {
    const mid = lerpShapes(VERTICAL_PILL, VERTICAL_FULL, 0.5);
    expect(mid.main).toEqual({ w: 42, h: 344.5 });
    expect(mid.island).toEqual({ w: 28, h: 88.5 });
    expect(lerpShapes(VERTICAL_PILL, VERTICAL_FULL, 1)).toBe(VERTICAL_FULL);
    expect(lerpShapes({ main: { w: 100, h: 56 } }, { main: { w: 300, h: 56 } }, 0.5)).toEqual({ main: { w: 200, h: 56 }, island: null, gap: 8 });
  });
  it("sameShapes ignores a defaulted gap", () => {
    expect(sameShapes({ main: { w: 1, h: 2 }, gap: 8 }, { main: { w: 1, h: 2 }, island: null })).toBe(true);
    expect(sameShapes(VERTICAL_FULL, VERTICAL_PILL)).toBe(false);
  });
});

describe("SeqGate", () => {
  it("accepts only newer events", () => {
    const g = new SeqGate();
    expect([3, 2, 3, 4, 1, 9].map((s) => g.accept(s))).toEqual([true, false, false, true, false, true]);
  });
});

describe("pins (twin of glide.rs pin_of)", () => {
  it("pins to the anchored edges and keeps the distance to them", () => {
    expect(pinOf({ x: 0, y: 0, h: "center", v: "end" })).toEqual({ h: "left", v: "bottom" });
    expect(pinOf({ x: 0, y: 0, h: "end", v: "center" })).toEqual({ h: "right", v: "top" });
    const r = { x: 8, y: 8, w: 56, h: 762 };
    // The right-edge pair in its 72 x 778 box, then the box grown inward to 1621 wide: same right offset.
    expect(pinnedStyle(r, { w: 72, h: 778 }, { h: "right", v: "top" })).toEqual({ left: "auto", right: "8px", top: "8px", bottom: "auto" });
    const grown = { ...r, x: 8 + 1621 - 72 };
    expect(pinnedStyle(grown, { w: 1621, h: 778 }, { h: "right", v: "top" }).right).toBe("8px");
    // A bottom dock in its 72 px box grown up to 778: same bottom offset.
    expect(pinnedStyle({ x: 430, y: 8, w: 760, h: 56 }, { w: 1621, h: 72 }, { h: "left", v: "bottom" }).bottom).toBe("8px");
    expect(pinnedStyle({ x: 430, y: 714, w: 760, h: 56 }, { w: 1621, h: 778 }, { h: "left", v: "bottom" }).bottom).toBe("8px");
  });
});
