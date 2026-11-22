//! AI usage on the pinned Claude and Codex icons (SPEC-M3 #6, #7; 5-hour window only, DECISIONS #42).
//! Types frozen by T23; readers by T25. Sources: `tasks/handoff/T21.md`.
//!
//! # Frozen by T23 (TS mirror `src/lib/ipc/usage.ts`)
//! - Event [`EVENT`] = `"ai-usage"`, payload [`AiUsage`], one per app, emitted to the `dock` window ([`emit`]).
//! - Command (prefix `ai_usage_`, routed by lib.rs): `ai_usage_get() -> AiUsage[]` (both apps, the last state). A sync
//!   command runs on the main thread, so it only clones the cache; the worker thread does all reading.
//!
//! # Readers (T25)
//! - **Codex:** `~/.codex/state_5.sqlite` (opened read-only, per poll) gives the 10 most recently updated threads'
//!   `rollout_path`. Each rollout is tailed from a remembered byte offset (first sight: its last 4 MB). The newest
//!   `token_count` event with `rate_limits.limit_id == "codex"`, by its own `timestamp`, wins; only its 300-minute
//!   window is used. If the database is missing, locked or empty: the last 8 date folders. File times are never used
//!   (T21: Codex keeps rollouts open, so mtimes lag).
//! - **Claude:** `%LOCALAPPDATA%\Driftbar\claude-usage.json` (or `$DRIFTBAR_CLAUDE_USAGE`), written by T21's
//!   status-line tee: `{ seen_at, windows: { five_hour: { used_percentage, resets_at } } }`. Never the desktop app's
//!   `plan-usage-history.json` (it was wrong).
//! - **Privacy:** only the usage fields are deserialized (typed structs; every other field is skipped), and only lines
//!   that contain `"rate_limits":{` are parsed at all. Nothing is opened for writing. Logs carry fixed text and numbers
//!   only, never a path (rollout names hold thread ids) or a raw error.
//!
//! # State and timing
//! A full poll runs at start, every 5 minutes of wall-clock time, and on wake (a wall-clock gap between the 15 s
//! ticks; #7), and emits both apps. Between polls each tick checks the Claude file's modified time and re-emits Claude
//! if the shown state changed. `leftPct = 100 - used`; a window whose `resetsAt` has passed shows 100 with
//! `resetSince`; `stale` = `seenAt` over 5 minutes old; `unavailable` when there is no file, nothing parses or there is
//! no 5-hour window. Never a guess.

use chrono::{Local, SecondsFormat, TimeZone};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::ipc::Invoke;
use tauri::{AppHandle, Emitter, Wry};

pub const EVENT: &str = "ai-usage";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum App {
    Claude,
    Codex,
}

/// `unavailable`: the source is missing or nothing parses; the badge is hidden and every other field is absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UsageState {
    Ok,
    Unavailable,
}

/// The `ai-usage` event (5-hour window). With `state: "ok"`:
/// - `leftPct`: 0-100, the share of the 5-hour limit left (`100 - used`; about 100 when `resetSince`).
/// - `resetsAt`: RFC 3339, when the window resets. `seenAt`: RFC 3339, when the source last recorded the numbers.
/// - `stale`: `seenAt` is over 5 minutes old (the tooltip says "Last seen 4 h ago").
/// - `resetSince`: `resetsAt` has passed since `seenAt` ("reset since last seen").
///
/// Absent fields are omitted from the JSON (never `null`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiUsage {
    pub app: App,
    pub state: UsageState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_since: Option<bool>,
}

impl AiUsage {
    pub fn unavailable(app: App) -> Self {
        AiUsage { app, state: UsageState::Unavailable, left_pct: None, resets_at: None, seen_at: None, stale: None, reset_since: None }
    }
}

// --- One reading: the 5-hour window as a source last recorded it -----------------------------------------------------

/// The 5-hour window: percent **used** and its reset time (unix seconds).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    pub used: f64,
    pub resets_at: i64,
}

