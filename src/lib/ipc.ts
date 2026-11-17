// The only module that talks to the Rust backend (SPEC: Architecture). Components import from here.
import { invoke } from "@tauri-apps/api/core";

export type AppInfo = { name: string; version: string };

export function appInfo(): Promise<AppInfo> {
  return invoke<AppInfo>("app_info");
}
