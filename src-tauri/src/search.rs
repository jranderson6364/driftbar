//! Search / Start (SPEC #6). **Owned by T04.**
//!
//! Commands (prefix `search_`, routed by lib.rs):
//! - `search_query(query, web) -> SearchResult[]`: apps (T03's index, pins first) and Settings right away, plus a
//!   last "search the web" row; files arrive later as the `search-files` event. Web mode returns only the web row.
//! - `search_open(id)`: runs a result. Ids are `app:<appId>`, `setting:<uri>`, `file:<path>`, `web:<query>`. Every
//!   id is checked: a setting must be in [`SETTINGS`], a file must be one this session emitted, a web id only ever
//!   builds a google.com URL, and apps go through `apps::launch` (which only knows pins, the index and open apps).
//! - `search_show()`, `search_hide()`, `search_toggle()` (the dock button), `search_painted()` (the page reports
//!   its first painted frame after a show; logs the hotkey/button → painted time), `search_set_shape(height)`
//!   (clips the window to the panel).
//!
//! Events (to the `search` window): `search-files` `{ query, results }`, `search-shown` (no payload),
//! `search-close` (the hotkey asks the page to reset and hide).
//!
//! Files come from the Windows Search index (SystemIndex over OLE DB) on one worker thread that always runs the
//! latest query only; a result is emitted only if no newer query arrived meanwhile. debug.log gets counts and
//! timings only, never file names or paths.

use serde::Serialize;
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};
use tauri::ipc::Invoke;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow, Wry};

use crate::apps::{self, AppEntry};
use crate::config;

pub const EVENT_FILES: &str = "search-files";
pub const EVENT_SHOWN: &str = "search-shown";
pub const EVENT_CLOSE: &str = "search-close";
const WINDOW: &str = "search";

/// Logical px (STYLE "Search panel": width 560; it opens 12 px above the dock).
const PANEL_W: f64 = 560.0;
const WINDOW_H: f64 = 460.0;
const GAP_ABOVE_DOCK: f64 = 12.0;
const PANEL_RADIUS: f64 = 20.0;

const MAX_APPS: usize = 6;
const MAX_SETTINGS: usize = 4;
const MAX_FILES: usize = 6;
const MIN_FILE_QUERY: usize = 2;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub id: String,
    /// "app" | "setting" | "file" | "web"
    pub kind: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub icon_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileResults {
    pub query: String,
    pub results: Vec<SearchResult>,
}

// ---------------------------------------------------------------------------------------------------------
// Pure matching and ranking (unit-tested)
// ---------------------------------------------------------------------------------------------------------

/// How well `query` matches `text` (both any case); lower is better, None = no match.
/// 0 = text starts with it, 1 = a word starts with it, 2 = the word initials start with it ("vsc"),
/// 3 = contained, 4 = all its characters in order (4+ characters only: shorter ones matched noise live, e.g.
/// "spo" → Windows PowerShell).
pub fn match_class(query: &str, text: &str) -> Option<u8> {
    let q: String = query.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    let t = text.to_lowercase();
    if t.starts_with(&q) {
        return Some(0);
    }
    let words: Vec<&str> = t.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    if words.iter().any(|w| w.starts_with(&q)) {
        return Some(1);
    }
    let qn: String = q.chars().filter(|c| !c.is_whitespace()).collect();
    if qn.chars().count() >= 2 {
        let initials: String = words.iter().filter_map(|w| w.chars().next()).collect();
        if initials.starts_with(&qn) {
            return Some(2);
        }
    }
    if t.contains(&q) {
        return Some(3);
    }
    if qn.chars().count() >= 4 {
        let mut it = t.chars();
        if qn.chars().all(|c| it.any(|x| x == c)) {
            return Some(4);
        }
    }
    None
}

/// Apps for `query`: pins and the index, one row per app id. Ordered by match class, then pinned (in pin order)
/// before unpinned, then shorter names. A pin is matched by its dock label ("Codex") as well as its Start name
/// ("ChatGPT"), so each pin is the top result within 3 keystrokes of its label (SPEC #6). An empty query lists
/// the pins.
pub fn rank_apps(query: &str, index: &[AppEntry], pins: &[AppEntry]) -> Vec<SearchResult> {
    struct Cand<'a> {
        entry: &'a AppEntry,
        title: &'a str,
        start_name: Option<&'a str>,
        pin: Option<usize>,
    }
    let mut cands: Vec<Cand> = pins.iter().enumerate().map(|(i, p)| Cand { entry: p, title: &p.name, start_name: None, pin: Some(i) }).collect();
    for e in index {
        if let Some(c) = cands.iter_mut().find(|c| c.entry.id == e.id) {
            if c.title != e.name {
                c.start_name = Some(&e.name);
            }
        } else {
            cands.push(Cand { entry: e, title: &e.name, start_name: None, pin: None });
        }
    }
    let empty = query.trim().is_empty();
    let mut scored: Vec<(u8, &Cand)> = cands
        .iter()
        .filter_map(|c| {
            if empty {
                return c.pin.map(|_| (0, c));
            }
            let a = match_class(query, c.title);
            let b = c.start_name.and_then(|n| match_class(query, n));
            a.into_iter().chain(b).min().map(|s| (s, c))
        })
        .collect();
    scored.sort_by(|(sa, a), (sb, b)| {
        sa.cmp(sb)
            .then(a.pin.is_none().cmp(&b.pin.is_none()))
            .then(a.pin.cmp(&b.pin))
            .then(a.title.len().cmp(&b.title.len()))
            .then(a.title.cmp(b.title))
    });
    scored
        .into_iter()
        .take(MAX_APPS)
        .map(|(_, c)| SearchResult {
            id: format!("app:{}", c.entry.id),
            kind: "app".into(),
            title: c.title.to_string(),
            subtitle: Some(match (c.pin.is_some(), c.start_name) {
                (true, Some(n)) => format!("Pinned app · {n}"),
                (true, None) => "Pinned app".into(),
                (false, _) => "App".into(),
            }),
            icon_path: c.entry.icon_path.clone(),
        })
        .collect()
}

pub struct Setting {
    pub title: &'static str,
    pub uri: &'static str,
    pub keywords: &'static [&'static str],
}

const fn s(title: &'static str, uri: &'static str, keywords: &'static [&'static str]) -> Setting {
    Setting { title, uri, keywords }
}

