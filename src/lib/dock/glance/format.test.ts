import { describe, expect, it } from "vitest";
import type { Glance, NextEvent, TaskView } from "$lib/ipc/glance";
import { countdown, currentEvent, cut, dueLong, dueShort, duration, estimate, eventLine, eventRows, NO_GLANCE, taskLine, taskMeta } from "./format";

const L = "en-US";
// Local times (the tests run in the machine's zone; everything is built from local Date parts).
const at = (h: number, m = 0, s = 0, day = 20) => new Date(2026, 10, day, h, m, s); // Fri Nov 20 2026 (day 20)
const ev = (title: string, start: Date, lenMin = 60, id = title): NextEvent => ({
  id,
  title,
  start: start.toISOString(),
  end: new Date(start.getTime() + lenMin * 60_000).toISOString(),
  calendar: "primary",
  htmlLink: `https://calendar.google.com/x/${id}`,
});
const task = (title: string, due: string | null, extra: Partial<TaskView> = {}): TaskView => ({ id: title, title, due, importance: 4, estimateMin: 180, formatOk: true, list: "L", ...extra });
const glance = (g: Partial<Glance>): Glance => ({ ...NO_GLANCE, connected: "yes", ...g });

describe("countdown text (SPEC-M3 #2)", () => {
  it("whole minutes under an hour", () => {
    const c = countdown(ev("Lecture", at(15, 20)), at(14, 55), L);
    expect(c).toEqual({ short: "25m", long: "in 25 min", tile: "25m", soon: false });
  });

  it("hours and minutes from an hour on, the tile shows hours", () => {
    expect(countdown(ev("Team sync", at(17, 5)), at(14, 55), L)).toEqual({ short: "2h 10m", long: "in 2 h 10 min", tile: "2h", soon: false });
    expect(countdown(ev("Team sync", at(16, 55)), at(14, 55), L).long).toBe("in 2 h");
    expect(countdown(ev("Team sync", at(15, 55)), at(14, 55), L).short).toBe("1h");
  });

  it("the day and time when it starts on a later day", () => {
    const c = countdown(ev("Lab section", at(9, 0, 0, 21)), at(14, 55), L);
    expect(c).toEqual({ short: "Sat 9:00", long: "Sat 9:00", tile: "Sat", soon: false });
  });

  it("is highlighted from 10 minutes before, not 11", () => {
    expect(countdown(ev("Lecture", at(15, 20)), at(15, 10), L)).toMatchObject({ short: "10m", soon: true });
    expect(countdown(ev("Lecture", at(15, 20)), at(15, 9), L)).toMatchObject({ short: "11m", soon: false });
  });

  it("now · ends in … while it's on, highlighted", () => {
    const c = countdown(ev("Lecture", at(14, 30), 40), at(14, 55), L);
    expect(c).toEqual({ short: "now 15m", long: "now · ends in 15 min", tile: "now", soon: true });
  });

  it("rounds up to the minute, so it agrees with the clock and rolls over on the minute", () => {
    const e = ev("Lecture", at(15, 20));
    expect(countdown(e, at(14, 55, 0), L).short).toBe("25m");
    expect(countdown(e, at(14, 55, 30), L).short).toBe("25m"); // the clock still shows 2:55
    expect(countdown(e, at(14, 55, 59), L).short).toBe("25m");
    expect(countdown(e, at(14, 56, 0), L).short).toBe("24m"); // the minute timer fires here
    expect(countdown(e, at(14, 20, 0), L).short).toBe("1h"); // 60 min: hours from here
    expect(countdown(e, at(14, 20, 1), L).short).toBe("1h"); // 59 min 59 s still rounds up to 60
    expect(countdown(e, at(14, 21, 0), L).short).toBe("59m");
  });

  it("duration forms", () => {
    expect([duration(0, true), duration(59, true), duration(60, true), duration(61, false)]).toEqual(["0m", "59m", "1h", "1 h 1 min"]);
  });
});

describe("the Now stack's event line", () => {
  it("title and short countdown", () => {
    const l = eventLine(glance({ event: ev("Lecture", at(15, 20)), upcoming: [ev("Lecture", at(15, 20))] }), at(14, 55), L);
    expect(l).toMatchObject({ title: "Lecture", suffix: "25m", tile: "25m", soon: false, empty: false, connect: false });
    expect(l.tip).toBe("Lecture\nin 25 min");
  });

  it("No events, and Connect Google when not connected", () => {
    expect(eventLine(glance({}), at(14, 55), L)).toMatchObject({ title: "No events", suffix: "", tile: "—", empty: true, connect: false });
    expect(eventLine({ ...NO_GLANCE }, at(14, 55), L)).toMatchObject({ title: "Connect Google", tile: "", empty: true, connect: true });
  });

  it("offline keeps the last data", () => {
    const g = glance({ connected: "offline", event: ev("Lecture", at(15, 20)), upcoming: [ev("Lecture", at(15, 20))] });
    expect(eventLine(g, at(14, 55), L)).toMatchObject({ title: "Lecture", suffix: "25m" });
  });

  it("moves on from an event that ended before the backend refreshed", () => {
    const done = ev("Office hours", at(13, 50), 60);
    const next = ev("Lecture", at(15, 20));
    const g = glance({ event: done, upcoming: [done, next] });
    expect(currentEvent(g, at(14, 51))?.title).toBe("Lecture");
    expect(eventLine(g, at(14, 51), L)).toMatchObject({ title: "Lecture", suffix: "29m" });
    expect(eventLine(glance({ event: done, upcoming: [done] }), at(14, 51), L).title).toBe("No events");
    // Still on one minute earlier.
    expect(eventLine(g, at(14, 49), L).suffix).toBe("now 1m");
  });

  it("falls back to `event` when `upcoming` is empty", () => {
    expect(currentEvent(glance({ event: ev("Lecture", at(15, 20)) }), at(14, 55))?.title).toBe("Lecture");
  });
});

