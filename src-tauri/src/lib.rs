//! Driftbar backend entry point. Owned by T02 (frozen for M1 waves 2 and 3), then by T14 for M2's moving dock.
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
//!
//! # M2 (T14): the moving dock
//! - The dock window is a fixed logical box placed by `glide.rs` (`layout_dock` sets it up at M1's place, the
//!   primary monitor's bottom middle). The page reports capsule sizes with `set_dock_shapes`; `glide.rs` lays them
//!   out at the placement's anchor and sets the window region (the union of one or two capsules) and backdrop clips.
//! - Moving: `dock_state::place(app, monitor, spot)` (the `dock_place` command; T15 and T17 call the function). The
//!   page follows the `dock-placement` event; `get_dock_layout` returns the last one.
//! - Display changes (`windows::watch_displays`, and the dock's own scale changes) re-lay the dock out after a
//!   debounce ([`DISPLAY_DEBOUNCE`]).
//! - `DRIFTBAR_PLACE_TEST=1`: a debug cycle through the spots, the B pair, the pill and both monitors ([`place_test`]).
//!
//! # M3 (T23): the glance seams
//! Registered here once for M3's wave 2: `google` (`google_`), `glance` (`glance_`), `ai_usage` (`ai_usage_`), `card`
//! (`card_`, the third window) and `ics` (no commands). The frozen types and commands are in each module's header and
//! `tasks/handoff/T23.md`. The dock menu's "Connect Google" / "Disconnect Google" follows `google::connected()`.

mod ai_usage;
mod apps;
mod autostart;
mod backdrop;
mod capture;
mod card;
mod config;
mod dock_state;
mod drag;
mod glance;
mod glide;
mod google;
mod hotkey;
mod ics;
mod media;
mod placement;
mod power;
mod runlog;
mod search;
mod status;
mod taskbar;
mod window_list;
mod windows;

use dock_state::{DockState, Mode};
use serde::Serialize;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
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

/// What `get_dock_mode` returns and what the `dock-mode` event carries: the mode plus a sequence number that grows
/// with every change (T07). Emits happen after the lock is released and can reorder across threads, and the page reads
/// a snapshot while already subscribed, so the page applies only a `seq` newer than the last one it applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct DockSnapshot {
    mode: Mode,
    seq: u64,
}

/// The backend dock state. Every change is decide-and-set under one lock ([`DockMode::update`]), so a
/// force-expand can't be undone by a watcher decision computed from a state read before it.
struct DockMode(Mutex<(DockState, u64)>);

impl DockMode {
    fn new(initial: Mode) -> Self {
        DockMode(Mutex::new((DockState::new(initial), 0)))
    }

    fn snapshot(&self) -> DockSnapshot {
        let g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        DockSnapshot { mode: g.0.mode, seq: g.1 }
    }

    #[cfg(test)]
    fn get(&self) -> Mode {
        self.snapshot().mode
    }

    /// Computes the next state from the current one and stores it, atomically. Returns the new snapshot if the
    /// displayed mode changed (the sequence number is bumped under the same lock).
    fn update(&self, f: impl FnOnce(DockState) -> DockState) -> Option<DockSnapshot> {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let next = f(g.0);
        let changed = next.mode != g.0.mode;
        g.0 = next;
        changed.then(|| {
            g.1 += 1;
            DockSnapshot { mode: next.mode, seq: g.1 }
        })
    }
}

const MENU_QUIT_RESTORE: &str = "quit-restore";
const MENU_AUTOSTART: &str = "autostart-toggle";
const MENU_AUTO_PLACEMENT: &str = "auto-placement";
const MENU_GOOGLE: &str = "google-connect";

/// The dock's monitor and spot when the menu opened (T17): the menu event arrives later, after the dock may have moved.
static MENU_PLACEMENT: Mutex<Option<(String, dock_state::Spot)>> = Mutex::new(None);
/// Whether Google was connected when the menu opened (T23): the click does what its label said.
static MENU_GOOGLE_CONNECTED: AtomicBool = AtomicBool::new(false);

#[tauri::command]
fn app_info() -> AppInfo {
    app_info_value()
}

#[tauri::command]
fn get_dock_mode(state: tauri::State<DockMode>) -> DockSnapshot {
    state.snapshot()
}

