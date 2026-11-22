// Dev only (T16): a fake backend so `npm run dev` in a plain browser can show the dock without Tauri, for example
// http://127.0.0.1:1420/?orientation=vertical&spot=right-middle&mode=full. +page.svelte calls this only behind
// `import.meta.env.DEV`, so release builds drop it. Sample data only; nothing is sent anywhere.
import { mockIPC } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import { pinOf, type Anchor, type Orientation } from "$lib/dockState";
import type { PlacementEvent, Spot } from "$lib/ipc";
import { GLANCE_EVENT, type Glance, type NextEvent, type TaskView } from "$lib/ipc/glance";

const PINS = [
  ...["Browser", "Files", "Code", "Music", "Terminal"].map((name) => ({ id: name.toLowerCase(), name, launch: "", iconPath: null })),
  // The usage badge matches pins by Store package family (T25 `usageAppFor`), so these ids show it.
  { id: "Claude_x!Claude", name: "Claude", launch: "", iconPath: null },
  { id: "OpenAI.Codex_x!App", name: "Codex", launch: "", iconPath: null },
];
// `&claude=N&codex=N` set the mock 5-hour % left (default 64 and 15); `&usage=none` makes both unavailable.
function mockUsage(q: URLSearchParams) {
  const now = Date.now();
  const one = (app: "claude" | "codex", def: number) =>
    q.get("usage") === "none"
      ? { app, state: "unavailable" }
      : { app, state: "ok", leftPct: Number(q.get(app) ?? def), resetsAt: new Date(now + 2 * 3600e3).toISOString(), seenAt: new Date(now - 60e3).toISOString(), stale: false, resetSince: false };
  return [one("claude", 64), one("codex", 15)];
}
const win = (hwnd: number, title: string, isForeground = false) => ({ hwnd, title, isForeground, isMinimized: false });
const GROUPS = [
  { appId: "browser", name: "Browser", iconPath: null, pinned: true, windows: [win(1, "Driftbar - Browser", true)] },
  { appId: "code", name: "Code", iconPath: null, pinned: true, windows: [win(2, "+page.svelte - Code")] },
  { appId: "terminal", name: "Terminal", iconPath: null, pinned: true, windows: [win(3, "Terminal")] },
  { appId: "notes", name: "Notes", iconPath: null, pinned: false, windows: [win(4, "Notes")] },
  { appId: "mail", name: "Mail", iconPath: null, pinned: false, windows: [win(5, "Inbox - Mail")] },
];
const MEDIA = { title: "Slow Orbit", artist: "Example Artist", artId: 1, artUrl: null, status: "playing", canNext: true, canPrev: true };
const STATUS = { wifi: { connected: true, signal: 80 }, volume: { level: 40, muted: false }, battery: { percent: 82, charging: false } };

