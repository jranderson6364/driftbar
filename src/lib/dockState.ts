// Pure dock logic for the front end (SPEC #2): which shape to show, the hover/collapse timer, and the
// easing math for the pill <-> dock animation. No DOM or Tauri here, so it's unit-testable.

export type Mode = "full" | "pill";
export type Shape = { width: number; height: number };

/** What the dock shows: the backend's mode, except a hovered pill expands to the full dock. */
export function displayed(backend: Mode, hovered: boolean): Mode {
  return hovered ? "full" : backend;
}

type Timers = {
  set: (fn: () => void, ms: number) => unknown;
  clear: (id: unknown) => void;
};

const realTimers: Timers = {
  set: (fn, ms) => setTimeout(fn, ms),
  clear: (id) => clearTimeout(id as ReturnType<typeof setTimeout>),
};

/** Tracks hover and the backend mode; calls `onChange` with the displayed mode whenever it changes.
 *  Leaving starts the collapse delay; re-entering before it fires cancels it. */
export class DockController {
  private backend: Mode;
  private hovered = false;
  private timer: unknown = null;
  private shown: Mode;

  constructor(
    initial: Mode,
    private collapseDelayMs: number,
    private onChange: (mode: Mode) => void,
    private timers: Timers = realTimers,
  ) {
    this.backend = initial;
    this.shown = initial;
  }

  get current(): Mode {
    return this.shown;
  }

  setBackend(mode: Mode): void {
    this.backend = mode;
    this.update();
  }

  enter(): void {
    this.cancel();
    this.hovered = true;
    this.update();
  }

  /** `delayMs` overrides the collapse delay, but never shortens it (after a drop the dock holds longer). */
  leave(delayMs?: number): void {
    this.cancel();
    this.timer = this.timers.set(() => {
      this.timer = null;
      this.hovered = false;
      this.update();
    }, Math.max(this.collapseDelayMs, delayMs ?? 0));
  }

  private cancel(): void {
    if (this.timer !== null) this.timers.clear(this.timer);
    this.timer = null;
  }

  private update(): void {
    const next = displayed(this.backend, this.hovered);
    if (next !== this.shown) {
      this.shown = next;
      this.onChange(next);
    }
  }
}

/** Latest-wins sync of the backend mode (T07): subscribe first, then read the snapshot. Events that arrive before
 *  `start` are held (not applied: the page isn't laid out yet); after `start` they go to `live`. Anything with a seq
 *  not newer than the last one accepted (an older snapshot, an event that lost a race) is dropped. */
export class ModeSync<M> {
  private seq = -1;
  private mode: M | null = null;
  private live: ((mode: M) => void) | null = null;

  private accept(s: { mode: M; seq: number }): boolean {
    if (s.seq <= this.seq) return false;
    this.seq = s.seq;
    this.mode = s.mode;
    return true;
  }

  /** A `dock-mode` event. */
  event(s: { mode: M; seq: number }): void {
    if (this.accept(s) && this.live) this.live(s.mode);
  }

  /** Applies the `getDockMode` snapshot (if it's the newest) and starts live delivery. Returns the mode to start in. */
  start(snapshot: { mode: M; seq: number }, live: (mode: M) => void): M {
    this.accept(snapshot);
    this.live = live;
    // Nothing accepted at all (a seq -1 placeholder snapshot and no event yet): the snapshot's mode.
    return this.mode ?? snapshot.mode;
  }
}

