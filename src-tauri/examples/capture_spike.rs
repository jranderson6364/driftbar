//! T10 spike: can Driftbar capture a monitor and score the eight dock spots cheaply, with no yellow
//! capture border and no consent prompt? Compares Windows.Graphics.Capture (WGC, borderless), DXGI
//! Desktop Duplication and GDI BitBlt (`gdi2`: GDI StretchBlt to half size).
//!
//! ```text
//! cargo run --release --example capture_spike -- [--api all|wgc|dxgi|gdi|gdi2] [--n 20] [--step 2] [--cold] [--no-exclusion]
//! ```
//!
//! Privacy: frames are borrowed from the capture API, shrunk to 2×64×36 averages and dropped. Nothing
//! is written to disk, logged as pixels or sent anywhere. Only timings, counts and scores are printed.
//! There is deliberately no `--dump` option.
//!
//! What it does per API: one cold capture (device creation included), then `n` one-shot evaluations
//! (session or duplication created and torn down every time, as placement would on a window event,
//! with the D3D device kept), on the primary monitor and the second one if present. Then the
//! exclusion check: a small magenta probe window of our own, captured with and without
//! `WDA_EXCLUDEFROMCAPTURE`.

#[path = "../src/capture.rs"]
mod capture;

use capture::{DEFAULT_STEP, FrameRef, SPOTS, ScoreParams, SpotGeometry, THUMB_W, score_spots, thumbnail};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use win32::Foundation::TypedEventHandler;
use win32::Graphics::Capture::{
    Direct3D11CaptureFramePool, GraphicsCaptureAccess, GraphicsCaptureAccessKind, GraphicsCaptureItem,
    GraphicsCaptureSession,
};
use win32::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use win32::Graphics::DirectX::DirectXPixelFormat;
use win32::Win32::Foundation::{COLORREF, HMODULE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use win32::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN};
use win32::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext, ID3D11Texture2D,
};
use win32::Win32::Graphics::Dwm::DwmFlush;
use win32::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_OUTDUPL_FRAME_INFO, IDXGIAdapter, IDXGIDevice, IDXGIFactory1, IDXGIOutput1,
    IDXGIResource,
};
use win32::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection, CreateSolidBrush,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, EnumDisplayMonitors, GdiFlush, GetDC, GetMonitorInfoW, HBRUSH,
    HDC, HMONITOR, MONITORINFO, ReleaseDC, SRCCOPY, SelectObject, COLORONCOLOR, SetStretchBltMode, StretchBlt,
};
use win32::Win32::System::LibraryLoader::GetModuleHandleW;
use win32::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2};
use win32::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use win32::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use win32::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use win32::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use win32::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI, SetProcessDpiAwarenessContext,
};
use win32::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MONITORINFOF_PRIMARY, MSG, PM_REMOVE,
    PeekMessageW, RegisterClassW, SW_SHOWNOACTIVATE, SetWindowDisplayAffinity, ShowWindow, TranslateMessage,
    WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WINDOW_DISPLAY_AFFINITY, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};
use windows_core::{BOOL, Interface, Result, w};

// ---------------------------------------------------------------------------------------------------
// Monitors, process counters

#[derive(Clone, Copy)]
struct Mon {
    hmon: HMONITOR,
    rect: RECT,
    primary: bool,
    scale: f32,
}

impl Mon {
    fn w(&self) -> u32 {
        (self.rect.right - self.rect.left) as u32
    }
    fn h(&self) -> u32 {
        (self.rect.bottom - self.rect.top) as u32
    }
}

unsafe extern "system" fn enum_mon(h: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    let list = unsafe { &mut *(data.0 as *mut Vec<HMONITOR>) };
    list.push(h);
    BOOL(1)
}

