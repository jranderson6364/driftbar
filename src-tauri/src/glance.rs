//! The glances: next event and the most pressing task (SPEC-M3 #2 to #5, #7). Seams by T23; built by T24.
//!
//! Merges the Google events (visible calendars, DECISIONS #43) and the `.ics` feeds, parses the task format, ranks the
//! tasks (SPEC-M3 #4), applies the override (config `glance.taskOverride`) and emits [`EVENT`] when anything changes.
//!
//! # Frozen by T23 (wave 2 builds against these; TS mirror `src/lib/ipc/glance.ts`)
//! - Event [`EVENT`] = `"glance"`, payload [`Glance`], emitted to **both** the `dock` and `card` windows ([`emit`]).
//! - Commands (prefix `glance_`, routed by lib.rs):
//!   - `glance_get() -> Glance`: the last state (the page reads it after subscribing).
//!   - `glance_choose_task(taskId: string)`: make that task the active one (`pick: "chosen"`), saved in config.
//!   - `glance_back_to_auto()`: clear the override.
//!   - `glance_refresh()`: refresh now (sent when a card opens).
//!
//!   They are sync commands (main thread): each reads or changes the shared state and wakes the worker. None of them
//!   does network or file I/O.
//!
//! # The worker (T24)
//! One thread owns all fetching. It wakes:
//! - every 5 minutes (the refresh, SPEC-M3 #7);
//! - on resume from sleep (`PowerRegisterSuspendResumeNotification`), refreshing 10 s later so the network is back;
//! - on `glance_refresh`, at most once a minute (hover cards open often; a call within 60 s of the last fetch only
//!   re-emits the cached state);
//! - right after connect or disconnect;
//! - when the shown event (or one in `upcoming`) ends, to recompute from the cache with **no network**, so a finished
//!   event leaves the dock on time. (A deviation from "no other timers" for the Lead to approve: delete the
//!   `next_boundary` term in [`Worker::run`] to drop it.)
//!
//! Network errors keep the last good data; when they have lasted 15 minutes since the last good read, `connected`
//! is `"offline"` ([`Health`]). A refused refresh token (`invalid_grant`) is `"no"` (Connect Google).
//!
//! The log gets one line per emitted change with counts and times only: never a title or a calendar or list name.

use chrono::{DateTime, Duration, Local, NaiveDate, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Instant;
use tauri::ipc::Invoke;
use tauri::{AppHandle, Emitter, Wry};

use crate::config;
use crate::google::{self, GoogleError, RawTask};

pub const EVENT: &str = "glance";

/// Whether Google is signed in: `"no"` shows the quiet "Connect Google" state; `"offline"` after 15 minutes of
/// network errors (the last good data stays).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Connected {
    Yes,
    No,
    Offline,
}

/// How the active task was picked: by the score, or Jason's override.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pick {
    Auto,
    Chosen,
}

/// One timed event (all-day events are skipped). `start` / `end`: RFC 3339 with the local offset
/// (`2026-11-20T09:00:00-08:00`). `calendar`: the calendar's or feed's display name. `htmlLink`: opens it in Google
/// Calendar (an `.ics` event's own URL, or empty).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NextEvent {
    pub id: String,
    pub title: String,
    pub start: String,
    pub end: String,
    pub calendar: String,
    pub html_link: String,
}

/// One open task. `due`: local ISO without offset (`2026-11-20T17:00:00`), the date from Google Tasks plus the format's
/// time (default 23:59), or null with no due date. `importance` 1-5 (default 3), `estimateMin` (default 60),
/// `formatOk` false when the notes had a `driftbar:` line that didn't parse (the card shows "format?"). `list`: the
/// task list's name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskView {
    pub id: String,
    pub title: String,
    pub due: Option<String>,
    pub importance: u8,
    pub estimate_min: u32,
    pub format_ok: bool,
    pub list: String,
}

/// The `glance` event.
/// - `event`: the next (or current) timed event within 7 days, or null ("No events").
/// - `upcoming`: the event card's list, at most 3, **starting with `event` itself** (empty when `event` is null).
/// - `task`: the active task (the override if set and still open, else the highest score), or null ("No tasks").
/// - `runnersUp`: the next 3 by score, **excluding `task`**.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Glance {
    pub connected: Connected,
    pub event: Option<NextEvent>,
    pub upcoming: Vec<NextEvent>,
    pub task: Option<TaskView>,
    pub runners_up: Vec<TaskView>,
    pub pick: Pick,
}

impl Glance {
    /// Not signed in, nothing to show.
    pub fn disconnected() -> Self {
        Glance { connected: Connected::No, event: None, upcoming: vec![], task: None, runners_up: vec![], pick: Pick::Auto }
    }
}

/// Sends `glance` to the dock and the card window.
pub fn emit(app: &AppHandle, g: &Glance) {
    for w in ["dock", "card"] {
        let _ = app.emit_to(w, EVENT, g);
    }
}

// ================================================= pure logic (tested) ==============================================

/// One event from Google or a feed, before the merge filters it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RawEvent {
    pub id: String,
    /// iCalendar UID (Google's `iCalUID`): with the start time, the de-duplication key.
    pub uid: String,
    pub title: String,
    pub calendar: String,
    pub html_link: String,
    pub start: DateTime<Local>,
    pub end: DateTime<Local>,
    pub all_day: bool,
    pub cancelled: bool,
    pub declined: bool,
}

/// What the merge dropped, for the log.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Skipped {
    pub all_day: usize,
    pub cancelled: usize,
    pub declined: usize,
    pub duplicates: usize,
}

