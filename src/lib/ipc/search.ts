// IPC for search / Start, power actions and the hotkey (SPEC #6, #7). Owned by T04. The names and types are the
// contract with src-tauri/src/search.rs, power.rs and hotkey.rs. The pure panel rules (mode toggle, keys,
// selection, merging the late file results, power confirmation) live here too and are unit-tested.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type SearchKind = "app" | "setting" | "file" | "web";
export type SearchResult = { id: string; kind: SearchKind; title: string; subtitle: string | null; iconPath: string | null };
export type FileResults = { query: string; results: SearchResult[] };
export type PowerAction = "lock" | "sleep" | "restart" | "shutdown" | "signout";
export type SearchMode = "local" | "web";

/** Apps and Settings (plus a last "search the web" row) right away; files arrive later through onSearchFiles. */
export function searchQuery(query: string, web: boolean): Promise<SearchResult[]> {
  return invoke<SearchResult[]>("search_query", { query, web });
}

export function searchOpen(id: string): Promise<void> {
  return invoke("search_open", { id });
}

export function searchShow(): Promise<void> {
  return invoke("search_show");
}

export function searchHide(): Promise<void> {
  return invoke("search_hide");
}

/** The dock button: opens the panel, or closes it if it's open. */
export function searchToggle(): Promise<void> {
  return invoke("search_toggle");
}

/** The page painted its first frame after a show (the backend logs the hotkey/click → painted time). */
export function searchPainted(focused: boolean): Promise<void> {
  return invoke("search_painted", { focused });
}

/** Clips the search window to the panel: `height` logical px at the bottom of the window. */
export function searchSetShape(height: number): Promise<void> {
  return invoke("search_set_shape", { height });
}

export function onSearchFiles(cb: (r: FileResults) => void): Promise<UnlistenFn> {
  return listen<FileResults>("search-files", (e) => cb(e.payload));
}

/** The panel was just shown (and focused). */
export function onSearchShown(cb: () => void): Promise<UnlistenFn> {
  return listen("search-shown", () => cb());
}

/** The hotkey was pressed while the panel is open: reset and hide. */
export function onSearchClose(cb: () => void): Promise<UnlistenFn> {
  return listen("search-close", () => cb());
}

/** Restart, Shut down and Sign out are refused by the backend unless `confirmed` (the panel asks first). */
export function powerAction(action: PowerAction, confirmed = false): Promise<void> {
  return invoke("power_action", { action, confirmed });
}

export function powerOpenSettings(): Promise<void> {
  return invoke("power_open_settings");
}

/** The registered shortcut, or null if registration failed. */
export function hotkeyGet(): Promise<string | null> {
  return invoke<string | null>("hotkey_get");
}

// ------------------------------------------------------------------------------------------------------------
// Pure panel rules
// ------------------------------------------------------------------------------------------------------------

export function toggleMode(mode: SearchMode): SearchMode {
  return mode === "local" ? "web" : "local";
}

export type KeyAction = "up" | "down" | "open" | "toggle" | "close" | null;

/** Keyboard-first: Up/Down move, Enter opens, Tab (either direction) toggles Local/Web, Esc closes. */
export function keyAction(key: string): KeyAction {
  switch (key) {
    case "ArrowUp":
      return "up";
    case "ArrowDown":
      return "down";
    case "Enter":
      return "open";
    case "Tab":
      return "toggle";
    case "Escape":
      return "close";
    default:
      return null;
  }
}

/** The next selected row, wrapping around; -1 when there are no rows. */
export function moveSelection(sel: number, delta: number, len: number): number {
  if (len <= 0) return -1;
  if (sel < 0) return delta > 0 ? 0 : len - 1;
  return (((sel + delta) % len) + len) % len;
}

/** Late file results belong to the current input only (a slower, older query must never show). */
export function acceptFiles(currentQuery: string, payload: FileResults): boolean {
  return payload.query === currentQuery.trim() && currentQuery.trim() !== "";
}

/** Display order: apps, Settings, then files, then the web row last. */
export function mergeResults(local: SearchResult[], files: FileResults | null, query: string): SearchResult[] {
  const f = files && acceptFiles(query, files) ? files.results : [];
  return [...local.filter((r) => r.kind !== "web"), ...f, ...local.filter((r) => r.kind === "web")];
}

export const POWER: { action: PowerAction; label: string }[] = [
  { action: "lock", label: "Lock" },
  { action: "sleep", label: "Sleep" },
  { action: "restart", label: "Restart" },
  { action: "shutdown", label: "Shut down" },
  { action: "signout", label: "Sign out" },
];

export function needsConfirmation(action: PowerAction): boolean {
  return action === "restart" || action === "shutdown" || action === "signout";
}

export type PowerStep = { run: boolean; confirm: PowerAction | null; close: boolean };

/** What a power button press does: show the confirmation bar first (Restart, Shut down, Sign out), or run it.
 *  Whenever it runs, the panel closes first, so nothing is left open and focused (after waking from Lock or
 *  Sleep, Enter or Space must not fire it again). */
export function powerPress(action: PowerAction, confirmed = false): PowerStep {
  if (needsConfirmation(action) && !confirmed) return { run: false, confirm: action, close: false };
  return { run: true, confirm: null, close: true };
}

/** Which query and mode the shown results belong to (null = none yet). */
export type ResultsFor = { query: string; mode: SearchMode } | null;

export function resultsAreCurrent(resultsFor: ResultsFor, query: string, mode: SearchMode): boolean {
  return resultsFor !== null && resultsFor.query === query.trim() && resultsFor.mode === mode;
}

export type EnterAction = { kind: "open"; id: string } | { kind: "wait" } | { kind: "none" };

/** Enter: open the selected row only if the rows belong to the current input and mode. If they're stale (a
 *  keystroke or Tab hasn't come back yet): in web mode, run the Google search for the current text right away;
 *  in local mode, wait for the current results. */
export function enterAction(query: string, mode: SearchMode, resultsFor: ResultsFor, results: SearchResult[], sel: number): EnterAction {
  if (!resultsAreCurrent(resultsFor, query, mode)) {
    if (mode === "web") return query.trim() ? { kind: "open", id: `web:${query.trim()}` } : { kind: "none" };
    return { kind: "wait" };
  }
  const r = results[sel];
  return r ? { kind: "open", id: r.id } : { kind: "none" };
}

export function confirmText(action: PowerAction): string {
  return { restart: "Restart now?", shutdown: "Shut down now?", signout: "Sign out now?", lock: "", sleep: "" }[action];
}
