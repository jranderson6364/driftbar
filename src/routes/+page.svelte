<script lang="ts">
  // The dock window (SPEC #1, #2; STYLE "Halo"). Owned by T02 (frozen for M1 waves 2 and 3), then T14 and T16 (M2).
  // The window is a fixed logical box that never changes logical size (M2, T14: `glide.rs`). The visible glass is one
  // capsule, or option B's two (the info island above the main capsule), that the backend clips the window to
  // (setDockShapes), animated between the pill and the dock. A ResizeObserver re-measures the slots, so a slot changing
  // width only moves the clip, never the webview (T01 avoided resize flicker).
  // Placement (T14): at rest the capsules are laid out at the backend's anchor (`layoutCapsules`, the backend's rule);
  // while the dock glides the backend owns their window-relative rects and sends them (`dock-placement`, phase `move`).
  // Slots, in fixed order: clock · now stack (M3, T23) · apps · now playing · status · search button. Each is owned by one task. They get
  // the orientation through the ORIENTATION_CONTEXT context.
  // T16 (option B, STYLE "Vertical dock"): both layouts stay mounted and laid out, each tree under a fixed orientation
  // (`Oriented`): the bottom dock's row (and its pill) in the main capsule, and the vertical column (apps, media,
  // search; the vertical pill) in the main capsule plus the clock and status in the info island. Only the current
  // orientation's layers are visible and interactive (`inert` otherwise); during a horizontal <-> vertical glide they
  // crossfade on the glide's progress (`mixAt`). Measuring the hidden tree needs no DOM flush, so a glide's `start`
  // reports the destination's real sizes at once.
  import "../styles/tokens.css";
  import { onMount, setContext } from "svelte";
  import Pill from "$lib/Pill.svelte";
  import Clock from "$lib/dock/Clock.svelte";
  import Apps from "$lib/dock/Apps.svelte";
  import NowPlaying from "$lib/dock/NowPlaying.svelte";
  import Status from "$lib/dock/Status.svelte";
  import SearchButton from "$lib/dock/SearchButton.svelte";
  import NowStack from "$lib/dock/NowStack.svelte";
  import Oriented from "$lib/dock/Oriented.svelte";
  import { installDevMock } from "$lib/dock/devMock";
  import { isDragHandle, pastThreshold, pathOf } from "$lib/dock/dragHandle";
  import { dockDragStart, onDockDrag } from "$lib/ipc/drag";
  import { msUntilNextMinute } from "$lib/clock";
  import {
    contentAt,
    columnMax,
    DockController,
    dockScaleFor,
    edgeOf,
    ISLAND_GAP,
    layoutCapsules,
    lerpShapes,
    mixAt,
    modeChange,
    ModeSync,
    ORIENTATION_CONTEXT,
    DOCK_HOLD_CONTEXT,
    type DockHold,
    parseEase,
    parseMs,
    parsePx,
    pinnedStyle,
    pinOf,
    restMix,
    sameShapes,
    SeqGate,
    teleportMix,
    transitionClock,
    transitionPlan,
    VERTICAL_FULL,
    VERTICAL_PILL,
    verticalShapes,
    type Anchor,
    type CapsuleRect,
    type Crossfade,
    type DockRects,
    type DockShapes,
    type Edge,
    type Mode,
    type Opacities,
    type Orientation,
    type OrientationContext,
    type OrientationMix,
    type Pin,
  } from "$lib/dockState";
  import { dockHide, dockReady, dockStartup, getDockMode, getGlass, glassAttr, layoutDock, onDockMode, onPlacement, setDockShapes, showDockMenu, windowReady, type BackendMode, type PlacementEvent } from "$lib/ipc";

  // Dev only (`npm run dev` in a plain browser): `?orientation=vertical` (with `&spot=`, `&mode=`) fakes the backend
  // so the layout can be seen without Tauri. Installed before the slots mount (they call the backend in their own
  // onMount, which runs before this page's). Dead code in release builds, so the bundler drops the module.
  if (import.meta.env.DEV && new URLSearchParams(location.search).has("orientation")) installDevMock(new URLSearchParams(location.search));

  // One 60 Hz frame: the first frame of a transition counts as this much elapsed, so it moves at once (T09).
  const FRAME_MS = 1000 / 60;

  let now = $state(new Date());
  let orientation = $state<Orientation>("horizontal");
  let edge = $state<Edge | null>(null);
  setContext<OrientationContext>(ORIENTATION_CONTEXT, {
    get current() {
      return orientation;
    },
    get edge() {
      return edge;
    },
  });
  // M3: a glance card holds the dock expanded while the pointer is in the card window (set once the controller exists).
  let holdDock = (_on: boolean) => {};
  setContext<DockHold>(DOCK_HOLD_CONTEXT, { hold: (on) => holdDock(on) });
  let surface: HTMLDivElement;
  let islandEl: HTMLDivElement;
  let dockContent: HTMLDivElement;
  let pillContent: HTMLDivElement;
  // T16: the vertical layers (the main capsule's column, the vertical pill, the info island's contents).
  let dockV: HTMLDivElement;
  let pillV: HTMLDivElement;
  let infoContent: HTMLDivElement;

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
    // Option B (STYLE "Vertical dock"): fixed widths from the tokens, heights measured from the column layers (the
    // column grows with open apps). The reference sizes only stand in for a layer that measures 0.
    const vw = tokPx("--dock-w-vertical", VERTICAL_FULL.main.w);
    const pillVw = tokPx("--pill-w-vertical", VERTICAL_PILL.main.w);
    const gap = tokPx("--island-gap", ISLAND_GAP);
    // DECISIONS #37: the per-monitor dock scale `k`. The layers are drawn at `k` (a CSS scale about their centre, so
    // the slots lay out and measure as at 1) and every size reported to the backend is the measured size times `k`.
    const screenShare = parseFloat(tok("--dock-screen-share"));
    let k = 1;
    // T27: from the monitor's height (screen.height follows the window to another monitor, even one at the same DPI).
    const kNow = () => dockScaleFor(window.screen.height, dockH, screenShare);
    /** Re-reads the scale (the window's monitor may have changed); true if it changed. */
    const rescale = () => {
      const next = kNow();
      if (next === k) return false;
      k = next;
      document.documentElement.style.setProperty("--dock-k", String(k));
      return true;
    };
    // T27: the info island's laid-out height (unscaled), even in the pill, where the island is hidden: the pill reports
    // the full pair's reach so it sits where the full main capsule will. Hidden, it is shown for one synchronous layout
    // read and hidden again (never painted).
    const islandContentH = () => {
      let h = infoContent.offsetHeight;
      if (!h && islandEl.style.display === "none") {
        islandEl.style.display = "";
        h = infoContent.offsetHeight;
        islandEl.style.display = "none";
      }
      return h || VERTICAL_FULL.island!.h;
    };
    const vertical = (mode: Mode): DockShapes =>
      verticalShapes(mode, {
        width: vw * k,
        pillWidth: pillVw * k,
        mainH: (dockV.offsetHeight || VERTICAL_FULL.main.h) * k,
        islandH: islandContentH() * k,
        pillH: (pillV.offsetHeight || VERTICAL_PILL.main.h) * k,
        gap: gap * k,
      });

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
      if (orientation === "vertical") return vertical(mode);
      return mode === "full" ? { main: { w: clampW(dockContent.offsetWidth * k), h: dockH * k } } : { main: { w: clampW(pillContent.offsetWidth * k), h: pillH * k } };
    };

    let shape: DockShapes = { main: { w: 0, h: dockH } };
    let opacity: Opacities = { dock: 1, pill: 0 };
    // The content fade around a monitor crossing (dock-placement contentOpacity); 1 at rest.
    let contentFade = 1;
    // T16: how much of each orientation's contents shows. It blends only during a horizontal <-> vertical glide, from
    // `mixFrom` (what showed at the glide's start) toward `mixTo` on the glide's progress.
    let mix: OrientationMix = restMix("horizontal");
    let mixFrom: OrientationMix = mix;
    let mixTo: Orientation = "horizontal";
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
      const dock = opacity.dock * contentFade;
      const pill = opacity.pill * contentFade;
      dockContent.style.opacity = String(dock * mix.horizontal);
      pillContent.style.opacity = String(pill * mix.horizontal);
      dockV.style.opacity = String(dock * mix.vertical);
      infoContent.style.opacity = String(dock * mix.vertical);
      pillV.style.opacity = String(pill * mix.vertical);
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

    // During a teleport the backend decides the destination's mode at the start; snap to it, so the shape grows in at
    // the other monitor already in that mode (T16 bug: it grew in full, then collapsed to the pill).
    let teleporting = false;
    const dropHoldMs = parseMs(tok("--t-drop-hold"));
    const ctrl = new DockController("full", parseMs(tok("--t-collapse-delay")), (mode) => (modeChange(teleporting) === "snap" ? snapTo(mode) : animateTo(mode)));
    for (const el of [surface, islandEl]) {
      el.addEventListener("pointerenter", () => ctrl.enter());
      // T18: during a drag the dock stays expanded while the pointer wanders off it (a held dock); the end re-checks.
      el.addEventListener("pointerleave", () => {
        if (!dragging) ctrl.leave(holdUntil - performance.now());
      });
    }
    // The right-click menu is modal and swallows pointerleave; when it closes with the pointer elsewhere,
    // start the collapse delay as if the pointer had just left.
    afterMenu = () => {
      if (!surface.matches(":hover") && !islandEl.matches(":hover")) ctrl.leave();
    };
    holdDock = (on) => {
      if (on) ctrl.enter();
      else if (!dragging && !surface.matches(":hover") && !islandEl.matches(":hover")) ctrl.leave();
    };

    // A slot changed size: move the clip to the new size (at rest; a running animation reads it live). Only the current
    // orientation's layers count: the other tree resizes too (an app opens) but isn't on screen.
    const resizes = new ResizeObserver((entries) => {
      if (!laidOut || hidden || animating) return;
      const current: Element[] = orientation === "vertical" ? [dockV, pillV, infoContent] : [dockContent, pillContent];
      if (entries.some((e) => current.includes(e.target))) snapTo(ctrl.current);
    });
    for (const el of [dockContent, pillContent, dockV, pillV, infoContent]) resizes.observe(el);

    // Placement (T14). `layout` / `end`: lay out at the new anchor; `start`: switch orientation and report the
    // destination's sizes; `move`: draw the backend's rects.
    const gate = new SeqGate();
    // Cap the vertical column so the pair fits the box (the apps list scrolls inside it; Apps.svelte).
    const fitColumn = (ev: PlacementEvent) => {
      if (ev.orientation !== "vertical") return;
      // In the column's own (unscaled) px: the budget is in window px, the column is drawn at `k`.
      const max = `${columnMax(ev.boxHeight, islandContentH() * k, gap * k) / k}px`;
      if (dockV.style.maxHeight !== max) dockV.style.maxHeight = max;
    };
    const settle = (ev: PlacementEvent) => {
      rescale();
      fitColumn(ev);
      anchor = ev.anchor;
      box = { w: ev.boxWidth, h: ev.boxHeight };
      pin = ev.pin;
      maxWidth = ev.maxWidth;
      orientation = ev.orientation;
      edge = edgeOf(ev.spot);
      gliding = false;
      teleporting = false;
      contentFade = 1;
      mix = mixFrom = restMix(ev.orientation);
      mixTo = ev.orientation;
      if (laidOut && !hidden) snapTo(ctrl.current);
      // One debug.log line per landing (T16): the sizes the page reported there, so a run shows option B's shapes.
      if (ev.phase === "end") {
        const sz = (c?: { w: number; h: number } | null) => (c && c.h >= 1 ? `${Math.round(c.w)}x${Math.round(c.h)}` : "none");
        void windowReady(`dock landed ${ev.spot} ${ev.orientation} ${ctrl.current}: main ${sz(shape.main)}, island ${sz(shape.island)}, gap ${shape.gap ?? ISLAND_GAP}`);
      }
    };
    const onPlace = (ev: PlacementEvent) => {
      if (!gate.accept(ev.seq)) return;
      if (ev.phase === "layout" || ev.phase === "end") {
        settle(ev);
      } else if (ev.phase === "start") {
        gliding = true;
        // A teleport, or any move with reduced motion (the backend fades instead of gliding, T17): the contents swap
        // at the jump and mode changes snap.
        teleporting = ev.cross || reducedMotion.matches;
        box = { w: ev.boxWidth, h: ev.boxHeight };
        pin = ev.pin;
        edge = edgeOf(ev.spot);
        // The split or merge crossfade starts from whatever shows now, so a retarget mid-glide continues smoothly.
        mixFrom = mix;
        mixTo = ev.orientation;
        fitColumn(ev);
        if (ev.orientation !== orientation) {
          orientation = ev.orientation;
          snapTo(ctrl.current); // reports the destination orientation's sizes; the rects stay the backend's
        }
      } else {
        box = { w: ev.boxWidth, h: ev.boxHeight };
        pin = ev.pin;
        drawRects(ev.shapes);
        // A teleport (DECISIONS #36) swaps the contents at the jump; a glide crossfades them on its progress.
        const next = teleporting ? teleportMix(mixTo, mixFrom, ev.progress) : mixAt(mixTo, mixFrom, ev.progress, xf);
        // After a teleport's jump the window is on the other monitor: re-report the sizes at its dock scale. The
        // backend uses them from the next frame, while the shape is still growing out of nothing.
        if (ev.cross && ev.progress >= 0.5 && rescale()) {
          fitColumn(ev);
          snapTo(ctrl.current);
        }
        if (ev.contentOpacity !== contentFade || next.horizontal !== mix.horizontal || next.vertical !== mix.vertical) {
          contentFade = ev.contentOpacity;
          mix = next;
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

    // T17/T18: drag the dock. A left press on the background or the clock (never an icon: icons drag to reorder pins)
    // that moves past the threshold starts it; the backend moves the dock (it follows the pointer and snaps to spots,
    // drawn through the usual `dock-placement` events) and reports the end (`dock-drag`).
    const dragThreshold = tokPx("--dock-drag-threshold", 6);
    let press: { x: number; y: number; id: number } | null = null;
    const pressOn = (root: HTMLElement) => (e: PointerEvent) => {
      if (e.button !== 0 || dragging || !isDragHandle(pathOf(e.target, root))) return;
      press = { x: e.screenX, y: e.screenY, id: e.pointerId };
    };
    const onPressSurface = pressOn(surface);
    const onPressIsland = pressOn(islandEl);
    const onPointerMove = (e: PointerEvent) => {
      if (!press || e.pointerId !== press.id) return;
      if ((e.buttons & 1) === 0) {
        press = null;
        return;
      }
      if (!pastThreshold(e.screenX - press.x, e.screenY - press.y, dragThreshold)) return;
      press = null;
      dragging = true;
      // Insurance: never stay "dragging" (it swallows every click) if the end event is lost. The backend caps a drag
      // at 60 s.
      clearTimeout(dragStuck);
      dragStuck = setTimeout(() => (dragging = false), DRAG_STUCK_MS);
      dockDragStart().catch(() => (dragging = false));
    };
    const onPointerUp = () => (press = null);
    // A drop over the clock must not open the calendar: swallow clicks during a drag and just after it.
    const swallowClick = (e: MouseEvent) => {
      if (dragQuiet()) {
        e.stopPropagation();
        e.preventDefault();
      }
    };
    surface.addEventListener("pointerdown", onPressSurface);
    islandEl.addEventListener("pointerdown", onPressIsland);
    window.addEventListener("pointermove", onPointerMove);
    window.addEventListener("pointerup", onPointerUp);
    window.addEventListener("click", swallowClick, true);
    let unlistenDrag: (() => void) | undefined;
    void onDockDrag(() => {
      clearTimeout(dragStuck);
      dragging = false;
      quietUntil = performance.now() + DRAG_QUIET_MS;
      // After a drop the dock stays expanded a moment (--t-drop-hold) before it shrinks back, even if the drop glide
      // carries it away from the pointer.
      holdUntil = performance.now() + dropHoldMs;
      if (!surface.matches(":hover") && !islandEl.matches(":hover")) ctrl.leave(dropHoldMs);
    }).then((u) => (disposed ? u() : (unlistenDrag = u)));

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
      unlistenDrag?.();
      surface.removeEventListener("pointerdown", onPressSurface);
      islandEl.removeEventListener("pointerdown", onPressIsland);
      window.removeEventListener("pointermove", onPointerMove);
      window.removeEventListener("pointerup", onPointerUp);
      window.removeEventListener("click", swallowClick, true);
      clearTimeout(dragStuck);
      resizes.disconnect();
      clearTimeout(clockTimer);
      cancelAnimationFrame(frame);
    };
  });

  let afterMenu = () => {};

  // T17: a dock drag is running (between dockDragStart and the `dock-drag` end), and a short quiet time after it in
  // which the right-click that cancelled it, or the click that dropped it, does nothing else.
  const DRAG_QUIET_MS = 300;
  const DRAG_STUCK_MS = 65_000;
  let dragging = false;
  let dragStuck: ReturnType<typeof setTimeout> | undefined;
  let quietUntil = 0;
  let holdUntil = 0;
  const dragQuiet = () => dragging || performance.now() < quietUntil;

  async function onContextMenu(e: MouseEvent) {
    e.preventDefault();
    if (dragQuiet()) return;
    await showDockMenu(); // resolves when the popup menu closes
    afterMenu();
  }
