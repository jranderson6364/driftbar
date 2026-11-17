//! Wi-Fi, volume and battery indicators (SPEC #9). **Owned by T05.** Stub from T02: fill in the bodies.
//!
//! Commands (prefix `status_`, routed by lib.rs; add more freely with the same prefix):
//! - `status_get() -> Status`
//! - `status_open(kind: "wifi" | "volume" | "battery")`: open the matching Windows flyout
//!
//! Events (to the `dock` window): `status-changed` with payload `Status` (from WLAN / Core Audio / power
//! notifications, no polling).
#![allow(dead_code)] // T02 stub: remove once filled in.

use serde::Serialize;
use tauri::ipc::Invoke;
use tauri::{AppHandle, Wry};

pub const EVENT_CHANGED: &str = "status-changed";

/// Each part is None when unknown or absent (no Wi-Fi adapter, no battery).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub wifi: Option<Wifi>,
    pub volume: Option<Volume>,
    pub battery: Option<Battery>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Wifi {
    pub connected: bool,
    /// 0–100 (WLAN signal quality).
    pub signal: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Volume {
    /// 0.0–1.0 (master volume scalar).
    pub level: f32,
    pub muted: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
}

pub fn init(_app: &AppHandle) {}

#[tauri::command]
fn status_get() -> Status {
    Status::default()
}

#[tauri::command]
fn status_open(kind: String) -> Result<(), String> {
    Err(format!("status_open({kind}): not implemented yet (T05)"))
}

pub fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![status_get, status_open]
}

#[cfg(test)]
mod tests {
    use super::*;
    use win32::Win32::Media::Audio::AUDIO_VOLUME_NOTIFICATION_DATA;
    use win32::Win32::Media::Audio::Endpoints::{IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl};

    #[test]
    fn stub_knows_nothing() {
        assert_eq!(status_get(), Status::default());
    }

    /// Proves `#[implement]` works with the renamed `windows` crate (needs the direct `windows-core` dep).
    #[windows_core::implement(IAudioEndpointVolumeCallback)]
    struct VolumeProbe;

    impl IAudioEndpointVolumeCallback_Impl for VolumeProbe_Impl {
        fn OnNotify(&self, _data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows_core::Result<()> {
            Ok(())
        }
    }

    /// T02: type-checks the Windows APIs T05 needs (never run).
    #[test]
    fn windows_features_compile() {
        use win32::Win32::Foundation::{HANDLE, HWND};
        use win32::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
        use win32::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
        use win32::Win32::NetworkManagement::WiFi::{L2_NOTIFICATION_DATA, WLAN_NOTIFICATION_SOURCE_ACM, WlanEnumInterfaces, WlanOpenHandle, WlanRegisterNotification};
        use win32::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
        use win32::Win32::System::Power::{GetSystemPowerStatus, RegisterPowerSettingNotification, SYSTEM_POWER_STATUS};
        use win32::Win32::System::SystemServices::GUID_BATTERY_PERCENTAGE_REMAINING;
        use win32::Win32::UI::WindowsAndMessaging::DEVICE_NOTIFY_WINDOW_HANDLE;
        use win32::core::Result;

        let _volume = || -> Result<()> {
            let en: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
            let dev = unsafe { en.GetDefaultAudioEndpoint(eRender, eConsole)? };
            let vol: IAudioEndpointVolume = unsafe { dev.Activate(CLSCTX_ALL, None)? };
            let cb: IAudioEndpointVolumeCallback = VolumeProbe.into();
            unsafe { vol.RegisterControlChangeNotify(&cb)? };
            let _level = unsafe { vol.GetMasterVolumeLevelScalar()? };
            let _muted = unsafe { vol.GetMute()? };
            Ok(())
        };
        unsafe extern "system" fn on_wlan(_data: *mut L2_NOTIFICATION_DATA, _ctx: *mut core::ffi::c_void) {}
        let _wifi = || {
            let mut version = 0u32;
            let mut handle = HANDLE::default();
            let _ = unsafe { WlanOpenHandle(2, None, &mut version, &mut handle) };
            let _ = unsafe { WlanRegisterNotification(handle, WLAN_NOTIFICATION_SOURCE_ACM, true, Some(on_wlan), None, None, None) };
            let mut list = std::ptr::null_mut();
            let _ = unsafe { WlanEnumInterfaces(handle, None, &mut list) };
        };
        let _battery = |hwnd: HWND| -> Result<()> {
            let mut s = SYSTEM_POWER_STATUS::default();
            unsafe { GetSystemPowerStatus(&mut s)? };
            let _h = unsafe { RegisterPowerSettingNotification(HANDLE(hwnd.0), &GUID_BATTERY_PERCENTAGE_REMAINING, DEVICE_NOTIFY_WINDOW_HANDLE)? };
            Ok(())
        };
    }
}
