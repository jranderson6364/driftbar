<script lang="ts">
  // Pill contents (SPEC #2, STYLE "Pill"): the clock. The playing glyph and attention dot come with
  // media and notifications in later tasks.
  import { formatTime } from "$lib/clock";

  let { now }: { now: Date } = $props();
</script>

<div class="pill">
  <span class="clock">{formatTime(now)}</span>
</div>

<style>
  .pill {
    display: inline-flex;
    align-items: center;
    box-sizing: border-box;
    height: var(--pill-h);
    padding: var(--pill-pad);
    white-space: nowrap;
  }
  .clock {
    font: 500 var(--fs-label) var(--font);
    font-variant-numeric: tabular-nums;
    color: var(--text);
  }
</style>
