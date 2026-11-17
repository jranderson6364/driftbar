# T08: Feedback from the takeover-on test (second taskbar, collapse delay, dock tint, outline)

Wave 4. Worktree `wt/T08`, branch `feat/T08`. One builder.

- **Spec section:** SPEC #11 (secondary taskbar hidden, DECISIONS #28), SPEC #2 (300 ms collapse, #29), STYLE (dock look and outline, #30).
- **Owns (only files it may edit):** `src-tauri/src/taskbar.rs`, `src/styles/tokens.css`, `src/routes/+page.svelte`, plus test files beside them.
- **Don't touch:** `docs/*`, `STATUS.md`, `tasks/*` (except your handoff), the manifests, `src/routes/search/+page.svelte` and every other module. Request anything else in the handoff, including the STYLE.md wording for the new dock tint.
- **Needs:** main at 3522e86 or later.

## Goal
Jason ran the takeover-on test on 2026-11-17. The main monitor passed every check, and there are three changes:
1. His other monitor still shows a full Windows taskbar. Hide every `Shell_SecondaryTrayWnd` as well.
2. The dock stays expanded too long after the pointer leaves. Make it 300 ms.
3. He prefers the search panel's darker background to the dock's. Make the dock match it, keeping the blur.
4. The white outline (rim) "looks a bit unnatural and off". Make it subtler and more natural on the dock and the search panel.

## Do
1. **Secondary taskbars (`taskbar.rs`).**
   - On takeover, hide every `Shell_SecondaryTrayWnd`, not only the primary `Shell_TrayWnd`. `show_all_trays` already restores both classes.
   - Re-hide them the same way the primary is re-hidden: on `EVENT_OBJECT_SHOW`, on TaskbarCreated (explorer restart), and when a new one appears (monitor plugged in).
   - Extend the verified restore so a secondary tray still hidden after quit counts as a failed restore and is retried.
   - Crash recovery shows them again.
   - With "Show my taskbar on all displays" off there are none. That must not be an error.
   - Pure-function tests for the decision logic, behind the existing mocks.
2. **Collapse delay.** Set `--t-collapse-delay: 300ms` in `tokens.css`. Check that `dockState.ts` tests don't hard-code 600 ms; if they do, request the change.
3. **Dock tint.**
   - Find out why the search panel looks darker than the dock when both use `--glass-top`/`--glass-bottom`. Likely causes: whether the search window has the native backdrop attached, what sits behind it, or the panel's border and rim. Write the cause down in your handoff.
   - Then add tokens (for example `--dock-glass-top` and `--dock-glass-bottom`, light and dark) so the dock in `+page.svelte` matches the panel, with the capsule backdrop blur still on.
   - Keep the `:root[data-glass="css"]` fallback legible.
   - Screenshot each look by eye, not GDI: GDI can't capture the backdrop. If you can't capture it, say so.

4. **Outline.**
   - Soften `--rim` and `--rim-inner` (light and dark) so the edge reads as a glass highlight rather than a drawn white line. For example: lower the opacity, use a top-to-bottom fade, or let the inner highlight carry it and drop or thin the hard border.
   - Check the edge where the window is clipped (SetWindowRgn): a 1 px border on a clipped capsule can look jagged or uneven.
   - Apply the same rim to the dock and the search panel through tokens. If the panel needs a CSS change in `search/+page.svelte`, request it instead of editing it.

## Rules
- **Only `DRIFTBAR_NO_TAKEOVER=1` launches.** The Lead runs the takeover-on check with Jason.
- Before any scripted input, check that the running `driftbar.exe` is yours, and close it promptly.

## Done when
- [ ] `npm test` and `npm run check` pass (show the output), with new tests for the secondary-tray hide, re-hide and restore decisions.
- [ ] Release exe, no-takeover: the log shows the glass mode and the 300 ms delay token in effect, and the taskbar is untouched.
- [ ] NOT verified (Lead with Jason): the takeover-on test on both monitors; the dock tint and outline by eye.

## Handoff
Write `tasks/handoff/T08.md`: what changed, what you verified (commands and output), what you did NOT verify, and requests for files you don't own (STYLE.md wording).
