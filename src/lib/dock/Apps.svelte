<script lang="ts">
  // Dock slot: pins, divider, open apps (SPEC #4, #5). Owned by T03. Stub from T02: renders nothing yet (no DOM node, so the dock's flex gap
  // and look are unchanged). Fill it in with the calls from $lib/ipc/apps.ts. Keep a fixed width per STYLE
  // where the task says so; the dock re-measures itself (ResizeObserver in +page.svelte), so any width works.
  import { onMount } from "svelte";
  import { appsList } from "$lib/ipc/apps";
  import { windowReady } from "$lib/ipc";

  // T02 seam check (remove in T03): proves a module-prefixed command routes through lib.rs end to end.
  onMount(() => {
    appsList().then(
      (apps) => void windowReady(`dock (apps_list routed: ${apps.length} apps)`),
      (e) => void windowReady(`dock (apps_list FAILED: ${e})`),
    );
  });
</script>
