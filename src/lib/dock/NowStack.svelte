<script lang="ts">
  // The Now stack (SPEC-M3 #2, #3; STYLE "Glances", event D + task B). Slot by T23, built by T26. Mounted by
  // +page.svelte right after the clock in the horizontal dock, and under the clock in the vertical info island.
  // - Horizontal: one --glance-stack-w (176 px) slot, fixed in every state: the next event ("Lecture · 25m") over the
  //   active task ("Problem set 6 · 17:00"), 11.5 px lines with 12 px glyphs. Long titles end in an ellipsis.
  // - Vertical: two --glance-tile (40 px) tiles, the event (glyph over "25m" / "now" / "Thu" / "—") and the task (glyph
  //   over the title cut to about 6 characters). They drop out when the pair doesn't fit the work area (fit.ts).
  // Hovering a line or tile opens its card in the `card` window (card.rs); CardHover decides when it hides. The text
  // updates once a minute, on the minute (a timer, no animation loop, SPEC-M3 #7), and on every `glance` event.
  import { getContext, onMount } from "svelte";
  import { msUntilNextMinute } from "$lib/clock";
  import { minuteChanged } from "./clockFormat";
  import { dockScaleFor, ORIENTATION_CONTEXT, parseMs, parsePx, type OrientationContext } from "$lib/dockState";
  import { onPlacement } from "$lib/ipc";
  import { cardHide, cardShow, glanceGet, glanceRefresh, onGlance, type CardKind, type Glance } from "$lib/ipc/glance";
  import { eventLine, NO_GLANCE, taskLine } from "./glance/format";
  import { CardHover } from "./glance/cardHover";
  import { onCardHidden, onCardPointer } from "./glance/cardLink";
  import { tilesFit } from "./glance/fit";
  import Glyph from "./glance/Glyph.svelte";

  const o = getContext<OrientationContext | undefined>(ORIENTATION_CONTEXT);
  const vertical = $derived(o?.current === "vertical");

  let glance = $state<Glance>(NO_GLANCE);
  let now = $state(new Date());
  let fits = $state(true);
  let root = $state<HTMLElement | null>(null);

  const ev = $derived(eventLine(glance, now));
  const tk = $derived(taskLine(glance, now));
  const offline = $derived(glance.connected === "offline");

  // The dock's capsule this slot sits in (the main capsule, or the info island in the vertical dock).
  const surface = () => root?.closest<HTMLElement>(".surface") ?? null;
  // WORKAROUND (handoff request 1): while the pointer is in the card window, the dock must stay expanded, but its
  // collapse controller lives in +page.svelte (not T26's). The page's capsules listen for pointerenter/pointerleave, so
  // the card's enter and leave are replayed on this slot's capsule. Every synthetic enter is paired with a leave.
  let heldOpen = false;
  const hold = (on: boolean) => {
    const s = surface();
    if (!s || on === heldOpen) return;
    heldOpen = on;
    // A real re-entry may arrive before the card's leave: then the dock is hovered for real, so send no leave.
    if (!on && s.matches(":hover")) return;
    s.dispatchEvent(new PointerEvent(on ? "pointerenter" : "pointerleave"));
  };

  let hover: CardHover | null = null;

  function enter(kind: CardKind, el: HTMLElement) {
    const r = el.getBoundingClientRect();
    hover?.enterLine(kind, { x: r.x, y: r.y, w: r.width, h: r.height });
  }
  const leave = () => hover?.leaveLine();

  onMount(() => {
    const css = getComputedStyle(document.documentElement);
    const delay = parseMs(css.getPropertyValue("--t-collapse-delay").trim()) || 300;
    const offset = parsePx(css.getPropertyValue("--dock-offset").trim()) || 12;
    const scaleHidpi = parseFloat(css.getPropertyValue("--dock-scale-hidpi"));
    const scaleDpr = parseFloat(css.getPropertyValue("--dock-scale-dpr"));
    hover = new CardHover(delay, {
      show: (kind, anchor) => {
        cardShow(kind, anchor).catch((e) => console.warn("card_show:", e));
        // SPEC-M3 #7: opening a card refreshes calendar and tasks.
        glanceRefresh().catch(() => {});
      },
      hide: () => {
        hold(false);
        cardHide().catch((e) => console.warn("card_hide:", e));
      },
    });

    let disposed = false;
    const unlisten: (() => void)[] = [];
    const keep = (p: Promise<() => void>) => p.then((u) => (disposed ? u() : unlisten.push(u))).catch(() => {});
    // Subscribe first, then read, so no change is lost in between (T23). Until T24's backend answers, glance_get is
    // an error: show the quiet "Connect Google" state.
    keep(onGlance((g) => (glance = g)));
    glanceGet()
      .then((g) => (glance = g))
      .catch(() => {});
    keep(
      onCardPointer((inside) => {
        if (!hover || hover.shown === null) return;
        if (inside) {
          hover.enterCard();
          hold(true);
        } else {
          hover.leaveCard();
          hold(false);
        }
      }),
    );
    keep(
      onPlacement((p) => {
        if (p.phase === "layout" || p.phase === "end") refit();
      }),
    );
    keep(
      onCardHidden(() => {
        hover?.forget();
        hold(false);
      }),
    );

    // The minute timer, as the clock does it: re-aligned after an unhide or a wake (a hidden WebView throttles timers).
    let timer: ReturnType<typeof setTimeout>;
    const schedule = () => {
      clearTimeout(timer);
      timer = setTimeout(tick, msUntilNextMinute(new Date()));
    };
    const tick = () => {
      now = new Date();
      schedule();
    };
    const recheck = () => {
      if (document.visibilityState !== "visible") return;
      if (minuteChanged(now, new Date())) now = new Date();
      schedule();
    };
    // The dock's monitor's work area at the dock scale the page draws at (+page.svelte's rule); re-checked when the
    // window resizes and whenever the dock lands (it may have moved to another monitor).
    const refit = () => (fits = tilesFit(window.screen.availHeight, offset, dockScaleFor(window.devicePixelRatio, scaleHidpi, scaleDpr)));
    schedule();
    refit();
    document.addEventListener("visibilitychange", recheck);
    window.addEventListener("focus", recheck);
    window.addEventListener("resize", refit);
    return () => {
      disposed = true;
      unlisten.forEach((u) => u());
      hover?.hideNow();
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", recheck);
      window.removeEventListener("focus", recheck);
      window.removeEventListener("resize", refit);
    };
  });
