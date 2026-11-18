<script lang="ts">
  // Dock slot: now playing (SPEC #10, STYLE "Now playing"). Owned by T05, then T16. Event-driven: one read at mount,
  // then media-changed events. With no session (or a stopped one) it renders no node at all, separator included,
  // so the dock's flex gap goes too.
  // T16, DECISIONS #38 (compact now playing), the same in both orientations: at rest only the album art, with a small
  // playing badge; on hover the slot crossfades in place to previous / play-pause / next. The title and artist are
  // the slot's tooltip. The slot has a fixed size (--np-slot by the art), so neither a track change nor the hover ever
  // changes the dock's size. In place, not a popup: the dock window is clipped to the capsule.
  import { getContext, onMount } from "svelte";
  import { ORIENTATION_CONTEXT, type OrientationContext } from "$lib/dockState";
  import { follow, mediaGet, mediaNext, mediaPlayPause, mediaPrev, mediaView, mergeArt, NO_ART, onMediaChanged, type Media } from "$lib/ipc/widgets";

  const o = getContext<OrientationContext | undefined>(ORIENTATION_CONTEXT);
  const vertical = $derived(o?.current === "vertical");
  let media = $state<Media | null>(null);
  // Events carry artUrl only when the art changes; keep the image we have in between.
  let art = $state(NO_ART);
  const view = $derived(mediaView(media, art.url));

  onMount(() => {
    let unlisten: (() => void) | undefined;
    let gone = false;
    const apply = (m: Media | null) => {
      art = mergeArt(art, m);
      media = m;
    };
    follow(mediaGet, onMediaChanged, apply).then((u) => (gone ? u() : (unlisten = u)));
    return () => {
      gone = true;
      unlisten?.();
    };
  });

  function run(what: string, action: () => Promise<void>) {
    action().catch((e) => console.warn(`media ${what}:`, e));
  }
</script>

{#if view}
  <div class="np" class:v={vertical}>
    <span class="sep"></span>
    <div class="slot" title={view.tooltip}>
      <div class="face" aria-hidden="true">
        {#if view.art}
          <img class="art" src={view.art} alt="" draggable="false" />
        {:else}
          <span class="art placeholder">
            <svg viewBox="0 0 24 24"><path d="M9 17.5V6.5l10-2v11" /><circle cx="6.5" cy="17.5" r="2.5" /><circle cx="16.5" cy="15.5" r="2.5" /></svg>
          </span>
        {/if}
        {#if view.playing}
          <span class="badge"><i></i><i></i><i></i></span>
        {/if}
      </div>
      <div class="controls">
        <button class="skip" type="button" aria-label="Previous track" disabled={!view.canPrev} onclick={() => run("previous", mediaPrev)}>
          <svg viewBox="0 0 24 24" aria-hidden="true"><path class="solid" d="M7 6h2v12H7zM19 6.5v11L10.5 12z" /></svg>
        </button>
        <button class="play" type="button" aria-label={`${view.toggleLabel}: ${view.tooltip}`} onclick={() => run("play/pause", mediaPlayPause)}>
          <svg viewBox="0 0 24 24" aria-hidden="true">
            {#if view.playing}
              <path class="solid" d="M7.5 5.5h3v13h-3zM13.5 5.5h3v13h-3z" />
            {:else}
              <path class="solid" d="M8.5 5.5v13l10-6.5z" />
            {/if}
          </svg>
        </button>
        <button class="skip" type="button" aria-label="Next track" disabled={!view.canNext} onclick={() => run("next", mediaNext)}>
          <svg viewBox="0 0 24 24" aria-hidden="true"><path class="solid" d="M15 6h2v12h-2zM5 6.5v11l8.5-5.5z" /></svg>
        </button>
      </div>
    </div>
  </div>
{/if}

<style>
  .np {
    display: inline-flex;
    align-items: center;
    align-self: stretch;
  }
  .sep {
    width: 1px;
    align-self: stretch;
    margin: 6px 0;
    margin-right: var(--group-gap);
    background: var(--separator);
  }
  /* The fixed footprint: --np-slot along the dock, the art across it. Both faces fill it and crossfade on hover. */
  .slot {
    position: relative;
    width: var(--np-slot);
    height: var(--art);
    flex: none;
  }
  .face,
  .controls {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    transition: opacity var(--t-hover) var(--ease);
  }
  .controls {
    opacity: 0;
  }
  .slot:hover .controls,
  .slot:focus-within .controls {
    opacity: 1;
  }
  .slot:hover .face,
  .slot:focus-within .face {
    opacity: 0;
  }
  .art {
    width: var(--art);
    height: var(--art);
    flex: none;
    border-radius: var(--art-r);
    object-fit: cover;
  }
  .placeholder {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    background: var(--control);
    color: var(--text-dim);
  }
  /* The small playing indicator: three static bars on a chip at the art's corner (nothing animates at rest). */
  .badge {
    position: absolute;
    right: calc((var(--np-slot) - var(--art)) / 2 - var(--np-badge-out));
    bottom: calc(0px - var(--np-badge-out));
    display: inline-flex;
    align-items: flex-end;
    justify-content: center;
    gap: 1px;
    box-sizing: border-box;
    width: var(--np-badge);
    height: var(--np-badge);
    padding: 3px;
    border-radius: 50%;
    background: var(--dock-glass-top);
  }
  .badge i {
    display: block;
    width: 2px;
    border-radius: 1px;
    background: var(--text);
  }
  .badge i:nth-child(1) { height: 45%; }
  .badge i:nth-child(2) { height: 100%; }
  .badge i:nth-child(3) { height: 70%; }
  .controls {
    gap: 0;
  }
  .controls button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    height: 100%;
    padding: 0;
    border: 0;
    border-radius: calc(var(--art) / 2);
    background: transparent;
    color: var(--text);
    cursor: default;
    outline: none;
    transition: background var(--t-hover) var(--ease);
  }
  .controls .skip {
    width: var(--np-skip);
  }
  .controls .play {
    width: var(--art);
    border-radius: 50%;
    background: var(--control);
  }
  .controls button:hover:not(:disabled) {
    background: var(--hover);
  }
  .controls button:disabled {
    opacity: 0.4;
  }
  svg {
    width: var(--status-icon);
    height: var(--status-icon);
    fill: none;
    stroke: currentColor;
    stroke-width: 1.8;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .controls svg {
    width: calc(var(--status-icon) * 0.75);
    height: calc(var(--status-icon) * 0.75);
  }
  .solid {
    fill: currentColor;
    stroke: none;
  }
  /* Vertical: under a horizontal separator; the slot turns 90 degrees (prev above, next below). */
  .np.v {
    flex-direction: column;
  }
  .np.v .sep {
    width: auto;
    height: 1px;
    margin: 0 6px;
    margin-bottom: var(--group-gap);
  }
  .v .slot {
    width: var(--art);
    height: var(--np-slot);
  }
  .v .controls {
    flex-direction: column;
  }
  .v .controls button {
    width: 100%;
  }
  .v .controls .skip {
    height: var(--np-skip);
  }
  .v .controls .play {
    height: var(--art);
  }
  .v .badge {
    right: calc(0px - var(--np-badge-out));
    bottom: calc((var(--np-slot) - var(--art)) / 2 - var(--np-badge-out));
  }
  .v .controls .skip svg {
    transform: rotate(90deg);
  }
</style>
