<script lang="ts">
  // Dock slot: Wi-Fi, volume and battery (SPEC #9). Owned by T05. Event-driven: one read at mount, then the
  // backend's status-changed events (no polling). Each indicator has a fixed size (tabular, fixed-width percent),
  // so a change never moves the dock. Absent parts (no Wi-Fi adapter, no battery) render no node at all.
  // Clicks: Wi-Fi → Quick Settings Wi-Fi list, volume → Quick Settings sound page, battery → Quick Settings.
  // T16: vertical (the info island), stacked under a horizontal separator; the battery % goes under its glyph.
  import { getContext, onMount } from "svelte";
  import { ORIENTATION_CONTEXT, type OrientationContext } from "$lib/dockState";
  import { batteryView, follow, onStatusChanged, statusGet, statusOpen, volumeView, wifiView, type Status, type StatusKind } from "$lib/ipc/widgets";

  const o = getContext<OrientationContext | undefined>(ORIENTATION_CONTEXT);
  const vertical = $derived(o?.current === "vertical");
  let status = $state<Status | null>(null);

  onMount(() => {
    let unlisten: (() => void) | undefined;
    let gone = false;
    follow(statusGet, onStatusChanged, (s) => (status = s)).then((u) => (gone ? u() : (unlisten = u)));
    return () => {
      gone = true;
      unlisten?.();
    };
  });

  const wifi = $derived(status?.wifi ? wifiView(status.wifi) : null);
  const volume = $derived(status?.volume ? volumeView(status.volume) : null);
  const battery = $derived(status?.battery ? batteryView(status.battery) : null);

  function open(kind: StatusKind) {
    statusOpen(kind).catch((e) => console.warn(`${kind} flyout:`, e));
  }
</script>

{#if wifi || volume || battery}
  <div class="status" class:v={vertical}>
    <span class="sep"></span>

    {#if wifi}
      <button class="ind tone-{wifi.tone}" type="button" title={wifi.aria} aria-label={wifi.aria} onclick={() => open("wifi")}>
        <svg viewBox="0 0 24 24" aria-hidden="true">
          <circle cx="12" cy="19" r="1.7" class="fillable" class:on={wifi.bars >= 1} />
          <path d="M8.46 15.46a5 5 0 0 1 7.08 0" class:on={wifi.bars >= 2} />
          <path d="M5.64 12.64a9 9 0 0 1 12.72 0" class:on={wifi.bars >= 3} />
          <path d="M2.81 9.81a13 13 0 0 1 18.38 0" class:on={wifi.bars >= 4} />
          {#if !wifi.connected}<path d="M4 4l16 16" class="on" />{/if}
        </svg>
      </button>
    {/if}

    {#if volume}
      <button class="ind" type="button" title={volume.aria} aria-label={volume.aria} onclick={() => open("volume")}>
        <svg viewBox="0 0 24 24" aria-hidden="true">
          <path d="M3.5 9.5h3l4.5-4v13l-4.5-4h-3z" class="body" />
          {#if volume.muted}
            <path d="M15.5 9.5l5 5M20.5 9.5l-5 5" class="on" />
          {:else}
            <path d="M14.5 10a3 3 0 0 1 0 4" class:on={volume.waves >= 1} />
            <path d="M16.8 7.7a6.2 6.2 0 0 1 0 8.6" class:on={volume.waves >= 2} />
            <path d="M19.1 5.4a9.4 9.4 0 0 1 0 13.2" class:on={volume.waves >= 3} />
          {/if}
        </svg>
      </button>
    {/if}

    {#if battery}
      <button class="ind wide tone-{battery.tone}" type="button" title={battery.aria} aria-label={battery.aria} onclick={() => open("battery")}>
        <svg viewBox="0 0 24 24" aria-hidden="true">
          <rect x="1.5" y="7" width="18.5" height="10" rx="2.5" class="outline" />
          <rect x="20.8" y="10" width="1.8" height="4" rx="0.9" class="body" />
          <rect x="3.5" y="9" width={Math.max(0.8, 14.5 * battery.fill)} height="6" rx="1" class="body" class:dim={battery.charging} />
          {#if battery.charging}<path d="M12.2 7.6L8.6 12.6h2.9l-0.9 3.8 3.7-5.2h-2.9z" class="bolt" />{/if}
        </svg>
        <span class="pct" class:tinted={battery.tone === "warn" || battery.tone === "bad"}>{battery.label}</span>
      </button>
    {/if}
  </div>
{/if}

<style>
  .status {
    --status-icon-size: var(--status-icon);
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
  .ind {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: calc(var(--icon-gap) / 2);
    box-sizing: border-box;
    min-width: var(--btn);
    height: var(--btn);
    padding: 0 calc(var(--icon-gap) / 2);
    border: 0;
    border-radius: calc(var(--btn) / 2);
    background: transparent;
    color: var(--text);
    font: inherit;
    cursor: default;
    outline: none;
    transition: background var(--t-hover) var(--ease);
  }
  .ind:hover {
    background: var(--hover);
  }
  .tone-ok {
    color: var(--ok);
  }
  .tone-warn {
    color: var(--warn);
  }
  .tone-bad {
    color: var(--bad);
  }
  svg {
    width: var(--status-icon-size);
    height: var(--status-icon-size);
    flex: none;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  /* Bars and waves that are off stay visible but faint, so the glyph keeps its shape. */
  svg path,
  svg .fillable {
    opacity: 0.3;
  }
  svg .on {
    opacity: 1;
  }
  svg .fillable {
    fill: currentColor;
    stroke: none;
  }
  svg .body {
    fill: currentColor;
    stroke: none;
    opacity: 1;
  }
  svg .body.dim {
    opacity: 0.35;
  }
  svg .outline {
    stroke-width: 1.5;
  }
  svg .bolt {
    fill: currentColor;
    stroke: none;
    opacity: 1;
  }
  .pct {
    /* STYLE: status percent 11.5 px medium; fixed width so 9% → 100% never moves the dock. */
    font-size: var(--fs-small);
    font-weight: 500;
    font-variant-numeric: tabular-nums;
    min-width: 4ch;
    text-align: right;
    color: var(--text);
  }
  .pct.tinted {
    color: inherit;
  }
  /* Vertical: a column under a horizontal separator (the board's info island). */
  .v {
    flex-direction: column;
    align-self: stretch;
  }
  .v .sep {
    width: auto;
    height: 1px;
    align-self: stretch;
    margin: 0 6px;
    margin-bottom: calc(var(--group-gap) - var(--icon-gap));
  }
  .v .ind.wide {
    flex-direction: column;
    height: auto;
    padding: calc(var(--icon-gap) / 2) 0;
    border-radius: calc(var(--btn) / 2);
  }
  .v .pct {
    min-width: 0;
    text-align: center;
  }
</style>
