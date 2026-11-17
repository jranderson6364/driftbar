//! Window queries (SPEC: `windows` module). T01 only needs the foreground maximized/fullscreen check
//! and a WinEvent watcher that reports foreground changes; enumeration and grouping come later.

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
    /// A normal app window.
    App { on_primary: bool, covers_monitor: bool },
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

/// Pure classification from the raw facts about the foreground window.
pub fn classify(class: &str, is_own: bool, is_zoomed: bool, is_iconic: bool, rect: Rect, monitor: Rect, monitor_primary: bool) -> Foreground {
    if is_own {
        return Foreground::Own;
    }
    if DESKTOP_CLASSES.contains(&class) {
        return Foreground::Desktop;
    }
    if SHELL_CLASSES.contains(&class) {
        return Foreground::Shell;
    }
    // Maximized windows overhang their monitor by a few pixels, so "covers" is containment, not equality.
    // A zoomed window also counts when it nearly covers the monitor (Chrome leaves a 1 px gap for an
    // auto-hide taskbar), but not when it has been moved/resized while keeping the maximized flag.
    let near = Rect {
        left: monitor.left + MAX_GAP,
        top: monitor.top + MAX_GAP,
        right: monitor.right - MAX_GAP,
        bottom: monitor.bottom - MAX_GAP,
    };
    let covers_monitor = !is_iconic && (rect.contains(&monitor) || (is_zoomed && rect.contains(&near)));
    Foreground::App { on_primary: monitor_primary, covers_monitor }
}

#[cfg(windows)]
pub use win::{current_foreground, watch_foreground};

#[cfg(windows)]
mod win {
    use super::{Foreground, Rect, classify};
    use std::sync::OnceLock;
    use win32::Win32::Foundation::{HWND, RECT};
    use win32::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
    use win32::Win32::System::Threading::GetCurrentProcessId;
    use win32::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
    use win32::Win32::UI::WindowsAndMessaging::{
        CHILDID_SELF, DispatchMessageW, EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND,
        EVENT_SYSTEM_MINIMIZESTART, GetClassNameW, GetForegroundWindow, GetMessageW, GetWindowRect, GetWindowThreadProcessId,
        IsIconic, IsZoomed, MONITORINFOF_PRIMARY, MSG, OBJID_WINDOW, TranslateMessage, WINEVENT_OUTOFCONTEXT,
        WINEVENT_SKIPOWNPROCESS,
    };

    type Callback = Box<dyn Fn(Foreground) + Send + Sync>;
    static CALLBACK: OnceLock<Callback> = OnceLock::new();

    fn rect(r: RECT) -> Rect {
        Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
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
            classify(
                &class,
                pid == GetCurrentProcessId(),
                IsZoomed(hwnd).as_bool(),
                IsIconic(hwnd).as_bool(),
                rect(wr),
                rect(mi.rcMonitor),
                mi.dwFlags & MONITORINFOF_PRIMARY != 0,
            )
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
    /// minimizes or restores. Event-driven (WinEvent hooks), nothing polls.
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
}

#[cfg(test)]
mod tests {
    use super::*;

    const MON: Rect = Rect { left: 0, top: 0, right: 1920, bottom: 1080 };
    const HALF: Rect = Rect { left: 100, top: 100, right: 900, bottom: 700 };
    // A maximized window overhangs the monitor by its resize border.
    const MAXED: Rect = Rect { left: -8, top: -8, right: 1928, bottom: 1088 };

    #[test]
    fn zoomed_window_covers_monitor() {
        assert_eq!(classify("Chrome_WidgetWin_1", false, true, false, MAXED, MON, true), Foreground::App { on_primary: true, covers_monitor: true });
    }

    #[test]
    fn borderless_fullscreen_covers_monitor_without_zoom() {
        assert_eq!(classify("UnityWndClass", false, false, false, MON, MON, true), Foreground::App { on_primary: true, covers_monitor: true });
    }

    #[test]
    fn restored_window_does_not_cover() {
        assert_eq!(classify("Notepad", false, false, false, HALF, MON, true), Foreground::App { on_primary: true, covers_monitor: false });
    }

    #[test]
    fn zoomed_with_autohide_gap_still_covers() {
        // Chrome maximized over an auto-hide taskbar stops 1 px short of the bottom edge.
        let gap = Rect { left: -8, top: -8, right: 1928, bottom: 1079 };
        assert_eq!(classify("Chrome_WidgetWin_1", false, true, false, gap, MON, true), Foreground::App { on_primary: true, covers_monitor: true });
    }

    #[test]
    fn zoomed_flag_on_a_small_window_does_not_cover() {
        // Seen in T01 testing: MoveWindow on a maximized Notepad keeps IsZoomed() true at 700 x 500.
        let moved = Rect { left: 100, top: 80, right: 800, bottom: 580 };
        assert_eq!(classify("Notepad", false, true, false, moved, MON, true), Foreground::App { on_primary: true, covers_monitor: false });
    }

    #[test]
    fn minimized_window_does_not_cover() {
        assert_eq!(classify("Notepad", false, true, true, MAXED, MON, true), Foreground::App { on_primary: true, covers_monitor: false });
    }

    #[test]
    fn desktop_shell_and_own_windows_are_recognised() {
        assert_eq!(classify("Progman", false, false, false, MON, MON, true), Foreground::Desktop);
        assert_eq!(classify("WorkerW", false, false, false, MON, MON, true), Foreground::Desktop);
        assert_eq!(classify("Windows.UI.Core.CoreWindow", false, false, false, MON, MON, true), Foreground::Shell);
        assert_eq!(classify("Shell_TrayWnd", false, false, false, MON, MON, true), Foreground::Shell);
        assert_eq!(classify("anything", true, true, false, MAXED, MON, true), Foreground::Own);
    }
}
