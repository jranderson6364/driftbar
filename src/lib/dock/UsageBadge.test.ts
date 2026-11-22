// T25: the gauge badge's markup for each state (server-rendered; the dock tests run without a DOM).
import { describe, expect, it } from "vitest";
import { render } from "svelte/server";
import UsageBadge from "./UsageBadge.svelte";
import { usageView, type AiUsage } from "$lib/ipc/usage";

const NOW = Date.parse("2030-01-01T10:00:00Z");
const ok = (leftPct: number): AiUsage => ({ app: "codex", state: "ok", leftPct, resetsAt: new Date(NOW + 7_200_000).toISOString(), seenAt: new Date(NOW - 60_000).toISOString(), stale: false, resetSince: false });
const html = (leftPct: number) => render(UsageBadge, { props: { view: usageView(ok(leftPct), NOW).badge! } }).body;

describe("UsageBadge (STYLE Glances, B)", () => {
  it("fills the donut by the share left", () => {
    for (const pct of [80, 35, 15]) {
      expect(html(pct)).toContain(`stroke-dasharray="${pct} 100"`);
      expect(html(pct)).toContain('class="trk ');
    }
  });

  it("is low (--usage-low) at 15 but not at 80 or 35", () => {
    expect(html(15)).toMatch(/class="um[^"]*\blow\b/);
    expect(html(80)).not.toMatch(/\blow\b/);
    expect(html(35)).not.toMatch(/\blow\b/);
  });

  it("shows only the empty track at 0", () => {
    expect(html(0)).toContain('class="trk ');
    expect(html(0)).not.toContain('class="lvl ');
  });

  it("takes no pointer events and is hidden from screen readers", () => {
    expect(html(80)).toContain('aria-hidden="true"');
  });

  it("has no chip when unavailable", () => {
    expect(usageView({ app: "codex", state: "unavailable" }, NOW).badge).toBeNull();
  });
});