/// A window and when the source recorded it (unix ms).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    pub seen_ms: i64,
    pub window: Window,
}

const FIVE_HOURS_MIN: i64 = 300;
const STALE_MS: i64 = 5 * 60 * 1000;

fn rfc3339_local(unix_s: i64) -> Option<String> {
    Local.timestamp_opt(unix_s, 0).single().map(|d| d.to_rfc3339_opts(SecondsFormat::Secs, false))
}

/// The event for one app from its last reading (pure; `now_ms` is unix ms).
pub fn usage_of(app: App, reading: Option<Reading>, now_ms: i64) -> AiUsage {
    let Some(r) = reading else { return AiUsage::unavailable(app) };
    if !r.window.used.is_finite() {
        return AiUsage::unavailable(app);
    }
    let (Some(resets_at), Some(seen_at)) = (rfc3339_local(r.window.resets_at), rfc3339_local(r.seen_ms.div_euclid(1000))) else {
        return AiUsage::unavailable(app);
    };
    let reset_since = r.window.resets_at.saturating_mul(1000) <= now_ms;
    let left = if reset_since { 100.0 } else { (100.0 - r.window.used).clamp(0.0, 100.0) };
    AiUsage {
        app,
        state: UsageState::Ok,
        left_pct: Some(left),
        resets_at: Some(resets_at),
        seen_at: Some(seen_at),
        stale: Some(now_ms - r.seen_ms > STALE_MS),
        reset_since: Some(reset_since),
    }
}

// --- Codex: rollout lines ----------------------------------------------------------------------------------------

/// Only the usage fields of a rollout line; serde skips everything else (prompts, replies, ids) unread.
#[derive(Deserialize)]
struct CodexLine {
    timestamp: Option<String>,
    payload: Option<CodexPayload>,
}

#[derive(Deserialize)]
struct CodexPayload {
    #[serde(rename = "type")]
    kind: Option<String>,
    rate_limits: Option<CodexLimits>,
}

#[derive(Deserialize)]
struct CodexLimits {
    limit_id: Option<String>,
    primary: Option<CodexWindow>,
    secondary: Option<CodexWindow>,
}

#[derive(Deserialize)]
struct CodexWindow {
    used_percent: Option<f64>,
    window_minutes: Option<i64>,
    resets_at: Option<i64>,
}

const RATE_LIMITS_MARK: &[u8] = br#""rate_limits":{"#;

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// One rollout line → its 5-hour reading, if it is a `token_count` event with `limit_id == "codex"` and a 300-minute
/// window. Anything else (null `rate_limits`, the "premium" bucket, other events, a partial line) is `None`.
pub fn parse_codex_line(line: &[u8]) -> Option<Reading> {
    if !contains(line, RATE_LIMITS_MARK) {
        return None;
    }
    let ev: CodexLine = serde_json::from_slice(line).ok()?;
    let p = ev.payload?;
    if p.kind.as_deref() != Some("token_count") {
        return None;
    }
    let rl = p.rate_limits?;
    if rl.limit_id.as_deref() != Some("codex") {
        return None;
    }
    let w = [rl.primary, rl.secondary].into_iter().flatten().find(|w| w.window_minutes == Some(FIVE_HOURS_MIN))?;
    let seen = chrono::DateTime::parse_from_rfc3339(ev.timestamp.as_deref()?).ok()?;
    Some(Reading { seen_ms: seen.timestamp_millis(), window: Window { used: w.used_percent?, resets_at: w.resets_at? } })
}

/// The first read of a file takes only its tail: `rate_limits` repeats on every turn (T21's probe uses the same 4 MB).
const TAIL_BYTES: u64 = 4 * 1024 * 1024;

