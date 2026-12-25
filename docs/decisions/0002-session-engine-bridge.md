# 0002 — Rust owns each cell's session; TSX reads two signals and calls commands

- **Status:** accepted (P1.1, issue #7)
- **Date:** 2026-12-25
- **Context:** NSH 0.10.1 (`nsh-core` `Signal`, `ModuleCx`, module tasks),
  libmpv 0.42 dynamic loading (ADR 0000), P0.3 `gpuView` bridge (ADR 0001)
- **Evidence:** `ext/player-core/src/engine/`, `ext/player-core/tests/{session_engine,real_session}.rs`,
  `Engine.test.tsx`

## Decision

1. **The engine is `PlayerEngine`**, a `#[module]` on a `OnceLock<Engine>`
   (`engine::engine_handle`), not a `#[class]` TSX owns and not TSX state. It
   maps a Rust-created UUID to an `Arc<PlayerSession>`. Every command takes the
   id, so a right-click on cell B can never change cell A.
2. **TSX reads two `Signal`s, never a monolithic snapshot**:
   `PlayerEngine.roster()` (`EngineRosterView`: sessions, transport, volume,
   rate, tracks, error, `shuttingDown`) and `PlayerEngine.progress()`
   (`SessionProgressView[]`: position + duration only). A playing cell's 5 Hz
   tick therefore re-runs that cell's time text and scrubber, not the other
   fifteen cells.
3. **The crossing is a pump task, not a signal write from an mpv thread.**
   Signals are `!Send` and `Signal::set` needs an entered reactive graph
   (`nsh-core/src/element/reactive.rs` is thread-local), so an mpv event thread
   may not write one. Sessions notify a coalescing `EventQueue`
   (`engine/queue.rs`) whose waker any thread may fire — the documented
   crossing in `nsh-core/src/element/task.rs` ("wakers may fire on any thread").
   `PlayerEngine.pump()` is an `async` module function (a task on the engine
   thread) that awaits that queue and writes the two globals there. The TSX
   store runs one pump loop for the app's life (`startEnginePump`).
4. **State machine, throttling and end-of-file rules live in `PlayerSession`**,
   behind one `Mutex` with `is_closing` checked **inside** it, with a load
   generation stamped on every backend event. All of it is proved by
   `cargo test` over `FakeMpvBackend` with an injected clock — no libmpv, no
   video, no GPU.
5. **Only `engine/real.rs` touches libmpv**: one `mpv_wait_event` thread per
   handle, `mpv_wakeup` to interrupt it, `mpv_terminate_destroy` on a background
   thread with a 5 s bound, and a non-blocking quit path that only marks
   sessions closing and posts teardown.

## Why

- **Hot reload must not interrupt playback** (SPEC §5.3). Component instances
  and anything a `#[class]` they own dies on a hot update; a `OnceLock` global
  does not. The accessor effects do die — which is fine, the store re-creates
  them and reads the surviving sessions.
- **A `cx`-taking getter is the only sound way to publish.** A synchronous
  module function cannot return a `Signal` (`mixed.md`), and `global::<T>()`
  panics off the engine thread. The pump is the smallest shape that obeys both
  and still gives TSX tracked bindings with no polling in TSX itself.
- **Coalescing is what makes 9 cells cheap**: 500 mpv events between two pumps
  are one wake and one publish, and a value that did not change is not written
  at all (`Engine::take_updates` compares against the last published snapshot),
  so bindings only re-run when something they read changed.
- **A fake backend is the only way to test the rules that matter.** Closing
  races, stale generations, `is_closing` guards and the 200 ms throttle are
  timing bugs; with an injected clock and a recorded command log they are
  deterministic assertions instead of sleeps.

## Consequences

- Later work imports `PlayerEngine` and nothing else: list/folder navigation
  (#9) subscribes to the `end_action`/`status` fields it already receives;
  overlay and grid components read `roster()`/`progress()` through
  `src/runtime/engineStore.ts` and never call an accessor-producing function
  from a component body.
- The quit hook is `PlayerEngine.shutdownNonblocking()`; the shell (issue #15)
  calls it from `Application.on("quit")`. It returns in well under 5 ms (a test
  asserts < 20 ms) and never blocks on libmpv.
- The pump loop must run for the UI to update: `startEnginePump()` from the
  root, once. Without it, playback works but the screen does not change.
- `MediaSource.uri` is a plain local path (SPEC §5.6): `file://` is decoded at
  intake and a non-`file` scheme is refused before any backend exists.
- Volume is the upstream **multiplier** in state (`1.0` = 100 %) and percent at
  the mpv boundary; the played volume is `min(requested, volume_max)` so
  lowering the cap never destroys the request, and new sessions start
  `muted = true` (upstream `_default_settings`).
- **The render context is not part of a session yet.** P0.3's `SourceRegistry`
  owns the `gpuView` sources and their render threads; P1.1 owns transport,
  state and teardown. When the grid binds a cell's `gpuView` to its session
  (issue #12/#16 work), the join point is `PlayerSession::close`'s teardown
  order and a `MpvBackend` method that frees the render context on its own
  thread **before** `shutdown()` reaches `mpv_terminate_destroy` (SPEC §7.3.5),
  plus `skip_rendering` for hidden cells (§8.5). Nothing in this ADR's state
  machine changes for that: the session already marks `is_closing` under its
  lock before the backend is touched.
- The A-B loop range is stored and drives the `loop_file` end action only:
  mpv's `ab-loop-*` properties stay unset until the frame-accurate `TimeAhead`
  loop timer (issue #16) is measured against them (SPEC §7.5, §7.7).
