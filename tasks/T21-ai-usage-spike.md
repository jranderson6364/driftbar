# T21: AI usage sources spike (M3 slice step 1)

Milestone 3. Worktree of its own, one builder. A spike: findings and throwaway probe scripts, no app code.

- **Spec section:** `docs/SPEC-M3.md` #6 (AI usage on the app icons) and "Vertical slice" step 1.
- **Owns (only files it may edit):** `tasks/handoff/T21.md` and probe scripts under `tasks/handoff/T21/`.
- **Don't touch:** `src/`, `src-tauri/`, `docs/*`, `STATUS.md`, other task files.
- **Needs:** nothing.

## Goal
Decide, for **Claude** (Jason's Claude subscription: the session and weekly limits Claude Code and claude.ai share) and for **Codex** (his ChatGPT plan's limits as Codex uses them), whether Driftbar can read roughly **how much of the current limit is left and when it resets**, at most 5 minutes stale, cheaply and without breaking on every update.

## Look, in this order of preference
1. **Local files the tools already write**, read-only. For example (not verified): Codex CLI session logs under `~/.codex/` that may record rate-limit percentages and reset times; Claude Code's data under `~/.claude/` and what it passes to a status line command. Find the exact files and fields.
2. **An official, documented endpoint or CLI command** that reports plan usage.
3. **Last resort, report only:** an undocumented web endpoint that needs the browser session. Describe it; do **not** call it with Jason's cookies or tokens. Jason decides.

## For each candidate source, report
- The exact path or command, and the field names. Show the field structure with the values replaced or rounded, never raw content.
- What it means (percent used or left, which window: 5-hour, weekly), and how it compares to what the app itself shows (Jason can read `/usage` in Claude Code or the Codex usage page; ask the Lead to ask him if needed).
- Freshness: is it only updated while the tool runs? What does Driftbar show after a day without using it? Is the reset time enough to say "reset since"?
- Cost to read: file size, how often it's written, whether tailing or a directory watch is enough.
- Fragility: is it documented, versioned, or likely to change?
- A recommendation: use it, use it with a "last seen" label, or no.

## Rules
- **Privacy:** the session logs hold Jason's conversations. Read only the fields you need. Never copy prompts, replies, file contents, account IDs, emails or tokens into the handoff, the scripts' output or a commit. Probe scripts print only the usage numbers and field names.
- Read-only: don't edit, move or delete anything under `~/.codex` or `~/.claude`. No network calls with Jason's credentials. No registry or settings changes.
- Time box: about 2 hours. Stop early if both sources are settled.

## Done when
- [ ] For each of Claude and Codex: a recommended source (or "none found"), with a probe script run on Jason's PC that prints the current left % and reset time. Show the command and its output.
- [ ] The probe's number matches what the app itself shows, or the difference is explained (or NOT verified, with why).

## Handoff
Write `tasks/handoff/T21.md`: the sources found, the recommendation for each, a sketch of the `ai_usage` reader (what to watch, how to parse, what "unavailable" means), what you did NOT verify, and questions for Jason.
