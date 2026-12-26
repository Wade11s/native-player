# Upstream Now Playing & Media Keys Golden Oracle (Issue #22)

- Upstream repository: `vzhd1701/gridplayer`, commit `0d395209d6a59a98c64019ab0fbe92d147602f83`.
- SHA-256 of `oracle.json`: `03a52ef2df2cbd5307cb337d9203d98f98a42d6fe50da697538ec4dfc33c471f` (154,672 bytes).
- Reproducible generator: `generate.py` in this directory (pure Python stdlib — zero PyQt, zero Objective-C/objc runtime calls, runs anywhere offline). Run twice verified byte-identical.

## How it was produced
`generate.py` AST-extracts and executes **verbatim upstream bodies** (never hand-transcribed logic):
- `gridplayer/utils/media_session.py`: `KEY_PLAY_PAUSE`, `KEY_PLAY`, `KEY_PAUSE`, `KEY_STOP`, `KEY_NEXT`, `KEY_PREVIOUS`, `MEDIA_KEYS`, `PlaybackStatus`, frozen dataclass `MediaState`.
- `gridplayer/utils/media_session_macos.py`: constants `_MEDIA_TYPE_VIDEO` (2), `_STATE_PLAYING` (1), `_STATE_PAUSED` (2), `_STATE_STOPPED` (3), `_HANDLED` (0), `_UNUSED_COMMANDS` (8 names), `_STATUS`, and class `NowPlayingSession` (`__init__`, `update`, `close`, `_handler`) run verbatim against fake `QObject`, per-instance `pyqtSignal` descriptor, fake `_media_player` (fake `MPRemoteCommandCenter` with `sharedCommandCenter()` and fake `MPNowPlayingInfoCenter` with `defaultCenter()`), fake `MPRemoteCommand` objects recording `setEnabled_`, `addTargetWithHandler_` (returns unique token), `removeTarget_` (verifies token existed!).
- `gridplayer/player/managers/media_session.py`: `REFRESH_MS` (1000) and `MediaSessionManager` methods (`__init__`, `init`, `set_enabled`, `cleanup`, `refresh`, `run_media_key`, `raise_window`, `_action_for`, `_is_done_already`, `_media_state`, `_title`) run verbatim against fake `ManagerBase`, fake `QTimer` (recording `start`/`stop`/`interval` and manual `.fire()`), fake `Settings().get("player/media_keys_background")`, and injectable `make_media_session`.
- `gridplayer/player/managers/single_mode.py`: `video_shown_alone` and `video_name` executed verbatim.

## Counts
- `scenarios`: **13** scenarios, **72** steps total. Each step records `events` (only the side effects emitted during that step) and `stateAfter` (sessionActive, timerActive, timerIntervalMs, enabledKeys sorted, nowPlayingInfo `null` or `{"title":..., "mediaType":2}`, playbackState `1|2|3`, scenarioSessionsActiveTargets, unusedCommandsEnabled which is asserted `0` on every step), plus `expectedMediaState` (`{"status","title","keys"}` or `null`).
- `direct_session_cases`: **2** cases, **7** ops total — direct `NowPlayingSession.update` / `close` traces including `STOPPED` (`playbackState=3` with info dict still set!) and double-`close()` idempotency.
- `commandMethodToMediaKey`: maps the 6 macOS `MPRemoteCommand` method names (`togglePlayPauseCommand`, `playCommand`, `pauseCommand`, `stopCommand`, `nextTrackCommand`, `previousTrackCommand`) to keymap media key strings.
- `constants`: exact upstream key strings, states, media type, `_HANDLED`, `_STATUS`, `_UNUSED_COMMANDS` (8 command property names that must be disabled and never targeted), `REFRESH_MS` (1000).

## Step `op` vocabulary (for readers)
- `init`, `set_enabled`, `refresh`, `timer_fire` (invokes fake timer timeout -> `refresh`), `set_ctx` (mutates fake player context WITHOUT calling `refresh()` — upstream only tells the system on refresh/signals/timer! Observe stale `nowPlayingInfo`/`playbackState` after `set_ctx` steps before `refresh`), `media_key` (invokes the **actual target handler closure** registered on that command's fake `MPRemoteCommand` and asserts command `enabled` is true and return value is `_HANDLED` (`0`)), `run_media_key_direct` (direct method call to cover `action_id is None` early-return unit branch), `raise_window`, `action_for_key` (pure lookup probe, records `actionForKeyResult` and zero events).

## Modeling notes
- `count_txt(n)` is modeled as English integer grouping `f"{n:,}"` (`QLocale().toString(count)` in English locale — matches upstream docstring `"40,000 in English"`); `translate` is source-string identity (`"Videos: {}"`), identical convention to the existing `np-actions-oracle`.
- `MPMediaItemPropertyTitle` / `MPNowPlayingInfoPropertyMediaType` dictionary keys are recorded under normalized canonical field names `title` and `mediaType` (real Swift/Rust code uses the system extern string constants). Note `update(state)` puts **only** these two keys into `NowPlayingInfo` upstream (no elapsed time/duration/rate keys upstream on macOS — see verbatim `media_session_macos.py` `update`).

## Commit target
Copy `oracle.json` byte-identical to `ext/player-core/tests/fixtures/media_session/now_playing_oracle.json` (or `src/features/mediaSession/...` test fixture path — keep the file unmodified and assert sha256 `03a52ef2df2cbd5307cb337d9203d98f98a42d6fe50da697538ec4dfc33c471f` in tests). Commit this README alongside as `now_playing_oracle.README.md` (or keep README content in the test comment / verification doc without overwriting any existing README in that directory).
