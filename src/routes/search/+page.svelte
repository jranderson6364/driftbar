<script lang="ts">
  // Search window placeholder (SPEC #6 comes later). T01 only needs it created at startup and hidden,
  // so the RAM/CPU numbers include a second live webview. It reports in so we know it really loaded.
  import "../../styles/tokens.css";
  import { onMount } from "svelte";
  import { windowReady } from "$lib/ipc";

  onMount(() => {
    void windowReady("search");
  });
</script>

<style>
  :global(html),
  :global(body) {
    margin: 0;
    background: transparent;
  }
</style>
