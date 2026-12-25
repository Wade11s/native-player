# 0009 — Windowing: native chrome, one display-sleep assertion, a balanced cursor, and `pause_minimized`

- **Status:** accepted (P1.8, issue #14)
- **Date:** 2026-12-25
- **Context:** upstream GridPlayer `0d395209d6a59a98c64019ab0fbe92d147602f83`
  (`utils/keepawake.py`, `utils/keepawake_macos.py`,
  `player/managers/{screensaver,mouse_hide,window_state}.py`,
  `models/playlist.py`, `mpv_player/renderer.py`), SPEC §7.4, §8.5, §10.2,
  §10.6, §10.7, `DESIGN.md` ("Native AppKit chrome"), NSH `0.10.1`
  `.nsh/types/nsh/desktop.d.ts`, and the committed golden oracle
  `ext/player-core/tests/fixtures/windowing/window_title_oracle.json`
- **Evidence:** `ext/player-core/src/windowing/`,
  `ext/player-core/src/platform/macos/{power,cursor}.rs`,
  `ext/player-core/tests/windowing_{title_oracle,behavior,hidden_cells,sessions}.rs`,
  `src/features/window/` (including `windowCursorTiming.test.tsx`, the
  manual-clock timer tests), `docs/spike/p1.8-windowing-verification.md`,
  `docs/screenshots/p1.8/`
- **Number:** `0007` belongs to issue #10; `0000`–`0008` are taken, so this is
  `0009`.

## Decision

1. **The main window keeps the system's title bar and traffic lights.** NSH's
   `titleBar` is left at its default (`"default"`), which is what `DESIGN.md`
   requires ("Native AppKit chrome … the system title bar and traffic lights
   stay"). `nsh.json`'s `window` section already carries the window's
   `title`, `defaultSize`, `minSize` and **`restoreBounds: true`**, and
   `App.tsx` opens `<Window id="main">`, so last-placement persistence is
   NSH's own and needs no code here. Nothing in this issue changes `App.tsx`;
   the shell-integration diff is in the PR body.
2. **Full screen returns to the mode it left, and a playlist remembers it.**
   `WindowController` keeps the windowed mode a fullscreen entry came from
   (`preFullscreenMode`: `maximized` stays maximized, `normal` stays normal) for
   both paths — its own `toggleFullscreen` and a mode the system reports
   (`onModeChange`, the green light or the Dock) — and `windowStatePlan` carries
   the playlist's note: `is_fullscreen: true` with `is_maximized: true` returns
   to maximized, as upstream's `_window_was_maximized` does
   (`player/managers/window_state.py:178-191,397-400`). Tested for
   `maximized → fullscreen → exit → maximized`, `normal → … → normal` and the
   playlist round trip.
   - **The note survives the event it causes** (review N1). A fullscreen
     request (a playlist's or a toggle's) leaves a **one-shot** note
     `{ expectedMode: "fullScreen", preFullscreen }`; the `onModeChange` that
     reports the resulting `fullScreen` consumes it and keeps the mode the
     window was in, instead of replacing it with `windowedModeOf(lastMode)`
     (which turned a playlist's `maximized` into `normal`). A transition into
     any windowed mode clears a note that no longer matches, and an explicit
     `toggleFullscreen()` supersedes any pending note, so it can never be
     consumed by an unrelated later event. `windowController.test.tsx` covers
     playlist → event → exit (`maximized`), a rapid double toggle before the
     events settle (exit returns to the original mode), and the stale-note
     case.
3. **A `.gpls` `window_state` is applied as a mode, never as pixels.** Qt's
   `geometry` is `QWidget.saveGeometry()` bytes in base64: opaque, Qt-specific
   and never parsed. `windowStatePlan` maps `is_fullscreen` (wins) /
   `is_maximized` / neither to `WindowMode` `fullScreen` / `maximized` /
   `normal` and carries `geometry` through byte for byte (`windowStateToSave`
   does the same on the way out). `save_window` gates **writing** only, as
   upstream does (`models/playlist.py:511` pops `window_state` when the flag
   is off, and `settings.py:215` defaults it to `false`), so a playlist that
   carries no state changes nothing on load.
4. **The title is one plain NSH string, composed by Rust.** Upstream's Qt
   template (`window_title`, `[*]` placeholder) is kept verbatim as
   `window_title_qt_template` — it is what the oracle records as
   `raw_qt_template`, and all 35 direct cases match it — and the plain title is
   derived from it by `display_title_from_template`. The app name is a
   parameter (`WindowTitleController::new`, default `NativePlayer`; the oracle
   tests inject `GridPlayer`).
   - **The escaped placeholder rule is Qt's, not a plain replace.** Upstream
     escapes a name's own `[*]` as `[*][*]`; the oracle shows such a pair as a
     literal `[*]` and only the last lone `[*]` (the playlist's) as the `*`
     marker (`odd [*] name - l.gpls*`, `a [*] b [*] c - list.gpls*`). A naive
     `replace("[*]", "*")` produces `odd ** name`, so the pair rule is
     implemented and unit-tested.
   - **`*` is inside the string**, because NSH's `WindowAttributes` has `title`
     and nothing else (`desktop.d.ts`): no document path, no native "edited"
     flag. `WindowTitleUpdate` still carries `rawTitle`, `filePath` and
     `modified` so the change-only rule is upstream's, call for call: the
     oracle's `told_trace` replays exactly (`title`, then `path`, then
     `modified`, each only on a change; three unchanged updates tell the
     window nothing).
   - **Documented divergence:** `video_title = None` with a playlist path. Qt
     shows the app's name while the title was never set; NSH always sets one,
     so the playlist's base name shows (`list.gpls`, `list.gpls*` when
     modified) — the state upstream itself reaches as soon as it updates the
     title (`test_several_videos_in_a_playlist`,
     `test_a_playlist_keeps_its_name`). The five `video_title = null` direct
     cases record Qt's never-set fallback; they are asserted with the NSH rule
     and this note, and the other 30 match both expectations.
5. **The display-sleep assertion is one process-wide IOKit assertion**, owned by
   Rust module scope (`Windowing`), not by TSX and not per cell, so a hot
   reload cannot leak it.
   - The C surface is validated against
     `…/IOKit.framework/…/pwr_mgt/IOPMLib.h`:
     `IOReturn IOPMAssertionCreateWithName(CFStringRef, IOPMAssertionLevel,
     CFStringRef, IOPMAssertionID *)` (`:776`),
     `IOReturn IOPMAssertionRelease(IOPMAssertionID)` (`:662`),
     `typedef uint32_t IOPMAssertionID` (`:392`),
     `kIOPMAssertionLevelOn = 255` (`:433`), `kIOReturnSuccess` = 0
     (`IOReturn.h:95`).
   - **Assertion strings:** `"PreventUserIdleDisplaySleep"` for `SCREEN` and
     `"PreventUserIdleSystemSleep"` for `SLEEP`. These are the modern names
     (`IOPMLib.h:314`, `:292`) and `kIOPMAssertionTypePreventUserIdle*Sleep`
     aliases are defined equal to them (`:1011`, `:1004`); upstream passes the
     legacy `"NoDisplaySleepAssertion"` / `"NoIdleSleepAssertion"`
     (`utils/keepawake_macos.py:27-29`), which the header keeps as further aliases
     (`:1037`, `:1030`). The modern names are what `pmset -g assertions`
     prints, and the live smoke test asserts one is listed while held.
   - **The mode machine is upstream's** (`keepawake.py`, macOS branch): an
     unchanged mode makes no call, and on a change the new assertion is
     **created before the old one is released**, "leaving no gap". A refused
     create leaves no id, so nothing bogus is ever released; `Drop` releases a
     held assertion exactly once.
   - **A refused switch keeps the old assertion and retries** (issue #14
     review M1): `KeepAwake::set_mode` replaces the stored mode and id only
     after the new assertion exists. A `SCREEN ↔ SLEEP` create the system
     refuses therefore keeps the old id held **and** the old mode stored, so
     `mode != target` is still true and the next identical `refresh` (same
     playing count, same window state) tries again; from `NONE` the mode stays
     `NONE` with no id and retries the same way. Storing the failed target would
     make every later refresh a no-op and silently stop preventing sleep. The
     `IOReturn` is carried in `PowerError` so the live test can tell a sandbox
     refusal from a real regression (M8).
   - **Only a verified App Sandbox may skip, only for the two permission
     codes** (review N8). The live `pmset` test treats
     `kIOReturnNotPermitted` (`0xe00002e2`, `IOReturn.h:138`) and
     `kIOReturnNotPrivileged` (`0xe00002c1`, `IOReturn.h:101`) as skips **only
     when `APP_SANDBOX_CONTAINER_ID` is set and non-empty** — the variable macOS
     sets only for a sandboxed app. `CI`/`GITHUB_ACTIONS` alone is not accepted
     (it says nothing about a sandbox); those two codes on an unsandboxed host,
     and every other code everywhere, fail with the numeric `IOReturn`. The
     same rule is unit-tested as a truth table
     (`only_a_sandboxed_permission_refusal_may_skip`).
   - **`SLEEP` vs `SCREEN`:** `SLEEP` for "sound playing with nothing to
     watch" (window minimized or hidden), `SCREEN` for "in sight"
     (`screensaver.py:36-45`). The playing count is upstream's
     `len(video_blocks.unpaused)` — every block **meant to play**
     (`video_blocks.py:94-97`) — so a muted playing video still keeps the
     system awake; volume is not part of the condition.
6. **The cursor is a strict accounting problem, and Rust owns the account.**
   `NSCursor.hide()`/`unhide()` are reference-counted class methods, so
   `CursorHidePolicy` will only ask for a hide while its cursor is shown and
   only for an unhide when it hid it; it exposes `hideCalls`/`unhideCalls` and
   the invariant is tested over every context combination (64) and a 2,000-step
   seeded walk.
   - **The idle timer is armed on edges, not on every state sync** (reviews M3
     and N2). An **ineligible→eligible** edge arms a **fresh full timeout**
     (`playing` starting, the pointer entering the video, the focus returning,
     a modal closing, the controls no longer kept up for the pointer,
     `misc/mouse_hide` turned back on) and an eligible→ineligible edge stops it;
     an already armed timer over a still eligible context is **left exactly as
     it is**, and explicit activity (`noteActivity`: a move, wheel, press, key
     or context menu) always restarts it. The distinction matters: the shell
     reports `playing` from the engine roster on every refresh, so the old
     "restart on every eligible sync" rule moved a 5 s deadline every 200 ms and
     the cursor never hid during continuous playback.
     `windowCursorTiming.test.tsx` drives all of it with a manual clock
     (< timeout: still visible, ≥ timeout: hidden): the re-arm edges, and two
     cases the old code failed — 200 ms ticks of an **unchanged**
     `setPlaying(true)` from t = 0.2 s to t = 4.8 s do not move a deadline
     armed at t = 0 (hidden just past t = 5 s, with no extra hides while it
     stays hidden), and leaving then re-entering the eligible context arms a
     fresh deadline measured from the edge.
   - **Rules** (upstream `mouse_hide.py`): hide only while a video plays, the
     pointer is over the video area and idle past the timeout (default 5,000 ms
     from `misc/mouse_hide_timeout: 5`), never with a modal open and never
     while the window is away or unfocused; resting on a video's controls kept
     up for the pointer restarts the timer instead of hiding; any move, wheel,
     press, context menu or key shows it at once; focus loss, minimize, app
     deactivation and a modal all show it **immediately**.
   - **The account is a serial executor, not a policy mutation** (issue #14
     review H1). `CursorHidePolicy` holds the **intent**; `CursorExecutor`
     holds the shadow of what AppKit really has (`appkit_hidden`) and commits a
     transition only when the dispatched call reports that it ran. The
     dispatched closure re-reads the intent under the lock, so it is order
     independent: a hide queued before a newer show reconciles to the current
     intent instead of hiding, and a task that never ran
     (`MainThreadError::Dropped`) or a call that could not run leaves both sides
     untouched (`needs_reconcile()` stays true, the next cursor call retries).
     One retry inside `commit_cursor` covers a single dropped dispatch, and a
     dispatch that never ran is **counted** (`failed_calls`), not discarded —
     every dispatch's `Result` goes through the executor's one
     `handle_dispatch_outcome`, which is also what the unit test drives with
     `Err(MainThreadError::Dropped)` (reviews L2 and R3-L1).
   - **What unhides the pointer, exactly** (review L2): the guaranteed runtime
     unhide is `WindowController.shutdown()` — called on window close and from
     `Application.on("quit")` — which calls `Windowing.shutdown()` (release the
     assertion, `force_show`, commit). The executor's `Drop` balances the
     counters of an owner it really outlives (a unit test, a non-static
     executor); the app's executor lives in a process-wide `OnceLock`, which
     never drops, so `Drop` cannot rescue a crashed app and is not claimed to.
   - The fake-dispatcher tests in `windowing/cursor.rs` cover a dropped task, a
     refused call, a counted dispatch failure, out-of-order execution and drop,
     asserting `appkit_hidden == the fake's real state` and
     `hide_calls == unhide_calls + hidden` **after every one of the walk's 200
     steps** (review L1: the balance used to be checked only on the
     `step % 7 == 6` branch while this document said "after every step").
   - **Main thread:** every AppKit call is queued with
     `nsh_core::prelude::run_on_main_thread` and awaited, and
     `platform/macos/cursor.rs` re-checks `pthread_main_np()` before touching
     AppKit. The module's answer records whether the call really ran on the
     main thread (`CursorStateView.lastApplyOnMainThread`), which is what the
     native test asserts (`main thread: yes`). Off the main thread — a pure
     headless run — the call is refused and counted as not applied, so the
     suite can never leave the developer's pointer hidden.
   - NSH exposes no global pointer position, so "the pointer is over the video"
     comes from the video surface's own `onMouseEnter`/`onMouseLeave` (and the
     shell's `onMouseMove`/`onWheel`/`onKeyDown`/`onPress`/`onContextMenu` on
     the grid root feed `noteActivity`). That is stricter than upstream's
     screen-space check and cannot disagree with what the user sees.
7. **Windowing state is per window where the window decides it** (reviews M4,
   N3 and N4). `WindowTitleController` (its change-only memory),
   `PauseMinimized` (away state and the auto-paused set), the cells' layout
   visibility and **the set of engine sessions the window owns** are keyed by
   the shell's window id (`WindowController({ windowId })`, `"main"` by
   default). `WindowController.setWindowSessions(ids)` reports the window's own
   sessions on every cell open/close (`Windowing.setWindowSessions`), and
   `Windowing.sessionAway` feeds its `pause_minimized` reducer **only** those:
   minimizing window A can neither pause nor resume window B's sessions. A
   window that never declared its sessions owns none (a silent "all sessions"
   fallback would be exactly the cross-window bug N3 named). The real-roster
   proof is in `windowing_sessions.rs`: two windows, one session each —
   minimizing A pauses only A's and leaves B's playing, restoring A resumes
   only A's, and B's own round trip leaves A alone. The display-sleep assertion
   and the cursor stay **process-wide** by nature: the Mac is one machine (the
   mode is `SLEEP` while *every* tracked window is away) and `NSCursor`'s hide
   count is process-wide.
   - **A closed window leaves nothing behind.** `WindowController.dispose()`
     (synchronous, idempotent; `shutdown()` ends in it) cancels every timer and
     calls `Windowing.forgetWindow(windowId)`, which removes the window's title
     memory, reducer, cells and owned sessions and recomputes the away
     aggregate — and the display-sleep mode with it — from the windows that
     remain. The preview reaches it from **three** places (review R3-M1): the
     `Preview` component's `cleanup(...)` hook (a window that closes or
     unmounts without the app quitting), the `Normalize` control that a native
     test's `finally` presses, and `Application.on("quit")` through
     `shutdown()`. `Windowing.windowIds()` exposes the map for introspection;
     the native cleanup line reads `window in bridge no` after `Normalize` and
     `window in bridge: yes` while the window lives, `windowController.test.tsx`
     asserts a disposed window is gone while its sibling keeps its title and
     sessions, and that `isAway` is `false` for a forgotten window (it cannot
     keep `all_windows_away` true from the grave). The bridge unit test pins
     the aggregate rule **and the mode each step computes**: two windows in
     sight → not away, `screen`; one away → not away, `screen`; only the away
     one left → away, `sleep`; none left → not away; `screen` if videos are still playing, `none` if no videos are playing.
