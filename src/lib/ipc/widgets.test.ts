import { describe, expect, it } from "vitest";
import { batteryView, follow, mediaView, mergeArt, NO_ART, volumeView, wifiView, type Media } from "./widgets";

describe("batteryView", () => {
  it("uses STYLE's thresholds: >= 20 normal, < 20 warn, < 10 bad", () => {
    expect(batteryView({ percent: 100, charging: false }).tone).toBe("normal");
    expect(batteryView({ percent: 20, charging: false }).tone).toBe("normal");
    expect(batteryView({ percent: 19, charging: false }).tone).toBe("warn");
    expect(batteryView({ percent: 10, charging: false }).tone).toBe("warn");
    expect(batteryView({ percent: 9, charging: false }).tone).toBe("bad");
    expect(batteryView({ percent: 0, charging: false }).tone).toBe("bad");
  });
  it("reads as ok when plugged in, even when low", () => {
    const v = batteryView({ percent: 5, charging: true });
    expect(v.tone).toBe("ok");
    expect(v.charging).toBe(true);
    expect(v.aria).toBe("Battery 5%, plugged in");
  });
  it("labels and fills", () => {
    const v = batteryView({ percent: 42, charging: false });
    expect(v.label).toBe("42%");
    expect(v.fill).toBeCloseTo(0.42);
    expect(batteryView({ percent: 140, charging: false }).label).toBe("100%");
  });
});

describe("wifiView", () => {
  it("maps signal to 4 bars", () => {
    const bars = (signal: number) => wifiView({ connected: true, signal }).bars;
    expect(bars(100)).toBe(4);
    expect(bars(75)).toBe(4);
    expect(bars(74)).toBe(3);
    expect(bars(50)).toBe(3);
    expect(bars(49)).toBe(2);
    expect(bars(25)).toBe(2);
    expect(bars(24)).toBe(1);
    expect(bars(0)).toBe(1); // connected always shows at least one bar
  });
  it("shows no network in --bad when disconnected", () => {
    expect(wifiView({ connected: false, signal: 90 })).toEqual({ bars: 0, connected: false, tone: "bad", aria: "Wi-Fi not connected" });
  });
});

describe("volumeView", () => {
  it("maps level to waves", () => {
    const waves = (level: number) => volumeView({ level, muted: false }).waves;
    expect(waves(1)).toBe(3);
    expect(waves(0.67)).toBe(3);
    expect(waves(0.66)).toBe(2);
    expect(waves(0.34)).toBe(2);
    expect(waves(0.33)).toBe(1);
    expect(waves(0.01)).toBe(1);
  });
  it("shows muted for mute or zero", () => {
    expect(volumeView({ level: 0.8, muted: true })).toEqual({ waves: 0, muted: true, percent: 80, aria: "Volume muted" });
    expect(volumeView({ level: 0, muted: false }).muted).toBe(true);
    expect(volumeView({ level: 0.76, muted: false }).aria).toBe("Volume 76%");
  });
});

describe("mediaView", () => {
  const m: Media = { title: "Song", artist: "Band", artId: 1, artUrl: "data:image/png;base64,AA==", status: "playing", canNext: true, canPrev: false };
  it("hides with no session", () => {
    expect(mediaView(null)).toBeNull();
    expect(mediaView({ ...m, title: " ", artist: "" })).toBeNull();
  });
  it("maps playing and paused to the toggle's action", () => {
    expect(mediaView(m)).toMatchObject({ playing: true, toggleLabel: "Pause", title: "Song", artist: "Band", canNext: true, canPrev: false, tooltip: "Song · Band" });
    expect(mediaView({ ...m, status: "paused" })).toMatchObject({ playing: false, toggleLabel: "Play" });
  });
  it("promotes the artist when there is no title", () => {
    expect(mediaView({ ...m, title: "" })).toMatchObject({ title: "Band", artist: "", tooltip: "Band" });
  });
});

describe("mergeArt", () => {
  const base: Media = { title: "Song", artist: "Band", artId: 1, artUrl: "data:a", status: "playing", canNext: true, canPrev: true };
  it("takes the art when the payload carries it, keeps it while the id is unchanged", () => {
    let art = mergeArt(NO_ART, base);
    expect(art).toEqual({ id: 1, url: "data:a" });
    const pause: Media = { ...base, status: "paused", artUrl: undefined };
    delete pause.artUrl;
    art = mergeArt(art, pause);
    expect(art).toEqual({ id: 1, url: "data:a" });
    expect(mediaView(pause, art.url)?.art).toBe("data:a");
  });
  it("switches on a new id, including to no art", () => {
    expect(mergeArt({ id: 1, url: "data:a" }, { ...base, artId: 2, artUrl: "data:b" })).toEqual({ id: 2, url: "data:b" });
    expect(mergeArt({ id: 1, url: "data:a" }, { ...base, artId: 2, artUrl: null })).toEqual({ id: 2, url: null });
  });
  it("clears with no session, and never shows stale art for an unknown id", () => {
    expect(mergeArt({ id: 1, url: "data:a" }, null)).toEqual(NO_ART);
    const noUrl: Media = { ...base, artId: 5 };
    delete noUrl.artUrl;
    expect(mergeArt({ id: 1, url: "data:a" }, noUrl)).toEqual({ id: 5, url: null });
  });
});

describe("follow", () => {
  it("listens before reading, and a late read never overwrites a newer event", async () => {
    const seen: number[] = [];
    let emit: (v: number) => void = () => {};
    let resolveGet: (v: number) => void = () => {};
    const order: string[] = [];
    const p = follow(
      () => {
        order.push("get");
        return new Promise<number>((r) => (resolveGet = r));
      },
      async (cb) => {
        order.push("listen");
        emit = cb;
        return () => {};
      },
      (v) => seen.push(v),
    );
    await Promise.resolve();
    await Promise.resolve();
    emit(2); // a change arrives while the read is in flight
    resolveGet(1); // the stale read
    await p;
    expect(order).toEqual(["listen", "get"]);
    expect(seen).toEqual([2]);
  });
  it("applies the read when no event came first", async () => {
    const seen: number[] = [];
    await follow(
      async () => 7,
      async () => () => {},
      (v) => seen.push(v),
    );
    expect(seen).toEqual([7]);
  });
});
