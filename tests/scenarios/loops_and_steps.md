# Scenarios — loops, seeking and frame stepping (P2.1, issue #16)

Translated from upstream GridPlayer's own real-app scenarios at commit
`0d395209d6a59a98c64019ab0fbe92d147602f83`:

| Upstream file | What it checks |
|---|---|
| `tests/real_app/scenarios/short_loops.py` | a 45-frame clip reaches its last frame every pass; a 1 s sound plays to its end each pass |
| `tests/real_app/scenarios/mpv_frame_steps.py` | a step is one frame of the *video's* own rate (24 and 25 fps in one clip), never the average; a held key steps once per press |
| `tests/real_app/scenarios/mpv_seeking.py` | a fast seek lands on the key frame before it, and a forwards one that lands at or behind goes on exactly |
| `tests/real_app/scenarios/mpv_transport.py` | steps at 30/23.976/60 fps, a bar drag landing where it ends, the report cadence, speed, the A-B loop, a saved position, a random start, and every end action |

Each row below says **what it needs**, so a reader can tell what already runs on
every `cargo test` / `nsh test` (headless, no window) from what needs a real
window.

Legend: **A** = automated here (headless `nsh test` / `cargo test`), **N** = needs
a native window, run on the cloud `native-cloud` runner (`workflow_dispatch`),
**M** = manual on a real machine by the owner.

> **Owner policy on native runs.** This machine's verification policy forbids
> `nsh test --target …`, `nsh run`, `e2e` app launches and any physical GUI
> automation while the owner is using the Mac: they take the front window and the
> mouse. Every **N** row therefore runs on the cloud runner, not here. No
> screenshots or results are claimed for them in this repository.

## 1. Loops

