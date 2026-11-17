//! Driftbar backend entry point. Owned by T02 and frozen for waves 2 and 3: builders don't edit this file.
//!
//! # Registration pattern (the T02 seam)
//! Every feature module is registered here **once**, already done for all of milestone 1:
//! - `init(&AppHandle)` runs in `setup()` (start watchers, emit events). The stubs do nothing yet.
//! - `handler()` returns that module's own `tauri::generate_handler![...]`. [`ROUTES`] sends every command
//!   whose name starts with the module's prefix (`apps_`, `media_`, ...) to it. **To add a command, give it
//!   your module's prefix and list it in your module's `handler()`.** No edit here.
//! - A plugin a module needs is built by that module (`hotkey::plugin()`, `autostart::plugin()`).
//! - No capability edit is needed for app commands: `build.rs` declares no `AppManifest`, so Tauri allows
//!   every app command (as it did for T01's). Adding an `AppManifest` later would gate *all* of them.
//! - Events: modules emit with `app.emit_to("dock", "<event>", payload)` (the names are in each stub's header).
//!
//! Core commands (the dock window itself) stay in this file and have no module prefix.

mod apps;
mod autostart;
mod backdrop;
mod config;
mod dock_state;
mod hotkey;
mod media;
mod power;
mod runlog;
mod search;
mod status;
mod taskbar;
mod window_list;
mod windows;

use dock_state::Mode;
use serde::Serialize;
use std::sync::Mutex;
use tauri::ipc::Invoke;
use tauri::menu::{Menu, MenuItem};
use tauri::window::{Effect, EffectsBuilder};
use tauri::{AppHandle, Emitter, Manager, RunEvent, WebviewWindow, WindowEvent, Wry};

#[derive(Debug, Serialize, PartialEq)]
pub struct AppInfo {
    name: &'static str,
    version: &'static str,
}

pub fn app_info_value() -> AppInfo {
    AppInfo {
        name: "Driftbar",
        version: env!("CARGO_PKG_VERSION"),
    }
}

/// The backend dock mode. Every change is decide-and-set under one lock ([`DockMode::update`]), so a
/// force-expand can't be undone by a watcher decision computed from a mode read before it.
struct DockMode(Mutex<Mode>);

impl DockMode {
    fn new(initial: Mode) -> Self {
        DockMode(Mutex::new(initial))
    }

    fn get(&self) -> Mode {
        *self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Computes the next mode from the current one and stores it, atomically. Returns `Some(next)` if it changed.
    fn update(&self, f: impl FnOnce(Mode) -> Mode) -> Option<Mode> {
        let mut mode = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let next = f(*mode);
        (next != *mode).then(|| {
            *mode = next;
            next
        })
    }
}

const MENU_QUIT_RESTORE: &str = "quit-restore";
const MENU_AUTOSTART: &str = "autostart-toggle";

#[tauri::command]
fn app_info() -> AppInfo {
    app_info_value()
}

#[tauri::command]
fn get_dock_mode(state: tauri::State<DockMode>) -> Mode {
    state.get()
}

/// Sizes the dock window **once** to the maximum dock width: the primary monitor's work-area width minus
/// `margin` on each side (logical px, from the tokens), `height` tall, bottom center, `offset` above the
/// work area's bottom. Returns the window's logical width. The window never resizes after this. The visible
/// capsule is only the window region (`set_dock_shape`), so slot width changes can't make it flicker.
#[tauri::command]
fn layout_dock(app: AppHandle, height: f64, offset: f64, margin: f64) -> Result<f64, String> {
    let dock = dock_window(&app)?;
    let mon = app.primary_monitor().map_err(|e| e.to_string())?.ok_or("no primary monitor")?;
    let scale = mon.scale_factor();
    let wa = mon.work_area();
    let w = max_dock_width(wa.size.width as i32, (margin * scale).round() as i32);
    let (h, off) = ((height * scale).round() as i32, (offset * scale).round() as i32);
    dock.set_size(tauri::PhysicalSize::new(w as u32, h as u32)).map_err(|e| e.to_string())?;
    let x = wa.position.x + (wa.size.width as i32 - w) / 2;
    let y = wa.position.y + wa.size.height as i32 - off - h;
    dock.set_position(tauri::PhysicalPosition::new(x, y)).map_err(|e| e.to_string())?;
    Ok(w as f64 / scale)
}

/// The max dock width in physical px: the work area minus a margin on each side (at least 1 px).
fn max_dock_width(work_area_width: i32, margin: i32) -> i32 {
    (work_area_width - 2 * margin).max(1)
}

/// Clips the dock window to a capsule of `width` × `height` (logical px), bottom-centered. Everything
/// outside it is not drawn and clicks fall through, so the window can stay at full-dock size while the
/// visible glass animates between pill and dock without resizing the webview.
#[tauri::command]
fn set_dock_shape(app: AppHandle, width: f64, height: f64) -> Result<(), String> {
    let dock = dock_window(&app)?;
    let scale = dock.scale_factor().map_err(|e| e.to_string())?;
    let size = dock.inner_size().map_err(|e| e.to_string())?;
    let (ww, wh) = (size.width as i32, size.height as i32);
    let w = ((width * scale).round() as i32).clamp(1, ww);
    let h = ((height * scale).round() as i32).clamp(1, wh);
    let x = (ww - w) / 2;
    let y = wh - h;
    let d = w.min(h);
    let hwnd = win32::Win32::Foundation::HWND(dock.hwnd().map_err(|e| e.to_string())?.0);
    unsafe {
        use win32::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn};
        // +1: region right/bottom edges are exclusive. The system owns the region after SetWindowRgn.
        let rgn = CreateRoundRectRgn(x, y, x + w + 1, y + h + 1, d, d);
        SetWindowRgn(hwnd, Some(rgn), true);
    }
    backdrop::set_shape(x as f32, y as f32, w as f32, h as f32);
    Ok(())
}

