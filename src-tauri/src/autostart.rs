//! Start at sign-in (SPEC #12), through the autostart plugin (an `HKCU\...\Run` entry pointing at the running exe).
//!
//! The plugin is built here ([`plugin`]) and registered by lib.rs. The JS side has the `autostart:default`
//! permission, but use these commands: they keep the config key `autostart` in step with the registration.
//!
//! Commands (prefix `autostart_`, routed by lib.rs):
//! - `autostart_get() -> boolean`: the real registration; the config key if the registry can't be read
//! - `autostart_set(enabled: boolean)`: registers or unregisters, then saves config key `autostart`
//!
//! Nothing here enables autostart by itself: [`init`] only reads and logs. Enabling points the Run entry at the exe
//! that is running, so do it only from the installed release exe, never from a dev or worktree build.
//! The dock-menu toggle item is a lib.rs request (tasks/handoff/T06.md).

use crate::config;
use serde_json::Value;
use tauri::ipc::Invoke;
use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Wry};

pub const CONFIG_KEY: &str = "autostart";

pub fn plugin() -> TauriPlugin<Wry> {
    tauri_plugin_autostart::Builder::new().build()
}

/// The start-at-sign-in registration (the plugin in the app, a fake in tests).
pub trait Launcher {
    fn enable(&self) -> Result<(), String>;
    fn disable(&self) -> Result<(), String>;
    fn is_enabled(&self) -> Result<bool, String>;
}

/// Where the toggle is remembered (config key `autostart` in the app, memory in tests).
pub trait Store {
    fn get(&self) -> Option<bool>;
    fn set(&self, enabled: bool) -> Result<(), String>;
}

/// The value saved under [`CONFIG_KEY`].
pub fn config_value(enabled: bool) -> Value {
    Value::Bool(enabled)
}

/// Reads a saved value; anything but a JSON bool counts as unset.
pub fn parse_config(v: Option<&Value>) -> Option<bool> {
    v.and_then(Value::as_bool)
}

/// The registry is the truth; the config key is the fallback when it can't be read. Unset means off.
pub fn get(launcher: &impl Launcher, store: &impl Store) -> bool {
    launcher.is_enabled().unwrap_or_else(|_| store.get().unwrap_or(false))
}

/// Registers or unregisters, then saves the choice. The config is written only after the registry change worked.
/// If saving fails, the registration goes back to the state read **before** the change, and only if it changed
/// (so `set(false)` while already off can never enable it). If the prior state couldn't be read, nothing is rolled
/// back (guessing could enable it).
///
/// Caveat: the plugin writes `HKCU\...\CurrentVersion\Run` only. If the user turned Driftbar off in Task Manager >
/// Startup apps, Windows records that under `...\Explorer\StartupApproved\Run` and skips the entry at sign-in even
/// though `is_enabled()` still reports true. Not handled (no behavior change in M1).
pub fn set(launcher: &impl Launcher, store: &impl Store, enabled: bool) -> Result<(), String> {
    let apply = |on: bool| if on { launcher.enable() } else { launcher.disable() };
    let prior = launcher.is_enabled().ok();
    apply(enabled).map_err(|e| format!("autostart: could not {} ({e})", if enabled { "enable" } else { "disable" }))?;
    if let Err(e) = store.set(enabled) {
        let rollback = match prior {
            Some(p) if p == enabled => "the registration was already in that state (nothing to undo)".to_string(),
            None => "the prior registration was unknown, so it was left as set".to_string(),
            Some(p) => match apply(p) {
                Ok(()) => "the registration was undone".to_string(),
                Err(u) => format!("undoing the registration failed too ({u})"),
            },
        };
        return Err(format!("autostart: saving config key `{CONFIG_KEY}` failed ({e}); {rollback}"));
    }
    Ok(())
}

/// The real registration, through the plugin.
struct Plugin<'a>(&'a AppHandle);

impl Launcher for Plugin<'_> {
    fn enable(&self) -> Result<(), String> {
        use tauri_plugin_autostart::ManagerExt;
        self.0.autolaunch().enable().map_err(|e| e.to_string())
    }
    fn disable(&self) -> Result<(), String> {
        use tauri_plugin_autostart::ManagerExt;
        self.0.autolaunch().disable().map_err(|e| e.to_string())
    }
    fn is_enabled(&self) -> Result<bool, String> {
        use tauri_plugin_autostart::ManagerExt;
        self.0.autolaunch().is_enabled().map_err(|e| e.to_string())
    }
}

