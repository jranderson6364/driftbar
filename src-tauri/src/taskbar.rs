//! Taskbar takeover (SPEC #11, DECISIONS #4): set auto-hide and hide the primary `Shell_TrayWnd` while
//! Driftbar runs; restore both on every exit path; on the next launch after a crash, restore the saved
//! original first. Explorer is never killed.
//!
//! Write-ahead: `originalTaskbarAutoHide` and `takeoverActive: true` are saved to config.json *before*
//! anything is touched, and the original is never overwritten while `takeoverActive` is still true.
//! `scripts/restore-taskbar.ps1` reads the same two keys.

use serde_json::{Value, json};

// The config file lives in config.rs now (one process-wide lock). Re-exported so `taskbar::log` keeps working.
#[cfg(test)]
pub use crate::config::{read_config, save_config};
pub use crate::config::{ConfigRead, log};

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

/// Sets the two takeover keys on an in-memory config, keeping every other key (tests; the app uses `saved_entries`).
#[cfg(test)]
pub fn write_saved(config: &mut Value, s: Saved) {
    if !config.is_object() {
        *config = json!({});
    }
    let obj = config.as_object_mut().expect("object");
    obj.entry("version").or_insert(json!(1));
    obj.insert(KEY_ORIGINAL.into(), json!(s.original_auto_hide));
    obj.insert(KEY_ACTIVE.into(), json!(s.active));
}

/// What the takeover knows from a config read.
pub fn known_from(read: &ConfigRead) -> Known {
    match read {
        ConfigRead::Missing => Known::Fresh,
        ConfigRead::Parsed(v) => read_saved(v),
        ConfigRead::Unparseable(_) => Known::Unknown,
    }
}

