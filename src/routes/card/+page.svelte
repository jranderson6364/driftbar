<script lang="ts">
  // The glance hover card window (`card`, SPEC-M3 #2, #3, #5; STYLE "Glances"). Route by T23, built by T26.
  // Hidden until card.rs shows it. The handshake (cardLink.ts): card.rs sends "card-kind" {seq, kind}; this page renders
  // that card, waits for it to paint and reports "card-painted" {seq, height}; card.rs then sizes the window to the
  // card, places it beside the dock, clips it to the card's rounded rect and shows it without taking focus. A `glance`
  // update while it's open re-reports the height, so the window follows the card.
  // The pointer entering and leaving the card goes to the dock ("card-pointer"), which owns the hide timer.
  import "../../styles/tokens.css";
  import { onMount, tick } from "svelte";
  import { msUntilNextMinute } from "$lib/clock";
  import { windowReady } from "$lib/ipc";
  import { glanceGet, onGlance, type CardKind, type Glance } from "$lib/ipc/glance";
  import { NO_GLANCE } from "$lib/dock/glance/format";
  import { cardPainted, cardPointer, onCardKind } from "$lib/dock/glance/cardLink";
  import { installCardMock } from "$lib/dock/devMock";
  import EventCard from "$lib/dock/glance/EventCard.svelte";
  import TaskCard from "$lib/dock/glance/TaskCard.svelte";

  // Dev only: /card?kind=event|task&glance=<state> shows a card from the dev mock in a plain browser.
  const q = new URLSearchParams(location.search);
  const dev = import.meta.env.DEV && q.has("kind");
  if (dev) installCardMock(q);

  let kind = $state<CardKind>(q.get("kind") === "task" ? "task" : "event");
  let glance = $state<Glance>(NO_GLANCE);
  let now = $state(new Date());
  let seq = 0;
  let cardEl: HTMLDivElement;

  // Report the painted height once the frame is on screen: double rAF, with a timer because a hidden WebView2 may
  // throttle rAF (the window is still hidden here). Whichever fires first wins.
  let reportToken = 0;
  async function report() {
    if (seq === 0) return;
    const token = ++reportToken;
    const mySeq = seq;
    await tick();
    const send = () => {
      if (token !== reportToken) return;
      reportToken++;
      void cardPainted(mySeq, cardEl.offsetHeight);
    };
    requestAnimationFrame(() => requestAnimationFrame(send));
    setTimeout(send, 50);
  }

  onMount(() => {
    // No native acrylic on this window: the tokens' readable CSS tint, as search does.
    document.documentElement.dataset.glass = "css";
    let disposed = false;
    const unlisten: (() => void)[] = [];
    const keep = (p: Promise<() => void>) => p.then((u) => (disposed ? u() : unlisten.push(u)));
    keep(
      onCardKind((e) => {
        seq = e.seq;
        kind = e.kind;
        now = new Date();
        void report();
      }),
    );
    keep(
      onGlance((g) => {
        glance = g;
        void report();
      }),
    )
      .then(() => void windowReady("card (listen ok)"))
      .catch((e) => void windowReady(`card (listen failed: ${e})`));
    glanceGet()
      .then((g) => (glance = g))
      .catch(() => {});

    const enter = () => void cardPointer(true).catch(() => {});
    const leave = () => void cardPointer(false).catch(() => {});
    document.documentElement.addEventListener("pointerenter", enter);
    document.documentElement.addEventListener("pointerleave", leave);

    // Relative times ("in 25 min") move on the minute, like the dock.
    let timer: ReturnType<typeof setTimeout>;
    const minute = () => {
      now = new Date();
      timer = setTimeout(minute, msUntilNextMinute(now));
    };
    timer = setTimeout(minute, msUntilNextMinute(now));
    return () => {
      disposed = true;
      unlisten.forEach((u) => u());
      clearTimeout(timer);
      document.documentElement.removeEventListener("pointerenter", enter);
      document.documentElement.removeEventListener("pointerleave", leave);
    };
  });
</script>