/// Shows the dock (without taking focus) once the front end has painted its first frame, so there is
/// never a blank or white frame.
#[tauri::command]
fn dock_ready(app: AppHandle) -> Result<(), String> {
    let dock = dock_window(&app)?;
    let hwnd = win32::Win32::Foundation::HWND(dock.hwnd().map_err(|e| e.to_string())?.0);
    unsafe {
        use win32::Win32::UI::WindowsAndMessaging::{HWND_TOPMOST, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, ShowWindow};
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    taskbar::log("dock shown");
    Ok(())
}

/// Hides the dock window, for T06's `hidden` mode (a fullscreen app in front): nothing is drawn and nothing
/// catches the pointer. `dock_ready` shows it again.
#[tauri::command]
fn dock_hide(app: AppHandle) -> Result<(), String> {
    let dock = dock_window(&app)?;
    let hwnd = win32::Win32::Foundation::HWND(dock.hwnd().map_err(|e| e.to_string())?.0);
    unsafe {
        use win32::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    taskbar::log("dock hidden");
    Ok(())
}

/// Each window reports in once its page has loaded (proves the hidden search window is really alive).
#[tauri::command]
fn window_ready(label: String) {
    taskbar::log(&format!("window ready: {label}"));
}

#[tauri::command]
fn show_dock_menu(app: AppHandle) -> Result<(), String> {
    let dock = dock_window(&app)?;
    // T06 request: a "Start at sign-in" check item. It only changes on an explicit click (never at launch).
    let autostart_item = tauri::menu::CheckMenuItem::with_id(&app, MENU_AUTOSTART, "Start at sign-in", true, autostart::enabled(&app), None::<&str>).map_err(|e| e.to_string())?;
    let quit = MenuItem::with_id(&app, MENU_QUIT_RESTORE, "Quit and restore taskbar", true, None::<&str>).map_err(|e| e.to_string())?;
    let menu = Menu::with_items(&app, &[&autostart_item, &quit]).map_err(|e| e.to_string())?;
    dock.popup_menu(&menu).map_err(|e| e.to_string())
}

fn dock_window(app: &AppHandle) -> Result<WebviewWindow, String> {
    app.get_webview_window("dock").ok_or_else(|| "dock window missing".into())
}

/// Which native glass to put behind the transparent webview (Tauri's window-vibrancy effects).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Glass {
    /// Host-backdrop blur in a composition visual clipped to the capsule (the T01 blur spike, route B).
    Backdrop,
    Acrylic,
    Blur,
    None,
}

/// Default (DECISIONS #20, #21): `Backdrop` (real blur clipped to the capsule) only when Windows Transparency
/// effects are on **and** "Show accent color on Start and taskbar" is off. Otherwise `None` (CSS glass only):
/// with transparency off, DWM draws every native effect as an opaque fill, and with the accent color on, the
/// backdrop renders solid. `DRIFTBAR_GLASS=backdrop|acrylic|blur|none` overrides either way; an unrecognized
/// value falls back to the default.
fn choose_glass(env: Option<&str>, transparency_on: bool, accent_color_on: bool) -> Glass {
    match env {
        Some("backdrop") => Glass::Backdrop,
        Some("acrylic") => Glass::Acrylic,
        Some("blur") => Glass::Blur,
        Some("none") => Glass::None,
        _ if transparency_on && !accent_color_on => Glass::Backdrop,
        _ => Glass::None,
    }
}

/// A DWORD under HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize, or `default` if it's
/// missing or unreadable.
fn personalize_dword(name: &str, default: u32) -> u32 {
    use win32::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use win32::core::{HSTRING, w};
    let mut value = default;
    let mut size = size_of::<u32>() as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            &HSTRING::from(name),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut _),
            Some(&mut size),
        )
    };
    if r.is_err() { default } else { value }
}

