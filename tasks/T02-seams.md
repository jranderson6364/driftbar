# T02: Seams (freeze the shared files for wave 2)

Wave 1. Own worktree and branch (the app names it).

- **Spec section:** none directly. It enables SPEC #3–#10 and #12 to be built in parallel. Must not change any user-visible behavior from T01.
- **Owns (only files it may edit):**
  - `src-tauri/src/lib.rs`, `src-tauri/src/main.rs`, `src-tauri/src/taskbar.rs` (only to switch it to `config.rs`), `src-tauri/src/backdrop.rs` (new, moved out of `lib.rs`), `src-tauri/src/config.rs` (new)
  - New **stub** files, each with a compiling empty skeleton (module, an empty init/registration hook, one placeholder command or event as needed, a `#[cfg(test)]` block): `apps.rs`, `window_list.rs`, `status.rs`, `media.rs`, `autostart.rs`, `runlog.rs`, `search.rs`, `power.rs`, `hotkey.rs` in `src-tauri/src/`
  - `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, `package.json`, `package-lock.json`, `src-tauri/tauri.conf.json`, `src-tauri/capabilities/*.json`
  - `src/routes/+page.svelte`, `src/lib/ipc.ts` → `src/lib/ipc/index.ts` (core) plus stubs `src/lib/ipc/{apps,widgets,system,search}.ts`
  - New stub components: `src/lib/dock/{Apps,Clock,Status,NowPlaying,SearchButton}.svelte`
  - `scripts/restore-taskbar.ps1` (only if the config layout changes)
- **Don't touch:** `docs/*`, `STATUS.md`, `AGENTS.md`, `tasks/*` except your handoff, `src/styles/tokens.css`, `src-tauri/src/windows.rs`, `src-tauri/src/dock_state.rs`.
- **Needs:** T01 (merged, `ba7fa5b`).

## Goal
After T02, each wave-2/3 task can be built by editing only its own files. Builders fill in stub bodies and never touch `lib.rs`, the manifests, the dock layout or the IPC core.

## Steps
1. **Registration seam.** Pick ONE pattern and document it at the top of `lib.rs`:
   - (a) each feature module is its own small Tauri plugin (`tauri::plugin::Builder::new("apps")…`), registered in `lib.rs` in one line. **First confirm** how Tauri v2 permissions/capabilities apply to inline plugin commands, and add the capability entries now.
   - (b) every command wave 2/3 needs is pre-declared as a stub in its module and pre-listed in `generate_handler!`, with the planned command names from the task files `T03`–`T06`/`T04`.
   Choose whichever needs no `lib.rs` or capability edit in wave 2.
2. **config.rs**: one process-wide `Mutex` around load-modify-save. Atomic write (temp + `sync_all` + rename). API: `get(key) -> Option<Value>`, `set(key, value) -> io::Result<()>`, each touching only its key. Keep T01's semantics: corrupt file → `.bad` backup, missing ≠ unreadable. Move `taskbar.rs` onto it, with no behavior change; its unit tests must still pass. `restore-taskbar.ps1` must keep working (same file and keys).
3. **No-takeover switch:** `DRIFTBAR_NO_TAKEOVER=1` → the dock runs normally, `taskbar::apply/restore` are skipped (logged). Unit-test the switch.
4. **Dependencies, all added now** (wave 2 may not change the manifests):
   - Tauri plugins: `global-shortcut`, `autostart` (Rust + JS packages, plus capability permissions).
   - `windows` crate features for: app enumeration and icons (`Win32_UI_Shell`, `Win32_UI_Shell_PropertiesSystem`, `Win32_System_Com`, `Win32_Storage_FileSystem`, `Win32_Graphics_Imaging` or similar), `Management_Deployment`/`ApplicationModel` for Store apps, media (`Media_Control`, `Storage_Streams`), audio (`Win32_Media_Audio`, `Win32_Media_Audio_Endpoints`), Wi-Fi (`Win32_NetworkManagement_WiFi`), battery and power (`Win32_System_Power`, `Win32_System_Shutdown`, `Win32_Security`), Windows Search (`Win32_System_Search`, `Win32_System_Ole`), and keyboard (`Win32_UI_Input_KeyboardAndMouse`). Verify each one compiles; list the final set in the handoff.
5. **Dock layout** (`+page.svelte`): a fixed slot order, clock · apps · now playing · status · search button, each slot a stub component. **Size the window once** to a maximum dock width (a token-derived constant, e.g. the full primary-monitor width minus margins). Drive only the clip shape (`setDockShape`) from a `ResizeObserver` on the content, so slot width changes never resize the webview (T01 avoided resize flicker). The pill and hover behavior must stay identical.
6. **IPC split:** `src/lib/ipc/index.ts` keeps the existing core calls. Each feature file exports typed stubs that wave 2 fills in. Update imports.
7. Move T01's inline `backdrop` module to `backdrop.rs`, with no behavior change.

## Done when
- [ ] `npm test` and `npm run check` pass (show the output). All T01 tests still pass unchanged or moved.
- [ ] A release build runs with `DRIFTBAR_NO_TAKEOVER=1`. The dock and pill behave as before, the log says the takeover was skipped, and the taskbar is untouched (show the log lines). **Don't run without the switch.**
- [ ] A unit test shows two concurrent `config::set` calls on different keys both survive.
- [ ] The handoff lists the registration pattern, every stub command and event name per task, the dependency and feature set, and the max-width constant, so the Lead can paste them into T03–T06.

## Handoff
`tasks/handoff/T02.md`: changed, verified, NOT verified, and the seam reference above.
