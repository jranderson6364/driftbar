<script lang="ts">
  // The event card (SPEC-M3 #2; STYLE "Glances"): the next three events (time, title, relative time). A click opens
  // the event in Google Calendar, in Chrome when the capability allows it (handoff request), else the default browser.
  import { openUrl } from "@tauri-apps/plugin-opener";
  import type { Glance } from "$lib/ipc/glance";
  import { eventRows } from "./format";

  let { glance, now }: { glance: Glance; now: Date } = $props();
  const rows = $derived(eventRows(glance, now));

  async function open(link: string) {
    if (!link) return;
    try {
      await openUrl(link, "chrome");
    } catch {
      // opener:default only allows the default app (tauri.conf.json, capability "card").
      openUrl(link).catch((e) => console.warn("open event:", e));
    }
  }
</script>

{#if glance.connected === "no"}
  <div class="ch"><span>Calendar</span></div>
  <div class="row static">
    <div class="tx"><b>Connect Google</b><span>in the dock menu, for events and tasks</span></div>
  </div>
{:else if rows.length === 0}
  <div class="ch"><span>Next events</span></div>
  <div class="row static">
    <div class="tx"><b>No events</b><span>nothing timed in the next 7 days</span></div>
  </div>
{:else}
  <div class="ch"><span>Next events</span><span>opens in Google Calendar</span></div>
  {#each rows as r (r.id)}
    <button class="row" class:soon={r.soon} type="button" onclick={() => open(r.link)}>
      <span class="tm">{r.top}<span>{r.bottom}</span></span>
      <span class="tx"><b>{r.title}</b></span>
      <span class="rel">{r.rel}</span>
    </button>
  {/each}
{/if}
{#if glance.connected === "offline"}
  <div class="foot"><span>offline: showing the last update</span></div>
{/if}
