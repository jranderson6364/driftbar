//! Drag the dock to a spot, and it stays (SPEC-M2 #7). T17.
//!
//! # Who does what
//! - **The page** only decides that a drag starts: a left press on the dock's empty background or the clock (not an
//!   icon, which drags to reorder pins) that moves past a small threshold (`src/lib/dock/dragHandle.ts`). Then it calls
//!   `dock_drag_start` and waits for the `dock-drag` event (`{ phase: "end", dropped }`).
//! - **This module** owns the rest, so the drag works even though the dock never takes focus (no keydown reaches the
//!   page) and the pointer soon leaves the dock window:
//!   - [`crate::placement::set_drag`]`(true)`: no automatic move meanwhile;
//!   - one thread that lives only for the drag. It polls the cursor and the buttons (`GetCursorPos`,
//!     `GetAsyncKeyState`, about 60 Hz) and owns the overlay window;
//!   - Esc or the right button cancels; releasing the left button drops.
//!   - On a drop, it saves `{ mode: "fixed", spot }` for the drop's monitor, snaps with [`crate::dock_state::place`]
//!     (glide or teleport as usual), then clears the drag flag.
//!
//! # The overlay (the cheapest thing that draws outside the dock's clipped window)
//! One plain Win32 popup, no webview. It is created when the drag starts and destroyed when it ends, so nothing
//! exists at rest. Its styles are `WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW |
//! WS_EX_TOPMOST`: click-through, never focused, not in Alt+Tab, and skipped by the dock's own window lists, which
//! ignore our own process.
//! - It covers the drag's current monitor.
//! - Its window **region** is the eight spots' outlines: rings 2 px wide at the monitor's scale, with option B's pair on
//!   the side spots. The nearest spot is a filled capsule.
//! - It is painted with two GDI brushes (`FillRect` for the outlines, `FillRgn` for the nearest spot), with
//!   `LWA_ALPHA` for softness.
//! - It costs no bitmap in our process: DWM keeps the window's surface. Our cost is a window, two brushes and one
//!   region. An estimate, NOT measured.
//! - Colors are constants here because the backend can't read `tokens.css`. They mirror the dock's rim and accent
//!   (STYLE).
#![cfg_attr(not(windows), allow(dead_code))]

use crate::config::{MonitorPlacement, PlacementMode};
use crate::dock_state::{Orientation, SPOTS, Spot};
use crate::glide::Rect;
use crate::windows::Monitor;

/// The monitor under `(x, y)` (physical screen px), else the nearest one (a point in a gap between monitors).
pub fn monitor_at(monitors: &[Monitor], x: f64, y: f64) -> Option<&Monitor> {
    let inside = |m: &&Monitor| x >= m.bounds.x && x < m.bounds.right() && y >= m.bounds.y && y < m.bounds.bottom();
    monitors.iter().find(inside).or_else(|| {
        let d = |m: &Monitor| {
            let dx = (m.bounds.x - x).max(x - m.bounds.right()).max(0.0);
            let dy = (m.bounds.y - y).max(y - m.bounds.bottom()).max(0.0);
            dx * dx + dy * dy
        };
        monitors.iter().min_by(|a, b| d(a).total_cmp(&d(b)))
    })
}

/// The spots a drop can land on `m`: all eight, minus the side spots where option B's pair doesn't fit (a drop there
/// would silently become bottom middle in `dock_state::resolve`).
pub fn allowed_spots(m: &Monitor) -> Vec<Spot> {
    let pair = crate::glide::pair_fits(m);
    SPOTS.iter().copied().filter(|s| s.orientation() == Orientation::Horizontal || pair).collect()
}

fn bounds_of(rects: &[Rect]) -> Rect {
    rects.iter().skip(1).fold(rects[0], |a, r| a.union(r))
}

