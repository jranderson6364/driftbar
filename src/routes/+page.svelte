<script lang="ts">
  // The dock window (SPEC #1, #2; STYLE "Halo"). Owned by T02 (frozen for M1 waves 2 and 3), then T14 and T16 (M2).
  // The window is a fixed logical box that never changes logical size (M2, T14: `glide.rs`). The visible glass is one
  // capsule, or option B's two (the info island above the main capsule), that the backend clips the window to
  // (setDockShapes), animated between the pill and the dock. A ResizeObserver re-measures the slots, so a slot changing
  // width only moves the clip, never the webview (T01 avoided resize flicker).
  // Placement (T14): at rest the capsules are laid out at the backend's anchor (`layoutCapsules`, the backend's rule);
  // while the dock glides the backend owns their window-relative rects and sends them (`dock-placement`, phase `move`).
  // Slots, in fixed order: clock · apps · now playing · status · search button. Each is owned by one task. They get
  // the orientation through the ORIENTATION_CONTEXT context (T16 builds their vertical layouts; until then a vertical
  // dock shows its glass with the contents hidden).
  import "../styles/tokens.css";
  import { onMount, setContext } from "svelte";
  import Pill from "$lib/Pill.svelte";
  import Clock from "$lib/dock/Clock.svelte";
  import Apps from "$lib/dock/Apps.svelte";
  import NowPlaying from "$lib/dock/NowPlaying.svelte";
  import Status from "$lib/dock/Status.svelte";
  import SearchButton from "$lib/dock/SearchButton.svelte";
  import { msUntilNextMinute } from "$lib/clock";
  import {
    contentAt,
    DockController,
    ISLAND_GAP,
    layoutCapsules,
    lerpShapes,
    ModeSync,
    ORIENTATION_CONTEXT,
    parseEase,
    parseMs,
    parsePx,
    pinnedStyle,
    pinOf,
    sameShapes,
    SeqGate,
    transitionClock,
    transitionPlan,
    VERTICAL_FULL,
    VERTICAL_PILL,
    type Anchor,
    type CapsuleRect,
    type Crossfade,
    type DockRects,
    type DockShapes,
    type Mode,
    type Opacities,
    type Orientation,
    type OrientationContext,
    type Pin,
  } from "$lib/dockState";
  import { dockHide, dockReady, dockStartup, getDockMode, getGlass, glassAttr, layoutDock, onDockMode, onPlacement, setDockShapes, showDockMenu, windowReady, type BackendMode, type PlacementEvent } from "$lib/ipc";

  // One 60 Hz frame: the first frame of a transition counts as this much elapsed, so it moves at once (T09).
  const FRAME_MS = 1000 / 60;

  let now = $state(new Date());
  let orientation = $state<Orientation>("horizontal");
  setContext<OrientationContext>(ORIENTATION_CONTEXT, {
    get current() {
      return orientation;
    },
  });
  let surface: HTMLDivElement;
  let islandEl: HTMLDivElement;
  let dockContent: HTMLDivElement;
  let pillContent: HTMLDivElement;

  onMount(() => {
    const css = getComputedStyle(document.documentElement);
    const tok = (name: string) => css.getPropertyValue(name).trim();
    const tokPx = (name: string, fallback: number) => parsePx(tok(name)) || fallback;
    const ease = parseEase(tok("--ease-morph"));
    const timing = { expandMs: parseMs(tok("--t-expand")), collapseMs: parseMs(tok("--t-collapse")), reducedFadeMs: parseMs(tok("--t-fade-reduced")) };
    const xf: Crossfade = { outEnd: parseFloat(tok("--xfade-out-end")), inStart: parseFloat(tok("--xfade-in-start")), inEnd: parseFloat(tok("--xfade-in-end")) };
    // Windows "Animation effects" off. Read on every transition, so a change applies without a restart.
    const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");
    const dockH = parsePx(tok("--dock-h"));
    const pillH = parsePx(tok("--pill-h"));
    const margin = parsePx(tok("--dock-offset"));
    // Option B's sizes until T16's vertical layout measures its own (STYLE "Vertical dock"; tokens requested from T16).
    const vw = tokPx("--dock-w-vertical", VERTICAL_FULL.main.w);
    const gap = tokPx("--island-gap", ISLAND_GAP);
    const verticalFull: DockShapes = { main: { w: vw, h: VERTICAL_FULL.main.h }, island: { w: vw, h: VERTICAL_FULL.island!.h }, gap };
    const verticalPill: DockShapes = { main: { w: tokPx("--pill-w-vertical", VERTICAL_PILL.main.w), h: VERTICAL_PILL.main.h } };

    // The widest horizontal capsule the window box holds (logical px) once laid out; content is clamped to it.
    let maxWidth = Number.POSITIVE_INFINITY;
    let anchor: Anchor = { x: 0, y: 0, h: "center", v: "end" };
    // The window's size and the edges the capsules are pinned to (T14 per-orientation box: the backend resizes the
    // window along the other edges at a horizontal <-> vertical glide, so pinned capsules don't move).
    let box = { w: 0, h: 0 };
    let pin: Pin = pinOf(anchor);
    const clampW = (w: number) => Math.min(w, maxWidth);
    // Live targets: read on every frame, so a slot resizing mid-animation still lands on the right shape.
    const target = (mode: Mode): DockShapes => {
      if (orientation === "vertical") return mode === "full" ? verticalFull : verticalPill;
      return mode === "full" ? { main: { w: clampW(dockContent.offsetWidth), h: dockH } } : { main: { w: clampW(pillContent.offsetWidth), h: pillH } };
    };

    let shape: DockShapes = { main: { w: 0, h: dockH } };
    let opacity: Opacities = { dock: 1, pill: 0 };
    // The content fade around a monitor crossing (dock-placement contentOpacity); 1 at rest.
    let contentFade = 1;
    let frame = 0;
    let animating = false;
    let laidOut = false;
    let hidden = false;
    // Between a glide's start and end the backend owns the window-relative rects.
    let gliding = false;

    const place = (el: HTMLDivElement, r: CapsuleRect | null) => {
      if (!r) {
        el.style.display = "none";
        return;
      }
      el.style.display = "";
      const o = pinnedStyle(r, box, pin);
      el.style.left = o.left;
      el.style.right = o.right;
      el.style.top = o.top;
      el.style.bottom = o.bottom;
      el.style.width = `${r.w}px`;
      el.style.height = `${r.h}px`;
      el.style.borderRadius = `${Math.min(r.w, r.h) / 2}px`;
    };
    const drawRects = (r: DockRects) => {
      place(surface, r.main);
      place(islandEl, r.island);
    };
    const drawContent = () => {
      dockContent.style.opacity = String(opacity.dock * contentFade);
      pillContent.style.opacity = String(opacity.pill * contentFade);
    };

    // `force` re-sends the window region even if the shape didn't change (a snap); during a transition an unchanged
    // shape (reduced motion, after the snap) skips the IPC call. While gliding, the rects come from the backend, but
    // the sizes still go to it (they are the destination's).
    const paint = (s: DockShapes, o: Opacities, force = false) => {
      const moved = force || !sameShapes(s, shape);
      shape = s;
      opacity = o;
      if (!gliding) drawRects(layoutCapsules(anchor, s));
      drawContent();
      if (moved) void setDockShapes(orientation, s);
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
        const s = plan.animateShape ? lerpShapes(fromShape, target(mode), ease(p)) : target(mode);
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
    for (const el of [surface, islandEl]) {
      el.addEventListener("pointerenter", () => ctrl.enter());
      el.addEventListener("pointerleave", () => ctrl.leave());
    }
    // The right-click menu is modal and swallows pointerleave; when it closes with the pointer elsewhere,
    // start the collapse delay as if the pointer had just left.
    afterMenu = () => {
      if (!surface.matches(":hover") && !islandEl.matches(":hover")) ctrl.leave();
    };

    // A slot changed width: move the clip to the new size (at rest; a running animation reads it live).
    const resizes = new ResizeObserver(() => {
      if (laidOut && !hidden && !animating) snapTo(ctrl.current);
    });
    resizes.observe(dockContent);
    resizes.observe(pillContent);

    // Placement (T14). `layout` / `end`: lay out at the new anchor; `start`: switch orientation and report the
    // destination's sizes; `move`: draw the backend's rects.
    const gate = new SeqGate();
    const settle = (ev: PlacementEvent) => {
      anchor = ev.anchor;
      box = { w: ev.boxWidth, h: ev.boxHeight };
      pin = ev.pin;
      maxWidth = ev.maxWidth;
      orientation = ev.orientation;
      gliding = false;
      contentFade = 1;
      if (laidOut && !hidden) snapTo(ctrl.current);
    };
    const onPlace = (ev: PlacementEvent) => {
      if (!gate.accept(ev.seq)) return;
      if (ev.phase === "layout" || ev.phase === "end") {
        settle(ev);
      } else if (ev.phase === "start") {
        gliding = true;
        box = { w: ev.boxWidth, h: ev.boxHeight };
        pin = ev.pin;
        if (ev.orientation !== orientation) {
          orientation = ev.orientation;
          snapTo(ctrl.current); // reports the destination orientation's sizes; the rects stay the backend's
        }
      } else {
        box = { w: ev.boxWidth, h: ev.boxHeight };
        pin = ev.pin;
        drawRects(ev.shapes);
        if (ev.contentOpacity !== contentFade) {
          contentFade = ev.contentOpacity;
          drawContent();
        }
      }
    };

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
    let unlistenPlace: (() => void) | undefined;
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
        unlistenPlace = await onPlacement(onPlace);
        if (disposed) {
          unlisten();
          unlistenPlace();
        }
        // Before the first painted frame (the window stays hidden until dockReady): with no native glass, the
        // tokens' readable CSS tint (tokens.css :root[data-glass="css"]).
        const glass = glassAttr(await getGlass());
        document.documentElement.dataset.glass = glass;
        onPlace(await layoutDock(dockH, parsePx(tok("--dock-offset")), margin));
        laidOut = true;
        applyInitial(sync.start(await getDockMode(), onBackend));
        // Starting hidden (a fullscreen app in front) never calls dockReady, so report ready here. Otherwise the
        // backend marks ready inside dock_ready, once the window is really shown (a failed show restores the taskbar).
        if (hidden) void dockStartup(null);
        void windowReady(`dock (data-glass=${document.documentElement.dataset.glass}, collapse-delay=${parseMs(tok("--t-collapse-delay"))}ms, expand=${timing.expandMs}ms, collapse=${timing.collapseMs}ms, ease=${tok("--ease-morph")}, reduced-motion=${reducedMotion.matches}, max-width=${maxWidth})`);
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
      unlistenPlace?.();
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

<div class="surface" bind:this={surface} oncontextmenu={onContextMenu} role="toolbar" tabindex="-1" data-orientation={orientation}>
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
<!-- Option B's info island (vertical only; T16 fills it with the stacked clock and status). Hidden otherwise. -->
<div class="surface island" bind:this={islandEl} oncontextmenu={onContextMenu} role="toolbar" tabindex="-1" style="display: none"></div>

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
  /* Positioned by the script (left / top / size / radius) at the placement's anchor. */
  .surface {
    position: absolute;
    box-sizing: border-box;
    overflow: hidden;
    background: linear-gradient(180deg, var(--dock-glass-top), var(--dock-glass-bottom));
    border: 1px solid var(--rim);
    /* No outer --shadow: the window is clipped to this capsule, so it would be cut off (see handoff). */
    box-shadow: inset 0 1px 0 var(--rim-inner);
    outline: none;
  }
  /* Until T16's vertical slot layouts: a vertical dock shows its glass only. */
  .surface[data-orientation="vertical"] .layer {
    visibility: hidden;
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
