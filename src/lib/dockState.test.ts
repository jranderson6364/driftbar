import { describe, expect, it, vi } from "vitest";
import { DockController, contentAt, crossfade, cubicBezier, displayed, lerpShape, parseEase, parseMs, parsePx, transitionClock, transitionPlan, type Crossfade, type Mode, type Opacities } from "./dockState";

describe("displayed", () => {
  it("shows the backend mode unless hovered", () => {
    expect(displayed("pill", false)).toBe("pill");
    expect(displayed("full", false)).toBe("full");
    expect(displayed("pill", true)).toBe("full");
  });
});

describe("DockController", () => {
  function make(initial: Mode = "pill") {
    vi.useFakeTimers();
    const changes: Mode[] = [];
    const c = new DockController(initial, 600, (m) => changes.push(m));
    return { c, changes };
  }

  it("expands on hover immediately", () => {
    const { c, changes } = make();
    c.enter();
    expect(c.current).toBe("full");
    expect(changes).toEqual(["full"]);
  });

  it("collapses 600 ms after the pointer leaves, not before", () => {
    const { c, changes } = make();
    c.enter();
    c.leave();
    vi.advanceTimersByTime(599);
    expect(c.current).toBe("full");
    vi.advanceTimersByTime(1);
    expect(c.current).toBe("pill");
    expect(changes).toEqual(["full", "pill"]);
  });

  it("a longer hold (after a drop) delays the collapse, and a shorter one never cuts the normal delay", () => {
    const { c } = make();
    c.enter();
    c.leave(1000);
    vi.advanceTimersByTime(999);
    expect(c.current).toBe("full");
    vi.advanceTimersByTime(1);
    expect(c.current).toBe("pill");
    c.enter();
    c.leave(-50);
    vi.advanceTimersByTime(599);
    expect(c.current).toBe("full");
    vi.advanceTimersByTime(1);
    expect(c.current).toBe("pill");
  });

  it("re-entering during the delay cancels the collapse", () => {
    const { c, changes } = make();
    c.enter();
    c.leave();
    vi.advanceTimersByTime(400);
    c.enter();
    vi.advanceTimersByTime(1000);
    expect(c.current).toBe("full");
    expect(changes).toEqual(["full"]);
  });

  it("follows backend changes and doesn't re-emit the same mode", () => {
    const { c, changes } = make("full");
    c.setBackend("full");
    c.setBackend("pill");
    c.setBackend("pill");
    c.setBackend("full");
    expect(changes).toEqual(["pill", "full"]);
  });

  it("hovering a full dock changes nothing, and a maximize while hovered waits for the leave", () => {
    const { c, changes } = make("full");
    c.enter();
    c.setBackend("pill");
    expect(c.current).toBe("full");
    c.leave();
    vi.advanceTimersByTime(600);
    expect(c.current).toBe("pill");
    expect(changes).toEqual(["pill"]);
  });
});

describe("easing and tokens", () => {
  it("cubic-bezier matches its endpoints and is monotonic for the Halo curve", () => {
    const e = cubicBezier(0.2, 0.8, 0.2, 1);
    expect(e(0)).toBe(0);
    expect(e(1)).toBe(1);
    let prev = 0;
    for (let t = 0.05; t < 1; t += 0.05) {
      const v = e(t);
      expect(v).toBeGreaterThanOrEqual(prev);
      prev = v;
    }
    // Ease-out: well past halfway at the midpoint.
    expect(e(0.5)).toBeGreaterThan(0.8);
  });

  it("linear bezier is identity", () => {
    const e = cubicBezier(1 / 3, 1 / 3, 2 / 3, 2 / 3);
    expect(e(0.3)).toBeCloseTo(0.3, 4);
  });

  it("parses token strings", () => {
    expect(parseMs("150ms")).toBe(150);
    expect(parseMs(" 600ms ")).toBe(600);
    expect(parseMs("0.2s")).toBe(200);
    expect(parsePx("56px")).toBe(56);
    expect(parseEase("cubic-bezier(0.2, 0.8, 0.2, 1)")(1)).toBe(1);
    expect(parseEase("ease")(0.4)).toBe(0.4);
  });

  it("interpolates shapes", () => {
    expect(lerpShape({ width: 100, height: 28 }, { width: 300, height: 56 }, 0.5)).toEqual({ width: 200, height: 42 });
  });
});