export function installDevMock(q: URLSearchParams): void {
  // `&extra=N` opens N more apps (the vertical column then scrolls).
  const extra = Array.from({ length: Number(q.get("extra")) || 0 }, (_, i) => ({ appId: `app${i}`, name: `App ${i + 1}`, iconPath: null, pinned: false, windows: [win(10 + i, `App ${i + 1}`)] }));
  const orientation: Orientation = q.get("orientation") === "vertical" ? "vertical" : "horizontal";
  const spot = (q.get("spot") as Spot | null) ?? (orientation === "vertical" ? "right-middle" : "bottom-middle");
  const mode = q.get("mode") === "pill" ? "pill" : "full";
  const w = window.innerWidth;
  const h = window.innerHeight;
  const anchor: Anchor =
    orientation === "horizontal"
      ? { x: w / 2, y: h - 12, h: "center", v: "end" }
      : spot === "left-middle"
        ? { x: 12, y: h / 2 + 92.5, h: "start", v: "center" }
        : { x: w - 12, y: h / 2 + 92.5, h: "end", v: "center" };
  const layout: PlacementEvent = {
    seq: 1,
    phase: "layout",
    monitor: "dev",
    spot,
    orientation,
    progress: 1,
    ms: 0,
    cross: false,
    contentOpacity: 1,
    shapes: { main: { x: 0, y: 0, w: 0, h: 0 }, island: null },
    anchor,
    pin: pinOf(anchor),
    boxWidth: w,
    boxHeight: h,
    maxWidth: w - 24,
  };
  // A wallpaper stand-in, so the CSS glass reads as it does over a desktop.
  document.body.style.background = "radial-gradient(40% 60% at 20% 30%, #6a2fd1, transparent 70%), radial-gradient(38% 62% at 90% 30%, #0f6c8f, transparent 70%), radial-gradient(50% 60% at 55% 95%, #b83a6b, transparent 70%), #0b0d18";
  glanceState = mockGlance(q, new Date());
  mockIPC(
    (cmd, args) => {
      switch (cmd) {
        case "get_glass":
          return "none";
        case "layout_dock":
        case "get_dock_layout":
          return layout;
        case "get_dock_mode":
          return { mode, seq: 0 };
        case "apps_pins":
          return PINS;
        case "ai_usage_get":
          return mockUsage(q);
        case "window_list_get":
          return [...GROUPS, ...extra];
        case "status_get":
          return STATUS;
        case "media_get":
          return MEDIA;
        case "hotkey_get":
          return "Alt+Space";
        case "apps_icon":
          throw new Error("no icons in the dev mock");
        default:
          return glanceCmd(cmd, args);
      }
    },
    { shouldMockEvents: true },
  );
}

// --- T26: glance sample data ------------------------------------------------------------------------------------------
// `&glance=` picks the event state, `&task=` the task state and `&pick=chosen` the override, all relative to now:
//   glance: normal ("in 25 min") | soon (8 min) | now (on, ends in 15) | hours (2 h 10) | tomorrow (Thu 9:00) | long
//           (long title) | ended (the first one ended a minute ago) | none ("No events") | connect | offline
//   task:   normal | long | none ("No tasks") | format (the active task's notes line didn't parse)
// Choose and Back to auto change the sample and send a `glance` event, as T24's backend will.

const MIN = 60_000;
const pad = (n: number) => String(n).padStart(2, "0");
/** RFC 3339 with the local offset, like the backend's event times. */
function rfc3339(d: Date): string {
  const off = -d.getTimezoneOffset();
  const sign = off >= 0 ? "+" : "-";
  const a = Math.abs(off);
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}:00${sign}${pad(Math.floor(a / 60))}:${pad(a % 60)}`;
}
/** Local ISO without an offset, like a task's due. */
function localIso(d: Date): string {
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}:00`;
}
const minute = (now: Date) => new Date(Math.floor(now.getTime() / MIN) * MIN);
const atDay = (now: Date, days: number, h: number, m = 0) => new Date(now.getFullYear(), now.getMonth(), now.getDate() + days, h, m);

function ev(id: string, title: string, start: Date, lenMin: number): NextEvent {
  return { id, title, start: rfc3339(start), end: rfc3339(new Date(start.getTime() + lenMin * MIN)), calendar: "primary", htmlLink: `https://calendar.google.com/calendar/event?eid=${id}` };
}

const TASKS: TaskView[] = [
  { id: "t1", title: "Problem set 6", due: null, importance: 4, estimateMin: 180, formatOk: true, list: "School" },
  { id: "t2", title: "Read chapter 9", due: null, importance: 3, estimateMin: 60, formatOk: true, list: "School" },
  { id: "t3", title: "Reply to lab partner", due: null, importance: 2, estimateMin: 20, formatOk: true, list: "Personal" },
  { id: "t4", title: "Review lecture notes", due: null, importance: 3, estimateMin: 60, formatOk: false, list: "School" },
];

let glanceState: Glance | null = null;
let glanceTasks: TaskView[] = [];
let autoTask = "t1";