/// The two takeover keys, written together in one atomic config write.
pub fn saved_entries(s: Saved) -> [(&'static str, Value); 2] {
    [(KEY_ORIGINAL, json!(s.original_auto_hide)), (KEY_ACTIVE, json!(s.active))]
}

/// `DRIFTBAR_NO_TAKEOVER=1` (or `true`/`yes`): run as a plain dock and never touch the taskbar, not even
/// the crash-recovery restore. Builders test with it so Jason's real taskbar is never taken over.
pub fn takeover_disabled(env: Option<&str>) -> bool {
    matches!(env.map(|v| v.trim().to_ascii_lowercase()).as_deref(), Some("1" | "true" | "yes"))
}

pub fn takeover_disabled_by_env() -> bool {
    takeover_disabled(std::env::var("DRIFTBAR_NO_TAKEOVER").ok().as_deref())
}

// --- Dock readiness deadline (T07, DECISIONS #26) ---------------------------------------------------------------
// The takeover happens in setup(), before the page has run. If the page fails (layoutDock, getGlass, getDockMode...)
// or never reports in, the user would have neither a taskbar nor a dock. So the backend gives the dock a deadline
// from launch: a startup error before ready, or no ready by the deadline, restores the taskbar and aborts the
// takeover for this session. Driftbar keeps running as a plain dock if the page can still show it.

/// How long the dock has to report ready after launch (SPEC #12: the dock is visible ≤ 5 s after the desktop).
pub const READY_DEADLINE: std::time::Duration = std::time::Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Startup {
    /// Launched; the page hasn't reported yet.
    Waiting,
    /// The page reported ready in time: the takeover stands.
    Ready,
    /// The taskbar was restored (startup error or deadline). Stays so: no re-takeover this session.
    Restored,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupEvent {
    /// The page finished its startup sequence (or showed the dock).
    Ready,
    /// The page reported a startup error.
    Error,
    /// The readiness deadline passed.
    Deadline,
}

/// The pure decision: the next state, and whether to restore the taskbar now.
pub fn startup_step(state: Startup, event: StartupEvent) -> (Startup, bool) {
    match (state, event) {
        (Startup::Waiting, StartupEvent::Ready) => (Startup::Ready, false),
        (Startup::Waiting, StartupEvent::Error | StartupEvent::Deadline) => (Startup::Restored, true),
        // Once ready, a late error or the deadline changes nothing (the dock is up); once restored, nothing re-takes.
        (s, _) => (s, false),
    }
}

/// Restoring the taskbar, behind a trait so the guard is tested with a fake (never Jason's real taskbar).
pub trait Takeover {
    fn restore(&self, why: &str);
}

/// The real one: logs why and runs [`restore`] (which, under `DRIFTBAR_NO_TAKEOVER=1`, only logs that it skipped).
pub struct SystemTakeover;

impl Takeover for SystemTakeover {
    fn restore(&self, why: &str) {
        log(&format!("startup: {why}; aborting the taskbar takeover for this session (restoring the taskbar; running as a plain dock)"));
        #[cfg(windows)]
        restore();
    }
}

/// The readiness state behind one lock, so the deadline and a ready report can't both win.
pub struct StartupGuard<T: Takeover> {
    state: std::sync::Mutex<Startup>,
    takeover: T,
}

impl<T: Takeover> StartupGuard<T> {
    pub fn new(takeover: T) -> Self {
        StartupGuard { state: std::sync::Mutex::new(Startup::Waiting), takeover }
    }

    /// Applies an event; restores (on the caller's thread, after the decision) when the step says so.
    pub fn on(&self, event: StartupEvent, why: &str) -> Startup {
        let (next, restore) = {
            let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let (next, restore) = startup_step(*s, event);
            *s = next;
            (next, restore)
        };
        if restore {
            self.takeover.restore(why);
        }
        next
    }
}

// --- Re-entrant restore (T07 review) ------------------------------------------------------------------------------
// A restore takes the saved original, then works for up to ~3 s (a 600 ms settle, a config save with a 2 s lock wait).
// Another restore arriving meanwhile (the exit path while the deadline thread restores) must not see "nothing to do"
// and let the process exit mid-restore: it waits, bounded, for the one in flight.

/// The longest a second restore waits for the one in flight.
pub const RESTORE_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreOutcome {
    /// This call did the restore.
    Done,
    /// Nothing was taken over (or it was already restored).
    Nothing,
    /// Another restore was in flight; this call waited until it finished.
    Waited,
    /// Another restore was in flight and didn't finish within the wait.
    TimedOut,
}

/// One restore at a time; later callers wait for it (bounded) instead of returning early.
pub struct RestoreGate {
    in_flight: std::sync::Mutex<bool>,
    done: std::sync::Condvar,
}

impl RestoreGate {
    pub const fn new() -> Self {
        RestoreGate { in_flight: std::sync::Mutex::new(false), done: std::sync::Condvar::new() }
    }

    /// `take` runs under the gate's lock (so a concurrent caller sees the restore as in flight before the original is
    /// gone); `work` runs outside it. Poison-safe: a panic elsewhere must never stop a restore.
    pub fn run<T>(&self, take: impl FnOnce() -> Option<T>, work: impl FnOnce(T), wait: std::time::Duration) -> RestoreOutcome {
        let mut busy = self.in_flight.lock().unwrap_or_else(|e| e.into_inner());
        if *busy {
            let (guard, timeout) = self.done.wait_timeout_while(busy, wait, |b| *b).unwrap_or_else(|e| e.into_inner());
            drop(guard);
            return if timeout.timed_out() { RestoreOutcome::TimedOut } else { RestoreOutcome::Waited };
        }
        let Some(t) = take() else { return RestoreOutcome::Nothing };
        *busy = true;
        drop(busy);
        // Clear the flag even if `work` panics, so waiters are released.
        struct Clear<'a>(&'a RestoreGate);
        impl Drop for Clear<'_> {
            fn drop(&mut self) {
                *self.0.in_flight.lock().unwrap_or_else(|e| e.into_inner()) = false;
                self.0.done.notify_all();
            }
        }
        let _clear = Clear(self);
        work(t);
        RestoreOutcome::Done
    }
}

impl Default for RestoreGate {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(windows)]
pub use win::{apply, restore};

