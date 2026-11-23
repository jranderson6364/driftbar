//! The moving dock's window machinery (M2, T14): where the dock window sits for a placement, the two-capsule shape,
//! and the glide between placements. Production version of the T12/T13 spike's approach (a), DECISIONS #34/#35.
//!
//! # The window box
//! **Per orientation** (the Lead's fix after T14's resting-RAM measurement: the union box cost 171 MB at rest on the
//! 175% monitor): the dock rests in its orientation's box ([`orientation_box`]): horizontal = the union's width by
//! `--dock-h` + 16, vertical = `--dock-w-vertical` + 16 by the union's height. A horizontal <-> vertical glide grows the
//! window to the union box ([`box_logical`]) at its start and shrinks it to the destination's box on landing, along the
//! edges the capsules aren't anchored to ([`resized`]); the page pins its CSS to the anchored edges ([`Pin`]).
//! Same-orientation glides on one monitor keep their box. A monitor change doesn't glide at all (it teleports, below).
//!
//! The union box, the largest window ever needed: The visible glass is only the
//! window region (the RGN_OR union of the capsules' round-rect regions) plus the backdrop clips; everything else is
//! not drawn and lets clicks through.
//! - Width: the narrowest monitor's logical work-area width minus `margin` per side, so the box fits inside every
//!   monitor at rest. The horizontal dock may be up to `width − 2 × BOX_PAD` wide (M1's cap was the primary's work
//!   area minus the margins; it only binds with a very full dock).
//! - Height: option B's pair (STYLE "Vertical dock": 177 + 8 + 577 = 762) plus `BOX_PAD` above and below.
//! - It is not "the largest capsule at the largest scale ratio" (T14 task): that box would be wider than the 175%
//!   monitor for any real dock, and at rest the box must stay inside the dock's monitor (T13). Since monitor changes
//!   teleport (DECISIONS #36), no frame ever carries a capsule across monitors, so the box never has to hold one at
//!   another monitor's scale. [`Shape::clamped_into`] stays as a safety net only.
//!
//! # Placing (pure, tested)
//! A spot gives an [`Anchor`]: a point plus how the capsules align to it (bottom spots: the capsule's bottom edge
//! `offset` above the work area, left/middle/right; side spots: the screen-side edge, and the main capsule's centre
//! placed so the full pair is centred vertically). The page and this module both turn the page's capsule sizes into
//! window-relative rects with the same rule, [`layout`] (TS twin: `layoutCapsules` in `src/lib/dockState.ts`, tested
//! on the same fixtures). The rest window ([`rest_window`]) holds the anchor at a fixed point of the box (so a size
//! change never moves the window), clamped inside the monitor.
//!
//! # Gliding
//! - Same monitor: the window goes from its box to the next rest box on the same curve as the shape (same size), so
//!   the window-relative shape is a plain interpolation and a pure translation changes no region at all.
//! - Across monitors (T16, DECISIONS #36): a **teleport**, not a glide. Over the first half ([`TELEPORT_MS`]) the
//!   shape shrinks to nothing about the main capsule's centre inside the start window; at half-way the window jumps
//!   once to the destination's rest window (Windows switches its DPI inside that one `SetWindowPos`; the frame is
//!   re-applied at the new scale in the same tick); over the second half the destination's shape grows out of its
//!   centre. The page's content fades out and back in around the jump ([`content_opacity`]). With Windows animation
//!   effects off, the shape stays full size and only the content fades (reduced motion: fade out, then in).
//! - Frames are paced by `DwmFlush` on a worker thread that lives only while a glide runs (nothing ticks at rest),
//!   and applied on the main thread (composition objects are thread-affine), never more than one queued. Progress is
//!   computed when the frame is applied. The region and clips are only touched when the window-relative shape changes.
//! - A drag (T18, `drag.rs` decides): the window follows the pointer in its orientation's box ([`follow_frame`]),
//!   clamped inside the pointer's monitor, the capsules sliding inside the box where the clamp stops it; a release
//!   eases back under the pointer over [`CATCH_MS`]; snaps, teleports, the drop and a cancel are ordinary moves
//!   (`start`, which ends the follow), or jumps with reduced motion. The page hears `start` when a follow begins and
//!   `move` only when the window-relative shape changes.
//! - The backend owns the window-relative rects while moving and tells the page (`dock-placement` events, phase
//!   `move`) on every frame where they change; at rest the page drives its own size changes ([`set_shapes`]).

use crate::dock_state::{Orientation, Placement, Spot};
use crate::windows::Monitor;
use serde::{Deserialize, Serialize};

/// One glide, ms (SPEC-M2 #6: ≤ 400 ms; DECISIONS #34). The spike's approved 350 ms. Requested token: `--t-glide`.
pub const GLIDE_MS: f64 = 350.0;
/// `--ease-morph` in tokens.css.
pub const EASE: (f64, f64, f64, f64) = (0.3, 0.7, 0.4, 1.0);
/// Option B's reference sizes, logical px (STYLE "Vertical dock"). The page reports the real sizes, and `layout`
/// centres those (T27); these only size the box and decide whether the pair fits a monitor (`pair_fits`), with the
/// page capping its column to the box (`columnMax`) and dropping the glance tiles first (fit.ts).
pub const ISLAND: (f64, f64) = (56.0, 177.0);
pub const ISLAND_GAP: f64 = 8.0;
pub const MAIN_V: (f64, f64) = (56.0, 577.0);
#[allow(dead_code)] // the vertical pill's reference size: tests here, T16's layout
pub const PILL_V: (f64, f64) = (28.0, 112.0);
pub const PAIR_H: f64 = ISLAND.1 + ISLAND_GAP + MAIN_V.1;
/// Room around the capsules inside the box, logical px.
pub const BOX_PAD: f64 = 8.0;
/// A monitor change (DECISIONS #36): shrink for half, jump, grow for half; about 200 ms each way. `--t-teleport`.
pub const TELEPORT_MS: f64 = 400.0;
/// The content fade during a teleport (linear progress): out by 0.35, hidden until 0.65 (the jump is at 0.5).
pub const TELEPORT_FADE: (f64, f64) = (0.35, 0.65);
/// The smallest a capsule gets at the bottom of a teleport (physical px): never an empty region.
pub const TELEPORT_MIN: f64 = 4.0;
/// T18: the catch-up after the magnet lets go (ms): the dock eases from its spot back under the pointer, no jump.
pub const CATCH_MS: f64 = 140.0;

// --- geometry --------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Rect { x, y, w, h }
    }
    pub fn cx(&self) -> f64 {
        self.x + self.w / 2.0
    }
    pub fn cy(&self) -> f64 {
        self.y + self.h / 2.0
    }
    pub fn right(&self) -> f64 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }
    pub fn lerp(a: Rect, b: Rect, t: f64) -> Rect {
        let l = |p: f64, q: f64| p + (q - p) * t;
        Rect { x: l(a.x, b.x), y: l(a.y, b.y), w: l(a.w, b.w), h: l(a.h, b.h) }
    }
    #[cfg(test)]
    pub fn contains(&self, o: &Rect) -> bool {
        o.x >= self.x - 1e-6 && o.y >= self.y - 1e-6 && o.right() <= self.right() + 1e-6 && o.bottom() <= self.bottom() + 1e-6
    }
    pub fn scaled(&self, k: f64) -> Rect {
        Rect { x: self.x * k, y: self.y * k, w: self.w * k, h: self.h * k }
    }
    pub fn round(&self) -> Rect {
        Rect { x: self.x.round(), y: self.y.round(), w: self.w.round().max(1.0), h: self.h.round().max(1.0) }
    }
    pub fn offset(&self, dx: f64, dy: f64) -> Rect {
        Rect { x: self.x + dx, y: self.y + dy, ..*self }
    }
    pub fn union(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Rect::new(x, y, self.right().max(o.right()) - x, self.bottom().max(o.bottom()) - y)
    }
    /// The same size moved inside `bounds` where it fits; along an axis where it doesn't, unchanged.
    pub fn clamped_into(&self, bounds: &Rect) -> Rect {
        let fit = |p: f64, len: f64, lo: f64, span: f64| if len > span { p } else { p.clamp(lo, lo + span - len) };
        Rect { x: fit(self.x, self.w, bounds.x, bounds.w), y: fit(self.y, self.h, bounds.y, bounds.h), ..*self }
    }
    /// Shrunk to fit `bounds` if needed, then moved inside it.
    pub fn squeezed_into(&self, bounds: &Rect) -> Rect {
        Rect { w: self.w.min(bounds.w), h: self.h.min(bounds.h), ..*self }.clamped_into(bounds)
    }
}

/// The dock's glass: one capsule (horizontal dock, any pill) or option B's pair (the info island above the main
/// capsule).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    pub main: Rect,
    pub island: Option<Rect>,
}

impl Shape {
    pub fn one(main: Rect) -> Shape {
        Shape { main, island: None }
    }
    pub fn bounds(&self) -> Rect {
        self.island.map_or(self.main, |i| self.main.union(&i))
    }
    pub fn capsules(&self) -> Vec<Rect> {
        std::iter::once(self.main).chain(self.island).collect()
    }
    pub fn offset(&self, dx: f64, dy: f64) -> Shape {
        Shape { main: self.main.offset(dx, dy), island: self.island.map(|i| i.offset(dx, dy)) }
    }
    pub fn scaled(&self, k: f64) -> Shape {
        Shape { main: self.main.scaled(k), island: self.island.map(|i| i.scaled(k)) }
    }
    pub fn round(&self) -> Shape {
        Shape { main: self.main.round(), island: self.island.map(|i| i.round()) }
    }
    /// Every capsule squeezed inside a `w` × `h` window (a crossing's safety net, see the module header).
    pub fn clamped_into(&self, w: f64, h: f64) -> Shape {
        let b = Rect::new(0.0, 0.0, w, h);
        Shape { main: self.main.squeezed_into(&b), island: self.island.map(|i| i.squeezed_into(&b)) }
    }
    /// Where the island hides inside the main capsule: a circle at its top centre (STYLE: the island grows out of
    /// the main capsule and moves up; the bottom dock splits the same way).
    pub fn seed(main: &Rect) -> Rect {
        let s = main.w.min(main.h);
        Rect::new(main.cx() - s / 2.0, main.y, s, s)
    }
    /// Both ends with an island: one missing at an end is the seed inside that end's main capsule.
    pub fn seeded(a: &Shape, b: &Shape) -> (Shape, Shape) {
        match (a.island, b.island) {
            (None, Some(_)) => (Shape { island: Some(Shape::seed(&a.main)), ..*a }, *b),
            (Some(_), None) => (*a, Shape { island: Some(Shape::seed(&b.main)), ..*b }),
            _ => (*a, *b),
        }
    }
    /// The shape at `t`: every rect a plain interpolation of its two ends, an island missing at one end growing out of
    /// (or back into) that end's main capsule. At `t = 1` it is exactly `b`.
    pub fn lerp(a: &Shape, b: &Shape, t: f64) -> Shape {
        if t >= 1.0 {
            return *b;
        }
        if t <= 0.0 {
            return *a;
        }
        let (a2, b2) = Shape::seeded(a, b);
        let island = match (a2.island, b2.island) {
            (Some(i), Some(j)) => Some(Rect::lerp(i, j, t)),
            _ => None,
        };
        Shape { main: Rect::lerp(a.main, b.main, t), island }
    }
}

/// CSS `cubic-bezier(x1, y1, x2, y2)` at time fraction `x` (0..=1): solve the curve's x(t) = x, return y(t).
pub fn bezier(x1: f64, y1: f64, x2: f64, y2: f64, x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    if x == 0.0 || x == 1.0 {
        return x;
    }
    let coord = |t: f64, p1: f64, p2: f64| {
        let u = 1.0 - t;
        3.0 * u * u * t * p1 + 3.0 * u * t * t * p2 + t * t * t
    };
    let dcoord = |t: f64, p1: f64, p2: f64| {
        let u = 1.0 - t;
        3.0 * u * u * p1 + 6.0 * u * t * (p2 - p1) + 3.0 * t * t * (1.0 - p2)
    };
    let mut t = x;
    for _ in 0..8 {
        let err = coord(t, x1, x2) - x;
        if err.abs() < 1e-7 {
            return coord(t, y1, y2);
        }
        let d = dcoord(t, x1, x2);
        if d.abs() < 1e-6 {
            break;
        }
        t = (t - err / d).clamp(0.0, 1.0);
    }
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..60 {
        t = (lo + hi) / 2.0;
        if coord(t, x1, x2) < x {
            lo = t;
        } else {
            hi = t;
        }
    }
    coord(t, y1, y2)
}

pub fn ease(p: f64) -> f64 {
    bezier(EASE.0, EASE.1, EASE.2, EASE.3, p)
}

// --- layout: the contract shared with the page ----------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    Start,
    Center,
    End,
}

/// Where the capsules sit: the point (`x`, `y`) and how they align to it on each axis. In the window it is logical
/// px (what the page gets); on the screen, physical px.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    pub x: f64,
    pub y: f64,
    pub h: Align,
    pub v: Align,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub w: f64,
    pub h: f64,
}

/// What the page reports (`set_dock_shapes`): the main capsule's size, the island's if shown, and the gap between
/// them (default `ISLAND_GAP`; smaller or negative while the island grows out of the main capsule). Logical px.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shapes {
    pub main: Size,
    #[serde(default)]
    pub island: Option<Size>,
    #[serde(default)]
    pub gap: Option<f64>,
    /// T27: how far the full pair reaches above the main capsule (the full island plus its gap), sent in the pill too,
    /// so a side spot centres the full pair and the main capsule stays put through the expand. `None`: this shape's
    /// own island plus gap.
    #[serde(default)]
    pub reach: Option<f64>,
}

impl Shapes {
    pub fn one(w: f64, h: f64) -> Shapes {
        Shapes { main: Size { w, h }, island: None, gap: None, reach: None }
    }
    /// Option B's reference pair.
    pub fn pair() -> Shapes {
        Shapes { main: Size { w: MAIN_V.0, h: MAIN_V.1 }, island: Some(Size { w: ISLAND.0, h: ISLAND.1 }), gap: None, reach: None }
    }
}

fn aligned(at: f64, len: f64, a: Align) -> f64 {
    match a {
        Align::Start => at,
        Align::Center => at - len / 2.0,
        Align::End => at - len,
    }
}

