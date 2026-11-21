//! Secret iCal (`.ics`) feeds (SPEC-M3 #2, for example Canvas). **Stub by T23; owned by T24.**
//!
//! Fetches each `glance.icsFeeds` URL (config.rs [`crate::config::glance`]), parses VEVENTs with `icalendar` and
//! expands recurrences for the next 7 days with `rrule`, in the event's own time zone. `glance` merges the result with
//! the Google events as [`crate::glance::NextEvent`]s. No commands (no ROUTES prefix).
//!
//! Feed URLs are secret-like: log them only through [`crate::config::redact_feed`].

use tauri::AppHandle;
// The crates T23 added for T24 (Cargo.toml is frozen); remove a line once the module really uses that crate.
use icalendar as _;
use rrule as _;

pub fn init(_app: &AppHandle) {}
