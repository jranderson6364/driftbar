// T17: which presses may drag the dock (SPEC-M2 #7). Pure, so vitest needs no DOM.
// The dock's empty background and the clock drag the dock; every other control (app icons, which drag to reorder pins,
// status icons, now playing, the search button) keeps its own press.

/** One element on the press's path, from the target up to (not including) the dock surface. */
export type PathNode = { tag: string; classes: readonly string[]; role?: string | null; draggable?: boolean };

/** The clock's button: a drag handle even though it is a button (a plain click still opens the calendar). */
export const CLOCK_CLASS = "clock-group";

const CONTROL_TAGS = new Set(["button", "a", "input", "select", "textarea", "img"]);
const CONTROL_ROLES = new Set(["button", "link", "slider", "menuitem", "tab", "checkbox"]);

const isControl = (n: PathNode) => CONTROL_TAGS.has(n.tag.toLowerCase()) || (n.role != null && CONTROL_ROLES.has(n.role)) || n.draggable === true;

/** Whether a press whose path (target first) is `path` may start a dock drag. */
export function isDragHandle(path: readonly PathNode[]): boolean {
  for (const n of path) {
    if (n.classes.includes(CLOCK_CLASS)) return true;
    if (isControl(n)) return false;
  }
  return true;
}

/** The press moved far enough to be a drag, not a click (`threshold` in px, the `--dock-drag-threshold` token). */
export function pastThreshold(dx: number, dy: number, threshold: number): boolean {
  return dx * dx + dy * dy >= threshold * threshold;
}

/** The press's path as PathNodes: from `target` up to, not including, `root`. */
export function pathOf(target: EventTarget | null, root: Element): PathNode[] {
  const out: PathNode[] = [];
  for (let el = target instanceof Element ? target : null; el && el !== root; el = el.parentElement) {
    out.push({ tag: el.tagName, classes: Array.from(el.classList), role: el.getAttribute("role"), draggable: el.getAttribute("draggable") === "true" });
  }
  return out;
}
