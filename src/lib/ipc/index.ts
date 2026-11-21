// The IPC core (T02): the only place that talks to the Rust backend, with one feature file per task beside it
// (apps.ts T03, widgets.ts T05, system.ts T06, search.ts T04). Components import from "$lib/ipc" (this file)
// or "$lib/ipc/<feature>". Feature files call `invoke` with their module's command prefix (see lib.rs).
// M3 (T23): glance.ts (the `glance` event, `glance_*`, `google_*` and `card_*` commands; T24) and usage.ts (the
// `ai-usage` event and `ai_usage_get`; T25). Their types are frozen by T23 (tasks/handoff/T23.md).
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { Anchor, DockRects, DockShapes, Mode, Orientation, Pin } from "../dockState";

export type { Anchor, DockRects, DockShapes, Orientation } from "../dockState";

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

// --- M2 (T14): placement -------------------------------------------------------------------------------------------

/** The eight spots (SPEC-M2 #2). The side ones carry the vertical dock. */
export type Spot = "bottom-left" | "bottom-middle" | "bottom-right" | "top-left" | "top-middle" | "top-right" | "left-middle" | "right-middle";

/** The `dock-placement` event (T14 contract, tasks/handoff/T14.md). Window-relative values are logical px.
 *  - `layout`: the first layout or a display change (a jump). `start`: a glide begins (`orientation`, `spot`, `monitor`
 *    are the destination; `anchor` is the destination's). `move`: a frame whose window-relative capsules changed:
 *    draw exactly `shapes`. `end`: landed; lay out at `anchor` from now on.
 *  - A horizontal <-> vertical glide grows the window to the union box at its start and shrinks it to the destination's
 *    box on landing, along the edges the capsules aren't anchored to; pin the CSS with `pin` / `boxWidth` / `boxHeight`.
 *  - `contentOpacity`: on a monitor crossing the content fades out around the DPI switch (glass stays).
 *  - Apply only a `seq` newer than the last one applied (`SeqGate`). */
export type PlacementEvent = {
  seq: number;
  phase: "layout" | "start" | "move" | "end";
  monitor: string;
  spot: Spot;
  orientation: Orientation;
  progress: number;
  ms: number;
  cross: boolean;
  contentOpacity: number;
  shapes: DockRects;
  anchor: Anchor;
  /** The window edges to pin the capsules' CSS to now (`pinnedStyle`): the start spot's for the grow at a box change,
   *  the destination's for the shrink on landing. */
  pin: Pin;
  /** The window's current size (logical px): its orientation's box at rest, the union box during a box change. */
  boxWidth: number;
  boxHeight: number;
  maxWidth: number;
};

/** Sizes and places the dock window once (a fixed logical box, M1's place: the primary monitor's bottom middle,
 *  `offset` above its work area; `margin` is kept to the monitor's sides; logical px). Resolves to the first `layout`
 *  placement: the anchor to lay the capsules out at and the widest horizontal capsule (`maxWidth`). */
export function layoutDock(height: number, offset: number, margin: number): Promise<PlacementEvent> {
  return invoke<PlacementEvent>("layout_dock", { height, offset, margin });
}

/** Reports the capsules' sizes for an orientation (logical px). At rest in that orientation the backend lays them out at
 *  the anchor (`layoutCapsules`, the same rule) and clips the window to them; during a glide they are the destination's
 *  sizes. Send the vertical sizes when a glide to a side spot starts. */
export function setDockShapes(orientation: Orientation, shapes: DockShapes): Promise<void> {
  return invoke("set_dock_shapes", { orientation, shapes });
}

/** Subscribe to `dock-placement` (see `PlacementEvent`). */
export function onPlacement(cb: (ev: PlacementEvent) => void): Promise<UnlistenFn> {
  return listen<PlacementEvent>("dock-placement", (e) => cb(e.payload));
}

/** The last layout / start / end placement event, or null before `layoutDock`. */
export function getDockLayout(): Promise<PlacementEvent | null> {
  return invoke<PlacementEvent | null>("get_dock_layout");
}

/** Moves the dock to `spot` on `monitor` (a monitor id from a placement event). It glides; follow `onPlacement`. */
export function dockPlace(monitor: string, spot: Spot): Promise<void> {
  return invoke("dock_place", { monitor, spot });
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

export type { CardAnchor, CardKind, Glance, NextEvent, TaskView } from "./glance";
export type { AiUsage, UsageApp } from "./usage";