fn monitors() -> Vec<Mon> {
    let mut handles: Vec<HMONITOR> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(enum_mon), LPARAM(&mut handles as *mut _ as isize));
    }
    let mut out: Vec<Mon> = handles
        .into_iter()
        .filter_map(|hmon| {
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            unsafe { GetMonitorInfoW(hmon, &mut mi) }.as_bool().then_some(())?;
            let (mut dx, mut dy) = (96u32, 96u32);
            let _ = unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) };
            Some(Mon { hmon, rect: mi.rcMonitor, primary: mi.dwFlags & MONITORINFOF_PRIMARY != 0, scale: dx as f32 / 96.0 })
        })
        .collect();
    out.sort_by_key(|m| !m.primary);
    out.truncate(2);
    out
}

/// (CPU ms user+kernel, working set MB, private commit MB, private working set MB, peak working set MB).
/// Private working set is the metric of the M1 idle budget; private commit alone misses section-backed
/// memory such as a GDI DIB section.
fn counters() -> (f64, f64, f64, f64, f64) {
    unsafe {
        let p = GetCurrentProcess();
        let (mut c, mut e, mut k, mut u) = Default::default();
        let _ = GetProcessTimes(p, &mut c, &mut e, &mut k, &mut u);
        let t = |f: win32::Win32::Foundation::FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 10_000.0;
        let mut m = PROCESS_MEMORY_COUNTERS_EX2 { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
        let _ = GetProcessMemoryInfo(p, &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, m.cb);
        let mb = |b: usize| b as f64 / 1_048_576.0;
        (t(k) + t(u), mb(m.WorkingSetSize), mb(m.PrivateUsage), mb(m.PrivateWorkingSetSize), mb(m.PeakWorkingSetSize))
    }
}

// ---------------------------------------------------------------------------------------------------
// Backends

/// Wall-time split of one capture, in ms.
#[derive(Default, Clone, Copy)]
struct Split {
    capture: f64,
    readback: f64,
}

type Sink<'a> = &'a mut dyn FnMut(&FrameRef);

trait Backend {
    fn grab(&mut self, mon: &Mon, sink: Sink) -> Result<Split>;
    /// Facts worth printing after the run (WGC: the border setting).
    fn notes(&self) -> Option<String> {
        None
    }
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn create_device(adapter: Option<&IDXGIAdapter>) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let driver: D3D_DRIVER_TYPE = if adapter.is_some() { D3D_DRIVER_TYPE_UNKNOWN } else { D3D_DRIVER_TYPE_HARDWARE };
    let (mut dev, mut ctx) = (None, None);
    unsafe {
        D3D11CreateDevice(
            adapter,
            driver,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut dev),
            None,
            Some(&mut ctx),
        )?;
    }
    Ok((dev.unwrap(), ctx.unwrap()))
}

/// Copy a GPU texture to a fresh staging texture, map it and hand the pixels to `sink`.
/// `(w, h)` is the content size, which may be smaller than the texture.
fn readback(dev: &ID3D11Device, ctx: &ID3D11DeviceContext, tex: &ID3D11Texture2D, w: u32, h: u32, sink: Sink) -> Result<()> {
    unsafe {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        tex.GetDesc(&mut desc);
        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        desc.MiscFlags = 0;
        desc.MipLevels = 1;
        desc.ArraySize = 1;
        let mut staging = None;
        dev.CreateTexture2D(&desc, None, Some(&mut staging))?;
        let staging = staging.unwrap();
        ctx.CopyResource(&staging, tex);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
        let (w, h) = (w.min(desc.Width) as usize, h.min(desc.Height) as usize);
        let pitch = mapped.RowPitch as usize;
        let bytes = std::slice::from_raw_parts(mapped.pData as *const u8, pitch * h);
        sink(&FrameRef { bgra: bytes, width: w, height: h, pitch });
        ctx.Unmap(&staging, 0);
        // Release the staging texture now, not at the driver's leisure (deferred destruction).
        drop(staging);
        ctx.Flush();
    }
    Ok(())
}

// --- GDI ---------------------------------------------------------------------------------------------

/// `half`: StretchBlt to half size (COLORONCOLOR, i.e. point sampling) instead of a 1:1 BitBlt.
struct Gdi {
    half: bool,
}

