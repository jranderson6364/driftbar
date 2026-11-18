//! The dock's full/pill/hidden decision (SPEC #2, #3), fed by the foreground watcher in `windows`.
//! Hover expansion is the front end's job (`src/lib/dockState.ts`); this is only "what does the
//! foreground window ask for".
//!
//! - `Full`: desktop, or a normal window.
//! - `Pill`: a maximized window on **the dock's monitor** (M1 said "primary"; M2/T14 generalizes it, since the dock moves).
//! - `Hidden`: a true fullscreen window on the dock's monitor (video, game, F11). The front end hides the dock window
//!   natively (`dock_hide`), so nothing is drawn and the bottom edge catches no hover.
//!
//! Force expand (the hotkey, T04): [`force_expand`]. It also works from `Hidden`. A forced `Full` remembers the mode
//! it replaced ([`DockState`]) and stays until either a foreground event really decides otherwise (our own windows,
//! shell surfaces and unknown windows keep it) or the search panel is dismissed by any path ([`release_force`], T07).
//! The release re-classifies the real foreground window from the remembered mode, because the watcher skips our own
//! process and a window's settled state may never be reported again. An unknown foreground then keeps the remembered
//! mode (DECISIONS #23: hidden stays hidden).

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
        Foreground::Fullscreen { on_dock_monitor: true } => Mode::Hidden,
        Foreground::Fullscreen { on_dock_monitor: false } => Mode::Full,
        Foreground::App { on_dock_monitor: true, covers_monitor: true } => Mode::Pill,
        Foreground::App { .. } => Mode::Full,
    }
}

/// The mode the hotkey forces.
pub const FORCED: Mode = Mode::Full;

/// The backend dock state: the mode shown, plus the mode a force-expand replaced (while one is in effect).
/// Pure; lib.rs keeps one behind a lock and emits on every change of `mode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DockState {
    pub mode: Mode,
    /// `Some(m)` while forced: `m` is what the foreground asked for when the force began.
    pub forced_over: Option<Mode>,
}

impl DockState {
    pub fn new(mode: Mode) -> Self {
        DockState { mode, forced_over: None }
    }

    /// The hotkey's force-expand. Forcing while already forced keeps the first remembered mode.
    pub fn force(self) -> Self {
        DockState { mode: FORCED, forced_over: Some(self.forced_over.unwrap_or(self.mode)) }
    }

    /// A foreground event from the watcher. Own/Shell/Unknown keep everything (a force holds). A real window or the
    /// desktop decides the mode and ends any force.
    pub fn foreground(self, fg: Foreground) -> Self {
        match fg {
            Foreground::Own | Foreground::Shell | Foreground::Unknown => self,
            _ => DockState { mode: decide(self.mode, fg), forced_over: None },
        }
    }

    /// The panel was dismissed: end any force and re-decide from the remembered mode and the real foreground now.
    pub fn release(self, fg_now: Foreground) -> Self {
        let base = self.forced_over.unwrap_or(self.mode);
        DockState { mode: decide(base, fg_now), forced_over: None }
    }
}

/// The force-expand input for the hotkey (T04): shows the full dock, even over a fullscreen app (from `Hidden`).
pub fn force_expand(app: &AppHandle) {
    crate::update_dock_state(app, DockState::force);
}

/// Ends a force-expand (on every search-panel dismissal) and reconciles with the current foreground window.
pub fn release_force(app: &AppHandle) {
    let fg = crate::windows::current_foreground();
    let mut seen = None;
    crate::update_dock_state(app, |s| {
        seen = Some(s);
        s.release(fg)
    });
    if let Some(s) = seen {
        crate::config::log(&format!("dock: release after the panel closed: {s:?} + foreground {fg:?} -> {:?}", s.release(fg).mode));
    }
}


// --- M2 (T14): where the dock is -------------------------------------------------------------------------------------