/// Common Settings pages (`ms-settings:` URIs documented by Microsoft for Windows 11) with search keywords.
pub const SETTINGS: &[Setting] = &[
    s("Settings", "ms-settings:", &["home", "control", "preferences", "options"]),
    s("Bluetooth & devices", "ms-settings:bluetooth", &["bluetooth", "devices", "pair", "headphones", "earbuds", "controller"]),
    s("Printers & scanners", "ms-settings:printers", &["printer", "scanner", "print"]),
    s("Mouse", "ms-settings:mousetouchpad", &["mouse", "cursor speed", "scroll", "buttons"]),
    s("Touchpad", "ms-settings:devices-touchpad", &["touchpad", "trackpad", "gestures"]),
    s("USB", "ms-settings:usb", &["usb"]),
    s("AutoPlay", "ms-settings:autoplay", &["autoplay", "removable"]),
    s("Network & internet", "ms-settings:network-status", &["network", "internet", "connection", "online"]),
    s("Wi-Fi", "ms-settings:network-wifi", &["wifi", "wi-fi", "wireless", "wlan"]),
    s("Ethernet", "ms-settings:network-ethernet", &["ethernet", "cable", "lan"]),
    s("VPN", "ms-settings:network-vpn", &["vpn"]),
    s("Proxy", "ms-settings:network-proxy", &["proxy"]),
    s("Airplane mode", "ms-settings:network-airplanemode", &["airplane", "flight"]),
    s("Mobile hotspot", "ms-settings:network-mobilehotspot", &["hotspot", "tethering", "share internet"]),
    s("Display", "ms-settings:display", &["display", "screen", "monitor", "resolution", "brightness", "scale", "hdr", "refresh rate"]),
    s("Night light", "ms-settings:nightlight", &["night light", "blue light", "warm"]),
    s("Graphics", "ms-settings:display-advancedgraphics", &["graphics", "gpu"]),
    s("Sound", "ms-settings:sound", &["sound", "audio", "speakers", "microphone", "output", "input"]),
    s("Volume mixer", "ms-settings:apps-volume", &["volume", "mixer", "app volume"]),
    s("Notifications", "ms-settings:notifications", &["notifications", "do not disturb", "alerts", "focus"]),
    s("Power & battery", "ms-settings:powersleep", &["power", "battery", "sleep", "screen timeout", "energy"]),
    s("Energy saver", "ms-settings:batterysaver", &["battery saver", "energy saver"]),
    s("Storage", "ms-settings:storagesense", &["storage", "disk", "space", "storage sense", "cleanup"]),
    s("Multitasking", "ms-settings:multitasking", &["multitasking", "snap", "alt tab", "virtual desktops"]),
    s("Clipboard", "ms-settings:clipboard", &["clipboard", "copy", "paste", "history"]),
    s("Projecting to this PC", "ms-settings:project", &["project", "miracast", "cast"]),
    s("Remote Desktop", "ms-settings:remotedesktop", &["remote desktop", "rdp"]),
    s("About", "ms-settings:about", &["about", "pc name", "rename", "specs", "system info", "version"]),
    s("Personalization", "ms-settings:personalization", &["personalization", "personalize", "look"]),
    s("Background", "ms-settings:personalization-background", &["background", "wallpaper", "desktop picture"]),
    s("Colors", "ms-settings:colors", &["colors", "dark mode", "light mode", "accent", "transparency", "theme color"]),
    s("Themes", "ms-settings:themes", &["themes", "desktop icons"]),
    s("Lock screen", "ms-settings:lockscreen", &["lock screen"]),
    s("Start", "ms-settings:personalization-start", &["start menu", "start"]),
    s("Taskbar", "ms-settings:taskbar", &["taskbar", "tray"]),
    s("Fonts", "ms-settings:fonts", &["fonts", "typeface"]),
    s("Installed apps", "ms-settings:appsfeatures", &["installed apps", "uninstall", "remove", "programs", "apps"]),
    s("Default apps", "ms-settings:defaultapps", &["default apps", "default browser", "open with", "file associations"]),
    s("Startup apps", "ms-settings:startupapps", &["startup", "launch at login", "sign in apps"]),
    s("Optional features", "ms-settings:optionalfeatures", &["optional features", "features"]),
    s("Your info", "ms-settings:yourinfo", &["account", "your info", "profile picture", "microsoft account"]),
    s("Email & accounts", "ms-settings:emailandaccounts", &["email", "accounts", "work or school"]),
    s("Sign-in options", "ms-settings:signinoptions", &["sign in", "password", "pin", "windows hello", "face", "fingerprint"]),
    s("Other users", "ms-settings:otherusers", &["other users", "family", "add user"]),
    s("Windows Backup", "ms-settings:backup", &["backup", "onedrive sync"]),
    s("Date & time", "ms-settings:dateandtime", &["date", "time", "clock", "time zone", "timezone"]),
    s("Language & region", "ms-settings:regionlanguage", &["language", "region", "locale", "country"]),
    s("Typing", "ms-settings:typing", &["typing", "keyboard", "autocorrect", "spell check", "touch keyboard"]),
    s("Speech", "ms-settings:speech", &["speech", "voice", "dictation"]),
    s("Game Bar", "ms-settings:gaming-gamebar", &["game bar", "xbox", "gaming"]),
    s("Game Mode", "ms-settings:gaming-gamemode", &["game mode", "gaming"]),
    s("Text size", "ms-settings:easeofaccess-display", &["text size", "accessibility", "bigger text"]),
    s("Contrast themes", "ms-settings:easeofaccess-highcontrast", &["contrast", "high contrast", "accessibility"]),
    s("Narrator", "ms-settings:easeofaccess-narrator", &["narrator", "screen reader", "accessibility"]),
    s("Magnifier", "ms-settings:easeofaccess-magnifier", &["magnifier", "zoom", "accessibility"]),
    s("Mouse pointer and touch", "ms-settings:easeofaccess-mousepointer", &["pointer", "cursor size", "accessibility"]),
    s("Privacy & security", "ms-settings:privacy", &["privacy", "security", "permissions"]),
    s("Location", "ms-settings:privacy-location", &["location", "gps"]),
    s("Camera", "ms-settings:privacy-webcam", &["camera", "webcam"]),
    s("Microphone access", "ms-settings:privacy-microphone", &["microphone", "mic"]),
    s("Windows Security", "ms-settings:windowsdefender", &["security", "defender", "antivirus", "firewall", "virus"]),
    s("For developers", "ms-settings:developers", &["developer", "developer mode", "sudo"]),
    s("Windows Update", "ms-settings:windowsupdate", &["update", "windows update", "upgrade", "patch"]),
    s("Update history", "ms-settings:windowsupdate-history", &["update history"]),
    s("Recovery", "ms-settings:recovery", &["recovery", "reset", "reinstall", "restore"]),
    s("Activation", "ms-settings:activation", &["activation", "product key", "license"]),
    s("Troubleshoot", "ms-settings:troubleshoot", &["troubleshoot", "fix", "repair"]),
];

/// Settings pages for `query`: a title match beats a keyword match of the same class.
pub fn rank_settings(query: &str) -> Vec<SearchResult> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(u8, u8, &Setting)> = SETTINGS
        .iter()
        .filter_map(|st| {
            // Class 0 = the query is exactly the title or a keyword ("update" → Windows Update, not Update history).
            let q = query.trim().to_lowercase();
            if st.title.to_lowercase() == q || st.keywords.contains(&q.as_str()) {
                return Some((0, 0, st));
            }
            let title = match_class(query, st.title).map(|c| (c + 1, 0));
            let kw = st.keywords.iter().filter_map(|k| match_class(query, k)).filter(|c| *c <= 1).min().map(|c| (c + 1, 1));
            title.into_iter().chain(kw).min().map(|(c, src)| (c, src, st))
        })
        .filter(|(c, _, _)| *c <= 4)
        .collect();
    scored.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.title.len().cmp(&b.2.title.len())));
    scored
        .into_iter()
        .take(MAX_SETTINGS)
        .map(|(_, _, st)| SearchResult { id: format!("setting:{}", st.uri), kind: "setting".into(), title: st.title.into(), subtitle: Some("Settings".into()), icon_path: None })
        .collect()
}

pub fn setting_known(uri: &str) -> bool {
    SETTINGS.iter().any(|s| s.uri == uri)
}