<div class="card" class:dev bind:this={cardEl} role="dialog" aria-label={kind === "event" ? "Next events" : "Tasks"}>
  {#if kind === "event"}
    <EventCard {glance} {now} />
  {:else}
    <TaskCard {glance} {now} />
  {/if}
</div>

<style>
  :global(html),
  :global(body) {
    margin: 0;
    background: transparent;
    font-family: var(--font);
    color: var(--text);
    user-select: none;
    overflow: hidden;
  }
  /* The card: the dock's glass, --tip-r corners, --glance-card-w wide. card.rs clips the window to this rect, so no
     outer shadow (it would be cut off) and no rectangle around it. */
  .card {
    box-sizing: border-box;
    width: var(--glance-card-w);
    padding: calc(var(--tip-gap));
    border-radius: var(--tip-r);
    background: linear-gradient(180deg, var(--dock-glass-top), var(--dock-glass-bottom));
    border: 1px solid var(--rim);
    box-shadow: inset 0 1px 0 var(--rim-inner);
    font-size: var(--fs-small);
    line-height: 1.2;
  }
  /* Dev mock only: room around the card for screenshots. */
  .card.dev {
    margin: var(--group-gap);
  }
  .card :global(.ch) {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--tip-gap);
    padding: calc(var(--icon-gap) / 3) var(--tip-gap) var(--icon-gap);
    font: 600 var(--fs-small) var(--font);
    color: var(--text-dim);
  }
  .card :global(.row) {
    display: flex;
    align-items: center;
    gap: calc(var(--tip-gap) + 2px);
    box-sizing: border-box;
    width: 100%;
    min-height: var(--row-h);
    padding: calc(var(--icon-gap) * 2 / 3) var(--tip-gap);
    border: 0;
    border-radius: var(--tip-gap);
    background: transparent;
    color: var(--text);
    font: inherit;
    text-align: left;
    cursor: default;
    outline: none;
    transition: background var(--t-hover) var(--ease);
  }
  .card :global(.row:not(.static):hover) {
    background: var(--hover);
  }
  .card :global(.row.active) {
    background: var(--control);
  }
  .card :global(.tm) {
    width: calc(var(--icon) + var(--group-gap) + 2px);
    flex: none;
    font: 600 var(--fs-small) var(--font);
    font-variant-numeric: tabular-nums;
    line-height: 1.2;
  }
  .card :global(.tm span) {
    display: block;
    font-weight: 400;
    color: var(--text-dim);
  }
  .card :global(.tx) {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-width: 0;
    line-height: 1.2;
  }
  .card :global(.tx b) {
    font: 500 var(--fs-label) var(--font);
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .card :global(.tx > span) {
    font-size: var(--fs-small);
    color: var(--text-dim);
    font-variant-numeric: tabular-nums;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .card :global(.rel) {
    flex: none;
    font-size: var(--fs-small);
    color: var(--text-dim);
    font-variant-numeric: tabular-nums;
  }
  .card :global(.row.soon .rel) {
    color: var(--soon);
    font-weight: 600;
  }
  .card :global(.div) {
    height: 1px;
    background: var(--separator);
    margin: var(--icon-gap) var(--tip-gap);
  }
  .card :global(.foot) {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: var(--tip-gap);
    padding: var(--icon-gap) var(--tip-gap) calc(var(--icon-gap) / 3);
    font-size: var(--fs-small);
    color: var(--text-dim);
  }
  .card :global(.mode) {
    font: 600 var(--fs-date-stacked) var(--font);
    border-radius: calc(var(--btn) / 2);
    padding: 1px var(--tip-gap);
    background: var(--control);
    color: var(--text);
  }
  .card :global(.mode.chosen) {
    background: var(--text);
    color: var(--dock-glass-top);
  }
  .card :global(.link) {
    font: 600 var(--fs-small) var(--font);
    color: var(--text);
    background: var(--control);
    border: 0;
    border-radius: calc(var(--btn) / 2);
    padding: calc(var(--icon-gap) / 2) var(--tip-gap);
    cursor: default;
    outline: none;
    transition: background var(--t-hover) var(--ease);
  }
  .card :global(.link:hover) {
    background: var(--hover);
  }
  .card :global(.choose:hover) {
    border-color: var(--text-dim);
  }
  /* Choose floats over the row's right end on hover, so a hidden button doesn't take room from the meta line. */
  .card :global(.row) {
    position: relative;
  }
  .card :global(.choose) {
    position: absolute;
    right: var(--tip-gap);
    top: 50%;
    transform: translateY(-50%);
    font: 500 var(--fs-date-stacked) var(--font);
    color: var(--text);
    background: var(--dock-glass-top);
    border: 1px solid var(--separator);
    border-radius: calc(var(--btn) / 2);
    padding: 1px var(--tip-gap);
    opacity: 0;
    cursor: default;
    outline: none;
    transition: opacity var(--t-hover) var(--ease);
  }
  .card :global(.row:hover .choose),
  .card :global(.choose:focus-visible) {
    opacity: 1;
  }
  .card :global(.meta) {
    display: inline-flex;
    align-items: center;
    gap: calc(var(--icon-gap) / 2);
  }
  .card :global(.imp) {
    display: inline-flex;
    gap: calc(var(--imp-dot) / 2);
  }
  .card :global(.imp i) {
    width: var(--imp-dot);
    height: var(--imp-dot);
    border-radius: 50%;
    background: var(--separator);
  }
  .card :global(.imp i.on) {
    background: var(--text);
  }
  .card :global(.fmt) {
    font: 600 var(--fs-date-stacked) var(--font);
    color: var(--warn);
  }
  .card :global(.tcheck) {
    width: var(--glance-glyph-tile);
    height: var(--glance-glyph-tile);
    flex: none;
    box-sizing: border-box;
    border-radius: 50%;
    border: 1.5px solid var(--text-dim);
  }
</style>
