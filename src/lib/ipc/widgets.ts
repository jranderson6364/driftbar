// IPC for the clock, status and now-playing widgets (SPEC #8–#10). Owned by T05. The names and types are the
// contract with src-tauri/src/status.rs and media.rs. The pure view mappings live here too (tested beside it),
// so the components only render.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type Wifi = { connected: boolean; signal: number };
export type Volume = { level: number; muted: boolean };
/** `charging` = on AC power (plugged in), whether or not the battery is still filling. */
export type Battery = { percent: number; charging: boolean };
/** Each part is null when unknown or absent (no Wi-Fi adapter, no battery). */
export type Status = { wifi: Wifi | null; volume: Volume | null; battery: Battery | null };
/** `calendar` is the clock's click (SPEC #8). */
export type StatusKind = "wifi" | "volume" | "battery" | "calendar";

/**
 * `artUrl` is present (a data URL, or null = no art) only when the art changed, i.e. when `artId` is new to
 * the receiver; `media_get` always includes it. Keep the art you have while `artId` is unchanged (`mergeArt`).
 */
export type Media = {
  title: string;
  artist: string;
  artId: number;
  artUrl?: string | null;
  status: "playing" | "paused";
  canNext: boolean;
  canPrev: boolean;
};

export type Art = { id: number; url: string | null };
export const NO_ART: Art = { id: 0, url: null };

/** The art to show after `m` arrives, given the art already held. */
export function mergeArt(held: Art, m: Media | null): Art {
  if (!m) return NO_ART;
  if (m.artUrl !== undefined) return { id: m.artId, url: m.artUrl };
  if (m.artId === held.id) return held;
  return { id: m.artId, url: null }; // a new id without its URL: shouldn't happen; show the placeholder
}

export function statusGet(): Promise<Status> {
  return invoke<Status>("status_get");
}

/** Opens the Windows flyout for an indicator (or the clock's calendar). */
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

/**
 * Subscribes first, then reads, so a change between the two is never lost. A late `get` result never
 * overwrites a newer event. Returns the unsubscribe function.
 */
export async function follow<T>(get: () => Promise<T>, on: (cb: (v: T) => void) => Promise<UnlistenFn>, apply: (v: T) => void): Promise<UnlistenFn> {
  let fresh = false;
  const unlisten = await on((v) => {
    fresh = true;
    apply(v);
  });
  try {
    const v = await get();
    if (!fresh) apply(v);
  } catch {
    // Backend not ready: the next event fills it in.
  }
  return unlisten;
}

// ---------- pure view mappings ----------

/** Semantic color of an indicator; "normal" = the text color. Tokens: --ok, --warn, --bad. */
export type Tone = "normal" | "ok" | "warn" | "bad";

export type BatteryView = { percent: number; label: string; tone: Tone; charging: boolean; fill: number; aria: string };

/** STYLE: >= 20 % normal, < 20 % warn, < 10 % bad; on AC it reads as --ok. */
export function batteryView(b: Battery): BatteryView {
  const percent = Math.max(0, Math.min(100, Math.round(b.percent)));
  const tone: Tone = b.charging ? "ok" : percent < 10 ? "bad" : percent < 20 ? "warn" : "normal";
  return {
    percent,
    label: `${percent}%`,
    tone,
    charging: b.charging,
    fill: percent / 100,
    aria: `Battery ${percent}%${b.charging ? ", plugged in" : ""}`,
  };
}

export type WifiView = { bars: 0 | 1 | 2 | 3 | 4; connected: boolean; tone: Tone; aria: string };

/** Signal quality 0–100 → 4 bars (like the Windows tray); disconnected = 0 bars, --bad ("no network"). */
export function wifiView(w: Wifi): WifiView {
  if (!w.connected) return { bars: 0, connected: false, tone: "bad", aria: "Wi-Fi not connected" };
  const s = Math.max(0, Math.min(100, w.signal));
  const bars = s >= 75 ? 4 : s >= 50 ? 3 : s >= 25 ? 2 : 1;
  return { bars, connected: true, tone: "normal", aria: `Wi-Fi connected, signal ${bars} of 4` };
}

export type VolumeView = { waves: 0 | 1 | 2 | 3; muted: boolean; percent: number; aria: string };

/** Level 0–1 → speaker waves; muted (or 0) shows the muted glyph. */
export function volumeView(v: Volume): VolumeView {
  const percent = Math.round(Math.max(0, Math.min(1, v.level)) * 100);
  const muted = v.muted || percent === 0;
  const waves = muted ? 0 : percent < 34 ? 1 : percent < 67 ? 2 : 3;
  return { waves, muted, percent, aria: v.muted ? "Volume muted" : `Volume ${percent}%` };
}

export type MediaView = {
  title: string;
  artist: string;
  art: string | null;
  playing: boolean;
  canNext: boolean;
  canPrev: boolean;
  /** The play/pause button's label: what a click does. */
  toggleLabel: "Pause" | "Play";
  /** Full text for the hover tooltip (the visible text is ellipsized). */
  tooltip: string;
};

/** null hides the widget (no DOM node, so the dock's flex gap goes too). */
export function mediaView(m: Media | null, art: string | null = m?.artUrl ?? null): MediaView | null {
  if (!m) return null;
  const title = m.title.trim();
  const artist = m.artist.trim();
  if (!title && !artist) return null;
  const playing = m.status === "playing";
  return {
    title: title || artist,
    artist: title ? artist : "",
    art,
    playing,
    canNext: m.canNext,
    canPrev: m.canPrev,
    toggleLabel: playing ? "Pause" : "Play",
    tooltip: [title, artist].filter(Boolean).join(" · "),
  };
}
