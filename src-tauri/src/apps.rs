//! Pinned apps and the app index (SPEC #4). **Owned by T03.**
//!
//! Commands (prefix `apps_`, routed by lib.rs):
//! - `apps_list() -> AppEntry[]`: the app index (every Start menu app, Win32 and Store)
//! - `apps_pins() -> AppEntry[]`: the pins, in order (config key `pins`; the default 6 are seeded on first run)
//! - `apps_set_pins(ids: string[])`: save a new pin order or set (ids from the pins, the index or an open app)
//! - `apps_launch(id: string)`: launch a pin, an index entry or an open app
//! - `apps_icon(path: string) -> bytes`: one cached icon PNG (there is no asset protocol, so the webview reads
//!   icons through this; `path` must be inside `%APPDATA%\Driftbar\icons\`)
//! - `apps_menu(appId: string)`: the right-click menu (the app's windows by title, pin/unpin, new window, and
//!   "Quit and restore taskbar"); resolves when the menu closes
//!
//! Events (to the `dock` window): `apps-changed` (no payload: re-read `apps_pins`).
//!
//! # The index (public Rust API for T04 search)
//! [`index`] lists `shell:AppsFolder`, which is exactly the Start menu's "All apps" list: the `.lnk` shortcuts
//! from both Start Menu folders (per-user and all-users) plus the Store/packaged apps, already de-duplicated by
//! the shell. `id` is the shell's AppID (`Get-StartApps` shows the same set), `launch` is
//! `shell:AppsFolder\<id>` for every entry (it keeps the shortcut's arguments and works for Store apps), and
//! `exe` is the shortcut's target exe when there is one (used to match windows that set no AUMID).

use crate::config;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::ipc::{Invoke, Response};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::{AppHandle, Emitter, Manager, Wry};

pub const EVENT_CHANGED: &str = "apps-changed";
pub const CONFIG_KEY_PINS: &str = "pins";
/// lib.rs's menu id for "Quit and restore taskbar" (its global menu handler does the quit).
const MENU_QUIT_RESTORE: &str = "quit-restore";
const MENU_PREFIX: &str = "apps:";
/// Icons are extracted at this size (px): sharp at 32 logical px up to 200% scaling.
const ICON_PX: i32 = 64;

/// One launchable app.
/// - `id`: the AUMID for Store/packaged apps and for shortcuts that carry one (`Chrome`,
///   `Microsoft.Windows.Explorer`), else the shell's AppID for the shortcut (a known-folder path such as
///   `{1AC14E77-…}\cmd.exe`, or a plain exe path). For an open app that isn't in the index, the exe path.
/// - `launch`: what [`launch`] opens (`shell:AppsFolder\<id>`, or an exe path).
/// - `iconPath`: a PNG under `%APPDATA%\Driftbar\icons\` (read it with `apps_icon`).
/// - `exe`: the target exe when known (matches windows that set no AUMID).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppEntry {
    pub id: String,
    pub name: String,
    pub launch: String,
    #[serde(default)]
    pub icon_path: Option<String>,
    #[serde(default)]
    pub exe: Option<String>,
}

// ---------------------------------------------------------------------------------------------------------
// Pure rules (unit-tested)
// ---------------------------------------------------------------------------------------------------------

/// How a default pin is recognized in the index: an exact AUMID, a package family (`Name_publisherId`, any
/// app in it), or the target exe's file name. Checked in that order, so an exact AUMID always wins.
pub struct DefaultPin {
    pub label: &'static str,
    pub aumids: &'static [&'static str],
    pub families: &'static [&'static str],
    pub exes: &'static [&'static str],
}

/// SPEC #4: Chrome, File Explorer, Codex, Claude, Spotify, Terminal, in that order.
pub const DEFAULT_PINS: [DefaultPin; 6] = [
    DefaultPin { label: "Chrome", aumids: &["Chrome"], families: &[], exes: &["chrome.exe"] },
    DefaultPin { label: "File Explorer", aumids: &[FILE_EXPLORER_AUMID], families: &[], exes: &["explorer.exe"] },
    // The Codex package's Start entry is named "ChatGPT" on this PC; match it by package family, never by name.
    DefaultPin { label: "Codex", aumids: &[], families: &["OpenAI.Codex"], exes: &["codex.exe"] },
    DefaultPin { label: "Claude", aumids: &["com.squirrel.AnthropicClaude.claude"], families: &["Claude"], exes: &["claude.exe"] },
    DefaultPin { label: "Spotify", aumids: &[], families: &["SpotifyAB.SpotifyMusic"], exes: &["spotify.exe"] },
    DefaultPin { label: "Terminal", aumids: &[], families: &["Microsoft.WindowsTerminal", "Microsoft.WindowsTerminalPreview"], exes: &["windowsterminal.exe", "wt.exe"] },
];

/// The package family name (`Name_publisherId`) part of an AUMID (`Name_publisherId!App`), if it is one.
pub fn aumid_family(aumid: &str) -> Option<&str> {
    let (family, app) = aumid.split_once('!')?;
    (!app.is_empty() && family.contains('_')).then_some(family)
}

/// The family's package name (`Name` in `Name_publisherId`).
fn family_name(family: &str) -> &str {
    family.rsplit_once('_').map_or(family, |(name, _)| name)
}

/// The package family (`Name_publisherId`) of an exe inside a package folder
/// (`…\WindowsApps\Name_version_arch_resource_publisherId\…`), the shape of every packaged app's path.
pub fn package_family_from_path(exe: &str) -> Option<String> {
    let lower = exe.to_ascii_lowercase();
    let at = lower.find("\\windowsapps\\")? + "\\windowsapps\\".len();
    let full_name = exe[at..].split('\\').next()?;
    let parts: Vec<&str> = full_name.split('_').collect();
    // Name_Version_Arch_ResourceId_PublisherId (ResourceId is usually empty: "__").
    if parts.len() != 5 || parts[0].is_empty() || parts[4].is_empty() {
        return None;
    }
    Some(format!("{}_{}", parts[0], parts[4]))
}

pub const FILE_EXPLORER_AUMID: &str = "Microsoft.Windows.Explorer";