/// `DRIFTBAR_SIMULATE_STARTUP_FAILURE` (T07, for testing the readiness deadline without breaking anything):
/// `error` makes `layout_dock` fail (the page reports a startup error), `silent` makes the backend ignore the page's
/// ready reports (the deadline passes). Anything else: normal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SimulatedFailure {
    None,
    Error,
    Silent,
}

fn simulated_failure(env: Option<&str>) -> SimulatedFailure {
    match env.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("error") => SimulatedFailure::Error,
        Some("silent") => SimulatedFailure::Silent,
        _ => SimulatedFailure::None,
    }
}

fn simulated_failure_by_env() -> SimulatedFailure {
    simulated_failure(std::env::var("DRIFTBAR_SIMULATE_STARTUP_FAILURE").ok().as_deref())
}

type Startup = taskbar::StartupGuard<taskbar::SystemTakeover>;

/// When setup() ran, for the launch → ready time.
static LAUNCHED: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

/// Feeds the readiness guard. A restore sleeps (`taskbar::restore`), so an event that can restore runs on its own
/// thread, never on the main thread a sync command runs on.
fn startup_event(app: &AppHandle, event: taskbar::StartupEvent, why: String) {
    let app = app.clone();
    let run = move || {
        let Some(guard) = app.try_state::<Startup>() else { return };
        let before_ready = event == taskbar::StartupEvent::Ready;
        let state = guard.on(event, &why);
        if before_ready && state == taskbar::Startup::Ready {
            if let Some(t) = LAUNCHED.get().filter(|_| !READY_LOGGED.swap(true, Ordering::SeqCst)) {
                taskbar::log(&format!("startup: dock ready {} ms after launch (deadline {} s); takeover kept", t.elapsed().as_millis(), taskbar::READY_DEADLINE.as_secs()));
            }
        } else if before_ready && state == taskbar::Startup::Restored && !READY_LOGGED.swap(true, Ordering::SeqCst) {
            taskbar::log("startup: dock ready after the taskbar was restored; staying a plain dock (no re-takeover)");
        }
    };
    if event == taskbar::StartupEvent::Ready {
        run();
    } else {
        std::thread::spawn(run);
    }
}

static READY_LOGGED: AtomicBool = AtomicBool::new(false);

/// The page's startup sequence failed (`error` set), or finished while the dock starts hidden (`error` null: a
/// fullscreen app is in front, so nothing may be shown and `dock_ready` doesn't run yet). When the dock starts
/// visible, "ready" comes from `dock_ready` once the window is really shown.
#[tauri::command]
fn dock_startup(app: AppHandle, error: Option<String>) {
    if simulated_failure_by_env() == SimulatedFailure::Silent {
        taskbar::log("startup: DRIFTBAR_SIMULATE_STARTUP_FAILURE=silent: ignoring the page's startup report");
        return;
    }
    match error {
        None => startup_event(&app, taskbar::StartupEvent::Ready, String::new()),
        Some(e) => {
            taskbar::log(&format!("ERROR startup: the dock page reported: {e}"));
            startup_event(&app, taskbar::StartupEvent::Error, format!("the dock page failed to start ({e})"));
        }
    }
}

/// Sizes and places the dock window (T14): a fixed logical box (`glide::box_logical`) at the first placement, M1's
/// place (bottom middle of the primary monitor, `offset` above its work area). `height` is the dock's height and
/// `margin` the gap kept to the monitor's sides (logical px, from the tokens). Returns the first `layout` placement
/// event: the box, the widest horizontal capsule and the anchor the page lays its capsules out at. The window's logical
/// size never changes after this; the visible glass is only the window region (`set_dock_shapes`), so slot width
/// changes can't make it flicker.
#[tauri::command]
fn layout_dock(app: AppHandle, height: f64, offset: f64, margin: f64) -> Result<glide::PlacementEvent, String> {
    if simulated_failure_by_env() == SimulatedFailure::Error {
        return Err("DRIFTBAR_SIMULATE_STARTUP_FAILURE=error: simulated layout_dock failure".into());
    }
    let dock = dock_window(&app)?;
    let hwnd = dock.hwnd().map_err(|e| e.to_string())?.0 as isize;
    let ev = glide::layout_window(&app, hwnd, height, offset, margin)?;
    // T17: the dock starts at bottom middle; a Fixed spot on that monitor is restored by one evaluation.
    placement::reevaluate("startup");
    Ok(ev)
}

