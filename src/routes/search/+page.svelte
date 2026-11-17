<script lang="ts">
  // The search panel (SPEC #6, #7; STYLE "Search panel"). Owned by T04. The window is created hidden at launch,
  // sized once by the backend and shown above the dock by the hotkey or the dock's search button. Keyboard first:
  // type, Up/Down, Enter, Tab toggles Local/Web, Esc closes; it also closes on blur. The panel has a fixed height,
  // so results changing never moves the input or the power row (STYLE "Never": layout shift).
  // Closing resets the panel and waits for a painted frame before hiding, so the next show never flashes the old
  // query.
  import "../../styles/tokens.css";
  import { onMount, tick } from "svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { windowReady } from "$lib/ipc";
  import { iconUrl } from "$lib/ipc/apps";
  import {
    confirmText,
    enterAction,
    keyAction,
    mergeResults,
    moveSelection,
    onSearchClose,
    onSearchFiles,
    onSearchShown,
    POWER,
    powerAction,
    powerOpenSettings,
    powerPress,
    searchHide,
    searchOpen,
    searchPainted,
    searchQuery,
    searchSetShape,
    toggleMode,
    type FileResults,
    type PowerAction,
    type ResultsFor,
    type SearchMode,
    type SearchResult,
  } from "$lib/ipc/search";

  let query = $state("");
  let mode = $state<SearchMode>("local");
  let local = $state<SearchResult[]>([]);
  let files = $state<FileResults | null>(null);
  let sel = $state(0);
  // The query and mode `local` belongs to: Enter never opens rows from an older keystroke or mode.
  let resultsFor = $state<ResultsFor>(null);
  let pending: Promise<void> = Promise.resolve();
  let confirming = $state<PowerAction | null>(null);
  let error = $state<string | null>(null);
  let icons = $state<Record<string, string>>({});

  let input: HTMLInputElement;
  let panel: HTMLDivElement;
  let list: HTMLDivElement;

  const results = $derived(mergeResults(local, files, query));

  // Close on blur only once this show has really had focus (a show that never got focus is logged by the
  // backend's painted line, focused=false, rather than leaving a panel that can't close).
  let hadFocus = false;
  let closing = false;
  let seq = 0;

  function run(): Promise<void> {
    pending = runQuery();
    return pending;
  }

  async function runQuery() {
    const q = query;
    const m = mode;
    const mine = ++seq;
    try {
      const r = await searchQuery(q, m === "web");
      if (mine !== seq) return; // a newer keystroke won
      local = r;
      resultsFor = { query: q.trim(), mode: m };
      sel = r.length || (files?.results.length ?? 0) ? 0 : -1;
      error = null;
      for (const x of r) {
        if (x.iconPath && !icons[x.iconPath]) {
          const path = x.iconPath;
          iconUrl(path).then((u) => u && (icons = { ...icons, [path]: u }));
        }
      }
    } catch (e) {
      error = String(e);
    }
  }

  function reset() {
    query = "";
    mode = "local";
    local = [];
    resultsFor = null;
    files = null;
    sel = 0;
    confirming = null;
    error = null;
  }

  const frame = () => new Promise<void>((r) => requestAnimationFrame(() => requestAnimationFrame(() => r())));

  async function close() {
    if (closing) return;
    closing = true;
    hadFocus = false;
    reset();
    await tick();
    await frame();
    await searchHide().catch(() => {});
    closing = false;
  }

  async function openId(id: string) {
    try {
      await searchOpen(id);
      await close();
    } catch (e) {
      error = String(e);
    }
  }

  /** Enter: open the selected row if it belongs to the current input and mode; else run the web search now
   *  (web mode) or wait for the current results (local mode), then decide again. */
  async function enter() {
    for (let tries = 0; tries < 3; tries++) {
      const a = enterAction(query, mode, resultsFor, results, sel);
      if (a.kind === "open") return openId(a.id);
      if (a.kind === "none") return;
      await pending;
    }
  }

  function scrollToSel() {
    void tick().then(() => list?.querySelector<HTMLElement>(`[data-i="${sel}"]`)?.scrollIntoView({ block: "nearest" }));
  }

  function onKey(e: KeyboardEvent) {
    const a = keyAction(e.key);
    if (!a) return;
    e.preventDefault();
    if (a === "close") {
      if (confirming) confirming = null;
      else void close();
    } else if (a === "toggle") {
      mode = toggleMode(mode);
      files = null;
      void run();
    } else if (a === "up" || a === "down") {
      sel = moveSelection(sel, a === "up" ? -1 : 1, results.length);
      scrollToSel();
    } else if (a === "open") {
      void enter();
    }
  }

  async function power(action: PowerAction, confirmed = false) {
    const p = powerPress(action, confirmed);
    if (!p.run) {
      confirming = p.confirm;
      return;
    }
    // Close first (p.close is always true when it runs): after waking from Lock or Sleep nothing is left open
    // and focused, so Enter or Space can't fire the action again. A failure is logged by the backend.
    if (p.close) await close();
    await powerAction(action, confirmed).catch((e) => console.warn("power:", e));
  }

  // Buttons never take focus from the input (so a key can't re-press them).
  const keepFocus = (e: MouseEvent) => e.preventDefault();

  async function settings() {
    await powerOpenSettings().catch((e) => (error = String(e)));
    await close();
  }

  function kindLabel(r: SearchResult): string {
    return r.subtitle ?? "";
  }

  onMount(() => {
    // Nothing native is behind this window (the capsule backdrop is the dock's only), so always use the readable
    // CSS tint (tokens.css :root[data-glass="css"]).
    document.documentElement.dataset.glass = "css";
    const un: Promise<() => void>[] = [];
    un.push(
      onSearchFiles((p) => {
        files = p;
        if (sel < 0 && results.length) sel = 0;
      }),
    );
    un.push(
      onSearchShown(async () => {
        reset();
        input?.focus();
        void run(); // the pins, for an empty query
        await frame();
        void searchPainted(document.hasFocus());
      }),
    );
    un.push(onSearchClose(() => void close()));
    un.push(
      getCurrentWindow().onFocusChanged(({ payload: focused }) => {
        if (focused) {
          hadFocus = true;
          input?.focus();
        } else if (hadFocus) {
          void close();
        }
      }),
    );
    const ro = new ResizeObserver(() => void searchSetShape(panel.offsetHeight));
    ro.observe(panel);
    void windowReady("search");
    return () => {
      ro.disconnect();
      for (const u of un) void u.then((f) => f());
    };
  });
