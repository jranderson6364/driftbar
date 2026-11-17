//! Wi-Fi, volume and battery indicators (SPEC #9). **Owned by T05.**
//!
//! Commands (prefix `status_`, routed by lib.rs):
//! - `status_get() -> Status`: the cached state (waits up to 1 s for the first read at startup)
//! - `status_open(kind: "wifi" | "volume" | "battery" | "calendar")`: open the matching Windows flyout
//!   (`calendar` is the clock's click, SPEC #8)
//!
//! Events (to the `dock` window): `status-changed` with payload `Status`, emitted only when the state changes.
//!
//! Event-driven, no polling. One worker thread (COM MTA) owns every handle and does every read. The OS
//! callbacks (WLAN ACM/MSM notifications, the Core Audio endpoint-volume callback, the default-device
//! callback, and the power-setting callback) only send a message on a channel. The worker coalesces a burst
//! (a volume-slider drag) for `COALESCE` and then re-reads the parts that changed. Every callback object and
//! registration lives for the whole process.

use serde::Serialize;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;
use tauri::ipc::Invoke;
use tauri::{AppHandle, Wry};

pub const EVENT_CHANGED: &str = "status-changed";

/// How long the worker waits after the first message of a burst before it re-reads (well inside the 2 s budget).
const COALESCE: Duration = Duration::from_millis(60);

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
    /// 0–100 (WLAN signal quality). 0 when disconnected.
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
    /// On AC power (plugged in), whether or not the battery is still filling.
    pub charging: bool,
}

// ---------- pure mapping (unit-tested) ----------

/// `SYSTEM_POWER_STATUS` → battery. `BatteryFlag` 128 = no system battery, 255 = unknown;
/// `BatteryLifePercent` 255 = unknown; `ACLineStatus` 1 = on AC.
pub fn battery_from(ac_line_status: u8, battery_flag: u8, life_percent: u8) -> Option<Battery> {
    if battery_flag == 128 || battery_flag == 255 || life_percent == 255 {
        return None;
    }
    Some(Battery { percent: life_percent.min(100), charging: ac_line_status == 1 })
}

/// RSSI in dBm → a 0–100 quality, the same linear map Windows documents for `wlanSignalQuality`
/// (−100 dBm = 0, −50 dBm = 100).
pub fn quality_from_rssi(rssi: i32) -> u8 {
    ((rssi + 100) * 2).clamp(0, 100) as u8
}

/// The interface state plus the best signal reading available (the connection's quality, else RSSI).
pub fn wifi_from(connected: bool, quality: Option<u32>, rssi: Option<i32>) -> Wifi {
    if !connected {
        return Wifi { connected: false, signal: 0 };
    }
    let signal = match (quality, rssi) {
        (Some(q), _) => q.min(100) as u8,
        (None, Some(r)) => quality_from_rssi(r),
        // Connected but unreadable (e.g. WLAN queries denied): show full bars rather than a false weak signal.
        (None, None) => 100,
    };
    Wifi { connected: true, signal }
}

pub fn volume_from(level: f32, muted: bool) -> Volume {
    let level = if level.is_finite() { level.clamp(0.0, 1.0) } else { 0.0 };
    Volume { level, muted }
}