/// The timed events that are on or ahead within 7 days, sorted by start (then end), without all-day, cancelled,
/// declined or duplicate events. Duplicates (the same event in two calendars, or in Google and a feed) share a UID
/// and start; events without a UID fall back to title + start + end.
pub(crate) fn merge_events(events: impl IntoIterator<Item = RawEvent>, now: DateTime<Local>) -> (Vec<RawEvent>, Skipped) {
    let horizon = now + Duration::days(7);
    let mut sk = Skipped::default();
    let mut seen = HashSet::new();
    let mut out: Vec<RawEvent> = Vec::new();
    let mut all: Vec<RawEvent> = events.into_iter().collect();
    // Google first (it has htmlLink), so a feed copy is the one dropped: stable sort keeps the input order on ties.
    all.sort_by_key(|e| (e.start, e.end));
    for e in all {
        if e.end <= now || e.start >= horizon {
            continue;
        }
        if e.all_day {
            sk.all_day += 1;
            continue;
        }
        if e.cancelled {
            sk.cancelled += 1;
            continue;
        }
        if e.declined {
            sk.declined += 1;
            continue;
        }
        let key = if e.uid.is_empty() { format!("t:{}|{}", e.title.to_lowercase(), e.end.timestamp()) } else { format!("u:{}", e.uid) };
        if !seen.insert((key, e.start.timestamp())) {
            sk.duplicates += 1;
            continue;
        }
        out.push(e);
    }
    (out, sk)
}

fn event_view(e: &RawEvent) -> NextEvent {
    let fmt = |t: &DateTime<Local>| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
    NextEvent { id: e.id.clone(), title: e.title.clone(), start: fmt(&e.start), end: fmt(&e.end), calendar: e.calendar.clone(), html_link: e.html_link.clone() }
}

/// Whether the task notes had a `driftbar:` line, and whether it parsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FormatState {
    Ok,
    Missing,
    Bad,
}

/// The task format (SPEC-M3 "Task format"): `driftbar: imp 4 · est 2h · due 17:00`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TaskFormat {
    pub importance: u8,
    pub est_h: f64,
    pub due_time: NaiveTime,
    pub state: FormatState,
}

impl TaskFormat {
    pub fn defaults(state: FormatState) -> Self {
        TaskFormat { importance: 3, est_h: 1.0, due_time: NaiveTime::from_hms_opt(23, 59, 0).expect("valid"), state }
    }
}

/// The first `driftbar:` line in the notes. Missing → defaults. Unparseable → defaults, flagged Bad ("format?").
/// Case-insensitive, any order, `·`, `,` or spaces between fields; `key value` or `key:value`.
pub(crate) fn parse_format(notes: &str) -> TaskFormat {
    let Some(line) = notes.lines().find(|l| l.to_lowercase().contains("driftbar:")) else {
        return TaskFormat::defaults(FormatState::Missing);
    };
    let lower = line.to_lowercase();
    let rest = &lower[lower.find("driftbar:").expect("found above") + "driftbar:".len()..];
    let toks: Vec<&str> = rest.split(|c: char| c == '·' || c == '•' || c == ',' || c == ';' || c.is_whitespace()).filter(|t| !t.is_empty()).collect();
    let bad = || TaskFormat::defaults(FormatState::Bad);
    if toks.is_empty() {
        return bad();
    }
    let mut f = TaskFormat::defaults(FormatState::Ok);
    let mut i = 0;
    while i < toks.len() {
        // `imp:4` as well as `imp 4`
        let (key, val, step) = match toks[i].split_once(':') {
            Some((k, v)) if !v.is_empty() => (k, Some(v), 1),
            Some((k, _)) => (k, toks.get(i + 1).copied(), 2),
            None => (toks[i], toks.get(i + 1).copied(), 2),
        };
        let Some(val) = val else { return bad() };
        match key {
            "imp" => match val.parse::<u8>() {
                Ok(n @ 1..=5) => f.importance = n,
                _ => return bad(),
            },
            "est" => match parse_est(val) {
                Some(h) => f.est_h = h,
                None => return bad(),
            },
            "due" => match NaiveTime::parse_from_str(val, "%H:%M") {
                Ok(t) => f.due_time = t,
                Err(_) => return bad(),
            },
            _ => return bad(),
        }
        i += step;
    }
    f
}

/// `20m`, `1h`, `1.5h`, `90min`, `2hr` → hours.
fn parse_est(s: &str) -> Option<f64> {
    let (num, mult) = if let Some(n) = s.strip_suffix("min").or_else(|| s.strip_suffix('m')) {
        (n, 1.0 / 60.0)
    } else {
        (s.strip_suffix("hr").or_else(|| s.strip_suffix('h'))?, 1.0)
    };
    let v: f64 = num.parse().ok()?;
    (v > 0.0 && v.is_finite() && v <= 1000.0).then_some(v * mult)
}

/// A task with its score (SPEC-M3 #4).
#[derive(Debug, Clone)]
pub(crate) struct Ranked {
    pub task: RawTask,
    pub format: TaskFormat,
    pub due: Option<DateTime<Local>>,
    #[cfg_attr(not(test), allow(dead_code))] // read by the tests
    pub slack_h: Option<f64>,
    pub score: Option<f64>,
}

/// `slack = hours until due − estimate hours`; `score = importance × 24 / (24 + max(slack, 0))`, doubled if
/// `slack ≤ 0`. No due date: no score (ranks after every dated task).
pub(crate) fn score(due: Option<DateTime<Local>>, importance: u8, est_h: f64, now: DateTime<Local>) -> (Option<f64>, Option<f64>) {
    let slack = due.map(|d| (d - now).num_seconds() as f64 / 3600.0 - est_h);
    let s = slack.map(|s| {
        let base = importance as f64 * 24.0 / (24.0 + s.max(0.0));
        if s <= 0.0 { base * 2.0 } else { base }
    });
    (slack, s)
}

