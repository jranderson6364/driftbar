//! The daily run log for the 14-day metric (SPEC #12, VISION: "14 consecutive days").
//!
//! File: `%APPDATA%\Driftbar\runs.log` (`config::data_dir()`). Wired by lib.rs:
//! - [`init`] runs at every launch: appends `YYYY-MM-DD running` once per local day, and starts a small thread that
//!   re-checks the date every few minutes, so a dock that runs for days (the normal case) still logs each day;
//! - [`quit_restore`] runs on the dock menu's "Quit and restore taskbar", before the app exits: appends
//!   `YYYY-MM-DD HH:MM quit-restore` (written and synced before it returns).
//!
//! The metric ([`streak`], Lead decision, overnight advisor): the number of **distinct dates** with a `running` line
//! strictly after the last `quit-restore` date. Several launches on one date count once. A day the PC was off has
//! no line, so it neither counts nor breaks the streak (no grace window needed). A quit-restore resets it to 0, and
//! its own date doesn't count, even if Driftbar is relaunched later that day.
//!
//! Commands (prefix `runlog_`, routed by lib.rs):
//! - `runlog_streak() -> number`

use crate::config;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use tauri::ipc::Invoke;
use tauri::{AppHandle, Wry};

pub const FILE_NAME: &str = "runs.log";
/// How often the rollover thread re-reads the local date. Bounded sleeps, so system sleep can't oversleep a day.
const ROLLOVER_CHECK: Duration = Duration::from_secs(5 * 60);

/// Every append (launch, rollover thread, quit-restore) goes through this lock.
static APPEND: Mutex<()> = Mutex::new(());

/// A local calendar date.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    pub y: i32,
    pub m: u32,
    pub d: u32,
}

impl Date {
    pub fn new(y: i32, m: u32, d: u32) -> Option<Date> {
        let dim = match m {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
            2 => 28,
            _ => return None,
        };
        (1..=dim).contains(&d).then_some(Date { y, m, d })
    }

    /// Days since 1970-01-01 (H. Hinnant's days_from_civil). Test helper (dates compare directly otherwise).
    #[cfg(test)]
    pub fn day_number(self) -> i64 {
        let y = i64::from(self.y) - i64::from(self.m <= 2);
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let m = i64::from(self.m);
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(self.d) - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    /// Inverse of [`Date::day_number`].
    #[cfg(any(test, not(windows)))]
    pub fn from_day_number(z: i64) -> Date {
        let z = z + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        let y = yoe + era * 400 + i64::from(m <= 2);
        Date { y: y as i32, m, d }
    }

    /// Parses `YYYY-MM-DD` exactly.
    pub fn parse(s: &str) -> Option<Date> {
        let b = s.as_bytes();
        if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
            return None;
        }
        let num = |r: std::ops::Range<usize>| -> Option<u32> {
            let part = &s[r];
            part.bytes().all(|c| c.is_ascii_digit()).then(|| part.parse().ok()).flatten()
        };
        Date::new(num(0..4)? as i32, num(5..7)?, num(8..10)?)
    }
}

impl std::fmt::Display for Date {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.y, self.m, self.d)
    }
}

/// One parsed log line. Anything else (blank, junk, a hand-written note) is ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Entry {
    Running(Date),
    QuitRestore(Date),
}

fn parse_line(line: &str) -> Option<Entry> {
    let line = line.trim_start_matches('\u{feff}').trim();
    let mut parts = line.split_whitespace();
    let date = Date::parse(parts.next()?)?;
    match (parts.next()?, parts.next(), parts.next()) {
        ("running", None, None) => Some(Entry::Running(date)),
        (hm, Some("quit-restore"), None) if is_hh_mm(hm) => Some(Entry::QuitRestore(date)),
        _ => None,
    }
}

fn is_hh_mm(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 5 && b[2] == b':' && b.iter().enumerate().all(|(i, c)| i == 2 || c.is_ascii_digit())
}

pub fn running_line(date: Date) -> String {
    format!("{date} running")
}

pub fn quit_restore_line(date: Date, hour: u32, minute: u32) -> String {
    format!("{date} {hour:02}:{minute:02} quit-restore")
}

/// True if the log already has a `running` line for `date`.
pub fn has_running(log: &str, date: Date) -> bool {
    log.lines().any(|l| parse_line(l) == Some(Entry::Running(date)))
}

