//! Automatic placement (SPEC-M2 #1, #2, #3, #5). **Stub from T14: T15 owns and fills in this file.**
//!
//! # The seam (frozen by T14)
//! - [`choose`] is the pure decision: given the monitors, the visible windows, the capture scores, where the dock is,
//!   the pointer and the time, it returns where the dock should go, or None to stay. Pure and tested; no Win32 here.
//! - T15 wires it from [`init`]: its own WinEvent hooks or the foreground watcher, the pointer dwell
//!   (`--t-monitor-follow`, 1.5 s), the capture (`capture.rs`), hysteresis and the cooldown (`--t-place-cooldown`).
//! - To move the dock, call [`crate::dock_state::place`]`(app, monitor_id, spot)`. It glides (or jumps while the dock
//!   is hidden), re-decides pill / hidden for the new monitor, and tells the page. Never move the window yourself.
//! - Where the dock is now: [`crate::glide::snapshot`] (the last `dock-placement` event: monitor, spot, orientation,
//!   box). The monitors: [`crate::windows::monitors`]. A per-monitor "fixed" spot from a drag (T17):
//!   [`crate::config::placement`].
//! - Don't move the dock while the pointer is over it, the search panel is open, or a drag runs (SPEC-M2 #1).
//! - Commands: prefix `placement_`, listed in [`handler`]; `lib.rs` routes them here (no edit there).
//! - Events: emit with `app.emit_to("dock", "placement-...", payload)` if the page needs any (none yet).
#![allow(dead_code)] // the T15 seam: nothing calls `choose` until T15 wires it

use crate::dock_state::{Placement, Spot};
use crate::windows::Monitor;
use std::time::Instant;
use tauri::AppHandle;
use tauri::ipc::Invoke;

/// A visible top-level window, for the overlap part of the busy score. Physical screen px.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowRect {
    pub rect: crate::glide::Rect,
    /// The monitor it is mostly on (`Monitor::id`).
    pub monitor: String,
    pub foreground: bool,
}

/// One monitor's capture scores, in `dock_state::SPOTS` order (0 = free, 1 = busy; `capture.rs`).
#[derive(Debug, Clone, PartialEq)]
pub struct Scores {
    pub monitor: String,
    pub spots: [f32; 8],
}

/// Where the dock should go now, or None to stay where it is. T15 fills this in (busy score, hysteresis, cooldown,
/// follow-the-mouse). The stub never moves the dock.
pub fn choose(monitors: &[Monitor], windows: &[WindowRect], scores: &[Scores], current: &Placement, pointer: Option<(i32, i32)>, now: Instant) -> Option<(String, Spot)> {
    let _ = (monitors, windows, scores, current, pointer, now);
    None
}

/// Starts the placement watchers (T15). The stub does nothing, so with nothing asking it to move the dock stays
/// where M1 put it.
pub fn init(_app: &AppHandle) {}

/// The `placement` config key (per-monitor auto / fixed), for the page's Auto placement menu (T17) and debugging.
#[tauri::command]
fn placement_config() -> serde_json::Value {
    serde_json::to_value(crate::config::placement()).unwrap_or(serde_json::Value::Null)
}

pub fn handler() -> impl Fn(Invoke) -> bool + Send + Sync + 'static {
    tauri::generate_handler![placement_config]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stub_never_moves_the_dock() {
        let current = Placement::new("m0", Spot::BottomMiddle);
        assert_eq!(choose(&[], &[], &[], &current, None, Instant::now()), None);
    }
}
