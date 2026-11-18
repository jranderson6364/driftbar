//! Busy score for M2 placement (SPEC-M2 #2, #3). Pure scoring from T10's spike; the gdi2 grab added by T15.
//!
//! - [`thumbnail`] / [`region_score`] / [`score_rects`]: pure, tested on synthetic frames. A captured BGRA frame goes
//!   in, eight spot scores come out (`dock_state::SPOTS` order; the spot areas come from `placement.rs`, which lays
//!   out the real dock with `glide::layout`).
//! - [`capture_rect`] (Windows): GDI `StretchBlt` of a screen rectangle to half size (`gdi2`, DECISIONS #33), then the
//!   thumbnail. Call it from a worker thread only (24–48 ms wall, 8–16 ms CPU on Jason's monitors, T10). Driftbar's
//!   own windows carry `WDA_EXCLUDEFROMCAPTURE` (`placement::init`), so the dock never scores itself.
//!
//! # Why edges are measured before shrinking
//! A box-averaged 64×36 thumbnail turns a paragraph of text into flat gray (each cell averages many
//! text lines), so a plain luma thumbnail would call text "free". [`thumbnail`] instead walks the
//! frame (every `step`-th pixel) once and keeps two numbers per cell:
//! - `luma`: the mean brightness (variance across cells catches big blocks: images, panels);
//! - `edge`: the mean adjacent-pixel difference (catches text, icons and fine detail inside a cell).
//!
//! # Privacy
//! The frame lives in a DIB section that is freed before [`capture_rect`] returns; it is never copied, stored,
//! logged or sent. The thumbnail keeps only 2×64×36 averages, and only the eight scores are ever logged.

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

/// Tuning for [`region_score`]. Picked on synthetic frames (T10), then retuned for gdi2 (T15): point sampling at half
/// size reads smooth gradients as edges (T10: gdi2 up to +0.15 / +0.31 over 1:1 on m0 / m1), so `edge_full` went
/// from 24 to 30.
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
        Self { pad: 0.5, edge_full: 30.0, std_full: 64.0, edge_weight: 0.75 }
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

/// A spot's area as fractions of the monitor (x0, y0, x1, y1), already padded by the caller.
pub type FracRect = (f32, f32, f32, f32);

/// Busy score for each of the eight spots, in `dock_state::SPOTS` order, from their areas on one thumbnail (tests;
/// placement scores each spot in its own strip).
#[cfg(test)]
pub fn score_rects(t: &Thumb, rects: &[FracRect; 8], p: &ScoreParams) -> [f32; 8] {
    rects.map(|(x0, y0, x1, y1)| region_score(t, x0, y0, x1, y1, p))
}

#[cfg(windows)]
pub use win::capture_rect;