/// `application/x-www-form-urlencoded` for a query value: unreserved ASCII stays, space is `+`, every other
/// byte of the UTF-8 is `%XX`.
pub fn form_encode(q: &str) -> String {
    let mut out = String::with_capacity(q.len() * 3);
    for b in q.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn google_url(q: &str) -> String {
    format!("https://www.google.com/search?q={}", form_encode(q.trim()))
}

pub fn web_result(q: &str) -> SearchResult {
    let q = q.trim();
    SearchResult { id: format!("web:{q}"), kind: "web".into(), title: format!("Search Google for \u{201c}{q}\u{201d}"), subtitle: Some("Opens in Chrome".into()), icon_path: None }
}

/// Everything except files, in display order: web mode = the web row only; local = apps, Settings, then the web row.
pub fn local_results(query: &str, web: bool, index: &[AppEntry], pins: &[AppEntry]) -> Vec<SearchResult> {
    let q = query.trim();
    if web {
        return if q.is_empty() { Vec::new() } else { vec![web_result(q)] };
    }
    let mut out = rank_apps(q, index, pins);
    out.extend(rank_settings(q));
    if !q.is_empty() {
        out.push(web_result(q));
    }
    out
}

/// The SystemIndex SQL for a file-name prefix search: every word must start a word of the file name. Quotes,
/// `*` and control characters are dropped from the words, `'` is doubled for the SQL literal. None if nothing is left.
pub fn file_sql(query: &str, top: usize) -> Option<String> {
    let terms: Vec<String> = query
        .split_whitespace()
        .map(|w| w.chars().filter(|c| !matches!(c, '"' | '*' | '%') && !c.is_control()).take(64).collect::<String>())
        .filter(|w| !w.is_empty())
        .take(5)
        .map(|w| format!("\"{}*\"", w.replace('\'', "''")))
        .collect();
    if terms.is_empty() {
        return None;
    }
    Some(format!(
        "SELECT TOP {top} System.ItemPathDisplay, System.ItemNameDisplay FROM SystemIndex WHERE SCOPE='file:' AND CONTAINS(System.FileName, '{}') ORDER BY System.DateModified DESC",
        terms.join(" AND ")
    ))
}

/// A file row, or None for shortcuts (apps already cover them).
pub fn file_result(path: &str, name: &str) -> Option<SearchResult> {
    let lower = path.to_lowercase();
    if lower.ends_with(".lnk") || lower.ends_with(".url") || path.is_empty() {
        return None;
    }
    let folder = std::path::Path::new(path).parent().map(|p| p.to_string_lossy().into_owned()).filter(|p| !p.is_empty());
    let title = if name.is_empty() { std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.into()) } else { name.into() };
    Some(SearchResult { id: format!("file:{path}"), kind: "file".into(), title, subtitle: folder, icon_path: None })
}

#[derive(Debug, PartialEq)]
pub enum Target<'a> {
    App(&'a str),
    Setting(&'a str),
    File(&'a str),
    Web(&'a str),
}

pub fn parse_id(id: &str) -> Option<Target<'_>> {
    let (kind, rest) = id.split_once(':')?;
    if rest.is_empty() && kind != "setting" {
        return None;
    }
    Some(match kind {
        "app" => Target::App(rest),
        "setting" => Target::Setting(rest),
        "file" => Target::File(rest),
        "web" => Target::Web(rest),
        _ => return None,
    })
}

// ---------------------------------------------------------------------------------------------------------
// State, the file worker and the window
// ---------------------------------------------------------------------------------------------------------

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

static APP: Mutex<Option<AppHandle>> = Mutex::new(None);
/// Bumped by every query; a file result is emitted only if its generation is still the latest.
static LATEST: AtomicU64 = AtomicU64::new(0);
static FILE_JOB: Mutex<Option<(u64, String)>> = Mutex::new(None);
static FILE_CV: Condvar = Condvar::new();
/// Paths this session emitted (the only files `search_open` will open). Cleared on show.
static EMITTED_FILES: Mutex<Option<HashSet<String>>> = Mutex::new(None);
/// When the last show was requested and by what (for the show → painted timing).
static SHOW_T0: Mutex<Option<(Instant, &'static str)>> = Mutex::new(None);
static HIDDEN_AT: Mutex<Option<Instant>> = Mutex::new(None);
static INDEX_AT: Mutex<Option<Instant>> = Mutex::new(None);
/// Rebuild the app index on open if it's older than this (T03: installs while running aren't seen otherwise).
const INDEX_STALE: Duration = Duration::from_secs(10 * 60);

pub fn init(app: &AppHandle) {
    *lock(&APP) = Some(app.clone());
    *lock(&INDEX_AT) = Some(Instant::now());
    if let Some(w) = app.get_webview_window(WINDOW) {
        // Sized once while hidden, so a show never resizes (no flash).
        if let Err(e) = w.set_size(tauri::LogicalSize::new(PANEL_W, WINDOW_H)) {
            config::log(&format!("search: ERROR sizing the window: {e}"));
        }
        let handle = app.clone();
        w.on_window_event(move |e| {
            if let tauri::WindowEvent::Focused(false) = e
                && is_visible(&handle)
            {
                // Close on blur (the page also does it, after resetting; this is the backstop).
                let h = handle.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(250));
                    if is_visible(&h) && !focused_now(&h) {
                        let _ = hide(&h, "blur");
                    }
                });
            }
        });
    } else {
        config::log("search: ERROR no search window");
    }
    std::thread::Builder::new().name("driftbar-search-files".into()).spawn(file_worker).expect("spawn search files");
}

fn window(app: &AppHandle) -> Result<WebviewWindow, String> {
    app.get_webview_window(WINDOW).ok_or_else(|| "search window missing".into())
}

fn is_visible(app: &AppHandle) -> bool {
    window(app).and_then(|w| w.is_visible().map_err(|e| e.to_string())).unwrap_or(false)
}

fn focused_now(app: &AppHandle) -> bool {
    window(app).and_then(|w| w.is_focused().map_err(|e| e.to_string())).unwrap_or(false)
}

/// Which side of the dock the panel opens on. Shared with the glance card (`card.rs`, T23).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PanelSide {
    Above,
    Below,
    RightOf,
    LeftOf,
}

pub(crate) fn panel_side(spot: crate::dock_state::Spot) -> PanelSide {
    use crate::dock_state::Spot::*;
    match spot {
        BottomLeft | BottomMiddle | BottomRight => PanelSide::Above,
        TopLeft | TopMiddle | TopRight => PanelSide::Below,
        LeftMiddle => PanelSide::RightOf,
        RightMiddle => PanelSide::LeftOf,
    }
}

/// Where the panel goes (physical px), from the dock's capsule bounds on screen `c` = (x, y, w, h), the monitor's
/// work area `wa` = (x, y, w, h), the panel size, the side, the gap, and the monitor scale `ms`.
///
/// The hotkey force-expands a pill at the same moment the panel opens, so the capsule may still be pill-sized here.
/// The panel must clear the **expanded** dock: a pill's short side (under 42 logical px; pill 28, dock 56, both × the
/// dock scale) is doubled before measuring, growing away from the screen edge the dock is anchored to. The long axis
/// stays centred, which is how the pill and the dock share a centre (T14).
fn panel_position(c: (f64, f64, f64, f64), wa: (f64, f64, f64, f64), panel: (f64, f64), side: PanelSide, gap: f64, ms: f64) -> (i32, i32) {
    let (cx, cy, mut cw, mut ch) = c;
    let (wx, wy, ww, wh) = wa;
    let (pw, ph) = panel;
    let pill = |short: f64| short < 42.0 * ms;
    let (mut cx, mut cy) = (cx, cy);
    match side {
        PanelSide::Above if pill(ch) => { cy -= ch; ch *= 2.0; }
        PanelSide::Below if pill(ch) => { ch *= 2.0; }
        PanelSide::RightOf if pill(cw) => { cw *= 2.0; }
        PanelSide::LeftOf if pill(cw) => { cx -= cw; cw *= 2.0; }
        _ => {}
    }
    let (x, y) = match side {
        PanelSide::Above => (cx + (cw - pw) / 2.0, cy - gap - ph),
        PanelSide::Below => (cx + (cw - pw) / 2.0, cy + ch + gap),
        PanelSide::RightOf => (cx + cw + gap, cy + (ch - ph) / 2.0),
        PanelSide::LeftOf => (cx - gap - pw, cy + (ch - ph) / 2.0),
    };
    let x = x.clamp(wx, (wx + ww - pw).max(wx));
    let y = y.clamp(wy, (wy + wh - ph).max(wy));
    (x.round() as i32, y.round() as i32)
}

/// The panel's height in logical px. Beside a side dock it grows to the dock's height (Jason: the 460 px panel looked
/// small next to the tall vertical dock), never shorter than usual and never taller than the work area allows.
/// Above or below a horizontal dock it stays `WINDOW_H`.
fn panel_height(side: PanelSide, dock_h: f64, work_h: f64) -> f64 {
    match side {
        PanelSide::RightOf | PanelSide::LeftOf => dock_h.min(work_h - 2.0 * GAP_ABOVE_DOCK).max(WINDOW_H),
        PanelSide::Above | PanelSide::Below => WINDOW_H,
    }
}

