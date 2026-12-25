# 0015 — Multi-video synchronization: one coordinator, offsets by one time

- **Status**: accepted (P2.4, issue #19)
- **Upstream**: `vzhd1701/gridplayer` at commit `0d395209d6a59a98c64019ab0fbe92d147602f83`
- **Code**: `ext/player-core/src/sync/` (`control.rs`, `manager.rs`, `coordinator.rs`,
  `bridge.rs`), `src/features/sync/`
- **Tests**: `ext/player-core/tests/sync_oracle.rs`, `sync_offset_rules.rs`,
  `sync_coordinator.rs`, `sync_playlist.rs`, `sync_bridge.rs`;
  `src/features/sync/*.test.ts(x)`
- **Oracle**: `ext/player-core/tests/fixtures/sync/sync_oracle.json`
  (SHA-256 `b857a31a6b5a051bc44e76990bad3b966428d804d12618954a7cfc4d454aec7d`)

## The problem

Several clips of the same event — takes, camera angles, a sports or dance move —
are compared side by side. They must land on the **same moment**, and each file's
moment can be shifted: a camera started three seconds late has its 0:00 at the
first camera's 0:03 (#321), and A at 1:00 may be B at 2:00 (#284). A cell can be
out of its file at a given moment (before its start, past its end) and must wait
or hold instead of snapping somewhere else.

GridPlayer's answer, which this issue ports rule for rule:

- one `seek_sync_mode`: `disabled`, `percent` (each target at the same share of
  its own duration) or `timecode` (each target at the same shared moment plus its
  own offset);
- per-video `sync_offset_ms`;
- pause/play, speed and view (zoom/position) syncing;
- a Sync Offset dialog with frame and second steps, and the offsets persisted in
  `.gpls`.

## Decision 1 — one mediator, and a broadcast token that cannot echo

Sessions never call one another. The chain is exactly:

```
viewer action → SyncCoordinator::execute(action, origin)
             → SyncModel rules (control.rs / manager.rs)
             → SyncOutcome { commands, playlist_writes, notes, token }
             → shell's SessionSink / ViewSyncSink
             → a report back through on_session_state(cell, paused, token)
```

`execute` refuses any call whose origin is `CommandOrigin::SyncBroadcast(token)`
with `suppressed: true` (`coordinator.rs::execute`), and `on_session_state`
never plans anything: a broadcast's effect is applied by the sink, not re-entered.
The two guards together make a cycle impossible. `tests/sync_coordinator.rs::
eight_cells_one_pause_broadcast_eight_transitions_and_bounded_stop` and
`eight_cells_one_speed_change_eight_rate_commands_and_bounded_stop` prove it with
**8 cells**: one action produces exactly 8 (pause) / 8 (rate) / 7 (view) target
commands, every sink echo is empty, a re-entrant execute is `suppressed`, and the
cascade terminates after one round. The same applies to view patches
(`views_sync_the_six_upstream_fields_to_every_other_cell_only`).

Upstream reaches the same place structurally: only the viewer's `play_pause()`
emits `sync_pause` (`widgets/video_block.py:3268-3288`); the target's
`set_own_pause` returns early when the state already matches
(`video_block.py:3242-3254`), and the manager applies `set_pause` directly
(`player/managers/video_blocks.py:749-776`). A report cannot start a broadcast
because there is no path from "a time was reported" to "broadcast a play/pause".

## Decision 2 — the offset's sign convention

`SyncControl.offset` is `video_params.sync_offset_ms`, and the **shared time** is

```
shared_time(t) = t - offset            (video_block_sync.py:180-183)
target(shared) = shared + own_offset   (video_block_sync.py:270-302)
```

so a leader seek to `timecode` sends each other cell to
`timecode - leader_offset + own_offset`. The direction is the file's: an offset of
`-3000` means the shared moment comes *earlier* in that file, so at leader
`10 000` the follower is at `7000`; `+60 000` puts it at `70 000` (#284). The
oracle (**144 scenarios / 2 136 steps**) proves it step by step, including the
crafted `timecode_offsets_and_non_leader_rule`, and
`sync_offset_rules.rs::the_shared_moment_follows_the_offsets_sign_convention`
ports upstream's five `TestShared` cases (`tests/test_sync_offset.py:103-146`).

`set_offset` clamps to `MAX_OFFSET_MS = 86_399_999` (24 h less a millisecond,
`params/static.py`; asserted in `sync_oracle.rs::the_constants_are_upstream_s`),
and while seeks go by the time, the cell is initialized and seekable, and is not
held, it moves at once (`video_block_sync.py:185-211`):
`sync_offset_rules.rs::setting_an_offset_while_playing_moves_the_cell_at_once`.
A held cell only takes the offset; its place comes with the next time.

## Decision 3 — holds, `END_HOLD_MS`, and who is excluded

- A target whose `shared + offset < 0` is held on its **first frame**
  (`SyncHold::WAITING`, seek to `0`) and says "Starts in 0:02".
- A target whose `shared + offset > length - END_HOLD_MS` is held on its **last
  frame** (`SyncHold::ENDED`, seek to `max(0, length - 250)`) and says "Ended".
  `END_HOLD_MS = 250` (`video_block_sync.py:49`): the end itself would be its end
  action's. A seek into the last 250 ms therefore holds, not seeks.
- A cell looping a part of its own (`loop_start`/`loop_end` set) is left to its
  loop: no clamp, no hold (`_is_own_loop`, `video_block_sync.py:292-295`).
- On a non-timecode seek (`seek_others_timecode` called directly, e.g. "Seek
  Others (Timecode)" once), the others get the raw time with **no** offsets
  (`video_blocks.py:584-609`).
- "Seek Others (Percent)" is the other one-shot, and it is the opposite in one
  respect: `sync_others_percent` (`video_block.py:1110-1113`) emits the active
  cell's `self.position` to `all_seek_percent`, which **every** block's
  `seek_percent` is connected to (`video_blocks.py:1105,1119`) — the leader
  included. `SyncAction::UserSeekOthersPercent` mirrors that exactly; the
  mode-gated `Seek Sync (Percent)` keeps skipping the leader.
- `set_seek_sync_mode` shows every cell's offset and lets go of every hold when
  seeks stop going by the time (`video_blocks.py:614-624`) — upstream's own
  "seeks no longer by the time: nothing is held" step in
  `tests/real_app/scenarios/sync_offset.py`.
- A held cell's play/pause is remembered (`note_pause`) and applied on `let_go`;
  `reloaded` keeps the hold and its pause; `forget_offset` drops the hold and
  zeroes the offset.

The oracle's `sync_offset_rules.rs` ports upstream's `TestHeld` cases (first/last
frame, held twice, played along while held, reload while held/paused, reload while
playing, own loop, another file) and `TestWaiting`/`TestEnded`'s labels. The
catch-up and hold watchers (`_catch_up_from_here`, `note_own_time`,
`_seek_to_catch_up`, `_check_hold`, `follow_clock`) are ported with an injected
`now_ms` — the caller's monotonic clock in milliseconds, never the wall clock —
**and they are driven**, not merely ported:

| upstream | this port | driven from |
|---|---|---|
| `VideoBlocksManager.follow_clock` (`video_blocks.py:781-810`) | `SyncModel::follow_clock` → `SyncCoordinator::follow_clock` | every position report (`Sync.followClock` / `SyncController.followClock`) |
| `_start_timer`, `_hold_timer`, the catch-up's 0 ms single shot (`video_block_sync.py:104-145`) | `SyncModel::tick` → `SyncCoordinator::tick` | a UI timer (`Sync.tick` / `SyncController.tick`, 400 ms = `HOLD_CHECK_MS`) |
| `hold_at_end` (`video_block_sync.py:288-330`), called from `_loop_wrapped`/`loop_end_action` (`video_block.py:1956,2013`) | `SyncModel::hold_at_end` → `SyncCoordinator::note_end_reached` | the loop-wrap and end-of-file events (`Sync.noteEndReached`) |

The timers are **due times** in the caller's clock, so `cargo test` drives the
whole hold/start/catch-up machinery with plain numbers
(`tests/sync_driver.rs`): a held cell released by the shared clock, a timed start
fired at its exact millisecond, a late follower caught up and then given up on,
and `hold_at_end` on a loop wrap. The oracle corpus still exercises the
*synchronous* state effects of the same paths (`stop_catching_up`, holds).

## Decision 4 — who participates in a broadcast

| sync | targets | citation |
|---|---|---|
| seek (percent/timecode) | every cell but the leader | `video_blocks.py:562-609`; the leader is already on its way (#164) |
| play/pause | every cell but the leader, except the single-mode hidden cells kept paused out of sight | `video_blocks.py:749-776` (`is_kept_paused and vb.isHidden()`) |
| speed | every cell but the leader; a live stream never follows | `video_blocks.py:837-846`, `video_block.py:3163-3172` |
| view | every cell but the leader | `video_blocks.py:730-733` |

The coordinator models the single-mode exclusion as
`single_mode_kept_paused` + `is_hidden` on the cell (`sync_coordinator.rs::
a_pause_helper_already_paused_sends_nothing_for_that_cell` covers the
already-paused part; the hidden flag is in `CellDescriptor`).

View sync's field set is upstream's verbatim (`video_parameters.py:309`):

```python
VIEW_SYNCED = frozenset({"zoom", "anchor", "x", "y", "shift", "zoom_at"})
```

`aspect_ratio`, `cell_view_mode`, `crop`, `scale`-independent geometry and
`transform` are **not** synced by upstream and are not in `ViewPatch`; volume and
other parameters are not "view" at all.

A frame step pauses the others when play/pause or seek syncing is on
(`sync_frame_step_pause`, `video_blocks.py:812-817`) **and** the stepped cell has
video tracks (`manual_seek` emits the step's pause only `if self.video_tracks`,
`video_block.py:1095`) and then takes them where the step landed
(`sync_frame_step`, `:819-834`). A play with by-time offsets and any offset lines
the others up first (`sync_pause` → `seek_others_timecode`, `:755-758`,
`_is_lined_up_on_play` `:778-779`).

Who is followed, and who is not, is `VideoBlocksManager.follow_clock`
(`:781-810`) plus `is_clock` (`video_block_sync.py:97-105`): an initialized,
seekable, unheld, unpaused block tells the shared time; a live stream or a still
cannot be a clock to catch others up to, and `is_clock_to_catch_up_to` refuses
one that is catching up itself, was left out of step, or is looping a part of its
own (`video_block_sync.py:156-172`).

## Decision 5 — scrubbing is continuous, one seek per move

`tests/real_app/scenarios/seek_sync_scrub.py` drags the bar in quick, at-once and
slow bursts, by timecode and by percent, and expects both clips to end where the
**last** seek went. Upstream gets that because every `manual_seek` emits
`sync_percent`/`sync_time` (`video_block.py:1092-1110`), and the manager seeks the
others on each one. There is no release gate. The coordinator's `UserScrub` is the
same path as `UserSeek`, and
`sync_coordinator.rs::a_percent_scrub_syncs_each_move_continuously` proves 5 moves
produce 5 seeks per other cell (never the leader).

## Decision 6 — seek steps: seconds in the settings, milliseconds on the wire

`playlist/seek_step_short|medium|long` are **seconds** (`utils/step_sizes.py:9-13`,
defaults 5.0 / 15.0 / 30.0 in `settings.py:221-223`), read at the press:
`seek_step_ms(slot) = round(seconds * 1000)` (`:34-40`) with Python's half-to-even
rounding. `seek_step` then shifts by `direction * seek_step_ms`
(`video_block.py:2908-2912`) and reaches the manager as a normal seek of the
landed position — so a relative step in timecode mode broadcasts the leader's
landed moment **plus offsets**, not the raw delta. The units are ported in
`src/features/sync/types.ts::seekStepMs` and
`ext/player-core/src/sync/model.rs::SeekSteps::step_ms`, and
`sync_offset_rules.rs::the_seek_steps_are_seconds_turned_into_milliseconds` pins
`5.0→5000`, `1.5→1500`, `0.25→250`.

`seek_step` uses `SeekAim.HAND` only while seeks are **disabled**
(`_MANUAL_SEEK_AIMS`, `video_block.py:160-167`, and `manual_seek` `:1065-1074`):
when syncing is on, the leader uses the ordinary aim so it is exactly where the
others are sent. The loop-aware wrapping of a relative step is issue #16's
`looping::frame_step::seek_shift_ms`; the coordinator's `UserSeekStep` is the
plain clamp for a shell that has no loop in force, and the shell hands the
loop-aware landed position in as `UserSeek`.

The offset action table is upstream's (`params/actions.py:1492-1552`):
`Offset +1 Frame` → `shift_offset_frames(1)`, `Offset -1 Frame` → `(-1)`,
`Offset +0.1 s` → `shift_offset(100)`, `-0.1 s` → `(-100)`, `+1 s` → `(1000)`,
`-1 s` → `(-1000)`, `Offset Reset` → `reset_offset()`, `Clear Offsets` →
`clear_offsets()`, `Line Up Here` → `line_up_offsets()`. Frames become
milliseconds with `round(frames * ms_per_frame)` (`video_block_sync.py:230-235`),
half to even — `sync_offset_rules.rs::a_frame_step_rounds_half_to_even`. The
mode/toggle ids are `params/actions.py:2997-3045`; `src/features/sync/
syncActionIntents.ts` maps them.

## Decision 7 — offsets on a new file: `forget_offset` vs `reloaded`

Two different events, two different calls, both upstream's:

- **another file in the cell**: `forget_offset()` — drop the hold, offset `0`
  (`video_block_navigation.py:751`, `video_block_sync.py:619-623`; the field's
  docstring says "back to 0 on another file", `models/video.py:195-197`);
- **the same file loaded again**: `reloaded()` — stays held where it was held,
  paused again, offset untouched (`video_block.py:2612`,
  `video_block_sync.py:604-617`).

The coordinator's `FileChanged { same_file }` implements exactly that
(`sync_coordinator.rs::another_file_resets_the_offset_and_a_reload_keeps_it`,
`sync_playlist.rs`).

**New film, speeds synced.** Upstream has no explicit "adopt the group's speed"
line: a cell loads its own `Video.rate` and applies it at
`load_video_finish` (`video_block.py:2644`), while `follow_rate`
(`video_block.py:3163-3172`) is the quiet path the manager uses for the others
(`sync_rate`, `video_blocks.py:837-846`). To keep a synced grid playing together
the coordinator uses that same quiet path when `rate_sync` is on: a film loaded
into a cell joins the group's speed with a single `setRate` command and **no**
broadcast; with speeds not synced it keeps its own saved rate
(`sync_coordinator.rs::a_new_file_adopts_the_group_speed_only_when_speeds_are_synced`).
This closes the one place upstream's observable behaviour would let a synced
grid drift, and the departure is named here rather than hidden.

## Decision 8 — `.gpls` fields, and the silent load

The playlist's own fields (`models/playlist.py`, `PLAYLIST_ATTRS` in
`params/settings_bindings.py:30-33`), all `Option` in this codec
(`ext/player-core/src/playlist/model.rs:1128-1155`):

```
settings.seek_sync_mode : "disabled" | "percent" | "timecode"
settings.view_sync      : bool
settings.pause_sync     : bool
settings.rate_sync      : bool
settings.bookmarks_shared : bool   (P2.5's; preserved, never touched here)
settings.seek_step_short|medium|long : float seconds
videos[].sync_offset_ms : int
```

`sync_playlist.rs::the_sync_settings_round_trip_through_the_gpls_codec` and
`the_per_video_offsets_round_trip_and_the_config_reads_them` round-trip them
through the **real** codec (`parse_playlist_text`/`serialize_playlist`, issue #8),
asserting the mode's exact string (`"timecode"`) and `bookmarks_shared`'s
preservation.

Opening a playlist applies the settings and each video's offset **silently**:
upstream sets the session's `playlist/*_sync` values from the file
(`player/managers/playlist.py:618-624`) and each `Video` already carries its
offset — neither seeks. `SyncAction::ApplyLoadedPlaylist` → `SyncModel::
apply_loaded_config` only sets the modes/toggles and re-reads the offsets
(`take_offset(offset, silent)`), so it produces **no** seek, pause or rate
command. `sync_coordinator.rs::
opening_a_playlist_applies_silently_then_the_next_action_syncs` and
`sync_playlist.rs::a_playlists_sync_state_applies_to_the_coordinator_without_a_seek`
prove zero commands during the load and a synced action afterwards.

## Decision 9 — the seams the shell connects

```rust
pub trait SessionSink {
    fn play(&mut self, cell: &str, origin: CommandOrigin);
    fn pause(&mut self, cell: &str, origin: CommandOrigin);
    fn set_rate(&mut self, cell: &str, rate: f64, origin: CommandOrigin);
    fn seek_absolute_ms(&mut self, cell: &str, position_ms: i64, origin: CommandOrigin);
    fn seek_percent(&mut self, cell: &str, fraction: f64, origin: CommandOrigin);
}
pub trait ViewSyncSink {
    fn apply_view(&mut self, cell: &str, patch: &ViewPatch, origin: CommandOrigin);
}
```

A shell adapter (outside this issue's files, since `src/runtime/` is not ours):

```ts
const coordinator = createSyncController({ port: rustSyncPort(), cells });
coordinator.attach();

// Engine reports: `SessionSnapshot` → CellObservation, **and** the same report
// drives the continuous-clock pass (`VideoBlocksManager.follow_clock`):
// `nowMs` is the shell's monotonic clock, passed in so the rules stay pure.
coordinator.report({ cell, positionMs: snapshot.positionMs,
  durationMs: snapshot.durationMs, isPaused: snapshot.playback === "paused",
  rate: snapshot.rate, msPerFrame: 1000 / fps });
coordinator.followClock(cell, snapshot.positionMs, monotonicMs());

// The timer: upstream's `_start_timer`, `_hold_timer` and the catch-up's 0 ms
// single shot. 400 ms is upstream's shortest period (`HOLD_CHECK_MS`).
const timer = setInterval(() => coordinator.tick(monotonicMs()), 400);

// The loop / end-of-file seam: the `#16` loop wrap and an `end_action` of
// `LOOP_FILE` at end of media (upstream `_loop_wrapped`, `loop_end_action`),
// before the player starts over. The cell is held on its last frame instead.
engine.on("loop-wrapped", ({ cell }) => coordinator.noteEndReached(cell, monotonicMs()));
engine.on("end-of-media", ({ cell, endAction }) => {
  if (endAction === "loop-file") coordinator.noteEndReached(cell, monotonicMs());
});

// What the viewer did.
coordinator.playPause(cell, snapshot.playback !== "paused");
coordinator.scrubTo(cell, bar.positionMs);      // one seek per move
coordinator.seekStep(cell, "short", 1);         // playlist/seek_step_short
coordinator.setRate(cell, 1.5);
coordinator.setView(cell, { zoom });            // VIEW_SYNCED fields only
coordinator.openOffsetDialog(cell);
coordinator.seekOthersPercent(cell);            // "Seek Others (Percent)"
coordinator.seekOthersTimecode(cell);           // "Seek Others (Timecode)"

// Apply what it planned, then report each broadcast's state back with its token.
for (const command of coordinator.lastOutcome()?.commands ?? []) {
  switch (command.kind) {
    case "play":  engine.session(command.cell)?.play(); break;
    case "pause": engine.session(command.cell)?.pause(); break;
    case "setRate": engine.session(command.cell)?.setRate(command.rate); break;
    case "seek":  engine.session(command.cell)?.seekAbsoluteMs(command.positionMs, true); break;
    case "seekPercent": /* fraction × snapshot.durationMs, then seek */ break;
    case "view":  renderer.followView(command.cell, command.patch); break;
  }
}
coordinator.reportApplied(cell, paused, coordinator.lastOutcome()?.token ?? null);
```

- The three drivers are the exact three entry points upstream's timer slots and
  signal connections call; the port keeps them (`Sync.followClock`,
  `Sync.tick`, `Sync.noteEndReached`) and so does the controller. `now_ms` is
  always the caller's, never `Instant::now()`, so the same calls are
  deterministic in `cargo test` (`tests/sync_driver.rs`).
- The notes a hold makes ("Starts in 0:02"/"Ended") arrive in `outcome.notes`
  next to the commands, and `Sync.goTo` answers `{ commands, notes }` so a TS
  caller never loses them.

- `PlayerSession`'s methods (`ext/player-core/src/engine/session.rs:290-465`) are
  exactly what the sink needs; **no** `engine/` file is modified by this issue.
- Issue #16's `LoopSeek` owns precision-aware seeks and the loop-aware step; the
  shell seeks with it on the leader and hands the landed position to
  `SyncAction::UserSeek` (documented in `sync/mod.rs` and above).
- Issue #18's `view_playback` module is **not on this stacked base**, so
  `ViewSyncSink` is a pure patch type here and the shell injects the placement
  callback. Nothing imports a module that does not exist.
- `sync_bridge.rs` exposes the same surface to TSX as JSON envelopes; the TS
  controller wraps it (`SyncBridgePort`) so tests use a recording/memory port.
- `#13`'s registry gets upstream's ids from `createSyncActionIntents()`; the shell
  registers them without this feature touching `src/runtime/`.

## Decision 10 — the surfaces that make the rules reachable

- **The two "Seek Others" one-shots** (`params/actions.py:1479,1486`) are real
  actions, not prose: `SyncAction::UserSeekOthersPercent` mirrors
  `sync_others_percent` → `all_seek_percent` (every cell, the leader included,
  `video_block.py:1110-1113`, `video_blocks.py:1105,1119`), and
  `SyncAction::UserSeekOthersTimecode` mirrors `sync_others_time` →
  `seek_others_timecode` (the others only; each by its offset where seeks go by
  the time, the raw moment where they do not, `video_blocks.py:595-609`). Both
  take their moment from the active cell when the caller gives none, and both are
  exposed as `SyncController::seekOthersPercent` / `seekOthersTimecode` and as
  `createSyncActionIntents()` ids.
- **A viewer's own seek is unclamped** (`manual_seek` → `seek`,
  `video_block.py:1065-1074,2930`). `length - END_HOLD_MS` is a rule of the
  **shared-time** seek only (`SyncControl.go_to`), so
  `UserSeek { position_ms: 60_000 }` on a 60 s film plans a seek to 60 000 while
  the follower following the shared time is held at 59 750
  (`sync_surfaces.rs::a_viewer_seek_to_the_very_end_lands_exactly_where_it_was_asked`).
  The in-memory TS port mirrors that split (`seekCommand` unclamped,
  `goToCommand` at the boundary), which is what round 1's M2 finding asked for.
- **A seek on its way is kept until it lands.** `arriving_time` reads the target
  while `0 <= target - time <= SEEK_LANDING_MS = 20 000`
  (`vlc_player/static.py:82-92`), and `SyncCoordinator::observe` clears it only
  when the time is seen at or past the aim, or so far short that it cannot be
  this seek (`_follow_seek`, `video_block.py:1842-1908`). Every `Seek` the
  coordinator plans calls `note_seek_issued`
  (`sync_surfaces.rs::a_seek_on_its_way_is_not_dropped_by_an_intermediate_report`).
- **`CellDescriptor.session_id` is used.** `SyncCellView.session_id` and
  `Sync.cellState`'s `sessionId` are the session when the shell names one, and
  the cell id otherwise.
- **The sink seam is connected and proved.** `dispatch(outcome, sessions, views)`
  applies every command kind to its sink with its origin; the cell the viewer
  acted on (`outcome.source`) carries a **direct** command, every other one the
  broadcast's token
  (`sync_surfaces.rs::dispatch_applies_every_command_kind_to_its_sink_with_the_broadcast_origin`).
- **`follow_rate` is not gated on being initialized** ("one that is not playing
  yet plays at it once it is", `video_block.py:3163-3172`): the coordinator plans
  the `SetRate` command for **any** non-live cell, a loading one included, and
  keeps the value in the model so a later `file_changed` re-applies it
  (`sync_surfaces.rs::a_cell_not_playing_yet_still_follows_the_speed`). The
  shell's adapter hands the command to the session that exists for that cell
  (`PlayerSession::set_rate` sets a property, valid before a file is loaded); if
  a cell has no session at all yet, the adapter drops the command and the model's
  value is applied when the file loads.

## What is not verified here, and why

- **Native screenshots** (light/dark Sync Offset dialog, a windowed four-clip
  scenario) are deferred to the orchestrator's cloud `native-cloud` runs: the
  local Mac safety policy forbids `nsh test --target` (native hosts steal the
  user's focus). The dialog and controls are tested mounted, pure headless, with
  every control pressed by label/`testID`; the visual finishing checklist is
  deferred with them.
- **Windowed real-app rows** in `tests/scenarios/sync.md` (position deltas on
  real decoders) are marked `N (cloud native-cloud deferred)`; the deterministic
  rules behind them are the `cargo test` cases cited there.
- **The oracle's `offset_note` and `info_notes_count` fields are empty in the
  fixture.** The generator modeled the signals as `MagicMock`s and called
  `signal.emit(...)`, which records on the child `emit` mock, not on the signal's
  `call_args_list` that the snapshot reads. The replay therefore asserts the
  fixture's recorded (empty) values and cannot prove the note *text*; that text is
  asserted directly (`offset_txt`'s exact strings,
  `Starts in 0:02`/`Ended`) in `sync_offset_rules.rs::
  the_offset_text_is_upstream_s_exact_format` and
  `waiting_says_when_it_starts_and_ended_says_it_ended`. The fixture is committed
  unchanged and this limitation is recorded in
  `docs/spike/p2.4-sync-verification.md`.
- `percent` frame-step seeks: upstream's `leader.position` is a *fraction*, while
  the oracle's cell fixture models `position` as its time in milliseconds, so the
  fixture's `percent_seeks` for that one op carry `10000` (ms). The port's
  `SyncModel::sync_frame_step` takes the value the caller's `position` gives —
  milliseconds in the replay, a fraction in the shell — and the oracle comparison
  is exact on the fixture's own model. This is a harness artifact, not a rule.

## Consequences

- One place decides cross-cell effects (`SyncCoordinator`), so a new sync
  (P2.5's shared bookmarks) plugs into it without a session-to-session channel.
- The rules are pure and deterministic: the oracle replays 144 scenarios / 2 136
  steps with a frozen clock and no timers, and the coordinator tests need no mpv.
- The sign convention, the clamp and the hold boundary are single constants
  (`model.rs`/`control.rs`) asserted against the oracle's `constants`.
- A future native engine can replace `PlayerSession` without touching the sync
  rules: only the sink adapter changes.
