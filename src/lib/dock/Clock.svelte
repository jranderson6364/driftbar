<script lang="ts">
  // Dock slot 1: the clock (SPEC #8). Owned by T05. T01's look is kept: time · separator · short date, always
  // visible at a fixed layout (tabular numbers), so the dock never changes width. Hover shows the full date as a
  // tooltip; click opens Windows' Notification Center with the calendar (status_open "calendar").
  // Keeps its own minute timer (msUntilNextMinute) and re-checks the minute when the window becomes visible
  // again, because a hidden WebView throttles timers.
  import { onMount } from "svelte";
  import { formatDate, formatTime, msUntilNextMinute } from "$lib/clock";
  import { formatLongDate, minuteChanged } from "./clockFormat";
  import { statusOpen } from "$lib/ipc/widgets";

  let now = $state(new Date());

  onMount(() => {
    let timer: ReturnType<typeof setTimeout>;
    const schedule = () => {
      clearTimeout(timer);
      timer = setTimeout(tick, msUntilNextMinute(new Date()));
    };
    const tick = () => {
      now = new Date();
      schedule();
    };
    // After an unhide or a wake: re-render at once if the minute moved, and re-align the timer either way.
    const recheck = () => {
      if (document.visibilityState !== "visible") return;
      if (minuteChanged(now, new Date())) now = new Date();
      schedule();
    };
    schedule();
    document.addEventListener("visibilitychange", recheck);
    window.addEventListener("focus", recheck);
    return () => {
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", recheck);
      window.removeEventListener("focus", recheck);
    };
  });

  function open() {
    statusOpen("calendar").catch((e) => console.warn("calendar flyout:", e));
  }
</script>

<button class="clock-group" type="button" title={formatLongDate(now)} aria-label={`${formatTime(now)}, ${formatLongDate(now)}. Open calendar`} onclick={open}>
  <span class="clock">{formatTime(now)}</span>
  <span class="sep"></span>
  <span class="date">{formatDate(now)}</span>
</button>

<style>
  /* A plain button around T01's three spans: same gap as the dock's own flex gap, so the look is unchanged. */
  .clock-group {
    display: inline-flex;
    align-items: center;
    align-self: stretch;
    gap: var(--group-gap);
    padding: 0;
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
    cursor: default;
    outline: none;
  }
  /* Fixed widths so 9:59 → 10:00 and the date's daily change never resize the dock. `ch` is the width of a
     tabular digit: "10:00" fits in 5ch (the colon is narrower than a digit); the longest short dates
     ("Wed May 30", "Wed Nov 30", about 10ch with the wide W, M, N) fit in 11ch. */
  .clock {
    display: inline-block;
    min-width: 5ch;
    text-align: right;
    font: 600 var(--fs-clock) var(--font-display);
    font-variant-numeric: tabular-nums;
  }
  .date {
    display: inline-block;
    min-width: 11ch;
    text-align: center;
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
