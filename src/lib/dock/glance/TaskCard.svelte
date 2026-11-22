<script lang="ts">
  // The task card (SPEC-M3 #3, #5; STYLE "Glances"): "Now" with the Auto / Chosen chip, the active task (due ·
  // importance as 5 dots · estimate), "Up next" with three runner-ups (Choose on hover, "format?" where the notes
  // line didn't parse), and Back to auto when Chosen. Choose and Back to auto call T23's commands; the new state
  // arrives as a `glance` event.
  import { glanceBackToAuto, glanceChooseTask, type Glance, type TaskView } from "$lib/ipc/glance";
  import { taskMeta } from "./format";

  let { glance, now }: { glance: Glance; now: Date } = $props();
  const chosen = $derived(glance.pick === "chosen");
  const meta = (t: TaskView) => taskMeta(t, now);

  function choose(id: string) {
    glanceChooseTask(id).catch((e) => console.warn("choose task:", e));
  }
  function backToAuto() {
    glanceBackToAuto().catch((e) => console.warn("back to auto:", e));
  }
</script>

{#snippet metaLine(t: TaskView)}
  {@const m = meta(t)}
  <span class="meta">
    {m.due} ·
    <span class="imp" role="img" aria-label={`importance ${m.importance} of 5`}>
      {#each [1, 2, 3, 4, 5] as i (i)}<i class:on={i <= m.importance}></i>{/each}
    </span>
    · {m.estimate}{#if !m.formatOk}&nbsp;· <span class="fmt">format?</span>{/if}
  </span>
{/snippet}

{#if glance.connected === "no"}
  <div class="ch"><span>Tasks</span></div>
  <div class="row static">
    <div class="tx"><b>Connect Google</b><span>in the dock menu, for events and tasks</span></div>
  </div>
{:else if !glance.task}
  <div class="ch"><span>Tasks</span><span class="mode">Auto</span></div>
  <div class="row static">
    <div class="tx"><b>No tasks</b><span>nothing open in any list</span></div>
  </div>
{:else}
  <div class="ch"><span>Now</span><span class="mode" class:chosen>{chosen ? "Chosen" : "Auto"}</span></div>
  <div class="row active static">
    <span class="tcheck"></span>
    <span class="tx"><b>{glance.task.title}</b>{@render metaLine(glance.task)}</span>
  </div>
  {#if glance.runnersUp.length}
    <div class="div"></div>
    <div class="ch"><span>Up next</span></div>
    {#each glance.runnersUp.slice(0, 3) as t (t.id)}
      <div class="row">
        <span class="tcheck"></span>
        <span class="tx"><b>{t.title}</b>{@render metaLine(t)}</span>
        <button class="choose" type="button" onclick={() => choose(t.id)}>Choose</button>
      </div>
    {/each}
  {/if}
  <div class="foot">
    {#if chosen}
      <span>Shown until done in Google Tasks</span>
      <button class="link" type="button" onclick={backToAuto}>Back to auto</button>
    {:else}
      <span>Auto: most pressing first</span>
    {/if}
  </div>
{/if}
{#if glance.connected === "offline"}
  <div class="foot"><span>offline: showing the last update</span></div>
{/if}
