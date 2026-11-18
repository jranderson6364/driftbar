//! Window queries (SPEC: `windows` module). The foreground maximized/fullscreen check and a WinEvent watcher that
//! reports foreground changes (T01), plus true-fullscreen detection for fullscreen safety (SPEC #3, T06).
//! Enumeration and grouping live in `window_list` (T03).
//!
//! M2 (T14):
//! - The pill and fullscreen checks are about **the dock's monitor** ([`set_dock_monitor`]), no longer the primary one.
//!   Until the dock is placed, the dock's monitor is the primary (M1 behaviour).
//! - The monitor model: [`Monitor`] (stable id, bounds, work area, scale, primary flag), [`monitors`] to enumerate them,
//!   and [`watch_displays`], which reports WM_DISPLAYCHANGE / WM_SETTINGCHANGE / WM_DPICHANGED from a hidden window.

/// A screen rectangle in physical pixels (left, top, right, bottom), like Win32 `RECT`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn contains(&self, other: &Rect) -> bool {
        self.left <= other.left && self.top <= other.top && self.right >= other.right && self.bottom >= other.bottom
    }
}

/// What the foreground window is, as far as the dock cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Foreground {
    /// No foreground window, or one we can't read. Keep the current mode.
    Unknown,
    /// One of Driftbar's own windows (its menu, a click on the dock). Keep the current mode.
    Own,
    /// A transient shell surface (Start, search, Alt+Tab, the taskbar itself). Keep the current mode.
    Shell,
    /// The desktop (Progman/WorkerW): full dock.
    Desktop,
    /// A normal app window (a maximized one covers the monitor: pill).
    App { on_dock_monitor: bool, covers_monitor: bool },
    /// A true fullscreen window (video, game, F11): nothing may draw over it.
    Fullscreen { on_dock_monitor: bool },
}

/// The raw facts about the foreground window that [`classify`] needs.
#[derive(Debug, Clone, Copy)]
pub struct Facts<'a> {
    pub class: &'a str,
    pub is_own: bool,
    pub is_zoomed: bool,
    pub is_iconic: bool,
    /// The style has neither a full caption nor a resize frame (`WS_CAPTION` / `WS_THICKFRAME`): a popup, a
    /// borderless game, or Chrome in fullscreen (it strips both).
    pub borderless: bool,
    pub rect: Rect,
    pub monitor: Rect,
    /// The window is on the monitor the dock is on (M1: the primary monitor).
    pub monitor_is_dock: bool,
}

/// Window classes that are transient shell UI rather than an app the user is working in.
const SHELL_CLASSES: &[&str] = &[
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "Windows.UI.Core.CoreWindow",
    "XamlExplorerHostIslandWindow",
    "ForegroundStaging",
    "MultitaskingViewFrame",
    "TopLevelWindowForOverflowXamlIsland",
    "NotifyIconOverflowWindow",
    "#32768", // a context menu
];
const DESKTOP_CLASSES: &[&str] = &["Progman", "WorkerW"];
/// How far inside the monitor edge a maximized window may stop and still count as covering it.
const MAX_GAP: i32 = 8;
/// How far inside each monitor edge a window may stop and still "fill" it for the fullscreen check (T07).
const FULLSCREEN_SLACK: i32 = 2;

/// `SHQueryUserNotificationState` values that mean "a fullscreen app is in front": QUNS_BUSY (2),
/// QUNS_RUNNING_D3D_FULL_SCREEN (3), QUNS_PRESENTATION_MODE (4).
pub fn quns_is_fullscreen(state: i32) -> bool {
    matches!(state, 2..=4)
}

