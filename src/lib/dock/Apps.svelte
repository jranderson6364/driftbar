<script lang="ts">
  // Dock slot: pins, divider, open apps (SPEC #4, #5; DECISIONS #6; STYLE "App icons", "Running indicator").
  // Owned by T03. Click: launch / focus the most recent window / minimize it if it's in front. Hover: the
  // app's windows by title (a native tooltip; the dock window is clipped to the capsule, so nothing drawn in
  // the page can show above it). Right-click: the native app menu (windows, pin/unpin, quit). Drag a pin to
  // reorder (saved to config).
  // T16: vertical, the same items in a column; run dots on the inner side (away from the screen edge), the foreground
  // bar turned to 4 x 12; drag-reorder along the column.
  // T25: the pinned Claude and Codex icons carry the AI usage gauge badge (STYLE "Glances", B; SPEC-M3 #6) and a second
  // tooltip line. Matched by the pin's id (usageAppFor), never by window title.
  import { getContext, onMount } from "svelte";
  import { ORIENTATION_CONTEXT, type OrientationContext } from "$lib/dockState";
  import {
    appsLaunch,
    appsMenu,
    appsPins,
    appsSetPins,
    clickAction,
    dockItems,
    DRAG_THRESHOLD_PX,
    dragEnd,
    dropIndex,
    iconUrl,
    indicator,
    movePin,
    onAppsChanged,
    onWindowListChanged,
    tooltipText,
    windowListFocus,
    windowListGet,
    windowListMinimize,
    type AppEntry,
    type AppWindows,
    type DockItem,
  } from "$lib/ipc/apps";
  import { aiUsageGet, onAiUsage, usageAppFor, usageView, type AiUsage, type UsageApp } from "$lib/ipc/usage";
  import UsageBadge from "./UsageBadge.svelte";

  const o = getContext<OrientationContext | undefined>(ORIENTATION_CONTEXT);
  const vertical = $derived(o?.current === "vertical");
  // The inner side: right of the icons on the left edge, left of them on the right edge (and by default).
  const innerRight = $derived(o?.edge === "left");
  let pins = $state<AppEntry[]>([]);
  let groups = $state<AppWindows[]>([]);
  let icons = $state<Record<string, string | null>>({});
  const view = $derived(dockItems(pins, groups));
  // AI usage per app, and the time its tooltip text is computed for (set on pointerenter and when a state arrives).
  let usage = $state<Partial<Record<UsageApp, AiUsage>>>({});
  let usageNow = $state(Date.now());
  const usageOf = (item: DockItem) => {
    const app = usageAppFor(item.id);
    return app ? usageView(usage[app], usageNow) : null;
  };

  // Load each icon once (blob: URLs, cached in ipc/apps.ts).
  $effect(() => {
    for (const item of [...view.pinned, ...view.running]) {
      const path = item.iconPath;
      if (path && !(path in icons)) {
        icons[path] = null;
        void iconUrl(path).then((url) => (icons[path] = url));
      }
    }
  });

  onMount(() => {
    let alive = true;
    const unlisten: Array<() => void> = [];
    const loadPins = () => appsPins().then((p) => alive && !drag && (pins = p), (e) => console.error("apps_pins", e));
    void loadPins();
    void windowListGet().then((g) => alive && (groups = g), (e) => console.error("window_list_get", e));
    void onAppsChanged(() => void loadPins()).then((u) => (alive ? unlisten.push(u) : u()));
    void onWindowListChanged((g) => (groups = g)).then((u) => (alive ? unlisten.push(u) : u()));
    // Subscribe first, then read the last state; an event that arrived meanwhile is newer, so it is kept.
    void onAiUsage((u) => {
      usage[u.app] = u;
      usageNow = Date.now();
    })
      .then((u) => (alive ? unlisten.push(u) : u()))
      .then(() => aiUsageGet())
      .then(
        (list) => {
          if (!alive) return;
          for (const u of list) usage[u.app] ??= u;
          usageNow = Date.now();
        },
        (e) => console.error("ai_usage_get", e),
      );
    return () => {
      alive = false;
      unlisten.forEach((u) => u());
    };
  });

  async function activate(item: DockItem) {
    // Decide on a fresh list (the backend re-reads the foreground), not on the last event: a missed
    // foreground event must never turn "focus" into "minimize".
    let group = item.group;
    try {
      const fresh = await windowListGet();
      groups = fresh;
      group = fresh.find((g) => g.appId === item.id && g.windows.length > 0) ?? null;
    } catch (e) {
      console.error("window_list_get", e);
    }
    const action = clickAction(group);
    try {
      if (action.kind === "launch") await appsLaunch(item.id);
      else if (action.kind === "focus") await windowListFocus(action.hwnd);
      else await windowListMinimize(action.hwnd);
    } catch (e) {
      console.error(`${action.kind} ${item.name}`, e);
    }
  }

  async function openMenu(e: MouseEvent, item: DockItem) {
    e.preventDefault();
    e.stopPropagation(); // not the dock's own menu as well
    const surface = (e.currentTarget as HTMLElement).closest(".surface");
    try {
      await appsMenu(item.id); // resolves when the native menu closes
    } catch (err) {
      console.error("apps_menu", err);
    }
    // The modal menu swallows pointerleave. If the pointer is elsewhere now, let the dock start its collapse
    // delay, as +page.svelte does after its own menu.
    if (surface && !surface.matches(":hover")) surface.dispatchEvent(new PointerEvent("pointerleave"));
  }

  // Drag to reorder pins: a press that moves past the threshold becomes a drag (pointer capture); the order
  // updates live and is saved on release. The click that follows a drag is swallowed.
  // Along the row, or down the column when vertical (the axis is fixed for the drag).
  type Drag = { pointerId: number; axis: "x" | "y"; startX: number; from: number; centers: number[]; ids: string[]; start: AppEntry[]; active: boolean; at: number };
  let drag: Drag | null = null;
  let swallowClick = false;
  let pinEls: HTMLElement[] = $state([]);

  function onPointerDown(e: PointerEvent, index: number) {
    if (e.button !== 0) return;
    // Only the current pins: bind:this leaves null slots behind when a pin is removed (seen live: unpinning
    // the last pin made the next drag throw here).
    const els = pins.map((_, i) => pinEls[i]);
    if (els.some((el) => !el)) return;
    const axis = vertical ? "y" : "x";
    const centers = els.map((el) => {
      const r = el.getBoundingClientRect();
      return axis === "y" ? r.top + r.height / 2 : r.left + r.width / 2;
    });
    drag = { pointerId: e.pointerId, axis, startX: axis === "y" ? e.clientY : e.clientX, from: index, centers, ids: pins.map((p) => p.id), start: pins.slice(), active: false, at: index };
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }

  function onPointerMove(e: PointerEvent) {
    if (!drag || e.pointerId !== drag.pointerId) return;
    const at = drag.axis === "y" ? e.clientY : e.clientX;
    if (!drag.active && Math.abs(at - drag.startX) < DRAG_THRESHOLD_PX) return;
    drag.active = true;
    const to = dropIndex(at, drag.centers, drag.from);
    if (to !== drag.at) {
      drag.at = to;
      const byId = new Map(pins.map((p) => [p.id, p]));
      pins = movePin(drag.ids, drag.from, to).map((id) => byId.get(id)!);
    }
  }

  // Release saves the new order and swallows the click that follows; a cancel (capture lost, touch
  // cancelled) puts the order back and swallows nothing, because no click follows it (dragEnd in ipc/apps.ts).
  function endDrag(e: PointerEvent, how: "up" | "cancel") {
    if (!drag || e.pointerId !== drag.pointerId) return;
    const d = drag;
    drag = null;
    const end = dragEnd(how, d.active, d.at !== d.from);
    if (end.swallowClick) swallowClick = true;
    if (end.restore) pins = d.start;
    if (end.save) {
      appsSetPins(pins.map((p) => p.id)).catch((err) => {
        console.error("apps_set_pins", err);
        void appsPins().then((p) => (pins = p));
      });
    }
  }

  function onClick(item: DockItem) {
    if (swallowClick) {
      swallowClick = false;
      return;
    }
    void activate(item);
  }
