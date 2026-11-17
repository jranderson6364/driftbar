//! Taskbar takeover (SPEC #11, DECISIONS #4): set auto-hide and hide the primary `Shell_TrayWnd` while
//! Driftbar runs; restore both on every exit path; on the next launch after a crash, restore the saved
//! original first. Explorer is never killed.
//!
//! Write-ahead: `originalTaskbarAutoHide` and `takeoverActive: true` are saved to config.json *before*
//! anything is touched, and the original is never overwritten while `takeoverActive` is still true.
//! `scripts/restore-taskbar.ps1` reads the same two keys.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub const KEY_ORIGINAL: &str = "originalTaskbarAutoHide";
pub const KEY_ACTIVE: &str = "takeoverActive";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Saved {
    pub original_auto_hide: bool,
    pub active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaunchPlan {
    /// Restore this auto-hide value (and show the tray) before taking over: the last run didn't exit cleanly.
    pub restore_first: Option<bool>,
    /// The user's real setting, to save and to restore on quit.
    pub original: bool,
}

/// What config.json tells us about the user's taskbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Known {
    /// No file, or no takeover keys yet: first launch.
    Fresh,
    Saved(Saved),
    /// The file is unreadable, or the takeover keys are malformed. We can't know the user's original.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launch {
    TakeOver(LaunchPlan),
    /// Run as a plain dock: never guess the user's original setting.
    NoTakeover,
}

/// What to do at launch, from what config.json says and the auto-hide state right now.
/// Safest rule for an unreadable config: no takeover. The caller backs the file up and shows the tray,
/// but doesn't touch auto-hide, because the "current" state may be Driftbar's own from a crashed run.
pub fn decide_launch(known: Known, current_auto_hide: bool) -> Launch {
    match known {
        Known::Unknown => Launch::NoTakeover,
        // Unclean exit: the current state is ours, not the user's. Keep the saved original.
        Known::Saved(s) if s.active => Launch::TakeOver(LaunchPlan { restore_first: Some(s.original_auto_hide), original: s.original_auto_hide }),
        _ => Launch::TakeOver(LaunchPlan { restore_first: None, original: current_auto_hide }),
    }
}

/// The takeover may only be marked finished once the shell really shows the user's setting again.
/// With no tray window (explorer down, signing out), leave `takeoverActive: true` for the next launch.
pub fn restore_verified(tray_found: bool, tray_visible: bool, auto_hide_now: bool, original: bool) -> bool {
    tray_found && tray_visible && auto_hide_now == original
}

pub fn read_saved(config: &Value) -> Known {
    match (config.get(KEY_ORIGINAL), config.get(KEY_ACTIVE)) {
        (None, None) => Known::Fresh,
        (Some(Value::Bool(o)), None) => Known::Saved(Saved { original_auto_hide: *o, active: false }),
        (Some(Value::Bool(o)), Some(Value::Bool(a))) => Known::Saved(Saved { original_auto_hide: *o, active: *a }),
        // e.g. takeoverActive without an original, or wrong types: don't guess.
        _ => Known::Unknown,
    }
}

/// Sets the two takeover keys, keeping every other key in the file.
pub fn write_saved(config: &mut Value, s: Saved) {
    if !config.is_object() {
        *config = json!({});
    }
    let obj = config.as_object_mut().expect("object");
    obj.entry("version").or_insert(json!(1));
    obj.insert(KEY_ORIGINAL.into(), json!(s.original_auto_hide));
    obj.insert(KEY_ACTIVE.into(), json!(s.active));
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConfigRead {
    Missing,
    Parsed(Value),
    /// Present but empty, not valid JSON, not an object, or unreadable.
    Unparseable(String),
}

/// Reads config.json, telling "missing" apart from "corrupt". Tolerates a UTF-8 BOM (PowerShell 5.1 writes one).
pub fn read_config(path: &Path) -> ConfigRead {
    match std::fs::read_to_string(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => ConfigRead::Missing,
        Err(e) => ConfigRead::Unparseable(e.to_string()),
        Ok(text) => match serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) {
            Ok(v) if v.is_object() => ConfigRead::Parsed(v),
            Ok(_) => ConfigRead::Unparseable("not a JSON object".into()),
            Err(e) => ConfigRead::Unparseable(e.to_string()),
        },
    }
}