/// EnableTransparency (Settings > Personalization > Colors > Transparency effects). Missing counts as on, as in T01.
fn transparency_effects_on() -> bool {
    personalize_dword("EnableTransparency", 1) != 0
}

/// ColorPrevalence (Settings > Personalization > Colors > Show accent color on Start and taskbar). Missing counts as off.
fn accent_color_on() -> bool {
    personalize_dword("ColorPrevalence", 0) != 0
}

/// The glass in effect, for `get_glass`. Set by [`apply_glass`] at launch; if the front end asks first, the
/// launch choice is computed here (the same pure decision), so both always agree.
static GLASS: Mutex<Option<Glass>> = Mutex::new(None);

fn glass_in_effect() -> Glass {
    let mut g = GLASS.lock().unwrap_or_else(|e| e.into_inner());
    *g.get_or_insert_with(|| choose_glass(std::env::var("DRIFTBAR_GLASS").ok().as_deref(), transparency_effects_on(), accent_color_on()))
}

fn set_glass_in_effect(glass: Glass) {
    *GLASS.lock().unwrap_or_else(|e| e.into_inner()) = Some(glass);
}

/// The glass the dock is drawn with: "backdrop" | "acrylic" | "blur" | "none". "none" means CSS glass only, and the
/// front end then sets `data-glass="css"` (the stronger no-blur tint in tokens.css).
#[tauri::command]
fn get_glass() -> Glass {
    glass_in_effect()
}

fn apply_glass(dock: &WebviewWindow) {
    let env = std::env::var("DRIFTBAR_GLASS").ok();
    let transparency = transparency_effects_on();
    let accent = accent_color_on();
    let glass = choose_glass(env.as_deref(), transparency, accent);
    set_glass_in_effect(glass);
    taskbar::log(&format!("glass: {glass:?} (EnableTransparency on={transparency}, ColorPrevalence on={accent}, DRIFTBAR_GLASS={env:?})"));
    let effect = match glass {
        Glass::Backdrop => {
            match dock.hwnd().map_err(|e| e.to_string()).and_then(|h| backdrop::attach(win32::Win32::Foundation::HWND(h.0)).map_err(|e| e.to_string())) {
                Ok(()) => taskbar::log("backdrop attached"),
                Err(e) => {
                    // Nothing native behind the webview: fall back to the readable CSS tint.
                    set_glass_in_effect(Glass::None);
                    taskbar::log(&format!("ERROR attaching backdrop: {e}; glass in effect: None (CSS)"));
                }
            }
            return;
        }
        Glass::Acrylic => Effect::Acrylic,
        Glass::Blur => Effect::Blur,
        Glass::None => return,
    };
    if let Err(e) = dock.set_effects(EffectsBuilder::new().effect(effect).build()) {
        set_glass_in_effect(Glass::None);
        taskbar::log(&format!("ERROR applying glass {effect:?}: {e}; glass in effect: None (CSS)"));
    }
}

type Handler = Box<dyn Fn(Invoke<Wry>) -> bool + Send + Sync>;

/// Command-name prefix → owning module (same order as [`module_handlers`]). No prefix is a prefix of
/// another, and none matches a core command (both tested).
const ROUTES: [&str; 9] = ["apps_", "window_list_", "status_", "media_", "autostart_", "runlog_", "search_", "power_", "hotkey_"];

fn module_handlers() -> [Handler; 9] {
    [
        Box::new(apps::handler()),
        Box::new(window_list::handler()),
        Box::new(status::handler()),
        Box::new(media::handler()),
        Box::new(autostart::handler()),
        Box::new(runlog::handler()),
        Box::new(search::handler()),
        Box::new(power::handler()),
        Box::new(hotkey::handler()),
    ]
}