</script>

{#snippet icon(item: DockItem)}
  {@const url = item.iconPath ? icons[item.iconPath] : null}
  {#if url}
    <img src={url} alt="" draggable="false" />
  {:else}
    <span class="placeholder">{item.name.slice(0, 1)}</span>
  {/if}
  {@const ind = indicator(item.group)}
  {#if ind !== "none"}
    <span class="run {ind}"></span>
  {/if}
{/snippet}

{#if view.pinned.length + view.running.length > 0}
  <div class="apps" class:v={vertical} class:inner-right={innerRight}>
    {#each view.pinned as item, i (item.id)}
      {@const u = usageOf(item)}
      <button
        class="app"
        bind:this={pinEls[i]}
        title={u ? `${tooltipText(item)}\n${u.line}` : tooltipText(item)}
        aria-label={item.name}
        onpointerenter={() => u && (usageNow = Date.now())}
        onclick={() => onClick(item)}
        oncontextmenu={(e) => openMenu(e, item)}
        onpointerdown={(e) => onPointerDown(e, i)}
        onpointermove={onPointerMove}
        onpointerup={(e) => endDrag(e, "up")}
        onpointercancel={(e) => endDrag(e, "cancel")}
      >
        {@render icon(item)}
        {#if u?.badge}
          <UsageBadge view={u.badge} />
        {/if}
      </button>
    {/each}
    {#if view.pinned.length > 0 && view.running.length > 0}
      <span class="divider"></span>
    {/if}
    {#each view.running as item (item.id)}
      <button class="app" title={tooltipText(item)} aria-label={item.name} onclick={() => onClick(item)} oncontextmenu={(e) => openMenu(e, item)}>
        {@render icon(item)}
      </button>
    {/each}
  </div>
{/if}

<style>
  .apps {
    display: inline-flex;
    align-items: center;
    align-self: stretch;
    gap: var(--icon-gap);
  }
  .app {
    position: relative;
    display: grid;
    place-items: center;
    width: var(--icon-hit);
    height: var(--icon-hit);
    padding: 0;
    border: 0;
    border-radius: 50%;
    background: transparent;
    color: var(--text);
    font: inherit;
    outline: none;
    touch-action: none;
  }
  .app:hover {
    background: var(--hover);
  }
  .app img,
  .placeholder {
    width: var(--icon);
    height: var(--icon);
    transition: transform var(--t-hover) var(--ease);
  }
  .app:hover img,
  .app:hover .placeholder {
    transform: scale(var(--hover-scale));
  }
  .placeholder {
    display: grid;
    place-items: center;
    border-radius: 50%;
    background: var(--control);
    font-size: var(--fs-label);
    font-weight: 500;
  }
  /* Running indicator (STYLE): a dot 4 px below the icon; the app in front gets a 12 x 4 bar instead.
     Sizes: --run-dot, --run-gap, --run-bar-w (tokens.css). */
  .run {
    position: absolute;
    left: 50%;
    top: calc(50% + var(--icon) / 2 + var(--run-gap));
    width: var(--run-dot);
    height: var(--run-dot);
    border-radius: calc(var(--run-dot) / 2);
    transform: translateX(-50%);
    background: var(--text-dim);
  }
  .run.bar {
    width: var(--run-bar-w);
    background: var(--text);
  }
  /* Same 1 px separator as between the dock's groups (Clock.svelte). */
  .divider {
    width: 1px;
    align-self: stretch;
    margin: 6px 0;
    background: var(--separator);
  }
  /* Vertical (option B's main capsule). */
  .v {
    flex-direction: column;
    /* The pair can't outgrow the window box (T14: at most boxHeight - 16). The page caps the column's height; then
       the apps list shrinks and scrolls with the wheel, so media and search stay on screen. The list reaches the
       capsule's sides (negative margin, padding back) so the run dots outside the hit area aren't clipped. */
    flex: 0 1 auto;
    min-height: 0;
    overflow-y: auto;
    overflow-x: hidden;
    scrollbar-width: none;
    margin: 0 calc((var(--icon-hit) - var(--dock-w-vertical)) / 2);
    padding: 0 calc((var(--dock-w-vertical) - var(--icon-hit)) / 2);
  }
  /* The list scrolls; its items keep their size. */
  .v > * {
    flex-shrink: 0;
  }
  .v .divider {
    width: auto;
    height: 1px;
    margin: 0 6px;
  }
  /* Run dots on the inner side, centred on the icon, --run-gap from it; the foreground bar is --run-dot x --run-bar-w. */
  .v .run {
    top: 50%;
    left: calc((var(--icon-hit) - var(--icon)) / 2 - var(--run-gap) - var(--run-dot));
    transform: translateY(-50%);
  }
  .v.inner-right .run {
    left: auto;
    right: calc((var(--icon-hit) - var(--icon)) / 2 - var(--run-gap) - var(--run-dot));
  }
  .v .run.bar {
    width: var(--run-dot);
    height: var(--run-bar-w);
  }
</style>
