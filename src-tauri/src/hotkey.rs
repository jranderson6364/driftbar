//! The global hotkey (SPEC #2, #6; default Alt+Space, config key `hotkey`). **Owned by T04.** Stub from T02.
//!
//! The global-shortcut plugin is built here ([`plugin`]) and registered by lib.rs. Put the shortcut
//! handler in [`plugin`] and register the shortcut in [`init`] (`app.global_shortcut().register(...)`),
//! so no lib.rs edit is needed. PowerToys Run may already own Alt+Space on Jason's PC (see the task file).
//!
//! Commands (prefix `hotkey_`, routed by lib.rs; add more freely with the same prefix):
//! - `hotkey_get() -> string | null`: the registered shortcut, or null if registration failed
#![allow(dead_code)] // T02 stub: remove once filled in.

use tauri::ipc::Invoke;
use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Wry};

pub const CONFIG_KEY: &str = "hotkey";
pub const DEFAULT: &str = "Alt+Space";

pub fn plugin() -> TauriPlugin<Wry> {
    tauri_plugin_global_shortcut::Builder::new().with_handler(|_app, _shortcut, _event| {}).build()
}

pub fn init(_app: &AppHandle) {}

#[tauri::command]
fn hotkey_get() -> Option<String> {
    None
}

pub fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![hotkey_get]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_registers_nothing() {
        assert_eq!(hotkey_get(), None);
    }

    /// T02: type-checks the plugin and keystroke APIs T04 needs (never run).
    #[test]
    fn api_compiles() {
        use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
        use win32::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_LWIN};

        let _register = |app: &AppHandle| -> Result<(), tauri_plugin_global_shortcut::Error> {
            let shortcut: Shortcut = DEFAULT.parse()?;
            app.global_shortcut().register(shortcut)?;
            let _pressed = ShortcutState::Pressed;
            Ok(())
        };
        let _keystroke = || {
            let key = |flags| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_LWIN, dwFlags: flags, ..Default::default() } } };
            let inputs = [key(Default::default()), key(KEYEVENTF_KEYUP)];
            unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) }
        };
    }
}
