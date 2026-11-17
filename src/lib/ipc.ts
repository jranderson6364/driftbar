// The only module that talks to the Rust backend (SPEC: Architecture). Components import from here.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { Mode } from "./dockState";

export type AppInfo = { name: string; version: string };

export function appInfo(): Promise<AppInfo> {
  return invoke<AppInfo>("app_info");
}

/** Full or pill, as decided by the foreground window (SPEC #2). */
export function getDockMode(): Promise<Mode> {
  return invoke<Mode>("get_dock_mode");
}

export function onDockMode(cb: (mode: Mode) => void): Promise<UnlistenFn> {
  return listen<Mode>("dock-mode", (e) => cb(e.payload));
}

/** Sizes the dock window (logical px) and places it bottom center, `offset` above the work area's bottom. */
export function layoutDock(width: number, height: number, offset: number): Promise<void> {
  return invoke("layout_dock", { width, height, offset });
}

/** Clips the dock window to a bottom-centered capsule of this size (logical px). */
export function setDockShape(width: number, height: number): Promise<void> {
  return invoke("set_dock_shape", { width, height });
}

/** Shows the dock window without taking focus; call after the first frame has painted. */
export function dockReady(): Promise<void> {
  return invoke("dock_ready");
}

export function windowReady(label: string): Promise<void> {
  return invoke("window_ready", { label });
}

/** Opens the dock's right-click menu ("Quit and restore taskbar"). */
export function showDockMenu(): Promise<void> {
  return invoke("show_dock_menu");
}
