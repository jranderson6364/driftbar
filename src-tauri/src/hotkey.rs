//! The global hotkey (SPEC #2, #6; default Alt+Space, DECISIONS #11, config key `hotkey`). **Owned by T04.**
//!
//! The global-shortcut plugin is built here ([`plugin`]) and registered by lib.rs; [`init`] registers the
//! shortcut. A press toggles the search panel; the press that opens it also force-expands the dock (T06's
//! `dock_state::force_expand`), released again when the panel is dismissed (`crate::watch_panel_dismissal`, T07).
//! The config key is only read, never written: a missing or unparsable value falls back to Alt+Space (logged).
//! If registration fails (another app owns the shortcut, e.g. PowerToys Run), the error is logged and
//! `hotkey_get` returns null; the dock's search button still works.
//!
//! Commands (prefix `hotkey_`, routed by lib.rs):
//! - `hotkey_get() -> string | null`: the registered shortcut, or null if registration failed

use std::sync::Mutex;
use std::time::Instant;
use tauri::ipc::Invoke;
use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Wry};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

use crate::config;

pub const CONFIG_KEY: &str = "hotkey";
pub const DEFAULT: &str = "Alt+Space";

/// The shortcut that registered (its text), or None.
static REGISTERED: Mutex<Option<String>> = Mutex::new(None);

/// Which shortcut to register: the config string if it parses, else the default. The second value is a note
/// to log when the config value was unusable.
pub fn choose(config_value: Option<&serde_json::Value>) -> (String, Option<String>) {
    match config_value {
        None | Some(serde_json::Value::Null) => (DEFAULT.into(), None),
        Some(serde_json::Value::String(s)) if s.trim().parse::<Shortcut>().is_ok() => (s.trim().to_string(), None),
        Some(other) => (DEFAULT.into(), Some(format!("config hotkey {other} is not a valid shortcut; using {DEFAULT}"))),
    }
}

pub fn plugin() -> TauriPlugin<Wry> {
    tauri_plugin_global_shortcut::Builder::new()
        .with_handler(|app, _shortcut, event| {
            // Windows reports both Pressed and Released; act once per press.
            if event.state() == ShortcutState::Pressed {
                let t0 = Instant::now();
                let open = panel_open(app);
                if !opening_forces(open) {
                    // The press that closes the panel: no new force; the panel watcher releases it on the hide.
                    crate::search::toggle_from_hotkey(app, t0);
                    return;
                }
                crate::dock_state::force_expand(app);
                crate::search::toggle_from_hotkey(app, t0);
                // Releases the force when the panel is dismissed (by any path), or at once if it never shows (T07).
                crate::watch_panel_dismissal(app);
            }
        })
        .build()
}

fn panel_open(app: &AppHandle) -> bool {
    use tauri::Manager;
    app.get_webview_window("search").and_then(|w| w.is_visible().ok()).unwrap_or(false)
}

/// A press force-expands the dock only when it opens the panel (T07: a closing press must not start a new force).
fn opening_forces(panel_open: bool) -> bool {
    !panel_open
}

pub fn init(app: &AppHandle) {
    let (text, note) = choose(config::get(CONFIG_KEY).as_ref());
    if let Some(note) = note {
        config::log(&format!("hotkey: {note}"));
    }
    let shortcut: Shortcut = match text.parse() {
        Ok(s) => s,
        Err(e) => {
            config::log(&format!("hotkey: ERROR parsing {text}: {e}"));
            return;
        }
    };
    let gs = app.global_shortcut();
    match gs.register(shortcut) {
        Ok(()) => {
            config::log(&format!("hotkey: registered {text} (is_registered={})", gs.is_registered(shortcut)));
            *REGISTERED.lock().unwrap_or_else(|e| e.into_inner()) = Some(text);
        }
        Err(e) => config::log(&format!("hotkey: ERROR registering {text}: {e} (another app may own it; the dock's search button still works)")),
    }
}

#[tauri::command]
fn hotkey_get() -> Option<String> {
    REGISTERED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![hotkey_get]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn default_is_alt_space_and_parses() {
        assert_eq!(choose(None), ("Alt+Space".to_string(), None));
        assert_eq!(choose(Some(&json!(null))).0, "Alt+Space");
        assert!(DEFAULT.parse::<Shortcut>().is_ok());
    }

    #[test]
    fn a_valid_config_value_wins() {
        assert_eq!(choose(Some(&json!("Ctrl+Alt+K"))), ("Ctrl+Alt+K".to_string(), None));
        assert_eq!(choose(Some(&json!("  Super+Shift+F  "))).0, "Super+Shift+F");
    }

    #[test]
    fn a_bad_config_value_falls_back_with_a_note() {
        for bad in [json!("Alt+NotAKey"), json!(""), json!(42), json!({"key": "space"})] {
            let (text, note) = choose(Some(&bad));
            assert_eq!(text, DEFAULT, "{bad}");
            assert!(note.is_some(), "{bad}");
        }
    }

    #[test]
    fn only_the_opening_press_forces_the_dock() {
        assert!(opening_forces(false));
        assert!(!opening_forces(true));
    }

    #[test]
    fn nothing_is_registered_before_init() {
        assert_eq!(hotkey_get(), None);
    }
}
