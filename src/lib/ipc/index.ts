// The IPC core (T02): the only place that talks to the Rust backend, with one feature file per task beside it
// (apps.ts T03, widgets.ts T05, system.ts T06, search.ts T04). Components import from "$lib/ipc" (this file)
// or "$lib/ipc/<feature>". Feature files call `invoke` with their module's command prefix (see lib.rs).
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { Mode } from "../dockState";

/** What the backend can report: T06 adds "hidden" (a fullscreen app in front: nothing is drawn). */
export type BackendMode = Mode | "hidden";

export type AppInfo = { name: string; version: string };

export function appInfo(): Promise<AppInfo> {
  return invoke<AppInfo>("app_info");
}

/** A backend mode plus its sequence number (grows with every change). Apply only a seq newer than the last one
 *  applied (`ModeSync` in dockState.ts): events can reorder, and the snapshot may be older than an event. */
export type DockSnapshot = { mode: BackendMode; seq: number };

/** Full, pill (or, from T06, hidden), as decided by the foreground window (SPEC #2, #3). */
export function getDockMode(): Promise<DockSnapshot> {
  return invoke<DockSnapshot>("get_dock_mode");
}

/** Subscribe BEFORE reading `getDockMode`, so no change is lost in between (T07). */
export function onDockMode(cb: (snap: DockSnapshot) => void): Promise<UnlistenFn> {
  return listen<DockSnapshot>("dock-mode", (e) => cb(e.payload));
}

/** Reports the end of the dock page's startup sequence, ok (`error` null) or failed. Without an ok report within the
 *  backend's deadline (5 s), or after an error, the backend restores the Windows taskbar (T07, DECISIONS #26). */
export function dockStartup(error: string | null): Promise<void> {
  return invoke("dock_startup", { error });
}

/** Sizes the dock window once to the max dock width (work area minus `margin` per side), `height` tall,
 *  bottom center, `offset` above the work area's bottom (logical px). Resolves to the window's width. */
export function layoutDock(height: number, offset: number, margin: number): Promise<number> {
  return invoke<number>("layout_dock", { height, offset, margin });
}

/** Clips the dock window to a bottom-centered capsule of this size (logical px). */
export function setDockShape(width: number, height: number): Promise<void> {
  return invoke("set_dock_shape", { width, height });
}

/** Shows the dock window without taking focus; call after the first frame has painted. */
export function dockReady(): Promise<void> {
  return invoke("dock_ready");
}

export type Glass = "backdrop" | "acrylic" | "blur" | "none";

/** The glass the dock is drawn with. "none" = CSS only: set data-glass="css" for the readable no-blur tint. */
export function getGlass(): Promise<Glass> {
  return invoke<Glass>("get_glass");
}

/** The `data-glass` value for <html>: "css" when there's no native glass behind the webview, else "native". */
export function glassAttr(glass: Glass): "css" | "native" {
  return glass === "none" ? "css" : "native";
}

/** Hides the dock window (the "hidden" mode). `dockReady` shows it again. */
export function dockHide(): Promise<void> {
  return invoke("dock_hide");
}

export function windowReady(label: string): Promise<void> {
  return invoke("window_ready", { label });
}

/** Opens the dock's right-click menu ("Quit and restore taskbar"). */
export function showDockMenu(): Promise<void> {
  return invoke("show_dock_menu");
}