impl Backend for Gdi {
    fn grab(&mut self, mon: &Mon, sink: Sink) -> Result<Split> {
        let (sw, sh) = (mon.w() as i32, mon.h() as i32);
        let (w, h) = if self.half { (sw / 2, sh / 2) } else { (sw, sh) };
        unsafe {
            let t0 = Instant::now();
            let screen = GetDC(None);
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
            let dib = CreateDIBSection(Some(mem), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let old = SelectObject(mem, dib.into());
            let ok = if self.half {
                SetStretchBltMode(mem, COLORONCOLOR);
                StretchBlt(mem, 0, 0, w, h, Some(screen), mon.rect.left, mon.rect.top, sw, sh, SRCCOPY).ok()
            } else {
                BitBlt(mem, 0, 0, w, h, Some(screen), mon.rect.left, mon.rect.top, SRCCOPY)
            };
            let _ = GdiFlush();
            let capture = ms(t0);
            if ok.is_ok() {
                let pitch = w as usize * 4;
                let bytes = std::slice::from_raw_parts(bits as *const u8, pitch * h as usize);
                sink(&FrameRef { bgra: bytes, width: w as usize, height: h as usize, pitch });
            }
            SelectObject(mem, old);
            let _ = DeleteObject(dib.into());
            let _ = DeleteDC(mem);
            ReleaseDC(None, screen);
            ok?;
            Ok(Split { capture, readback: 0.0 })
        }
    }
}

// --- DXGI Desktop Duplication ----------------------------------------------------------------------

struct DxgiOut {
    hmon: HMONITOR,
    dev: ID3D11Device,
    ctx: ID3D11DeviceContext,
    out: IDXGIOutput1,
}

#[derive(Default)]
struct Dxgi {
    outs: Vec<DxgiOut>,
}

impl Dxgi {
    /// Find the output for `hmon` and make a device on the adapter that owns it (cached).
    fn output(&mut self, hmon: HMONITOR) -> Result<&DxgiOut> {
        if let Some(i) = self.outs.iter().position(|o| o.hmon == hmon) {
            return Ok(&self.outs[i]);
        }
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            let mut a = 0;
            while let Ok(adapter) = factory.EnumAdapters1(a) {
                let mut o = 0;
                while let Ok(output) = adapter.EnumOutputs(o) {
                    if output.GetDesc()?.Monitor == hmon {
                        let (dev, ctx) = create_device(Some(&adapter.cast()?))?;
                        self.outs.push(DxgiOut { hmon, dev, ctx, out: output.cast()? });
                        return Ok(self.outs.last().unwrap());
                    }
                    o += 1;
                }
                a += 1;
            }
        }
        Err(windows_core::Error::new(windows_core::HRESULT(0x887A0002u32 as i32), "no DXGI output for monitor"))
    }
}

impl Backend for Dxgi {
    fn grab(&mut self, mon: &Mon, sink: Sink) -> Result<Split> {
        let o = self.output(mon.hmon)?;
        unsafe {
            let t0 = Instant::now();
            let dup = o.out.DuplicateOutput(&o.dev)?;
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut res: Option<IDXGIResource> = None;
            // A new duplication can hand back a frame with no image yet (LastPresentTime 0). Retry
            // until a real one arrives or 1 s passes.
            loop {
                let left = 1000u32.saturating_sub(ms(t0) as u32).max(1);
                dup.AcquireNextFrame(left, &mut info, &mut res)?;
                if info.LastPresentTime != 0 || ms(t0) > 1000.0 {
                    break;
                }
                res = None;
                let _ = dup.ReleaseFrame();
            }
            let capture = ms(t0);
            let t1 = Instant::now();
            let tex: ID3D11Texture2D = res.unwrap().cast()?;
            let r = readback(&o.dev, &o.ctx, &tex, mon.w(), mon.h(), sink);
            let _ = dup.ReleaseFrame();
            r?;
            Ok(Split { capture, readback: ms(t1) })
        }
    }
}

// --- Windows.Graphics.Capture ------------------------------------------------------------------------

