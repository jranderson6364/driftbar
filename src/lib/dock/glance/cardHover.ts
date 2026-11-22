// When the glance card shows and hides (SPEC-M3 #2, #3; T26). Pure, with injected timers, so the timing is
// unit-tested (cardHover.test.ts). The dock owns it (NowStack.svelte): the hovered line or tile is in the dock window,
// and the card window reports the pointer entering and leaving it (cardLink.ts).
//
// - Hovering a line or tile shows its card at once (a different kind replaces the open card).
// - The card hides `delayMs` (the dock's collapse delay, --t-collapse-delay) after the pointer has left both the line
//   and the card. Moving from the line into the card (or back) within the delay keeps it open.
import type { CardAnchor, CardKind } from "$lib/ipc/glance";

export type Timers = { set: (fn: () => void, ms: number) => unknown; clear: (id: unknown) => void };

const realTimers: Timers = {
  set: (fn, ms) => setTimeout(fn, ms),
  clear: (id) => clearTimeout(id as ReturnType<typeof setTimeout>),
};

export type CardActions = {
  show: (kind: CardKind, anchor: CardAnchor) => void;
  hide: () => void;
};

export class CardHover {
  private open: CardKind | null = null;
  private onLine = false;
  private inCard = false;
  private timer: unknown = null;

  constructor(
    private delayMs: number,
    private act: CardActions,
    private timers: Timers = realTimers,
  ) {}

  /** The card that is open (or showing), or null. */
  get shown(): CardKind | null {
    return this.open;
  }

  /** True while the pointer is in the card window. */
  get cardHovered(): boolean {
    return this.inCard;
  }

  enterLine(kind: CardKind, anchor: CardAnchor): void {
    this.cancel();
    this.onLine = true;
    if (this.open !== kind) {
      this.open = kind;
      this.inCard = false;
      this.act.show(kind, anchor);
    }
  }

  leaveLine(): void {
    this.onLine = false;
    this.schedule();
  }

  enterCard(): void {
    if (this.open === null) return;
    this.cancel();
    this.inCard = true;
  }

  leaveCard(): void {
    if (!this.inCard) return;
    this.inCard = false;
    this.schedule();
  }

  /** Hide now (a drag, an orientation change, the dock hiding). */
  hideNow(): void {
    this.cancel();
    this.onLine = false;
    this.inCard = false;
    if (this.open !== null) {
      this.open = null;
      this.act.hide();
    }
  }

  /** The card was hidden from elsewhere (Alt+F4): forget it without calling hide again. */
  forget(): void {
    this.cancel();
    this.open = null;
    this.inCard = false;
  }

  private cancel(): void {
    if (this.timer !== null) this.timers.clear(this.timer);
    this.timer = null;
  }

  private schedule(): void {
    this.cancel();
    if (this.open === null || this.onLine || this.inCard) return;
    this.timer = this.timers.set(() => {
      this.timer = null;
      if (this.open !== null && !this.onLine && !this.inCard) {
        this.open = null;
        this.act.hide();
      }
    }, this.delayMs);
  }
}
