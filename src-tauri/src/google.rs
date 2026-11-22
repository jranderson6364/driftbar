//! Google sign-in and the read-only Calendar and Tasks clients (SPEC-M3 #1, #2, #3). Seams by T23; built by T24.
//!
//! Frozen by T23 (wave 2 builds against these; changes go through the Lead):
//! - Commands (prefix `google_`, routed by lib.rs):
//!   - `google_connect() -> Result<(), String>`: starts the desktop OAuth flow (loopback + PKCE) on a worker thread and
//!     returns at once; the result arrives as a `glance` event (`connected`).
//!   - `google_disconnect() -> Result<(), String>`: deletes the Credential Manager entry and revokes the token.
//! - [`connect`], [`disconnect`] and [`connected`] are what the dock menu calls (lib.rs, "Connect Google" /
//!   "Disconnect Google"). The menu runs `connect` / `disconnect` on its own thread, so they may block; the two
//!   commands run them with `spawn_blocking` (a sync Tauri command runs on the main thread and would freeze the dock).
//! - **[`connected`] returns cached state and never does I/O:** the menu reads it on the main thread every time it
//!   opens. The glance worker sets it ([`set_connected`]): first from "a credential exists", then from each refresh.
//! - **Wake from sleep** (SPEC-M3 #7): handled in glance.rs (`PowerRegisterSuspendResumeNotification`).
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
//!
//! # Privacy
//! Errors never carry a URL (`reqwest::Error::without_url`: Calendar URLs hold calendar ids, which are email
//! addresses), a token, a client value, or a calendar, list, event or task name. Google's own error bodies are
//! reduced to their `error` code.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Local, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::ipc::Invoke;
use tauri::{AppHandle, Wry};

use crate::config::Calendars;
use crate::glance::RawEvent;

/// Credential Manager target of the refresh token (the T22 probe stored Jason's real token here).
pub const CRED_TARGET: &str = "Driftbar/google";

/// The main checkout's `.env`, for dev runs from a worktree.
const DEFAULT_ENV: &str = r"C:\Users\jande\Projects\Driftbar\.env";

const SCOPES: &str = "https://www.googleapis.com/auth/calendar.readonly https://www.googleapis.com/auth/tasks.readonly";
const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const REVOKE_URL: &str = "https://oauth2.googleapis.com/revoke";
const CAL_API: &str = "https://www.googleapis.com/calendar/v3/";
const TASKS_API: &str = "https://tasks.googleapis.com/tasks/v1/";
/// How long the sign-in waits for the browser's redirect (T22).
const SIGNIN_WAIT: Duration = Duration::from_secs(30 * 60);

static CONNECTED: AtomicBool = AtomicBool::new(false);
static SIGNING_IN: AtomicBool = AtomicBool::new(false);
/// The access token and when it expires. Memory only; never logged.
static ACCESS: Mutex<Option<(String, Instant)>> = Mutex::new(None);

pub fn init(_app: &AppHandle) {}

/// True when a stored refresh token works, **from cache** (no I/O: the menu calls it on the main thread).
pub fn connected() -> bool {
    CONNECTED.load(Ordering::SeqCst)
}

/// The glance worker's view of the connection (it does the I/O).
pub(crate) fn set_connected(on: bool) {
    CONNECTED.store(on, Ordering::SeqCst);
}

/// Runs the sign-in (may block for the whole browser round trip; never call it on the main thread). On success the
/// glance worker refreshes at once and emits `connected: "yes"`.
pub fn connect(app: &AppHandle) -> Result<(), String> {
    if SIGNING_IN.swap(true, Ordering::SeqCst) {
        return Err("a Google sign-in is already waiting for the browser".into());
    }
    let r = client_values().and_then(|c| signin(app, &c));
    SIGNING_IN.store(false, Ordering::SeqCst);
    r?;
    set_connected(true);
    crate::glance::google_changed();
    Ok(())
}

/// Deletes the stored token and revokes it at Google.
pub fn disconnect(_app: &AppHandle) -> Result<(), String> {
    *ACCESS.lock().unwrap_or_else(|e| e.into_inner()) = None;
    set_connected(false);
    let r = disconnect_at(CRED_TARGET);
    crate::glance::google_changed();
    r
}