/// The exe an index entry matches windows by. Explorer windows set no AUMID, so File Explorer (whose Start
/// entry has no target exe) gets explorer.exe; every other shortcut that targets explorer.exe (folder
/// shortcuts such as "Windows Software Development Kit") gets none, or it would claim the Explorer windows.
pub fn entry_exe(id: &str, target: Option<String>, windir: &str) -> Option<String> {
    let explorer = format!(r"{}\explorer.exe", windir.trim_end_matches('\\'));
    if id.eq_ignore_ascii_case(FILE_EXPLORER_AUMID) {
        return Some(explorer);
    }
    target.filter(|t| t.to_ascii_lowercase().ends_with(".exe") && !t.eq_ignore_ascii_case(&explorer))
}

fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

fn matches_default(pin: &DefaultPin, e: &AppEntry) -> u8 {
    if pin.aumids.iter().any(|a| a.eq_ignore_ascii_case(&e.id)) {
        return 3;
    }
    if let Some(fam) = aumid_family(&e.id)
        && pin.families.iter().any(|f| f.eq_ignore_ascii_case(family_name(fam)))
    {
        return 2;
    }
    if let Some(exe) = &e.exe
        && pin.exes.iter().any(|x| x.eq_ignore_ascii_case(file_name(exe)))
    {
        return 1;
    }
    0
}

/// The first-run pins: each default pin's best match in the index (exact AUMID > package family > exe name),
/// in SPEC order, named with the SPEC label (DECISIONS: the Codex pin says "Codex" although its Start entry is
/// "ChatGPT"). A default app that isn't installed is skipped (logged by the caller).
pub fn seed_pins(index: &[AppEntry]) -> Vec<AppEntry> {
    let mut out: Vec<AppEntry> = Vec::new();
    for pin in &DEFAULT_PINS {
        let best = index
            .iter()
            .map(|e| (matches_default(pin, e), e))
            .filter(|(score, e)| *score > 0 && !out.iter().any(|p| p.id == e.id))
            // Highest score; among equals, the shortest id (`Chrome` before a `Chrome._crx_…` web app).
            .max_by(|(a, x), (b, y)| a.cmp(b).then(y.id.len().cmp(&x.id.len())));
        if let Some((_, e)) = best {
            out.push(AppEntry { name: pin.label.to_string(), ..e.clone() });
        }
    }
    out
}

/// Pins saved before the label decision keep their Start names ("ChatGPT"): show a default app under its SPEC
/// label. Only apps that match a default pin are renamed (there is no user rename).
pub fn label_default_pins(pins: &mut [AppEntry]) {
    for p in pins {
        if let Some(d) = DEFAULT_PINS.iter().find(|d| matches_default(d, p) > 0) {
            p.name = d.label.to_string();
        }
    }
}

/// Every pin change, and the first-run seed, go through this under one lock: load; if nothing is stored yet,
/// seed first; apply `edit`; save if anything changed. So a pin made before the seed keeps the defaults, and a
/// late seed (pins already stored) is a no-op that can't overwrite it. If `edit` fails after a seed, the seed
/// is still saved.
pub fn edit_pins_with(
    lock: &Mutex<()>,
    load: impl FnOnce() -> Option<Vec<AppEntry>>,
    seed: impl FnOnce() -> Vec<AppEntry>,
    edit: impl FnOnce(Vec<AppEntry>) -> Result<Vec<AppEntry>, String>,
    save: impl FnOnce(&[AppEntry]) -> Result<(), String>,
) -> Result<Vec<AppEntry>, String> {
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let (current, seeded) = match load() {
        Some(v) => (v, false),
        None => (seed(), true),
    };
    match edit(current.clone()) {
        Ok(next) => {
            if seeded || next != current {
                save(&next)?;
            }
            Ok(next)
        }
        Err(e) => {
            if seeded {
                save(&current)?;
            }
            Err(e)
        }
    }
}

/// Which pin or index entry a window's app is. Pass 1: the window's AUMID equals an entry's id (pins first,
/// then the index); a packaged exe's family counts as that family's app. Pass 2: the window's exe equals an
/// entry's exe (pins first; in the index the shortest id wins, so `Chrome` beats its `Chrome._crx_…` web
/// apps). An exact AUMID always wins over an exe match: a Chrome web app (AUMID `Chrome._crx_…`, exe
/// chrome.exe) is its own app, but a Chrome profile window with an unknown AUMID joins the Chrome pin.
/// Returns the entry and whether it is a pin.
pub fn match_app<'a>(aumid: Option<&str>, exe: Option<&str>, pins: &'a [AppEntry], index: &'a [AppEntry]) -> Option<(&'a AppEntry, bool)> {
    let sources = [(pins, true), (index, false)];
    if let Some(aumid) = aumid {
        for (list, pinned) in sources {
            if let Some(e) = list.iter().find(|e| e.id.eq_ignore_ascii_case(aumid)) {
                return Some((e, pinned));
            }
        }
    }
    if let Some(fam) = aumid.and_then(aumid_family).map(str::to_string).or_else(|| exe.and_then(package_family_from_path)) {
        for (list, pinned) in sources {
            if let Some(e) = list.iter().find(|e| aumid_family(&e.id).is_some_and(|f| f.eq_ignore_ascii_case(&fam))) {
                return Some((e, pinned));
            }
        }
    }
    if let Some(exe) = exe {
        for (list, pinned) in sources {
            let best = list.iter().filter(|e| e.exe.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(exe))).min_by_key(|e| e.id.len());
            if let Some(e) = best {
                return Some((e, pinned));
            }
        }
    }
    None
}

/// The new pin list for `apps_set_pins(ids)`: each id resolved from the current pins first (keeps their saved
/// name, icon and exe), then `lookup` (the index or an open app). Duplicates are dropped. Unknown ids fail.
pub fn resolve_pins(ids: &[String], current: &[AppEntry], lookup: impl Fn(&str) -> Option<AppEntry>) -> Result<Vec<AppEntry>, String> {
    let mut out: Vec<AppEntry> = Vec::with_capacity(ids.len());
    for id in ids {
        if out.iter().any(|p| &p.id == id) {
            continue;
        }
        let entry = current.iter().find(|p| &p.id == id).cloned().or_else(|| lookup(id)).ok_or_else(|| format!("unknown app id: {id}"))?;
        out.push(entry);
    }
    Ok(out)
}

/// The pins stored in config: absent = never seeded (seed the defaults); an array = the pins (an empty array
/// is a deliberate "no pins" and is never re-seeded); anything else is ignored entry by entry.
pub fn parse_pins(value: Option<&serde_json::Value>) -> Option<Vec<AppEntry>> {
    let arr = value?.as_array()?;
    Some(arr.iter().filter_map(|v| serde_json::from_value(v.clone()).ok()).collect())
}

