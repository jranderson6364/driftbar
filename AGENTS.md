# Driftbar: agent instructions

Rules: `docs/RULES.md` (a snapshot of the kit's project rules). Read it once per session; it governs phases, roles and rules.

**Routing in this repo:** Claude Code is the Lead. Codex works here as Operator (computer use, GUI, email, asset fetching) or as a builder in its own worktree when a task file assigns it. This overrides the general "Codex is primary" routing in `Downloads/AGENTS.md` for this repo only.

## Start every session by reading
1. `STATUS.md`: the current phase, the wave table, and who owns what.
2. `docs/VISION.md` and the relevant part of `docs/SPEC.md`.
3. Your task file in `tasks/`, if you are a builder. Read `docs/STYLE.md` for any UI work.

## Roles
- **Lead** is the single main Claude Code session. It owns VISION, SPEC, DECISIONS, STATUS.md and `tasks/`, and does the merges.
- **Builders** work only in `wt/Txx` (branch `feat/Txx`) and edit only the files their task "Owns". They finish by writing `tasks/handoff/Txx.md`.
- **Operator** (Codex, with computer use) does device, GUI and account steps. It never edits code.

## Always
- "Done when" must be observable. Show the command and its output.
- On a bug's second report, root-cause it with a failing test before fixing.
- "Implemented" means verified on the target. Label anything else as not verified.
- New vision ideas go to `docs/VISION.md`, under Parking lot. Don't act on them mid-wave.
- If a rule got in the way, add one line to `LEARNINGS.md`. Never edit the rules file.

## Never
- Commit or print secrets. They live in `.env`, which is gitignored.
- Edit files another task owns.

## Commands
- Run/dev: `powershell -ExecutionPolicy Bypass -File scripts\dev.ps1` (or `npm run start` in a fresh terminal). Opens the desktop window; no LAN URL, since this is a Windows app. Front end at http://127.0.0.1:1420.
- Tests: `npm test` (vitest, then `cargo test`). `npm run test:web` and `npm run test:rust` run them separately.
- Typecheck/lint: `npm run check` (svelte-check + `cargo clippy -D warnings`). Release build: `npm run tauri build`.
- Old terminal says `cargo` not found? Open a new one; `scripts\dev.ps1` refreshes PATH itself.
- Styling: tokens only, from `src/styles/tokens.css` (docs/STYLE.md). Backend calls: only through `src/lib/ipc.ts`.
