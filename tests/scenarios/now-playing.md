# Scenarios — Now Playing and media keys (P2.7, issue #22)

Translated from upstream GridPlayer's own macOS media-session code at commit
`0d395209d6a59a98c64019ab0fbe92d147602f83`, plus this issue's two extensions.

| Upstream file | What it defines |
|---|---|
| `gridplayer/utils/media_session.py` | the six media keys, `PlaybackStatus`, the frozen `MediaState` ("equal states are not told twice"), `make_media_session` |
| `gridplayer/utils/media_session_macos.py` | `NowPlayingSession`: the eight unused commands, the six targets, `update`/`close`, the handler returning `0` |
| `gridplayer/player/managers/media_session.py` | `MediaSessionManager`: `init`/`set_enabled`, `cleanup`, `refresh`, `run_media_key`, `raise_window`, `_action_for`, `_is_done_already`, `_media_state`, `_title` |
| `gridplayer/player/managers/single_mode.py` | `video_shown_alone`, `video_name` |
| `gridplayer/settings.py:104` | `player/media_keys_background = True` |

Legend: **A** = automated here (headless `cargo test` / `nsh test`, no window, no
Objective-C object); **N** = needs the real macOS Now Playing center, run on the
cloud `native-cloud` runner (`workflow_dispatch`); **M** = manual on a real
machine by the owner.

> **Owner policy on native runs.** While the owner is using the Mac, this
> repository's verification forbids `nsh test --target …`, `nsh run`, `e2e` app
> launches and any GUI automation, and — for this feature specifically — any
> test that would write to `MPNowPlayingInfoCenter` or register a
> `MPRemoteCommandCenter` target, because that takes the user's media keys away
> from other apps and shows a fake song in their Control Center. Every **N** row
> therefore runs on the cloud runner. Nothing is claimed for them here and no
> screenshot is fabricated.

## 1. The system's media panel

| # | Step | Pass condition | How |
|---|---|---|---|
| 1.1 | Play a local video with the feature on | Control Center → Now Playing shows NativePlayer, the video's title, its duration and an advancing elapsed time | N (cloud) — the dictionary is `A`-tested: `the_dictionary_carries_title_type_duration_elapsed_and_rate` |
| 1.2 | Pause it | the widget shows paused, the elapsed time stops, the rate is `0.0` | A — `pausing_reports_rate_zero_and_a_paused_state`; N for the widget's look |
| 1.3 | Play/pause/rate change/seek | the dictionary and `playbackState` are pushed on each, not per frame | A — `one_hertz_ticks_advance_elapsed_while_unchanged_inputs_write_nothing`, `equal_states_are_not_told_twice_and_a_change_is` |
| 1.4 | Close every cell | the dictionary is released (`nil`), state `3`, every command disabled | A — `clearing_every_cell_releases_the_dictionary_and_disables_the_scrubber` |
| 1.5 | Turn the setting off | the timer stops, the dictionary is released, targets removed | A — `initial_setting_off_then_manual_enable_and_disable` (oracle), `the_toggle_goes_through_the_port_and_the_snapshot_follows_it` |
| 1.6 | Title: one video, no title | its file name (`uri_name`) | A — `title_resolution_all_four_rules` (oracle), `titles_follow_upstreams_four_rules` |
| 1.7 | Title: one video, a title | the title, whitespace included (Python truthiness) | A — `media_session::model::tests::a_cell_named_by_its_title_or_its_file_name` |
| 1.8 | Title: Single Mode | the big cell's name; falls through to the playlist's stem while the big cell is closed | A — `titles_follow_upstreams_four_rules`, oracle `title_resolution_all_four_rules` |
| 1.9 | Title: a saved playlist | its stem, by Python's rules (`.gpls` stripped, `..` and `a.` kept as Python keeps them) | A — `python_stem_matches_the_recorded_python_cases`, oracle `title_resolution_all_four_rules` |
| 1.10 | Title: no playlist | `Videos: 40`, `Videos: 1,234` (English grouping) | A — oracle `title_resolution_all_four_rules`, `thousands_grouping_matches_english_number_formatting` |
| 1.11 | 1,234 open videos | the title is not truncated by the bridge and the count is grouped | A — oracle `title_resolution_all_four_rules` (1,234 cells) |

## 2. The media keys