describe("the task line and due text (SPEC-M3 #3)", () => {
  const now = at(14, 55);
  it("today: the due time, 24-hour", () => {
    const l = taskLine(glance({ task: task("Problem set 6", "2026-11-20T17:00:00") }), now, L);
    expect(l).toMatchObject({ title: "Problem set 6", suffix: "17:00", tile: "Probl…", empty: false });
    expect(l.tip).toBe("Problem set 6\ndue today 17:00 · 3h");
  });

  it("later this week: the weekday; later: the date; none: nothing", () => {
    expect(dueShort(task("a", "2026-11-21T23:59:00"), now, L)).toBe("Sat");
    expect(dueShort(task("a", "2026-11-26T09:00:00"), now, L)).toBe("Thu");
    expect(dueShort(task("a", "2026-11-27T09:00:00"), now, L)).toBe("Nov 27");
    expect(dueShort(task("a", "2026-11-18T09:00:00"), now, L)).toBe("Nov 18");
    expect(dueShort(task("a", null), now, L)).toBe("");
  });

  it("the card's due text hides the default 23:59", () => {
    expect(dueLong(task("a", "2026-11-20T23:59:00"), now, L)).toBe("today");
    expect(dueLong(task("a", "2026-11-21T23:59:00"), now, L)).toBe("tomorrow");
    expect(dueLong(task("a", "2026-11-21T09:30:00"), now, L)).toBe("tomorrow 09:30");
    expect(dueLong(task("a", "2026-11-24T23:59:00"), now, L)).toBe("Tue");
    expect(dueLong(task("a", null), now, L)).toBe("no due date");
  });

  it("No tasks, and Connect Google", () => {
    expect(taskLine(glance({}), now, L)).toMatchObject({ title: "No tasks", tile: "—", empty: true });
    expect(taskLine(NO_GLANCE, now, L)).toMatchObject({ title: "Connect Google", connect: true });
  });

  it("estimates", () => {
    expect([estimate(20), estimate(60), estimate(90), estimate(180), estimate(100)]).toEqual(["20m", "1h", "1.5h", "3h", "1.7h"]);
  });

  it("card meta clamps importance to 0-5 and carries format?", () => {
    expect(taskMeta(task("a", null, { importance: 9, formatOk: false }), now, L)).toEqual({ due: "due no due date", importance: 5, estimate: "3h", formatOk: false });
  });
});

describe("truncation", () => {
  it("cuts the tile title to about 6 characters with an ellipsis", () => {
    expect(cut("Problem set 6")).toBe("Probl…");
    expect(cut("Read 9")).toBe("Read 9");
    expect(cut("  Email  ")).toBe("Email");
    expect(cut("Écrire résumé")).toBe("Écrir…");
    expect([...cut("Write the project proposal draft")].length).toBe(6);
  });

  it("keeps the long title whole in the line (CSS ends it in an ellipsis) and the suffix apart", () => {
    const long = "Department seminar: methods for very long event titles";
    const l = eventLine(glance({ upcoming: [ev(long, at(15, 35))] }), at(14, 55), L);
    expect(l.title).toBe(long);
    expect(l.suffix).toBe("40m");
  });
});

describe("the event card's rows", () => {
  it("time column, title and long relative time, at most three, ended ones dropped", () => {
    const g = glance({ upcoming: [ev("Done", at(13, 0), 60), ev("Lecture", at(15, 20)), ev("Team sync", at(17, 5)), ev("Lab section", at(9, 0, 0, 21)), ev("Extra", at(10, 0, 0, 21))] });
    const rows = eventRows(g, at(14, 55), L);
    expect(rows.map((r) => [r.top, r.bottom, r.title, r.rel])).toEqual([
      ["3:20", "PM", "Lecture", "in 25 min"],
      ["5:05", "PM", "Team sync", "in 2 h 10 min"],
      ["Sat", "9:00", "Lab section", "Sat 9:00"],
    ]);
    expect(rows[0].link).toBe("https://calendar.google.com/x/Lecture");
  });
});
