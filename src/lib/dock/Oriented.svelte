<script lang="ts">
  // T16: gives the slots below it a fixed orientation. The page keeps both layouts mounted (the bottom dock's row, and
  // option B's island and column) so the split and merge can crossfade them during a glide; each tree reads its own
  // orientation here, and the screen edge (for the inner side) from the page's context.
  import { getContext, setContext, type Snippet } from "svelte";
  import { ORIENTATION_CONTEXT, type Orientation, type OrientationContext } from "$lib/dockState";

  let { orientation, children }: { orientation: Orientation; children: Snippet } = $props();
  const page = getContext<OrientationContext | undefined>(ORIENTATION_CONTEXT);
  setContext<OrientationContext>(ORIENTATION_CONTEXT, {
    get current() {
      return orientation;
    },
    get edge() {
      return orientation === "vertical" ? (page?.edge ?? null) : null;
    },
  });
</script>

{@render children()}