/// The layout rule (the page has the same one): the main capsule aligned to the anchor on both axes; the island
/// aligned the same way across, its bottom edge `gap` above the main capsule's top. T27: a vertical-centre anchor (the
/// side spots) is the centre of the full pair, with the sizes the page reports: the main capsule's centre sits half the
/// pair's reach (`reach`, else the island plus gap) below it. So a taller island (M3's glance tiles: 295, not M2's 177)
/// never leaves the box, and the pill, which reports the full reach, sits where the full main capsule will.
pub fn layout(a: &Anchor, s: &Shapes) -> Shape {
    let gap = s.gap.unwrap_or(ISLAND_GAP);
    // An island under 1 px (one that is growing out of nothing) is no island: no 1 px region, no clip.
    let island = s.island.filter(|i| i.w >= 1.0 && i.h >= 1.0);
    // How far the full pair reaches above the main capsule; the pair is centred, so the main capsule's centre sits
    // half that below the anchor.
    let above = s.reach.unwrap_or_else(|| island.map_or(0.0, |i| i.h + gap));
    let main_y = match a.v {
        Align::Center => a.y + above / 2.0 - s.main.h / 2.0,
        v => aligned(a.y, s.main.h, v),
    };
    let main = Rect::new(aligned(a.x, s.main.w, a.h), main_y, s.main.w, s.main.h);
    let island = island.map(|i| Rect::new(aligned(a.x, i.w, a.h), main.y - gap - i.h, i.w, i.h));
    Shape { main, island }
}

/// The spot's anchor on the screen (physical px). `offset` is `--dock-offset` (logical).
pub fn spot_anchor(m: &Monitor, spot: Spot, offset: f64) -> Anchor {
    let (s, wa) = (m.scale, m.work);
    let o = offset * s;
    let (left, mid, right) = (wa.x + o, wa.cx(), wa.right() - o);
    let (bottom, top) = (wa.bottom() - o, wa.y + o);
    // The pair's centre (T27: `layout` centres the real pair on it), the work area's centre.
    let side_y = wa.cy();
    let (x, h, y, v) = match spot {
        Spot::BottomLeft => (left, Align::Start, bottom, Align::End),
        Spot::BottomMiddle => (mid, Align::Center, bottom, Align::End),
        Spot::BottomRight => (right, Align::End, bottom, Align::End),
        Spot::TopLeft => (left, Align::Start, top, Align::Start),
        Spot::TopMiddle => (mid, Align::Center, top, Align::Start),
        Spot::TopRight => (right, Align::End, top, Align::Start),
        Spot::LeftMiddle => (left, Align::Start, side_y, Align::Center),
        Spot::RightMiddle => (right, Align::End, side_y, Align::Center),
    };
    Anchor { x, y, h, v }
}

/// Whether option B's pair fits this monitor's height (STYLE: else the side spots are skipped there).
pub fn pair_fits(m: &Monitor) -> bool {
    PAIR_H + 2.0 * crate::glide::DEFAULT_OFFSET <= m.work.h / m.scale + 1e-9
}

/// `--dock-offset`, for checks made before the page has laid out.
pub const DEFAULT_OFFSET: f64 = 12.0;

/// The box's constant logical size (see the module header).
pub fn box_logical(monitors: &[Monitor], margin: f64) -> (f64, f64) {
    let narrowest = monitors.iter().map(|m| m.work.w / m.scale).fold(f64::INFINITY, f64::min);
    let narrowest = if narrowest.is_finite() { narrowest } else { 1920.0 };
    ((narrowest - 2.0 * margin).max(MAIN_V.0 + 2.0 * BOX_PAD).floor(), PAIR_H + 2.0 * BOX_PAD)
}

/// The box for one orientation (T14, the Lead's per-orientation box; resting RAM on m1 was 171 MB with the union box):
/// horizontal = the union's width by `dock_h` + 2 × `BOX_PAD`; vertical = `--dock-w-vertical` + 2 × `BOX_PAD` by the
/// union's height (the pair). Logical px.
pub fn orientation_box(union: (f64, f64), o: Orientation, dock_h: f64) -> (f64, f64) {
    match o {
        Orientation::Horizontal => (union.0, (dock_h + 2.0 * BOX_PAD).min(union.1)),
        Orientation::Vertical => ((MAIN_V.0 + 2.0 * BOX_PAD).min(union.0), union.1),
    }
}

/// The window edges the capsules are anchored to, so the page can pin its CSS there (`right` / `bottom` instead of
/// `left` / `top`): a resize along the other edges then moves nothing the page draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EdgeH {
    Left,
    Right,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EdgeV {
    Top,
    Bottom,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Pin {
    pub h: EdgeH,
    pub v: EdgeV,
}

pub fn pin_of(a: &Anchor) -> Pin {
    Pin { h: if a.h == Align::End { EdgeH::Right } else { EdgeH::Left }, v: if a.v == Align::End { EdgeV::Bottom } else { EdgeV::Top } }
}

/// The window resized to `w` × `h` physical px along the edges the capsules aren't anchored to (up for bottom spots,
/// down for top spots, inward for the side spots; centred along a centred axis), the shape unmoved on the screen.
pub fn resized(f: &Frame, a: &Anchor, w: f64, h: f64) -> Frame {
    let win = f.window;
    let x = match a.h {
        Align::Start => win.x,
        Align::Center => (win.cx() - w / 2.0).round(),
        Align::End => win.right() - w,
    };
    let y = match a.v {
        Align::Start => win.y,
        Align::Center => (win.cy() - h / 2.0).round(),
        Align::End => win.bottom() - h,
    };
    let screen = f.shape.offset(win.x, win.y);
    Frame { window: Rect::new(x, y, w, h), shape: screen.offset(-x, -y).clamped_into(w, h) }
}

/// The physical size of a logical box at `scale`.
pub fn box_px(box_l: (f64, f64), scale: f64) -> (f64, f64) {
    ((box_l.0 * scale).round(), (box_l.1 * scale).round())
}

/// The widest horizontal capsule the box holds, logical px (the page clamps to it).
pub fn max_capsule_width(box_l: (f64, f64)) -> f64 {
    box_l.0 - 2.0 * BOX_PAD
}

/// Where the anchor sits inside the rest box, logical px: `BOX_PAD` from the edge it aligns to, centred otherwise
/// (a side spot's anchor is the pair's centre, T27, so the pair is centred in the box).
pub fn anchor_in_box(box_l: (f64, f64), h: Align, v: Align) -> (f64, f64) {
    let x = match h {
        Align::Start => BOX_PAD,
        Align::Center => box_l.0 / 2.0,
        Align::End => box_l.0 - BOX_PAD,
    };
    let y = match v {
        Align::Start => BOX_PAD,
        Align::Center => box_l.1 / 2.0,
        Align::End => box_l.1 - BOX_PAD,
    };
    (x, y)
}

/// The rest window for a spot (physical screen px, integer): the box placed so the anchor sits at its fixed point,
/// then kept inside the monitor. Independent of the capsule sizes, so a size change never moves the window.
pub fn rest_window(m: &Monitor, spot: Spot, offset: f64, box_l: (f64, f64)) -> Rect {
    let a = spot_anchor(m, spot, offset);
    let (ax, ay) = anchor_in_box(box_l, a.h, a.v);
    let (bw, bh) = ((box_l.0 * m.scale).round(), (box_l.1 * m.scale).round());
    Rect::new((a.x - ax * m.scale).round(), (a.y - ay * m.scale).round(), bw, bh).clamped_into(&m.bounds).round()
}

/// The spot's anchor relative to a window at `win` (logical px at `scale`), for the page.
pub fn window_anchor(screen: &Anchor, win: &Rect, scale: f64) -> Anchor {
    Anchor { x: (screen.x - win.x) / scale, y: (screen.y - win.y) / scale, ..*screen }
}

/// A frame to apply: the window (physical screen px, integer) and the shape inside it (window-relative physical px,
/// integer).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub window: Rect,
    pub shape: Shape,
}

/// The shape (logical, window-relative) for these sizes at this anchor, as physical px inside a `win` window.
pub fn shape_in_window(anchor: &Anchor, sizes: &Shapes, scale: f64, win: &Rect) -> Shape {
    layout(anchor, sizes).scaled(scale).round().clamped_into(win.w, win.h)
}

/// The rest frame at a placement: window (the spot orientation's box), anchor (window-relative logical) and shape.
/// `union` is [`box_logical`]; `dock_h` the horizontal dock's height.
pub fn rest_frame(m: &Monitor, spot: Spot, offset: f64, union: (f64, f64), dock_h: f64, sizes: &Shapes) -> (Frame, Anchor) {
    let win = rest_window(m, spot, offset, orientation_box(union, spot.orientation(), dock_h));
    let anchor = window_anchor(&spot_anchor(m, spot, offset), &win, m.scale);
    (Frame { window: win, shape: shape_in_window(&anchor, sizes, m.scale, &win) }, anchor)
}

/// A same-monitor glide frame at eased progress `e`: window and shape on the same curve (same box size), so the
/// window-relative shape is the interpolation of the two ends' window-relative shapes.
pub fn same_monitor_frame(from: &Frame, to: &Frame, e: f64) -> Frame {
    let win = Rect::lerp(from.window, to.window, e).round();
    let screen = Shape::lerp(&from.shape.offset(from.window.x, from.window.y), &to.shape.offset(to.window.x, to.window.y), e);
    Frame { window: win, shape: screen.offset(-win.x, -win.y).round().clamped_into(win.w, win.h) }
}

/// T18: a drag's follow frame. `shape` is the current orientation's rest layout inside a `size` window
/// (window-relative physical px); the capsules move so the grab point (`grab`, a fraction of their bounds) sits under
/// `pointer`. The window keeps its size and stays inside `bounds` (the pointer's monitor); where that clamp stops it
/// (the horizontal box is about as wide as the narrowest monitor), the capsules slide inside the window instead, and
/// they too stay inside it, as one piece (the pair keeps its gap).
pub fn follow_frame(shape: &Shape, size: (f64, f64), pointer: Point, grab: Point, bounds: &Rect) -> Frame {
    let b = shape.bounds();
    let want = Rect::new(pointer.0 - grab.0 * b.w - b.x, pointer.1 - grab.1 * b.h - b.y, size.0, size.1);
    let win = want.clamped_into(bounds).round();
    keep_inside(&shape.offset(want.x - win.x, want.y - win.y), win)
}

/// `shape` (window-relative, maybe partly outside `win`) moved as one piece inside the window, rounded.
fn keep_inside(shape: &Shape, win: Rect) -> Frame {
    let b = shape.bounds();
    let c = b.clamped_into(&Rect::new(0.0, 0.0, win.w, win.h));
    Frame { window: win, shape: shape.offset(c.x - b.x, c.y - b.y).round().clamped_into(win.w, win.h) }
}

/// T18: a frame moved inside `bounds` (the monitor) with its capsules kept where they are on the screen (as far as the
/// window allows). For a morph's union box grown from a follow frame, which may poke off the monitor.
pub fn kept_on(f: &Frame, bounds: &Rect) -> Frame {
    let win = f.window.clamped_into(bounds).round();
    keep_inside(&f.shape.offset(f.window.x - win.x, f.window.y - win.y), win)
}

/// `shape` scaled by `k` about its main capsule's centre (the pair shrinks into the main capsule), each capsule at
/// least [`TELEPORT_MIN`] on each axis, rounded.
pub fn shrunk(shape: &Shape, k: f64) -> Shape {
    let (cx, cy) = (shape.main.cx(), shape.main.cy());
    let s = |r: Rect| {
        let (w, h) = ((r.w * k).max(TELEPORT_MIN.min(r.w)), (r.h * k).max(TELEPORT_MIN.min(r.h)));
        Rect::new(cx + (r.cx() - cx) * k - w / 2.0, cy + (r.cy() - cy) * k - h / 2.0, w, h)
    };
    Shape { main: s(shape.main), island: shape.island.map(s) }.round()
}

/// A teleport frame at linear progress `p` (DECISIONS #36): the start window with its shape shrinking to nothing over
/// the first half, then the destination's rest window with its shape growing out of nothing. `animate` false
/// (Windows animation effects off): both halves keep the full shape; only the page's content fades.
pub fn teleport_frame(from: &Frame, to: &Frame, p: f64, animate: bool) -> Frame {
    if p >= 1.0 {
        return *to;
    }
    if p < 0.5 {
        let k = if animate { 1.0 - ease(p / 0.5) } else { 1.0 };
        Frame { window: from.window, shape: shrunk(&from.shape, k) }
    } else {
        let k = if animate { ease((p - 0.5) / 0.5) } else { 1.0 };
        Frame { window: to.window, shape: shrunk(&to.shape, k) }
    }
}

/// The page's content opacity during a move at linear progress `p`: faded around the jump when the move `jumps`
/// (a teleport or a reduced-motion fade, [`Motion::jumps`]); 1 for a glide.
pub fn content_opacity(jumps: bool, p: f64) -> f64 {
    let (a, b) = TELEPORT_FADE;
    if !jumps || p >= 1.0 {
        1.0
    } else if p < a {
        1.0 - p / a
    } else if p < b {
        0.0
    } else {
        ((p - b) / (1.0 - b)).min(1.0)
    }
}

/// A point (x, y).
pub type Point = (f64, f64);

/// Region readback points for a window-relative shape: points that must be inside (each capsule's centre and both
/// round ends) and, when the island is clear of the main capsule, one in the gap that must be outside.
pub fn probe_points(shape: &Shape) -> (Vec<Point>, Option<Point>) {
    let mut inside = Vec::new();
    for c in shape.capsules() {
        if c.w < 8.0 || c.h < 8.0 {
            continue; // a teleport's bottom (TELEPORT_MIN): too small for meaningful probes
        }
        let r = c.w.min(c.h) / 2.0;
        inside.push((c.cx().floor(), c.cy().floor()));
        if c.h >= c.w {
            inside.push((c.cx().floor(), (c.y + r).floor()));
            inside.push((c.cx().floor(), (c.bottom() - r - 1.0).floor()));
        } else {
            inside.push(((c.x + r).floor(), c.cy().floor()));
            inside.push(((c.right() - r - 1.0).floor(), c.cy().floor()));
        }
    }
    let gap = shape.island.and_then(|i| {
        let m = shape.main;
        (m.y - i.bottom() >= 3.0).then(|| (m.cx().floor(), ((i.bottom() + m.y) / 2.0).floor()))
    });
    (inside, gap)
}

