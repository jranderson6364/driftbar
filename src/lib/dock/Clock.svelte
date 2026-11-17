<script lang="ts">
  // Dock slot 1: the clock (SPEC #8). Owned by T05. T02 moved T01's clock here unchanged (time · date);
  // T05 adds the date-on-hover and the calendar flyout. Keeps its own minute timer.
  import { onMount } from "svelte";
  import { formatDate, formatTime, msUntilNextMinute } from "$lib/clock";

  let now = $state(new Date());

  onMount(() => {
    let timer: ReturnType<typeof setTimeout>;
    const tick = () => {
      now = new Date();
      timer = setTimeout(tick, msUntilNextMinute(now));
    };
    timer = setTimeout(tick, msUntilNextMinute(now));
    return () => clearTimeout(timer);
  });
</script>

<span class="clock">{formatTime(now)}</span>
<span class="sep"></span>
<span class="date">{formatDate(now)}</span>

<style>
  .clock {
    font: 600 var(--fs-clock) var(--font-display);
    font-variant-numeric: tabular-nums;
  }
  .date {
    font-size: var(--fs-small);
    color: var(--text-dim);
    font-variant-numeric: tabular-nums;
  }
  .sep {
    width: 1px;
    align-self: stretch;
    margin: 6px 0;
    background: var(--separator);
  }
</style>