/// Next to the dock wherever it is (M2): above a bottom dock, below a top dock, beside a side dock, clear of the
/// dock's expanded size, inside the dock's monitor. Resizes the (still hidden) window first when the side needs another
/// height, so a show never resizes on screen.
fn place(app: &AppHandle, w: &WebviewWindow) -> Result<(), String> {
    place_beside_dock(app, w, PANEL_W, &panel_height, GAP_ABOVE_DOCK, None)
}

/// The search panel's placement, shared with the glance card (T23, `card.rs`): puts the hidden window `w` beside the
/// dock on the side [`panel_side`] picks, `gap` logical px away, `width` logical px wide and `height(side, dock_h,
/// work_h)` logical px tall (both in the dock monitor's logical px). `along` = (start, length) in physical screen px on
/// the dock's long axis (x for a horizontal dock, y for a vertical one) centres the window on that span instead of the
/// whole capsule (the card beside its hovered line); None centres on the capsule, as search does. Before the dock is
/// laid out: the primary monitor's bottom middle, at the window's current size.
pub(crate) fn place_beside_dock(app: &AppHandle, w: &WebviewWindow, width: f64, height: &dyn Fn(PanelSide, f64, f64) -> f64, gap: f64, along: Option<(f64, f64)>) -> Result<(), String> {
    let size = w.outer_size().map_err(|e| e.to_string())?;
    let (x, y) = match (crate::glide::capsule_on_screen(), crate::glide::snapshot()) {
        (Some(c), Some(ev)) => {
            let mon = app.monitor_from_point(c.x + c.w / 2.0, c.y + c.h / 2.0).ok().flatten().or_else(|| app.primary_monitor().ok().flatten());
            let (wa, ms) = match &mon {
                Some(m) => {
                    let a = m.work_area();
                    ((a.position.x as f64, a.position.y as f64, a.size.width as f64, a.size.height as f64), m.scale_factor())
                }
                None => ((c.x - 10_000.0, c.y - 10_000.0, 20_000.0, 20_000.0), 1.0),
            };
            let side = panel_side(ev.spot);
            // Physical px at the dock's monitor's scale (the window may still be on the other monitor).
            // A side pill (the hotkey force-expands it as the panel opens) counts at option B's full pair height.
            let dock_h = if c.w < 42.0 * ms { crate::glide::PAIR_H } else { c.h / ms };
            let want = ((width * ms).round(), (height(side, dock_h, wa.3 / ms) * ms).round());
            if ((want.0 - size.width as f64).abs() > 1.0 || (want.1 - size.height as f64).abs() > 1.0)
                && let Err(e) = w.set_size(tauri::PhysicalSize::new(want.0 as u32, want.1 as u32))
            {
                config::log(&format!("search: ERROR resizing the window {}: {e}", w.label()));
            }
            panel_position(aligned((c.x, c.y, c.w, c.h), side, along), wa, want, side, gap * ms, ms)
        }
        _ => {
            let scale = w.scale_factor().map_err(|e| e.to_string())?;
            let mon = app.primary_monitor().map_err(|e| e.to_string())?.ok_or("no primary monitor")?;
            let wa = mon.work_area();
            (wa.position.x + (wa.size.width as i32 - size.width as i32) / 2, wa.position.y + wa.size.height as i32 - size.height as i32 - (80.0 * scale) as i32)
        }
    };
    w.set_position(tauri::PhysicalPosition::new(x, y)).map_err(|e| e.to_string())
}

/// The capsule `c` with its long-axis span replaced by `along` (for centring on a part of the dock); unchanged for None.
/// The short axis (and so the pill rule in [`panel_position`]) is the capsule's own.
fn aligned(c: (f64, f64, f64, f64), side: PanelSide, along: Option<(f64, f64)>) -> (f64, f64, f64, f64) {
    match (along, side) {
        (None, _) => c,
        (Some((start, len)), PanelSide::Above | PanelSide::Below) => (start, c.1, len, c.3),
        (Some((start, len)), PanelSide::RightOf | PanelSide::LeftOf) => (c.0, start, c.2, len),
    }
}

pub fn show(app: &AppHandle, t0: Instant, source: &'static str) -> Result<(), String> {
    let w = window(app)?;
    *lock(&SHOW_T0) = Some((t0, source));
    *lock(&EMITTED_FILES) = Some(HashSet::new());
    place(app, &w)?;
    w.show().map_err(|e| e.to_string())?;
    if let Err(e) = w.set_focus() {
        config::log(&format!("search: ERROR focusing: {e}"));
    }
    let _ = app.emit_to(WINDOW, EVENT_SHOWN, ());
    let stale = lock(&INDEX_AT).is_none_or(|t| t.elapsed() > INDEX_STALE);
    if stale {
        *lock(&INDEX_AT) = Some(Instant::now());
        std::thread::spawn(|| {
            let i = apps::refresh_index();
            config::log(&format!("search: app index refreshed ({} apps)", i.len()));
        });
    }
    Ok(())
}

pub fn hide(app: &AppHandle, why: &str) -> Result<(), String> {
    let w = window(app)?;
    if w.is_visible().unwrap_or(false) {
        w.hide().map_err(|e| e.to_string())?;
        *lock(&HIDDEN_AT) = Some(Instant::now());
        LATEST.fetch_add(1, Ordering::SeqCst); // drop any file result still in flight
        debug(&format!("search: hidden ({why})"));
    }
    Ok(())
}

/// The hotkey: open, or (if open) ask the page to reset and hide, with a backstop if it doesn't.
pub fn toggle_from_hotkey(app: &AppHandle, t0: Instant) {
    if is_visible(app) {
        let _ = app.emit_to(WINDOW, EVENT_CLOSE, ());
        let h = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            let _ = hide(&h, "hotkey backstop");
        });
    } else if let Err(e) = show(app, t0, "hotkey") {
        config::log(&format!("search: ERROR showing: {e}"));
    }
}

/// The dock button. A click on it blurs an open panel first (which hides it), so a show right after a blur-hide
/// is that same click: don't reopen.
fn toggle_from_button(app: &AppHandle) -> Result<(), String> {
    let t0 = Instant::now();
    if is_visible(app) {
        return hide(app, "button");
    }
    if lock(&HIDDEN_AT).is_some_and(|t| t.elapsed() < Duration::from_millis(300)) {
        return Ok(());
    }
    show(app, t0, "button")
}

/// Logged only with `DRIFTBAR_DEBUG_SEARCH=1` (counts and timings, never names).
fn debug(line: &str) {
    if std::env::var("DRIFTBAR_DEBUG_SEARCH").is_ok() {
        config::log(line);
    }
}

fn submit_files(generation: u64, query: String) {
    *lock(&FILE_JOB) = Some((generation, query));
    FILE_CV.notify_one();
}