/// The page's capsule sizes for an orientation (logical px): `{ main: { w, h }, island?: { w, h }, gap? }`. At rest the
/// backend lays them out at the placement's anchor and clips the window to them (the union of the capsules, two
/// backdrop sprites for option B). Everything outside is not drawn and clicks fall through. Main thread (sync).
#[tauri::command]
fn set_dock_shapes(orientation: dock_state::Orientation, shapes: glide::Shapes) {
    glide::set_shapes(orientation, shapes);
}

/// Moves the dock to `spot` on `monitor` (a `Monitor::id`; an unknown one goes to the primary's bottom middle). The
/// page follows the `dock-placement` events.
#[tauri::command]
fn dock_place(app: AppHandle, monitor: String, spot: dock_state::Spot) {
    dock_state::place(&app, &monitor, spot);
}

/// The last `dock-placement` event (layout, start or end), or null before `layout_dock`.
#[tauri::command]
fn get_dock_layout() -> Option<glide::PlacementEvent> {
    glide::snapshot()
}

/// Shows the dock (without taking focus) once the front end has painted its first frame, so there is
/// never a blank or white frame. It also counts as "ready" for the startup deadline (idempotent). After a restore it
/// still shows the dock: Driftbar keeps running as a plain dock.
#[tauri::command]
fn dock_ready(app: AppHandle) -> Result<(), String> {
    if simulated_failure_by_env() == SimulatedFailure::Silent {
        return Ok(()); // simulate a page that never gets its window up
    }
    // Ready (for the startup deadline) only once the window is really visible; a failed show is a startup error, so
    // the taskbar comes back right away instead of at the deadline.
    match show_dock(&app) {
        Ok(()) => {
            startup_event(&app, taskbar::StartupEvent::Ready, String::new());
            taskbar::log("dock shown");
            place_test(&app);
            Ok(())
        }
        Err(e) => {
            taskbar::log(&format!("ERROR showing the dock: {e}"));
            startup_event(&app, taskbar::StartupEvent::Error, format!("the dock window could not be shown ({e})"));
            Err(e)
        }
    }
}

/// Shows the dock without activating it and checks that it is visible afterwards.
fn show_dock(app: &AppHandle) -> Result<(), String> {
    let dock = dock_window(app)?;
    let hwnd = win32::Win32::Foundation::HWND(dock.hwnd().map_err(|e| e.to_string())?.0);
    let visible = unsafe {
        use win32::Win32::UI::WindowsAndMessaging::{HWND_TOPMOST, IsWindowVisible, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, ShowWindow};
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        IsWindowVisible(hwnd).as_bool()
    };
    if visible { Ok(()) } else { Err("the dock window is not visible after ShowWindow".into()) }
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

/// T17: the page saw a press on the dock's background or clock move past the threshold: start dragging the dock to a
/// spot (`drag.rs`). The end comes back as the `dock-drag` event.
#[tauri::command]
fn dock_drag_start(app: AppHandle) {
    #[cfg(windows)]
    drag::start(&app);
    #[cfg(not(windows))]
    let _ = app;
}

#[tauri::command]
fn show_dock_menu(app: AppHandle) -> Result<(), String> {
    let dock = dock_window(&app)?;
    #[cfg(windows)]
    if drag::dragging() {
        return Ok(()); // a right-click cancels a drag; it never opens the menu
    }
    // T06 request: a "Start at sign-in" check item. It only changes on an explicit click (never at launch).
    let autostart_item = tauri::menu::CheckMenuItem::with_id(&app, MENU_AUTOSTART, "Start at sign-in", true, autostart::enabled(&app), None::<&str>).map_err(|e| e.to_string())?;
    let quit = MenuItem::with_id(&app, MENU_QUIT_RESTORE, "Quit and restore taskbar", true, None::<&str>).map_err(|e| e.to_string())?;
    // T17: Auto placement for the dock's current monitor; when unchecked it says where the dock is fixed.
    let here = glide::snapshot().map(|ev| (ev.monitor, ev.spot));
    *MENU_PLACEMENT.lock().unwrap_or_else(|e| e.into_inner()) = here.clone();
    let fixed = here.as_ref().and_then(|(m, _)| placement::fixed_spot(&config::placement(), m));
    let auto_item = tauri::menu::CheckMenuItem::with_id(&app, MENU_AUTO_PLACEMENT, drag::menu_label(fixed), here.is_some(), fixed.is_none(), None::<&str>).map_err(|e| e.to_string())?;
    // T23 (SPEC-M3 #1): sign in to Google, or out again.
    let google_on = google::connected(); // cached state, no I/O (main thread)
    MENU_GOOGLE_CONNECTED.store(google_on, Ordering::SeqCst);
    let google_item = MenuItem::with_id(&app, MENU_GOOGLE, google_menu_label(google_on), true, None::<&str>).map_err(|e| e.to_string())?;
    let menu = Menu::with_items(&app, &[&auto_item, &autostart_item, &google_item, &quit]).map_err(|e| e.to_string())?;
    dock.popup_menu(&menu).map_err(|e| e.to_string())
}

fn google_menu_label(connected: bool) -> &'static str {
    if connected { "Disconnect Google" } else { "Connect Google" }
}

