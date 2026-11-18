<script lang="ts">
  // Pill contents (SPEC #2, STYLE "Pill"): the clock, plus a 3-bar "playing" glyph while media plays
  // (T05 request). The attention dot comes with notifications in milestone 3.
  // T16: the vertical pill (STYLE "Vertical dock"): --pill-w-vertical wide, the hour over the minutes, the bars below.
  import { getContext, onMount } from "svelte";
  import { formatTime } from "$lib/clock";
  import { splitTime } from "$lib/dock/clockFormat";
  import { mediaGet, onMediaChanged } from "$lib/ipc/widgets";
  import { ORIENTATION_CONTEXT, type OrientationContext } from "$lib/dockState";

  let { now }: { now: Date } = $props();
  const o = getContext<OrientationContext | undefined>(ORIENTATION_CONTEXT);
  const vertical = $derived(o?.current === "vertical");
  const parts = $derived(splitTime(formatTime(now)));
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

<div class="pill" class:v={vertical}>
  {#if vertical}
    <span class="clock digits" aria-label={formatTime(now)}><span>{parts.hour}</span><span>{parts.minutes}</span></span>
  {:else}
    <span class="clock">{formatTime(now)}</span>
  {/if}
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
  .v {
    flex-direction: column;
    width: var(--pill-w-vertical);
    height: auto;
    padding: var(--pill-pad-vertical);
  }
  .digits {
    display: flex;
    flex-direction: column;
    align-items: center;
    line-height: var(--lh-stacked);
  }
</style>