fn file_worker() {
    let _com = sys::Com::init_mta();
    // Open and warm the index connection at launch: the first query on a cold connection took ~1 s live, later
    // ones 25-200 ms.
    let t = Instant::now();
    let mut conn: Option<sys::Conn> = match sys::Conn::open() {
        Ok(c) => {
            let warm = file_sql("driftbarwarmup", 1).and_then(|sql| c.query(&sql, 1).ok()).is_some();
            config::log(&format!("search: Windows Search index ready in {} ms (warm-up ok={warm})", t.elapsed().as_millis()));
            Some(c)
        }
        Err(e) => {
            config::log(&format!("search: ERROR opening the Windows Search index: {e}"));
            None
        }
    };
    loop {
        let (generation, query) = {
            let mut job = lock(&FILE_JOB);
            loop {
                if let Some(j) = job.take() {
                    break j;
                }
                job = FILE_CV.wait(job).unwrap_or_else(|e| e.into_inner());
            }
        };
        if generation != LATEST.load(Ordering::SeqCst) {
            continue;
        }
        let Some(sql) = file_sql(&query, MAX_FILES * 2) else { continue };
        let t = Instant::now();
        if conn.is_none() {
            match sys::Conn::open() {
                Ok(c) => conn = Some(c),
                Err(e) => {
                    config::log(&format!("search: ERROR opening the Windows Search index: {e}"));
                    continue;
                }
            }
        }
        let rows = match conn.as_ref().map(|c| c.query(&sql, MAX_FILES * 2)) {
            Some(Ok(rows)) => rows,
            Some(Err(e)) => {
                config::log(&format!("search: ERROR file query: {e}"));
                conn = None; // reconnect next time
                continue;
            }
            None => continue,
        };
        let results: Vec<SearchResult> = rows.iter().filter_map(|(p, n)| file_result(p, n)).take(MAX_FILES).collect();
        let ms = t.elapsed().as_millis();
        if generation != LATEST.load(Ordering::SeqCst) {
            continue;
        }
        debug(&format!("search: files {} in {ms} ms", results.len()));
        if let Some(set) = lock(&EMITTED_FILES).as_mut() {
            set.extend(results.iter().filter_map(|r| r.id.strip_prefix("file:").map(String::from)));
        }
        if let Some(app) = lock(&APP).clone() {
            let _ = app.emit_to(WINDOW, EVENT_FILES, FileResults { query, results });
        }
    }
}

/// ShellExecute "open" on a COM thread (logs failures). `file` is the program or document, `params` its arguments.
pub(crate) fn shell_open(file: &str, params: Option<String>) -> Result<(), String> {
    let file = file.to_string();
    std::thread::spawn(move || {
        let _com = sys::Com::init_sta();
        if let Err(e) = sys::shell_execute(&file, params.as_deref()) {
            config::log(&format!("search: ERROR opening: {e}"));
        }
    });
    Ok(())
}

fn open_web(q: &str) {
    let url = google_url(q);
    config::log(&format!("search: web query ({} chars) in Chrome", q.chars().count()));
    std::thread::spawn(move || {
        let _com = sys::Com::init_sta();
        // chrome.exe resolves through App Paths; fall back to the default browser.
        if let Err(e) = sys::shell_execute("chrome.exe", Some(&url)) {
            config::log(&format!("search: Chrome not opened ({e}); using the default browser"));
            if let Err(e) = sys::shell_execute(&url, None) {
                config::log(&format!("search: ERROR opening the web search: {e}"));
            }
        }
    });
}

#[tauri::command]
async fn search_query(query: String, web: bool) -> Vec<SearchResult> {
    let generation = LATEST.fetch_add(1, Ordering::SeqCst) + 1;
    if !web && query.trim().chars().count() >= MIN_FILE_QUERY {
        submit_files(generation, query.trim().to_string());
    }
    // The index can block on a cold cache (T03): off the async runtime's workers.
    tauri::async_runtime::spawn_blocking(move || local_results(&query, web, &apps::index_arc(), &apps::pins())).await.unwrap_or_default()
}

#[tauri::command]
fn search_open(id: String) -> Result<(), String> {
    match parse_id(&id).ok_or_else(|| "bad result id".to_string())? {
        Target::App(app_id) => apps::launch(app_id),
        Target::Setting(uri) if setting_known(uri) => {
            config::log(&format!("search: open setting {uri}"));
            shell_open(uri, None)
        }
        Target::Setting(_) => Err("unknown setting".into()),
        Target::File(path) => {
            let known = lock(&EMITTED_FILES).as_ref().is_some_and(|s| s.contains(path));
            if !known {
                return Err("not a file from this search".into());
            }
            config::log("search: open file");
            shell_open(path, None)
        }
        Target::Web(q) => {
            open_web(q);
            Ok(())
        }
    }
}

#[tauri::command]
fn search_show(app: AppHandle) -> Result<(), String> {
    show(&app, Instant::now(), "command")
}

#[tauri::command]
fn search_hide(app: AppHandle) -> Result<(), String> {
    hide(&app, "page")
}

#[tauri::command]
fn search_toggle(app: AppHandle) -> Result<(), String> {
    toggle_from_button(&app)
}

/// The page painted its first frame after a show (double rAF): log the time since the hotkey or click.
#[tauri::command]
fn search_painted(focused: bool) {
    if let Some((t0, source)) = lock(&SHOW_T0).take() {
        config::log(&format!("search: shown ({source} -> painted) in {} ms, focused={focused}", t0.elapsed().as_millis()));
    }
}

/// Clips the search window to the panel: a rounded rect `height` logical px tall at the bottom of the window,
/// the full width. Outside it, nothing is drawn and clicks fall through.
#[tauri::command]
fn search_set_shape(app: AppHandle, height: f64) -> Result<(), String> {
    let w = window(&app)?;
    let scale = w.scale_factor().map_err(|e| e.to_string())?;
    let size = w.inner_size().map_err(|e| e.to_string())?;
    let (ww, wh) = (size.width as i32, size.height as i32);
    let h = ((height * scale).round() as i32).clamp(1, wh);
    let r = (PANEL_RADIUS * 2.0 * scale).round() as i32;
    let hwnd = win32::Win32::Foundation::HWND(w.hwnd().map_err(|e| e.to_string())?.0);
    unsafe {
        use win32::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn};
        let rgn = CreateRoundRectRgn(0, wh - h, ww + 1, wh + 1, r, r);
        SetWindowRgn(hwnd, Some(rgn), true);
    }
    Ok(())
}

pub fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![search_query, search_open, search_show, search_hide, search_toggle, search_painted, search_set_shape]
}

mod sys {
    use win32::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
    use win32::Win32::System::Search::{
        DBACCESSOR_ROWDATA, DBBINDING, DBMEMOWNER_CLIENTOWNED, DBPARAMIO_NOTPARAM, DBPART_LENGTH, DBPART_STATUS, DBPART_VALUE, DBSTATUS_S_OK, DBTYPE_WSTR, HACCESSOR, IAccessor,
        ICommandText, IDBCreateCommand, IDBCreateSession, IDBInitialize, IDataInitialize, IRowset, MSDAINITIALIZE,
    };
    use win32::Win32::UI::Shell::ShellExecuteW;
    use win32::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use win32::core::{GUID, HSTRING, IUnknown, Interface, PCWSTR, w};

    /// oledb.h; not generated by windows-rs.
    const DBGUID_DEFAULT: GUID = GUID::from_u128(0xc8b521fb_5cf3_11ce_ade5_00aa0044773d);
    const MAX_CHARS: usize = 1024;

    pub struct Com(bool);
    impl Com {
        pub fn init_mta() -> Com {
            Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
        }
        pub fn init_sta() -> Com {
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

    pub fn shell_execute(file: &str, params: Option<&str>) -> Result<(), String> {
        let params = params.map(HSTRING::from);
        let p = params.as_ref().map_or(PCWSTR::null(), |h| PCWSTR(h.as_ptr()));
        let r = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(file), p, None, SW_SHOWNORMAL) };
        // ShellExecute returns a value > 32 on success.
        if r.0 as usize > 32 { Ok(()) } else { Err(format!("ShellExecute returned {}", r.0 as usize)) }
    }

    /// One column as the accessor writes it: status, byte length, then the UTF-16 value.
    #[repr(C)]
    struct Col {
        status: u32,
        len: usize,
        value: [u16; MAX_CHARS],
    }
    #[repr(C)]
    struct Row {
        path: Col,
        name: Col,
    }

    impl Col {
        fn text(&self) -> Option<String> {
            if self.status != DBSTATUS_S_OK.0 as u32 {
                return None;
            }
            let n = (self.len / 2).min(MAX_CHARS);
            Some(String::from_utf16_lossy(&self.value[..n]))
        }
    }

