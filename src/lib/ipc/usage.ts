// AI usage IPC (SPEC-M3 #6, 5-hour window only, DECISIONS #42): types and wrappers frozen by T23; T25 owns this file
// in wave 2 (implementations only). Mirrors src-tauri/src/ai_usage.rs; usage.test.ts checks the JSON.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type UsageApp = "claude" | "codex";

/** The `ai-usage` event, one per app (sent to the dock window). With `state: "unavailable"` every optional field is
 *  absent and the badge is hidden. With "ok": `leftPct` 0-100 left of the 5-hour limit; `resetsAt` / `seenAt` RFC 3339;
 *  `stale` = `seenAt` over 5 minutes old; `resetSince` = the window reset after `seenAt` (shows about 100%). */
export type AiUsage = {
  app: UsageApp;
  state: "ok" | "unavailable";
  leftPct?: number;
  resetsAt?: string;
  seenAt?: string;
  stale?: boolean;
  resetSince?: boolean;
};

export const AI_USAGE_EVENT = "ai-usage";

/** Subscribe before reading `aiUsageGet`. */
export function onAiUsage(cb: (u: AiUsage) => void): Promise<UnlistenFn> {
  return listen<AiUsage>(AI_USAGE_EVENT, (e) => cb(e.payload));
}

/** The last state of both apps. */
export function aiUsageGet(): Promise<AiUsage[]> {
  return invoke<AiUsage[]>("ai_usage_get");
}