/// The 14-day metric: see the module docs.
pub fn streak(log: &str) -> u32 {
    let mut running = std::collections::HashSet::new();
    let mut last_quit: Option<Date> = None;
    for e in log.lines().filter_map(parse_line) {
        match e {
            Entry::Running(d) => {
                running.insert(d);
            }
            Entry::QuitRestore(d) => last_quit = last_quit.max(Some(d)),
        }
    }
    running.into_iter().filter(|d| last_quit.is_none_or(|q| *d > q)).count() as u32
}

fn log_path() -> PathBuf {
    config::data_dir().join(FILE_NAME)
}

/// Appends `line` (plus a newline) and syncs it to disk. Adds a newline first if the file doesn't end with one.
fn append_line(path: &Path, line: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let needs_newline = std::fs::read(path).map(|b| b.last().is_some_and(|&c| c != b'\n')).unwrap_or(false);
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    let text = if needs_newline { format!("\n{line}\n") } else { format!("{line}\n") };
    f.write_all(text.as_bytes())?;
    f.sync_all()
}

/// Appends `date running` unless the file already has it. Returns whether a line was written.
pub(crate) fn ensure_running_at(path: &Path, date: Date) -> io::Result<bool> {
    let _g = APPEND.lock().unwrap_or_else(|e| e.into_inner());
    let log = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    if has_running(&log, date) {
        return Ok(false);
    }
    append_line(path, &running_line(date))?;
    Ok(true)
}

pub(crate) fn append_quit_restore_at(path: &Path, date: Date, hour: u32, minute: u32) -> io::Result<()> {
    let _g = APPEND.lock().unwrap_or_else(|e| e.into_inner());
    append_line(path, &quit_restore_line(date, hour, minute))
}

