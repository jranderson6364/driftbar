// T23: the frozen ai-usage JSON, the same literals as src-tauri/src/ai_usage.rs's serde test. Change both together.
import { describe, expect, it, vi } from "vitest";

const invoke = vi.fn((..._args: unknown[]) => Promise.resolve([]));
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));

import { aiUsageGet, type AiUsage } from "./usage";

const ok: AiUsage = { app: "codex", state: "ok", leftPct: 81.0, resetsAt: "2026-11-19T21:46:00-08:00", seenAt: "2026-11-19T17:01:00-08:00", stale: true, resetSince: false };
const unavailable: AiUsage = { app: "claude", state: "unavailable" };

describe("ai-usage IPC (T23 freeze)", () => {
  it("has the Rust field names; unavailable carries only app and state", () => {
    expect(Object.keys(ok).sort()).toEqual(["app", "leftPct", "resetSince", "resetsAt", "seenAt", "stale", "state"]);
    expect(Object.keys(unavailable).sort()).toEqual(["app", "state"]);
  });

  it("calls ai_usage_get", async () => {
    await aiUsageGet();
    expect(invoke).toHaveBeenCalledWith("ai_usage_get");
  });
});

// T25: the badge and tooltip view. Invented values.
import { usageAppFor, usageView } from "./usage";

const NOW = Date.parse("2030-01-01T10:00:00Z");
const iso = (ms: number) => new Date(ms).toISOString();
const MIN = 60_000;
const fresh = (leftPct: number, resetsInMin = 120): AiUsage => ({ app: "claude", state: "ok", leftPct, resetsAt: iso(NOW + resetsInMin * MIN), seenAt: iso(NOW - MIN), stale: false, resetSince: false });

describe("usage badge and tooltip (T25)", () => {
  it("draws the share left; low at 20% or less; only the track at 0", () => {
    expect(usageView(fresh(80), NOW)).toEqual({ badge: { pct: 80, low: false }, line: "About 80% left · resets in 2 h" });
    expect(usageView(fresh(35, 25), NOW)).toEqual({ badge: { pct: 35, low: false }, line: "About 35% left · resets in 25 min" });
    expect(usageView(fresh(15), NOW)).toEqual({ badge: { pct: 15, low: true }, line: "About 15% left · resets in 2 h" });
    expect(usageView(fresh(20), NOW).badge).toEqual({ pct: 20, low: true });
    expect(usageView(fresh(0), NOW)).toEqual({ badge: { pct: 0, low: true }, line: "About 0% left · resets in 2 h" });
    expect(usageView(fresh(60.4), NOW).badge).toEqual({ pct: 60, low: false });
  });

  it("hides the chip when unavailable", () => {
    expect(usageView({ app: "codex", state: "unavailable" }, NOW)).toEqual({ badge: null, line: "Usage unavailable" });
    expect(usageView(undefined, NOW)).toEqual({ badge: null, line: "Usage unavailable" });
  });

  it("a window that reset since shows about 100%", () => {
    const u: AiUsage = { ...fresh(81), leftPct: 100, resetSince: true, stale: true, seenAt: iso(NOW - 6 * 60 * MIN) };
    expect(usageView(u, NOW)).toEqual({ badge: { pct: 100, low: false }, line: "About 100% left · reset since last seen" });
    // A reset that passed after the backend's last poll counts too.
    expect(usageView(fresh(10, 2), NOW + 3 * MIN)).toEqual({ badge: { pct: 100, low: false }, line: "About 100% left · reset since last seen" });
  });

  it("stale keeps the number and says when it was last seen", () => {
    const u: AiUsage = { ...fresh(81, 240), stale: true, seenAt: iso(NOW - 4 * 60 * MIN - 5 * MIN) };
    expect(usageView(u, NOW)).toEqual({ badge: { pct: 81, low: false }, line: "About 81% left · last seen 4 h ago" });
    expect(usageView({ ...u, seenAt: iso(NOW - 12 * MIN) }, NOW).line).toBe("About 81% left · last seen 12 min ago");
    expect(usageView({ ...u, seenAt: iso(NOW - 50 * 60 * MIN) }, NOW).line).toBe("About 81% left · last seen 2 d ago");
    // Fresh at the poll, over 5 minutes old at hover time.
    expect(usageView(fresh(50), NOW + 5 * MIN).line).toBe("About 50% left · last seen 6 min ago");
  });

  it("matches pins by package family, not by name", () => {
    expect(usageAppFor("Claude_pzs8sxrjxfjjc!Claude")).toBe("claude");
    expect(usageAppFor("OpenAI.Codex_2p2nqsd0c76g0!App")).toBe("codex");
    for (const id of ["Chrome", "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App", "ClaudeHelper_abc!App", "OpenAI.ChatGPT_x!App", "assistant"]) expect(usageAppFor(id)).toBeNull();
  });
});