/// Pure classification. `shell_says_fullscreen` (`SHQueryUserNotificationState`) is asked lazily, only on the
/// dock's monitor (the signal is global) and only when the other facts leave it open, because the watcher runs
/// this on every move of the foreground window.
///
/// Fullscreen needs all of: the dock's monitor (M1: the primary); not minimized; a rect that contains the whole monitor (taskbar area
/// included, no `MAX_GAP` slack, only `FULLSCREEN_SLACK` = 2 px per edge for Chrome's transient 1 px-short rect); **the shell's fullscreen signal, always** (style alone is never enough: under the
/// takeover the work area equals the monitor, so frameless apps that "maximize" themselves, such as Electron, WPF
/// `WindowStyle=None` or Qt, fill it during normal use); and, for a maximized window, also a borderless style.
/// - Chrome entering fullscreen from a maximized window keeps `WS_MAXIMIZE` (`IsZoomed` stays true; measured live:
///   style `0x170b0000`, rect == the monitor, QUNS busy), hence "maximized + borderless + signal".
/// - A normal maximized window keeps its resize frame, so it stays the pill even when the shell says busy (a false
///   "hidden" would leave no taskbar at all).
/// - On another monitor than the dock's, nothing is fullscreen here (the signal is global), so the dock stays full.
pub fn classify(f: &Facts, shell_says_fullscreen: impl FnOnce() -> bool) -> Foreground {
    if f.is_own {
        return Foreground::Own;
    }
    if DESKTOP_CLASSES.contains(&f.class) {
        return Foreground::Desktop;
    }
    if SHELL_CLASSES.contains(&f.class) {
        return Foreground::Shell;
    }
    // FULLSCREEN_SLACK: Chrome in fullscreen reported its rect 1 px short of the monitor once, right after getting
    // focus back from the search panel (measured live in T07: bottom 1799 on an 1800 px monitor). The shell signal is
    // still required, so the slack only decides whether the signal is asked.
    let slack = Rect {
        left: f.monitor.left + FULLSCREEN_SLACK,
        top: f.monitor.top + FULLSCREEN_SLACK,
        right: f.monitor.right - FULLSCREEN_SLACK,
        bottom: f.monitor.bottom - FULLSCREEN_SLACK,
    };
    let fills_monitor = f.monitor_is_dock && !f.is_iconic && f.rect.contains(&slack);
    let fullscreen = fills_monitor && (!f.is_zoomed || f.borderless) && shell_says_fullscreen();
    if fullscreen {
        return Foreground::Fullscreen { on_dock_monitor: f.monitor_is_dock };
    }
    // Maximized windows overhang their monitor by a few pixels, so "covers" is containment, not equality.
    // A zoomed window also counts when it nearly covers the monitor (Chrome leaves a 1 px gap for an
    // auto-hide taskbar), but not when it has been moved/resized while keeping the maximized flag.
    let near = Rect {
        left: f.monitor.left + MAX_GAP,
        top: f.monitor.top + MAX_GAP,
        right: f.monitor.right - MAX_GAP,
        bottom: f.monitor.bottom - MAX_GAP,
    };
    let covers_monitor = !f.is_iconic && (f.rect.contains(&f.monitor) || (f.is_zoomed && f.rect.contains(&near)));
    Foreground::App { on_dock_monitor: f.monitor_is_dock, covers_monitor }
}


// --- M2 (T14): the monitor model ------------------------------------------------------------------------------------

/// One monitor, as the placement and the glide see it. Physical px; `scale` = effective DPI / 96.
#[derive(Debug, Clone, PartialEq)]
pub struct Monitor {
    /// Stable across restarts (config key `placement`): see [`monitor_id`].
    pub id: String,
    pub bounds: crate::glide::Rect,
    pub work: crate::glide::Rect,
    pub scale: f64,
    pub primary: bool,
}

/// The stable monitor id (pure, tested): the monitor's device interface path when Windows gives one
/// (`\\?\DISPLAY#DEL40A3#...`: the physical monitor on its port, so it survives `\\.\DISPLAYn` renumbering and
/// rearranging), else the GDI device name plus the monitor's position (`\\.\DISPLAY2@-2880,-435`).
pub fn monitor_id(interface: Option<&str>, device: &str, x: i32, y: i32) -> String {
    match interface.map(str::trim).filter(|s| !s.is_empty()) {
        Some(i) => i.to_string(),
        None => format!("{device}@{x},{y}"),
    }
}

/// Primary first, then left to right (so `m0` / `m1` in logs match the spike's naming), with ids made unique (two
/// outputs reporting one interface path: the second gets `#2`).
pub fn order_monitors(mut all: Vec<Monitor>) -> Vec<Monitor> {
    all.sort_by(|a, b| b.primary.cmp(&a.primary).then(a.bounds.x.total_cmp(&b.bounds.x)).then(a.bounds.y.total_cmp(&b.bounds.y)));
    let mut seen: Vec<String> = Vec::new();
    for m in &mut all {
        let base = m.id.clone();
        let mut n = 1;
        while seen.contains(&m.id) {
            n += 1;
            m.id = format!("{base}#{n}");
        }
        seen.push(m.id.clone());
    }
    all
}