struct Wgc {
    dev: ID3D11Device,
    ctx: ID3D11DeviceContext,
    rt_dev: IDirect3DDevice,
    interop: IGraphicsCaptureItemInterop,
    /// Result of `SetIsBorderRequired(false)` and the getter's read-back, from the first session.
    border: Option<String>,
}

/// What `RequestAccessAsync(Borderless)` did. Polled with a deadline: if it is still pending, a
/// prompt may be up, and we stop the WGC path rather than wait for (or click) it.
fn request_borderless_access() -> String {
    let t0 = Instant::now();
    let op = match GraphicsCaptureAccess::RequestAccessAsync(GraphicsCaptureAccessKind::Borderless) {
        Ok(op) => op,
        Err(e) => return format!("RequestAccessAsync failed: {e}"),
    };
    loop {
        match op.Status() {
            Ok(s) if s == windows_future::AsyncStatus::Started => {
                if t0.elapsed() > Duration::from_secs(10) {
                    let _ = op.Cancel();
                    return "PENDING after 10 s (possible consent prompt; WGC path stopped)".into();
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Ok(s) if s == windows_future::AsyncStatus::Completed => {
                return match op.GetResults() {
                    Ok(r) => format!("{} in {:.0} ms", access_name(r.0), ms(t0)),
                    Err(e) => format!("completed, GetResults failed: {e}"),
                };
            }
            Ok(s) => return format!("async status {} after {:.0} ms", s.0, ms(t0)),
            Err(e) => return format!("Status failed: {e}"),
        }
    }
}

fn access_name(v: i32) -> &'static str {
    // Windows.Security.Authorization.AppCapabilityAccess.AppCapabilityAccessStatus
    match v {
        0 => "DeniedBySystem",
        1 => "NotDeclaredByApp",
        2 => "DeniedByUser",
        3 => "UserPromptRequired",
        4 => "Allowed",
        _ => "unknown",
    }
}

impl Wgc {
    fn new() -> Result<Self> {
        let (dev, ctx) = create_device(None)?;
        let dxgi: IDXGIDevice = dev.cast()?;
        let rt_dev: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi)? }.cast()?;
        let interop = windows_core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        Ok(Self { dev, ctx, rt_dev, interop, border: None })
    }
}

impl Backend for Wgc {
    fn grab(&mut self, mon: &Mon, sink: Sink) -> Result<Split> {
        let t0 = Instant::now();
        let item: GraphicsCaptureItem = unsafe { self.interop.CreateForMonitor(mon.hmon)? };
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &self.rt_dev,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            1,
            item.Size()?,
        )?;
        let (tx, rx) = mpsc::channel::<()>();
        let token = pool.FrameArrived(&TypedEventHandler::new(move |_, _| {
            let _ = tx.send(());
            Ok(())
        }))?;
        let session = pool.CreateCaptureSession(&item)?;
        let set = session.SetIsBorderRequired(false);
        if self.border.is_none() {
            let read = session.IsBorderRequired().map(|b| b.to_string()).unwrap_or_else(|e| format!("error {e}"));
            self.border = Some(match &set {
                Ok(()) => format!("SetIsBorderRequired(false) ok, IsBorderRequired reads {read}"),
                Err(e) => format!("SetIsBorderRequired(false) FAILED: {e}; reads {read}"),
            });
        }
        let _ = session.SetIsCursorCaptureEnabled(false);
        session.StartCapture()?;
        let got = rx.recv_timeout(Duration::from_secs(2));
        let frame = pool.TryGetNextFrame();
        let capture = ms(t0);
        let t1 = Instant::now();
        let result = (|| -> Result<()> {
            if got.is_err() {
                return Err(windows_core::Error::new(windows_core::HRESULT(0x80004005u32 as i32), "no frame within 2 s"));
            }
            let frame = frame?;
            let size = frame.ContentSize()?;
            let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
            let tex: ID3D11Texture2D = unsafe { access.GetInterface()? };
            let r = readback(&self.dev, &self.ctx, &tex, size.Width as u32, size.Height as u32, sink);
            let _ = frame.Close();
            r
        })();
        let readback_ms = ms(t1);
        let _ = session.Close();
        let _ = pool.RemoveFrameArrived(token);
        let _ = pool.Close();
        result?;
        Ok(Split { capture, readback: readback_ms })
    }
    fn notes(&self) -> Option<String> {
        self.border.clone()
    }
}

