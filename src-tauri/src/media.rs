//! Now playing (SPEC #10, DECISIONS #3). **Owned by T05.** Stub from T02: fill in the bodies.
//!
//! Commands (prefix `media_`, routed by lib.rs; add more freely with the same prefix):
//! - `media_get() -> Media | null` (null = no session; the widget hides)
//! - `media_play_pause()`, `media_next()`, `media_prev()`
//!
//! Events (to the `dock` window): `media-changed` with payload `Media | null`.
#![allow(dead_code)] // T02 stub: remove once filled in.

use serde::Serialize;
use tauri::ipc::Invoke;
use tauri::{AppHandle, Wry};

pub const EVENT_CHANGED: &str = "media-changed";

/// SPEC data model: `{ title, artist, artUrl?, status: "playing"|"paused", canNext, canPrev }`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Media {
    pub title: String,
    pub artist: String,
    pub art_url: Option<String>,
    /// "playing" or "paused".
    pub status: String,
    pub can_next: bool,
    pub can_prev: bool,
}

pub fn init(_app: &AppHandle) {}

#[tauri::command]
fn media_get() -> Option<Media> {
    None
}

#[tauri::command]
fn media_play_pause() -> Result<(), String> {
    Err("media_play_pause: not implemented yet (T05)".into())
}

#[tauri::command]
fn media_next() -> Result<(), String> {
    Err("media_next: not implemented yet (T05)".into())
}

#[tauri::command]
fn media_prev() -> Result<(), String> {
    Err("media_prev: not implemented yet (T05)".into())
}

pub fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![media_get, media_play_pause, media_next, media_prev]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_has_no_session() {
        assert_eq!(media_get(), None);
    }

    /// T02: type-checks the WinRT APIs T05 needs (never run).
    #[test]
    fn windows_features_compile() {
        use win32::Foundation::TypedEventHandler;
        use win32::Media::Control::GlobalSystemMediaTransportControlsSessionManager as Manager;
        use win32::Storage::Streams::DataReader;
        use win32::core::Result;

        let _now_playing = || -> Result<()> {
            let manager = Manager::RequestAsync()?.join()?;
            let _token = manager.CurrentSessionChanged(&TypedEventHandler::new(|_, _| Ok(())))?;
            let session = manager.GetCurrentSession()?;
            let _token = session.MediaPropertiesChanged(&TypedEventHandler::new(|_, _| Ok(())))?;
            let _token = session.PlaybackInfoChanged(&TypedEventHandler::new(|_, _| Ok(())))?;
            let props = session.TryGetMediaPropertiesAsync()?.join()?;
            let (_title, _artist) = (props.Title()?, props.Artist()?);
            let stream = props.Thumbnail()?.OpenReadAsync()?.join()?;
            let reader = DataReader::CreateDataReader(&stream)?;
            let _loaded = reader.LoadAsync(stream.Size()? as u32)?.join()?;
            let info = session.GetPlaybackInfo()?;
            let _status = info.PlaybackStatus()?;
            let controls = info.Controls()?;
            let (_next, _prev) = (controls.IsNextEnabled()?, controls.IsPreviousEnabled()?);
            let _ok = session.TryTogglePlayPauseAsync()?.join()?;
            let _ok = session.TrySkipNextAsync()?.join()?;
            let _ok = session.TrySkipPreviousAsync()?.join()?;
            Ok(())
        };
    }
}
