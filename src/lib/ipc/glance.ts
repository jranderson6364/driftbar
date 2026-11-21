// The glances' IPC (SPEC-M3 #1 to #5): types and wrappers frozen by T23; T24 owns this file in wave 2
// (implementations only). Mirrors src-tauri/src/glance.rs, google.rs and card.rs; glance.test.ts checks the JSON.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

/** One timed event. `start` / `end`: RFC 3339 with the local offset ("2026-11-20T09:00:00-08:00"). */
export type NextEvent = { id: string; title: string; start: string; end: string; calendar: string; htmlLink: string };

/** One open task. `due`: local ISO without offset ("2026-11-20T17:00:00") or null (no due date). `importance` 1-5,
 *  `estimateMin` minutes, `formatOk` false = the notes' `driftbar:` line didn't parse (show "format?"). */
export type TaskView = { id: string; title: string; due: string | null; importance: number; estimateMin: number; formatOk: boolean; list: string };

/** The `glance` event (sent to the dock and card windows).
 *  - `connected`: "no" = show "Connect Google"; "offline" = 15 min of network errors, the last good data stays.
 *  - `event`: the next or current timed event within 7 days, or null ("No events").
 *  - `upcoming`: the event card's list, ≤ 3, starting with `event` itself (empty when `event` is null).
 *  - `task`: the active task, or null ("No tasks"). `runnersUp`: the next ≤ 3 by score, excluding `task`.
 *  - `pick`: "chosen" when Jason picked `task` in the card, else "auto". */
export type Glance = {
  connected: "yes" | "no" | "offline";
  event: NextEvent | null;
  upcoming: NextEvent[];
  task: TaskView | null;
  runnersUp: TaskView[];
  pick: "auto" | "chosen";
};

export const GLANCE_EVENT = "glance";

/** Subscribe before reading `glanceGet`, so no change is lost in between. */
export function onGlance(cb: (g: Glance) => void): Promise<UnlistenFn> {
  return listen<Glance>(GLANCE_EVENT, (e) => cb(e.payload));
}

/** The last glance state. */
export function glanceGet(): Promise<Glance> {
  return invoke<Glance>("glance_get");
}

/** Make `taskId` the active task (saved in config until it's completed, deleted or Back to auto). */
export function glanceChooseTask(taskId: string): Promise<void> {
  return invoke("glance_choose_task", { taskId });
}

/** Clear the override ("Back to auto"). */
export function glanceBackToAuto(): Promise<void> {
  return invoke("glance_back_to_auto");
}

/** Refresh calendar and tasks now (sent when a card opens). */
export function glanceRefresh(): Promise<void> {
  return invoke("glance_refresh");
}

/** Start the Google sign-in (opens the browser); the result arrives as a `glance` event. */
export function googleConnect(): Promise<void> {
  return invoke("google_connect");
}

/** Remove and revoke the stored Google token. */
export function googleDisconnect(): Promise<void> {
  return invoke("google_disconnect");
}

export type CardKind = "event" | "task";

/** The hovered line or tile in the dock window's logical px (its `getBoundingClientRect()`). */
export type CardAnchor = { x: number; y: number; w: number; h: number };

/** Show the `kind` card beside the dock, next to `anchor`. */
export function cardShow(kind: CardKind, anchor: CardAnchor): Promise<void> {
  return invoke("card_show", { kind, anchor });
}

export function cardHide(): Promise<void> {
  return invoke("card_hide");
}
