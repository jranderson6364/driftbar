mod dock_state;
mod taskbar;
mod windows;

use dock_state::Mode;
use serde::Serialize;
use std::sync::Mutex;
use tauri::menu::{Menu, MenuItem};
use tauri::window::{Effect, EffectsBuilder};
use tauri::{AppHandle, Emitter, Manager, RunEvent, WebviewWindow, WindowEvent};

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

struct DockMode(Mutex<Mode>);

const MENU_QUIT_RESTORE: &str = "quit-restore";

#[tauri::command]
fn app_info() -> AppInfo {
    app_info_value()
}

#[tauri::command]
fn get_dock_mode(state: tauri::State<DockMode>) -> Mode {
    *state.0.lock().unwrap()
}

/// Sizes the dock window (logical px, from the tokens) and puts it bottom center of the primary
/// monitor's work area, `offset` above the bottom edge.
#[tauri::command]
fn layout_dock(app: AppHandle, width: f64, height: f64, offset: f64) -> Result<(), String> {
    let dock = dock_window(&app)?;
    let mon = app.primary_monitor().map_err(|e| e.to_string())?.ok_or("no primary monitor")?;
    let scale = mon.scale_factor();
    let wa = mon.work_area();
    let (w, h, off) = ((width * scale).round() as i32, (height * scale).round() as i32, (offset * scale).round() as i32);
    dock.set_size(tauri::PhysicalSize::new(w as u32, h as u32)).map_err(|e| e.to_string())?;
    let x = wa.position.x + (wa.size.width as i32 - w) / 2;
    let y = wa.position.y + wa.size.height as i32 - off - h;
    dock.set_position(tauri::PhysicalPosition::new(x, y)).map_err(|e| e.to_string())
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

/// Each window reports in once its page has loaded (proves the hidden search window is really alive).
#[tauri::command]
fn window_ready(label: String) {
    taskbar::log(&format!("window ready: {label}"));
}

#[tauri::command]
fn show_dock_menu(app: AppHandle) -> Result<(), String> {
    let dock = dock_window(&app)?;
    let quit = MenuItem::with_id(&app, MENU_QUIT_RESTORE, "Quit and restore taskbar", true, None::<&str>).map_err(|e| e.to_string())?;
    let menu = Menu::with_items(&app, &[&quit]).map_err(|e| e.to_string())?;
    dock.popup_menu(&menu).map_err(|e| e.to_string())
}

fn dock_window(app: &AppHandle) -> Result<WebviewWindow, String> {
    app.get_webview_window("dock").ok_or_else(|| "dock window missing".into())
}

/// Which native glass to put behind the transparent webview (Tauri's window-vibrancy effects).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Glass {
    /// Host-backdrop blur in a composition visual clipped to the capsule (the T01 blur spike, route B).
    Backdrop,
    Acrylic,
    Blur,
    None,
}

/// Default is `None` (CSS glass only), whatever the transparency setting: on the T01 test PC, DWM rendered
/// no backdrop blur at all (solid fills, even with transparency on after a sign-out), and the native
/// effects ignore the capsule region. `DRIFTBAR_GLASS=backdrop|acrylic|blur|none` opts in to a native
/// path until blur is verified on a machine where DWM renders it.
fn choose_glass(env: Option<&str>) -> Glass {
    match env {
        Some("backdrop") => Glass::Backdrop,
        Some("acrylic") => Glass::Acrylic,
        Some("blur") => Glass::Blur,
        _ => Glass::None,
    }
}

/// HKCU\...\Themes\Personalize\EnableTransparency (Settings > Personalization > Colors > Transparency effects).
fn transparency_effects_on() -> bool {
    use win32::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use win32::core::w;
    let mut value = 1u32;
    let mut size = size_of::<u32>() as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("EnableTransparency"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut _),
            Some(&mut size),
        )
    };
    r.is_err() || value != 0
}

fn apply_glass(dock: &WebviewWindow) {
    let env = std::env::var("DRIFTBAR_GLASS").ok();
    let transparency = transparency_effects_on();
    // Transparency is still read and logged: a later fallback-surface task keys off it.
    let glass = choose_glass(env.as_deref());
    taskbar::log(&format!("glass: {glass:?} (transparency effects on={transparency}, DRIFTBAR_GLASS={env:?})"));
    let effect = match glass {
        Glass::Backdrop => {
            match dock.hwnd().map_err(|e| e.to_string()).and_then(|h| backdrop::attach(win32::Win32::Foundation::HWND(h.0)).map_err(|e| e.to_string())) {
                Ok(()) => taskbar::log("backdrop attached"),
                Err(e) => taskbar::log(&format!("ERROR attaching backdrop: {e}")),
            }
            return;
        }
        Glass::Acrylic => Effect::Acrylic,
        Glass::Blur => Effect::Blur,
        Glass::None => return,
    };
    if let Err(e) = dock.set_effects(EffectsBuilder::new().effect(effect).build()) {
        taskbar::log(&format!("ERROR applying glass {effect:?}: {e}"));
    }
}