/// Reads `path` from `prev` (the byte after the last complete line read before; `None` = never seen) to its end.
/// Returns the new offset and the newest reading among the complete lines. A line still being written is left for
/// the next poll; a file that got shorter is read again from the start.
pub fn scan_file(path: &Path, prev: Option<u64>) -> std::io::Result<(u64, Option<Reading>)> {
    let mut f = std::fs::File::open(path)?;
    let size = f.metadata()?.len();
    let (mut start, mut partial) = match prev {
        Some(o) if o <= size => (o, false),
        Some(_) => (0, false),
        None => (size.saturating_sub(TAIL_BYTES), size > TAIL_BYTES),
    };
    if size - start > TAIL_BYTES {
        start = size - TAIL_BYTES;
        partial = true;
    }
    f.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::with_capacity((size - start) as usize);
    f.take(size - start).read_to_end(&mut buf)?;
    let Some(last_nl) = buf.iter().rposition(|&b| b == b'\n') else { return Ok((start, None)) };
    let mut best: Option<Reading> = None;
    for (i, line) in buf[..last_nl].split(|&b| b == b'\n').enumerate() {
        if i == 0 && partial {
            continue; // the tail began mid-line
        }
        if let Some(r) = parse_codex_line(line)
            && best.is_none_or(|b| r.seen_ms > b.seen_ms)
        {
            best = Some(r);
        }
    }
    Ok((start + last_nl as u64 + 1, best))
}

/// The Codex reader's memory between polls: a byte offset per rollout, and the newest reading ever seen (it survives a
/// file dropping out of the top 10).
#[derive(Default)]
pub struct CodexState {
    offsets: HashMap<PathBuf, u64>,
    best: Option<Reading>,
}

impl CodexState {
    pub fn poll(&mut self, files: &[PathBuf]) -> Option<Reading> {
        let mut offsets = HashMap::with_capacity(files.len());
        for path in files {
            // A file that is gone or locked is skipped, and read from scratch if it comes back.
            if let Ok((off, r)) = scan_file(path, self.offsets.get(path).copied()) {
                offsets.insert(path.clone(), off);
                if let Some(r) = r
                    && self.best.is_none_or(|b| r.seen_ms > b.seen_ms)
                {
                    self.best = Some(r);
                }
            }
        }
        self.offsets = offsets;
        self.best
    }
}

fn codex_home() -> Option<PathBuf> {
    if let Some(h) = std::env::var_os("CODEX_HOME").filter(|h| !h.is_empty()) {
        return Some(PathBuf::from(h));
    }
    std::env::var_os("USERPROFILE").filter(|h| !h.is_empty()).map(|h| PathBuf::from(h).join(".codex"))
}

/// The 10 most recently updated threads' rollouts, from the database opened read-only (closed again on return).
fn files_from_db(home: &Path) -> Option<Vec<PathBuf>> {
    use rusqlite::{Connection, OpenFlags};
    let db = home.join("state_5.sqlite");
    if !db.is_file() {
        return None;
    }
    let con = Connection::open_with_flags(&db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).ok()?;
    con.busy_timeout(Duration::from_millis(250)).ok()?;
    let mut st = con
        .prepare("SELECT rollout_path FROM threads WHERE rollout_path IS NOT NULL AND rollout_path <> '' ORDER BY updated_at_ms DESC LIMIT 10")
        .ok()?;
    let rows = st.query_map([], |r| r.get::<_, String>(0)).ok()?;
    let files: Vec<PathBuf> = rows.filter_map(Result::ok).map(PathBuf::from).filter(|p| p.is_file()).collect();
    (!files.is_empty()).then_some(files)
}

/// Fallback: every rollout in the last 8 date folders (`sessions/YYYY/MM/DD`).
fn files_from_folders(home: &Path) -> Vec<PathBuf> {
    let today = Local::now().date_naive();
    let mut out = Vec::new();
    for d in 0..8 {
        let Some(day) = today.checked_sub_days(chrono::Days::new(d)) else { continue };
        let dir = home.join("sessions").join(day.format("%Y").to_string()).join(day.format("%m").to_string()).join(day.format("%d").to_string());
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("rollout-") && name.ends_with(".jsonl") {
                out.push(e.path());
            }
        }
    }
    out
}

