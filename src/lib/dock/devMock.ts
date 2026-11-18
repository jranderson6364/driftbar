// Dev only (T16): a fake backend so `npm run dev` in a plain browser can show the dock without Tauri, for example
// http://127.0.0.1:1420/?orientation=vertical&spot=right-middle&mode=full. +page.svelte calls this only behind
// `import.meta.env.DEV`, so release builds drop it. Sample data only; nothing is sent anywhere.
import { mockIPC } from "@tauri-apps/api/mocks";
import { pinOf, type Anchor, type Orientation } from "$lib/dockState";
import type { PlacementEvent, Spot } from "$lib/ipc";

const PINS = ["Browser", "Files", "Code", "Assistant", "Music", "Terminal"].map((name) => ({ id: name.toLowerCase(), name, launch: "", iconPath: null }));
const win = (hwnd: number, title: string, isForeground = false) => ({ hwnd, title, isForeground, isMinimized: false });
const GROUPS = [
  { appId: "browser", name: "Browser", iconPath: null, pinned: true, windows: [win(1, "Driftbar - Browser", true)] },
  { appId: "code", name: "Code", iconPath: null, pinned: true, windows: [win(2, "+page.svelte - Code")] },
  { appId: "terminal", name: "Terminal", iconPath: null, pinned: true, windows: [win(3, "Terminal")] },
  { appId: "notes", name: "Notes", iconPath: null, pinned: false, windows: [win(4, "Notes")] },
  { appId: "mail", name: "Mail", iconPath: null, pinned: false, windows: [win(5, "Inbox - Mail")] },
];
const MEDIA = { title: "Slow Orbit", artist: "Example Artist", artId: 1, artUrl: null, status: "playing", canNext: true, canPrev: true };
const STATUS = { wifi: { connected: true, signal: 80 }, volume: { level: 40, muted: false }, battery: { percent: 82, charging: false } };

export function installDevMock(q: URLSearchParams): void {
  // `&extra=N` opens N more apps (the vertical column then scrolls).
  const extra = Array.from({ length: Number(q.get("extra")) || 0 }, (_, i) => ({ appId: `app${i}`, name: `App ${i + 1}`, iconPath: null, pinned: false, windows: [win(10 + i, `App ${i + 1}`)] }));
  const orientation: Orientation = q.get("orientation") === "vertical" ? "vertical" : "horizontal";
  const spot = (q.get("spot") as Spot | null) ?? (orientation === "vertical" ? "right-middle" : "bottom-middle");
  const mode = q.get("mode") === "pill" ? "pill" : "full";
  const w = window.innerWidth;
  const h = window.innerHeight;
  const anchor: Anchor =
    orientation === "horizontal"
      ? { x: w / 2, y: h - 12, h: "center", v: "end" }
      : spot === "left-middle"
        ? { x: 12, y: h / 2 + 92.5, h: "start", v: "center" }
        : { x: w - 12, y: h / 2 + 92.5, h: "end", v: "center" };
  const layout: PlacementEvent = {
    seq: 1,
    phase: "layout",
    monitor: "dev",
    spot,
    orientation,
    progress: 1,
    ms: 0,
    cross: false,
    contentOpacity: 1,
    shapes: { main: { x: 0, y: 0, w: 0, h: 0 }, island: null },
    anchor,
    pin: pinOf(anchor),
    boxWidth: w,
    boxHeight: h,
    maxWidth: w - 24,
  };
  // A wallpaper stand-in, so the CSS glass reads as it does over a desktop.
  document.body.style.background = "radial-gradient(40% 60% at 20% 30%, #6a2fd1, transparent 70%), radial-gradient(38% 62% at 90% 30%, #0f6c8f, transparent 70%), radial-gradient(50% 60% at 55% 95%, #b83a6b, transparent 70%), #0b0d18";
  mockIPC(
    (cmd) => {
      switch (cmd) {
        case "get_glass":
          return "none";
        case "layout_dock":
        case "get_dock_layout":
          return layout;
        case "get_dock_mode":
          return { mode, seq: 0 };
        case "apps_pins":
          return PINS;
        case "window_list_get":
          return [...GROUPS, ...extra];
        case "status_get":
          return STATUS;
        case "media_get":
          return MEDIA;
        case "hotkey_get":
          return "Alt+Space";
        case "apps_icon":
          throw new Error("no icons in the dev mock");
        default:
          return null;
      }
    },
    { shouldMockEvents: true },
  );
}