pub(crate) fn rank_one(task: RawTask, now: DateTime<Local>) -> Ranked {
    let format = parse_format(&task.notes);
    let due = task.due.and_then(|d| due_at(d, format.due_time));
    let (slack_h, score) = score(due, format.importance, format.est_h, now);
    Ranked { task, format, due, slack_h, score }
}

/// The local due instant; a time skipped by a DST jump takes the next valid instant.
fn due_at(d: NaiveDate, t: NaiveTime) -> Option<DateTime<Local>> {
    let naive = d.and_time(t);
    Local.from_local_datetime(&naive).earliest().or_else(|| Local.from_local_datetime(&(naive + Duration::hours(1))).earliest())
}

/// Highest score first; ties → earlier due. No due date after every dated task, then by importance. Last resort:
/// the task id, so the order is stable between refreshes.
pub(crate) fn compare(a: &Ranked, b: &Ranked) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    let primary = match (a.score, b.score) {
        (Some(x), Some(y)) => y.partial_cmp(&x).unwrap_or(Equal).then_with(|| a.due.cmp(&b.due)),
        (Some(_), None) => Less,
        (None, Some(_)) => Greater,
        (None, None) => b.format.importance.cmp(&a.format.importance),
    };
    primary.then_with(|| a.task.id.cmp(&b.task.id))
}

pub(crate) fn rank(tasks: Vec<RawTask>, now: DateTime<Local>) -> Vec<Ranked> {
    let mut v: Vec<Ranked> = tasks.into_iter().map(|t| rank_one(t, now)).collect();
    v.sort_by(compare);
    v
}

fn task_view(r: &Ranked) -> TaskView {
    TaskView {
        id: r.task.id.clone(),
        title: r.task.title.clone(),
        due: r.task.due.map(|d| d.and_time(r.format.due_time).format("%Y-%m-%dT%H:%M:%S").to_string()),
        importance: r.format.importance,
        estimate_min: (r.format.est_h * 60.0).round() as u32,
        format_ok: r.format.state != FormatState::Bad,
        list: r.task.list.clone(),
    }
}

/// What to do with the saved override after a build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OverrideFate {
    /// No override, or it's still open: leave config alone.
    Keep,
    /// The chosen task is no longer open (completed or deleted): clear it.
    Clear,
}

/// Builds the glance from merged events and ranked tasks. `tasks_complete` is true only when every task list was read
/// in the latest fetch: an override missing from a partial (or no) read is kept, never cleared.
pub(crate) fn build(connected: Connected, events: &[RawEvent], ranked: &[Ranked], override_id: Option<&str>, tasks_complete: bool) -> (Glance, OverrideFate) {
    let upcoming: Vec<NextEvent> = events.iter().take(3).map(event_view).collect();
    let chosen = override_id.and_then(|id| ranked.iter().position(|r| r.task.id == id));
    let fate = match (override_id, chosen) {
        (Some(_), None) if tasks_complete => OverrideFate::Clear,
        _ => OverrideFate::Keep,
    };
    let active = chosen.or(if ranked.is_empty() { None } else { Some(0) });
    let task = active.map(|i| task_view(&ranked[i]));
    let runners_up = ranked.iter().enumerate().filter(|(i, _)| Some(*i) != active).take(3).map(|(_, r)| task_view(r)).collect();
    let pick = if chosen.is_some() { Pick::Chosen } else { Pick::Auto };
    (Glance { connected, event: upcoming.first().cloned(), upcoming, task, runners_up, pick }, fate)
}

/// The Google connection over time (SPEC-M3 #7): a network error keeps the data and turns `"offline"` once 15 minutes
/// have passed since the last good read (or since start, if none yet); an auth error is `"no"`.
#[derive(Debug, Clone)]
pub(crate) struct Health {
    pub has_token: bool,
    pub auth_failed: bool,
    pub last_ok: Option<DateTime<Local>>,
    pub started: DateTime<Local>,
    /// The latest attempt failed on the network.
    pub failing: bool,
}

pub(crate) const OFFLINE_AFTER_MIN: i64 = 15;

impl Health {
    pub fn new(has_token: bool, now: DateTime<Local>) -> Self {
        Health { has_token, auth_failed: false, last_ok: None, started: now, failing: false }
    }
    pub fn ok(&mut self, now: DateTime<Local>) {
        self.has_token = true;
        self.auth_failed = false;
        self.failing = false;
        self.last_ok = Some(now);
    }
    pub fn error(&mut self, e: &GoogleError) {
        match e {
            GoogleError::NoToken => self.has_token = false,
            GoogleError::Auth(_) => self.auth_failed = true,
            GoogleError::Network(_) => self.failing = true,
        }
    }
    pub fn connected(&self, now: DateTime<Local>) -> Connected {
        if !self.has_token || self.auth_failed {
            return Connected::No;
        }
        let since = self.last_ok.unwrap_or(self.started);
        if self.failing && now - since >= Duration::minutes(OFFLINE_AFTER_MIN) { Connected::Offline } else { Connected::Yes }
    }
}

/// The earliest end among the shown events still on or ahead: when the glance must be recomputed.
fn next_boundary(events: &[RawEvent], now: DateTime<Local>) -> Option<DateTime<Local>> {
    events.iter().take(3).map(|e| e.end).filter(|t| *t > now).min()
}

