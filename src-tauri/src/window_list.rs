//! Open windows grouped by app (SPEC #5). **Owned by T03.**
//! (Separate from T06's `windows.rs`, which is the foreground / fullscreen watcher.)
//!
//! Commands (prefix `window_list_`, routed by lib.rs):
//! - `window_list_get() -> AppWindows[]`: windows that pass the Alt+Tab rules, grouped by app
//! - `window_list_focus(hwnd: number)`: bring to the front, restoring it if minimized
//! - `window_list_minimize(hwnd: number)`
//! - `window_list_windows(appId: string) -> WindowItem[]`: one app's windows (most recent first)
//!
//! Events (to the `dock` window): `window-list-changed` with payload `AppWindows[]`. Driven by WinEvent hooks
//! (create, destroy, show, hide, name change, cloak/uncloak, minimize start/end, foreground), coalesced by one
//! 30 ms thread timer and emitted only when the list changed. Nothing polls.
//!
//! Identity: a window's app is its AUMID (window property store), else its exe. [`crate::apps::match_app`]
//! maps that to a pin or a Start menu app, so `appId` is the pin's id when it's pinned (the dock merges by
//! `appId`). `isForeground` means "the last foreground window that wasn't Driftbar's": clicking the dock
//! activates the dock, and the click rule still needs to know which app was in front.

use crate::apps::{self, AppEntry};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::AtomicU32;
use tauri::ipc::Invoke;
use tauri::{AppHandle, Emitter, Wry};

pub const EVENT_CHANGED: &str = "window-list-changed";

/// SPEC data model: `{ appId, name, iconPath, pinned, windows: [{ hwnd, title, isForeground, isMinimized }] }`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppWindows {
    pub app_id: String,
    pub name: String,
    pub icon_path: Option<String>,
    pub pinned: bool,
    /// Most recently active first.
    pub windows: Vec<WindowItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowItem {
    /// The HWND as an integer (JS number; HWNDs fit in 53 bits).
    pub hwnd: isize,
    pub title: String,
    pub is_foreground: bool,
    pub is_minimized: bool,
}

// ---------------------------------------------------------------------------------------------------------
// Pure rules (unit-tested)
// ---------------------------------------------------------------------------------------------------------

/// What the Alt+Tab decision needs to know about one top-level window.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WindowFacts {
    pub class: String,
    pub visible: bool,
    /// DWMWA_CLOAKED != 0: a suspended UWP frame, a window on another virtual desktop, or a shell surface.
    pub cloaked: bool,
    pub tool_window: bool,
    pub app_window: bool,
    pub no_activate: bool,
    pub has_owner: bool,
    pub own_process: bool,
    /// Zero width or height.
    pub empty_rect: bool,
}

/// Desktop and shell windows that pass the style tests but never show in Alt+Tab.
const SHELL_CLASSES: [&str; 4] = ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"];

/// The Alt+Tab rules: visible, not cloaked, not Driftbar's own, not the desktop/taskbar, not a tool or
/// no-activate window, and not owned, unless `WS_EX_APPWINDOW` forces it into the list.
pub fn alt_tab_eligible(f: &WindowFacts) -> bool {
    if !f.visible || f.cloaked || f.own_process || f.empty_rect || SHELL_CLASSES.contains(&f.class.as_str()) {
        return false;
    }
    if f.app_window {
        return true;
    }
    !f.tool_window && !f.no_activate && !f.has_owner
}

/// Whether a foreground change (to this window's root owner) changes "the app in front": an Alt+Tab window
/// or the desktop does; transient shell surfaces don't (the Alt+Tab switcher, Start, flyouts, tool windows).
/// Seen live: a cancelled Alt+Tab left the switcher as the last foreground and Windows sent no event when
/// focus went back to the app, so the next dock click focused instead of minimizing.
pub fn counts_as_foreground(f: &WindowFacts) -> bool {
    alt_tab_eligible(f) || (!f.own_process && matches!(f.class.as_str(), "Progman" | "WorkerW"))
}

/// One eligible window, before grouping.
#[derive(Debug, Clone, PartialEq)]
pub struct RawWindow {
    pub hwnd: isize,
    pub title: String,
    pub aumid: Option<String>,
    pub exe: Option<String>,
    pub minimized: bool,
    pub foreground: bool,
    /// Lower = more recently active (MRU position, then z-order).
    pub recency: usize,
    /// When this window was first seen (lower = earlier); orders the unpinned apps stably.
    pub first_seen: u64,
}