/// Removes the credential at `target`, then revokes **that credential's own refresh token** (never the in-memory
/// access token: revoking it would kill the real grant even while testing on a throwaway target). The local entry
/// is deleted even when the revoke fails, and the error then says so.
fn disconnect_at(target: &str) -> Result<(), String> {
    let stored = load_stored_at(target)?;
    match entry_at(target)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => {}
        Err(e) => return Err(format!("disconnect: can't delete the credential: {}", keyring_kind(&e))),
    }
    let Some(st) = stored else {
        crate::config::log("google: disconnect: nothing was stored");
        return Ok(());
    };
    match revoke(&st.refresh_token) {
        Ok(how) => {
            crate::config::log(&format!("google: disconnected (credential deleted, token {how})"));
            Ok(())
        }
        Err(e) => Err(format!("disconnect: credential deleted, but revoking at Google failed ({e}); remove Driftbar at myaccount.google.com/connections")),
    }
}

/// POST the refresh token to Google's revoke endpoint. A token Google already considers invalid counts as revoked.
fn revoke(token: &str) -> Result<&'static str, String> {
    let resp = http().post(REVOKE_URL).form(&[("token", token)]).send().map_err(net_err("revoke"))?;
    let status = resp.status();
    if status.is_success() {
        return Ok("revoked");
    }
    let body = resp.text().unwrap_or_default();
    if status.as_u16() == 400 && google_error_code(&body).as_deref() == Some("invalid_token") {
        return Ok("was already invalid");
    }
    Err(format!("revoke: HTTP {} {}", status.as_u16(), google_error_code(&body).unwrap_or_default()))
}

/// The OAuth client: compile-time values if the build had both, else the `.env` file (see the module header).
pub struct ClientValues {
    pub id: String,
    pub secret: String,
}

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

// ---------- stored refresh token (Credential Manager) ----------

/// The T22 format, kept so Jason's existing entry still reads.
#[derive(Serialize, Deserialize)]
struct Stored {
    refresh_token: String,
    /// When Google issued the refresh token (local time, RFC 3339).
    issued_at: String,
    scope: String,
}

fn entry_at(target: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new_with_target(target, "Driftbar", "google").map_err(|e| format!("credential manager: {}", keyring_kind(&e)))
}

fn load_stored_at(target: &str) -> Result<Option<Stored>, String> {
    match entry_at(target)?.get_password() {
        Ok(s) => serde_json::from_str(&s).map(Some).map_err(|_| "the stored Google credential is not valid JSON".into()),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("credential manager: {}", keyring_kind(&e))),
    }
}

/// Keyring errors can echo the stored value in some variants; name the kind only.
fn keyring_kind(e: &keyring::Error) -> &'static str {
    match e {
        keyring::Error::PlatformFailure(_) => "platform failure",
        keyring::Error::NoStorageAccess(_) => "no storage access",
        keyring::Error::NoEntry => "no entry",
        keyring::Error::BadEncoding(_) => "bad encoding",
        keyring::Error::TooLong(..) => "too long",
        keyring::Error::Invalid(..) => "invalid",
        keyring::Error::Ambiguous(_) => "ambiguous",
        _ => "error",
    }
}

/// Whether a refresh token is stored (Credential Manager read; worker thread only).
pub(crate) fn has_token() -> bool {
    matches!(load_stored_at(CRED_TARGET), Ok(Some(_)))
}

// ---------- errors ----------

/// Why a Google read failed. `Auth` = the stored token is gone, revoked or expired (show "Connect Google");
/// `Network` = try again later and keep the last good data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum GoogleError {
    NoToken,
    Auth(String),
    Network(String),
}

impl std::fmt::Display for GoogleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GoogleError::NoToken => write!(f, "not connected"),
            GoogleError::Auth(e) => write!(f, "sign-in no longer valid: {e}"),
            GoogleError::Network(e) => write!(f, "network: {e}"),
        }
    }
}

/// A reqwest error, URL stripped (it may hold a calendar id or a feed's secret path).
pub(crate) fn net_err(ctx: &'static str) -> impl Fn(reqwest::Error) -> String {
    move |e| format!("{ctx}: {}", e.without_url())
}