// ---------------------------------------------------------------------------------------------------
// Benchmark

/// Sampling step for the thumbnail (`--step`, default [`DEFAULT_STEP`]).
/// `--cold`: build a new backend (D3D device included) for every evaluation and drop it after.
static COLD: AtomicUsize = AtomicUsize::new(0);
static STEP: AtomicUsize = AtomicUsize::new(DEFAULT_STEP);

struct Eval {
    total: f64,
    split: Split,
    score: f64,
    blank: bool,
    scores: [f32; 8],
}

fn evaluate(b: &mut dyn Backend, mon: &Mon) -> Result<Eval> {
    let geom = SpotGeometry::for_monitor(mon.w(), mon.h(), mon.scale);
    let params = ScoreParams::default();
    let mut score_ms = 0.0;
    let mut scores = [0f32; 8];
    let mut blank = true;
    let t0 = Instant::now();
    let split = b.grab(mon, &mut |f: &FrameRef| {
        let ts = Instant::now();
        let t = thumbnail(f, THUMB_W, STEP.load(Ordering::Relaxed));
        scores = score_spots(&t, &geom, &params);
        score_ms = ms(ts);
        blank = t.luma.iter().all(|&l| l == 0.0);
    })?;
    Ok(Eval { total: ms(t0), split, score: score_ms, blank, scores })
}

fn pct(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(|a, b| a.total_cmp(b));
    v[((v.len() - 1) as f64 * p).round() as usize]
}

fn bench(name: &str, make: &dyn Fn() -> Result<Box<dyn Backend>>, mons: &[Mon], n: usize) -> Option<Box<dyn Backend>> {
    let base = counters();
    let t_make = Instant::now();
    let mut b = match make() {
        Ok(b) => b,
        Err(e) => {
            println!("{name:5} | setup FAILED: {e}");
            return None;
        }
    };
    let make_ms = ms(t_make);
    for (mi, mon) in mons.iter().enumerate() {
        let label = format!("{name} m{mi} {}x{}@{:.0}%", mon.w(), mon.h(), mon.scale * 100.0);
        let first = match evaluate(b.as_mut(), mon) {
            Ok(e) => e,
            Err(e) => {
                println!("{label:28} | first capture FAILED: {e}");
                continue;
            }
        };
        let c0 = counters();
        let (mut tot, mut cap, mut rb, mut sc) = (vec![], vec![], vec![], vec![]);
        let (mut blanks, mut fails, mut last) = (first.blank as usize, 0, first.scores);
        for _ in 0..n {
            if COLD.load(Ordering::Relaxed) == 1 {
                // Drop the old backend first so only one device exists at a time.
                drop(std::mem::replace(&mut b, Box::new(Gdi { half: false })));
                match make() {
                    Ok(nb) => b = nb,
                    Err(_) => {
                        fails += 1;
                        continue;
                    }
                }
            }
            match evaluate(b.as_mut(), mon) {
                Ok(e) => {
                    tot.push(e.total);
                    cap.push(e.split.capture);
                    rb.push(e.split.readback);
                    sc.push(e.score);
                    blanks += e.blank as usize;
                    last = e.scores;
                }
                Err(_) => fails += 1,
            }
        }
        let c1 = counters();
        if tot.is_empty() {
            println!("{label:28} | all {n} one-shot evaluations FAILED");
            continue;
        }
        let k = tot.len() as f64;
        println!(
            "{label:28} | first {:6.1} ms (+setup {:5.1}) | median {:5.1} p95 {:5.1} ms (capture {:5.1} / readback {:5.1} / thumb+score {:4.1}) | CPU {:5.1} ms/eval | blank {blanks}/{} fail {fails} | WS +{:5.1} MB privWS +{:5.1} MB commit +{:5.1} MB (peak WS {:5.1})",
            first.total,
            make_ms,
            pct(&mut tot.clone(), 0.5),
            pct(&mut tot, 0.95),
            pct(&mut cap, 0.5),
            pct(&mut rb, 0.5),
            pct(&mut sc, 0.5),
            (c1.0 - c0.0) / k,
            n + 1,
            c1.1 - base.1,
            c1.3 - base.3,
            c1.2 - base.2,
            c1.4,
        );
        let s: Vec<String> = SPOTS.iter().zip(last).map(|(p, v)| format!("{} {:.2}", p.short_name(), v)).collect();
        println!("{:28} | scores: {}", "", s.join("  "));
    }
    Some(b)
}

