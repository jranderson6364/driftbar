<script lang="ts">
  // Dock slot: now playing (SPEC #10, STYLE "Now playing"). Owned by T05. Event-driven: one read at mount, then
  // media-changed events. With no session (or a stopped one) it renders no node at all, separator included,
  // so the dock's flex gap goes too. Fixed layout: 32 px art, a fixed 160 px text column (ellipsized), and three
  // 28 px round buttons, so a track change never changes the dock's width.
  import { onMount } from "svelte";
  import { follow, mediaGet, mediaNext, mediaPlayPause, mediaPrev, mediaView, mergeArt, NO_ART, onMediaChanged, type Media } from "$lib/ipc/widgets";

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
  <div class="np">
    <span class="sep"></span>
    {#if view.art}
      <img class="art" src={view.art} alt="" draggable="false" />
    {:else}
      <span class="art placeholder" aria-hidden="true">
        <svg viewBox="0 0 24 24"><path d="M9 17.5V6.5l10-2v11" /><circle cx="6.5" cy="17.5" r="2.5" /><circle cx="16.5" cy="15.5" r="2.5" /></svg>
      </span>
    {/if}
    <div class="text" title={view.tooltip}>
      <span class="title">{view.title}</span>
      {#if view.artist}<span class="artist">{view.artist}</span>{/if}
    </div>
    <div class="controls">
      <button class="round" type="button" aria-label="Previous track" title="Previous" disabled={!view.canPrev} onclick={() => run("previous", mediaPrev)}>
        <svg viewBox="0 0 24 24" aria-hidden="true"><path class="solid" d="M7 6h2v12H7zM19 6.5v11L10.5 12z" /></svg>
      </button>
      <button class="round" type="button" aria-label={view.toggleLabel} title={view.toggleLabel} onclick={() => run("play/pause", mediaPlayPause)}>
        <svg viewBox="0 0 24 24" aria-hidden="true">
          {#if view.playing}
            <path class="solid" d="M7.5 5.5h3v13h-3zM13.5 5.5h3v13h-3z" />
          {:else}
            <path class="solid" d="M8.5 5.5v13l10-6.5z" />
          {/if}
        </svg>
      </button>
      <button class="round" type="button" aria-label="Next track" title="Next" disabled={!view.canNext} onclick={() => run("next", mediaNext)}>
        <svg viewBox="0 0 24 24" aria-hidden="true"><path class="solid" d="M15 6h2v12h-2zM5 6.5v11l8.5-5.5z" /></svg>
      </button>
    </div>
  </div>
{/if}

<style>
  .np {
    --np-icon-size: var(--status-icon);
    display: inline-flex;
    align-items: center;
    align-self: stretch;
    gap: var(--icon-gap);
  }
  .sep {
    width: 1px;
    align-self: stretch;
    margin: 6px 0;
    margin-right: calc(var(--group-gap) - var(--icon-gap));
    background: var(--separator);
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
  .text {
    display: flex;
    flex-direction: column;
    justify-content: center;
    width: var(--np-text-w);
    flex: none;
    min-width: 0;
    line-height: 1.25;
  }
  .title,
  .artist {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .title {
    font-size: var(--fs-label);
    font-weight: 500;
  }
  .artist {
    font-size: var(--fs-small);
    color: var(--text-dim);
  }
  .controls {
    display: inline-flex;
    align-items: center;
    gap: calc(var(--icon-gap) / 2);
  }
  .round {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: var(--btn);
    height: var(--btn);
    padding: 0;
    border: 0;
    border-radius: 50%;
    background: var(--control);
    color: var(--text);
    cursor: default;
    outline: none;
    transition: background var(--t-hover) var(--ease);
  }
  .round:hover:not(:disabled) {
    background: var(--hover);
  }
  .round:disabled {
    opacity: 0.4;
  }
  svg {
    width: var(--np-icon-size);
    height: var(--np-icon-size);
    fill: none;
    stroke: currentColor;
    stroke-width: 1.8;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .round svg {
    width: calc(var(--np-icon-size) * 0.8);
    height: calc(var(--np-icon-size) * 0.8);
  }
  .solid {
    fill: currentColor;
    stroke: none;
  }
</style>
