<script lang="ts">
  // The glance hover card window (`card`, STYLE "Glances"): route stub by T23, owned by T26. Hidden at launch; card.rs
  // places it beside the dock. It receives the `glance` event (glance.rs emits to dock and card). The ready report
  // proves the window's capability lets it listen (tauri.conf.json, capability "card").
  import "../../styles/tokens.css";
  import { onMount } from "svelte";
  import { windowReady } from "$lib/ipc";
  import { onGlance } from "$lib/ipc/glance";

  onMount(() => {
    let unlisten: (() => void) | undefined;
    onGlance(() => {})
      .then((u) => {
        unlisten = u;
        void windowReady("card (listen ok)");
      })
      .catch((e) => void windowReady(`card (listen failed: ${e})`));
    return () => unlisten?.();
  });
</script>

<p>card</p>

<style>
  :global(html),
  :global(body) {
    margin: 0;
    background: transparent;
    font-family: var(--font);
    color: var(--text);
  }
</style>
