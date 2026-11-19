//! Drag the dock, and it snaps like a magnet (SPEC-M2 #7 amended, DECISIONS #39). T17's drag, reworked by T18.
//!
//! # Who does what
//! - **The page** only decides that a drag starts: a left press on the dock's empty background or the clock (not an
//!   icon, which drags to reorder pins) that moves past a small threshold (`src/lib/dock/dragHandle.ts`). Then it calls
//!   `dock_drag_start` and waits for the `dock-drag` event (`{ phase: "end", dropped }`).
//! - **The drag thread** (this module, `win`) lives only for the drag. It polls the cursor and the buttons
//!   (`GetCursorPos`, `GetAsyncKeyState`) once per composition frame (`DwmFlush`, like the glide's pacing), and posts
//!   at most one frame at a time to the main thread, only while the pointer moves or the dock is animating.
//! - **The main thread** runs the magnet ([`decide`], pure) against the glide engine's facts and moves the window only
//!   through the glide engine (`glide::drag_*`): the follow frames, the catch-up, and the snaps (ordinary glides and
//!   teleports, or instant jumps with reduced motion).
//!
//! # The magnet (pure, tested)
//! - The drag starts **held** at the dock's spot.
//! - **Held:** the dock rests at its spot while the pointer wanders. Once the move into it has settled and the pointer
//!   pulls the dock further than [`RELEASE`] from it, it lets go and catches up with the pointer (a short ease,
//!   `glide::CATCH_MS`), then follows it.
//! - **Free:** the dock follows the pointer, keeping the grab point under it, clamped inside the pointer's monitor. When
//!   it comes within [`SNAP`] of a spot it glides into that spot and is held there.
//! - **"Comes within"** is measured on a *virtual dock* for each spot: that spot's own shape (a horizontal capsule, or
//!   option B's pair on the sides) placed under the pointer with the same grab fraction and clamped inside the
//!   monitor, centre to centre with the spot's rest shape ([`pull`]). Comparing the real dock's centre instead would
//!   never let a wide horizontal dock reach a side spot (its clamped centre stays half its width from the edge), nor a
//!   tall vertical pair reach a bottom or top spot.
//! - **Other monitor:** when the pointer crosses to another monitor the dock teleports to that monitor's nearest spot
//!   (the shrink-and-grow), held there; no window is dragged across a DPI change.
//! - **Drop:** held, it stays and that spot is saved as Fixed for its monitor; free, it glides to the nearest allowed
//!   spot (same metric) and that is saved. **Esc or the right button:** it goes back to where the drag began; nothing
//!   is saved. With reduced motion every snap, the catch-up and the drop are instant ([`plan`]); following stays live.
//! - The drag ends through a guard on every path (a panic included): it settles any follow left in the engine, clears
//!   `placement::set_drag`, and sends `dock-drag` end.
#![cfg_attr(not(windows), allow(dead_code))]

use crate::config::{MonitorPlacement, PlacementMode};
use crate::dock_state::{Orientation, Placement, SPOTS, Spot};
use crate::glide::{Point, Rect};
use crate::windows::Monitor;

/// The snap radius (logical px): a virtual dock this close to a spot's rest position snaps into it (DECISIONS #39).
pub const SNAP: f64 = 120.0;
/// The release radius (logical px, larger than [`SNAP`] for hysteresis): a held dock pulled further lets go.
pub const RELEASE: f64 = 180.0;

/// The monitor under `(x, y)` (physical screen px), else the nearest one (a point in a gap between monitors).
pub fn monitor_at(monitors: &[Monitor], x: f64, y: f64) -> Option<&Monitor> {
    let inside = |m: &&Monitor| x >= m.bounds.x && x < m.bounds.right() && y >= m.bounds.y && y < m.bounds.bottom();
    monitors.iter().find(inside).or_else(|| {
        let d = |m: &Monitor| {
            let dx = (m.bounds.x - x).max(x - m.bounds.right()).max(0.0);
            let dy = (m.bounds.y - y).max(y - m.bounds.bottom()).max(0.0);
            dx * dx + dy * dy
        };
        monitors.iter().min_by(|a, b| d(a).total_cmp(&d(b)))
    })
}

/// The spots a drag can land on `m`: all eight, minus the side spots where option B's pair doesn't fit (a drop there
/// would silently become bottom middle in `dock_state::resolve`).
pub fn allowed_spots(m: &Monitor) -> Vec<Spot> {
    let pair = crate::glide::pair_fits(m);
    SPOTS.iter().copied().filter(|s| s.orientation() == Orientation::Horizontal || pair).collect()
}