/// (count, p50, p95, max) of a list of samples.
pub fn summary(samples: &[f64]) -> (usize, f64, f64, f64) {
    if samples.is_empty() {
        return (0, 0.0, 0.0, 0.0);
    }
    let mut v = samples.to_vec();
    v.sort_by(|a, b| a.total_cmp(b));
    let at = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    (v.len(), at(0.5), at(0.95), *v.last().unwrap_or(&0.0))
}

/// A readback disagreement: what we set vs what the window, the region or the backdrop clip reports.
pub fn mismatch(want: &Rect, got: &Rect, tolerance: f64) -> bool {
    (want.x - got.x).abs() > tolerance || (want.y - got.y).abs() > tolerance || (want.w - got.w).abs() > tolerance || (want.h - got.h).abs() > tolerance
}

/// The monitor a window is on, as Windows decides it for DPI: the one it overlaps most (index into `monitors`).
pub fn monitor_of(window: &Rect, monitors: &[Monitor]) -> Option<usize> {
    let overlap = |m: &Monitor| {
        let w = (window.right().min(m.bounds.right()) - window.x.max(m.bounds.x)).max(0.0);
        let h = (window.bottom().min(m.bounds.bottom()) - window.y.max(m.bounds.y)).max(0.0);
        w * h
    };
    monitors.iter().enumerate().map(|(i, m)| (i, overlap(m))).filter(|(_, a)| *a > 0.0).max_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
}

/// What a `place` request does (T14 review fix 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartAction {
    /// Already there at rest, or a glide is already heading there: nothing (a repeated `place` can't restart it).
    Ignore,
    /// The dock is hidden: jump.
    Jump,
    /// Glide; `cross` when the window is on another monitor or at another DPI than the destination now: then it
    /// teleports (DECISIONS #36) instead of gliding.
    Glide { cross: bool },
}

/// The pure `place` decision. `at_rest`: where the dock rests (None while it follows a drag, T18: it is at no spot,
/// so even its last spot is a real move). `heading`: the destination of the glide in flight. `window_monitor` / `window_scale`:
/// where the window is right now (`monitor_of` its rect, its DPI); `to_monitor` / `to_scale`: the destination's.
#[allow(clippy::too_many_arguments)]
pub fn start_action(to: &Placement, at_rest: Option<&Placement>, heading: Option<&Placement>, visible: bool, window_monitor: Option<usize>, window_scale: f64, to_monitor: usize, to_scale: f64) -> StartAction {
    match heading {
        Some(h) if h == to => return StartAction::Ignore,
        None if Some(to) == at_rest => return StartAction::Ignore,
        _ => {}
    }
    if !visible {
        return StartAction::Jump;
    }
    StartAction::Glide { cross: window_monitor != Some(to_monitor) || (window_scale - to_scale).abs() > 1e-9 }
}

/// How a move animates (T17, SPEC-M2 #6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    /// Same monitor, animation effects on: the window and shape glide (and morph) together.
    Glide,
    /// Another monitor, animation effects on: shrink to nothing, jump, grow out of nothing (DECISIONS #36).
    Teleport,
    /// Animation effects off (reduced motion), either kind of move: the content fades out, the window jumps once at
    /// half-way at full size, the content fades back in. Opacity only, no shape morph.
    Fade,
}

/// The pure motion plan for a move: `cross` from [`StartAction::Glide`], `animate` Windows' animation effects.
pub fn motion(cross: bool, animate: bool) -> Motion {
    match (cross, animate) {
        (_, false) => Motion::Fade,
        (true, true) => Motion::Teleport,
        (false, true) => Motion::Glide,
    }
}

impl Motion {
    /// The window jumps once at half-way (teleport or fade) instead of travelling.
    pub fn jumps(self) -> bool {
        self != Motion::Glide
    }
}

/// Whether a move decides the destination's mode (pill / full / hidden) at its start rather than on landing: a teleport
/// does, so the dock grows in straight in the right shape (and not at all when hidden there). A same-monitor glide keeps
/// the monitor, so the landing re-decide is enough; a jump re-decides as it lands, before any frame shows.
pub fn redecide_at_start(action: &StartAction) -> bool {
    matches!(action, StartAction::Glide { cross: true })
}

/// Calls that arrive while the engine is out of its cell (a Win32 call re-entered the main thread): the latest
/// sizes per orientation and the latest move request, replayed once the engine is back (T14 review fix 3).
#[derive(Debug, PartialEq)]
pub struct Deferred<R> {
    pub shapes: [Option<Shapes>; 2],
    pub request: Option<R>,
    pub rescale: bool,
}

impl<R> Deferred<R> {
    pub const fn new() -> Self {
        Deferred { shapes: [None, None], request: None, rescale: false }
    }
    pub fn is_empty(&self) -> bool {
        self.shapes.iter().all(Option::is_none) && self.request.is_none() && !self.rescale
    }
    pub fn take(&mut self) -> Deferred<R> {
        std::mem::replace(self, Deferred::new())
    }
}

/// The `dock-placement` event payload (see the handoff for the contract).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacementEvent {
    /// Grows with every event; apply only newer ones.
    pub seq: u64,
    /// `layout` (first layout, display change: a jump), `start`, `move` (window-relative shapes changed), `end`.
    pub phase: &'static str,
    pub monitor: String,
    pub spot: Spot,
    pub orientation: Orientation,
    /// 0 at `start`, the frame's linear progress on `move`, 1 at `end` / `layout`.
    pub progress: f64,
    /// Glide duration (ms) on `start`.
    pub ms: f64,
    /// Crossing monitors (the page hides its content around the DPI switch: `contentOpacity`).
    pub cross: bool,
    pub content_opacity: f64,
    /// The window-relative capsules now (logical px). On `move` the page draws exactly these.
    pub shapes: Shape,
    /// The anchor for the page's own layout at rest (`layout` and `end`; on `start`, the destination's).
    pub anchor: Anchor,
    /// The CSS edges to pin the capsules to now (see [`Pin`]).
    pub pin: Pin,
    /// The window's current size (logical px) and the widest horizontal capsule (the union box's).
    pub box_width: f64,
    pub box_height: f64,
    pub max_width: f64,
}

#[cfg(windows)]
#[allow(unused_imports)] // for search.rs `place` (handoff request 0)
pub use win::capsule_on_screen;
#[cfg(windows)]
pub use win::{animations_on, dock_scale_changed, display_event, drag_begin, drag_facts, drag_follow, drag_needs_frames, drag_place, drag_settle, layout_window, readback_count, request, set_shapes, snapshot, test_steps_done};