/// Google's JSON error code (`{"error": "invalid_grant", ...}` or `{"error": {"status": "UNAUTHENTICATED"}}`).
fn google_error_code(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    match &v["error"] {
        Value::String(s) => Some(s.clone()),
        Value::Object(o) => o.get("status").and_then(Value::as_str).map(str::to_string),
        _ => None,
    }
}

/// How a token-endpoint failure is classified: `invalid_grant` (expired, revoked) and a client problem are `Auth`;
/// everything else (5xx, rate limits) is transient.
fn classify_token_failure(status: u16, body: &str) -> GoogleError {
    let code = google_error_code(body).unwrap_or_default();
    match (status, code.as_str()) {
        (400 | 401, "invalid_grant" | "invalid_client" | "unauthorized_client") => GoogleError::Auth(code),
        _ => GoogleError::Network(format!("token endpoint HTTP {status} {code}").trim_end().to_string()),
    }
}

// ---------- HTTP ----------

pub(crate) fn http() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder().timeout(Duration::from_secs(20)).build().expect("http client")
}

#[derive(Deserialize)]
struct TokenResp {
    access_token: String,
    expires_in: Option<u64>,
    refresh_token: Option<String>,
    scope: Option<String>,
}

fn token_post(form: &[(&str, &str)]) -> Result<TokenResp, GoogleError> {
    let resp = http().post(TOKEN_URL).form(form).send().map_err(|e| GoogleError::Network(net_err("token request")(e)))?;
    let status = resp.status();
    let body = resp.text().map_err(|e| GoogleError::Network(net_err("token response")(e)))?;
    if !status.is_success() {
        return Err(classify_token_failure(status.as_u16(), &body));
    }
    serde_json::from_str(&body).map_err(|_| GoogleError::Network("token endpoint: unexpected body".into()))
}

/// A valid access token: the cached one, or a fresh one from the stored refresh token.
pub(crate) fn access_token() -> Result<String, GoogleError> {
    {
        let a = ACCESS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((tok, until)) = a.as_ref()
            && Instant::now() + Duration::from_secs(60) < *until
        {
            return Ok(tok.clone());
        }
    }
    let st = load_stored_at(CRED_TARGET).map_err(GoogleError::Network)?.ok_or(GoogleError::NoToken)?;
    let c = client_values().map_err(GoogleError::Auth)?;
    let t = token_post(&[("client_id", &c.id), ("client_secret", &c.secret), ("refresh_token", &st.refresh_token), ("grant_type", "refresh_token")])?;
    let until = Instant::now() + Duration::from_secs(t.expires_in.unwrap_or(3600));
    *ACCESS.lock().unwrap_or_else(|e| e.into_inner()) = Some((t.access_token.clone(), until));
    Ok(t.access_token)
}

/// Forget the access token (after a 401) so the next call refreshes it.
fn drop_access_token() {
    *ACCESS.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// `base` + path segments (each percent-encoded) + query. `pop_if_empty` drops the base's trailing slash (T22's fix).
fn api_url(base: &str, segments: &[&str], query: &[(&str, &str)]) -> reqwest::Url {
    let mut u = reqwest::Url::parse(base).expect("static base url");
    u.path_segments_mut().expect("http url").pop_if_empty().extend(segments);
    if !query.is_empty() {
        u.query_pairs_mut().extend_pairs(query);
    }
    u
}

/// GET JSON with the access token. A 401 refreshes the token once and retries.
fn get_json(url: reqwest::Url) -> Result<Value, GoogleError> {
    for attempt in 0..2 {
        let token = access_token()?;
        let resp = http().get(url.clone()).bearer_auth(&token).send().map_err(|e| GoogleError::Network(net_err("GET")(e)))?;
        let status = resp.status();
        if status.as_u16() == 401 && attempt == 0 {
            drop_access_token();
            continue;
        }
        let body = resp.text().map_err(|e| GoogleError::Network(net_err("GET body")(e)))?;
        if !status.is_success() {
            let code = google_error_code(&body).unwrap_or_default();
            return Err(if status.as_u16() == 401 { GoogleError::Auth(code) } else { GoogleError::Network(format!("GET {}: HTTP {} {code}", api_name(&url), status.as_u16())) });
        }
        return serde_json::from_str(&body).map_err(|_| GoogleError::Network(format!("GET {}: not JSON", api_name(&url))));
    }
    Err(GoogleError::Auth("401 after a fresh token".into()))
}

/// Which API a URL is, for errors (no ids).
fn api_name(url: &reqwest::Url) -> &'static str {
    let p = url.path();
    if p.ends_with("/calendarList") {
        "calendarList"
    } else if p.ends_with("/events") {
        "events"
    } else if p.ends_with("/lists") {
        "tasklists"
    } else if p.ends_with("/tasks") {
        "tasks"
    } else {
        "api"
    }
}

