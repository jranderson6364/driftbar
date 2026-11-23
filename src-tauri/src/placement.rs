//! Automatic placement (SPEC-M2 #1, #2, #3, #5; DECISIONS #32, #33). T15.
//!
//! # Pieces
//! - **Pure, tested:** the spots' real capsules ([`spot_capsules`], from `glide::layout`, option B's pair on the
//!   sides), window [`overlap`], the combined busy score ([`combine`]), the decision ([`choose`]: lowest wins, ties and
//!   a fully busy screen go to bottom middle, hysteresis, Fixed mode), the never-move rules ([`blocked`]) and the
//!   timing ([`Scheduler`]: 300 ms debounce, 3 s cooldown, 1.5 s mouse dwell).
//! - **Win32** (`win`): one hook thread and one worker thread, both started by [`init`].
//!   - The hook thread only runs WinEvent hooks (`GetMessage`), filters and sends on a channel. Never a capture.
//!   - The worker blocks on that channel. It wakes only for a message or a one-shot deadline the scheduler set (the
//!     debounce, the cooldown's end, the dwell): no periodic timer exists. It captures (`capture::capture_monitor`),
//!     enumerates windows, decides, and moves the dock only through [`crate::dock_state::place`].
//!
//! # Follow the mouse without ticking
//! The pointer is watched with `EVENT_OBJECT_LOCATIONCHANGE` / `OBJID_CURSOR` (event-driven, out of context). Each
//! cursor event costs one `GetCursorPos` and a compare against the dock monitor's cached bounds. Only when the pointer
//! leaves the dock's monitor does the worker hear about it and arm the 1.5 s one-shot. While the pointer stays on the
//! dock's monitor nothing is sent and nothing waits on a deadline.
//!
//! # Timings
//! The backend can't read CSS, so the timings are the constants [`COOLDOWN`] and [`FOLLOW_DWELL`]. `tokens.css`
//! mirrors them as `--t-place-cooldown` and `--t-monitor-follow`, and a test keeps the two equal (T19).
#![cfg_attr(not(windows), allow(dead_code))]

use crate::config::{PlacementConfig, PlacementMode};
use crate::dock_state::{Orientation, Placement, SPOTS, Spot};
use crate::glide::{ISLAND, ISLAND_GAP, MAIN_V, Rect, Shapes, Size};
use crate::windows::Monitor;
use std::time::{Duration, Instant};
use tauri::AppHandle;
use tauri::ipc::Invoke;

/// Quiet time after the last window event before evaluating (SPEC-M2 #5).
pub const DEBOUNCE: Duration = Duration::from_millis(300);
/// At least this long between moves (`--t-place-cooldown`, SPEC-M2 #5).
pub const COOLDOWN: Duration = Duration::from_millis(3000);
/// The pointer stays on another monitor this long before the dock follows (`--t-monitor-follow`, SPEC-M2 #1).
pub const FOLLOW_DWELL: Duration = Duration::from_millis(1500);
/// Under a continuous stream of window events the debounce still evaluates this long after the stream's first event
/// (T19, T15 gap 1). The cooldown still applies.
pub const MAX_WAIT: Duration = Duration::from_millis(2000);
/// The full horizontal dock (logical px) used for the spot areas until a real width has been seen at rest.
pub const DOCK_SIZE: (f64, f64) = (760.0, 56.0);

/// A visible top-level window, for the overlap part of the busy score. Physical screen px. Lists of these are in
/// z-order, topmost first (`EnumWindows` order).
#[derive(Debug, Clone, PartialEq)]
pub struct WindowRect {
    pub rect: Rect,
    /// The monitor it is mostly on (`Monitor::id`).
    pub monitor: String,
    /// It fills its monitor (maximized or fullscreen, ≥ 90% of the monitor): it is the backdrop behind everything
    /// else, so it counts `Params::background` rather than 1.
    pub fills: bool,
}

/// Tuning for the decision. Picked by reasoning, not yet by Jason's eye (NOT verified).
#[derive(Debug, Clone, Copy)]
pub struct Params {
    /// The new spot must beat the current one by more than this to move (same monitor).
    pub hysteresis: f32,
    /// Bottom middle wins when it is within this of the best (ties go to bottom middle).
    pub tie: f32,
    /// When even the best spot scores this or more, the screen is fully busy: bottom middle.
    pub all_busy: f32,
    /// Weight of the capture score; the window overlap gets the rest.
    pub capture_weight: f32,
    /// Overlap weight of a window that fills its monitor (any other window counts 1).
    pub background: f32,
}

impl Default for Params {
    fn default() -> Self {
        Params { hysteresis: 0.15, tie: 0.03, all_busy: 0.8, capture_weight: 0.5, background: 0.6 }
    }
}

// --- geometry --------------------------------------------------------------------------------------------------------

/// The dock's capsules at `spot` on `m` (physical screen px): the horizontal dock (`horizontal`, logical) at the
/// bottom and top spots, option B's reference pair at the side spots. The same layout rule as the glide.
pub fn spot_capsules(m: &Monitor, spot: Spot, horizontal: (f64, f64)) -> Vec<Rect> {
    let s = m.scale;
    let shapes = match spot.orientation() {
        Orientation::Horizontal => Shapes::one(horizontal.0 * s, horizontal.1 * s),
        Orientation::Vertical => Shapes {
            main: Size { w: MAIN_V.0 * s, h: MAIN_V.1 * s },
            island: Some(Size { w: ISLAND.0 * s, h: ISLAND.1 * s }),
            gap: Some(ISLAND_GAP * s),
            reach: None,
        },
    };
    crate::glide::layout(&crate::glide::spot_anchor(m, spot, crate::glide::DEFAULT_OFFSET), &shapes).capsules()
}

fn bounds_of(rects: &[Rect]) -> Rect {
    rects.iter().skip(1).fold(rects[0], |a, r| a.union(r))
}

fn intersect(a: &Rect, b: &Rect) -> Rect {
    let (x0, y0) = (a.x.max(b.x), a.y.max(b.y));
    let (x1, y1) = (a.right().min(b.right()), a.bottom().min(b.bottom()));
    Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
}

/// The area the capture scores for each spot (physical screen px): the capsules' bounds padded by `pad` × the dock's
/// short side on every side, clipped to the monitor.
pub fn padded_rects(m: &Monitor, horizontal: (f64, f64), pad: f32) -> [Rect; 8] {
    let p = pad as f64 * DOCK_SIZE.1 * m.scale;
    SPOTS.map(|spot| {
        let r = bounds_of(&spot_capsules(m, spot, horizontal));
        intersect(&Rect::new(r.x - p, r.y - p, r.w + 2.0 * p, r.h + 2.0 * p), &m.bounds)
    })
}

/// Which capture strip each spot (SPOTS order) is scored in: 0 bottom, 1 top, 2 left, 3 right.
pub const STRIP: [usize; 8] = [0, 0, 0, 1, 1, 1, 2, 3];

/// The four strips to grab: the union of each strip's spot areas.
pub fn strips(rects: &[Rect; 8]) -> [Rect; 4] {
    std::array::from_fn(|g| {
        let mine: Vec<Rect> = (0..8).filter(|i| STRIP[*i] == g).map(|i| rects[i]).collect();
        bounds_of(&mine)
    })
}

/// A spot's area as fractions of its strip (`capture::FracRect`).
pub fn frac_in(r: &Rect, strip: &Rect) -> crate::capture::FracRect {
    let f = |v: f64, o: f64, len: f64| ((v - o) / len.max(1.0)) as f32;
    (f(r.x, strip.x, strip.w), f(r.y, strip.y, strip.h), f(r.right(), strip.x, strip.w), f(r.bottom(), strip.y, strip.h))
}

/// Thumbnail width in cells for a strip, so its cells are as big as the whole-monitor thumbnail's (T10's 64 across).
pub fn strip_cells(strip: &Rect, m: &Monitor) -> usize {
    ((strip.w / (m.bounds.w / crate::capture::THUMB_W as f64)).round() as usize).max(1)
}

fn contains_point(r: &Rect, x: f64, y: f64) -> bool {
    x >= r.x && x < r.right() && y >= r.y && y < r.bottom()
}