/// Where the pointer holds the dock: the press point as a fraction (0..=1 on each axis) of the capsules' bounds on
/// the screen. A fraction, not px, so it carries over to the other orientation's shape and to another scale.
pub fn grab_of(pointer: Point, capsules: &Rect) -> Point {
    let f = |p: f64, lo: f64, len: f64| if len > 0.0 { ((p - lo) / len).clamp(0.0, 1.0) } else { 0.5 };
    (f(pointer.0, capsules.x, capsules.w), f(pointer.1, capsules.y, capsules.h))
}

/// One spot the magnet can pull to, on the pointer's monitor: the centre of its rest capsules and their bounds' size
/// (physical px; option B's pair on the sides).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candidate {
    pub spot: Spot,
    pub rest: Point,
    pub size: (f64, f64),
}

/// The centre of a dock of `size` held at `grab` under `pointer`, kept inside `bounds` (the monitor).
pub fn virtual_centre(pointer: Point, grab: Point, size: (f64, f64), bounds: &Rect) -> Point {
    let r = Rect::new(pointer.0 - grab.0 * size.0, pointer.1 - grab.1 * size.1, size.0, size.1).clamped_into(bounds);
    (r.cx(), r.cy())
}

/// How far the candidate's virtual dock is from the candidate's rest position (physical px).
pub fn pull(c: &Candidate, pointer: Point, grab: Point, bounds: &Rect) -> f64 {
    let (x, y) = virtual_centre(pointer, grab, c.size, bounds);
    ((x - c.rest.0).powi(2) + (y - c.rest.1).powi(2)).sqrt()
}

/// The candidate with the smallest [`pull`], and that pull.
pub fn nearest(cands: &[Candidate], pointer: Point, grab: Point, bounds: &Rect) -> Option<(Spot, f64)> {
    cands.iter().map(|c| (c.spot, pull(c, pointer, grab, bounds))).min_by(|a, b| a.1.total_cmp(&b.1))
}

/// The magnet's state: the monitor the dock is on (or heading to), and the spot it holds (None: following).
#[derive(Debug, Clone, PartialEq)]
pub struct Magnet {
    pub monitor: String,
    pub held: Option<Spot>,
}

/// What one frame sees: the pointer, its monitor (id, bounds, scale), whether the dock's last move has settled, and
/// the allowed spots there.
#[derive(Debug, Clone)]
pub struct Facts {
    pub pointer: Point,
    pub grab: Point,
    pub monitor: String,
    pub bounds: Rect,
    pub scale: f64,
    pub settled: bool,
    pub cands: Vec<Candidate>,
}

/// What the magnet does this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Free: follow the pointer.
    Follow,
    /// Held: stay at the spot.
    Stay,
    /// Held, pulled past [`RELEASE`]: let go and catch up with the pointer.
    Release,
    /// Free, within [`SNAP`] of this spot: glide into it (same monitor).
    Snap(Spot),
    /// The pointer is on another monitor: teleport to its nearest spot there.
    Teleport(Spot),
}

/// The magnet's decision for one frame (pure).
pub fn decide(m: &Magnet, f: &Facts) -> Step {
    let near = || nearest(&f.cands, f.pointer, f.grab, &f.bounds);
    if f.monitor != m.monitor {
        return near().map_or(Step::Stay, |(s, _)| Step::Teleport(s));
    }
    match m.held {
        // A move still running (the snap's glide, a teleport) finishes first: no release mid-glide.
        Some(_) if !f.settled => Step::Stay,
        Some(s) => match f.cands.iter().find(|c| c.spot == s) {
            Some(c) if pull(c, f.pointer, f.grab, &f.bounds) <= RELEASE * f.scale => Step::Stay,
            _ => Step::Release, // pulled away, or its spot is no longer allowed there
        },
        None => match near() {
            Some((s, d)) if d <= SNAP * f.scale => Step::Snap(s),
            _ => Step::Follow,
        },
    }
}

/// The magnet after `step` (on the pointer's monitor `f.monitor`).
pub fn after(m: &Magnet, step: Step, f: &Facts) -> Magnet {
    match step {
        Step::Follow | Step::Stay => m.clone(),
        Step::Release => Magnet { monitor: m.monitor.clone(), held: None },
        Step::Snap(s) => Magnet { monitor: m.monitor.clone(), held: Some(s) },
        Step::Teleport(s) => Magnet { monitor: f.monitor.clone(), held: Some(s) },
    }
}