/// Which files to scan, and whether they came from the database.
fn codex_files() -> (Vec<PathBuf>, bool) {
    let Some(home) = codex_home() else { return (Vec::new(), false) };
    match files_from_db(&home) {
        Some(f) => (f, true),
        None => (files_from_folders(&home), false),
    }
}

// --- Claude: the status-line tee file ----------------------------------------------------------------------------

#[derive(Deserialize)]
struct Tee {
    seen_at: f64,
    windows: TeeWindows,
}

#[derive(Deserialize)]
struct TeeWindows {
    five_hour: Option<TeeWindow>,
}

#[derive(Deserialize)]
struct TeeWindow {
    used_percentage: f64,
    resets_at: f64,
}

/// The tee file's text → its 5-hour reading (`seen_at` and `resets_at` are unix seconds).
pub fn parse_claude(text: &str) -> Option<Reading> {
    let t: Tee = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let w = t.windows.five_hour?;
    if !(t.seen_at.is_finite() && w.resets_at.is_finite()) {
        return None;
    }
    Some(Reading { seen_ms: (t.seen_at * 1000.0) as i64, window: Window { used: w.used_percentage, resets_at: w.resets_at as i64 } })
}

fn claude_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("DRIFTBAR_CLAUDE_USAGE").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    std::env::var_os("LOCALAPPDATA").filter(|p| !p.is_empty()).map(|p| PathBuf::from(p).join("Driftbar").join("claude-usage.json"))
}

fn read_claude(path: &Path) -> Option<Reading> {
    parse_claude(&std::fs::read_to_string(path).ok()?)
}

// --- The worker, the cache, the command ---------------------------------------------------------------------------

static CACHE: Mutex<Vec<AiUsage>> = Mutex::new(Vec::new());

const TICK: Duration = Duration::from_secs(15);
const POLL_MS: i64 = 5 * 60 * 1000;
/// A tick that took this much longer than [`TICK`] of wall-clock time means the PC slept (#7).
const WAKE_GAP_MS: i64 = 60 * 1000;

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// What the dock shows, ignoring `seenAt` (the tee rewrites it every 15 s while a Claude Code window is open).
fn shown(u: &AiUsage) -> AiUsage {
    AiUsage { seen_at: None, ..u.clone() }
}

fn log_line(u: &AiUsage) -> String {
    let app = match u.app {
        App::Claude => "claude",
        App::Codex => "codex",
    };
    match (u.state, u.left_pct) {
        (UsageState::Ok, Some(left)) => {
            format!("ai-usage: {app} ok left={left:.0} resetSince={} stale={}", u.reset_since.unwrap_or(false), u.stale.unwrap_or(false))
        }
        _ => format!("ai-usage: {app} unavailable"),
    }
}

fn set_cached(u: &AiUsage) {
    if let Ok(mut c) = CACHE.lock() {
        match c.iter_mut().find(|x| x.app == u.app) {
            Some(x) => *x = u.clone(),
            None => c.push(u.clone()),
        }
    }
}

struct Worker {
    app: AppHandle,
    codex: CodexState,
    from_db: Option<bool>,
    claude_mtime: Option<SystemTime>,
    logged: HashMap<&'static str, String>,
}

impl Worker {
    fn publish(&mut self, u: AiUsage, force: bool) {
        let before = CACHE.lock().ok().and_then(|c| c.iter().find(|x| x.app == u.app).cloned());
        let changed = before.as_ref().is_none_or(|b| shown(b) != shown(&u));
        set_cached(&u);
        if force || changed {
            emit(&self.app, &u);
        }
        let key = if u.app == App::Claude { "claude" } else { "codex" };
        let line = log_line(&u);
        if self.logged.get(key) != Some(&line) {
            crate::config::log(&line);
            self.logged.insert(key, line);
        }
    }

