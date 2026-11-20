# T22: Google sign-in spike (M3 slice steps 2–3)

Milestone 3. Worktree of its own, one builder. A spike: a standalone probe, no changes to the running app.

- **Spec section:** `docs/SPEC-M3.md` #1 (sign in once), #2–#4 (event, task, the task format), "Vertical slice" steps 2–3.
- **Owns (only files it may edit):** `src-tauri/examples/google_probe.rs` (new), `src-tauri/Cargo.toml` (only `[dev-dependencies]` and an `[[example]]` entry for it), `tasks/handoff/T22.md`, and anything under `tasks/handoff/T22/`.
- **Don't touch:** `src/`, the rest of `src-tauri/`, `docs/*`, `STATUS.md`, other task files.
- **Needs:** `.env` in the main checkout (`C:\Users\jande\Projects\Driftbar\.env`, gitignored) with `GOOGLE_CLIENT_ID` and `GOOGLE_CLIENT_SECRET`. A worktree has no `.env`, so read it from that path. Never print, log or commit the values.

## Setup already done (by the Lead, 2026-11-19)
Google Cloud project "Driftbar" (`driftbar-515306`) has the Calendar and Tasks APIs on. Its OAuth consent screen is External, with scopes `calendar.readonly` and `tasks.readonly`, and Jason's Gmail is a test user. "Driftbar desktop" is a Desktop app client. The app is in **Testing** status. "Publish app" is greyed out ("complete your configuration on the Branding page", which has empty app home page, privacy policy and authorized domain fields).

## Goal
Prove that Driftbar can sign Jason in to Google once and then keep reading his calendar and tasks with no further prompts, and find out what Testing status costs.

1. **Sign in:** OAuth for installed apps: a loopback redirect on `127.0.0.1` with a random port, PKCE (S256), `access_type=offline`, the two read-only scopes. The probe opens the browser. **Jason clicks through the consent screen himself** (Google's "unverified app" warning, then allow). Ask the Lead to tell him when it's ready. Never click consent for him.
2. **Keep it:** store the refresh token in Windows Credential Manager (for example the `keyring` crate, target "Driftbar/google"), not in a file. `google_probe --status` refreshes the access token from the stored refresh token and reports whether that worked, with no browser.
3. **Read:** print the next 3 timed events across all of Jason's calendars (next 7 days, recurring expanded, all-day skipped), and his open tasks across all lists ranked by the SPEC-M3 #4 formula, with the `driftbar:` notes line parsed (defaults when missing). Print to the terminal only.
4. **Restart test:** run `--status` in a fresh process (and after a PC restart if one happens during the task).
5. **Testing-status cost:** Google's docs say an External app in Testing gets refresh tokens that expire after 7 days. Confirm this from Google's current documentation (link it) and record the token's issue time so the Lead can check on day 8. Then find the least it takes to publish: what the Branding page needs (home page and privacy policy URLs? an authorized domain?), and whether a published app with unverified sensitive scopes works for its owner past 7 days. **Report only. Don't publish or change the Google project.**
6. `--disconnect` deletes the stored token (SPEC-M3 #1).

## Rules
- **Privacy:** event and task titles print to the terminal only. In the handoff, show counts, times and field names, and replace titles with "<title>". No tokens or client values anywhere, including error messages (redact them).
- Read-only Google access. No writes to calendar or tasks.
- `DRIFTBAR_NO_TAKEOVER=1` if you launch the app at all (you shouldn't need to). Jason's Driftbar is probably running. Never stop it.

## Done when
- [ ] Sign-in completed once by Jason. `cargo run --example google_probe -- --status` in a new process prints "refresh ok" with no browser. Show the command and output, redacted.
- [ ] The probe prints 3 events and a ranked task list matching what Jason sees in Google Calendar and Tasks (ask the Lead to confirm with him), or NOT verified with why.
- [ ] The Testing-status answer: expiry confirmed or not, with a source, and what publishing needs.
- [ ] `cargo test` still passes, and clippy is clean for the example.
- [ ] `tasks/handoff/T22.md`: what works, the token issue time (for the day-8 check), NOT verified, and questions for Jason.