/// The log line for an emitted glance: counts and times only.
fn summary(g: &Glance, c: &Counts, now: DateTime<Local>) -> String {
    let ev = match &g.event {
        None => "none".to_string(),
        Some(e) => {
            let s = DateTime::parse_from_rfc3339(&e.start).map(|d| d.with_timezone(&Local));
            let en = DateTime::parse_from_rfc3339(&e.end).map(|d| d.with_timezone(&Local));
            match (s, en) {
                (Ok(s), Ok(en)) if s <= now => format!("now {}-{} (ends in {} min)", s.format("%a %H:%M"), en.format("%H:%M"), (en - now).num_minutes()),
                (Ok(s), Ok(en)) => format!("{}-{} (in {} min)", s.format("%a %H:%M"), en.format("%H:%M"), (s - now).num_minutes()),
                _ => "?".into(),
            }
        }
    };
    let task = match &g.task {
        None => "none".to_string(),
        Some(t) => format!("due {} imp {} est {}m{}", t.due.as_deref().unwrap_or("none"), t.importance, t.estimate_min, if t.format_ok { "" } else { " format?" }),
    };
    format!(
        "glance: connected {:?}, pick {:?}; event {ev}, upcoming {}; task {task}, runnersUp {}; from {} calendars + {} feeds: {} events (skipped {} all-day, {} cancelled, {} declined, {} duplicates); {} lists: {} open tasks ({} tagged, {} format?)",
        g.connected, g.pick, g.upcoming.len(), g.runners_up.len(), c.calendars, c.feeds, c.events, c.skipped.all_day, c.skipped.cancelled, c.skipped.declined, c.skipped.duplicates, c.lists, c.tasks, c.tagged, c.bad
    )
    .to_lowercase()
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Counts {
    calendars: usize,
    feeds: usize,
    events: usize,
    skipped: Skipped,
    lists: usize,
    tasks: usize,
    tagged: usize,
    bad: usize,
}

// ================================================ the worker (I/O) =================================================

/// What commands and callbacks ask of the worker.
#[derive(Default)]
struct Requests {
    refresh: bool,
    force_refresh: bool,
    resumed: bool,
    google_changed: bool,
    choose: Option<Option<String>>, // Some(Some(id)) = choose, Some(None) = back to auto
    poke: bool,
}

struct Shared {
    glance: Mutex<Glance>,
    /// The open task ids of the last good read, so `glance_choose_task` can refuse an unknown id at once.
    open_ids: Mutex<HashSet<String>>,
    req: Mutex<Requests>,
    cv: Condvar,
}

static SHARED: OnceLock<Shared> = OnceLock::new();

fn shared() -> &'static Shared {
    SHARED.get_or_init(|| Shared { glance: Mutex::new(Glance::disconnected()), open_ids: Mutex::new(HashSet::new()), req: Mutex::new(Requests::default()), cv: Condvar::new() })
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn request(f: impl FnOnce(&mut Requests)) {
    let s = shared();
    let mut r = lock(&s.req);
    f(&mut r);
    r.poke = true;
    s.cv.notify_all();
}

/// Called by google.rs after a sign-in or disconnect: refresh at once.
pub(crate) fn google_changed() {
    request(|r| r.google_changed = true);
}

pub fn init(app: &AppHandle) {
    let _ = shared();
    let app = app.clone();
    std::thread::Builder::new().name("glance".into()).spawn(move || Worker::new(app).run()).expect("glance thread");
    #[cfg(windows)]
    power::register();
}

const REFRESH_EVERY: std::time::Duration = std::time::Duration::from_secs(5 * 60);
const REFRESH_DEBOUNCE: std::time::Duration = std::time::Duration::from_secs(60);
const AFTER_RESUME: std::time::Duration = std::time::Duration::from_secs(10);

struct Worker {
    app: AppHandle,
    health: Health,
    google_events: Vec<RawEvent>,
    /// Per feed URL: its last good events (a failing feed keeps them).
    feed_events: HashMap<String, Vec<RawEvent>>,
    tasks: Vec<RawTask>,
    tasks_complete: bool,
    counts: Counts,
    last_fetch: Option<Instant>,
    next_fetch: Instant,
    last_error: Option<String>,
    emitted: Option<Glance>,
}

impl Worker {
    fn new(app: AppHandle) -> Self {
        Worker {
            app,
            health: Health::new(false, Local::now()),
            google_events: vec![],
            feed_events: HashMap::new(),
            tasks: vec![],
            tasks_complete: false,
            counts: Counts::default(),
            last_fetch: None,
            next_fetch: Instant::now(),
            last_error: None,
            emitted: None,
        }
    }

    fn run(mut self) {
        // The menu's label must not say "Connect Google" while a token exists: set the cache before the first fetch.
        let has = google::has_token();
        self.health = Health::new(has, Local::now());
        google::set_connected(has);
        config::log(&format!("glance: worker started (google credential {})", if has { "present" } else { "absent" }));
        loop {
            let now_i = Instant::now();
            if now_i >= self.next_fetch {
                self.fetch();
                self.publish();
                continue;
            }
            // One wait: the 5-minute refresh, or the end of a shown event (recompute only).
            let mut deadline = self.next_fetch;
            if let Some(b) = next_boundary(&self.merged().0, Local::now()) {
                let secs = (b - Local::now()).num_milliseconds().max(0) as u64;
                deadline = deadline.min(now_i + std::time::Duration::from_millis(secs + 500));
            }
            let s = shared();
            let mut r = lock(&s.req);
            while !r.poke && Instant::now() < deadline {
                let left = deadline.saturating_duration_since(Instant::now());
                r = s.cv.wait_timeout(r, left).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0);
            }
            let req = std::mem::take(&mut *r);
            drop(r);
            self.handle(req);
            self.publish();
        }
    }

    fn handle(&mut self, req: Requests) {
        if let Some(choice) = req.choose {
            match config::set_task_override(choice.as_deref()) {
                Ok(()) => config::log(if choice.is_some() { "glance: task chosen (override saved)" } else { "glance: back to auto (override cleared)" }),
                Err(e) => config::log(&format!("ERROR glance: saving the task override: {}", e.kind())),
            }
        }
        if req.google_changed {
            let has = google::has_token();
            self.health = Health::new(has, Local::now());
            google::set_connected(has);
            if !has {
                self.google_events.clear();
                self.tasks.clear();
                self.tasks_complete = false;
                lock(&shared().open_ids).clear();
            }
            self.next_fetch = Instant::now();
        }
        if req.resumed {
            config::log("glance: resumed from sleep, refreshing in 10 s");
            self.next_fetch = self.next_fetch.min(Instant::now() + AFTER_RESUME);
        }
        if req.force_refresh || (req.refresh && self.last_fetch.is_none_or(|t| t.elapsed() >= REFRESH_DEBOUNCE)) {
            self.next_fetch = Instant::now();
        }
        if req.refresh {
            // Re-send the current state even when nothing changed (a card that just opened wants it).
            self.emitted = None;
        }
    }

    fn fetch(&mut self) {
        self.last_fetch = Some(Instant::now());
        self.next_fetch = Instant::now() + REFRESH_EVERY;
        let now = Local::now();
        let cfg = config::glance();
        let mut errors: Vec<String> = Vec::new();

        if self.health.has_token || google::has_token() {
            match google::fetch_events(&cfg.calendars, now) {
                Ok((ev, n)) => {
                    self.google_events = ev;
                    self.counts.calendars = n;
                    match google::fetch_tasks() {
                        Ok((t, lists)) => {
                            self.counts.lists = lists;
                            *lock(&shared().open_ids) = t.iter().map(|x| x.id.clone()).collect();
                            self.tasks = t;
                            self.tasks_complete = true;
                            self.health.ok(now);
                        }
                        Err(e) => {
                            self.tasks_complete = false;
                            self.health.error(&e);
                            errors.push(format!("tasks: {e}"));
                        }
                    }
                }
                Err(e) => {
                    self.tasks_complete = false;
                    self.health.error(&e);
                    errors.push(format!("calendar: {e}"));
                }
            }
            if self.health.auth_failed || !self.health.has_token {
                self.google_events.clear();
                self.tasks.clear();
                lock(&shared().open_ids).clear();
            }
        } else {
            self.health.has_token = false;
        }
        google::set_connected(self.health.has_token && !self.health.auth_failed);

        // Feeds: each keeps its last good events on failure; a removed feed is dropped.
        self.feed_events.retain(|url, _| cfg.ics_feeds.contains(url));
        for url in &cfg.ics_feeds {
            let host = config::redact_feed(url);
            let name = host.split("://").nth(1).unwrap_or(&host).trim_end_matches("/…").to_string();
            match crate::ics::fetch(url).and_then(|body| crate::ics::parse(&body, &name, now, now + Duration::days(7))) {
                Ok(ev) => {
                    self.feed_events.insert(url.clone(), ev);
                }
                Err(e) => errors.push(format!("feed {host}: {e}")),
            }
        }
        self.counts.feeds = cfg.ics_feeds.len();

        let err = (!errors.is_empty()).then(|| errors.join("; "));
        if err != self.last_error {
            match &err {
                Some(e) => config::log(&format!("ERROR glance: refresh: {e}")),
                None if self.last_error.is_some() => config::log("glance: refresh ok again"),
                None => {}
            }
            self.last_error = err;
        }
    }

    fn merged(&self) -> (Vec<RawEvent>, Skipped) {
        let feeds = self.feed_events.values().flatten().cloned();
        merge_events(self.google_events.iter().cloned().chain(feeds), Local::now())
    }

    /// Recompute from the cache at the current time; emit and log when it changed; clear a stale override.
    fn publish(&mut self) {
        let now = Local::now();
        let (events, skipped) = self.merged();
        let ranked = rank(self.tasks.clone(), now);
        let cfg = config::glance();
        let override_id = cfg.task_override.as_ref().map(|o| o.task_id.as_str());
        let (g, fate) = build(self.health.connected(now), &events, &ranked, override_id, self.tasks_complete);
        if fate == OverrideFate::Clear {
            match config::set_task_override(None) {
                Ok(()) => config::log("glance: the chosen task is completed or gone; back to auto"),
                Err(e) => config::log(&format!("ERROR glance: clearing the task override: {}", e.kind())),
            }
        }
        self.counts.events = events.len();
        self.counts.skipped = skipped;
        self.counts.tasks = ranked.len();
        self.counts.tagged = ranked.iter().filter(|r| r.format.state == FormatState::Ok).count();
        self.counts.bad = ranked.iter().filter(|r| r.format.state == FormatState::Bad).count();
        *lock(&shared().glance) = g.clone();
        if self.emitted.as_ref() != Some(&g) {
            if self.emitted.as_ref().is_none_or(|old| old != &g) {
                config::log(&summary(&g, &self.counts, now));
            }
            emit(&self.app, &g);
            self.emitted = Some(g);
        }
    }
}