/// Route B of the blur spike: a Windows.UI.Composition visual *behind* the dock's transparent WebView2
/// (a `DesktopWindowTarget` with `isTopmost = false` on the dock's own HWND), painted with the system
/// host-backdrop brush (a blur of whatever is behind the window) and clipped by a rounded-rectangle
/// geometry with radius = height / 2. `set_shape` moves the clip in lockstep with the window region on
/// every animation frame. Everything lives on the main thread, which owns the DispatcherQueue.
mod backdrop {
    use std::cell::RefCell;
    use win32::System::DispatcherQueueController;
    use win32::UI::Composition::Desktop::DesktopWindowTarget;
    use win32::UI::Composition::{CompositionRoundedRectangleGeometry, Compositor};
    use win32::Win32::Foundation::HWND;
    use win32::Win32::Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute};
    use win32::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
    use win32::Win32::System::WinRT::{CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions};
    use win32::core::{BOOL, Interface};
    use windows_numerics::Vector2;

    struct State {
        _queue: DispatcherQueueController,
        _compositor: Compositor,
        _target: DesktopWindowTarget,
        geometry: CompositionRoundedRectangleGeometry,
    }

    thread_local! {
        static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    }

    pub fn attach(hwnd: HWND) -> win32::core::Result<()> {
        unsafe {
            let on = BOOL(1);
            DwmSetWindowAttribute(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, &on as *const _ as _, size_of::<BOOL>() as u32)?;
        }
        let opts = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_NONE };
        let queue = unsafe { CreateDispatcherQueueController(opts)? };
        let compositor = Compositor::new()?;
        let interop: ICompositorDesktopInterop = compositor.cast()?;
        let target = unsafe { interop.CreateDesktopWindowTarget(hwnd, false)? };
        let visual = compositor.CreateSpriteVisual()?;
        visual.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        visual.SetBrush(&compositor.CreateHostBackdropBrush()?)?;
        let geometry = compositor.CreateRoundedRectangleGeometry()?;
        visual.SetClip(&compositor.CreateGeometricClipWithGeometry(&geometry)?)?;
        target.SetRoot(&visual)?;
        STATE.with(|s| *s.borrow_mut() = Some(State { _queue: queue, _compositor: compositor, _target: target, geometry }));
        Ok(())
    }

    /// Physical px within the window. No-op unless the backdrop is attached (and off the main thread).
    pub fn set_shape(x: f32, y: f32, w: f32, h: f32) {
        STATE.with(|s| {
            if let Some(st) = s.borrow().as_ref() {
                let r = h.min(w) / 2.0;
                let _ = st.geometry.SetOffset(Vector2 { X: x, Y: y });
                let _ = st.geometry.SetSize(Vector2 { X: w, Y: h });
                let _ = st.geometry.SetCornerRadius(Vector2 { X: r, Y: r });
            }
        });
    }
}

fn start_dock_state(app: &AppHandle) {
    let initial = dock_state::decide(Mode::Full, windows::current_foreground());
    app.manage(DockMode(Mutex::new(initial)));
    let handle = app.clone();
    windows::watch_foreground(move |fg| {
        let state = handle.state::<DockMode>();
        let mut mode = state.0.lock().unwrap();
        let next = dock_state::decide(*mode, fg);
        if next != *mode {
            *mode = next;
            let _ = handle.emit_to("dock", "dock-mode", next);
        }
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
        .invoke_handler(tauri::generate_handler![app_info, get_dock_mode, layout_dock, set_dock_shape, dock_ready, window_ready, show_dock_menu])
        .setup(|app| {
            taskbar::log(&format!("launch v{}", env!("CARGO_PKG_VERSION")));
            taskbar::apply();
            if let Some(dock) = app.get_webview_window("dock") {
                apply_glass(&dock);
            }
            start_dock_state(app.handle());
            Ok(())
        })
        .on_menu_event(|app, event| {
            if event.id() == MENU_QUIT_RESTORE {
                taskbar::log("menu: quit and restore taskbar");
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
    fn glass_defaults_to_css_and_native_paths_are_opt_in() {
        assert_eq!(choose_glass(None), Glass::None);
        assert_eq!(choose_glass(Some("none")), Glass::None);
        assert_eq!(choose_glass(Some("bogus")), Glass::None);
        assert_eq!(choose_glass(Some("backdrop")), Glass::Backdrop);
        assert_eq!(choose_glass(Some("blur")), Glass::Blur);
        assert_eq!(choose_glass(Some("acrylic")), Glass::Acrylic);
    }

    #[test]
    fn app_info_reports_crate_version() {
        let info = app_info_value();
        assert_eq!(info.name, "Driftbar");
        assert_eq!(info.version, env!("CARGO_PKG_VERSION"));
    }
}