/// How each click opens its flyout (measured on Windows 11 build 26300; see tasks/handoff/T05.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flyout {
    /// `ShellExecuteW` on a shell URI.
    Uri(&'static str),
    /// A key chord sent with one `SendInput` call: all downs in order, then all ups in reverse.
    Keys(&'static [u16]),
}

const VK_LWIN: u16 = 0x5B;
const VK_CONTROL: u16 = 0x11;
const VK_V: u16 = 0x56;

/// The whole chord as (virtual key, is_up) events: downs in order, then ups in reverse.
pub fn chord(keys: &[u16]) -> Vec<(u16, bool)> {
    keys.iter().map(|&k| (k, false)).chain(keys.iter().rev().map(|&k| (k, true))).collect()
}

/// After `SendInput` inserted only `sent` of the chord's events (another thread's input blocked it, or UIPI),
/// the key-ups to send so no modifier stays down: every key of the chord, in reverse. An extra key-up for a
/// key that never went down is harmless. Empty when the whole chord went in.
pub fn recovery_ups(keys: &[u16], sent: usize) -> Vec<(u16, bool)> {
    if sent >= keys.len() * 2 { Vec::new() } else { keys.iter().rev().map(|&k| (k, true)).collect() }
}

pub fn flyout_for(kind: &str) -> Option<Flyout> {
    match kind {
        // Notification Center with the calendar (the Win+N panel).
        "calendar" => Some(Flyout::Uri("ms-actioncenter:")),
        // Quick Settings on its Wi-Fi network list.
        "wifi" => Some(Flyout::Uri("ms-availablenetworks:")),
        // Settings > System > Power & battery. Quick Settings' main page (Win+A or
        // `ms-actioncenter:controlcenter/`) opened only about half the time from a click on the dock, so the
        // Lead chose this page: reliable, and on topic. See T05 handoff.
        "battery" => Some(Flyout::Uri("ms-settings:batterysaver")),
        // Win+Ctrl+V: Quick Settings on its sound output / volume mixer page. No URI found for it.
        "volume" => Some(Flyout::Keys(&[VK_LWIN, VK_CONTROL, VK_V])),
        _ => None,
    }
}

// ---------- shared state ----------

#[derive(Debug, Clone, Copy, Default)]
struct Dirty {
    wifi: bool,
    volume: bool,
    battery: bool,
    audio_device: bool,
}

#[derive(Debug, Clone, Copy)]
enum Msg {
    Wifi,
    Volume,
    Battery,
    /// The default render endpoint changed: re-acquire it and move the volume callback.
    AudioDevice,
}

static TX: OnceLock<Mutex<Sender<Msg>>> = OnceLock::new();
static APP: OnceLock<AppHandle> = OnceLock::new();
/// None until the worker's first full read.
static CACHE: Mutex<Option<Status>> = Mutex::new(None);
static FIRST: Condvar = Condvar::new();

fn notify(msg: Msg) {
    if let Some(tx) = TX.get() {
        let tx = tx.lock().unwrap_or_else(|p| p.into_inner());
        let _ = tx.send(msg);
    }
}

fn cache_lock() -> std::sync::MutexGuard<'static, Option<Status>> {
    CACHE.lock().unwrap_or_else(|p| p.into_inner())
}

/// Stores `next` and reports whether it differs from the last value.
fn publish(next: Status) -> bool {
    let mut cache = cache_lock();
    let changed = cache.as_ref() != Some(&next);
    let first = cache.is_none();
    *cache = Some(next);
    if first {
        FIRST.notify_all();
    }
    changed
}

/// Waits for a burst of messages to settle, folding them into one set of dirty parts.
fn collect(rx: &Receiver<Msg>, first: Msg) -> Dirty {
    let mut d = Dirty::default();
    let mark = |m: Msg, d: &mut Dirty| match m {
        Msg::Wifi => d.wifi = true,
        Msg::Volume => d.volume = true,
        Msg::Battery => d.battery = true,
        Msg::AudioDevice => {
            d.audio_device = true;
            d.volume = true;
        }
    };
    mark(first, &mut d);
    let deadline = std::time::Instant::now() + COALESCE;
    while let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(m) => mark(m, &mut d),
            Err(_) => break,
        }
    }
    d
}

pub fn init(app: &AppHandle) {
    let _ = APP.set(app.clone());
    let (tx, rx) = channel();
    if TX.set(Mutex::new(tx)).is_err() {
        return;
    }
    let spawned = std::thread::Builder::new().name("status".into()).spawn(move || os::run(rx));
    if let Err(e) = spawned {
        crate::config::log(&format!("status: worker thread failed to start: {e}"));
        publish(Status::default());
    }
}

#[tauri::command]
async fn status_get() -> Status {
    let cache = cache_lock();
    let (cache, _) = FIRST
        .wait_timeout_while(cache, Duration::from_secs(1), |c| c.is_none())
        .unwrap_or_else(|p| p.into_inner());
    cache.clone().unwrap_or_default()
}

#[tauri::command]
async fn status_open(kind: String) -> Result<(), String> {
    let flyout = flyout_for(&kind).ok_or_else(|| format!("status_open: unknown kind {kind:?}"))?;
    tauri::async_runtime::spawn_blocking(move || os::open(flyout))
        .await
        .map_err(|e| format!("status_open({kind}): {e}"))?
        .map_err(|e| format!("status_open({kind}): {e}"))
}

pub fn handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![status_get, status_open]
}

// ---------- Windows ----------