/// The cached icon file for an app id (a stable hash, so the same app reuses its PNG).
fn icon_file_name(id: &str) -> String {
    // FNV-1a 64: stable across runs and Rust versions (DefaultHasher isn't).
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in id.to_lowercase().bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}.png")
}

pub fn icons_dir() -> PathBuf {
    config::data_dir().join("icons")
}

/// `apps_icon` only serves `<16 hex>.png` files directly inside `dir` (no traversal, no other files).
fn icon_request_ok(dir: &Path, requested: &Path) -> bool {
    let name_ok = requested.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
        n.len() == 20 && n.ends_with(".png") && n[..16].bytes().all(|b| b.is_ascii_hexdigit())
    });
    name_ok && requested.parent().is_some_and(|p| p.as_os_str().eq_ignore_ascii_case(dir.as_os_str()))
}

// ---------------------------------------------------------------------------------------------------------
// State: the index snapshot and the pins
// ---------------------------------------------------------------------------------------------------------

static APP: Mutex<Option<AppHandle>> = Mutex::new(None);
static INDEX: Mutex<Option<Arc<Vec<AppEntry>>>> = Mutex::new(None);
/// Serializes index builds (one at a time; a waiting caller then reuses the fresh result).
static BUILD: Mutex<()> = Mutex::new(());
/// None = not loaded from config yet.
static PINS: Mutex<Option<Vec<AppEntry>>> = Mutex::new(None);
/// Serializes pin edits with the first-run seed ([`edit_pins_with`]).
static PIN_EDIT: Mutex<()> = Mutex::new(());

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn app_handle() -> Option<AppHandle> {
    lock(&APP).clone()
}

pub fn init(app: &AppHandle) {
    *lock(&APP) = Some(app.clone());
    let menu_app = app.clone();
    app.on_menu_event(move |_app, event| on_menu(&menu_app, event.id().as_ref()));
    std::thread::Builder::new()
        .name("driftbar-apps-index".into())
        .spawn(|| {
            let t = std::time::Instant::now();
            let index = index();
            config::log(&format!("apps: index built: {} apps in {} ms", index.len(), t.elapsed().as_millis()));
            // Seeds only if `pins` is still absent (an earlier pin edit seeds first); same lock as every edit.
            if let Err(e) = edit_pins(Ok) {
                config::log(&format!("apps: ERROR saving seeded pins: {e}"));
            }
            notify_changed();
        })
        .expect("spawn apps index");
}

/// The app index (T04 search reuses it): every Start menu app, Win32 and Store, with name, launch target and
/// a cached icon PNG. Returns a snapshot; the first call builds it (a few hundred ms, more on the very first
/// run while icons are extracted), later calls are a clone. [`refresh_index`] rebuilds it.
pub fn index() -> Vec<AppEntry> {
    index_arc().as_ref().clone()
}

/// The index snapshot without copying it (T04: prefer this per keystroke).
pub fn index_arc() -> Arc<Vec<AppEntry>> {
    if let Some(i) = lock(&INDEX).clone() {
        return i;
    }
    let _build = lock(&BUILD);
    if let Some(i) = lock(&INDEX).clone() {
        return i;
    }
    let built = Arc::new(build_index());
    *lock(&INDEX) = Some(built.clone());
    built
}

/// The index if it's built already (never blocks; the window list uses it for names and icons).
pub fn index_if_ready() -> Option<Arc<Vec<AppEntry>>> {
    lock(&INDEX).clone()
}

/// Rebuilds the index (e.g. after an install) and emits `apps-changed`. For T04 (nothing in T03 calls it).
#[allow(dead_code)]
pub fn refresh_index() -> Arc<Vec<AppEntry>> {
    let _build = lock(&BUILD);
    let built = Arc::new(build_index());
    *lock(&INDEX) = Some(built.clone());
    drop(_build);
    notify_changed();
    built
}

/// Runs `f` with COM initialized on this thread (balanced), for blocking work on pool threads.
pub(crate) fn with_com<R>(f: impl FnOnce() -> R) -> R {
    let _com = sys::Com::init();
    f()
}

/// Builds on a fresh COM (STA) thread, so it never depends on the caller's apartment.
fn build_index() -> Vec<AppEntry> {
    std::thread::spawn(|| {
        let _com = sys::Com::init();
        sys::list_apps_folder()
    })
    .join()
    .unwrap_or_default()
}

/// The pins, in order (loaded from config once; [] until the first-run seed has happened).
pub fn pins() -> Vec<AppEntry> {
    let mut p = lock(&PINS);
    if p.is_none() {
        let loaded = parse_pins(config::get(CONFIG_KEY_PINS).as_ref());
        // Absent: not seeded yet (the index thread seeds it). Don't cache, so the seed is picked up.
        match loaded {
            Some(mut v) => {
                label_default_pins(&mut v);
                *p = Some(v);
            }
            None => return Vec::new(),
        }
    }
    p.clone().unwrap_or_default()
}

fn save_pins(new: Vec<AppEntry>) -> Result<(), String> {
    let value = serde_json::to_value(&new).map_err(|e| e.to_string())?;
    config::set(CONFIG_KEY_PINS, value).map_err(|e| e.to_string())?;
    *lock(&PINS) = Some(new);
    Ok(())
}

/// Pins or the index changed: tell the dock, and recompute the window list (its `pinned` / `appId` change).
fn notify_changed() {
    if let Some(app) = app_handle() {
        let _ = app.emit_to("dock", EVENT_CHANGED, ());
    }
    crate::window_list::refresh();
}

/// An app by id: a pin, an index entry, or an open app (its entry from the window list).
fn lookup(id: &str) -> Option<AppEntry> {
    pins()
        .into_iter()
        .find(|p| p.id == id)
        .or_else(|| index_if_ready().and_then(|i| i.iter().find(|e| e.id == id).cloned()))
        .or_else(|| crate::window_list::entry_for(id))
}

pub fn launch(id: &str) -> Result<(), String> {
    let entry = lookup(id).ok_or_else(|| format!("unknown app id: {id}"))?;
    config::log(&format!("apps: launch {} ({})", entry.name, entry.launch));
    let target = entry.launch.clone();
    // Off the main thread (ShellExecute can take a moment); our process just got the click, so the new app
    // may take the foreground.
    std::thread::spawn(move || {
        let _com = sys::Com::init();
        if let Err(e) = sys::shell_open(&target) {
            config::log(&format!("apps: ERROR launching {target}: {e}"));
        }
    });
    Ok(())
}