#[cfg(windows)]
mod win {
    use super::*;
    use crate::config::log;
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};
    use tauri::{AppHandle, Emitter};
    use win32::Win32::Foundation::{HWND, RECT};
    use win32::Win32::Graphics::Dwm::DwmFlush;
    use win32::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, GetRgnBox, GetWindowRgn, HRGN, PtInRegion, RGN_OR, SetWindowRgn};
    use win32::Win32::UI::HiDpi::GetDpiForWindow;
    use win32::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsWindowVisible, SET_WINDOW_POS_FLAGS, SPI_GETCLIENTAREAANIMATION, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetWindowPos, SystemParametersInfoW};

    /// Glides finished so far (the place test waits on it) and readback mismatches seen (place test only).
    static GLIDES_DONE: AtomicUsize = AtomicUsize::new(0);
    static MISMATCHES: AtomicUsize = AtomicUsize::new(0);
    static CHECKS: AtomicUsize = AtomicUsize::new(0);
    static SEQ: AtomicU64 = AtomicU64::new(0);
    /// A landing or a jump happened: re-decide pill / hidden for the dock's monitor once the engine is back.
    static REDECIDE: AtomicBool = AtomicBool::new(false);
    /// A display change arrived during a glide: re-lay out when it ends.
    static RELAYOUT_PENDING: AtomicBool = AtomicBool::new(false);
    /// T18: a glide is in flight, or a drag's catch-up runs: the drag thread keeps posting frames while the pointer
    /// is still (a release waits for the glide to settle; the catch-up eases on its own).
    static GLIDING: AtomicBool = AtomicBool::new(false);
    static CATCHING: AtomicBool = AtomicBool::new(false);
    /// The last placement event (for `get_dock_layout`), any thread.
    static SNAPSHOT: Mutex<Option<PlacementEvent>> = Mutex::new(None);

    /// The visible dock (the bounds of its capsules) on the screen, physical px, as last applied.
    static ON_SCREEN: Mutex<Option<Rect>> = Mutex::new(None);

    /// Where the dock's glass is on the screen now (physical px; both capsules' bounds), any thread. The dock *window*
    /// is a much larger box since T14, so anything placed relative to the dock (the search panel) must use this, not
    /// the window's rect.
    #[allow(dead_code)] // requested for search.rs `place` (handoff request 0)
    pub fn capsule_on_screen() -> Option<Rect> {
        *ON_SCREEN.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// (glides finished, readback checks, mismatching checks).
    pub fn test_steps_done() -> usize {
        GLIDES_DONE.load(Ordering::SeqCst)
    }
    pub fn readback_count() -> (usize, usize) {
        (CHECKS.load(Ordering::SeqCst), MISMATCHES.load(Ordering::SeqCst))
    }
    pub fn snapshot() -> Option<PlacementEvent> {
        SNAPSHOT.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The glide in flight (main thread only).
    struct Glide {
        id: u64,
        to: Placement,
        from: Frame,
        /// A monitor change: a teleport (shrink, jump, grow), not a glide.
        cross: bool,
        /// Windows animation effects on (read at the start): a teleport scales the shape; off, it only fades.
        animate: bool,
        /// Teleport or reduced-motion fade ([`Motion::jumps`]): the window jumps once at half-way and the content
        /// fades around the jump; never a union box.
        jumps: bool,
        /// Orientation (or box) change: the window is the union box during the glide, resized at the start and on
        /// landing along the edges the capsules aren't anchored to.
        morph: bool,
        /// The logical box the glide's frames use (the union for a morph, else the destination orientation's).
        box_l: (f64, f64),
        ms: f64,
        start: Instant,
        last_frame: Option<Instant>,
        frame_ms: Vec<f64>,
        apply_ms: Vec<f64>,
        region_updates: usize,
        mismatches: usize,
        notes: Vec<String>,
        dpi_changes: Vec<String>,
        done: Arc<AtomicBool>,
        label: String,
    }

    /// T18: a drag's free follow (main thread only).
    struct Follow {
        pointer: Point,
        grab: Point,
        /// The catch-up after a release: from this frame, started then, over this many ms.
        catch: Option<(Frame, Instant, f64)>,
    }

    struct Engine {
        app: AppHandle,
        hwnd: isize,
        monitors: Vec<Monitor>,
        /// The union box (logical): the largest window ever needed (a morph); each orientation rests in its own box.
        box_l: (f64, f64),
        dock_h: f64,
        /// CSS pin edges for the page right now.
        pin: Pin,
        offset: f64,
        margin: f64,
        placement: Placement,
        /// Window-relative anchor (logical) at rest.
        anchor: Anchor,
        /// The page's live sizes per orientation (index: horizontal 0, vertical 1).
        sizes: [Shapes; 2],
        applied: Option<Frame>,
        /// The last window-relative shape the page was told about (logical), to emit `move` only on change.
        told: Option<Shape>,
        glide: Option<Glide>,
        /// T18: the dock follows a drag's pointer (at no spot; `placement` is the last spot it held).
        follow: Option<Follow>,
        next_glide: u64,
        /// Readback after every apply (DRIFTBAR_PLACE_TEST=1).
        checking: bool,
        rest_logged: bool,
    }

    thread_local! {
        static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) };
    }

    /// Runs `f` on the engine with it **taken out** of its cell: Win32 calls inside (SetWindowPos → WM_DPICHANGED →
    /// tao → Tauri handlers) can re-enter this thread, and they then find no engine instead of a held borrow.
    fn with_engine<R>(f: impl FnOnce(&mut Engine) -> R) -> Option<R> {
        let mut e = ENGINE.with(|c| c.borrow_mut().take())?;
        let app = e.app.clone();
        let r = f(&mut e);
        ENGINE.with(|c| *c.borrow_mut() = Some(e));
        after_engine(&app);
        Some(r)
    }

    thread_local! {
        /// The request carries its `instant` flag (T18 reduced-motion drags).
        static DEFERRED: RefCell<Deferred<(Placement, bool)>> = const { RefCell::new(Deferred::new()) };
    }

    /// The engine is out of its cell (a nested call from inside a Win32 call)?
    fn engine_busy() -> bool {
        ENGINE.with(|c| c.borrow().is_none()) && LAID_OUT.load(Ordering::SeqCst)
    }

    /// Set once `layout_window` created the engine (before that, calls are simply too early, not nested).
    static LAID_OUT: AtomicBool = AtomicBool::new(false);

    /// Once the engine is back: replay what was deferred, then the mode re-decide after a landing or a jump.
    fn after_engine(app: &AppHandle) {
        let d = DEFERRED.with(|d| d.borrow_mut().take());
        if !d.is_empty() {
            log("placement: replaying calls that arrived while the engine was busy");
            for (i, s) in d.shapes.into_iter().enumerate() {
                if let Some(s) = s {
                    set_shapes(if i == 0 { Orientation::Horizontal } else { Orientation::Vertical }, s);
                }
            }
            if d.rescale {
                dock_scale_changed(app);
            }
            if let Some((p, instant)) = d.request {
                start(app, p, instant);
            }
        }
        if REDECIDE.swap(false, Ordering::SeqCst) {
            redecide(app);
        }
    }

    /// The dock may now be on another monitor: re-decide pill / hidden from the foreground window there.
    fn redecide(app: &AppHandle) {
        if !crate::place_test_enabled() {
            let fg = crate::windows::current_foreground();
            crate::update_dock_state(app, |s| s.foreground(fg));
        }
    }

    fn idx(o: Orientation) -> usize {
        match o {
            Orientation::Horizontal => 0,
            Orientation::Vertical => 1,
        }
    }

    /// Windows "Animation effects" (Settings > Accessibility > Visual effects): off means reduced motion.
    pub fn animations_on() -> bool {
        let mut on = win32::core::BOOL(1);
        let ok = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as *mut core::ffi::c_void), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }.is_ok();
        !ok || on.as_bool()
    }

    fn hwnd_of(raw: isize) -> HWND {
        HWND(raw as *mut _)
    }

    fn dpi_scale(hwnd: HWND) -> f64 {
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        if dpi == 0 { 1.0 } else { dpi as f64 / 96.0 }
    }

    fn rect_of(r: RECT) -> Rect {
        Rect::new(r.left as f64, r.top as f64, (r.right - r.left) as f64, (r.bottom - r.top) as f64)
    }

    fn win_rect(r: &Rect) -> crate::windows::Rect {
        crate::windows::Rect { left: r.x as i32, top: r.y as i32, right: r.right() as i32, bottom: r.bottom() as i32 }
    }

    fn round_rgn(c: &Rect) -> HRGN {
        let (x, y, w, h) = (c.x as i32, c.y as i32, c.w as i32, c.h as i32);
        let d = w.min(h);
        // +1: region right/bottom edges are exclusive (as M1's set_dock_shape).
        unsafe { CreateRoundRectRgn(x, y, x + w + 1, y + h + 1, d, d) }
    }

    /// The window region for a shape: the RGN_OR union of its capsules (DECISIONS #35). The caller owns it.
    pub(super) fn region(shape: &Shape) -> HRGN {
        let rgn = round_rgn(&shape.main);
        if let Some(i) = shape.island {
            let island = round_rgn(&i);
            unsafe {
                let _ = CombineRgn(Some(rgn), Some(rgn), Some(island), RGN_OR);
                let _ = DeleteObject(island.into());
            }
        }
        rgn
    }

    impl Engine {
        fn monitor_index(&self, id: &str) -> Option<usize> {
            self.monitors.iter().position(|m| m.id == id)
        }

        fn scale(&self) -> f64 {
            dpi_scale(hwnd_of(self.hwnd))
        }

        /// The sizes to place at the destination: the page's live ones for that orientation.
        fn sizes_for(&self, o: Orientation) -> Shapes {
            self.sizes[idx(o)]
        }

        fn rest(&self, p: &Placement) -> (Frame, Anchor, f64) {
            let i = self.monitor_index(&p.monitor).unwrap_or(0);
            let m = &self.monitors[i];
            let (f, a) = rest_frame(m, p.spot, self.offset, self.box_l, self.dock_h, &self.sizes_for(p.orientation));
            (f, a, m.scale)
        }

        /// Applies a frame: region and clips if the shape changed, then the window if it moved or resized. Returns 1
        /// if the region was updated. No engine borrow is held (see `with_engine`).
        fn apply(&mut self, f: Frame) -> usize {
            let hwnd = hwnd_of(self.hwnd);
            let shape_changed = self.applied.is_none_or(|l| l.shape != f.shape);
            let moved = self.applied.is_none_or(|l| l.window != f.window);
            let sized = self.applied.is_none_or(|l| l.window.w != f.window.w || l.window.h != f.window.h);
            if shape_changed {
                unsafe {
                    // The system owns the region after SetWindowRgn.
                    SetWindowRgn(hwnd, Some(region(&f.shape)), true);
                }
                let m = f.shape.main;
                crate::backdrop::set_shape(m.x as f32, m.y as f32, m.w as f32, m.h as f32);
                crate::backdrop::set_island(f.shape.island.map(|i| (i.x as f32, i.y as f32, i.w as f32, i.h as f32)));
            }
            if moved {
                let w = f.window;
                let flags: SET_WINDOW_POS_FLAGS = SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER | if sized { SET_WINDOW_POS_FLAGS(0) } else { SWP_NOSIZE };
                unsafe {
                    let _ = SetWindowPos(hwnd, None, w.x as i32, w.y as i32, w.w as i32, w.h as i32, flags);
                }
            }
            self.applied = Some(f);
            *ON_SCREEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(f.shape.bounds().offset(f.window.x, f.window.y));
            usize::from(shape_changed)
        }

        /// Applies `make(scale)`, and again at the new scale if Windows switched the window's DPI inside the move.
        /// Returns (frame applied, region updates, the DPI switch if any).
        fn apply_dpi_safe(&mut self, make: impl Fn(&Engine, f64) -> Frame) -> (Frame, usize, Option<(f64, f64)>) {
            let s0 = self.scale();
            let f = make(self, s0);
            let mut n = self.apply(f);
            let s1 = self.scale();
            if s1 != s0 {
                self.applied = None; // force size, region and clips
                let f2 = make(self, s1);
                n += self.apply(f2);
                return (f2, n, Some((s0, s1)));
            }
            (f, n, None)
        }

        /// What the window, its region and the backdrop clips report back, compared with `f`.
        fn readback(&self, f: &Frame) -> Vec<String> {
            let hwnd = hwnd_of(self.hwnd);
            let mut notes = Vec::new();
            let mut wr = RECT::default();
            let _ = unsafe { GetWindowRect(hwnd, &mut wr) };
            let got = rect_of(wr);
            if mismatch(&f.window, &got, 0.5) {
                notes.push(format!("window want {:?} got {:?}", f.window, got));
            }
            unsafe {
                let rgn = CreateRectRgn(0, 0, 0, 0);
                if GetWindowRgn(hwnd, rgn).0 != 0 {
                    let mut rr = RECT::default();
                    GetRgnBox(rgn, &mut rr);
                    let rgot = rect_of(rr);
                    if mismatch(&f.shape.bounds(), &rgot, 1.0) {
                        notes.push(format!("region box want {:?} got {:?}", f.shape.bounds(), rgot));
                    }
                    let (inside, gap) = probe_points(&f.shape);
                    for (x, y) in inside {
                        if !PtInRegion(rgn, x as i32, y as i32).as_bool() {
                            notes.push(format!("region misses capsule point ({x:.0},{y:.0})"));
                        }
                    }
                    if let Some((x, y)) = gap
                        && PtInRegion(rgn, x as i32, y as i32).as_bool()
                    {
                        notes.push(format!("region covers the gap at ({x:.0},{y:.0})"));
                    }
                } else {
                    notes.push("no window region".into());
                }
                let _ = DeleteObject(rgn.into());
            }
            if let Some((x, y, w, h)) = crate::backdrop::shape() {
                let got = Rect::new(x as f64, y as f64, w as f64, h as f64);
                if mismatch(&f.shape.main, &got, 0.5) {
                    notes.push(format!("main clip want {:?} got {:?}", f.shape.main, got));
                }
            }
            if let Some((x, y, w, h)) = crate::backdrop::island_shape() {
                let got = Rect::new(x as f64, y as f64, w as f64, h as f64);
                let want = f.shape.island.unwrap_or(Rect::new(0.0, 0.0, 0.0, 0.0));
                if mismatch(&want, &got, 0.5) {
                    notes.push(format!("island clip want {:?} got {:?}", want, got));
                }
            } else if f.shape.island.is_some() && crate::backdrop::shape().is_some() {
                notes.push("island has no backdrop sprite".into());
            }
            notes
        }

        /// Counts a readback in the place test. Returns the notes.
        fn check(&self, f: &Frame) -> Vec<String> {
            if !self.checking {
                return Vec::new();
            }
            let notes = self.readback(f);
            CHECKS.fetch_add(1, Ordering::SeqCst);
            if !notes.is_empty() {
                MISMATCHES.fetch_add(1, Ordering::SeqCst);
            }
            notes
        }

        #[allow(clippy::too_many_arguments)]
        fn event(&mut self, phase: &'static str, progress: f64, ms: f64, cross: bool, opacity: f64, anchor: Anchor, target: &Placement) -> PlacementEvent {
            let scale = self.scale();
            let shapes = self.applied.map(|f| f.shape.scaled(1.0 / scale)).unwrap_or(Shape::one(Rect::new(0.0, 0.0, 0.0, 0.0)));
            self.told = Some(shapes);
            let ev = PlacementEvent {
                seq: SEQ.fetch_add(1, Ordering::SeqCst) + 1,
                phase,
                monitor: target.monitor.clone(),
                spot: target.spot,
                orientation: target.orientation,
                progress,
                ms,
                cross,
                content_opacity: opacity,
                shapes,
                anchor,
                pin: self.pin,
                box_width: self.applied.map_or(0.0, |f| f.window.w / scale),
                box_height: self.applied.map_or(0.0, |f| f.window.h / scale),
                max_width: max_capsule_width(self.box_l),
            };
            if phase != "move" {
                *SNAPSHOT.lock().unwrap_or_else(|e| e.into_inner()) = Some(ev.clone());
            }
            ev
        }

        fn landed(&self) {
            let m = self.monitor_index(&self.placement.monitor).map(|i| self.monitors[i].bounds);
            crate::windows::set_dock_monitor(m.map(|b| win_rect(&b)));
            REDECIDE.store(true, Ordering::SeqCst);
        }

        /// T18: applies the follow frame at the follow's pointer (or the catch-up's frame toward it). Returns the
        /// `move` event when the window-relative shape changed (a pure translation of the window sends nothing).
        fn follow_step(&mut self) -> Option<PlacementEvent> {
            let (pointer, grab, catch) = self.follow.as_ref().map(|f| (f.pointer, f.grab, f.catch))?;
            let cur = self.applied?;
            let i = self.monitor_index(&self.placement.monitor)?;
            let bounds = self.monitors[i].bounds;
            let scale = self.scale();
            let size = (cur.window.w, cur.window.h);
            let rest = shape_in_window(&self.anchor, &self.sizes_for(self.placement.orientation), scale, &Rect::new(0.0, 0.0, size.0, size.1));
            let target = follow_frame(&rest, size, pointer, grab, &bounds);
            let f = match catch {
                Some((from, t0, ms)) => {
                    let p = (t0.elapsed().as_secs_f64() * 1000.0 / ms).min(1.0);
                    if p >= 1.0
                        && let Some(fl) = self.follow.as_mut()
                    {
                        fl.catch = None;
                    }
                    // Both ends are the orientation's box on this monitor: a plain same-size interpolation.
                    same_monitor_frame(&from, &target, ease(p))
                }
                None => target,
            };
            CATCHING.store(self.follow.as_ref().is_some_and(|f| f.catch.is_some()), Ordering::SeqCst);
            self.apply(f);
            if self.told == Some(f.shape.scaled(1.0 / scale)) {
                return None;
            }
            let (anchor, at) = (self.anchor, self.placement.clone());
            Some(self.event("move", 0.0, 0.0, false, 1.0, anchor, &at))
        }
    }

    // --- T18: the drag's window path (main thread; `drag.rs` decides, this moves) -------------------------------------

    /// A drag starts with the pointer at `p`: where the dock is (or is heading) and the grab fraction.
    pub fn drag_begin(p: Point) -> Option<(Placement, Point)> {
        with_engine(|e| {
            let f = e.applied?;
            let home = e.glide.as_ref().map_or_else(|| e.placement.clone(), |g| g.to.clone());
            Some((home, crate::drag::grab_of(p, &f.shape.bounds().offset(f.window.x, f.window.y))))
        })
        .flatten()
    }

    /// What the magnet needs for one frame with the pointer at `p`: its monitor and every allowed spot there (its rest
    /// capsules at the page's live sizes).
    pub fn drag_facts(p: Point, grab: Point) -> Option<crate::drag::Facts> {
        with_engine(|e| {
            let m = crate::drag::monitor_at(&e.monitors, p.0, p.1)?.clone();
            let cands = crate::drag::allowed_spots(&m)
                .into_iter()
                .map(|spot| {
                    let (f, _) = rest_frame(&m, spot, e.offset, e.box_l, e.dock_h, &e.sizes_for(spot.orientation()));
                    let b = f.shape.bounds().offset(f.window.x, f.window.y);
                    crate::drag::Candidate { spot, rest: (b.cx(), b.cy()), size: (b.w, b.h) }
                })
                .collect();
            let monitors = e.monitors.iter().map(|m| (m.id.clone(), m.bounds)).collect();
            Some(crate::drag::Facts { pointer: p, grab, monitor: m.id, bounds: m.bounds, scale: m.scale, settled: e.glide.is_none(), cands, monitors, now: Instant::now() })
        })
        .flatten()
    }

    /// The dock follows the pointer `p` (grab point under it, clamped to its monitor). The first call after a hold
    /// starts the follow: the page hears `start` (it draws the backend's rects from here on) and, with `catch` (ms,
    /// from a release), the dock eases from its spot to the pointer first. Ignored while a glide runs.
    pub fn drag_follow(app: &AppHandle, p: Point, grab: Point, catch: Option<f64>) {
        let evs = with_engine(|e| {
            if e.glide.is_some() {
                return Vec::new();
            }
            let mut evs = Vec::new();
            if e.follow.is_none() {
                let from = e.applied;
                let catch = catch.filter(|ms| *ms > 0.0).and_then(|ms| from.map(|f| (f, Instant::now(), ms)));
                e.follow = Some(Follow { pointer: p, grab, catch });
                e.pin = pin_of(&e.anchor);
                let (anchor, at) = (e.anchor, e.placement.clone());
                evs.push(e.event("start", 0.0, 0.0, false, 1.0, anchor, &at));
            }
            if let Some(f) = e.follow.as_mut() {
                f.pointer = p;
                f.grab = grab;
            }
            evs.extend(e.follow_step());
            evs
        })
        .unwrap_or_default();
        for ev in evs {
            emit(app, ev);
        }
    }

    /// A snap, a teleport, a drop or a cancel: an ordinary move (it ends any follow), or a jump when `instant`.
    pub fn drag_place(app: &AppHandle, to: Placement, instant: bool) {
        start(app, to, instant);
    }

    /// The drag is over: a follow still left in the engine (a drag that ended abnormally) glides back to its last spot,
    /// so the dock rests somewhere and the page leaves its moving state.
    pub fn drag_settle() {
        CATCHING.store(false, Ordering::SeqCst);
        let back = with_engine(|e| e.follow.is_some().then(|| (e.app.clone(), e.placement.clone()))).flatten();
        if let Some((app, p)) = back {
            log("placement: a drag left the dock following; settling at its last spot");
            start(&app, p, false);
        }
    }

    /// The drag thread should keep posting frames even while the pointer is still.
    pub fn drag_needs_frames() -> bool {
        GLIDING.load(Ordering::SeqCst) || CATCHING.load(Ordering::SeqCst)
    }

    fn emit(app: &AppHandle, ev: PlacementEvent) {
        let _ = app.emit_to("dock", "dock-placement", ev);
    }

    /// Sizes and places the dock window at its first placement (M1's: the primary monitor's bottom middle) and sets
    /// up the engine. Main thread (`layout_dock`). Returns the first `layout` event (the page's layout).
    pub fn layout_window(app: &AppHandle, hwnd: isize, dock_h: f64, offset: f64, margin: f64) -> Result<PlacementEvent, String> {
        let monitors = crate::windows::monitors();
        let home = crate::dock_state::home(&monitors).ok_or("no monitors")?;
        let box_l = box_logical(&monitors, margin);
        let checking = crate::place_test_enabled();
        let sizes = [Shapes::one(max_capsule_width(box_l).min(dock_h * 4.0), dock_h), Shapes::pair()];
        let anchor = Anchor { x: 0.0, y: 0.0, h: Align::Center, v: Align::End };
        let pin = pin_of(&anchor);
        let mut e = Engine { app: app.clone(), hwnd, monitors, box_l, dock_h, pin, offset, margin, placement: home.clone(), anchor, sizes, applied: None, told: None, glide: None, follow: None, next_glide: 0, checking, rest_logged: false };
        for (i, m) in e.monitors.iter().enumerate() {
            log(&format!("placement: m{i} {} bounds {:?} work {:?} scale {} primary {}", m.id, m.bounds, m.work, m.scale, m.primary));
        }
        e.apply_dpi_safe(|e, _| e.rest(&e.placement).0);
        let (f, a, _) = e.rest(&home);
        e.anchor = a;
        e.pin = pin_of(&a);
        log(&format!("placement: union box {}x{} logical, horizontal box {:?}, vertical box {:?} (max horizontal capsule {}); window {:?} at {} {}", box_l.0, box_l.1, orientation_box(box_l, Orientation::Horizontal, dock_h), orientation_box(box_l, Orientation::Vertical, dock_h), max_capsule_width(box_l), f.window, home.monitor, home.spot.name()));
        e.landed();
        let ev = e.event("layout", 1.0, 0.0, false, 1.0, a, &home.clone());
        REDECIDE.store(false, Ordering::SeqCst); // the first layout: the mode was decided at launch
        ENGINE.with(|c| *c.borrow_mut() = Some(e));
        LAID_OUT.store(true, Ordering::SeqCst);
        Ok(ev)
    }

    /// The page's capsule sizes for an orientation (main thread). At rest in that orientation they are applied at
    /// once (region and clips only; the window never moves for a size change). During a glide they become the
    /// destination's sizes from the next frame on.
    pub fn set_shapes(orientation: Orientation, shapes: Shapes) {
        if engine_busy() {
            DEFERRED.with(|d| d.borrow_mut().shapes[idx(orientation)] = Some(shapes));
            return;
        }
        let moved = with_engine(|e| {
            e.sizes[idx(orientation)] = shapes;
            if e.glide.is_some() || orientation != e.placement.orientation {
                return None;
            }
            if e.follow.is_some() {
                return e.follow_step().map(|ev| (e.app.clone(), ev)); // following a drag: the new size at the pointer
            }
            let cur = e.applied?;
            let scale = e.scale();
            let f = Frame { window: cur.window, shape: shape_in_window(&e.anchor, &shapes, scale, &cur.window) };
            e.apply(f);
            let notes = e.check(&f);
            if !notes.is_empty() {
                log(&format!("placement: readback mismatch after a page shape: {}", notes.join("; ")));
            }
            if !e.rest_logged && shapes.main.w > 0.0 {
                e.rest_logged = true;
                let screen = f.shape.main.offset(f.window.x, f.window.y);
                log(&format!("placement: first page shape {}x{} logical; window {:?}; capsule on screen {:?}", shapes.main.w, shapes.main.h, f.window, screen));
            }
            None
        })
        .flatten();
        if let Some((app, ev)) = moved {
            emit(&app, ev);
        }
    }

    /// Asks for a move to `want` (any thread). Glides when the dock is visible; jumps when it is hidden.
    pub fn request(app: &AppHandle, want: Placement) {
        let a = app.clone();
        let _ = app.run_on_main_thread(move || start(&a, want, false));
    }

    /// `instant`: jump instead of gliding or teleporting (T18: a drag's snaps with reduced motion). Main thread.
    fn start(app: &AppHandle, want: Placement, instant: bool) {
        if engine_busy() {
            DEFERRED.with(|d| d.borrow_mut().request = Some((want, instant)));
            return;
        }
        let started = with_engine(|e| {
            refresh_monitors(e, "glide start");
            let to = crate::dock_state::resolve(&want, &e.monitors)?;
            if to != want {
                log(&format!("placement: asked for {} {} -> {} {}", want.monitor, want.spot.name(), to.monitor, to.spot.name()));
            }
            let visible = unsafe { IsWindowVisible(hwnd_of(e.hwnd)) }.as_bool();
            let from = e.applied?;
            let to_mon = e.monitor_index(&to.monitor)?;
            let from_mon = monitor_of(&from.window, &e.monitors);
            // Following a drag, the dock rests at no spot: even its last one is a real move (the follow ends here).
            let following = e.follow.take().is_some();
            CATCHING.store(false, Ordering::SeqCst);
            let at_rest = (!following).then_some(&e.placement);
            let mut action = start_action(&to, at_rest, e.glide.as_ref().map(|g| &g.to), visible, from_mon, e.scale(), to_mon, e.monitors[to_mon].scale);
            if instant && matches!(action, StartAction::Glide { .. }) {
                action = StartAction::Jump; // reduced motion: no glide and no fade either
            }
            let cross = match action {
                StartAction::Ignore => return None,
                StartAction::Jump => {
                    GLIDING.store(false, Ordering::SeqCst);
                    if let Some(old) = e.glide.take() {
                        old.done.store(true, Ordering::SeqCst);
                    }
                    jump(e, to, "end");
                    GLIDES_DONE.fetch_add(1, Ordering::SeqCst);
                    return None;
                }
                StartAction::Glide { cross } => cross,
            };
            if let Some(old) = e.glide.take() {
                old.done.store(true, Ordering::SeqCst);
                log(&format!("placement: glide {} retargeted", old.label));
            }
            // A box change (horizontal <-> vertical): grow the window to the union box first, along the edges the
            // capsules aren't anchored to, with the page pinned to the anchored ones.
            let scale = e.scale();
            let dest_box = orientation_box(e.box_l, to.orientation, e.dock_h);
            let same_size = |w: &Rect, b: (f64, f64)| (w.w / scale - b.0).abs() < 1.0 && (w.h / scale - b.1).abs() < 1.0;
            // A teleport or a reduced-motion fade jumps straight into the destination's rest window at half-way: no
            // union box.
            let animate = animations_on();
            let jumps = motion(cross, animate).jumps();
            let morph = !jumps && !same_size(&from.window, dest_box);
            let mut from = from;
            if morph && !same_size(&from.window, e.box_l) {
                let (uw, uh) = box_px(e.box_l, scale);
                let anchor = e.anchor;
                let mut grown = resized(&from, &anchor, uw, uh);
                if following && let Some(i) = from_mon {
                    grown = kept_on(&grown, &e.monitors[i].bounds); // a follow frame's union box may poke off its monitor
                }
                e.apply(grown);
                from = grown;
            }
            let glide_box = if morph { e.box_l } else { dest_box };
            e.next_glide += 1;
            let done = Arc::new(AtomicBool::new(false));
            let label = format!("m{} {} -> m{} {}", from_mon.map_or("?".into(), |i| i.to_string()), e.placement.spot.name(), to_mon, to.spot.name());
            let ms = if jumps { TELEPORT_MS } else { GLIDE_MS };
            let (_, to_anchor, _) = e.rest(&to);
            e.glide = Some(Glide {
                id: e.next_glide,
                to: to.clone(),
                from,
                cross,
                animate,
                jumps,
                morph,
                box_l: glide_box,
                ms,
                start: Instant::now(),
                last_frame: None,
                frame_ms: Vec::new(),
                apply_ms: Vec::new(),
                region_updates: 0,
                mismatches: 0,
                notes: Vec::new(),
                dpi_changes: Vec::new(),
                done: done.clone(),
                label,
            });
            GLIDING.store(true, Ordering::SeqCst);
            e.pin = pin_of(&e.anchor);
            let ev = e.event("start", 0.0, ms, cross, 1.0, to_anchor, &to);
            // A teleport decides the destination's mode now, before the grow-in (T16 bug: it grew in full, then
            // collapsed to the pill on landing). The foreground facts follow the destination monitor from here on.
            let early = redecide_at_start(&action);
            if early {
                let m = e.monitors[to_mon].bounds;
                crate::windows::set_dock_monitor(Some(win_rect(&m)));
            }
            Some((e.next_glide, done, ev, early))
        })
        .flatten();
        let Some((id, done, ev, early)) = started else { return };
        // The page must see this glide's `start` before the mode it leads to (it then snaps to that mode's sizes
        // instead of animating at the old spot), so the re-decide runs after the emit, not in `after_engine`.
        emit(app, ev);
        if early {
            redecide(app);
        }
        let app = app.clone();
        std::thread::Builder::new().name("driftbar-glide".into()).spawn(move || pace(app, id, done)).ok();
    }

    /// The pacing thread of one glide: one main-thread frame per DwmFlush (sleep fallback if it returns early), never
    /// more than one queued. Ends with the glide.
    fn pace(app: AppHandle, id: u64, done: Arc<AtomicBool>) {
        let pending = Arc::new(AtomicBool::new(false));
        let t0 = Instant::now();
        let mut last = Instant::now();
        while !done.load(Ordering::SeqCst) {
            let ok = unsafe { DwmFlush() }.is_ok();
            let dt = last.elapsed().as_secs_f64() * 1000.0;
            if !ok || dt < 4.0 {
                std::thread::sleep(Duration::from_micros(((16.67 - dt).max(0.0) * 1000.0) as u64));
            }
            last = Instant::now();
            if done.load(Ordering::SeqCst) {
                break;
            }
            if t0.elapsed() > Duration::from_secs(3) {
                log("placement: ERROR a glide ran over 3 s; finishing it");
                let a = app.clone();
                let _ = app.run_on_main_thread(move || tick(&a, id, true));
                break;
            }
            if pending.swap(true, Ordering::SeqCst) {
                continue; // the main thread hasn't run the previous frame yet
            }
            let (a, pnd) = (app.clone(), pending.clone());
            let _ = app.run_on_main_thread(move || {
                tick(&a, id, false);
                pnd.store(false, Ordering::SeqCst);
            });
        }
    }

    /// One main-thread frame of glide `id`.
    fn tick(app: &AppHandle, id: u64, force_end: bool) {
        let out = with_engine(|e| {
            let mut g = e.glide.take()?;
            if g.id != id {
                e.glide = Some(g);
                return None;
            }
            let now = Instant::now();
            let p = if force_end { 1.0 } else { (now.duration_since(g.start).as_secs_f64() * 1000.0 / g.ms).min(1.0) };
            if let Some(l) = g.last_frame {
                g.frame_ms.push(now.duration_since(l).as_secs_f64() * 1000.0);
            }
            g.last_frame = Some(now);
            let eased = ease(p);
            let t0 = Instant::now();
            let (f, n, dpi) = if p >= 1.0 {
                let to = g.to.clone();
                e.apply_dpi_safe(move |e, _| e.rest(&to).0)
            } else {
                let (from, to, jumps, animate, morph, box_l) = (g.from, g.to.clone(), g.jumps, g.animate, g.morph, g.box_l);
                e.apply_dpi_safe(move |e, _| {
                    let (rest, anchor, to_scale) = e.rest(&to);
                    if jumps {
                        return teleport_frame(&from, &rest, p, animate);
                    }
                    // A morph glides between union boxes: the destination's rest box grown the same way it will
                    // shrink back on landing.
                    let target = if morph {
                        let (uw, uh) = box_px(box_l, to_scale);
                        resized(&rest, &anchor, uw, uh)
                    } else {
                        rest
                    };
                    same_monitor_frame(&from, &target, eased)
                })
            };
            g.apply_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
            g.region_updates += n;
            if let Some((s0, s1)) = dpi {
                g.dpi_changes.push(format!("p={p:.2} scale {s0}->{s1}"));
            }
            let notes = e.check(&f);
            if !notes.is_empty() {
                g.mismatches += 1;
                if g.notes.len() < 4 {
                    g.notes.push(format!("p={p:.2}: {}", notes.join("; ")));
                }
            }
            // The page pins to the start's edges for the grow, to the destination's for the shrink on landing.
            e.pin = if p < 0.5 { e.pin } else { pin_of(&e.rest(&g.to).1) };
            if p < 1.0 {
                let scale = e.scale();
                let now_shape = f.shape.scaled(1.0 / scale);
                // A fade keeps the shape on each half, so it must still send `move` for the content opacity.
                let changed = e.told != Some(now_shape) || g.jumps || g.morph;
                let ev = changed.then(|| {
                    let (to, anchor) = (g.to.clone(), e.anchor);
                    e.event("move", p, g.ms, g.cross, content_opacity(g.jumps, p), anchor, &to)
                });
                e.glide = Some(g);
                return Some((ev, None));
            }
            // Landed.
            g.done.store(true, Ordering::SeqCst);
            GLIDING.store(false, Ordering::SeqCst);
            e.placement = g.to.clone();
            let (_, anchor, _) = e.rest(&g.to);
            e.anchor = anchor;
            e.pin = pin_of(&anchor);
            e.landed();
            let ev = e.event("end", 1.0, g.ms, g.cross, 1.0, anchor, &g.to.clone());
            let (n, p50, p95, max) = summary(&g.frame_ms);
            let (_, a50, _, amax) = summary(&g.apply_ms);
            let over = g.frame_ms.iter().filter(|ms| **ms > 25.0).count();
            let line = format!(
                "glide: {} | {} frames, intervals p50 {p50:.1} p95 {p95:.1} max {max:.1} ms, {over} over 25 ms | apply p50 {a50:.2} max {amax:.2} ms | region+clip updates {} | readback mismatching frames {}{}{}{}",
                g.label,
                n + 1,
                g.region_updates,
                if e.checking { g.mismatches.to_string() } else { "not checked".into() },
                if g.dpi_changes.is_empty() { String::new() } else { format!(" | DPI change: {}", g.dpi_changes.join(", ")) },
                if g.notes.is_empty() { String::new() } else { format!(" | mismatches: {}", g.notes.join(" / ")) },
                match (g.cross, g.morph) {
                    (true, _) => " | teleport",
                    (false, true) => " | box change",
                    _ => "",
                },
            );
            Some((Some(ev), Some(line)))
        })
        .flatten();
        let Some((ev, line)) = out else { return };
        if let Some(ev) = ev {
            emit(app, ev);
        }
        if let Some(line) = line {
            log(&line);
            GLIDES_DONE.fetch_add(1, Ordering::SeqCst);
            // The pill / hidden re-decide for the new monitor already ran in `after_engine` (the landing set it).
            if RELAYOUT_PENDING.swap(false, Ordering::SeqCst) {
                display_event(app, "after a glide");
            }
        }
    }

    /// Jumps (no animation) to `to`: the rest frame applied at once, the page told with a `phase` event.
    fn jump(e: &mut Engine, to: Placement, phase: &'static str) {
        let target = to.clone();
        let (f, _, _) = e.apply_dpi_safe(move |e, _| e.rest(&target).0);
        e.placement = to.clone();
        let (_, anchor, _) = e.rest(&to);
        e.anchor = anchor;
        e.pin = pin_of(&anchor);
        e.landed();
        let notes = e.check(&f);
        if !notes.is_empty() {
            log(&format!("placement: readback mismatch after a jump: {}", notes.join("; ")));
        }
        let ev = e.event(phase, 1.0, 0.0, false, 1.0, anchor, &to);
        emit(&e.app, ev);
    }

    /// Re-reads the monitors; on a change, re-lays the dock out (a jump) where it can stay. Returns whether it did.
    fn refresh_monitors(e: &mut Engine, why: &str) -> bool {
        let now = crate::windows::monitors();
        if now.is_empty() || now == e.monitors {
            return false;
        }
        log(&format!("placement: monitors changed ({why}): {} -> {}", e.monitors.len(), now.len()));
        for (i, m) in now.iter().enumerate() {
            log(&format!("placement: m{i} {} bounds {:?} work {:?} scale {} primary {}", m.id, m.bounds, m.work, m.scale, m.primary));
        }
        e.monitors = now;
        e.box_l = box_logical(&e.monitors, e.margin);
        let to = crate::dock_state::resolve(&e.placement, &e.monitors).unwrap_or_else(|| e.placement.clone());
        if to != e.placement {
            log(&format!("placement: {} {} is not available; going to {} {}", e.placement.monitor, e.placement.spot.name(), to.monitor, to.spot.name()));
        }
        e.applied = None; // the box size or scale may have changed: apply everything
        jump(e, to, "layout");
        true
    }

    /// The dock window's own DPI changed while at rest (the user re-scaled its monitor): re-apply the rest frame at
    /// once at the new scale, so the region and clips never sit in stale physical px (T14 review fix 5). During a
    /// glide the glide re-applies its frames itself. Main thread.
    pub fn dock_scale_changed(_app: &AppHandle) {
        if engine_busy() {
            DEFERRED.with(|d| d.borrow_mut().rescale = true);
            return;
        }
        with_engine(|e| {
            if e.glide.is_some() || e.follow.is_some() || e.applied.is_none() {
                return; // a glide or a drag's follow applies its own frames (the follow stays on its monitor)
            }
            let applied_scale = e.monitor_index(&e.placement.monitor).map(|i| e.monitors[i].scale);
            if applied_scale == Some(e.scale()) && e.applied.is_some_and(|f| f == e.rest(&e.placement).0) {
                return; // nothing stale (our own crossing already landed at this scale)
            }
            // Re-read the monitors first: the scale lives there too.
            if !refresh_monitors(e, "dock scale changed") {
                e.applied = None;
                let p = e.placement.clone();
                jump(e, p, "layout");
            }
            log(&format!("placement: re-applied at scale {} after the dock's DPI changed", e.scale()));
        });
    }

    /// A display, scaling or settings change (debounced by the caller; main thread). During a glide it waits for
    /// the glide to end.
    pub fn display_event(_app: &AppHandle, why: &str) {
        let why = why.to_string();
        with_engine(|e| {
            if e.glide.is_some() || e.follow.is_some() {
                RELAYOUT_PENDING.store(true, Ordering::SeqCst); // a drag's drop or cancel ends with a glide or a jump
                return;
            }
            if refresh_monitors(e, &why) {
                let p = &e.placement;
                log(&format!("placement: re-laid out at {} {}", p.monitor, p.spot.name()));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect::new(x, y, w, h)
    }
    /// Jason's monitors (no takeover: a 48 px taskbar on the primary).
    fn m0() -> Monitor {
        Monitor { id: "m0".into(), bounds: r(0.0, 0.0, 1920.0, 1080.0), work: r(0.0, 0.0, 1920.0, 1032.0), scale: 1.0, primary: true }
    }
    fn m1() -> Monitor {
        let b = r(-2880.0, -435.0, 2880.0, 1800.0);
        Monitor { id: "m1".into(), bounds: b, work: b, scale: 1.75, primary: false }
    }
    const OFF: f64 = 12.0;
    const DOCK_H: f64 = 56.0;
    fn dock(w: f64) -> Shapes {
        Shapes::one(w, 56.0)
    }

    /// T18: the follow frame keeps the grab point under the pointer, slides freely across the (nearly monitor-wide)
    /// horizontal box, and keeps the window and the capsules inside the pointer's monitor, on both monitors and scales.
    #[test]
    fn a_follow_keeps_the_grab_under_the_pointer_and_stays_on_the_monitor() {
        let union = box_logical(&[m0(), m1()], OFF);
        for m in [m0(), m1()] {
            for (spot, sizes) in [(Spot::BottomMiddle, dock(700.0)), (Spot::LeftMiddle, Shapes::pair())] {
                let (rest, _) = rest_frame(&m, spot, OFF, union, DOCK_H, &sizes);
                let size = (rest.window.w, rest.window.h);
                let grab = (0.3, 0.4);
                let on_screen = |f: &Frame| f.shape.bounds().offset(f.window.x, f.window.y);
                let check = |f: &Frame, what: &str| {
                    assert!(m.bounds.contains(&f.window), "{} {} {what}: window {:?} inside the monitor", m.id, spot.name(), f.window);
                    assert!(m.bounds.contains(&on_screen(f)), "{} {} {what}: capsules inside the monitor", m.id, spot.name());
                    assert_eq!((f.window.w, f.window.h), size, "the window keeps its box");
                    assert_eq!((f.shape.main.w, f.shape.main.h), (rest.shape.main.w, rest.shape.main.h), "the dock keeps its size");
                    if let (Some(i), Some(j)) = (f.shape.island, rest.shape.island) {
                        assert_eq!(f.shape.main.y - i.bottom(), rest.shape.main.y - j.bottom(), "the pair keeps its gap");
                    }
                };
                // Mid-screen, and 100 px further right: the grab point stays under the pointer.
                for dx in [0.0, 100.0] {
                    let p = (m.bounds.cx() + dx, m.bounds.cy());
                    let f = follow_frame(&rest.shape, size, p, grab, &m.bounds);
                    check(&f, "mid-screen");
                    let b = on_screen(&f);
                    assert!((b.x + grab.0 * b.w - p.0).abs() <= 1.0 && (b.y + grab.1 * b.h - p.1).abs() <= 1.0, "{} {}: grab under the pointer at dx {dx}", m.id, spot.name());
                }
                // Past the top-left corner and the bottom-right corner: clamped flush to the monitor's edges.
                let f = follow_frame(&rest.shape, size, (m.bounds.x + 1.0, m.bounds.y + 1.0), grab, &m.bounds);
                check(&f, "top left");
                assert_eq!((on_screen(&f).x, on_screen(&f).y), (m.bounds.x, m.bounds.y));
                let f = follow_frame(&rest.shape, size, (m.bounds.right() - 1.0, m.bounds.bottom() - 1.0), grab, &m.bounds);
                check(&f, "bottom right");
                assert_eq!((on_screen(&f).right(), on_screen(&f).bottom()), (m.bounds.right(), m.bounds.bottom()));
            }
        }
    }

    /// T18: a morph's union box grown from a follow frame high on m0 would poke above it; it is moved back inside the
    /// monitor with the capsules unmoved on the screen.
    #[test]
    fn a_union_box_grown_from_a_follow_frame_stays_on_the_monitor() {
        let m = m0();
        let shape = Shape::one(r(500.0, 700.0, 700.0, 56.0));
        let grown = Frame { window: r(0.0, -400.0, 1621.0, 778.0), shape };
        let kept = kept_on(&grown, &m.bounds);
        assert!(m.bounds.contains(&kept.window));
        assert_eq!(kept.shape.offset(kept.window.x, kept.window.y), shape.offset(0.0, -400.0), "the capsules stay put on the screen");
    }

    #[test]
    fn bezier_matches_the_css_curve() {
        assert_eq!(ease(0.0), 0.0);
        assert_eq!(ease(1.0), 1.0);
        let mut prev = 0.0;
        for i in 1..=100 {
            let v = ease(i as f64 / 100.0);
            assert!(v >= prev - 1e-9 && v <= 1.0 + 1e-9, "monotonic, no overshoot");
            prev = v;
        }
        assert!(ease(0.25) > 0.5, "front-loaded: {}", ease(0.25));
    }

    /// The fixtures the TS twin (`layoutCapsules`, src/lib/dockState.placement.test.ts) checks too.
    #[test]
    fn layout_rule_fixtures() {
        let bottom = Anchor { x: 802.5, y: 770.0, h: Align::Center, v: Align::End };
        assert_eq!(layout(&bottom, &dock(900.0)), Shape::one(r(352.5, 714.0, 900.0, 56.0)));
        let right = Anchor { x: 1597.0, y: 389.0, h: Align::End, v: Align::Center };
        let pair = layout(&right, &Shapes::pair());
        assert_eq!(pair.main, r(1541.0, 193.0, 56.0, 577.0));
        assert_eq!(pair.island, Some(r(1541.0, 8.0, 56.0, 177.0)));
        let left = Anchor { x: 8.0, y: 389.0, h: Align::Start, v: Align::Center };
        let pill = layout(&left, &Shapes::one(PILL_V.0, PILL_V.1));
        assert_eq!(pill, Shape::one(r(8.0, 333.0, 28.0, 112.0)), "no island: the main capsule's centre");
        let grow = Shapes { main: Size { w: 56.0, h: 300.0 }, island: Some(Size { w: 40.0, h: 40.0 }), gap: Some(-20.0), reach: None };
        // The pair is 300 + 20 tall (the island reaches 20 above the main capsule): top 229, main at 249.
        assert_eq!(layout(&left, &grow).main, r(8.0, 249.0, 56.0, 300.0));
        assert_eq!(layout(&left, &grow).island, Some(r(8.0, 229.0, 40.0, 40.0)));
        let tiny = Shapes { island: Some(Size { w: 0.0, h: 0.0 }), ..dock(500.0) };
        assert_eq!(layout(&left, &tiny).island, None, "a 0 x 0 island is none");
        let top = Anchor { x: 8.0, y: 8.0, h: Align::Start, v: Align::Start };
        assert_eq!(layout(&top, &dock(500.0)), Shape::one(r(8.0, 8.0, 500.0, 56.0)));
    }

    /// T27 bug 1: a side spot's anchor is the pair's centre, and the layout centres the real pair on it (M3's island
    /// with the glance tiles is 295, not M2's 177). So the island never leaves the top of the box, at k 1 or 0.8, up
    /// to the page's column cap (`columnMax` in src/lib/dockState.ts); the TS twin checks the same cases.
    #[test]
    fn the_vertical_pair_is_centred_and_stays_in_the_box() {
        let box_l = (MAIN_V.0 + 2.0 * BOX_PAD, PAIR_H + 2.0 * BOX_PAD);
        assert_eq!(box_l.1, 778.0);
        for h in [Align::Start, Align::End] {
            let (ax, ay) = anchor_in_box(box_l, h, Align::Center);
            let a = Anchor { x: ax, y: ay, h, v: Align::Center };
            for k in [1.0, 0.8] {
                let (island, gap) = (295.0 * k, ISLAND_GAP * k);
                let cap = box_l.1 - 2.0 * BOX_PAD - island - gap; // columnMax
                for main in [400.0, cap] {
                    let s = Shapes { main: Size { w: 56.0 * k, h: main }, island: Some(Size { w: 56.0 * k, h: island }), gap: Some(gap), reach: Some(island + gap) };
                    let l = layout(&a, &s);
                    let i = l.island.expect("an island");
                    assert!(i.y >= -1e-9, "k {k}, main {main}: island top {}", i.y);
                    assert!(l.main.bottom() <= box_l.1 + 1e-9, "k {k}, main {main}: main bottom {}", l.main.bottom());
                    assert!(((i.y + l.main.bottom()) / 2.0 - box_l.1 / 2.0).abs() < 1e-9, "k {k}, main {main}: centred");
                }
            }
        }
        // On the screen: the M3 pair at a side spot is centred in the work area on both of Jason's monitors.
        for (m, k) in [(m0(), 1.0), (m1(), 0.8)] {
            let s = Shapes { main: Size { w: 56.0 * k, h: 400.0 }, island: Some(Size { w: 56.0 * k, h: 295.0 * k }), gap: Some(ISLAND_GAP * k), reach: Some((295.0 + ISLAND_GAP) * k) };
            let (f, _) = rest_frame(&m, Spot::RightMiddle, OFF, box_logical(&[m0(), m1()], OFF), DOCK_H, &s);
            let i = f.shape.island.expect("an island");
            let (top, bottom) = (i.y + f.window.y, f.shape.main.bottom() + f.window.y);
            assert!(i.y >= 0.0, "{}: island top {} in the window", m.id, i.y);
            assert!(((top + bottom) / 2.0 - m.work.cy()).abs() <= 1.0, "{}: pair centre {} vs work-area centre {}", m.id, (top + bottom) / 2.0, m.work.cy());
        }
    }

    /// T27 (B): the pill reports the full pair's reach, so the main capsule's centre is the same in the pill and the
    /// full dock (the island grows out of the pill; the main capsule doesn't slide), at k 1 and 0.8.
    #[test]
    fn the_main_capsule_stays_put_between_the_vertical_pill_and_the_full_dock() {
        let box_l = (MAIN_V.0 + 2.0 * BOX_PAD, PAIR_H + 2.0 * BOX_PAD);
        let (ax, ay) = anchor_in_box(box_l, Align::End, Align::Center);
        let a = Anchor { x: ax, y: ay, h: Align::End, v: Align::Center };
        for k in [1.0, 0.8] {
            let reach = Some((295.0 + ISLAND_GAP) * k);
            let full = Shapes { main: Size { w: 56.0 * k, h: 400.0 }, island: Some(Size { w: 56.0 * k, h: 295.0 * k }), gap: Some(ISLAND_GAP * k), reach };
            // dockState.ts verticalShapes("pill"): a zero-height island of the pill's width, no gap, the full reach.
            let pill = Shapes { main: Size { w: 28.0 * k, h: 54.0 * k }, island: Some(Size { w: 28.0 * k, h: 0.0 }), gap: Some(0.0), reach };
            let (f, p) = (layout(&a, &full), layout(&a, &pill));
            assert_eq!(p.island, None, "k {k}: the pill has no island");
            assert!((f.main.cy() - p.main.cy()).abs() < 1e-9, "k {k}: main centre {} (full) vs {} (pill)", f.main.cy(), p.main.cy());
            assert_eq!(f.main.right(), p.main.right(), "k {k}: same screen-side edge");
        }
    }

    fn all_spots() -> [Spot; 8] {
        crate::dock_state::SPOTS
    }

    fn sizes_for(spot: Spot) -> Shapes {
        match spot.orientation() {
            Orientation::Horizontal => dock(1000.0),
            Orientation::Vertical => Shapes::pair(),
        }
    }

    #[test]
    fn the_box_fits_the_narrowest_monitor_and_holds_the_pair() {
        assert_eq!(box_logical(&[m0(), m1()], OFF), (1621.0, 778.0), "m1: 2880 / 1.75 = 1645.7 logical, minus 2 x 12");
        assert_eq!(box_logical(&[m0()], OFF), (1896.0, 778.0), "one monitor: M1's max dock width");
        assert_eq!(max_capsule_width((1621.0, 778.0)), 1605.0);
        assert_eq!(box_logical(&[], OFF), (1896.0, 778.0), "no monitors: a sane default");
    }

    #[test]
    fn bottom_middle_on_the_primary_is_m1s_place() {
        // M1: bottom-centred on the work area, --dock-offset above its bottom.
        let (f, a) = rest_frame(&m0(), Spot::BottomMiddle, OFF, (1621.0, 778.0), DOCK_H, &dock(900.0));
        let screen = f.shape.main.offset(f.window.x, f.window.y);
        assert_eq!(screen, r(510.0, 1032.0 - 12.0 - 56.0, 900.0, 56.0));
        assert_eq!((a.h, a.v), (Align::Center, Align::End));
        assert_eq!(layout(&a, &dock(900.0)).main, f.shape.main, "the page's layout of the anchor = the backend's");
    }

    #[test]
    fn every_rest_frame_stays_on_its_monitor_and_holds_its_shape() {
        let box_l = box_logical(&[m0(), m1()], OFF);
        for m in [m0(), m1()] {
            for spot in all_spots() {
                let (f, a) = rest_frame(&m, spot, OFF, box_l, DOCK_H, &sizes_for(spot));
                assert!(m.bounds.contains(&f.window), "{} {spot:?}: window {:?} off {:?}", m.id, f.window, m.bounds);
                let unclamped = layout(&a, &sizes_for(spot)).scaled(m.scale).round();
                assert_eq!(unclamped, f.shape, "{} {spot:?}: the shape fits the box without clamping", m.id);
                for c in f.shape.capsules() {
                    assert!(m.work.contains(&c.offset(f.window.x, f.window.y)), "{} {spot:?}: capsule {c:?} outside the work area", m.id);
                }
            }
        }
    }

    #[test]
    fn a_size_change_never_moves_the_rest_window() {
        let box_l = box_logical(&[m0(), m1()], OFF);
        for spot in all_spots() {
            let a = rest_frame(&m0(), spot, OFF, box_l, DOCK_H, &dock(300.0)).0.window;
            let b = rest_frame(&m0(), spot, OFF, box_l, DOCK_H, &dock(1200.0)).0.window;
            let c = rest_frame(&m0(), spot, OFF, box_l, DOCK_H, &Shapes::one(PILL_V.0, PILL_V.1)).0.window;
            assert!(a == b && b == c, "{spot:?}");
        }
    }

    #[test]
    fn side_spots_centre_the_pair_and_the_pill_sits_on_the_main_capsule() {
        let box_l = box_logical(&[m0(), m1()], OFF);
        let m = m0();
        let (f, a) = rest_frame(&m, Spot::RightMiddle, OFF, box_l, DOCK_H, &Shapes::pair());
        let b = f.shape.bounds().offset(f.window.x, f.window.y);
        assert!((b.cy() - m.work.cy()).abs() <= 1.0, "pair centred: {b:?}");
        assert_eq!(b.right(), m.work.right() - 12.0, "screen-side edge at --dock-offset");
        let island = f.shape.island.unwrap();
        assert_eq!(f.shape.main.y - island.bottom(), 8.0, "--island-gap");
        let pill = layout(&a, &Shapes { reach: Some(ISLAND.1 + ISLAND_GAP), ..Shapes::one(PILL_V.0, PILL_V.1) }).main;
        assert_eq!(pill.cy(), f.shape.main.cy(), "the vertical pill at the main capsule's centre");
        assert_eq!(pill.right(), f.shape.main.right());
    }

    #[test]
    fn same_monitor_glides_hold_the_shape_inside_the_window_every_frame() {
        let box_l = box_logical(&[m0(), m1()], OFF);
        let m = m0();
        let pairs = [(Spot::BottomMiddle, Spot::BottomRight), (Spot::BottomRight, Spot::TopMiddle), (Spot::RightMiddle, Spot::LeftMiddle), (Spot::TopLeft, Spot::BottomLeft)];
        for (a, b) in pairs {
            let from = rest_frame(&m, a, OFF, box_l, DOCK_H, &sizes_for(a)).0;
            let to = rest_frame(&m, b, OFF, box_l, DOCK_H, &sizes_for(b)).0;
            for i in 0..=40 {
                let e = ease(i as f64 / 40.0);
                let f = same_monitor_frame(&from, &to, e);
                let ideal = Shape::lerp(&from.shape.offset(from.window.x, from.window.y), &to.shape.offset(to.window.x, to.window.y), e).offset(-f.window.x, -f.window.y).round();
                assert_eq!(f.shape, ideal, "{a:?}->{b:?} at {e}: no clamping needed");
                assert!(m.bounds.contains(&f.window), "{a:?}->{b:?}: the window stays on the monitor");
            }
            assert_eq!(same_monitor_frame(&from, &to, 0.0), from, "{a:?}->{b:?}: starts where it is");
            assert_eq!(same_monitor_frame(&from, &to, 1.0), to, "{a:?}->{b:?}: lands on the rest frame");
        }
    }

    #[test]
    fn a_pure_translation_leaves_the_region_unchanged() {
        // Bottom left -> top left: same alignment across, the box clamped the same way: only the window moves.
        let box_l = box_logical(&[m0(), m1()], OFF);
        let from = rest_frame(&m0(), Spot::BottomLeft, OFF, box_l, DOCK_H, &dock(700.0)).0;
        let to = rest_frame(&m0(), Spot::TopLeft, OFF, box_l, DOCK_H, &dock(700.0)).0;
        assert_ne!(from.window, to.window);
        for i in 0..=20 {
            let f = same_monitor_frame(&from, &to, ease(i as f64 / 20.0));
            assert_eq!(f.shape.main.x, from.shape.main.x);
        }
    }

    /// The two ends of a box-change glide on one monitor: each rest frame grown to the union box.
    fn morph_ends(m: &Monitor, a: Spot, b: Spot) -> (Frame, Frame, Frame, Frame) {
        let box_l = box_logical(&[m0(), m1()], OFF);
        let (fa, aa) = rest_frame(m, a, OFF, box_l, DOCK_H, &sizes_for(a));
        let (fb, ab) = rest_frame(m, b, OFF, box_l, DOCK_H, &sizes_for(b));
        let (uw, uh) = box_px(box_l, m.scale);
        (fa, resized(&fa, &aa, uw, uh), fb, resized(&fb, &ab, uw, uh))
    }

    #[test]
    fn each_orientation_rests_in_its_own_small_box() {
        let box_l = box_logical(&[m0(), m1()], OFF);
        assert_eq!(orientation_box(box_l, Orientation::Horizontal, DOCK_H), (1621.0, 72.0));
        assert_eq!(orientation_box(box_l, Orientation::Vertical, DOCK_H), (72.0, 778.0));
        let (h, _) = rest_frame(&m1(), Spot::BottomMiddle, OFF, box_l, DOCK_H, &dock(1000.0));
        assert_eq!((h.window.w, h.window.h), (2837.0, 126.0), "m1 bottom: 0.36 Mpx instead of 3.9");
        let (v, _) = rest_frame(&m1(), Spot::RightMiddle, OFF, box_l, DOCK_H, &Shapes::pair());
        assert_eq!((v.window.w, v.window.h), (126.0, 1362.0));
    }

    #[test]
    fn a_box_change_grows_and_shrinks_along_the_free_edges_and_keeps_the_shape_on_screen() {
        for m in [m0(), m1()] {
            for (a, b) in [(Spot::BottomMiddle, Spot::RightMiddle), (Spot::LeftMiddle, Spot::BottomMiddle), (Spot::TopLeft, Spot::LeftMiddle), (Spot::RightMiddle, Spot::TopRight)] {
                let (fa, ua, fb, ub) = morph_ends(&m, a, b);
                // The capsules don't move on the screen when the window grows or shrinks.
                assert_eq!(ua.shape.offset(ua.window.x, ua.window.y), fa.shape.offset(fa.window.x, fa.window.y), "{} {a:?}: grow", m.id);
                assert_eq!(ub.shape.offset(ub.window.x, ub.window.y), fb.shape.offset(fb.window.x, fb.window.y), "{} {b:?}: shrink", m.id);
                // The anchored edges stay: bottom spots keep the bottom, side spots the screen-side edge.
                match a {
                    Spot::BottomMiddle => assert_eq!(ua.window.bottom(), fa.window.bottom()),
                    Spot::LeftMiddle => assert_eq!(ua.window.x, fa.window.x),
                    Spot::RightMiddle => assert_eq!(ua.window.right(), fa.window.right()),
                    Spot::TopLeft => assert_eq!((ua.window.x, ua.window.y), (fa.window.x, fa.window.y)),
                    _ => {}
                }
                // The page pinned to those edges sees no change: distance to the pinned edges is the same.
                let p = pin_of(&rest_frame(&m, a, OFF, box_logical(&[m0(), m1()], OFF), DOCK_H, &sizes_for(a)).1);
                let dist = |f: &Frame| {
                    let c = f.shape.main;
                    (if p.h == EdgeH::Right { f.window.w - c.right() } else { c.x }, if p.v == EdgeV::Bottom { f.window.h - c.bottom() } else { c.y })
                };
                assert_eq!(dist(&ua), dist(&fa), "{} {a:?}: pinned position", m.id);
                // The grown window stays on its monitor (no DPI switch from the grow).
                assert_eq!(monitor_of(&ua.window, &[m0(), m1()]).map(|i| [m0(), m1()][i].id.clone()), Some(m.id.clone()));
                // Every frame of the union glide holds the shape without clamping.
                for i in 0..=40 {
                    let e = ease(i as f64 / 40.0);
                    let f = same_monitor_frame(&ua, &ub, e);
                    let ideal = Shape::lerp(&ua.shape.offset(ua.window.x, ua.window.y), &ub.shape.offset(ub.window.x, ub.window.y), e).offset(-f.window.x, -f.window.y).round();
                    assert_eq!(f.shape, ideal, "{} {a:?}->{b:?} at {e}", m.id);
                }
            }
        }
    }

    #[test]
    fn a_split_grows_the_island_out_of_the_main_capsule() {
        let (_, ua, _, ub) = morph_ends(&m0(), Spot::BottomMiddle, Spot::RightMiddle);
        let mid = same_monitor_frame(&ua, &ub, 0.05);
        let island = mid.shape.island.expect("an island while splitting");
        assert!(island.w <= mid.shape.main.w.min(mid.shape.main.h) + 2.0, "starts as the seed circle: {island:?}");
        assert_eq!(same_monitor_frame(&ub, &ua, 1.0).shape.island, None, "merged back at the end");
    }

    #[test]
    fn pins_follow_the_anchor() {
        let pin = |h, v| pin_of(&Anchor { x: 0.0, y: 0.0, h, v });
        assert_eq!(pin(Align::Center, Align::End), Pin { h: EdgeH::Left, v: EdgeV::Bottom });
        assert_eq!(pin(Align::End, Align::Center), Pin { h: EdgeH::Right, v: EdgeV::Top });
        assert_eq!(pin(Align::Start, Align::Start), Pin { h: EdgeH::Left, v: EdgeV::Top });
        assert_eq!(serde_json::to_value(pin(Align::End, Align::End)).unwrap(), serde_json::json!({ "h": "right", "v": "bottom" }));
    }

    #[test]
    fn a_teleport_shrinks_jumps_once_and_grows_inside_its_windows() {
        let box_l = box_logical(&[m0(), m1()], OFF);
        // Both directions, with and without an orientation change (m0 bottom middle <-> m1 right-edge pair).
        let cases = [
            (rest_frame(&m0(), Spot::BottomMiddle, OFF, box_l, DOCK_H, &dock(1000.0)).0, rest_frame(&m1(), Spot::BottomMiddle, OFF, box_l, DOCK_H, &dock(1000.0)).0),
            (rest_frame(&m1(), Spot::RightMiddle, OFF, box_l, DOCK_H, &Shapes::pair()).0, rest_frame(&m0(), Spot::BottomMiddle, OFF, box_l, DOCK_H, &dock(760.0)).0),
            (rest_frame(&m0(), Spot::BottomMiddle, OFF, box_l, DOCK_H, &dock(760.0)).0, rest_frame(&m1(), Spot::RightMiddle, OFF, box_l, DOCK_H, &Shapes::pair()).0),
        ];
        for (from, to) in cases {
            assert_eq!(teleport_frame(&from, &to, 0.0, true), from, "no jump at the start");
            assert_eq!(teleport_frame(&from, &to, 1.0, true), to, "lands exactly on the rest frame");
            let mut windows = Vec::new();
            let mut last_main_w = f64::INFINITY;
            for i in 0..=40 {
                let p = i as f64 / 40.0;
                let f = teleport_frame(&from, &to, p, true);
                if windows.last() != Some(&f.window) {
                    windows.push(f.window);
                }
                for c in f.shape.capsules() {
                    assert!(Rect::new(0.0, 0.0, f.window.w, f.window.h).contains(&c), "p {p}: {c:?} outside the window");
                    assert!(c.w >= TELEPORT_MIN.min(c.w) && c.w > 0.0 && c.h > 0.0, "never an empty region");
                }
                if p < 0.5 {
                    assert!(f.shape.main.w <= last_main_w, "shrinks");
                    last_main_w = f.shape.main.w;
                    // It shrinks about the main capsule's centre (within rounding).
                    assert!((f.shape.main.cx() - from.shape.main.cx()).abs() <= 1.0);
                }
            }
            assert_eq!(windows, vec![from.window, to.window], "one jump, nothing in between");
            // At its smallest, either side of the jump, it is a few pixels; the content is hidden there.
            let low = teleport_frame(&from, &to, 0.49, true).shape.main;
            assert!(low.w <= 0.1 * from.shape.main.w + TELEPORT_MIN && low.h <= 0.1 * from.shape.main.h + TELEPORT_MIN, "{low:?}");
            assert_eq!(content_opacity(true, 0.49), 0.0);
            assert_eq!(content_opacity(true, 0.51), 0.0);
        }
    }

    #[test]
    fn a_teleport_decides_the_destination_mode_before_it_grows_in() {
        assert!(redecide_at_start(&StartAction::Glide { cross: true }));
        assert!(!redecide_at_start(&StartAction::Glide { cross: false }), "same monitor: the landing decides");
        assert!(!redecide_at_start(&StartAction::Jump), "a jump re-decides as it lands");
        assert!(!redecide_at_start(&StartAction::Ignore));
    }

    #[test]
    fn the_motion_plan_fades_whenever_animation_effects_are_off() {
        assert_eq!(motion(false, true), Motion::Glide);
        assert_eq!(motion(true, true), Motion::Teleport);
        assert_eq!(motion(false, false), Motion::Fade, "reduced motion: a same-monitor move fades, it doesn't glide");
        assert_eq!(motion(true, false), Motion::Fade);
        assert!(!Motion::Glide.jumps());
        assert!(Motion::Teleport.jumps() && Motion::Fade.jumps());
    }

    #[test]
    fn reduced_motion_on_one_monitor_fades_out_jumps_once_and_fades_in() {
        // Same monitor, horizontal -> vertical: with no animation effects the shape never morphs or travels. The start
        // frame holds until half-way, then the rest frame at the new spot; the content is hidden around the jump.
        let box_l = box_logical(&[m0(), m1()], OFF);
        let from = rest_frame(&m0(), Spot::BottomMiddle, OFF, box_l, DOCK_H, &dock(1000.0)).0;
        let to = rest_frame(&m0(), Spot::LeftMiddle, OFF, box_l, DOCK_H, &Shapes::pair()).0;
        for p in [0.0, 0.2, 0.49] {
            assert_eq!(teleport_frame(&from, &to, p, false), from, "p={p}: still where it was, full size");
        }
        for p in [0.5, 0.8, 1.0] {
            assert_eq!(teleport_frame(&from, &to, p, false), to, "p={p}: at the new spot, full size");
        }
        let jumps = motion(false, false).jumps();
        assert_eq!(content_opacity(jumps, 0.5), 0.0, "hidden at the jump");
        assert!(content_opacity(jumps, 0.1) < 1.0 && content_opacity(jumps, 0.9) < 1.0, "fading out, then in");
        assert_eq!(content_opacity(jumps, 1.0), 1.0);
        assert_eq!(content_opacity(motion(false, true).jumps(), 0.5), 1.0, "a normal glide never fades");
    }

    #[test]
    fn reduced_motion_teleports_by_fading_only() {
        let box_l = box_logical(&[m0(), m1()], OFF);
        let from = rest_frame(&m0(), Spot::BottomMiddle, OFF, box_l, DOCK_H, &dock(1000.0)).0;
        let to = rest_frame(&m1(), Spot::BottomMiddle, OFF, box_l, DOCK_H, &dock(1000.0)).0;
        assert_eq!(teleport_frame(&from, &to, 0.3, false), from);
        assert_eq!(teleport_frame(&from, &to, 0.7, false), to);
    }

    #[test]
    fn the_content_fades_out_and_back_in_around_the_jump_on_teleports_only() {
        assert_eq!(content_opacity(false, 0.3), 1.0);
        assert_eq!(content_opacity(true, 0.0), 1.0);
        assert!((content_opacity(true, 0.175) - 0.5).abs() < 1e-9);
        for p in [0.35, 0.45, 0.5, 0.55, 0.64] {
            assert_eq!(content_opacity(true, p), 0.0, "hidden at {p} (the jump is at 0.5)");
        }
        assert!((content_opacity(true, 0.825) - 0.5).abs() < 1e-9);
        assert_eq!(content_opacity(true, 1.0), 1.0);
    }

    #[test]
    fn clamping_squeezes_a_capsule_that_outgrows_the_window() {
        let s = Shape { main: r(-10.0, 5.0, 300.0, 20.0), island: Some(r(50.0, -30.0, 20.0, 20.0)) }.clamped_into(200.0, 100.0);
        assert_eq!(s.main, r(0.0, 5.0, 200.0, 20.0));
        assert_eq!(s.island, Some(r(50.0, 0.0, 20.0, 20.0)));
    }

    #[test]
    fn probe_points_cover_both_capsules_and_the_gap() {
        let s = Shape { main: r(10.0, 193.0, 56.0, 577.0), island: Some(r(10.0, 8.0, 56.0, 177.0)) };
        let (inside, gap) = probe_points(&s);
        assert_eq!(inside.len(), 6);
        assert_eq!(gap, Some((38.0, 189.0)));
        assert_eq!(probe_points(&Shape::one(r(0.0, 0.0, 900.0, 56.0))).1, None);
    }

    /// The real GDI union (no window needed): both capsules in, the gap out, the box = the union's bounds.
    #[cfg(windows)]
    #[test]
    fn the_window_region_is_the_union_of_both_capsules() {
        use win32::Win32::Foundation::RECT;
        use win32::Win32::Graphics::Gdi::{DeleteObject, GetRgnBox, PtInRegion};
        let s = Shape { main: r(10.0, 193.0, 56.0, 577.0), island: Some(r(10.0, 8.0, 56.0, 177.0)) };
        let rgn = win::region(&s);
        unsafe {
            let (inside, gap) = probe_points(&s);
            for (x, y) in inside {
                assert!(PtInRegion(rgn, x as i32, y as i32).as_bool(), "({x},{y}) should be inside");
            }
            let (gx, gy) = gap.unwrap();
            assert!(!PtInRegion(rgn, gx as i32, gy as i32).as_bool(), "the gap must be outside");
            assert!(!PtInRegion(rgn, 10, 8).as_bool(), "a rounded corner is outside");
            let mut rr = RECT::default();
            GetRgnBox(rgn, &mut rr);
            assert_eq!((rr.left, rr.top, rr.right, rr.bottom), (10, 8, 66, 770));
            let _ = DeleteObject(rgn.into());
        }
        let one = win::region(&Shape::one(r(0.0, 0.0, 900.0, 56.0)));
        unsafe {
            assert!(PtInRegion(one, 450, 28).as_bool());
            let _ = DeleteObject(one.into());
        }
    }

    #[test]
    fn a_vanished_monitor_falls_back_home_and_a_short_one_skips_the_sides() {
        use crate::dock_state::{Placement, resolve};
        let both = [m0(), m1()];
        assert_eq!(resolve(&Placement::new("m1", Spot::RightMiddle), &both), Some(Placement::new("m1", Spot::RightMiddle)));
        // m1 unplugged: the primary's bottom middle.
        assert_eq!(resolve(&Placement::new("m1", Spot::RightMiddle), &[m0()]), Some(Placement::new("m0", Spot::BottomMiddle)));
        // A 1366 x 768 monitor: the 762 px pair doesn't fit, the side spots go to bottom middle there.
        let small = Monitor { id: "s".into(), bounds: r(0.0, 0.0, 1366.0, 768.0), work: r(0.0, 0.0, 1366.0, 728.0), scale: 1.0, primary: true };
        assert!(!pair_fits(&small) && pair_fits(&m0()) && pair_fits(&m1()));
        assert_eq!(resolve(&Placement::new("s", Spot::LeftMiddle), std::slice::from_ref(&small)), Some(Placement::new("s", Spot::BottomMiddle)));
        assert_eq!(resolve(&Placement::new("s", Spot::TopRight), &[small]), Some(Placement::new("s", Spot::TopRight)));
        assert_eq!(resolve(&Placement::new("m0", Spot::TopRight), &[]), None);
    }

    #[test]
    fn a_display_change_re_lays_out_inside_the_new_geometry() {
        // m1's scaling goes 175% -> 150% and the dock was at its right edge: the new rest frame is on m1, inside.
        let mut m = m1();
        m.scale = 1.5;
        let box_l = box_logical(&[m0(), m.clone()], OFF);
        assert_eq!(box_l.0, (2880.0 / 1.5 - 24.0_f64).floor().min(1896.0));
        let (f, _) = rest_frame(&m, Spot::RightMiddle, OFF, box_l, DOCK_H, &Shapes::pair());
        assert!(m.bounds.contains(&f.window));
        // m0's taskbar moves to the top (work area shifts): bottom middle follows the new work area.
        let mut t = m0();
        t.work = r(0.0, 48.0, 1920.0, 1032.0);
        let (f, _) = rest_frame(&t, Spot::BottomMiddle, OFF, box_l, DOCK_H, &dock(900.0));
        assert_eq!(f.shape.main.offset(f.window.x, f.window.y).bottom(), 1080.0 - 12.0);
    }


    // --- T14 review fixes ---

    #[test]
    fn a_repeated_place_never_restarts_a_glide_and_at_rest_is_ignored() {
        use crate::dock_state::Placement;
        let bm = Placement::new("m0", Spot::BottomMiddle);
        let rm = Placement::new("m0", Spot::RightMiddle);
        // Heading to RM already: a second place(RM) is ignored; place(BM) retargets.
        assert_eq!(start_action(&rm, Some(&bm), Some(&rm), true, Some(0), 1.0, 0, 1.0), StartAction::Ignore);
        assert_eq!(start_action(&bm, Some(&bm), Some(&rm), true, Some(0), 1.0, 0, 1.0), StartAction::Glide { cross: false });
        // At rest at BM: place(BM) does nothing; hidden: a jump.
        assert_eq!(start_action(&bm, Some(&bm), None, true, Some(0), 1.0, 0, 1.0), StartAction::Ignore);
        assert_eq!(start_action(&rm, Some(&bm), None, false, Some(0), 1.0, 0, 1.0), StartAction::Jump);
    }

    #[test]
    fn a_retarget_back_after_the_dpi_switch_is_a_teleport() {
        use crate::dock_state::Placement;
        let m0 = Placement::new("m0", Spot::BottomMiddle);
        let m1 = Placement::new("m1", Spot::BottomMiddle);
        // Gliding m0 -> m1; past the switch the window is on m1 at 175%. place(m0) again: a crossing back (the
        // placement still says m0, which made it a same-monitor glide before the fix).
        assert_eq!(start_action(&m0, Some(&m0), Some(&m1), true, Some(1), 1.75, 0, 1.0), StartAction::Glide { cross: true });
        // Before the switch (still on m0 at 100%): back to m0 is a plain glide.
        assert_eq!(start_action(&m0, Some(&m0), Some(&m1), true, Some(0), 1.0, 0, 1.0), StartAction::Glide { cross: false });
        // Same monitor but another DPI (the window lags): still a crossing.
        assert_eq!(start_action(&m0, Some(&m1), None, true, Some(0), 1.75, 0, 1.0), StartAction::Glide { cross: true });
    }

    #[test]
    fn the_window_is_on_the_monitor_it_overlaps_most() {
        let ms = [m0(), m1()];
        assert_eq!(monitor_of(&r(150.0, 298.0, 1621.0, 778.0), &ms), Some(0));
        assert_eq!(monitor_of(&r(-2858.0, -4.0, 2837.0, 1362.0), &ms), Some(1));
        // A crossing box mostly over m1.
        assert_eq!(monitor_of(&r(-1500.0, 200.0, 1621.0, 778.0), &ms), Some(1));
        assert_eq!(monitor_of(&r(5000.0, 0.0, 10.0, 10.0), &ms), None);
    }

    #[test]
    fn deferred_calls_keep_the_latest_per_orientation_and_drain_once() {
        let mut d: Deferred<u8> = Deferred::new();
        assert!(d.is_empty());
        d.shapes[0] = Some(dock(300.0));
        d.shapes[0] = Some(dock(400.0));
        d.shapes[1] = Some(Shapes::pair());
        d.request = Some(1);
        d.request = Some(2);
        let taken = d.take();
        assert!(d.is_empty(), "drained");
        assert_eq!(taken.shapes, [Some(dock(400.0)), Some(Shapes::pair())]);
        assert_eq!(taken.request, Some(2));
    }

    #[test]
    fn the_placement_event_serializes_for_the_page() {
        let ev = PlacementEvent {
            seq: 3,
            phase: "move",
            monitor: "m1".into(),
            spot: Spot::RightMiddle,
            orientation: Orientation::Vertical,
            progress: 0.5,
            ms: GLIDE_MS,
            cross: false,
            content_opacity: 1.0,
            shapes: Shape { main: r(1.0, 2.0, 3.0, 4.0), island: None },
            anchor: Anchor { x: 1.0, y: 2.0, h: Align::End, v: Align::Center },
            pin: Pin { h: EdgeH::Right, v: EdgeV::Top },
            box_width: 1621.0,
            box_height: 778.0,
            max_width: 1605.0,
        };
        let v = serde_json::to_value(ev).unwrap();
        assert_eq!(v["spot"], "right-middle");
        assert_eq!(v["orientation"], "vertical");
        assert_eq!(v["contentOpacity"], 1.0);
        assert_eq!(v["shapes"]["main"], serde_json::json!({ "x": 1.0, "y": 2.0, "w": 3.0, "h": 4.0 }));
        assert_eq!(v["shapes"]["island"], serde_json::Value::Null);
        assert_eq!(v["anchor"]["h"], "end");
        assert_eq!(v["boxWidth"], 1621.0);
        let s: Shapes = serde_json::from_value(serde_json::json!({ "main": { "w": 900, "h": 56 } })).unwrap();
        assert_eq!(s, dock(900.0));
    }
}
