//! Route B of the blur spike: a Windows.UI.Composition visual *behind* the dock's transparent WebView2
//! (a `DesktopWindowTarget` with `isTopmost = false` on the dock's own HWND), painted with the system
//! host-backdrop brush (a blur of whatever is behind the window) and clipped by a rounded-rectangle
//! geometry with radius = height / 2. `set_shape` moves the clip in lockstep with the window region on
//! every animation frame. Everything lives on the main thread, which owns the DispatcherQueue.
//!
//! Moved out of lib.rs by T02. The default glass when Transparency effects are on and the accent color is off
//! (DECISIONS #20, #21; `choose_glass` in lib.rs); `DRIFTBAR_GLASS` overrides.

use std::cell::RefCell;
use win32::System::DispatcherQueueController;
use win32::UI::Composition::Desktop::DesktopWindowTarget;
use win32::UI::Composition::{CompositionRoundedRectangleGeometry, Compositor};
use win32::Win32::Foundation::HWND;
use win32::Win32::Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute};
use win32::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use win32::Win32::System::WinRT::{CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions};
use win32::core::{BOOL, Interface};
use windows_numerics::Vector2;

struct State {
    _queue: DispatcherQueueController,
    _compositor: Compositor,
    _target: DesktopWindowTarget,
    geometry: CompositionRoundedRectangleGeometry,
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
    STATE.with(|s| *s.borrow_mut() = Some(State { _queue: queue, _compositor: compositor, _target: target, geometry }));
    Ok(())
}

/// Physical px within the window. No-op unless the backdrop is attached (and off the main thread).
pub fn set_shape(x: f32, y: f32, w: f32, h: f32) {
    STATE.with(|s| {
        if let Some(st) = s.borrow().as_ref() {
            let r = h.min(w) / 2.0;
            let _ = st.geometry.SetOffset(Vector2 { X: x, Y: y });
            let _ = st.geometry.SetSize(Vector2 { X: w, Y: h });
            let _ = st.geometry.SetCornerRadius(Vector2 { X: r, Y: r });
        }
    });
}