| # | Step | Pass condition | How |
|---|---|---|---|
| 2.1 | Press the play/pause key with the active policy | the active cell toggles once (`playback.playPause`) | A — `the_active_policy_maps_the_six_keys_to_the_active_cell_actions`, `media_keys_trigger_the_active_cells_action_and_refresh_afterwards` |
| 2.2 | Press Play while the active cell plays | **nothing happens** (a Play from the system is to play) | A — `play_while_playing_and_pause_while_paused_are_suppressed`, oracle `play_while_playing_and_pause_while_paused_suppressed` |
| 2.3 | Press Pause while paused | nothing happens | A — same |
| 2.4 | Play/Pause bound to the toggle action | suppressed for Play-while-playing and Pause-while-paused only | A — same |
| 2.5 | Play and Pause direct bindings | never suppressed (they are not the toggle's action) | A — same |
| 2.6 | The toggle key unbound | Pause's action while anything plays, Play's action while everything is paused | A — `action_fallback_prefers_the_toggle_then_pause_while_playing`, oracle `unbound_toggle_media_key_uses_pause_when_playing_play_when_paused` |
| 2.7 | An unknown key string | no action, no push | A — oracle `unknown_media_key_noop`, `run_media_key_direct_unmapped_action_none_noop` |
| 2.8 | Next/Previous | the cell's list/folder rotation (`playback.nextFile`/`previousFile`), or the user's override | A — `the_active_policy_maps_the_six_keys_to_the_active_cell_actions`, `a_user_override_rebinds_and_a_null_override_clears_a_key` |
| 2.9 | An action that cannot run now | its command is disabled | A — `unavailable_actions_are_not_enabled`, oracle `key_enablement_subset_unbound_unavailable_and_play_pause_fallback` |
| 2.10 | The `all` policy | Toggle left unbound → pause-all while playing, play-all while paused | A — `the_all_policy_leaves_toggle_unbound_and_uses_the_all_actions` |
| 2.11 | A media key while the window is away | the app's minimize pause is forgotten (`forgetMinimizePause`) | A — `a_media_key_while_away_forgets_the_minimize_pause`, oracle `window_away_forget_minimize_pause` |
| 2.12 | Hardware F7/F8/F9 on a real keyboard | one press, one action | N (cloud) — the lifecycle half is A: `twenty_open_and_close_cycles_then_one_pause_presses_once` |
| 2.13 | A headset's play/pause button | the same as Play/Pause | N (cloud) |

## 3. Control Center's scrubber (issue #22's extension)

| # | Step | Pass condition | How |
|---|---|---|---|
| 3.1 | Drag the scrubber to 12.345 s | the active cell seeks to 12 345 ms | A — `the_scrub_command_seeks_the_active_cell_in_milliseconds`, `a_scrub_command_answers_a_seek_effect_in_milliseconds` |
| 3.2 | Scrub past the end | clamped to the duration | A — `a_scrub_beyond_the_duration_is_clamped_and_a_bad_timestamp_is_refused` |
| 3.3 | Scrub to a negative time | clamped to `0` | A — `scrub_positions_round_clamp_and_reject_non_finite_values` |
| 3.4 | A NaN/infinite timestamp | `CommandFailed` (200), no seek | A — `a_non_finite_scrub_answers_command_failed` |
| 3.5 | The active cell cannot seek | the first seekable cell is scrubbed | A — `a_scrub_falls_back_to_the_first_seekable_cell`, `the_scrub_target_is_the_active_cell_else_the_first_seekable_one` |
| 3.6 | No cell can seek | `NoSuchContent` (100), and the command is disabled | A — `a_scrub_with_no_seekable_cell_answers_no_such_content`, `the_scrub_command_is_enabled_only_while_a_cell_can_seek` |
| 3.7 | Drag the scrubber on the real widget | the picture jumps and the elapsed time follows | N (cloud) |
| 3.8 | The parity profile | the scrub command is one of the eight disabled, and scrubbing answers `NoSuchContent` | A — `the_parity_profile_never_scrubs`, `parity_profile_disables_all_eight_unused_commands` |

## 4. Lifecycle and leaks (the acceptance criterion)

| # | Step | Pass condition | How |
|---|---|---|---|
| 4.1 | Open and close 20 cells, then press Pause once in Control Center | the target cell pauses **once** (no stacked handlers) | A at the core — `twenty_open_and_close_cycles_leave_exactly_six_targets_and_one_trigger`; at the bridge — `twenty_handles_are_independent_and_all_close`; at the controller — the `twenty create/dispose cycles then one pause press runs one effect` test; N repeats it on the real widget |
| 4.2 | Enable/disable the setting 20 times | one session is created per enable, no target accumulates | A — `an_unavailable_session_keeps_nothing_and_the_next_enable_retries`, `enabling_twice_and_disabling_twice_do_nothing_the_second_time` |
| 4.3 | Close a session twice | the second close removes nothing and is safe | A — `closing_a_session_twice_is_safe`, oracle `direct_partial_keys_paused_then_none_then_playing` |
| 4.4 | Quit with the session active | the dictionary is released and every target removed | A — `disabling_releases_the_dictionary_and_removes_every_target`, `dispose releases the handle exactly once and is idempotent`; the `Drop` teardown is compile-covered |
| 4.5 | The setting's value survives a restart | read back from `<dataDir>/media-session.json`, never `settings.json` | A — `the_toggle_is_persisted_in_its_own_file_and_read_back` |

## 5. Switching between apps

| # | Step | Pass condition | How |
|---|---|---|---|
| 5.1 | Safari starts a video while NativePlayer plays | the system hands the media keys to Safari (it became the Now Playing app); NativePlayer keeps playing silently | N (cloud) |
| 5.2 | Come back to NativePlayer and pause it | the widget shows NativePlayer again and the pause applies once | N (cloud) |
| 5.3 | The setting off | the keys go to whichever app the system plays; NativePlayer registers nothing | A — `a_session_is_not_created_when_the_setting_is_off`; N for the system's behavior |

## 6. The pure contract (replayed on every `cargo test`)

| # | What | Pass condition | How |
|---|---|---|---|
| 6.1 | The golden oracle's 13 scenarios / 72 steps | every step's events match **in order**, and its `sessionActive`, `timerActive`, `timerIntervalMs`, `enabledKeys`, `nowPlayingInfo`, `playbackState`, target count and unused-command count match | A — `every_scenario_step_matches_the_upstream_trace` |
| 6.2 | The two direct session cases / 7 operations | the same, including `STOPPED` with the dictionary set and a double `close()` | A — `every_direct_session_case_matches_the_upstream_trace` |
| 6.3 | The oracle's constants | the six keys, six command methods, eight unused commands and numeric values are the code's | A — `the_committed_constants_are_the_code_s_constants` |
| 6.4 | The fixture's integrity | SHA-256 `03a52ef2df2cbd5307cb337d9203d98f98a42d6fe50da697538ec4dfc33c471f` | A — `the_fixture_is_the_reviewed_golden_oracle` |