/// Load-seed-edit-save under [`PIN_EDIT`] (see [`edit_pins_with`]). A seed waits for the index.
fn edit_pins(edit: impl FnOnce(Vec<AppEntry>) -> Result<Vec<AppEntry>, String>) -> Result<Vec<AppEntry>, String> {
    edit_pins_with(
        &PIN_EDIT,
        || {
            let mut v = parse_pins(config::get(CONFIG_KEY_PINS).as_ref())?;
            label_default_pins(&mut v);
            Some(v)
        },
        || {
            let seeded = seed_pins(&index_arc());
            let missing: Vec<&str> = DEFAULT_PINS.iter().filter(|d| !seeded.iter().any(|p| p.name == d.label)).map(|d| d.label).collect();
            let note = if missing.is_empty() { String::new() } else { format!(" (not installed: {})", missing.join(", ")) };
            config::log(&format!("apps: seeding {} default pins{note}", seeded.len()));
            seeded
        },
        edit,
        |new| {
            config::log(&format!("apps: pins = [{}]", new.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ")));
            save_pins(new.to_vec())
        },
    )
}

fn set_pin_ids(ids: Vec<String>) -> Result<(), String> {
    edit_pins(|current| resolve_pins(&ids, &current, lookup))?;
    notify_changed();
    Ok(())
}

fn pin_id(id: &str) -> Result<(), String> {
    edit_pins(|current| {
        let mut ids: Vec<String> = current.iter().map(|p| p.id.clone()).collect();
        ids.push(id.to_string());
        resolve_pins(&ids, &current, lookup)
    })?;
    notify_changed();
    Ok(())
}

fn unpin_id(id: &str) -> Result<(), String> {
    edit_pins(|current| Ok(current.into_iter().filter(|p| p.id != id).collect()))?;
    notify_changed();
    Ok(())
}

/// The name and icon for an open app that isn't in the index: the exe's FileDescription (else its file stem)
/// and its icon (cached per exe).
/// A failed icon extraction is retried after a minute, never cached for good.
pub fn exe_display(exe: &str) -> (String, Option<String>) {
    /// (name, icon, when the icon failed)
    type Display = (String, Option<String>, Option<std::time::Instant>);
    static CACHE: Mutex<Option<HashMap<String, Display>>> = Mutex::new(None);
    const ICON_RETRY: std::time::Duration = std::time::Duration::from_secs(60);
    let key = exe.to_lowercase();
    if let Some((name, icon, failed)) = lock(&CACHE).get_or_insert_with(HashMap::new).get(&key)
        && failed.is_none_or(|t| t.elapsed() < ICON_RETRY)
    {
        return (name.clone(), icon.clone());
    }
    let name = sys::file_description(exe).unwrap_or_else(|| {
        let f = file_name(exe);
        f.rsplit_once('.').map_or(f, |(stem, _)| stem).to_string()
    });
    let icon = sys::icon_for_path(exe, &icons_dir().join(icon_file_name(exe)));
    let icon = icon.map(|p| p.to_string_lossy().into_owned());
    let failed = icon.is_none().then(std::time::Instant::now);
    lock(&CACHE).get_or_insert_with(HashMap::new).insert(key, (name.clone(), icon.clone(), failed));
    (name, icon)
}

// ---------------------------------------------------------------------------------------------------------
// The right-click menu
// ---------------------------------------------------------------------------------------------------------

fn menu_id(action: &str, arg: &str) -> String {
    format!("{MENU_PREFIX}{action}:{arg}")
}

fn on_menu(app: &AppHandle, id: &str) {
    let Some(rest) = id.strip_prefix(MENU_PREFIX) else { return };
    let Some((action, arg)) = rest.split_once(':') else { return };
    let result = match action {
        // Menu events run on the main thread: focusing must never wait on the target app (it may be hung).
        "focus" => arg.parse::<isize>().map_err(|e| e.to_string()).map(|hwnd| {
            std::thread::spawn(move || {
                if let Err(e) = crate::window_list::focus(hwnd) {
                    config::log(&format!("apps: menu focus {hwnd}: {e}"));
                }
            });
        }),
        "launch" => launch(arg),
        // Off the main thread: config I/O, and before the first-run seed, the index.
        "pin" | "unpin" => {
            let (action, id) = (action.to_string(), arg.to_string());
            std::thread::spawn(move || {
                let r = if action == "pin" { pin_id(&id) } else { unpin_id(&id) };
                if let Err(e) = r {
                    config::log(&format!("apps: menu {action} {id}: {e}"));
                }
            });
            Ok(())
        }
        _ => Ok(()),
    };
    if let Err(e) = result {
        config::log(&format!("apps: menu {id}: {e}"));
    }
    let _ = app;
}

fn show_menu(app: &AppHandle, app_id: &str) -> Result<(), String> {
    let dock = app.get_webview_window("dock").ok_or("dock window missing")?;
    let e = |e: tauri::Error| e.to_string();
    let windows = crate::window_list::windows_of(app_id);
    let pinned = pins().iter().any(|p| p.id == app_id);
    let name = lookup(app_id).map(|a| a.name).unwrap_or_else(|| app_id.to_string());

    let mut items: Vec<Box<dyn tauri::menu::IsMenuItem<Wry>>> = Vec::new();
    for w in &windows {
        let title = if w.title.is_empty() { name.clone() } else { w.title.clone() };
        // Menus treat '&' as an accelerator marker.
        let label = truncate(&title.replace('&', "&&"), 60);
        items.push(Box::new(MenuItem::with_id(app, menu_id("focus", &w.hwnd.to_string()), label, true, None::<&str>).map_err(e)?));
    }
    if !windows.is_empty() {
        items.push(Box::new(PredefinedMenuItem::separator(app).map_err(e)?));
    }
    let open_label = if windows.is_empty() { format!("Open {name}") } else { "New window".to_string() };
    items.push(Box::new(MenuItem::with_id(app, menu_id("launch", app_id), truncate(&open_label.replace('&', "&&"), 60), true, None::<&str>).map_err(e)?));
    let (action, label) = if pinned { ("unpin", "Unpin from dock") } else { ("pin", "Pin to dock") };
    items.push(Box::new(MenuItem::with_id(app, menu_id(action, app_id), label, true, None::<&str>).map_err(e)?));
    items.push(Box::new(PredefinedMenuItem::separator(app).map_err(e)?));
    // Same id as lib.rs's dock menu item, so its handler quits and restores (SPEC #11: always one right-click away).
    items.push(Box::new(MenuItem::with_id(app, MENU_QUIT_RESTORE, "Quit and restore taskbar", true, None::<&str>).map_err(e)?));

    let refs: Vec<&dyn tauri::menu::IsMenuItem<Wry>> = items.iter().map(|b| b.as_ref()).collect();
    let menu = Menu::with_items(app, &refs).map_err(e)?;
    dock.popup_menu(&menu).map_err(e)
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(max - 1).collect::<String>())
    }
}