/// Groups windows by app: one entry per pin / Start menu app / unknown AUMID-or-exe. Windows inside a group
/// are most recent first; groups are in the order their first window appeared. `fallback` names an app
/// that isn't in the index (and gives its icon). Also returns each group's [`AppEntry`] (for launch and pin).
pub fn group(windows: &[RawWindow], pins: &[AppEntry], index: &[AppEntry], fallback: impl Fn(&RawWindow) -> (String, Option<String>)) -> Vec<(AppWindows, AppEntry)> {
    struct G {
        out: AppWindows,
        entry: AppEntry,
        first_seen: u64,
        items: Vec<(usize, WindowItem)>,
    }
    let mut groups: Vec<G> = Vec::new();
    for w in windows {
        let (entry, pinned) = match apps::match_app(w.aumid.as_deref(), w.exe.as_deref(), pins, index) {
            Some((e, pinned)) => (e.clone(), pinned),
            None => {
                let id = w.aumid.clone().or_else(|| w.exe.clone()).unwrap_or_else(|| format!("hwnd:{}", w.hwnd));
                let (name, icon) = fallback(w);
                let launch = w.exe.clone().unwrap_or_else(|| format!("shell:AppsFolder\\{id}"));
                (AppEntry { id, name, launch, icon_path: icon, exe: w.exe.clone() }, false)
            }
        };
        let item = WindowItem { hwnd: w.hwnd, title: w.title.clone(), is_foreground: w.foreground && !w.minimized, is_minimized: w.minimized };
        match groups.iter_mut().find(|g| g.entry.id.eq_ignore_ascii_case(&entry.id)) {
            Some(g) => {
                g.first_seen = g.first_seen.min(w.first_seen);
                g.items.push((w.recency, item));
            }
            None => groups.push(G {
                out: AppWindows { app_id: entry.id.clone(), name: entry.name.clone(), icon_path: entry.icon_path.clone(), pinned, windows: Vec::new() },
                entry,
                first_seen: w.first_seen,
                items: vec![(w.recency, item)],
            }),
        }
    }
    groups.sort_by_key(|g| g.first_seen);
    groups
        .into_iter()
        .map(|mut g| {
            g.items.sort_by_key(|(r, _)| *r);
            g.out.windows = g.items.into_iter().map(|(_, i)| i).collect();
            (g.out, g.entry)
        })
        .collect()
}

/// Moves `hwnd` to the front of the most-recently-activated list (bounded).
pub fn touch_mru(mru: &mut Vec<isize>, hwnd: isize) {
    mru.retain(|h| *h != hwnd);
    mru.insert(0, hwnd);
    mru.truncate(256);
}

/// Recency rank: MRU position first, then z-order (EnumWindows order) for windows never activated while we ran.
pub fn recency(mru: &[isize], hwnd: isize, z: usize) -> usize {
    match mru.iter().position(|h| *h == hwnd) {
        Some(p) => p,
        None => mru.len() + z,
    }
}

// ---------------------------------------------------------------------------------------------------------
// State, the hook thread and the snapshot
// ---------------------------------------------------------------------------------------------------------

#[derive(Default)]
struct State {
    app: Option<AppHandle>,
    /// hwnd → (pid, aumid, exe): identity is looked up once per window.
    identity: HashMap<isize, (u32, Option<String>, Option<String>)>,
    first_seen: HashMap<isize, u64>,
    seq: u64,
    mru: Vec<isize>,
    /// The last foreground window that wasn't ours (0 = none yet).
    last_fg: isize,
    /// The last list emitted (or returned), with each group's entry.
    last: Vec<(AppWindows, AppEntry)>,
    emitted: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static HOOK_THREAD: AtomicU32 = AtomicU32::new(0);

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(State::default))
}

/// Like [`with_state`], but None instead of waiting if the state is in use (the hook callback can be
/// re-entered on the same thread while a snapshot holds the lock).
fn try_with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    let mut g = match STATE.try_lock() {
        Ok(g) => g,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return None,
    };
    Some(f(g.get_or_insert_with(State::default)))
}

pub fn init(app: &AppHandle) {
    with_state(|s| s.app = Some(app.clone()));
    sys::start_hooks();
}

/// Recomputes and emits if changed (pins or the index changed). Runs on the hook thread.
pub fn refresh() {
    sys::post_refresh();
}