/// The spot on `m` whose dock (capsule bounds, `horizontal` = the horizontal dock's logical size) has its centre nearest
/// the pointer `(x, y)` (physical screen px).
pub fn nearest_spot(m: &Monitor, horizontal: (f64, f64), x: f64, y: f64) -> Spot {
    let d = |s: &Spot| {
        let b = bounds_of(&crate::placement::spot_capsules(m, *s, horizontal));
        (b.cx() - x).powi(2) + (b.cy() - y).powi(2)
    };
    allowed_spots(m).into_iter().min_by(|a, b| d(a).total_cmp(&d(b))).unwrap_or(Spot::BottomMiddle)
}

/// One outline the overlay draws: a capsule (physical screen px), filled when it belongs to the nearest spot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Target {
    pub rect: Rect,
    pub spot: Spot,
    pub filled: bool,
}

/// Everything the overlay draws on `m` with `nearest` highlighted: every allowed spot's capsules (two on the side spots).
pub fn targets(m: &Monitor, horizontal: (f64, f64), nearest: Spot) -> Vec<Target> {
    allowed_spots(m)
        .into_iter()
        .flat_map(|spot| crate::placement::spot_capsules(m, spot, horizontal).into_iter().map(move |rect| Target { rect, spot, filled: spot == nearest }))
        .collect()
}

/// How a poll of the buttons ends the drag (`None`: it goes on). Esc or the right button cancels; the left button up
/// drops. Cancel wins when both happen in one poll.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Drop,
    Cancel,
}

pub fn poll_end(left_down: bool, right_down: bool, esc_down: bool) -> Option<End> {
    if esc_down || right_down {
        Some(End::Cancel)
    } else if !left_down {
        Some(End::Drop)
    } else {
        None
    }
}

/// What a drop saves for its monitor.
pub fn fixed_entry(spot: Spot) -> MonitorPlacement {
    MonitorPlacement { mode: PlacementMode::Fixed, spot: Some(spot) }
}

/// What the Auto placement menu item saves when clicked: checking it turns automatic placement back on (keeping the
/// spot as the last one, which T15 ignores); unchecking it fixes the dock where it is now (`current`).
pub fn menu_entry(auto_now: bool, current: Spot) -> MonitorPlacement {
    if auto_now { MonitorPlacement { mode: PlacementMode::Auto, spot: Some(current) } } else { fixed_entry(current) }
}

/// "bottom right" for `bottom-right`, "left side" for the side middles.
pub fn spot_words(spot: Spot) -> &'static str {
    match spot {
        Spot::BottomLeft => "bottom left",
        Spot::BottomMiddle => "bottom middle",
        Spot::BottomRight => "bottom right",
        Spot::TopLeft => "top left",
        Spot::TopMiddle => "top middle",
        Spot::TopRight => "top right",
        Spot::LeftMiddle => "left side",
        Spot::RightMiddle => "right side",
    }
}

/// The menu item's text: "Auto placement", or "Auto placement (fixed at bottom right)" when the monitor is Fixed.
pub fn menu_label(fixed: Option<Spot>) -> String {
    match fixed {
        Some(s) => format!("Auto placement (fixed at {})", spot_words(s)),
        None => "Auto placement".into(),
    }
}

/// The `dock-drag` event payload.
#[derive(Debug, Clone, serde::Serialize)]
pub struct DragEvent {
    pub phase: &'static str,
    pub dropped: bool,
}

#[cfg(windows)]
pub use win::{dragging, start};

