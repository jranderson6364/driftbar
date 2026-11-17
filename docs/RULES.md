<!-- Snapshot copied 2026-11-16 by new-project.ps1. Don't edit here: propose changes in LEARNINGS.md; the retro updates the source kit. -->

# Project Rules (general software / product work)

**Version 1.1, 2026-11-16.** This is a living document that improves through the retro loop described at the bottom. The evidence for these rules is in [`LESSONS.md`](LESSONS.md) and [`../DEVELOPER_HABITS.md`](../DEVELOPER_HABITS.md). For hackathons, use [`../hackathon/HACKATHON_RULES.md`](../hackathon/HACKATHON_RULES.md) instead; it's the same system with a clock attached.

**Start a project in about 1 minute:**
```powershell
powershell -ExecutionPolicy Bypass -File "$HOME\Vault\tooling\playbooks\tools\new-project.ps1" -Kind project -Path <repo folder> -Name "<Project>"
```
Then open one Claude Code session there and paste **Prompt 0 (Lead kickoff)** from [`PROMPTS.md`](PROMPTS.md).

---

## 1. The shape of a project

```
 FRAME          SPEC            SKELETON         SLICE            WAVES                       HARDEN      SHIP      RETRO
 VISION.md      SPEC.md with    repo, run        one real path    task files → worktrees →    review,     demo /    LESSONS +
 (interview)    acceptance      script, tests,   on the real      merge → device test →       edge cases  release   rule diff
                criteria        secrets, CI-lite device           STATUS.md
```
These are phases, not a calendar. Each one ends at a gate, and you only move forward once the gate is met. Going back is fine. Skipping a phase is not.

## 2. Phase gates

| ID | Phase | Exit criterion |
|---|---|---|
| F | **Frame** | `docs/VISION.md` covers the problem, the user, the one success metric, the non-goals and the "why now". You wrote or approved every line. |
| S | **Spec** | `docs/SPEC.md` has a user-visible acceptance criterion for each feature in the first milestone, and `docs/DECISIONS.md` exists. Use the "interview me, then write SPEC.md" prompt, and build in a fresh session. |
| K | **Skeleton** | One command runs the app (a `dev` script or `.claude/launch.json`, printing the LAN URL for a device). One command runs the tests. Secrets live in `.env`, and `.gitignore` is set. AGENTS.md lists the real commands. |
| V | **Vertical slice** | One core path works end to end **on the real target** (device or browser). |
| W | **Waves** | Each milestone is a set of task files grouped into waves with no shared files. A wave is merged once tests pass, it has been tested on the device, and STATUS.md is updated. |
| H | **Harden** | A fresh-context review (`/code-review` or a read-only reviewer) is done. Every repeat bug has a regression test. There are no "not verified on device" items on the demo path. |
| R | **Ship + retro** | Released or demoed. Then run Prompt 9: the lessons and rule diff are proposed and approved. |

## 3. Session topology

```
                          ┌─────────────────────────────────┐
  You (product owner, ──► │ LEAD                             │  1 Claude Code session, strongest model.
  tester, final say)      │ owns VISION/SPEC/DECISIONS,      │  Plans, writes task files, merges,
                          │ STATUS.md, tasks/, merges        │  runs integration. Rarely writes feature code.
                          └──┬───────────┬───────────┬──────┘
                             │ task files│           │
          ┌──────────────────┘           │           └─────────────────┐
          ▼                              ▼                             ▼
   BUILDERS (2–4 per wave)        REVIEWER (fresh, read-only)    OPERATOR (Codex)
   worktree + branch per task,    before each wave merge and     device/GUI/computer use,
   "Owns" list, handoff file      at Harden; checks against      email, accounts, file fetching.
                                  SPEC.md                        Never edits code.
   RESEARCH (time-boxed, framed as a decision, returns ≤1 page with sources). Runs only when a decision needs it.
```

**What this looked like in Penquire (the proof it works):** waves T00 → T02–T06 → T07–T09 → T10, each task with an "Owns" column, a worktree per task, `tasks/handoff/Txx.md` and a `STATUS.md` table. Wave 1 merged with no conflicts. Use that layout every time, not only when you have spare time.

| ID | Rule |
|---|---|
| S1 | **One Lead per repo.** Only the Lead edits `STATUS.md`, merges and changes the plan. When its context fills, a new Lead starts with "Read STATUS.md, continue as Lead." Don't relay handoffs through chat. |
| S2 | **One task file, one worktree, one owner per file.** A builder that needs a file it doesn't own writes a request in its handoff instead of editing it. |
| S3 | **Two to four builders at a time.** Your review is the bottleneck, so don't run more than you can read. |
| S4 | **Claude Code leads by default.** The Lead is a Claude Code session. Codex is the Operator (device, GUI, accounts, email) and may build in its own worktree when a task file assigns it. The repo's `AGENTS.md` says so, which overrides the general "Codex is primary" routing in `Downloads/AGENTS.md` for that repo. To change it for one project, edit the tool line in `STATUS.md` and the routing line in `AGENTS.md`. The Operator never edits code. Don't bounce one bug between tools. |
| S5 | **Your input goes to the Lead.** Test notes, ideas and complaints all go there, and the Lead turns them into tasks. |
| S6 | **Use the cheapest model that can do the job.** Sonnet or Haiku for retrieval and boilerplate; the strongest model for architecture, hard debugging and design. Subagents cost about 15× the tokens of chat, so spend them on high-value parallel work. |

