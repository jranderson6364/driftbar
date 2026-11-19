// T17/T18: drag the dock (SPEC-M2 #7, DECISIONS #39). The page only starts the drag; the backend (`drag.rs`) moves the
// dock with the pointer and snaps it to spots like a magnet, watches the buttons and Esc (the dock never takes focus),
// drops or cancels, and sends `dock-drag` at the end.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type DockDragEvent = { phase: "end"; dropped: boolean };

/** Starts dragging the dock (a press on its background or clock moved past the threshold). Ignored while one runs. */
export function dockDragStart(): Promise<void> {
  return invoke("dock_drag_start");
}

/** Subscribe to `dock-drag`: the drag ended, `dropped` (settled at a spot, fixed there) or cancelled (Esc, right button: back home). */
export function onDockDrag(cb: (ev: DockDragEvent) => void): Promise<UnlistenFn> {
  return listen<DockDragEvent>("dock-drag", (e) => cb(e.payload));
}