/// The Google item was clicked: connect or disconnect on a worker thread (the sign-in waits for the browser, up to
/// 30 minutes; the main thread must never block on it).
fn on_google_click(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let connect = !MENU_GOOGLE_CONNECTED.load(Ordering::SeqCst);
        let (what, r) = if connect { ("connect", google::connect(&app)) } else { ("disconnect", google::disconnect(&app)) };
        match r {
            Ok(()) => taskbar::log(&format!("menu: google {what}")),
            Err(e) => taskbar::log(&format!("ERROR menu: google {what}: {e}")),
        }
    });
}

/// The Auto placement item was clicked: flip that monitor between auto and fixed-where-it-is.
fn on_auto_placement_click() {
    let Some((monitor, spot)) = MENU_PLACEMENT.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
    let auto_now = placement::fixed_spot(&config::placement(), &monitor).is_some();
    match config::set_monitor_placement(&monitor, Some(drag::menu_entry(auto_now, spot))) {
        Ok(()) => taskbar::log(&format!("menu: auto placement on {monitor} -> {}", if auto_now { "auto".to_string() } else { format!("fixed at {}", spot.name()) })),
        Err(e) => taskbar::log(&format!("ERROR menu: auto placement on {monitor}: {e}")),
    }
    if auto_now {
        placement::reevaluate("auto placement on");
    }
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
const ROUTES: [&str; 14] = ["apps_", "window_list_", "status_", "media_", "autostart_", "runlog_", "search_", "power_", "hotkey_", "placement_", "google_", "glance_", "ai_usage_", "card_"];

fn module_handlers() -> [Handler; 14] {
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
        Box::new(placement::handler()),
        Box::new(google::handler()),
        Box::new(glance::handler()),
        Box::new(ai_usage::handler()),
        Box::new(card::handler()),
    ]
}

/// Which module handles a command, by prefix. None = a core command in this file.
fn route(command: &str) -> Option<usize> {
    ROUTES.iter().position(|p| command.starts_with(p))
}

fn invoke_handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    let modules = module_handlers();
    let core: Handler = Box::new(tauri::generate_handler![app_info, get_dock_mode, layout_dock, set_dock_shapes, dock_place, get_dock_layout, dock_ready, dock_startup, dock_hide, window_ready, show_dock_menu, get_glass, dock_drag_start]);
    move |invoke: Invoke<Wry>| match route(invoke.message.command()) {
        Some(i) => modules[i](invoke),
        None => core(invoke),
    }
}

/// The only way the backend dock state changes (the watcher, `dock_state::force_expand` and `release_force`):
/// decide-and-set under the one lock; `get_dock_mode` reads the same state, and `dock-mode` is emitted after the lock
/// is released, on a change of the displayed mode only, with its sequence number.
pub(crate) fn update_dock_state(app: &AppHandle, f: impl FnOnce(DockState) -> DockState) {
    let Some(state) = app.try_state::<DockMode>() else { return };
    if let Some(snap) = state.update(f) {
        taskbar::log(&format!("dock mode: {:?} (seq {})", snap.mode, snap.seq));
        let _ = app.emit_to("dock", "dock-mode", snap);
    }
}

fn start_dock_state(app: &AppHandle) {
    // The place test drives the mode itself (full, then the pill step), so the run is the same whatever window is in
    // front: the foreground watcher's decisions are ignored while it is on.
    let initial = if place_test_enabled() { Mode::Full } else { dock_state::decide(Mode::Full, windows::current_foreground()) };
    app.manage(DockMode::new(initial));
    let handle = app.clone();
    windows::watch_foreground(move |fg| {
        if !place_test_enabled() {
            update_dock_state(&handle, |s| s.foreground(fg));
        }
    });
}

