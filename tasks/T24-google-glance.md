# T24: Google and glance backend (M3 wave 2)

Milestone 3, wave 2. Worktree of its own, one builder.

- **Spec section:** `docs/SPEC-M3.md` #1 (sign in once), #2 (next event), #3–#5 (one task, the formula, the override), #7 (light on the PC), the task format. DECISIONS #40, #43, #44.
- **Owns (only files it may edit):** `src-tauri/src/google.rs`, `src-tauri/src/ics.rs`, `src-tauri/src/glance.rs`, `src/lib/ipc/glance.ts` (implementations only; the types are frozen by T23), tests beside them, `tasks/handoff/T24.md`.
- **Don't touch:** `lib.rs`, `config.rs`, `Cargo.toml` (request changes in the handoff), every front-end component, `card.rs`.
- **Needs:** T23 merged. Read `tasks/handoff/T22.md` and the probe `src-tauri/examples/google_probe.rs` on branch `claude/feat-t22-14ba6e` (`git show claude/feat-t22-14ba6e:src-tauri/examples/google_probe.rs`). Port its OAuth, PKCE, Credential Manager, URL building, scope check and ranking, with its tests.

## Do
1. **`google`:** `connect` runs the desktop OAuth flow (loopback, PKCE, `access_type=offline`, the two read-only scopes) on a worker thread and opens the browser. `disconnect` deletes the Credential Manager entry `Driftbar/google` **and** revokes the token at `oauth2.googleapis.com/revoke`. `connected()` is true when a stored token refreshes. Access tokens live in memory only. No tokens or client values in logs or errors.
2. **`ics`:** fetch each `glance.icsFeeds` URL, parse VEVENTs, expand recurrences for the next 7 days, handle time zones. Never log a feed URL in full.
3. **`glance`:** merges the events from the visible calendars (DECISIONS #43) and the feeds, skipping all-day, cancelled and declined events, de-duplicated. Parses the `driftbar:` notes line, ranks open tasks by SPEC-M3 #4, applies the override from config, and clears it when that task is completed or gone. Emits the T23 `glance` event when anything changes.
4. **Refresh (#7):** every 5 minutes, on wake from sleep, after `glance_refresh` (sent when a card opens), and right after connect. Network errors keep the last good data; after 15 minutes `connected` becomes `"offline"`. No other timers. Measure: idle < 1% CPU over 5 minutes in a `DRIFTBAR_NO_TAKEOVER=1` run.
5. **Commands:** implement the T23 stubs `glance_get`, `glance_choose_task`, `glance_back_to_auto`, `glance_refresh`, `google_connect`, `google_disconnect`.

## Rules
- Jason's real token is already in Credential Manager (`Driftbar/google`, from T22, issued 2026-11-19 22:48 under the production app). **Don't delete it or sign in again**: test disconnect on a throwaway target, as T22 did. The day-8 check on 2026-11-27 needs it.
- Titles of real events and tasks go to the terminal only, never into the handoff or a commit.
- `DRIFTBAR_NO_TAKEOVER=1` launches only. Jason's Driftbar is probably running. Never stop it.

## Done when
- [ ] `npm test` and `npm run check` pass, with tests for the format parser, ranking (overdue, no due date, ties, defaults), override clearing, event merge (hidden calendars, all-day, declined, duplicates, recurrence) and the offline state, with fake time where it matters.
- [ ] A no-takeover run logs a `glance` event built from Jason's real data: counts and times only. Show it.
- [ ] `tasks/handoff/T24.md`: changed, verified, NOT verified, requests.
