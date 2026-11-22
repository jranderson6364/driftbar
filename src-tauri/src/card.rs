//! The glance hover cards' window (`card`, SPEC-M3 #2, #3, #5; STYLE "Glances"). Stub by T23; built by T26.
//!
//! A third window from `tauri.conf.json` (transparent, no decorations, always on top, hidden, never focused at launch,
//! skip taskbar), route `src/routes/card/+page.svelte`. It is placed with search's shared "beside the dock" placement
//! ([`crate::search::place_beside_dock`], with `along` set to the hovered line or tile). Alt+F4 hides it, never closes
//! it (lib.rs `close_action`); the dock is then told (`card-hidden`), so its hover state forgets the card.
//!
//! # Frozen by T23 (TS mirror in `src/lib/ipc/glance.ts`)
//! Commands (prefix `card_`, routed by lib.rs):
//! - `card_show(kind: "event" | "task", anchor: CardAnchor)`: show the card beside the dock, next to `anchor`.
//! - `card_hide()`.
//!
//! # The show handshake (T26; the event names are also in `src/lib/dock/glance/cardLink.ts`)
//! 1. `card_show` bumps the sequence number, remembers where the card goes and sends `card-kind {seq, kind}` to the
//!    card window. The window stays hidden, so it never shows the previous card or a wrong size.
//! 2. The page renders that card and reports `card-painted {seq, height}` (logical px) once it has painted.
//! 3. For the current `seq` only: size the window to the card and place it beside the dock (the shared placement),
//!    clip it to the card's rounded rect (like search's `search_set_shape`), and show it **without activating** it
//!    (`SW_SHOWNOACTIVATE`; the window also has `WS_EX_NOACTIVATE`, so clicking Choose doesn't take the focus from the
//!    app in front). A later paint with the same `seq` (a `glance` update while open) resizes it in place.
//!
//! `card_hide` bumps the sequence too, so a paint still in flight can't show a card that was already hidden.
//! The dock decides when to hide (`CardHover`: the collapse delay after the pointer left both the line and the card).

use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use tauri::ipc::Invoke;
use tauri::{AppHandle, Emitter, Listener, Manager, Wry};

pub const WINDOW: &str = "card";
/// card → backend: the card painted at a height (cardLink.ts `CARD_PAINTED`).
const EVENT_PAINTED: &str = "card-painted";
/// backend → card: render this kind (cardLink.ts `CARD_KIND`).
const EVENT_KIND: &str = "card-kind";
/// backend → dock: the card was hidden by something other than the dock (cardLink.ts `CARD_HIDDEN`).
const EVENT_HIDDEN: &str = "card-hidden";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CardKind {
    Event,
    Task,
}

impl CardKind {
    fn name(self) -> &'static str {
        match self {
            CardKind::Event => "event",
            CardKind::Task => "task",
        }
    }
}

/// The hovered line or tile in the **dock window's** logical px (the element's `getBoundingClientRect()`, which
/// already includes the dock scale `--dock-k`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CardAnchor {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// The card's width, logical px (`--glance-card-w`).
pub const CARD_W: f64 = 300.0;
/// The card's corner radius, logical px (`--tip-r`): the window region's.
const CARD_R: f64 = 12.0;
/// The gap between the dock and the card, logical px (search's gap).
const GAP: f64 = 12.0;
/// A painted height outside this range is a bug on the page; clamp it so the window stays usable.
const MIN_H: f64 = 40.0;
const MAX_H: f64 = 600.0;

#[derive(Debug, Clone, Copy, Serialize)]
struct KindMsg {
    seq: u64,
    kind: CardKind,
}

#[derive(Debug, Clone, Copy, Deserialize)]
struct Painted {
    seq: u64,
    height: f64,
}

/// The current request: `seq` grows with every show and hide.
#[derive(Debug, Clone, Copy, Default)]
struct State {
    seq: u64,
    /// The request being shown (kind, `along`); None after a hide.
    want: Option<(CardKind, Option<(f64, f64)>)>,
    /// The height the window was last sized to for this `seq` (None until shown).
    shown_h: Option<f64>,
}

