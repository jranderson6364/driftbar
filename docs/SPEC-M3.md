# Spec: milestone 3, "Glances: what I need to do now"

**Status:** approved by Jason (2026-11-19). Order per DECISIONS #32: M3 is the glances (calendar, tasks, AI usage); notifications are M4. Spec answers: DECISIONS #40.

Goal: without leaving the window he's in, Jason sees the **one task** he should be doing now, his **next event** with a countdown, and **how much Claude and Codex he has left**. These are the glances VISION's success metric names ("never open a separate app or tab just to check AI usage, my next event").

All M1 and M2 behaviour still holds: the takeover, the pill, fullscreen, Alt+Space, search, the moving dock, the vertical layout and drag. Each new glance has a horizontal and a vertical form.

All UI follows `docs/STYLE.md`. Before any build, the glances get a style board (horizontal and vertical, at rest and on hover) that Jason picks from (rule D3).

## Features
| # | Feature | Acceptance criterion (user-visible, testable) |
|---|---|---|
| 1 | **Sign in to Google once** | The first time, a "Connect Google" action in the dock menu opens the browser for Google sign-in (OAuth for desktop apps: loopback redirect with PKCE, read-only Calendar and Tasks scopes). After that Driftbar stays signed in across restarts with no further prompts. The refresh token lives in Windows Credential Manager, never in git, the config file or logs. The client ID and secret live in `.env`. "Disconnect Google" in the menu removes the token. With no connection, the task and event glances show a quiet "Connect Google" state and nothing else changes. |
| 2 | **Next event with a countdown** | The dock shows the next timed event from the Google calendars Jason picks (by default, the ones shown in Google Calendar, DECISIONS #43) and from any secret iCal (`.ics`) feed URLs in config (for example Canvas). It shows the title and "in 25 min" (whole minutes under an hour, then "in 2 h 10 min", then the day and time if it's tomorrow or later). From 10 minutes before the start it is highlighted (a token colour). While an event is on it shows "now · ends in 15 min". All-day events are skipped for the countdown. Hover or click shows the next three events. Clicking an event opens it in Google Calendar in Chrome. With nothing in the next 7 days it shows "No events". |
| 3 | **One task: the most pressing** | The dock shows one Google Tasks task, the one with the highest **pressing score** (#4), from all of Jason's task lists. Hover or click shows a card with the next three runner-ups, each with its due date, importance and estimate. With no open tasks it shows "No tasks". Completed tasks never show. |
| 4 | **Pressing score, a fixed formula** | Each task's notes may hold one line in the **task format** (below): importance 1–5, an estimate, and an optional due time. Missing values use defaults (importance 3, estimate 1 h, due 23:59 on the due date). Tasks with no due date rank after every task that has one. The score: `slack = hours until due − estimate hours`; `score = importance × 24 / (24 + max(slack, 0))`, doubled if `slack ≤ 0` (it's already too late to finish on time at the estimate). Highest score wins; ties go to the earlier due time. The formula lives in one pure, tested Rust function, with fixture tests for overdue, no due date, missing tags and ties. |
| 5 | **Override the pick** | In the task card Jason can choose any runner-up as the active task. It stays the shown task until it is completed in Google Tasks, deleted, or he clears the override ("Back to auto"). The override is saved in config and survives a restart. The card shows whether the pick is Auto or Chosen. |
| 6 | **AI usage on the app icons** | The pinned **Claude** and **Codex** icons each carry a small usage mark on or just under the icon (a thin bar or ring, decided at the style board) showing roughly how much of the plan's **5-hour limit** is left (only the 5-hour window; weekly limits are ignored, DECISIONS #42). It turns to a warning token colour at ≤ 20% left and to empty at 0%. Hover on the icon adds "Claude: about 60% left · resets in 2 h" to its existing tooltip or window list. In the vertical dock the mark sits beside the icon. If a source can't be read, the mark is hidden (no wrong numbers) and the hover says "Usage unavailable". It is never more than 5 minutes stale while the app is in use (VISION), and it never blocks clicking the icon. **Not verified that either number can be read without a fragile web scrape: the slice decides** (see Vertical slice). |
| 7 | **Light on the PC** | Calendar and tasks refresh every 5 minutes, after the PC wakes, and when Jason opens a glance card. AI usage refreshes every 5 minutes or when its local source changes. Countdown text updates once a minute, on the minute, with no animation loop. Network errors keep the last good data with a quiet "offline" note after 15 minutes. Idle stays < 1% CPU and < 150 MB, measured as in M1 #1. Nothing about the tasks, events or usage is sent anywhere except the Google API calls needed to read them. |

## Task format (Google Tasks notes)
One line anywhere in a task's notes (the rest of the notes is free text):

```
driftbar: imp 4 · est 2h · due 17:00
```

- `imp`: importance 1–5. 5 = affects a grade, money, health or someone waiting on him; 3 = normal; 1 = nice to have.
- `est`: time it will take: `20m`, `1h`, `1.5h`, `3h`.
- `due` (optional): the time of day on the task's due date, 24-hour. Google Tasks stores only the date.
- Case-insensitive, any order, `·`, `,` or spaces between fields. An unparseable line is ignored (defaults apply) and the hover card says "format?" for that task.

### Prompt for Jason's daily Codex workflow
```
Go through my open Google Tasks. For each task whose notes have no "driftbar:" line,
or whose line is clearly out of date, add or fix exactly one line in its notes:

  driftbar: imp <1-5> · est <time> · due <HH:MM>

imp (importance): 5 = affects a grade, money, health, or someone waiting on me;
  4 = graded or committed work; 3 = normal; 2 = would be good to do; 1 = nice to have.
est (estimate): how long it will really take me, rounded to 20m, 40m, 1h, 1.5h, 2h, 3h, 4h,
  6h or 8h. Base it on the task type: a pset is 3-6h, a reading 1h, an email 20m.
  If the notes or title say how long, use that. Err on the long side for unfamiliar work.
due: the time of day it's due, 24-hour (Canvas usually 23:59; a class deadline is the
  class start time). Leave "due" out if there is no specific time.

Keep the rest of the notes exactly as they are, and change nothing else (titles, dates,
lists). Then list each task you changed with its new line, and any you weren't sure
about with your question.
```

## Architecture changes
- **New Rust module `google`:** desktop OAuth (loopback + PKCE), the token in Credential Manager, and read-only clients for Calendar (`events.list` over the picked calendars) and Tasks (`tasklists.list`, `tasks.list`, open tasks only).
- **New Rust module `ics`:** fetch and parse `.ics` feeds (VEVENT, recurring events expanded for the next 7 days, time zones).
- **New Rust module `glance`:** merges the events, parses the task format, ranks tasks (#4, pure and tested), applies the override, and emits a `glance` event to the front end when anything changes.
- **New Rust module `ai_usage`:** one reader per source (Claude, Codex) chosen by the slice. It emits `{ app, leftPct, resetsAt, stale }` or "unavailable".
- **Front end:** new dock slots `NextEvent` and `Task` (horizontal and vertical forms, each with a hover card). The usage mark is added to the app icon in `Apps.svelte`. Everything goes through `src/lib/ipc.ts`.
- **Config:** `glance: { calendars: [ids] | "all", icsFeeds: [urls], taskOverride: { taskId } | null }`. Feed URLs are secret-like: config only, never logged in full.

## Vertical slice (phase V) = the riskiest-assumption spike
On Jason's PC, in this order:
1. **AI usage sources (riskiest).** Find a way to read each plan's "how much is left" for Claude and for Codex, preferring local files the CLIs already write, then an official endpoint, and a web-session scrape only as a last resort with Jason's OK. For each: what it reads, how fresh it is, and whether it works when the CLI isn't running. If a source can't be read reliably, decide with Jason: hide that mark, show "last seen" from the CLI's own data, or drop it.
2. **Google sign-in that stays signed in.** One OAuth sign-in, then a restart and a day later still signed in. Risk (not verified): a Google OAuth app left in "Testing" status issues refresh tokens that expire after 7 days; the slice checks whether moving the personal app to "In production" (unverified) avoids it.
3. **One real event and one real task** on the dock, from Jason's accounts, refreshed within 5 minutes of a change on his phone.

If 1 fails for both sources, revisit #6 before Waves. If 2 can't stay signed in, fall back to the secret iCal link for the calendar and decide tasks with Jason.

## Out of scope for this milestone
- Writing to Google (completing, adding or editing tasks or events from the dock). Clicking opens Google instead.
- LLM ranking (parked: formula first, DECISIONS #40).
- Outlook / Microsoft 365, Canvas API, Microsoft To Do (an `.ics` feed covers Canvas's calendar).
- API spend in dollars.
- Notifications (M4).
