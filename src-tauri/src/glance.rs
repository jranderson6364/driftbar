//! The glances: next event and the most pressing task (SPEC-M3 #2 to #5, #7). **Stub by T23; owned by T24.**
//!
//! Merges the Google events (visible calendars, DECISIONS #43) and the `.ics` feeds, parses the task format, ranks the
//! tasks (SPEC-M3 #4), applies the override (config `glance.taskOverride`) and emits [`EVENT`] when anything changes.
//!
//! # Frozen by T23 (wave 2 builds against these; TS mirror `src/lib/ipc/glance.ts`)
//! - Event [`EVENT`] = `"glance"`, payload [`Glance`], emitted to **both** the `dock` and `card` windows ([`emit`]).
//! - Commands (prefix `glance_`, routed by lib.rs):
//!   - `glance_get() -> Glance`: the last state (the page reads it after subscribing).
//!   - `glance_choose_task(taskId: string)`: make that task the active one (`pick: "chosen"`), saved in config.
//!   - `glance_back_to_auto()`: clear the override.
//!   - `glance_refresh()`: refresh now (sent when a card opens).
//!
//!   Stubs: every command returns `Err("not implemented")`. They are sync commands, which Tauri runs on the **main
//!   thread**: never fetch inside one (`glance_refresh` should wake the worker and return; make a command `async` if it
//!   must wait).
//! - Wake from sleep (#7): no lib.rs hook; detect it in the module (see google.rs's header).

use serde::{Deserialize, Serialize};
use tauri::ipc::Invoke;
use tauri::{AppHandle, Emitter, Wry};

pub const EVENT: &str = "glance";

/// Whether Google is signed in: `"no"` shows the quiet "Connect Google" state; `"offline"` after 15 minutes of
/// network errors (the last good data stays).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Connected {
    Yes,
    No,
    Offline,
}

/// How the active task was picked: by the score, or Jason's override.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pick {
    Auto,
    Chosen,
}

/// One timed event (all-day events are skipped). `start` / `end`: RFC 3339 with the local offset
/// (`2026-11-20T09:00:00-08:00`). `calendar`: the calendar's or feed's display name. `htmlLink`: opens it in Google
/// Calendar (an `.ics` event's own URL, or empty).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NextEvent {
    pub id: String,
    pub title: String,
    pub start: String,
    pub end: String,
    pub calendar: String,
    pub html_link: String,
}

/// One open task. `due`: local ISO without offset (`2026-11-20T17:00:00`), the date from Google Tasks plus the format's
/// time (default 23:59), or null with no due date. `importance` 1-5 (default 3), `estimateMin` (default 60),
/// `formatOk` false when the notes had a `driftbar:` line that didn't parse (the card shows "format?"). `list`: the
/// task list's name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskView {
    pub id: String,
    pub title: String,
    pub due: Option<String>,
    pub importance: u8,
    pub estimate_min: u32,
    pub format_ok: bool,
    pub list: String,
}

/// The `glance` event.
/// - `event`: the next (or current) timed event within 7 days, or null ("No events").
/// - `upcoming`: the event card's list, at most 3, **starting with `event` itself** (empty when `event` is null).
/// - `task`: the active task (the override if set and still open, else the highest score), or null ("No tasks").
/// - `runnersUp`: the next 3 by score, **excluding `task`**.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Glance {
    pub connected: Connected,
    pub event: Option<NextEvent>,
    pub upcoming: Vec<NextEvent>,
    pub task: Option<TaskView>,
    pub runners_up: Vec<TaskView>,
    pub pick: Pick,
}

impl Glance {
    /// Not signed in, nothing to show.
    #[allow(dead_code)] // wave 2 API (T24)
    pub fn disconnected() -> Self {
        Glance { connected: Connected::No, event: None, upcoming: vec![], task: None, runners_up: vec![], pick: Pick::Auto }
    }
}

pub fn init(_app: &AppHandle) {}

/// Sends `glance` to the dock and the card window.
#[allow(dead_code)] // wave 2 API (T24)
pub fn emit(app: &AppHandle, g: &Glance) {
    for w in ["dock", "card"] {
        let _ = app.emit_to(w, EVENT, g);
    }
}

#[tauri::command]
fn glance_get() -> Result<Glance, String> {
    Err("not implemented".into())
}

#[tauri::command]
fn glance_choose_task(task_id: String) -> Result<(), String> {
    let _ = task_id;
    Err("not implemented".into())
}

#[tauri::command]
fn glance_back_to_auto() -> Result<(), String> {
    Err("not implemented".into())
}

#[tauri::command]
fn glance_refresh() -> Result<(), String> {
    Err("not implemented".into())
}

pub fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![glance_get, glance_choose_task, glance_back_to_auto, glance_refresh]
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    /// The same literal is in `src/lib/ipc/glance.test.ts`, typed as the TS `Glance`: change both together.
    pub(crate) fn sample() -> (Glance, serde_json::Value) {
        let ev = NextEvent { id: "e1".into(), title: "Lecture".into(), start: "2026-11-20T09:00:00-08:00".into(), end: "2026-11-20T10:20:00-08:00".into(), calendar: "Classes".into(), html_link: "https://calendar.google.com/event?eid=x".into() };
        let task = TaskView { id: "t1".into(), title: "Problem set 6".into(), due: Some("2026-11-20T17:00:00".into()), importance: 4, estimate_min: 120, format_ok: true, list: "School".into() };
        let runner = TaskView { id: "t2".into(), title: "Email".into(), due: None, importance: 3, estimate_min: 60, format_ok: false, list: "My Tasks".into() };
        let g = Glance { connected: Connected::Yes, event: Some(ev.clone()), upcoming: vec![ev], task: Some(task), runners_up: vec![runner], pick: Pick::Chosen };
        let ev_json = json!({ "id": "e1", "title": "Lecture", "start": "2026-11-20T09:00:00-08:00", "end": "2026-11-20T10:20:00-08:00", "calendar": "Classes", "htmlLink": "https://calendar.google.com/event?eid=x" });
        let v = json!({
            "connected": "yes",
            "event": ev_json,
            "upcoming": [ev_json],
            "task": { "id": "t1", "title": "Problem set 6", "due": "2026-11-20T17:00:00", "importance": 4, "estimateMin": 120, "formatOk": true, "list": "School" },
            "runnersUp": [{ "id": "t2", "title": "Email", "due": null, "importance": 3, "estimateMin": 60, "formatOk": false, "list": "My Tasks" }],
            "pick": "chosen"
        });
        (g, v)
    }

    #[test]
    fn glance_serializes_to_the_frozen_shape() {
        let (g, v) = sample();
        assert_eq!(serde_json::to_value(&g).unwrap(), v);
        assert_eq!(serde_json::from_value::<Glance>(v).unwrap(), g);
    }

    #[test]
    fn enums_are_lowercase_strings_and_disconnected_is_empty() {
        for (c, s) in [(Connected::Yes, "yes"), (Connected::No, "no"), (Connected::Offline, "offline")] {
            assert_eq!(serde_json::to_value(c).unwrap(), json!(s));
        }
        assert_eq!(serde_json::to_value(Pick::Auto).unwrap(), json!("auto"));
        assert_eq!(serde_json::to_value(Glance::disconnected()).unwrap(), json!({ "connected": "no", "event": null, "upcoming": [], "task": null, "runnersUp": [], "pick": "auto" }));
    }
}
