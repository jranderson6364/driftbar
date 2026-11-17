<script lang="ts">
  // The dock window (SPEC #1, #2; STYLE "Halo"). The window stays at full-dock size; the visible glass is
  // a capsule the backend clips the window to (setDockShape), animated between the pill and the dock.
  import "../styles/tokens.css";
  import { onMount } from "svelte";
  import Pill from "$lib/Pill.svelte";
  import { formatDate, formatTime, msUntilNextMinute } from "$lib/clock";
  import { DockController, fadeIn, lerpShape, parseEase, parseMs, parsePx, type Mode, type Shape } from "$lib/dockState";
  import { dockReady, getDockMode, layoutDock, onDockMode, setDockShape, showDockMenu, windowReady } from "$lib/ipc";

  // Last part of an expand/collapse during which the incoming contents fade in (STYLE "Motion").
  const CONTENT_FADE_MS = 80;

  let now = $state(new Date());
  let surface: HTMLDivElement;
  let dockContent: HTMLDivElement;
  let pillContent: HTMLDivElement;

  onMount(() => {
    const css = getComputedStyle(document.documentElement);
    const tok = (name: string) => css.getPropertyValue(name).trim();
    const ease = parseEase(tok("--ease"));
    const tExpand = parseMs(tok("--t-expand"));
    const tCollapse = parseMs(tok("--t-collapse"));
    const full: Shape = { width: dockContent.offsetWidth, height: parsePx(tok("--dock-h")) };
    const pill: Shape = { width: pillContent.offsetWidth, height: parsePx(tok("--pill-h")) };

    let shape: Shape = full;
    let frame = 0;

    const paint = (s: Shape, dockOpacity: number) => {
      shape = s;
      surface.style.width = `${s.width}px`;
      surface.style.height = `${s.height}px`;
      surface.style.left = `${(full.width - s.width) / 2}px`;
      surface.style.borderRadius = `${s.height / 2}px`;
      dockContent.style.opacity = String(dockOpacity);
      pillContent.style.opacity = String(1 - dockOpacity);
      void setDockShape(s.width, s.height);
    };

    // rAF only while a transition runs; nothing ticks at rest.
    const animateTo = (mode: Mode) => {
      cancelAnimationFrame(frame);
      const from = shape;
      const to = mode === "full" ? full : pill;
      const duration = mode === "full" ? tExpand : tCollapse;
      const start = performance.now();
      dockContent.style.opacity = "0";
      pillContent.style.opacity = "0";
      const step = (t: number) => {
        const elapsed = Math.min(duration, t - start);
        const s = lerpShape(from, to, ease(elapsed / duration));
        const incoming = fadeIn(elapsed, duration, CONTENT_FADE_MS);
        paint(s, mode === "full" ? incoming : 1 - incoming);
        if (elapsed < duration) frame = requestAnimationFrame(step);
      };
      frame = requestAnimationFrame(step);
    };

    const ctrl = new DockController("full", parseMs(tok("--t-collapse-delay")), animateTo);
    surface.addEventListener("pointerenter", () => ctrl.enter());
    surface.addEventListener("pointerleave", () => ctrl.leave());
    // The right-click menu is modal and swallows pointerleave; when it closes with the pointer elsewhere,
    // start the collapse delay as if the pointer had just left.
    afterMenu = () => {
      if (!surface.matches(":hover")) ctrl.leave();
    };

    let unlisten: (() => void) | undefined;
    let clockTimer: ReturnType<typeof setTimeout>;
    const tick = () => {
      now = new Date();
      clockTimer = setTimeout(tick, msUntilNextMinute(now));
    };
    clockTimer = setTimeout(tick, msUntilNextMinute(now));

    (async () => {
      await layoutDock(full.width, full.height, parsePx(tok("--dock-offset")));
      const initial = await getDockMode();
      ctrl.setBackend(initial); // may start an animation; snap instead for the first frame
      cancelAnimationFrame(frame);
      paint(initial === "full" ? full : pill, initial === "full" ? 1 : 0);
      unlisten = await onDockMode((m) => ctrl.setBackend(m));
      // Show the window only after the first real frame is on screen: no blank or white frame.
      requestAnimationFrame(() => requestAnimationFrame(() => void dockReady()));
      void windowReady("dock");
    })();

    return () => {
      unlisten?.();
      clearTimeout(clockTimer);
      cancelAnimationFrame(frame);
    };
  });

  let afterMenu = () => {};

  async function onContextMenu(e: MouseEvent) {
    e.preventDefault();
    await showDockMenu(); // resolves when the popup menu closes
    afterMenu();
  }
</script>

<svelte:window oncontextmenu={(e) => e.preventDefault()} />

<div class="surface" bind:this={surface} oncontextmenu={onContextMenu} role="toolbar" tabindex="-1">
  <div class="layer dock" bind:this={dockContent}>
    <span class="clock">{formatTime(now)}</span>
    <span class="sep"></span>
    <span class="date">{formatDate(now)}</span>
  </div>
  <div class="layer pill" bind:this={pillContent}>
    <Pill {now} />
  </div>
</div>

<style>
  :global(html),
  :global(body) {
    margin: 0;
    height: 100%;
    overflow: hidden;
    /* Transparent so the native acrylic behind the webview shows through. */
    background: transparent;
    font-family: var(--font);
    color: var(--text);
    user-select: none;
  }
  .surface {
    position: absolute;
    bottom: 0;
    box-sizing: border-box;
    overflow: hidden;
    background: linear-gradient(180deg, var(--glass-top), var(--glass-bottom));
    border: 1px solid var(--rim);
    /* No outer --shadow: the window is clipped to this capsule, so it would be cut off (see handoff). */
    box-shadow: inset 0 1px 0 var(--rim-inner);
    outline: none;
  }
  .layer {
    position: absolute;
    left: 50%;
    bottom: 0;
    transform: translateX(-50%);
    display: inline-flex;
    align-items: center;
    white-space: nowrap;
  }
  .dock {
    box-sizing: border-box;
    height: var(--dock-h);
    padding: var(--dock-pad);
    gap: var(--group-gap);
  }
  .clock {
    font: 600 var(--fs-clock) var(--font-display);
    font-variant-numeric: tabular-nums;
  }
  .date {
    font-size: var(--fs-small);
    color: var(--text-dim);
    font-variant-numeric: tabular-nums;
  }
  .sep {
    width: 1px;
    align-self: stretch;
    margin: 6px 0;
    background: var(--separator);
  }
</style>
