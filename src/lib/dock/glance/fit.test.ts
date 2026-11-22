import { describe, expect, it } from "vitest";
import { REF_PAIR_H, TILES_H, tilesFit } from "./fit";

describe("vertical tiles drop out first when the pair doesn't fit (STYLE \"Doesn't fit\")", () => {
  // T20 measured its board's pair at 729 → 842 (+113). The backend's reference pair (glide.rs PAIR_H) is 762, so with
  // the tiles it is 875, and the work area must be 875 + 2 × 12 = 899 logical px.
  it("needs 899 logical px of work area at the backend's reference pair height", () => {
    expect(REF_PAIR_H + TILES_H).toBe(875);
    expect(tilesFit(762 + 113 + 24, 12)).toBe(true);
    expect(tilesFit(762 + 113 + 23, 12)).toBe(false);
  });

  it("a 1080p work area (1032 px at 100 %) fits; a 1366 × 768 laptop at 100 % (720 px) doesn't", () => {
    expect(tilesFit(1032, 12)).toBe(true);
    expect(tilesFit(720, 12)).toBe(false);
  });

  it("counts the dock scale: a 1920 × 1200 screen at 150 % (about 1152 px tall, 800 of work area at k 0.8) fits", () => {
    expect(tilesFit(800, 12, 1)).toBe(false);
    expect(tilesFit(800, 12, 0.8)).toBe(true); // 875 × 0.8 + 24 = 724
    expect(tilesFit(723, 12, 0.8)).toBe(false);
  });
});