/// `DRIFTBAR_PLACE_TEST=1`, read once.
pub(crate) fn place_test_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("DRIFTBAR_PLACE_TEST").is_ok_and(|v| v.trim() == "1"))
}

/// A display change re-lays the dock out this long after the last related message (SPEC-M2 #1: within 2 s).
const DISPLAY_DEBOUNCE: Duration = Duration::from_millis(400);
static DISPLAY_GEN: AtomicU64 = AtomicU64::new(0);

/// Debounces display, scaling and settings messages (WM_SETTINGCHANGE comes in bursts), then re-reads the monitors on
/// the main thread. Never touches the glide engine from the message's own thread (re-entrancy, see `glide.rs`).
fn on_display_message(app: &AppHandle, why: &'static str) {
    let generation = DISPLAY_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(DISPLAY_DEBOUNCE);
        if DISPLAY_GEN.load(Ordering::SeqCst) == generation {
            let a = app.clone();
            let _ = app.run_on_main_thread(move || glide::display_event(&a, why));
        }
    });
}

/// `DRIFTBAR_PLACE_TEST=1` (T14, off by default): once the dock is shown, cycle it through the spots with the real
/// machinery so the Lead can watch, logging one `glide:` line per step and a `place test cycle` summary.
/// `DRIFTBAR_PLACE_TEST_CYCLES=n` quits after n cycles and a 15 s rest (a sampler can measure "at rest").
fn place_test(app: &AppHandle) {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if !place_test_enabled() || STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let cycles: Option<u32> = std::env::var("DRIFTBAR_PLACE_TEST_CYCLES").ok().and_then(|v| v.trim().parse().ok()).filter(|n| *n > 0);
    let app = app.clone();
    std::thread::spawn(move || {
        use dock_state::Spot::*;
        const DWELL: Duration = Duration::from_secs(3);
        let monitors = windows::monitors();
        let id = |i: usize| monitors.get(i).map(|m| m.id.clone());
        let Some(m0) = id(0) else { return };
        #[derive(Clone)]
        enum Step {
            Go(String, dock_state::Spot),
            Pill(bool),
        }
        let mut steps: Vec<Step> = [BottomRight, TopRight, TopMiddle, TopLeft, BottomLeft, LeftMiddle].into_iter().map(|s| Step::Go(m0.clone(), s)).collect();
        steps.extend([Step::Pill(true), Step::Pill(false), Step::Go(m0.clone(), RightMiddle), Step::Go(m0.clone(), BottomMiddle)]);
        if let Some(m1) = id(1) {
            steps.extend([Step::Go(m1.clone(), BottomMiddle), Step::Go(m1.clone(), RightMiddle), Step::Go(m0.clone(), RightMiddle), Step::Go(m1.clone(), BottomMiddle), Step::Go(m0.clone(), BottomMiddle)]);
        }
        taskbar::log(&format!("place test: ON, {} monitors, {} steps per cycle, cycles {cycles:?}", monitors.len(), steps.len()));
        let mut cycle = 0;
        loop {
            cycle += 1;
            let (checks0, mismatches0) = glide::readback_count();
            let mut glides = 0;
            for step in &steps {
                std::thread::sleep(DWELL);
                match step {
                    Step::Go(m, s) => {
                        let before = glide::test_steps_done();
                        dock_state::place(&app, m, *s);
                        let t0 = Instant::now();
                        while glide::test_steps_done() == before && t0.elapsed() < Duration::from_secs(3) {
                            std::thread::sleep(Duration::from_millis(20));
                        }
                        glides += 1;
                    }
                    // The pill at the current spot through the real path: the backend mode -> the page's collapse ->
                    // set_dock_shapes (the foreground watcher is ignored during the test, see start_dock_state).
                    Step::Pill(on) => {
                        let mode = if *on { Mode::Pill } else { Mode::Full };
                        taskbar::log(&format!("place test: mode -> {mode:?}"));
                        update_dock_state(&app, |_| DockState::new(mode));
                    }
                }
            }
            let (checks, mismatches) = glide::readback_count();
            taskbar::log(&format!("place test cycle {cycle}: {glides} glides, {} readback checks, {} mismatching", checks - checks0, mismatches - mismatches0));
            if cycles.is_some_and(|c| cycle >= c) {
                taskbar::log("place test: cycles done; resting 15 s, then quitting");
                std::thread::sleep(Duration::from_secs(15));
                taskbar::log("place test: quitting");
                let a = app.clone();
                let _ = app.run_on_main_thread(move || a.exit(0));
                return;
            }
        }
    });
}