/// How much the windows cover these capsules, 0..=1: a grid of sample points over each capsule, each counting 1 under
/// the topmost window there that doesn't fill the monitor and `background` under one that does. Topmost decides, so a
/// window hidden behind a maximized one doesn't count. A maximized window alone weighs every spot the same, so it
/// leaves the choice to the capture; a windowed app on top of it still counts fully. Black protected video captures
/// as plain black (0), so it counts as busy here.
pub fn overlap(capsules: &[Rect], windows: &[&WindowRect], background: f32) -> f32 {
    let (mut sum, mut n) = (0f32, 0f32);
    for c in capsules {
        let long = c.w.max(c.h);
        let short = c.w.min(c.h).max(1.0);
        let along = ((long / short * 3.0).round() as usize).clamp(3, 48);
        let (nx, ny) = if c.w >= c.h { (along, 3) } else { (3, along) };
        for iy in 0..ny {
            for ix in 0..nx {
                let x = c.x + (ix as f64 + 0.5) * c.w / nx as f64;
                let y = c.y + (iy as f64 + 0.5) * c.h / ny as f64;
                let w = windows.iter().find(|w| contains_point(&w.rect, x, y)).map_or(0.0, |w| if w.fills { background } else { 1.0 });
                sum += w;
                n += 1.0;
            }
        }
    }
    if n == 0.0 { 0.0 } else { sum / n }
}

/// Overlap for all eight spots on `m`, from the windows on that monitor.
pub fn overlaps(m: &Monitor, horizontal: (f64, f64), windows: &[WindowRect], background: f32) -> [f32; 8] {
    let on: Vec<&WindowRect> = windows.iter().filter(|w| w.monitor == m.id).collect();
    SPOTS.map(|spot| overlap(&spot_capsules(m, spot, horizontal), &on, background))
}

/// The busy score: capture and overlap, weighted.
pub fn combine(capture: &[f32; 8], overlap: &[f32; 8], p: &Params) -> [f32; 8] {
    std::array::from_fn(|i| p.capture_weight * capture[i] + (1.0 - p.capture_weight) * overlap[i])
}

// --- the decision ----------------------------------------------------------------------------------------------------

/// What [`choose`] decided: `target` None means stay; `why` goes into the log line.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub target: Option<Spot>,
    pub why: String,
}

fn idx(spot: Spot) -> usize {
    SPOTS.iter().position(|s| *s == spot).unwrap_or(1)
}

/// Tie-break order: bottom middle (M1's place, SPEC-M2 #2), then the other middles, then the corners, then the sides.
pub const TIE_ORDER: [Spot; 8] =
    [Spot::BottomMiddle, Spot::TopMiddle, Spot::BottomLeft, Spot::BottomRight, Spot::TopLeft, Spot::TopRight, Spot::LeftMiddle, Spot::RightMiddle];

/// The fixed spot on this monitor, if the `placement` key says Fixed (T17 writes it).
pub fn fixed_spot(config: &PlacementConfig, monitor: &str) -> Option<Spot> {
    config.get(monitor).filter(|p| p.mode == PlacementMode::Fixed).and_then(|p| p.spot)
}

/// Where the dock should go on `m`, given the combined `scores`.
/// - `current`: the dock's spot when it is on `m` already (hysteresis applies), None when it is arriving (a follow:
///   it simply takes the best spot).
/// - `fixed`: `m`'s Fixed spot. The dock goes there (on a follow, or back after a restart, T17) and then never moves on
///   that monitor.
/// - Side spots are skipped where option B's pair doesn't fit (`glide::pair_fits`).
pub fn choose(m: &Monitor, scores: &[f32; 8], current: Option<Spot>, fixed: Option<Spot>, p: &Params) -> Choice {
    let stay = |why: String| Choice { target: None, why };
    if let Some(f) = fixed {
        return match current {
            Some(c) if c == f => stay("fixed on this monitor".into()),
            _ => Choice { target: Some(f), why: "fixed spot on this monitor".into() },
        };
    }
    let pair_fits = crate::glide::pair_fits(m);
    let allowed = |s: Spot| s.orientation() == Orientation::Horizontal || pair_fits;
    let min = SPOTS.iter().filter(|s| allowed(**s)).map(|s| scores[idx(*s)]).fold(f32::INFINITY, f32::min);
    let min = if min.is_finite() { min } else { 0.0 };
    // Among the spots within `tie` of the lowest, the first in TIE_ORDER wins (bottom middle first).
    let best = TIE_ORDER.iter().copied().find(|s| allowed(*s) && scores[idx(*s)] <= min + p.tie).unwrap_or(Spot::BottomMiddle);
    let best_score = scores[idx(best)];
    let (target, reason) = if min >= p.all_busy {
        (Spot::BottomMiddle, format!("fully busy (best {min:.2} >= {:.2})", p.all_busy))
    } else if best == Spot::BottomMiddle && min < best_score {
        (best, format!("tie goes to bottom-middle ({best_score:.2} vs {min:.2})"))
    } else {
        (best, format!("best {} {best_score:.2}", best.name()))
    };
    let Some(cur) = current else {
        return Choice { target: Some(target), why: format!("arriving: {reason}") };
    };
    if cur == target {
        return stay(format!("already there ({reason})"));
    }
    if min >= p.all_busy {
        return Choice { target: Some(target), why: reason };
    }
    let (now, then) = (scores[idx(cur)], scores[idx(target)]);
    if !allowed(cur) || now - then > p.hysteresis {
        Choice { target: Some(target), why: format!("{reason} beats {} {now:.2} by {:.2} > {:.2}", cur.name(), now - then, p.hysteresis) }
    } else {
        stay(format!("{reason} beats {} {now:.2} by only {:.2} <= {:.2}", cur.name(), now - then, p.hysteresis))
    }
}

/// The dock's capsules plus the never-move margin (8 px): the pointer inside counts as over the dock.
pub fn near_dock(c: &Rect) -> Rect {
    let m = 8.0;
    Rect::new(c.x - m, c.y - m, c.w + 2.0 * m, c.h + 2.0 * m)
}

/// The never-move rules (SPEC-M2 #1): the pointer over the dock (its capsules, `glide::capsule_on_screen`, plus a
/// small margin), the search panel open, or a drag running (T17, [`set_drag`]).
pub fn blocked(pointer: Option<(i32, i32)>, capsule: Option<Rect>, search_open: bool, drag: bool) -> Option<&'static str> {
    if drag {
        return Some("a drag is running");
    }
    if search_open {
        return Some("the search panel is open");
    }
    if let (Some((x, y)), Some(c)) = (pointer, capsule)
        && contains_point(&near_dock(&c), x as f64, y as f64)
    {
        return Some("the pointer is over the dock");
    }
    None
}

// --- timing ----------------------------------------------------------------------------------------------------------

/// What the worker should do now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Re-check the dock's monitor; the window event that triggered it.
    Evaluate(&'static str),
    /// The pointer has stayed on another monitor for the dwell: follow it.
    Follow,
}