/** CSS-style cubic-bezier(x1, y1, x2, y2) as a function of progress t in [0, 1]. */
export function cubicBezier(x1: number, y1: number, x2: number, y2: number): (t: number) => number {
  const bez = (a: number, b: number, s: number) => 3 * a * s * (1 - s) ** 2 + 3 * b * s * s * (1 - s) + s ** 3;
  const dbez = (a: number, b: number, s: number) => 3 * a * (1 - s) ** 2 + 6 * (b - a) * s * (1 - s) + 3 * (1 - b) * s * s;
  return (t: number) => {
    if (t <= 0) return 0;
    if (t >= 1) return 1;
    // Solve x(s) = t with Newton steps, falling back to bisection.
    let s = t;
    for (let i = 0; i < 8; i++) {
      const err = bez(x1, x2, s) - t;
      if (Math.abs(err) < 1e-6) return bez(y1, y2, s);
      const d = dbez(x1, x2, s);
      if (Math.abs(d) < 1e-6) break;
      s -= err / d;
    }
    let lo = 0;
    let hi = 1;
    s = t;
    for (let i = 0; i < 30; i++) {
      const x = bez(x1, x2, s);
      if (Math.abs(x - t) < 1e-6) break;
      if (x < t) lo = s;
      else hi = s;
      s = (lo + hi) / 2;
    }
    return bez(y1, y2, s);
  };
}

/** Parses a token like "cubic-bezier(0.2, 0.8, 0.2, 1)". */
export function parseEase(token: string): (t: number) => number {
  const m = token.match(/cubic-bezier\(([^)]+)\)/);
  const nums = m ? m[1].split(",").map(Number) : [];
  if (nums.length !== 4 || nums.some(Number.isNaN)) return (t) => t;
  return cubicBezier(nums[0], nums[1], nums[2], nums[3]);
}

/** "150ms" -> 150, "0.2s" -> 200. */
export function parseMs(token: string): number {
  const v = parseFloat(token);
  if (Number.isNaN(v)) return 0;
  return /\ds\s*$/.test(token.trim()) && !/ms\s*$/.test(token.trim()) ? v * 1000 : v;
}

/** "56px" -> 56. */
export function parsePx(token: string): number {
  const v = parseFloat(token);
  return Number.isNaN(v) ? 0 : v;
}

export function lerpShape(from: Shape, to: Shape, e: number): Shape {
  return { width: from.width + (to.width - from.width) * e, height: from.height + (to.height - from.height) * e };
}

/** Crossfade between the outgoing and incoming contents (T09), as fractions of the transition's progress. The outgoing
 *  layer fades 1 -> 0 over [0, outEnd] and the incoming 0 -> 1 over [inStart, inEnd], both linear and overlapping, so
 *  the capsule is never blank (no empty-glass middle, then a pop). Values come from the tokens. */
export type Crossfade = { outEnd: number; inStart: number; inEnd: number };
export type Opacities = { dock: number; pill: number };

const clamp01 = (v: number) => Math.min(1, Math.max(0, v));

/** The outgoing and incoming weights at progress `p` in [0, 1]. */
export function crossfade(p: number, xf: Crossfade): { out: number; in: number } {
  return {
    out: xf.outEnd > 0 ? 1 - clamp01(p / xf.outEnd) : p > 0 ? 0 : 1,
    in: xf.inEnd > xf.inStart ? clamp01((p - xf.inStart) / (xf.inEnd - xf.inStart)) : p >= xf.inEnd ? 1 : 0,
  };
}

/** Both layers' opacities for a transition to `mode` at progress `p`, starting from `from` (whatever was on screen
 *  when it began). A transition that reverses one already running therefore continues from where it was: no jump. */
export function contentAt(mode: Mode, from: Opacities, p: number, xf: Crossfade): Opacities {
  const w = crossfade(p, xf);
  const incomingFrom = mode === "full" ? from.dock : from.pill;
  const outgoingFrom = mode === "full" ? from.pill : from.dock;
  const incoming = incomingFrom + (1 - incomingFrom) * w.in;
  const outgoing = outgoingFrom * w.out;
  return mode === "full" ? { dock: incoming, pill: outgoing } : { dock: outgoing, pill: incoming };
}

/** Elapsed time for a transition, from rAF timestamps. The first frame counts as one frame already elapsed, so the
 *  shape moves on the very first painted frame (a rAF timestamp can be at or before the moment the transition began). */
