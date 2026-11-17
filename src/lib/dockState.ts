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

  leave(): void {
    this.cancel();
    this.timer = this.timers.set(() => {
      this.timer = null;
      this.hovered = false;
      this.update();
    }, this.collapseDelayMs);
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

/** Opacity of the incoming content: 0 until the last `fadeMs` of the animation, then linear to 1. */
export function fadeIn(elapsedMs: number, durationMs: number, fadeMs: number): number {
  return Math.min(1, Math.max(0, (elapsedMs - (durationMs - fadeMs)) / fadeMs));
}
