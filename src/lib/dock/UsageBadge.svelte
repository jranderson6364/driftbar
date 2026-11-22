<script lang="ts">
  // T25: the AI usage gauge badge (STYLE "Glances", usage B; SPEC-M3 #6, 5-hour window only). A --usage-badge glass
  // chip (the now-playing badge's chip) on the icon's top outer corner, the same corner in the vertical dock, holding a
  // --usage-donut donut: filled by the share left, --usage-low at ≤ 20%, only the empty track at 0. It never takes a
  // click or hover from the icon (pointer-events: none). The parent hides it when usage is unavailable.
  // Geometry from the T20 board (docs/style/glance-board.html, B): r 3.5 and stroke 3 in a 10-unit box.
  import type { UsageBadgeView } from "$lib/ipc/usage";

  let { view }: { view: UsageBadgeView } = $props();
</script>

<span class="um" class:low={view.low} aria-hidden="true">
  <svg viewBox="0 0 10 10">
    <circle class="trk" cx="5" cy="5" r="3.5" />
    {#if view.pct > 0}
      <circle class="lvl" cx="5" cy="5" r="3.5" pathLength="100" stroke-dasharray="{view.pct} 100" transform="rotate(-90 5 5)" />
    {/if}
  </svg>
</span>

<style>
  .um {
    position: absolute;
    top: calc((var(--icon-hit) - var(--icon)) / 2 - var(--np-badge-out));
    right: calc((var(--icon-hit) - var(--icon)) / 2 - var(--np-badge-out));
    display: grid;
    place-items: center;
    width: var(--usage-badge);
    height: var(--usage-badge);
    border-radius: 50%;
    background: var(--dock-glass-top);
    pointer-events: none;
  }
  svg {
    width: var(--usage-donut);
    height: var(--usage-donut);
  }
  circle {
    fill: none;
    stroke-width: 3;
  }
  .trk {
    stroke: var(--usage-track);
  }
  .lvl {
    stroke: var(--text);
    stroke-linecap: butt;
  }
  .low .lvl {
    stroke: var(--usage-low);
  }
</style>
