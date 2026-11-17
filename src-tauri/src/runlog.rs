//! The daily run log for the 14-day metric (SPEC #12). **Owned by T06.** Stub from T02: fill in the bodies.
//!
//! File: `%APPDATA%\Driftbar\runs.log` (`config::data_dir()`). Already wired by lib.rs:
//! - [`init`] runs at every launch (append `YYYY-MM-DD running` once per day);
//! - [`quit_restore`] runs on the dock menu's "Quit and restore taskbar", before the app exits.
//!
//! Commands (prefix `runlog_`, routed by lib.rs; add more freely with the same prefix):
//! - `runlog_streak() -> number`: consecutive running days with no quit-restore
#![allow(dead_code)] // T02 stub: remove once filled in.

use tauri::ipc::Invoke;
use tauri::{AppHandle, Wry};

pub const FILE_NAME: &str = "runs.log";

pub fn init(_app: &AppHandle) {}

/// Called by lib.rs on "Quit and restore taskbar".
pub fn quit_restore() {}

#[tauri::command]
fn runlog_streak() -> u32 {
    0
}

pub fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![runlog_streak]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_has_no_streak() {
        assert_eq!(runlog_streak(), 0);
    }
}