/// Every page of a list endpoint.
fn get_all(base: &str, segments: &[&str], query: &[(&str, &str)]) -> Result<Vec<Value>, GoogleError> {
    let mut items = Vec::new();
    let mut page: Option<String> = None;
    for _ in 0..50 {
        let mut q: Vec<(&str, &str)> = query.to_vec();
        if let Some(p) = &page {
            q.push(("pageToken", p));
        }
        let v = get_json(api_url(base, segments, &q))?;
        if let Some(arr) = v["items"].as_array() {
            items.extend(arr.iter().cloned());
        }
        match v["nextPageToken"].as_str() {
            Some(p) => page = Some(p.to_string()),
            None => return Ok(items),
        }
    }
    Ok(items)
}

// ---------- Calendar ----------

/// One calendar to read: id and display name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CalendarRef {
    pub id: String,
    pub name: String,
}

/// Which calendars count (DECISIONS #43): the ones ticked in Google Calendar (`selected`), or exactly the config ids.
pub(crate) fn pick_calendars(list: &[Value], which: &Calendars) -> Vec<CalendarRef> {
    list.iter()
        .filter_map(|c| {
            let id = c["id"].as_str()?;
            let keep = match which {
                Calendars::Visible => c["selected"].as_bool().unwrap_or(false),
                Calendars::Ids(ids) => ids.iter().any(|x| x == id),
            };
            let name = c["summaryOverride"].as_str().or(c["summary"].as_str()).unwrap_or("Calendar");
            keep.then(|| CalendarRef { id: id.to_string(), name: name.to_string() })
        })
        .collect()
}

/// One `events.list` item as a [`RawEvent`] (glance filters all-day, cancelled and declined).
pub(crate) fn parse_event(e: &Value, calendar: &str) -> Option<RawEvent> {
    let cancelled = e["status"] == "cancelled";
    let declined = e["attendees"].as_array().is_some_and(|a| a.iter().any(|x| x["self"] == true && x["responseStatus"] == "declined"));
    let (start, end, all_day) = match (e["start"]["dateTime"].as_str(), e["end"]["dateTime"].as_str()) {
        (Some(s), Some(en)) => (DateTime::parse_from_rfc3339(s).ok()?.with_timezone(&Local), DateTime::parse_from_rfc3339(en).ok()?.with_timezone(&Local), false),
        _ => {
            // All-day: `date` only. Kept (flagged) so the merge can count and skip it.
            let d = NaiveDate::parse_from_str(e["start"]["date"].as_str()?, "%Y-%m-%d").ok()?;
            let t = d.and_hms_opt(0, 0, 0)?.and_local_timezone(Local).earliest()?;
            (t, t + chrono::Duration::days(1), true)
        }
    };
    Some(RawEvent {
        id: e["id"].as_str().unwrap_or_default().to_string(),
        uid: e["iCalUID"].as_str().unwrap_or_default().to_string(),
        title: e["summary"].as_str().unwrap_or("(no title)").to_string(),
        calendar: calendar.to_string(),
        html_link: e["htmlLink"].as_str().unwrap_or_default().to_string(),
        start,
        end,
        all_day,
        cancelled,
        declined,
    })
}

