import { describe, expect, it } from "vitest";
import { formatTime } from "$lib/clock";
import { formatLongDate, formatShortDate, minuteChanged, splitTime } from "./clockFormat";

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

  it("formats the vertical date without the weekday (T16)", () => {
    expect(formatShortDate(d, "en-US")).toBe("Nov 17");
    expect(formatShortDate(new Date(2026, 8, 30), "en-US")).toBe("Sep 30");
  });

  it("splits the pill's time into hour over minutes (T16)", () => {
    expect(splitTime(formatTime(d, "en-US"))).toEqual({ hour: "2", minutes: "41" });
    expect(splitTime("10:05")).toEqual({ hour: "10", minutes: "05" });
    expect(splitTime("14.41")).toEqual({ hour: "14", minutes: "41" });
    expect(splitTime("noon")).toEqual({ hour: "noon", minutes: "" });
  });
});