export function transitionClock(frameMs: number): (t: number) => number {
  let start: number | null = null;
  return (t) => {
    if (start === null) start = t - frameMs;
    return t - start;
  };
}

export type Timing = { expandMs: number; collapseMs: number; reducedFadeMs: number };

/** How a transition runs. With reduced motion (Windows "Animation effects" off) the shape snaps on the first frame and
 *  only the contents crossfade (STYLE "Motion": opacity only). */
export function transitionPlan(mode: Mode, reducedMotion: boolean, t: Timing): { durationMs: number; animateShape: boolean } {
  if (reducedMotion) return { durationMs: t.reducedFadeMs, animateShape: false };
  return { durationMs: mode === "full" ? t.expandMs : t.collapseMs, animateShape: true };
}

// --- M2 (T14): placement geometry, the twin of src-tauri/src/glide.rs `layout` ---------------------------------------

export type Orientation = "horizontal" | "vertical";
export type Align = "start" | "center" | "end";
/** Where the capsules sit in the dock window (logical px): the point and how they align to it on each axis. */
export type Anchor = { x: number; y: number; h: Align; v: Align };
export type CapsuleSize = { w: number; h: number };
export type CapsuleRect = { x: number; y: number; w: number; h: number };
/** What the page reports with `setDockShapes`: the main capsule, the info island (option B, vertical only) and the gap
 *  between them (default `ISLAND_GAP`; smaller or negative while the island grows out of the main capsule). T27:
 *  `reach`, how far the full pair reaches above the main capsule (the full island plus gap), sent in the vertical pill
 *  too, so a side spot centres the full pair and the main capsule stays put through the expand; when absent, the
 *  shape's own island plus gap (glide.rs `Shapes::reach`). */
export type DockShapes = { main: CapsuleSize; island?: CapsuleSize | null; gap?: number; reach?: number };
export type DockRects = { main: CapsuleRect; island: CapsuleRect | null };

/** STYLE "Vertical dock" reference sizes (logical px), used until T16's vertical layout measures its own. The tokens
 *  `--dock-w-vertical`, `--pill-w-vertical`, `--island-gap` override them once T16 adds them. */
export const ISLAND_GAP = 8;
export const VERTICAL_FULL: DockShapes = { main: { w: 56, h: 577 }, island: { w: 56, h: 177 } };
export const VERTICAL_PILL: DockShapes = { main: { w: 28, h: 112 } };

const aligned = (at: number, len: number, a: Align) => (a === "start" ? at : a === "center" ? at - len / 2 : at - len);

/** The layout rule shared with the backend (glide.rs `layout`, same fixtures in both test suites): the main capsule
 *  aligned to the anchor on both axes; the island aligned the same way across, its bottom edge `gap` above the main
 *  capsule's top. An island under 1 px is none. T27: a vertical-centre anchor (the side spots) is the full pair's
 *  centre: the main capsule's centre sits half the pair's reach (`reach`, else the island plus gap) below it. */
export function layoutCapsules(a: Anchor, s: DockShapes): DockRects {
  const gap = s.gap ?? ISLAND_GAP;
  const i = s.island && s.island.w >= 1 && s.island.h >= 1 ? s.island : null;
  const above = s.reach ?? (i ? i.h + gap : 0);
  const y = a.v === "center" ? a.y + above / 2 - s.main.h / 2 : aligned(a.y, s.main.h, a.v);
  const main = { x: aligned(a.x, s.main.w, a.h), y, w: s.main.w, h: s.main.h };
  const island = i ? { x: aligned(a.x, i.w, a.h), y: main.y - gap - i.h, w: i.w, h: i.h } : null;
  return { main, island };
}

/** The window edges the capsules are anchored to (glide.rs `pin_of`). The page pins its CSS there (`right` / `bottom`
 *  instead of `left` / `top`), so the backend growing or shrinking the window along the other edges (a horizontal <->
 *  vertical glide) moves nothing it draws, even before the page re-runs. */