8. **`pause_minimized` pauses only what plays and resumes only what it
   paused.** Upstream's `_update_away` records `video_blocks.unpaused`, pauses
   everything and replays the recorded ones on return
   (`window_state.py:313-329`; the default is `true`, `settings.py:248`).
   `PauseMinimized` returns the pause/resume lists, and `Windowing.session_away`
   applies them through the engine's public API. Two refinements, both tested:
   a cell closed while away is skipped, and a **manual pause of an
   auto-paused cell removes it from the list** (`note_manual_pause`), so a user
   who paused a cell while minimized keeps it paused. Every explicit pause
   command in the shell calls `WindowController.noteManualPause(id)` as well as
   the engine's pause (review M10): the bridge-level test with two real silent
   sessions proves it (`ext/player-core/tests/windowing_sessions.rs`). A
   minimized window's own controls cannot be pressed, so this case has no UI
   path in the off-screen host — the bridge is where it is exercised. It is the
   per-cell analogue of
   upstream's `forget_minimize_pause` (`window_state.py:196-201`), which the
   media keys call for the whole list.
9. **Hidden cells already had their `skip_rendering` path; this issue proves
   it rather than rewriting it.** `render/source.rs` sends
   `MPV_RENDER_PARAM_SKIP_RENDERING = 1` with `MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME = 0`
   for a cell that is not visible (`/opt/homebrew/include/mpv/render.h:335`,
   `:319`; upstream maps the same two through `mpv.py:236` and
   `renderer.py:252-266`), keeps the last frame for the way back, and owes a
   frame the moment the cell shows again (`VideoSource::set_visible` →
   `request_redraw`). `windowing::cell_visible` is the one rule shared with
   TSX (`src/features/window/windowPolicy.ts` `cellVisible`) for the `visible`
   prop. The measured resume is 1.3–5.1 ms (policy: 50 ms, `MPV.md:131-132`).
   **The path is connected end to end** (reviews M5, N6, N7): the grid tells the
   controller which cells its layout shows (`setCellVisible`), and
   `Windowing.setCellVisibility` combines that with the window's away state and
   calls `VideoSource::set_visible` — so the controller's state drives the
   render worker, and `cellVisible(cellId)` (the effective rule
   `layoutVisible(id) && !windowAway`, backed by an NSH signal) is the `visible`
   prop a per-cell `gpuView` binds (the cell id is its `sourceId`, ADR 0001).
   `tests/windowing_hidden_cells.rs` measures **3 hide/show cycles through the
   layout path and 3 minimize/restore cycles through the window path**, and
   asserts **every sample** `< 50 ms` with a 1 ms wait loop (no poll
   quantization), so the code and the claim match. The native run mounts a real
   `gpuView` for the opened source with `visible={controller.cellVisible(id)}`,
   lets the renderer send that prop to the source every frame, and asserts the
   counters stop growing while the controller hides the cell (layout and
   window-away paths) and resume when it shows it again — a prop that did not
   follow the controller would keep drawing. The renderer itself is untouched.
