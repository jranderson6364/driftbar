//! Route B of the blur spike: a Windows.UI.Composition visual *behind* the dock's transparent WebView2
//! (a `DesktopWindowTarget` with `isTopmost = false` on the dock's own HWND), painted with the system
//! host-backdrop brush (a blur of whatever is behind the window) and clipped by a rounded-rectangle
//! geometry with radius = min(w, h) / 2. The glide engine (`glide.rs`) moves the clip in lockstep with the window
//! region. Everything lives on the main thread, which owns the DispatcherQueue.
//!
//! Moved out of lib.rs by T02. The default glass when Transparency effects are on and the accent color is off
//! (DECISIONS #20, #21; `choose_glass` in lib.rs); `DRIFTBAR_GLASS` overrides.
//!
//! **Option B's two capsules (T14, DECISIONS #35):** two host-backdrop sprites, each with its own rounded-rect clip,
//! under one container visual. The second sprite (the info island) is created the first time a shape has an island
//! ([`set_island`]); until then the target's root is the single clipped sprite, exactly as in M1. A mask brush can't
//! take a HostBackdropBrush and a path clip needs Direct2D (T13), so two sprites it is.

use std::cell::RefCell;
use win32::System::DispatcherQueueController;
use win32::UI::Composition::Desktop::DesktopWindowTarget;
use win32::UI::Composition::{CompositionRoundedRectangleGeometry, Compositor, SpriteVisual};
use win32::Win32::Foundation::HWND;
use win32::Win32::Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute};
use win32::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use win32::Win32::System::WinRT::{CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions};
use win32::core::{BOOL, Interface};
use windows_numerics::Vector2;

struct State {
    _queue: DispatcherQueueController,
    compositor: Compositor,
    target: DesktopWindowTarget,
    visual: SpriteVisual,
    geometry: CompositionRoundedRectangleGeometry,
    /// The island's sprite and clip, once a shape needed one (`None` = M1's single sprite).
    island: Option<(SpriteVisual, CompositionRoundedRectangleGeometry)>,
    /// The island setup failed once: don't retry on every frame (the island then has no blur; logged).
    island_failed: bool,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

pub fn attach(hwnd: HWND) -> win32::core::Result<()> {
    unsafe {
        let on = BOOL(1);
        DwmSetWindowAttribute(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, &on as *const _ as _, size_of::<BOOL>() as u32)?;
    }
    let opts = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_NONE };
    let queue = unsafe { CreateDispatcherQueueController(opts)? };
    let compositor = Compositor::new()?;
    let interop: ICompositorDesktopInterop = compositor.cast()?;
    let target = unsafe { interop.CreateDesktopWindowTarget(hwnd, false)? };
    let visual = compositor.CreateSpriteVisual()?;
    visual.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
    visual.SetBrush(&compositor.CreateHostBackdropBrush()?)?;
    let geometry = compositor.CreateRoundedRectangleGeometry()?;
    visual.SetClip(&compositor.CreateGeometricClipWithGeometry(&geometry)?)?;
    target.SetRoot(&visual)?;
    STATE.with(|s| *s.borrow_mut() = Some(State { _queue: queue, compositor, target, visual, geometry, island: None, island_failed: false }));
    Ok(())
}

fn round_rect(g: &CompositionRoundedRectangleGeometry, x: f32, y: f32, w: f32, h: f32) {
    let r = h.min(w) / 2.0;
    let _ = g.SetOffset(Vector2 { X: x, Y: y });
    let _ = g.SetSize(Vector2 { X: w, Y: h });
    let _ = g.SetCornerRadius(Vector2 { X: r, Y: r });
}

/// The main capsule's clip. Physical px within the window. No-op unless the backdrop is attached (and off the main
/// thread).
pub fn set_shape(x: f32, y: f32, w: f32, h: f32) {
    STATE.with(|s| {
        if let Some(st) = s.borrow().as_ref() {
            round_rect(&st.geometry, x, y, w, h);
        }
    });
}

/// Puts the main sprite and a new island sprite under one container (the first time an island is needed).
fn split(st: &mut State) -> win32::core::Result<()> {
    let c = &st.compositor;
    let root = c.CreateContainerVisual()?;
    root.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
    let island = c.CreateSpriteVisual()?;
    island.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
    island.SetBrush(&c.CreateHostBackdropBrush()?)?;
    let geometry = c.CreateRoundedRectangleGeometry()?;
    island.SetClip(&c.CreateGeometricClipWithGeometry(&geometry)?)?;
    // The container must become the root first: a visual that is still a target's root can't be parented
    // (E_INVALIDARG, measured in T14's first place-test run).
    st.target.SetRoot(&root)?;
    let parented = (|| -> win32::core::Result<()> {
        root.Children()?.InsertAtTop(&st.visual)?;
        root.Children()?.InsertAtTop(&island)
    })();
    if let Err(e) = parented {
        // Keep the main blur: put the main sprite back as the root (T14 review fix 4).
        let _ = root.Children().and_then(|c| c.RemoveAll());
        let _ = st.target.SetRoot(&st.visual);
        return Err(e);
    }
    st.island = Some((island, geometry));
    Ok(())
}

/// The island capsule's clip (physical px within the window), or none (a 0×0 clip). Creates the second sprite on
/// the first `Some`. No-op unless attached.
pub fn set_island(r: Option<(f32, f32, f32, f32)>) {
    STATE.with(|s| {
        let mut b = s.borrow_mut();
        let Some(st) = b.as_mut() else { return };
        if st.island.is_none() {
            if r.is_none() || st.island_failed {
                return;
            }
            match split(st) {
                Ok(()) => crate::config::log("backdrop: island sprite created (option B, two sprites)"),
                Err(e) => {
                    st.island_failed = true;
                    crate::config::log(&format!("ERROR backdrop: creating the island sprite failed: {e}; the island has no blur"));
                    return;
                }
            }
        }
        if let Some((_, g)) = &st.island {
            let (x, y, w, h) = r.unwrap_or((0.0, 0.0, 0.0, 0.0));
            round_rect(g, x, y, w, h);
        }
    });
}

fn read(g: &CompositionRoundedRectangleGeometry) -> Option<(f32, f32, f32, f32)> {
    let (o, z) = (g.Offset().ok()?, g.Size().ok()?);
    Some((o.X, o.Y, z.X, z.Y))
}

/// The main clip as the compositor reports it (x, y, w, h), for the glide's readback check. None unless attached.
pub fn shape() -> Option<(f32, f32, f32, f32)> {
    STATE.with(|s| read(&s.borrow().as_ref()?.geometry))
}

/// The island clip as the compositor reports it, None if there is no island sprite (yet).
pub fn island_shape() -> Option<(f32, f32, f32, f32)> {
    STATE.with(|s| read(&s.borrow().as_ref()?.island.as_ref()?.1))
}