</script>

<svelte:window oncontextmenu={(e) => e.preventDefault()} />

<div class="surface" bind:this={surface} oncontextmenu={onContextMenu} role="toolbar" tabindex="-1" data-orientation={orientation}>
  <div class="layer dock" bind:this={dockContent} inert={orientation !== "horizontal"}>
    <Oriented orientation="horizontal">
      <Clock />
      <NowStack />
      <Apps />
      <NowPlaying />
      <Status />
      <SearchButton />
    </Oriented>
  </div>
  <div class="layer pill" bind:this={pillContent} inert={orientation !== "horizontal"}>
    <Oriented orientation="horizontal">
      <Pill {now} />
    </Oriented>
  </div>
  <!-- T16: option B's main capsule (vertical): apps, media, search; and the vertical pill. -->
  <div class="layer column" bind:this={dockV} inert={orientation !== "vertical"} style="opacity: 0">
    <Oriented orientation="vertical">
      <Apps />
      <NowPlaying />
      <SearchButton />
    </Oriented>
  </div>
  <div class="layer pill pill-v" bind:this={pillV} inert={orientation !== "vertical"} style="opacity: 0">
    <Oriented orientation="vertical">
      <Pill {now} />
    </Oriented>
  </div>
</div>
<!-- Option B's info island (vertical only): the stacked clock, the glance tiles (M3, T23 slot) and status. Hidden
     otherwise. -->
