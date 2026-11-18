// T08: the token values behind DECISIONS #29 (collapse delay) and #30 (dock tint, softer rim).
import { describe, expect, it } from "vitest";
// Read from disk: vitest stubs CSS imports (even ?raw) to "" unless css processing is on in vite.config.ts.
// @ts-expect-error no @types/node in this project (same as vite.config.ts)
import { readFileSync } from "node:fs";
import { parseMs } from "$lib/dockState";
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