const SEARCH: &str = "search";

fn search_visible(app: &AppHandle) -> bool {
    app.get_webview_window(SEARCH).and_then(|w| w.is_visible().ok()).unwrap_or(false)
}

/// Bumped by each panel watcher; an older watcher stops as soon as it sees a newer one.
static PANEL_WATCH: AtomicU64 = AtomicU64::new(0);

/// How the panel watcher waits (T07 fix 3). Polling runs only while the panel is open (nothing ticks at rest).
const PANEL_SHOW_WAIT: Duration = Duration::from_millis(1500);
const PANEL_POLL: Duration = Duration::from_millis(40);
/// After the panel hides, let the foreground settle before reading it, then read it once more a little later:
/// Chrome in fullscreen reported a rect 1 px short of the monitor right after getting focus back (T07 repro).
const PANEL_SETTLE: [Duration; 2] = [Duration::from_millis(150), Duration::from_millis(600)];

/// Watches the search panel until it is dismissed, by any path (Esc, blur, Alt+F4, the hotkey, the dock button,
/// launching a result, a power action), then releases any force-expand and reconciles with the real foreground. If
/// the panel never shows (a failed show), it releases right away. Started by the hotkey and on every panel focus.
pub(crate) fn watch_panel_dismissal(app: &AppHandle) {
    let generation = PANEL_WATCH.fetch_add(1, Ordering::SeqCst) + 1;
    let current = move || PANEL_WATCH.load(Ordering::SeqCst) == generation;
    let app = app.clone();
    std::thread::spawn(move || {
        let t0 = Instant::now();
        while !search_visible(&app) {
            if !current() {
                return;
            }
            if t0.elapsed() > PANEL_SHOW_WAIT {
                taskbar::log("search panel never showed; releasing the force-expand");
                dock_state::release_force(&app);
                return;
            }
            std::thread::sleep(PANEL_POLL);
        }
        while search_visible(&app) {
            if !current() {
                return;
            }
            std::thread::sleep(PANEL_POLL);
        }
        for wait in PANEL_SETTLE {
            std::thread::sleep(wait);
            if !current() || search_visible(&app) {
                return; // reopened: the newer watcher owns it
            }
            dock_state::release_force(&app);
        }
    });
}

/// What a window's close request (Alt+F4, WM_CLOSE) does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CloseAction {
    /// The dock: quit the app (and restore the taskbar) rather than leave a windowless process.
    Quit,
    /// The search panel: never destroy it (the hotkey couldn't reopen it); reset and hide instead.
    HideSearch,
    /// The glance card (T23): never destroy it (nothing recreates it); just hide it.
    HideCard,
    Allow,
}

fn close_action(label: &str) -> CloseAction {
    match label {
        "dock" => CloseAction::Quit,
        SEARCH => CloseAction::HideSearch,
        card::WINDOW => CloseAction::HideCard,
        _ => CloseAction::Allow,
    }
}

/// Alt+F4 on the panel: ask the page to reset and hide (like the hotkey), with a backstop if it doesn't.
fn hide_search_on_close(app: &AppHandle) {
    let _ = app.emit_to(SEARCH, search::EVENT_CLOSE, ());
    let h = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        let _ = search::hide(&h, "alt+f4 backstop");
    });
}

