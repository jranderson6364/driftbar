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
