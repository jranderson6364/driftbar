// IPC for pinned apps and open windows (SPEC #4, #5). Owned by T03. The names and types are the contract
// with src-tauri/src/apps.rs and window_list.rs. The pure dock rules (merge, click, indicator, reorder) live
// here too, beside the types they work on, so they're unit-tested without Tauri (apps.test.ts).
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

/** `exe`: the target exe when known (used by the backend to match windows that set no AUMID). */
export type AppEntry = { id: string; name: string; launch: string; iconPath: string | null; exe?: string | null };
export type WindowItem = { hwnd: number; title: string; isForeground: boolean; isMinimized: boolean };
/** One open app. `windows` are most recent first; `appId` is the pin's id when the app is pinned. */
export type AppWindows = { appId: string; name: string; iconPath: string | null; pinned: boolean; windows: WindowItem[] };

/** The app index (Start menu and Store apps). */
export function appsList(): Promise<AppEntry[]> {
  return invoke<AppEntry[]>("apps_list");
}

/** The pins, in order. */
export function appsPins(): Promise<AppEntry[]> {
  return invoke<AppEntry[]>("apps_pins");
}

/** Saves a new pin order or set (ids of pins, Start menu apps or open apps). */
export function appsSetPins(ids: string[]): Promise<void> {
  return invoke("apps_set_pins", { ids });
}

export function appsLaunch(id: string): Promise<void> {
  return invoke("apps_launch", { id });
}

/** The right-click menu for an app (its windows, pin/unpin, new window, quit). Resolves when it closes. */
export function appsMenu(appId: string): Promise<void> {
  return invoke("apps_menu", { appId });
}

const iconCache = new Map<string, Promise<string | null>>();

/** A blob: URL for a cached icon PNG (no asset protocol, so the bytes come over IPC). Null if unreadable. */
export function iconUrl(path: string): Promise<string | null> {
  let url = iconCache.get(path);
  if (!url) {
    url = invoke<ArrayBuffer>("apps_icon", { path }).then(
      (bytes) => URL.createObjectURL(new Blob([bytes], { type: "image/png" })),
      () => null,
    );
    iconCache.set(path, url);
  }
  return url;
}

/** Pins or the index changed: re-read them. */
export function onAppsChanged(cb: () => void): Promise<UnlistenFn> {
  return listen("apps-changed", () => cb());
}

/** Open windows that pass the Alt+Tab rules, grouped by app. */
export function windowListGet(): Promise<AppWindows[]> {
  return invoke<AppWindows[]>("window_list_get");
}

export function windowListFocus(hwnd: number): Promise<void> {
  return invoke("window_list_focus", { hwnd });
}

export function windowListMinimize(hwnd: number): Promise<void> {
  return invoke("window_list_minimize", { hwnd });
}

/** One app's windows, most recent first. */
export function windowListWindows(appId: string): Promise<WindowItem[]> {
  return invoke<WindowItem[]>("window_list_windows", { appId });
}

export function onWindowListChanged(cb: (apps: AppWindows[]) => void): Promise<UnlistenFn> {
  return listen<AppWindows[]>("window-list-changed", (e) => cb(e.payload));
}

// ---------------------------------------------------------------------------------------------------------
// Pure dock rules (SPEC #4, #5; DECISIONS #6)
// ---------------------------------------------------------------------------------------------------------

/** One icon in the dock. `group` is null when the app has no open window. */
export type DockItem = { id: string; name: string; iconPath: string | null; pinned: boolean; group: AppWindows | null };

/** Pins first, in pin order (with their open windows, if any); then every other open app, in the backend's
 *  order (the order they first appeared), one icon per app. The divider goes between the two when both exist. */
export function dockItems(pins: AppEntry[], groups: AppWindows[]): { pinned: DockItem[]; running: DockItem[] } {
  const byId = new Map(groups.map((g) => [g.appId, g]));
  const pinIds = new Set(pins.map((p) => p.id));
  const pinned = pins.map((p) => {
    const group = byId.get(p.id) ?? null;
    return { id: p.id, name: p.name, iconPath: p.iconPath ?? group?.iconPath ?? null, pinned: true, group: group && group.windows.length > 0 ? group : null };
  });
  const running = groups
    .filter((g) => !pinIds.has(g.appId) && g.windows.length > 0)
    .map((g) => ({ id: g.appId, name: g.name, iconPath: g.iconPath, pinned: false, group: g }));
  return { pinned, running };
}

export type ClickAction = { kind: "launch" } | { kind: "focus"; hwnd: number } | { kind: "minimize"; hwnd: number };

/** Click: launch if nothing is open; minimize the app's window if it's the one in front; else bring its most
 *  recent window to the front (restoring it if minimized). */
export function clickAction(group: AppWindows | null): ClickAction {
  const windows = group?.windows ?? [];
  if (windows.length === 0) return { kind: "launch" };
  const front = windows.find((w) => w.isForeground && !w.isMinimized);
  if (front) return { kind: "minimize", hwnd: front.hwnd };
  return { kind: "focus", hwnd: windows[0].hwnd };
}

/** STYLE "Running indicator": nothing when closed, a dot when open, a bar when it's the app in front. */
export function indicator(group: AppWindows | null): "none" | "dot" | "bar" {
  const windows = group?.windows ?? [];
  if (windows.length === 0) return "none";
  return windows.some((w) => w.isForeground && !w.isMinimized) ? "bar" : "dot";
}

/** Hover text: the app's name, then its windows by title (one per line) when there's more than the name. */
export function tooltipText(item: DockItem): string {
  const titles = (item.group?.windows ?? []).map((w) => w.title.trim()).filter((t) => t.length > 0);
  if (titles.length === 0) return item.name;
  if (titles.length === 1 && titles[0] === item.name) return item.name;
  return [item.name, ...titles.map((t) => `• ${t}`)].join("\n");
}

/** Moves the item at `from` to `to` (both clamped), returning a new array. */
export function movePin<T>(items: readonly T[], from: number, to: number): T[] {
  const out = items.slice();
  if (from < 0 || from >= out.length) return out;
  const [moved] = out.splice(from, 1);
  out.splice(Math.max(0, Math.min(to, out.length)), 0, moved);
  return out;
}

/** Where the dragged pin (index `from`) lands for pointer x: the number of other pins whose center is left of x.
 *  `centers` are the pins' centers measured when the drag started. */
export function dropIndex(x: number, centers: readonly number[], from: number): number {
  return centers.filter((c, i) => i !== from && c < x).length;
}

/** What ending a pin press does. A release after a real drag swallows the click that follows and saves a
 *  changed order. A cancel (pointer capture lost, touch cancelled) gets no click afterwards, so it swallows
 *  nothing, saves nothing and puts the order back. A press that never moved past the threshold is a click. */
export function dragEnd(how: "up" | "cancel", active: boolean, moved: boolean): { swallowClick: boolean; save: boolean; restore: boolean } {
  if (how === "cancel") return { swallowClick: false, save: false, restore: active && moved };
  return { swallowClick: active, save: active && moved, restore: false };
}

/** A press becomes a drag once the pointer moves this far (px), so a click never reorders. */
export const DRAG_THRESHOLD_PX = 4;