#[cfg(windows)]
mod win {
    use super::{
        ConfigRead, Launch, LaunchPlan, RESTORE_WAIT, RestoreGate, RestoreOutcome, Saved, decide_launch, known_from, log, restore_verified, saved_entries,
        takeover_disabled_by_env,
    };
    use crate::config;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};
    use std::time::Duration;
    use win32::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use win32::Win32::System::LibraryLoader::GetModuleHandleW;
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

    /// Writes the two takeover keys in one atomic save, keeping every other key (config.rs). An unreadable file
    /// is never overwritten (config.rs keeps a .bad copy and fails); apply() already refuses to take over then.
    fn save(s: Saved) -> std::io::Result<()> {
        config::set_many(&saved_entries(s))
    }

    /// The restore path's save: bounded wait on the config lock, because the panic hook can run while the
    /// panicking thread holds it. Failing is safe: takeoverActive stays true and the next launch restores.
    fn save_on_exit(s: Saved) -> std::io::Result<()> {
        config::try_set_many(&saved_entries(s), Duration::from_secs(2))
    }

    /// Takes over the taskbar. Call once at startup.
    pub fn apply() {
        if takeover_disabled_by_env() {
            log("DRIFTBAR_NO_TAKEOVER=1: taskbar takeover skipped (no crash-recovery restore either; the taskbar is untouched)");
            return;
        }
        let path = config::config_path();
        let read = config::read();
        let known = known_from(&read);
        let LaunchPlan { restore_first, original } = match decide_launch(known, get_auto_hide()) {
            Launch::TakeOver(plan) => plan,
            Launch::NoTakeover => {
                let why = match &read {
                    ConfigRead::Unparseable(e) => format!("config.json is unreadable ({e})"),
                    _ => "config.json has malformed takeover keys".to_string(),
                };
                let backup = config::back_up_bad(&path).map(|p| p.display().to_string()).unwrap_or_else(|e| format!("backup failed: {e}"));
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
        // Re-entrant: a second caller (the exit path while the deadline thread restores) waits for the first.
        match GATE.run(|| original_guard().take(), restore_original, RESTORE_WAIT) {
            RestoreOutcome::Nothing if takeover_disabled_by_env() => log("DRIFTBAR_NO_TAKEOVER=1: restore skipped (nothing was taken over)"),
            RestoreOutcome::Waited => log("restore: waited for the restore already in progress"),
            RestoreOutcome::TimedOut => log(&format!("restore: the restore in progress didn't finish within {} s; exiting anyway (takeoverActive stays true unless it finishes)", RESTORE_WAIT.as_secs())),
            _ => {}
        }
    }

    static GATE: RestoreGate = RestoreGate::new();

    fn restore_original(orig: bool) {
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
            match save_on_exit(Saved { original_auto_hide: orig, active: false }) {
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

    use crate::config::tests::temp_dir;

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

    #[test]
    fn no_takeover_switch() {
        for on in ["1", "true", "TRUE", " yes "] {
            assert!(takeover_disabled(Some(on)), "{on:?} should disable the takeover");
        }
        for off in [None, Some(""), Some("0"), Some("false"), Some("no")] {
            assert!(!takeover_disabled(off), "{off:?} should keep the takeover");
        }
    }

    // --- T07: readiness deadline ---

    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Default)]
    struct FakeTakeover {
        restores: AtomicUsize,
    }

    impl Takeover for &FakeTakeover {
        fn restore(&self, _why: &str) {
            self.restores.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn an_error_before_ready_restores() {
        let fake = FakeTakeover::default();
        let g = StartupGuard::new(&fake);
        assert_eq!(g.on(StartupEvent::Error, "layout failed"), Startup::Restored);
        assert_eq!(fake.restores.load(Ordering::SeqCst), 1);
        assert_eq!(g.on(StartupEvent::Deadline, "deadline"), Startup::Restored);
        assert_eq!(fake.restores.load(Ordering::SeqCst), 1, "restored once only");
    }

    #[test]
    fn no_ready_by_the_deadline_restores() {
        let fake = FakeTakeover::default();
        let g = StartupGuard::new(&fake);
        assert_eq!(g.on(StartupEvent::Deadline, "deadline"), Startup::Restored);
        assert_eq!(fake.restores.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn ready_late_but_before_the_deadline_keeps_the_takeover() {
        let fake = FakeTakeover::default();
        let g = StartupGuard::new(&fake);
        assert_eq!(g.on(StartupEvent::Ready, ""), Startup::Ready);
        assert_eq!(g.on(StartupEvent::Deadline, "deadline"), Startup::Ready);
        assert_eq!(g.on(StartupEvent::Error, "late error"), Startup::Ready);
        assert_eq!(g.on(StartupEvent::Ready, ""), Startup::Ready, "dock_ready fires again on every unhide");
        assert_eq!(fake.restores.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn ready_after_a_restore_stays_restored() {
        let fake = FakeTakeover::default();
        let g = StartupGuard::new(&fake);
        g.on(StartupEvent::Deadline, "deadline");
        assert_eq!(g.on(StartupEvent::Ready, ""), Startup::Restored, "no re-takeover");
        assert_eq!(fake.restores.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_deadline_and_ready_racing_decide_exactly_once() {
        for _ in 0..200 {
            let fake = FakeTakeover::default();
            let g = StartupGuard::new(&fake);
            let (a, b) = std::thread::scope(|s| {
                let a = s.spawn(|| g.on(StartupEvent::Ready, ""));
                let b = s.spawn(|| g.on(StartupEvent::Deadline, "deadline"));
                (a.join().unwrap(), b.join().unwrap())
            });
            let restores = fake.restores.load(Ordering::SeqCst);
            // Either ready won (no restore, both see Ready) or the deadline won (one restore, both see Restored).
            assert!((a, b, restores) == (Startup::Ready, Startup::Ready, 0) || (a, b, restores) == (Startup::Restored, Startup::Restored, 1), "{a:?} {b:?} {restores}");
        }
    }

    // --- T07 review: re-entrant restore (a fake restore: the saved original is a local Mutex) ---

    use std::sync::Mutex;
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};

    #[test]
    fn a_second_restore_waits_for_the_one_in_flight() {
        let gate = RestoreGate::new();
        let original = Mutex::new(Some(false));
        let finished = AtomicBool::new(false);
        let started = AtomicBool::new(false);
        std::thread::scope(|s| {
            let first = s.spawn(|| {
                gate.run(
                    || original.lock().unwrap().take(),
                    |_| {
                        started.store(true, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(400)); // the 600 ms settle + save, shortened
                        finished.store(true, Ordering::SeqCst);
                    },
                    RESTORE_WAIT,
                )
            });
            while !started.load(Ordering::SeqCst) {
                std::thread::yield_now();
            }
            // The exit path: the original is already taken, but it must not return before the restore is done.
            let second = gate.run(|| original.lock().unwrap().take(), |_| panic!("restored twice"), RESTORE_WAIT);
            assert_eq!(second, RestoreOutcome::Waited);
            assert!(finished.load(Ordering::SeqCst), "returned while the first restore was still running");
            assert_eq!(first.join().unwrap(), RestoreOutcome::Done);
        });
        // Afterwards: nothing left to restore, no wait.
        assert_eq!(gate.run(|| original.lock().unwrap().take(), |_| panic!("restored twice"), RESTORE_WAIT), RestoreOutcome::Nothing);
    }

    #[test]
    fn the_wait_is_bounded() {
        let gate = RestoreGate::new();
        let started = AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                gate.run(
                    || Some(true),
                    |_| {
                        started.store(true, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(600));
                    },
                    RESTORE_WAIT,
                )
            });
            while !started.load(Ordering::SeqCst) {
                std::thread::yield_now();
            }
            let t = Instant::now();
            assert_eq!(gate.run(|| Some(true), |_| panic!("restored twice"), Duration::from_millis(100)), RestoreOutcome::TimedOut);
            assert!(t.elapsed() < Duration::from_millis(500));
        });
    }

    #[test]
    fn a_panicking_restore_still_releases_waiters() {
        let gate = RestoreGate::new();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| gate.run(|| Some(()), |_| panic!("boom"), RESTORE_WAIT)));
        assert!(r.is_err());
        // Not stuck "in flight": the next call runs (and finds work) instead of waiting out the timeout.
        let t = Instant::now();
        assert_eq!(gate.run(|| Some(()), |_| {}, RESTORE_WAIT), RestoreOutcome::Done);
        assert!(t.elapsed() < Duration::from_millis(500));
    }

    #[test]
    fn nothing_taken_over_returns_at_once() {
        let gate = RestoreGate::new();
        assert_eq!(gate.run(|| None::<bool>, |_| panic!("nothing to restore"), RESTORE_WAIT), RestoreOutcome::Nothing);
    }

    #[test]
    fn startup_step_table() {
        use StartupEvent::*;
        assert_eq!(startup_step(Startup::Waiting, Ready), (Startup::Ready, false));
        assert_eq!(startup_step(Startup::Waiting, Error), (Startup::Restored, true));
        assert_eq!(startup_step(Startup::Waiting, Deadline), (Startup::Restored, true));
        for e in [Ready, Error, Deadline] {
            assert_eq!(startup_step(Startup::Ready, e), (Startup::Ready, false));
            assert_eq!(startup_step(Startup::Restored, e), (Startup::Restored, false));
        }
    }

    #[test]
    fn takeover_keys_are_written_together_and_read_back() {
        let dir = temp_dir("entries");
        let path = dir.join("config.json");
        std::fs::write(&path, "{\"version\":1,\"pins\":[]}").unwrap();
        let s = Saved { original_auto_hide: true, active: true };
        let ConfigRead::Parsed(mut cfg) = read_config(&path) else { panic!("should parse") };
        for (k, v) in saved_entries(s) {
            cfg[k] = v;
        }
        save_config(&path, &cfg).unwrap();
        let ConfigRead::Parsed(back) = read_config(&path) else { panic!("should parse") };
        assert_eq!(read_saved(&back), Known::Saved(s));
        assert_eq!(back["pins"], json!([]));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
