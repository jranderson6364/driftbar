// T23: the frozen glance JSON. The literal is the one in src-tauri/src/glance.rs `tests::sample` (serde checks the
// Rust side; svelte-check checks it fits the TS type). Change both together.
import { describe, expect, it, vi } from "vitest";

const invoke = vi.fn((..._args: unknown[]) => Promise.resolve(undefined));
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));

import { cardHide, cardShow, glanceBackToAuto, glanceChooseTask, glanceGet, glanceRefresh, googleConnect, googleDisconnect, type Glance, type NextEvent } from "./glance";

const ev: NextEvent = { id: "e1", title: "Lecture", start: "2026-11-20T09:00:00-08:00", end: "2026-11-20T10:20:00-08:00", calendar: "Classes", htmlLink: "https://calendar.google.com/event?eid=x" };
const SAMPLE: Glance = {
  connected: "yes",
  event: ev,
  upcoming: [ev],
  task: { id: "t1", title: "Problem set 6", due: "2026-11-20T17:00:00", importance: 4, estimateMin: 120, formatOk: true, list: "School" },
  runnersUp: [{ id: "t2", title: "Email", due: null, importance: 3, estimateMin: 60, formatOk: false, list: "My Tasks" }],
  pick: "chosen",
};

describe("glance IPC (T23 freeze)", () => {
  it("the sample has exactly the Rust field names", () => {
    expect(Object.keys(SAMPLE).sort()).toEqual(["connected", "event", "pick", "runnersUp", "task", "upcoming"]);
    expect(Object.keys(SAMPLE.task!).sort()).toEqual(["due", "estimateMin", "formatOk", "id", "importance", "list", "title"]);
    expect(Object.keys(ev).sort()).toEqual(["calendar", "end", "htmlLink", "id", "start", "title"]);
  });

  it("calls the frozen command names with camelCase args", async () => {
    invoke.mockClear();
    await glanceGet();
    await glanceChooseTask("t2");
    await glanceBackToAuto();
    await glanceRefresh();
    await googleConnect();
    await googleDisconnect();
    await cardShow("task", { x: 1, y: 2, w: 176, h: 20 });
    await cardHide();
    expect(invoke.mock.calls).toEqual([
      ["glance_get"],
      ["glance_choose_task", { taskId: "t2" }],
      ["glance_back_to_auto"],
      ["glance_refresh"],
      ["google_connect"],
      ["google_disconnect"],
      ["card_show", { kind: "task", anchor: { x: 1, y: 2, w: 176, h: 20 } }],
      ["card_hide"],
    ]);
  });
});