/// The worker's deadlines, pure. Every deadline is a one-shot; with nothing pending, [`Scheduler::next_deadline`] is
/// None and the worker blocks until a message arrives.
#[derive(Debug, Default)]
pub struct Scheduler {
    /// A debounced evaluation: when it is due and what triggered it (the latest event).
    pending: Option<(Instant, &'static str)>,
    /// The first window event of the pending burst (the [`MAX_WAIT`] cap counts from it).
    burst: Option<Instant>,
    /// An evaluation was skipped because the pointer was over the dock or search was open (T19, T15 gap 2): when that
    /// clears, evaluate once.
    blocked: Option<&'static str>,
    /// When the pointer left the dock's monitor (None: it is on the dock's monitor).
    away_since: Option<Instant>,
    /// A follow came due but was blocked: wait for the next pointer event instead of spinning on a past deadline.
    follow_held: bool,
    last_move: Option<Instant>,
}

impl Scheduler {
    /// A window event on the dock's monitor: (re)start the debounce, but never past [`MAX_WAIT`] after the burst's
    /// first event.
    pub fn window_event(&mut self, now: Instant, trigger: &'static str) {
        let first = *self.burst.get_or_insert(now);
        self.pending = Some(((now + DEBOUNCE).min(first + MAX_WAIT), trigger));
    }
    /// The evaluation for `trigger` was skipped by a block that can clear (pointer over the dock, search open).
    pub fn blocked_eval(&mut self, trigger: &'static str) {
        self.blocked = Some(trigger);
    }
    /// A block cleared: if an evaluation was skipped meanwhile, schedule one (debounced as usual). Otherwise nothing.
    pub fn block_cleared(&mut self, now: Instant) {
        if self.blocked.take().is_some() {
            self.window_event(now, "block cleared");
        }
    }
    #[cfg(test)]
    pub fn awaiting_unblock(&self) -> bool {
        self.blocked.is_some()
    }
    /// The pointer is off the dock's monitor (or moved again while away): arm the dwell once, and re-try a held one.
    pub fn pointer_away(&mut self, now: Instant) {
        self.away_since.get_or_insert(now);
        self.follow_held = false;
    }
    /// The pointer is back on the dock's monitor: a short crossing does nothing.
    pub fn pointer_back(&mut self) {
        self.away_since = None;
        self.follow_held = false;
    }
    /// The follow was blocked (search open, drag): keep it armed until the next pointer event.
    pub fn hold_follow(&mut self) {
        self.follow_held = true;
    }
    #[cfg(test)]
    pub fn dwelling(&self) -> bool {
        self.away_since.is_some()
    }
    fn cooldown_end(&self) -> Option<Instant> {
        self.last_move.map(|t| t + COOLDOWN)
    }
    /// The next one-shot to wait for, or None (block until a message).
    pub fn next_deadline(&self) -> Option<Instant> {
        let follow = self.away_since.filter(|_| !self.follow_held).map(|t| t + FOLLOW_DWELL);
        let eval = self.pending.map(|p| p.0);
        let d = match (follow, eval) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }?;
        Some(self.cooldown_end().map_or(d, |c| d.max(c)))
    }
    /// The action due at `now`, if any. A follow wins over an evaluation; both wait out the cooldown.
    pub fn due(&mut self, now: Instant) -> Option<Action> {
        if self.cooldown_end().is_some_and(|c| now < c) {
            return None;
        }
        if let Some(t) = self.away_since
            && !self.follow_held
            && now >= t + FOLLOW_DWELL
        {
            return Some(Action::Follow);
        }
        if let Some((t, trigger)) = self.pending
            && now >= t
        {
            self.pending = None;
            self.burst = None;
            return Some(Action::Evaluate(trigger));
        }
        None
    }
    /// The dock moved on its monitor: start the cooldown.
    pub fn moved(&mut self, now: Instant) {
        self.last_move = Some(now);
    }
    /// The dock followed the pointer (or the follow found nothing to do): disarm, drop the pending evaluation (the
    /// follow just chose on the new monitor), and start the cooldown if it moved.
    pub fn followed(&mut self, now: Instant, moved: bool) {
        self.away_since = None;
        self.follow_held = false;
        self.pending = None;
        self.burst = None;
        self.blocked = None; // the dock's monitor changed: the follow just chose there
        if moved {
            self.moved(now);
        }
    }
}

// --- the log line ----------------------------------------------------------------------------------------------------

fn short(spot: Spot) -> &'static str {
    match spot {
        Spot::BottomLeft => "BL",
        Spot::BottomMiddle => "BM",
        Spot::BottomRight => "BR",
        Spot::TopLeft => "TL",
        Spot::TopMiddle => "TM",
        Spot::TopRight => "TR",
        Spot::LeftMiddle => "LM",
        Spot::RightMiddle => "RM",
    }
}

/// `BL .12 BM .40 ...` (no pixels, only the eight numbers).
pub fn fmt_scores(s: &[f32; 8]) -> String {
    SPOTS.iter().zip(s).map(|(spot, v)| format!("{} {v:.2}", short(*spot))).collect::<Vec<_>>().join(" ")
}

// --- the T17 seam and the commands -----------------------------------------------------------------------------------

static DRAG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// T17 sets this while the user drags the dock: no automatic move meanwhile.
pub fn set_drag(on: bool) {
    DRAG.store(on, std::sync::atomic::Ordering::SeqCst);
}

/// T17: evaluate the dock's monitor once now (after the debounce), as a window event would. Used when the menu turns
/// Auto placement back on, so the dock doesn't wait for the next window change. No-op before `init`.
pub fn reevaluate(trigger: &'static str) {
    #[cfg(windows)]
    win::send(win::Msg::Window(trigger));
    #[cfg(not(windows))]
    let _ = trigger;
}

fn dragging() -> bool {
    DRAG.load(std::sync::atomic::Ordering::SeqCst)
}

/// Starts the placement watchers: the WinEvent hook thread and the worker. Not during `DRIFTBAR_PLACE_TEST` (the test
/// drives the dock itself).
pub fn init(app: &AppHandle) {
    if std::env::var("DRIFTBAR_PLACE_TEST").is_ok_and(|v| v == "1") {
        crate::config::log("placement: off during the place test");
        return;
    }
    #[cfg(windows)]
    win::start(app);
    #[cfg(not(windows))]
    let _ = app;
}

/// The `placement` config key (per-monitor auto / fixed), for the page's Auto placement menu (T17) and debugging.
#[tauri::command]
fn placement_config() -> serde_json::Value {
    serde_json::to_value(crate::config::placement()).unwrap_or(serde_json::Value::Null)
}

pub fn handler() -> impl Fn(Invoke) -> bool + Send + Sync + 'static {
    tauri::generate_handler![placement_config]
}

// --- Win32 -----------------------------------------------------------------------------------------------------------

#[cfg(windows)]
mod win {
    use super::*;
    use crate::config::log;
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use std::sync::mpsc::{self, RecvTimeoutError, Sender};
    use std::sync::{Mutex, OnceLock};
    use tauri::Manager;
    use win32::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
    use win32::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
    use win32::Win32::System::Threading::GetCurrentProcessId;
    use win32::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
    use win32::Win32::UI::WindowsAndMessaging::{
        CHILDID_SELF, DispatchMessageW, EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_SHOW, EVENT_SYSTEM_FOREGROUND,
        EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZESTART, EnumWindows, GA_ROOT,
        GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetClassNameW, GetCursorPos, GetForegroundWindow, GetMessageW, GetWindowDisplayAffinity,
        GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible, MSG, OBJID_CURSOR, OBJID_WINDOW,
        SetWindowDisplayAffinity, TranslateMessage, WDA_EXCLUDEFROMCAPTURE, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WS_CAPTION,
        WS_CHILD, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    };

    pub(super) enum Msg {
        Window(&'static str),
        Away,
        Back,
        /// A block that skipped an evaluation cleared (the pointer left the dock, search closed).
        Unblocked,
    }

    /// What the hook thread watches after an evaluation was blocked, on the cursor events it already gets (no timer).
    #[derive(Clone, Copy)]
    enum Unblock {
        /// The pointer was over the dock: these bounds (with the never-move margin).
        Pointer(Rect),
        /// The search panel was open.
        Search,
    }

    static UNBLOCK: Mutex<Option<Unblock>> = Mutex::new(None);

    fn set_unblock(u: Option<Unblock>) {
        *UNBLOCK.lock().unwrap_or_else(|e| e.into_inner()) = u;
    }

    /// Hook thread, on a cursor event: the watched block cleared? Then stop watching and tell the worker.
    fn check_unblock(x: i32, y: i32) {
        let mut g = UNBLOCK.lock().unwrap_or_else(|e| e.into_inner());
        let cleared = match *g {
            None => return,
            Some(Unblock::Pointer(r)) => !contains_point(&r, x as f64, y as f64),
            Some(Unblock::Search) => !search_open(),
        };
        if cleared {
            *g = None;
            drop(g);
            send(Msg::Unblocked);
        }
    }

