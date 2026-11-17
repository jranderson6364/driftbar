//! Now playing (SPEC #10, DECISIONS #3). **Owned by T05.**
//!
//! Commands (prefix `media_`, routed by lib.rs):
//! - `media_get() -> Media | null` (null = no session, or the session is stopped/closed; the widget hides)
//! - `media_play_pause()`, `media_next()`, `media_prev()`
//!
//! Events (to the `dock` window): `media-changed` with payload `Media | null`, emitted only on a change.
//!
//! Event-driven: one worker thread (COM MTA) owns the GlobalSystemMediaTransportControlsSessionManager. The
//! WinRT handlers (current session / sessions changed, media properties, playback info) only send a message;
//! the worker coalesces a burst for `COALESCE`, re-subscribes on a session change (removing the old
//! session's tokens), and re-reads. Album art is read once per track (title + artist) and sent as a data URL.
//! Timeline events are deliberately not subscribed (they tick constantly; < 1% CPU idle).

use serde::Serialize;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;
use tauri::ipc::Invoke;
use tauri::{AppHandle, Wry};

pub const EVENT_CHANGED: &str = "media-changed";

/// Spotify sends several MediaPropertiesChanged in a row on a track change (the first sometimes stale).
/// 120 ms of quiet keeps the track change well inside the 1 s budget.
const COALESCE: Duration = Duration::from_millis(120);
/// Album art larger than this is skipped (the widget shows the placeholder): it travels over IPC as base64.
/// Spotify's thumbnails are ~300 px JPEGs of a few tens of KB; there's no WinRT imaging feature in the
/// manifest to downscale bigger ones.
const MAX_ART_BYTES: u64 = 256 * 1024;
/// Every wait on another process (the media app answering a WinRT call) gives up after this, so a hung
/// Spotify or Chrome can't freeze the worker or hold a blocking-pool thread.
const CALL_TIMEOUT: Duration = Duration::from_secs(2);

/// The worker's view of the session (SPEC data model plus `art_id`). It goes over IPC as a [`Wire`].
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Media {
    pub title: String,
    pub artist: String,
    pub art_url: Option<String>,
    /// Changes exactly when `art_url` changes (0 = never had art).
    pub art_id: u64,
    /// "playing" or "paused".
    pub status: String,
    pub can_next: bool,
    pub can_prev: bool,
}

/// IPC shape: `{ title, artist, artId, artUrl?, status, canNext, canPrev }`. `artUrl` (a string, or null for
/// no art) is present only when the receiver doesn't have `artId` yet, so a play/pause event doesn't resend
/// a base64 image. The front end keeps the art it has while `artId` is unchanged.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Wire {
    pub title: String,
    pub artist: String,
    pub art_id: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub art_url: Option<Option<String>>,
    pub status: String,
    pub can_next: bool,
    pub can_prev: bool,
}

/// `sent_art_id` = the art the receiver already has (None = nothing yet, e.g. `media_get`).
pub fn wire(m: &Media, sent_art_id: Option<u64>) -> Wire {
    Wire {
        title: m.title.clone(),
        artist: m.artist.clone(),
        art_id: m.art_id,
        art_url: if sent_art_id == Some(m.art_id) { None } else { Some(m.art_url.clone()) },
        status: m.status.clone(),
        can_next: m.can_next,
        can_prev: m.can_prev,
    }
}

// ---------- pure mapping (unit-tested) ----------

/// GSMTC `PlaybackStatus` values: Closed 0, Opened 1, Changing 2, Stopped 3, Playing 4, Paused 5.
/// Returns None when the widget should hide. `Changing` (between tracks) keeps the previous state so the
/// play/pause glyph doesn't flicker.
pub fn status_name(code: i32, previous: Option<&str>) -> Option<&'static str> {
    match code {
        4 => Some("playing"),
        5 | 1 => Some("paused"),
        2 => Some(if previous == Some("playing") { "playing" } else { "paused" }),
        _ => None, // 0 Closed, 3 Stopped, unknown
    }
}

