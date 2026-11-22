//! Secret iCal (`.ics`) feeds (SPEC-M3 #2, for example Canvas). Seam by T23; built by T24.
//!
//! [`fetch`] downloads one `glance.icsFeeds` URL (config.rs [`crate::config::glance`]); [`parse`] reads its VEVENTs
//! with `icalendar`'s parser and expands recurrences (RRULE, RDATE, EXDATE, RECURRENCE-ID overrides) for the window
//! with `rrule`, in the event's own time zone. `glance` merges the result with the Google events. No commands.
//!
//! Time zones: `Z` times are UTC, `TZID=<IANA name>` uses that zone (chrono-tz, via rrule), and a floating time, or a
//! TZID that isn't an IANA name (for example Outlook's "Pacific Standard Time"), is read as local time. VTIMEZONE
//! blocks themselves aren't read.
//!
//! Feed URLs are secret-like: log them only through [`crate::config::redact_feed`]; errors never carry the URL.

use chrono::{DateTime, Duration, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use icalendar::parser::{Component, Property, read_calendar, unfold};
use rrule::{RRuleSet, Tz};
use std::collections::HashMap;
use tauri::AppHandle;

use crate::glance::RawEvent;

/// Feeds bigger than this are refused (a calendar export, not a feed).
const MAX_BYTES: usize = 8 * 1024 * 1024;
/// At most this many instances of one recurring event inside the window.
const MAX_INSTANCES: u16 = 500;

pub fn init(_app: &AppHandle) {}

/// `webcal://` is just `https://` for a subscription.
pub(crate) fn fetch_url(url: &str) -> String {
    let url = url.trim();
    match url.split_once("://") {
        Some((s, rest)) if s.eq_ignore_ascii_case("webcal") || s.eq_ignore_ascii_case("webcals") => format!("https://{rest}"),
        _ => url.to_string(),
    }
}

/// Downloads one feed. The error names the host only.
pub(crate) fn fetch(url: &str) -> Result<String, String> {
    let resp = crate::google::http().get(fetch_url(url)).send().map_err(crate::google::net_err("ics"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("ics: HTTP {}", status.as_u16()));
    }
    let body = resp.text().map_err(crate::google::net_err("ics body"))?;
    if body.len() > MAX_BYTES {
        return Err(format!("ics: feed is {} MB, over the limit", body.len() / 1_000_000));
    }
    Ok(body)
}

/// The feed's name for the event card: `X-WR-CALNAME`, else `fallback` (the host).
fn feed_name(cal_props: &[Property<'_>], fallback: &str) -> String {
    cal_props.iter().find(|p| p.name.as_str().eq_ignore_ascii_case("X-WR-CALNAME")).map(|p| text(p.val.as_str())).filter(|s| !s.is_empty()).unwrap_or_else(|| fallback.to_string())
}

/// iCal TEXT unescaping (`\,` `\;` `\n` `\\`).
fn text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n' | 'N') => out.push(' '),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}

fn prop<'a>(c: &'a Component<'a>, name: &str) -> Option<&'a Property<'a>> {
    c.properties.iter().find(|p| p.name.as_str().eq_ignore_ascii_case(name))
}

fn param<'a>(p: &'a Property<'a>, key: &str) -> Option<&'a str> {
    p.params.iter().find(|x| x.key.as_str().eq_ignore_ascii_case(key)).and_then(|x| x.val.as_ref()).map(|v| v.as_str().trim_matches('"'))
}

/// A DATE-TIME property's content line for rrule's parser (`NAME;TZID=X:VALUE`), with the TZID dropped when it isn't
/// an IANA name rrule knows (then the time is floating, read as local).
fn content_line(name: &str, p: &Property<'_>) -> String {
    let val = p.val.as_str().trim();
    match param(p, "TZID") {
        Some(tz) if !val.ends_with('Z') && known_tz(tz) => format!("{name};TZID={tz}:{val}"),
        _ => format!("{name}:{val}"),
    }
}

/// rrule's parser needs a rule; this one is only there so a lone DTSTART parses.
const ONE: &str = "RRULE:FREQ=DAILY;COUNT=1";

fn known_tz(tz: &str) -> bool {
    format!("DTSTART;TZID={tz}:20260101T000000
{ONE}").parse::<RRuleSet>().is_ok()
}

/// True when the property is a DATE (all-day), not a DATE-TIME.
fn is_date(p: &Property<'_>) -> bool {
    param(p, "VALUE").is_some_and(|v| v.eq_ignore_ascii_case("DATE")) || !p.val.as_str().contains('T')
}

/// One DATE-TIME value as an instant (UTC, TZID or floating local). rrule's parser does the zone lookup.
fn instant(p: &Property<'_>) -> Option<DateTime<Utc>> {
    let set: RRuleSet = format!("{}
{ONE}", content_line("DTSTART", p)).parse().ok()?;
    Some(set.get_dt_start().with_timezone(&Utc))
}

/// `DURATION` (`PT1H30M`, `P1D`, `-PT5M`) in seconds.
fn duration(s: &str) -> Option<i64> {
    let s = s.trim();
    let (sign, s) = match s.strip_prefix('-') {
        Some(r) => (-1, r),
        None => (1, s.strip_prefix('+').unwrap_or(s)),
    };
    let s = s.strip_prefix('P')?;
    let (mut total, mut num, mut in_time) = (0i64, String::new(), false);
    for c in s.chars() {
        match c {
            'T' => in_time = true,
            '0'..='9' => num.push(c),
            _ => {
                let n: i64 = num.parse().ok()?;
                num.clear();
                total += n * match (c, in_time) {
                    ('W', false) => 7 * 86400,
                    ('D', false) => 86400,
                    ('H', true) => 3600,
                    ('M', true) => 60,
                    ('S', true) => 1,
                    _ => return None,
                };
            }
        }
    }
    num.is_empty().then_some(sign * total)
}

/// Every timed occurrence of the feed's events that overlaps `[from, to)`, as [`RawEvent`]s (all-day events are
/// returned flagged, so the merge can skip and count them). `fallback_name` names the feed when it has no
/// `X-WR-CALNAME`.
pub(crate) fn parse(body: &str, fallback_name: &str, from: DateTime<Local>, to: DateTime<Local>) -> Result<Vec<RawEvent>, String> {
    let unfolded = unfold(body);
    let cal = read_calendar(&unfolded).map_err(|_| "ics: not a calendar".to_string())?;
    let name = feed_name(&cal.properties, fallback_name);
    let events: Vec<&Component<'_>> = cal.components.iter().filter(|c| c.name.as_str().eq_ignore_ascii_case("VEVENT")).collect();

    // RECURRENCE-ID overrides, by UID and the original start: they replace that generated instance.
    let mut overrides: HashMap<(String, i64), &Component<'_>> = HashMap::new();
    for e in &events {
        if let (Some(uid), Some(rid)) = (prop(e, "UID"), prop(e, "RECURRENCE-ID"))
            && let Some(t) = recurrence_key(rid)
        {
            overrides.insert((uid.val.as_str().to_string(), t), e);
        }
    }

    let mut out = Vec::new();
    for e in &events {
        if prop(e, "RECURRENCE-ID").is_some() {
            continue; // emitted through its master below (or alone when it has none)
        }
        let uid = prop(e, "UID").map(|p| p.val.as_str().to_string()).unwrap_or_default();
        let Some(ds) = prop(e, "DTSTART") else { continue };
        if is_date(ds) {
            if let Some(ev) = all_day(e, &uid, &name) {
                out.push(ev);
            }
            continue;
        }
        let Some(start0) = instant(ds) else { continue };
        let dur = event_duration(e, start0);
        let starts = occurrences(e, ds, from - Duration::seconds(dur.max(0)), to)?;
        for s in starts {
            let key = (uid.clone(), s.timestamp());
            if let Some(o) = overrides.remove(&key) {
                if let Some(ev) = single(o, &uid, &name) {
                    out.push(ev);
                }
                continue;
            }
            out.push(raw(e, &uid, &name, s, s + Duration::seconds(dur)));
        }
    }
    // Overrides whose master didn't generate them (moved into the window, or no master in the feed).
    for (_, o) in overrides {
        let uid = prop(o, "UID").map(|p| p.val.as_str().to_string()).unwrap_or_default();
        if let Some(ev) = single(o, &uid, &name) {
            out.push(ev);
        }
    }
    let (from, to) = (from.with_timezone(&Utc), to.with_timezone(&Utc));
    out.retain(|e| e.all_day || (e.end.with_timezone(&Utc) > from && e.start.with_timezone(&Utc) < to));
    Ok(out)
}

fn recurrence_key(rid: &Property<'_>) -> Option<i64> {
    if is_date(rid) {
        let d = NaiveDate::parse_from_str(rid.val.as_str().get(..8)?, "%Y%m%d").ok()?;
        return Some(Local.from_local_datetime(&d.and_hms_opt(0, 0, 0)?).earliest()?.timestamp());
    }
    instant(rid).map(|t| t.timestamp())
}

/// DTEND − DTSTART, else DURATION, else 0 (RFC 5545: a DATE-TIME event without either has no length).
fn event_duration(e: &Component<'_>, start: DateTime<Utc>) -> i64 {
    if let Some(end) = prop(e, "DTEND").and_then(instant) {
        return (end - start).num_seconds().max(0);
    }
    prop(e, "DURATION").and_then(|p| duration(p.val.as_str())).unwrap_or(0).max(0)
}

/// The instance starts in `[from, to)`: DTSTART alone, or the RRULE/RDATE set minus EXDATE.
fn occurrences(e: &Component<'_>, ds: &Property<'_>, from: DateTime<Local>, to: DateTime<Local>) -> Result<Vec<DateTime<Utc>>, String> {
    let mut lines = vec![content_line("DTSTART", ds)];
    let mut recurring = false;
    for p in &e.properties {
        let n = p.name.as_str().to_ascii_uppercase();
        match n.as_str() {
            "RRULE" => {
                recurring = true;
                lines.push(format!("RRULE:{}", p.val.as_str().trim()));
            }
            "RDATE" | "EXDATE" if !is_date(p) => {
                recurring |= n == "RDATE";
                lines.push(content_line(&n, p));
            }
            _ => {}
        }
    }
    if !recurring {
        return Ok(instant(ds).into_iter().collect());
    }
    let Ok(set) = lines.join("\n").parse::<RRuleSet>() else {
        // An RRULE rrule can't read: keep the first instance rather than drop the event.
        return Ok(instant(ds).into_iter().collect());
    };
    let tz = Tz::UTC;
    let set = set.after(from.with_timezone(&tz)).before(to.with_timezone(&tz));
    Ok(set.all(MAX_INSTANCES).dates.into_iter().map(|d| d.with_timezone(&Utc)).collect())
}

/// One stand-alone (override) instance with its own DTSTART/DTEND.
fn single(e: &Component<'_>, uid: &str, name: &str) -> Option<RawEvent> {
    let ds = prop(e, "DTSTART")?;
    if is_date(ds) {
        return all_day(e, uid, name);
    }
    let s = instant(ds)?;
    Some(raw(e, uid, name, s, s + Duration::seconds(event_duration(e, s))))
}

fn all_day(e: &Component<'_>, uid: &str, name: &str) -> Option<RawEvent> {
    let ds = prop(e, "DTSTART")?;
    let d = NaiveDate::parse_from_str(ds.val.as_str().get(..8)?, "%Y%m%d").ok()?;
    let s = Local.from_local_datetime(&NaiveDateTime::from(d)).earliest()?;
    let mut ev = raw(e, uid, name, s.with_timezone(&Utc), s.with_timezone(&Utc) + Duration::days(1));
    ev.all_day = true;
    Some(ev)
}

fn raw(e: &Component<'_>, uid: &str, name: &str, start: DateTime<Utc>, end: DateTime<Utc>) -> RawEvent {
    let status = prop(e, "STATUS").map(|p| p.val.as_str().trim().to_ascii_uppercase()).unwrap_or_default();
    RawEvent {
        id: format!("ics:{uid}:{}", start.timestamp()),
        uid: uid.to_string(),
        title: prop(e, "SUMMARY").map(|p| text(p.val.as_str())).filter(|s| !s.is_empty()).unwrap_or_else(|| "(no title)".into()),
        calendar: name.to_string(),
        html_link: prop(e, "URL").map(|p| p.val.as_str().trim().to_string()).unwrap_or_default(),
        start: start.with_timezone(&Local),
        end: end.with_timezone(&Local),
        all_day: false,
        cancelled: status == "CANCELLED",
        declined: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }
    fn window(from: &str, days: i64) -> (DateTime<Local>, DateTime<Local>) {
        let f = utc(from).with_timezone(&Local);
        (f, f + Duration::days(days))
    }
    fn cal(events: &str) -> String {
        // Folded line and CRLFs, as real feeds send them.
        format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nX-WR-CALNAME:Canvas\r\n{}END:VCALENDAR\r\n", events.replace('\n', "\r\n"))
    }
    fn starts(v: &[RawEvent]) -> Vec<String> {
        let mut s: Vec<String> = v.iter().filter(|e| !e.all_day).map(|e| e.start.with_timezone(&Utc).to_rfc3339()).collect();
        s.sort();
        s
    }

    #[test]
    fn single_utc_event_with_name_link_and_folded_summary() {
        let body = cal("BEGIN:VEVENT\nUID:a1\nDTSTART:20261120T170000Z\nDTEND:20261120T180000Z\nSUMMARY:Problem set\n  6 due\nURL:https://canvas.example/x\nEND:VEVENT\n");
        let (f, t) = window("2026-11-20T00:00:00Z", 7);
        let v = parse(&body, "host", f, t).unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].title, "Problem set 6 due");
        assert_eq!((v[0].calendar.as_str(), v[0].html_link.as_str()), ("Canvas", "https://canvas.example/x"));
        assert_eq!(v[0].start.with_timezone(&Utc), utc("2026-11-20T17:00:00Z"));
        assert_eq!((v[0].end - v[0].start).num_minutes(), 60);
    }

    #[test]
    fn tzid_is_honoured_across_a_dst_change() {
        // Weekly at 09:00 New York; DST ends 2026-11-01, so 13:00Z before and 14:00Z after.
        let body = cal("BEGIN:VEVENT\nUID:w\nDTSTART;TZID=America/New_York:20261025T090000\nDURATION:PT1H\nRRULE:FREQ=WEEKLY\nSUMMARY:Seminar\nEND:VEVENT\n");
        let (f, t) = window("2026-10-24T00:00:00Z", 14);
        assert_eq!(starts(&parse(&body, "h", f, t).unwrap()), ["2026-10-25T13:00:00+00:00", "2026-11-01T14:00:00+00:00"]);
    }

    #[test]
    fn an_old_daily_rule_still_yields_this_week() {
        let body = cal("BEGIN:VEVENT\nUID:d\nDTSTART:20200106T150000Z\nDTEND:20200106T153000Z\nRRULE:FREQ=DAILY\nSUMMARY:Standup\nEND:VEVENT\n");
        let (f, t) = window("2026-11-20T00:00:00Z", 7);
        let v = parse(&body, "h", f, t).unwrap();
        assert_eq!(v.len(), 7, "{:?}", starts(&v));
        assert_eq!(starts(&v)[0], "2026-11-20T15:00:00+00:00");
    }

    #[test]
    fn exdate_and_recurrence_id_override() {
        let body = cal(concat!(
            "BEGIN:VEVENT\nUID:r\nDTSTART:20261120T170000Z\nDTEND:20261120T180000Z\nRRULE:FREQ=DAILY;COUNT=4\n",
            "EXDATE:20261121T170000Z\nSUMMARY:Office hours\nEND:VEVENT\n",
            "BEGIN:VEVENT\nUID:r\nRECURRENCE-ID:20261122T170000Z\nDTSTART:20261122T200000Z\nDTEND:20261122T210000Z\nSUMMARY:Office hours (moved)\nEND:VEVENT\n",
        ));
        let (f, t) = window("2026-11-20T00:00:00Z", 7);
        let v = parse(&body, "h", f, t).unwrap();
        assert_eq!(starts(&v), ["2026-11-20T17:00:00+00:00", "2026-11-22T20:00:00+00:00", "2026-11-23T17:00:00+00:00"]);
        assert!(v.iter().any(|e| e.title == "Office hours (moved)"));
    }

    #[test]
    fn an_occurrence_already_in_progress_is_kept() {
        let body = cal("BEGIN:VEVENT\nUID:p\nDTSTART:20261120T090000Z\nDTEND:20261120T120000Z\nRRULE:FREQ=DAILY\nEND:VEVENT\n");
        let (f, t) = window("2026-11-20T10:00:00Z", 1);
        assert_eq!(starts(&parse(&body, "h", f, t).unwrap())[0], "2026-11-20T09:00:00+00:00");
    }

    #[test]
    fn all_day_cancelled_and_unknown_tzid() {
        let body = cal(concat!(
            "BEGIN:VEVENT\nUID:ad\nDTSTART;VALUE=DATE:20261121\nSUMMARY:Holiday\nEND:VEVENT\n",
            "BEGIN:VEVENT\nUID:c\nDTSTART:20261121T170000Z\nDTEND:20261121T180000Z\nSTATUS:CANCELLED\nEND:VEVENT\n",
            "BEGIN:VEVENT\nUID:win\nDTSTART;TZID=Pacific Standard Time:20261122T090000\nDTEND;TZID=Pacific Standard Time:20261122T100000\nEND:VEVENT\n",
        ));
        let (f, t) = window("2026-11-20T00:00:00Z", 7);
        let v = parse(&body, "host.example", f, t).unwrap();
        assert!(v.iter().find(|e| e.uid == "ad").unwrap().all_day);
        assert!(v.iter().find(|e| e.uid == "c").unwrap().cancelled);
        let w = v.iter().find(|e| e.uid == "win").unwrap();
        let local_nine = Local.with_ymd_and_hms(2026, 11, 22, 9, 0, 0).unwrap();
        assert_eq!(w.start, local_nine, "a non-IANA TZID is read as local time");
    }

    #[test]
    fn helpers() {
        assert_eq!(fetch_url("webcal://canvas.example/feed.ics?k=1"), "https://canvas.example/feed.ics?k=1");
        assert_eq!(fetch_url(" https://x/y "), "https://x/y");
        assert_eq!(duration("PT1H30M"), Some(5400));
        assert_eq!(duration("P1DT2H"), Some(93600));
        assert_eq!(duration("P1W"), Some(604800));
        assert_eq!(duration("1H"), None);
        assert_eq!(text(r"a\, b\; c\nd"), "a, b; c d");
        assert!(parse("not a calendar", "h", Local::now(), Local::now()).is_err() || parse("not a calendar", "h", Local::now(), Local::now()).unwrap().is_empty());
    }
}