</script>

<svelte:window oncontextmenu={(e) => e.preventDefault()} />

<div class="panel" bind:this={panel}>
  <div class="bar">
    <svg class="glyph" viewBox="0 0 24 24" aria-hidden="true"><circle cx="10.5" cy="10.5" r="6" /><path d="M15 15l5 5" /></svg>
    <input
      bind:this={input}
      bind:value={query}
      oninput={() => {
        files = null;
        void run();
      }}
      onkeydown={onKey}
      placeholder={mode === "web" ? "Search Google" : "Search apps, settings and files"}
      spellcheck="false"
      autocomplete="off"
      aria-label="Search"
    />
    <button
      class="mode"
      class:web={mode === "web"}
      type="button"
      tabindex="-1"
      title="Tab switches Local and Web"
      onmousedown={keepFocus}
      onclick={() => {
        mode = toggleMode(mode);
        files = null;
        void run();
        input.focus();
      }}>{mode === "web" ? "Web" : "Local"}</button
    >
  </div>

  <div class="list" bind:this={list} role="listbox" aria-label="Results">
    {#each results as r, i (r.id)}
      <div
        class="row"
        class:sel={i === sel}
        data-i={i}
        role="option"
        tabindex="-1"
        aria-selected={i === sel}
        aria-label={`${r.kind}: ${r.title}`}
        onmousemove={() => (sel = i)}
        onmousedown={keepFocus}
        onclick={() => openId(r.id)}
        onkeydown={() => {}}
      >
        <span class="icon">
          {#if r.kind === "app" && r.iconPath && icons[r.iconPath]}
            <img src={icons[r.iconPath]} alt="" />
          {:else}
            <svg class="glyph" viewBox="0 0 24 24" aria-hidden="true">
              {#if r.kind === "setting"}
                <circle cx="12" cy="12" r="3" /><path d="M12 3v3M12 18v3M3 12h3M18 12h3M5.6 5.6l2.1 2.1M16.3 16.3l2.1 2.1M5.6 18.4l2.1-2.1M16.3 7.7l2.1-2.1" />
              {:else if r.kind === "file"}
                <path d="M6 3h8l4 4v14H6z" /><path d="M14 3v4h4" />
              {:else if r.kind === "web"}
                <circle cx="12" cy="12" r="8.5" /><path d="M3.5 12h17M12 3.5c3 3.2 3 13.8 0 17M12 3.5c-3 3.2-3 13.8 0 17" />
              {:else}
                <rect x="4" y="4" width="16" height="16" rx="4" />
              {/if}
            </svg>
          {/if}
        </span>
        <span class="title">{r.title}</span>
        <span class="sub">{kindLabel(r)}</span>
      </div>
    {:else}
      {#if query.trim()}
        <div class="empty">No results</div>
      {/if}
    {/each}
  </div>

  {#if error}
    <div class="error" title={error}>{error}</div>
  {/if}

  <div class="power">
    {#if confirming}
      <span class="ask">{confirmText(confirming)}</span>
      <button class="pbtn danger" type="button" tabindex="-1" onmousedown={keepFocus} onclick={() => confirming && power(confirming, true)}
        >{POWER.find((p) => p.action === confirming)?.label}</button
      >
      <button class="pbtn" type="button" tabindex="-1" onmousedown={keepFocus} onclick={() => ((confirming = null), input.focus())}>Cancel</button>
    {:else}
      {#each POWER as p (p.action)}
        <button class="pbtn" type="button" tabindex="-1" onmousedown={keepFocus} onclick={() => power(p.action)}>{p.label}</button>
      {/each}
      <span class="grow"></span>
      <button class="pbtn" type="button" tabindex="-1" title="Settings" onmousedown={keepFocus} onclick={settings}>
        <svg class="glyph" viewBox="0 0 24 24" aria-hidden="true"
          ><circle cx="12" cy="12" r="3" /><path d="M12 3v3M12 18v3M3 12h3M18 12h3M5.6 5.6l2.1 2.1M16.3 16.3l2.1 2.1M5.6 18.4l2.1-2.1M16.3 7.7l2.1-2.1" /></svg
        >
        Settings
      </button>
    {/if}
  </div>
</div>

<style>
  :global(html),
  :global(body) {
    margin: 0;
    height: 100%;
    overflow: hidden;
    background: transparent;
    font-family: var(--font);
    color: var(--text);
    user-select: none;
  }
  .panel {
    position: absolute;
    inset: 0;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: calc(var(--icon-gap) / 2);
    padding: var(--icon-gap);
    border-radius: var(--panel-r);
    background: linear-gradient(180deg, var(--glass-top), var(--glass-bottom));
    border: 1px solid var(--rim);
    /* No outer --shadow: the window is clipped to the panel (search_set_shape), which would cut it off. */
    box-shadow: inset 0 1px 0 var(--rim-inner);
    overflow: hidden;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: var(--icon-gap);
    height: calc(var(--row-h) + var(--icon-gap));
    padding: 0 var(--icon-gap);
    border-bottom: 1px solid var(--separator);
    flex: none;
  }
  input {
    flex: 1;
    min-width: 0;
    border: 0;
    outline: none;
    background: transparent;
    color: var(--text);
    font: inherit;
    font-size: var(--fs-clock);
  }
  input::placeholder {
    color: var(--text-dim);
  }
  .mode {
    flex: none;
    height: var(--btn);
    padding: 0 calc(var(--icon-gap) * 1.5);
    border: 0;
    border-radius: calc(var(--btn) / 2);
    background: var(--control);
    color: var(--text);
    font: inherit;
    font-size: var(--fs-small);
    font-weight: 600;
    cursor: default;
  }
  .mode.web {
    color: var(--ok);
  }
  .list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    scrollbar-width: none;
  }
  .row {
    display: flex;
    align-items: center;
    gap: var(--icon-gap);
    height: var(--row-h);
    padding: 0 var(--icon-gap);
    border-radius: calc(var(--row-h) / 4);
    cursor: default;
  }
  .row.sel {
    background: var(--control);
  }
  .icon {
    flex: none;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: calc(var(--icon) * 0.75);
    height: calc(var(--icon) * 0.75);
  }
  .icon img {
    width: 100%;
    height: 100%;
  }
  .title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--fs-label);
    font-weight: 500;
  }
  .sub {
    flex: none;
    max-width: 45%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--fs-small);
    color: var(--text-dim);
  }
  .empty,
  .error {
    padding: var(--icon-gap);
    font-size: var(--fs-small);
    color: var(--text-dim);
  }
  .error {
    color: var(--bad);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    flex: none;
  }
  .power {
    flex: none;
    display: flex;
    align-items: center;
    gap: calc(var(--icon-gap) / 2);
    height: calc(var(--row-h) + var(--icon-gap) / 2);
    padding: 0 calc(var(--icon-gap) / 2);
    border-top: 1px solid var(--separator);
  }
  .grow {
    flex: 1;
  }
  .ask {
    flex: 1;
    font-size: var(--fs-label);
    font-weight: 500;
    padding-left: calc(var(--icon-gap) / 2);
  }
  .pbtn {
    display: inline-flex;
    align-items: center;
    gap: calc(var(--icon-gap) / 2);
    height: var(--btn);
    padding: 0 calc(var(--icon-gap) * 1.25);
    border: 0;
    border-radius: calc(var(--btn) / 2);
    background: transparent;
    color: var(--text);
    font: inherit;
    font-size: var(--fs-small);
    font-weight: 500;
    cursor: default;
    transition: background var(--t-hover) var(--ease);
  }
  .pbtn:hover {
    background: var(--control);
  }
  .pbtn.danger {
    background: var(--control);
    color: var(--bad);
    font-weight: 600;
  }
  .glyph {
    width: var(--status-icon);
    height: var(--status-icon);
    fill: none;
    stroke: currentColor;
    stroke-width: 1.7;
    stroke-linecap: round;
    stroke-linejoin: round;
    flex: none;
  }
  .bar .glyph {
    color: var(--text-dim);
  }
</style>
