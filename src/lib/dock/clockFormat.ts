// Clock logic owned by T05 (SPEC #8). The short time and date stay in $lib/clock (T01); this adds the
// full date for the hover tooltip and the "is the shown minute stale?" check used after a wake or unhide.

/** "Tuesday, November 17, 2026" style, in the user's locale: the date shown on hover. */
export function formatLongDate(d: Date, locale?: string): string {
  return d.toLocaleDateString(locale, { weekday: "long", year: "numeric", month: "long", day: "numeric" });
}

/** True when `shown` and `now` fall in different minutes (the clock must re-render now). */
export function minuteChanged(shown: Date, now: Date): boolean {
  return Math.floor(shown.getTime() / 60_000) !== Math.floor(now.getTime() / 60_000);
}

/** "Nov 17" style: the vertical dock's date line (T16, STYLE "Vertical dock"; the weekday moves to the tooltip). */
export function formatShortDate(d: Date, locale?: string): string {
  return d.toLocaleDateString(locale, { month: "short", day: "numeric" }).replace(/,/g, "");
}

/** The vertical pill's two lines, hour over minutes ("2" / "55"), from the dock's short time ("2:55"). A locale
 *  without a ":" separator keeps the whole time on the first line. */
export function splitTime(time: string): { hour: string; minutes: string } {
  const m = /^(\D*\d+)\D+(\d+)(.*)$/.exec(time.trim());
  return m ? { hour: m[1], minutes: m[2] + m[3] } : { hour: time, minutes: "" };
}
