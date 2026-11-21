//! The glance hover cards' window (`card`, SPEC-M3 #2, #3, #5; STYLE "Glances"). **Stub by T23; owned by T26.**
//!
//! A third window from `tauri.conf.json` (transparent, no decorations, always on top, hidden, never focused at launch,
//! skip taskbar), route `src/routes/card/+page.svelte`. It is placed with search's shared "beside the dock" placement
//! ([`crate::search::place_beside_dock`], with `along` set to the hovered line or tile). Alt+F4 hides it, never closes
//! it (lib.rs `close_action`). It receives the `glance` event (glance.rs emits to `dock` and `card`).
//!
//! # Frozen by T23 (TS mirror in `src/lib/ipc/glance.ts`)
//! Commands (prefix `card_`, routed by lib.rs):
//! - `card_show(kind: "event" | "task", anchor: CardAnchor)`: show the card beside the dock, next to `anchor`.
//! - `card_hide()`.
//!
//! Stubs: both return `Err("not implemented")`.

use serde::{Deserialize, Serialize};
use tauri::ipc::Invoke;
use tauri::{AppHandle, Manager, Wry};

pub const WINDOW: &str = "card";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CardKind {
    Event,
    Task,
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

/// Logical size the window is created at (tauri.conf.json); T26 sizes it per card.
#[allow(dead_code)] // wave 2 API (T26)
pub const CARD_W: f64 = 300.0;

/// Excludes the card from screen capture, like placement does for the dock and search (its capture must never see
/// Driftbar's own windows as screen content).
pub fn init(app: &AppHandle) {
    let Some(w) = app.get_webview_window(WINDOW) else {
        crate::config::log("card: ERROR no card window");
        return;
    };
    let _ = app.run_on_main_thread(move || exclude_from_capture(&w));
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

/// Places the hidden card beside the dock, centred on `along` (physical screen px on the dock's long axis), `height`
/// logical px tall. The T23 seam: proves the shared placement is callable from here.
#[allow(dead_code)] // wave 2 API (T26)
pub(crate) fn place(app: &AppHandle, height: f64, along: Option<(f64, f64)>) -> Result<(), String> {
    let w = app.get_webview_window(WINDOW).ok_or("card window missing")?;
    crate::search::place_beside_dock(app, &w, CARD_W, &move |_, _, _| height, 12.0, along)
}

#[tauri::command]
fn card_show(kind: CardKind, anchor: CardAnchor) -> Result<(), String> {
    let _ = (kind, anchor);
    Err("not implemented".into())
}

#[tauri::command]
fn card_hide() -> Result<(), String> {
    Err("not implemented".into())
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
}