/// The timed and untimed events of the picked calendars from `now` to `now + 7 days` (recurring ones expanded by
/// Google: `singleEvents=true`). Also returns how many calendars were read.
pub(crate) fn fetch_events(which: &Calendars, now: DateTime<Local>) -> Result<(Vec<RawEvent>, usize), GoogleError> {
    let list = get_all(CAL_API, &["users", "me", "calendarList"], &[("maxResults", "250")])?;
    let cals = pick_calendars(&list, which);
    let min = now.to_rfc3339();
    let max = (now + chrono::Duration::days(7)).to_rfc3339();
    let mut out = Vec::new();
    for c in &cals {
        let items = get_all(CAL_API, &["calendars", &c.id, "events"], &[("timeMin", &min), ("timeMax", &max), ("singleEvents", "true"), ("orderBy", "startTime"), ("maxResults", "250")])?;
        out.extend(items.iter().filter_map(|e| parse_event(e, &c.name)));
    }
    Ok((out, cals.len()))
}

// ---------- Tasks ----------

/// One open Google task, before the format is parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RawTask {
    pub id: String,
    pub title: String,
    pub notes: String,
    /// Google Tasks' `due` is a date only (midnight UTC in RFC 3339): the `YYYY-MM-DD` part, read as a local date.
    pub due: Option<NaiveDate>,
    pub list: String,
}

/// One `tasks.list` item, or None when it's completed, deleted or hidden.
pub(crate) fn parse_task(t: &Value, list: &str) -> Option<RawTask> {
    if t["status"] == "completed" || t["deleted"] == true || t["hidden"] == true {
        return None;
    }
    Some(RawTask {
        id: t["id"].as_str()?.to_string(),
        title: t["title"].as_str().unwrap_or("(no title)").to_string(),
        notes: t["notes"].as_str().unwrap_or_default().to_string(),
        due: t["due"].as_str().and_then(|d| NaiveDate::parse_from_str(d.get(..10)?, "%Y-%m-%d").ok()),
        list: list.to_string(),
    })
}

/// Every open task from every list. Fails as a whole if any list fails, so a partial read never clears the override.
pub(crate) fn fetch_tasks() -> Result<(Vec<RawTask>, usize), GoogleError> {
    let lists = get_all(TASKS_API, &["users", "@me", "lists"], &[("maxResults", "100")])?;
    let mut out = Vec::new();
    for l in &lists {
        let Some(id) = l["id"].as_str() else { continue };
        let name = l["title"].as_str().unwrap_or("Tasks");
        let items = get_all(TASKS_API, &["lists", id, "tasks"], &[("showCompleted", "false"), ("showHidden", "false"), ("maxResults", "100")])?;
        out.extend(items.iter().filter_map(|t| parse_task(t, name)));
    }
    Ok((out, lists.len()))
}

// ---------- OAuth: loopback + PKCE (ported from the T22 probe) ----------

fn random_b64(n: usize) -> String {
    let mut buf = vec![0u8; n];
    getrandom::fill(&mut buf).expect("os rng");
    URL_SAFE_NO_PAD.encode(buf)
}

fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn auth_url(client_id: &str, redirect: &str, verifier: &str, state: &str) -> reqwest::Url {
    let mut url = reqwest::Url::parse(AUTH_URL).expect("static auth url");
    url.query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirect)
        .append_pair("response_type", "code")
        .append_pair("scope", SCOPES)
        .append_pair("access_type", "offline")
        .append_pair("prompt", "consent") // always get a refresh token, even on a second sign-in
        .append_pair("code_challenge", &pkce_challenge(verifier))
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", state);
    url
}

/// The scopes the consent screen left out (granular consent lets Jason untick a box and still "succeed").
fn missing_scopes(granted: &str) -> Vec<&'static str> {
    ["calendar.readonly", "tasks.readonly"].into_iter().filter(|s| !granted.split_whitespace().any(|g| g.ends_with(&format!("/{s}")))).collect()
}

/// What the loopback request carried: the code, Google's error, or nothing (a favicon or stray request).
#[derive(Debug, PartialEq, Eq)]
enum Redirect {
    Code(String),
    Error(String),
    StateMismatch,
    Other,
}

