// T08: the token values behind DECISIONS #29 (collapse delay) and #30 (dock tint, softer rim).
import { describe, expect, it } from "vitest";
// Read from disk: vitest stubs CSS imports (even ?raw) to "" unless css processing is on in vite.config.ts.
// @ts-expect-error no @types/node in this project (same as vite.config.ts)
import { readFileSync } from "node:fs";
import { dockScaleFor, parseMs, parsePx } from "$lib/dockState";
import { formatDate, formatTime } from "$lib/clock";
import { formatShortDate } from "$lib/dock/clockFormat";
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

describe("tokens.css (T16, option B)", () => {
  const light = block(":root");

  it("the glide and teleport tokens equal the backend's GLIDE_MS and TELEPORT_MS (glide.rs can't read CSS)", () => {
    const rs: string = readFileSync(new URL("../../src-tauri/src/glide.rs", import.meta.url), "utf8");
    for (const [token, name] of [["--t-glide", "GLIDE_MS"], ["--t-teleport", "TELEPORT_MS"]]) {
      const m = new RegExp(`pub const ${name}: f64 = ([\\d.]+);`).exec(rs);
      expect(m, `${name} in glide.rs`).not.toBeNull();
      expect(parseMs(light[token]), token).toBe(Number(m![1]));
    }
    expect(parseMs(light["--t-glide"])).toBeLessThanOrEqual(400); // DECISIONS #34
    expect(parseMs(light["--t-teleport"]) / 2).toBeLessThanOrEqual(250); // about 200 ms each way (DECISIONS #36)
  });

  it("is a little denser (DECISIONS #37) without shrinking the hit areas", () => {
    expect(parsePx(light["--icon-hit"])).toBe(40);
    expect(parsePx(light["--group-gap"])).toBeLessThan(14);
    expect(parsePx(light["--icon-gap"])).toBeLessThan(8);
    // T27: the dock scale is a share of the monitor's height; on Jason's two monitors (1080 and 1029 CSS px tall) it
    // lands between 0.75 and 1, so the dock shrinks a little on both and the text stays readable.
    const share = Number(light["--dock-screen-share"]);
    for (const screenH of [1080, 1800 / 1.75]) {
      const k = dockScaleFor(screenH, parsePx(light["--dock-h"]), share);
      expect(k).toBeGreaterThan(0.75);
      expect(k).toBeLessThan(1);
    }
    expect(light["--dock-scale-hidpi"]).toBeUndefined(); // DECISIONS #37's fixed step is gone
    expect(light["--dock-scale-dpr"]).toBeUndefined();
  });

  it("the compact now playing slot holds previous, play-pause and next (DECISIONS #38)", () => {
    expect(2 * parsePx(light["--np-skip"]) + parsePx(light["--art"])).toBe(parsePx(light["--np-slot"]));
  });

  it("has the board's vertical sizes", () => {
    expect(light["--dock-w-vertical"]).toBe(light["--dock-h"]); // 56: the capsule turned 90 degrees
    expect(light["--pill-w-vertical"]).toBe(light["--pill-h"]); // 28
    expect(parsePx(light["--island-gap"])).toBe(8);
    expect(light["--dock-pad-vertical"]).toBe("10px 8px"); // DECISIONS #37
    // 8 px each side of the 56 px column leaves exactly the 40 px hit area.
    expect(parsePx(light["--dock-w-vertical"]) - 2 * 8).toBe(parsePx(light["--icon-hit"]));
    for (const k of ["--pill-pad-vertical", "--tip-r", "--tip-gap", "--tip-pad"]) expect(light[k], k).toBeTruthy();
  });

  it("the vertical date slot fits the longest month and day of a whole year (en-US)", () => {
    let longest = "";
    for (let d = 0; d < 366; d++) {
      const s = formatShortDate(new Date(2026, 0, 1 + d), "en-US");
      if (s.length > longest.length) longest = s;
    }
    expect(longest.length).toBe(6); // "Jan 10"
    expect(longest.length).toBeLessThanOrEqual(parseFloat(light["--clock-date-w-vertical"]));
    expect(light["--clock-date-w-vertical"]).toMatch(/ch$/);
  });
});

describe("tokens.css (T19)", () => {
  const light = block(":root");

  it("the placement timings equal the backend's COOLDOWN and FOLLOW_DWELL (placement.rs can't read CSS)", () => {
    const rs: string = readFileSync(new URL("../../src-tauri/src/placement.rs", import.meta.url), "utf8");
    for (const [token, name, ms] of [["--t-place-cooldown", "COOLDOWN", 3000], ["--t-monitor-follow", "FOLLOW_DWELL", 1500]] as const) {
      const m = new RegExp(`pub const ${name}: Duration = Duration::from_millis\\((\\d+)\\);`).exec(rs);
      expect(m, `${name} in placement.rs`).not.toBeNull();
      expect(parseMs(light[token]), token).toBe(Number(m![1]));
      expect(Number(m![1]), name).toBe(ms); // SPEC-M2 #1, #5
    }
  });
});

describe("tokens.css (T23, STYLE \"Glances\")", () => {
  it("has every glance token, with --soon in both themes", () => {
    const root = block(":root");
    expect(root["--soon"]).toBe("#1f5fcf");
    expect(block(":root", "@media (prefers-color-scheme: dark)")["--soon"]).toBe("#7fb0ff");
    expect(root["--usage-track"]).toBe("var(--control)");
    expect(root["--usage-low"]).toBe("var(--warn)");
    expect(root["--usage-badge"]).toBe(root["--np-badge"]);
    expect(parsePx(root["--glance-stack-w"])).toBe(176);
    expect(parsePx(root["--glance-glyph"])).toBe(12);
    expect(parsePx(root["--glance-card-w"])).toBe(300);
    expect(parsePx(root["--imp-dot"])).toBe(4);
    expect(root["--glance-fs"]).toBe("var(--fs-small)");
    expect(parsePx(root["--fs-small"])).toBe(11.5);
    expect(parsePx(root["--glance-tile"])).toBe(40);
    expect(parsePx(root["--glance-glyph-tile"])).toBe(16);
    expect(parsePx(root["--usage-donut"])).toBe(10);
  });
});