#[cfg(windows)]
mod win {
    use super::*;
    use crate::config::log;
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};
    use tauri::{AppHandle, Emitter};
    use win32::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, WPARAM};
    use win32::Win32::Graphics::Gdi::{
        BeginPaint, CombineRgn, CreateRectRgn, CreateRoundRectRgn, CreateSolidBrush, DeleteObject, EndPaint, FillRect, FillRgn, HGDIOBJ, HRGN,
        InvalidateRect, PAINTSTRUCT, RGN_DIFF, RGN_OR, SetWindowRgn,
    };
    use win32::Win32::System::LibraryLoader::GetModuleHandleW;
    use win32::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON};
    use win32::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos, GetSystemMetrics, LWA_ALPHA, MSG, MsgWaitForMultipleObjects, PM_REMOVE,
        PeekMessageW, QS_ALLINPUT, RegisterClassW, SM_SWAPBUTTON, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SetLayeredWindowAttributes, SetWindowPos, ShowWindow,
        TranslateMessage, WM_PAINT, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP, HWND_TOPMOST,
    };
    use win32::core::w;

    static DRAGGING: AtomicBool = AtomicBool::new(false);
    /// Outline color (the rim, soft white) and the nearest spot's fill (the accent), as GDI `0x00BBGGRR`.
    const OUTLINE: u32 = 0x00F2_F2F2;
    const NEAREST: u32 = 0x00FF_A04A;
    /// The overlay's opacity (0-255).
    const ALPHA: u8 = 150;
    /// Outline width (logical px).
    const RING: f64 = 2.0;
    /// Poll interval: about 60 Hz, only while dragging.
    const POLL: Duration = Duration::from_millis(16);
    /// A drag that somehow never ends (a lost button-up) is cancelled after this.
    const MAX_DRAG: Duration = Duration::from_secs(60);

    pub fn dragging() -> bool {
        DRAGGING.load(Ordering::SeqCst)
    }

    thread_local! {
        /// The nearest spot's capsules in window coordinates (the overlay thread only), for WM_PAINT.
        static FILL: RefCell<Vec<Rect>> = const { RefCell::new(Vec::new()) };
    }

    /// Starts a drag (the page's `dock_drag_start`). A second call while one runs is ignored.
    pub fn start(app: &AppHandle) {
        if DRAGGING.swap(true, Ordering::SeqCst) {
            return;
        }
        crate::placement::set_drag(true);
        let a = app.clone();
        let spawned = std::thread::Builder::new().name("driftbar-drag".into()).spawn(move || run(&a));
        if spawned.is_err() {
            log("drag: ERROR could not start the drag thread");
            finish(app, false);
        }
    }

    /// Clears the drag state and tells the page it ended (it swallows clicks while it thinks a drag runs).
    fn finish(app: &AppHandle, dropped: bool) {
        crate::placement::set_drag(false);
        DRAGGING.store(false, Ordering::SeqCst);
        let _ = app.emit_to("dock", "dock-drag", DragEvent { phase: "end", dropped });
    }

    /// Destroys the overlay and finishes the drag on every exit path, a panic included.
    struct Guard {
        app: AppHandle,
        hwnd: Option<HWND>,
        dropped: bool,
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            if let Some(h) = self.hwnd.take() {
                let _ = unsafe { DestroyWindow(h) };
            }
            FILL.with(|f| f.borrow_mut().clear());
            finish(&self.app, self.dropped);
        }
    }

    fn key(vk: u16) -> bool {
        (unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000) != 0
    }

    fn cursor() -> Option<(f64, f64)> {
        let mut p = POINT::default();
        unsafe { GetCursorPos(&mut p) }.ok().map(|_| (p.x as f64, p.y as f64))
    }

    fn run(app: &AppHandle) {
        let mut guard = Guard { app: app.clone(), hwnd: create_overlay(), dropped: false };
        let t0 = Instant::now();
        // GetAsyncKeyState reads the physical buttons: with swapped buttons the primary one is the physical right.
        let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
        let (primary, secondary) = if swapped { (VK_RBUTTON.0, VK_LBUTTON.0) } else { (VK_LBUTTON.0, VK_RBUTTON.0) };
        let horizontal = crate::placement::DOCK_SIZE;
        let mut shown: Option<(String, Spot)> = None;
        let mut last: Option<(Monitor, Spot)> = None;
        log("drag: started");
        // Read once: the monitors don't change during a drag (a display change mid-drag is a gap the drop survives,
        // since `dock_state::resolve` sends a gone monitor home).
        let monitors = crate::windows::monitors();
        let end = loop {
            pump();
            let Some((x, y)) = cursor() else { break End::Cancel }; // the secure desktop: no cursor
            if let Some(m) = monitor_at(&monitors, x, y) {
                let spot = nearest_spot(m, horizontal, x, y);
                if shown.as_ref() != Some(&(m.id.clone(), spot)) {
                    if let Some(h) = guard.hwnd {
                        draw(h, m, &targets(m, horizontal, spot));
                    }
                    shown = Some((m.id.clone(), spot));
                }
                last = Some((m.clone(), spot));
            }
            if let Some(e) = poll_end(key(primary), key(secondary), key(VK_ESCAPE.0)) {
                break e;
            }
            if t0.elapsed() > MAX_DRAG {
                log("drag: ERROR ran over 60 s; cancelling");
                break End::Cancel;
            }
            unsafe { MsgWaitForMultipleObjects(None, false, POLL.as_millis() as u32, QS_ALLINPUT) };
        };
        if let Some(h) = guard.hwnd.take() {
            let _ = unsafe { DestroyWindow(h) };
        }
        guard.dropped = match (end, last) {
            (End::Drop, Some((m, spot))) => {
                // Save first, so an evaluation racing the snap already sees Fixed; then snap; the guard clears the flag.
                match crate::config::set_monitor_placement(&m.id, Some(fixed_entry(spot))) {
                    Ok(()) => log(&format!("drag: dropped at {} on {} ({}x{}); fixed there", spot.name(), m.id, m.bounds.w, m.bounds.h)),
                    Err(e) => log(&format!("drag: ERROR dropped at {} on {} but saving failed: {e}", spot.name(), m.id)),
                }
                crate::dock_state::place(app, &m.id, spot);
                true
            }
            _ => {
                log("drag: cancelled");
                false
            }
        };
        drop(guard); // clears the drag flag and sends `dock-drag`
    }

    fn pump() {
        let mut msg = MSG::default();
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            let _ = unsafe { TranslateMessage(&msg) };
            unsafe { DispatchMessageW(&msg) };
        }
    }

    fn create_overlay() -> Option<HWND> {
        unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let class = w!("DriftbarDragOverlay");
            let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: hinst.into(), lpszClassName: class, ..Default::default() };
            RegisterClassW(&wc); // fails harmlessly when already registered by an earlier drag
            let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
            match CreateWindowExW(ex, class, w!("Driftbar drag targets"), WS_POPUP, 0, 0, 1, 1, None, None, Some(hinst.into()), None) {
                Ok(h) => {
                    let _ = SetLayeredWindowAttributes(h, COLORREF(0), ALPHA, LWA_ALPHA);
                    Some(h)
                }
                Err(e) => {
                    log(&format!("drag: ERROR creating the overlay: {e} (dragging without targets)"));
                    None
                }
            }
        }
    }

    /// Covers `m`, sets the region to the targets (window coordinates), and repaints.
    fn draw(h: HWND, m: &Monitor, targets: &[Target]) {
        let (ox, oy) = (m.bounds.x, m.bounds.y);
        let ring = (RING * m.scale).round().max(1.0) as i32;
        unsafe {
            let total = CreateRectRgn(0, 0, 0, 0);
            for t in targets {
                let r = t.rect.offset(-ox, -oy).round();
                let (x0, y0, x1, y1) = (r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32);
                let d = r.w.min(r.h) as i32;
                let outer = CreateRoundRectRgn(x0, y0, x1 + 1, y1 + 1, d, d);
                if !t.filled {
                    let inner = CreateRoundRectRgn(x0 + ring, y0 + ring, x1 + 1 - ring, y1 + 1 - ring, (d - 2 * ring).max(0), (d - 2 * ring).max(0));
                    CombineRgn(Some(outer), Some(outer), Some(inner), RGN_DIFF);
                    let _ = DeleteObject(HGDIOBJ(inner.0));
                }
                CombineRgn(Some(total), Some(total), Some(outer), RGN_OR);
                let _ = DeleteObject(HGDIOBJ(outer.0));
            }
            FILL.with(|f| *f.borrow_mut() = targets.iter().filter(|t| t.filled).map(|t| t.rect.offset(-ox, -oy).round()).collect());
            let _ = SetWindowPos(h, Some(HWND_TOPMOST), ox as i32, oy as i32, m.bounds.w as i32, m.bounds.h as i32, SWP_NOACTIVATE);
            // The window owns the region from here on.
            SetWindowRgn(h, Some(total), true);
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            let _ = InvalidateRect(Some(h), None, true);
        }
    }

    unsafe extern "system" fn wndproc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if msg == WM_PAINT {
            unsafe {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut ps);
                let outline = CreateSolidBrush(COLORREF(OUTLINE));
                let nearest = CreateSolidBrush(COLORREF(NEAREST));
                FillRect(dc, &ps.rcPaint, outline);
                FILL.with(|f| {
                    for r in f.borrow().iter() {
                        let d = r.w.min(r.h) as i32;
                        let rgn: HRGN = CreateRoundRectRgn(r.x as i32, r.y as i32, r.right() as i32 + 1, r.bottom() as i32 + 1, d, d);
                        let _ = FillRgn(dc, rgn, nearest);
                        let _ = DeleteObject(HGDIOBJ(rgn.0));
                    }
                });
                let _ = DeleteObject(HGDIOBJ(outline.0));
                let _ = DeleteObject(HGDIOBJ(nearest.0));
                let _ = EndPaint(h, &ps);
            }
            return LRESULT(0);
        }
        unsafe { DefWindowProcW(h, msg, w, l) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Jason's pair: m0 at 100% (2560x1440 at the origin), m1 at 175% to its left and higher (negative origin).
    fn m0() -> Monitor {
        Monitor { id: "m0".into(), bounds: Rect::new(0.0, 0.0, 2560.0, 1440.0), work: Rect::new(0.0, 0.0, 2560.0, 1440.0), scale: 1.0, primary: true }
    }
    fn m1() -> Monitor {
        Monitor { id: "m1".into(), bounds: Rect::new(-3840.0, -700.0, 3840.0, 2160.0), work: Rect::new(-3840.0, -700.0, 3840.0, 2160.0), scale: 1.75, primary: false }
    }
    const H: (f64, f64) = crate::placement::DOCK_SIZE;

    #[test]
    fn the_pointer_picks_its_monitor_or_the_nearest_one() {
        let ms = [m0(), m1()];
        assert_eq!(monitor_at(&ms, 100.0, 100.0).unwrap().id, "m0");
        assert_eq!(monitor_at(&ms, -100.0, 1000.0).unwrap().id, "m1");
        assert_eq!(monitor_at(&ms, 1000.0, 1500.0).unwrap().id, "m0", "below m0, in no monitor: the nearest");
        assert_eq!(monitor_at(&ms, -2000.0, -900.0).unwrap().id, "m1");
        assert!(monitor_at(&[], 0.0, 0.0).is_none());
    }

    /// A point near each spot (fractions of the monitor) picks that spot, on both monitors and scales.
    #[test]
    fn the_nearest_spot_follows_the_pointer_on_both_monitors() {
        let near = [
            (0.1, 0.95, Spot::BottomLeft),
            (0.5, 0.97, Spot::BottomMiddle),
            (0.9, 0.95, Spot::BottomRight),
            (0.1, 0.04, Spot::TopLeft),
            (0.5, 0.03, Spot::TopMiddle),
            (0.9, 0.04, Spot::TopRight),
            (0.02, 0.5, Spot::LeftMiddle),
            (0.98, 0.5, Spot::RightMiddle),
        ];
        for m in [m0(), m1()] {
            assert!(crate::glide::pair_fits(&m), "{}: the side spots are allowed", m.id);
            for (fx, fy, want) in near {
                let (x, y) = (m.bounds.x + fx * m.bounds.w, m.bounds.y + fy * m.bounds.h);
                assert_eq!(nearest_spot(&m, H, x, y), want, "{} at ({fx}, {fy})", m.id);
            }
        }
    }

    #[test]
    fn side_spots_are_never_targets_where_the_pair_does_not_fit() {
        let short = Monitor { id: "short".into(), bounds: Rect::new(0.0, 0.0, 1600.0, 500.0), work: Rect::new(0.0, 0.0, 1600.0, 500.0), scale: 1.0, primary: true };
        assert!(!crate::glide::pair_fits(&short));
        assert_eq!(allowed_spots(&short).len(), 6);
        assert_ne!(nearest_spot(&short, H, 2.0, 250.0), Spot::LeftMiddle);
        assert!(targets(&short, H, Spot::BottomMiddle).iter().all(|t| t.spot.orientation() == Orientation::Horizontal));
    }

    #[test]
    fn the_overlay_draws_every_spot_and_fills_only_the_nearest() {
        let m = m1();
        let t = targets(&m, H, Spot::RightMiddle);
        assert_eq!(t.len(), 6 + 2 * 2, "six horizontal docks plus option B's pair on each side");
        assert!(t.iter().all(|t| t.filled == (t.spot == Spot::RightMiddle)));
        assert_eq!(t.iter().filter(|t| t.filled).count(), 2, "the pair: main capsule and island");
        for x in &t {
            assert!(m.bounds.contains(&x.rect), "{:?} inside m1", x.rect);
        }
    }

    #[test]
    fn esc_or_the_right_button_cancels_and_releasing_drops() {
        assert_eq!(poll_end(true, false, false), None, "still dragging");
        assert_eq!(poll_end(false, false, false), Some(End::Drop));
        assert_eq!(poll_end(true, false, true), Some(End::Cancel));
        assert_eq!(poll_end(true, true, false), Some(End::Cancel));
        assert_eq!(poll_end(false, false, true), Some(End::Cancel), "cancel wins over a release in the same poll");
    }

    #[test]
    fn a_drop_saves_fixed_and_the_menu_turns_auto_back_on() {
        let dir = crate::config::tests::temp_dir("t17-drag");
        let p = dir.join("config.json");
        crate::config::set_monitor_placement_at(&p, "m1", Some(fixed_entry(Spot::TopRight))).unwrap();
        let cfg = crate::config::parse_placement(crate::config::get_at(&p, crate::config::PLACEMENT_KEY).as_ref());
        assert_eq!(crate::placement::fixed_spot(&cfg, "m1"), Some(Spot::TopRight), "T15 reads it as Fixed");
        assert_eq!(crate::placement::fixed_spot(&cfg, "m0"), None, "only that monitor");
        // Checking Auto placement clears Fixed.
        crate::config::set_monitor_placement_at(&p, "m1", Some(menu_entry(true, Spot::TopRight))).unwrap();
        let cfg = crate::config::parse_placement(crate::config::get_at(&p, crate::config::PLACEMENT_KEY).as_ref());
        assert_eq!(crate::placement::fixed_spot(&cfg, "m1"), None);
        assert_eq!(cfg["m1"].mode, PlacementMode::Auto);
        // Unchecking it fixes the dock where it is.
        assert_eq!(menu_entry(false, Spot::LeftMiddle), fixed_entry(Spot::LeftMiddle));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_menu_label_says_where_it_is_fixed() {
        assert_eq!(menu_label(None), "Auto placement");
        assert_eq!(menu_label(Some(Spot::BottomRight)), "Auto placement (fixed at bottom right)");
        assert_eq!(menu_label(Some(Spot::LeftMiddle)), "Auto placement (fixed at left side)");
    }
}