export type Pin = { h: "left" | "right"; v: "top" | "bottom" };
export function pinOf(a: Anchor): Pin {
  return { h: a.h === "end" ? "right" : "left", v: a.v === "end" ? "bottom" : "top" };
}

/** CSS offsets for a window-relative rect in a `box` (logical px), pinned to `pin`'s edges. */
export function pinnedStyle(r: CapsuleRect, box: CapsuleSize, pin: Pin): { left: string; right: string; top: string; bottom: string } {
  const h = pin.h === "right" ? { left: "auto", right: `${box.w - r.x - r.w}px` } : { left: `${r.x}px`, right: "auto" };
  const v = pin.v === "bottom" ? { top: "auto", bottom: `${box.h - r.y - r.h}px` } : { top: `${r.y}px`, bottom: "auto" };
  return { ...h, ...v };
}

/** Interpolates two capsule sets (the pill <-> dock morph in either orientation). An island present at one end only
 *  grows from (or shrinks to) nothing; at `e` = 1 the result is exactly `to`. */
export function lerpShapes(from: DockShapes, to: DockShapes, e: number): DockShapes {
  if (e >= 1) return to;
  const l = (a: number, b: number) => a + (b - a) * e;
  const size = (a: CapsuleSize, b: CapsuleSize) => ({ w: l(a.w, b.w), h: l(a.h, b.h) });
  const none = { w: 0, h: 0 };
  const island = from.island || to.island ? size(from.island ?? none, to.island ?? none) : null;
  const out: DockShapes = { main: size(from.main, to.main), island, gap: l(from.gap ?? ISLAND_GAP, to.gap ?? ISLAND_GAP) };
  // T27: the pair's reach rides along (the same at both ends of a pill <-> dock morph, so the main capsule stays put).
  if (from.reach !== undefined || to.reach !== undefined) out.reach = l(from.reach ?? to.reach!, to.reach ?? from.reach!);
  return out;
}

export function sameShapes(a: DockShapes, b: DockShapes): boolean {
  const eq = (x?: CapsuleSize | null, y?: CapsuleSize | null) => (!x && !y) || (!!x && !!y && x.w === y.w && x.h === y.h);
  return eq(a.main, b.main) && eq(a.island, b.island) && (a.gap ?? ISLAND_GAP) === (b.gap ?? ISLAND_GAP) && a.reach === b.reach;
}

/** The Svelte context key under which +page.svelte publishes `{ current: Orientation }` (reactive) to the dock slots
 *  (T16: `getContext<OrientationContext>(ORIENTATION_CONTEXT).current`). A context, not a prop, so the slots need no
 *  prop until T16 adds their vertical layouts. */
export const ORIENTATION_CONTEXT = "driftbar:orientation";
/** `edge`: the screen edge a vertical dock sits on (T16: run dots, tooltips and menus go on the other, inner side);
 *  null when horizontal. */
export type OrientationContext = { readonly current: Orientation; readonly edge?: Edge | null };

/** The context key under which +page.svelte lets a slot hold the dock expanded while the pointer is in another of
 *  Driftbar's windows (M3: the glance card). `hold(true)` acts like the pointer entering the dock, `hold(false)` like it
 *  leaving (the collapse delay starts unless the dock itself is hovered). Calls must be paired. */
export const DOCK_HOLD_CONTEXT = "driftbar:dock-hold";
export type DockHold = { hold(on: boolean): void };

// --- M2 (T16): the vertical layout ------------------------------------------------------------------------------------

export type Edge = "left" | "right";

/** The screen edge of a side spot (`left-middle`, `right-middle`); null for the six horizontal spots. */
export function edgeOf(spot: string): Edge | null {
  return spot === "left-middle" ? "left" : spot === "right-middle" ? "right" : null;
}

/** How much of each orientation's contents shows (both 0..1). One is 1 at rest; they blend only during a horizontal
 *  <-> vertical glide. */
