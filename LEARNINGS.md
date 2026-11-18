# Learnings (live, while working)

One line each: `time — what happened — which rule (if any) helped or got in the way`. The retro (Prompt 9) harvests this file. Anyone can append here; nobody edits the rules file while working.

- 2026-11-16 S2/§5: builder worktrees are created by the desktop app (its own path and branch naming), not `wt/Txx` + `feat/Txx`. The STATUS row records the real branch.
- 2026-11-17 Blur hunt: half a day chasing driver/debloat/sfc. The real cause was the "accent color on Start and taskbar" setting. Next time, diff the Personalize/DWM keys against Windows defaults first.
- 2026-11-17 S1/overnight: the app refuses to start new sessions from automated (event-driven) Lead turns, so overnight builders run as Lead background subagents in worktrees instead of separate sessions.
- 2026-11-17: `git worktree remove --force` on a scratch worktree with a junction to the main `node_modules` deleted its contents. Fixed with `npm ci`. For test merges, run `npm ci` in the scratch worktree instead of linking.
