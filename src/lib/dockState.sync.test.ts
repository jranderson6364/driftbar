// T07 fix 4: the dock page subscribes to "dock-mode" before reading get_dock_mode, and only a newer seq wins.
import { describe, expect, it } from "vitest";
import { ModeSync } from "./dockState";

type M = "full" | "pill" | "hidden";

/** Runs the page's startup order against a fake backend: subscribe, then read the snapshot (which resolves after
 *  `during` events have fired), then start. Returns the start mode and what was delivered live. */
async function startup(snapshot: { mode: M; seq: number }, during: { mode: M; seq: number }[], after: { mode: M; seq: number }[] = []) {
  const sync = new ModeSync<M>();
  const listeners: ((s: { mode: M; seq: number }) => void)[] = [];
  const emit = (s: { mode: M; seq: number }) => listeners.forEach((l) => l(s));
  // 1. subscribe first
  listeners.push((s) => sync.event(s));
  // 2. read the snapshot; the events in `during` land while the invoke is in flight
  const read = new Promise<{ mode: M; seq: number }>((resolve) => {
    queueMicrotask(() => {
      during.forEach(emit);
      resolve(snapshot);
    });
  });
  const snap = await read;
  const live: M[] = [];
  const initial = sync.start(snap, (m) => live.push(m));
  after.forEach(emit);
  return { initial, live };
}

describe("ModeSync (startup snapshot vs subscription)", () => {
  it("a change between the read and the subscription is no longer lost: a newer event beats an older snapshot", async () => {
    // The backend read "pill" (seq 3), then a fullscreen app came up (seq 4) before the snapshot reached the page.
    const { initial, live } = await startup({ mode: "pill", seq: 3 }, [{ mode: "hidden", seq: 4 }]);
    expect(initial).toBe("hidden");
    expect(live).toEqual([]);
  });

  it("a snapshot newer than a buffered event wins", async () => {
    const { initial } = await startup({ mode: "full", seq: 6 }, [{ mode: "pill", seq: 5 }]);
    expect(initial).toBe("full");
  });

  it("with no event during the read, the snapshot is the start mode", async () => {
    const { initial } = await startup({ mode: "pill", seq: 0 }, []);
    expect(initial).toBe("pill");
  });

  it("events held before start are not delivered live (the page isn't laid out yet)", async () => {
    const { live } = await startup({ mode: "pill", seq: 1 }, [{ mode: "full", seq: 2 }, { mode: "hidden", seq: 3 }]);
    expect(live).toEqual([]);
  });

  it("the error path's placeholder snapshot (seq -1) keeps a buffered hidden, else falls back to its own mode", () => {
    const a = new ModeSync<M>();
    a.event({ mode: "hidden", seq: 4 });
    expect(a.start({ mode: "full", seq: -1 }, () => {})).toBe("hidden");
    const b = new ModeSync<M>();
    expect(b.start({ mode: "full", seq: -1 }, () => {})).toBe("full");
  });

  it("after start, newer events are delivered and out-of-order or repeated ones are dropped", async () => {
    const { initial, live } = await startup({ mode: "pill", seq: 2 }, [], [
      { mode: "full", seq: 3 },
      { mode: "pill", seq: 2 }, // older than what's applied: dropped
      { mode: "hidden", seq: 5 },
      { mode: "full", seq: 4 }, // emitted late by another thread: dropped
      { mode: "hidden", seq: 5 }, // duplicate: dropped
      { mode: "pill", seq: 6 },
    ]);
    expect(initial).toBe("pill");
    expect(live).toEqual(["full", "hidden", "pill"]);
  });
});