fn parse_redirect(request_line: &str, state: &str) -> Redirect {
    let path = request_line.split_whitespace().nth(1).unwrap_or("/");
    let Ok(parsed) = reqwest::Url::parse(&format!("http://127.0.0.1{path}")) else { return Redirect::Other };
    let q: std::collections::HashMap<_, _> = parsed.query_pairs().into_owned().collect();
    if let Some(e) = q.get("error") {
        Redirect::Error(e.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(40).collect())
    } else if let Some(code) = q.get("code") {
        if q.get("state").map(String::as_str) == Some(state) { Redirect::Code(code.clone()) } else { Redirect::StateMismatch }
    } else {
        Redirect::Other
    }
}

fn signin(app: &AppHandle, c: &ClientValues) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("signin: bind loopback: {}", e.kind()))?;
    let port = listener.local_addr().map_err(|e| format!("signin: loopback addr: {}", e.kind()))?.port();
    let redirect = format!("http://127.0.0.1:{port}");
    let verifier = random_b64(48); // 64 chars, within PKCE's 43..128
    let state = random_b64(24);
    let url = auth_url(&c.id, &redirect, &verifier, &state);
    crate::config::log(&format!("google: sign-in: listening on 127.0.0.1:{port}, opening the browser (URL not logged)"));
    app.opener().open_url(url.as_str(), None::<&str>).map_err(|_| "signin: couldn't open the browser".to_string())?;

    listener.set_nonblocking(true).map_err(|e| format!("signin: listener: {}", e.kind()))?;
    let deadline = Instant::now() + SIGNIN_WAIT;
    let code = loop {
        if Instant::now() > deadline {
            return Err("signin: timed out waiting for the browser (30 min)".into());
        }
        let (mut sock, _) = match listener.accept() {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(250));
                continue;
            }
            Err(e) => return Err(format!("signin: accept: {}", e.kind())),
        };
        sock.set_nonblocking(false).ok();
        sock.set_read_timeout(Some(Duration::from_secs(5))).ok();
        let mut buf = [0u8; 8192];
        let n = sock.read(&mut buf).unwrap_or(0);
        let req = String::from_utf8_lossy(&buf[..n]);
        let r = parse_redirect(req.lines().next().unwrap_or(""), &state);
        let reply = match &r {
            Redirect::Code(_) => "Driftbar is signed in to Google. You can close this tab.",
            Redirect::Error(_) => "Driftbar: sign-in was not completed. You can close this tab.",
            Redirect::StateMismatch => "Driftbar: state mismatch. Sign-in rejected.",
            Redirect::Other => "",
        };
        let body = format!("<!doctype html><meta charset=utf-8><title>Driftbar</title><p style=\"font:16px system-ui\">{reply}</p>");
        let status = if r == Redirect::Other { "404 Not Found" } else { "200 OK" };
        let _ = write!(sock, "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        match r {
            Redirect::Code(code) => break code,
            Redirect::Error(e) => return Err(format!("signin: Google returned error={e}")),
            Redirect::StateMismatch => return Err("signin: state mismatch".into()),
            Redirect::Other => continue,
        }
    };

    let t = token_post(&[("client_id", &c.id), ("client_secret", &c.secret), ("code", &code), ("code_verifier", &verifier), ("redirect_uri", &redirect), ("grant_type", "authorization_code")]).map_err(|e| format!("signin: {e}"))?;
    let Some(refresh) = t.refresh_token else {
        return Err("signin: Google returned no refresh token (access_type=offline was sent)".into());
    };
    let granted = t.scope.clone().unwrap_or_default();
    let missing = missing_scopes(&granted);
    if !missing.is_empty() {
        let _ = revoke(&refresh);
        return Err(format!("signin: consent did not grant {} (tick every box on Google's screen). Nothing stored.", missing.join(", ")));
    }
    let stored = Stored { refresh_token: refresh, issued_at: Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false), scope: granted };
    let json = serde_json::to_string(&stored).map_err(|_| "signin: can't encode the credential".to_string())?;
    entry_at(CRED_TARGET)?.set_password(&json).map_err(|e| format!("signin: save to credential manager: {}", keyring_kind(&e)))?;
    let until = Instant::now() + Duration::from_secs(t.expires_in.unwrap_or(3600));
    *ACCESS.lock().unwrap_or_else(|e| e.into_inner()) = Some((t.access_token, until));
    crate::config::log(&format!("google: signed in, refresh token stored in Credential Manager \"{CRED_TARGET}\" (issued {})", stored.issued_at));
    Ok(())
}