// ---------------------------------------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------------------------------------

/// Async so a first build never blocks the main (UI) thread.
#[tauri::command]
async fn apps_list() -> Vec<AppEntry> {
    index()
}

/// Async (off the UI thread): reads config.json on first use.
#[tauri::command]
async fn apps_pins() -> Vec<AppEntry> {
    pins()
}

/// Async: writes config.json, and before the first-run seed it waits for the index.
#[tauri::command]
async fn apps_set_pins(ids: Vec<String>) -> Result<(), String> {
    set_pin_ids(ids)
}

#[tauri::command]
fn apps_launch(id: String) -> Result<(), String> {
    launch(&id)
}

#[tauri::command]
async fn apps_icon(path: String) -> Result<Response, String> {
    let requested = PathBuf::from(&path);
    if !icon_request_ok(&icons_dir(), &requested) {
        return Err(format!("not an icon path: {path}"));
    }
    std::fs::read(&requested).map(Response::new).map_err(|e| e.to_string())
}

/// Sync on purpose: the native popup menu runs on the main thread and this returns when it closes.
#[tauri::command]
fn apps_menu(app: AppHandle, app_id: String) -> Result<(), String> {
    show_menu(&app, &app_id)
}

pub fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![apps_list, apps_pins, apps_set_pins, apps_launch, apps_icon, apps_menu]
}

// ---------------------------------------------------------------------------------------------------------
// Windows APIs
// ---------------------------------------------------------------------------------------------------------