    /// An open session on the SystemIndex (kept for the worker's lifetime).
    pub struct Conn {
        create: IDBCreateCommand,
    }

    impl Conn {
        pub fn open() -> win32::core::Result<Conn> {
            unsafe {
                // The connection string ISearchQueryHelper::ConnectionString returns (documented, fixed). CSearchManager
                // is an out-of-process server and isn't needed for it.
                let init: IDataInitialize = CoCreateInstance(&MSDAINITIALIZE, None, CLSCTX_INPROC_SERVER)?;
                let mut source: Option<IUnknown> = None;
                init.GetDataSource(None, CLSCTX_INPROC_SERVER.0, w!("provider=Search.CollatorDSO.1;EXTENDED PROPERTIES=\"Application=Windows\""), &IDBInitialize::IID, &mut source)?;
                let source = source.ok_or_else(|| win32::core::Error::from_hresult(win32::Win32::Foundation::E_FAIL))?;
                source.cast::<IDBInitialize>()?.Initialize()?;
                let session = source.cast::<IDBCreateSession>()?.CreateSession(None, &IDBCreateCommand::IID)?;
                Ok(Conn { create: session.cast()? })
            }
        }

        /// Runs `sql` and returns up to `max` (path, name) rows.
        pub fn query(&self, sql: &str, max: usize) -> win32::core::Result<Vec<(String, String)>> {
            let mut out = Vec::new();
            unsafe {
                let text: ICommandText = self.create.CreateCommand(None, &ICommandText::IID)?.cast()?;
                text.SetCommandText(&DBGUID_DEFAULT, &HSTRING::from(sql))?;
                let mut rowset: Option<IUnknown> = None;
                text.Execute(None, &IRowset::IID, None, None, Some(&mut rowset))?;
                let Some(rowset) = rowset else { return Ok(out) };
                let rowset: IRowset = rowset.cast()?;
                let accessor: IAccessor = rowset.cast()?;
                let part = (DBPART_VALUE.0 | DBPART_LENGTH.0 | DBPART_STATUS.0) as u32;
                let bind = |ordinal: usize, base: usize| DBBINDING {
                    iOrdinal: ordinal,
                    obValue: base + std::mem::offset_of!(Col, value),
                    obLength: base + std::mem::offset_of!(Col, len),
                    obStatus: base + std::mem::offset_of!(Col, status),
                    dwPart: part,
                    dwMemOwner: DBMEMOWNER_CLIENTOWNED.0 as u32,
                    eParamIO: DBPARAMIO_NOTPARAM.0 as u32,
                    cbMaxLen: MAX_CHARS * 2,
                    wType: DBTYPE_WSTR.0 as u16,
                    ..Default::default()
                };
                let bindings = [bind(1, std::mem::offset_of!(Row, path)), bind(2, std::mem::offset_of!(Row, name))];
                let mut hacc = HACCESSOR::default();
                accessor.CreateAccessor(DBACCESSOR_ROWDATA.0 as u32, bindings.len(), bindings.as_ptr(), std::mem::size_of::<Row>(), &mut hacc, None)?;
                let mut row: Box<Row> = Box::new(std::mem::zeroed());
                let result = (|| -> win32::core::Result<()> {
                    while out.len() < max {
                        let mut hrow: usize = 0;
                        let mut p: *mut usize = &mut hrow;
                        let mut obtained: usize = 0;
                        // windows-rs exposes HROW** as a slice of array pointers; one pointer = one row per call.
                        rowset.GetNextRows(0, 0, &mut obtained, std::slice::from_mut(&mut p))?;
                        if obtained == 0 {
                            break;
                        }
                        let got = rowset.GetData(hrow, hacc, (&mut *row) as *mut Row as *mut _);
                        let _ = rowset.ReleaseRows(1, &hrow, std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut());
                        got?;
                        if let Some(path) = row.path.text() {
                            out.push((path, row.name.text().unwrap_or_default()));
                        }
                    }
                    Ok(())
                })();
                let _ = accessor.ReleaseAccessor(hacc, None);
                result?;
            }
            Ok(out)
        }
    }
}

#[cfg(test)]
mod tests {

    // Search panel placement next to a moving dock (M2; Jason: at a top spot the panel covered the dock).
    const WA: (f64, f64, f64, f64) = (0.0, 0.0, 1920.0, 1080.0);
    const PANEL: (f64, f64) = (560.0, 400.0);

    #[test]
    fn a_top_pill_is_cleared_at_its_expanded_height() {
        // Top-middle pill 28 px tall at y 12: it expands to 56, so the panel starts at 12 + 56 + 12.
        let (_, y) = panel_position((900.0, 12.0, 120.0, 28.0), WA, PANEL, PanelSide::Below, 12.0, 1.0);
        assert_eq!(y, 80);
        // An already-full dock isn't doubled.
        let (_, y) = panel_position((600.0, 12.0, 720.0, 56.0), WA, PANEL, PanelSide::Below, 12.0, 1.0);
        assert_eq!(y, 80);
    }

    #[test]
    fn a_bottom_pill_is_cleared_upward() {
        // Bottom pill at y 1040 (bottom edge 1068): expanded top is 1012, so the panel bottom is 1000.
        let (_, y) = panel_position((900.0, 1040.0, 120.0, 28.0), WA, PANEL, PanelSide::Above, 12.0, 1.0);
        assert_eq!(y, 1000 - 400);
    }

    #[test]
    fn a_side_dock_gets_the_panel_beside_it_never_over_it() {
        // Right-middle pair, 56 wide at x 1852: the panel goes left of it.
        let (x, _) = panel_position((1852.0, 159.0, 56.0, 762.0), WA, PANEL, PanelSide::LeftOf, 12.0, 1.0);
        assert_eq!(x, 1852 - 12 - 560);
        // Left-middle vertical pill 28 wide at x 12: cleared at its expanded 56.
        let (x, _) = panel_position((12.0, 500.0, 28.0, 72.0), WA, PANEL, PanelSide::RightOf, 12.0, 1.0);
        assert_eq!(x, 12 + 56 + 12);
    }

    #[test]
    fn beside_a_side_dock_the_panel_is_as_tall_as_the_dock() {
        // Jason: next to the tall vertical dock the 460 px panel looked small.
        assert_eq!(panel_height(PanelSide::LeftOf, 762.0, 1029.0), 762.0);
        assert_eq!(panel_height(PanelSide::RightOf, 610.0, 1029.0), 610.0);
        // Never shorter than usual, never past the work area (less a gap at each end).
        assert_eq!(panel_height(PanelSide::RightOf, 300.0, 1029.0), WINDOW_H);
        assert_eq!(panel_height(PanelSide::LeftOf, 1200.0, 1029.0), 1029.0 - 24.0);
        // Above or below a horizontal dock it's unchanged.
        assert_eq!(panel_height(PanelSide::Above, 762.0, 1029.0), WINDOW_H);
        assert_eq!(panel_height(PanelSide::Below, 56.0, 1029.0), WINDOW_H);
        // The tall panel is centred on the dock, beside it.
        let (x, y) = panel_position((1852.0, 159.0, 56.0, 762.0), WA, (560.0, 762.0), PanelSide::LeftOf, 12.0, 1.0);
        assert_eq!((x, y), (1852 - 12 - 560, 159));
    }

    #[test]
    fn the_pill_threshold_scales_with_the_monitor() {
        // m1 at 175% with the 0.8 dock scale: pill 28 × 0.8 × 1.75 = 39.2 (pill), full 78.4 (not a pill).
        let wa = (-2880.0, -435.0, 2880.0, 1800.0);
        let (_, y) = panel_position((-1500.0, -414.0, 200.0, 39.2), wa, (980.0, 700.0), PanelSide::Below, 21.0, 1.75);
        assert_eq!(y, (-414.0f64 + 78.4 + 21.0).round() as i32);
        let (_, y) = panel_position((-1500.0, -414.0, 1200.0, 78.4), wa, (980.0, 700.0), PanelSide::Below, 21.0, 1.75);
        assert_eq!(y, (-414.0f64 + 78.4 + 21.0).round() as i32);
    }