10. **NSH 0.10.1 constraints found while building this** (all verified against
   `.nsh/types` and the crate sources):
   - A `#[module]` function that takes `&mut ModuleCx` must be **synchronous**
     and take it **last**; an `async` function may not take it at all and uses
     the free `run_on_main_thread(...)` future (`nsh-core-0.10.1`
     `element/module.rs:357`, `element/ambient.rs:1601`).
   - `WindowRef.state()` reports mode/minimized/bounds but **not** the title,
     the level or a document path: the title and Always on Top are
     write-and-record, and the tests assert the state stays intact rather than
     inventing a read-back.
   - `Application.on("quit")` lives in `nsh/desktop` (`ApplicationModule`), not
     in `nsh`, and its listener returns `void | Promise<void>`
     (`desktop.d.ts:624`): the shell's listener is
     `Application.on("quit", async () => { await controller.shutdown(); })` —
     not the arrow that returns `controller.shutdown()`'s `CursorStateView`
     (review M7). `shutdown()` releases the power assertion, shows the cursor,
     cancels every timer and ends in `dispose()` (which forgets the window's
     per-window state), without a blocking call.
   - A minimized window's own views cannot be pressed from a test, so the
     preview's "minimize and restore" control schedules the return inside the
     app; the native test reads both states off `windowState()`.
   - Minimize is exercised on the off-screen host (no Space change, nothing on
     the user's screen). **Full screen is not**, because a native full-screen
     transition starts a Space animation on the user's display: it is covered
     by the pure policy and the controller's unit test, which is what
     `AGENTS.md` §4 requires.

## Consequences

- Window behavior is testable with no Mac UI and no session: 35 title cases,
  22 upstream scenarios, 12 power combinations, 6 mode transitions, 64 cursor
  contexts, a 2,000-step cursor walk and the `pause_minimized` matrix all run
  in `cargo test`.
- Two live checks stay on the machine they can only run on: the IOKit
  assertion listed by `pmset -g assertions` while held (`cargo test`, real
  assertion, RAII release) and the AppKit cursor call on the main thread
  (`nsh test --target macos --headless`).
- A future shell integration is additive, and type-checked against
  `.nsh/types`:

  ```tsx
  const controller = new WindowController(currentWindow(), { windowId: "main" });
  Application.on("quit", async () => {
    await controller.shutdown();
  });

  // The window closing (its view unmounting, before `quit`):
  controller.dispose();

  // Every explicit pause command (the cell's own pause button, the media keys):
  PlayerEngine.pause(cell.id);
  controller.noteManualPause(cell.id);

  // Every cell open/close (the window's own sessions, for `pause_minimized`):
  controller.setWindowSessions(openCells.map((cell) => cell.sessionId));

  // The grid's layout changes and the cells' gpuView `visible` prop. The
  // component is made once at module scope (`gpuView(name, spec)` returns it)
  // and each cell mounts its own, per ADR 0001:
  const VideoCell = gpuView<{ sourceId: string; visible: boolean }, {}>(
    "nativeplayer/video",
    { props: ["sourceId", "visible"] },
  );
  // `visible` reads the controller's signal inside JSX, so it follows both
  // calls (effective rule: `layoutVisible(id) && !windowAway`, review N6).
  <VideoCell sourceId={cell.id} visible={controller.cellVisible(cell.id)} />
  controller.setCellVisible(cell.id, visibleInLayout);

  // Forwarded from the window and the video surface:
  // onFocusChange({ focused }) → controller.onFocusChange(focused)
  // onModeChange({ mode, minimized }) → controller.onModeChange(event)
  // onMouseEnter/onMouseLeave on the video area → controller.setPointerOverVideo
  // onMouseMove/onWheel/onKeyDown/onPress/onContextMenu → controller.noteActivity()
  // the engine's roster → controller.setPlaying(playing) + controller.refreshPower(setting)
  ```

  The cell ids in `setCellVisible` and the `sourceId` of the cell's `gpuView`
  are the same id (ADR 0001), which is how the visibility decision reaches the
  renderer.