mod os {
    use super::{Dirty, Flyout, Msg, Status, battery_from, collect, notify, publish, volume_from, wifi_from};
    use std::sync::mpsc::Receiver;
    use tauri::Emitter;
    use win32::Win32::Foundation::{ERROR_SUCCESS, HANDLE, PROPERTYKEY};
    use win32::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl};
    use win32::Win32::Media::Audio::{
        AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE, EDataFlow, ERole, IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, eConsole, eRender,
    };
    use win32::Win32::NetworkManagement::WiFi::{
        L2_NOTIFICATION_DATA, WLAN_CONNECTION_ATTRIBUTES, WLAN_INTERFACE_INFO, WLAN_INTERFACE_INFO_LIST, WLAN_NOTIFICATION_SOURCE_ACM, WLAN_NOTIFICATION_SOURCE_MSM, WlanEnumInterfaces, WlanFreeMemory,
        WlanOpenHandle, WlanQueryInterface, WlanRegisterNotification, wlan_interface_state_connected, wlan_intf_opcode_current_connection, wlan_intf_opcode_rssi,
    };
    use win32::Win32::System::Com::{CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
    use win32::Win32::System::Power::{DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, GetSystemPowerStatus, PowerSettingRegisterNotification, SYSTEM_POWER_STATUS};
    use win32::Win32::System::SystemServices::{GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING};
    use win32::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY};
    use win32::Win32::UI::Shell::ShellExecuteW;
    use win32::Win32::UI::WindowsAndMessaging::{DEVICE_NOTIFY_CALLBACK, SW_SHOWNORMAL};
    use win32::core::{HSTRING, PCWSTR, w};

    fn log(line: &str) {
        crate::config::log(&format!("status: {line}"));
    }

    // ----- callbacks: send a message, nothing else -----

    #[windows_core::implement(IAudioEndpointVolumeCallback)]
    struct VolumeCallback;

    impl IAudioEndpointVolumeCallback_Impl for VolumeCallback_Impl {
        fn OnNotify(&self, _data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows_core::Result<()> {
            notify(Msg::Volume);
            Ok(())
        }
    }

    #[windows_core::implement(IMMNotificationClient)]
    struct DeviceCallback;

    impl IMMNotificationClient_Impl for DeviceCallback_Impl {
        fn OnDeviceStateChanged(&self, _id: &PCWSTR, _state: DEVICE_STATE) -> windows_core::Result<()> {
            Ok(())
        }
        fn OnDeviceAdded(&self, _id: &PCWSTR) -> windows_core::Result<()> {
            Ok(())
        }
        fn OnDeviceRemoved(&self, _id: &PCWSTR) -> windows_core::Result<()> {
            Ok(())
        }
        fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _id: &PCWSTR) -> windows_core::Result<()> {
            if flow == eRender && role == eConsole {
                notify(Msg::AudioDevice);
            }
            Ok(())
        }
        fn OnPropertyValueChanged(&self, _id: &PCWSTR, _key: &PROPERTYKEY) -> windows_core::Result<()> {
            Ok(())
        }
    }

    unsafe extern "system" fn on_wlan(_data: *mut L2_NOTIFICATION_DATA, _ctx: *mut core::ffi::c_void) {
        notify(Msg::Wifi);
    }

    unsafe extern "system" fn on_power(_ctx: *const core::ffi::c_void, _kind: u32, _setting: *const core::ffi::c_void) -> u32 {
        notify(Msg::Battery);
        0
    }

    // ----- readers (worker thread only) -----

    struct Audio {
        enumerator: IMMDeviceEnumerator,
        /// The current default endpoint and the callback registered on it.
        endpoint: Option<IAudioEndpointVolume>,
        callback: IAudioEndpointVolumeCallback,
    }

    impl Audio {
        fn new() -> windows_core::Result<Self> {
            let enumerator: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
            let client: IMMNotificationClient = DeviceCallback.into();
            unsafe { enumerator.RegisterEndpointNotificationCallback(&client)? };
            // The enumerator holds a reference, but keep ours too: it must outlive every notification.
            std::mem::forget(client);
            let mut audio = Audio { enumerator, endpoint: None, callback: VolumeCallback.into() };
            audio.reacquire();
            Ok(audio)
        }

        /// Moves the volume callback to the current default render endpoint.
        fn reacquire(&mut self) {
            if let Some(old) = self.endpoint.take() {
                let _ = unsafe { old.UnregisterControlChangeNotify(&self.callback) };
            }
            let endpoint = (|| -> windows_core::Result<IAudioEndpointVolume> {
                let dev = unsafe { self.enumerator.GetDefaultAudioEndpoint(eRender, eConsole)? };
                let vol: IAudioEndpointVolume = unsafe { dev.Activate(CLSCTX_ALL, None)? };
                unsafe { vol.RegisterControlChangeNotify(&self.callback)? };
                Ok(vol)
            })();
            match endpoint {
                Ok(v) => self.endpoint = Some(v),
                Err(e) => log(&format!("no default audio endpoint ({e})")),
            }
        }

        fn read(&self) -> Option<super::Volume> {
            let vol = self.endpoint.as_ref()?;
            let level = unsafe { vol.GetMasterVolumeLevelScalar() }.ok()?;
            let muted = unsafe { vol.GetMute() }.ok()?.as_bool();
            Some(volume_from(level, muted))
        }
    }

    struct Wlan {
        handle: HANDLE,
        /// Logged once: which signal source works on this PC.
        reported: bool,
    }

    impl Wlan {
        fn open() -> Option<Self> {
            let mut version = 0u32;
            let mut handle = HANDLE::default();
            let rc = unsafe { WlanOpenHandle(2, None, &mut version, &mut handle) };
            if rc != ERROR_SUCCESS.0 {
                log(&format!("WlanOpenHandle failed ({rc}); no Wi-Fi indicator"));
                return None;
            }
            let rc = unsafe { WlanRegisterNotification(handle, WLAN_NOTIFICATION_SOURCE_ACM | WLAN_NOTIFICATION_SOURCE_MSM, true, Some(on_wlan), None, None, None) };
            if rc != ERROR_SUCCESS.0 {
                log(&format!("WlanRegisterNotification failed ({rc}); Wi-Fi changes won't update"));
            }
            Some(Wlan { handle, reported: false })
        }

        fn interfaces(&self) -> Vec<WLAN_INTERFACE_INFO> {
            let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
            if unsafe { WlanEnumInterfaces(self.handle, None, &mut list) } != ERROR_SUCCESS.0 || list.is_null() {
                return Vec::new();
            }
            let out = unsafe {
                let n = (*list).dwNumberOfItems as usize;
                std::slice::from_raw_parts((*list).InterfaceInfo.as_ptr(), n).to_vec()
            };
            unsafe { WlanFreeMemory(list as *const _) };
            out
        }

        /// Reads one opcode as a `T`. Err carries the Win32 error (5 = access denied).
        fn query<T: Copy>(&self, guid: &windows_core::GUID, opcode: win32::Win32::NetworkManagement::WiFi::WLAN_INTF_OPCODE) -> Result<T, u32> {
            let mut size = 0u32;
            let mut data: *mut core::ffi::c_void = std::ptr::null_mut();
            let rc = unsafe { WlanQueryInterface(self.handle, guid, opcode, None, &mut size, &mut data, None) };
            if rc != ERROR_SUCCESS.0 || data.is_null() {
                return Err(rc);
            }
            let value = if (size as usize) >= std::mem::size_of::<T>() { Ok(unsafe { *(data as *const T) }) } else { Err(0) };
            unsafe { WlanFreeMemory(data as *const _) };
            value
        }

        fn read(&mut self) -> Option<super::Wifi> {
            let list = self.interfaces();
            if list.is_empty() {
                return None;
            }
            let Some(iface) = list.iter().find(|i| i.isState == wlan_interface_state_connected) else {
                return Some(wifi_from(false, None, None));
            };
            let quality = self.query::<WLAN_CONNECTION_ATTRIBUTES>(&iface.InterfaceGuid, wlan_intf_opcode_current_connection).map(|a| a.wlanAssociationAttributes.wlanSignalQuality);
            let rssi = if quality.is_ok() { Err(0) } else { self.query::<i32>(&iface.InterfaceGuid, wlan_intf_opcode_rssi) };
            if !self.reported {
                self.reported = true;
                log(&format!("Wi-Fi signal source: current_connection={:?} rssi={:?}", quality.as_ref().map(|_| "ok"), rssi.as_ref().map(|_| "ok")));
            }
            Some(wifi_from(true, quality.ok(), rssi.ok()))
        }
    }

    fn read_battery() -> Option<super::Battery> {
        let mut s = SYSTEM_POWER_STATUS::default();
        unsafe { GetSystemPowerStatus(&mut s) }.ok()?;
        battery_from(s.ACLineStatus, s.BatteryFlag, s.BatteryLifePercent)
    }

    fn register_power() {
        // Leaked on purpose: the registration (and the struct it points at) lives for the process.
        let params: &'static DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS = Box::leak(Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS { Callback: Some(on_power), Context: std::ptr::null_mut() }));
        for guid in [GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING] {
            let mut reg: *mut core::ffi::c_void = std::ptr::null_mut();
            let rc = unsafe { PowerSettingRegisterNotification(&guid, DEVICE_NOTIFY_CALLBACK, HANDLE(params as *const _ as *mut _), &mut reg) };
            if rc != ERROR_SUCCESS {
                log(&format!("PowerSettingRegisterNotification({guid:?}) failed ({})", rc.0));
            }
        }
    }

    pub fn run(rx: Receiver<Msg>) {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let mut audio = Audio::new().map_err(|e| log(&format!("Core Audio unavailable ({e})"))).ok();
        let mut wlan = Wlan::open();
        register_power();

        let mut status = Status {
            wifi: wlan.as_mut().and_then(Wlan::read),
            volume: audio.as_ref().and_then(Audio::read),
            battery: read_battery(),
        };
        publish(status.clone());
        log(&format!("first read {status:?}"));

        while let Ok(first) = rx.recv() {
            let d: Dirty = collect(&rx, first);
            if d.audio_device
                && let Some(a) = audio.as_mut()
            {
                a.reacquire();
            }
            if d.volume {
                status.volume = audio.as_ref().and_then(Audio::read);
            }
            if d.wifi {
                status.wifi = wlan.as_mut().and_then(Wlan::read);
            }
            if d.battery {
                status.battery = read_battery();
            }
            if publish(status.clone())
                && let Some(app) = super::APP.get()
            {
                let _ = app.emit_to("dock", super::EVENT_CHANGED, &status);
            }
        }
    }

    /// One read of every part, with no callbacks registered (the ignored live test).
    #[cfg(test)]
    pub fn read_once() -> Status {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let audio = Audio::new().ok();
        let mut wlan = Wlan::open();
        Status { wifi: wlan.as_mut().and_then(Wlan::read), volume: audio.as_ref().and_then(Audio::read), battery: read_battery() }
    }

    pub fn open(flyout: Flyout) -> Result<(), String> {
        let result = launch(flyout);
        log(&format!("open {flyout:?}: {result:?}"));
        result
    }

    fn launch(flyout: Flyout) -> Result<(), String> {
        match flyout {
            // A short-lived thread of our own for the STA ShellExecute wants, so no shared (tokio blocking-pool)
            // thread is ever left in an STA.
            Flyout::Uri(uri) => std::thread::spawn(move || {
                let init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
                let r = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(uri), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
                if init.is_ok() {
                    unsafe { CoUninitialize() };
                }
                // ShellExecute returns a value > 32 on success.
                if r.0 as isize > 32 { Ok(()) } else { Err(format!("ShellExecuteW({uri}) returned {}", r.0 as isize)) }
            })
            .join()
            .map_err(|_| "flyout thread panicked".to_string())?,
            Flyout::Keys(keys) => {
                let send = |events: &[(u16, bool)]| -> usize {
                    let inputs: Vec<INPUT> = events
                        .iter()
                        .map(|&(vk, up)| INPUT {
                            r#type: INPUT_KEYBOARD,
                            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() }, ..Default::default() } },
                        })
                        .collect();
                    unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) as usize }
                };
                let events = super::chord(keys);
                let sent = send(&events);
                if sent == events.len() {
                    return Ok(());
                }
                // Partly inserted: release every key so a Win or Ctrl can never stay stuck.
                let ups = super::recovery_ups(keys, sent);
                let released = send(&ups);
                Err(format!("SendInput sent {sent} of {}; released {released} of {} keys", events.len(), ups.len()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Live, read-only: `cargo test live_read -- --ignored --nocapture`. Changes nothing on the PC.
    #[test]
    #[ignore]
    fn live_read() {
        let t = std::time::Instant::now();
        let s = os::read_once();
        println!("live status in {:?}: {}", t.elapsed(), serde_json::to_string(&s).unwrap());
    }

    #[test]
    fn battery_maps_power_status() {
        assert_eq!(battery_from(1, 8, 42), Some(Battery { percent: 42, charging: true }));
        assert_eq!(battery_from(0, 0, 42), Some(Battery { percent: 42, charging: false }));
        // Plugged in and full still counts as on AC.
        assert_eq!(battery_from(1, 1, 100), Some(Battery { percent: 100, charging: true }));
        // ACLineStatus 255 = unknown: not charging.
        assert_eq!(battery_from(255, 2, 15), Some(Battery { percent: 15, charging: false }));
    }

    #[test]
    fn no_battery_or_unknown_is_none() {
        assert_eq!(battery_from(1, 128, 255), None, "desktop: no system battery");
        assert_eq!(battery_from(1, 255, 50), None, "unknown flag");
        assert_eq!(battery_from(1, 8, 255), None, "unknown percent");
    }

    #[test]
    fn rssi_maps_linearly_and_clamps() {
        assert_eq!(quality_from_rssi(-100), 0);
        assert_eq!(quality_from_rssi(-120), 0);
        assert_eq!(quality_from_rssi(-75), 50);
        assert_eq!(quality_from_rssi(-50), 100);
        assert_eq!(quality_from_rssi(-30), 100);
    }

    #[test]
    fn wifi_prefers_quality_then_rssi() {
        assert_eq!(wifi_from(false, Some(90), Some(-40)), Wifi { connected: false, signal: 0 });
        assert_eq!(wifi_from(true, Some(87), Some(-90)), Wifi { connected: true, signal: 87 });
        assert_eq!(wifi_from(true, Some(150), None), Wifi { connected: true, signal: 100 });
        assert_eq!(wifi_from(true, None, Some(-60)), Wifi { connected: true, signal: 80 });
        assert_eq!(wifi_from(true, None, None), Wifi { connected: true, signal: 100 });
    }

    #[test]
    fn volume_clamps_and_survives_nan() {
        assert_eq!(volume_from(0.42, false), Volume { level: 0.42, muted: false });
        assert_eq!(volume_from(1.5, true), Volume { level: 1.0, muted: true });
        assert_eq!(volume_from(-0.1, false).level, 0.0);
        assert_eq!(volume_from(f32::NAN, false).level, 0.0);
    }

    #[test]
    fn every_kind_has_a_flyout() {
        assert_eq!(flyout_for("calendar"), Some(Flyout::Uri("ms-actioncenter:")));
        assert_eq!(flyout_for("wifi"), Some(Flyout::Uri("ms-availablenetworks:")));
        assert_eq!(flyout_for("battery"), Some(Flyout::Uri("ms-settings:batterysaver")));
        assert_eq!(flyout_for("volume"), Some(Flyout::Keys(&[VK_LWIN, VK_CONTROL, VK_V])));
        assert_eq!(flyout_for("bogus"), None);
    }

    #[test]
    fn chord_presses_in_order_and_releases_in_reverse() {
        let keys = [VK_LWIN, VK_CONTROL, VK_V];
        assert_eq!(chord(&keys), vec![(VK_LWIN, false), (VK_CONTROL, false), (VK_V, false), (VK_V, true), (VK_CONTROL, true), (VK_LWIN, true)]);
    }

    #[test]
    fn a_partial_send_releases_every_key() {
        let keys = [VK_LWIN, VK_CONTROL, VK_V];
        let all_up = vec![(VK_V, true), (VK_CONTROL, true), (VK_LWIN, true)];
        for sent in 0..6 {
            assert_eq!(recovery_ups(&keys, sent), all_up, "sent {sent} of 6");
        }
        assert!(recovery_ups(&keys, 6).is_empty(), "the whole chord went in");
    }

    #[test]
    fn a_burst_coalesces_into_one_read() {
        let (tx, rx) = channel();
        for m in [Msg::Volume, Msg::Volume, Msg::Battery, Msg::AudioDevice] {
            tx.send(m).unwrap();
        }
        let first = rx.recv().unwrap();
        let start = std::time::Instant::now();
        let d = collect(&rx, first);
        assert!(d.volume && d.battery && d.audio_device && !d.wifi);
        assert!(start.elapsed() < Duration::from_millis(500));
        assert!(rx.try_recv().is_err(), "the whole burst was consumed");
    }

    #[test]
    fn status_serializes_camel_case_with_nulls() {
        let s = Status { wifi: None, volume: Some(Volume { level: 0.5, muted: true }), battery: Some(Battery { percent: 9, charging: false }) };
        assert_eq!(serde_json::to_string(&s).unwrap(), r#"{"wifi":null,"volume":{"level":0.5,"muted":true},"battery":{"percent":9,"charging":false}}"#);
    }
}
