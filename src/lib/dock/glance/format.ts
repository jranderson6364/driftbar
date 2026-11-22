// The glances' text (SPEC-M3 #2, #3; STYLE "Glances"), owned by T26. Pure: no DOM or Tauri, so every state is
// unit-tested (format.test.ts). The Now stack's lines, the vertical tiles' labels and the cards' rows all come from
// here, so the dock, the tiles and the cards always agree.
import { formatTime } from "$lib/clock";
import type { Glance, NextEvent, TaskView } from "$lib/ipc/glance";

const MIN = 60_000;
/** The event line turns `--soon` from this many minutes before the start (and stays while the event is on). */
export const SOON_MIN = 10;

/** The Now stack shows the short countdown ("25m", "2h 10m", "now 15m"), as on the style board (DECISIONS #41). The
 *  long forms ("in 25 min", "now · ends in 15 min") leave about 3 title characters in the 176 px slot, so they go in
 *  the line's tooltip and in the event card. One switch, in case Jason wants the long ones on the dock. */
export const STACK_USES_SHORT = true;

/** The glance to show before the backend answers, or when it can't (the T24 stub returns an error). */
export const NO_GLANCE: Glance = { connected: "no", event: null, upcoming: [], task: null, runnersUp: [], pick: "auto" };

const sameDay = (a: Date, b: Date) => a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
/** Whole local days from `now`'s date to `d`'s date (0 = today, 1 = tomorrow, -1 = yesterday). */
function dayDiff(d: Date, now: Date): number {
  const a = Date.UTC(d.getFullYear(), d.getMonth(), d.getDate());
  const b = Date.UTC(now.getFullYear(), now.getMonth(), now.getDate());
  return Math.round((a - b) / 86_400_000);
}
const weekday = (d: Date, locale?: string) => d.toLocaleDateString(locale, { weekday: "short" });
const monthDay = (d: Date, locale?: string) => d.toLocaleDateString(locale, { month: "short", day: "numeric" });
/** "AM" / "PM" in locales that use them, else "". */
function dayPeriod(d: Date, locale?: string): string {
  return d.toLocaleTimeString(locale, { hour: "numeric", minute: "2-digit" }).match(/[AP]M$/i)?.[0] ?? "";
}

/** Minutes, rounded up: at 2:55:30 an event at 3:20 is "25" (the clock shows 2:55), at 2:56:00 it's "24". */
const ceilMin = (ms: number) => Math.max(0, Math.ceil(ms / MIN));

/** "25m" / "2h 10m" / "2h" (short) or "25 min" / "2 h 10 min" / "2 h" (long). */
export function duration(min: number, short: boolean): string {
  if (min < 60) return short ? `${min}m` : `${min} min`;
  const h = Math.floor(min / 60);
  const m = min % 60;
  if (short) return m ? `${h}h ${m}m` : `${h}h`;
  return m ? `${h} h ${m} min` : `${h} h`;
}

/** The event to show now: the first of `upcoming` (else `event`) that hasn't ended. The backend refreshes every
 *  5 minutes, so right after an event ends the dock moves on by itself instead of showing "ends in 0 min". */
export function currentEvent(g: Glance, now: Date): NextEvent | null {
  const list = g.upcoming.length ? g.upcoming : g.event ? [g.event] : [];
  return list.find((e) => Date.parse(e.end) > now.getTime()) ?? null;
}

/** The events still to come or on (the event card's rows). */
export function liveEvents(g: Glance, now: Date): NextEvent[] {
  const list = g.upcoming.length ? g.upcoming : g.event ? [g.event] : [];
  return list.filter((e) => Date.parse(e.end) > now.getTime()).slice(0, 3);
}

export type Countdown = {
  /** The Now stack's suffix: "25m", "2h 10m", "now 15m", "Thu 9:00". */
  short: string;
  /** The tooltip and card form: "in 25 min", "in 2 h 10 min", "now · ends in 15 min", "Thu 9:00". */
  long: string;
  /** The vertical tile's label: "25m", "2h", "now", "Thu". */
  tile: string;
  /** From SOON_MIN minutes before the start, and while the event is on. */
  soon: boolean;
};

/** SPEC-M3 #2: whole minutes under an hour, then hours and minutes, then the day and time if it starts on a later day;
 *  "now · ends in …" while it's on. */
export function countdown(ev: NextEvent, now: Date, locale?: string): Countdown {
  const start = new Date(ev.start);
  const t = now.getTime();
  if (start.getTime() <= t) {
    const left = ceilMin(Date.parse(ev.end) - t);
    return { short: `now ${duration(left, true)}`, long: `now · ends in ${duration(left, false)}`, tile: "now", soon: true };
  }
  const min = ceilMin(start.getTime() - t);
  const soon = min <= SOON_MIN;
  if (!sameDay(start, now)) {
    const at = `${weekday(start, locale)} ${formatTime(start, locale)}`;
    return { short: at, long: at, tile: weekday(start, locale), soon };
  }
  return { short: duration(min, true), long: `in ${duration(min, false)}`, tile: min < 60 ? `${min}m` : `${Math.floor(min / 60)}h`, soon };
}

