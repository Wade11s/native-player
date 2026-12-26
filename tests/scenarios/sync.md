# Scenario checklist — Multi-video synchronization (issue #19 / P2.4)

Translated from upstream GridPlayer's real-app scenarios at commit `0d39520`:

- `tests/real_app/scenarios/sync_offset.py` (a 60 s film and a 20 s clip whose
  0:00 is the first's 0:03);
- `tests/real_app/scenarios/seek_sync_scrub.py` (both modes, quick / at-once /
  slow bursts, from either cell);
- `tests/real_app/scenarios/video_parameters_synced.py` (everything synced: seek,
  play/pause, speed, zoom and position).

Each step names the automated test that proves its **rules** (deterministic,
fake sessions, no mpv), and the tolerance a **windowed** run would need. Rows
marked `N (cloud native-cloud deferred)` are the windowed visual runs: they need
a native host/real decoders and are deferred to the orchestrator's cloud runs
under the temporary local headless-only rule (`AGENTS.md` §4). They are **not**
claimed as run locally.

## How positions are measured

- Deterministic tests measure the planned positions exactly (`assert_eq!` on the
  `seek` commands), because the rules are integer milliseconds.
- A windowed run measures `time-pos`-equivalent positions from the engine's
  reports. Tolerances upstream uses, and the tighter one the issue asks for:
  - **one frame**: 33.4 ms at 30 fps, 16.7 ms at 60 fps (issue #19's acceptance
    line: two 60 fps clips within ~16.7 ms after an exact sync seek);
  - upstream `sync_offset.py` compares reported times with `IN_STEP_MS = 400` ms
    (a report can be 500 ms old on VLC, 200 ms on MPV);
  - upstream `seek_sync_scrub.py` compares two clips after a burst with
    `CLOSE_MS = 700` ms on MPV, and writes the gap down (not a failure) on VLC.
- "Row N" numbers are this checklist's; upstream's checks are named in each row.

## How the continuous-clock half is proved

Upstream's `VideoBlocksManager.follow_clock` (`player/managers/video_blocks.py:781-810`),
the three `SyncControl` timers (`_start_timer`, `_hold_timer`, the catch-up's
0 ms single shot) and `hold_at_end` are **driven**, not merely ported:
`SyncCoordinator::follow_clock` / `tick` / `note_end_reached`, reachable from TS as
`Sync.followClock` / `tick` / `noteEndReached` and `SyncController`'s same three
methods. `now_ms` is the caller's monotonic clock in milliseconds, so every row
below that depends on a timer is a deterministic `cargo test` case in
`ext/player-core/tests/sync_driver.rs`, not a cloud item. What stays
cloud-deferred is only the **windowed** part: real decoders' reported positions,
the visible labels in a native window, and the screenshots.

## A. Sync offsets (`sync_offset.py`)

Setup: film `feature.mkv` (60 s) + clip `a.mp4` (20 s), both paused; film at
`0:10`, clip at `0:07`; `pause_sync = true`.

| # | Step | Expected | Automated test | Windowed |
|---|---|---|---|---|
| 1 | "Clear Offsets" before anything | disabled (`has_offsets` false) | `sync_offset_rules.rs::line_up_here_makes_what_every_video_shows_now_the_same_moment` | N (cloud native-cloud deferred) |
| 2 | "Line Up Here" on the film at 0:10 with the clip at 0:07 | offsets `(0, -3000)`; mode becomes `timecode`; the clip's bar shows `-0:03`, the film's `""` | `line_up_here_makes_what_every_video_shows_now_the_same_moment`; `the_offset_note_is_shown_only_by_time_and_only_with_an_offset`; `the_offset_text_is_upstream_s_exact_format` | N (cloud native-cloud deferred) |
| 3 | "Offset +0.1 s" on the clip | the clip alone moves to ≈ 7.1 s (`|Δ| < 60 ms`); the film stays at 10.0 s | `setting_an_offset_while_playing_moves_the_cell_at_once`; `a_relative_seek_step_lands_and_the_others_follow_its_moment` | N (cloud native-cloud deferred) |
| 4 | "Offset -0.1 s" | back to `-3000` | `src/features/sync/syncController.test.ts` "the offset commands move the cell and answer the bar's text" | — (pure state) |
| 5 | Play; seek the film to 0:01 | the clip waits on its first frame (`WAITING`), label "Starts in 0:02", then starts at its start and both are in step (`|gap| < 400 ms` by reported times) | **implemented and verified deterministically**: `sync_offset_rules.rs::before_its_start_a_video_waits_on_its_first_frame`, `waiting_says_when_it_starts_and_ended_says_it_ended`; `sync_driver.rs::the_timed_start_counts_down_and_fires_at_its_exact_millisecond` (the `_start_timer` fires at the boundary ms through `SyncCoordinator::tick`), `a_held_cell_waiting_before_its_start_goes_back_in_when_the_clock_reaches_it` (released by the shared clock through `follow_clock`), `a_late_follower_is_caught_up_where_the_time_is_by_the_time_it_lands`. Only the *windowed* decoder alignment (< 700 ms on a real player) is cloud-deferred | N (cloud native-cloud deferred: windowed decoder alignment only) |
| 6 | Seek the film to 0:40 | the clip is held on its last frame (`ENDED`, 19.75 s), paused, in `(19:000, 20:000)` | `past_its_end_a_video_stays_on_its_last_frame`; `a_seek_to_the_end_holds_at_the_last_frame_boundary` (`sync_coordinator.rs`) | N (cloud native-cloud deferred) |
| 7 | Seek the film to 0:12 | the clip is back playing at 0:09, in step | `the_shared_time_returning_to_the_file_takes_it_back`; `back_in_its_file_it_plays_as_it_did` | N (cloud native-cloud deferred) |
| 8 | Seek the film to 0:21.5 (the clip plays to its end) | held at its end, not looped | `past_its_end_a_video_stays_on_its_last_frame` (the shared-time hold); `sync_driver.rs::a_cell_played_to_its_end_is_held_there_in_place_of_starting_over` (`hold_at_end` itself, through `SyncCoordinator::note_end_reached`), `a_held_cell_at_its_end_stays_held_while_the_clock_is_still_past_it`, `a_held_cell_at_its_end_goes_back_in_when_a_looping_leader_wraps` (the loop wrap), `hold_at_end_leaves_a_cell_whose_own_loop_or_no_clock_releases_it` (own-loop and no-clock exemptions) | N (cloud native-cloud deferred) |
| 9 | A frame step on the film ("Next frame" ×2) | both paused; their shared gap < 300 ms | `a_frame_step_pauses_the_others_and_takes_them_where_it_landed` | N (cloud native-cloud deferred) |
| 10 | Put the clip elsewhere alone, then Play on the film | both playing, in step again (the play lines them up first) | `a_play_with_offsets_lines_the_others_up_first` | N (cloud native-cloud deferred) |
| 11 | Hold the clip at its end; "Reload" it | still held at its end, paused | `reloaded_held_and_paused_it_stays_held`; `loading_again_it_follows_no_clock` | N (cloud native-cloud deferred) |
| 12 | Seek to 0:00 (the clip waits), pause the film, Reload the clip | still `WAITING`, paused; Play starts it after the reload | `before_its_start_a_video_waits_on_its_first_frame`; `reloaded_held_and_paused_it_stays_held` | N (cloud native-cloud deferred) |
| 13 | Switch to "Seek Sync (Disabled)" while the clip is held | let go, plays on its own, the offset tag clears | `set_seek_sync_mode`'s `let_go` branch: `sync_oracle.rs::every_scenario_and_step_matches_the_upstream_oracle` (the `set_mode` steps) and `the_offset_note_is_shown_only_by_time_and_only_with_an_offset` | — (pure state) |
| 14 | Back to "Seek Sync (Timecode)", seek the film to 0:12 | lined up again | `timecode_seeks_go_by_the_offsets_and_never_re_seek_the_leader` | N (cloud native-cloud deferred) |
| 15 | The Parameters window shows `-0:03`, typing `-0:02` sets `-2000` | the offset is the same model field the dialog edits | `src/features/sync/syncController.test.ts` "the offset commands move the cell and answer the bar's text"; the dialog rows below | N (cloud native-cloud deferred) |
| 16 | "Clear Offsets" | every offset 0, tags cleared, **no seek** | `clear_offsets_takes_them_away_and_leaves_every_cell_where_it_is` | — (pure state) |
| 17 | Load another file into the clip's cell | its offset is back to 0 | `another_file_resets_the_offset_and_a_reload_keeps_it`; `another_file_starts_at_no_offset`; `sync_playlist.rs::the_per_video_offsets_round_trip_and_the_config_reads_them` | N (cloud native-cloud deferred) |

## B. Scrubbing with seek sync (`seek_sync_scrub.py`)

Setup: two H.264 clips (20 s), `Seek Sync (Timecode)` then `(Percent)`, drags from
either cell in three burst shapes.

| # | Step | Expected | Automated test | Windowed |
|---|---|---|---|---|
| 18 | Quick burst: 60 moves 10 ms apart, by percent | a seek per move on the other cell (continuous; no release gate) | `a_percent_scrub_syncs_each_move_continuously` (5 moves → 5 seeks per other cell) | N (cloud native-cloud deferred) |
| 19 | At-once burst: 40 moves with no pump | every move still seeks the others; the last one wins | `a_percent_scrub_syncs_each_move_continuously`; `every_scenario_and_step_matches_the_upstream_oracle` (the `manager_seek_percent` steps) | N (cloud native-cloud deferred) |
| 20 | Slow burst: 10 moves 150 ms apart | same, one seek each | `a_percent_scrub_syncs_each_move_continuously` | N (cloud native-cloud deferred) |
| 21 | Play on from the last aim | both cells at the aim, then playing on (windowed tolerance: `≤ 700 ms` apart on MPV; write the gap down on VLC) | `a_percent_seek_moves_a_20_s_clip_to_10_s_and_a_40_s_clip_to_20_s`; `timecode_seeks_go_by_the_offsets_and_never_re_seek_the_leader` | N (cloud native-cloud deferred) |
| 22 | From the **other** cell, both modes | the leader is never re-seeked (no double seek, #164) | `a_percent_scrub_syncs_each_move_continuously`; `timecode_seeks_go_by_the_offsets_and_never_re_seek_the_leader` | — (pure state) |
| 23 | Switch to Disabled | seeks stay on their own cell | `disabled_seeks_affect_only_the_target_cell` | — (pure state) |

## C. Everything synced (`video_parameters_synced.py`)

Settings: `rate_sync`, `seek_sync_mode = timecode`, `pause_sync`, `view_sync`
all on; three cells.

| # | Step | Expected | Automated test | Windowed |
|---|---|---|---|---|
| 24 | The Jump card says Seek and Pause are synced | the three switches read on | `src/features/sync/SyncOffsetDialog.test.tsx` "the three switches toggle and the state follows" | N (cloud native-cloud deferred) |
| 25 | Play/pause from the card | all three cells paused/playing | `eight_cells_one_pause_broadcast_eight_transitions_and_bounded_stop`; `a_pause_helper_already_paused_sends_nothing_for_that_cell` | N (cloud native-cloud deferred) |
| 26 | Go to 0:05 for two picked cells | all at 5 s (`|Δ| < 600 ms` windowed) | `a_relative_seek_step_lands_and_the_others_follow_its_moment`; `the_shared_moment_follows_the_offsets_sign_convention` | N (cloud native-cloud deferred) |
| 27 | One "short" step (+5 s) for two picked | all at 10 s, **one** step not two | `seek_slots_and_offsets_round_trip_through_the_bridge_actions`; `the_seek_steps_are_seconds_turned_into_milliseconds` | N (cloud native-cloud deferred) |
| 28 | The Speed card says synced; no per-cell speed | a speed change on one moves all | `eight_cells_one_speed_change_eight_rate_commands_and_bounded_stop`; `speeds_not_synced_only_the_viewers_cell_changes` | N (cloud native-cloud deferred) |
| 29 | Zoom to 150 % on one cell | all zoom to 1.5; undo returns all to 1.0 | `views_sync_the_six_upstream_fields_to_every_other_cell_only`; `views_not_synced_send_nothing_except_the_once_action` | N (cloud native-cloud deferred) |
| 30 | The Seek dropdown lists Disabled / Sync By Percent / Sync By Timecode | the three items, in order | `src/features/sync/SyncOffsetDialog.test.tsx` "the seek-sync select offers the three upstream modes"; `syncBridge.test.ts::the real Rust module answers through the port, end to end` | — (mounted headless) |
| 31 | Turn Speed syncing off | the videos' own speeds are editable again | `speeds_not_synced_only_the_viewers_cell_changes` | N (cloud native-cloud deferred) |

## D. The issue's acceptance lines, one by one

| Acceptance | Automated test | Windowed |
|---|---|---|
| `sync_offset_ms` sign convention from `models/video.py` / `sync_offset.py` | `sync_oracle.rs::every_scenario_and_step_matches_the_upstream_oracle` (144/2 136); `sync_offset_rules.rs::the_shared_moment_follows_the_offsets_sign_convention` | N (cloud native-cloud deferred) |
| Two 60 fps clips, 1.0 s offset, match within one frame (16.7 ms) | rules: `setting_an_offset_while_playing_moves_the_cell_at_once`; `a_frame_step_rounds_half_to_even` (60 fps frame = 17 ms) | N (cloud native-cloud deferred) — needs real decoders |
| Percent: 20 s at 50 % → 10 s; 40 s at 50 % → 20 s; timecode aligns by time+offset; disabled only the target | `a_percent_seek_moves_a_20_s_clip_to_10_s_and_a_40_s_clip_to_20_s`; `timecode_seeks_go_by_the_offsets_and_never_re_seek_the_leader`; `disabled_seeks_affect_only_the_target_cell` | — (pure state) |
| Scrub behaviour matches `seek_sync_scrub.py` | `a_percent_scrub_syncs_each_move_continuously` | N (cloud native-cloud deferred) |
| Speed sync updates all; another file resets the offset | `eight_cells_one_speed_change_eight_rate_commands_and_bounded_stop`; `another_file_resets_the_offset_and_a_reload_keeps_it` | N (cloud native-cloud deferred) |
| Settings and offsets save/reload in `.gpls` with no seek cascade | `sync_playlist.rs::the_sync_settings_round_trip_through_the_gpls_codec`; `the_per_video_offsets_round_trip_and_the_config_reads_them`; `a_playlists_sync_state_applies_to_the_coordinator_without_a_seek`; `sync_coordinator.rs::opening_a_playlist_applies_silently_then_the_next_action_syncs` | — (pure state) |
| 8 cells, one action, exactly one command per target, bounded | `eight_cells_one_pause_broadcast_eight_transitions_and_bounded_stop`; `eight_cells_one_speed_change_eight_rate_commands_and_bounded_stop`; `views_sync_the_six_upstream_fields_to_every_other_cell_only` | — (pure state) |
| `cargo test`, `nsh check`, `nsh build`, `nsh test` pass | `docs/spike/p2.4-sync-verification.md` (exit codes, counts, log paths) | — |