    fn poll_all(&mut self) {
        let now = now_ms();
        let (files, from_db) = codex_files();
        if self.from_db != Some(from_db) {
            crate::config::log(&format!(
                "ai-usage: codex files from {} ({} files)",
                if from_db { "state_5.sqlite" } else { "the last 8 date folders" },
                files.len()
            ));
            self.from_db = Some(from_db);
        }
        let codex = self.codex.poll(&files);
        self.publish(usage_of(App::Codex, codex, now), true);
        let path = claude_path();
        self.claude_mtime = path.as_deref().and_then(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
        let claude = path.as_deref().and_then(read_claude);
        self.publish(usage_of(App::Claude, claude, now), true);
    }

    /// Between polls: re-read the Claude file only when it changed (a ~100-byte read).
    fn check_claude(&mut self) {
        let path = claude_path();
        let mtime = path.as_deref().and_then(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
        if mtime != self.claude_mtime {
            self.claude_mtime = mtime;
            let claude = path.as_deref().and_then(read_claude);
            self.publish(usage_of(App::Claude, claude, now_ms()), false);
        }
    }

    fn run(mut self) {
        let mut last_poll = i64::MIN;
        let mut last_tick = now_ms();
        loop {
            let now = now_ms();
            let gap = now - last_tick;
            let woke = gap > TICK.as_millis() as i64 + WAKE_GAP_MS;
            if woke {
                crate::config::log(&format!("ai-usage: wake (gap {} s), polling", gap / 1000));
            }
            // `now < last_poll`: the clock went back; poll rather than wait for it to catch up.
            if woke || last_poll == i64::MIN || now - last_poll >= POLL_MS || now < last_poll {
                self.poll_all();
                last_poll = now;
            } else {
                self.check_claude();
            }
            last_tick = now;
            std::thread::sleep(TICK);
        }
    }
}

pub fn init(app: &AppHandle) {
    let w = Worker { app: app.clone(), codex: CodexState::default(), from_db: None, claude_mtime: None, logged: HashMap::new() };
    if let Err(e) = std::thread::Builder::new().name("driftbar-ai-usage".into()).spawn(move || w.run()) {
        crate::config::log(&format!("ERROR ai-usage: worker not started: {e}"));
    }
}

pub fn emit(app: &AppHandle, u: &AiUsage) {
    let _ = app.emit_to("dock", EVENT, u);
}

/// Both apps' last state (unavailable until the first poll finishes).
fn cached() -> Vec<AiUsage> {
    let c = CACHE.lock().map(|c| c.clone()).unwrap_or_default();
    [App::Claude, App::Codex].into_iter().map(|a| c.iter().find(|u| u.app == a).cloned().unwrap_or_else(|| AiUsage::unavailable(a))).collect()
}

#[tauri::command]
fn ai_usage_get() -> Result<Vec<AiUsage>, String> {
    Ok(cached())
}

pub fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![ai_usage_get]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    /// The same literals are in `src/lib/ipc/usage.test.ts`, typed as the TS `AiUsage`: change both together.
    #[test]
    fn ai_usage_serializes_to_the_frozen_shape() {
        let ok = AiUsage { app: App::Codex, state: UsageState::Ok, left_pct: Some(81.0), resets_at: Some("2026-11-19T21:46:00-08:00".into()), seen_at: Some("2026-11-19T17:01:00-08:00".into()), stale: Some(true), reset_since: Some(false) };
        let v = json!({ "app": "codex", "state": "ok", "leftPct": 81.0, "resetsAt": "2026-11-19T21:46:00-08:00", "seenAt": "2026-11-19T17:01:00-08:00", "stale": true, "resetSince": false });
        assert_eq!(serde_json::to_value(&ok).unwrap(), v);
        assert_eq!(serde_json::from_value::<AiUsage>(v).unwrap(), ok);
        let un = json!({ "app": "claude", "state": "unavailable" });
        assert_eq!(serde_json::to_value(AiUsage::unavailable(App::Claude)).unwrap(), un);
        assert_eq!(serde_json::from_value::<AiUsage>(un).unwrap(), AiUsage::unavailable(App::Claude));
    }

    // Fixtures: hand-written, invented values in the shape T21 recorded. No real log line.
    const T0: &str = "2030-01-01T10:00:00.000Z"; // 1893492000
    const T0_S: i64 = 1_893_492_000;

    fn codex_line(ts: &str, limit_id: &str, used5h: f64) -> String {
        json!({
            "timestamp": ts, "type": "event_msg",
            "payload": { "type": "token_count", "info": { "total_token_usage": { "input_tokens": 1 } },
                "rate_limits": { "limit_id": limit_id, "limit_name": null,
                    "primary": { "used_percent": used5h, "window_minutes": 300, "resets_at": T0_S + 3600 },
                    "secondary": { "used_percent": 3.0, "window_minutes": 10080, "resets_at": T0_S + 86400 },
                    "credits": { "has_credits": false, "unlimited": false, "balance": "0" }, "plan_type": "example" } }
        })
        .to_string()
    }

    #[test]
    fn codex_parser_takes_the_300_minute_window_of_a_codex_token_count() {
        let r = parse_codex_line(codex_line(T0, "codex", 19.0).as_bytes()).unwrap();
        assert_eq!(r, Reading { seen_ms: T0_S * 1000, window: Window { used: 19.0, resets_at: T0_S + 3600 } });
        // Keyed by window_minutes, not by primary/secondary.
        let swapped = json!({ "timestamp": T0, "payload": { "type": "token_count", "rate_limits": { "limit_id": "codex",
            "primary": { "used_percent": 3.0, "window_minutes": 10080, "resets_at": 5 },
            "secondary": { "used_percent": 42.0, "window_minutes": 300, "resets_at": 7 } } } });
        assert_eq!(parse_codex_line(swapped.to_string().as_bytes()).unwrap().window, Window { used: 42.0, resets_at: 7 });
    }

    #[test]
    fn codex_parser_skips_everything_else() {
        let null_limits = json!({ "timestamp": T0, "payload": { "type": "token_count", "rate_limits": null } }).to_string();
        let no_5h = json!({ "timestamp": T0, "payload": { "type": "token_count", "rate_limits": { "limit_id": "codex",
            "secondary": { "used_percent": 3.0, "window_minutes": 10080, "resets_at": 5 } } } })
        .to_string();
        let other_event = json!({ "timestamp": T0, "payload": { "type": "agent_message", "rate_limits": { "limit_id": "codex",
            "primary": { "used_percent": 1.0, "window_minutes": 300, "resets_at": 5 } } } })
        .to_string();
        let full = codex_line(T0, "codex", 19.0);
        for line in [null_limits.as_str(), no_5h.as_str(), other_event.as_str(), &codex_line(T0, "premium", 50.0), &full[..full.len() / 2], "", "not json \"rate_limits\":{"] {
            assert_eq!(parse_codex_line(line.as_bytes()), None, "{line}");
        }
    }

    fn temp_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("driftbar-t25-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("rollout-test.jsonl")
    }

    #[test]
    fn scan_file_tails_from_its_offset_and_leaves_a_line_mid_write() {
        let path = temp_file("tail");
        let a = codex_line("2030-01-01T10:00:00Z", "codex", 10.0);
        let b = codex_line("2030-01-01T10:05:00Z", "codex", 20.0);
        let older = codex_line("2030-01-01T09:00:00Z", "codex", 90.0);
        std::fs::write(&path, format!("{a}\n{{\"timestamp\":\"x\"}}\n{b}\n{older}\n")).unwrap();
        let (off, r) = scan_file(&path, None).unwrap();
        assert_eq!(off, std::fs::metadata(&path).unwrap().len());
        assert_eq!(r.unwrap().window.used, 20.0, "newest by its own timestamp, not by position");

        // Nothing new: nothing read.
        assert_eq!(scan_file(&path, Some(off)).unwrap(), (off, None));

        // Half a line: left for later.
        let c = codex_line("2030-01-01T10:10:00Z", "codex", 30.0);
        let (head, rest) = c.split_at(c.len() / 2);
        std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(head.as_bytes()).unwrap();
        assert_eq!(scan_file(&path, Some(off)).unwrap(), (off, None));
        std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(format!("{rest}\n").as_bytes()).unwrap();
        let (off2, r) = scan_file(&path, Some(off)).unwrap();
        assert_eq!(r.unwrap().window.used, 30.0);
        assert_eq!(off2, std::fs::metadata(&path).unwrap().len());

        // Shorter than the offset (replaced): read again from the start.
        std::fs::write(&path, format!("{a}\n")).unwrap();
        assert_eq!(scan_file(&path, Some(off2)).unwrap().1.unwrap().window.used, 10.0);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn scan_file_drops_the_partial_first_line_of_a_big_files_tail() {
        let path = temp_file("big");
        let filler = format!("{{\"pad\":\"{}\"}}\n", "x".repeat(1000));
        let mut text = String::new();
        // A codex line that ends up cut by the 4 MB tail, then filler, then the real newest line.
        text.push_str(&codex_line("2031-01-01T00:00:00Z", "codex", 99.0));
        while text.len() < (TAIL_BYTES as usize) + 10_000 {
            text.push_str(&filler);
        }
        text.push_str(&codex_line("2030-01-01T10:00:00Z", "codex", 12.0));
        text.push('\n');
        std::fs::write(&path, &text).unwrap();
        let (off, r) = scan_file(&path, None).unwrap();
        assert_eq!(off, text.len() as u64);
        assert_eq!(r.unwrap().window.used, 12.0, "the line before the tail is never read");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn codex_state_keeps_the_newest_reading_when_a_file_drops_out() {
        let p1 = temp_file("s1");
        let p2 = temp_file("s2");
        std::fs::write(&p1, format!("{}\n", codex_line("2030-01-01T10:00:00Z", "codex", 40.0))).unwrap();
        std::fs::write(&p2, format!("{}\n", codex_line("2030-01-01T09:00:00Z", "codex", 70.0))).unwrap();
        let mut s = CodexState::default();
        assert_eq!(s.poll(&[p1.clone(), p2.clone()]).unwrap().window.used, 40.0);
        assert_eq!(s.offsets.len(), 2);
        assert_eq!(s.poll(std::slice::from_ref(&p2)).unwrap().window.used, 40.0, "still the newest");
        assert_eq!(s.offsets.len(), 1, "offsets pruned to the current files");
        assert_eq!(s.poll(&[]).unwrap().window.used, 40.0);
        let mut empty = CodexState::default();
        assert_eq!(empty.poll(&[p1.with_file_name("missing.jsonl")]), None);
        for p in [p1, p2] {
            let _ = std::fs::remove_dir_all(p.parent().unwrap());
        }
    }

    #[test]
    fn claude_parser_reads_the_five_hour_window_only() {
        let text = r#"{"version":1,"seen_at":1893492000,"windows":{"five_hour":{"used_percentage":42,"resets_at":1893499200},"seven_day":{"used_percentage":30,"resets_at":1894000000}}}"#;
        assert_eq!(parse_claude(text), Some(Reading { seen_ms: T0_S * 1000, window: Window { used: 42.0, resets_at: 1_893_499_200 } }));
        assert_eq!(parse_claude(&format!("\u{feff}{text}")).unwrap().window.used, 42.0, "a BOM is fine");
        let weekly_only = r#"{"version":1,"seen_at":1893492000,"windows":{"seven_day":{"used_percentage":30,"resets_at":1894000000}}}"#;
        for bad in [weekly_only, r#"{"version":1,"seen_at":1893492000,"windows":{}}"#, "", "{", r#"{"windows":{"five_hour":{"used_percentage":1,"resets_at":2}}}"#] {
            assert_eq!(parse_claude(bad), None, "{bad}");
        }
    }

    fn reading(used: f64, seen_s: i64, resets_s: i64) -> Option<Reading> {
        Some(Reading { seen_ms: seen_s * 1000, window: Window { used, resets_at: resets_s } })
    }

    #[test]
    fn usage_is_100_minus_used_and_fresh_within_5_minutes() {
        let u = usage_of(App::Claude, reading(42.0, T0_S, T0_S + 7200), (T0_S + 299) * 1000);
        assert_eq!(u.state, UsageState::Ok);
        assert_eq!(u.left_pct, Some(58.0));
        assert_eq!((u.stale, u.reset_since), (Some(false), Some(false)));
        assert_eq!(u.resets_at, rfc3339_local(T0_S + 7200));
        assert_eq!(u.seen_at, rfc3339_local(T0_S));
        assert!(chrono::DateTime::parse_from_rfc3339(u.resets_at.as_deref().unwrap()).unwrap().timestamp() == T0_S + 7200);
        // Clamped to 0-100.
        assert_eq!(usage_of(App::Codex, reading(104.0, T0_S, T0_S + 60), T0_S * 1000).left_pct, Some(0.0));
        assert_eq!(usage_of(App::Codex, reading(-3.0, T0_S, T0_S + 60), T0_S * 1000).left_pct, Some(100.0));
    }

    #[test]
    fn usage_goes_stale_after_5_minutes() {
        let u = usage_of(App::Codex, reading(19.0, T0_S, T0_S + 4 * 3600), (T0_S + 301) * 1000);
        assert_eq!((u.left_pct, u.stale, u.reset_since), (Some(81.0), Some(true), Some(false)));
    }

    #[test]
    fn a_window_that_reset_since_shows_100() {
        let u = usage_of(App::Codex, reading(95.0, T0_S, T0_S + 3600), (T0_S + 3600) * 1000);
        assert_eq!((u.left_pct, u.reset_since, u.stale), (Some(100.0), Some(true), Some(true)));
        assert_eq!(u.resets_at, rfc3339_local(T0_S + 3600), "still says when it reset");
    }

    #[test]
    fn no_reading_is_unavailable() {
        assert_eq!(usage_of(App::Claude, None, T0_S * 1000), AiUsage::unavailable(App::Claude));
        assert_eq!(usage_of(App::Codex, reading(f64::NAN, T0_S, T0_S), T0_S * 1000), AiUsage::unavailable(App::Codex));
    }

    #[test]
    fn missing_sources_read_as_none() {
        let dir = temp_file("none");
        assert_eq!(read_claude(&dir.with_file_name("claude-usage.json")), None);
        assert_eq!(files_from_db(dir.parent().unwrap()), None);
        assert!(files_from_folders(dir.parent().unwrap()).is_empty());
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn the_cache_answers_both_apps_and_starts_unavailable() {
        let c = cached();
        assert_eq!(c.iter().map(|u| u.app).collect::<Vec<_>>(), [App::Claude, App::Codex]);
    }

    #[test]
    fn shown_state_ignores_seen_at_and_log_lines_carry_numbers_only() {
        let a = usage_of(App::Claude, reading(42.0, T0_S, T0_S + 7200), T0_S * 1000);
        let b = usage_of(App::Claude, reading(42.0, T0_S + 15, T0_S + 7200), (T0_S + 15) * 1000);
        assert_ne!(a, b);
        assert_eq!(shown(&a), shown(&b));
        assert_eq!(log_line(&a), "ai-usage: claude ok left=58 resetSince=false stale=false");
        assert_eq!(log_line(&AiUsage::unavailable(App::Codex)), "ai-usage: codex unavailable");
    }
}