<div class="surface island" bind:this={islandEl} oncontextmenu={onContextMenu} role="toolbar" tabindex="-1" style="display: none">
  <div class="layer column" bind:this={infoContent} inert={orientation !== "vertical"} style="opacity: 0">
    <Oriented orientation="vertical">
      <Clock />
      <NowStack />
      <Status />
    </Oriented>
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
  /* Centred in the capsule both ways (T09; was bottom: 0, which sat 1 px high at rest), so during a transition each
     layer follows the capsule's centre: the pill's clock slides up as the capsule grows, the dock's contents settle. */
  .layer {
    position: absolute;
    left: 50%;
    top: 50%;
    /* DECISIONS #37: drawn at the monitor's dock scale (--dock-k, set by the script; 1 on most monitors). */
    transform: translate(-50%, -50%) scale(var(--dock-k, 1));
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
  /* T16: option B's columns (the main capsule's and the island's contents), --dock-w-vertical wide. */
  .column {
    box-sizing: border-box;
    flex-direction: column;
    width: var(--dock-w-vertical);
    padding: var(--dock-pad-vertical);
    gap: var(--group-gap);
  }
  /* The vertical pill holds nothing clickable: it must never take a click meant for the column under it. */
  .pill-v {
    pointer-events: none;
  }
</style>