static STATE: Mutex<State> = Mutex::new(State { seq: 0, want: None, shown_h: None });

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Excludes the card from screen capture, like placement does for the dock and search (its capture must never see
/// Driftbar's own windows as screen content), makes it a no-activate window, and listens for the page's paints.
pub fn init(app: &AppHandle) {
    let Some(w) = app.get_webview_window(WINDOW) else {
        crate::config::log("card: ERROR no card window");
        return;
    };
    let w2 = w.clone();
    let _ = app.run_on_main_thread(move || {
        exclude_from_capture(&w2);
        no_activate(&w2);
    });
    let h = app.clone();
    w.on_window_event(move |e| {
        if let tauri::WindowEvent::CloseRequested { .. } = e {
            // lib.rs hides it (close_action). Forget the request and tell the dock.
            forget();
            let _ = h.emit_to("dock", EVENT_HIDDEN, ());
            crate::config::log("card: hidden (close)");
        }
    });
    let h = app.clone();
    app.listen(EVENT_PAINTED, move |e| match serde_json::from_str::<Painted>(e.payload()) {
        Ok(p) => {
            let h2 = h.clone();
            let _ = h.run_on_main_thread(move || on_painted(&h2, p));
        }
        Err(err) => crate::config::log(&format!("card: ERROR bad paint report: {err}")),
    });
}

/// Ends the current request (a hide by any path); returns what was wanted.
fn forget() -> Option<(CardKind, Option<(f64, f64)>)> {
    let mut s = state();
    s.seq += 1;
    s.shown_h = None;
    s.want.take()
}

#[cfg(windows)]
fn exclude_from_capture(w: &tauri::WebviewWindow) {
    use win32::Win32::Foundation::HWND;
    use win32::Win32::UI::WindowsAndMessaging::{GetWindowDisplayAffinity, SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE};
    let Ok(h) = w.hwnd() else { return };
    let hwnd = HWND(h.0);
    let set = unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) };
    let mut got = 0u32;
    let read = unsafe { GetWindowDisplayAffinity(hwnd, &mut got) };
    let ok = set.is_ok() && read.is_ok() && got == WDA_EXCLUDEFROMCAPTURE.0;
    crate::config::log(&format!("card: excluded from capture: {}", if ok { "EXCLUDED" } else { "NOT excluded" }));
}

#[cfg(not(windows))]
fn exclude_from_capture(_w: &tauri::WebviewWindow) {}

/// `WS_EX_NOACTIVATE`: clicks in the card (Choose, an event) don't activate it, so the app in front keeps the focus.
#[cfg(windows)]
fn no_activate(w: &tauri::WebviewWindow) {
    use win32::Win32::Foundation::HWND;
    use win32::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GetWindowLongPtrW, SetWindowLongPtrW, WS_EX_NOACTIVATE};
    let Ok(h) = w.hwnd() else { return };
    let hwnd = HWND(h.0);
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE.0 as isize);
    }
}

#[cfg(not(windows))]
fn no_activate(_w: &tauri::WebviewWindow) {}

/// Places the hidden card beside the dock, centred on `along` (physical screen px on the dock's long axis), `height`
/// logical px tall.
pub(crate) fn place(app: &AppHandle, height: f64, along: Option<(f64, f64)>) -> Result<(), String> {
    let w = app.get_webview_window(WINDOW).ok_or("card window missing")?;
    crate::search::place_beside_dock(app, &w, CARD_W, &move |_, _, _| height, GAP, along)
}

/// The anchor's span on the dock's long axis in physical screen px: (start, length). `origin` is the dock window's
/// client origin on the screen (physical px), `scale` its scale factor.
fn along_for(origin: (f64, f64), scale: f64, a: CardAnchor, vertical: bool) -> (f64, f64) {
    if vertical { (origin.1 + a.y * scale, a.h * scale) } else { (origin.0 + a.x * scale, a.w * scale) }
}

