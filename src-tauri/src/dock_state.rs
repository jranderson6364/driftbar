//! The dock's full/pill/hidden decision (SPEC #2, #3), fed by the foreground watcher in `windows`.
//! Hover expansion is the front end's job (`src/lib/dockState.ts`); this is only "what does the
//! foreground window ask for".
//!
//! - `Full`: desktop, or a normal window.
//! - `Pill`: a maximized window on the primary monitor.
//! - `Hidden`: a true fullscreen window on the primary monitor (video, game, F11). The front end hides the dock window
//!   natively (`dock_hide`), so nothing is drawn and the bottom edge catches no hover.
//!
//! Force expand (the hotkey, T04): [`force_expand`], the same as `crate::set_dock_mode(app, Mode::Full)`. It also
//! works from `Hidden`. A forced `Full` stays until a foreground event really decides otherwise; our own windows (the
//! search panel), shell surfaces and unknown windows keep it.

use crate::windows::Foreground;
use serde::Serialize;
use tauri::AppHandle;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Full,
    Pill,
    Hidden,
}

/// Next mode given the previous one and the current foreground window.
/// Our own windows, shell surfaces and unknown windows keep the previous mode, so opening the dock's
/// menu or the Start menu over a maximized window doesn't flip the dock to full.
pub fn decide(prev: Mode, fg: Foreground) -> Mode {
    match fg {
        Foreground::Unknown | Foreground::Own | Foreground::Shell => prev,
        Foreground::Desktop => Mode::Full,
        Foreground::Fullscreen { on_primary: true } => Mode::Hidden,
        Foreground::Fullscreen { on_primary: false } => Mode::Full,
        Foreground::App { on_primary: true, covers_monitor: true } => Mode::Pill,
        Foreground::App { .. } => Mode::Full,
    }
}

/// The mode the hotkey forces.
pub const FORCED: Mode = Mode::Full;

/// The force-expand input for the hotkey (T04): shows the full dock, even over a fullscreen app (from `Hidden`).
#[allow(dead_code)] // called by T04's hotkey; remove once it is
pub fn force_expand(app: &AppHandle) {
    crate::set_dock_mode(app, FORCED);
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAXED: Foreground = Foreground::App { on_primary: true, covers_monitor: true };
    const WINDOWED: Foreground = Foreground::App { on_primary: true, covers_monitor: false };
    const MAXED_SECONDARY: Foreground = Foreground::App { on_primary: false, covers_monitor: true };
    const FULLSCREEN: Foreground = Foreground::Fullscreen { on_primary: true };
    const FULLSCREEN_SECONDARY: Foreground = Foreground::Fullscreen { on_primary: false };

    #[test]
    fn maximized_on_primary_is_pill() {
        assert_eq!(decide(Mode::Full, MAXED), Mode::Pill);
    }

    #[test]
    fn windowed_or_desktop_is_full() {
        assert_eq!(decide(Mode::Pill, WINDOWED), Mode::Full);
        assert_eq!(decide(Mode::Pill, Foreground::Desktop), Mode::Full);
    }

    #[test]
    fn maximized_on_secondary_leaves_primary_dock_full() {
        assert_eq!(decide(Mode::Pill, MAXED_SECONDARY), Mode::Full);
    }

    #[test]
    fn own_shell_and_unknown_keep_previous_mode() {
        for fg in [Foreground::Own, Foreground::Shell, Foreground::Unknown] {
            for m in [Mode::Full, Mode::Pill, Mode::Hidden] {
                assert_eq!(decide(m, fg), m);
            }
        }
    }

    #[test]
    fn fullscreen_on_primary_hides_from_any_mode() {
        for m in [Mode::Full, Mode::Pill, Mode::Hidden] {
            assert_eq!(decide(m, FULLSCREEN), Mode::Hidden);
        }
    }

    #[test]
    fn fullscreen_on_secondary_leaves_primary_dock_full() {
        assert_eq!(decide(Mode::Pill, FULLSCREEN_SECONDARY), Mode::Full);
    }

    #[test]
    fn leaving_fullscreen_back_to_maximized_gives_the_pill() {
        // Exit fullscreen in a maximized Chrome: Hidden -> Pill; restore it: Full.
        assert_eq!(decide(Mode::Hidden, MAXED), Mode::Pill);
        assert_eq!(decide(Mode::Hidden, WINDOWED), Mode::Full);
    }

    #[test]
    fn fullscreen_then_unknown_stays_hidden() {
        // Lead decision: when a fullscreen app closes and leaves no readable foreground window, stay hidden until a
        // real non-fullscreen window or the desktop is confirmed (the hotkey is the escape). No flash over a UAC prompt.
        let hidden = decide(Mode::Full, FULLSCREEN);
        assert_eq!(decide(hidden, Foreground::Unknown), Mode::Hidden);
        assert_eq!(decide(decide(hidden, Foreground::Unknown), Foreground::Desktop), Mode::Full);
    }

    #[test]
    fn fullscreen_then_maximized_gives_the_pill() {
        assert_eq!(decide(decide(Mode::Pill, FULLSCREEN), MAXED), Mode::Pill);
    }

    #[test]
    fn force_expand_from_hidden_gives_full() {
        // force_expand(app) is crate::set_dock_mode(app, FORCED); DockMode::update replaces any prior mode with it.
        assert_eq!(FORCED, Mode::Full);
        let hidden = decide(Mode::Full, FULLSCREEN);
        assert_eq!(hidden, Mode::Hidden);
        let after_force = FORCED; // what set_dock_mode stores, whatever the previous mode
        assert_eq!(after_force, Mode::Full);
        assert_eq!(decide(after_force, Foreground::Own), Mode::Full, "the search panel keeps it");
    }

    #[test]
    fn force_expand_over_fullscreen_holds_until_a_real_change() {
        // Hidden, the hotkey forces Full (what force_expand sets), the search panel takes focus (Own), the Start
        // menu opens (Shell): still Full. Back in the fullscreen video: Hidden again.
        let forced = Mode::Full;
        let after = [Foreground::Own, Foreground::Shell, Foreground::Unknown].into_iter().fold(forced, decide);
        assert_eq!(after, Mode::Full);
        assert_eq!(decide(after, FULLSCREEN), Mode::Hidden);
    }

    #[test]
    fn modes_serialize_as_the_ipc_strings() {
        let s = |m: Mode| serde_json::to_string(&m).unwrap();
        assert_eq!((s(Mode::Full), s(Mode::Pill), s(Mode::Hidden)), ("\"full\"".into(), "\"pill\"".into(), "\"hidden\"".into()));
    }
}
