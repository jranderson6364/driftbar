//! Busy score for M2 placement (SPEC-M2 #2, #3). Owned by T10 (spike).
//!
//! Pure functions only: a captured BGRA frame goes in, eight spot scores come out. No Win32 here, so
//! it is tested on synthetic frames. The capture APIs themselves are measured by
//! `examples/capture_spike.rs`, which includes this file by path. Nothing in the app calls it yet.
//!
//! # Why edges are measured before shrinking
//! A box-averaged 64×36 thumbnail turns a paragraph of text into flat gray (each cell averages many
//! text lines), so a plain luma thumbnail would call text "free". [`thumbnail`] instead walks the
//! full-resolution frame (every `step`-th pixel) once and keeps two numbers per cell:
//! - `luma`: the mean brightness (variance across cells catches big blocks: images, panels);
//! - `edge`: the mean adjacent-pixel difference (catches text, icons and fine detail inside a cell).
//!
//! # Privacy
//! The frame is borrowed, never copied or stored. The thumbnail keeps only 2×64×36 averages.
#![allow(dead_code)]

/// Thumbnail width in cells. The height follows the monitor's aspect (36 on 16:9, 40 on 16:10).
pub const THUMB_W: usize = 64;
/// Sample every 2nd pixel in each direction: a quarter of the reads, and text strokes are still hit.
pub const DEFAULT_STEP: usize = 2;

/// A borrowed BGRA8 frame (`pitch` bytes per row, which may exceed `width * 4`).
#[derive(Clone, Copy)]
pub struct FrameRef<'a> {
    pub bgra: &'a [u8],
    pub width: usize,
    pub height: usize,
    pub pitch: usize,
}

/// Per-cell mean brightness and mean edge strength, both on a 0–255 scale.
#[derive(Clone, Debug)]
pub struct Thumb {
    pub w: usize,
    pub h: usize,
    pub luma: Vec<f32>,
    pub edge: Vec<f32>,
}

/// Rec. 709 luma in 0–255, integer weights summing to 256.
#[inline]
fn luma_at(row: &[u8], x: usize) -> i32 {
    let i = x * 4;
    (row[i] as i32 * 19 + row[i + 1] as i32 * 183 + row[i + 2] as i32 * 54) >> 8
}

/// Shrink a frame to `out_w` × (aspect-correct height) cells, sampling every `step`-th pixel.
/// Each sample adds its luma and `|right − here| + |below − here|` to its cell.
pub fn thumbnail(frame: &FrameRef, out_w: usize, step: usize) -> Thumb {
    let (fw, fh) = (frame.width, frame.height);
    let out_w = out_w.max(1);
    let out_h = ((out_w * fh + fw / 2) / fw.max(1)).max(1);
    let step = step.max(1);
    let cells = out_w * out_h;
    let mut sum_l = vec![0u64; cells];
    let mut sum_e = vec![0u64; cells];
    let mut count = vec![0u32; cells];
    if fw < 2 || fh < 2 || frame.bgra.len() < (fh - 1) * frame.pitch + fw * 4 {
        return Thumb { w: out_w, h: out_h, luma: vec![0.0; cells], edge: vec![0.0; cells] };
    }
    // Column → cell lookup for the sampled x positions.
    let xs: Vec<(usize, usize)> = (0..fw - 1).step_by(step).map(|x| (x, x * out_w / fw)).collect();
    for y in (0..fh - 1).step_by(step) {
        let row = &frame.bgra[y * frame.pitch..y * frame.pitch + fw * 4];
        let below = &frame.bgra[(y + 1) * frame.pitch..(y + 1) * frame.pitch + fw * 4];
        let base = (y * out_h / fh) * out_w;
        for &(x, cx) in &xs {
            let l = luma_at(row, x);
            let e = (luma_at(row, x + 1) - l).abs() + (luma_at(below, x) - l).abs();
            let c = base + cx;
            sum_l[c] += l as u64;
            sum_e[c] += e as u64;
            count[c] += 1;
        }
    }
    let mean = |s: &[u64]| -> Vec<f32> {
        s.iter().zip(&count).map(|(&v, &n)| if n == 0 { 0.0 } else { v as f32 / n as f32 }).collect()
    };
    Thumb { w: out_w, h: out_h, luma: mean(&sum_l), edge: mean(&sum_e) }
}

