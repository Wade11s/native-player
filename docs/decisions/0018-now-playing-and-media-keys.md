# 0018 — Now Playing and media keys: a pure session core behind one host seam, with the macOS adapter quarantined

- **Status:** accepted (issue #22 / P2.7)
- **Date:** 2026-05
- **Upstream baseline:** GridPlayer `0d395209d6a59a98c64019ab0fbe92d147602f83`
  (`gridplayer/utils/media_session.py`, `gridplayer/utils/media_session_macos.py`,
  `gridplayer/player/managers/media_session.py`,
  `gridplayer/player/managers/single_mode.py`, `gridplayer/settings.py:104`)
- **Supersedes:** nothing. Extends ADR `0005-session-engine-bridge.md` (the player
  is written from the engine thread only) and keeps ADR `0012-settings-overrides-and-persistence.md`
  untouched (`settings.json` gains no key).

## Context

macOS never delivers a media key to the app that has focus. F7/F8/F9, the
headset's buttons and Control Center's transport go to whichever app the system
has as **Now Playing**, and an app becomes that by setting
`MPNowPlayingInfoCenter.defaultCenter.nowPlayingInfo`, a
`MPNowPlayingInfoCenter.playbackState`, and registering handlers on
`MPRemoteCommandCenter.sharedCommandCenter`. Upstream GridPlayer does exactly
this (`NowPlayingSession`, `MediaSessionManager`), and SPEC §10.8 and §5.3 ask
NativePlayer to do the same while keeping the playback state owned by Rust.

Three forces shaped this design:

1. **The rules are upstream's and must not be re-derived.** Which cell the keys
   act on, the three-level key fallback, the "Play while playing is already
   done" suppression, the `video_shown_alone` title rules and the exact
   command-enablement order are all observable behavior. A reviewed golden
   oracle of 13 scenarios / 72 steps plus two direct session cases / 7
   operations was generated from the upstream source
   (`/tmp/np-nowplaying-oracle`, SHA-256
   `03a52ef2df2cbd5307cb337d9203d98f98a42d6fe50da697538ec4dfc33c471f`) and is
   replayed event for event.

2. **On the owner's Mac, tests must never touch the real Now Playing center.**
   Calling `setNowPlayingInfo:`/`setPlaybackState:` or registering a
   `MPRemoteCommandCenter` target from a test would take the user's F8 away from
   Spotify/Music/Safari and put a fake song in their Control Center. The local
   policy is headless-only (no `nsh test --target`, no `nsh run`, no GUI
   automation), and native verification is deferred to the cloud
   `native-cloud` `workflow_dispatch` runner.

3. **Issue #22 asks for more than upstream's macOS session.** Upstream writes a
   two-key dictionary (`title`, `mediaType`) and disables
   `changePlaybackPositionCommand` among eight unused commands. The issue's
   acceptance criteria need a duration, an elapsed time, a rate (macOS
   interpolates with it), and Control Center's position scrubber.

## Decision

### 1. A pure core, and one host seam that carries both sides

`ext/player-core/src/media_session/` is a sibling of `platform/`, not a module
inside it. It must build and be tested on any host, nothing else needs it, and
`platform/mod.rs` and `platform/macos/mod.rs` stay untouched (no shared-file
churn with other in-flight work). `lib.rs` gains one `pub mod` line and one
`registry.module::<media_session::MediaSession>()` line, additively.

The core is upstream's two objects, line for line:

- `NowPlayingSession` (`core.rs`) — the system side of one session: turn the
  unused commands off, register one target per media command, `update(None)` at
  the end of construction, `update(state)` for a change, `close()` = release +
  remove the targets it added (and empty the set, so a second `close()` is a
  no-op — the oracle's double-close case).
- `MediaSessionCore` — upstream's `MediaSessionManager`: `init`/`set_enabled`,
  `cleanup`, `refresh` (tell the system only of a change), `run_media_key`,
  `raise_window`, `_action_for`, `_is_done_already`, `_media_state`, `_title`.

**One sink, not two.** `MediaSessionHost` (in `ports.rs`) carries *both* the
system calls (`disable_unused_command`, `add_command_target`,
`remove_command_target`, `set_command_enabled`, `set_now_playing_info`,
`set_playback_state`, timer start/stop, `session_delete_later`) and the player
calls (`trigger_action`, `forget_minimize_pause`, `activate_window`,
`seek_absolute`). Splitting them would let a caller reorder the trace, and the
trace *is* the behavior: upstream's `run_media_key` triggers the action, forgets
the minimize pause if the window is away, then refreshes — and the refresh is
what writes the dictionary. With one host the order is preserved by
construction, and the oracle replay compares one ordered event list.

Calling order inside `update` is upstream's exactly: the six commands in
`NowPlayingSession.__init__`'s dict order (`togglePlayPause`, `play`, `pause`,
`stop`, `nextTrack`, `previousTrack`), then — production profile only — the
scrub command, then `info`, then `playbackState`.

The player context is a trait (`MediaSessionContext`) rather than a struct so a
fake player can share its "anything is playing" flag with the host: a triggered
action changes playback *inside* `run_media_key`, before the refresh reads the
context again, exactly as upstream's synchronous mpv pause does. `ContextData`
is the owned implementation the bridge uses; `testing::SharedContext` is the
test one.

### 2. Two deliberate profiles, one core

`MediaSessionConfig { position_scrubbing_enabled, include_progress_metadata }`:

| | parity profile | production profile (default) |
|---|---|---|
| unused commands disabled at construction | all 8, `changePlaybackPositionCommand` included | the other 7 |
| dictionary | `{title, mediaType: 2}` | `{title, mediaType: 2, durationSeconds?, elapsedSeconds?, playbackRate}` |
| scrub command | never enabled, never handled | enabled while a cell can seek, handled by seeking it |
| used by | the oracle replay (`MediaSessionConfig::upstream_parity`) | the app (`MediaSessionConfig::native_player`) |

In the parity profile the production additions simply never fire, so replaying
the oracle produces upstream's trace byte for byte — that is the test
(`tests/media_session_oracle.rs`), and it is why the deviation is a profile and
not an "if".

### 3. The dictionary, as the SDK documents it

Keys are the framework's `NSString * const` symbols, read through
`#[link(name = "MediaPlayer", kind = "framework")]` extern statics — never
hardcoded strings. Verified in `MediaPlayer.framework/Headers` (macOS 15 SDK)
and in `MediaPlayer.tbd` (all five exported):

| Dictionary key | Symbol | Value |
|---|---|---|
| `MPMediaItemPropertyTitle` | `MPMediaItemPropertyTitle` | `NSString` (upstream `_title`) |
| `MPNowPlayingInfoPropertyMediaType` | `MPNowPlayingInfoPropertyMediaType` | `NSNumber` of `MPNowPlayingInfoMediaType`; `...Video = 2` |
| `MPMediaItemPropertyPlaybackDuration` | `MPMediaItemPropertyPlaybackDuration` | `NSNumber` double seconds, only when `duration_ms > 0` |
| `MPNowPlayingInfoPropertyElapsedPlaybackTime` | `MPNowPlayingInfoPropertyElapsedPlaybackTime` | `NSNumber` double seconds (`position_ms / 1000`, clamped to the duration) |
| `MPNowPlayingInfoPropertyPlaybackRate` | `MPNowPlayingInfoPropertyPlaybackRate` | `NSNumber` double: `0.0` paused/stopped, the cell's rate playing (a non-finite/non-positive rate reports `1.0` so macOS never extrapolates wrongly) |

There is **no** `MPNowPlayingInfoPropertyPlaybackDuration` symbol in the SDK —
the Now Playing duration key is `MPMediaItemPropertyPlaybackDuration` (checked
in the headers and the `.tbd`). `MPNowPlayingInfoPropertyDefaultPlaybackRate` is
deliberately **omitted**: the widget only needs `playbackRate` to interpolate,
and omitting it keeps the dictionary's key set exactly the five above (asserted
in the pure mapper tests).

