//! `%APPDATA%\Driftbar\config.json`: one process-wide lock around every load-modify-save, so two features
//! writing different keys at the same moment can never drop each other's key (DECISIONS #19: a lost
//! `takeoverActive` would break crash recovery).
//!
//! Rules for feature modules: read and write **only your own top-level key** with [`get`] / [`set`].
//! Never rewrite the whole file. The taskbar takeover writes its keys together with [`set_many`].
//!
//! Semantics kept from T01:
//! - every save is atomic and durable (temp file, `sync_all`, rename);
//! - a missing file is a fresh start (`{}`), but a present, unreadable file is **never** overwritten: it's
//!   copied to `config.json.bad` and the write fails, so the user's taskbar original is never guessed;
//! - a UTF-8 BOM is tolerated (PowerShell 5.1 writes one; `scripts/restore-taskbar.ps1` uses the same file).
//!
//! Also home to the data dir and the debug log, which every module shares.
//!
//! M2 (T14): the `placement` key, `{ [monitorId]: { mode: "auto" | "fixed", spot } }` ([`placement`],
//! [`set_monitor_placement`]). `monitorId` is `windows::Monitor::id` (the monitor's device interface path, stable across
//! restarts). A bad entry is skipped on read, never fatal.
//!
//! M3 (T23): the `glance` key, `{ calendars: "visible" | [ids], icsFeeds: [urls], taskOverride: { taskId } | null }`
//! ([`glance`], [`set_glance`], [`set_task_override`]). Each field is read leniently on its own (a bad one takes its
//! default and never wipes the others). Feed URLs are secret-like: log them only through [`redact_feed`].

use serde_json::{Map, Value, json};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

static LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, PartialEq)]
pub enum ConfigRead {
    Missing,
    Parsed(Value),
    /// Present but empty, not valid JSON, not an object, or unreadable.
    Unparseable(String),
}

pub fn data_dir() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Driftbar")
}

pub fn config_path() -> PathBuf {
    data_dir().join("config.json")
}

/// The value of one top-level key, or None if it's absent or the file is missing or unreadable.
pub fn get(key: &str) -> Option<Value> {
    get_at(&config_path(), key)
}

/// Sets one top-level key, keeping every other key. Fails (and keeps a `.bad` copy) if the file is unreadable.
#[allow(dead_code)] // the wave-2/3 API (pins, hotkey, autostart); remove once a feature calls it
pub fn set(key: &str, value: Value) -> io::Result<()> {
    set_many(&[(key, value)])
}

/// Sets several top-level keys in one atomic write (the takeover's original + active flag).
pub fn set_many(entries: &[(&str, Value)]) -> io::Result<()> {
    set_many_at(&config_path(), entries, lock())
}

/// Like [`set_many`], but gives up after `wait` instead of blocking on the lock. For exit paths (the panic
/// hook runs with any guard still held on the panicking thread; blocking there would hang the restore).
pub fn try_set_many(entries: &[(&str, Value)], wait: Duration) -> io::Result<()> {
    let guard = try_lock(wait).ok_or_else(|| io::Error::new(io::ErrorKind::WouldBlock, "config.json is busy"))?;
    set_many_at(&config_path(), entries, guard)
}

/// The whole file, read under the lock (the takeover's launch decision needs Missing vs Unparseable).
pub fn read() -> ConfigRead {
    let _g = lock();
    read_config(&config_path())
}

fn lock() -> MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn try_lock(wait: Duration) -> Option<MutexGuard<'static, ()>> {
    try_lock_on(&LOCK, wait)
}

fn try_lock_on(lock: &Mutex<()>, wait: Duration) -> Option<MutexGuard<'_, ()>> {
    let until = Instant::now() + wait;
    loop {
        match lock.try_lock() {
            Ok(g) => return Some(g),
            Err(TryLockError::Poisoned(e)) => return Some(e.into_inner()),
            Err(TryLockError::WouldBlock) if Instant::now() < until => std::thread::sleep(Duration::from_millis(5)),
            Err(TryLockError::WouldBlock) => return None,
        }
    }
}

pub(crate) fn get_at(path: &Path, key: &str) -> Option<Value> {
    let _g = lock();
    match read_config(path) {
        ConfigRead::Parsed(v) => v.get(key).cloned(),
        _ => None,
    }
}