/// The real store: config key `autostart` in `%APPDATA%\Driftbar\config.json`.
struct ConfigStore;

impl Store for ConfigStore {
    fn get(&self) -> Option<bool> {
        parse_config(config::get(CONFIG_KEY).as_ref())
    }
    fn set(&self, enabled: bool) -> Result<(), String> {
        config::set(CONFIG_KEY, config_value(enabled)).map_err(|e| e.to_string())
    }
}

/// Reads and logs only. Never enables or re-registers (a dev build would repoint the Run entry at itself).
pub fn init(app: &AppHandle) {
    let registered = Plugin(app).is_enabled();
    config::log(&format!("autostart: registered={registered:?} config {CONFIG_KEY}={:?} (read only)", ConfigStore.get()));
}

/// For lib.rs's dock-menu check item: is start at sign-in on?
pub fn enabled(app: &AppHandle) -> bool {
    get(&Plugin(app), &ConfigStore)
}

/// For lib.rs's dock-menu check item: turn start at sign-in on or off (registry, then config key `autostart`).
pub fn set_enabled(app: &AppHandle, on: bool) -> Result<(), String> {
    let result = set(&Plugin(app), &ConfigStore, on);
    config::log(&format!("autostart: set({on}) -> {result:?}"));
    result
}

#[tauri::command]
fn autostart_get(app: AppHandle) -> bool {
    enabled(&app)
}

#[tauri::command]
fn autostart_set(app: AppHandle, enabled: bool) -> Result<(), String> {
    set_enabled(&app, enabled)
}

