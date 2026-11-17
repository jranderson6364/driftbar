//! The dock's full/pill decision (SPEC #2), fed by the foreground watcher in `windows`.
//! Hover expansion is the front end's job (`src/lib/dockState.ts`); this is only "what does the
//! foreground window ask for". Fullscreen-hidden (SPEC #3) is a later task.

use crate::windows::Foreground;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Full,
    Pill,
}

/// Next mode given the previous one and the current foreground window.
/// Our own windows, shell surfaces and unknown windows keep the previous mode, so opening the dock's
/// menu or the Start menu over a maximized window doesn't flip the dock to full.
pub fn decide(prev: Mode, fg: Foreground) -> Mode {
    match fg {
        Foreground::Unknown | Foreground::Own | Foreground::Shell => prev,
        Foreground::Desktop => Mode::Full,
        Foreground::App { on_primary: true, covers_monitor: true } => Mode::Pill,
        Foreground::App { .. } => Mode::Full,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAXED: Foreground = Foreground::App { on_primary: true, covers_monitor: true };
    const WINDOWED: Foreground = Foreground::App { on_primary: true, covers_monitor: false };
    const MAXED_SECONDARY: Foreground = Foreground::App { on_primary: false, covers_monitor: true };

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
            assert_eq!(decide(Mode::Pill, fg), Mode::Pill);
            assert_eq!(decide(Mode::Full, fg), Mode::Full);
        }
    }
}
