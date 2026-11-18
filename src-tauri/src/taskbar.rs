//! Taskbar takeover (SPEC #11, DECISIONS #4, #28): set auto-hide and hide the primary `Shell_TrayWnd` and every
//! secondary-monitor `Shell_SecondaryTrayWnd` while Driftbar runs; restore both on every exit path; on the next launch after a crash, restore the saved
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
// A restore takes the saved original, then works for up to ~3.1 s (a 600 ms settle, up to 2 × 250 ms retries when a
// tray is still hidden (T08), a config save with a 2 s lock wait). Another restore arriving meanwhile (the exit path
// while the deadline thread restores) must not see "nothing to do" and let the process exit mid-restore: it waits,
// bounded, for the one in flight.

/// The longest a second restore waits for the one in flight (covers the worst case above).
pub const RESTORE_WAIT: std::time::Duration = std::time::Duration::from_secs(4);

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

// --- Every taskbar, not only the primary (T08, DECISIONS #28) ------------------------------------------------------
// Explorer draws one `Shell_TrayWnd` (primary monitor) plus one `Shell_SecondaryTrayWnd` per other monitor when
// "Show my taskbar on all displays" is on (none when it's off: that's normal, not an error). The takeover hides all of
// them, re-hides any explorer shows again (including a new one for a monitor plugged in), and a restore only counts
// once all of them are visible again. The decisions are pure and run against a [`TrayShell`]; the real shell is the
// Win32 one in `mod win`, the tests use a fake (never Jason's real taskbar).

pub const PRIMARY_TRAY_CLASS: &str = "Shell_TrayWnd";
pub const SECONDARY_TRAY_CLASS: &str = "Shell_SecondaryTrayWnd";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayKind {
    Primary,
    Secondary,
}

/// Which taskbar a window class is, if any, straight from `GetClassNameW`'s UTF-16 buffer (no allocation per event).
/// Exact and case-sensitive: these are explorer's registered class names.
pub fn tray_kind_wide(class: &[u16]) -> Option<TrayKind> {
    if class.iter().copied().eq(PRIMARY_TRAY_CLASS.encode_utf16()) {
        Some(TrayKind::Primary)
    } else if class.iter().copied().eq(SECONDARY_TRAY_CLASS.encode_utf16()) {
        Some(TrayKind::Secondary)
    } else {
        None
    }
}

/// Re-hides allowed per second **per kind** (the primary has its own budget, so explorer re-showing a secondary over
/// and over can't starve it). Past the budget a show is skipped (never ping-pong) and a sweep runs once that second
/// is over, so nothing stays visible.
pub const MAX_REHIDES_PER_SEC: u32 = 20;

/// The one-shot timer that ends a second of re-hides: it logs the summary and, if anything was skipped, sweeps.
/// It's armed on the first show of a second, so it always fires after that second is over.
pub const REHIDE_SUMMARY_DELAY_MS: u32 = 1100;

/// One second of re-hides, for the single summary log line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RehideSummary {
    pub second: u64,
    pub rehid: [u32; 2],
    pub skipped: [u32; 2],
}