/// Computes the current list and remembers it. Returns it and whether it differs from the last one.
fn recompute() -> (Vec<AppWindows>, bool) {
    let pins = apps::pins();
    let index = apps::index_if_ready();
    let index: &[AppEntry] = index.as_deref().map_or(&[], |v| v.as_slice());
    let raw = with_state(sys::snapshot);
    let groups = group(&raw, &pins, index, |w| match &w.exe {
        Some(exe) => apps::exe_display(exe),
        None => (w.title.clone(), None),
    });
    let list: Vec<AppWindows> = groups.iter().map(|(g, _)| g.clone()).collect();
    let changed = with_state(|s| {
        let changed = !s.emitted || s.last.len() != groups.len() || s.last.iter().zip(&groups).any(|(a, b)| a.0 != b.0);
        s.last = groups;
        s.emitted = true;
        changed
    });
    (list, changed)
}

fn recompute_and_emit() {
    let (list, changed) = recompute();
    if changed {
        let summary = format!(
            "{} apps [{}] front={}",
            list.len(),
            list.iter().map(|g| format!("{} x{}", g.name, g.windows.len())).collect::<Vec<_>>().join(", "),
            list.iter().find(|g| g.windows.iter().any(|w| w.is_foreground)).map_or("none", |g| g.name.as_str())
        );
        // debug.log gets a line only when the apps, their window counts or the front app change; title-only
        // changes (Chrome tabs, terminals: constant) are emitted but not logged unless DRIFTBAR_DEBUG_WINDOWS=1.
        static LAST_LOGGED: Mutex<String> = Mutex::new(String::new());
        let mut last = LAST_LOGGED.lock().unwrap_or_else(|e| e.into_inner());
        if *last != summary {
            crate::config::log(&format!("window_list: emit {summary}"));
            *last = summary;
        } else {
            sys::debug(|| format!("emit (titles only) {summary}"));
        }
        drop(last);
        if let Some(app) = with_state(|s| s.app.clone()) {
            let _ = app.emit_to("dock", EVENT_CHANGED, &list);
        }
    } else {
        sys::debug(|| format!("recompute: unchanged (last_fg={:x})", with_state(|s| s.last_fg)));
    }
}

/// The entry (for launch / pin) of an app that's open now, by its `appId`.
pub fn entry_for(app_id: &str) -> Option<AppEntry> {
    with_state(|s| s.last.iter().find(|(g, _)| g.app_id == app_id).map(|(_, e)| e.clone()))
}

/// One app's windows, most recent first (from the last list).
pub fn windows_of(app_id: &str) -> Vec<WindowItem> {
    with_state(|s| s.last.iter().find(|(g, _)| g.app_id == app_id).map(|(g, _)| g.windows.clone()).unwrap_or_default())
}

pub fn focus(hwnd: isize) -> Result<(), String> {
    sys::focus(hwnd)
}

/// Async + a blocking pool thread with COM: EnumWindows, identity lookups and icon extraction never run on the
/// UI thread.
#[tauri::command]
async fn window_list_get() -> Vec<AppWindows> {
    tauri::async_runtime::spawn_blocking(|| apps::with_com(|| recompute().0)).await.unwrap_or_default()
}

/// Off the UI thread: focusing never waits on the target app.
#[tauri::command]
async fn window_list_focus(hwnd: isize) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || sys::focus(hwnd)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn window_list_minimize(hwnd: isize) -> Result<(), String> {
    sys::minimize(hwnd)
}

#[tauri::command]
fn window_list_windows(app_id: String) -> Vec<WindowItem> {
    windows_of(&app_id)
}

pub fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![window_list_get, window_list_focus, window_list_minimize, window_list_windows]
}

// ---------------------------------------------------------------------------------------------------------
// Windows APIs
// ---------------------------------------------------------------------------------------------------------

