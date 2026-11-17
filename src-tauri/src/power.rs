//! Power actions and Settings (SPEC #7). **Owned by T04.** Stub from T02: fill in the bodies.
//! **Never run Sleep, Restart, Shut down or Sign out on Jason's PC while testing** (T04 task file).
//!
//! Commands (prefix `power_`, routed by lib.rs; add more freely with the same prefix):
//! - `power_action(action: "lock" | "sleep" | "restart" | "shutdown" | "signout")`
//! - `power_open_settings()`
#![allow(dead_code)] // T02 stub: remove once filled in.

use tauri::ipc::Invoke;
use tauri::{AppHandle, Wry};

pub fn init(_app: &AppHandle) {}

#[tauri::command]
fn power_action(action: String) -> Result<(), String> {
    Err(format!("power_action({action}): not implemented yet (T04)"))
}

#[tauri::command]
fn power_open_settings() -> Result<(), String> {
    Err("power_open_settings: not implemented yet (T04)".into())
}

pub fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![power_action, power_open_settings]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_does_nothing() {
        assert!(power_action("lock".into()).is_err());
    }

    /// T02: type-checks the Windows APIs T04 needs (never run, and must never run in tests).
    #[test]
    fn windows_features_compile() {
        use win32::Win32::Foundation::{HANDLE, LUID};
        use win32::Win32::Security::{AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY};
        use win32::Win32::System::Power::SetSuspendState;
        use win32::Win32::System::Shutdown::{EWX_LOGOFF, EWX_REBOOT, EWX_SHUTDOWN, ExitWindowsEx, LockWorkStation, SHTDN_REASON_MAJOR_OTHER};
        use win32::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        use win32::core::Result;

        let _lock = || -> Result<()> { unsafe { LockWorkStation() } };
        let _sleep = || unsafe { SetSuspendState(false, false, false) };
        let _shutdown = || -> Result<()> {
            let mut token = HANDLE::default();
            unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token)? };
            let mut luid = LUID::default();
            unsafe { LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut luid)? };
            let tp = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }] };
            unsafe { AdjustTokenPrivileges(token, false, Some(&tp), 0, None, None)? };
            for flags in [EWX_SHUTDOWN, EWX_REBOOT, EWX_LOGOFF] {
                unsafe { ExitWindowsEx(flags, SHTDN_REASON_MAJOR_OTHER)? };
            }
            Ok(())
        };
    }
}