pub(crate) fn set_many_at(path: &Path, entries: &[(&str, Value)], _guard: MutexGuard<'static, ()>) -> io::Result<()> {
    let mut cfg = match read_config(path) {
        ConfigRead::Parsed(v) => v,
        ConfigRead::Missing => json!({}),
        ConfigRead::Unparseable(e) => {
            let backup = back_up_bad(path).map(|p| p.display().to_string()).unwrap_or_else(|e| format!("backup failed: {e}"));
            // The log sits beside the config (the data dir in the app, a temp dir in tests).
            log_to(&path.with_file_name("debug.log"), &format!("ERROR: config.json is unreadable ({e}); not writing {:?}. Copy kept: {backup}", entries.iter().map(|(k, _)| *k).collect::<Vec<_>>()));
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("config.json is unreadable ({e})")));
        }
    };
    let obj: &mut Map<String, Value> = cfg.as_object_mut().expect("parsed config is an object");
    obj.entry("version").or_insert(json!(1));
    for (k, v) in entries {
        obj.insert((*k).to_string(), v.clone());
    }
    save_config(path, &cfg)
}

/// Reads config.json, telling "missing" apart from "corrupt". Tolerates a UTF-8 BOM (PowerShell 5.1 writes one).
pub fn read_config(path: &Path) -> ConfigRead {
    match std::fs::read_to_string(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => ConfigRead::Missing,
        Err(e) => ConfigRead::Unparseable(e.to_string()),
        Ok(text) => match serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) {
            Ok(v) if v.is_object() => ConfigRead::Parsed(v),
            Ok(_) => ConfigRead::Unparseable("not a JSON object".into()),
            Err(e) => ConfigRead::Unparseable(e.to_string()),
        },
    }
}

/// Copies an unreadable config.json to config.json.bad (overwriting an older .bad) so nothing is lost.
pub fn back_up_bad(path: &Path) -> io::Result<PathBuf> {
    let bad = path.with_extension("json.bad");
    std::fs::copy(path, &bad)?;
    Ok(bad)
}

/// Atomic, durable save: write a temp file, flush it to disk, then rename over the old one.
/// Callers outside this module must hold the lock (use [`set`] / [`set_many`]).
pub fn save_config(path: &Path, config: &Value) -> io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(serde_json::to_string_pretty(config)?.as_bytes())?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

/// Appends a timestamped line to %APPDATA%\Driftbar\debug.log.
pub fn log(line: &str) {
    log_to(&data_dir().join("debug.log"), line);
}

fn log_to(file: &Path, line: &str) {
    use std::io::Write;
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = writeln!(f, "{} {}", local_time(), line);
    }
}

#[cfg(windows)]
fn local_time() -> String {
    let t = unsafe { win32::Win32::System::SystemInformation::GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds)
}

#[cfg(not(windows))]
fn local_time() -> String {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    format!("{ms}")
}


// --- M2 (T14): the `placement` key -----------------------------------------------------------------------------------

pub const PLACEMENT_KEY: &str = "placement";

/// Per monitor: automatic placement, or a spot the user dragged it to (T17: it stays there until Auto placement).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlacementMode {
    Auto,
    Fixed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MonitorPlacement {
    pub mode: PlacementMode,
    /// The fixed spot (`"bottom-middle"`, ...). With `auto`, the last spot (optional).
    #[serde(default)]
    pub spot: Option<crate::dock_state::Spot>,
}

pub type PlacementConfig = std::collections::BTreeMap<String, MonitorPlacement>;

/// The `placement` value parsed leniently: a missing key or a non-object is empty, a bad entry is skipped, and a
/// `fixed` entry without a spot is skipped (it couldn't be honoured).
pub fn parse_placement(v: Option<&Value>) -> PlacementConfig {
    let Some(obj) = v.and_then(Value::as_object) else { return PlacementConfig::new() };
    obj.iter()
        .filter_map(|(id, e)| serde_json::from_value::<MonitorPlacement>(e.clone()).ok().map(|p| (id.clone(), p)))
        .filter(|(_, p)| p.mode == PlacementMode::Auto || p.spot.is_some())
        .collect()
}

/// The whole `placement` key.
pub fn placement() -> PlacementConfig {
    parse_placement(get(PLACEMENT_KEY).as_ref())
}

/// Sets (or with None removes) one monitor's entry, keeping the others, in one locked read-modify-write.
pub fn set_monitor_placement(monitor: &str, entry: Option<MonitorPlacement>) -> io::Result<()> {
    set_monitor_placement_at(&config_path(), monitor, entry)
}