## 4. Rules

### Direction
| ID | Rule |
|---|---|
| D1 | **Vision changes go to a parking lot.** New ideas go to `VISION.md → Parking lot` with the date. They're reviewed only at a gate. There's no reframing mid-wave. (Penquire's education-suite, 3b1b and AIMES pivots; Roblox's "always be rethinking the idea".) |
| D2 | **Goals are measurable.** "As addicting as possible" becomes "D1 retention ≥ X in a 5-person playtest"; "seamless" becomes "≤ N taps, no visible re-render on zoom". |
| D3 | **Write the style down once.** `docs/STYLE.md` holds reference images, palette, type, spacing and a "never" list. Every UI prompt says "follow STYLE.md". (Penquire UI: "sloppy/vibecoded/jank" 9 times in a month.) |
| D4 | **Frame research as a decision.** "So I can choose A or B: ≤5 bullets, sources, and a recommendation." No "research literally everything". |

### Building
| ID | Rule |
|---|---|
| B1 | **Every request has "Done when".** It must be observable on the device or in tests, and the agent shows the command and its output. |
| B2 | **Second-report rule.** On a bug's second report, reproduce it, write a failing test or logged reproduction, find the root cause, then fix it. (The Penquire zoom/re-render bug was reported about 8 times over 15 days.) |
| B3 | **Automate toil the second time.** When you ask for the same chore twice (restart the dev server, "IP changed", re-tuning a value, re-pasting a config), script it: a `dev.ps1` that prints the URL, launch.json, a tuning panel, or MCP config in a file. (About 20 "restart the server" prompts.) |
| B4 | **Read status instead of asking for it.** Every session updates STATUS.md and its handoff before it ends, and you read the board. Ask "what's next?" only of the Lead, and only after it has read STATUS.md. |
| B5 | **Commit at every green test run.** Tag every build you install on the device. Merge through `main` only after the tests pass on the merged result. |
| B6 | **Keep checks in hooks, not in prose.** Anything that must always run (tests before stop, no secrets) belongs in a hook or deny rule. AGENTS.md is for what the agent can't infer. Keep it under about 150 lines. |
| B7 | **Keep secrets out of git and chat.** Use `.env` plus `.gitignore`, MCP config in files, and never paste tokens. |
| B8 | **A checkbox isn't evidence.** "Implemented" means verified on the target. Label anything else "not verified". (Penquire's own AGENTS.md rule; keep it.) |

### Prompting
| ID | Rule |
|---|---|
| P1 | Use the prompt shape: Goal · Context files · Rules · Steps · **Done when** · Don't touch · Report. (Your Socratic and Marketplace prompts already use it.) |
| P2 | End long dictations with "Number these back, then report each as done, not done or blocked." Or send them to the Lead as "turn this into task files". |
| P3 | After two failed corrections, `/clear` and rewrite the prompt. Don't send a third correction. |
| P4 | Use plan mode (or "write the plan, wait for my OK") for anything touching more than 3 files or crossing a module boundary. |

## 5. Task brief (written by the Lead)
```
Task: tasks/T07-<name>.md · worktree wt/T07 · branch feat/T07
Read AGENTS.md, docs/SPEC.md §<n>, docs/STYLE.md (if UI), your task file.
Owns: <files>. Don't touch: <files>. Needs: <tasks merged first>.
Done when: <tests / observable>. Show commands + output.
End: tasks/handoff/T07.md — changed, verified, NOT verified, requests.
```

## 6. How this file improves
0. **The repo holds a snapshot** (`docs/RULES.md`, copied by `new-project.ps1` with its version). This file stays the source of truth, and retro diffs go here.
1. **While working**, anyone appends a line to the repo's `LEARNINGS.md` when a rule caused friction or a mistake repeated. Agents only propose; they never edit this file.
2. **At each milestone, or when a project ends**, run **Prompt 9 (retro)**. It extracts your prompts, reads LEARNINGS.md, STATUS.md and the git log, adds rows to `LESSONS.md`, and proposes a diff to this file.
3. A lesson becomes a rule when it shows up in **two or more projects** or costs **more than half a day once**. You approve every change, and each approved change bumps the version and gets a changelog line.
4. Rules unused across two projects get questioned. Keep this file under about 250 lines.

## Sources (external)
- Claude Code best practices (short CLAUDE.md, spec interviews, worktrees, `/clear`, hooks, fresh-context review, subagent cost): https://code.claude.com/docs/en/best-practices
- Codex AGENTS.md discovery and size cap: https://learn.chatgpt.com/docs/agent-configuration/agents-md
- Orchestrator/worker practice (3–5 agents, one owner per file, plan approval before code, human-curated AGENTS.md): https://addyosmani.com/blog/code-agent-orchestra/
- Anthropic multi-agent research system (clear subagent briefs, effort scaling, token cost): https://www.anthropic.com/engineering/multi-agent-research-system

## Changelog
- **1.1 (2026-11-16):** Claude Code is the default Lead and Codex the default Operator (S4). Repos hold a rules snapshot in `docs/RULES.md`.
- **1.0 (2026-11-16):** First version, from Penquire (task waves, zoom bug, UI churn, dev-server toil), Roblox (goal superlatives, idea churn), AIPhoto, Sage, Immerse the Bay, and the sources above.