/** One Now stack line (and its vertical tile). `suffix` follows the title after " · " and never truncates; the title
 *  ends in an ellipsis (CSS) when the slot runs out. */
export type Line = {
  title: string;
  suffix: string;
  /** The tooltip: the full title and the long countdown. */
  tip: string;
  /** The vertical tile's label under the glyph ("—" when empty, "" for Connect Google). */
  tile: string;
  soon: boolean;
  /** "No events" / "No tasks" / "Connect Google": dim text, no suffix. */
  empty: boolean;
  /** Not connected: the link glyph instead of the calendar or task glyph. */
  connect: boolean;
};

const connectLine: Line = { title: "Connect Google", suffix: "", tip: "Connect Google in the dock menu", tile: "", soon: false, empty: true, connect: true };

export function eventLine(g: Glance, now: Date, locale?: string): Line {
  if (g.connected === "no") return connectLine;
  const ev = currentEvent(g, now);
  if (!ev) return { title: "No events", suffix: "", tip: "No timed events in the next 7 days", tile: "—", soon: false, empty: true, connect: false };
  const c = countdown(ev, now, locale);
  return { title: ev.title, suffix: STACK_USES_SHORT ? c.short : c.long, tip: `${ev.title}\n${c.long}`, tile: c.tile, soon: c.soon, empty: false, connect: false };
}

/** "17:00" from the task's local due ISO ("2026-11-20T17:00:00"), as written in the task format (24-hour). */
function dueTime(due: string): string {
  const m = due.match(/T(\d{2}):(\d{2})/);
  return m ? `${m[1]}:${m[2]}` : "";
}
/** Google Tasks has only a date; 23:59 is the task format's default due time (SPEC-M3 #4), so it isn't shown. */
const isDefaultTime = (due: string) => dueTime(due) === "23:59";

/** The Now stack's task suffix: "17:00" today, "Thu" this week, "Nov 30" later (or earlier), "" with no due date. */
export function dueShort(t: TaskView, now: Date, locale?: string): string {
  if (!t.due) return "";
  const d = new Date(t.due);
  const days = dayDiff(d, now);
  if (days === 0) return dueTime(t.due);
  if (days > 0 && days < 7) return weekday(d, locale);
  return monthDay(d, locale);
}

/** The task card's due text: "today 17:00", "tomorrow", "Fri 9:00", "Nov 30", "no due date". */
export function dueLong(t: TaskView, now: Date, locale?: string): string {
  if (!t.due) return "no due date";
  const d = new Date(t.due);
  const days = dayDiff(d, now);
  const time = isDefaultTime(t.due) ? "" : ` ${dueTime(t.due)}`;
  if (days === 0) return isDefaultTime(t.due) ? "today" : `today${time}`;
  if (days === 1) return `tomorrow${time}`;
  if (days > 1 && days < 7) return `${weekday(d, locale)}${time}`;
  return `${monthDay(d, locale)}${time}`;
}

/** "20m", "1h", "1.5h", "3h". */
export function estimate(min: number): string {
  if (min < 60) return `${Math.max(0, Math.round(min))}m`;
  const h = Math.round((min / 60) * 10) / 10;
  return `${h}h`;
}

/** The vertical task tile's label: the title cut to about 6 characters ("Problem set 6" → "Probl…"). */
export function cut(title: string, max = 6): string {
  const chars = [...title.trim()];
  return chars.length <= max ? chars.join("") : `${chars.slice(0, max - 1).join("")}…`;
}

export function taskLine(g: Glance, now: Date, locale?: string): Line {
  if (g.connected === "no") return connectLine;
  const t = g.task;
  if (!t) return { title: "No tasks", suffix: "", tip: "No open tasks", tile: "—", soon: false, empty: true, connect: false };
  const suffix = dueShort(t, now, locale);
  return { title: t.title, suffix, tip: `${t.title}\ndue ${dueLong(t, now, locale)} · ${estimate(t.estimateMin)}`, tile: cut(t.title), soon: false, empty: false, connect: false };
}

/** One event card row: the time column (two lines), the title, and the long relative time. */
export type EventRow = { id: string; top: string; bottom: string; title: string; rel: string; soon: boolean; link: string };

export function eventRows(g: Glance, now: Date, locale?: string): EventRow[] {
  return liveEvents(g, now).map((ev) => {
    const start = new Date(ev.start);
    const c = countdown(ev, now, locale);
    const today = sameDay(start, now);
    return {
      id: ev.id,
      top: today ? formatTime(start, locale) : weekday(start, locale),
      bottom: today ? dayPeriod(start, locale) : formatTime(start, locale),
      title: ev.title,
      rel: c.long,
      soon: c.soon,
      link: ev.htmlLink,
    };
  });
}

/** One task card row's meta line parts (the importance dots are drawn from `importance`). */
export type TaskMeta = { due: string; importance: number; estimate: string; formatOk: boolean };

export function taskMeta(t: TaskView, now: Date, locale?: string): TaskMeta {
  return { due: `due ${dueLong(t, now, locale)}`, importance: Math.max(0, Math.min(5, Math.round(t.importance))), estimate: estimate(t.estimateMin), formatOk: t.formatOk };
}