/// Whether a paint report applies: only to the current request, while it is wanted.
fn accept(s: &State, seq: u64) -> bool {
    s.want.is_some() && s.seq == seq
}

fn on_painted(app: &AppHandle, p: Painted) {
    let h = p.height.clamp(MIN_H, MAX_H);
    let (kind, along, first) = {
        let mut s = state();
        if !accept(&s, p.seq) {
            return;
        }
        let Some((kind, along)) = s.want else { return };
        if s.shown_h.is_some_and(|old| (old - h).abs() < 0.5) {
            return;
        }
        let first = s.shown_h.is_none();
        s.shown_h = Some(h);
        (kind, along, first)
    };
    if let Err(e) = show_at(app, h, along) {
        crate::config::log(&format!("card: ERROR showing the {} card: {e}", kind.name()));
        return;
    }
    let pos = app.get_webview_window(WINDOW).and_then(|w| w.outer_position().ok()).map(|p| (p.x, p.y));
    if first {
        crate::config::log(&format!("card: shown {} card, {h:.0} px tall, at {pos:?}, focus kept: {}", kind.name(), foreground_is_not_card(app)));
    } else {
        crate::config::log(&format!("card: resized {} card to {h:.0} px, at {pos:?}", kind.name()));
    }
}

fn show_at(app: &AppHandle, height: f64, along: Option<(f64, f64)>) -> Result<(), String> {
    let w = app.get_webview_window(WINDOW).ok_or("card window missing")?;
    place(app, height, along)?;
    clip(&w)?;
    show_no_activate(&w)
}

/// Clips the window to the card's rounded rect (the whole window, `CARD_R` corners): outside it nothing is drawn and
/// clicks fall through.
#[cfg(windows)]
fn clip(w: &tauri::WebviewWindow) -> Result<(), String> {
    use win32::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn};
    let scale = w.scale_factor().map_err(|e| e.to_string())?;
    let size = w.inner_size().map_err(|e| e.to_string())?;
    let (ww, wh) = (size.width as i32, size.height as i32);
    let r = (CARD_R * 2.0 * scale).round() as i32;
    let hwnd = win32::Win32::Foundation::HWND(w.hwnd().map_err(|e| e.to_string())?.0);
    unsafe {
        let rgn = CreateRoundRectRgn(0, 0, ww + 1, wh + 1, r, r);
        // The system owns the region after SetWindowRgn.
        SetWindowRgn(hwnd, Some(rgn), true);
    }
    Ok(())
}

#[cfg(not(windows))]
fn clip(_w: &tauri::WebviewWindow) -> Result<(), String> {
    Ok(())
}

#[cfg(windows)]
fn show_no_activate(w: &tauri::WebviewWindow) -> Result<(), String> {
    use win32::Win32::UI::WindowsAndMessaging::{HWND_TOPMOST, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, ShowWindow};
    let hwnd = win32::Win32::Foundation::HWND(w.hwnd().map_err(|e| e.to_string())?.0);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(not(windows))]
fn show_no_activate(w: &tauri::WebviewWindow) -> Result<(), String> {
    w.show().map_err(|e| e.to_string())
}

/// Hides it the same way it was shown (raw `ShowWindow`, like lib.rs `dock_hide`): the window toolkit never saw the
/// native show, so its own `hide()` might do nothing.
#[cfg(windows)]
fn hide_native(w: &tauri::WebviewWindow) -> Result<(), String> {
    use win32::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};
    let hwnd = win32::Win32::Foundation::HWND(w.hwnd().map_err(|e| e.to_string())?.0);
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    Ok(())
}

#[cfg(not(windows))]
fn hide_native(w: &tauri::WebviewWindow) -> Result<(), String> {
    w.hide().map_err(|e| e.to_string())
}

