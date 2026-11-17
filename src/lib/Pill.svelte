<script lang="ts">
  // Pill contents (SPEC #2, STYLE "Pill"): the clock, plus a 3-bar "playing" glyph while media plays
  // (T05 request). The attention dot comes with notifications in milestone 3.
  import { onMount } from "svelte";
  import { formatTime } from "$lib/clock";
  import { mediaGet, onMediaChanged } from "$lib/ipc/widgets";

  let { now }: { now: Date } = $props();
  let playing = $state(false);

  onMount(() => {
    let unlisten: (() => void) | undefined;
    let alive = true;
    onMediaChanged((m) => (playing = m?.status === "playing")).then((u) => {
      if (alive) unlisten = u;
      else u();
    });
    mediaGet()
      .then((m) => (playing = m?.status === "playing"))
      .catch(() => {});
    return () => {
      alive = false;
      unlisten?.();
    };
  });
</script>

<div class="pill">
  <span class="clock">{formatTime(now)}</span>
  {#if playing}
    <span class="bars" aria-label="Playing"><i></i><i></i><i></i></span>
  {/if}
</div>

<style>
  .pill {
    display: inline-flex;
    align-items: center;
    gap: var(--icon-gap);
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
  /* Static bars: nothing animates at rest (CPU target). */
  .bars {
    display: inline-flex;
    align-items: flex-end;
    gap: 2px;
    height: 10px;
  }
  .bars i {
    display: block;
    width: 2px;
    border-radius: 1px;
    background: var(--text-dim);
  }
  .bars i:nth-child(1) { height: 40%; }
  .bars i:nth-child(2) { height: 100%; }
  .bars i:nth-child(3) { height: 65%; }
</style>
