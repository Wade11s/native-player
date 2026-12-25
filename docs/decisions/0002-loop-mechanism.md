# 0002 — Loop and seek mechanism (P2.1, issue #16)

**Status:** accepted (implemented in `ext/player-core/src/looping/`).
**Supersedes:** nothing. **Related:** SPEC §7.5 (the loop), §7.6 (seeking),
§7.7 (transport and end actions), ADR `0005` (the session bridge), ADR `0012`
(settings and the seek precision's home setting).

## The question

Where does a loop's end land, and who decides? libmpv has `ab-loop-a`/
`ab-loop-b` properties of its own. Upstream GridPlayer does not use them. This
ADR records what upstream does, why this port follows it, and what it measures
on this machine's libmpv.

## Evidence: upstream never sets `ab-loop`

```
$ git -C .cache/gridplayer-upstream grep -n "ab-loop" -- gridplayer
gridplayer/mpv_player/conf.py:87:        "ab-loop-a",
gridplayer/mpv_player/conf.py:88:        "ab-loop-b",
```

Those two lines are an entry in the list of option **names** an optional
`mpv.conf` may set (`mpv_player/conf.py:70-120`); the app itself never issues
one. What it does instead, at commit `0d395209d6a59a98c64019ab0fbe92d147602f83`:

- **a timer aims at the loop's end between reports**
  (`widgets/video_block_time_ahead.py`: `REACH_MS = 600` line 25,
  `_OVERDUE_FACTOR = 1.25` line 28, `_GAPS_KEPT = 6` line 31, `_GAP_MAX_S` line
  33, `_PAST_MS = 1` line 36, `note_report` line 55, `aim` line 76, `cancel`
  line 104, `_next_mark` line 109, `_is_report_overdue` line 125, `_reached`
  line 133);
- **the mark that fires is the loop's end plus one millisecond**
  (`video_block.py:1812 reach_time` → `loop_end_action` `1995` →
  `_loop_to_start` `2046` → `_seek_loop_start` `2052`, an **exact seek** to the
  loop's start: `self.seek(self.loop_start, is_viewers=…, can_wait=False)`);
- **every report cancels and re-aims** (`video_block.py:1754 time_changed`:
  `time_ahead.note_report()` first, then the loop's start/end checks at
  `1794-1810`, and `time_ahead.aim()` only in the last `else`).

So a loop's landing accuracy is the accuracy of an exact mpv seek, timed by the
app, not mpv's own `ab-loop` granularity. Two consequences follow, and both are
kept: the loop is a real seek that the app can retry and observe, and the
`MediaSource { uri, options }` seam stays clean (no per-loop mpv properties to
set, clear and reset).

## What this port implements

`ext/player-core/src/looping/`:

| Module | Upstream source | Rule kept verbatim |
|---|---|---|
| `time_ahead.rs` | `video_block_time_ahead.py` | the 600 ms reach; **overdue is `max(gaps) * 1.25`, not an average**; a first report (no cadence) never aims; a gap over 1.2 s is a stop, not a cadence; the timeout is `max(0, round(wait_ms))` with round-half-to-even |
| `seek_precision.rs` | `video_frame_mpv.py:625-655`, `mpv_player/player.py:1176-1300` | `_FAST_SEEK_AIMS` (`exact` → ∅, `exact_marks` → `{HAND}`, `fast` → `{HAND, MARK}`); `exact_s = max(seek − half_frame, 0)` with `half_frame = 500/fps`; a frame aim returns **before** the driver's time changes; the forward key-frame guard arms only for `from_s != None and at_s > from_s` and falls back to `absolute+exact` **once** |
| `frame_step.rs` | `video_block.py:2873-3145`, `player.py:1222-1274` | the pause-first press; `frame_no = int(time // ms_per_frame)` with **Python's float floor division**; `round((frame_no + frames + 0.5) * ms_per_frame)` half-to-even; the loop-stretch wrap across the segment (and the end action where it does not loop); the burst queue with `_STEP_GIVE_UP_S = 5` |
| `loop_control.rs` | `video_block_loop.py` | an invalid set point is **ignored, not swapped**; clearing emits `0` (start) and `100.0` (end) |
| `timer_worker.rs` | `video_block_time_ahead.py` `_timer` | one single-shot timer per attached session, a generation counter on every arm/cancel, joined on drop |
| `session_loop.rs` | `video_block.py` `time_changed`/`reach_time`/`_seek_loop_start`, `player.py` `_is_seek_made` | the report hook, the 100 ms headspace, the seek-considered-landed window (`SEEK_MADE_SHORT_MS = 1000`, `SEEK_HOLD_MAX_MS = 1000`, `video_block.py:146,157`), the exact loop jump on the timer's thread |

Two deliberate differences, both documented in the code:

1. **`PlayerSession::set_loop_range` keeps rejecting `end < start`** (its own
   invariant, relied on by issue #7's tests). The upstream "ignore the invalid
   side" rule lives one layer up, in `LoopControl` and in the TS action adapter,
   which never let an invalid range reach the session.
2. **A frame step's aim is chosen from `steps_own_frames`**, which is `true` for
   mpv (`video_frame_mpv.py:614-618`): a paused single-frame step inside the
   loop is a `NEXT_FRAME`/`PREVIOUS_FRAME` aim, i.e. mpv's own frames, never a
   computed millisecond.

## Measured: native `ab-loop` against the app's mark + exact seek

`ext/player-core/tests/loop_seek_real.rs`
(`the_native_ab_loop_and_the_time_ahead_mark_loop_land_on_the_same_frame`),
run on this machine: **libmpv `mpv v0.42.0`**, a 6 s 320×180 H.264 `testsrc`
clip at **60 fps** with a key frame every 30 frames, `ao=null` + `vo=null`
(no sound, no window), 10 wraps per arm, both arms sampled the same way from
mpv's own `time-pos` while polling at 1 ms. Raw output
(`/tmp/np-i16-bench.log`):

```
BENCH libmpv=mpv v0.42.0 clip=6s@60fps g=30
BENCH mech=ab-loop    loop=500ms wraps=10 overshoot_ms(min/median/max)=-17/-17.0/-17  landing_ms(min/median/max)=0/0.0/33
BENCH mech=time-ahead loop=500ms wraps=10 overshoot_ms(min/median/max)=0/8.5/17      landing_ms(min/median/max)=0/0.0/33
BENCH mech=ab-loop    loop=250ms wraps=10 overshoot_ms(min/median/max)=-17/-17.0/-17  landing_ms(min/median/max)=0/0.0/33
BENCH mech=time-ahead loop=250ms wraps=10 overshoot_ms(min/median/max)=-117/0.0/150 landing_ms(min/median/max)=0/0.0/0
```

Reading it honestly:

- **`overshoot_ms`** is "the highest `time-pos` observed before the wrap minus
  the loop's end". mpv reports `time-pos` once per frame, so every number
  carries a ±one-frame (16.7 ms at 60 fps) quantisation. `ab-loop`'s steady
  `−17` means "no reading ever landed past the loop's end": mpv cut the pass
  between two frames, which is as good as a loop gets. A **negative** value in
  the mark arm means the same thing — its own wait does not sample while it
  waits — and is not an early wrap.
- **`landing_ms`** is the first reading after the wrap minus the loop's start:
  identically 0 for both mechanisms in this run (one reading of 33 ms = two
  frames of playback before the first sample).
- The mark arm's **worst** case is `150 ms` at a 250 ms loop: a loop shorter
  than the report cadence can be a report late. That is upstream's own documented
  caveat (`docs/findings/MPV.md`, "Known and left → Transport": *"The first pass
  after Set Loop End can be a report late"*), and it is why the report is 200 ms
  (`TIME_REPORT_MS`, `player.py:137`). It does **not** occur at 500 ms in this
  run (worst 17 ms).
- The same file's `docs/findings/MPV.md` ("Known and left → Transport") also
  records *"on a video under about 170 ms the end action never runs, no time
  report getting through"*; the implementation inherits that limit and the
  scenario checklist repeats it. `Turned down → "Fast seeks by
  relative+keyframes"` records why key-frame seeks are `absolute+keyframes` and
  guarded: *"with no key frame after, mpv went to the start"*.

On a runner without libmpv (GitHub's macOS runners have none) all three tests in
that file print `SKIP …` and return: CI cannot fail for a missing library, and a
machine that *has* one but cannot load it fails loudly.

## Seek precision: the half frame and the forward guard

`_half_frame_ms()` (`video_frame_mpv.py:650`) is `500 / fps`, or `0` when the
track's frame rate is unknown. An exact seek aims at `seek_ms − half_frame`, so
mpv — which goes to the first frame **at or after** a time — lands on the frame
the user asked for; a frame step aims at the middle of its frame for the same
reason (`video_frame_mpv.py:625-648`). The 3,600-case oracle section proves all
three precisions × five aims.

The forward key-frame guard (`player.py:1183-1216, 1276-1295`) exists because a
key-frame seek *forwards* can land behind where it started (including at the
file's start). Upstream arms a command callback for `at_s > from_s` only, and on
the next `playback-restart` (`player.py:1915-1926`) checks `time_pos <= from_s`
once and sends `absolute+exact` to `exact_s` instead. This port keeps that
exactly (`MpvSeekDriver`), including "once only" and "a failed command arms
nothing", and the 100-case oracle section records it.

**The guard's lifecycle in the live runtime** (both ends were unwired before
round-1 review; `SessionLoop` now connects them, `tests/loop_seek_session.rs`
proves it):

1. **Arming** — `SessionLoop::seek_absolute_for`/`seek_shift` capture the seek
   number the driver assigned, dispatch the commands outside the runtime lock,
   and then call `MpvSeekDriver::on_command_taken(seek_no, true)` — the exact
   call the pure unit tests use. Dispatch failure calls it with `false`, which
   arms nothing (a refused command has no landing). This is upstream's command
   callback (`_on_forward_seek_taken`), whose error branch is the same no-op.
2. **Landing** — upstream checks the guard on every `PLAYBACK_RESTART`
   (`player.py:1926`). `SessionLoop::observe` is this app's report hook, and the
   report that lands a seek is its `PLAYBACK_RESTART` equivalent. The one
   difference is that `PlayerSession::seek_seconds` publishes a seek's target
   at once (`live_position_ms = at_s`), so the first report after an issued
   seek is the runtime's own value: `observe` recognises it (it equals the
   pending `seek_target_ms`) and must not spend the guard on it. The first
   report that differs from that target is mpv's; a position at or behind
   `from_s` there means mpv went to the file's start, and `observe` returns
   `absolute+exact` at `exact_s` (run by `SessionLoop::observe` outside the
   runtime lock through `PlayerSession::seek_seconds`, the same seam the loop
   jump uses). `seek_target_ms` is set to the fallback's target, so the
   position tracking stays coherent, and the guard is consumed by that check —
   a later report never repeats the fallback. A landing past `from_s` consumes
   the guard without sending anything (no false positives).
3. **Disarming** — every other seek clears it the way upstream does
   (`seek_exact`/`seek_key_frame`, `player.py:1179,1195`). The loop jump here is
   the engine's whole-millisecond `seek_absolute_ms` rather than a driver seek,
   so `jump_to` and the timer's `fire_loop_mark` call
   `MpvSeekDriver::clear_forward_seek` explicitly; `drop_steps` replaces the
   driver outright.

The three session tests pin the exact command sequences:
`a_forward_keyframe_seek_that_lands_behind_falls_back_exactly_once` (one
fallback, even though the runtime's own published target is reported first),
`a_forward_keyframe_seek_that_lands_past_its_start_gets_no_fallback` and
`a_failed_keyframe_dispatch_never_arms_the_guard`.

**Formatting seconds.** `RealMpvBackend::seek_absolute_ms` formats `{:.3}`
(whole milliseconds). A half-frame offset such as `2.891667` would become
`2.892`; the planner's seconds therefore go to mpv through the new
`MpvBackend::seek_seconds` and `PlayerSession::seek_seconds`, which use Rust's
`f64` `Display` — the shortest text that parses back to the same value
(`0.006`, `2.891667`, `12`). Upstream passes the float through python-mpv, which
does the same (C `double` formatting). Documented and tested in
`seek_precision.rs::the_seconds_text_is_the_shortest_round_trip`.

## Frame stepping: `seek 0.006 relative+exact`, not `frame-step`

Upstream's forward step is `self.command("seek", _NEXT_FRAME_S,
"relative+exact")` with `_NEXT_FRAME_S = 0.006` (`player.py:141, 1248`), not
mpv's `frame-step`, because `frame-step` *plays* the frame for as long as it
lasts (unpaused for that long). A backward step is mpv's own `frame-back-step`
(`player.py:1250`). Presses that arrive while one is in flight are queued in
`_steps_due` and sent one at a time on `playback-restart`
(`player.py:1222-1275`); a stuck step is abandoned after `_STEP_GIVE_UP_S = 5`
seconds (`player.py:146`); an ordinary seek drops the queue
(`_drop_steps`, `player.py:1272`, called from `seek_exact`/`seek_key_frame`).
That rule is wired at the player layer this port actually has: every ordinary
seek runs through `LoopRuntime::issue` (the `seek_absolute_for` and `seek_shift`
funnels, and the TS `controller.seekTo` through the bridge reaches them), and
`issue` drops the queue in both the `SeekExact` and the `SeekKeyFrame` arm —
`tests/loop_seek_session.rs::an_ordinary_seek_drops_a_queued_step_burst` proves
that a queued burst leaves no command behind after either.

On real media this measures ten presses → **7.98 frames** in the preserved run
(`/tmp/np-i16-bench.log`, `STEPS … frames=7.98`), inside the test's asserted
bounds of `7.0..=11.0`; the deterministic proof of the rule is at the queue
level (one command per press, ten in all, nothing sent while one is in flight —
`frame_step.rs::rapid_presses_queue_and_drain_one_frame_at_a_time` and the
session burst test). A frame short occasionally is mpv's own five-millisecond
seek granularity, which `docs/findings/MPV.md` records for 240 fps and up.

## Threading model

- The scheduler is pure and takes `now_s: f64` from `Instant::elapsed()` of an
  epoch (`std::time::Instant`, **never** `SystemTime`): a wall-clock change can
  never loop early or late. The oracle drives it with the exact floats upstream's
  harness recorded.
- One [`TimerWorker`](../../ext/player-core/src/looping/timer_worker.rs) per
  attached session waits out the computed timeout on a
  `Condvar::wait_timeout`; every `arm`/`cancel` bumps a generation, so a stale
  deadline can never fire after a cancel or a re-aim. The callback runs on the
  worker thread, re-reads the session's cached position, re-checks the mark
  (`TimeAhead::fire_timer`) and only then issues the exact seek through
  `PlayerSession` (which takes the session's command lock and checks
  `is_closing` inside it, SPEC §7.3.1). It never runs on libmpv's event thread
  and never touches a signal.
- `Drop` stops and joins the worker; a sleeping timer is woken immediately, so a
  session close and the quit path are not delayed (`timer_worker.rs` tests
  assert a drop under 200 ms and that a cancelled timer never calls back).
- The shell drives reports: `LoopSeek.observe(id)` on each progress tick (the
  engine's ≤ 5 Hz `progress` channel). That is upstream's `time_changed`: note
  the report, then jump back (a report behind the loop's start by more than
  100 ms), jump on (a report past its end when the end loops), or aim the timer.
  A report is ignored while a seek has not been seen to land
  (`_is_seek_made`'s window, `video_block.py:2984`).

## Lifetimes, and what the shell owns

```tsx
// once per cell, when its session opens
const port = createRustLoopSeekPort();              // over player-core's LoopSeek
const loop = createLoopController({ port, sessionId, fps });
loop.attach();                                      // LoopSeek.attach(id) + timer worker

// on every progress tick of that session
loop.reportPosition(progress.position_ms);
loop.observe();                                     // note the report, aim, jump

// in the cell's transport
<LoopSeekBar controller={loop} testID={`cell-${index}`} />;

// the action surface: three methods, spread over the engine adapter
const engine = { ...engineActionAdapter, ...createLoopSeekActionEngine({ port }) };
```

`ActionRoot` takes the whole `ActionContext` as `ctx` (`src/features/actions/ActionRoot.tsx`),
so the spread above goes into `ctx.engine`. On the session's unmount the shell
calls `loop.dispose()` (`LoopSeek.detach`), and `Application.on("quit")` calls
`LoopSeek.detachAll()` — both stop the timer workers. `LoopSeek.count()` is the
leak check.

## `_MANUAL_SEEK_AIMS`: which seek a command gets

`video_block.py:160-171`:

| Command | Aim | Consequence |
|---|---|---|
| `seek_percent`, `seek_shift_percent`, `seek_step`, `seek_random` | `HAND` | fast under `exact_marks`/`fast`, exact under `exact` |
| `seek` (a typed-in time) | `MARK` | fast under `fast` only |
| anything else (a loop, a sync, a place put back, a frame step) | `EXACT` | always exact |

Port: `SeekAim::for_command`, `SeekAim::for_command_or_exact`,
`LoopSeek::seek_aim_for_command`, and the TS `seekAimForCommand` /
`seekAimForActionId` (the action ids this app has, from issue #13's registry).
`player/mpv_seek_precision` is a **global** setting upstream
(`settings.py:99`, default `SeekPrecision.EXACT`). The settings schema that
persists it belongs to issue #15; this issue takes the value explicitly
(`LoopSeek.set_precision`), defaulting to `exact`, so there is no cross-issue
schema dependency. When #15's snapshot carries the key the shell passes it
through unchanged.

## Deferred, by owner policy

Native light/dark screenshots of the seek bar and the manual
`tests/real_app/scenarios/short_loops.py` visual runs need a real window. This
machine's testing policy forbids `nsh test --target` and `nsh run` (they steal
the owner's front window and mouse), so those run on the cloud `native-cloud`
runner via `workflow_dispatch`. Nothing here fabricates them; `tests/scenarios/
loops_and_steps.md` lists exactly what the cloud run must check.

## Consequences

- One condvar thread per attached session. Bounded by the number of cells, and
  detached with its session.
- The loop's accuracy is the accuracy of an exact seek plus the report cadence;
  a loop shorter than ~170 ms inherits mpv's own transport limit.
- `engine/` changes are additive only (`MpvBackend::seek_seconds`,
  `MpvBackend::step_frame_back`, `PlayerSession::seek_seconds`,
  `PlayerSession::step_frame_back`, and the fake's own recording vectors), so
  `BackendCall` keeps its exact shape and issue #17's engine additions merge
  without touching a line of this one.