#[tauri::command]
fn glance_get() -> Result<Glance, String> {
    Ok(lock(&shared().glance).clone())
}

#[tauri::command]
fn glance_choose_task(task_id: String) -> Result<(), String> {
    if !lock(&shared().open_ids).contains(&task_id) {
        return Err("that task isn't open (it may have been completed)".into());
    }
    request(|r| r.choose = Some(Some(task_id)));
    Ok(())
}

#[tauri::command]
fn glance_back_to_auto() -> Result<(), String> {
    request(|r| r.choose = Some(None));
    Ok(())
}

#[tauri::command]
fn glance_refresh() -> Result<(), String> {
    request(|r| r.refresh = true);
    Ok(())
}

pub fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![glance_get, glance_choose_task, glance_back_to_auto, glance_refresh]
}

/// Wake from sleep (SPEC-M3 #7): a power callback, no window needed.
#[cfg(windows)]
mod power {
    use win32::Win32::Foundation::HANDLE;
    use win32::Win32::System::Power::{DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, PowerRegisterSuspendResumeNotification};
    use win32::Win32::UI::WindowsAndMessaging::{DEVICE_NOTIFY_CALLBACK, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND};

    unsafe extern "system" fn on_power(_ctx: *const core::ffi::c_void, kind: u32, _setting: *const core::ffi::c_void) -> u32 {
        if kind == PBT_APMRESUMEAUTOMATIC || kind == PBT_APMRESUMESUSPEND {
            super::request(|r| r.resumed = true);
        }
        0
    }