pub fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![autostart_get, autostart_set]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    /// A fake registration. `fail_*` make that call fail.
    #[derive(Default)]
    struct FakeLauncher {
        on: Cell<bool>,
        fail_enable: bool,
        fail_disable: bool,
        fail_read: bool,
        calls: RefCell<Vec<&'static str>>,
    }

    impl Launcher for FakeLauncher {
        fn enable(&self) -> Result<(), String> {
            self.calls.borrow_mut().push("enable");
            if self.fail_enable {
                return Err("access denied".into());
            }
            self.on.set(true);
            Ok(())
        }
        fn disable(&self) -> Result<(), String> {
            self.calls.borrow_mut().push("disable");
            if self.fail_disable {
                return Err("access denied".into());
            }
            self.on.set(false);
            Ok(())
        }
        fn is_enabled(&self) -> Result<bool, String> {
            if self.fail_read { Err("no key".into()) } else { Ok(self.on.get()) }
        }
    }

    #[derive(Default)]
    struct FakeStore {
        value: Cell<Option<bool>>,
        fail: bool,
    }

    impl Store for FakeStore {
        fn get(&self) -> Option<bool> {
            self.value.get()
        }
        fn set(&self, enabled: bool) -> Result<(), String> {
            if self.fail {
                return Err("config.json is unreadable".into());
            }
            self.value.set(Some(enabled));
            Ok(())
        }
    }

    #[test]
    fn default_is_off() {
        assert!(!get(&FakeLauncher::default(), &FakeStore::default()));
    }

    #[test]
    fn toggle_on_and_off_updates_registry_and_config() {
        let (l, s) = (FakeLauncher::default(), FakeStore::default());
        set(&l, &s, true).unwrap();
        assert!(l.on.get());
        assert_eq!(s.value.get(), Some(true));
        assert!(get(&l, &s));
        set(&l, &s, false).unwrap();
        assert!(!l.on.get());
        assert_eq!(s.value.get(), Some(false));
        assert!(!get(&l, &s));
        assert_eq!(*l.calls.borrow(), vec!["enable", "disable"]);
    }

    #[test]
    fn registry_wins_over_config() {
        // Someone removed the Run entry by hand (Task Manager > Startup apps): report what really happens.
        let l = FakeLauncher::default();
        let s = FakeStore { value: Cell::new(Some(true)), ..Default::default() };
        assert!(!get(&l, &s));
    }

    #[test]
    fn config_is_the_fallback_when_the_registry_cannot_be_read() {
        let l = FakeLauncher { fail_read: true, ..Default::default() };
        assert!(get(&l, &FakeStore { value: Cell::new(Some(true)), ..Default::default() }));
        assert!(!get(&l, &FakeStore::default()));
    }

    #[test]
    fn a_failed_registration_does_not_touch_the_config() {
        let l = FakeLauncher { fail_enable: true, ..Default::default() };
        let s = FakeStore::default();
        let err = set(&l, &s, true).unwrap_err();
        assert!(err.contains("could not enable"), "{err}");
        assert_eq!(s.value.get(), None);
        assert!(!l.on.get());
    }

    #[test]
    fn a_failed_config_save_undoes_the_registration() {
        let l = FakeLauncher::default();
        let s = FakeStore { fail: true, ..Default::default() };
        let err = set(&l, &s, true).unwrap_err();
        assert!(err.contains("undone"), "{err}");
        assert!(!l.on.get(), "rolled back");
        assert_eq!(*l.calls.borrow(), vec!["enable", "disable"]);

        let l = FakeLauncher { on: Cell::new(true), ..Default::default() };
        set(&l, &s, false).unwrap_err();
        assert!(l.on.get(), "disable rolled back to enabled");
    }

    #[test]
    fn turning_off_while_already_off_never_enables_on_a_failed_save() {
        let l = FakeLauncher::default(); // already off
        let s = FakeStore { fail: true, ..Default::default() };
        let err = set(&l, &s, false).unwrap_err();
        assert!(err.contains("nothing to undo"), "{err}");
        assert!(!l.on.get(), "still off");
        assert_eq!(*l.calls.borrow(), vec!["disable"], "no enable call");
        // Same for turning on while already on.
        let l = FakeLauncher { on: Cell::new(true), ..Default::default() };
        set(&l, &s, true).unwrap_err();
        assert!(l.on.get());
        assert_eq!(*l.calls.borrow(), vec!["enable"]);
    }

    #[test]
    fn an_unknown_prior_state_is_not_guessed_on_rollback() {
        let l = FakeLauncher { fail_read: true, ..Default::default() };
        let s = FakeStore { fail: true, ..Default::default() };
        let err = set(&l, &s, false).unwrap_err();
        assert!(err.contains("unknown"), "{err}");
        assert_eq!(*l.calls.borrow(), vec!["disable"], "no enable call");
    }

    #[test]
    fn a_failed_rollback_is_reported() {
        let l = FakeLauncher { fail_disable: true, ..Default::default() };
        let s = FakeStore { fail: true, ..Default::default() };
        let err = set(&l, &s, true).unwrap_err();
        assert!(err.contains("undoing the registration failed too"), "{err}");
    }

    #[test]
    fn config_key_and_value_round_trip_through_config_json() {
        // The real store writes `{"autostart": <bool>}` with config::set; check that shape on a temp config.json
        // (never the real one) and that it reads back, alongside another task's key.
        assert_eq!(CONFIG_KEY, "autostart");
        let dir = std::env::temp_dir().join(format!("driftbar-autostart-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        std::fs::write(&path, r#"{"version":1,"hotkey":"Alt+Space"}"#).unwrap();
        static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        for enabled in [true, false] {
            config::set_many_at(&path, &[(CONFIG_KEY, config_value(enabled))], TEST_LOCK.lock().unwrap()).unwrap();
            assert_eq!(parse_config(config::get_at(&path, CONFIG_KEY).as_ref()), Some(enabled));
        }
        assert_eq!(config::get_at(&path, "hotkey"), Some(Value::from("Alt+Space")), "other keys kept");
        assert_eq!(parse_config(None), None);
        assert_eq!(parse_config(Some(&Value::from("yes"))), None, "a non-bool counts as unset");
    }

    /// The plugin API the real launcher uses (type-checked, never called: no test touches the registry).
    #[test]
    fn plugin_api_compiles() {
        let _real = |app: &AppHandle| -> (Result<(), String>, Result<(), String>, Result<bool, String>) {
            let p = Plugin(app);
            (p.enable(), p.disable(), p.is_enabled())
        };
    }
}