</script>

{#if vertical}
  {#if fits}
    <div class="tiles" bind:this={root}>
      <span class="sep"></span>
      <button
        class="vt"
        class:soon={ev.soon}
        class:empty={ev.empty}
        type="button"
        aria-label={ev.tip}
        onpointerenter={(e) => enter("event", e.currentTarget)}
        onpointerleave={leave}
        onclick={(e) => enter("event", e.currentTarget)}
      >
        <Glyph name={ev.connect ? "link" : "cal"} />
        <span class="lbl">{ev.tile}</span>
      </button>
      <button
        class="vt"
        class:empty={tk.empty}
        class:offline
        type="button"
        aria-label={tk.tip}
        onpointerenter={(e) => enter("task", e.currentTarget)}
        onpointerleave={leave}
        onclick={(e) => enter("task", e.currentTarget)}
      >
        <Glyph name={tk.connect ? "link" : "task"} />
        <span class="lbl">{tk.tile}</span>
      </button>
    </div>
  {/if}
{:else}
  <div class="stack" bind:this={root}>
    <button
      class="ln"
      class:soon={ev.soon}
      class:empty={ev.empty}
      type="button"
      aria-label={ev.tip}
      onpointerenter={(e) => enter("event", e.currentTarget)}
      onpointerleave={leave}
      onclick={(e) => enter("event", e.currentTarget)}
    >
      <Glyph name={ev.connect ? "link" : "cal"} />
      <b>{ev.title}</b>
      {#if ev.suffix}<span class="cd">· {ev.suffix}</span>{/if}
      {#if offline}<span class="off">offline</span>{/if}
    </button>
    <button
      class="ln"
      class:empty={tk.empty}
      type="button"
      aria-label={tk.tip}
      onpointerenter={(e) => enter("task", e.currentTarget)}
      onpointerleave={leave}
      onclick={(e) => enter("task", e.currentTarget)}
    >
      <Glyph name={tk.connect ? "link" : "task"} />
      <b>{tk.title}</b>
      {#if tk.suffix}<span class="cd">· {tk.suffix}</span>{/if}
    </button>
  </div>
{/if}

<style>
  /* Shared by the lines and the tiles: plain buttons (not drag handles, dragHandle.ts) with the dock's hover wash. */
  button {
    border: 0;
    background: transparent;
    color: var(--text);
    font: inherit;
    cursor: default;
    outline: none;
    transition: background var(--t-hover) var(--ease);
  }
  button:hover {
    background: var(--hover);
  }

  /* Horizontal: the 176 px slot, two lines centred in the dock height. */
  .stack {
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: calc(var(--icon-gap) / 3);
    width: var(--glance-stack-w);
    flex: none;
    align-self: stretch;
  }
  .ln {
    display: flex;
    align-items: center;
    gap: var(--icon-gap);
    box-sizing: content-box;
    width: 100%;
    height: calc(var(--glance-glyph) + var(--icon-gap));
    /* The hover wash reaches a little past the text, without moving it. */
    padding: 0 calc(var(--icon-gap) * 2 / 3);
    margin: 0 calc(var(--icon-gap) * -2 / 3);
    border-radius: var(--icon-gap);
    font-size: var(--glance-fs);
    line-height: 1;
    white-space: nowrap;
    text-align: left;
  }
  .ln :global(.gg) {
    color: var(--text-dim);
  }
  .ln b {
    font-weight: 500;
    min-width: 0;
    flex: 0 1 auto;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .ln .cd {
    flex: none;
    color: var(--text-dim);
    font-variant-numeric: tabular-nums;
  }
  .ln .off {
    flex: none;
    margin-left: auto;
    color: var(--text-dim);
    font-size: var(--fs-date-stacked);
  }
  .ln.soon .cd,
  .ln.soon :global(.gg) {
    color: var(--soon);
    font-weight: 600;
  }
  .ln.empty b {
    color: var(--text-dim);
    font-weight: 400;
  }

  /* Vertical: two tiles under the clock, after a separator like Status's. */
  .tiles {
    display: flex;
    flex-direction: column;
    align-items: center;
    align-self: stretch;
    gap: var(--icon-gap);
  }
  .sep {
    height: 1px;
    align-self: stretch;
    margin: 0 var(--icon-gap);
    margin-bottom: calc(var(--group-gap) - var(--icon-gap));
    background: var(--separator);
  }
  .vt {
    --glyph-size: var(--glance-glyph-tile);
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: calc(var(--icon-gap) / 3);
    box-sizing: border-box;
    width: var(--glance-tile);
    height: var(--glance-tile);
    padding: 0;
    border-radius: calc(var(--glance-tile) / 4);
  }
  .vt :global(.gg) {
    color: var(--text-dim);
  }
  .vt .lbl {
    max-width: var(--glance-tile);
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font: 500 var(--fs-date-stacked) / 1 var(--font);
    font-variant-numeric: tabular-nums;
  }
  .vt.soon .lbl,
  .vt.soon :global(.gg) {
    color: var(--soon);
    font-weight: 600;
  }
  .vt.empty .lbl {
    color: var(--text-dim);
    font-weight: 400;
  }
</style>