/// The dock's monitor (its full bounds, physical px), for the pill and fullscreen checks. None: the primary (M1).
static DOCK_MONITOR: std::sync::Mutex<Option<Rect>> = std::sync::Mutex::new(None);

/// Set by the glide engine whenever the dock lands on a monitor.
pub fn set_dock_monitor(bounds: Option<Rect>) {
    *DOCK_MONITOR.lock().unwrap_or_else(|e| e.into_inner()) = bounds;
}

#[cfg_attr(not(windows), allow(dead_code))]
fn dock_monitor() -> Option<Rect> {
    *DOCK_MONITOR.lock().unwrap_or_else(|e| e.into_inner())
}

/// Is a window on `monitor` (its full bounds) on the dock's monitor? `primary` is that monitor's primary flag, which
/// decides while the dock hasn't been placed (`dock` None).
pub fn is_dock_monitor(monitor: &Rect, primary: bool, dock: Option<Rect>) -> bool {
    dock.map_or(primary, |d| d == *monitor)
}

#[cfg(windows)]
pub use win::{current_foreground, monitors, watch_displays, watch_foreground};

#[cfg(windows)]
mod win {
    use super::{Facts, Foreground, Monitor, Rect, classify, dock_monitor, is_dock_monitor, monitor_id, order_monitors, quns_is_fullscreen};
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, Ordering};
    use win32::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use win32::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
    use win32::Win32::System::Threading::GetCurrentProcessId;
    use win32::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
    use win32::Win32::UI::Shell::SHQueryUserNotificationState;
    use win32::Win32::UI::WindowsAndMessaging::{
        CHILDID_SELF, DispatchMessageW, EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND,
        EVENT_SYSTEM_MINIMIZESTART, GWL_STYLE, GetClassNameW, GetForegroundWindow, GetMessageW, GetWindowLongW, GetWindowRect,
        GetWindowThreadProcessId, IsIconic, IsZoomed, MONITORINFOF_PRIMARY, MSG, OBJID_WINDOW, TranslateMessage,
        WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WS_CAPTION, WS_THICKFRAME,
    };

    type Callback = Box<dyn Fn(Foreground) + Send + Sync>;
    static CALLBACK: OnceLock<Callback> = OnceLock::new();
    /// Whether the last description was Fullscreen, so only transitions get logged.
    static WAS_FULLSCREEN: AtomicBool = AtomicBool::new(false);

    fn rect(r: RECT) -> Rect {
        Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
    }

    /// Borderless = not both caption bits (`WS_CAPTION` is `WS_BORDER | WS_DLGFRAME`) and no resize frame.
    fn is_borderless(style: u32) -> bool {
        style & WS_CAPTION.0 != WS_CAPTION.0 && style & WS_THICKFRAME.0 == 0
    }

    fn shell_state() -> Option<i32> {
        unsafe { SHQueryUserNotificationState() }.ok().map(|s| s.0)
    }

    fn describe(hwnd: HWND) -> Foreground {
        if hwnd.0.is_null() {
            return Foreground::Unknown;
        }
        unsafe {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let mut buf = [0u16; 128];
            let n = GetClassNameW(hwnd, &mut buf);
            let class = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
            let mut wr = RECT::default();
            if GetWindowRect(hwnd, &mut wr).is_err() {
                return Foreground::Unknown;
            }
            let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            if !GetMonitorInfoW(mon, &mut mi).as_bool() {
                return Foreground::Unknown;
            }
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            let facts = Facts {
                class: &class,
                is_own: pid == GetCurrentProcessId(),
                is_zoomed: IsZoomed(hwnd).as_bool(),
                is_iconic: IsIconic(hwnd).as_bool(),
                borderless: is_borderless(style),
                rect: rect(wr),
                monitor: rect(mi.rcMonitor),
                monitor_is_dock: is_dock_monitor(&rect(mi.rcMonitor), mi.dwFlags & MONITORINFOF_PRIMARY != 0, dock_monitor()),
            };
            let mut quns = None;
            let fg = classify(&facts, || {
                quns = shell_state();
                quns.is_some_and(quns_is_fullscreen)
            });
            let is_fullscreen = matches!(fg, Foreground::Fullscreen { .. });
            if WAS_FULLSCREEN.swap(is_fullscreen, Ordering::Relaxed) != is_fullscreen {
                crate::config::log(&format!(
                    "fullscreen {}: {fg:?} class={class} zoomed={} iconic={} style={style:#010x} borderless={} rect={:?} monitor={:?} quns={quns:?}",
                    if is_fullscreen { "on" } else { "off" },
                    facts.is_zoomed,
                    facts.is_iconic,
                    facts.borderless,
                    facts.rect,
                    facts.monitor,
                ));
            }
            fg
        }
    }

    pub fn current_foreground() -> Foreground {
        describe(unsafe { GetForegroundWindow() })
    }

    unsafe extern "system" fn on_event(_h: HWINEVENTHOOK, event: u32, hwnd: HWND, id_object: i32, id_child: i32, _t: u32, _ms: u32) {
        // Cheap rejects first: LOCATIONCHANGE also fires for carets and the cursor.
        if id_object != OBJID_WINDOW.0 || id_child != CHILDID_SELF as i32 {
            return;
        }
        let fg = unsafe { GetForegroundWindow() };
        if event == EVENT_OBJECT_LOCATIONCHANGE && hwnd != fg {
            return;
        }
        if let Some(cb) = CALLBACK.get() {
            cb(describe(fg));
        }
    }

    /// Starts a thread that calls `cb` whenever the foreground window changes, moves, resizes,
    /// minimizes or restores. Event-driven (WinEvent hooks), nothing polls. Going fullscreen resizes the window
    /// (and strips its frame), so it arrives as a LOCATIONCHANGE on the foreground window.
    pub fn watch_foreground(cb: impl Fn(Foreground) + Send + Sync + 'static) {
        if CALLBACK.set(Box::new(cb)).is_err() {
            return;
        }
        std::thread::Builder::new()
            .name("driftbar-foreground".into())
            .spawn(|| unsafe {
                let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
                SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(on_event), 0, 0, flags);
                SetWinEventHook(EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND, None, Some(on_event), 0, 0, flags);
                SetWinEventHook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, None, Some(on_event), 0, 0, flags);
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            })
            .expect("spawn foreground watcher");
    }


    /// Every monitor now (primary first, then left to right). Cheap; called at layout, at each glide start and after
    /// a display change.
    pub fn monitors() -> Vec<Monitor> {
        use win32::Win32::Foundation::LPARAM;
        use win32::Win32::Graphics::Gdi::{DISPLAY_DEVICEW, EnumDisplayDevicesW, EnumDisplayMonitors, HDC, HMONITOR, MONITORINFOEXW};
        use win32::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
        use win32::core::{BOOL, PCWSTR};
        fn r(r: RECT) -> crate::glide::Rect {
            crate::glide::Rect::new(r.left as f64, r.top as f64, (r.right - r.left) as f64, (r.bottom - r.top) as f64)
        }
        fn wstr(buf: &[u16]) -> String {
            String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())])
        }
        unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
            let out = unsafe { &mut *(data.0 as *mut Vec<Monitor>) };
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if unsafe { GetMonitorInfoW(m, &mut info as *mut _ as *mut MONITORINFO) }.as_bool() {
                let (mut dx, mut dy) = (96u32, 96u32);
                let _ = unsafe { GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) };
                let device = wstr(&info.szDevice);
                // The monitor on this adapter output, asked for its device interface path (EDD_GET_DEVICE_INTERFACE_NAME).
                let mut dd = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
                let iface = unsafe { EnumDisplayDevicesW(PCWSTR(info.szDevice.as_ptr()), 0, &mut dd, 1) }.as_bool().then(|| wstr(&dd.DeviceID));
                let mi = info.monitorInfo;
                out.push(Monitor {
                    id: monitor_id(iface.as_deref(), &device, mi.rcMonitor.left, mi.rcMonitor.top),
                    bounds: r(mi.rcMonitor),
                    work: r(mi.rcWork),
                    scale: if dx == 0 { 1.0 } else { dx as f64 / 96.0 },
                    primary: mi.dwFlags & MONITORINFOF_PRIMARY != 0,
                });
            }
            BOOL(1)
        }
        let mut all: Vec<Monitor> = Vec::new();
        unsafe {
            let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut all as *mut _ as isize));
        }
        order_monitors(all)
    }

    type DisplayCallback = Box<dyn Fn(&'static str) + Send + Sync>;
    static DISPLAY_CALLBACK: OnceLock<DisplayCallback> = OnceLock::new();

    unsafe extern "system" fn display_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        use win32::Win32::UI::WindowsAndMessaging::{DefWindowProcW, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_SETTINGCHANGE};
        let why = match msg {
            WM_DISPLAYCHANGE => Some("WM_DISPLAYCHANGE"),
            WM_DPICHANGED => Some("WM_DPICHANGED"),
            WM_SETTINGCHANGE => Some("WM_SETTINGCHANGE"),
            _ => None,
        };
        if let (Some(why), Some(cb)) = (why, DISPLAY_CALLBACK.get()) {
            cb(why);
        }
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }

    /// Calls `cb` (on the watcher's own thread) on every display change, scaling change or settings change (the work
    /// area changes arrive as WM_SETTINGCHANGE / SPI_SETWORKAREA). A hidden top-level window gets the broadcasts
    /// (message-only windows don't). Event-driven: the thread blocks in GetMessage, nothing ticks. Callers debounce.
    pub fn watch_displays(cb: impl Fn(&'static str) + Send + Sync + 'static) {
        if DISPLAY_CALLBACK.set(Box::new(cb)).is_err() {
            return;
        }
        std::thread::Builder::new()
            .name("driftbar-displays".into())
            .spawn(|| unsafe {
                use win32::Win32::System::LibraryLoader::GetModuleHandleW;
                use win32::Win32::UI::WindowsAndMessaging::{CreateWindowExW, RegisterClassW, WINDOW_EX_STYLE, WNDCLASSW, WS_POPUP};
                use win32::core::w;
                let hinst = GetModuleHandleW(None).unwrap_or_default();
                let class = w!("DriftbarDisplayWatcher");
                let wc = WNDCLASSW { lpfnWndProc: Some(display_proc), hInstance: hinst.into(), lpszClassName: class, ..Default::default() };
                RegisterClassW(&wc);
                if let Err(e) = CreateWindowExW(WINDOW_EX_STYLE(0), class, w!("Driftbar display watcher"), WS_POPUP, 0, 0, 0, 0, None, None, Some(hinst.into()), None) {
                    crate::config::log(&format!("ERROR creating the display watcher window: {e}"));
                    return;
                }
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            })
            .expect("spawn display watcher");
    }

    #[cfg(test)]
    mod tests {
        use super::is_borderless;

        // Styles as the live run's log lines report them (see tasks/handoff/T06.md).
        const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000; // caption + sysmenu + thickframe + min/max box
        const WS_POPUP_VISIBLE: u32 = 0x9000_0000;

        #[test]
        fn borderless_style_bits() {
            assert!(!is_borderless(WS_OVERLAPPEDWINDOW | 0x1000_0000));
            assert!(is_borderless(WS_POPUP_VISIBLE));
            assert!(!is_borderless(0x0004_0000), "a resize frame alone is not borderless");
            assert!(is_borderless(0x0080_0000), "WS_BORDER alone (no dialog frame) is borderless");
            // Measured live: Chrome maximized and Chrome in fullscreen from maximized.
            assert!(!is_borderless(0x17cf_0000));
            assert!(is_borderless(0x170b_0000));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MON: Rect = Rect { left: 0, top: 0, right: 1920, bottom: 1080 };
    const SECOND: Rect = Rect { left: 1920, top: 0, right: 3840, bottom: 1080 };
    const HALF: Rect = Rect { left: 100, top: 100, right: 900, bottom: 700 };
    // A maximized window overhangs the monitor by its resize border.
    const MAXED: Rect = Rect { left: -8, top: -8, right: 1928, bottom: 1088 };

    fn facts(class: &str, zoomed: bool, iconic: bool, borderless: bool, rect: Rect) -> Facts<'_> {
        Facts { class, is_own: false, is_zoomed: zoomed, is_iconic: iconic, borderless, rect, monitor: MON, monitor_is_dock: true }
    }

    /// Classify with a shell state that must not be asked for.
    fn no_quns(f: &Facts) -> Foreground {
        classify(f, || panic!("shell state asked for {f:?}"))
    }

    const PILL: Foreground = Foreground::App { on_dock_monitor: true, covers_monitor: true };
    const FULL_PRIMARY: Foreground = Foreground::Fullscreen { on_dock_monitor: true };

    // --- T01 behavior, kept ---

    #[test]
    fn zoomed_window_covers_monitor() {
        assert_eq!(no_quns(&facts("Chrome_WidgetWin_1", true, false, false, MAXED)), PILL);
    }

    #[test]
    fn restored_window_does_not_cover() {
        let f = facts("Notepad", false, false, false, HALF);
        assert_eq!(no_quns(&f), Foreground::App { on_dock_monitor: true, covers_monitor: false });
    }

    #[test]
    fn zoomed_with_autohide_gap_still_covers() {
        // Chrome maximized over an auto-hide taskbar stops 1 px short of the bottom edge.
        let gap = Rect { left: -8, top: -8, right: 1928, bottom: 1079 };
        assert_eq!(no_quns(&facts("Chrome_WidgetWin_1", true, false, false, gap)), PILL);
    }

    #[test]
    fn zoomed_flag_on_a_small_window_does_not_cover() {
        // Seen in T01 testing: MoveWindow on a maximized Notepad keeps IsZoomed() true at 700 x 500.
        let moved = Rect { left: 100, top: 80, right: 800, bottom: 580 };
        assert_eq!(no_quns(&facts("Notepad", true, false, false, moved)), Foreground::App { on_dock_monitor: true, covers_monitor: false });
    }

    #[test]
    fn minimized_window_does_not_cover() {
        let f = facts("Notepad", true, true, false, MAXED);
        assert_eq!(no_quns(&f), Foreground::App { on_dock_monitor: true, covers_monitor: false });
        // Even a minimized borderless fullscreen game is not fullscreen.
        let g = facts("UnityWndClass", false, true, true, MON);
        assert_eq!(no_quns(&g), Foreground::App { on_dock_monitor: true, covers_monitor: false });
    }

    #[test]
    fn desktop_shell_and_own_windows_are_recognised() {
        assert_eq!(no_quns(&facts("Progman", false, false, true, MON)), Foreground::Desktop);
        assert_eq!(no_quns(&facts("WorkerW", false, false, true, MON)), Foreground::Desktop);
        assert_eq!(no_quns(&facts("Windows.UI.Core.CoreWindow", false, false, true, MON)), Foreground::Shell);
        assert_eq!(no_quns(&facts("Shell_TrayWnd", false, false, true, MON)), Foreground::Shell);
        let own = Facts { is_own: true, ..facts("anything", false, false, true, MON) };
        assert_eq!(no_quns(&own), Foreground::Own);
    }

    // --- T06 fixtures: fullscreen safety ---

    #[test]
    fn youtube_fullscreen_in_chrome_is_fullscreen() {
        // From a restored Chrome window (measured live: F11 gives style 0x160b0000, not zoomed, rect == the monitor,
        // QUNS 2).
        assert_eq!(classify(&facts("Chrome_WidgetWin_1", false, false, true, MON), || quns_is_fullscreen(2)), FULL_PRIMARY);
    }

    #[test]
    fn a_frameless_app_filling_the_monitor_needs_the_shell_signal() {
        // Under the takeover the work area is the whole monitor, so a frameless Electron / WPF WindowStyle=None / Qt
        // app that "maximizes" itself (not zoomed) fills it during normal use: never hidden on style alone.
        let f = facts("HwndWrapper[App;;]", false, false, true, MON);
        assert_eq!(classify(&f, || quns_is_fullscreen(5)), Foreground::App { on_dock_monitor: true, covers_monitor: true });
        assert_eq!(classify(&f, || quns_is_fullscreen(2)), FULL_PRIMARY);
    }

    #[test]
    fn youtube_fullscreen_from_maximized_chrome_is_fullscreen() {
        // Measured live on the 2880x1800 primary: element fullscreen from a maximized Chrome keeps IsZoomed() true,
        // style 0x170b0000 (WS_MAXIMIZE, no WS_CAPTION / WS_THICKFRAME), rect == the monitor, QUNS 2 (busy).
        let mon = Rect { left: 0, top: 0, right: 2880, bottom: 1800 };
        let f = Facts { monitor: mon, ..facts("Chrome_WidgetWin_1", true, false, true, mon) };
        assert_eq!(classify(&f, || quns_is_fullscreen(2)), FULL_PRIMARY);
        // Same facts with the shell not reporting fullscreen: the pill (never hidden on style alone when maximized).
        assert_eq!(classify(&f, || quns_is_fullscreen(5)), PILL);
    }

    #[test]
    fn maximized_chrome_is_pill_not_fullscreen() {
        // Measured live: maximized Chrome is style 0x17cf0000 (frame kept), rect overhangs by 12 px, QUNS 5.
        let mon = Rect { left: 0, top: 0, right: 2880, bottom: 1800 };
        let maxed = Rect { left: -12, top: -12, right: 2892, bottom: 1812 };
        let f = Facts { monitor: mon, ..facts("Chrome_WidgetWin_1", true, false, false, maxed) };
        assert_eq!(no_quns(&f), PILL);
        assert_eq!(no_quns(&facts("Chrome_WidgetWin_1", true, false, false, MAXED)), PILL);
    }

    #[test]
    fn borderless_game_is_fullscreen() {
        // Borderless fullscreen games make the shell report busy (QUNS 2) or D3D fullscreen (3).
        assert_eq!(classify(&facts("UnityWndClass", false, false, true, MON), || quns_is_fullscreen(2)), FULL_PRIMARY);
        // A borderless window that overhangs the monitor still fills it.
        let over = Rect { left: -1, top: -1, right: 1921, bottom: 1081 };
        assert_eq!(classify(&facts("UnrealWindow", false, false, true, over), || quns_is_fullscreen(3)), FULL_PRIMARY);
    }

    #[test]
    fn maximized_frameless_window_filling_the_monitor_is_pill() {
        // Electron/CEF frameless apps maximized under the takeover (full work area): zoomed, no caption, rect == monitor.
        // Style alone never hides a maximized window; only if Windows also reports fullscreen.
        assert_eq!(classify(&facts("Chrome_WidgetWin_1", true, false, true, MON), || false), PILL);
    }

    #[test]
    fn exclusive_d3d_fullscreen_uses_the_shell_signal() {
        // An exclusive-mode game that keeps a caption style: only the shell's state says fullscreen.
        let f = facts("SDL_app", false, false, false, MON);
        assert_eq!(classify(&f, || true), FULL_PRIMARY);
        assert_eq!(classify(&f, || false), PILL);
    }

    #[test]
    fn a_borderless_window_short_of_the_taskbar_area_is_not_fullscreen() {
        // A borderless window sized to the work area (taskbar visible) is not "fullscreen".
        let work = Rect { left: 0, top: 0, right: 1920, bottom: 1032 };
        assert_eq!(no_quns(&facts("Chrome_WidgetWin_1", false, false, true, work)), Foreground::App { on_dock_monitor: true, covers_monitor: false });
        // A small borderless popup (a splash screen) is not either.
        assert_eq!(no_quns(&facts("SplashWnd", false, false, true, HALF)), Foreground::App { on_dock_monitor: true, covers_monitor: false });
    }

    #[test]
    fn fullscreen_on_the_secondary_monitor_leaves_the_primary_alone() {
        // The global shell signal isn't asked on the secondary monitor; the window is an App there (dock stays full).
        let f = Facts { monitor: SECOND, monitor_is_dock: false, ..facts("Chrome_WidgetWin_1", false, false, true, SECOND) };
        assert_eq!(no_quns(&f), Foreground::App { on_dock_monitor: false, covers_monitor: true });
    }

    #[test]
    fn fullscreen_chrome_reporting_1px_short_is_still_fullscreen() {
        // Measured live (T07): after Esc on the search panel over fullscreen Chrome, one LOCATIONCHANGE read
        // style 0x170b0000 (zoomed, borderless), rect bottom 1799 on the 2880x1800 primary. It must not become the pill.
        let mon = Rect { left: 0, top: 0, right: 2880, bottom: 1800 };
        let short = Rect { left: 0, top: 0, right: 2880, bottom: 1799 };
        let f = Facts { monitor: mon, ..facts("Chrome_WidgetWin_1", true, false, true, short) };
        assert_eq!(classify(&f, || quns_is_fullscreen(2)), FULL_PRIMARY);
        // The shell signal is still required: without it, the same rect is the pill.
        assert_eq!(classify(&f, || quns_is_fullscreen(5)), PILL);
        // Not zoomed (F11 from a restored window), 2 px short on every side: still fullscreen with the signal.
        let two = Rect { left: 2, top: 2, right: 2878, bottom: 1798 };
        assert_eq!(classify(&Facts { monitor: mon, ..facts("Chrome_WidgetWin_1", false, false, true, two) }, || quns_is_fullscreen(2)), FULL_PRIMARY);
        // 3 px short is beyond the slack: the signal isn't even asked.
        let three = Rect { left: 0, top: 0, right: 2880, bottom: 1797 };
        assert_eq!(no_quns(&Facts { monitor: mon, ..facts("Chrome_WidgetWin_1", false, false, true, three) }), Foreground::App { on_dock_monitor: true, covers_monitor: false });
    }

    #[test]
    fn a_maximized_normal_window_is_still_the_pill_with_the_slack() {
        // A framed maximized window is never fullscreen (it keeps its resize frame), whatever the shell says.
        let f = facts("Notepad", true, false, false, MAXED);
        assert_eq!(classify(&f, || quns_is_fullscreen(2)), PILL);
        assert_eq!(no_quns(&f), PILL);
        // ...including one that stops 1 px short (Chrome over an auto-hide taskbar).
        let gap = Rect { left: -8, top: -8, right: 1928, bottom: 1079 };
        assert_eq!(classify(&facts("Chrome_WidgetWin_1", true, false, false, gap), || quns_is_fullscreen(2)), PILL);
    }


    // --- T14: the monitor model and the dock's monitor ---

    fn mon(id: &str, x: f64, primary: bool) -> Monitor {
        let r = crate::glide::Rect::new(x, 0.0, 1920.0, 1080.0);
        Monitor { id: id.into(), bounds: r, work: r, scale: 1.0, primary }
    }

    #[test]
    fn monitor_id_prefers_the_interface_path() {
        assert_eq!(monitor_id(Some(r"\\?\DISPLAY#DEL40A3#5&1&UID4353"), r"\\.\DISPLAY1", 0, 0), r"\\?\DISPLAY#DEL40A3#5&1&UID4353");
        assert_eq!(monitor_id(Some("  "), r"\\.\DISPLAY2", -2880, -435), r"\\.\DISPLAY2@-2880,-435");
        assert_eq!(monitor_id(None, r"\\.\DISPLAY2", -2880, -435), r"\\.\DISPLAY2@-2880,-435");
    }

    #[test]
    fn monitors_are_primary_first_then_left_to_right_with_unique_ids() {
        let all = order_monitors(vec![mon("b", 1920.0, false), mon("x", -2880.0, false), mon("p", 0.0, true), mon("x", 3840.0, false)]);
        let ids: Vec<&str> = all.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["p", "x", "b", "x#2"]);
    }

    #[test]
    fn the_dock_monitor_decides_pill_and_fullscreen_once_placed() {
        // Unplaced: the primary (M1). Placed on SECOND: only windows on SECOND count.
        assert!(is_dock_monitor(&MON, true, None));
        assert!(!is_dock_monitor(&SECOND, false, None));
        assert!(is_dock_monitor(&SECOND, false, Some(SECOND)));
        assert!(!is_dock_monitor(&MON, true, Some(SECOND)));
        // A maximized window on the dock's (secondary) monitor gives the pill; fullscreen there hides the dock.
        let f = Facts { monitor: SECOND, monitor_is_dock: is_dock_monitor(&SECOND, false, Some(SECOND)), ..facts("Notepad", true, false, false, Rect { left: 1912, top: -8, right: 3848, bottom: 1088 }) };
        assert_eq!(no_quns(&f), PILL);
        let g = Facts { monitor: SECOND, monitor_is_dock: true, ..facts("Chrome_WidgetWin_1", false, false, true, SECOND) };
        assert_eq!(classify(&g, || quns_is_fullscreen(2)), FULL_PRIMARY);
    }

    #[test]
    fn quns_states() {
        // QUNS_NOT_PRESENT=1, BUSY=2, D3D=3, PRESENTATION=4, ACCEPTS_NOTIFICATIONS=5, QUIET_TIME=6, APP=7
        let on: Vec<i32> = (0..=8).filter(|&s| quns_is_fullscreen(s)).collect();
        assert_eq!(on, vec![2, 3, 4]);
    }
}
