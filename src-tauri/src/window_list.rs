//! Open windows grouped by app (SPEC #5). **Owned by T03.** Stub from T02: fill in the bodies.
//! (Separate from T06's `windows.rs`, which is the foreground / fullscreen watcher.)
//!
//! Commands (prefix `window_list_`, routed by lib.rs; add more freely with the same prefix):
//! - `window_list_get() -> AppWindows[]`: windows that pass the Alt+Tab rules, grouped by app
//! - `window_list_focus(hwnd: number)`: focus, or restore if minimized
//! - `window_list_minimize(hwnd: number)`
//!
//! Events (to the `dock` window): `window-list-changed` with payload `AppWindows[]` (from WinEvent hooks,
//! no polling).
#![allow(dead_code)] // T02 stub: remove once filled in.

use serde::Serialize;
use tauri::ipc::Invoke;
use tauri::{AppHandle, Wry};

pub const EVENT_CHANGED: &str = "window-list-changed";

/// SPEC data model: `{ appId, name, iconPath, pinned, windows: [{ hwnd, title, isForeground, isMinimized }] }`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppWindows {
    pub app_id: String,
    pub name: String,
    pub icon_path: Option<String>,
    pub pinned: bool,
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

pub fn init(_app: &AppHandle) {}

#[tauri::command]
fn window_list_get() -> Vec<AppWindows> {
    Vec::new()
}

#[tauri::command]
fn window_list_focus(hwnd: isize) -> Result<(), String> {
    Err(format!("window_list_focus({hwnd}): not implemented yet (T03)"))
}

#[tauri::command]
fn window_list_minimize(hwnd: isize) -> Result<(), String> {
    Err(format!("window_list_minimize({hwnd}): not implemented yet (T03)"))
}

pub fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![window_list_get, window_list_focus, window_list_minimize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_lists_nothing() {
        assert!(window_list_get().is_empty());
    }

    /// T02: type-checks the Windows APIs T03 needs (never run).
    #[test]
    fn windows_features_compile() {
        use win32::Win32::Foundation::{HWND, LPARAM};
        use win32::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
        use win32::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
        use win32::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GA_ROOTOWNER, GWL_EXSTYLE, GetAncestor, GetLastActivePopup, GetWindowLongPtrW, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
            SW_MINIMIZE, SW_RESTORE, SetForegroundWindow, ShowWindow,
        };
        use win32::core::{BOOL, PWSTR, Result};

        unsafe extern "system" fn each(_hwnd: HWND, _lp: LPARAM) -> BOOL {
            BOOL(1)
        }
        let _enumerate = || -> Result<()> { unsafe { EnumWindows(Some(each), LPARAM(0)) } };
        let _alt_tab_bits = |hwnd: HWND| -> Result<()> {
            let mut cloaked = 0u32;
            unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as _, 4)? };
            let _ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
            let _popup = unsafe { GetLastActivePopup(GetAncestor(hwnd, GA_ROOTOWNER)) };
            let mut title = [0u16; 256];
            let _n = unsafe { GetWindowTextW(hwnd, &mut title) };
            let _min = unsafe { IsIconic(hwnd) };
            Ok(())
        };
        let _exe_path = |hwnd: HWND| -> Result<()> {
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
            let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)? };
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)? };
            Ok(())
        };
        let _focus = |hwnd: HWND| {
            let _ = unsafe { ShowWindow(hwnd, SW_RESTORE) };
            let _ = unsafe { SetForegroundWindow(hwnd) };
            let _ = unsafe { ShowWindow(hwnd, SW_MINIMIZE) };
        };
    }
}