fn read_log(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// The local date and time (hour, minute).
#[cfg(windows)]
fn local_now() -> (Date, u32, u32) {
    let t = unsafe { win32::Win32::System::SystemInformation::GetLocalTime() };
    let date = Date { y: i32::from(t.wYear), m: u32::from(t.wMonth), d: u32::from(t.wDay) };
    (date, u32::from(t.wHour), u32::from(t.wMinute))
}

#[cfg(not(windows))]
fn local_now() -> (Date, u32, u32) {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let date = Date::from_day_number(secs.div_euclid(86_400));
    let s = secs.rem_euclid(86_400);
    (date, (s / 3600) as u32, ((s % 3600) / 60) as u32)
}

fn ensure_today(path: &Path) -> Date {
    let (today, _, _) = local_now();
    match ensure_running_at(path, today) {
        Ok(true) => config::log(&format!("runlog: {} written", running_line(today))),
        Ok(false) => {}
        Err(e) => config::log(&format!("runlog: ERROR writing {} ({e})", running_line(today))),
    }
    today
}

pub fn init(_app: &AppHandle) {
    let path = log_path();
    let mut last = ensure_today(&path);
    let spawned = std::thread::Builder::new().name("driftbar-runlog".into()).spawn(move || {
        loop {
            std::thread::sleep(ROLLOVER_CHECK);
            if local_now().0 != last {
                last = ensure_today(&path);
            }
        }
    });
    if let Err(e) = spawned {
        config::log(&format!("runlog: ERROR starting the rollover thread ({e})"));
    }
}

/// Called by lib.rs on "Quit and restore taskbar", before the app exits. Synchronous and synced to disk.
pub fn quit_restore() {
    let (date, h, m) = local_now();
    match append_quit_restore_at(&log_path(), date, h, m) {
        Ok(()) => config::log(&format!("runlog: {} written", quit_restore_line(date, h, m))),
        Err(e) => config::log(&format!("runlog: ERROR writing quit-restore ({e})")),
    }
}

#[tauri::command]
fn runlog_streak() -> u32 {
    streak(&read_log(&log_path()))
}

pub fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![runlog_streak]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Date {
        Date::parse(s).unwrap()
    }

    /// `n` consecutive running days ending at `last`.
    fn days(last: &str, n: i64) -> String {
        let end = d(last).day_number();
        (end - n + 1..=end).map(|z| running_line(Date::from_day_number(z)) + "\n").collect()
    }

    fn temp_log(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("driftbar-runlog-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(FILE_NAME)
    }

    #[test]
    fn dates_round_trip_and_reject_bad_input() {
        for s in ["1970-01-01", "2000-02-29", "2026-11-17", "2026-12-31", "2027-01-01", "2028-02-29"] {
            let date = d(s);
            assert_eq!(date.to_string(), s);
            assert_eq!(Date::from_day_number(date.day_number()), date);
        }
        assert_eq!(d("1970-01-01").day_number(), 0);
        assert_eq!(d("2027-01-01").day_number() - d("2026-12-31").day_number(), 1);
        assert_eq!(d("2028-03-01").day_number() - d("2028-02-28").day_number(), 2);
        for bad in ["2026-02-29", "2026-13-01", "2026-00-10", "2026-11-31", "2026-1-17", "26-11-17", "2026/11/17", "2026-11-1x"] {
            assert_eq!(Date::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn line_formats_match_the_spec() {
        assert_eq!(running_line(d("2026-11-17")), "2026-11-17 running");
        assert_eq!(quit_restore_line(d("2026-11-17"), 9, 5), "2026-11-17 09:05 quit-restore");
        assert_eq!(parse_line("2026-11-17 09:05 quit-restore"), Some(Entry::QuitRestore(d("2026-11-17"))));
        assert_eq!(parse_line("\u{feff}2026-11-17 running\r"), Some(Entry::Running(d("2026-11-17"))));
        for junk in ["", "running", "2026-11-17", "2026-11-17 runnin", "2026-11-17 9:05 quit-restore", "note: gave up", "2026-11-17 running extra"] {
            assert_eq!(parse_line(junk), None, "{junk:?}");
        }
    }

    #[test]
    fn fourteen_clean_days_is_fourteen() {
        assert_eq!(streak(&days("2026-11-30", 14)), 14);
    }

    #[test]
    fn empty_or_junk_log_is_zero() {
        assert_eq!(streak(""), 0);
        assert_eq!(streak("hello\n\n2026-11-17 runnin\n"), 0);
    }

    #[test]
    fn a_gap_day_neither_counts_nor_breaks_the_streak() {
        let log = days("2026-11-10", 5) + &days("2026-11-17", 6); // 11-11 (PC off) has no line
        assert_eq!(streak(&log), 11);
    }

    #[test]
    fn quit_restore_resets_and_excludes_its_own_day() {
        let log = days("2026-11-17", 10) + "2026-11-14 18:30 quit-restore\n";
        // 11-14 had a quit-restore, so only 11-15, 11-16, 11-17 count.
        assert_eq!(streak(&log), 3);
        // A quit-restore today resets to 0, even with a relaunch later the same day.
        let log = days("2026-11-17", 10) + "2026-11-17 08:00 quit-restore\n2026-11-17 running\n";
        assert_eq!(streak(&log), 0);
        // The next day starts counting again.
        assert_eq!(streak(&(log + "2026-11-18 running\n")), 1);
    }

    #[test]
    fn an_old_quit_restore_does_not_matter() {
        let log = "2026-10-01 12:00 quit-restore\n".to_string() + &days("2026-11-17", 14);
        assert_eq!(streak(&log), 14);
    }

    #[test]
    fn several_launches_on_one_date_count_once() {
        let log = "2026-11-17 running\n2026-11-17 running\n2026-11-18 running\n2026-11-18 running\n";
        assert_eq!(streak(log), 2);
    }

    #[test]
    fn order_crlf_junk_and_month_ends_are_fine() {
        let log = "2026-12-01 running\r\n2026-11-30 running\r\nnote\r\n2026-11-29 running\r\n";
        assert_eq!(streak(log), 3);
        assert_eq!(streak(&days("2027-01-02", 5)), 5);
    }

    #[test]
    fn running_is_written_once_per_day_across_launches() {
        let path = temp_log("once");
        assert!(ensure_running_at(&path, d("2026-11-17")).unwrap());
        assert!(!ensure_running_at(&path, d("2026-11-17")).unwrap(), "second launch the same day");
        assert!(ensure_running_at(&path, d("2026-11-18")).unwrap(), "next day (rollover)");
        append_quit_restore_at(&path, d("2026-11-18"), 23, 59).unwrap();
        assert!(!ensure_running_at(&path, d("2026-11-18")).unwrap(), "relaunch after quit-restore");
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, "2026-11-17 running\n2026-11-18 running\n2026-11-18 23:59 quit-restore\n");
    }

    #[test]
    fn appending_repairs_a_missing_final_newline() {
        let path = temp_log("newline");
        std::fs::write(&path, "2026-11-16 running").unwrap();
        assert!(ensure_running_at(&path, d("2026-11-17")).unwrap());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "2026-11-16 running\n2026-11-17 running\n");
    }

    #[test]
    fn concurrent_appends_write_one_running_line() {
        let path = temp_log("race");
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let p = path.clone();
                std::thread::spawn(move || ensure_running_at(&p, d("2026-11-17")).unwrap())
            })
            .collect();
        let written = handles.into_iter().map(|h| h.join().unwrap()).filter(|&w| w).count();
        assert_eq!(written, 1);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "2026-11-17 running\n");
    }
}