#[cfg(windows)]
mod win {
    use super::{DEFAULT_STEP, FrameRef, Thumb, thumbnail};
    use win32::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, COLORONCOLOR, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC,
        DeleteObject, GdiFlush, GetDC, ReleaseDC, SRCCOPY, SelectObject, SetStretchBltMode, StretchBlt,
    };

    /// One screen rectangle (physical px: x, y, w, h), grabbed with GDI `StretchBlt` to half size (point sampling) and
    /// shrunk to an `out_w`-cell-wide thumbnail. None if any GDI call fails. Worker threads only; the frame never
    /// leaves this function. Placement grabs four strips (the bottom, top, left and right spots) rather than the whole
    /// monitor: about a third of the pixels on Jason's m1 (T15: whole-monitor m1 evaluations read 31–47 ms CPU).
    pub fn capture_rect(r: (i32, i32, i32, i32), out_w: usize) -> Option<Thumb> {
        let (sx, sy, sw, sh) = r;
        let (w, h) = (sw / 2, sh / 2);
        if w < 2 || h < 2 {
            return None;
        }
        unsafe {
            let screen = GetDC(None);
            if screen.is_invalid() {
                return None;
            }
            let mem = CreateCompatibleDC(Some(screen));
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let mut out = None;
            if let Ok(dib) = CreateDIBSection(Some(mem), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
                let old = SelectObject(mem, dib.into());
                SetStretchBltMode(mem, COLORONCOLOR);
                let ok = StretchBlt(mem, 0, 0, w, h, Some(screen), sx, sy, sw, sh, SRCCOPY).as_bool();
                let _ = GdiFlush();
                if ok && !bits.is_null() {
                    let pitch = w as usize * 4;
                    let bytes = std::slice::from_raw_parts(bits as *const u8, pitch * h as usize);
                    out = Some(thumbnail(&FrameRef { bgra: bytes, width: w as usize, height: h as usize, pitch }, out_w, DEFAULT_STEP));
                }
                SelectObject(mem, old);
                let _ = DeleteObject(dib.into());
            }
            let _ = DeleteDC(mem);
            ReleaseDC(None, screen);
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dock_state::{SPOTS, Spot};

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

    /// T10's spot geometry scaled to the 640×360 test frame (a 140 × 14 dock 3 px from the edges, rotated on the
    /// sides), padded by half the short side, as fractions. Placement uses the real dock rects instead.
    fn rects() -> [FracRect; 8] {
        let (mw, mh, l, s, m) = (W as f32, H as f32, 140.0, 14.0, 3.0);
        let pad = s * ScoreParams::default().pad;
        SPOTS.map(|spot| {
            let (x, y, w, h) = match spot {
                Spot::BottomLeft => (m, mh - m - s, l, s),
                Spot::BottomMiddle => ((mw - l) / 2.0, mh - m - s, l, s),
                Spot::BottomRight => (mw - m - l, mh - m - s, l, s),
                Spot::TopLeft => (m, m, l, s),
                Spot::TopMiddle => ((mw - l) / 2.0, m, l, s),
                Spot::TopRight => (mw - m - l, m, l, s),
                Spot::LeftMiddle => (m, (mh - l) / 2.0, s, l),
                Spot::RightMiddle => (mw - m - s, (mh - l) / 2.0, s, l),
            };
            ((x - pad) / mw, (y - pad) / mh, (x + w + pad) / mw, (y + h + pad) / mh)
        })
    }

    fn score_spots(t: &Thumb, p: &ScoreParams) -> [f32; 8] {
        score_rects(t, &rects(), p)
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
            let s = score_spots(&thumb_of(|_, _| g), &ScoreParams::default());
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
        let s = score_spots(&t, &ScoreParams::default());
        assert!(s.iter().all(|&v| v > 0.6), "{s:?}");
    }

    #[test]
    fn one_hard_edge_is_much_less_busy_than_text() {
        // Left half black, right half white: a window edge or a dark panel, not clutter.
        let split = score_spots(&thumb_of(|x, _| if x < W / 2 { 0 } else { 255 }), &ScoreParams::default());
        let txt = score_spots(&thumb_of(text), &ScoreParams::default());
        let bm = 1; // bottom middle straddles the split
        assert!(split[bm] < txt[bm] / 2.0, "split {} vs text {}", split[bm], txt[bm]);
        // Away from the split the halves are flat.
        assert!(split[0] < 0.01 && split[2] < 0.01, "{split:?}");
    }

    #[test]
    fn busy_region_is_localized() {
        // Text only in the bottom-right corner (where the BR spot sits).
        let t = thumb_of(|x, y| if x > W * 5 / 8 && y > H * 3 / 4 { text(x, y) } else { 200 });
        let s = score_spots(&t, &ScoreParams::default());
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
        let s = score_spots(&t, &ScoreParams::default());
        let busy: Vec<Spot> = SPOTS.iter().zip(s).filter(|(_, v)| *v > 0.2).map(|(p, _)| *p).collect();
        assert_eq!(busy, vec![Spot::BottomLeft, Spot::TopLeft, Spot::LeftMiddle], "{s:?}");
    }
}