/// The raw session read, before mapping.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Raw {
    pub status_code: i32,
    pub title: String,
    pub artist: String,
    pub art_url: Option<String>,
    pub art_id: u64,
    pub can_next: bool,
    pub can_prev: bool,
}

/// Session → view model. None hides the widget: no session, stopped/closed, or nothing to show.
pub fn media_from(raw: Option<&Raw>, previous: Option<&Media>) -> Option<Media> {
    let raw = raw?;
    let status = status_name(raw.status_code, previous.map(|m| m.status.as_str()))?;
    let title = raw.title.trim();
    let artist = raw.artist.trim();
    if title.is_empty() && artist.is_empty() {
        return None;
    }
    Some(Media {
        title: title.to_string(),
        artist: artist.to_string(),
        art_url: raw.art_url.clone(),
        art_id: raw.art_id,
        status: status.to_string(),
        can_next: raw.can_next,
        can_prev: raw.can_prev,
    })
}

/// The image type from its magic bytes (the thumbnail stream's ContentType is often empty), else the
/// stream's own type, else PNG.
pub fn image_mime(bytes: &[u8], content_type: &str) -> String {
    let sniffed = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF8") {
        Some("image/gif")
    } else if bytes.starts_with(b"BM") {
        Some("image/bmp")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    };
    match sniffed {
        Some(m) => m.to_string(),
        None if content_type.starts_with("image/") => content_type.to_string(),
        None => "image/png".to_string(),
    }
}

/// Standard base64 (RFC 4648, with padding). No crate for it is in the manifest, and it's a few lines.
pub fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

pub fn data_url(bytes: &[u8], content_type: &str) -> String {
    format!("data:{};base64,{}", image_mime(bytes, content_type), base64(bytes))
}

// ---------- shared state ----------

#[derive(Debug, Clone, Copy)]
enum Msg {
    /// The current session (or the session list) changed: re-subscribe and re-read everything.
    Session,
    Props,
    Playback,
}

#[derive(Debug, Clone, Copy, Default)]
struct Dirty {
    session: bool,
    props: bool,
    playback: bool,
}

#[derive(Debug, Clone, Copy)]
pub enum Control {
    PlayPause,
    Next,
    Prev,
}

static TX: OnceLock<Mutex<Sender<Msg>>> = OnceLock::new();
static APP: OnceLock<AppHandle> = OnceLock::new();
/// Outer None = the worker hasn't finished its first read yet.
static CACHE: Mutex<Option<Option<Media>>> = Mutex::new(None);
static FIRST: Condvar = Condvar::new();

fn notify(msg: Msg) {
    if let Some(tx) = TX.get() {
        let _ = tx.lock().unwrap_or_else(|p| p.into_inner()).send(msg);
    }
}

fn cache_lock() -> std::sync::MutexGuard<'static, Option<Option<Media>>> {
    CACHE.lock().unwrap_or_else(|p| p.into_inner())
}

fn publish(next: Option<Media>) -> bool {
    let mut cache = cache_lock();
    let changed = cache.as_ref() != Some(&next);
    let first = cache.is_none();
    *cache = Some(next);
    if first {
        FIRST.notify_all();
    }
    changed
}

fn collect(rx: &Receiver<Msg>, first: Msg) -> Dirty {
    let mut d = Dirty::default();
    let mark = |m: Msg, d: &mut Dirty| match m {
        Msg::Session => {
            d.session = true;
            d.props = true;
            d.playback = true;
        }
        Msg::Props => d.props = true,
        Msg::Playback => d.playback = true,
    };
    mark(first, &mut d);
    let deadline = std::time::Instant::now() + COALESCE;
    while let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(m) => mark(m, &mut d),
            Err(_) => break,
        }
    }
    d
}