`playbackState` is set with `setPlaybackState:` (the property's setter, macOS
10.12.2+) to `MPNowPlayingPlaybackState`'s values, which match upstream's
constants: `Unknown = 0`, `Playing = 1`, `Paused = 2`, `Stopped = 3`. Release
(`update(None)`) writes `setNowPlayingInfo:nil` and state `3`, as upstream does.

### 4. The scrub command (issue #22's extension)

`MPRemoteCommandCenter`'s `changePlaybackPositionCommand` is enabled whenever a
session is active, a state is shown, and a cell can be scrubbed. The handler
block reads `MPChangePlaybackPositionCommandEvent.positionTime`
(`@property (readonly) NSTimeInterval`, seconds — `MPRemoteCommandEvent.h`),
forwards the event, and the core:

1. refuses a non-finite (NaN/±Inf) timestamp with
   `MPRemoteCommandHandlerStatusCommandFailed = 200`;
2. refuses with `NoSuchContent = 100` when no cell can be scrubbed (or the
   profile has scrubbing off);
3. otherwise seeks and answers `Success = 0`. The conversion is
   `(positionTime * 1000).round()`, negative clamped to `0`, and clamped to the
   cell's duration when it is known — tested for `1234.56 s → 1234560 ms`,
   sub-millisecond rounding, negatives, NaN/±Inf and over-duration.

