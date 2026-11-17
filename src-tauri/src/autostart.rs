//! Start at sign-in (SPEC #12). **Owned by T06.** Stub from T02: fill in the bodies.
//!
//! The autostart plugin is built here ([`plugin`]) and registered by lib.rs. The JS side has the
//! `autostart:default` permission (enable / disable / is-enabled), but prefer these commands.
//!
//! Commands (prefix `autostart_`, routed by lib.rs; add more freely with the same prefix):
//! - `autostart_get() -> boolean`
//! - `autostart_set(enabled: boolean)`: toggles the startup entry and saves config key `autostart`
//!
//! The dock-menu toggle item is a lib.rs request for the Lead (it's visible UI, so T02 didn't add it).
#![allow(dead_code)] // T02 stub: remove once filled in.

use tauri::ipc::Invoke;
use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Wry};

pub const CONFIG_KEY: &str = "autostart";

pub fn plugin() -> TauriPlugin<Wry> {
    tauri_plugin_autostart::Builder::new().build()
}

pub fn init(_app: &AppHandle) {}

#[tauri::command]
fn autostart_get() -> bool {
    false
}

#[tauri::command]
fn autostart_set(enabled: bool) -> Result<(), String> {
    Err(format!("autostart_set({enabled}): not implemented yet (T06)"))
}

pub fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![autostart_get, autostart_set]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_is_off() {
        assert!(!autostart_get());
    }

    /// T02: type-checks the plugin API T06 needs (never run).
    #[test]
    fn plugin_api_compiles() {
        use tauri_plugin_autostart::ManagerExt;
        let _toggle = |app: &AppHandle| -> Result<bool, tauri_plugin_autostart::Error> {
            let launcher = app.autolaunch();
            launcher.enable()?;
            launcher.disable()?;
            launcher.is_enabled()
        };
    }
}
