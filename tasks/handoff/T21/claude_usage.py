"""T21 probe: Claude plan limits from local files (read-only).

Run:  python -I tasks/handoff/T21/claude_usage.py
Prints only usage numbers. Never prints the org id or anything else.

Sources, best first:
 A. The status-line tee file (claude_usage_tee.ps1): %LOCALAPPDATA%\\Driftbar\\claude-usage.json,
    or $DRIFTBAR_CLAUDE_USAGE. Has used % and reset time for the 5-hour and 7-day windows.
 B. The Claude desktop app's own sampler: %APPDATA%\\Claude\\plan-usage-history.json
    = { version: 2, samples: [ { t: unix ms, org: <id>, u: { fh, cw, oa } } ] }.
    Field meanings are INFERRED (not documented): fh = five-hour used %, cw = current-week used %,
    oa = a weekly per-model (Opus?) used %. No reset times. Sampled rarely.
"""
import datetime as dt
import json
import os
import sys

NAMES = {"five_hour": "5h", "seven_day": "weekly"}


def from_tee(path):
    with open(path, encoding="utf-8") as fh:
        d = json.load(fh)
    now = dt.datetime.now(dt.timezone.utc)
    seen = dt.datetime.fromtimestamp(d["seen_at"], dt.timezone.utc)
    print(f"claude[tee]: last seen {seen.astimezone():%Y-%m-%d %H:%M} local ({(now - seen).total_seconds() / 60:.0f} min ago)")
    lefts = []
    for key, w in d.get("windows", {}).items():
        left = 100 - float(w["used_percentage"])
        reset = dt.datetime.fromtimestamp(int(w["resets_at"]), dt.timezone.utc)
        name = NAMES.get(key, key)
        if reset <= now:
            print(f"claude[tee]: {name:6} reset since last seen (was {left:.0f}% left)")
            lefts.append(100.0)
        else:
            print(f"claude[tee]: {name:6} {left:.0f}% left, resets {reset.astimezone():%a %d %b %H:%M} (in {(reset - now).total_seconds() / 3600:.1f} h)")
            lefts.append(left)
    if lefts:
        print(f"claude[tee]: mark (binding = min of windows) = {min(lefts):.0f}% left")


def from_desktop(path):
    with open(path, encoding="utf-8") as fh:
        d = json.load(fh)
    samples = d.get("samples") or []
    if not samples:
        print("claude[desktop]: no samples")
        return
    s = max(samples, key=lambda x: x.get("t", 0))
    t = dt.datetime.fromtimestamp(s["t"] / 1000).astimezone()
    age_h = (dt.datetime.now().astimezone() - t).total_seconds() / 3600
    u = s.get("u") or {}
    print(f"claude[desktop]: version={d.get('version')} samples={len(samples)} newest {t:%Y-%m-%d %H:%M} local ({age_h:.1f} h ago)")
    print(f"claude[desktop]: fh (5h, inferred)     {100 - u.get('fh', 0):.0f}% left")
    print(f"claude[desktop]: cw (weekly, inferred) {100 - u.get('cw', 0):.0f}% left")
    print(f"claude[desktop]: oa (per-model weekly?, inferred) {100 - u.get('oa', 0):.0f}% left")
    print("claude[desktop]: no reset time in this file")


def main():
    tee = os.environ.get("DRIFTBAR_CLAUDE_USAGE") or os.path.join(os.environ.get("LOCALAPPDATA", ""), "Driftbar", "claude-usage.json")
    desk = os.path.join(os.environ.get("APPDATA", ""), "Claude", "plan-usage-history.json")
    found = False
    for label, path, fn in (("tee", tee, from_tee), ("desktop", desk, from_desktop)):
        if os.path.isfile(path):
            found = True
            fn(path)
        else:
            print(f"claude[{label}]: not present")
    if not found:
        print("claude: usage unavailable")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