| # | Step | Pass condition | How |
|---|---|---|---|
| 1.1 | `Set Loop Start` at 3 s, then `Set Loop End` 1 s later on a 10 s clip, playing | the video goes round; every observed position stays within `[start − 100, end + 300]` ms (a report is 200 ms apart) | N — upstream `_loop_ab` |
| 1.2 | 20 consecutive passes of a **1 s** loop | every pass reaches its end (no pass cut short) and the count is 20 | N (`short_loops.py`'s method: grab the cell, count frame numbers) |
| 1.3 | 20 consecutive passes of a **0.5 s** loop | same, and no pass is longer than end + 200 ms | N |
| 1.4 | 20 passes of a **boundary** loop that starts 120 ms before the file's end | the loop still goes round (no end action fires) | N |
| 1.5 | A clip **shorter than 170 ms** with `Loop This File` | the documented limit: the end action may never run (no report gets through). Expected, not a pass | M — recorded in `docs/findings/MPV.md`, "Known and left → Transport" |
| 1.6 | Loop with only a start (start → EOF) | reaching the end starts it over (a segment is a loop whatever the end action says) | A — `looping::loop_control::a_segment_is_a_loop_whatever_the_end_action_says`, `loop_seek_session::the_end_action_rule_matches_a_single_sided_loop` |
| 1.7 | `Set Loop Start` at or after the loop's end | the range is **ignored**, not swapped | A — `loop_control` oracle section, `loop_seek_session::the_loop_set_points_follow_upstream_and_reach_the_session` |
| 1.8 | `Loop Reset` | both sides clear, highlight covers the bar again | A — `LoopSeekBar.test.tsx::Clear loop drops both sides and the highlight covers the track` |
| 1.9 | A loop saved in a `.gpls`, reopened | `loop_start`/`loop_end` come back on that video (they are plain `.gpls` fields, not playlist settings) | A — `loop_control::the_loop_round_trips_through_the_playlist_model` |
| 1.10 | `Random Loop` on, reload | each pass starts somewhere else in the video | N — upstream `_random_start` |
| 1.11 | A loop while paused, then Play | the timer never jumps while paused; the loop resumes on Play | A — `loop_seek_session::the_loop_timer_jumps_to_the_start_between_reports` (the paused half) |
| 1.12 | Seek away from a loop while it is playing | the armed timer is cancelled: no jump to the loop's start after the seek | A — `time_ahead` oracle (the `seek_start` scenarios) + `loop_seek_session` |

## 2. Seeking

| # | Step | Pass condition | How |
|---|---|---|---|
| 2.1 | Exact seek to 2.9 s on a 60 fps clip | lands within one frame (16.7 ms) of 2.9 s | A — `loop_seek_real::an_exact_seek_lands_on_the_frame_asked_for_and_a_keyframe_seek_never_passes_it` (measured 2892 ms) |
| 2.2 | Fast seek to 2.9 s on a clip with a key frame every 0.5 s | lands at or before 2.9 s (measured 2500 ms), never past it | A — same test |
| 2.3 | Fast seek **forwards** that lands at or behind where it started | the exact fallback runs once, landing at the target | A — 100-case oracle section (`keyframe_forward_guard_cases`) and `seek_precision` unit tests |
| 2.4 | Fast seek near the file's end | never wraps to `00:00` (the `absolute+keyframes` guard) | A — the same oracle section, including `at_s + 0.05` and `landed <= from_s` cases; N for the visual repeat |
| 2.5 | 40-seek bar drag, paused and playing | lands where the drag ended (within 1 s), and pictures came along (more than a quarter of the seeks) | A for the landing + no-fight rule (`loopController.test.ts` 50-report drag; `LoopSeekBar.test.tsx` drag + single seek); N for the picture count |
| 2.6 | `exact` vs `exact_marks` vs `fast` for the same viewer seek | `exact` → exact; `exact_marks` → key frame for `HAND` only; `fast` → key frame for `HAND` and `MARK` | A — 3,600-case oracle section |
| 2.7 | A seek key (`seek_step`) under `fast` | lands on a key frame (it is `HAND`, from `_MANUAL_SEEK_AIMS`) | A — `loopController.test.ts::the aim of a command and of an action id…`, `actionEngineAdapter.test.ts` |
| 2.8 | A loop's own jump under `fast` | still exact (it is `EXACT`) | A — `loop_seek_session::a_precision_aware_seek_uses_the_half_frame_offset_and_the_aim_table` |
| 2.9 | The seek before it has not landed, a second seek arrives | the second waits for the first (`SEEK_HOLD_MAX_MS`), and the bar does not jump back | A for the rule (`seek_precision::is_seek_made`, `session_loop`'s `seek_target_ms`); N for the bar |

## 3. Frame stepping

| # | Step | Pass condition | How |
|---|---|---|---|
| 3.1 | Play, press Next Frame once | it only pauses; the position does not move | A — `frame_step` unit test (`the_first_press_only_pauses`) |
| 3.2 | 10 rapid Next Frame presses on a 60 fps clip | 10 frames (measured 7.98 in the preserved run, bounds 7.0–11.0; mpv's 5 ms granularity is the documented caveat) | A — `loop_seek_real::ten_rapid_frame_steps_advance_ten_frames_on_real_media` |
| 3.3 | 5 held presses (faster than the steps land) | one frame per press, all of them | A for the queue (`frame_step::rapid_presses_queue_and_drain_one_frame_at_a_time`, 6,336-case oracle section); N for the held key |
| 3.4 | A back-step over a large GOP, then a forward step | the forward step still goes forward (nothing wedges) | A — `loop_seek_real` (`BACK …` then a forward step) |
| 3.5 | Steps on 30 / 23.976 / 60 fps, mp4 and mkv | one frame each, in the video's own rate | A for the arithmetic (the oracle's 24/25/30/60 fps grid); N for the containers |
| 3.6 | A frame step across the loop's end | goes round the segment for a one-frame step inside it; otherwise runs the end action with no seek | A — `frame_step::stepping_past_a_segment_end_goes_round_it` and `..._runs_the_end_action` |
| 3.7 | A frame step after an ordinary seek | the queued steps are dropped (no burst fires elsewhere) | A — `loop_seek_session::an_ordinary_seek_drops_a_queued_step_burst` (session path; the planner rule itself is `frame_step::an_ordinary_seek_drops_the_queued_steps`) |

## 4. Transport, persistence and end actions

| # | Step | Pass condition | How |
|---|---|---|---|
| 4.1 | `save_position` on, seek to 2.5 s, reload | carries on from there (2.5–3.5 s); the next pass starts from the video's start | A for the position hand-off being the session's (issue #7); N for the reload flow |
| 4.2 | `Loop This File` at the end | it goes round and keeps playing | A — `session.rs` end-file rules (issue #7) + `loop_control`; N for the picture |
| 4.3 | `Pause` at the end | pauses on the first frame | A for the end action, N for the frame |
| 4.4 | `Stop` at the end, then Play | stops, then plays again from the start | A for the end action, N for the flow |
| 4.5 | `Close` at the end | the cell closes | A for `wants_close` (issue #7), N for the cell |
| 4.6 | The A-B loop through a `.gpls` save/reopen | the loop survives (plain per-video fields) | A — `loop_control::the_loop_round_trips_through_the_playlist_model` |

## 5. What the cloud runner must capture (no fake screenshots here)

On `native-cloud` (`workflow_dispatch`, a real macOS runner), for the PR's
evidence only:

1. Light and dark screenshots of `LoopSeekBar` with and without a loop, at two
   cell widths (the highlight's edges must sit on the same fractions the
   headless test measures).
2. Rows 1.2, 1.3, 1.4, 1.10, 2.4, 2.5 (pictures), 3.3 (held key), 3.5 and
   4.1–4.5, run by `e2e`/manual scenarios with the numbers each row names.

Until that run happens, none of the **N** rows are claimed as verified.