/// Which module handles a command, by prefix. None = a core command in this file.
fn route(command: &str) -> Option<usize> {
    ROUTES.iter().position(|p| command.starts_with(p))
}

fn invoke_handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    let modules = module_handlers();
    let core: Handler = Box::new(tauri::generate_handler![app_info, get_dock_mode, layout_dock, set_dock_shape, dock_ready, dock_hide, window_ready, show_dock_menu, get_glass]);
    move |invoke: Invoke<Wry>| match route(invoke.message.command()) {
        Some(i) => modules[i](invoke),
        None => core(invoke),
    }
}

/// Sets the backend dock mode (updates what `get_dock_mode` returns and emits `dock-mode` on a change).
/// The force-expand path for T04's hotkey and T06 is `crate::set_dock_mode(app, Mode::Full)`: no lib.rs edit.
/// A forced `Full` stays until a foreground event that really decides otherwise: our own window (the search
/// panel), shell surfaces and unknown windows keep the current mode (`dock_state::decide`).
#[allow(dead_code)] // the force-expand seam for T04/T06; remove once called
pub(crate) fn set_dock_mode(app: &AppHandle, next: Mode) {
    update_dock_mode(app, |_| next);
}

/// Decide-and-set under the one lock; the emit happens after the lock is released (on change only).
fn update_dock_mode(app: &AppHandle, f: impl FnOnce(Mode) -> Mode) {
    if let Some(next) = app.state::<DockMode>().update(f) {
        let _ = app.emit_to("dock", "dock-mode", next);
    }
}