**Target cell**: the active cell while it is loaded *and* seekable, else the
first cell in `video_blocks` order that is. The dictionary's progress comes from
a slightly wider rule — the active cell while *loaded*, else the first loaded
cell — because a loaded cell can have a duration without being seekable, and
showing its progress is still useful. Both rules are unit-tested.

The button's state follows the same principle as the media keys: a disabled
command without a target would show a dead scrubber, so it is enabled exactly
when it can act.

### 5. Change-only writes at 1 Hz, not per frame

`REFRESH_MS = 1000` (upstream). `refresh` compares the new state *and*, in the
production profile, the dictionary it would write and the scrub flag against
what was last sent; equal inputs write nothing. The consequences are tested:

- an immediate repeated `refresh` with unchanged inputs writes **zero** events —
  a paused video is silent on the 1 Hz pump;
- advancing `position_ms` by 1000 writes **one** dictionary with the new
  elapsed time — a playing video advances its progress once per second.

The comparison uses full struct equality (status, title, key set, duration,
position, rate, scrub flag) rather than a quantization bucket: exact equality is
simpler, has no drift, and still dedupes immediate repeats.

The 1 Hz timer lives in the **shell**, not in Rust: `snapshot().timerActive`
gates the shell's interval, so no background thread or timer is owned per
handle here (a leaked timer per open/close would be a worse bug than the leaked
handler this issue already guards against).

### 6. The macOS adapter: quarantined, non-blocking, and only reached in production

`media_session/macos.rs` (macOS only) is the only code that touches the system
centers. It is reached **only** through
`MediaSession::create_native(configJson)`, the explicit production constructor.

- **Why the quarantine is absolute.** Creating
  `MPNowPlayingInfoCenter.defaultCenter`'s info and
  `MPRemoteCommandCenter.sharedCommandCenter` and writing to them is
  user-visible and machine-wide. Every automated test therefore uses
  `testing::RecordingHost` (Rust) or `MediaSession::create`'s in-memory host
  (the bridge), and the adapter is covered by `nsh check`, `cargo test --no-run`
  (it compiles and links against MediaPlayer) and the cloud `native-cloud` run.
  No test file constructs it; no `#[ignore]` hides a real-system test.
- **The block does nothing but send.** `addTargetWithHandler:` receives an
  `RcBlock::new(move |event: *mut AnyObject| -> isize { … })`
  (`MPRemoteCommandHandlerStatus (^)(MPRemoteCommandEvent *)`, an `NSInteger`).
  Inside it: for the scrub command only, `msg_send![event, positionTime]` (a
  readonly double property getter), then `mpsc::Sender::send(IncomingRemoteEvent)`.
  An unbounded channel's `send` never blocks and takes no lock: no mpv call, no
  engine lock, no engine handle is touched from an Objective-C callback. The
  block always answers `0`; the real status decision happens when the engine
  drains the event — upstream's block does the same.
- **Tokens are retained and removed exactly once.** The returned target tokens
  are held in a map keyed by command, passed to `removeTarget:` on `close()`,
  and the adapter's `Drop` tears down whatever remains. Twenty open/close cycles
  therefore leave six targets, not one hundred and twenty (tested at the core
  and the bridge; the native path shares the same lifecycle).
- **Threading.** The centers are not AppKit view objects and Apple documents no
  main-thread requirement for them, unlike `NSView`/`NSWindow`; the adapter is
  called from the engine thread the nshm functions run on. Handler blocks are
  invoked by the system (usually on the main thread) and only send. `Retained`
  objects and blocks are not `Send`, so the adapter carries a documented
  `unsafe impl Send` justified by the single mutex that serializes every access
  plus Objective-C's atomic retain/release — the same kind of narrow,
  documented wrapper the settings store uses for its handles.
