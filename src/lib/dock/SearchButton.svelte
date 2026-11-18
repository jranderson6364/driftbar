<script lang="ts">
  // Dock slot: the search button (SPEC #6). Owned by T04. A 32 px round button (STYLE "Round buttons") after a
  // group separator. A click opens the search panel above the dock, or closes it if it is open (the backend
  // ignores the click that just closed the panel by blurring it).
  // T16: vertical, the column's last item under a horizontal separator.
  import { getContext, onMount } from "svelte";
  import { hotkeyGet, searchToggle } from "$lib/ipc/search";
  import { ORIENTATION_CONTEXT, type OrientationContext } from "$lib/dockState";

  const o = getContext<OrientationContext | undefined>(ORIENTATION_CONTEXT);
  const vertical = $derived(o?.current === "vertical");

  let hotkey = $state<string | null>(null);

  onMount(() => {
    hotkeyGet().then(
      (h) => (hotkey = h),
      () => {},
    );
  });

  const label = $derived(hotkey ? `Search (${hotkey})` : "Search");

  function click() {
    searchToggle().catch((e) => console.warn("search:", e));
  }
</script>

<div class="search" class:v={vertical}>
  <span class="sep"></span>
  <button class="btn" type="button" title={label} aria-label={label} onclick={click}>
    <svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="10.5" cy="10.5" r="6" /><path d="M15 15l5 5" /></svg>
  </button>
</div>

<style>
  .search {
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
  .btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: var(--btn-search);
    height: var(--btn-search);
    padding: 0;
    border: 0;
    border-radius: 50%;
    background: var(--control);
    color: var(--text);
    cursor: default;
    outline: none;
    transition: background var(--t-hover) var(--ease);
  }
  .btn:hover {
    background: var(--hover);
  }
  svg {
    width: var(--status-icon);
    height: var(--status-icon);
    fill: none;
    stroke: currentColor;
    stroke-width: 1.8;
    stroke-linecap: round;
  }
  .v {
    flex-direction: column;
  }
  .v .sep {
    width: auto;
    height: 1px;
    margin: 0 6px;
    margin-bottom: var(--group-gap);
  }
</style>
