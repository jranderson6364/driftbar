<script lang="ts">
  // The dock window (SPEC #1, #2; STYLE "Halo"). Owned by T02 and frozen for waves 2 and 3.
  // The window is sized ONCE to the max dock width (the work area minus --dock-offset per side) and never
  // resizes. The visible glass is a capsule the backend clips the window to (setDockShape), animated between
  // the pill and the dock. A ResizeObserver re-measures the slots, so a slot changing width only moves the
  // clip, never the webview (T01 avoided resize flicker).
  // Slots, in fixed order: clock · apps · now playing · status · search button. Each is owned by one task.
  import "../styles/tokens.css";
  import { onMount } from "svelte";
  import Pill from "$lib/Pill.svelte";
  import Clock from "$lib/dock/Clock.svelte";
  import Apps from "$lib/dock/Apps.svelte";
  import NowPlaying from "$lib/dock/NowPlaying.svelte";
  import Status from "$lib/dock/Status.svelte";
  import SearchButton from "$lib/dock/SearchButton.svelte";
  import { msUntilNextMinute } from "$lib/clock";
  import { contentAt, DockController, lerpShape, ModeSync, parseEase, parseMs, parsePx, transitionClock, transitionPlan, type Crossfade, type Mode, type Opacities, type Shape } from "$lib/dockState";
  import { dockHide, dockReady, dockStartup, getDockMode, getGlass, glassAttr, layoutDock, onDockMode, setDockShape, showDockMenu, windowReady, type BackendMode } from "$lib/ipc";

  // One 60 Hz frame: the first frame of a transition counts as this much elapsed, so it moves at once (T09).
  const FRAME_MS = 1000 / 60;

  let now = $state(new Date());
  let surface: HTMLDivElement;
  let dockContent: HTMLDivElement;
  let pillContent: HTMLDivElement;

  onMount(() => {
    const css = getComputedStyle(document.documentElement);
    const tok = (name: string) => css.getPropertyValue(name).trim();
    const ease = parseEase(tok("--ease-morph"));
    const timing = { expandMs: parseMs(tok("--t-expand")), collapseMs: parseMs(tok("--t-collapse")), reducedFadeMs: parseMs(tok("--t-fade-reduced")) };
    const xf: Crossfade = { outEnd: parseFloat(tok("--xfade-out-end")), inStart: parseFloat(tok("--xfade-in-start")), inEnd: parseFloat(tok("--xfade-in-end")) };
    // Windows "Animation effects" off. Read on every transition, so a change applies without a restart.
    const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");
    const dockH = parsePx(tok("--dock-h"));
    const pillH = parsePx(tok("--pill-h"));
    const margin = parsePx(tok("--dock-offset"));

    // The window's logical width (the max dock width) once laid out; content is clamped to it.
    let windowWidth = Number.POSITIVE_INFINITY;
    const clampW = (w: number) => Math.min(w, windowWidth);
    // Live targets: read on every frame, so a slot resizing mid-animation still lands on the right shape.
    const target = (mode: Mode): Shape =>
      mode === "full" ? { width: clampW(dockContent.offsetWidth), height: dockH } : { width: clampW(pillContent.offsetWidth), height: pillH };

    let shape: Shape = { width: 0, height: dockH };
    let opacity: Opacities = { dock: 1, pill: 0 };
    let frame = 0;
    let animating = false;
    let laidOut = false;
    let hidden = false;

    // `force` re-sends the window region even if the shape didn't change (a snap); during a transition an unchanged
    // shape (reduced motion, after the snap) skips the IPC call.
    const paint = (s: Shape, o: Opacities, force = false) => {
      const moved = force || s.width !== shape.width || s.height !== shape.height;
      shape = s;
      opacity = o;
      surface.style.width = `${s.width}px`;
      surface.style.height = `${s.height}px`;
      surface.style.left = `${(windowWidth - s.width) / 2}px`;
      surface.style.borderRadius = `${s.height / 2}px`;
      dockContent.style.opacity = String(o.dock);
      pillContent.style.opacity = String(o.pill);
      if (moved) void setDockShape(s.width, s.height);
    };

    // rAF only while a transition runs; nothing ticks at rest. T09: the contents crossfade (never a blank capsule),
    // starting from whatever is on screen, so a reversal mid-transition continues smoothly. Both layers stay centred in
    // the capsule (CSS), so the pill's clock rides up as the capsule grows instead of only fading.
    const animateTo = (mode: Mode) => {
      cancelAnimationFrame(frame);
      const plan = transitionPlan(mode, reducedMotion.matches, timing);
      const fromShape = shape;
      const fromOpacity = opacity;
      const clock = transitionClock(FRAME_MS);
      animating = true;
      const step = (t: number) => {
        const elapsed = Math.min(plan.durationMs, clock(t));
        const p = plan.durationMs > 0 ? elapsed / plan.durationMs : 1;
        const s = plan.animateShape ? lerpShape(fromShape, target(mode), ease(p)) : target(mode);
        paint(s, contentAt(mode, fromOpacity, p, xf));
        if (p < 1) frame = requestAnimationFrame(step);
        else animating = false;
      };
      frame = requestAnimationFrame(step);
    };

    const snapTo = (mode: Mode) => {
      cancelAnimationFrame(frame);
      animating = false;
      paint(target(mode), mode === "full" ? { dock: 1, pill: 0 } : { dock: 0, pill: 1 }, true);
    };

    const ctrl = new DockController("full", parseMs(tok("--t-collapse-delay")), animateTo);
    surface.addEventListener("pointerenter", () => ctrl.enter());
    surface.addEventListener("pointerleave", () => ctrl.leave());
    // The right-click menu is modal and swallows pointerleave; when it closes with the pointer elsewhere,
    // start the collapse delay as if the pointer had just left.
    afterMenu = () => {
      if (!surface.matches(":hover")) ctrl.leave();
    };

    // A slot changed width: move the clip to the new size (at rest; a running animation reads it live).
    const resizes = new ResizeObserver(() => {
      if (laidOut && !hidden && !animating) snapTo(ctrl.current);
    });
    resizes.observe(dockContent);
    resizes.observe(pillContent);

    // Show the window only after the first real frame is on screen: no blank or white frame. WebView2 may
    // throttle rAF while the window is hidden (after dock_hide), so a timer guarantees the show; whichever
    // fires first wins, once.
    const SHOW_FALLBACK_MS = 100;
    let showToken = 0;
    const showAfterPaint = () => {
      const token = ++showToken;
      const show = () => {
        if (token !== showToken) return; // already shown, or superseded by a newer show/hide
        showToken++;
        if (!hidden) void dockReady();
      };
      requestAnimationFrame(() => requestAnimationFrame(show));
      setTimeout(show, SHOW_FALLBACK_MS);
    };

    // "hidden" (T06: a fullscreen app in front) hides the window natively and never reaches the controller,
    // so bottom-edge hover can't expand it. Leaving it snaps to the new mode, then shows the window.
    const onBackend = (m: BackendMode) => {
      if (m === "hidden") {
        if (!hidden) {
          hidden = true;
          showToken++; // cancel a pending show
          cancelAnimationFrame(frame);
          animating = false;
          void dockHide();
        }
        return;
      }
      if (hidden) {
        hidden = false;
        ctrl.setBackend(m);
        snapTo(ctrl.current);
        showAfterPaint();
      } else {
        ctrl.setBackend(m);
      }
    };

    let unlisten: (() => void) | undefined;
    let clockTimer: ReturnType<typeof setTimeout>;
    const tick = () => {
      now = new Date();
      clockTimer = setTimeout(tick, msUntilNextMinute(now));
    };
    clockTimer = setTimeout(tick, msUntilNextMinute(now));

    // T07: subscribe to "dock-mode" first, then read the snapshot; ModeSync holds events until the first frame is
    // set up and lets only the newest seq win, so a change during startup is never lost or undone.
    const sync = new ModeSync<BackendMode>();
    let disposed = false;

    // The first frame: snap to the start mode; show the window unless it starts hidden.
    const applyInitial = (initial: BackendMode) => {
      if (initial === "hidden") {
        hidden = true;
        ctrl.setBackend("pill");
        snapTo("pill"); // painted but not shown until the mode leaves "hidden"
      } else {
        ctrl.setBackend(initial); // may start an animation; snap instead for the first frame
        snapTo(initial);
        showAfterPaint();
      }
    };

    (async () => {
      try {
        unlisten = await onDockMode((s) => sync.event(s));
        if (disposed) unlisten();
        // Before the first painted frame (the window stays hidden until dockReady): with no native glass, the
        // tokens' readable CSS tint (tokens.css :root[data-glass="css"]).
        const glass = glassAttr(await getGlass());
        document.documentElement.dataset.glass = glass;
        windowWidth = await layoutDock(dockH, parsePx(tok("--dock-offset")), margin);
        laidOut = true;
        applyInitial(sync.start(await getDockMode(), onBackend));
        // Starting hidden (a fullscreen app in front) never calls dockReady, so report ready here. Otherwise the
        // backend marks ready inside dock_ready, once the window is really shown (a failed show restores the taskbar).
        if (hidden) void dockStartup(null);
        void windowReady(`dock (data-glass=${document.documentElement.dataset.glass}, collapse-delay=${parseMs(tok("--t-collapse-delay"))}ms, expand=${timing.expandMs}ms, collapse=${timing.collapseMs}ms, ease=${tok("--ease-morph")}, reduced-motion=${reducedMotion.matches})`);
      } catch (e) {
        // The backend restores the taskbar on this report (and would at its deadline anyway).
        void dockStartup(String(e)).catch(() => {});
        // Keep running as a plain dock if the window is at least laid out: live modes from here on, starting from
        // the newest buffered mode if one arrived (a buffered "hidden" stays hidden), else full.
        if (laidOut) applyInitial(sync.start({ mode: "full", seq: -1 }, onBackend));
      }
    })();

    return () => {
      disposed = true;
      unlisten?.();
      resizes.disconnect();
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
    <Clock />
    <Apps />
    <NowPlaying />
    <Status />
    <SearchButton />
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
    background: linear-gradient(180deg, var(--dock-glass-top), var(--dock-glass-bottom));
    border: 1px solid var(--rim);
    /* No outer --shadow: the window is clipped to this capsule, so it would be cut off (see handoff). */
    box-shadow: inset 0 1px 0 var(--rim-inner);
    outline: none;
  }
  /* Centred in the capsule both ways (T09; was bottom: 0, which sat 1 px high at rest), so during a transition each
     layer follows the capsule's centre: the pill's clock slides up as the capsule grows, the dock's contents settle. */
  .layer {
    position: absolute;
    left: 50%;
    top: 50%;
    transform: translate(-50%, -50%);
    display: inline-flex;
    align-items: center;
    white-space: nowrap;
    /* Natural width even though left: 50% leaves only half the wide window as the available width. */
    width: max-content;
  }
  .dock {
    box-sizing: border-box;
    height: var(--dock-h);
    padding: var(--dock-pad);
    gap: var(--group-gap);
  }
</style>
