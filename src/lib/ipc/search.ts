// IPC for search / Start, power actions and the hotkey (SPEC #6, #7). Owned by T04. Stub from T02: the names
// and types are the contract with src-tauri/src/search.rs, power.rs and hotkey.rs; fill in or extend.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type SearchKind = "app" | "setting" | "file" | "web";
export type SearchResult = { id: string; kind: SearchKind; title: string; subtitle: string | null; iconPath: string | null };
export type FileResults = { query: string; results: SearchResult[] };
export type PowerAction = "lock" | "sleep" | "restart" | "shutdown" | "signout";

/** Apps and Settings right away; files arrive later through onSearchFiles. */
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

export function onSearchFiles(cb: (r: FileResults) => void): Promise<UnlistenFn> {
  return listen<FileResults>("search-files", (e) => cb(e.payload));
}

export function powerAction(action: PowerAction): Promise<void> {
  return invoke("power_action", { action });
}

export function powerOpenSettings(): Promise<void> {
  return invoke("power_open_settings");
}

/** The registered shortcut, or null if registration failed. */
export function hotkeyGet(): Promise<string | null> {
  return invoke<string | null>("hotkey_get");
}
