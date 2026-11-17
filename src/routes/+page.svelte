<script lang="ts">
  // Skeleton placeholder. The vertical slice replaces this with the dock and pill (SPEC #1, #2).
  import "../styles/tokens.css";
  import { onMount } from "svelte";
  import { formatDate, formatTime, msUntilNextMinute } from "$lib/clock";
  import { appInfo } from "$lib/ipc";

  let now = $state(new Date());
  let version = $state("…");

  onMount(() => {
    appInfo().then((i) => (version = i.version)).catch(() => (version = "no backend"));
    let timer: ReturnType<typeof setTimeout>;
    const tick = () => {
      now = new Date();
      timer = setTimeout(tick, msUntilNextMinute(now));
    };
    timer = setTimeout(tick, msUntilNextMinute(now));
    return () => clearTimeout(timer);
  });
</script>

<main>
  <div class="bar">
    <span class="clock">{formatTime(now)}</span>
    <span class="dim">{formatDate(now)}</span>
    <span class="sep"></span>
    <span class="dim">Driftbar skeleton · v{version}</span>
  </div>
</main>

<style>
  :global(body) {
    /* Skeleton only: the window is opaque until the slice makes it transparent acrylic. */
    color-scheme: light dark;
    background: Canvas;
    margin: 0;
    font-family: var(--font);
    color: var(--text);
  }
  main {
    display: grid;
    place-items: center;
    min-height: 100vh;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: var(--group-gap);
    height: var(--dock-h);
    padding: var(--dock-pad);
    border-radius: var(--dock-r);
    background: linear-gradient(180deg, var(--glass-top), var(--glass-bottom));
    border: 1px solid var(--rim);
    box-shadow: var(--shadow), inset 0 1px 0 var(--rim-inner);
    box-sizing: border-box;
  }
  .clock {
    font: 600 var(--fs-clock) var(--font-display);
    font-variant-numeric: tabular-nums;
  }
  .dim {
    font-size: var(--fs-small);
    color: var(--text-dim);
  }
  .sep {
    width: 1px;
    align-self: stretch;
    margin: 6px 0;
    background: var(--separator);
  }
</style>
