import { describe, expect, it } from "vitest";
import { formatDate, formatTime, msUntilNextMinute } from "./clock";

describe("clock", () => {
  const d = new Date(2026, 10, 16, 14, 41, 30, 250); // Mon Nov 16 2026, 2:41:30.250 PM

  it("formats 12-hour time without AM/PM", () => {
    expect(formatTime(d, "en-US")).toBe("2:41");
  });

  it("formats the short date", () => {
    expect(formatDate(d, "en-US")).toBe("Mon Nov 16");
  });

  it("schedules the next tick at the minute boundary", () => {
    expect(msUntilNextMinute(d)).toBe(29_750);
  });
});
