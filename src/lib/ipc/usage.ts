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

// --- T25: the badge and tooltip view (STYLE "Glances", usage B). Pure, so the dock tests cover every state. ---------

/** Which usage a pin carries, by its config identity (the Store package family before `_`), never by window title or
 *  name: the Codex app's pin is named "ChatGPT". `Claude_pzs8sxrjxfjjc!Claude` → claude,
 *  `OpenAI.Codex_2p2nqsd0c76g0!App` → codex. */
export function usageAppFor(pinId: string): UsageApp | null {
  const family = pinId.split("!")[0].split("_")[0].toLowerCase();
  if (family === "claude") return "claude";
  if (family === "openai.codex") return "codex";
  return null;
}

/** The donut: `pct` 0-100 left (rounded; 0 draws only the empty track), `low` at ≤ 20% left (`--usage-low`). */
export type UsageBadgeView = { pct: number; low: boolean };

/** What the icon shows: the badge (null = no chip) and the tooltip's second line. `now` is unix ms, read when the
 *  tooltip can show (pointerenter) or when a new state arrives, so "resets in" and "ago" are current. The backend's
 *  `resetSince` / `stale` flags hold as of its last poll; a reset or the 5-minute mark passed since then counts too. */
export function usageView(u: AiUsage | undefined, now: number): { badge: UsageBadgeView | null; line: string } {
  if (!u || u.state !== "ok" || u.leftPct === undefined || !Number.isFinite(u.leftPct)) return { badge: null, line: "Usage unavailable" };
  const resetsAt = u.resetsAt ? Date.parse(u.resetsAt) : NaN;
  const seenAt = u.seenAt ? Date.parse(u.seenAt) : NaN;
  const resetSince = u.resetSince === true || resetsAt <= now;
  const stale = u.stale === true || now - seenAt > STALE_MS;
  const left = resetSince ? 100 : Math.min(100, Math.max(0, u.leftPct));
  const badge = { pct: Math.round(left), low: left <= 20 };
  if (resetSince) return { badge, line: "About 100% left · reset since last seen" };
  if (stale) return { badge, line: `About ${badge.pct}% left · last seen ${Number.isFinite(seenAt) ? ago(now - seenAt) : "a while ago"}` };
  const until = Number.isFinite(resetsAt) ? ` · resets in ${inTime(resetsAt - now)}` : "";
  return { badge, line: `About ${badge.pct}% left${until}` };
}

const STALE_MS = 5 * 60 * 1000;
const MIN = 60 * 1000;
const HOUR = 60 * MIN;

/** "25 min" under an hour, then whole hours ("2 h"). */
function inTime(ms: number): string {
  if (ms < HOUR) return `${Math.max(1, Math.round(ms / MIN))} min`;
  return `${Math.round(ms / HOUR)} h`;
}

/** "12 min ago", "4 h ago", then "2 d ago" from 48 h. */
function ago(ms: number): string {
  if (ms < HOUR) return `${Math.max(1, Math.floor(ms / MIN))} min ago`;
  if (ms < 48 * HOUR) return `${Math.floor(ms / HOUR)} h ago`;
  return `${Math.floor(ms / (24 * HOUR))} d ago`;
}
