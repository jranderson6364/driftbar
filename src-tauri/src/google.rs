//! Google sign-in and the read-only Calendar and Tasks clients (SPEC-M3 #1, #2, #3). **Stub by T23; owned by T24.**
//!
//! Frozen by T23 (wave 2 builds against these; changes go through the Lead):
//! - Commands (prefix `google_`, routed by lib.rs):
//!   - `google_connect() -> Result<(), String>`: starts the desktop OAuth flow (loopback + PKCE) on a worker thread and
//!     returns at once; the result arrives as a `glance` event (`connected`).
//!   - `google_disconnect() -> Result<(), String>`: deletes the Credential Manager entry and revokes the token.
//! - [`connect`], [`disconnect`] and [`connected`] are what the dock menu calls (lib.rs, "Connect Google" /
//!   "Disconnect Google"). The menu runs `connect` / `disconnect` on its own thread, so they may block; the two
//!   commands run them with `spawn_blocking` (a sync Tauri command runs on the main thread and would freeze the dock).
//! - **[`connected`] must return cached state and never do I/O:** the menu reads it on the main thread every time it
//!   opens (`show_dock_menu` is a sync command). Update the cache from the refresh worker.
//! - **Wake from sleep** (SPEC-M3 #7): nothing in lib.rs forwards it. Detect it in the module's own refresh timer as a
//!   wall-clock gap (the timer slept 5 min but `SystemTime` moved much more), or with `RegisterSuspendResumeNotification`
//!   (the `Win32_System_Power` feature is already on).
//! - [`client_values`]: where the OAuth client ID and secret come from (below). Never log or print them.
//!
//! # Client values (`GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET`, decided by T23)
//! 1. **Release builds** bake them in at compile time with `option_env!`: the build runs with both set in its
//!    environment (load `.env` into the shell, then `npm run tauri build`; see `tasks/handoff/T23.md`). Cargo rebuilds
//!    when either variable changes. Google treats a desktop client's secret as not confidential (it ships in every
//!    installed app), so embedding it is the documented practice; it still never goes into git.
//! 2. **Otherwise** (dev runs, or a build without them) they're read at runtime from the file `DRIFTBAR_ENV` names,
//!    else the main checkout's `.env` (worktrees have none). The values never enter a log or an error message.
//!
//! The refresh token lives in Windows Credential Manager, target [`CRED_TARGET`] (T22). Access tokens: memory only.

use tauri::ipc::Invoke;
use tauri::{AppHandle, Wry};
// The crates T23 added for T24 (Cargo.toml is frozen); remove a line once the module really uses that crate.
use base64 as _;
use chrono as _;
use getrandom as _;
use keyring as _;
use reqwest as _;
use sha2 as _;

/// Credential Manager target of the refresh token (the T22 probe stored Jason's real token here).
#[allow(dead_code)] // wave 2 API (T24)
pub const CRED_TARGET: &str = "Driftbar/google";

/// The main checkout's `.env`, for dev runs from a worktree.
#[allow(dead_code)] // wave 2 API (T24)
const DEFAULT_ENV: &str = r"C:\Users\jande\Projects\Driftbar\.env";

pub fn init(_app: &AppHandle) {}

/// True when a stored refresh token works, **from cache** (no I/O: the menu calls it on the main thread). Stub: never
/// connected (the menu says "Connect Google").
pub fn connected() -> bool {
    false
}

/// Runs the sign-in (may block for the whole browser round trip; never call it on the main thread).
pub fn connect(_app: &AppHandle) -> Result<(), String> {
    Err("not implemented".into())
}

/// Deletes the stored token and revokes it.
pub fn disconnect(_app: &AppHandle) -> Result<(), String> {
    Err("not implemented".into())
}

/// The OAuth client: compile-time values if the build had both, else the `.env` file (see the module header).
#[allow(dead_code)] // wave 2 API (T24)
pub struct ClientValues {
    pub id: String,
    pub secret: String,
}

#[allow(dead_code)] // wave 2 API (T24)
pub fn client_values() -> Result<ClientValues, String> {
    if let (Some(id), Some(secret)) = (option_env!("GOOGLE_CLIENT_ID"), option_env!("GOOGLE_CLIENT_SECRET"))
        && !id.is_empty()
        && !secret.is_empty()
    {
        return Ok(ClientValues { id: id.into(), secret: secret.into() });
    }
    let path = std::env::var("DRIFTBAR_ENV").unwrap_or_else(|_| DEFAULT_ENV.to_string());
    let text = std::fs::read_to_string(&path).map_err(|e| format!("can't read the Google client values from {path}: {}", e.kind()))?;
    parse_env(&text).ok_or_else(|| format!("{path} lacks GOOGLE_CLIENT_ID or GOOGLE_CLIENT_SECRET"))
}

/// `KEY=value` lines (optional quotes, `#` comments, a BOM, `export `). Only the two Google keys are kept.
#[allow(dead_code)] // wave 2 API (T24)
fn parse_env(text: &str) -> Option<ClientValues> {
    let (mut id, mut secret) = (None, None);
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((k, v)) = line.split_once('=') else { continue };
        let v = v.trim();
        let v = v.strip_prefix('"').and_then(|s| s.strip_suffix('"')).or_else(|| v.strip_prefix('\'').and_then(|s| s.strip_suffix('\''))).unwrap_or(v).to_string();
        match k.trim() {
            "GOOGLE_CLIENT_ID" if !v.is_empty() => id = Some(v),
            "GOOGLE_CLIENT_SECRET" if !v.is_empty() => secret = Some(v),
            _ => {}
        }
    }
    Some(ClientValues { id: id?, secret: secret? })
}

// Async + spawn_blocking: off the main thread, so a slow connect or revoke never freezes the dock.
#[tauri::command]
async fn google_connect(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || connect(&app)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn google_disconnect(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || disconnect(&app)).await.map_err(|e| e.to_string())?
}

pub fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![google_connect, google_disconnect]
}

#[cfg(test)]
mod tests {
    use super::*;

    // Synthetic values only: never the real .env.
    #[test]
    fn env_parser_reads_only_the_two_google_keys() {
        let text = "\u{feff}# comment\nOTHER=x\nexport GOOGLE_CLIENT_ID=\"id-123.apps.example\"\nGOOGLE_CLIENT_SECRET = 'sec ret'\n";
        let v = parse_env(text).unwrap();
        assert_eq!(v.id, "id-123.apps.example");
        assert_eq!(v.secret, "sec ret");
        assert!(parse_env("GOOGLE_CLIENT_ID=a\n").is_none());
        assert!(parse_env("GOOGLE_CLIENT_ID=a\nGOOGLE_CLIENT_SECRET=\n").is_none());
        assert!(parse_env("# GOOGLE_CLIENT_ID=a\nGOOGLE_CLIENT_SECRET=b\n").is_none());
    }

    #[test]
    fn stubs_say_not_connected() {
        assert!(!connected());
    }
}
