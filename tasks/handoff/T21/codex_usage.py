"""T21 probe: Codex plan limits from the Codex rollout logs (read-only).

Run:  python -I tasks/handoff/T21/codex_usage.py
Prints only usage numbers and field names. It never prints prompts, replies,
paths, account ids or tokens. It opens nothing for writing under ~/.codex.

Source: `event_msg` lines with payload.type == "token_count" in
~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl. Each one carries
payload.rate_limits = { limit_id, primary, secondary, credits, plan_type, ... },
where primary/secondary = { used_percent, window_minutes, resets_at (unix s) }.

Which files: the file mtime is NOT reliable (Codex keeps rollouts open and
resumed sessions append to old date dirs), so the probe uses
~/.codex/state_5.sqlite `threads.rollout_path` ordered by `updated_at_ms`,
plus the last 8 date dirs as a fallback, and takes the newest event by the
event's own `timestamp`.
"""
import datetime as dt
import glob
import json
import os
import sqlite3
import sys

CODEX = os.path.join(os.path.expanduser("~"), ".codex")
TAIL_BYTES = 4 * 1024 * 1024  # rate_limits lines repeat every turn; the tail is enough
WINDOW_NAMES = {300: "5h", 10080: "weekly"}


def candidate_files():
    files = []
    try:
        con = sqlite3.connect("file:" + os.path.join(CODEX, "state_5.sqlite") + "?mode=ro", uri=True)
        rows = con.execute(
            "select rollout_path from threads where rollout_path is not null "
            "order by updated_at_ms desc limit 10"
        ).fetchall()
        con.close()
        files += [r[0] for r in rows]
    except sqlite3.Error:
        pass  # fall back to the date dirs
    today = dt.date.today()
    for d in range(8):
        day = today - dt.timedelta(days=d)
        files += glob.glob(os.path.join(CODEX, "sessions", f"{day:%Y}", f"{day:%m}", f"{day:%d}", "rollout-*.jsonl"))
    seen, out = set(), []
    for f in files:
        k = os.path.normcase(os.path.abspath(f))
        if k not in seen and os.path.isfile(f):
            seen.add(k)
            out.append(f)
    return out


def latest_in(path):
    """Newest non-null rate_limits with limit_id 'codex' in the file's tail."""
    size = os.path.getsize(path)
    with open(path, "rb") as fh:
        fh.seek(max(0, size - TAIL_BYTES))
        tail = fh.read()
    best = None
    for raw in tail.split(b"\n"):
        if b'"rate_limits":{' not in raw:
            continue  # skips "rate_limits":null and every other line unparsed
        try:
            ev = json.loads(raw)
        except ValueError:
            continue  # first partial line of the tail, or a line mid-write
        rl = (ev.get("payload") or {}).get("rate_limits") or {}
        if rl.get("limit_id") not in (None, "codex"):
            continue  # e.g. "premium" bucket must not overwrite the codex one
        ts = ev.get("timestamp")
        if ts and (best is None or ts > best[0]):
            best = (ts, rl)
    return best


def main():
    files = candidate_files()
    best = None
    for f in files:
        b = latest_in(f)
        if b and (best is None or b[0] > best[0]):
            best = b
    if not best:
        print("codex: usage unavailable (no rate_limits event found)")
        return 1
    ts, rl = best
    now = dt.datetime.now(dt.timezone.utc)
    seen = dt.datetime.fromisoformat(ts.replace("Z", "+00:00"))
    print(f"codex: scanned {len(files)} rollout files")
    print(f"codex: last seen {seen.astimezone():%Y-%m-%d %H:%M} local ({(now - seen).total_seconds() / 60:.0f} min ago)")
    print(f"codex: limit_id={rl.get('limit_id')} plan_type={'set' if rl.get('plan_type') else 'none'}")
    windows = [w for w in (rl.get("primary"), rl.get("secondary")) if w]
    lefts = []
    for w in windows:
        name = WINDOW_NAMES.get(w.get("window_minutes"), f"{w.get('window_minutes')}min")
        left = 100 - float(w["used_percent"])
        reset = dt.datetime.fromtimestamp(int(w["resets_at"]), dt.timezone.utc)
        if reset <= now:
            print(f"codex: {name:6} reset since last seen (was {left:.0f}% left; reset {reset.astimezone():%a %d %b %H:%M})")
            lefts.append(100.0)
        else:
            hrs = (reset - now).total_seconds() / 3600
            print(f"codex: {name:6} {left:.0f}% left, resets {reset.astimezone():%a %d %b %H:%M} (in {hrs:.1f} h)")
            lefts.append(left)
    if lefts:
        print(f"codex: mark (binding = min of windows) = {min(lefts):.0f}% left")
    return 0


if __name__ == "__main__":
    sys.exit(main())