    pub fn register() {
        // Leaked on purpose: Windows keeps the pointer for the life of the registration (the process).
        let params: &'static mut DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS = Box::leak(Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS { Callback: Some(on_power), Context: std::ptr::null_mut() }));
        let mut handle: *mut core::ffi::c_void = std::ptr::null_mut();
        let r = unsafe { PowerRegisterSuspendResumeNotification(DEVICE_NOTIFY_CALLBACK, HANDLE(params as *mut _ as *mut core::ffi::c_void), &mut handle) };
        if r.0 == 0 {
            crate::config::log("glance: wake-from-sleep notification registered");
        } else {
            crate::config::log(&format!("ERROR glance: PowerRegisterSuspendResumeNotification: {}", r.0));
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    /// The same literal is in `src/lib/ipc/glance.test.ts`, typed as the TS `Glance`: change both together.
    pub(crate) fn sample() -> (Glance, serde_json::Value) {
        let ev = NextEvent { id: "e1".into(), title: "Lecture".into(), start: "2026-11-20T09:00:00-08:00".into(), end: "2026-11-20T10:20:00-08:00".into(), calendar: "Classes".into(), html_link: "https://calendar.google.com/event?eid=x".into() };
        let task = TaskView { id: "t1".into(), title: "Problem set 6".into(), due: Some("2026-11-20T17:00:00".into()), importance: 4, estimate_min: 120, format_ok: true, list: "School".into() };
        let runner = TaskView { id: "t2".into(), title: "Email".into(), due: None, importance: 3, estimate_min: 60, format_ok: false, list: "My Tasks".into() };
        let g = Glance { connected: Connected::Yes, event: Some(ev.clone()), upcoming: vec![ev], task: Some(task), runners_up: vec![runner], pick: Pick::Chosen };
        let ev_json = json!({ "id": "e1", "title": "Lecture", "start": "2026-11-20T09:00:00-08:00", "end": "2026-11-20T10:20:00-08:00", "calendar": "Classes", "htmlLink": "https://calendar.google.com/event?eid=x" });
        let v = json!({
            "connected": "yes",
            "event": ev_json,
            "upcoming": [ev_json],
            "task": { "id": "t1", "title": "Problem set 6", "due": "2026-11-20T17:00:00", "importance": 4, "estimateMin": 120, "formatOk": true, "list": "School" },
            "runnersUp": [{ "id": "t2", "title": "Email", "due": null, "importance": 3, "estimateMin": 60, "formatOk": false, "list": "My Tasks" }],
            "pick": "chosen"
        });
        (g, v)
    }

    #[test]
    fn glance_serializes_to_the_frozen_shape() {
        let (g, v) = sample();
        assert_eq!(serde_json::to_value(&g).unwrap(), v);
        assert_eq!(serde_json::from_value::<Glance>(v).unwrap(), g);
    }

    #[test]
    fn enums_are_lowercase_strings_and_disconnected_is_empty() {
        for (c, s) in [(Connected::Yes, "yes"), (Connected::No, "no"), (Connected::Offline, "offline")] {
            assert_eq!(serde_json::to_value(c).unwrap(), json!(s));
        }
        assert_eq!(serde_json::to_value(Pick::Auto).unwrap(), json!("auto"));
        assert_eq!(serde_json::to_value(Glance::disconnected()).unwrap(), json!({ "connected": "no", "event": null, "upcoming": [], "task": null, "runnersUp": [], "pick": "auto" }));
    }

    // ---- fake time ----

    fn now() -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 11, 19, 12, 0, 0).unwrap()
    }
    fn at(h: i64) -> DateTime<Local> {
        now() + Duration::minutes((h as f64 * 60.0) as i64)
    }
    fn d(day: u32) -> Option<NaiveDate> {
        NaiveDate::from_ymd_opt(2026, 11, day)
    }
    fn ev(uid: &str, start_h: f64, len_h: f64) -> RawEvent {
        let s = now() + Duration::minutes((start_h * 60.0) as i64);
        RawEvent { id: format!("id-{uid}"), uid: uid.into(), title: format!("T {uid}"), calendar: "Cal".into(), html_link: String::new(), start: s, end: s + Duration::minutes((len_h * 60.0) as i64), all_day: false, cancelled: false, declined: false }
    }
    fn task(id: &str, due: Option<NaiveDate>, notes: &str) -> RawTask {
        RawTask { id: id.into(), title: format!("Task {id}"), notes: notes.into(), due, list: "L".into() }
    }
    fn ids(r: &[Ranked]) -> Vec<&str> {
        r.iter().map(|x| x.task.id.as_str()).collect()
    }

    // ---- format ----

    #[test]
    fn parses_a_full_line_in_any_order_and_case() {
        let f = parse_format("Read ch. 4\nDriftbar: EST 1.5h, imp 4 · due 17:00\nmore");
        assert_eq!((f.state, f.importance, f.est_h), (FormatState::Ok, 4, 1.5));
        assert_eq!(f.due_time, NaiveTime::from_hms_opt(17, 0, 0).unwrap());
        assert_eq!(parse_format("driftbar: est 20m").est_h, 20.0 / 60.0);
        assert_eq!(parse_format("driftbar: imp:5 est:2h").importance, 5);
        assert_eq!(parse_format("  - driftbar: imp 2 · est 90min").est_h, 1.5);
    }