/// What the takeover knows from a config read.
pub fn known_from(read: &ConfigRead) -> Known {
    match read {
        ConfigRead::Missing => Known::Fresh,
        ConfigRead::Parsed(v) => read_saved(v),
        ConfigRead::Unparseable(_) => Known::Unknown,
    }
}

/// Copies an unreadable config.json to config.json.bad (overwriting an older .bad) so nothing is lost.
pub fn back_up_bad(path: &Path) -> std::io::Result<PathBuf> {
    let bad = path.with_extension("json.bad");
    std::fs::copy(path, &bad)?;
    Ok(bad)
}

/// Atomic, durable save: write a temp file, flush it to disk, then rename over the old one.
pub fn save_config(path: &Path, config: &Value) -> std::io::Result<()> {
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

pub fn data_dir() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Driftbar")
}

pub fn config_path() -> PathBuf {
    data_dir().join("config.json")
}

/// Appends a timestamped line to %APPDATA%\Driftbar\debug.log (takeover events, for the kill tests).
pub fn log(line: &str) {
    use std::io::Write;
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let dir = data_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("debug.log")) {
        let _ = writeln!(f, "{} {}", win::local_time(ms), line);
    }
}

#[cfg(windows)]
pub use win::{apply, restore};

#[cfg(windows)]
mod win {
    use super::{ConfigRead, Launch, LaunchPlan, Saved, back_up_bad, config_path, decide_launch, known_from, log, read_config, restore_verified, save_config, write_saved};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};
    use std::time::Duration;
    use win32::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use win32::Win32::System::LibraryLoader::GetModuleHandleW;
    use win32::Win32::System::SystemInformation::GetLocalTime;
    use win32::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
    use win32::Win32::UI::Shell::{ABM_GETSTATE, ABM_SETSTATE, APPBARDATA, SHAppBarMessage};
    use win32::Win32::UI::WindowsAndMessaging::{
        CHILDID_SELF, CreateWindowExW, DefWindowProcW, DispatchMessageW, EVENT_OBJECT_SHOW, FindWindowExW, FindWindowW, GetMessageW,
        GetWindowThreadProcessId, IsWindowVisible, KillTimer, MSG, OBJID_WINDOW, RegisterClassW, RegisterWindowMessageW, SW_HIDE,
        SW_SHOWNA, SetTimer, ShowWindow, TranslateMessage, WINDOW_EX_STYLE, WINEVENT_OUTOFCONTEXT, WM_ENDSESSION,
        WM_QUERYENDSESSION, WM_TIMER, WNDCLASSW, WS_POPUP,
    };
    use win32::core::{PCWSTR, w};

    const ABS_AUTOHIDE: u32 = 0x1;
    const REHIDE_TIMER: usize = 1;
    const REHIDE_TICKS: u32 = 12; // 12 × 500 ms after TaskbarCreated
    const MAX_REHIDES_PER_SEC: u32 = 20; // ping-pong guard

    /// The user's original auto-hide while a takeover is active; None when not taken over.
    static ORIGINAL: Mutex<Option<bool>> = Mutex::new(None);
    static RESTORING: AtomicBool = AtomicBool::new(false);
    static TRAY: AtomicIsize = AtomicIsize::new(0);
    static SHOW_HOOK: AtomicIsize = AtomicIsize::new(0);
    static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
    static TICKS_LEFT: AtomicU32 = AtomicU32::new(0);
    static REHIDE_SECOND: AtomicU64 = AtomicU64::new(0);
    static REHIDE_COUNT: AtomicU32 = AtomicU32::new(0);
    static WATCHER_STARTED: AtomicBool = AtomicBool::new(false);

    pub fn local_time(_ms: u128) -> String {
        let t = unsafe { GetLocalTime() };
        format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds)
    }

    fn primary_tray() -> HWND {
        unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }.unwrap_or_default()
    }

    fn appbar(tray: HWND) -> APPBARDATA {
        APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: tray, ..Default::default() }
    }

    pub fn get_auto_hide() -> bool {
        let mut d = appbar(primary_tray());
        (unsafe { SHAppBarMessage(ABM_GETSTATE, &mut d) } as u32) & ABS_AUTOHIDE != 0
    }

    fn set_auto_hide(on: bool) {
        let mut d = appbar(primary_tray());
        let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut d) } as u32;
        let next = if on { state | ABS_AUTOHIDE } else { state & !ABS_AUTOHIDE };
        if next != state {
            d.lParam = LPARAM(next as isize);
            unsafe { SHAppBarMessage(ABM_SETSTATE, &mut d) };
        }
    }

    fn show_all_trays() {
        for class in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
            let mut h = HWND::default();
            while let Ok(next) = unsafe { FindWindowExW(None, Some(h), class, PCWSTR::null()) } {
                if next.0.is_null() {
                    break;
                }
                let _ = unsafe { ShowWindow(next, SW_SHOWNA) };
                h = next;
            }
        }
    }

    /// Hides the primary tray and remembers its handle for the show hook. Returns false if there's no tray yet.
    fn hide_primary_tray() -> bool {
        let tray = primary_tray();
        if tray.0.is_null() {
            return false;
        }
        TRAY.store(tray.0 as isize, Ordering::SeqCst);
        if unsafe { IsWindowVisible(tray) }.as_bool() {
            let _ = unsafe { ShowWindow(tray, SW_HIDE) };
        }
        true
    }

    /// The user's original while a takeover is active. Poison-safe: a panic elsewhere must never stop a restore.
    fn original_guard() -> std::sync::MutexGuard<'static, Option<bool>> {
        ORIGINAL.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(s: Saved) -> std::io::Result<()> {
        let path = config_path();
        // Keep every other key when the file parses; start fresh when it's missing. (An unreadable file never
        // gets here at launch: apply() refuses to take over and backs it up first.)
        let mut cfg = match read_config(&path) {
            ConfigRead::Parsed(v) => v,
            _ => serde_json::json!({}),
        };
        write_saved(&mut cfg, s);
        save_config(&path, &cfg)
    }

    /// Takes over the taskbar. Call once at startup.
    pub fn apply() {
        let path = config_path();
        let read = read_config(&path);
        let known = known_from(&read);
        let LaunchPlan { restore_first, original } = match decide_launch(known, get_auto_hide()) {
            Launch::TakeOver(plan) => plan,
            Launch::NoTakeover => {
                let why = match &read {
                    ConfigRead::Unparseable(e) => format!("config.json is unreadable ({e})"),
                    _ => "config.json has malformed takeover keys".to_string(),
                };
                let backup = back_up_bad(&path).map(|p| p.display().to_string()).unwrap_or_else(|e| format!("backup failed: {e}"));
                show_all_trays(); // harmless, and brings back a tray a crashed run may have hidden
                log(&format!(
                    "WARNING: {why}; NOT taking over the taskbar (running as a plain dock). Copy kept: {backup}. Auto-hide left as is. \
                     Fix: run scripts\restore-taskbar.ps1 -AutoHide On|Off, then delete config.json."
                ));
                return;
            }
        };
        if let Some(orig) = restore_first {
            log(&format!("launch: previous run did not exit cleanly; restoring auto-hide={orig} and showing the tray first"));
            show_all_trays();
            set_auto_hide(orig);
            std::thread::sleep(Duration::from_millis(600));
            show_all_trays();
        }
        // Write-ahead, then touch the shell. If the original can't be saved, don't take over at all.
        if let Err(e) = save(Saved { original_auto_hide: original, active: true }) {
            log(&format!("ERROR: write-ahead save of {} failed ({e}); NOT taking over the taskbar (running as a plain dock)", path.display()));
            return;
        }
        *original_guard() = Some(original);
        set_auto_hide(true);
        let hidden = hide_primary_tray();
        log(&format!("takeover applied: original auto-hide={original}, auto-hide now={}, tray hidden={hidden}", get_auto_hide()));
        start_watcher();
    }

    /// Restores the original taskbar. Idempotent; safe from any exit path, including the panic hook.
    /// `takeoverActive` is cleared only once the shell reads back the user's setting with the tray visible.
    pub fn restore() {
        let Some(orig) = original_guard().take() else { return };
        RESTORING.store(true, Ordering::SeqCst);
        let hook = SHOW_HOOK.swap(0, Ordering::SeqCst);
        if hook != 0 {
            let _ = unsafe { UnhookWinEvent(HWINEVENTHOOK(hook as _)) };
        }
        show_all_trays();
        set_auto_hide(orig);
        // Explorer toggles the tray's visibility briefly after a state change (seen while testing the script).
        std::thread::sleep(Duration::from_millis(600));
        show_all_trays();
        let tray = primary_tray();
        let found = !tray.0.is_null();
        let visible = found && unsafe { IsWindowVisible(tray) }.as_bool();
        let now = get_auto_hide();
        if restore_verified(found, visible, now, orig) {
            match save(Saved { original_auto_hide: orig, active: false }) {
                Ok(()) => log(&format!("restored: auto-hide={now}, tray visible={visible}")),
                Err(e) => log(&format!("restored (auto-hide={now}, tray visible) but saving takeoverActive=false failed ({e}); next launch will restore again")),
            }
        } else {
            log(&format!(
                "restore NOT verified (tray found={found}, visible={visible}, auto-hide={now}, wanted {orig}); leaving takeoverActive=true so the next launch restores"
            ));
        }
    }

    fn arm_show_hook() {
        let tray = primary_tray();
        if tray.0.is_null() {
            return;
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(tray, Some(&mut pid)) };
        let old = SHOW_HOOK.swap(0, Ordering::SeqCst);
        if old != 0 {
            let _ = unsafe { UnhookWinEvent(HWINEVENTHOOK(old as _)) };
        }
        let hook = unsafe { SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, None, Some(on_show), pid, 0, WINEVENT_OUTOFCONTEXT) };
        SHOW_HOOK.store(hook.0 as isize, Ordering::SeqCst);
    }

    unsafe extern "system" fn on_show(_h: HWINEVENTHOOK, _e: u32, hwnd: HWND, id_object: i32, id_child: i32, _t: u32, _ms: u32) {
        if id_object != OBJID_WINDOW.0 || id_child != CHILDID_SELF as i32 || hwnd.0 as isize != TRAY.load(Ordering::SeqCst) {
            return;
        }
        if RESTORING.load(Ordering::SeqCst) || original_guard().is_none() {
            return;
        }
        let sec = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        if REHIDE_SECOND.swap(sec, Ordering::SeqCst) != sec {
            REHIDE_COUNT.store(0, Ordering::SeqCst);
        }
        if REHIDE_COUNT.fetch_add(1, Ordering::SeqCst) >= MAX_REHIDES_PER_SEC {
            return; // explorer is fighting us; don't ping-pong
        }
        let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
        log("explorer showed the tray; re-hid it");
    }

    unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        let created = TASKBAR_CREATED.load(Ordering::SeqCst);
        if created != 0 && msg == created {
            log(&format!("TaskbarCreated received (explorer restarted); tray found={}", !primary_tray().0.is_null()));
            if original_guard().is_some() {
                TICKS_LEFT.store(REHIDE_TICKS, Ordering::SeqCst);
                unsafe { SetTimer(Some(hwnd), REHIDE_TIMER, 500, None) };
                rehide_tick();
            }
            return LRESULT(0);
        }
        match msg {
            WM_TIMER if wp.0 == REHIDE_TIMER => {
                rehide_tick();
                if TICKS_LEFT.fetch_sub(1, Ordering::SeqCst) <= 1 {
                    let _ = unsafe { KillTimer(Some(hwnd), REHIDE_TIMER) };
                    log(&format!("after TaskbarCreated: auto-hide={}, tray visible={}", get_auto_hide(), unsafe { IsWindowVisible(primary_tray()) }.as_bool()));
                }
                LRESULT(0)
            }
            WM_QUERYENDSESSION => LRESULT(1),
            WM_ENDSESSION => {
                if wp.0 != 0 {
                    log("end session: restoring");
                    restore();
                }
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
    }

    /// The new explorer's tray may not exist (or may re-show itself) for a moment after TaskbarCreated.
    fn rehide_tick() {
        if RESTORING.load(Ordering::SeqCst) || original_guard().is_none() {
            return;
        }
        set_auto_hide(true);
        let tray = primary_tray();
        if !tray.0.is_null() && tray.0 as isize != TRAY.load(Ordering::SeqCst) {
            arm_show_hook(); // new explorer process
        }
        hide_primary_tray();
    }

    /// A hidden top-level window (message-only windows don't get the TaskbarCreated broadcast or
    /// end-session messages) plus the tray show hook, on their own thread with a message loop.
    fn start_watcher() {
        if WATCHER_STARTED.swap(true, Ordering::SeqCst) {
            return;
        }
        std::thread::Builder::new()
            .name("driftbar-taskbar".into())
            .spawn(|| unsafe {
                TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::SeqCst);
                let hinst = GetModuleHandleW(None).unwrap_or_default();
                let class = w!("DriftbarTaskbarWatcher");
                let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: hinst.into(), lpszClassName: class, ..Default::default() };
                RegisterClassW(&wc);
                if let Err(e) = CreateWindowExW(WINDOW_EX_STYLE(0), class, w!("Driftbar taskbar watcher"), WS_POPUP, 0, 0, 0, 0, None, None, Some(hinst.into()), None) {
                    log(&format!("ERROR creating watcher window: {e}"));
                }
                arm_show_hook();
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            })
            .expect("spawn taskbar watcher");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn take_over(restore_first: Option<bool>, original: bool) -> Launch {
        Launch::TakeOver(LaunchPlan { restore_first, original })
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("driftbar-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn first_launch_saves_current_state_as_original() {
        assert_eq!(decide_launch(Known::Fresh, false), take_over(None, false));
        assert_eq!(decide_launch(Known::Fresh, true), take_over(None, true));
    }

    #[test]
    fn clean_previous_exit_reads_current_state_again() {
        let saved = Saved { original_auto_hide: false, active: false };
        assert_eq!(decide_launch(Known::Saved(saved), true), take_over(None, true));
    }

    #[test]
    fn crash_restores_saved_original_and_never_overwrites_it() {
        // Driftbar had set auto-hide on; the user's real setting was off.
        let saved = Saved { original_auto_hide: false, active: true };
        assert_eq!(decide_launch(Known::Saved(saved), true), take_over(Some(false), false));
    }

    #[test]
    fn unknown_config_never_takes_over() {
        assert_eq!(decide_launch(Known::Unknown, true), Launch::NoTakeover);
        assert_eq!(decide_launch(Known::Unknown, false), Launch::NoTakeover);
    }

    #[test]
    fn malformed_takeover_keys_are_unknown_not_fresh() {
        assert_eq!(read_saved(&json!({})), Known::Fresh);
        assert_eq!(read_saved(&json!({ "hotkey": "Alt+Space" })), Known::Fresh);
        assert_eq!(read_saved(&json!({ "originalTaskbarAutoHide": true })), Known::Saved(Saved { original_auto_hide: true, active: false }));
        assert_eq!(read_saved(&json!({ "originalTaskbarAutoHide": "yes" })), Known::Unknown);
        assert_eq!(read_saved(&json!({ "takeoverActive": true })), Known::Unknown);
        assert_eq!(read_saved(&json!({ "originalTaskbarAutoHide": false, "takeoverActive": 1 })), Known::Unknown);
    }

    #[test]
    fn missing_is_fresh_but_empty_or_corrupt_is_unknown() {
        let dir = temp_dir("read");
        let p = dir.join("config.json");
        assert_eq!(read_config(&p), ConfigRead::Missing);
        assert_eq!(known_from(&read_config(&p)), Known::Fresh);
        for bad in ["", "   ", "{\"originalTaskbarAutoHide\": tr", "[1,2]", "\u{feff}"] {
            std::fs::write(&p, bad).unwrap();
            assert!(matches!(read_config(&p), ConfigRead::Unparseable(_)), "should be unparseable: {bad:?}");
            assert_eq!(known_from(&read_config(&p)), Known::Unknown);
        }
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
    fn restore_is_only_marked_done_when_the_shell_reads_back() {
        assert!(restore_verified(true, true, true, true));
        assert!(restore_verified(true, true, false, false));
        assert!(!restore_verified(false, false, true, true), "no Shell_TrayWnd (explorer down / sign-out)");
        assert!(!restore_verified(true, false, true, true), "tray still hidden");
        assert!(!restore_verified(true, true, true, false), "auto-hide didn't go back");
    }

    #[test]
    fn config_round_trip_keeps_other_keys() {
        let dir = temp_dir("rt");
        let path = dir.join("config.json");
        // PowerShell 5.1 style: BOM plus an unrelated key.
        std::fs::write(&path, "\u{feff}{\"version\":1,\"hotkey\":\"Alt+Space\"}").unwrap();

        let ConfigRead::Parsed(mut cfg) = read_config(&path) else { panic!("should parse") };
        assert_eq!(read_saved(&cfg), Known::Fresh);
        write_saved(&mut cfg, Saved { original_auto_hide: true, active: true });
        save_config(&path, &cfg).unwrap();

        let ConfigRead::Parsed(back) = read_config(&path) else { panic!("should parse") };
        assert_eq!(read_saved(&back), Known::Saved(Saved { original_auto_hide: true, active: true }));
        assert_eq!(back["hotkey"], "Alt+Space");
        assert!(!path.with_extension("json.tmp").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