export type OrientationMix = { horizontal: number; vertical: number };
export const restMix = (o: Orientation): OrientationMix => (o === "vertical" ? { horizontal: 0, vertical: 1 } : { horizontal: 1, vertical: 0 });

/** The split and merge crossfade (T16, SPEC-M2 #6): while the backend morphs the capsules toward `to`, the outgoing
 *  orientation's contents fade out and the incoming fade in on the glide's progress `p`, with the expand's crossfade
 *  fractions (`contentAt`'s rule, so the capsule is never blank). Starts from `from` (what was showing when the glide
 *  began), so a retarget back mid-glide continues without a jump. */
export function mixAt(to: Orientation, from: OrientationMix, p: number, xf: Crossfade): OrientationMix {
  const o = contentAt(to === "vertical" ? "full" : "pill", { dock: from.vertical, pill: from.horizontal }, p, xf);
  return { horizontal: o.pill, vertical: o.dock };
}

/** The orientation mix during a teleport (DECISIONS #36): the start's contents until the jump at half-way, the
 *  destination's after it. The content is hidden around the jump (`contentOpacity`), so the swap never shows. */
export function teleportMix(to: Orientation, from: OrientationMix, p: number): OrientationMix {
  return p < 0.5 ? from : restMix(to);
}

/** How the page applies a mode change (pill / full): animated, except during a teleport, where the backend decides
 *  the destination's mode at the start (glide.rs `redecide_at_start`) and the shape must already be the right one
 *  when it grows in at the other monitor, so it snaps (the content is fading out then anyway). */
export function modeChange(teleporting: boolean): "animate" | "snap" {
  return teleporting ? "snap" : "animate";
}

/** The per-monitor dock scale (T27, replacing DECISIONS #37's fixed 0.8 at >= 1.5 scaling): the dock, `dockH` CSS px
 *  tall at scale 1, takes `share` of its monitor's height (`screenH`, CSS px: the page reads `screen.height` of the
 *  dock window's monitor), and never more than full size. So it looks the same size next to the screen on every
 *  monitor (Jason's: the 27-inch 1080p at 100% -> 0.85, the 2880x1800 laptop at 175% -> 0.81). A missing token or an
 *  unknown screen leaves it at 1. */
export function dockScaleFor(screenH: number, dockH: number, share: number): number {
  if (!(screenH > 0 && dockH > 0 && share > 0)) return 1;
  return Math.min(1, (share * screenH) / dockH);
}

/** The tallest the main capsule may be so option B's pair fits the window box (T14: the pair is at most
 *  `boxHeight` - 16; taller is clamped by the backend, which would cut the column off). The page caps the column at
 *  this, and the apps list scrolls inside it. */
export function columnMax(boxHeight: number, islandH: number, gap: number): number {
  return Math.max(0, boxHeight - 16 - islandH - gap);
}

/** The vertical shapes (option B) from the measured column heights: the pair when full; the main capsule alone as the
 *  pill, with a zero-height island of the pill's width and no gap, so the expand grows the island out of the main
 *  capsule's top edge and opens the gap as it moves up (`lerpShapes`; an island under 1 px is none). Both carry the full
 *  pair's reach (T27), so the pill sits where the full main capsule will and the pair is centred. */
export function verticalShapes(mode: Mode, m: { width: number; pillWidth: number; mainH: number; islandH: number; pillH: number; gap: number }): DockShapes {
  const reach = m.islandH + m.gap;
  if (mode === "full") return { main: { w: m.width, h: m.mainH }, island: { w: m.width, h: m.islandH }, gap: m.gap, reach };
  return { main: { w: m.pillWidth, h: m.pillH }, island: { w: m.pillWidth, h: 0 }, gap: 0, reach };
}

/** Latest-wins filter for `dock-placement` events (their `seq` grows with every event). */
export class SeqGate {
  private last = -1;
  accept(seq: number): boolean {
    if (seq <= this.last) return false;
    this.last = seq;
    return true;
  }
}
