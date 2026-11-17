import { describe, expect, it } from "vitest";
import { formatLongDate, minuteChanged } from "./clockFormat";

describe("clockFormat", () => {
  const d = new Date(2026, 10, 17, 14, 41, 30, 250); // Tue Nov 17 2026, 2:41:30.250 PM

  it("formats the full date for the hover", () => {
    expect(formatLongDate(d, "en-US")).toBe("Tuesday, November 17, 2026");
  });

  it("detects a stale minute (after a wake or an unhide)", () => {
    expect(minuteChanged(d, new Date(2026, 10, 17, 14, 41, 59, 999))).toBe(false);
    expect(minuteChanged(d, new Date(2026, 10, 17, 14, 42, 0, 0))).toBe(true);
    expect(minuteChanged(d, new Date(2026, 10, 18, 9, 0))).toBe(true);
  });
});