    static TX: OnceLock<Mutex<Sender<Msg>>> = OnceLock::new();
    /// The dock monitor's bounds as the hook thread sees them (physical px). Updated at every evaluation, on every
    /// move we request (the target's bounds, at once), and when the worker finds it stale.
    static DOCK_BOUNDS: Mutex<Option<Rect>> = Mutex::new(None);
    /// The hook thread's view: the pointer is off the dock's monitor.
    static AWAY: AtomicBool = AtomicBool::new(false);
    /// A follow is held: send the next cursor event while away.
    static RETRY: AtomicBool = AtomicBool::new(false);
    /// Inside a user's move / size loop: its LOCATIONCHANGE flood is ignored; MOVESIZEEND triggers.
    static IN_MOVESIZE: AtomicBool = AtomicBool::new(false);
    static SEARCH_HWND: AtomicIsize = AtomicIsize::new(0);
    /// The widest horizontal dock seen at rest (logical px), for the spot areas.
    static DOCK_W: Mutex<f64> = Mutex::new(DOCK_SIZE.0);

    pub(super) fn send(m: Msg) {
        if let Some(tx) = TX.get() {
            let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send(m);
        }
    }

    fn set_dock_bounds(r: Option<Rect>) {
        *DOCK_BOUNDS.lock().unwrap_or_else(|e| e.into_inner()) = r;
    }

    fn dock_bounds() -> Option<Rect> {
        *DOCK_BOUNDS.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// This thread's CPU time so far (user + kernel), ms. Ticks every 15.6 ms, so one evaluation reads 0, 15.6 or 31.2.
    fn thread_cpu_ms() -> f64 {
        use win32::Win32::Foundation::FILETIME;
        use win32::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};
        let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        if unsafe { GetThreadTimes(GetCurrentThread(), &mut c, &mut e, &mut k, &mut u) }.is_err() {
            return 0.0;
        }
        let t = |f: FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 10_000.0;
        t(k) + t(u)
    }

    fn cursor() -> Option<(i32, i32)> {
        let mut p = POINT::default();
        unsafe { GetCursorPos(&mut p) }.ok().map(|_| (p.x, p.y))
    }

    fn rect_of(r: RECT) -> Rect {
        Rect::new(r.left as f64, r.top as f64, (r.right - r.left) as f64, (r.bottom - r.top) as f64)
    }

    fn class_of(hwnd: HWND) -> String {
        let mut buf = [0u16; 64];
        let n = unsafe { GetClassNameW(hwnd, &mut buf) };
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }

    /// A real app window: top-level, not a tool window or child, captioned or an app window, at least 100 px.
    fn app_window(hwnd: HWND) -> Option<Rect> {
        unsafe {
            if GetAncestor(hwnd, GA_ROOT) != hwnd {
                return None;
            }
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if style & WS_CHILD.0 != 0 || ex & WS_EX_TOOLWINDOW.0 != 0 {
                return None;
            }
            if style & WS_CAPTION.0 != WS_CAPTION.0 && ex & WS_EX_APPWINDOW.0 == 0 {
                return None;
            }
            let mut r = RECT::default();
            GetWindowRect(hwnd, &mut r).ok()?;
            let r = rect_of(r);
            (r.w >= 100.0 && r.h >= 100.0).then_some(r)
        }
    }

    fn on_dock_monitor(r: &Rect) -> bool {
        dock_bounds().is_none_or(|b| contains_point(&b, r.cx(), r.cy()))
    }

    unsafe extern "system" fn on_event(_h: HWINEVENTHOOK, event: u32, hwnd: HWND, id_object: i32, id_child: i32, _t: u32, _ms: u32) {
        if event == EVENT_OBJECT_LOCATIONCHANGE && id_object == OBJID_CURSOR.0 {
            let Some(b) = dock_bounds() else { return };
            let Some((x, y)) = cursor() else { return };
            check_unblock(x, y);
            if contains_point(&b, x as f64, y as f64) {
                if AWAY.swap(false, Ordering::SeqCst) {
                    send(Msg::Back);
                }
            } else if !AWAY.swap(true, Ordering::SeqCst) || RETRY.swap(false, Ordering::SeqCst) {
                send(Msg::Away);
            }
            return;
        }
        if id_object != OBJID_WINDOW.0 || id_child != CHILDID_SELF as i32 {
            return;
        }
        let trigger = match event {
            EVENT_SYSTEM_MOVESIZESTART => {
                IN_MOVESIZE.store(true, Ordering::SeqCst);
                return;
            }
            EVENT_SYSTEM_MOVESIZEEND => {
                IN_MOVESIZE.store(false, Ordering::SeqCst);
                // A window moved off the dock's monitor frees it too: no monitor filter here.
                if app_window(hwnd).is_some() {
                    send(Msg::Window("move/size end"));
                }
                return;
            }
            EVENT_SYSTEM_FOREGROUND => "foreground",
            EVENT_OBJECT_SHOW => "window shown",
            EVENT_OBJECT_HIDE => "window hidden",
            EVENT_SYSTEM_MINIMIZESTART => "minimized",
            EVENT_SYSTEM_MINIMIZEEND => "restored",
            EVENT_OBJECT_LOCATIONCHANGE => {
                // Maximize / restore / snap / a programmatic move of an app window (outside a user's move-size loop,
                // whose end triggers instead). Any app window, not only the foreground one: a window can be moved
                // without being activated. The debounce absorbs the per-frame flood of an animated move.
                if IN_MOVESIZE.load(Ordering::SeqCst) {
                    return;
                }
                if hwnd == unsafe { GetForegroundWindow() } { "foreground moved" } else { "window moved" }
            }
            _ => return,
        };
        if event == EVENT_OBJECT_SHOW && !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            return;
        }
        if let Some(r) = app_window(hwnd)
            && on_dock_monitor(&r)
        {
            send(Msg::Window(trigger));
        }
    }

