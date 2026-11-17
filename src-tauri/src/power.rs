//! Power actions and Settings (SPEC #7). **Owned by T04.**
//! **Never run Sleep, Restart, Shut down, Sign out or Lock on Jason's PC while testing** (T04 task file,
//! DECISIONS #22). Verify with the unit tests and the dry run (`DRIFTBAR_POWER_DRY_RUN=1`).
//!
//! Commands (prefix `power_`, routed by lib.rs):
//! - `power_action(action: "lock" | "sleep" | "restart" | "shutdown" | "signout", confirmed: bool)`.
//!   Restart, Shut down and Sign out are refused unless `confirmed` is true: the panel asks first, and the
//!   backend checks it again, so a stray call can't end the session.
//! - `power_open_settings()`: opens the Settings app (`ms-settings:`).
//!
//! Safety order inside [`run`]: parse → confirmation check → dry-run check → the executor. Only
//! [`sys::execute`] contains the Windows calls, and nothing in the tests ever reaches it.

use tauri::ipc::Invoke;
use tauri::{AppHandle, Wry};

use crate::config;

/// Set to `1`/`true`/`yes` to log the planned action instead of running it.
pub const DRY_RUN_ENV: &str = "DRIFTBAR_POWER_DRY_RUN";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Lock,
    Sleep,
    Restart,
    Shutdown,
    SignOut,
}

impl Action {
    pub fn parse(s: &str) -> Option<Action> {
        Some(match s {
            "lock" => Action::Lock,
            "sleep" => Action::Sleep,
            "restart" => Action::Restart,
            "shutdown" => Action::Shutdown,
            "signout" => Action::SignOut,
            _ => return None,
        })
    }

    /// Restart, Shut down and Sign out end the session, so they ask first (SPEC #7).
    pub fn needs_confirmation(self) -> bool {
        matches!(self, Action::Restart | Action::Shutdown | Action::SignOut)
    }
}

pub fn dry_run_from(env: Option<&str>) -> bool {
    matches!(env.map(|v| v.trim().to_ascii_lowercase()).as_deref(), Some("1" | "true" | "yes"))
}

fn dry_run() -> bool {
    dry_run_from(std::env::var(DRY_RUN_ENV).ok().as_deref())
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The executor was called.
    Ran(Action),
    /// Dry run: logged only.
    DryRun(Action),
}

/// The whole decision, with the executor injected (tests pass a fake that records calls).
pub fn run(action: &str, confirmed: bool, dry_run: bool, exec: impl FnOnce(Action) -> Result<(), String>) -> Result<Outcome, String> {
    let a = Action::parse(action).ok_or_else(|| format!("unknown power action: {action:?}"))?;
    if a.needs_confirmation() && !confirmed {
        return Err(format!("{action} needs confirmation"));
    }
    if dry_run {
        return Ok(Outcome::DryRun(a));
    }
    exec(a)?;
    Ok(Outcome::Ran(a))
}

pub fn init(_app: &AppHandle) {
    if dry_run() {
        config::log(&format!("power: DRY RUN ({DRY_RUN_ENV}=1): power actions are logged, never run"));
    }
}

/// Async and on a blocking-pool thread: `SetSuspendState` and `ExitWindowsEx` can take a while to return, and
/// must never stall the main (UI) thread.
#[tauri::command]
async fn power_action(action: String, confirmed: Option<bool>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || power_action_blocking(&action, confirmed.unwrap_or(false))).await.map_err(|e| e.to_string())?
}

fn power_action_blocking(action: &str, confirmed: bool) -> Result<(), String> {
    let result = run(action, confirmed, dry_run(), sys::execute);
    match &result {
        Ok(Outcome::DryRun(a)) => config::log(&format!("power: dry run: would {a:?}")),
        Ok(Outcome::Ran(a)) => config::log(&format!("power: {a:?}")),
        Err(e) => config::log(&format!("power: refused or failed: {e}")),
    }
    result.map(|_| ())
}

#[tauri::command]
fn power_open_settings() -> Result<(), String> {
    config::log("power: open Settings");
    crate::search::shell_open("ms-settings:", None)
}

pub fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![power_action, power_open_settings]
}

/// The real executor: the only code here that touches the session.
mod sys {
    use super::Action;
    use win32::Win32::Foundation::{CloseHandle, ERROR_NOT_ALL_ASSIGNED, GetLastError, HANDLE, LUID};
    use win32::Win32::Security::{AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY};
    use win32::Win32::System::Power::SetSuspendState;
    use win32::Win32::System::Shutdown::{EWX_LOGOFF, EWX_POWEROFF, EWX_REBOOT, ExitWindowsEx, LockWorkStation, SHTDN_REASON_FLAG_PLANNED, SHTDN_REASON_MAJOR_OTHER};
    use win32::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    /// AdjustTokenPrivileges succeeds even when it assigned nothing; that case is only visible as
    /// `GetLastError() == ERROR_NOT_ALL_ASSIGNED` (the token doesn't hold SeShutdownPrivilege).
    pub fn privilege_result(adjusted: win32::core::Result<()>, last_error: u32) -> Result<(), String> {
        adjusted.map_err(|e| format!("AdjustTokenPrivileges failed: {e}"))?;
        if last_error == ERROR_NOT_ALL_ASSIGNED.0 {
            return Err("SeShutdownPrivilege was not granted (ERROR_NOT_ALL_ASSIGNED): this account can't restart or shut down".into());
        }
        Ok(())
    }