/// How a poll of the buttons ends the drag (`None`: it goes on). Esc or the right button cancels; the left button up
/// drops. Cancel wins when both happen in one poll.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Drop,
    Cancel,
}

pub fn poll_end(left_down: bool, right_down: bool, esc_down: bool) -> Option<End> {
    if esc_down || right_down {
        Some(End::Cancel)
    } else if !left_down {
        Some(End::Drop)
    } else {
        None
    }
}

/// How the drag ends: where the dock goes, and whether that spot is saved as Fixed for its monitor.
#[derive(Debug, Clone, PartialEq)]
pub struct Finish {
    pub to: Placement,
    pub save: bool,
}

/// The pure end of a drag. A drop while held stays there; a free drop (or a drop on a monitor the dock hasn't
/// teleported to yet) goes to the nearest allowed spot; both are saved. A cancel goes back `home` (where the drag
/// began) and saves nothing. Without facts (no cursor, no monitors) it cancels.
pub fn finish(end: End, m: &Magnet, f: Option<&Facts>, home: &Placement) -> Finish {
    let back = Finish { to: home.clone(), save: false };
    let Some(f) = f else { return back };
    if end == End::Cancel {
        return back;
    }
    if let (Some(s), true) = (m.held, f.monitor == m.monitor) {
        return Finish { to: Placement::new(m.monitor.clone(), s), save: true };
    }
    match nearest(&f.cands, f.pointer, f.grab, &f.bounds) {
        Some((s, _)) => Finish { to: Placement::new(f.monitor.clone(), s), save: true },
        None => back,
    }
}

/// How the drag animates (SPEC-M2 #6 reduced motion).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MotionPlan {
    /// Following the pointer is under the user's hand: always live.
    pub follow: bool,
    /// Snaps, teleports, the drop and a cancel jump at once instead of gliding (no fade either).
    pub instant: bool,
    /// The catch-up after a release (ms); 0: the dock jumps to the pointer.
    pub catch_ms: f64,
}

/// The pure motion plan: `animate` is Windows' animation effects.
pub fn plan(animate: bool) -> MotionPlan {
    MotionPlan { follow: true, instant: !animate, catch_ms: if animate { crate::glide::CATCH_MS } else { 0.0 } }
}

/// What a drop saves for its monitor.
pub fn fixed_entry(spot: Spot) -> MonitorPlacement {
    MonitorPlacement { mode: PlacementMode::Fixed, spot: Some(spot) }
}

/// What the Auto placement menu item saves when clicked: checking it turns automatic placement back on (keeping the
/// spot as the last one, which T15 ignores); unchecking it fixes the dock where it is now (`current`).
pub fn menu_entry(auto_now: bool, current: Spot) -> MonitorPlacement {
    if auto_now { MonitorPlacement { mode: PlacementMode::Auto, spot: Some(current) } } else { fixed_entry(current) }
}

/// "bottom right" for `bottom-right`, "left side" for the side middles.
pub fn spot_words(spot: Spot) -> &'static str {
    match spot {
        Spot::BottomLeft => "bottom left",
        Spot::BottomMiddle => "bottom middle",
        Spot::BottomRight => "bottom right",
        Spot::TopLeft => "top left",
        Spot::TopMiddle => "top middle",
        Spot::TopRight => "top right",
        Spot::LeftMiddle => "left side",
        Spot::RightMiddle => "right side",
    }
}

/// The menu item's text: "Auto placement", or "Auto placement (fixed at bottom right)" when the monitor is Fixed.
pub fn menu_label(fixed: Option<Spot>) -> String {
    match fixed {
        Some(s) => format!("Auto placement (fixed at {})", spot_words(s)),
        None => "Auto placement".into(),
    }
}

/// The `dock-drag` event payload.
#[derive(Debug, Clone, serde::Serialize)]
pub struct DragEvent {
    pub phase: &'static str,
    pub dropped: bool,
}

#[cfg(windows)]
pub use win::{dragging, start};