/// The eight dock spots (SPEC-M2 #2). Same order as `capture::SPOTS` (T10), so a score array indexes both; T15 is asked
/// to make `capture.rs` use this type (handoff request). Serialized as the IPC / config strings (`"bottom-middle"`, ...).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Spot {
    BottomLeft,
    BottomMiddle,
    BottomRight,
    TopLeft,
    TopMiddle,
    TopRight,
    LeftMiddle,
    RightMiddle,
}

#[allow(dead_code)] // the score order T15 indexes by (tests use it here)
pub const SPOTS: [Spot; 8] =
    [Spot::BottomLeft, Spot::BottomMiddle, Spot::BottomRight, Spot::TopLeft, Spot::TopMiddle, Spot::TopRight, Spot::LeftMiddle, Spot::RightMiddle];

impl Spot {
    /// The side spots carry the vertical dock (option B, DECISIONS #34).
    pub fn orientation(self) -> Orientation {
        match self {
            Spot::LeftMiddle | Spot::RightMiddle => Orientation::Vertical,
            _ => Orientation::Horizontal,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Spot::BottomLeft => "bottom-left",
            Spot::BottomMiddle => "bottom-middle",
            Spot::BottomRight => "bottom-right",
            Spot::TopLeft => "top-left",
            Spot::TopMiddle => "top-middle",
            Spot::TopRight => "top-right",
            Spot::LeftMiddle => "left-middle",
            Spot::RightMiddle => "right-middle",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Orientation {
    Horizontal,
    Vertical,
}

/// The dock's place, alongside its mode: which monitor (its stable id, see `windows::Monitor::id`), which spot, and
/// the orientation that spot implies. Pure; the glide engine (`glide.rs`) owns the live one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Placement {
    pub monitor: String,
    pub spot: Spot,
    pub orientation: Orientation,
}

impl Placement {
    pub fn new(monitor: impl Into<String>, spot: Spot) -> Self {
        Placement { monitor: monitor.into(), spot, orientation: spot.orientation() }
    }
}

/// M1's place: bottom middle of the primary monitor. Also where the dock goes when its monitor disappears.
pub fn home(monitors: &[crate::windows::Monitor]) -> Option<Placement> {
    let primary = monitors.iter().find(|m| m.primary).or(monitors.first())?;
    Some(Placement::new(primary.id.clone(), Spot::BottomMiddle))
}

/// Where `want` can really go on these monitors (a request, a display change, a saved spot):
/// - its monitor is gone: the primary monitor's bottom middle (SPEC-M2 #1, T14);
/// - a side spot whose option-B pair doesn't fit that monitor's height: bottom middle there (STYLE "Vertical dock",
///   DECISIONS #34: the side spots are skipped on that monitor);
/// - otherwise unchanged. None only with no monitors at all.
pub fn resolve(want: &Placement, monitors: &[crate::windows::Monitor]) -> Option<Placement> {
    let Some(m) = monitors.iter().find(|m| m.id == want.monitor) else { return home(monitors) };
    if want.spot.orientation() == Orientation::Vertical && !crate::glide::pair_fits(m) {
        return Some(Placement::new(m.id.clone(), Spot::BottomMiddle));
    }
    Some(Placement::new(m.id.clone(), want.spot))
}

/// Moves the dock (glides when visible) to `spot` on `monitor`. The one entry point for every mover: T15's automatic
/// placement, T17's drag, the `dock_place` command and the `DRIFTBAR_PLACE_TEST` cycle. Any thread.
pub fn place(app: &AppHandle, monitor: &str, spot: Spot) {
    crate::glide::request(app, Placement::new(monitor, spot));
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAXED: Foreground = Foreground::App { on_dock_monitor: true, covers_monitor: true };
    const WINDOWED: Foreground = Foreground::App { on_dock_monitor: true, covers_monitor: false };
    const MAXED_SECONDARY: Foreground = Foreground::App { on_dock_monitor: false, covers_monitor: true };
    const FULLSCREEN: Foreground = Foreground::Fullscreen { on_dock_monitor: true };
    const FULLSCREEN_SECONDARY: Foreground = Foreground::Fullscreen { on_dock_monitor: false };

    #[test]
    fn maximized_on_dock_monitor_is_pill() {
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
    fn fullscreen_on_dock_monitor_hides_from_any_mode() {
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
        // force_expand(app) applies DockState::force, which shows FORCED whatever the previous mode.
        assert_eq!(FORCED, Mode::Full);
        let hidden = decide(Mode::Full, FULLSCREEN);
        assert_eq!(hidden, Mode::Hidden);
        let after_force = DockState::new(hidden).force().mode;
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

    // --- T07: force-expand release on every panel dismissal ---

    const MODES: [Mode; 3] = [Mode::Full, Mode::Pill, Mode::Hidden];

    #[test]
    fn force_remembers_the_mode_it_replaced_and_a_second_force_keeps_it() {
        for m in MODES {
            let s = DockState::new(m).force();
            assert_eq!(s, DockState { mode: Mode::Full, forced_over: Some(m) });
            assert_eq!(s.force(), s, "the hotkey press that closes the panel must not overwrite the remembered mode");
        }
    }

    #[test]
    fn own_shell_and_unknown_events_keep_a_force() {
        let s = DockState::new(Mode::Hidden).force();
        for fg in [Foreground::Own, Foreground::Shell, Foreground::Unknown] {
            assert_eq!(s.foreground(fg), s);
        }
    }

    #[test]
    fn a_real_foreground_event_ends_a_force() {
        let s = DockState::new(Mode::Hidden).force();
        assert_eq!(s.foreground(MAXED), DockState::new(Mode::Pill));
        assert_eq!(s.foreground(Foreground::Desktop), DockState::new(Mode::Full));
        assert_eq!(DockState::new(Mode::Pill).force().foreground(FULLSCREEN), DockState::new(Mode::Hidden));
    }

    #[test]
    fn release_over_a_maximized_window_gives_the_pill_back() {
        // Hotkey over a maximized window, then any dismissal: the real foreground is the maximized window again, or
        // our own dock if Windows activated it. Either way: the pill.
        let s = DockState::new(Mode::Pill).force();
        assert_eq!(s.release(MAXED), DockState::new(Mode::Pill));
        assert_eq!(s.release(Foreground::Own), DockState::new(Mode::Pill));
    }

    #[test]
    fn release_over_fullscreen_keeps_the_dock_hidden() {
        // Reproduced live (T07): after Esc over fullscreen Chrome, Chrome reported a rect 1 px short once (App, covers)
        // and the dock stayed a pill over the page. The release re-reads the settled foreground: hidden.
        let s = DockState::new(Mode::Hidden).force();
        assert_eq!(s.release(FULLSCREEN), DockState::new(Mode::Hidden));
        assert_eq!(s.release(Foreground::Own), DockState::new(Mode::Hidden), "the dock got activated");
        assert_eq!(s.release(Foreground::Unknown), DockState::new(Mode::Hidden), "DECISIONS #23");
        assert_eq!(s.release(Foreground::Shell), DockState::new(Mode::Hidden));
    }

    #[test]
    fn release_follows_a_real_change_while_the_panel_was_open() {
        // Forced over a maximized window; launching a result brought a normal window up: full.
        assert_eq!(DockState::new(Mode::Pill).force().release(WINDOWED), DockState::new(Mode::Full));
        // Forced from the desktop; a launch made a fullscreen app: hidden.
        assert_eq!(DockState::new(Mode::Full).force().release(FULLSCREEN), DockState::new(Mode::Hidden));
    }

    #[test]
    fn release_without_a_force_just_reconciles() {
        for m in MODES {
            assert_eq!(DockState::new(m).release(Foreground::Unknown), DockState::new(m));
            assert_eq!(DockState::new(m).release(MAXED), DockState::new(Mode::Pill));
        }
    }

    #[test]
    fn release_after_a_real_event_ended_the_force_uses_the_new_mode() {
        let s = DockState::new(Mode::Hidden).force().foreground(MAXED);
        assert_eq!(s.release(Foreground::Unknown), DockState::new(Mode::Pill));
    }


    // --- T14: the placement state ---

    #[test]
    fn spots_serialize_as_their_names_and_the_sides_are_vertical() {
        for s in SPOTS {
            assert_eq!(serde_json::to_value(s).unwrap(), serde_json::json!(s.name()));
            assert_eq!(serde_json::from_value::<Spot>(serde_json::json!(s.name())).unwrap(), s);
            let vertical = matches!(s, Spot::LeftMiddle | Spot::RightMiddle);
            assert_eq!(s.orientation() == Orientation::Vertical, vertical);
        }
        assert_eq!(SPOTS.len(), 8);
        let p = Placement::new("m1", Spot::RightMiddle);
        assert_eq!(serde_json::to_value(&p).unwrap(), serde_json::json!({ "monitor": "m1", "spot": "right-middle", "orientation": "vertical" }));
    }

    #[test]
    fn home_is_the_primary_bottom_middle() {
        use crate::glide::Rect;
        use crate::windows::Monitor;
        let m = |id: &str, primary| Monitor { id: id.into(), bounds: Rect::new(0.0, 0.0, 1.0, 1.0), work: Rect::new(0.0, 0.0, 1.0, 1.0), scale: 1.0, primary };
        assert_eq!(home(&[m("a", false), m("p", true)]), Some(Placement::new("p", Spot::BottomMiddle)));
        assert_eq!(home(&[m("a", false)]), Some(Placement::new("a", Spot::BottomMiddle)), "no primary flag: the first");
        assert_eq!(home(&[]), None);
    }

    #[test]
    fn pill_and_hidden_follow_the_dock_monitor_at_any_spot() {
        // The mode logic only asks "is it on the dock's monitor" (windows::is_dock_monitor decides that per spot).
        let on = Foreground::App { on_dock_monitor: true, covers_monitor: true };
        let off = Foreground::App { on_dock_monitor: false, covers_monitor: true };
        assert_eq!(decide(Mode::Full, on), Mode::Pill);
        assert_eq!(decide(Mode::Pill, off), Mode::Full);
        assert_eq!(decide(Mode::Full, Foreground::Fullscreen { on_dock_monitor: true }), Mode::Hidden);
        assert_eq!(decide(Mode::Hidden, Foreground::Unknown), Mode::Hidden, "DECISIONS #23 kept");
    }


    #[test]
    fn hidden_on_m0_then_placed_on_m1_is_re_decided_there() {
        // T14 review fix 2: fullscreen on m0 hid the dock; it jumps to m1 (hidden, so a jump). The re-decide after
        // the jump reads the same fullscreen window, which is now NOT on the dock's monitor: full.
        let hidden = DockState::new(Mode::Full).foreground(Foreground::Fullscreen { on_dock_monitor: true });
        assert_eq!(hidden.mode, Mode::Hidden);
        assert_eq!(hidden.foreground(Foreground::Fullscreen { on_dock_monitor: false }).mode, Mode::Full);
        // And an unreadable foreground keeps it hidden (DECISIONS #23).
        assert_eq!(hidden.foreground(Foreground::Unknown).mode, Mode::Hidden);
    }

    #[test]
    fn modes_serialize_as_the_ipc_strings() {
        let s = |m: Mode| serde_json::to_string(&m).unwrap();
        assert_eq!((s(Mode::Full), s(Mode::Pill), s(Mode::Hidden)), ("\"full\"".into(), "\"pill\"".into(), "\"hidden\"".into()));
    }
}