// Async + spawn_blocking: off the main thread, so a slow connect or revoke never freezes the dock. `google_connect`
// returns at once and signs in on its own thread (the browser round trip can take 30 min); the result is a `glance`
// event, and a failure is logged.
#[tauri::command]
async fn google_connect(app: AppHandle) -> Result<(), String> {
    if SIGNING_IN.load(Ordering::SeqCst) {
        return Err("a Google sign-in is already waiting for the browser".into());
    }
    std::thread::spawn(move || match connect(&app) {
        Ok(()) => crate::config::log("google_connect: ok"),
        Err(e) => crate::config::log(&format!("ERROR google_connect: {e}")),
    });
    Ok(())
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
    use serde_json::json;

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
    fn pkce_s256_is_unpadded_base64url_sha256() {
        // Expected value from Python: urlsafe_b64encode(sha256(v)).rstrip("=") (T22).
        assert_eq!(pkce_challenge("driftbar-pkce-test-verifier-0123456789abcdefghij"), "jcgb724_mzpVExZmoaaCOybhHuo99S7xrzsmlJLEBi8");
        assert_eq!(random_b64(48).len(), 64);
        assert_ne!(random_b64(24), random_b64(24));
    }

    #[test]
    fn auth_url_asks_offline_pkce_and_the_two_read_only_scopes() {
        let u = auth_url("cid", "http://127.0.0.1:5000", "verifier", "st");
        let q: std::collections::HashMap<_, _> = u.query_pairs().into_owned().collect();
        assert_eq!(u.host_str(), Some("accounts.google.com"));
        assert_eq!(q["access_type"], "offline");
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["code_challenge"], pkce_challenge("verifier"));
        assert_eq!(q["redirect_uri"], "http://127.0.0.1:5000");
        assert_eq!(q["scope"], SCOPES);
        assert!(!SCOPES.contains("calendar ") && SCOPES.split(' ').all(|s| s.ends_with(".readonly")));
    }

    #[test]
    fn scope_check_needs_both_boxes() {
        assert!(missing_scopes("https://www.googleapis.com/auth/calendar.readonly https://www.googleapis.com/auth/tasks.readonly").is_empty());
        assert_eq!(missing_scopes("https://www.googleapis.com/auth/calendar.readonly"), vec!["tasks.readonly"]);
        assert_eq!(missing_scopes(""), vec!["calendar.readonly", "tasks.readonly"]);
    }

    #[test]
    fn redirect_parsing_checks_state() {
        assert_eq!(parse_redirect("GET /?state=s1&code=abc HTTP/1.1", "s1"), Redirect::Code("abc".into()));
        assert_eq!(parse_redirect("GET /?state=bad&code=abc HTTP/1.1", "s1"), Redirect::StateMismatch);
        assert_eq!(parse_redirect("GET /?error=access_denied&state=s1 HTTP/1.1", "s1"), Redirect::Error("access_denied".into()));
        assert_eq!(parse_redirect("GET /favicon.ico HTTP/1.1", "s1"), Redirect::Other);
    }

    #[test]
    fn api_urls_encode_ids_and_drop_the_trailing_slash() {
        let u = api_url(CAL_API, &["calendars", "a#b@group.calendar.google.com", "events"], &[("singleEvents", "true")]);
        assert_eq!(u.as_str(), "https://www.googleapis.com/calendar/v3/calendars/a%23b@group.calendar.google.com/events?singleEvents=true");
        assert_eq!(api_url(TASKS_API, &["users", "@me", "lists"], &[]).as_str(), "https://tasks.googleapis.com/tasks/v1/users/@me/lists");
        assert_eq!(api_name(&u), "events");
    }

    #[test]
    fn token_failures_split_into_auth_and_transient() {
        assert_eq!(classify_token_failure(400, r#"{"error":"invalid_grant","error_description":"Token has been expired or revoked."}"#), GoogleError::Auth("invalid_grant".into()));
        assert!(matches!(classify_token_failure(500, "oops"), GoogleError::Network(_)));
        assert!(matches!(classify_token_failure(429, r#"{"error":"rate_limit"}"#), GoogleError::Network(_)));
        assert_eq!(google_error_code(r#"{"error":{"code":401,"status":"UNAUTHENTICATED"}}"#).as_deref(), Some("UNAUTHENTICATED"));
    }

    #[test]
    fn visible_calendars_are_the_selected_ones_and_ids_pick_exactly() {
        let list = vec![
            json!({"id": "me@x", "summary": "Me", "selected": true}),
            json!({"id": "fam@x", "summary": "Family", "selected": false}),
            json!({"id": "cls@x", "summary": "Classes", "summaryOverride": "School", "selected": true}),
        ];
        let v = pick_calendars(&list, &Calendars::Visible);
        assert_eq!(v.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["me@x", "cls@x"]);
        assert_eq!(v[1].name, "School");
        let ids = pick_calendars(&list, &Calendars::Ids(vec!["fam@x".into()]));
        assert_eq!(ids.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["fam@x"]);
    }

    #[test]
    fn google_events_flag_all_day_cancelled_and_declined() {
        let timed = json!({"id": "e1", "iCalUID": "u1", "summary": "Lecture", "htmlLink": "https://calendar.google.com/x",
            "start": {"dateTime": "2026-11-20T09:00:00-08:00"}, "end": {"dateTime": "2026-11-20T10:20:00-08:00"}});
        let e = parse_event(&timed, "Classes").unwrap();
        assert_eq!((e.uid.as_str(), e.calendar.as_str(), e.all_day, e.cancelled, e.declined), ("u1", "Classes", false, false, false));
        assert_eq!((e.end - e.start).num_minutes(), 80);
        let all_day = json!({"id": "e2", "start": {"date": "2026-11-20"}, "end": {"date": "2026-11-21"}});
        assert!(parse_event(&all_day, "c").unwrap().all_day);
        let cancelled = json!({"id": "e3", "status": "cancelled", "start": {"dateTime": "2026-11-20T09:00:00Z"}, "end": {"dateTime": "2026-11-20T10:00:00Z"}});
        assert!(parse_event(&cancelled, "c").unwrap().cancelled);
        let declined = json!({"id": "e4", "start": {"dateTime": "2026-11-20T09:00:00Z"}, "end": {"dateTime": "2026-11-20T10:00:00Z"},
            "attendees": [{"email": "a@x", "responseStatus": "accepted"}, {"self": true, "responseStatus": "declined"}]});
        assert!(parse_event(&declined, "c").unwrap().declined);
    }

    #[test]
    fn tasks_keep_open_ones_with_the_due_date_only() {
        let t = json!({"id": "t1", "title": "Pset", "notes": "driftbar: imp 4", "due": "2026-11-20T00:00:00.000Z", "status": "needsAction"});
        let r = parse_task(&t, "School").unwrap();
        assert_eq!(r.due, NaiveDate::from_ymd_opt(2026, 11, 20));
        assert_eq!((r.list.as_str(), r.notes.as_str()), ("School", "driftbar: imp 4"));
        assert!(parse_task(&json!({"id": "t2", "status": "completed"}), "x").is_none());
        assert!(parse_task(&json!({"id": "t3", "deleted": true}), "x").is_none());
        assert_eq!(parse_task(&json!({"id": "t4"}), "x").unwrap().due, None);
    }

    /// Disconnect on a throwaway target (never the real one): the dummy token reaches Google's revoke endpoint, which
    /// answers `invalid_token`, and the entry is gone. Network, so ignored by default:
    /// `cargo test --lib google::tests::disconnect_on_a_throwaway_target -- --ignored`.
    #[test]
    #[ignore]
    fn disconnect_on_a_throwaway_target() {
        let target = "Driftbar/google-T24-test";
        assert_ne!(target, CRED_TARGET);
        let st = Stored { refresh_token: "dummy-not-a-token".into(), issued_at: Local::now().to_rfc3339(), scope: String::new() };
        entry_at(target).unwrap().set_password(&serde_json::to_string(&st).unwrap()).unwrap();
        assert!(load_stored_at(target).unwrap().is_some());
        disconnect_at(target).unwrap();
        assert!(load_stored_at(target).unwrap().is_none());
        disconnect_at(target).unwrap(); // nothing stored: still fine
    }
}