#[cfg(windows)]
mod win {
    use super::*;
    use crate::config::log;
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::{Duration, Instant};
    use tauri::{AppHandle, Emitter};
    use win32::Win32::Foundation::POINT;
    use win32::Win32::Graphics::Dwm::DwmFlush;
    use win32::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON};
    use win32::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetSystemMetrics, SM_SWAPBUTTON};

    static DRAGGING: AtomicBool = AtomicBool::new(false);
    /// The latest cursor position the drag thread read; the main thread's frame reads it (never a stale one).
    static POINTER: Mutex<Option<Point>> = Mutex::new(None);
    /// A drag that somehow never ends (a lost button-up) is cancelled after this.
    const MAX_DRAG: Duration = Duration::from_secs(60);
    /// How long the drag thread waits for the main thread's end (the save) before clearing the drag flag anyway.
    const END_WAIT: Duration = Duration::from_secs(2);

    pub fn dragging() -> bool {
        DRAGGING.load(Ordering::SeqCst)
    }

    /// The drag as the main thread sees it.
    struct Session {
        magnet: Magnet,
        grab: Point,
        home: Placement,
        plan: MotionPlan,
    }

    thread_local! {
        /// Main thread only.
        static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
    }

    /// Starts a drag (the page's `dock_drag_start`). A second call while one runs is ignored.
    pub fn start(app: &AppHandle) {
        if DRAGGING.swap(true, Ordering::SeqCst) {
            return;
        }
        crate::placement::set_drag(true);
        let a = app.clone();
        let spawned = std::thread::Builder::new().name("driftbar-drag".into()).spawn(move || run(&a));
        if spawned.is_err() {
            log("drag: ERROR could not start the drag thread");
            finish_flags(app, false);
        }
    }

    /// Clears the drag state and tells the page it ended (it swallows clicks while it thinks a drag runs).
    fn finish_flags(app: &AppHandle, dropped: bool) {
        crate::placement::set_drag(false);
        DRAGGING.store(false, Ordering::SeqCst);
        let _ = app.emit_to("dock", "dock-drag", DragEvent { phase: "end", dropped });
    }

    /// Ends the drag on every exit path, a panic included: the main thread settles anything left mid-follow (the dock
    /// then rests at a spot, and the page leaves its moving state), then the flags clear and the page hears the end.
    struct Guard {
        app: AppHandle,
        dropped: bool,
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = self.app.run_on_main_thread(abort_on_main);
            finish_flags(&self.app, self.dropped);
        }
    }

    fn key(vk: u16) -> bool {
        (unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000) != 0
    }

    fn cursor() -> Option<Point> {
        let mut p = POINT::default();
        unsafe { GetCursorPos(&mut p) }.ok().map(|_| (p.x as f64, p.y as f64))
    }

    fn set_pointer(p: Point) {
        *POINTER.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
    }

    fn pointer() -> Option<Point> {
        *POINTER.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn run(app: &AppHandle) {
        let mut guard = Guard { app: app.clone(), dropped: false };
        let t0 = Instant::now();
        // GetAsyncKeyState reads the physical buttons: with swapped buttons the primary one is the physical right.
        let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
        let (primary, secondary) = if swapped { (VK_RBUTTON.0, VK_LBUTTON.0) } else { (VK_LBUTTON.0, VK_RBUTTON.0) };
        let Some(p0) = cursor() else {
            log("drag: no cursor at the start; cancelled");
            return; // the guard ends it
        };
        set_pointer(p0);
        let _ = app.run_on_main_thread(move || begin_on_main(p0));
        log("drag: started");
        let pending = Arc::new(AtomicBool::new(false));
        let mut posted = p0;
        let mut last = Instant::now();
        let end = loop {
            // One poll per composition frame (120 Hz on m0), like the glide's pacing; a sleep if DwmFlush returns early.
            let ok = unsafe { DwmFlush() }.is_ok();
            let dt = last.elapsed().as_secs_f64() * 1000.0;
            if !ok || dt < 4.0 {
                std::thread::sleep(Duration::from_micros(((16.67 - dt).max(0.0) * 1000.0) as u64));
            }
            last = Instant::now();
            let Some(p) = cursor() else { break End::Cancel }; // the secure desktop: no cursor
            set_pointer(p);
            if let Some(e) = poll_end(key(primary), key(secondary), key(VK_ESCAPE.0)) {
                break e;
            }
            if t0.elapsed() > MAX_DRAG {
                log("drag: ERROR ran over 60 s; cancelling");
                break End::Cancel;
            }
            // Nothing ticks while the pointer is still and the dock has settled.
            if (p != posted || crate::glide::drag_needs_frames()) && !pending.swap(true, Ordering::SeqCst) {
                posted = p;
                let (a, pnd) = (app.clone(), pending.clone());
                let _ = app.run_on_main_thread(move || {
                    tick_on_main(&a);
                    pnd.store(false, Ordering::SeqCst);
                });
            }
        };
        // The end runs on the main thread; wait for it, so the Fixed save lands before automatic placement resumes.
        let (tx, rx) = mpsc::channel();
        let a = app.clone();
        let _ = app.run_on_main_thread(move || {
            let dropped = end_on_main(&a, end);
            let _ = tx.send(dropped);
        });
        guard.dropped = rx.recv_timeout(END_WAIT).unwrap_or(false);
        drop(guard);
    }

    fn begin_on_main(p: Point) {
        let Some((home, grab)) = crate::glide::drag_begin(p) else {
            log("drag: the dock isn't laid out; the drag does nothing");
            return;
        };
        let plan = plan(crate::glide::animations_on());
        log(&format!("drag: held at {} {} (grab {:.2},{:.2}){}", home.monitor, home.spot.name(), grab.0, grab.1, if plan.instant { "; reduced motion: snaps are instant" } else { "" }));
        let magnet = Magnet { monitor: home.monitor.clone(), held: Some(home.spot) };
        SESSION.with(|s| *s.borrow_mut() = Some(Session { magnet, grab, home, plan }));
    }

    fn facts(grab: Point) -> Option<Facts> {
        let p = pointer()?;
        crate::glide::drag_facts(p, grab)
    }

    fn tick_on_main(app: &AppHandle) {
        let Some((magnet, grab, plan)) = SESSION.with(|s| s.borrow().as_ref().map(|s| (s.magnet.clone(), s.grab, s.plan))) else { return };
        let Some(f) = facts(grab) else { return };
        let step = decide(&magnet, &f);
        match step {
            Step::Follow => crate::glide::drag_follow(app, f.pointer, grab, None),
            Step::Stay => {}
            Step::Release => {
                log(&format!("drag: let go of {}", magnet.held.map_or("?", |s| s.name())));
                crate::glide::drag_follow(app, f.pointer, grab, Some(plan.catch_ms));
            }
            Step::Snap(s) => {
                log(&format!("drag: snapped to {} on {}", s.name(), magnet.monitor));
                crate::glide::drag_place(app, Placement::new(magnet.monitor.clone(), s), plan.instant);
            }
            Step::Teleport(s) => {
                log(&format!("drag: crossed to {}; teleporting to {}", f.monitor, s.name()));
                crate::glide::drag_place(app, Placement::new(f.monitor.clone(), s), plan.instant);
            }
        }
        let next = after(&magnet, step, &f);
        SESSION.with(|s| {
            if let Some(s) = s.borrow_mut().as_mut() {
                s.magnet = next;
            }
        });
    }

    /// The drop or cancel, on the main thread. Returns whether it dropped (saved).
    fn end_on_main(app: &AppHandle, end: End) -> bool {
        let Some(s) = SESSION.with(|s| s.borrow_mut().take()) else { return false };
        let f = facts(s.grab);
        let done = finish(end, &s.magnet, f.as_ref(), &s.home);
        if done.save {
            // Save first, so an evaluation racing the snap already sees Fixed.
            match crate::config::set_monitor_placement(&done.to.monitor, Some(fixed_entry(done.to.spot))) {
                Ok(()) => log(&format!("drag: dropped at {} on {}; fixed there", done.to.spot.name(), done.to.monitor)),
                Err(e) => log(&format!("drag: ERROR dropped at {} on {} but saving failed: {e}", done.to.spot.name(), done.to.monitor)),
            }
        } else {
            log(&format!("drag: cancelled; back to {} {}", done.to.monitor, done.to.spot.name()));
        }
        crate::glide::drag_place(app, done.to, s.plan.instant);
        done.save
    }

    /// The guard's last word (main thread): a drag that ended without `end_on_main` (a panic, a lost post) forgets its
    /// session, and any follow left in the engine settles at its last spot.
    fn abort_on_main() {
        if SESSION.with(|s| s.borrow_mut().take()).is_some() {
            log("drag: ERROR ended without a drop or cancel; settling");
        }
        crate::glide::drag_settle();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glide::{Shapes, box_logical, rest_frame};

    /// Jason's pair: m0 1920x1080 at 100% (primary, at the origin); m1 2880x1800 at 175% to its left and higher.
    fn m0() -> Monitor {
        Monitor { id: "m0".into(), bounds: Rect::new(0.0, 0.0, 1920.0, 1080.0), work: Rect::new(0.0, 0.0, 1920.0, 1080.0), scale: 1.0, primary: true }
    }
    fn m1() -> Monitor {
        Monitor { id: "m1".into(), bounds: Rect::new(-2880.0, -435.0, 2880.0, 1800.0), work: Rect::new(-2880.0, -435.0, 2880.0, 1800.0), scale: 1.75, primary: false }
    }
    const DOCK: (f64, f64) = (600.0, 56.0);

    /// The candidates the engine builds (`glide::drag_facts`): each allowed spot's rest capsules, at live sizes.
    fn cands(m: &Monitor) -> Vec<Candidate> {
        let union = box_logical(&[m0(), m1()], 12.0);
        allowed_spots(m)
            .into_iter()
            .map(|spot| {
                let sizes = if spot.orientation() == Orientation::Vertical { Shapes::pair() } else { Shapes::one(DOCK.0, DOCK.1) };
                let (f, _) = rest_frame(m, spot, 12.0, union, DOCK.1, &sizes);
                let b = f.shape.bounds().offset(f.window.x, f.window.y);
                Candidate { spot, rest: (b.cx(), b.cy()), size: (b.w, b.h) }
            })
            .collect()
    }

    fn facts(m: &Monitor, p: Point, grab: Point, settled: bool) -> Facts {
        Facts { pointer: p, grab, monitor: m.id.clone(), bounds: m.bounds, scale: m.scale, settled, cands: cands(m) }
    }

    fn at(m: &Monitor, fx: f64, fy: f64) -> Point {
        (m.bounds.x + fx * m.bounds.w, m.bounds.y + fy * m.bounds.h)
    }

    fn rest_of(m: &Monitor, s: Spot) -> Candidate {
        *cands(m).iter().find(|c| c.spot == s).unwrap()
    }

    const MID: Point = (0.5, 0.5);

    #[test]
    fn the_pointer_picks_its_monitor_or_the_nearest_one() {
        let ms = [m0(), m1()];
        assert_eq!(monitor_at(&ms, 100.0, 100.0).unwrap().id, "m0");
        assert_eq!(monitor_at(&ms, -100.0, 1000.0).unwrap().id, "m1");
        assert_eq!(monitor_at(&ms, 1000.0, 1500.0).unwrap().id, "m0", "below m0, in no monitor: the nearest");
        assert_eq!(monitor_at(&ms, -2000.0, -900.0).unwrap().id, "m1");
        assert!(monitor_at(&[], 0.0, 0.0).is_none());
    }

    #[test]
    fn the_grab_is_a_fraction_of_the_capsules() {
        let b = Rect::new(100.0, 1000.0, 600.0, 56.0);
        assert_eq!(grab_of((400.0, 1028.0), &b), (0.5, 0.5));
        assert_eq!(grab_of((100.0, 1000.0), &b), (0.0, 0.0));
        assert_eq!(grab_of((0.0, 2000.0), &b), (0.0, 1.0), "clamped to the capsules");
    }

    /// A held dock stays while the pointer wanders inside the release radius, lets go past it, and (free) snaps only
    /// inside the smaller snap radius: hysteresis.
    #[test]
    fn snap_and_release_with_hysteresis() {
        for m in [m0(), m1()] {
            let s = m.scale;
            let bm = rest_of(&m, Spot::BottomMiddle);
            // The grab at the dock's centre: the virtual dock's centre is the pointer (away from the edges).
            let held = Magnet { monitor: m.id.clone(), held: Some(Spot::BottomMiddle) };
            let free = Magnet { monitor: m.id.clone(), held: None };
            let up = |d: f64| (bm.rest.0, bm.rest.1 - d * s);
            assert_eq!(decide(&held, &facts(&m, up(150.0), MID, true)), Step::Stay, "{}: inside the release radius", m.id);
            assert_eq!(decide(&held, &facts(&m, up(200.0), MID, true)), Step::Release, "{}: past it", m.id);
            assert_eq!(decide(&held, &facts(&m, up(200.0), MID, false)), Step::Stay, "{}: never mid-glide", m.id);
            // Free between the radii: it follows (no snap back at 150).
            assert_eq!(decide(&free, &facts(&m, up(150.0), MID, true)), Step::Follow, "{}: between the radii", m.id);
            assert_eq!(decide(&free, &facts(&m, up(100.0), MID, true)), Step::Snap(Spot::BottomMiddle), "{}: inside the snap radius", m.id);
            assert_eq!(decide(&free, &facts(&m, at(&m, 0.5, 0.5), MID, true)), Step::Follow, "{}: mid-screen is free", m.id);
            // The state after each step.
            let f = facts(&m, up(100.0), MID, true);
            assert_eq!(after(&free, Step::Snap(Spot::BottomMiddle), &f), held);
            assert_eq!(after(&held, Step::Release, &f), free);
        }
    }

    /// The virtual dock: a horizontal dock dragged to a side edge reaches the side spot, a vertical one dragged down
    /// reaches a bottom spot (comparing the real dock's clamped centre never could).
    #[test]
    fn the_magnet_reaches_spots_of_the_other_orientation() {
        for m in [m0(), m1()] {
            let free = Magnet { monitor: m.id.clone(), held: None };
            // A horizontal dock held near its left end, pointer at the left edge, mid-height.
            let lm = rest_of(&m, Spot::LeftMiddle);
            let p = (m.bounds.x + 20.0, lm.rest.1);
            assert_eq!(decide(&free, &facts(&m, p, (0.1, 0.5), true)), Step::Snap(Spot::LeftMiddle), "{}", m.id);
            let rm = rest_of(&m, Spot::RightMiddle);
            assert_eq!(decide(&free, &facts(&m, (m.bounds.right() - 5.0, rm.rest.1), (0.9, 0.5), true)), Step::Snap(Spot::RightMiddle), "{}", m.id);
            // A vertical pair held mid-column, dragged to the bottom middle.
            let p = (m.bounds.cx(), m.bounds.bottom() - 30.0);
            assert_eq!(decide(&free, &facts(&m, p, (0.5, 0.6), true)), Step::Snap(Spot::BottomMiddle), "{}", m.id);
        }
    }

    #[test]
    fn side_spots_are_never_candidates_where_the_pair_does_not_fit() {
        let short = Monitor { id: "short".into(), bounds: Rect::new(0.0, 0.0, 1600.0, 500.0), work: Rect::new(0.0, 0.0, 1600.0, 500.0), scale: 1.0, primary: true };
        assert!(!crate::glide::pair_fits(&short));
        assert_eq!(allowed_spots(&short).len(), 6);
        let f = facts(&short, (2.0, 250.0), (0.0, 0.5), true);
        assert!(f.cands.iter().all(|c| c.spot.orientation() == Orientation::Horizontal));
        assert_ne!(nearest(&f.cands, f.pointer, f.grab, &f.bounds).unwrap().0, Spot::LeftMiddle);
    }

    /// A free drop goes to the nearest allowed spot (each of the eight, both monitors) and is saved; a held drop stays.
    #[test]
    fn a_free_drop_goes_to_the_nearest_allowed_spot() {
        let near = [
            (0.12, 0.95, Spot::BottomLeft),
            (0.5, 0.9, Spot::BottomMiddle),
            (0.88, 0.95, Spot::BottomRight),
            (0.12, 0.05, Spot::TopLeft),
            (0.5, 0.1, Spot::TopMiddle),
            (0.88, 0.05, Spot::TopRight),
            (0.01, 0.45, Spot::LeftMiddle),
            (0.99, 0.55, Spot::RightMiddle),
        ];
        for m in [m0(), m1()] {
            let home = Placement::new(m.id.clone(), Spot::BottomMiddle);
            let free = Magnet { monitor: m.id.clone(), held: None };
            for (fx, fy, want) in near {
                let f = facts(&m, at(&m, fx, fy), MID, true);
                assert_eq!(finish(End::Drop, &free, Some(&f), &home), Finish { to: Placement::new(m.id.clone(), want), save: true }, "{} at ({fx}, {fy})", m.id);
            }
            let held = Magnet { monitor: m.id.clone(), held: Some(Spot::TopRight) };
            let f = facts(&m, at(&m, 0.5, 0.5), MID, true);
            assert_eq!(finish(End::Drop, &held, Some(&f), &home), Finish { to: Placement::new(m.id.clone(), Spot::TopRight), save: true }, "held: stays");
        }
    }

    /// The pointer on the other monitor teleports the dock to that monitor's nearest spot, held there; a drop before
    /// the teleport lands there too.
    #[test]
    fn crossing_monitors_teleports_to_the_nearest_spot_there() {
        let on_m0 = Magnet { monitor: "m0".into(), held: None };
        // Crossing from m0 into m1 near its right edge, low: m1's bottom right.
        let f = facts(&m1(), (-10.0, 1300.0), MID, true);
        assert_eq!(decide(&on_m0, &f), Step::Teleport(Spot::BottomRight));
        assert_eq!(after(&on_m0, Step::Teleport(Spot::BottomRight), &f), Magnet { monitor: "m1".into(), held: Some(Spot::BottomRight) });
        // Mid-height: m1's right side (the pair fits there).
        let f = facts(&m1(), (-10.0, 465.0), MID, false);
        assert_eq!(decide(&on_m0, &f), Step::Teleport(Spot::RightMiddle), "even mid-glide: the pointer's monitor wins");
        // Back from m1 into m0 near its top-left corner.
        let on_m1 = Magnet { monitor: "m1".into(), held: Some(Spot::RightMiddle) };
        let f = facts(&m0(), (5.0, 20.0), MID, true);
        assert_eq!(decide(&on_m1, &f), Step::Teleport(Spot::TopLeft));
        // Dropped on m1 before the frame that teleports: m1's nearest spot, saved for m1.
        let home = Placement::new("m0", Spot::BottomMiddle);
        let f = facts(&m1(), (-10.0, 1300.0), MID, true);
        assert_eq!(finish(End::Drop, &Magnet { monitor: "m0".into(), held: Some(Spot::BottomMiddle) }, Some(&f), &home), Finish { to: Placement::new("m1", Spot::BottomRight), save: true });
    }

    #[test]
    fn cancel_returns_home_and_saves_nothing() {
        let home = Placement::new("m0", Spot::BottomMiddle);
        for magnet in [Magnet { monitor: "m1".into(), held: Some(Spot::TopRight) }, Magnet { monitor: "m0".into(), held: None }] {
            let f = facts(&m0(), (300.0, 300.0), MID, true);
            assert_eq!(finish(End::Cancel, &magnet, Some(&f), &home), Finish { to: home.clone(), save: false });
        }
        // No cursor (the secure desktop) or no monitors: also home, unsaved.
        assert_eq!(finish(End::Drop, &Magnet { monitor: "m0".into(), held: None }, None, &home), Finish { to: home, save: false });
    }

    #[test]
    fn esc_or_the_right_button_cancels_and_releasing_drops() {
        assert_eq!(poll_end(true, false, false), None, "still dragging");
        assert_eq!(poll_end(false, false, false), Some(End::Drop));
        assert_eq!(poll_end(true, false, true), Some(End::Cancel));
        assert_eq!(poll_end(true, true, false), Some(End::Cancel));
        assert_eq!(poll_end(false, false, true), Some(End::Cancel), "cancel wins over a release in the same poll");
    }

    #[test]
    fn reduced_motion_keeps_following_and_makes_every_snap_instant() {
        let on = plan(true);
        assert!(on.follow && !on.instant);
        assert!((120.0..=150.0).contains(&on.catch_ms), "a short ease: {}", on.catch_ms);
        let off = plan(false);
        assert_eq!(off, MotionPlan { follow: true, instant: true, catch_ms: 0.0 });
    }

    const _: () = assert!(RELEASE > SNAP, "hysteresis: the release radius is the larger one");

    #[test]
    fn a_drop_saves_fixed_and_the_menu_turns_auto_back_on() {
        let dir = crate::config::tests::temp_dir("t17-drag");
        let p = dir.join("config.json");
        crate::config::set_monitor_placement_at(&p, "m1", Some(fixed_entry(Spot::TopRight))).unwrap();
        let cfg = crate::config::parse_placement(crate::config::get_at(&p, crate::config::PLACEMENT_KEY).as_ref());
        assert_eq!(crate::placement::fixed_spot(&cfg, "m1"), Some(Spot::TopRight), "T15 reads it as Fixed");
        assert_eq!(crate::placement::fixed_spot(&cfg, "m0"), None, "only that monitor");
        // Checking Auto placement clears Fixed.
        crate::config::set_monitor_placement_at(&p, "m1", Some(menu_entry(true, Spot::TopRight))).unwrap();
        let cfg = crate::config::parse_placement(crate::config::get_at(&p, crate::config::PLACEMENT_KEY).as_ref());
        assert_eq!(crate::placement::fixed_spot(&cfg, "m1"), None);
        assert_eq!(cfg["m1"].mode, PlacementMode::Auto);
        // Unchecking it fixes the dock where it is.
        assert_eq!(menu_entry(false, Spot::LeftMiddle), fixed_entry(Spot::LeftMiddle));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_menu_label_says_where_it_is_fixed() {
        assert_eq!(menu_label(None), "Auto placement");
        assert_eq!(menu_label(Some(Spot::BottomRight)), "Auto placement (fixed at bottom right)");
        assert_eq!(menu_label(Some(Spot::LeftMiddle)), "Auto placement (fixed at left side)");
    }
}