mod sys {
    use super::{AppEntry, ICON_PX, icon_file_name, icons_dir};
    use std::path::{Path, PathBuf};
    use win32::Win32::Foundation::{GENERIC_WRITE, SIZE};
    use win32::Win32::Graphics::Gdi::{DeleteObject, HPALETTE};
    use win32::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA, IWICBitmapFrameEncode, IWICImagingFactory, WICBitmapEncoderNoCache,
        WICBitmapUsePremultipliedAlpha,
    };
    use win32::Win32::Storage::EnhancedStorage::{PKEY_AppUserModel_ID, PKEY_Link_TargetParsingPath};
    use win32::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
    use win32::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize};
    use win32::Win32::UI::Shell::{
        BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellItem2, IShellItemImageFactory, KF_FLAG_DEFAULT, SHCreateItemFromParsingName,
        SHGetKnownFolderItem, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, SIIGBF_ICONONLY, ShellExecuteW,
    };
    use win32::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use win32::core::{HSTRING, Interface, PWSTR, Result, w};

    /// COM for this thread for the guard's lifetime (balanced only if this call initialized it).
    pub struct Com(bool);
    impl Com {
        pub fn init() -> Com {
            Com(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_ok())
        }
    }
    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    fn take_pwstr(p: PWSTR) -> Option<String> {
        if p.is_null() {
            return None;
        }
        let s = unsafe { p.to_string() }.ok();
        unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
        s.filter(|s| !s.is_empty())
    }

    /// Every item in `shell:AppsFolder` (the Start menu's "All apps"), with its icon extracted if not cached.
    pub fn list_apps_folder() -> Vec<AppEntry> {
        let dir = icons_dir();
        let _ = std::fs::create_dir_all(&dir);
        let mut out = Vec::new();
        let Ok(folder) = (unsafe { SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) }) else {
            crate::config::log("apps: ERROR opening shell:AppsFolder");
            return out;
        };
        let Ok(items) = (unsafe { folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) }) else {
            crate::config::log("apps: ERROR enumerating shell:AppsFolder");
            return out;
        };
        loop {
            let mut fetched = [None];
            if unsafe { items.Next(&mut fetched, None) }.is_err() {
                break;
            }
            let Some(item) = fetched[0].take() else { break };
            if let Some(entry) = entry_of(&item, &dir) {
                out.push(entry);
            }
        }
        out
    }

    fn entry_of(item: &IShellItem, icons: &Path) -> Option<AppEntry> {
        let name = take_pwstr(unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok()?)?;
        let item2: Option<IShellItem2> = item.cast().ok();
        let prop = |key| item2.as_ref().and_then(|i| unsafe { i.GetString(key) }.ok()).and_then(take_pwstr);
        let id = prop(&PKEY_AppUserModel_ID).or_else(|| unsafe { item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING) }.ok().and_then(take_pwstr))?;
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
        let exe = super::entry_exe(&id, prop(&PKEY_Link_TargetParsingPath), &windir);
        let icon_path = icons.join(icon_file_name(&id));
        let icon = if icon_path.exists() { Some(icon_path) } else { item.cast::<IShellItemImageFactory>().ok().and_then(|f| write_icon(&f, &icon_path).ok()) };
        Some(AppEntry {
            launch: format!("shell:AppsFolder\\{id}"),
            id,
            name,
            icon_path: icon.map(|p| p.to_string_lossy().into_owned()),
            exe,
        })
    }

    /// The icon of a file (an exe), cached at `out`.
    pub fn icon_for_path(path: &str, out: &Path) -> Option<PathBuf> {
        if out.exists() {
            return Some(out.to_path_buf());
        }
        let _com = Com::init();
        let _ = std::fs::create_dir_all(icons_dir());
        let factory: IShellItemImageFactory = unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }.ok()?;
        write_icon(&factory, out).ok()
    }

    /// Renders the shell icon to a PNG (via WIC), written to a temp file and renamed so a reader never sees
    /// half a file.
    fn write_icon(factory: &IShellItemImageFactory, out: &Path) -> Result<PathBuf> {
        let hbmp = unsafe { factory.GetImage(SIZE { cx: ICON_PX, cy: ICON_PX }, SIIGBF_ICONONLY)? };
        // Unique per process and call: the index thread, the hook thread and a command may extract the same
        // icon at once; each writes its own temp file and the renames replace one another atomically.
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp = out.with_extension(format!("{}.{seq}.tmp", std::process::id()));
        let result = (|| -> Result<()> {
            let wic: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
            let bitmap = unsafe { wic.CreateBitmapFromHBITMAP(hbmp, HPALETTE::default(), WICBitmapUsePremultipliedAlpha)? };
            let stream = unsafe { wic.CreateStream()? };
            unsafe { stream.InitializeFromFilename(&HSTRING::from(tmp.as_os_str()), GENERIC_WRITE.0)? };
            let encoder = unsafe { wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())? };
            unsafe { encoder.Initialize(&stream, WICBitmapEncoderNoCache)? };
            let mut frame: Option<IWICBitmapFrameEncode> = None;
            unsafe { encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())? };
            let frame = frame.ok_or_else(|| win32::core::Error::from_hresult(win32::Win32::Foundation::E_FAIL))?;
            unsafe { frame.Initialize(None)? };
            let (mut w, mut h) = (0u32, 0u32);
            unsafe { bitmap.GetSize(&mut w, &mut h)? };
            unsafe { frame.SetSize(w, h)? };
            let mut format = GUID_WICPixelFormat32bppBGRA;
            unsafe { frame.SetPixelFormat(&mut format)? };
            unsafe { frame.WriteSource(&bitmap, std::ptr::null())? };
            unsafe { frame.Commit()? };
            unsafe { encoder.Commit()? };
            Ok(())
        })();
        unsafe {
            let _ = DeleteObject(hbmp.into());
        }
        match result {
            Ok(()) => match std::fs::rename(&tmp, out) {
                Ok(()) => Ok(out.to_path_buf()),
                // Another writer's identical PNG won (or a reader holds it open): use that one.
                Err(_) if out.exists() => {
                    let _ = std::fs::remove_file(&tmp);
                    Ok(out.to_path_buf())
                }
                Err(_) => {
                    let _ = std::fs::remove_file(&tmp);
                    Err(win32::core::Error::from_hresult(win32::Win32::Foundation::E_FAIL))
                }
            },
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                Err(e)
            }
        }
    }

    /// Opens a launch target (`shell:AppsFolder\<id>` or an exe path) like Start does.
    pub fn shell_open(target: &str) -> std::result::Result<(), String> {
        let r = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(target), None, None, SW_SHOWNORMAL) };
        // ShellExecute returns a value > 32 on success.
        if r.0 as usize > 32 { Ok(()) } else { Err(format!("ShellExecute returned {}", r.0 as usize)) }
    }

    /// The exe's version-resource FileDescription ("Notepad++ : a free (GNU) source code editor" → as is).
    pub fn file_description(exe: &str) -> Option<String> {
        let path = HSTRING::from(exe);
        let size = unsafe { GetFileVersionInfoSizeW(&path, None) };
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        unsafe { GetFileVersionInfoW(&path, None, size, data.as_mut_ptr() as *mut _) }.ok()?;
        let mut ptr: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut len = 0u32;
        let ok = unsafe { VerQueryValueW(data.as_ptr() as *const _, w!("\\VarFileInfo\\Translation"), &mut ptr, &mut len) };
        let mut langs: Vec<(u16, u16)> = Vec::new();
        if ok.as_bool() && len >= 4 {
            let pairs = unsafe { std::slice::from_raw_parts(ptr as *const u16, (len / 2) as usize) };
            langs.extend(pairs.as_chunks::<2>().0.iter().map(|c| (c[0], c[1])));
        }
        langs.push((0x0409, 0x04b0)); // en-US, Unicode: the common fallback
        for (lang, cp) in langs {
            let key = HSTRING::from(format!("\\StringFileInfo\\{lang:04x}{cp:04x}\\FileDescription"));
            let mut p: *mut core::ffi::c_void = std::ptr::null_mut();
            let mut n = 0u32;
            if unsafe { VerQueryValueW(data.as_ptr() as *const _, &key, &mut p, &mut n) }.as_bool() && n > 1 {
                let s = unsafe { std::slice::from_raw_parts(p as *const u16, n as usize) };
                let s = String::from_utf16_lossy(s).trim_end_matches('\0').trim().to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(id: &str, name: &str, exe: Option<&str>) -> AppEntry {
        AppEntry { id: id.into(), name: name.into(), launch: format!("shell:AppsFolder\\{id}"), icon_path: None, exe: exe.map(Into::into) }
    }

    /// The relevant slice of this PC's `Get-StartApps` / AppsFolder (2026-11-17), plus decoys.
    fn start_menu() -> Vec<AppEntry> {
        vec![
            e("Chrome._crx_bbafbgiehjoblld.UserData.Profile1", "Mote", Some(r"C:\Program Files\Google\Chrome\Application\chrome_proxy.exe")),
            e("Chrome", "Google Chrome", Some(r"C:\Program Files\Google\Chrome\Application\chrome.exe")),
            e("Microsoft.Windows.Explorer", "File Explorer", None),
            e("OpenAI.CodexPrimaryRuntime.v26-1116-1220-0_3k8sg7r9htsxt!App", "Codex runtime", None),
            e("OpenAI.Codex_2p2nqsd0c76g0!App", "ChatGPT", None),
            e("Claude_pzs8sxrjxfjjc!Claude", "Claude", None),
            e("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "Spotify", None),
            e("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App", "Terminal", None),
            e("Microsoft.WindowsNotepad_8wekyb3d8bbwe!App", "Notepad", None),
            e(r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\cmd.exe", "Command Prompt", Some(r"C:\WINDOWS\system32\cmd.exe")),
        ]
    }

    #[test]
    fn seeds_the_six_default_pins_in_spec_order() {
        let ids: Vec<String> = seed_pins(&start_menu()).into_iter().map(|p| p.id).collect();
        assert_eq!(
            ids,
            [
                "Chrome",
                "Microsoft.Windows.Explorer",
                "OpenAI.Codex_2p2nqsd0c76g0!App",
                "Claude_pzs8sxrjxfjjc!Claude",
                "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify",
                "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App",
            ]
        );
    }

    #[test]
    fn seeded_pins_use_the_spec_labels_and_old_pins_are_relabelled() {
        let names: Vec<String> = seed_pins(&start_menu()).into_iter().map(|p| p.name).collect();
        assert_eq!(names, ["Chrome", "File Explorer", "Codex", "Claude", "Spotify", "Terminal"]);
        // Pins saved before the decision carry the Start names; other pins keep theirs.
        let mut old = vec![e("OpenAI.Codex_2p2nqsd0c76g0!App", "ChatGPT", None), e("Chrome", "Google Chrome", None), e("Microsoft.WindowsNotepad_8wekyb3d8bbwe!App", "Notepad", None)];
        label_default_pins(&mut old);
        assert_eq!(old.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Codex", "Chrome", "Notepad"]);
        assert_eq!(DEFAULT_PINS.map(|d| d.label), ["Chrome", "File Explorer", "Codex", "Claude", "Spotify", "Terminal"]);
    }

    /// In-memory pin storage for [`edit_pins_with`]: (stored pins, number of saves).
    type Store = Mutex<(Option<Vec<AppEntry>>, usize)>;

    fn edit_in(store: &Store, lock: &Mutex<()>, edit: impl FnOnce(Vec<AppEntry>) -> Result<Vec<AppEntry>, String>) -> Result<Vec<AppEntry>, String> {
        edit_pins_with(
            lock,
            || store.lock().unwrap().0.clone(),
            || seed_pins(&start_menu()),
            edit,
            |new| {
                let mut s = store.lock().unwrap();
                s.0 = Some(new.to_vec());
                s.1 += 1;
                Ok(())
            },
        )
    }

    fn pin_notepad(current: Vec<AppEntry>) -> Result<Vec<AppEntry>, String> {
        let mut v = current;
        v.push(e("Microsoft.WindowsNotepad_8wekyb3d8bbwe!App", "Notepad", None));
        Ok(v)
    }

    #[test]
    fn a_pin_made_before_the_seed_keeps_the_defaults_and_a_late_seed_changes_nothing() {
        let (store, lock) = (Store::new((None, 0)), Mutex::new(()));
        // The user pins Notepad before the index thread has seeded: the defaults come first.
        let after = edit_in(&store, &lock, pin_notepad).unwrap();
        assert_eq!(after.len(), 7);
        assert_eq!(after[6].name, "Notepad");
        assert_eq!(after[0].name, "Chrome");
        // Then the index thread's seed (an identity edit): no save, nothing overwritten.
        let saves = store.lock().unwrap().1;
        assert_eq!(edit_in(&store, &lock, Ok).unwrap(), after);
        assert_eq!(store.lock().unwrap().1, saves);
        // A deliberate empty list is never re-seeded.
        edit_in(&store, &lock, |_| Ok(vec![])).unwrap();
        assert_eq!(edit_in(&store, &lock, Ok).unwrap(), vec![]);
        // A failing edit on first run still saves the seed.
        let fresh = Store::new((None, 0));
        assert!(edit_in(&fresh, &lock, |_| Err("unknown app id".into())).is_err());
        assert_eq!(fresh.lock().unwrap().0.as_ref().map(Vec::len), Some(6));
    }

    #[test]
    fn concurrent_seed_and_pin_never_lose_either() {
        for _ in 0..200 {
            let store = std::sync::Arc::new(Store::new((None, 0)));
            let lock = std::sync::Arc::new(Mutex::new(()));
            let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
            let seeder = {
                let (store, lock, barrier) = (store.clone(), lock.clone(), barrier.clone());
                std::thread::spawn(move || {
                    barrier.wait();
                    edit_in(&store, &lock, Ok).unwrap();
                })
            };
            barrier.wait();
            edit_in(&store, &lock, pin_notepad).unwrap();
            seeder.join().unwrap();
            let names: Vec<String> = store.lock().unwrap().0.clone().unwrap().into_iter().map(|p| p.name).collect();
            assert_eq!(names, ["Chrome", "File Explorer", "Codex", "Claude", "Spotify", "Terminal", "Notepad"]);
        }
    }

    #[test]
    fn seeding_skips_missing_apps_and_matches_win32_installs_by_exe() {
        let index = vec![
            e(r"C:\Users\x\AppData\Roaming\Spotify\Spotify.exe", "Spotify", Some(r"C:\Users\x\AppData\Roaming\Spotify\Spotify.exe")),
            e("com.squirrel.AnthropicClaude.claude", "Claude", Some(r"C:\Users\x\AppData\Local\AnthropicClaude\claude.exe")),
        ];
        let names: Vec<String> = seed_pins(&index).into_iter().map(|p| p.name).collect();
        assert_eq!(names, ["Claude", "Spotify"]);
        assert!(seed_pins(&[]).is_empty());
    }

    #[test]
    fn explorer_windows_belong_to_file_explorer_not_folder_shortcuts() {
        let win = r"C:\WINDOWS";
        assert_eq!(entry_exe("Microsoft.Windows.Explorer", Some("::{52205FD8-5DFB-447D-801A-D0B52F2E83E1}".into()), win).as_deref(), Some(r"C:\WINDOWS\explorer.exe"));
        assert_eq!(entry_exe("Microsoft.AutoGenerated.{3B6E}", Some(r"C:\Windows\explorer.exe".into()), win), None);
        assert_eq!(entry_exe("Chrome", Some(r"C:\Program Files\Google\Chrome\Application\chrome.exe".into()), win).as_deref(), Some(r"C:\Program Files\Google\Chrome\Application\chrome.exe"));
        assert_eq!(entry_exe("x", Some(r"C:\docs\notes.txt".into()), win), None);
        // End to end: an Explorer window (no AUMID, explorer.exe) is the File Explorer pin.
        let index = vec![
            e("Microsoft.AutoGenerated.{3B6E}", "Windows Software Development Kit", entry_exe("Microsoft.AutoGenerated.{3B6E}", Some(r"C:\WINDOWS\explorer.exe".into()), win).as_deref()),
            e("Microsoft.Windows.Explorer", "File Explorer", entry_exe("Microsoft.Windows.Explorer", None, win).as_deref()),
        ];
        let pins = seed_pins(&index);
        assert_eq!(match_app(None, Some(r"C:\Windows\explorer.exe"), &pins, &index).map(|(a, p)| (a.name.as_str(), p)), Some(("File Explorer", true)));
    }

    #[test]
    fn package_family_comes_from_the_windowsapps_folder() {
        assert_eq!(
            package_family_from_path(r"C:\Program Files\WindowsApps\Microsoft.WindowsNotepad_11.2510.6.0_x64__8wekyb3d8bbwe\Notepad\Notepad.exe").as_deref(),
            Some("Microsoft.WindowsNotepad_8wekyb3d8bbwe")
        );
        assert_eq!(package_family_from_path(r"C:\Program Files\Google\Chrome\Application\chrome.exe"), None);
        assert_eq!(package_family_from_path(r"C:\Program Files\WindowsApps\weird\x.exe"), None);
        assert_eq!(aumid_family("Claude_pzs8sxrjxfjjc!Claude"), Some("Claude_pzs8sxrjxfjjc"));
        assert_eq!(aumid_family("Chrome"), None);
        assert_eq!(aumid_family("Microsoft.Windows.Explorer"), None);
    }

    #[test]
    fn exact_aumid_beats_exe_and_pins_beat_the_index() {
        let index = start_menu();
        let pins = seed_pins(&index);
        let chrome = r"C:\Program Files\Google\Chrome\Application\chrome.exe";
        // Default profile: AUMID "Chrome" is the pin.
        assert_eq!(match_app(Some("Chrome"), Some(chrome), &pins, &index).map(|(a, p)| (a.id.as_str(), p)), Some(("Chrome", true)));
        // Another profile's window: unknown AUMID, chrome.exe joins the Chrome pin.
        assert_eq!(match_app(Some("Chrome.UserData.Profile2"), Some(chrome), &pins, &index).map(|(a, p)| (a.id.as_str(), p)), Some(("Chrome", true)));
        // A Chrome web app is its own (unpinned) app even though its exe is chrome.exe.
        let pwa = "Chrome._crx_bbafbgiehjoblld.UserData.Profile1";
        assert_eq!(match_app(Some(pwa), Some(chrome), &pins, &index).map(|(a, p)| (a.id.as_str(), p)), Some((pwa, false)));
        // Explorer windows carry their AUMID.
        assert_eq!(match_app(Some("Microsoft.Windows.Explorer"), Some(r"C:\Windows\explorer.exe"), &pins, &index).map(|(_, p)| p), Some(true));
    }

    #[test]
    fn packaged_windows_without_an_aumid_match_by_package_family() {
        let index = start_menu();
        let pins = seed_pins(&index);
        let notepad = r"C:\Program Files\WindowsApps\Microsoft.WindowsNotepad_11.2510.6.0_x64__8wekyb3d8bbwe\Notepad\Notepad.exe";
        assert_eq!(match_app(None, Some(notepad), &pins, &index).map(|(a, p)| (a.name.as_str(), p)), Some(("Notepad", false)));
        let terminal = r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal_1.23.1_x64__8wekyb3d8bbwe\WindowsTerminal.exe";
        assert_eq!(match_app(None, Some(terminal), &pins, &index).map(|(a, p)| (a.name.as_str(), p)), Some(("Terminal", true)));
        // Unknown app: no match (the window list falls back to the exe).
        assert_eq!(match_app(None, Some(r"C:\Tools\thing.exe"), &pins, &index), None);
        assert_eq!(match_app(None, None, &pins, &index), None);
    }

    #[test]
    fn set_pins_keeps_saved_pins_adds_new_ones_and_rejects_unknown_ids() {
        let index = start_menu();
        let current = seed_pins(&index);
        let look = |id: &str| index.iter().find(|e| e.id == id).cloned();
        let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // Reorder: Terminal first, the rest as before; a duplicate is dropped.
        let r = resolve_pins(&ids(&["Microsoft.WindowsTerminal_8wekyb3d8bbwe!App", "Chrome", "Chrome"]), &current, look).unwrap();
        assert_eq!(r.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Terminal", "Chrome"]);
        // Pin Notepad from the index.
        let r = resolve_pins(&ids(&["Chrome", "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App"]), &current, look).unwrap();
        assert_eq!(r[1].name, "Notepad");
        // A saved pin keeps its saved fields even if the index changed.
        let mut renamed = current.clone();
        renamed[0].name = "My Chrome".into();
        assert_eq!(resolve_pins(&ids(&["Chrome"]), &renamed, look).unwrap()[0].name, "My Chrome");
        assert!(resolve_pins(&ids(&["nope"]), &current, look).is_err());
        assert_eq!(resolve_pins(&[], &current, look).unwrap(), vec![]);
    }

    #[test]
    fn absent_pins_seed_but_an_empty_list_stays_empty() {
        assert_eq!(parse_pins(None), None);
        assert_eq!(parse_pins(Some(&serde_json::json!([]))), Some(vec![]));
        assert_eq!(parse_pins(Some(&serde_json::json!("junk"))), None);
        let v = serde_json::json!([{ "id": "Chrome", "name": "Google Chrome", "launch": "shell:AppsFolder\\Chrome" }, 42]);
        let p = parse_pins(Some(&v)).unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].icon_path, None);
        // Round trip in the config's camelCase form.
        let back = serde_json::to_value(&p).unwrap();
        assert_eq!(back[0]["iconPath"], serde_json::Value::Null);
        assert_eq!(parse_pins(Some(&back)), Some(p));
    }

    #[test]
    fn icon_requests_are_confined_to_the_icons_folder() {
        let dir = PathBuf::from(r"C:\Users\x\AppData\Roaming\Driftbar\icons");
        let good = dir.join(icon_file_name("Chrome"));
        assert!(icon_request_ok(&dir, &good));
        assert!(!icon_request_ok(&dir, &dir.join(r"..\config.json")));
        assert!(!icon_request_ok(&dir, &dir.join(r"..\0123456789abcdef.png")));
        assert!(!icon_request_ok(&dir, &PathBuf::from(r"C:\Windows\0123456789abcdef.png")));
        assert!(!icon_request_ok(&dir, &dir.join("0123456789abcdeg.png")));
        assert_eq!(icon_file_name("Chrome"), icon_file_name("chrome"));
        assert_ne!(icon_file_name("Chrome"), icon_file_name("Chrome._crx_x"));
    }

    /// Live: lists this PC's Start menu apps, extracting missing icons into the real icons cache (the same
    /// files the app writes). `cargo test -- --ignored --nocapture live_index`
    #[test]
    #[ignore]
    fn live_index() {
        let t = std::time::Instant::now();
        let index = build_index();
        println!("{} apps in {} ms", index.len(), t.elapsed().as_millis());
        for a in &index {
            println!("{} | {} | {:?} | {}", a.name, a.id, a.exe, a.icon_path.is_some());
        }
        println!("seed: {:?}", seed_pins(&index).iter().map(|p| &p.name).collect::<Vec<_>>());
    }
}