/// Arms the readiness deadline (T07 fix 1): if the dock hasn't reported ready by then, restore the taskbar.
fn start_ready_deadline(app: &AppHandle) {
    let _ = LAUNCHED.set(Instant::now());
    app.manage(Startup::new(taskbar::SystemTakeover));
    let h = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(taskbar::READY_DEADLINE);
        let why = format!("the dock did not report ready within {} s", taskbar::READY_DEADLINE.as_secs());
        if let Some(g) = h.try_state::<Startup>() {
            g.on(taskbar::StartupEvent::Deadline, &why);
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
        .plugin(hotkey::plugin())
        .plugin(autostart::plugin())
        .invoke_handler(invoke_handler())
        .setup(|app| {
            taskbar::log(&format!("launch v{}", env!("CARGO_PKG_VERSION")));
            taskbar::apply(); // skipped (and logged) with DRIFTBAR_NO_TAKEOVER=1
            start_ready_deadline(app.handle());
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
            placement::init(handle);
            google::init(handle);
            ics::init(handle);
            glance::init(handle);
            ai_usage::init(handle);
            card::init(handle);
            let h = handle.clone();
            windows::watch_displays(move |why| on_display_message(&h, why));
            Ok(())
        })
        .on_menu_event(|app, event| {
            if event.id() == MENU_AUTOSTART {
                let on = !autostart::enabled(app);
                match autostart::set_enabled(app, on) {
                    Ok(()) => taskbar::log(&format!("menu: start at sign-in -> {on}")),
                    Err(e) => taskbar::log(&format!("ERROR menu: start at sign-in -> {on}: {e}")),
                }
            } else if event.id() == MENU_GOOGLE {
                on_google_click(app);
            } else if event.id() == MENU_AUTO_PLACEMENT {
                on_auto_placement_click();
            } else if event.id() == MENU_QUIT_RESTORE {
                taskbar::log("menu: quit and restore taskbar");
                runlog::quit_restore();
                app.exit(0);
            }
        })
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => match close_action(window.label()) {
                CloseAction::Quit => window.app_handle().exit(0),
                CloseAction::HideSearch => {
                    api.prevent_close();
                    taskbar::log("search: close requested (Alt+F4); hiding instead");
                    hide_search_on_close(window.app_handle());
                }
                CloseAction::HideCard => {
                    api.prevent_close();
                    let _ = window.hide();
                }
                CloseAction::Allow => {}
            },
            // Every time the panel gets focus (hotkey, dock button), watch for its dismissal (fix 3).
            WindowEvent::Focused(true) if window.label() == SEARCH => watch_panel_dismissal(window.app_handle()),
            // The dock's own DPI changed (a crossing, or the user re-scaled its monitor).
            WindowEvent::ScaleFactorChanged { .. } if window.label() == "dock" => {
                // At rest: re-apply at the new scale right away (posted, never inside the WM_DPICHANGED call), then the
                // debounced monitor re-read. During a glide the engine ignores the first and defers the second.
                let app = window.app_handle().clone();
                let a = app.clone();
                let _ = app.run_on_main_thread(move || glide::dock_scale_changed(&a));
                on_display_message(window.app_handle(), "dock scale changed");
            }
            _ => {}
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
    fn dock_mode_update_reports_changes_only_with_a_growing_seq() {
        let m = DockMode::new(Mode::Pill);
        assert_eq!(m.snapshot(), DockSnapshot { mode: Mode::Pill, seq: 0 });
        assert_eq!(m.update(|s| s), None);
        assert_eq!(m.update(DockState::force), Some(DockSnapshot { mode: Mode::Full, seq: 1 }));
        assert_eq!(m.update(DockState::force), None, "a second force changes nothing shown");
        assert_eq!(m.update(|s| s.release(crate::windows::Foreground::Unknown)), Some(DockSnapshot { mode: Mode::Pill, seq: 2 }));
        assert_eq!(m.get(), Mode::Pill);
    }

    #[test]
    fn dock_snapshot_serializes_for_the_page() {
        let v = serde_json::to_value(DockSnapshot { mode: Mode::Hidden, seq: 7 }).unwrap();
        assert_eq!(v, serde_json::json!({ "mode": "hidden", "seq": 7 }));
    }

    #[test]
    fn force_expand_survives_own_shell_and_unknown_foreground_events() {
        use crate::windows::Foreground;
        let m = DockMode::new(Mode::Pill);
        m.update(DockState::force); // the hotkey's force-expand
        for fg in [Foreground::Own, Foreground::Shell, Foreground::Unknown] {
            assert_eq!(m.update(|s| s.foreground(fg)), None);
        }
        assert_eq!(m.get(), Mode::Full);
    }

    /// The interleaving the review found: a watcher thread deciding from a mode it read before a force-expand.
    /// With decide-and-set under one lock, a force to Full is never undone by an Own/Shell/Unknown event.
    #[test]
    fn concurrent_watcher_events_never_undo_a_force_expand() {
        use crate::windows::Foreground;
        use std::sync::Arc;
        for _ in 0..200 {
            let m = Arc::new(DockMode::new(Mode::Pill));
            let stop = Arc::new(AtomicBool::new(false));
            let watcher = {
                let (m, stop) = (m.clone(), stop.clone());
                std::thread::spawn(move || {
                    while !stop.load(Ordering::Relaxed) {
                        m.update(|s| s.foreground(Foreground::Own));
                    }
                })
            };
            m.update(DockState::force);
            std::thread::yield_now();
            stop.store(true, Ordering::Relaxed);
            watcher.join().unwrap();
            assert_eq!(m.get(), Mode::Full);
            // ...and the release (T07) still finds the remembered mode.
            m.update(|s| s.release(Foreground::Own));
            assert_eq!(m.get(), Mode::Pill);
        }
    }

    #[test]
    fn concurrent_changes_get_distinct_increasing_seqs() {
        use crate::windows::Foreground;
        use std::sync::Arc;
        let m = Arc::new(DockMode::new(Mode::Full));
        let maxed = Foreground::App { on_dock_monitor: true, covers_monitor: true };
        let threads: Vec<_> = (0..4)
            .map(|i| {
                let m = m.clone();
                std::thread::spawn(move || {
                    let mut seen = vec![];
                    for _ in 0..500 {
                        let fg = if i % 2 == 0 { maxed } else { Foreground::Desktop };
                        if let Some(s) = m.update(|s| s.foreground(fg)) {
                            seen.push(s.seq);
                        }
                    }
                    seen
                })
            })
            .collect();
        let mut all: Vec<u64> = threads.into_iter().flat_map(|t| t.join().unwrap()).collect();
        let n = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), n, "no seq handed out twice");
        assert_eq!(m.snapshot().seq, n as u64);
    }

    #[test]
    fn alt_f4_quits_from_the_dock_and_only_hides_the_search_panel() {
        assert_eq!(close_action("dock"), CloseAction::Quit);
        assert_eq!(close_action("search"), CloseAction::HideSearch);
        assert_eq!(close_action("card"), CloseAction::HideCard);
        assert_eq!(close_action("anything-else"), CloseAction::Allow);
    }

    #[test]
    fn simulated_startup_failure_switch() {
        assert_eq!(simulated_failure(None), SimulatedFailure::None);
        assert_eq!(simulated_failure(Some("")), SimulatedFailure::None);
        assert_eq!(simulated_failure(Some("bogus")), SimulatedFailure::None);
        assert_eq!(simulated_failure(Some(" Error ")), SimulatedFailure::Error);
        assert_eq!(simulated_failure(Some("silent")), SimulatedFailure::Silent);
    }

    #[test]
    fn module_prefixes_never_overlap_or_catch_core_commands() {
        for (i, a) in ROUTES.iter().enumerate() {
            assert!(a.ends_with('_'), "{a} must end with _");
            for (j, b) in ROUTES.iter().enumerate() {
                assert!(i == j || !b.starts_with(a), "{a} is a prefix of {b}");
            }
        }
        for core in ["app_info", "get_dock_mode", "layout_dock", "set_dock_shapes", "dock_place", "get_dock_layout", "dock_ready", "dock_startup", "dock_hide", "window_ready", "show_dock_menu", "get_glass", "dock_drag_start"] {
            assert_eq!(route(core), None, "core command {core} would be routed to a module");
        }
        assert_eq!(route("apps_list"), Some(0));
        assert_eq!(route("window_list_get"), Some(1));
        assert_eq!(route("hotkey_get"), Some(8));
        assert_eq!(route("placement_config"), Some(9));
        // M3 (T23)
        for (cmd, i) in [("google_connect", 10), ("google_disconnect", 10), ("glance_get", 11), ("glance_choose_task", 11), ("glance_back_to_auto", 11), ("glance_refresh", 11), ("ai_usage_get", 12), ("card_show", 13), ("card_hide", 13)] {
            assert_eq!(route(cmd), Some(i), "{cmd}");
        }
    }

    #[test]
    fn the_google_menu_item_follows_the_connection() {
        assert_eq!(google_menu_label(false), "Connect Google");
        assert_eq!(google_menu_label(true), "Disconnect Google");
    }

    #[test]
    fn app_info_reports_crate_version() {
        let info = app_info_value();
        assert_eq!(info.name, "Driftbar");
        assert_eq!(info.version, env!("CARGO_PKG_VERSION"));
    }
}