    #[test]
    fn every_spot_has_a_side() {
        use crate::dock_state::Spot::*;
        for (spot, side) in [(BottomMiddle, PanelSide::Above), (TopLeft, PanelSide::Below), (LeftMiddle, PanelSide::RightOf), (RightMiddle, PanelSide::LeftOf)] {
            assert_eq!(panel_side(spot), side);
        }
    }

    #[test]
    fn along_recentres_only_the_long_axis() {
        let c = (600.0, 1000.0, 720.0, 56.0);
        assert_eq!(aligned(c, PanelSide::Above, None), c, "search: the whole capsule");
        assert_eq!(aligned(c, PanelSide::Above, Some((700.0, 176.0))), (700.0, 1000.0, 176.0, 56.0));
        let v = (1852.0, 159.0, 56.0, 762.0);
        assert_eq!(aligned(v, PanelSide::LeftOf, Some((300.0, 40.0))), (1852.0, 300.0, 56.0, 40.0));
        // A 300 px card above the 176 px Now stack is centred on the stack, not the dock.
        let (x, _) = panel_position(aligned(c, PanelSide::Above, Some((700.0, 176.0))), WA, (300.0, 220.0), PanelSide::Above, 12.0, 1.0);
        assert_eq!(x, 700 + (176 - 300) / 2);
    }
    use super::*;

    fn app(id: &str, name: &str) -> AppEntry {
        AppEntry { id: id.into(), name: name.into(), launch: format!("shell:AppsFolder\\{id}"), icon_path: None, exe: None }
    }