/// The eight dock spots (SPEC-M2 #2), in a fixed order used by score arrays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

pub const SPOTS: [Spot; 8] = [
    Spot::BottomLeft,
    Spot::BottomMiddle,
    Spot::BottomRight,
    Spot::TopLeft,
    Spot::TopMiddle,
    Spot::TopRight,
    Spot::LeftMiddle,
    Spot::RightMiddle,
];

impl Spot {
    pub fn vertical(self) -> bool {
        matches!(self, Spot::LeftMiddle | Spot::RightMiddle)
    }
    pub fn short_name(self) -> &'static str {
        match self {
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
}

/// A rectangle in monitor pixels (origin at the monitor's top-left).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Monitor and dock sizes in physical pixels. The dock is `long × short` horizontally, rotated on
/// the side spots.
#[derive(Clone, Copy, Debug)]
pub struct SpotGeometry {
    pub monitor_w: f32,
    pub monitor_h: f32,
    pub dock_long: f32,
    pub dock_short: f32,
    pub margin: f32,
}

impl SpotGeometry {
    /// The M1 dock (about 560 × 56 DIPs, 12 DIP from the edge) on a monitor at `scale` (DPI / 96).
    pub fn for_monitor(monitor_w: u32, monitor_h: u32, scale: f32) -> Self {
        Self {
            monitor_w: monitor_w as f32,
            monitor_h: monitor_h as f32,
            dock_long: 560.0 * scale,
            dock_short: 56.0 * scale,
            margin: 12.0 * scale,
        }
    }
}

/// Where the dock would sit at `spot`.
pub fn spot_rect(g: &SpotGeometry, spot: Spot) -> Rect {
    let (mw, mh, l, s, m) = (g.monitor_w, g.monitor_h, g.dock_long, g.dock_short, g.margin);
    let left = m;
    let center_x = (mw - l) / 2.0;
    let right = mw - m - l;
    let (x, y, w, h) = match spot {
        Spot::BottomLeft => (left, mh - m - s, l, s),
        Spot::BottomMiddle => (center_x, mh - m - s, l, s),
        Spot::BottomRight => (right, mh - m - s, l, s),
        Spot::TopLeft => (left, m, l, s),
        Spot::TopMiddle => (center_x, m, l, s),
        Spot::TopRight => (right, m, l, s),
        Spot::LeftMiddle => (m, (mh - l) / 2.0, s, l),
        Spot::RightMiddle => (mw - m - s, (mh - l) / 2.0, s, l),
    };
    Rect { x, y, w, h }
}

/// Tuning for [`region_score`]. Values were picked on synthetic frames; the spike prints real ones.
#[derive(Clone, Copy, Debug)]
pub struct ScoreParams {
    /// Extra area scored around the dock on every side, as a fraction of the dock's short side
    /// (the dock should not sit right against busy content either). It also keeps a 56 px dock from
    /// covering less than two thumbnail rows.
    pub pad: f32,
    /// Mean edge strength (0–255 scale) that counts as fully busy. Dense text measures about 40+.
    pub edge_full: f32,
    /// Luma standard deviation across cells that counts as fully busy.
    pub std_full: f32,
    /// Weight of edge density; variance gets the rest.
    pub edge_weight: f32,
}

impl Default for ScoreParams {
    fn default() -> Self {
        Self { pad: 0.5, edge_full: 24.0, std_full: 64.0, edge_weight: 0.75 }
    }
}

/// Busy score in 0..=1 for a rectangle given as fractions of the monitor (0..1). Every cell the
/// rectangle touches counts. 0 = plain (free), 1 = text or images all over.
pub fn region_score(t: &Thumb, x0: f32, y0: f32, x1: f32, y1: f32, p: &ScoreParams) -> f32 {
    let cx0 = ((x0.clamp(0.0, 1.0) * t.w as f32).floor() as usize).min(t.w - 1);
    let cy0 = ((y0.clamp(0.0, 1.0) * t.h as f32).floor() as usize).min(t.h - 1);
    let cx1 = ((x1.clamp(0.0, 1.0) * t.w as f32).ceil() as usize).clamp(cx0 + 1, t.w);
    let cy1 = ((y1.clamp(0.0, 1.0) * t.h as f32).ceil() as usize).clamp(cy0 + 1, t.h);
    let (mut n, mut se, mut sl, mut sl2) = (0f32, 0f32, 0f32, 0f32);
    for cy in cy0..cy1 {
        for cx in cx0..cx1 {
            let i = cy * t.w + cx;
            se += t.edge[i];
            sl += t.luma[i];
            sl2 += t.luma[i] * t.luma[i];
            n += 1.0;
        }
    }
    let edge = (se / n / p.edge_full).min(1.0);
    let mean = sl / n;
    let std = (sl2 / n - mean * mean).max(0.0).sqrt();
    let var = (std / p.std_full).min(1.0);
    p.edge_weight * edge + (1.0 - p.edge_weight) * var
}

/// Busy score for each of the eight spots, in [`SPOTS`] order.
pub fn score_spots(t: &Thumb, g: &SpotGeometry, p: &ScoreParams) -> [f32; 8] {
    let pad = g.dock_short * p.pad;
    SPOTS.map(|spot| {
        let r = spot_rect(g, spot);
        region_score(
            t,
            (r.x - pad) / g.monitor_w,
            (r.y - pad) / g.monitor_h,
            (r.x + r.w + pad) / g.monitor_w,
            (r.y + r.h + pad) / g.monitor_h,
            p,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 640;
    const H: usize = 360;

    /// A gray frame with an extra 16 bytes of row padding, so pitch handling is exercised too.
    fn frame_with(f: impl Fn(usize, usize) -> u8) -> (Vec<u8>, usize) {
        let pitch = W * 4 + 16;
        let mut v = vec![0u8; pitch * H];
        for y in 0..H {
            for x in 0..W {
                let g = f(x, y);
                let i = y * pitch + x * 4;
                v[i..i + 4].copy_from_slice(&[g, g, g, 255]);
            }
        }
        (v, pitch)
    }

    fn thumb_of(f: impl Fn(usize, usize) -> u8) -> Thumb {
        let (v, pitch) = frame_with(f);
        thumbnail(&FrameRef { bgra: &v, width: W, height: H, pitch }, THUMB_W, DEFAULT_STEP)
    }

    /// The dock scaled to the 640×360 test frame (a 2560×1440 monitor at 100% / 4).
    fn geom() -> SpotGeometry {
        SpotGeometry { monitor_w: W as f32, monitor_h: H as f32, dock_long: 140.0, dock_short: 14.0, margin: 3.0 }
    }

    /// Text-like: 1 px dark strokes every 3 px, in rows of "lines" 8 px tall with 4 px gaps.
    fn text(x: usize, y: usize) -> u8 {
        if y % 12 < 8 && x.is_multiple_of(3) { 30 } else { 230 }
    }

    #[test]
    fn thumbnail_size_follows_aspect() {
        let t = thumb_of(|_, _| 128);
        assert_eq!((t.w, t.h), (64, 36));
        let v = vec![0u8; 2560 * 4 * 1600];
        let t = thumbnail(&FrameRef { bgra: &v, width: 2560, height: 1600, pitch: 2560 * 4 }, 64, 4);
        assert_eq!((t.w, t.h), (64, 40));
    }

    #[test]
    fn short_buffer_does_not_panic() {
        let v = vec![0u8; 100];
        let t = thumbnail(&FrameRef { bgra: &v, width: 640, height: 360, pitch: 2560 }, 64, 2);
        assert!(t.edge.iter().all(|&e| e == 0.0));
    }

    #[test]
    fn flat_image_is_free_everywhere() {
        for g in [0u8, 128, 255] {
            let s = score_spots(&thumb_of(|_, _| g), &geom(), &ScoreParams::default());
            assert!(s.iter().all(|&v| v < 0.01), "gray {g}: {s:?}");
        }
    }

    #[test]
    fn text_is_busy_although_its_cell_means_are_flat() {
        let t = thumb_of(text);
        // A plain luma thumbnail would see this as nearly uniform gray...
        let mean = t.luma.iter().sum::<f32>() / t.luma.len() as f32;
        let max_dev = t.luma.iter().map(|l| (l - mean).abs()).fold(0.0, f32::max);
        assert!(max_dev < 40.0, "cell means vary by {max_dev}");
        // ...but the edge measure calls every spot busy.
        let s = score_spots(&t, &geom(), &ScoreParams::default());
        assert!(s.iter().all(|&v| v > 0.6), "{s:?}");
    }

    #[test]
    fn one_hard_edge_is_much_less_busy_than_text() {
        // Left half black, right half white: a window edge or a dark panel, not clutter.
        let split = score_spots(&thumb_of(|x, _| if x < W / 2 { 0 } else { 255 }), &geom(), &ScoreParams::default());
        let txt = score_spots(&thumb_of(text), &geom(), &ScoreParams::default());
        let bm = 1; // bottom middle straddles the split
        assert!(split[bm] < txt[bm] / 2.0, "split {} vs text {}", split[bm], txt[bm]);
        // Away from the split the halves are flat.
        assert!(split[0] < 0.01 && split[2] < 0.01, "{split:?}");
    }

    #[test]
    fn busy_region_is_localized() {
        // Text only in the bottom-right corner (where the BR spot sits).
        let t = thumb_of(|x, y| if x > W * 5 / 8 && y > H * 3 / 4 { text(x, y) } else { 200 });
        let s = score_spots(&t, &geom(), &ScoreParams::default());
        let br = SPOTS.iter().position(|&p| p == Spot::BottomRight).unwrap();
        assert!(s[br] > 0.5, "{s:?}");
        for (i, &v) in s.iter().enumerate() {
            if i != br {
                assert!(v < 0.05, "{:?} = {v} ({s:?})", SPOTS[i]);
            }
        }
    }

    #[test]
    fn a_left_edge_column_marks_only_the_left_spots() {
        // A busy column down the left side (a sidebar), the rest plain.
        let t = thumb_of(|x, y| if x < 40 { text(x, y) } else { 220 });
        let s = score_spots(&t, &geom(), &ScoreParams::default());
        let busy: Vec<Spot> = SPOTS.iter().zip(s).filter(|(_, v)| *v > 0.2).map(|(p, _)| *p).collect();
        assert_eq!(busy, vec![Spot::BottomLeft, Spot::TopLeft, Spot::LeftMiddle], "{s:?}");
    }

    #[test]
    fn spot_geometry() {
        let g = SpotGeometry::for_monitor(2560, 1440, 1.5);
        for spot in SPOTS {
            let r = spot_rect(&g, spot);
            assert!(r.x >= 0.0 && r.y >= 0.0 && r.x + r.w <= 2560.0 && r.y + r.h <= 1440.0, "{spot:?} {r:?}");
            assert_eq!(spot.vertical(), r.h > r.w, "{spot:?}");
        }
        let bm = spot_rect(&g, Spot::BottomMiddle);
        assert!((bm.x + bm.w / 2.0 - 1280.0).abs() < 0.01);
        assert_eq!(bm.y + bm.h, 1440.0 - 18.0);
        let (bl, br) = (spot_rect(&g, Spot::BottomLeft), spot_rect(&g, Spot::BottomRight));
        assert!(bl.x + bl.w <= bm.x && bm.x + bm.w <= br.x, "bottom spots overlap");
        let lm = spot_rect(&g, Spot::LeftMiddle);
        assert!((lm.y + lm.h / 2.0 - 720.0).abs() < 0.01);
    }
}
