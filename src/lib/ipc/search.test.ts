import { describe, expect, it } from "vitest";
import { acceptFiles, confirmText, enterAction, keyAction, mergeResults, moveSelection, needsConfirmation, POWER, powerPress, resultsAreCurrent, toggleMode, type SearchResult } from "./search";

const r = (id: string, kind: SearchResult["kind"]): SearchResult => ({ id, kind, title: id, subtitle: null, iconPath: null });

describe("mode toggle and keys", () => {
  it("Tab toggles Local and Web both ways", () => {
    expect(toggleMode("local")).toBe("web");
    expect(toggleMode("web")).toBe("local");
    expect(toggleMode(toggleMode("local"))).toBe("local");
    expect(keyAction("Tab")).toBe("toggle");
  });

  it("maps the panel keys and ignores the rest", () => {
    expect(keyAction("ArrowUp")).toBe("up");
    expect(keyAction("ArrowDown")).toBe("down");
    expect(keyAction("Enter")).toBe("open");
    expect(keyAction("Escape")).toBe("close");
    expect(keyAction("a")).toBeNull();
    expect(keyAction("Backspace")).toBeNull();
  });
});

describe("selection", () => {
  it("wraps and handles empty lists", () => {
    expect(moveSelection(0, 1, 3)).toBe(1);
    expect(moveSelection(2, 1, 3)).toBe(0);
    expect(moveSelection(0, -1, 3)).toBe(2);
    expect(moveSelection(-1, 1, 3)).toBe(0);
    expect(moveSelection(-1, -1, 3)).toBe(2);
    expect(moveSelection(0, 1, 0)).toBe(-1);
  });
});

describe("late file results", () => {
  const local = [r("app:a", "app"), r("setting:s", "setting"), r("web:q", "web")];
  const files = { query: "rep", results: [r("file:1", "file"), r("file:2", "file")] };

  it("go after apps and Settings and before the web row", () => {
    expect(mergeResults(local, files, "rep").map((x) => x.id)).toEqual(["app:a", "setting:s", "file:1", "file:2", "web:q"]);
    expect(mergeResults(local, files, " rep ").map((x) => x.id)).toContain("file:1");
  });

  it("from an older query are dropped", () => {
    expect(acceptFiles("repo", files)).toBe(false);
    expect(mergeResults(local, files, "repo").map((x) => x.id)).toEqual(["app:a", "setting:s", "web:q"]);
    expect(acceptFiles("", { query: "", results: [] })).toBe(false);
    expect(mergeResults(local, null, "rep")).toHaveLength(3);
  });
});

describe("power confirmation", () => {
  it("asks before Restart, Shut down and Sign out only", () => {
    expect(POWER.map((p) => p.action)).toEqual(["lock", "sleep", "restart", "shutdown", "signout"]);
    expect(POWER.map((p) => needsConfirmation(p.action))).toEqual([false, false, true, true, true]);
    expect(powerPress("restart")).toEqual({ run: false, confirm: "restart", close: false });
    expect(powerPress("signout")).toEqual({ run: false, confirm: "signout", close: false });
    expect(confirmText("shutdown")).toBe("Shut down now?");
  });
});

describe("the panel closes after any power action", () => {
  it("closes whenever an action runs, never while asking", () => {
    for (const p of POWER) {
      const step = powerPress(p.action, true);
      expect(step).toEqual({ run: true, confirm: null, close: true });
    }
    expect(powerPress("lock")).toEqual({ run: true, confirm: null, close: true });
    expect(powerPress("sleep")).toEqual({ run: true, confirm: null, close: true });
    expect(powerPress("shutdown").close).toBe(false);
  });
});

describe("Enter never opens stale rows", () => {
  const localRows = [r("app:Chrome", "app"), r("web:chr", "web")];

  it("Tab then Enter before the web results arrive runs the Google search for the current text", () => {
    // Rows still belong to local mode for "chr"; the user pressed Tab (now web) and Enter at once.
    const resultsFor = { query: "chr", mode: "local" as const };
    expect(resultsAreCurrent(resultsFor, "chr", "web")).toBe(false);
    expect(enterAction("chr", "web", resultsFor, localRows, 0)).toEqual({ kind: "open", id: "web:chr" });
    expect(enterAction("  chr ", "web", null, [], -1)).toEqual({ kind: "open", id: "web:chr" });
    expect(enterAction("  ", "web", null, [], -1)).toEqual({ kind: "none" });
  });

  it("waits in local mode when the rows are for an older query", () => {
    const resultsFor = { query: "ch", mode: "local" as const };
    expect(enterAction("chr", "local", resultsFor, localRows, 0)).toEqual({ kind: "wait" });
    expect(enterAction("chr", "local", null, [], -1)).toEqual({ kind: "wait" });
  });

  it("opens the selected row when the rows are current", () => {
    const resultsFor = { query: "chr", mode: "local" as const };
    expect(enterAction("chr ", "local", resultsFor, localRows, 0)).toEqual({ kind: "open", id: "app:Chrome" });
    expect(enterAction("chr", "local", resultsFor, localRows, 1)).toEqual({ kind: "open", id: "web:chr" });
    expect(enterAction("chr", "local", resultsFor, [], -1)).toEqual({ kind: "none" });
  });
});
