<script lang="ts">
  // Dock slot 1: the clock (SPEC #8). Owned by T05. T09: the time stacked over the short date, always
  // visible at a fixed width (tabular numbers), so the dock never changes width. Hover shows the full date as a
  // tooltip; click opens Windows' Notification Center with the calendar (status_open "calendar").
  // Keeps its own minute timer (msUntilNextMinute) and re-checks the minute when the window becomes visible
  // again, because a hidden WebView throttles timers.
  // T16: vertical (the info island), the time over "Nov 17" in a 6ch slot; the weekday is in the tooltip.
  import { getContext, onMount } from "svelte";
  import { formatDate, formatTime, msUntilNextMinute } from "$lib/clock";
  import { formatLongDate, formatShortDate, minuteChanged } from "./clockFormat";
  import { statusOpen } from "$lib/ipc/widgets";
  import { ORIENTATION_CONTEXT, type OrientationContext } from "$lib/dockState";

  const o = getContext<OrientationContext | undefined>(ORIENTATION_CONTEXT);
  const vertical = $derived(o?.current === "vertical");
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

<button class="clock-group" class:v={vertical} type="button" title={formatLongDate(now)} aria-label={`${formatTime(now)}, ${formatLongDate(now)}. Open calendar`} onclick={open}>
  <span class="clock">{formatTime(now)}</span>
  <span class="date">{vertical ? formatShortDate(now) : formatDate(now)}</span>
</button>

<style>
  /* T09: the time stacked over the date, both centred in the dock height; no separator. The slot is exactly the date
     line's fixed width (the wider of the two), and the time is centred inside it, so 9:59 -> 10:00 and the daily date
     change never resize the dock. Widths are tokens; tokens.test.ts checks the longest strings fit them. */
  .clock-group {
    display: inline-flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    align-self: stretch;
    gap: 0;
    padding: 0;
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
    line-height: var(--lh-stacked);
    cursor: default;
    outline: none;
  }
  .clock {
    min-width: var(--clock-time-w);
    text-align: center;
    font: 600 var(--fs-clock-stacked) / var(--lh-stacked) var(--font-display);
    font-variant-numeric: tabular-nums;
  }
  .date {
    width: var(--clock-date-w);
    text-align: center;
    font-size: var(--fs-date-stacked);
    color: var(--text-dim);
    font-variant-numeric: tabular-nums;
  }
  /* Vertical: the island's top slot, no longer stretched to the dock height. */
  .v {
    align-self: center;
  }
  .v .date {
    width: var(--clock-date-w-vertical);
  }
</style>
