// IPC for the clock, status and now-playing widgets (SPEC #8–#10). Owned by T05. Stub from T02: the names
// and types are the contract with src-tauri/src/status.rs and media.rs; fill in or extend (same prefixes).
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type Wifi = { connected: boolean; signal: number };
export type Volume = { level: number; muted: boolean };
export type Battery = { percent: number; charging: boolean };
/** Each part is null when unknown or absent (no Wi-Fi adapter, no battery). */
export type Status = { wifi: Wifi | null; volume: Volume | null; battery: Battery | null };
export type StatusKind = "wifi" | "volume" | "battery";

export type Media = {
  title: string;
  artist: string;
  artUrl: string | null;
  status: "playing" | "paused";
  canNext: boolean;
  canPrev: boolean;
};

export function statusGet(): Promise<Status> {
  return invoke<Status>("status_get");
}

/** Opens the Windows flyout for an indicator. */
export function statusOpen(kind: StatusKind): Promise<void> {
  return invoke("status_open", { kind });
}

export function onStatusChanged(cb: (s: Status) => void): Promise<UnlistenFn> {
  return listen<Status>("status-changed", (e) => cb(e.payload));
}

/** null = no media session (the widget hides). */
export function mediaGet(): Promise<Media | null> {
  return invoke<Media | null>("media_get");
}

export function mediaPlayPause(): Promise<void> {
  return invoke("media_play_pause");
}

export function mediaNext(): Promise<void> {
  return invoke("media_next");
}

export function mediaPrev(): Promise<void> {
  return invoke("media_prev");
}

export function onMediaChanged(cb: (m: Media | null) => void): Promise<UnlistenFn> {
  return listen<Media | null>("media-changed", (e) => cb(e.payload));
}