pub(crate) fn set_monitor_placement_at(path: &Path, monitor: &str, entry: Option<MonitorPlacement>) -> io::Result<()> {
    let guard = lock();
    let current = match read_config(path) {
        ConfigRead::Parsed(v) => v.get(PLACEMENT_KEY).cloned(),
        _ => None,
    };
    let mut map = parse_placement(current.as_ref());
    match entry {
        Some(e) => {
            map.insert(monitor.to_string(), e);
        }
        None => {
            map.remove(monitor);
        }
    }
    let value = serde_json::to_value(&map).map_err(io::Error::other)?;
    set_many_at(path, &[(PLACEMENT_KEY, value)], guard)
}

// --- M3 (T23): the `glance` key --------------------------------------------------------------------------------------

pub const GLANCE_KEY: &str = "glance";

/// Which Google calendars count for the next event: the ones shown in Google Calendar (`"visible"`, the default,
/// DECISIONS #43), or exactly these calendar ids.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Calendars {
    #[default]
    Visible,
    Ids(Vec<String>),
}

impl serde::Serialize for Calendars {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Calendars::Visible => s.serialize_str("visible"),
            Calendars::Ids(ids) => ids.serialize(s),
        }
    }
}

/// The task Jason chose in the task card (SPEC-M3 #5); None = auto.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskOverride {
    pub task_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlanceConfig {
    pub calendars: Calendars,
    pub ics_feeds: Vec<String>,
    pub task_override: Option<TaskOverride>,
}

/// The `glance` value parsed leniently, field by field: a missing or bad field takes its default.
pub fn parse_glance(v: Option<&Value>) -> GlanceConfig {
    let Some(obj) = v.and_then(Value::as_object) else { return GlanceConfig::default() };
    let calendars = match obj.get("calendars") {
        Some(Value::Array(a)) => Calendars::Ids(a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()),
        _ => Calendars::Visible,
    };
    let ics_feeds = obj.get("icsFeeds").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::trim).filter(|u| !u.is_empty()).map(str::to_string).collect()).unwrap_or_default();
    let task_override = obj.get("taskOverride").and_then(|o| serde_json::from_value::<TaskOverride>(o.clone()).ok()).filter(|o| !o.task_id.is_empty());
    GlanceConfig { calendars, ics_feeds, task_override }
}

/// The whole `glance` key.
#[allow(dead_code)] // wave 2 API (T24)
pub fn glance() -> GlanceConfig {
    parse_glance(get(GLANCE_KEY).as_ref())
}

/// Replaces the whole `glance` key.
#[allow(dead_code)] // wave 2 API (T24)
pub fn set_glance(g: &GlanceConfig) -> io::Result<()> {
    set_many(&[(GLANCE_KEY, serde_json::to_value(g).map_err(io::Error::other)?)])
}

/// Sets or (None) clears the task override, keeping the other `glance` fields, in one locked read-modify-write.
#[allow(dead_code)] // wave 2 API (T24)
pub fn set_task_override(task_id: Option<&str>) -> io::Result<()> {
    set_task_override_at(&config_path(), task_id)
}

pub(crate) fn set_task_override_at(path: &Path, task_id: Option<&str>) -> io::Result<()> {
    let guard = lock();
    let current = match read_config(path) {
        ConfigRead::Parsed(v) => v.get(GLANCE_KEY).cloned(),
        _ => None,
    };
    let mut g = parse_glance(current.as_ref());
    g.task_override = task_id.map(|id| TaskOverride { task_id: id.to_string() });
    let value = serde_json::to_value(&g).map_err(io::Error::other)?;
    set_many_at(path, &[(GLANCE_KEY, value)], guard)
}

