<script lang="ts">
  // The glance glyphs (T20's board): calendar, task (a ticked circle) and link (Connect Google). Line art in
  // currentColor; the size comes from the parent (--glance-glyph in the stack, --glance-glyph-tile in the tiles).
  let { name }: { name: "cal" | "task" | "link" } = $props();
</script>

<svg class="gg" viewBox="0 0 16 16" aria-hidden="true">
  {#if name === "cal"}
    <rect x="2" y="3" width="12" height="11" rx="2.5" />
    <path d="M2 6.5h12M5.5 1.5v3M10.5 1.5v3" />
  {:else if name === "task"}
    <circle cx="8" cy="8" r="6" />
    <path d="M5.5 8.2l1.7 1.7 3.3-3.6" />
  {:else}
    <path d="M6.5 9.5l3-3M5 7.5L3.8 8.7a2.5 2.5 0 0 0 3.5 3.5L8.5 11M11 8.5l1.2-1.2a2.5 2.5 0 0 0-3.5-3.5L7.5 5" />
  {/if}
</svg>

<style>
  .gg {
    width: var(--glyph-size, var(--glance-glyph));
    height: var(--glyph-size, var(--glance-glyph));
    flex: none;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.8;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
</style>