    /// A fake index with the real competitors for each pin's first letters.
    fn fake_index() -> Vec<AppEntry> {
        [
            ("Chrome", "Google Chrome"),
            ("Microsoft.Windows.Explorer", "File Explorer"),
            ("OpenAI.Codex_2p2nqsd0c76g0!App", "ChatGPT"),
            ("Claude_pzs8sxrjxfjjc!Claude", "Claude"),
            ("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "Spotify"),
            ("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App", "Terminal"),
            ("Microsoft.WindowsTerminalPreview_8wekyb3d8bbwe!App", "Terminal Preview"),
            ("Microsoft.WindowsAlarms_8wekyb3d8bbwe!App", "Clock"),
            ("Clipchamp.Clipchamp_yxz26nhyzhsrt!App", "Clipchamp"),
            ("{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\cmd.exe", "Command Prompt"),
            ("Microsoft.Windows.ControlPanel", "Control Panel"),
            ("Microsoft.Copilot_8wekyb3d8bbwe!App", "Copilot"),
            ("Microsoft.Windows.FileHistory", "File History"),
            ("Microsoft.Windows.Speech", "Speech Recognition"),
            ("Microsoft.Windows.TaskManager", "Task Manager"),
            ("MSTeams_8wekyb3d8bbwe!MSTeams", "Microsoft Teams"),
            ("Microsoft.VisualStudioCode", "Visual Studio Code"),
            ("Chrome._crx_abc", "YouTube"),
            ("Microsoft.Windows.Calculator", "Calculator"),
            ("Microsoft.ScreenSketch", "Snipping Tool"),
            ("Microsoft.Windows.Character", "Character Map"),
            ("Microsoft.Windows.SoundRecorder", "Sound Recorder"),
            ("Microsoft.Todos", "Microsoft To Do"),
        ]
        .iter()
        .map(|(id, n)| app(id, n))
        .collect()
    }

    /// The seeded pins: index entries renamed to the SPEC labels (T03).
    fn fake_pins(index: &[AppEntry]) -> Vec<AppEntry> {
        [("Chrome", "Chrome"), ("Microsoft.Windows.Explorer", "File Explorer"), ("OpenAI.Codex_2p2nqsd0c76g0!App", "Codex"), ("Claude_pzs8sxrjxfjjc!Claude", "Claude"), ("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "Spotify"), ("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App", "Terminal")]
            .iter()
            .map(|(id, label)| AppEntry { name: label.to_string(), ..index.iter().find(|e| e.id == *id).unwrap().clone() })
            .collect()
    }

    #[test]
    fn each_pin_is_the_top_result_within_three_keystrokes() {
        let index = fake_index();
        let pins = fake_pins(&index);
        for pin in &pins {
            let q: String = pin.name.chars().take(3).collect();
            let top = &rank_apps(&q, &index, &pins)[0];
            assert_eq!(top.id, format!("app:{}", pin.id), "{q:?} -> {top:?}");
            assert_eq!(top.title, pin.name);
        }
    }

    #[test]
    fn longer_prefixes_of_each_label_keep_the_pin_on_top() {
        let index = fake_index();
        let pins = fake_pins(&index);
        for pin in &pins {
            for n in 3..=pin.name.chars().count() {
                let q: String = pin.name.chars().take(n).collect();
                assert_eq!(rank_apps(&q, &index, &pins)[0].id, format!("app:{}", pin.id), "{q:?}");
            }
        }
    }

    #[test]
    fn codex_matches_by_label_and_by_its_start_name() {
        let index = fake_index();
        let pins = fake_pins(&index);
        let codex = "app:OpenAI.Codex_2p2nqsd0c76g0!App";
        assert_eq!(rank_apps("cod", &index, &pins)[0].id, codex);
        assert_eq!(rank_apps("chatg", &index, &pins)[0].id, codex);
        let r = &rank_apps("codex", &index, &pins)[0];
        assert_eq!(r.subtitle.as_deref(), Some("Pinned app · ChatGPT"));
    }

    #[test]
    fn one_and_two_letter_prefixes_put_a_pin_first_when_one_matches() {
        let index = fake_index();
        let pins = fake_pins(&index);
        // "c": Chrome, Codex, Claude are pins, in pin order, before Clock and friends.
        let ids: Vec<String> = rank_apps("c", &index, &pins).into_iter().map(|r| r.title).collect();
        assert_eq!(&ids[..3], ["Chrome", "Codex", "Claude"]);
        assert_eq!(rank_apps("te", &index, &pins)[0].title, "Terminal");
        assert_eq!(rank_apps("sp", &index, &pins)[0].title, "Spotify");
        assert_eq!(rank_apps("fi", &index, &pins)[0].title, "File Explorer");
    }

    #[test]
    fn unpinned_apps_rank_by_match_quality_then_length() {
        let index = fake_index();
        let pins = fake_pins(&index);
        assert_eq!(rank_apps("calc", &index, &pins)[0].title, "Calculator");
        assert_eq!(rank_apps("vsc", &index, &pins)[0].title, "Visual Studio Code");
        assert_eq!(rank_apps("manager", &index, &pins)[0].title, "Task Manager");
        assert_eq!(rank_apps("snip", &index, &pins)[0].subtitle.as_deref(), Some("App"));
        assert!(rank_apps("zzzz", &index, &pins).is_empty());
    }

    #[test]
    fn an_empty_query_lists_the_pins_and_each_app_appears_once() {
        let index = fake_index();
        let pins = fake_pins(&index);
        let titles: Vec<String> = rank_apps("", &index, &pins).into_iter().map(|r| r.title).collect();
        assert_eq!(titles, ["Chrome", "File Explorer", "Codex", "Claude", "Spotify", "Terminal"]);
        let r = rank_apps("chrome", &index, &pins);
        assert_eq!(r.iter().filter(|x| x.id == "app:Chrome").count(), 1);
    }

    #[test]
    fn match_classes() {
        assert_eq!(match_class("goo", "Google Chrome"), Some(0));
        assert_eq!(match_class("chr", "Google Chrome"), Some(1));
        assert_eq!(match_class("gc", "Google Chrome"), Some(2));
        assert_eq!(match_class("ogle", "Google Chrome"), Some(3));
        assert_eq!(match_class("gcrm", "Google Chrome"), Some(4));
        assert_eq!(match_class("gx", "Google Chrome"), None);
        assert_eq!(match_class("spo", "Windows PowerShell"), None, "3-letter subsequences are noise");
        assert_eq!(match_class("  ", "Google Chrome"), None);
        assert_eq!(match_class("WI-FI", "Wi-Fi"), Some(0));
    }

    #[test]
    fn settings_table_has_at_least_40_unique_ms_settings_pages() {
        assert!(SETTINGS.len() >= 40, "{}", SETTINGS.len());
        let uris: HashSet<&str> = SETTINGS.iter().map(|s| s.uri).collect();
        assert_eq!(uris.len(), SETTINGS.len(), "duplicate uri");
        assert!(SETTINGS.iter().all(|s| s.uri.starts_with("ms-settings:") && !s.keywords.is_empty()));
    }

    #[test]
    fn settings_lookups() {
        let top = |q: &str| rank_settings(q).into_iter().next().map(|r| r.id).unwrap_or_default();
        assert_eq!(top("bluetooth"), "setting:ms-settings:bluetooth");
        assert_eq!(top("blue"), "setting:ms-settings:bluetooth");
        assert_eq!(top("wifi"), "setting:ms-settings:network-wifi");
        assert_eq!(top("wallpaper"), "setting:ms-settings:personalization-background");
        assert_eq!(top("dark mode"), "setting:ms-settings:colors");
        assert_eq!(top("display"), "setting:ms-settings:display");
        assert_eq!(top("uninstall"), "setting:ms-settings:appsfeatures");
        assert_eq!(top("update"), "setting:ms-settings:windowsupdate");
        assert_eq!(top("sound"), "setting:ms-settings:sound");
        assert_eq!(top("time zone"), "setting:ms-settings:dateandtime");
        assert_eq!(rank_settings("bluetooth")[0].title, "Bluetooth & devices");
        assert!(rank_settings("").is_empty());
        assert!(rank_settings("qqqq").is_empty());
        assert!(rank_settings("x").len() <= MAX_SETTINGS);
    }

    #[test]
    fn web_url_encoding() {
        assert_eq!(google_url("hello world"), "https://www.google.com/search?q=hello+world");
        assert_eq!(form_encode("c++ & c#"), "c%2B%2B+%26+c%23");
        assert_eq!(form_encode("a=b?c/d%"), "a%3Db%3Fc%2Fd%25");
        assert_eq!(form_encode("café"), "caf%C3%A9");
        assert_eq!(form_encode("日本"), "%E6%97%A5%E6%9C%AC");
        assert_eq!(form_encode("-_.~AZaz09"), "-_.~AZaz09");
        assert_eq!(google_url("  trim me  "), "https://www.google.com/search?q=trim+me");
    }

    #[test]
    fn web_mode_returns_only_the_web_row_and_local_mode_ends_with_it() {
        let index = fake_index();
        let pins = fake_pins(&index);
        let web = local_results("weather", true, &index, &pins);
        assert_eq!(web.len(), 1);
        assert_eq!(web[0].id, "web:weather");
        assert_eq!(web[0].kind, "web");
        assert!(local_results("  ", true, &index, &pins).is_empty());
        let local = local_results("blue", false, &index, &pins);
        assert_eq!(local.last().unwrap().id, "web:blue");
        assert!(local.iter().any(|r| r.id == "setting:ms-settings:bluetooth"));
        // Apps come before Settings.
        let local = local_results("sound", false, &index, &pins);
        let first_setting = local.iter().position(|r| r.kind == "setting").unwrap();
        assert!(local[..first_setting].iter().all(|r| r.kind == "app"));
        assert!(local[first_setting..].iter().all(|r| r.kind != "app"));
    }

    #[test]
    fn file_sql_escapes_and_prefixes_every_word() {
        assert_eq!(
            file_sql("budget 2026", 12).unwrap(),
            "SELECT TOP 12 System.ItemPathDisplay, System.ItemNameDisplay FROM SystemIndex WHERE SCOPE='file:' AND CONTAINS(System.FileName, '\"budget*\" AND \"2026*\"') ORDER BY System.DateModified DESC"
        );
        let sql = file_sql("o'neil \"x\" a*b", 5).unwrap();
        assert!(sql.contains("'\"o''neil*\" AND \"x*\" AND \"ab*\"'"), "{sql}");
        assert_eq!(file_sql("  \"*\"  ", 5), None);
        assert_eq!(file_sql("", 5), None);
        // A quote can never close the SQL literal: every ' in the CONTAINS argument is doubled.
        let sql = file_sql("') OR 1=1 --", 5).unwrap();
        let arg = sql.split("CONTAINS(System.FileName, '").nth(1).unwrap().split("') ORDER BY").next().unwrap();
        assert!(!arg.replace("''", "").contains('\''), "{arg}");
    }

    #[test]
    fn file_rows_skip_shortcuts_and_show_the_folder() {
        let r = file_result(r"C:\Users\x\Documents\notes.txt", "notes.txt").unwrap();
        assert_eq!(r.id, r"file:C:\Users\x\Documents\notes.txt");
        assert_eq!(r.subtitle.as_deref(), Some(r"C:\Users\x\Documents"));
        assert_eq!(r.kind, "file");
        assert!(file_result(r"C:\x\Chrome.lnk", "Chrome").is_none());
        assert!(file_result(r"C:\x\site.URL", "site").is_none());
        assert_eq!(file_result(r"C:\x\a.pdf", "").unwrap().title, "a.pdf");
    }

    #[test]
    fn result_ids_parse_and_unknown_kinds_are_rejected() {
        assert_eq!(parse_id("app:Chrome"), Some(Target::App("Chrome")));
        assert_eq!(parse_id("setting:ms-settings:bluetooth"), Some(Target::Setting("ms-settings:bluetooth")));
        assert_eq!(parse_id(r"file:C:\a.txt"), Some(Target::File(r"C:\a.txt")));
        assert_eq!(parse_id("web:a:b"), Some(Target::Web("a:b")));
        for bad in ["", "app:", "cmd:calc.exe", "Chrome", "file:"] {
            assert_eq!(parse_id(bad), None, "{bad:?}");
        }
        assert!(setting_known("ms-settings:bluetooth"));
        assert!(!setting_known("ms-settings:../../evil"));
        assert!(!setting_known("calc.exe"));
    }

    /// Live: the top app for 1-3 letter prefixes of each pin over the real index and the real pins (read only).
    /// `cargo test --lib live_rank -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_rank_pins() {
        let index = apps::index_arc();
        let pins = apps::pins();
        println!("index: {} apps, pins: {:?}", index.len(), pins.iter().map(|p| &p.name).collect::<Vec<_>>());
        let mut ok = true;
        for pin in &pins {
            for n in 1..=3 {
                let q: String = pin.name.chars().take(n).collect();
                let r = rank_apps(&q, &index, &pins);
                let top = r.first().map(|r| r.title.as_str()).unwrap_or("-");
                let hit = r.first().is_some_and(|r| r.id == format!("app:{}", pin.id));
                if n == 3 && !hit {
                    ok = false;
                }
                println!("{:<14} {q:<4} -> {top}{}", pin.name, if hit { "  (pin on top)" } else { "" });
            }
        }
        assert!(ok, "a pin was not on top after 3 keystrokes");
    }

    /// Live: one SystemIndex file query; prints only the count and the time, never names.
    /// `cargo test --lib live_files -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_files() {
        let _com = sys::Com::init_mta();
        let t = Instant::now();
        let conn = sys::Conn::open().expect("open SystemIndex");
        println!("open: {} ms", t.elapsed().as_millis());
        for q in ["a", "re", "doc", "zzzzqqqq"] {
            let t = Instant::now();
            let rows = conn.query(&file_sql(q, 12).unwrap(), 12).expect("query");
            println!("query {q:?}: {} rows in {} ms", rows.len(), t.elapsed().as_millis());
        }
    }
}
