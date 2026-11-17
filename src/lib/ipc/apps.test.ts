import { describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));

import { clickAction, dockItems, dragEnd, dropIndex, indicator, movePin, tooltipText, type AppEntry, type AppWindows, type WindowItem } from "./apps";

const pin = (id: string, name = id): AppEntry => ({ id, name, launch: `shell:AppsFolder\\${id}`, iconPath: `${id}.png` });
const win = (hwnd: number, over: Partial<WindowItem> = {}): WindowItem => ({ hwnd, title: `w${hwnd}`, isForeground: false, isMinimized: false, ...over });
const group = (appId: string, windows: WindowItem[], pinned = false): AppWindows => ({ appId, name: appId, iconPath: `${appId}.g.png`, pinned, windows });

describe("dockItems (pin merge and order)", () => {
  const pins = ["Chrome", "Explorer", "Codex", "Claude", "Spotify", "Terminal"].map((id) => pin(id));

  it("keeps the pins in pin order, open or not, and puts other open apps after them", () => {
    const groups = [group("Notepad", [win(1)]), group("Spotify", [win(2)], true), group("Paint", [win(3)])];
    const { pinned, running } = dockItems(pins, groups);
    expect(pinned.map((p) => p.id)).toEqual(["Chrome", "Explorer", "Codex", "Claude", "Spotify", "Terminal"]);
    expect(pinned.map((p) => p.group !== null)).toEqual([false, false, false, false, true, false]);
    expect(running.map((r) => r.id)).toEqual(["Notepad", "Paint"]);
    expect(running.every((r) => !r.pinned)).toBe(true);
  });

  it("shows an open pinned app once (on its pin), never again after the divider", () => {
    const { pinned, running } = dockItems(pins, [group("Chrome", [win(1), win(2)], true)]);
    expect(running).toEqual([]);
    expect(pinned[0].group?.windows.length).toBe(2);
  });

  it("uses the pin's saved icon, falling back to the open app's", () => {
    const noIcon = { ...pin("Chrome"), iconPath: null };
    const { pinned } = dockItems([noIcon], [group("Chrome", [win(1)], true)]);
    expect(pinned[0].iconPath).toBe("Chrome.g.png");
    expect(dockItems([pin("Chrome")], []).pinned[0].iconPath).toBe("Chrome.png");
  });

  it("drops apps with no windows and works with no pins", () => {
    const { pinned, running } = dockItems([], [group("Empty", []), group("Notepad", [win(1)])]);
    expect(pinned).toEqual([]);
    expect(running.map((r) => r.id)).toEqual(["Notepad"]);
  });

  it("an app unpinned a moment ago moves after the divider even before the backend re-emits", () => {
    const stale = [group("Chrome", [win(1)], true)]; // still says pinned
    const { running } = dockItems([], stale);
    expect(running.map((r) => r.id)).toEqual(["Chrome"]);
  });
});

describe("clickAction (launch / focus / minimize)", () => {
  it("launches when nothing is open", () => {
    expect(clickAction(null)).toEqual({ kind: "launch" });
    expect(clickAction(group("A", []))).toEqual({ kind: "launch" });
  });

  it("focuses the most recent window when the app isn't in front", () => {
    expect(clickAction(group("A", [win(7), win(8)]))).toEqual({ kind: "focus", hwnd: 7 });
  });

  it("minimizes the window that's in front", () => {
    expect(clickAction(group("A", [win(7, { isForeground: true }), win(8)]))).toEqual({ kind: "minimize", hwnd: 7 });
  });

  it("restores (focuses) a minimized window, even if it was the last one in front", () => {
    expect(clickAction(group("A", [win(7, { isForeground: true, isMinimized: true })]))).toEqual({ kind: "focus", hwnd: 7 });
    expect(clickAction(group("A", [win(7, { isMinimized: true }), win(8)]))).toEqual({ kind: "focus", hwnd: 7 });
  });
});

describe("indicator", () => {
  it("is none / dot / bar for closed / open / in front", () => {
    expect(indicator(null)).toBe("none");
    expect(indicator(group("A", []))).toBe("none");
    expect(indicator(group("A", [win(1)]))).toBe("dot");
    expect(indicator(group("A", [win(1), win(2, { isForeground: true })]))).toBe("bar");
    expect(indicator(group("A", [win(1, { isForeground: true, isMinimized: true })]))).toBe("dot");
  });
});

describe("tooltipText (window list on hover)", () => {
  const item = (windows: WindowItem[]) => ({ id: "A", name: "Notepad", iconPath: null, pinned: false, group: group("A", windows) });

  it("lists the windows by title under the app name", () => {
    expect(tooltipText(item([win(1, { title: "a.txt - Notepad" }), win(2, { title: "b.txt - Notepad" })]))).toBe("Notepad\n• a.txt - Notepad\n• b.txt - Notepad");
  });

  it("is just the name when closed, untitled, or titled the same", () => {
    expect(tooltipText({ ...item([]), group: null })).toBe("Notepad");
    expect(tooltipText(item([win(1, { title: "  " })]))).toBe("Notepad");
    expect(tooltipText(item([win(1, { title: "Notepad" })]))).toBe("Notepad");
  });
});

describe("movePin and dropIndex (drag to reorder)", () => {
  it("moves an item and keeps the rest in order", () => {
    expect(movePin(["a", "b", "c", "d"], 0, 2)).toEqual(["b", "c", "a", "d"]);
    expect(movePin(["a", "b", "c", "d"], 3, 0)).toEqual(["d", "a", "b", "c"]);
    expect(movePin(["a", "b", "c"], 1, 1)).toEqual(["a", "b", "c"]);
    expect(movePin(["a", "b", "c"], 0, 99)).toEqual(["b", "c", "a"]);
    expect(movePin(["a", "b"], 5, 0)).toEqual(["a", "b"]);
  });

  it("drops where the pointer is relative to the other pins' centers", () => {
    const centers = [20, 68, 116, 164]; // 40 px icons, 8 px gap
    expect(dropIndex(0, centers, 2)).toBe(0);
    expect(dropIndex(70, centers, 0)).toBe(1); // past b's center: after b
    expect(dropIndex(200, centers, 0)).toBe(3); // last
    expect(dropIndex(100, centers, 2)).toBe(2); // still in its own slot
    expect(movePin(["a", "b", "c", "d"], 0, dropIndex(120, centers, 0))).toEqual(["b", "c", "a", "d"]);
  });
});

describe("dragEnd (release vs cancel)", () => {
  it("a release after a drag swallows the click and saves a changed order", () => {
    expect(dragEnd("up", true, true)).toEqual({ swallowClick: true, save: true, restore: false });
    expect(dragEnd("up", true, false)).toEqual({ swallowClick: true, save: false, restore: false });
  });

  it("a plain click is neither swallowed nor saved", () => {
    expect(dragEnd("up", false, false)).toEqual({ swallowClick: false, save: false, restore: false });
  });

  it("a cancel never swallows the next real click and never saves; it restores a moved order", () => {
    expect(dragEnd("cancel", true, true)).toEqual({ swallowClick: false, save: false, restore: true });
    expect(dragEnd("cancel", true, false)).toEqual({ swallowClick: false, save: false, restore: false });
    expect(dragEnd("cancel", false, false)).toEqual({ swallowClick: false, save: false, restore: false });
  });
});
