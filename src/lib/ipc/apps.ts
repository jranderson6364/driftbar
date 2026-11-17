// IPC for pinned apps and open windows (SPEC #4, #5). Owned by T03. Stub from T02: the names and types are
// the contract with src-tauri/src/apps.rs and window_list.rs; fill in or extend (same command prefixes).
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type AppEntry = { id: string; name: string; launch: string; iconPath: string | null };
export type WindowItem = { hwnd: number; title: string; isForeground: boolean; isMinimized: boolean };
export type AppWindows = { appId: string; name: string; iconPath: string | null; pinned: boolean; windows: WindowItem[] };

/** The app index (Start menu and Store apps). */
export function appsList(): Promise<AppEntry[]> {
  return invoke<AppEntry[]>("apps_list");
}

/** The pins, in order. */
export function appsPins(): Promise<AppEntry[]> {
  return invoke<AppEntry[]>("apps_pins");
}

export function appsSetPins(ids: string[]): Promise<void> {
  return invoke("apps_set_pins", { ids });
}

export function appsLaunch(id: string): Promise<void> {
  return invoke("apps_launch", { id });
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

export function onWindowListChanged(cb: (apps: AppWindows[]) => void): Promise<UnlistenFn> {
  return listen<AppWindows[]>("window-list-changed", (e) => cb(e.payload));
}
