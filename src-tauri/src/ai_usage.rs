//! AI usage on the pinned Claude and Codex icons (SPEC-M3 #6, #7; 5-hour window only, DECISIONS #42).
//! **Stub by T23; owned by T25.** Sources: `tasks/handoff/T21.md` (Codex rollout logs via `state_5.sqlite`, Claude's
//! status-line tee file).
//!
//! # Frozen by T23 (TS mirror `src/lib/ipc/usage.ts`)
//! - Event [`EVENT`] = `"ai-usage"`, payload [`AiUsage`], one per app, emitted to the `dock` window ([`emit`]).
//! - Command (prefix `ai_usage_`, routed by lib.rs): `ai_usage_get() -> AiUsage[]` (both apps, the last state).
//!   Stub: `Err("not implemented")`. A sync command runs on the main thread: return the cached state, never read
//!   files in it.
//! - Wake from sleep (#7): no lib.rs hook; detect it here, as a wall-clock gap in the 5-minute poll or with
//!   `RegisterSuspendResumeNotification` (`Win32_System_Power` is already a feature).

use serde::{Deserialize, Serialize};
use tauri::ipc::Invoke;
use tauri::{AppHandle, Emitter, Wry};
// The crate T23 added for T25 (Cargo.toml is frozen); remove the line once the module really uses it.
use rusqlite as _;

pub const EVENT: &str = "ai-usage";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum App {
    Claude,
    Codex,
}

/// `unavailable`: the source is missing or nothing parses; the badge is hidden and every other field is absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UsageState {
    Ok,
    Unavailable,
}

/// The `ai-usage` event (5-hour window). With `state: "ok"`:
/// - `leftPct`: 0-100, the share of the 5-hour limit left (`100 - used`; about 100 when `resetSince`).
/// - `resetsAt`: RFC 3339, when the window resets. `seenAt`: RFC 3339, when the source last recorded the numbers.
/// - `stale`: `seenAt` is over 5 minutes old (the tooltip says "Last seen 4 h ago").
/// - `resetSince`: `resetsAt` has passed since `seenAt` ("reset since last seen").
///
/// Absent fields are omitted from the JSON (never `null`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiUsage {
    pub app: App,
    pub state: UsageState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_since: Option<bool>,
}

impl AiUsage {
    #[allow(dead_code)] // wave 2 API (T25)
    pub fn unavailable(app: App) -> Self {
        AiUsage { app, state: UsageState::Unavailable, left_pct: None, resets_at: None, seen_at: None, stale: None, reset_since: None }
    }
}

pub fn init(_app: &AppHandle) {}

#[allow(dead_code)] // wave 2 API (T25)
pub fn emit(app: &AppHandle, u: &AiUsage) {
    let _ = app.emit_to("dock", EVENT, u);
}

#[tauri::command]
fn ai_usage_get() -> Result<Vec<AiUsage>, String> {
    Err("not implemented".into())
}

pub fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![ai_usage_get]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The same literals are in `src/lib/ipc/usage.test.ts`, typed as the TS `AiUsage`: change both together.
    #[test]
    fn ai_usage_serializes_to_the_frozen_shape() {
        let ok = AiUsage { app: App::Codex, state: UsageState::Ok, left_pct: Some(81.0), resets_at: Some("2026-11-19T21:46:00-08:00".into()), seen_at: Some("2026-11-19T17:01:00-08:00".into()), stale: Some(true), reset_since: Some(false) };
        let v = json!({ "app": "codex", "state": "ok", "leftPct": 81.0, "resetsAt": "2026-11-19T21:46:00-08:00", "seenAt": "2026-11-19T17:01:00-08:00", "stale": true, "resetSince": false });
        assert_eq!(serde_json::to_value(&ok).unwrap(), v);
        assert_eq!(serde_json::from_value::<AiUsage>(v).unwrap(), ok);
        let un = json!({ "app": "claude", "state": "unavailable" });
        assert_eq!(serde_json::to_value(AiUsage::unavailable(App::Claude)).unwrap(), un);
        assert_eq!(serde_json::from_value::<AiUsage>(un).unwrap(), AiUsage::unavailable(App::Claude));
    }
}