mod sys {
    use super::{HOOK_THREAD, RawWindow, State, WindowFacts, alt_tab_eligible, counts_as_foreground, recency, touch_mru, try_with_state, with_state};
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use win32::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT, WPARAM};
    use win32::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
    use win32::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
    use win32::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToBSTR};
    use win32::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use win32::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
    use win32::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
    use win32::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_MENU};
    use win32::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
    use win32::Win32::UI::WindowsAndMessaging::{
        CHILDID_SELF, DispatchMessageW, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_CREATE, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, EVENT_OBJECT_NAMECHANGE,
        EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART, EnumWindows, GA_ROOT, GA_ROOTOWNER, GW_OWNER, GWL_EXSTYLE,
        GetAncestor, GetClassNameW, GetForegroundWindow, GetMessageW, GetWindow, GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
        GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, KillTimer, MSG, OBJID_WINDOW, PostThreadMessageW, SW_MINIMIZE, SW_RESTORE, SetForegroundWindow,
        SetTimer, ShowWindowAsync, TranslateMessage, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_APP, WM_TIMER, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW,
    };
    use win32::core::{BOOL, PWSTR};

    const WM_REFRESH: u32 = WM_APP + 1;
    const COALESCE_MS: u32 = 30;
    static TIMER: AtomicUsize = AtomicUsize::new(0);

    fn h(hwnd: isize) -> HWND {
        HWND(hwnd as *mut _)
    }

    pub fn facts(hwnd: HWND) -> WindowFacts {
        unsafe {
            let mut buf = [0u16; 128];
            let n = GetClassNameW(hwnd, &mut buf);
            let class = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as _, 4);
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let mut r = RECT::default();
            let _ = GetWindowRect(hwnd, &mut r);
            WindowFacts {
                class,
                visible: IsWindowVisible(hwnd).as_bool(),
                cloaked: cloaked != 0,
                tool_window: ex & WS_EX_TOOLWINDOW.0 != 0,
                app_window: ex & WS_EX_APPWINDOW.0 != 0,
                no_activate: ex & WS_EX_NOACTIVATE.0 != 0,
                has_owner: GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.0.is_null()),
                own_process: pid == GetCurrentProcessId(),
                empty_rect: r.right <= r.left || r.bottom <= r.top,
            }
        }
    }

    pub fn title(hwnd: HWND) -> String {
        unsafe {
            let len = GetWindowTextLengthW(hwnd);
            if len <= 0 {
                return String::new();
            }
            let mut buf = vec![0u16; len as usize + 1];
            let n = GetWindowTextW(hwnd, &mut buf);
            String::from_utf16_lossy(&buf[..n.max(0) as usize])
        }
    }

    pub fn pid_of(hwnd: HWND) -> u32 {
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        pid
    }

    /// The window's explicit AppUserModelID (what the taskbar groups by), if it has one.
    pub fn window_aumid(hwnd: HWND) -> Option<String> {
        unsafe {
            let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).ok()?;
            let mut value = store.GetValue(&PKEY_AppUserModel_ID).ok()?;
            let s = PropVariantToBSTR(&value).ok().map(|b| b.to_string());
            let _ = PropVariantClear(&mut value);
            s.filter(|s| !s.is_empty())
        }
    }

    pub fn process_exe(pid: u32) -> Option<String> {
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
            let _ = CloseHandle(handle);
            ok.ok()?;
            Some(String::from_utf16_lossy(&buf[..len as usize]))
        }
    }

    /// Top-level windows, in z-order (top first).
    pub fn top_level_windows() -> Vec<HWND> {
        unsafe extern "system" fn each(hwnd: HWND, lp: LPARAM) -> BOOL {
            let v = unsafe { &mut *(lp.0 as *mut Vec<HWND>) };
            v.push(hwnd);
            BOOL(1)
        }
        let mut v: Vec<HWND> = Vec::new();
        let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut v as *mut Vec<HWND> as isize)) };
        v
    }

    /// The eligible windows now, with identity (cached per hwnd) and recency.
    pub fn snapshot(s: &mut State) -> Vec<RawWindow> {
        let all = top_level_windows();
        // Catch up on a foreground change that sent no event (or arrived while the state was busy).
        let fg = unsafe { GetForegroundWindow() };
        if !fg.0.is_null() && fg.0 as isize != s.last_fg && foreground_counts(fg) {
            s.last_fg = fg.0 as isize;
            touch_mru(&mut s.mru, s.last_fg);
        }
        let fg_root = if s.last_fg == 0 { 0 } else { unsafe { GetAncestor(h(s.last_fg), GA_ROOTOWNER).0 as isize } };
        let mut out = Vec::new();
        let mut alive: HashSet<isize> = HashSet::new();
        for (z, hwnd) in all.into_iter().enumerate() {
            if !alt_tab_eligible(&facts(hwnd)) {
                continue;
            }
            let key = hwnd.0 as isize;
            alive.insert(key);
            let pid = pid_of(hwnd);
            let (aumid, exe) = match s.identity.get(&key) {
                Some((p, a, e)) if *p == pid => (a.clone(), e.clone()),
                _ => {
                    let a = window_aumid(hwnd);
                    let e = process_exe(pid);
                    s.identity.insert(key, (pid, a.clone(), e.clone()));
                    (a, e)
                }
            };
            let first_seen = *s.first_seen.entry(key).or_insert_with(|| {
                s.seq += 1;
                s.seq
            });
            out.push(RawWindow {
                hwnd: key,
                title: title(hwnd),
                aumid,
                exe,
                minimized: unsafe { IsIconic(hwnd).as_bool() },
                foreground: key == s.last_fg || key == fg_root,
                recency: recency(&s.mru, key, z),
                first_seen,
            });
        }
        s.identity.retain(|k, _| alive.contains(k));
        s.first_seen.retain(|k, _| alive.contains(k));
        s.mru.retain(|k| alive.contains(k) || *k == s.last_fg);
        out
    }

    fn schedule() {
        if TIMER.load(Ordering::Relaxed) == 0 {
            let id = unsafe { SetTimer(None, 0, COALESCE_MS, None) };
            TIMER.store(id, Ordering::Relaxed);
            debug(|| format!("schedule: timer {id}"));
        }
    }

    /// `DRIFTBAR_DEBUG_WINDOWS=1`: log the hook's decisions to debug.log (off by default; it's chatty).
    pub fn debug(line: impl FnOnce() -> String) {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *ON.get_or_init(|| std::env::var("DRIFTBAR_DEBUG_WINDOWS").is_ok_and(|v| v == "1")) {
            crate::config::log(&format!("window_list debug: {}", line()));
        }
    }

    /// Busy state (this callback re-entered from a COM call that pumps messages inside a snapshot) counts as
    /// known: the scheduled recompute sorts it out.
    fn is_known(hwnd: isize) -> bool {
        try_with_state(|s| s.identity.contains_key(&hwnd)).unwrap_or(true)
    }

    /// The foreground window (by its root owner) changes "the app in front" ([`counts_as_foreground`]).
    fn foreground_counts(hwnd: HWND) -> bool {
        let root = unsafe { GetAncestor(hwnd, GA_ROOTOWNER) };
        let root = if root.0.is_null() { hwnd } else { root };
        counts_as_foreground(&facts(root))
    }

    unsafe extern "system" fn on_event(_h: HWINEVENTHOOK, event: u32, hwnd: HWND, id_object: i32, id_child: i32, _t: u32, _ms: u32) {
        if id_object != OBJID_WINDOW.0 || id_child != CHILDID_SELF as i32 || hwnd.0.is_null() {
            return;
        }
        let key = hwnd.0 as isize;
        match event {
            EVENT_SYSTEM_FOREGROUND => {
                // Skips our own process (WINEVENT_SKIPOWNPROCESS), so clicking the dock keeps the app "in front".
                // Transient shell surfaces (the Alt+Tab switcher, Start, flyouts) don't change it either.
                let counts = foreground_counts(hwnd);
                debug(|| format!("fg event hwnd={key:x} class={} counts={counts}", facts(hwnd).class));
                if !counts {
                    return;
                }
                // try: never block (or deadlock) a re-entered callback; the snapshot re-reads the foreground.
                let stored = try_with_state(|s| {
                    s.last_fg = key;
                    touch_mru(&mut s.mru, key);
                    let root = unsafe { GetAncestor(hwnd, GA_ROOTOWNER).0 as isize };
                    if root != 0 && root != key {
                        touch_mru(&mut s.mru, root);
                    }
                });
                if stored.is_none() {
                    debug(|| "fg event: state busy (re-entered); the scheduled snapshot re-reads the foreground".into());
                }
                schedule();
            }
            // A destroyed window can't be queried: only matters if it was in the list.
            EVENT_OBJECT_DESTROY => {
                if is_known(key) {
                    schedule();
                }
            }
            // Title changes fire constantly (Chrome tabs, terminals): only for windows in the list.
            EVENT_OBJECT_NAMECHANGE => {
                if is_known(key) {
                    schedule();
                }
            }
            _ => {
                if unsafe { GetAncestor(hwnd, GA_ROOT) } == hwnd {
                    schedule();
                }
            }
        }
    }

    pub fn post_refresh() {
        let tid = HOOK_THREAD.load(Ordering::Relaxed);
        if tid != 0 {
            let _ = unsafe { PostThreadMessageW(tid, WM_REFRESH, WPARAM(0), LPARAM(0)) };
        }
    }

    pub fn start_hooks() {
        if HOOK_THREAD.load(Ordering::Relaxed) != 0 {
            return;
        }
        let _ = std::thread::Builder::new().name("driftbar-window-list".into()).spawn(|| unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            HOOK_THREAD.store(GetCurrentThreadId(), Ordering::Relaxed);
            let fg = GetForegroundWindow();
            if !fg.0.is_null() && pid_of(fg) != GetCurrentProcessId() {
                with_state(|s| {
                    s.last_fg = fg.0 as isize;
                    touch_mru(&mut s.mru, fg.0 as isize);
                });
            }
            let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
            for (a, b) in [
                (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
                (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
                (EVENT_OBJECT_CREATE, EVENT_OBJECT_HIDE), // create, destroy, show, hide
                (EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE),
                (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
            ] {
                SetWinEventHook(a, b, None, Some(on_event), 0, 0, flags);
            }
            super::recompute_and_emit();
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                if msg.hwnd.0.is_null() && msg.message == WM_TIMER {
                    let id = TIMER.swap(0, Ordering::Relaxed);
                    let _ = KillTimer(None, id);
                    super::recompute_and_emit();
                    continue;
                }
                if msg.hwnd.0.is_null() && msg.message == WM_REFRESH {
                    super::recompute_and_emit();
                    continue;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        });
    }

    fn alt_tap() {
        let key = |flags: KEYBD_EVENT_FLAGS| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_MENU, wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
        };
        let inputs = [key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)];
        unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    }

    /// Restores (if minimized) and brings the window to the front. If Windows refuses the foreground change,
    /// one synthetic Alt tap (the documented foreground-lock unlock) and a retry.
    pub fn focus(hwnd: isize) -> Result<(), String> {
        let w = h(hwnd);
        unsafe {
            if !IsWindow(Some(w)).as_bool() {
                return Err(format!("no such window: {hwnd}"));
            }
            // Async: a hung minimized app must never block us (review: a synchronous ShowWindow on the main
            // thread froze the whole dock, "Quit and restore taskbar" included). Callers also run this off the
            // UI thread, so even SetForegroundWindow can't stall the dock.
            if IsIconic(w).as_bool() {
                let _ = ShowWindowAsync(w, SW_RESTORE);
            }
            if SetForegroundWindow(w).as_bool() && GetForegroundWindow() == w {
                return Ok(());
            }
            alt_tap();
            if SetForegroundWindow(w).as_bool() {
                Ok(())
            } else {
                crate::config::log(&format!("window_list: SetForegroundWindow({hwnd}) refused"));
                Err("Windows refused to bring the window to the front".into())
            }
        }
    }

    pub fn minimize(hwnd: isize) -> Result<(), String> {
        let w = h(hwnd);
        unsafe {
            if !IsWindow(Some(w)).as_bool() {
                return Err(format!("no such window: {hwnd}"));
            }
            // Async: never blocks the dock on a hung app.
            let _ = ShowWindowAsync(w, SW_MINIMIZE);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn normal() -> WindowFacts {
        WindowFacts { class: "Notepad".into(), visible: true, ..Default::default() }
    }

    #[test]
    fn alt_tab_takes_visible_unowned_app_windows() {
        assert!(alt_tab_eligible(&normal()));
        assert!(alt_tab_eligible(&WindowFacts { class: "CabinetWClass".into(), ..normal() }));
    }

    #[test]
    fn alt_tab_skips_hidden_cloaked_own_empty_and_shell_windows() {
        assert!(!alt_tab_eligible(&WindowFacts { visible: false, ..normal() }));
        // Suspended UWP frames and windows on other virtual desktops are cloaked.
        assert!(!alt_tab_eligible(&WindowFacts { class: "ApplicationFrameWindow".into(), cloaked: true, ..normal() }));
        assert!(!alt_tab_eligible(&WindowFacts { own_process: true, ..normal() }));
        assert!(!alt_tab_eligible(&WindowFacts { own_process: true, app_window: true, ..normal() }));
        assert!(!alt_tab_eligible(&WindowFacts { empty_rect: true, ..normal() }));
        for class in ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"] {
            assert!(!alt_tab_eligible(&WindowFacts { class: class.into(), ..normal() }), "{class}");
        }
    }

    #[test]
    fn alt_tab_skips_tool_noactivate_and_owned_windows_unless_appwindow() {
        assert!(!alt_tab_eligible(&WindowFacts { tool_window: true, ..normal() }));
        assert!(!alt_tab_eligible(&WindowFacts { no_activate: true, ..normal() }));
        // An owned window (a dialog, a find bar) is represented by its owner.
        assert!(!alt_tab_eligible(&WindowFacts { has_owner: true, ..normal() }));
        // WS_EX_APPWINDOW forces any of them into the list.
        assert!(alt_tab_eligible(&WindowFacts { tool_window: true, app_window: true, ..normal() }));
        assert!(alt_tab_eligible(&WindowFacts { has_owner: true, app_window: true, ..normal() }));
        // ...but never a cloaked or hidden one.
        assert!(!alt_tab_eligible(&WindowFacts { cloaked: true, app_window: true, ..normal() }));
    }

    #[test]
    fn foreground_changes_only_for_apps_and_the_desktop() {
        assert!(counts_as_foreground(&normal()));
        assert!(counts_as_foreground(&WindowFacts { class: "Progman".into(), ..normal() }));
        assert!(counts_as_foreground(&WindowFacts { class: "WorkerW".into(), ..normal() }));
        // The Alt+Tab switcher / Start / flyouts: tool, no-activate or cloaked shell windows.
        assert!(!counts_as_foreground(&WindowFacts { class: "XamlExplorerHostIslandWindow".into(), tool_window: true, ..normal() }));
        assert!(!counts_as_foreground(&WindowFacts { class: "Windows.UI.Core.CoreWindow".into(), cloaked: true, ..normal() }));
        assert!(!counts_as_foreground(&WindowFacts { class: "Shell_TrayWnd".into(), ..normal() }));
        // Driftbar itself never does (the dock takes the foreground when clicked).
        assert!(!counts_as_foreground(&WindowFacts { own_process: true, ..normal() }));
        assert!(!counts_as_foreground(&WindowFacts { class: "Progman".into(), own_process: true, ..normal() }));
    }

    fn entry(id: &str, name: &str, exe: Option<&str>) -> AppEntry {
        AppEntry { id: id.into(), name: name.into(), launch: format!("shell:AppsFolder\\{id}"), icon_path: Some(format!("{name}.png")), exe: exe.map(Into::into) }
    }

    fn win(hwnd: isize, aumid: Option<&str>, exe: Option<&str>, recency: usize, first_seen: u64) -> RawWindow {
        RawWindow { hwnd, title: format!("w{hwnd}"), aumid: aumid.map(Into::into), exe: exe.map(Into::into), minimized: false, foreground: false, recency, first_seen }
    }

    const CHROME: &str = r"C:\Program Files\Google\Chrome\Application\chrome.exe";
    const NOTEPAD: &str = r"C:\Program Files\WindowsApps\Microsoft.WindowsNotepad_11.2510.6.0_x64__8wekyb3d8bbwe\Notepad\Notepad.exe";

    #[test]
    fn groups_one_entry_per_app_with_pins_and_index_identities() {
        let pins = vec![entry("Chrome", "Google Chrome", Some(CHROME))];
        let index = vec![pins[0].clone(), entry("Microsoft.WindowsNotepad_8wekyb3d8bbwe!App", "Notepad", None)];
        let windows = vec![
            win(1, Some("Chrome"), Some(CHROME), 2, 10),
            win(2, None, Some(NOTEPAD), 0, 5),
            win(3, Some("Chrome.UserData.Profile2"), Some(CHROME), 1, 11), // another profile: same pin
            win(4, None, Some(r"C:\Tools\thing.exe"), 3, 20),
            win(5, None, Some(r"C:\tools\THING.exe"), 4, 21), // same exe, other case
        ];
        let groups = group(&windows, &pins, &index, |w| (format!("fallback {}", w.hwnd), None));
        let summary: Vec<(String, bool, Vec<isize>)> = groups.iter().map(|(g, _)| (g.name.clone(), g.pinned, g.windows.iter().map(|w| w.hwnd).collect())).collect();
        assert_eq!(
            summary,
            vec![
                ("Notepad".to_string(), false, vec![2]),
                ("Google Chrome".to_string(), true, vec![3, 1]), // most recent first
                ("fallback 4".to_string(), false, vec![4, 5]),
            ]
        );
        // Pinned groups carry the pin's id, so the dock merges by appId.
        assert_eq!(groups[1].0.app_id, "Chrome");
        assert_eq!(groups[0].0.icon_path.as_deref(), Some("Notepad.png"));
        // An unknown app's entry launches its exe and keeps it for pin matching.
        assert_eq!(groups[2].1.launch, r"C:\Tools\thing.exe");
        assert_eq!(groups[2].1.exe.as_deref(), Some(r"C:\Tools\thing.exe"));
    }

    #[test]
    fn foreground_flag_is_cleared_for_minimized_windows() {
        let mut w = win(1, None, Some(r"C:\a.exe"), 0, 1);
        w.foreground = true;
        let mut m = w.clone();
        m.hwnd = 2;
        m.minimized = true;
        let g = group(&[w], &[], &[], |_| ("a".into(), None));
        assert!(g[0].0.windows[0].is_foreground);
        let g = group(&[m], &[], &[], |_| ("a".into(), None));
        assert!(!g[0].0.windows[0].is_foreground && g[0].0.windows[0].is_minimized);
    }

    #[test]
    fn mru_orders_windows_activated_while_running_before_z_order() {
        let mut mru = Vec::new();
        touch_mru(&mut mru, 7);
        touch_mru(&mut mru, 9);
        touch_mru(&mut mru, 7);
        assert_eq!(mru, vec![7, 9]);
        assert_eq!(recency(&mru, 7, 50), 0);
        assert_eq!(recency(&mru, 9, 0), 1);
        // Never activated: after every MRU window, in z-order.
        assert!(recency(&mru, 3, 0) > recency(&mru, 9, 40));
        assert!(recency(&mru, 3, 0) < recency(&mru, 4, 1));
        for i in 0..300 {
            touch_mru(&mut mru, i);
        }
        assert_eq!(mru.len(), 256);
    }

    /// Live: prints every foreground event for `DRIFTBAR_LIVE_SECS` (default 20) s with the verdict of
    /// [`counts_as_foreground`]. `cargo test -- --ignored --nocapture live_foreground_events`
    #[test]
    #[ignore]
    fn live_foreground_events() {
        use win32::Win32::Foundation::HWND;
        use win32::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
        use win32::Win32::UI::WindowsAndMessaging::*;
        unsafe extern "system" fn cb(_h: HWINEVENTHOOK, event: u32, hwnd: HWND, obj: i32, child: i32, _t: u32, _ms: u32) {
            let root = unsafe { GetAncestor(hwnd, GA_ROOTOWNER) };
            let root = if root.0.is_null() { hwnd } else { root };
            let f = sys::facts(root);
            println!(
                "{:?} ev={event:#x} obj={obj} child={child} hwnd={:x} root={:x} class={} counts={} facts={f:?}",
                std::time::SystemTime::now(),
                hwnd.0 as isize,
                root.0 as isize,
                sys::facts(hwnd).class,
                counts_as_foreground(&f)
            );
        }
        let secs: u32 = std::env::var("DRIFTBAR_LIVE_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(20);
        unsafe {
            SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(cb), 0, 0, WINEVENT_OUTOFCONTEXT);
            SetTimer(None, 0, secs * 1000, None);
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                if msg.message == WM_TIMER {
                    break;
                }
                DispatchMessageW(&msg);
            }
        }
    }

    /// Live: every top-level window with its Alt+Tab facts and identity, plus the grouped list.
    /// `cargo test -- --ignored --nocapture live_windows`
    #[test]
    #[ignore]
    fn live_windows() {
        let _ = unsafe { win32::Win32::System::Com::CoInitializeEx(None, win32::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        for hwnd in sys::top_level_windows() {
            let f = sys::facts(hwnd);
            if !f.visible {
                continue;
            }
            let pid = sys::pid_of(hwnd);
            println!(
                "{} {:>8x} {:<28} cloak={} tool={} app={} noact={} owner={} empty={} aumid={:?} exe={:?} title={:?}",
                if alt_tab_eligible(&f) { "IN " } else { "out" },
                hwnd.0 as isize,
                f.class,
                f.cloaked as u8,
                f.tool_window as u8,
                f.app_window as u8,
                f.no_activate as u8,
                f.has_owner as u8,
                f.empty_rect as u8,
                sys::window_aumid(hwnd),
                sys::process_exe(pid).map(|e| e.rsplit('\\').next().unwrap_or("").to_string()),
                sys::title(hwnd).chars().take(40).collect::<String>(),
            );
        }
    }
}