    fn enable_shutdown_privilege() -> Result<(), String> {
        let mut token = HANDLE::default();
        unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token) }.map_err(|e| format!("OpenProcessToken failed: {e}"))?;
        let mut luid = LUID::default();
        let r = (|| unsafe {
            LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut luid).map_err(|e| format!("LookupPrivilegeValue failed: {e}"))?;
            let tp = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }] };
            let adjusted = AdjustTokenPrivileges(token, false, Some(&tp), 0, None, None);
            privilege_result(adjusted, GetLastError().0)
        })();
        unsafe {
            let _ = CloseHandle(token);
        }
        r
    }

    pub fn execute(action: Action) -> Result<(), String> {
        let reason = SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_FLAG_PLANNED;
        match action {
            Action::Lock => unsafe { LockWorkStation() }.map_err(|e| e.to_string()),
            Action::Sleep => {
                if unsafe { SetSuspendState(false, false, false) } { Ok(()) } else { Err("SetSuspendState failed".into()) }
            }
            // No EWX_FORCE: apps with unsaved work can still ask, as with Start.
            Action::Restart => enable_shutdown_privilege().and_then(|_| unsafe { ExitWindowsEx(EWX_REBOOT, reason) }.map_err(|e| e.to_string())),
            Action::Shutdown => enable_shutdown_privilege().and_then(|_| unsafe { ExitWindowsEx(EWX_POWEROFF, reason) }.map_err(|e| e.to_string())),
            Action::SignOut => unsafe { ExitWindowsEx(EWX_LOGOFF, reason) }.map_err(|e| e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const ALL: [&str; 5] = ["lock", "sleep", "restart", "shutdown", "signout"];

    /// A fake executor that records what reached it. The real one is never called in tests.
    fn fake(calls: &RefCell<Vec<Action>>) -> impl FnOnce(Action) -> Result<(), String> + '_ {
        move |a| {
            calls.borrow_mut().push(a);
            Ok(())
        }
    }

    #[test]
    fn parses_the_five_actions_and_rejects_others() {
        let parsed: Vec<Action> = ALL.iter().map(|s| Action::parse(s).unwrap()).collect();
        assert_eq!(parsed, [Action::Lock, Action::Sleep, Action::Restart, Action::Shutdown, Action::SignOut]);
        for bad in ["", "Lock", "reboot", "hibernate", "logoff", "shutdown "] {
            assert_eq!(Action::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn restart_shutdown_and_signout_need_confirmation_lock_and_sleep_do_not() {
        let needs: Vec<bool> = ALL.iter().map(|s| Action::parse(s).unwrap().needs_confirmation()).collect();
        assert_eq!(needs, [false, false, true, true, true]);
    }

    #[test]
    fn unconfirmed_session_enders_never_reach_the_executor() {
        for action in ["restart", "shutdown", "signout"] {
            let calls = RefCell::new(Vec::new());
            assert!(run(action, false, false, fake(&calls)).is_err());
            assert!(calls.borrow().is_empty(), "{action} reached the executor unconfirmed");
        }
    }

    #[test]
    fn dry_run_never_reaches_the_executor_for_any_action() {
        for action in ALL {
            for confirmed in [false, true] {
                let calls = RefCell::new(Vec::new());
                let r = run(action, confirmed, true, fake(&calls));
                assert!(calls.borrow().is_empty(), "{action} reached the executor in a dry run");
                if confirmed || !Action::parse(action).unwrap().needs_confirmation() {
                    assert_eq!(r, Ok(Outcome::DryRun(Action::parse(action).unwrap())));
                } else {
                    assert!(r.is_err(), "the confirmation check comes before the dry run");
                }
            }
        }
    }

    #[test]
    fn confirmed_or_simple_actions_reach_the_executor_once() {
        for action in ALL {
            let calls = RefCell::new(Vec::new());
            let a = Action::parse(action).unwrap();
            assert_eq!(run(action, true, false, fake(&calls)), Ok(Outcome::Ran(a)));
            assert_eq!(*calls.borrow(), [a]);
        }
        let calls = RefCell::new(Vec::new());
        assert_eq!(run("lock", false, false, fake(&calls)), Ok(Outcome::Ran(Action::Lock)));
    }

    #[test]
    fn unknown_actions_never_reach_the_executor() {
        let calls = RefCell::new(Vec::new());
        assert!(run("format-c", true, false, fake(&calls)).is_err());
        assert!(calls.borrow().is_empty());
    }

    #[test]
    fn dry_run_switch_values() {
        for on in ["1", "true", "YES", " yes "] {
            assert!(dry_run_from(Some(on)), "{on:?}");
        }
        for off in [None, Some(""), Some("0"), Some("no"), Some("false")] {
            assert!(!dry_run_from(off), "{off:?}");
        }
    }

    #[test]
    fn a_privilege_that_was_not_assigned_is_a_clear_error() {
        use win32::Win32::Foundation::{ERROR_NOT_ALL_ASSIGNED, ERROR_SUCCESS};
        assert_eq!(sys::privilege_result(Ok(()), ERROR_SUCCESS.0), Ok(()));
        let e = sys::privilege_result(Ok(()), ERROR_NOT_ALL_ASSIGNED.0).unwrap_err();
        assert!(e.contains("ERROR_NOT_ALL_ASSIGNED"), "{e}");
        let failed = Err(win32::core::Error::from_hresult(win32::Win32::Foundation::E_ACCESSDENIED));
        assert!(sys::privilege_result(failed, ERROR_SUCCESS.0).unwrap_err().starts_with("AdjustTokenPrivileges failed"));
    }

    /// Type-checks the executor (never called).
    #[test]
    fn executor_compiles() {
        let _f: fn(Action) -> Result<(), String> = sys::execute;
    }
}