    #[test]
    fn a_missing_line_or_field_uses_the_defaults() {
        let f = parse_format("just notes");
        assert_eq!(f, TaskFormat::defaults(FormatState::Missing));
        assert_eq!((f.importance, f.est_h, f.due_time), (3, 1.0, NaiveTime::from_hms_opt(23, 59, 0).unwrap()));
        let only_imp = parse_format("driftbar: imp 5");
        assert_eq!((only_imp.state, only_imp.est_h), (FormatState::Ok, 1.0));
    }

    #[test]
    fn a_bad_line_is_ignored_and_flagged() {
        for notes in ["driftbar: imp 9", "driftbar: est soon", "driftbar: imp", "driftbar: due 5pm", "driftbar: hello 3", "driftbar:", "driftbar: est 0h"] {
            assert_eq!(parse_format(notes), TaskFormat::defaults(FormatState::Bad), "{notes}");
        }
        let r = rank_one(task("x", d(20), "driftbar: imp 9"), now());
        assert!(!task_view(&r).format_ok);
        assert!(task_view(&rank_one(task("y", d(20), "nothing"), now())).format_ok, "no line is not 'format?'");
    }

    // ---- ranking ----

    #[test]
    fn overdue_is_doubled() {
        // Due today 11:00, now 12:00, est 1h: slack = −2 h → 3 × 24 / 24 = 3, doubled = 6.
        let r = rank_one(task("o", d(19), "driftbar: due 11:00"), now());
        assert!((r.slack_h.unwrap() + 2.0).abs() < 1e-9);
        assert!((r.score.unwrap() - 6.0).abs() < 1e-9);
        // Exactly no slack (due in 1 h, est 1 h) is also doubled.
        let (_, s) = score(Some(at(1)), 3, 1.0, now());
        assert!((s.unwrap() - 6.0).abs() < 1e-9);
    }

    #[test]
    fn slack_formula_and_defaults() {
        // Due tomorrow 12:00 (24 h), est 2h → slack 22 → 5 × 24 / 46.
        let r = rank_one(task("s", d(20), "driftbar: imp 5 est 2h due 12:00"), now());
        assert!((r.score.unwrap() - 5.0 * 24.0 / 46.0).abs() < 1e-9);
        // Defaults: imp 3, est 1h, due 23:59 → slack = 11 h 59 min − 1 h.
        let def = rank_one(task("d", d(19), ""), now());
        let slack = 11.0 + 59.0 / 60.0 - 1.0;
        assert!((def.slack_h.unwrap() - slack).abs() < 1e-9);
        assert!((def.score.unwrap() - 3.0 * 24.0 / (24.0 + slack)).abs() < 1e-9);
        assert_eq!(task_view(&def).due.as_deref(), Some("2026-11-19T23:59:00"));
        assert_eq!(task_view(&def).estimate_min, 60);
    }

    #[test]
    fn no_due_date_ranks_after_every_dated_task() {
        let v = rank(vec![task("n5", None, "driftbar: imp 5"), task("far", d(30), "driftbar: imp 1"), task("n2", None, "driftbar: imp 2")], now());
        assert_eq!(ids(&v), ["far", "n5", "n2"]);
        assert!(v[1].score.is_none());
        assert_eq!(task_view(&v[1]).due, None);
    }

    #[test]
    fn ties_go_to_the_earlier_due_time() {
        // Both overdue: score = 3 × 2 = 6 each.
        let v = rank(vec![task("late", d(19), "driftbar: due 10:00"), task("early", d(18), "driftbar: due 10:00")], now());
        assert_eq!(v[0].score, v[1].score);
        assert_eq!(ids(&v), ["early", "late"]);
        // Same score and due: the id keeps it stable.
        let v = rank(vec![task("b", d(25), ""), task("a", d(25), "")], now());
        assert_eq!(ids(&v), ["a", "b"]);
    }

    // ---- override ----

    #[test]
    fn the_override_wins_while_open_and_clears_when_gone() {
        let ranked = rank(vec![task("top", d(19), "driftbar: imp 5"), task("mid", d(21), ""), task("low", None, "")], now());
        let (g, fate) = build(Connected::Yes, &[], &ranked, Some("low"), true);
        assert_eq!((g.task.as_ref().unwrap().id.as_str(), g.pick, fate), ("low", Pick::Chosen, OverrideFate::Keep));
        assert_eq!(g.runners_up.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["top", "mid"], "runnersUp exclude the active task");

        // Completed or deleted: not among the open tasks of a complete read → auto, and config is cleared.
        let open: Vec<Ranked> = ranked.iter().filter(|r| r.task.id != "low").cloned().collect();
        let (g, fate) = build(Connected::Yes, &[], &open, Some("low"), true);
        assert_eq!((g.task.as_ref().unwrap().id.as_str(), g.pick, fate), ("top", Pick::Auto, OverrideFate::Clear));

        // A failed or partial read never clears it.
        let (g, fate) = build(Connected::Offline, &[], &open, Some("low"), false);
        assert_eq!((g.pick, fate), (Pick::Auto, OverrideFate::Keep));
        // No override: auto, keep.
        assert_eq!(build(Connected::Yes, &[], &open, None, true).1, OverrideFate::Keep);
    }