    fn hook_thread() {
        unsafe {
            let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
            for (a, b) in [
                (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
                (EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND),
                (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
                (EVENT_OBJECT_SHOW, EVENT_OBJECT_HIDE),
                (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
            ] {
                if SetWinEventHook(a, b, None, Some(on_event), 0, 0, flags).is_invalid() {
                    log(&format!("placement: ERROR SetWinEventHook {a:#x}..{b:#x} failed"));
                }
            }
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    /// Excludes the dock and the search panel from screen capture (main thread), and logs the readback.
    fn exclude_from_capture(app: &AppHandle) {
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            for label in ["dock", "search"] {
                let Some(w) = handle.get_webview_window(label) else {
                    log(&format!("placement: no {label} window to exclude from capture"));
                    continue;
                };
                let Ok(hwnd) = w.hwnd() else { continue };
                let hwnd = HWND(hwnd.0);
                if label == "search" {
                    SEARCH_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
                }
                let set = unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) };
                let mut got = 0u32;
                let read = unsafe { GetWindowDisplayAffinity(hwnd, &mut got) };
                log(&format!(
                    "placement: {label} excluded from capture: set {} / readback {:#x} ({})",
                    if set.is_ok() { "ok".to_string() } else { format!("{set:?}") },
                    got,
                    if read.is_ok() && got == WDA_EXCLUDEFROMCAPTURE.0 { "EXCLUDED" } else { "NOT excluded" }
                ));
            }
        });
    }

    fn search_open() -> bool {
        let h = SEARCH_HWND.load(Ordering::SeqCst);
        h != 0 && unsafe { IsWindowVisible(HWND(h as *mut _)) }.as_bool()
    }

    /// Every visible app window (other processes only), with its monitor. Cloaked, minimized, tool, desktop and
    /// taskbar windows are skipped; the rect is the DWM frame (no invisible resize borders).
    fn visible_windows(monitors: &[Monitor]) -> Vec<WindowRect> {
        unsafe extern "system" fn collect(hwnd: HWND, lp: LPARAM) -> win32::core::BOOL {
            let v = unsafe { &mut *(lp.0 as *mut Vec<HWND>) };
            v.push(hwnd);
            true.into()
        }
        let mut all: Vec<HWND> = Vec::new();
        unsafe {
            let _ = EnumWindows(Some(collect), LPARAM(&mut all as *mut _ as isize));
        }
        let me = unsafe { GetCurrentProcessId() };
        let mut out = Vec::new();
        for hwnd in all {
            unsafe {
                if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                    continue;
                }
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if pid == me {
                    continue;
                }
                let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                if ex & WS_EX_TOOLWINDOW.0 != 0 {
                    continue;
                }
                let mut cloaked = 0u32;
                if DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4).is_ok() && cloaked != 0 {
                    continue;
                }
                if matches!(class_of(hwnd).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
                    continue;
                }
                let mut r = RECT::default();
                if DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, size_of::<RECT>() as u32).is_err() {
                    continue;
                }
                let rect = rect_of(r);
                if rect.w < 50.0 || rect.h < 50.0 {
                    continue;
                }
                let Some(i) = crate::glide::monitor_of(&rect, monitors) else { continue };
                let mb = monitors[i].bounds;
                let covered = (rect.right().min(mb.right()) - rect.x.max(mb.x)).max(0.0) * (rect.bottom().min(mb.bottom()) - rect.y.max(mb.y)).max(0.0);
                out.push(WindowRect { rect, monitor: monitors[i].id.clone(), fills: covered >= 0.9 * mb.w * mb.h });
            }
        }
        out
    }

    fn name_of(monitors: &[Monitor], id: &str) -> String {
        monitors.iter().position(|m| m.id == id).map_or_else(|| "m?".into(), |i| format!("m{i}"))
    }

    /// The widest horizontal dock seen at rest, from the last placement event (not the pill).
    fn horizontal_size() -> (f64, f64) {
        let mut w = DOCK_W.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ev) = crate::glide::snapshot()
            && ev.orientation == Orientation::Horizontal
            && ev.shapes.main.w >= 200.0
        {
            *w = ev.shapes.main.w;
        }
        (*w, DOCK_SIZE.1)
    }

    /// The scores on `m`: capture, overlap and combined, plus the capture's wall time. A failed capture scores 0
    /// (free) and is logged; the overlap still counts.
    fn score(m: &Monitor, horizontal: (f64, f64), windows: &[WindowRect], p: &Params) -> ([f32; 8], [f32; 8], [f32; 8], f64, f64) {
        let sp = crate::capture::ScoreParams::default();
        let t0 = Instant::now();
        let c0 = thread_cpu_ms();
        let rects = padded_rects(m, horizontal, sp.pad);
        let strips = strips(&rects);
        let thumbs: Vec<Option<crate::capture::Thumb>> = strips
            .iter()
            .map(|s| crate::capture::capture_rect((s.x.round() as i32, s.y.round() as i32, s.w.round() as i32, s.h.round() as i32), strip_cells(s, m)))
            .collect();
        let capture: [f32; 8] = std::array::from_fn(|i| {
            let g = STRIP[i];
            thumbs[g].as_ref().map_or(0.0, |t| {
                let (x0, y0, x1, y1) = frac_in(&rects[i], &strips[g]);
                crate::capture::region_score(t, x0, y0, x1, y1, &sp)
            })
        });
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        let cpu = thread_cpu_ms() - c0;
        drop(thumbs);
        let ov = overlaps(m, horizontal, windows, p.background);
        (combine(&capture, &ov, p), capture, ov, ms, cpu)
    }

    struct Worker {
        app: AppHandle,
        sched: Scheduler,
        p: Params,
        /// Why the current follow is held (logged once per reason).
        held: Option<&'static str>,
    }

    impl Worker {
        fn current(&self, monitors: &[Monitor]) -> Option<(Placement, Monitor)> {
            let ev = crate::glide::snapshot()?;
            let m = monitors.iter().find(|m| m.id == ev.monitor)?.clone();
            Some((Placement::new(ev.monitor, ev.spot), m))
        }

        fn place(&mut self, m: &Monitor, spot: Spot) {
            set_dock_bounds(Some(m.bounds)); // at once: else the hook sees the pointer "away" from the old monitor
            crate::dock_state::place(&self.app, &m.id, spot);
        }

        fn evaluate(&mut self, trigger: &'static str) {
            let monitors = crate::windows::monitors();
            let Some((cur, m)) = self.current(&monitors) else { return };
            set_dock_bounds(Some(m.bounds));
            let name = name_of(&monitors, &m.id);
            let head = format!("placement: eval ({trigger}) {name} {}", cur.spot.name());
            let capsule = crate::glide::capsule_on_screen();
            let (search, drag) = (search_open(), dragging());
            if let Some(why) = blocked(cursor(), capsule, search, drag) {
                log(&format!("{head} | stay: {why}"));
                // T19: the pointer over the dock or search open clear by themselves; evaluate once when they do. (A
                // drag ends in a Fixed save or a cancel home, and its own end re-checks nothing.)
                if !drag {
                    self.sched.blocked_eval(trigger);
                    set_unblock(Some(if search { Unblock::Search } else { Unblock::Pointer(capsule.map_or(m.bounds, |c| near_dock(&c))) }));
                }
                return;
            }
            if let Some(f) = fixed_spot(&crate::config::placement(), &m.id) {
                // T17: Fixed never captures. The dock stays, or goes back to the spot (it starts at bottom middle).
                match choose(&m, &[0.0; 8], Some(cur.spot), Some(f), &self.p).target {
                    Some(spot) => {
                        log(&format!("{head} | MOVE to {}: fixed on this monitor (no capture)", spot.name()));
                        self.place(&m, spot);
                        self.sched.moved(Instant::now());
                    }
                    None => log(&format!("{head} | stay: fixed on this monitor at {} (no capture)", f.name())),
                }
                return;
            }
            let horizontal = horizontal_size();
            let windows = visible_windows(&monitors);
            let (scores, cap, ov, ms, cpu) = score(&m, horizontal, &windows, &self.p);
            let c = choose(&m, &scores, Some(cur.spot), None, &self.p);
            let tail = format!("score {} | capture {} | overlap {} | {} windows, capture+score {ms:.1} ms wall / {cpu:.1} ms CPU", fmt_scores(&scores), fmt_scores(&cap), fmt_scores(&ov), windows.len());
            match c.target {
                Some(spot) => {
                    log(&format!("{head} | {tail} | MOVE to {}: {}", spot.name(), c.why));
                    self.place(&m, spot);
                    self.sched.moved(Instant::now());
                }
                None => log(&format!("{head} | {tail} | stay: {}", c.why)),
            }
        }

        /// Holds a follow until the next pointer event (never a spin on a past deadline). Logs once per hold reason.
        fn hold(&mut self, why: &'static str) {
            if self.held != Some(why) {
                log(&format!("placement: follow held: {why} (re-tried on the next pointer move; logged once)"));
                self.held = Some(why);
            }
            self.sched.hold_follow();
            RETRY.store(true, Ordering::SeqCst);
        }

        fn follow(&mut self) {
            // The cheap checks first: a held follow re-tries on every pointer move.
            if let Some(why) = blocked(None, None, search_open(), dragging()) {
                return self.hold(why);
            }
            // GetCursorPos fails off the input desktop (lock screen, UAC, Ctrl+Alt+Del).
            let Some((x, y)) = cursor() else { return self.hold("the cursor can't be read (secure desktop?)") };
            self.held = None;
            let monitors = crate::windows::monitors();
            let Some((cur, dock_m)) = self.current(&monitors) else {
                self.sched.followed(Instant::now(), false);
                return;
            };
            let Some(target) = monitors.iter().find(|m| contains_point(&m.bounds, x as f64, y as f64)).cloned() else {
                return self.hold("the pointer is on no known monitor");
            };
            if target.id == dock_m.id {
                // The pointer came back without a Back event (or the cache was stale): nothing to follow.
                set_dock_bounds(Some(dock_m.bounds));
                self.sched.followed(Instant::now(), false);
                return;
            }
            let head = format!("placement: eval (follow: pointer {} ms on {}) {} {} -> {}", FOLLOW_DWELL.as_millis(), name_of(&monitors, &target.id), name_of(&monitors, &cur.monitor), cur.spot.name(), name_of(&monitors, &target.id));
            let fixed = fixed_spot(&crate::config::placement(), &target.id);
            let c = if fixed.is_some() {
                log(&format!("{head} | fixed spot there (no capture)"));
                choose(&target, &[0.0; 8], None, fixed, &self.p)
            } else {
                let horizontal = horizontal_size();
                let windows = visible_windows(&monitors);
                let (scores, cap, ov, ms, cpu) = score(&target, horizontal, &windows, &self.p);
                let c = choose(&target, &scores, None, None, &self.p);
                log(&format!(
                    "{head} | score {} | capture {} | overlap {} | {} windows, capture+score {ms:.1} ms wall / {cpu:.1} ms CPU | MOVE to {}: {}",
                    fmt_scores(&scores),
                    fmt_scores(&cap),
                    fmt_scores(&ov),
                    windows.len(),
                    c.target.map_or("-", |s| s.name()),
                    c.why
                ));
                c
            };
            let moved = c.target.is_some();
            if let Some(spot) = c.target {
                self.place(&target, spot);
            }
            self.sched.followed(Instant::now(), moved);
        }

        /// The pointer left the cached dock monitor: check against the real dock monitor before arming.
        fn away(&mut self) {
            let monitors = crate::windows::monitors();
            if let (Some((_, m)), Some((x, y))) = (self.current(&monitors), cursor())
                && contains_point(&m.bounds, x as f64, y as f64)
            {
                set_dock_bounds(Some(m.bounds)); // stale cache (someone else moved the dock)
                AWAY.store(false, Ordering::SeqCst);
                self.sched.pointer_back();
                return;
            }
            self.sched.pointer_away(Instant::now());
        }

        fn run(mut self, rx: mpsc::Receiver<Msg>) {
            loop {
                let msg = match self.sched.next_deadline() {
                    None => match rx.recv() {
                        Ok(m) => Some(m),
                        Err(_) => return,
                    },
                    Some(d) => match rx.recv_timeout(d.saturating_duration_since(Instant::now())) {
                        Ok(m) => Some(m),
                        Err(RecvTimeoutError::Timeout) => None,
                        Err(RecvTimeoutError::Disconnected) => return,
                    },
                };
                match msg {
                    Some(Msg::Window(t)) => self.sched.window_event(Instant::now(), t),
                    Some(Msg::Away) => self.away(),
                    Some(Msg::Back) => {
                        self.sched.pointer_back();
                        self.held = None;
                    }
                    Some(Msg::Unblocked) => self.sched.block_cleared(Instant::now()),
                    None => {}
                }
                while let Some(action) = self.sched.due(Instant::now()) {
                    match action {
                        Action::Evaluate(t) => self.evaluate(t),
                        Action::Follow => self.follow(),
                    }
                    if self.sched.next_deadline().is_some_and(|d| d > Instant::now()) {
                        break;
                    }
                }
            }
        }
    }

    pub fn start(app: &AppHandle) {
        let (tx, rx) = mpsc::channel();
        if TX.set(Mutex::new(tx)).is_err() {
            return;
        }
        exclude_from_capture(app);
        let worker = Worker { app: app.clone(), sched: Scheduler::default(), p: Params::default(), held: None };
        let spawned = std::thread::Builder::new().name("driftbar-placement".into()).spawn(move || worker.run(rx)).is_ok()
            && std::thread::Builder::new().name("driftbar-placement-hooks".into()).spawn(hook_thread).is_ok();
        // The dock monitor's bounds before the first evaluation: the primary until the first placement event.
        let monitors = crate::windows::monitors();
        let dock = crate::glide::snapshot().and_then(|e| monitors.iter().find(|m| m.id == e.monitor).map(|m| m.bounds));
        set_dock_bounds(dock.or_else(|| monitors.iter().find(|m| m.primary).map(|m| m.bounds)));
        log(&format!(
            "placement: watching window events (debounce {} ms, max wait {} ms, cooldown {} ms, follow dwell {} ms){}",
            DEBOUNCE.as_millis(),
            MAX_WAIT.as_millis(),
            COOLDOWN.as_millis(),
            FOLLOW_DWELL.as_millis(),
            if spawned { "" } else { " | ERROR a thread failed to start" }
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::MonitorPlacement;

    /// Jason's monitors: m0 1920×1080 at 100% (taskbar-less work area), m1 2880×1800 at 175% to its left.
    fn m0() -> Monitor {
        Monitor { id: "m0".into(), bounds: Rect::new(0.0, 0.0, 1920.0, 1080.0), work: Rect::new(0.0, 0.0, 1920.0, 1080.0), scale: 1.0, primary: true }
    }
    fn m1() -> Monitor {
        Monitor { id: "m1".into(), bounds: Rect::new(-2880.0, -435.0, 2880.0, 1800.0), work: Rect::new(-2880.0, -435.0, 2880.0, 1800.0), scale: 1.75, primary: false }
    }
    fn short_monitor() -> Monitor {
        Monitor { id: "s".into(), bounds: Rect::new(0.0, 0.0, 1366.0, 768.0), work: Rect::new(0.0, 0.0, 1366.0, 728.0), scale: 1.0, primary: true }
    }
    fn win(rect: Rect, monitor: &str, fills: bool) -> WindowRect {
        WindowRect { rect, monitor: monitor.into(), fills }
    }
    fn i(s: Spot) -> usize {
        idx(s)
    }
    fn with(base: f32, set: &[(Spot, f32)]) -> [f32; 8] {
        let mut s = [base; 8];
        for (spot, v) in set {
            s[i(*spot)] = *v;
        }
        s
    }
    const P: Params = Params { hysteresis: 0.15, tie: 0.03, all_busy: 0.8, capture_weight: 0.5, background: 0.6 };

    #[test]
    fn spot_capsules_are_the_real_dock_inside_the_monitor() {
        for m in [m0(), m1()] {
            for spot in SPOTS {
                let caps = spot_capsules(&m, spot, DOCK_SIZE);
                assert_eq!(caps.len(), if spot.orientation() == Orientation::Vertical { 2 } else { 1 }, "{spot:?}");
                for c in &caps {
                    assert!(m.bounds.contains(c), "{spot:?} {c:?} outside {:?}", m.bounds);
                }
            }
        }
        // Bottom middle on m0 is M1's place: 760 × 56 centred, 12 px above the work area's bottom.
        let bm = spot_capsules(&m0(), Spot::BottomMiddle, DOCK_SIZE)[0];
        assert_eq!(bm, Rect::new(580.0, 1012.0, 760.0, 56.0));
        // The side spot is option B's pair at 175%: 56 × 762 logical tall in all.
        let rm = bounds_of(&spot_capsules(&m1(), Spot::RightMiddle, DOCK_SIZE));
        assert!((rm.h - (ISLAND.1 + ISLAND_GAP + MAIN_V.1) * 1.75).abs() < 0.01 && (rm.w - 56.0 * 1.75).abs() < 0.01, "{rm:?}");
    }

    #[test]
    fn the_capture_grabs_four_strips_that_hold_every_padded_spot() {
        let r = padded_rects(&m0(), DOCK_SIZE, 0.5);
        // Bottom middle: 580..1340 × 1012..1068, padded by 28 px, clipped at the monitor's bottom.
        assert_eq!(r[i(Spot::BottomMiddle)], Rect::new(552.0, 984.0, 816.0, 96.0));
        for m in [m0(), m1()] {
            let r = padded_rects(&m, DOCK_SIZE, 0.5);
            let s = strips(&r);
            for k in 0..8 {
                assert!(m.bounds.contains(&r[k]), "{k} {:?}", r[k]);
                assert!(s[STRIP[k]].contains(&r[k]), "{k}");
                let (x0, y0, x1, y1) = frac_in(&r[k], &s[STRIP[k]]);
                assert!(x0 >= -1e-4 && y0 >= -1e-4 && x1 <= 1.0001 && y1 <= 1.0001 && x0 < x1 && y0 < y1, "{k} {x0} {y0} {x1} {y1}");
            }
            // Far fewer pixels than the whole monitor.
            let area: f64 = s.iter().map(|r| r.w * r.h).sum();
            assert!(area < 0.5 * m.bounds.w * m.bounds.h, "{} of {}", area, m.bounds.w * m.bounds.h);
            // Cells as big as the 64-wide whole-monitor thumbnail's.
            assert_eq!(strip_cells(&m.bounds, &m), 64);
        }
    }

    #[test]
    fn overlap_counts_the_topmost_window_and_a_maximized_one_as_backdrop() {
        let m = m0();
        let caps = spot_capsules(&m, Spot::BottomMiddle, DOCK_SIZE);
        let left_half = win(Rect::new(0.0, 0.0, 960.0, 1080.0), "m0", false);
        let o = overlap(&caps, &[&left_half], 0.6);
        assert!((o - 0.5).abs() < 0.06, "{o}");
        assert_eq!(overlap(&caps, &[], 0.6), 0.0);
        // A maximized window alone: the backdrop weight everywhere.
        let maxed = win(m.bounds, "m0", true);
        assert!((overlap(&caps, &[&maxed], 0.6) - 0.6).abs() < 1e-6);
        // A window on top of it counts fully where it is...
        let o = overlap(&caps, &[&left_half, &maxed], 0.6);
        assert!((o - 0.8).abs() < 0.04, "{o}");
        // ...but not when it is behind the maximized one (topmost decides).
        assert!((overlap(&caps, &[&maxed, &left_half], 0.6) - 0.6).abs() < 1e-6);
    }

    #[test]
    fn a_windowed_black_video_over_a_maximized_app_counts_as_busy() {
        // Protected video captures black (capture 0 everywhere); its window sits low on m0, over a maximized app.
        let m = m0();
        let video = win(Rect::new(300.0, 600.0, 1320.0, 480.0), "m0", false);
        let maxed = win(m.bounds, "m0", true);
        let ov = overlaps(&m, DOCK_SIZE, &[video, maxed], 0.6);
        let s = combine(&[0.0; 8], &ov, &P);
        assert!(s[i(Spot::BottomMiddle)] > s[i(Spot::TopMiddle)] + 0.15, "{s:?}");
        assert_eq!(choose(&m, &s, Some(Spot::BottomMiddle), None, &P).target, Some(Spot::TopMiddle));
    }

    #[test]
    fn combine_weights_capture_and_overlap() {
        let s = combine(&[1.0; 8], &[0.0; 8], &P);
        assert!(s.iter().all(|v| (*v - 0.5).abs() < 1e-6));
        let s = combine(&with(0.0, &[(Spot::TopLeft, 0.4)]), &with(0.0, &[(Spot::TopLeft, 0.8)]), &P);
        assert!((s[i(Spot::TopLeft)] - 0.6).abs() < 1e-6);
    }

    #[test]
    fn the_lowest_score_wins() {
        let s = with(0.5, &[(Spot::TopRight, 0.1), (Spot::LeftMiddle, 0.2)]);
        assert_eq!(choose(&m0(), &s, Some(Spot::BottomMiddle), None, &P).target, Some(Spot::TopRight));
        assert_eq!(choose(&m0(), &s, None, None, &P).target, Some(Spot::TopRight));
    }

    #[test]
    fn ties_and_a_fully_busy_screen_go_to_bottom_middle() {
        // A tie (within 0.03) goes to bottom middle.
        let s = with(0.5, &[(Spot::TopRight, 0.10), (Spot::BottomMiddle, 0.12)]);
        assert_eq!(choose(&m0(), &s, None, None, &P).target, Some(Spot::BottomMiddle));
        assert_eq!(choose(&m0(), &s, Some(Spot::BottomMiddle), None, &P).target, None);
        // All free: bottom middle (every spot ties).
        assert_eq!(choose(&m0(), &[0.0; 8], None, None, &P).target, Some(Spot::BottomMiddle));
        assert_eq!(choose(&m0(), &[0.0; 8], Some(Spot::BottomMiddle), None, &P).target, None);
        // Fully busy: bottom middle, even from a spot that is a little freer than it.
        let busy = with(0.9, &[(Spot::TopLeft, 0.82), (Spot::BottomMiddle, 0.95)]);
        let c = choose(&m0(), &busy, Some(Spot::TopLeft), None, &P);
        assert_eq!(c.target, Some(Spot::BottomMiddle), "{c:?}");
        assert!(c.why.contains("fully busy"));
        assert_eq!(choose(&m0(), &busy, Some(Spot::BottomMiddle), None, &P).target, None);
    }

    #[test]
    fn hysteresis_needs_a_clear_margin_on_the_same_monitor_only() {
        // TR beats BM by 0.10 (inside the 0.15 margin): stay.
        let s = with(0.6, &[(Spot::BottomMiddle, 0.40), (Spot::TopRight, 0.30)]);
        let c = choose(&m0(), &s, Some(Spot::BottomMiddle), None, &P);
        assert_eq!(c.target, None, "{c:?}");
        assert!(c.why.contains("by only"));
        // By 0.20: move.
        let s = with(0.6, &[(Spot::BottomMiddle, 0.50), (Spot::TopRight, 0.30)]);
        assert_eq!(choose(&m0(), &s, Some(Spot::BottomMiddle), None, &P).target, Some(Spot::TopRight));
        // And no flip back: at TR with BM now a little freer.
        let s = with(0.6, &[(Spot::BottomMiddle, 0.25), (Spot::TopRight, 0.33)]);
        assert_eq!(choose(&m0(), &s, Some(Spot::TopRight), None, &P).target, None);
        // Arriving on a monitor (a follow) there is no current spot: the best wins outright.
        let s = with(0.6, &[(Spot::BottomMiddle, 0.40), (Spot::TopRight, 0.30)]);
        assert_eq!(choose(&m1(), &s, None, None, &P).target, Some(Spot::TopRight));
    }

    #[test]
    fn side_spots_are_skipped_where_the_pair_does_not_fit() {
        let s = with(0.5, &[(Spot::LeftMiddle, 0.0), (Spot::TopLeft, 0.2)]);
        assert_eq!(choose(&short_monitor(), &s, None, None, &P).target, Some(Spot::TopLeft));
        assert_eq!(choose(&m0(), &s, None, None, &P).target, Some(Spot::LeftMiddle));
    }

    #[test]
    fn fixed_means_never_move_on_that_monitor_and_go_there_on_a_follow() {
        let mut config = PlacementConfig::new();
        config.insert("m1".into(), MonitorPlacement { mode: PlacementMode::Fixed, spot: Some(Spot::TopLeft) });
        config.insert("m0".into(), MonitorPlacement { mode: PlacementMode::Auto, spot: Some(Spot::TopRight) });
        assert_eq!(fixed_spot(&config, "m1"), Some(Spot::TopLeft));
        assert_eq!(fixed_spot(&config, "m0"), None);
        assert_eq!(fixed_spot(&config, "unknown"), None);
        let busy_here = with(0.9, &[(Spot::BottomRight, 0.0)]);
        assert_eq!(choose(&m1(), &busy_here, Some(Spot::TopLeft), Some(Spot::TopLeft), &P).target, None, "at the fixed spot: never moves");
        // T17: elsewhere on that monitor (it starts at bottom middle after a restart): back to the fixed spot.
        assert_eq!(choose(&m1(), &busy_here, Some(Spot::BottomMiddle), Some(Spot::TopLeft), &P).target, Some(Spot::TopLeft));
        assert_eq!(choose(&m1(), &busy_here, None, Some(Spot::TopLeft), &P).target, Some(Spot::TopLeft));
    }

    #[test]
    fn never_move_while_the_pointer_is_over_the_dock_search_is_open_or_a_drag_runs() {
        let dock = Some(Rect::new(580.0, 1012.0, 760.0, 56.0));
        assert_eq!(blocked(Some((900, 1040)), dock, false, false), Some("the pointer is over the dock"));
        assert_eq!(blocked(Some((575, 1008)), dock, false, false), Some("the pointer is over the dock")); // the 8 px margin
        assert_eq!(blocked(Some((900, 500)), dock, false, false), None);
        assert_eq!(blocked(None, dock, false, false), None);
        assert_eq!(blocked(Some((900, 500)), dock, true, false), Some("the search panel is open"));
        assert_eq!(blocked(Some((900, 500)), dock, false, true), Some("a drag is running"));
        set_drag(true);
        assert!(dragging());
        set_drag(false);
        assert!(!dragging());
    }

    #[test]
    fn window_events_are_debounced_300_ms() {
        let t = Instant::now();
        let mut s = Scheduler::default();
        assert_eq!(s.next_deadline(), None, "nothing pending: the worker blocks, no timer");
        s.window_event(t, "window shown");
        s.window_event(t + Duration::from_millis(200), "foreground");
        assert_eq!(s.due(t + Duration::from_millis(400)), None, "restarted by the second event");
        assert_eq!(s.next_deadline(), Some(t + Duration::from_millis(500)));
        assert_eq!(s.due(t + Duration::from_millis(500)), Some(Action::Evaluate("foreground")));
        assert_eq!(s.due(t + Duration::from_millis(600)), None);
        assert_eq!(s.next_deadline(), None);
    }

    /// T19 (T15 gap 1): an app animating its own window sends events every 50 ms without pause; the debounce alone
    /// would never fire. It still evaluates 2 s after the stream began, then again every 2 s; the cooldown still holds.
    #[test]
    fn a_continuous_event_stream_still_evaluates_every_2_s() {
        let t = Instant::now();
        let ms = |n: u64| t + Duration::from_millis(n);
        let mut s = Scheduler::default();
        let mut evals = Vec::new();
        for n in (0..=7000u64).step_by(50) {
            s.window_event(ms(n), "window moved");
            if let Some(a) = s.due(ms(n)) {
                evals.push((n, a));
            }
        }
        assert_eq!(evals, vec![(2000, Action::Evaluate("window moved")), (4050, Action::Evaluate("window moved")), (6100, Action::Evaluate("window moved"))]);
        // With a move at 2000, the next evaluation waits out the 3 s cooldown instead.
        let mut s = Scheduler::default();
        let mut evals = Vec::new();
        for n in (0..=7000u64).step_by(50) {
            s.window_event(ms(n), "window moved");
            if s.due(ms(n)).is_some() {
                evals.push(n);
                s.moved(ms(n));
            }
        }
        assert_eq!(evals, vec![2000, 5000]);
        // A short burst is still a plain 300 ms debounce.
        let mut s = Scheduler::default();
        s.window_event(ms(0), "foreground");
        assert_eq!(s.next_deadline(), Some(ms(300)));
    }

    /// T19 (T15 gap 2): an evaluation skipped because the pointer was over the dock (or search was open) runs once,
    /// debounced, when that clears. Nothing is pending at rest otherwise.
    #[test]
    fn a_blocked_evaluation_runs_once_when_the_block_clears() {
        let t = Instant::now();
        let ms = |n: u64| t + Duration::from_millis(n);
        let mut s = Scheduler::default();
        s.window_event(ms(0), "foreground");
        assert_eq!(s.due(ms(300)), Some(Action::Evaluate("foreground")));
        s.blocked_eval("foreground"); // the worker found the pointer over the dock
        assert_eq!(s.next_deadline(), None, "no timer while blocked: the hook watches the cursor events it already gets");
        assert!(s.awaiting_unblock());
        s.block_cleared(ms(5000));
        assert_eq!(s.next_deadline(), Some(ms(5300)), "debounced as usual");
        assert_eq!(s.due(ms(5300)), Some(Action::Evaluate("block cleared")));
        assert_eq!(s.next_deadline(), None);
        // Once only: a second clear (the hook's watch firing again) does nothing.
        s.block_cleared(ms(6000));
        assert_eq!(s.next_deadline(), None);
        // A clear with nothing skipped does nothing either.
        let mut s = Scheduler::default();
        s.block_cleared(ms(0));
        assert_eq!(s.next_deadline(), None);
        // A follow to another monitor forgets a skipped evaluation (it chose there).
        let mut s = Scheduler::default();
        s.blocked_eval("foreground");
        s.followed(ms(0), true);
        s.block_cleared(ms(100));
        assert_eq!(s.next_deadline(), None, "nothing scheduled");
    }

    /// The pointer leaving the dock's padded capsules is what clears the "over the dock" block.
    #[test]
    fn near_dock_is_the_never_move_area() {
        let r = near_dock(&Rect::new(580.0, 1012.0, 760.0, 56.0));
        assert_eq!(r, Rect::new(572.0, 1004.0, 776.0, 72.0));
    }

    #[test]
    fn moves_are_at_least_3_s_apart() {
        let t = Instant::now();
        let mut s = Scheduler::default();
        s.moved(t);
        s.window_event(t + Duration::from_millis(100), "foreground");
        assert_eq!(s.due(t + Duration::from_millis(400)), None, "debounced, but inside the cooldown");
        assert_eq!(s.next_deadline(), Some(t + COOLDOWN), "waits out the cooldown (one shot)");
        assert_eq!(s.due(t + Duration::from_millis(2999)), None);
        assert_eq!(s.due(t + COOLDOWN), Some(Action::Evaluate("foreground")));
        // The follow waits out the cooldown too.
        let mut s = Scheduler::default();
        s.moved(t);
        s.pointer_away(t);
        assert_eq!(s.due(t + FOLLOW_DWELL), None);
        assert_eq!(s.due(t + COOLDOWN), Some(Action::Follow));
    }

    #[test]
    fn the_dock_follows_after_a_1_5_s_dwell_and_a_short_crossing_does_nothing() {
        let t = Instant::now();
        let mut s = Scheduler::default();
        s.pointer_away(t);
        s.pointer_away(t + Duration::from_millis(800)); // more cursor events while away don't restart it
        assert_eq!(s.next_deadline(), Some(t + FOLLOW_DWELL));
        assert_eq!(s.due(t + Duration::from_millis(1499)), None);
        assert_eq!(s.due(t + FOLLOW_DWELL), Some(Action::Follow));
        // Crossing for less than the dwell.
        let mut s = Scheduler::default();
        s.pointer_away(t);
        s.pointer_back();
        assert_eq!(s.next_deadline(), None, "back on the dock's monitor: nothing waits");
        assert_eq!(s.due(t + Duration::from_secs(5)), None);
        // A follow wins over a pending evaluation and drops it.
        let mut s = Scheduler::default();
        s.window_event(t, "foreground");
        s.pointer_away(t);
        assert_eq!(s.due(t + FOLLOW_DWELL), Some(Action::Follow));
        s.followed(t + FOLLOW_DWELL, true);
        assert_eq!(s.due(t + Duration::from_secs(10)), None);
    }

    #[test]
    fn a_completed_follow_never_fires_again() {
        let t = Instant::now();
        let mut s = Scheduler::default();
        s.pointer_away(t);
        assert_eq!(s.due(t + FOLLOW_DWELL), Some(Action::Follow));
        s.followed(t + FOLLOW_DWELL, true);
        assert!(!s.dwelling());
        assert_eq!(s.next_deadline(), None);
        assert_eq!(s.due(t + Duration::from_secs(60)), None);
        // Even a follow that found nothing to do disarms (and starts no cooldown).
        let mut s = Scheduler::default();
        s.pointer_away(t);
        s.followed(t + FOLLOW_DWELL, false);
        assert_eq!(s.next_deadline(), None);
    }

    #[test]
    fn a_blocked_follow_stays_armed_until_the_next_pointer_event() {
        let t = Instant::now();
        let mut s = Scheduler::default();
        s.pointer_away(t);
        assert_eq!(s.due(t + FOLLOW_DWELL), Some(Action::Follow));
        s.hold_follow(); // search open
        assert_eq!(s.next_deadline(), None, "no spinning on a past deadline");
        assert_eq!(s.due(t + Duration::from_secs(3)), None);
        s.pointer_away(t + Duration::from_secs(4)); // the pointer moved again on the other monitor
        assert_eq!(s.due(t + Duration::from_secs(4)), Some(Action::Follow), "the original dwell still counts");
    }

    #[test]
    fn the_log_line_has_the_eight_scores() {
        assert_eq!(fmt_scores(&with(0.0, &[(Spot::RightMiddle, 0.456)])), "BL 0.00 BM 0.00 BR 0.00 TL 0.00 TM 0.00 TR 0.00 LM 0.00 RM 0.46");
    }

    #[test]
    fn the_placement_config_command_still_routes() {
        let _ = handler();
    }
}