impl RehideSummary {
    pub fn line(&self) -> String {
        format!(
            "re-hid taskbars: primary {}, secondary {}; skipped primary {}, secondary {} (budget {MAX_REHIDES_PER_SEC}/s each{})",
            self.rehid[0],
            self.rehid[1],
            self.skipped[0],
            self.skipped[1],
            if self.skipped != [0, 0] { "; sweeping once the second is over" } else { "" }
        )
    }
    fn is_empty(&self) -> bool {
        self.rehid == [0, 0] && self.skipped == [0, 0]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShowDecision {
    /// Hide this window again now.
    pub rehide: bool,
    /// (Re)arm the one-shot summary timer: this is the first show of a new second.
    pub arm_timer: bool,
    /// The previous second's summary, to log now (it rolled over before its timer fired).
    pub summary: Option<RehideSummary>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimerDecision {
    pub summary: Option<RehideSummary>,
    /// Something was skipped since the last sweep: hide every tray now.
    pub sweep: bool,
}

/// Per-second, per-kind re-hide budget. Pure: the caller passes the current second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RehideBudget {
    cur: RehideSummary,
    sweep_pending: bool,
}

const fn kind_index(kind: TrayKind) -> usize {
    match kind {
        TrayKind::Primary => 0,
        TrayKind::Secondary => 1,
    }
}

impl RehideBudget {
    pub const fn new() -> Self {
        RehideBudget { cur: RehideSummary { second: 0, rehid: [0, 0], skipped: [0, 0] }, sweep_pending: false }
    }

    /// A taskbar of `kind` was shown while taken over (and not restoring), during second `now`.
    pub fn on_show(&mut self, kind: TrayKind, now: u64) -> ShowDecision {
        let mut d = ShowDecision { rehide: false, arm_timer: false, summary: None };
        if now != self.cur.second {
            if !self.cur.is_empty() {
                d.summary = Some(self.cur);
            }
            self.cur = RehideSummary { second: now, ..Default::default() };
            d.arm_timer = true;
        }
        let k = kind_index(kind);
        if self.cur.rehid[k] < MAX_REHIDES_PER_SEC {
            self.cur.rehid[k] += 1;
            d.rehide = true;
        } else {
            self.cur.skipped[k] += 1;
            self.sweep_pending = true;
        }
        d
    }

    /// The summary timer fired (always after the second it was armed in): flush the summary, sweep if anything was
    /// skipped. Counting starts fresh with the next show.
    pub fn on_timer(&mut self) -> TimerDecision {
        let summary = (!self.cur.is_empty()).then_some(self.cur);
        self.cur = RehideSummary { second: self.cur.second, ..Default::default() };
        let sweep = std::mem::take(&mut self.sweep_pending);
        TimerDecision { summary, sweep }
    }
}

/// The taskbar windows the shell has right now, behind a trait so hide/restore decisions are tested with a fake.
pub trait TrayShell {
    type Handle: Copy;
    /// Every taskbar window: the primary (if explorer has one) and each secondary.
    fn trays(&self) -> Vec<(TrayKind, Self::Handle)>;
    fn is_visible(&self, h: Self::Handle) -> bool;
    fn show(&self, h: Self::Handle);
    fn hide(&self, h: Self::Handle);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HideReport {
    /// A primary `Shell_TrayWnd` exists (and is now hidden). False while explorer has no tray yet.
    pub primary: bool,
    /// Secondary taskbars found (and now hidden). 0 when "Show my taskbar on all displays" is off.
    pub secondaries: usize,
    /// How many of them were visible and got hidden by this call.
    pub newly_hidden: usize,
}

/// Hides every taskbar window. Never fails: no tray at all is reported, not an error.
pub fn hide_trays<S: TrayShell>(shell: &S) -> HideReport {
    let mut r = HideReport::default();
    for (kind, h) in shell.trays() {
        match kind {
            TrayKind::Primary => r.primary = true,
            TrayKind::Secondary => r.secondaries += 1,
        }
        if shell.is_visible(h) {
            shell.hide(h);
            r.newly_hidden += 1;
        }
    }
    r
}

/// Shows every taskbar window (restore and crash recovery). Returns how many there were.
pub fn show_trays<S: TrayShell>(shell: &S) -> usize {
    let trays = shell.trays();
    for &(_, h) in &trays {
        shell.show(h);
    }
    trays.len()
}

/// What a restore reads back from the shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrayCheck {
    pub primary_found: bool,
    pub primary_visible: bool,
    pub secondaries: usize,
    pub secondaries_hidden: usize,
}

pub fn check_trays<S: TrayShell>(shell: &S) -> TrayCheck {
    let mut c = TrayCheck { primary_found: false, primary_visible: false, secondaries: 0, secondaries_hidden: 0 };
    for (kind, h) in shell.trays() {
        let visible = shell.is_visible(h);
        match kind {
            TrayKind::Primary => {
                c.primary_found = true;
                c.primary_visible |= visible;
            }
            TrayKind::Secondary => {
                c.secondaries += 1;
                if !visible {
                    c.secondaries_hidden += 1;
                }
            }
        }
    }
    c
}

/// The takeover may only be marked finished once the shell really shows the user's setting again: the primary tray
/// exists and is visible, **no secondary tray is still hidden**, and auto-hide reads back as the original.
/// With no tray window (explorer down, signing out), leave `takeoverActive: true` for the next launch.
pub fn restore_verified(c: TrayCheck, auto_hide_now: bool, original: bool) -> bool {
    c.primary_found && c.primary_visible && c.secondaries_hidden == 0 && auto_hide_now == original
}

/// Extra show-and-check rounds after the first check fails (explorer can re-hide a tray for a moment after a state
/// change), and the pause before each. Bounded: the panic hook and end-session run this path.
pub const RESTORE_RETRIES: u32 = 2;
pub const RESTORE_RETRY_PAUSE: std::time::Duration = std::time::Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreStep {
    /// Verified: save `takeoverActive: false`.
    Done,
    /// Not yet: pause, re-apply the original auto-hide if it reads back wrong, show the trays again, check again.
    Retry { reapply_auto_hide: bool },
    /// Still not verified after every retry: keep `takeoverActive: true` so the next launch restores.
    GiveUp,
}

/// After check number `attempt` (0 = the first check, after the settle) read back `c` and `auto_hide_now`.
pub fn restore_step(c: TrayCheck, auto_hide_now: bool, original: bool, attempt: u32) -> RestoreStep {
    if restore_verified(c, auto_hide_now, original) {
        RestoreStep::Done
    } else if attempt < RESTORE_RETRIES {
        RestoreStep::Retry { reapply_auto_hide: auto_hide_now != original }
    } else {
        RestoreStep::GiveUp
    }
}

#[cfg(windows)]
pub use win::{apply, restore};

#[cfg(windows)]
mod win {
    use super::{
        ConfigRead, HideReport, Launch, LaunchPlan, REHIDE_SUMMARY_DELAY_MS, RESTORE_RETRY_PAUSE, RESTORE_WAIT, RehideBudget, RestoreGate, RestoreOutcome,
        RestoreStep, Saved, TrayKind, TrayShell, check_trays, decide_launch, hide_trays, known_from, log, restore_step, saved_entries, show_trays,
        takeover_disabled_by_env, tray_kind_wide,
    };
    use crate::config;
    use std::sync::{Mutex, MutexGuard};
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
    use std::time::Duration;
    use win32::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use win32::Win32::System::LibraryLoader::GetModuleHandleW;
    use win32::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
    use win32::Win32::UI::Shell::{ABM_GETSTATE, ABM_SETSTATE, APPBARDATA, SHAppBarMessage};
    use win32::Win32::UI::WindowsAndMessaging::{
        CHILDID_SELF, CreateWindowExW, DefWindowProcW, DispatchMessageW, EVENT_OBJECT_SHOW, FindWindowExW, FindWindowW, GetClassNameW, GetMessageW,
        GetWindowThreadProcessId, IsWindowVisible, KillTimer, MSG, OBJID_WINDOW, RegisterClassW, RegisterWindowMessageW, SW_HIDE,
        SW_SHOWNA, SetTimer, ShowWindow, TranslateMessage, WINDOW_EX_STYLE, WINEVENT_OUTOFCONTEXT, WM_DISPLAYCHANGE, WM_ENDSESSION,
        WM_QUERYENDSESSION, WM_TIMER, WNDCLASSW, WS_POPUP,
    };
    use win32::core::{PCWSTR, w};

    const ABS_AUTOHIDE: u32 = 0x1;
    const REHIDE_TIMER: usize = 1;
    const REHIDE_TICKS: u32 = 12; // 12 × 500 ms after TaskbarCreated or a display change
    const SUMMARY_TIMER: usize = 2; // one-shot: end of a second of re-hides (summary log + sweep)

    /// The user's original auto-hide while a takeover is active; None when not taken over.
    static ORIGINAL: Mutex<Option<bool>> = Mutex::new(None);
    static RESTORING: AtomicBool = AtomicBool::new(false);
    /// The primary tray last seen: a different handle means a new explorer process (re-arm the show hook).
    static TRAY: AtomicIsize = AtomicIsize::new(0);
    static SHOW_HOOK: AtomicIsize = AtomicIsize::new(0);
    static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
    static TICKS_LEFT: AtomicU32 = AtomicU32::new(0);
    static BUDGET: Mutex<RehideBudget> = Mutex::new(RehideBudget::new());
    static WATCHER_STARTED: AtomicBool = AtomicBool::new(false);
    /// The watcher window (owns the burst and summary timers), once created.
    static WATCHER: AtomicIsize = AtomicIsize::new(0);

    /// Every takeover-side shell write (a re-hide on show, a burst tick, the sweep) runs under this lock and re-checks
    /// "taken over and not restoring" inside it. The restore flips RESTORING under the same lock before its first
    /// write, so a tick can never land between the restore's writes and undo `set_auto_hide(orig)` (T08 review).
    static SHELL_WRITE: Mutex<()> = Mutex::new(());

    thread_local! {
        /// This thread already holds SHELL_WRITE. ShowWindow on explorer's windows can dispatch incoming sent messages
        /// and out-of-context WinEvent callbacks (on_show, WM_ENDSESSION → restore) on this same thread while we wait;
        /// those run inside the held lock instead of deadlocking on it.
        static HOLDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// Runs `f` under the takeover-write lock (re-entrant on the same thread).
    fn with_shell_write<T>(f: impl FnOnce() -> T) -> T {
        if HOLDING.with(|h| h.get()) {
            return f();
        }
        let _g: MutexGuard<'static, ()> = SHELL_WRITE.lock().unwrap_or_else(|e| e.into_inner());
        struct Release;
        impl Drop for Release {
            fn drop(&mut self) {
                HOLDING.with(|h| h.set(false));
            }
        }
        HOLDING.with(|h| h.set(true));
        let _r = Release;
        f()
    }

    /// Takeover writes are allowed: taken over and no restore started. Call with `shell_write()` held.
    fn may_write() -> bool {
        !RESTORING.load(Ordering::SeqCst) && original_guard().is_some()
    }

    fn now_second() -> u64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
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

    /// The real taskbars: every top-level window of either tray class.
    struct Win32Shell;

    impl TrayShell for Win32Shell {
        type Handle = HWND;
        fn trays(&self) -> Vec<(TrayKind, HWND)> {
            let mut out = Vec::new();
            for (kind, class) in [(TrayKind::Primary, w!("Shell_TrayWnd")), (TrayKind::Secondary, w!("Shell_SecondaryTrayWnd"))] {
                let mut h = HWND::default();
                while let Ok(next) = unsafe { FindWindowExW(None, Some(h), class, PCWSTR::null()) } {
                    if next.0.is_null() {
                        break;
                    }
                    out.push((kind, next));
                    h = next;
                }
            }
            out
        }
        fn is_visible(&self, h: HWND) -> bool {
            unsafe { IsWindowVisible(h) }.as_bool()
        }
        fn show(&self, h: HWND) {
            let _ = unsafe { ShowWindow(h, SW_SHOWNA) };
        }
        fn hide(&self, h: HWND) {
            let _ = unsafe { ShowWindow(h, SW_HIDE) };
        }
    }

    fn show_all_trays() {
        show_trays(&Win32Shell);
    }

    /// Hides every tray (primary and secondaries) and remembers the primary's handle for the show hook.
    fn hide_all_trays() -> HideReport {
        let tray = primary_tray();
        if !tray.0.is_null() {
            TRAY.store(tray.0 as isize, Ordering::SeqCst);
        }
        hide_trays(&Win32Shell)
    }

    /// Which taskbar a window is, by its class name (None for any other window).
    fn tray_kind_of(hwnd: HWND) -> Option<TrayKind> {
        let mut buf = [0u16; 64];
        let n = unsafe { GetClassNameW(hwnd, &mut buf) };
        if n <= 0 {
            return None;
        }
        tray_kind_wide(&buf[..n as usize])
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
        let r = hide_all_trays();
        log(&format!(
            "takeover applied: original auto-hide={original}, auto-hide now={}, tray hidden={}, secondary taskbars hidden={} (0 = one display, or 'Show my taskbar on all displays' off)",
            get_auto_hide(),
            r.primary,
            r.secondaries
        ));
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
        // Under the takeover-write lock: a tick or re-hide already writing finishes first, and every later one sees
        // RESTORING and writes nothing.
        with_shell_write(|| RESTORING.store(true, Ordering::SeqCst));
        let hook = SHOW_HOOK.swap(0, Ordering::SeqCst);
        if hook != 0 {
            let _ = unsafe { UnhookWinEvent(HWINEVENTHOOK(hook as _)) };
        }
        show_all_trays();
        set_auto_hide(orig);
        // Explorer toggles the tray's visibility briefly after a state change (seen while testing the script).
        std::thread::sleep(Duration::from_millis(600));
        // Show every tray, then check them all; one still hidden (primary or secondary) is retried, bounded.
        let mut attempt = 0;
        loop {
            show_all_trays();
            let c = check_trays(&Win32Shell);
            let now = get_auto_hide();
            let detail = format!(
                "tray found={}, visible={}, secondary taskbars={} ({} still hidden), auto-hide={now}, wanted {orig}",
                c.primary_found, c.primary_visible, c.secondaries, c.secondaries_hidden
            );
            match restore_step(c, now, orig, attempt) {
                RestoreStep::Done => {
                    match save_on_exit(Saved { original_auto_hide: orig, active: false }) {
                        Ok(()) => log(&format!("restored: {detail}")),
                        Err(e) => log(&format!("restored ({detail}) but saving takeoverActive=false failed ({e}); next launch will restore again")),
                    }
                    return;
                }
                RestoreStep::Retry { reapply_auto_hide } => {
                    log(&format!(
                        "restore not verified yet ({detail}); {}showing the trays again",
                        if reapply_auto_hide { "re-applying auto-hide and " } else { "" }
                    ));
                    if reapply_auto_hide {
                        set_auto_hide(orig);
                    }
                    std::thread::sleep(RESTORE_RETRY_PAUSE);
                    attempt += 1;
                }
                RestoreStep::GiveUp => {
                    log(&format!("restore NOT verified ({detail}); leaving takeoverActive=true so the next launch restores"));
                    return;
                }
            }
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

    /// Explorer showed one of its windows. Any taskbar, primary or secondary, is hidden again; matched by class, not
    /// a remembered handle, so a new secondary for a monitor just plugged in is caught too.
    unsafe extern "system" fn on_show(_h: HWINEVENTHOOK, _e: u32, hwnd: HWND, id_object: i32, id_child: i32, _t: u32, _ms: u32) {
        // Cheap filters first: this hook sees every window explorer shows.
        if id_object != OBJID_WINDOW.0 || id_child != CHILDID_SELF as i32 || RESTORING.load(Ordering::SeqCst) {
            return;
        }
        let Some(kind) = tray_kind_of(hwnd) else { return };
        with_shell_write(|| {
            if !may_write() {
                return; // not taken over, or a restore started
            }
            let d = BUDGET.lock().unwrap_or_else(|e| e.into_inner()).on_show(kind, now_second());
            if let Some(s) = d.summary {
                log(&s.line()); // the previous second's, if its timer hadn't fired yet
            }
            if d.arm_timer {
                let watcher = WATCHER.load(Ordering::SeqCst);
                if watcher != 0 {
                    // Same id re-arms: one pending summary timer at a time.
                    unsafe { SetTimer(Some(HWND(watcher as _)), SUMMARY_TIMER, REHIDE_SUMMARY_DELAY_MS, None) };
                }
            }
            if d.rehide {
                let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
            }
            // Past the budget: skipped (don't ping-pong); the summary timer sweeps every tray once this second is over.
        });
    }

    /// The end of a second of re-hides: one summary line, and a sweep if any show was skipped.
    fn on_summary_timer(hwnd: HWND) {
        let _ = unsafe { KillTimer(Some(hwnd), SUMMARY_TIMER) };
        let t = BUDGET.lock().unwrap_or_else(|e| e.into_inner()).on_timer();
        if let Some(s) = t.summary {
            log(&s.line());
        }
        if t.sweep {
            rehide_tick();
        }
    }

    unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        let created = TASKBAR_CREATED.load(Ordering::SeqCst);
        if created != 0 && msg == created {
            log(&format!("TaskbarCreated received (explorer restarted); tray found={}", !primary_tray().0.is_null()));
            start_rehide_burst(hwnd);
            return LRESULT(0);
        }
        match msg {
            // A monitor plugged in or out (or a resolution change): explorer may create a secondary taskbar a moment
            // later. The show hook usually catches it; the burst covers one it missed.
            WM_DISPLAYCHANGE => {
                if original_guard().is_some() {
                    log("display change: re-hiding every taskbar for the next few seconds");
                }
                start_rehide_burst(hwnd);
                unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
            }
            WM_TIMER if wp.0 == SUMMARY_TIMER => {
                on_summary_timer(hwnd);
                LRESULT(0)
            }
            WM_TIMER if wp.0 == REHIDE_TIMER => {
                rehide_tick();
                if TICKS_LEFT.fetch_sub(1, Ordering::SeqCst) <= 1 {
                    let _ = unsafe { KillTimer(Some(hwnd), REHIDE_TIMER) };
                    let c = check_trays(&Win32Shell);
                    log(&format!(
                        "after the re-hide burst: auto-hide={}, tray visible={}, secondary taskbars={} ({} visible)",
                        get_auto_hide(),
                        c.primary_visible,
                        c.secondaries,
                        c.secondaries - c.secondaries_hidden
                    ));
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

    /// Re-hide every tray now and every 500 ms for a few seconds (TaskbarCreated, display change). Only while taken over.
    fn start_rehide_burst(hwnd: HWND) {
        if original_guard().is_some() {
            TICKS_LEFT.store(REHIDE_TICKS, Ordering::SeqCst);
            unsafe { SetTimer(Some(hwnd), REHIDE_TIMER, 500, None) };
            rehide_tick();
        }
    }

    /// The new explorer's trays may not exist (or may re-show themselves) for a moment after TaskbarCreated.
    /// Also the sweep after a spent re-hide budget. The check and every write happen under the takeover-write lock, so
    /// a restore that starts mid-tick waits for it and is never overwritten.
    fn rehide_tick() {
        with_shell_write(|| {
            if !may_write() {
                return;
            }
            set_auto_hide(true);
            let tray = primary_tray();
            if !tray.0.is_null() && tray.0 as isize != TRAY.load(Ordering::SeqCst) {
                arm_show_hook(); // new explorer process
            }
            hide_all_trays();
        });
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
                match CreateWindowExW(WINDOW_EX_STYLE(0), class, w!("Driftbar taskbar watcher"), WS_POPUP, 0, 0, 0, 0, None, None, Some(hinst.into()), None) {
                    Ok(h) => WATCHER.store(h.0 as isize, Ordering::SeqCst),
                    Err(e) => log(&format!("ERROR creating watcher window: {e}")),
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

    fn check(primary_found: bool, primary_visible: bool, secondaries: usize, secondaries_hidden: usize) -> TrayCheck {
        TrayCheck { primary_found, primary_visible, secondaries, secondaries_hidden }
    }

    #[test]
    fn restore_is_only_marked_done_when_the_shell_reads_back() {
        assert!(restore_verified(check(true, true, 0, 0), true, true));
        assert!(restore_verified(check(true, true, 0, 0), false, false));
        assert!(!restore_verified(check(false, false, 0, 0), true, true), "no Shell_TrayWnd (explorer down / sign-out)");
        assert!(!restore_verified(check(true, false, 0, 0), true, true), "tray still hidden");
        assert!(!restore_verified(check(true, true, 0, 0), true, false), "auto-hide didn't go back");
    }

    // --- T08: secondary taskbars (DECISIONS #28), against a fake shell ---

    use std::cell::RefCell;

    /// A fake explorer: a list of (kind, visible) trays, indexed by handle.
    struct FakeShell {
        trays: RefCell<Vec<(TrayKind, bool)>>,
        /// Trays that refuse to show for this many more `show` calls (explorer re-hiding one for a moment).
        stubborn: RefCell<Vec<u32>>,
    }

    impl FakeShell {
        fn new(trays: &[(TrayKind, bool)]) -> Self {
            FakeShell { trays: RefCell::new(trays.to_vec()), stubborn: RefCell::new(vec![0; trays.len()]) }
        }
        fn visible(&self) -> Vec<bool> {
            self.trays.borrow().iter().map(|t| t.1).collect()
        }
    }

    impl TrayShell for FakeShell {
        type Handle = usize;
        fn trays(&self) -> Vec<(TrayKind, usize)> {
            self.trays.borrow().iter().enumerate().map(|(i, t)| (t.0, i)).collect()
        }
        fn is_visible(&self, h: usize) -> bool {
            self.trays.borrow()[h].1
        }
        fn show(&self, h: usize) {
            let mut s = self.stubborn.borrow_mut();
            if s[h] > 0 {
                s[h] -= 1;
            } else {
                self.trays.borrow_mut()[h].1 = true;
            }
        }
        fn hide(&self, h: usize) {
            self.trays.borrow_mut()[h].1 = false;
        }
    }

    use TrayKind::{Primary, Secondary};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn tray_classes_are_recognized_exactly() {
        assert_eq!(tray_kind_wide(&wide("Shell_TrayWnd")), Some(Primary));
        assert_eq!(tray_kind_wide(&wide("Shell_SecondaryTrayWnd")), Some(Secondary));
        for other in ["", "shell_traywnd", "Shell_TrayWnd2", "Shell_Tray", "TrayNotifyWnd", "Progman", "Chrome_WidgetWin_1"] {
            assert_eq!(tray_kind_wide(&wide(other)), None, "{other:?}");
        }
    }

    #[test]
    fn takeover_hides_the_primary_and_every_secondary() {
        let shell = FakeShell::new(&[(Primary, true), (Secondary, true), (Secondary, true)]);
        assert_eq!(hide_trays(&shell), HideReport { primary: true, secondaries: 2, newly_hidden: 3 });
        assert_eq!(shell.visible(), vec![false, false, false]);
        // Hiding again is a no-op (already hidden), still reports what exists.
        assert_eq!(hide_trays(&shell), HideReport { primary: true, secondaries: 2, newly_hidden: 0 });
    }

    #[test]
    fn no_secondary_taskbars_is_not_an_error() {
        // "Show my taskbar on all displays" off, or one monitor.
        let shell = FakeShell::new(&[(Primary, true)]);
        assert_eq!(hide_trays(&shell), HideReport { primary: true, secondaries: 0, newly_hidden: 1 });
        assert_eq!(show_trays(&shell), 1);
        let c = check_trays(&shell);
        assert_eq!(c, check(true, true, 0, 0));
        assert!(restore_verified(c, false, false));
        // Explorer down: nothing at all, still no panic, and the restore is (correctly) not verified.
        let none = FakeShell::new(&[]);
        assert_eq!(hide_trays(&none), HideReport::default());
        assert!(!restore_verified(check_trays(&none), false, false));
    }

    #[test]
    fn rehide_budget_covers_both_kinds_within_a_second() {
        let mut b = RehideBudget::new();
        let first = b.on_show(Primary, 100);
        assert_eq!(first, ShowDecision { rehide: true, arm_timer: true, summary: None }, "first show of a second arms the summary timer");
        let d = b.on_show(Secondary, 100);
        assert!(d.rehide && !d.arm_timer && d.summary.is_none());
    }

    #[test]
    fn a_secondary_spending_its_budget_never_starves_the_primary() {
        // Explorer keeps re-showing the secondary (auto-hide, pointer on its bottom edge).
        let mut b = RehideBudget::new();
        for i in 0..MAX_REHIDES_PER_SEC {
            assert!(b.on_show(Secondary, 7).rehide, "secondary re-hide {i} within budget");
        }
        assert!(!b.on_show(Secondary, 7).rehide, "the secondary's 21st show this second is skipped");
        assert!(b.on_show(Primary, 7).rehide, "the primary has its own budget");
    }

    #[test]
    fn a_skipped_show_is_swept_when_the_second_is_over_and_logged_once() {
        let mut b = RehideBudget::new();
        for _ in 0..MAX_REHIDES_PER_SEC + 3 {
            b.on_show(Secondary, 7);
        }
        b.on_show(Primary, 7);
        let t = b.on_timer();
        assert!(t.sweep, "something was skipped: hide every tray once the second is over");
        let s = t.summary.expect("one summary line for the second");
        assert_eq!((s.second, s.rehid, s.skipped), (7, [1, MAX_REHIDES_PER_SEC], [0, 3]));
        assert!(s.line().contains("skipped primary 0, secondary 3"), "{}", s.line());
        // Nothing new: the next timer logs nothing and doesn't sweep again.
        assert_eq!(b.on_timer(), TimerDecision { summary: None, sweep: false });
    }

    #[test]
    fn a_quiet_second_logs_a_summary_but_does_not_sweep() {
        let mut b = RehideBudget::new();
        b.on_show(Primary, 9);
        let t = b.on_timer();
        assert!(!t.sweep);
        assert_eq!(t.summary.map(|s| s.rehid), Some([1, 0]));
    }

    #[test]
    fn a_new_second_before_the_timer_flushes_the_old_summary_and_keeps_the_sweep() {
        let mut b = RehideBudget::new();
        for _ in 0..MAX_REHIDES_PER_SEC + 1 {
            b.on_show(Primary, 1);
        }
        let d = b.on_show(Primary, 2);
        assert!(d.rehide && d.arm_timer, "a fresh budget, and the timer is re-armed");
        assert_eq!(d.summary.map(|s| (s.second, s.skipped)), Some((1, [1, 0])), "second 1 logged once, now");
        let t = b.on_timer();
        assert!(t.sweep, "the skip in second 1 still gets its sweep");
        assert_eq!(t.summary.map(|s| (s.second, s.rehid)), Some((2, [1, 0])));
    }

    #[test]
    fn a_secondary_still_hidden_after_restore_is_a_failed_restore() {
        let shell = FakeShell::new(&[(Primary, true), (Secondary, false)]);
        let c = check_trays(&shell);
        assert_eq!(c, check(true, true, 1, 1));
        assert!(!restore_verified(c, true, true), "primary fine, auto-hide fine, but the other monitor's taskbar is still hidden");
        show_trays(&shell);
        assert!(restore_verified(check_trays(&shell), true, true));
    }

    #[test]
    fn restore_retries_then_gives_up() {
        let ok = check(true, true, 1, 0);
        let hidden = check(true, true, 1, 1);
        assert_eq!(restore_step(ok, false, false, 0), RestoreStep::Done);
        assert_eq!(restore_step(hidden, false, false, 0), RestoreStep::Retry { reapply_auto_hide: false });
        assert_eq!(restore_step(hidden, false, false, RESTORE_RETRIES - 1), RestoreStep::Retry { reapply_auto_hide: false });
        assert_eq!(restore_step(hidden, false, false, RESTORE_RETRIES), RestoreStep::GiveUp, "bounded: takeoverActive stays true for the next launch");
        assert_eq!(restore_step(ok, false, false, RESTORE_RETRIES), RestoreStep::Done);
        // The retries fit inside the wait a second restore gives the one in flight (600 ms settle + retries + 2 s save).
        let worst = std::time::Duration::from_millis(600) + RESTORE_RETRY_PAUSE * RESTORE_RETRIES + std::time::Duration::from_secs(2);
        assert!(worst < RESTORE_WAIT, "{worst:?} >= {RESTORE_WAIT:?}");
    }

    #[test]
    fn auto_hide_wrong_after_show_is_reapplied_on_retry() {
        // A burst tick landed mid-restore and set auto-hide back on; every tray is visible.
        let all_visible = check(true, true, 1, 0);
        assert_eq!(restore_step(all_visible, true, false, 0), RestoreStep::Retry { reapply_auto_hide: true });
        assert_eq!(restore_step(all_visible, false, true, 1), RestoreStep::Retry { reapply_auto_hide: true });
        // Auto-hide right but a tray hidden: only the trays are shown again.
        assert_eq!(restore_step(check(true, true, 1, 1), false, false, 0), RestoreStep::Retry { reapply_auto_hide: false });
        // Still wrong after every retry: give up (next launch restores).
        assert_eq!(restore_step(all_visible, true, false, RESTORE_RETRIES), RestoreStep::GiveUp);
    }

    /// The restore loop as `restore_original` runs it, against the fake: show → check → step; a Retry re-applies the
    /// original auto-hide when asked. `auto_hide` starts as whatever the shell reads back after the first write.
    fn run_restore<S: TrayShell>(shell: &S, auto_hide: &std::cell::Cell<bool>, orig: bool) -> (RestoreStep, u32) {
        let mut attempt = 0;
        loop {
            show_trays(shell);
            match restore_step(check_trays(shell), auto_hide.get(), orig, attempt) {
                RestoreStep::Retry { reapply_auto_hide } => {
                    if reapply_auto_hide {
                        auto_hide.set(orig);
                    }
                    attempt += 1;
                }
                done => return (done, attempt),
            }
        }
    }

    #[test]
    fn a_tick_that_overwrote_auto_hide_is_undone_by_the_retry() {
        let shell = FakeShell::new(&[(Primary, false), (Secondary, false)]);
        let auto_hide = std::cell::Cell::new(true); // the user's original is off; a tick set it on
        assert_eq!(run_restore(&shell, &auto_hide, false), (RestoreStep::Done, 1));
        assert!(!auto_hide.get());
    }

    #[test]
    fn a_secondary_that_explorer_rehides_for_a_moment_is_shown_on_retry() {
        let shell = FakeShell::new(&[(Primary, false), (Secondary, false), (Secondary, false)]);
        shell.stubborn.borrow_mut()[2] = 1; // refuses the first show
        assert_eq!(run_restore(&shell, &std::cell::Cell::new(false), false), (RestoreStep::Done, 1));
        assert_eq!(shell.visible(), vec![true, true, true]);
    }

    #[test]
    fn a_secondary_that_never_shows_leaves_the_takeover_active() {
        let shell = FakeShell::new(&[(Primary, false), (Secondary, false)]);
        shell.stubborn.borrow_mut()[1] = 99;
        assert_eq!(run_restore(&shell, &std::cell::Cell::new(false), false), (RestoreStep::GiveUp, RESTORE_RETRIES));
    }

    #[test]
    fn crash_recovery_shows_every_tray() {
        // A crashed run left all of them hidden; the next launch's show_all_trays brings every one back.
        let shell = FakeShell::new(&[(Primary, false), (Secondary, false), (Secondary, false)]);
        assert_eq!(show_trays(&shell), 3);
        assert_eq!(shell.visible(), vec![true, true, true]);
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