// ---------------------------------------------------------------------------------------------------
// Exclusion check (a probe window of our own; the real dock is untouched)

const PROBE_W: i32 = 400;
const PROBE_H: i32 = 300;

unsafe extern "system" fn probe_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}

fn pump() {
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = DwmFlush();
        let _ = DwmFlush();
    }
}

fn probe_window(mon: &Mon) -> Result<HWND> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let wc = WNDCLASSW {
            lpfnWndProc: Some(probe_proc),
            hInstance: hinst.into(),
            lpszClassName: w!("DriftbarCaptureSpikeProbe"),
            // RGB(255, 0, 254): a colour no desktop is likely to have in a 400×300 block.
            hbrBackground: HBRUSH(CreateSolidBrush(COLORREF(0x00FE_00FF)).0),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let (x, y) = (mon.rect.left + (mon.w() as i32 - PROBE_W) / 2, mon.rect.top + (mon.h() as i32 - PROBE_H) / 2);
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("DriftbarCaptureSpikeProbe"),
            w!("capture spike probe"),
            WS_POPUP,
            x,
            y,
            PROBE_W,
            PROBE_H,
            None,
            None,
            Some(hinst.into()),
            None,
        )?;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        pump();
        Ok(hwnd)
    }
}

/// Fraction of the probe's pixels that are magenta in a fresh capture.
fn probe_fraction(b: &mut dyn Backend, mon: &Mon) -> Result<f64> {
    let mut frac = 0.0;
    b.grab(mon, &mut |f: &FrameRef| {
        // The frame may be smaller than the monitor (gdi2 is half size): scale the probe rectangle.
        let (sx, sy) = (f.width as f64 / mon.w() as f64, f.height as f64 / mon.h() as f64);
        let x0 = ((mon.w() as i32 - PROBE_W) / 2) as f64 * sx;
        let y0 = ((mon.h() as i32 - PROBE_H) / 2) as f64 * sy;
        let (x0, y0) = (x0.ceil() as usize, y0.ceil() as usize);
        let (pw, ph) = ((PROBE_W as f64 * sx) as usize - 1, (PROBE_H as f64 * sy) as usize - 1);
        let mut hits = 0usize;
        for y in y0..y0 + ph {
            let row = &f.bgra[y * f.pitch..];
            for x in x0..x0 + pw {
                let p = &row[x * 4..x * 4 + 3];
                if p[0] >= 248 && p[1] <= 6 && p[2] >= 249 {
                    hits += 1;
                }
            }
        }
        frac = hits as f64 / (pw * ph) as f64;
    })?;
    Ok(frac)
}

fn exclusion(name: &str, b: &mut dyn Backend, mon: &Mon) {
    let mut run = || -> Result<(f64, f64)> {
        let hwnd = probe_window(mon)?;
        let set = |a: WINDOW_DISPLAY_AFFINITY| -> Result<()> {
            unsafe { SetWindowDisplayAffinity(hwnd, a)? };
            pump();
            Ok(())
        };
        let r = (|| {
            set(WDA_NONE)?;
            let shown = probe_fraction(b, mon)?;
            set(WDA_EXCLUDEFROMCAPTURE)?;
            let hidden = probe_fraction(b, mon)?;
            Ok((shown, hidden))
        })();
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        pump();
        r
    };
    match run() {
        Ok((s, h)) => println!(
            "{name:5} | probe visible with WDA_NONE: {:5.1}% | with WDA_EXCLUDEFROMCAPTURE: {:5.1}% -> {}",
            s * 100.0,
            h * 100.0,
            if s > 0.95 && h < 0.01 { "EXCLUDED" } else if s < 0.5 { "INCONCLUSIVE (probe not seen)" } else { "NOT EXCLUDED" }
        ),
        Err(e) => println!("{name:5} | exclusion check FAILED: {e}"),
    }
}

