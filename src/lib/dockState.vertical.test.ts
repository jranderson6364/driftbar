// T16: the vertical layout's pure logic (option B, the split and merge crossfade).
import { describe, expect, it } from "vitest";
import { columnMax, dockScaleFor, edgeOf, modeChange, teleportMix, layoutCapsules, lerpShapes, mixAt, restMix, verticalShapes, type Anchor } from "./dockState";

const xf = { outEnd: 0.55, inStart: 0.1, inEnd: 0.65 }; // the tokens' values (tokens.test.ts)

describe("edgeOf", () => {
  it("names the screen edge of the side spots only", () => {
    expect(edgeOf("left-middle")).toBe("left");
    expect(edgeOf("right-middle")).toBe("right");
    for (const s of ["bottom-left", "bottom-middle", "bottom-right", "top-left", "top-middle", "top-right"]) expect(edgeOf(s)).toBeNull();
  });
});

describe("mixAt (split and merge crossfade)", () => {
  it("rests on one orientation", () => {
    expect(restMix("horizontal")).toEqual({ horizontal: 1, vertical: 0 });
    expect(restMix("vertical")).toEqual({ horizontal: 0, vertical: 1 });
  });
  it("a split fades the bottom dock out and the column in, overlapping so the glass is never blank", () => {
    const from = restMix("horizontal");
    expect(mixAt("vertical", from, 0, xf)).toEqual({ horizontal: 1, vertical: 0 });
    for (let p = 0; p <= 1; p += 0.05) {
      const m = mixAt("vertical", from, p, xf);
      expect(m.horizontal + m.vertical).toBeGreaterThan(0.4);
    }
    expect(mixAt("vertical", from, 0.55, xf).horizontal).toBe(0);
    expect(mixAt("vertical", from, 1, xf)).toEqual({ horizontal: 0, vertical: 1 });
  });
  it("a merge is the mirror image", () => {
    expect(mixAt("horizontal", restMix("vertical"), 1, xf)).toEqual({ horizontal: 1, vertical: 0 });
    const split = mixAt("vertical", restMix("horizontal"), 0.3, xf);
    expect(mixAt("horizontal", restMix("vertical"), 0.3, xf)).toEqual({ horizontal: split.vertical, vertical: split.horizontal });
  });
  it("a retarget back mid-glide continues from what is showing (no jump)", () => {
    const mid = mixAt("vertical", restMix("horizontal"), 0.4, xf);
    expect(mixAt("horizontal", mid, 0, xf)).toEqual(mid);
    expect(mixAt("horizontal", mid, 1, xf)).toEqual({ horizontal: 1, vertical: 0 });
  });
});

describe("verticalShapes", () => {
  const m = { width: 56, pillWidth: 28, mainH: 577, islandH: 177, pillH: 72, gap: 8 };
  const right: Anchor = { x: 1597, y: 389, h: "end", v: "center" }; // T27: the pair's centre (glide.rs anchor_in_box)

  it("full is option B's pair, the island 8 px above the main capsule", () => {
    const r = layoutCapsules(right, verticalShapes("full", m));
    expect(r.main).toEqual({ x: 1541, y: 193, w: 56, h: 577 });
    expect(r.island).toEqual({ x: 1541, y: 8, w: 56, h: 177 });
  });
  it("the pill is the main capsule alone, at the pair's main-capsule centre", () => {
    const r = layoutCapsules(right, verticalShapes("pill", m));
    expect(r.island).toBeNull();
    expect(r.main).toEqual({ x: 1569, y: 445.5, w: 28, h: 72 });
  });
  it("the expand grows the island out of the main capsule's top and moves it up", () => {
    const pill = verticalShapes("pill", m);
    const full = verticalShapes("full", m);
    let lastTop = Infinity;
    for (const e of [0.1, 0.3, 0.6, 0.9]) {
      const r = layoutCapsules(right, lerpShapes(pill, full, e));
      expect(r.island).not.toBeNull();
      const islandBottom = r.island!.y + r.island!.h;
      const gap = r.main.y - islandBottom;
      expect(gap).toBeGreaterThanOrEqual(0); // never overlaps the main capsule
      expect(gap).toBeCloseTo(8 * e, 6); // the gap opens as it grows
      expect(r.island!.y).toBeLessThan(lastTop); // and it moves up
      lastTop = r.island!.y;
    }
  });
  it("T27: the main capsule stays put from the pill to the full dock, with M3's island, at k 1 and 0.8", () => {
    for (const k of [1, 0.8]) {
      const mk = { width: 56 * k, pillWidth: 28 * k, mainH: 400, islandH: 295 * k, pillH: 54 * k, gap: 8 * k };
      const pill = verticalShapes("pill", mk);
      const full = verticalShapes("full", mk);
      const centre = (e: number) => {
        const r = layoutCapsules(right, lerpShapes(pill, full, e)).main;
        return r.y + r.h / 2;
      };
      for (const e of [0, 0.25, 0.5, 0.75, 1]) expect(centre(e), `k ${k}, e ${e}`).toBeCloseTo(right.y + (295 + 8) * k / 2, 9);
    }
  });
});

describe("columnMax", () => {
  it("keeps option B's pair inside the box (the backend clamps anything taller)", () => {
    expect(columnMax(778, 177, 8)).toBe(577); // the board's pair: 177 + 8 + 577 = 762 = 778 - 16
    expect(columnMax(778, 199, 8) + 199 + 8).toBe(762);
    expect(columnMax(100, 177, 8)).toBe(0);
  });
});

describe("teleport and dock scale (DECISIONS #36, T27)", () => {
  it("a teleport swaps the orientation's contents at the jump only", () => {
    const from = restMix("horizontal");
    expect(teleportMix("vertical", from, 0.3)).toEqual(from);
    expect(teleportMix("vertical", from, 0.5)).toEqual(restMix("vertical"));
    expect(teleportMix("vertical", from, 1)).toEqual(restMix("vertical"));
  });
  it("T27 (second report, rule B2): the dock takes the same share of its monitor's height everywhere, never above full size", () => {
    const share = 0.044; // --dock-screen-share
    const dockH = 56; // --dock-h
    // Jason's monitors, height in CSS px: m0 the 27-inch 1080p at 100% (1080), m1 the laptop's 2880x1800 at 175% (1029).
    const m0H = 1080;
    const m1H = 1800 / 1.75;
    const k0 = dockScaleFor(m0H, dockH, share);
    const k1 = dockScaleFor(m1H, dockH, share);
    // DECISIONS #37's rule left m0 at 1 (5.19% of its height) and m1 at 0.8 (4.36%): bigger on the bigger screen.
    expect(Math.abs((dockH * k0) / m0H - (dockH * k1) / m1H)).toBeLessThan(0.002);
    expect((dockH * k0) / m0H).toBeCloseTo(share, 6);
    expect(k0).toBeCloseTo(0.849, 3);
    expect(k1).toBeCloseTo(0.808, 3);
    expect(dockScaleFor(2160, dockH, share)).toBe(1); // a tall screen: full size, never larger
    expect(dockScaleFor(m0H, dockH, 0)).toBe(1); // a missing token never shrinks it
    expect(dockScaleFor(0, dockH, share)).toBe(1); // nor an unknown screen
  });
});

describe("a teleport into a pill (T16 bug)", () => {
  it("snaps to the mode the backend decided at the teleport's start, so it grows straight into it", () => {
    expect(modeChange(true)).toBe("snap");
    expect(modeChange(false)).toBe("animate"); // hover expand / collapse at rest, unchanged
  });
});
