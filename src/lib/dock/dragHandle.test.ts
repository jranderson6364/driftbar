import { describe, expect, it } from "vitest";
import { isDragHandle, pastThreshold, type PathNode } from "./dragHandle";

const n = (tag: string, classes: string[] = [], extra: Partial<PathNode> = {}): PathNode => ({ tag, classes, ...extra });

describe("isDragHandle (T17)", () => {
  it("the empty background drags the dock", () => {
    expect(isDragHandle([])).toBe(true);
    expect(isDragHandle([n("DIV", ["layer", "dock"])])).toBe(true);
    expect(isDragHandle([n("DIV", ["apps"]), n("DIV", ["layer"])])).toBe(true);
  });

  it("the clock drags the dock, wherever the press lands in it", () => {
    expect(isDragHandle([n("BUTTON", ["clock-group"])])).toBe(true);
    expect(isDragHandle([n("SPAN", ["clock"]), n("BUTTON", ["clock-group", "v"])])).toBe(true);
    expect(isDragHandle([n("SPAN", ["date"]), n("BUTTON", ["clock-group"]), n("DIV", ["layer"])])).toBe(true);
  });

  it("app icons keep their press (they drag to reorder pins), and so do other controls", () => {
    expect(isDragHandle([n("IMG"), n("BUTTON", ["app"]), n("DIV", ["apps"])])).toBe(false);
    expect(isDragHandle([n("SPAN", ["run"]), n("BUTTON", ["app"])])).toBe(false);
    expect(isDragHandle([n("BUTTON", ["status-item"])])).toBe(false);
    expect(isDragHandle([n("DIV", [], { role: "button" })])).toBe(false);
    expect(isDragHandle([n("DIV", [], { draggable: true })])).toBe(false);
    expect(isDragHandle([n("A")])).toBe(false);
  });
});

describe("pastThreshold (T17)", () => {
  it("small jitter is a click; moving past the threshold is a drag", () => {
    expect(pastThreshold(0, 0, 6)).toBe(false);
    expect(pastThreshold(3, 4, 6)).toBe(false);
    expect(pastThreshold(6, 0, 6)).toBe(true);
    expect(pastThreshold(-4, -5, 6)).toBe(true);
  });
});