- **Teardown** is idempotent: remove every target, `setNowPlayingInfo:nil`,
  `setPlaybackState:3`.

### 7. The `MediaSession` nshm: a safe constructor and an explicit native one

`media_session/bridge.rs` exports `MediaSession`:

| method | answers |
|---|---|
| `create(configJson)` | a handle on the **in-memory** host (tests, previews) |
| `createNative(configJson)` | macOS only; the real centers, or a refusal envelope |
| `setContext(handle, json)` | the snapshot (stores the facts, pushes nothing) |
| `refresh(handle)` | snapshot + the queued player effects |
| `setEnabled(handle, bool)` | snapshot + effects, and persists the toggle |
| `handleCommand(handle, command, positionTime?)` | snapshot + effects + `MPRemoteCommandHandlerStatus` |
| `poll(handle)` | snapshot + effects + the statuses of the drained native events |
| `raiseWindow(handle)`, `snapshot(handle)`, `count()`, `destroy(handle)` | as named |

`handleCommand` accepts either a MediaPlayer method name (`"pauseCommand"`) or
one of the six media keys, because the shell and the tests speak both.

**Persistence.** The toggle is stored in this feature's own
`<dataDir>/media-session.json` (`{"mediaKeysBackground": bool}`) through
`settings::store::write_text_atomically`, defaulting to upstream's
`player/media_keys_background = true`
(`gridplayer/settings.py:104`). It is deliberately **not** a `settings.json`
key: the settings schema, its validation and its snapshot are issue #15's, and
adding a schema key to land a toggle would couple two features' storage for no
benefit. `dataDir` is optional, so tests and previews keep it in memory.

### 8. Which cell the keys act on, and the default action map

Upstream's default keymap binds `Toggle Media Play/Pause` to
`Play / Pause [ALL]` (every playing cell). Issue #22's goal is the **active
video cell** ("pauses/plays the intended cell"), so NativePlayer's default
policy is `active`, and the upstream intent stays available as `all`:

| media key | `active` (default) | `all` |
|---|---|---|
| `Toggle Media Play/Pause` | `playback.playPause` | *unbound* → upstream fallback: `playback.pauseAll` while playing, `playback.playAll` while paused |
| `Media Play` | `playback.play` | `playback.playAll` |
| `Media Pause` | `playback.pause` | `playback.pauseAll` |
| `Media Stop` | `playback.stop` | `playback.stop` (the manifest has no stop-all; documented, not invented) |
| `Media Next` | `playback.nextFile` | `playback.nextFile` |
| `Media Previous` | `playback.previousFile` | `playback.previousFile` |

Upstream's `_action_for` and `_is_done_already` run on top of that map
unchanged: a directly bound key wins; Play/Pause fall back to the toggle's
action; an unbound toggle falls back to Pause while anything plays and Play
while everything is paused; and Play-while-playing / Pause-while-paused of the
toggle's action is suppressed. The user's overrides (`mediaKeyOverrides`, an
action id or `null`) replace or clear entries, and a context may carry
`mediaKeyMap` to replace the whole resolution — which is exactly how the oracle
replay feeds upstream's keymap in.

`Media Next`/`Media Previous` map to the **file list/folder rotation**
(`Play Next File`/`Play Previous File`) because that is the issue's acceptance
criterion ("move cell's list/folder rotation when available"); upstream's
macOS default keymap used `Next Video`/`Previous Video`, which GPL-replays as
`Media Next` → whatever the user bound. Either action id can be restored with an
override.

### 9. Titles, verbatim

`_title`'s four rules are ported exactly: `video_shown_alone` (Single Mode's
big cell **only while it is still open**, else the only open cell) →
`video_name` (title if non-empty — whitespace is truthy, as in Python — else
`uri_name`); else the saved playlist's **Python** `Path.stem`; else
`"Videos: {count:,}"` in English. Python's `stem` is ported rather than
delegating to `Path::file_stem`, because they differ: `..` keeps `..`,
`.gpls` keeps `.gpls`, `a.` becomes `a` (all unit-tested against values recorded
from CPython 3.15).