/// A feed URL safe for the log: the scheme and host only (`https://example.com/…`). The path and query hold the secret.
#[allow(dead_code)] // wave 2 API (T24)
pub fn redact_feed(url: &str) -> String {
    let url = url.trim();
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    // Drop any user:password@ in front of the host.
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    if scheme.is_empty() { format!("{host}/…") } else { format!("{scheme}://{host}/…") }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Tests never touch the real %APPDATA%\Driftbar\config.json (it holds the live takeover state).
    pub(crate) fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("driftbar-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn set_at(path: &Path, key: &str, value: Value) -> io::Result<()> {
        set_many_at(path, &[(key, value)], lock())
    }

    #[test]
    fn missing_is_fresh_but_empty_or_corrupt_is_unparseable() {
        let dir = temp_dir("cfg-read");
        let p = dir.join("config.json");
        assert_eq!(read_config(&p), ConfigRead::Missing);
        for bad in ["", "   ", "{\"originalTaskbarAutoHide\": tr", "[1,2]", "\u{feff}"] {
            std::fs::write(&p, bad).unwrap();
            assert!(matches!(read_config(&p), ConfigRead::Unparseable(_)), "should be unparseable: {bad:?}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn set_creates_a_missing_file_and_get_reads_it_back() {
        let dir = temp_dir("cfg-set");
        let p = dir.join("sub").join("config.json");
        assert_eq!(get_at(&p, "pins"), None);
        set_at(&p, "pins", json!(["chrome"])).unwrap();
        assert_eq!(get_at(&p, "pins"), Some(json!(["chrome"])));
        assert_eq!(get_at(&p, "version"), Some(json!(1)));
        assert!(!p.with_extension("json.tmp").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn set_touches_only_its_key_and_keeps_a_bom_file_readable() {
        let dir = temp_dir("cfg-keep");
        let p = dir.join("config.json");
        std::fs::write(&p, "\u{feff}{\"version\":1,\"originalTaskbarAutoHide\":true,\"takeoverActive\":true}").unwrap();
        set_at(&p, "hotkey", json!("Alt+Space")).unwrap();
        let ConfigRead::Parsed(v) = read_config(&p) else { panic!("should parse") };
        assert_eq!(v, json!({ "version": 1, "originalTaskbarAutoHide": true, "takeoverActive": true, "hotkey": "Alt+Space" }));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_unreadable_file_is_backed_up_and_never_overwritten() {
        let dir = temp_dir("cfg-bad");
        let p = dir.join("config.json");
        std::fs::write(&p, "{not json").unwrap();
        let err = set_at(&p, "pins", json!([])).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{not json");
        assert_eq!(std::fs::read_to_string(dir.join("config.json.bad")).unwrap(), "{not json");
        assert_eq!(get_at(&p, "pins"), None);
        // Logged beside the test's config, not to the real %APPDATA%\Driftbar\debug.log.
        assert!(std::fs::read_to_string(dir.join("debug.log")).unwrap().contains("config.json is unreadable"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn corrupt_config_is_backed_up_untouched() {
        let dir = temp_dir("bad");
        let p = dir.join("config.json");
        std::fs::write(&p, "{not json").unwrap();
        let bad = back_up_bad(&p).unwrap();
        assert_eq!(bad, dir.join("config.json.bad"));
        assert_eq!(std::fs::read_to_string(&bad).unwrap(), "{not json");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{not json");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn concurrent_sets_on_different_keys_both_survive() {
        let dir = temp_dir("cfg-race");
        let p = dir.join("config.json");
        std::fs::write(&p, "{\"version\":1,\"originalTaskbarAutoHide\":true,\"takeoverActive\":true}").unwrap();
        // Many rounds of two threads released together, each writing its own key. Without the lock, one
        // thread's load-modify-save regularly overwrites the other's key.
        for round in 0..50 {
            let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
            let handles: Vec<_> = ["pins", "hotkey"]
                .into_iter()
                .map(|key| {
                    let (p, barrier) = (p.clone(), barrier.clone());
                    std::thread::spawn(move || {
                        barrier.wait();
                        set_at(&p, key, json!(round)).unwrap();
                    })
                })
                .collect();
            for h in handles {
                h.join().unwrap();
            }
            let ConfigRead::Parsed(v) = read_config(&p) else { panic!("should parse") };
            assert_eq!(v["pins"], json!(round), "round {round}: pins lost");
            assert_eq!(v["hotkey"], json!(round), "round {round}: hotkey lost");
            assert_eq!(v["takeoverActive"], json!(true), "round {round}: takeoverActive lost");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }


    #[test]
    fn the_placement_key_round_trips_and_skips_bad_entries() {
        use crate::dock_state::Spot;
        let dir = temp_dir("cfg-placement");
        let p = dir.join("config.json");
        std::fs::write(&p, "{\"version\":1,\"takeoverActive\":true}").unwrap();
        let fixed = MonitorPlacement { mode: PlacementMode::Fixed, spot: Some(Spot::RightMiddle) };
        set_monitor_placement_at(&p, r"\?\DISPLAY#DEL40A3#1", Some(fixed)).unwrap();
        set_monitor_placement_at(&p, "m1", Some(MonitorPlacement { mode: PlacementMode::Auto, spot: None })).unwrap();
        let v = get_at(&p, PLACEMENT_KEY).unwrap();
        assert_eq!(v, json!({ r"\?\DISPLAY#DEL40A3#1": { "mode": "fixed", "spot": "right-middle" }, "m1": { "mode": "auto", "spot": null } }));
        assert_eq!(get_at(&p, "takeoverActive"), Some(json!(true)), "other keys kept");
        set_monitor_placement_at(&p, "m1", None).unwrap();
        assert_eq!(parse_placement(get_at(&p, PLACEMENT_KEY).as_ref()).len(), 1);
        // Lenient read: bad mode, unknown spot, fixed without a spot, not an object.
        let messy = json!({ "a": { "mode": "fixed", "spot": "top-left" }, "b": { "mode": "sideways" }, "c": { "mode": "fixed", "spot": "nowhere" }, "d": { "mode": "fixed" }, "e": 3, "f": { "mode": "auto" } });
        let parsed = parse_placement(Some(&messy));
        assert_eq!(parsed.keys().collect::<Vec<_>>(), ["a", "f"]);
        assert_eq!(parsed["a"].spot, Some(Spot::TopLeft));
        assert!(parse_placement(Some(&json!([1]))).is_empty());
        assert!(parse_placement(None).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn try_lock_gives_up_instead_of_hanging() {
        // A dedicated lock: the global one is shared with the parallel config tests.
        let own = Mutex::new(());
        let held = own.lock().unwrap();
        let start = Instant::now();
        assert!(try_lock_on(&own, Duration::from_millis(50)).is_none());
        assert!(start.elapsed() >= Duration::from_millis(50));
        drop(held);
        assert!(try_lock_on(&own, Duration::from_millis(50)).is_some());
    }

    #[test]
    fn the_glance_key_defaults_reads_each_field_leniently_and_round_trips() {
        assert_eq!(parse_glance(None), GlanceConfig::default());
        assert_eq!(serde_json::to_value(GlanceConfig::default()).unwrap(), json!({ "calendars": "visible", "icsFeeds": [], "taskOverride": null }));
        // A bad calendars value never wipes the feeds or the override.
        let messy = json!({ "calendars": 7, "icsFeeds": ["https://a.example/x.ics", 3, " "], "taskOverride": { "taskId": "t9" } });
        let g = parse_glance(Some(&messy));
        assert_eq!(g, GlanceConfig { calendars: Calendars::Visible, ics_feeds: vec!["https://a.example/x.ics".into()], task_override: Some(TaskOverride { task_id: "t9".into() }) });
        let ids = json!({ "calendars": ["primary", "c2"], "icsFeeds": "nope", "taskOverride": { "taskId": "" } });
        let g = parse_glance(Some(&ids));
        assert_eq!(g, GlanceConfig { calendars: Calendars::Ids(vec!["primary".into(), "c2".into()]), ics_feeds: vec![], task_override: None });
        assert_eq!(parse_glance(Some(&serde_json::to_value(&g).unwrap())), g, "round trip");
    }

    #[test]
    fn set_task_override_keeps_the_other_glance_fields_and_keys() {
        let dir = temp_dir("cfg-glance");
        let p = dir.join("config.json");
        std::fs::write(&p, r#"{"version":1,"takeoverActive":true,"glance":{"calendars":["c1"],"icsFeeds":["https://f.example/s.ics"]}}"#).unwrap();
        set_task_override_at(&p, Some("t1")).unwrap();
        assert_eq!(get_at(&p, GLANCE_KEY), Some(json!({ "calendars": ["c1"], "icsFeeds": ["https://f.example/s.ics"], "taskOverride": { "taskId": "t1" } })));
        set_task_override_at(&p, None).unwrap();
        assert_eq!(parse_glance(get_at(&p, GLANCE_KEY).as_ref()).task_override, None);
        assert_eq!(get_at(&p, "takeoverActive"), Some(json!(true)), "other keys kept");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn feed_urls_are_redacted_to_scheme_and_host() {
        assert_eq!(redact_feed("https://canvas.example.edu/feeds/calendars/user_SECRET.ics?x=1"), "https://canvas.example.edu/…");
        assert_eq!(redact_feed("webcal://u:p@cal.example.com/private-abc/basic.ics"), "webcal://cal.example.com/…");
        assert_eq!(redact_feed("cal.example.com/secret"), "cal.example.com/…");
        assert!(!redact_feed("https://h.example/SECRET").contains("SECRET"));
    }
}
