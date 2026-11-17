//! Pinned apps and the app index (SPEC #4). **Owned by T03.** Stub from T02: fill in the bodies.
//!
//! Commands (prefix `apps_`, routed by lib.rs; add more freely with the same prefix and list them in
//! [`handler`]):
//! - `apps_list() -> AppEntry[]`: the app index (Start menu `.lnk` + `shell:AppsFolder` Store apps)
//! - `apps_pins() -> AppEntry[]`: the pins, in order (config key `pins`; seed the default 6 on first run)
//! - `apps_set_pins(ids: string[])`: save a new pin order or set
//! - `apps_launch(id: string)`: launch by target or AUMID
//!
//! Events (to the `dock` window): `apps-changed` (no payload: re-read `apps_pins` / `apps_list`).
//!
//! Public Rust API for T04 search: [`index`].
#![allow(dead_code)] // T02 stub: remove once filled in.

use serde::{Deserialize, Serialize};
use tauri::ipc::Invoke;
use tauri::{AppHandle, Wry};

pub const EVENT_CHANGED: &str = "apps-changed";
pub const CONFIG_KEY_PINS: &str = "pins";

/// One launchable app. `id` is the AUMID for Store apps, else the normalized exe or `.lnk` target path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppEntry {
    pub id: String,
    pub name: String,
    pub launch: String,
    pub icon_path: Option<String>,
}

pub fn init(_app: &AppHandle) {}

/// The app index (T04 search reuses it).
pub fn index() -> Vec<AppEntry> {
    Vec::new()
}

#[tauri::command]
fn apps_list() -> Vec<AppEntry> {
    index()
}

#[tauri::command]
fn apps_pins() -> Vec<AppEntry> {
    Vec::new()
}

#[tauri::command]
fn apps_set_pins(ids: Vec<String>) -> Result<(), String> {
    let _ = ids;
    Ok(())
}

#[tauri::command]
fn apps_launch(id: String) -> Result<(), String> {
    Err(format!("apps_launch({id}): not implemented yet (T03)"))
}

pub fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![apps_list, apps_pins, apps_set_pins, apps_launch]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_is_empty() {
        assert!(index().is_empty());
    }

    /// T02: type-checks the Windows APIs T03 needs (never run). If this compiles, the `windows` features are there.
    #[test]
    fn windows_features_compile() {
        use win32::Management::Deployment::PackageManager;
        use win32::Win32::Foundation::{HWND, SIZE};
        use win32::Win32::Graphics::Gdi::HPALETTE;
        use win32::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory, WICBitmapUseAlpha};
        use win32::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
        use win32::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ};
        use win32::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
        use win32::Win32::UI::Shell::{IShellItemImageFactory, IShellLinkW, SHCreateItemFromParsingName, SIIGBF_ICONONLY, ShellLink};
        use win32::core::{HSTRING, Interface, Result};

        let _aumid_of_window = |hwnd: HWND| -> Result<()> {
            let store: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(hwnd)? };
            let _value = unsafe { store.GetValue(&PKEY_AppUserModel_ID)? };
            Ok(())
        };
        let _icon_png = |path: &HSTRING| -> Result<()> {
            let factory: IShellItemImageFactory = unsafe { SHCreateItemFromParsingName(path, None)? };
            let hbmp = unsafe { factory.GetImage(SIZE { cx: 32, cy: 32 }, SIIGBF_ICONONLY)? };
            let wic: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
            let _bitmap = unsafe { wic.CreateBitmapFromHBITMAP(hbmp, HPALETTE::default(), WICBitmapUseAlpha)? };
            let _encoder = unsafe { wic.CreateStream()? };
            Ok(())
        };
        let _resolve_lnk = |path: &HSTRING| -> Result<()> {
            let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)? };
            unsafe { link.cast::<IPersistFile>()?.Load(path, STGM_READ)? };
            let mut buf = [0u16; 260];
            unsafe { link.GetPath(&mut buf, std::ptr::null_mut(), 0)? };
            Ok(())
        };
        let _store_apps = || -> Result<()> {
            let pm = PackageManager::new()?;
            for package in pm.FindPackagesByUserSecurityId(&HSTRING::new())? {
                let _family = package.Id()?.FamilyName()?;
                for entry in package.GetAppListEntriesAsync()?.join()? {
                    let _aumid = entry.AppUserModelId()?;
                    let _name = entry.DisplayInfo()?.DisplayName()?;
                    let _logo = entry.DisplayInfo()?.GetLogo(win32::Foundation::Size { Width: 32.0, Height: 32.0 })?;
                }
            }
            Ok(())
        };
        let _launch_store_app = |aumid: &HSTRING| -> Result<()> {
            use win32::Win32::UI::Shell::{ApplicationActivationManager, IApplicationActivationManager, AO_NONE};
            let m: IApplicationActivationManager = unsafe { CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_INPROC_SERVER)? };
            let _pid = unsafe { m.ActivateApplication(aumid, &HSTRING::new(), AO_NONE)? };
            Ok(())
        };
    }
}