pub fn init(app: &AppHandle) {
    let _ = APP.set(app.clone());
    let (tx, rx) = channel();
    if TX.set(Mutex::new(tx)).is_err() {
        return;
    }
    let spawned = std::thread::Builder::new().name("media".into()).spawn(move || os::run(rx));
    if let Err(e) = spawned {
        crate::config::log(&format!("media: worker thread failed to start: {e}"));
        publish(None);
    }
}

#[tauri::command]
async fn media_get() -> Option<Wire> {
    let cache = cache_lock();
    let (cache, _) = FIRST
        .wait_timeout_while(cache, Duration::from_secs(1), |c| c.is_none())
        .unwrap_or_else(|p| p.into_inner());
    cache.clone().flatten().map(|m| wire(&m, None))
}

async fn control(c: Control) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || os::control(c)).await.map_err(|e| format!("{c:?}: {e}"))?
}

#[tauri::command]
async fn media_play_pause() -> Result<(), String> {
    control(Control::PlayPause).await
}

#[tauri::command]
async fn media_next() -> Result<(), String> {
    control(Control::Next).await
}

#[tauri::command]
async fn media_prev() -> Result<(), String> {
    control(Control::Prev).await
}

pub fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![media_get, media_play_pause, media_next, media_prev]
}

// ---------- Windows ----------

mod os {
    use super::{CALL_TIMEOUT, Control, MAX_ART_BYTES, Msg, Raw, collect, data_url, media_from, notify, publish, wire};
    use std::sync::{Mutex, OnceLock};
    use tauri::Emitter;
    use win32::Foundation::TypedEventHandler;
    use win32::Media::Control::{GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager};
    use win32::Storage::Streams::{DataReader, IRandomAccessStreamReference};
    use win32::Win32::Foundation::E_ABORT;
    use win32::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    use win32::core::{Interface, Result, RuntimeType};
    use windows_future::{AsyncOperationCompletedHandler, IAsyncOperation};

