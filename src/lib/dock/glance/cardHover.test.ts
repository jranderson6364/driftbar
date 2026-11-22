import { beforeEach, describe, expect, it } from "vitest";
import { CardHover, type Timers } from "./cardHover";

// A manual clock: timers fire only when `advance` passes their time.
function fakeTimers() {
  let t = 0;
  let id = 0;
  const pending = new Map<number, { at: number; fn: () => void }>();
  const timers: Timers = {
    set: (fn, ms) => {
      pending.set(++id, { at: t + ms, fn });
      return id;
    },
    clear: (h) => void pending.delete(h as number),
  };
  const advance = (ms: number) => {
    t += ms;
    for (const [k, v] of [...pending].sort((a, b) => a[1].at - b[1].at)) {
      if (v.at <= t) {
        pending.delete(k);
        v.fn();
      }
    }
  };
  return { timers, advance };
}

const A = { x: 0, y: 0, w: 176, h: 18 };

describe("CardHover: when the card shows and hides", () => {
  let log: string[];
  let clock: ReturnType<typeof fakeTimers>;
  let c: CardHover;
  beforeEach(() => {
    log = [];
    clock = fakeTimers();
    c = new CardHover(300, { show: (k) => log.push(`show ${k}`), hide: () => log.push("hide") }, clock.timers);
  });

  it("shows at once on hover and hides the collapse delay after the pointer leaves", () => {
    c.enterLine("event", A);
    expect(log).toEqual(["show event"]);
    c.leaveLine();
    clock.advance(299);
    expect(log).toEqual(["show event"]);
    clock.advance(1);
    expect(log).toEqual(["show event", "hide"]);
    expect(c.shown).toBeNull();
  });

  it("stays open while the pointer moves from the line into the card", () => {
    c.enterLine("task", A);
    c.leaveLine();
    clock.advance(150); // crossing the gap
    c.enterCard();
    clock.advance(5000);
    expect(log).toEqual(["show task"]);
    c.leaveCard();
    clock.advance(299);
    expect(log).toEqual(["show task"]);
    clock.advance(1);
    expect(log).toEqual(["show task", "hide"]);
  });

  it("stays open when the pointer goes back from the card to the line", () => {
    c.enterLine("task", A);
    c.leaveLine();
    c.enterCard();
    c.leaveCard();
    clock.advance(100);
    c.enterLine("task", A);
    clock.advance(1000);
    expect(log).toEqual(["show task"]);
  });

  it("a different line replaces the card; the same line doesn't re-show it", () => {
    c.enterLine("event", A);
    c.leaveLine();
    c.enterLine("event", A);
    c.leaveLine();
    c.enterLine("task", A);
    expect(log).toEqual(["show event", "show task"]);
    expect(c.shown).toBe("task");
  });

  it("re-shows after it hid", () => {
    c.enterLine("event", A);
    c.leaveLine();
    clock.advance(300);
    c.enterLine("event", A);
    expect(log).toEqual(["show event", "hide", "show event"]);
  });

  it("ignores the card's pointer while no card is open", () => {
    c.enterCard();
    c.leaveCard();
    clock.advance(1000);
    expect(log).toEqual([]);
    expect(c.cardHovered).toBe(false);
  });

  it("hideNow hides at once; forget drops the card without a second hide", () => {
    c.enterLine("event", A);
    c.hideNow();
    expect(log).toEqual(["show event", "hide"]);
    c.enterLine("task", A);
    c.forget(); // Alt+F4 hid it
    clock.advance(1000);
    expect(log).toEqual(["show event", "hide", "show task"]);
    c.enterLine("task", A);
    expect(log.at(-1)).toBe("show task");
  });
});
