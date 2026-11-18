// T08: the token values behind DECISIONS #29 (collapse delay) and #30 (dock tint, softer rim).
import { describe, expect, it } from "vitest";
// Read from disk: vitest stubs CSS imports (even ?raw) to "" unless css processing is on in vite.config.ts.
// @ts-expect-error no @types/node in this project (same as vite.config.ts)
import { readFileSync } from "node:fs";
import { parseMs, parsePx } from "$lib/dockState";
import { formatDate, formatTime } from "$lib/clock";
const css: string = readFileSync(new URL("./tokens.css", import.meta.url), "utf8").replace(/\r\n/g, "\n");

/** The declarations of the first block whose selector line is exactly `selector` (nested media blocks included). */
function block(selector: string, inMedia?: string, last = false): Record<string, string> {
  let src = css;
  if (inMedia) {
    const m = last ? src.lastIndexOf(inMedia) : src.indexOf(inMedia);
    expect(m, `no ${inMedia}`).toBeGreaterThanOrEqual(0);
    src = src.slice(m + inMedia.length);
  }
  // Selector at the start of a line followed by "{", e.g. "  :root {" but not ":root[data-glass=...] {".
  const re = new RegExp(`(^|\\n)\\s*${selector.replace(/[[\]().*"=]/g, "\\$&")}\\s*\\{([^}]*)\\}`);
  const hit = re.exec(src);
  expect(hit, `no block ${selector}`).not.toBeNull();
  const out: Record<string, string> = {};
  const body = hit![2].replace(/\/\*[\s\S]*?\*\//g, "");
  for (const d of body.split(";")) {
    const i = d.indexOf(":");
    if (i > 0) out[d.slice(0, i).trim()] = d.slice(i + 1).trim();
  }
  return out;
}

const alpha = (rgba: string) => Number(/rgba\([^)]*,\s*([\d.]+)\s*\)/.exec(rgba)?.[1]);

describe("tokens.css (T08)", () => {
  const light = block(":root");
  const dark = block(":root", "@media (prefers-color-scheme: dark)");
  const cssLight = block(':root[data-glass="css"]');

  it("collapses 300 ms after the pointer leaves (DECISIONS #29)", () => {
    expect(parseMs(light["--t-collapse-delay"])).toBe(300);
  });

  it("gives the dock its own darker surface, more opaque than the old Halo tint but still see-through for the blur", () => {
    for (const t of [light, dark]) {
      for (const k of ["--dock-glass-top", "--dock-glass-bottom"]) {
        const a = alpha(t[k]);
        expect(a, k).toBeGreaterThan(alpha(t["--glass-top"]));
        expect(a, k).toBeLessThan(0.84); // the panel's no-blur tint: the dock must stay lighter-weight so the blur shows
      }
    }
    expect(dark["--dock-glass-top"]).toMatch(/^rgba\(28, 30, 38,/); // the panel's dark hue
  });

  it("without native blur, the dock is exactly the search panel", () => {
    expect(cssLight["--dock-glass-top"]).toBe("var(--glass-top)");
    expect(cssLight["--dock-glass-bottom"]).toBe("var(--glass-bottom)");
  });

  it("softens the rim, and the css fallback (the search panel) no longer overrides it", () => {
    expect(alpha(light["--rim"])).toBeLessThanOrEqual(0.25);
    expect(alpha(dark["--rim"])).toBeLessThanOrEqual(0.1);
    expect(alpha(dark["--rim-inner"])).toBeLessThanOrEqual(0.2);
    expect(cssLight["--rim"]).toBeUndefined();
    expect(cssLight["--rim-inner"]).toBeUndefined();
    const cssDark = block(':root[data-glass="css"]', "@media (prefers-color-scheme: dark)", true);
    expect(cssDark["--rim"]).toBeUndefined();
  });
});

describe("tokens.css (T09)", () => {
  const light = block(":root");

  it("expand is softer and a little longer (DECISIONS #31: ~250 ms settle), collapse a little quicker", () => {
    const expand = parseMs(light["--t-expand"]);
    const collapse = parseMs(light["--t-collapse"]);
    expect(expand).toBeGreaterThanOrEqual(220);
    expect(expand).toBeLessThanOrEqual(260);
    expect(collapse).toBeLessThan(expand);
    expect(parseMs(light["--t-fade-reduced"])).toBeLessThanOrEqual(150);
  });

  it("the morph ease is an ease-out with no overshoot or bounce, and the hover ease is unchanged", () => {
    const [x1, y1, x2, y2] = /cubic-bezier\(([^)]+)\)/.exec(light["--ease-morph"])![1].split(",").map(Number);
    for (const v of [x1, y1, x2, y2]) expect(v).toBeGreaterThanOrEqual(0);
    for (const v of [x1, y1, x2, y2]) expect(v).toBeLessThanOrEqual(1);
    expect(y1).toBeGreaterThan(x1); // starts fast: moves on the first frame
    expect(light["--ease"]).toBe("cubic-bezier(0.2, 0.8, 0.2, 1)");
  });

  it("the crossfade fractions overlap, so the capsule is never blank", () => {
    const outEnd = Number(light["--xfade-out-end"]);
    const inStart = Number(light["--xfade-in-start"]);
    const inEnd = Number(light["--xfade-in-end"]);
    expect(inStart).toBeLessThan(outEnd);
    expect(inEnd).toBeLessThan(1); // solid before the shape lands
    expect([outEnd, inStart, inEnd]).toEqual([0.55, 0.1, 0.65]); // the values dockState.test.ts checks
  });

  it("the stacked clock keeps text at 11 px or more and fits the dock height", () => {
    const time = parsePx(light["--fs-clock-stacked"]);
    const date = parsePx(light["--fs-date-stacked"]);
    const lh = Number(light["--lh-stacked"]);
    expect(date).toBeGreaterThanOrEqual(11);
    expect(time).toBeGreaterThan(date);
    // Content box: --dock-h minus the 8 px top and bottom padding.
    expect((time + date) * lh).toBeLessThanOrEqual(parsePx(light["--dock-h"]) - 16);
  });

  it("the clock slot widths fit the longest time and date of a whole year (en-US), so the dock never changes width", () => {
    const ch = (k: string) => parseFloat(light[k]);
    let longestTime = "";
    for (let m = 0; m < 24 * 60; m++) {
      const s = formatTime(new Date(2026, 0, 1, Math.floor(m / 60), m % 60), "en-US");
      if (s.length > longestTime.length) longestTime = s;
    }
    let longestDate = "";
    for (let d = 0; d < 366; d++) {
      const s = formatDate(new Date(2026, 0, 1 + d), "en-US");
      if (s.length > longestDate.length) longestDate = s;
    }
    expect(longestTime.length).toBe(5); // "10:00"
    expect(longestTime.length).toBeLessThanOrEqual(ch("--clock-time-w"));
    expect(longestDate.length).toBe(10); // "Wed Nov 30"
    // Two spare ch for wide capitals (W, M, N are wider than a tabular digit): 11ch measured as an exact fit for "Wed Nov 30".
    expect(longestDate.length + 2).toBeLessThanOrEqual(ch("--clock-date-w"));
    expect(light["--clock-time-w"]).toMatch(/ch$/);
    expect(light["--clock-date-w"]).toMatch(/ch$/);
  });
});