/** The sample glance for the URL's states, at `now`. */
export function mockGlance(q: URLSearchParams, now: Date): Glance {
  const m = minute(now);
  const later = (min: number) => new Date(m.getTime() + min * MIN);
  const state = q.get("glance") ?? "normal";
  const team = ev("e2", "Team sync", later(130), 30);
  const lab = ev("e3", "Lab section", atDay(now, 1, 9), 90);
  const first: Record<string, NextEvent | null> = {
    normal: ev("e1", "Lecture", later(25), 80),
    soon: ev("e1", "Lecture", later(8), 80),
    now: ev("e1", "Lecture", later(-30), 45),
    hours: team,
    tomorrow: lab,
    long: ev("e1", "Department seminar: methods for very long event titles", later(40), 60),
    ended: ev("e0", "Office hours", later(-61), 60),
    offline: ev("e1", "Lecture", later(25), 80),
    none: null,
    connect: null,
  };
  const head = state in first ? first[state] : first.normal;
  const upcoming = head ? [head, ...(state === "hours" ? [lab] : state === "tomorrow" ? [] : state === "ended" ? [ev("e1", "Lecture", later(25), 80), team] : [team, lab])].slice(0, 3) : [];
  // Due dates: today 17:00, tomorrow (no time), Friday-ish, none.
  glanceTasks = TASKS.map((t, i) => ({
    ...t,
    due: [localIso(atDay(now, 0, 17)), localIso(atDay(now, 1, 23, 59)), localIso(atDay(now, 3, 23, 59)), null][i],
  }));
  const task = q.get("task") ?? "normal";
  if (task === "long") glanceTasks[0] = { ...glanceTasks[0], title: "Write the project proposal draft and send it for review" };
  if (task === "format") glanceTasks[0] = { ...glanceTasks[0], formatOk: false };
  if (task === "none") glanceTasks = [];
  const chosen = q.get("pick") === "chosen" ? "t3" : null;
  return compose(state === "connect" ? "no" : state === "offline" ? "offline" : "yes", head, upcoming, chosen);
}

function compose(connected: Glance["connected"], event: NextEvent | null, upcoming: NextEvent[], chosen: string | null): Glance {
  if (connected === "no") return { connected, event: null, upcoming: [], task: null, runnersUp: [], pick: "auto" };
  const active = glanceTasks.find((t) => t.id === chosen) ?? glanceTasks.find((t) => t.id === autoTask) ?? null;
  return { connected, event, upcoming, task: active, runnersUp: glanceTasks.filter((t) => t !== active).slice(0, 3), pick: chosen && active?.id === chosen ? "chosen" : "auto" };
}

function setPick(chosen: string | null) {
  const g = glanceState;
  if (!g) return;
  glanceState = compose(g.connected, g.event, g.upcoming, chosen);
  void emit(GLANCE_EVENT, glanceState);
}

/** The glance commands, shared by the dock's and the card's dev mocks. */
function glanceCmd(cmd: string, args: unknown): unknown {
  switch (cmd) {
    case "glance_get":
      return glanceState;
    case "glance_choose_task":
      setPick((args as { taskId: string }).taskId);
      return null;
    case "glance_back_to_auto":
      setPick(null);
      return null;
    case "glance_refresh":
    case "card_show":
    case "card_hide":
      return null;
    default:
      return null;
  }
}

/** Dev only (T26): the card route in a plain browser, `/card?kind=event|task&glance=…&task=…&pick=…`. */
export function installCardMock(q: URLSearchParams): void {
  glanceState = mockGlance(q, new Date());
  document.body.style.background = "radial-gradient(40% 60% at 20% 30%, #6a2fd1, transparent 70%), radial-gradient(38% 62% at 90% 30%, #0f6c8f, transparent 70%), radial-gradient(50% 60% at 55% 95%, #b83a6b, transparent 70%), #0b0d18";
  mockIPC((cmd, args) => glanceCmd(cmd, args), { shouldMockEvents: true });
}
