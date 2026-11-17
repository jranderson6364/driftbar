import { describe, expect, it, vi } from "vitest";
import { DockController, cubicBezier, displayed, fadeIn, lerpShape, parseEase, parseMs, parsePx, type Mode } from "./dockState";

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

  it("interpolates shapes and fades content in over the last part", () => {
    expect(lerpShape({ width: 100, height: 28 }, { width: 300, height: 56 }, 0.5)).toEqual({ width: 200, height: 42 });
    expect(fadeIn(0, 150, 80)).toBe(0);
    expect(fadeIn(70, 150, 80)).toBe(0);
    expect(fadeIn(110, 150, 80)).toBe(0.5);
    expect(fadeIn(150, 150, 80)).toBe(1);
  });
});