/// For the log: true if the foreground window is not the card (showing it didn't take the focus).
#[cfg(windows)]
fn foreground_is_not_card(app: &AppHandle) -> bool {
    use win32::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    let Some(w) = app.get_webview_window(WINDOW) else { return true };
    let Ok(h) = w.hwnd() else { return true };
    unsafe { GetForegroundWindow() }.0 != h.0
}

#[cfg(not(windows))]
fn foreground_is_not_card(_app: &AppHandle) -> bool {
    true
}

/// The hovered element's span on screen, from the dock window's position and the dock's orientation.
fn along_from_dock(app: &AppHandle, a: CardAnchor) -> Option<(f64, f64)> {
    let dock = app.get_webview_window("dock")?;
    let origin = dock.inner_position().ok()?;
    let scale = dock.scale_factor().ok()?;
    let vertical = crate::glide::snapshot().is_some_and(|ev| ev.orientation == crate::dock_state::Orientation::Vertical);
    Some(along_for((origin.x as f64, origin.y as f64), scale, a, vertical))
}

#[tauri::command]
fn card_show(app: AppHandle, kind: CardKind, anchor: CardAnchor) -> Result<(), String> {
    let along = along_from_dock(&app, anchor);
    let seq = {
        let mut s = state();
        s.seq += 1;
        s.want = Some((kind, along));
        s.shown_h = None;
        s.seq
    };
    app.emit_to(WINDOW, EVENT_KIND, KindMsg { seq, kind }).map_err(|e| e.to_string())
}

#[tauri::command]
fn card_hide(app: AppHandle) -> Result<(), String> {
    let was = forget();
    let w = app.get_webview_window(WINDOW).ok_or("card window missing")?;
    if w.is_visible().unwrap_or(false) {
        hide_native(&w)?;
        if let Some((kind, _)) = was {
            crate::config::log(&format!("card: hidden {} card", kind.name()));
        }
    }
    Ok(())
}

pub fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![card_show, card_hide]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn card_args_have_the_frozen_shape() {
        assert_eq!(serde_json::from_value::<CardKind>(json!("event")).unwrap(), CardKind::Event);
        assert_eq!(serde_json::from_value::<CardKind>(json!("task")).unwrap(), CardKind::Task);
        let a: CardAnchor = serde_json::from_value(json!({ "x": 12.5, "y": 4, "w": 176, "h": 20 })).unwrap();
        assert_eq!(a, CardAnchor { x: 12.5, y: 4.0, w: 176.0, h: 20.0 });
    }

    #[test]
    fn the_anchor_span_follows_the_long_axis_in_physical_px() {
        let a = CardAnchor { x: 100.0, y: 20.0, w: 176.0, h: 18.0 };
        // Horizontal: x and width, scaled, from the dock window's left edge.
        assert_eq!(along_for((-1000.0, 500.0), 1.75, a, false), (-1000.0 + 175.0, 308.0));
        // Vertical: y and height.
        assert_eq!(along_for((-1000.0, 500.0), 2.0, a, true), (540.0, 36.0));
    }

    #[test]
    fn only_the_current_wanted_request_is_painted() {
        let mut s = State::default();
        assert!(!accept(&s, 0), "nothing wanted yet");
        s.seq = 3;
        s.want = Some((CardKind::Task, None));
        assert!(accept(&s, 3));
        assert!(!accept(&s, 2), "a paint for an older show");
        s.want = None;
        s.seq = 4;
        assert!(!accept(&s, 3) && !accept(&s, 4), "after a hide nothing shows");
    }

    #[test]
    fn the_card_messages_match_the_page() {
        let p: Painted = serde_json::from_value(json!({ "seq": 7, "height": 192.5 })).unwrap();
        assert_eq!((p.seq, p.height), (7, 192.5));
        assert_eq!(serde_json::to_value(KindMsg { seq: 2, kind: CardKind::Event }).unwrap(), json!({ "seq": 2, "kind": "event" }));
        assert_eq!((EVENT_KIND, EVENT_PAINTED, EVENT_HIDDEN), ("card-kind", "card-painted", "card-hidden"));
    }
}