// T09: the softer pill <-> dock transition. The values match tokens.css (tokens.test.ts checks the tokens themselves).
describe("crossfade (T09)", () => {
  const xf: Crossfade = { outEnd: 0.55, inStart: 0.1, inEnd: 0.65 };
  const ps = Array.from({ length: 1001 }, (_, i) => i / 1000);
  const rest = { full: { dock: 1, pill: 0 }, pill: { dock: 0, pill: 1 } } satisfies Record<Mode, Opacities>;

  it("starts with only the outgoing content and ends with only the incoming", () => {
    expect(crossfade(0, xf)).toEqual({ out: 1, in: 0 });
    expect(crossfade(1, xf)).toEqual({ out: 0, in: 1 });
    expect(contentAt("full", rest.pill, 0, xf)).toEqual(rest.pill);
    expect(contentAt("full", rest.pill, 1, xf)).toEqual(rest.full);
    expect(contentAt("pill", rest.full, 0, xf)).toEqual(rest.full);
    expect(contentAt("pill", rest.full, 1, xf)).toEqual(rest.pill);
  });

  it("the incoming content is solid before the end (it lands with the shape, no pop)", () => {
    expect(crossfade(0.65, xf).in).toBe(1);
    expect(crossfade(0.55, xf).out).toBe(0);
  });

  it("never shows a blank capsule: one layer is always at least 0.4 and together at least 0.8", () => {
    for (const [mode, from] of [["full", rest.pill], ["pill", rest.full]] as const) {
      for (const p of ps) {
        const o = contentAt(mode, from, p, xf);
        expect(Math.max(o.dock, o.pill), `${mode} p=${p}`).toBeGreaterThanOrEqual(0.4);
        expect(o.dock + o.pill, `${mode} p=${p}`).toBeGreaterThanOrEqual(0.8 - 1e-9);
      }
    }
  });

  it("is monotonic: the outgoing only fades out, the incoming only fades in", () => {
    let prev = crossfade(0, xf);
    for (const p of ps) {
      const w = crossfade(p, xf);
      expect(w.out).toBeLessThanOrEqual(prev.out);
      expect(w.in).toBeGreaterThanOrEqual(prev.in);
      prev = w;
    }
  });

  it("reversing mid-transition continues from what is on screen (no opacity jump)", () => {
    const mid = contentAt("full", rest.pill, 0.4, xf);
    const back = contentAt("pill", mid, 0, xf);
    expect(back.dock).toBeCloseTo(mid.dock, 12);
    expect(back.pill).toBeCloseTo(mid.pill, 12);
    expect(contentAt("pill", mid, 1, xf)).toEqual(rest.pill);
  });
});

describe("transition timing (T09)", () => {
  it("counts the first frame as one frame elapsed, so the shape moves on the first painted frame", () => {
    const clock = transitionClock(16);
    expect(clock(1000)).toBe(16); // even when the rAF timestamp is before the transition began
    expect(clock(1016)).toBe(32);
    const ease = parseEase("cubic-bezier(0.3, 0.7, 0.4, 1)");
    expect(ease(transitionClock(1000 / 60)(0) / 240)).toBeGreaterThan(0.1);
  });

  it("the softer ease takes smaller steps than the old one and never overshoots", () => {
    const frame = 1000 / 60;
    const maxStep = (token: string, ms: number) => {
      const e = parseEase(token);
      let prev = 0;
      let max = 0;
      for (let t = frame; t < ms + frame; t += frame) {
        const v = e(Math.min(1, t / ms));
        expect(v).toBeLessThanOrEqual(1);
        max = Math.max(max, v - prev);
        prev = v;
      }
      return max;
    };
    const oldStep = maxStep("cubic-bezier(0.2, 0.8, 0.2, 1)", 150);
    const newStep = maxStep("cubic-bezier(0.3, 0.7, 0.4, 1)", 240);
    expect(oldStep).toBeGreaterThan(0.4); // 44% of the width in one frame
    expect(newStep).toBeLessThan(0.17); // about 135 px of an 830 px expand
  });

  it("reduced motion snaps the shape and only crossfades, quickly", () => {
    const t = { expandMs: 240, collapseMs: 200, reducedFadeMs: 120 };
    expect(transitionPlan("full", false, t)).toEqual({ durationMs: 240, animateShape: true });
    expect(transitionPlan("pill", false, t)).toEqual({ durationMs: 200, animateShape: true });
    expect(transitionPlan("full", true, t)).toEqual({ durationMs: 120, animateShape: false });
    expect(transitionPlan("pill", true, t)).toEqual({ durationMs: 120, animateShape: false });
  });
});