    /// `.join()` with a deadline: waits up to `CALL_TIMEOUT` for the other process to answer, then cancels
    /// the operation and returns an error (logged by the caller). The completion handler only signals.
    fn wait<T: RuntimeType + 'static>(op: IAsyncOperation<T>, what: &str) -> Result<T> {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        op.SetCompleted(&AsyncOperationCompletedHandler::new(move |_, _| {
            let _ = tx.send(());
            Ok(())
        }))?;
        match rx.recv_timeout(CALL_TIMEOUT) {
            Ok(()) => op.GetResults(),
            Err(_) => {
                let _ = op.Cancel();
                Err(win32::core::Error::new(E_ABORT, format!("{what}: no answer within {CALL_TIMEOUT:?}")))
            }
        }
    }

    /// Which thumbnail the current art came from, and the art id counter.
    #[derive(Default)]
    struct Art {
        thumb: Option<IRandomAccessStreamReference>,
        next_id: u64,
    }

    fn log(line: &str) {
        crate::config::log(&format!("media: {line}"));
    }

    /// The session the controls act on (the same one the widget shows).
    static CURRENT: OnceLock<Mutex<Option<Session>>> = OnceLock::new();

    fn current() -> std::sync::MutexGuard<'static, Option<Session>> {
        CURRENT.get_or_init(|| Mutex::new(None)).lock().unwrap_or_else(|p| p.into_inner())
    }

    struct Subscribed {
        session: Session,
        props_token: i64,
        playback_token: i64,
    }

    fn subscribe(session: Session) -> Result<Subscribed> {
        let props_token = session.MediaPropertiesChanged(&TypedEventHandler::new(|_, _| {
            notify(Msg::Props);
            Ok(())
        }))?;
        let playback_token = session.PlaybackInfoChanged(&TypedEventHandler::new(|_, _| {
            notify(Msg::Playback);
            Ok(())
        }))?;
        Ok(Subscribed { session, props_token, playback_token })
    }

    fn unsubscribe(s: Subscribed) {
        let _ = s.session.RemoveMediaPropertiesChanged(s.props_token);
        let _ = s.session.RemovePlaybackInfoChanged(s.playback_token);
    }

    /// Title and artist, plus the art when the track or its thumbnail reference changed (Spotify can send the
    /// thumbnail after the title, for the same track). A new art id only when the image itself differs.
    fn read_props(session: &Session, raw: &mut Raw, art: &mut Art) -> Result<()> {
        let props = wait(session.TryGetMediaPropertiesAsync()?, "TryGetMediaPropertiesAsync")?;
        let title = props.Title()?.to_string_lossy();
        let artist = props.Artist()?.to_string_lossy();
        let same_track = title == raw.title && artist == raw.artist;
        raw.title = title;
        raw.artist = artist;
        let thumb = props.Thumbnail().ok();
        if same_track && thumb == art.thumb {
            return Ok(());
        }
        let url = thumb.as_ref().and_then(|t| read_art(t).map_err(|e| log(&format!("art unreadable ({e})"))).ok().flatten());
        art.thumb = thumb;
        if url != raw.art_url {
            art.next_id += 1;
            raw.art_id = art.next_id;
            raw.art_url = url;
        }
        Ok(())
    }

    fn read_art(thumb: &IRandomAccessStreamReference) -> Result<Option<String>> {
        let stream = wait(thumb.OpenReadAsync()?, "OpenReadAsync")?;
        let size = stream.Size()?;
        if size == 0 || size > MAX_ART_BYTES {
            if size > MAX_ART_BYTES {
                log(&format!("art skipped: {size} bytes > {MAX_ART_BYTES}"));
            }
            return Ok(None);
        }
        let content_type = stream.ContentType().map(|s| s.to_string_lossy()).unwrap_or_default();
        let reader = DataReader::CreateDataReader(&stream)?;
        let loaded = wait(reader.LoadAsync(size as u32)?.cast::<IAsyncOperation<u32>>()?, "LoadAsync")?;
        let mut bytes = vec![0u8; loaded as usize];
        reader.ReadBytes(&mut bytes)?;
        Ok(Some(data_url(&bytes, &content_type)))
    }

    fn read_playback(session: &Session, raw: &mut Raw) -> Result<()> {
        let info = session.GetPlaybackInfo()?;
        raw.status_code = info.PlaybackStatus()?.0;
        let controls = info.Controls()?;
        raw.can_next = controls.IsNextEnabled()?;
        raw.can_prev = controls.IsPreviousEnabled()?;
        Ok(())
    }

    pub fn run(rx: std::sync::mpsc::Receiver<Msg>) {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let manager = match Manager::RequestAsync().and_then(|op| wait(op, "RequestAsync")) {
            Ok(m) => m,
            Err(e) => {
                log(&format!("session manager unavailable ({e}); no now playing"));
                publish(None);
                return;
            }
        };
        let current_changed = manager.CurrentSessionChanged(&TypedEventHandler::new(|_, _| {
            notify(Msg::Session);
            Ok(())
        }));
        let list_changed = manager.SessionsChanged(&TypedEventHandler::new(|_, _| {
            notify(Msg::Session);
            Ok(())
        }));
        if let Err(e) = current_changed.and(list_changed) {
            log(&format!("session events unavailable ({e})"));
        }

        let mut sub: Option<Subscribed> = None;
        let mut raw = Raw::default();
        let mut art = Art::default();
        // The art id the dock already has (None until the first emit).
        let mut sent_art: Option<u64> = None;
        let mut shown: Option<super::Media> = None;
        let mut first = true;
        let mut next = Some(Msg::Session);

        while let Some(msg) = next {
            let d = collect(&rx, msg);
            if d.session {
                let session = manager.GetCurrentSession().ok();
                let same = matches!((&sub, &session), (Some(s), Some(n)) if &s.session == n);
                if !same {
                    if let Some(old) = sub.take() {
                        unsubscribe(old);
                    }
                    // The art id counter keeps running, so a new session's art always gets a new id.
                    raw = Raw::default();
                    art.thumb = None;
                    sub = session.clone().and_then(|s| subscribe(s).map_err(|e| log(&format!("subscribe failed ({e})"))).ok());
                    *current() = session;
                }
            }
            if let Some(s) = &sub {
                if d.props
                    && let Err(e) = read_props(&s.session, &mut raw, &mut art)
                {
                    log(&format!("properties unreadable ({e})"));
                }
                if d.playback
                    && let Err(e) = read_playback(&s.session, &mut raw)
                {
                    log(&format!("playback info unreadable ({e})"));
                }
            }
            let view = media_from(sub.as_ref().map(|_| &raw), shown.as_ref());
            if first {
                log(&format!("first read: {}", if view.is_some() { "a session" } else { "no session" }));
            }
            first = false;
            shown = view.clone();
            if publish(view.clone())
                && let Some(app) = super::APP.get()
            {
                let payload = view.as_ref().map(|m| wire(m, sent_art));
                sent_art = view.as_ref().map(|m| m.art_id);
                let _ = app.emit_to("dock", super::EVENT_CHANGED, &payload);
            }
            next = rx.recv().ok();
        }
    }

    /// One read of the current session, no subscriptions (the ignored live test).
    #[cfg(test)]
    pub fn read_once() -> Option<super::Media> {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let manager = Manager::RequestAsync().and_then(|op| wait(op, "RequestAsync")).ok()?;
        let session = manager.GetCurrentSession().ok()?;
        let mut raw = Raw::default();
        let _ = read_props(&session, &mut raw, &mut Art::default());
        let _ = read_playback(&session, &mut raw);
        media_from(Some(&raw), None)
    }

    pub fn control(c: Control) -> std::result::Result<(), String> {
        let session = current().clone().ok_or("no media session")?;
        let op = match c {
            Control::PlayPause => session.TryTogglePlayPauseAsync(),
            Control::Next => session.TrySkipNextAsync(),
            Control::Prev => session.TrySkipPreviousAsync(),
        };
        let ok = op.and_then(|o| wait(o, &format!("{c:?}"))).map_err(|e| format!("{c:?}: {e}"))?;
        if ok { Ok(()) } else { Err(format!("{c:?}: the app declined")) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(code: i32) -> Raw {
        Raw { status_code: code, title: "Song".into(), artist: "Band".into(), art_url: None, art_id: 0, can_next: true, can_prev: false }
    }

    /// Live, read-only: `cargo test media::tests::live_read -- --ignored --nocapture`. Starts or stops nothing.
    #[test]
    #[ignore]
    fn live_read() {
        let t = std::time::Instant::now();
        let m = os::read_once();
        let summary = m.as_ref().map(|m| format!("status={} title_len={} artist_len={} art={} canNext={} canPrev={}", m.status, m.title.len(), m.artist.len(), m.art_url.as_ref().map(|a| a[..a.find(',').unwrap_or(0)].to_string()).unwrap_or("none".into()), m.can_next, m.can_prev));
        println!("live media in {:?}: {}", t.elapsed(), summary.unwrap_or("no session".into()));
    }

    #[test]
    fn status_codes_map_to_playing_paused_or_hidden() {
        assert_eq!(status_name(4, None), Some("playing"));
        assert_eq!(status_name(5, None), Some("paused"));
        assert_eq!(status_name(1, None), Some("paused"));
        assert_eq!(status_name(0, None), None, "closed hides");
        assert_eq!(status_name(3, Some("playing")), None, "stopped hides");
        assert_eq!(status_name(99, None), None);
    }

    #[test]
    fn changing_keeps_the_previous_state() {
        assert_eq!(status_name(2, Some("playing")), Some("playing"));
        assert_eq!(status_name(2, Some("paused")), Some("paused"));
        assert_eq!(status_name(2, None), Some("paused"));
    }

    #[test]
    fn media_view_model() {
        assert_eq!(media_from(None, None), None, "no session hides");
        let m = media_from(Some(&raw(4)), None).unwrap();
        assert_eq!(m, Media { title: "Song".into(), artist: "Band".into(), art_url: None, art_id: 0, status: "playing".into(), can_next: true, can_prev: false });
        assert_eq!(media_from(Some(&raw(3)), Some(&m)), None, "stopped hides");
        let between = media_from(Some(&raw(2)), Some(&m)).unwrap();
        assert_eq!(between.status, "playing");
    }

    #[test]
    fn blank_metadata_hides_and_whitespace_is_trimmed() {
        let mut r = raw(4);
        r.title = "  ".into();
        r.artist = String::new();
        assert_eq!(media_from(Some(&r), None), None);
        r.title = " Only title ".into();
        assert_eq!(media_from(Some(&r), None).unwrap().title, "Only title");
    }

    #[test]
    fn base64_matches_rfc4648_vectors() {
        for (input, out) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64(input.as_bytes()), out);
        }
        assert_eq!(base64(&[0xFF, 0xFE, 0xFD]), "//79");
    }

    #[test]
    fn art_type_is_sniffed_from_bytes() {
        assert_eq!(image_mime(&[0x89, b'P', b'N', b'G', 13, 10], ""), "image/png");
        assert_eq!(image_mime(&[0xFF, 0xD8, 0xFF, 0xE0], "image/png"), "image/jpeg", "bytes win over a wrong type");
        assert_eq!(image_mime(b"RIFF\0\0\0\0WEBPVP8 ", ""), "image/webp");
        assert_eq!(image_mime(b"????", "image/avif"), "image/avif");
        assert_eq!(image_mime(b"????", "application/octet-stream"), "image/png");
        assert_eq!(data_url(&[0xFF, 0xD8, 0xFF], ""), "data:image/jpeg;base64,/9j/");
    }

    #[test]
    fn a_track_change_burst_coalesces() {
        let (tx, rx) = channel();
        for m in [Msg::Props, Msg::Props, Msg::Playback] {
            tx.send(m).unwrap();
        }
        let d = collect(&rx, rx.recv().unwrap());
        assert!(d.props && d.playback && !d.session);
        let (tx, rx) = channel();
        tx.send(Msg::Session).unwrap();
        let d = collect(&rx, rx.recv().unwrap());
        assert!(d.session && d.props && d.playback, "a session change re-reads everything");
    }

    #[test]
    fn media_serializes_as_the_ipc_shape() {
        let m = media_from(Some(&raw(5)), None).unwrap();
        assert_eq!(serde_json::to_string(&wire(&m, None)).unwrap(), r#"{"title":"Song","artist":"Band","artId":0,"artUrl":null,"status":"paused","canNext":true,"canPrev":false}"#);
        assert_eq!(serde_json::to_string(&None::<Wire>).unwrap(), "null");
    }

    #[test]
    fn art_is_sent_only_when_it_changes() {
        let mut r = raw(4);
        r.art_url = Some("data:image/png;base64,AA==".into());
        r.art_id = 3;
        let m = media_from(Some(&r), None).unwrap();
        // media_get (receiver has nothing) and a new art id: the URL goes along.
        assert_eq!(wire(&m, None).art_url, Some(Some("data:image/png;base64,AA==".into())));
        assert_eq!(wire(&m, Some(2)).art_url, Some(Some("data:image/png;base64,AA==".into())));
        // Same art id (a play/pause event): omitted from the JSON entirely.
        let w = wire(&m, Some(3));
        assert_eq!(w.art_url, None);
        assert!(!serde_json::to_string(&w).unwrap().contains("artUrl"));
        // Art went away: an explicit null with the new id.
        r.art_url = None;
        r.art_id = 4;
        let m = media_from(Some(&r), None).unwrap();
        assert_eq!(serde_json::to_string(&wire(&m, Some(3))).unwrap(), r#"{"title":"Song","artist":"Band","artId":4,"artUrl":null,"status":"playing","canNext":true,"canPrev":false}"#);
    }
}
