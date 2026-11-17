/** Formats the dock clock (SPEC #8): "2:41" style time and "Mon Nov 16" style date, in the user's locale. */
export function formatTime(d: Date, locale?: string): string {
  return d.toLocaleTimeString(locale, { hour: "numeric", minute: "2-digit" }).replace(/\s?[AP]M$/i, "");
}

export function formatDate(d: Date, locale?: string): string {
  return d.toLocaleDateString(locale, { weekday: "short", month: "short", day: "numeric" }).replace(/,/g, "");
}

/** Milliseconds until the next minute boundary, so the clock updates within 1 s of each minute change. */
export function msUntilNextMinute(d: Date): number {
  return 60_000 - (d.getSeconds() * 1000 + d.getMilliseconds());
}