// ---------------------------------------------------------------------------------------------------

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--dump") {
        eprintln!("--dump is not implemented on purpose: this spike never writes frames to disk.");
        std::process::exit(2);
    }
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let api = arg("--api").unwrap_or_else(|| "all".into());
    let n: usize = arg("--n").and_then(|v| v.parse().ok()).unwrap_or(20);
    if let Some(step) = arg("--step").and_then(|v| v.parse::<usize>().ok()) {
        STEP.store(step.max(1), Ordering::Relaxed);
    }
    if args.iter().any(|a| a == "--cold") {
        COLD.store(1, Ordering::Relaxed);
        println!("cold mode: a new backend (and D3D device) for every evaluation");
    }
    let do_exclusion = !args.iter().any(|a| a == "--no-exclusion");

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    let mons = monitors();
    let c = counters();
    println!("capture_spike: {} monitor(s), n = {n}, thumb {THUMB_W} wide, step {}; process at start WS {:.1} MB, privWS {:.1} MB, commit {:.1} MB", mons.len(), STEP.load(Ordering::Relaxed), c.1, c.3, c.2);
    for (i, m) in mons.iter().enumerate() {
        println!("  m{i}: {}x{} at ({}, {}), scale {:.0}%{}", m.w(), m.h(), m.rect.left, m.rect.top, m.scale * 100.0, if m.primary { ", primary" } else { "" });
    }
    let want = |k: &str| api == "all" || api == k;
    let mut ready: Vec<(&str, Box<dyn Backend>)> = vec![];

    if want("gdi")
        && let Some(b) = bench("gdi", &|| Ok(Box::new(Gdi { half: false })), &mons, n)
    {
        ready.push(("gdi", b));
    }
    if want("gdi2")
        && let Some(b) = bench("gdi2", &|| Ok(Box::new(Gdi { half: true })), &mons, n)
    {
        ready.push(("gdi2", b));
    }
    if want("dxgi")
        && let Some(b) = bench("dxgi", &|| Ok(Box::new(Dxgi::default())), &mons, n)
    {
        ready.push(("dxgi", b));
    }
    if want("wgc") {
        let supported = GraphicsCaptureSession::IsSupported().unwrap_or(false);
        let access = request_borderless_access();
        println!("wgc   | IsSupported {supported} | RequestAccessAsync(Borderless): {access}");
        if access.starts_with("PENDING") {
            println!("wgc   | stopped: not capturing while a prompt may be showing");
        } else if let Some(b) = bench("wgc", &|| Ok(Box::new(Wgc::new()?)), &mons, n) {
            // Second request, after captures: a repeated prompt would show up here.
            println!("wgc   | RequestAccessAsync(Borderless) again: {}", request_borderless_access());
            ready.push(("wgc", b));
        }
    }
    for (name, b) in &ready {
        if let Some(note) = b.notes() {
            println!("{name:5} | {note}");
        }
    }
    if do_exclusion && let Some(mon) = mons.first() {
        for (name, b) in ready.iter_mut() {
            exclusion(name, b.as_mut(), mon);
        }
    }
    let names: Vec<&str> = ready.iter().map(|(n, _)| *n).collect();
    drop(ready);
    let c = counters();
    println!("after dropping backends {names:?}: WS {:.1} MB, privWS {:.1} MB, commit {:.1} MB, peak WS {:.1} MB, CPU total {:.0} ms", c.1, c.3, c.2, c.4, c.0);
}