fn start_dock_state(app: &AppHandle) {
    let initial = dock_state::decide(Mode::Full, windows::current_foreground());
    app.manage(DockMode::new(initial));
    let handle = app.clone();
    windows::watch_foreground(move |fg| {
        update_dock_mode(&handle, |prev| dock_state::decide(prev, fg));
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Restore the taskbar even on a panic (the hook still runs with panic = "abort").
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        taskbar::log(&format!("panic: {info}; restoring taskbar"));
        taskbar::restore();
        default_hook(info);
    }));

    let app = tauri::Builder::default()
        // Must be the first plugin: a second launch exits here, before setup() reads config.json or touches
        // the taskbar (it would otherwise save Driftbar's own hidden state as the user's original).
        .plugin(tauri_plugin_single_instance::init(|_app, _args, _cwd| {
            taskbar::log("second launch ignored (single instance)");
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(hotkey::plugin())
        .plugin(autostart::plugin())
        .invoke_handler(invoke_handler())
        .setup(|app| {
            taskbar::log(&format!("launch v{}", env!("CARGO_PKG_VERSION")));
            taskbar::apply(); // skipped (and logged) with DRIFTBAR_NO_TAKEOVER=1
            if let Some(dock) = app.get_webview_window("dock") {
                apply_glass(&dock);
            }
            start_dock_state(app.handle());
            let handle = app.handle();
            runlog::init(handle);
            autostart::init(handle);
            apps::init(handle);
            window_list::init(handle);
            status::init(handle);
            media::init(handle);
            search::init(handle);
            power::init(handle);
            hotkey::init(handle);
            Ok(())
        })
        .on_menu_event(|app, event| {
            if event.id() == MENU_AUTOSTART {
                let on = !autostart::enabled(app);
                match autostart::set_enabled(app, on) {
                    Ok(()) => taskbar::log(&format!("menu: start at sign-in -> {on}")),
                    Err(e) => taskbar::log(&format!("ERROR menu: start at sign-in -> {on}: {e}")),
                }
            } else if event.id() == MENU_QUIT_RESTORE {
                taskbar::log("menu: quit and restore taskbar");
                runlog::quit_restore();
                app.exit(0);
            }
        })
        .on_window_event(|window, event| {
            // Alt+F4 on the dock quits the app (and restores) rather than leaving a windowless process.
            if window.label() == "dock" && matches!(event, WindowEvent::CloseRequested { .. }) {
                window.app_handle().exit(0);
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(|_app, event| {
        if let RunEvent::Exit = event {
            taskbar::restore();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glass_default_is_backdrop_only_with_transparency_on_and_accent_off() {
        // (transparency, accent color) 2x2, no env.
        assert_eq!(choose_glass(None, true, false), Glass::Backdrop);
        assert_eq!(choose_glass(None, true, true), Glass::None);
        assert_eq!(choose_glass(None, false, false), Glass::None);
        assert_eq!(choose_glass(None, false, true), Glass::None);
        // An unrecognized env value falls back to the default.
        assert_eq!(choose_glass(Some("bogus"), true, false), Glass::Backdrop);
        assert_eq!(choose_glass(Some("bogus"), true, true), Glass::None);
    }

    #[test]
    fn glass_serializes_as_the_ipc_strings() {
        for (g, s) in [(Glass::Backdrop, "backdrop"), (Glass::Acrylic, "acrylic"), (Glass::Blur, "blur"), (Glass::None, "none")] {
            assert_eq!(serde_json::to_value(g).unwrap(), serde_json::json!(s));
        }
    }

    #[test]
    fn glass_env_overrides_the_default() {
        for t in [true, false] {
            for a in [true, false] {
                assert_eq!(choose_glass(Some("none"), t, a), Glass::None);
                assert_eq!(choose_glass(Some("backdrop"), t, a), Glass::Backdrop);
                assert_eq!(choose_glass(Some("blur"), t, a), Glass::Blur);
                assert_eq!(choose_glass(Some("acrylic"), t, a), Glass::Acrylic);
            }
        }
    }

    #[test]
    fn dock_mode_update_reports_changes_only() {
        let m = DockMode::new(Mode::Pill);
        assert_eq!(m.update(|_| Mode::Pill), None);
        assert_eq!(m.update(|_| Mode::Full), Some(Mode::Full));
        assert_eq!(m.get(), Mode::Full);
    }

    #[test]
    fn force_expand_survives_own_shell_and_unknown_foreground_events() {
        use crate::windows::Foreground;
        let m = DockMode::new(Mode::Pill);
        m.update(|_| Mode::Full); // the hotkey's force-expand
        for fg in [Foreground::Own, Foreground::Shell, Foreground::Unknown] {
            assert_eq!(m.update(|prev| dock_state::decide(prev, fg)), None);
        }
        assert_eq!(m.get(), Mode::Full);
    }

    /// The interleaving the review found: a watcher thread deciding from a mode it read before a force-expand.
    /// With decide-and-set under one lock, a force to Full is never undone by an Own/Shell/Unknown event.
    #[test]
    fn concurrent_watcher_events_never_undo_a_force_expand() {
        use crate::windows::Foreground;
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        for _ in 0..200 {
            let m = Arc::new(DockMode::new(Mode::Pill));
            let stop = Arc::new(AtomicBool::new(false));
            let watcher = {
                let (m, stop) = (m.clone(), stop.clone());
                std::thread::spawn(move || {
                    while !stop.load(Ordering::Relaxed) {
                        m.update(|prev| dock_state::decide(prev, Foreground::Own));
                    }
                })
            };
            m.update(|_| Mode::Full);
            std::thread::yield_now();
            stop.store(true, Ordering::Relaxed);
            watcher.join().unwrap();
            assert_eq!(m.get(), Mode::Full);
        }
    }

    #[test]
    fn module_prefixes_never_overlap_or_catch_core_commands() {
        for (i, a) in ROUTES.iter().enumerate() {
            assert!(a.ends_with('_'), "{a} must end with _");
            for (j, b) in ROUTES.iter().enumerate() {
                assert!(i == j || !b.starts_with(a), "{a} is a prefix of {b}");
            }
        }
        for core in ["app_info", "get_dock_mode", "layout_dock", "set_dock_shape", "dock_ready", "dock_hide", "window_ready", "show_dock_menu", "get_glass"] {
            assert_eq!(route(core), None, "core command {core} would be routed to a module");
        }
        assert_eq!(route("apps_list"), Some(0));
        assert_eq!(route("window_list_get"), Some(1));
        assert_eq!(route("hotkey_get"), Some(8));
    }

    #[test]
    fn dock_is_the_work_area_minus_margins() {
        assert_eq!(max_dock_width(1920, 12), 1896);
        assert_eq!(max_dock_width(2880, 18), 2844);
        assert_eq!(max_dock_width(10, 12), 1);
    }

    #[test]
    fn app_info_reports_crate_version() {
        let info = app_info_value();
        assert_eq!(info.name, "Driftbar");
        assert_eq!(info.version, env!("CARGO_PKG_VERSION"));
    }
}