    #[test]
    fn runners_up_are_at_most_three_and_no_tasks_is_null() {
        let ranked = rank((1..=6).map(|i| task(&format!("t{i}"), d(19 + i), "")).collect(), now());
        let (g, _) = build(Connected::Yes, &[], &ranked, None, true);
        assert_eq!(g.task.unwrap().id, "t1");
        assert_eq!(g.runners_up.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["t2", "t3", "t4"]);
        let (g, _) = build(Connected::Yes, &[], &[], None, true);
        assert!(g.task.is_none() && g.runners_up.is_empty() && g.pick == Pick::Auto);
    }

    // ---- events ----

    #[test]
    fn merge_skips_all_day_cancelled_declined_past_and_far_events() {
        let mut all_day = ev("ad", 1.0, 24.0);
        all_day.all_day = true;
        let mut cancelled = ev("c", 2.0, 1.0);
        cancelled.cancelled = true;
        let mut declined = ev("dc", 3.0, 1.0);
        declined.declined = true;
        let past = ev("p", -3.0, 1.0);
        let far = ev("f", 24.0 * 8.0, 1.0);
        let keep = ev("k", 4.0, 1.0);
        let (v, sk) = merge_events(vec![all_day, cancelled, declined, past, far, keep], now());
        assert_eq!(v.iter().map(|e| e.uid.as_str()).collect::<Vec<_>>(), ["k"]);
        assert_eq!(sk, Skipped { all_day: 1, cancelled: 1, declined: 1, duplicates: 0 });
    }

    #[test]
    fn merge_dedupes_across_calendars_and_feeds_and_keeps_the_current_event_first() {
        let mut copy = ev("same", 2.0, 1.0);
        copy.calendar = "Feed".into();
        copy.id = "ics:same".into();
        let mut no_uid_a = ev("", 5.0, 1.0);
        no_uid_a.title = "Office hours".into();
        let mut no_uid_b = no_uid_a.clone();
        no_uid_b.title = "office HOURS".into();
        // A recurring event's instances share the UID but not the start: all kept.
        let next_week = ev("rec", 2.0 + 24.0, 1.0);
        let current = ev("now", -0.5, 1.0);
        let (v, sk) = merge_events(vec![ev("same", 2.0, 1.0), copy, no_uid_a, no_uid_b, ev("rec", 2.0, 1.0), next_week, current], now());
        assert_eq!(sk.duplicates, 2);
        assert_eq!(v.iter().map(|e| e.uid.as_str()).collect::<Vec<_>>(), ["now", "same", "rec", "", "rec"]);
        assert_eq!(v[1].calendar, "Cal", "the first copy (Google) is kept");
        let (g, _) = build(Connected::Yes, &v, &[], None, true);
        assert_eq!(g.event.as_ref().unwrap().id, "id-now");
        assert_eq!(g.upcoming.len(), 3);
        assert_eq!(g.upcoming[0], g.event.clone().unwrap());
        assert!(g.upcoming[0].start.starts_with("2026-11-19T11:30:00"));
    }

    #[test]
    fn hidden_calendars_never_reach_the_merge() {
        // Calendar choice happens in google::pick_calendars (tested there); here: no events → "No events".
        let (g, _) = build(Connected::Yes, &[], &[], None, true);
        assert!(g.event.is_none() && g.upcoming.is_empty());
    }

    #[test]
    fn the_next_recompute_is_when_a_shown_event_ends() {
        let (v, _) = merge_events(vec![ev("a", -0.5, 1.0), ev("b", 2.0, 0.5), ev("c", 1.0, 0.25)], now());
        assert_eq!(next_boundary(&v, now()), Some(at(0) + Duration::minutes(30)));
        assert_eq!(next_boundary(&[], now()), None);
    }

    // ---- connection health ----

    #[test]
    fn network_errors_turn_offline_after_15_minutes_and_keep_the_data() {
        let mut h = Health::new(true, now());
        h.ok(now());
        assert_eq!(h.connected(now()), Connected::Yes);
        let net = GoogleError::Network("timeout".into());
        h.error(&net);
        assert_eq!(h.connected(at(0) + Duration::minutes(5)), Connected::Yes);
        assert_eq!(h.connected(at(0) + Duration::minutes(14)), Connected::Yes);
        assert_eq!(h.connected(at(0) + Duration::minutes(15)), Connected::Offline);
        h.ok(at(1));
        assert_eq!(h.connected(at(1)), Connected::Yes);
        // Nothing ever read: count from the start.
        let mut fresh = Health::new(true, now());
        fresh.error(&net);
        assert_eq!(fresh.connected(at(0) + Duration::minutes(16)), Connected::Offline);
    }

    #[test]
    fn auth_failures_and_no_token_are_not_connected() {
        let mut h = Health::new(true, now());
        h.error(&GoogleError::Auth("invalid_grant".into()));
        assert_eq!(h.connected(now()), Connected::No);
        h.ok(now());
        assert_eq!(h.connected(now()), Connected::Yes);
        assert_eq!(Health::new(false, now()).connected(now()), Connected::No);
        let mut gone = Health::new(true, now());
        gone.error(&GoogleError::NoToken);
        assert_eq!(gone.connected(now()), Connected::No);
    }

    #[test]
    fn the_log_line_has_counts_and_times_but_no_titles() {
        let (v, sk) = merge_events(vec![ev("a", 0.5, 1.0)], now());
        let ranked = rank(vec![task("t", d(20), "driftbar: imp 4 est 2h due 17:00")], now());
        let (g, _) = build(Connected::Yes, &v, &ranked, None, true);
        let c = Counts { calendars: 3, feeds: 1, events: 1, skipped: sk, lists: 2, tasks: 1, tagged: 1, bad: 0 };
        let line = summary(&g, &c, now());
        assert!(line.contains("in 30 min") && line.contains("due 2026-11-20t17:00:00 imp 4 est 120m"), "{line}");
        assert!(!line.contains("t a") && !line.contains("task t") && !line.contains("cal\""), "{line}");
    }
}