### 10. Shell wiring (`App.tsx` and Settings) — what the shell adds

```tsx
// App.tsx, at app scope (once):
import { createRustMediaSessionPort, createMediaSessionController, MediaSessionToggle } from "./src/features/mediaSession";

const media = createMediaSessionController({
  port: createRustMediaSessionPort(),
  native: true,                                  // the real centers; createNative refuses safely
  config: { dataDir: settingsDataDir, targetPolicy: "active" },
  applyEffect: (effect) => {
    switch (effect.kind) {
      case "triggerAction": dispatchAction(effect.actionId, actionContext); break;
      case "seekAbsolute": engineCommands.seekAbsolute(effect.cellId, effect.positionMs); break;
      case "forgetMinimizePause": PlayerEngine.forgetMinimizePause(); break;
      case "activateWindow": windowCommands.activate(); break;
    }
  },
});

// On every roster/active-cell/keymap change: report, don't push.
media.setContext({
  cells: roster().map((cell) => ({
    id: cell.id, title: cell.title, uriName: cell.uriName,
    durationMs: cell.durationMs, positionMs: cell.positionMs, rate: cell.rate,
    isPaused: cell.isPaused, isLoaded: cell.isLoaded, isSeekable: cell.isSeekable,
  })),
  activeCellId: activeCellId(), anyUnpaused: roster().some((cell) => !cell.isPaused),
  isSingleMode: singleMode(), bigCellId: bigCellId(),
  isWindowAway: windowAway(), savedPlaylistPath: savedPlaylistPath(),
  unavailableActions: unavailableActionIds(),
});

// On a play/pause/seek/title change, and once a second while active:
const pump = setInterval(() => { media.refresh(); media.tick(); }, media.refreshIntervalMs);

// Settings → Playback: the row (the dialog's section list is unchanged by this ADR).
<MediaSessionToggle enabled={media.isEnabled()} onChange={({ checked }) => media.setEnabled(checked)} />

// On unmount and Application.on("quit", …): never in a test.
clearInterval(pump); media.dispose();   // Application.on quit handlers must stay under 200 ms
```

`setContext` is cheap (one JSON call, no system write); `refresh` is what the
system sees; `tick` drains native key events and returns the effects. Reading
`media.snapshot()`'s `timerActive` is what should gate the interval.

### 11. Testing strategy, and what is cloud-deferred

Local, headless, on this Mac:

- `cargo test` — 55 unit tests in the module, 4 oracle tests replaying the 13
  scenarios / 72 steps and both direct cases / 7 ops, 13 production-profile
  integration tests (rich dictionary, scrub conversion/statuses/targets,
  1 Hz dedupe, both target policies, overrides, 20 open/close cycles then one
  pause → one action), and the bridge tests (safe host, persistence, refusals,
  20 handles).
- `nsh check` (zero warnings), `nsh test` (headless), `./scripts/ci-verify.sh`.

**Deferred to the cloud `native-cloud` `workflow_dispatch` runner, never run
locally and never fabricated:** Control Center's Now Playing widget screenshots
(playing and paused), physical F7/F8/F9 presses, the Control Center scrubber
drag, Safari playing/stopping handoff, and the `SPMediaKeyTap`-free behavior of
real media keys. The issue's "screenshots of Control Center" acceptance item is
superseded locally by the owner's headless-only policy and tracked in
`docs/spike/p2.7-now-playing-verification.md`.

## Consequences

- The behavior that matters (which cell a key acts on, the enablement, the
  dictionary, the titles, the fallbacks) is provable on `cargo test` with no
  Objective-C object; the Objective-C part is small, header-verified, and
  compiled by CI.
- The app can ship with the feature off (`mediaKeysBackground: false`): no
  session is created, no dictionary is written, no media key is taken.
- The native path can refuse (framework unavailable) and the shell keeps
  running with a Toast from `notice`.
- `Cargo.toml`/`Cargo.lock` are unchanged: `objc2`, `objc2-foundation` and
  `block2` were already macOS dependencies for the panels, so one Objective-C
  runtime is shared (verified with `cargo tree --locked -i block2`).
- Adding the Settings row and the `App.tsx` wiring is the shell's follow-up; it
  is documented above and needs no change to this module.
- The macOS `playbackState`/`nowPlayingInfo` writes start only after
  `createNative` succeeds on a real app run, which is the cloud VM's check.
