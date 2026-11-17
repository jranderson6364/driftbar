// IPC for start at sign-in and the daily run log (SPEC #12). Owned by T06. Stub from T02: the names are the
// contract with src-tauri/src/autostart.rs and runlog.rs; fill in or extend (same command prefixes).
// The fullscreen "hidden" mode needs nothing here: it arrives as the "dock-mode" event (see ipc/index.ts).
import { invoke } from "@tauri-apps/api/core";

export function autostartGet(): Promise<boolean> {
  return invoke<boolean>("autostart_get");
}

export function autostartSet(enabled: boolean): Promise<void> {
  return invoke("autostart_set", { enabled });
}

/** Consecutive running days with no quit-restore (the 14-day metric). */
export function runlogStreak(): Promise<number> {
  return invoke<number>("runlog_streak");
}
