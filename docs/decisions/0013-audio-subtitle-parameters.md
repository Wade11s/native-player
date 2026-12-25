# 0013 — Audio & subtitle parameters: the staged `PlayerSession` seam and the pure planner

- **Status:** accepted (issue #17 / P2.2)
- **Date:** 2026-05
- **Upstream baseline:** GridPlayer `0d395209d6a59a98c64019ab0fbe92d147602f83`
- **Supersedes:** nothing. Extends ADR `0005-session-engine-bridge.md` (one
  writer per session) without changing it.

## Context

The Parameters inspector's Audio and Subtitles tabs (SPEC §6.3, §7.8, §7.9,
§9.8) need a lot of libmpv surface the P1.1 engine did not expose: track
selection, volume and mute it did, but also `audio-delay`, `sub-delay`, the
`af` graph, a dozen `sub-*` style options, `sub-add`/`sub-remove`/`audio-add`,
`af-command` and `sub-reload`. The rules are unforgiving and were not to be
guessed: filter graph strings, the subtitle scale/position formulas, delay
units, the codepage `+` rule, sidecar matching, the selection fallbacks and the
sofalizer fallback all had to match upstream exactly, and all had to be provable
without a window, a video file or a sound on this Mac.

Two constraints shaped the design:

1. `PlayerSession` is the single writer of its mpv handle (ADR 0005). A raw
   `MpvHandle` call from a second place would race the closing check and could
   touch a destroyed core.
2. The audio/subtitle value must survive a save/reload in `.gpls`, whose
   `Video` model already stores every field (`src/playlist/model.rs`).

## Decision

### 1. A staged engine seam, additive only

`MpvBackend` gains **default-bodied** methods, so every existing implementation
and every exhaustive match keeps compiling untouched:

- `set_custom_property(name, value)` — one `mpv set`;
- `run_custom_command(args)` — one argv command;
- `custom_property_string(name)` — a property read where available;
- `track_list_json()` — the current `track-list` serialized for the panel.

`PlayerSession` gains `set_av_property`, `run_av_command`,
`av_track_list_json` and `av_property_string`, all routed through the existing
private `command(...)` helper: the command lock is taken, `is_closing` is
checked **inside** it, and the backend is never reached outside it. Four
methods, no new lock, no new lifecycle path.

`git diff --numstat` on `engine/{backend,real,session}.rs` and `lib.rs` has **0
deletions**: the change adds lines only. `BackendCall` gains no variant, so
`tests/session_engine.rs`'s exhaustive matches did not change.

**Why `set_av_property` returns `Ok(false)`.** `command`'s closure returns
whether TSX must be told; every existing command returns `true` because it
changes a field of `SessionSnapshot`. None of `audio-delay`, `sub-delay`, `af`
or `sub-*` is in that snapshot, so publishing would wake the pump for no
reader. `false` keeps the dirty channel honest. A track change publishes
through mpv's own `aid`/`sid` property events (`BackendEventKind::AudioTrack` /
`SubtitleTrack`), so the track methods do not publish optimistically either.

### 2. Typed methods vs. properties vs. commands

| Operation | Route | Why |
|---|---|---|
| `aid` / `sid` set or off | `PlayerSession::select_track` | The session's own track state must move with it |
| volume, `volume-max`, mute | `PlayerSession::set_volume_percent` / `set_volume_max` / `set_muted` | The session's cap/hold logic and the mpv observer both depend on these |
| `audio-delay`, `sub-delay` | `set_av_property` | Values in seconds, no session state |
| `af`, `audio-swresample-o`, `audio-channels` | `set_av_property` | One graph string, built by the planner |
| `sub-font`, `sub-font-size`, `sub-scale`, `sub-color`, `sub-bold`, `sub-outline-*`/`sub-border-*`, `sub-shadow-*`, `sub-border-style`, `sub-back-color`, `sub-margin-*`, `sub-pos`, `sub-codepage` | `set_av_property` | Style state only |
| `audio-add`, `sub-add`, `audio-remove`, `sub-remove`, `af-command`, `sub-reload` | `run_av_command` | Commands, not properties |

No code path issues `set aid`/`set sid` behind the engine's back.

### 3. One pure planner, one coalesced `af`

`src/avparams/session_params.rs` builds the exact command list:

- **Delay units.** The model holds integer milliseconds, clamped to
  `[-60000, 60000]` (audio) and `[-300000, 300000]` (subtitles)
  (`params/static.py:39-53`). mpv takes seconds
  (`widgets/video_frame_mpv.py:710,728`), so the planner sends
  `delay_ms / 1000` formatted as Python's `str(float)` — `50 → "0.05"`,
  `-300000 → "-300.0"`. ±50 ms audio is exactly `0.05` s; no factor of 1000
  can slip in because there is one conversion function and the oracle's 13
  delay cases pin it.
- **`af` coalescing.** One desired graph is built from the structured state.
  Ten identical updates emit **zero** commands (the graph equals `last_sent_af`)
  and one real band/EQ/night-mode/channel change emits **exactly one** `af` set
  (unit test). Where only the equalizer's bands/preamp moved and it was on on
  both sides, upstream sends `af-command`s instead of resetting the graph
  (`mpv_player/audio_effects.py:97-119`); the planner does the same.
- **Rate limit.** Slider bursts are held to ≤30 Hz (`COALESCE_INTERVAL_MS =
  33`) through an injected clock (`nowMs` + `flush`), never a wall-clock sleep;
  `onChangeEnd` flushes. Upstream avoids redundant chain sets the same way
  (`mpv_player/player.py:1456-1467`). The mounted tests drag the real slider
  thumbs (`app.drag` on `role:adjustable`, selected by label) and prove the
  release flush: while the thumb is held, a coalesced burst sends nothing, and
  the `ChangeEnd` on release sends the value the drag landed on.
- **Capability grey-out.** `Capabilities` answering *after* the first answer (a
  filter probe returning late) re-plans the chain and returns the commands with
  the note, so a room filter this libmpv lacks never lingers until the next
  mode change. Every answer also carries `unavailable`
  (`unavailable_effects`, `mpv_player/audio_effects.py:49-60`), which the Audio
  tab renders as a muted "Unavailable on this libmpv" line on the equalizer,
  levelling and night-mode rows; the planner already omits those filters, so
  the sound never breaks.
- **`sub-reload` only with a subtitle showing.** A codepage change sets
  `sub-codepage` always, and reloads the subtitle only where one is selected:
  mpv refuses `sub-reload` with nothing selected, and a refusal would be
  reported as the player rejecting the codepage that did apply. The controller
  answers `hasSelectedSubtitle` from the model plus the known track list.

### 4. Upstream rules, cited

- **Filter strings.** `_LEVELLING` `dynaudnorm=f=500:g=31:r=0.1:m=4` /
  `f=150:g=15:r=0.1:m=10` and `_NIGHT` `acompressor=threshold=-30dB:ratio=6:knee=6:attack=20:release=250:makeup=4`
  (`mpv_player/audio_effects.py:29-33`); preamp
  `@gp-preamp:lavfi=[volume=volume={preamp:.1f}dB]` and
  `@gp-eq:lavfi=[firequalizer=gain_entry='…':scale=loglog]`
  (`:63-85`); order equalizer → levelling → night (`:74-94`), each left out
  when `abilities` lacks a needed filter (`:42-60`).
- **Equalizer presets.** 18 VLC presets, preamp stored as VLC's minus 12 dB
  (`models/audio_effects.py` `EQ_PRESETS`), `with_preset` keeping the bands for
  `off`/`custom`, `with_setting` turning an unknown preset into `off`,
  `with_band`/`with_preamp` rounding to 0.1 dB with Python's half-to-even rule
  (reproduced through the formatter: `7.25 → 7.2`).
- **Channel modes.** `Rstereo`/`Left`/`Right`/`Mono` pans and the 0.5 mono mix
  (`mpv_player/player.py:221-234`), one-channel
  `rematrix_volume=1.41421356`, `audio-channels auto-safe` only for Unset with
  more than one channel (`:250-260`, dict at `:420-451`).
- **Headphones fallback.** Upstream uses `sofalizer` with VLC's HRTF file only
  when the file exists and the filter broke flag is clear (`:238-287`); absent,
  it plays the plain mix (`:420-441`). We probe the capability
  (`Capabilities::sofalizer` + `room_file`) and, when Headphones is chosen on a
  surround track without them, send the plain mix, set `headphones_degraded`
  and a human-readable note — the UI shows it; audio is never silenced and the
  graph never names `sofalizer` when it is unavailable.
- **Subtitle mapping.** `sub-font` (`sans-serif` for empty), `sub-font-size`
  constant 50, `sub-scale = max(size/100, 0.1) * view.height` `%.4f`,
  `sub-pos = max(bottom - margin/pixels_high*height, 0)*100` `%.2f`,
  `sub-margin-x = round(min((25*height + cut_off_each_side)/scale, max))`,
  `sub-margin-y = round(34/max(size/100, 0.1))`, outline sizes 0/1/2/3,
  shadow offset 2.5 or 0, `sub-border-style background-box` when boxed,
  `sub-back-color #00000000` otherwise, colours `#aarrggbb` (alpha first) —
  `mpv_player/subtitles.py:39-163`, opacities 128/255
  (`params/subtitle_style.py:32-35`). On a 0.37 libmpv the two outline options
  are renamed `sub-border-size`/`sub-border-color` and **moved to the end**
  (Python's `pop` + assignment), and `sub-border-style` is dropped — the 1,230
  oracle cases pin both the values and the order.
- **View formula.** `height = min(rect_h/source_h, 1)`,
  `bottom = min((y+rect_h)/source_h, 1)`,
  `cut_off_each_side = (1 - min(rect_w/source_w,1))/2 * 720 * frame_w/frame_h`,
  `pixels_high = max(full_height, frame_h)` (`subtitles.py:82-108`).
- **Codepages.** `subtitle_codepage` prefixes `+` for the three seven-bit
  ISO-2022 sets (`subtitles.py:14-16,78-79`); the 41-entry list is upstream's
  `params/subtitle_encodings.py`, in its order. Upstream's table names the
  Chinese universal set **GB18030**; the issue's "GBK/CP936" is the same
  family, and the panel offers upstream's exact value (a test asserts
  `GB18030`). A change on a loaded file sends `sub-codepage`, and `sub-reload`
  only where a subtitle is selected (with none mpv refuses it), mirroring
  upstream's "settle it when the input opens" (`mpv_player/player.py:965-967`).
- **Tracks.** `AudioDefault` → ask mpv nothing (`wanted_audio_track_id`,
  `vlc_player/static.py`); **this is why the planner has a `Leave` pick** and
  does not call `select_track(kind, None)`, which means *disable*. `Disabled`
  → off (unless the file has no picture, where upstream leaves the sound alone
  so mpv does not end it, `mpv_player/player.py:2064-2072`). `Preferred` /
  `Language` → the ordered preference list, first match (`track_language.py`),
  falling back to the container default for sound and to **off** for
  subtitles. `Track{id}` → that id if present, otherwise the preference.
  `External{file, track}` → the attached file's track by index (first if the
  file now holds fewer). A file the supplied track list does not hold yet
  resolves to `TrackPick::AttachExternal`: the planner attaches it
  (`audio-add`/`sub-add`, whose default `select` flag picks it) and plans no
  track id from the stale list, so a first add is **never** followed by
  `sid=no` or a container `aid`. The controller then re-plans against mpv's
  refreshed list (`replanSelections`) and sends only a pick that changed, so a
  periodic refresh never re-issues `select_track` for the track already
  playing. `Site` subtitles are off (streaming is out of scope).
  Ordering: applied on `preloaded` before playback resumes
  (`mpv_player/player.py:1932-1950`), which `initial_selection_plan` models as
  pure commands and `resolvePlan` turns into the attach-then-select command
  list `ParametersController.applySelectionPlan` runs.
- **Discovery.** Base-name prefix plus a separator, extension sets from
  `params/extensions.py:4-63,225-253`, caps 8 audio / 24 subtitle, VobSub
  `.sub` skipped where an `.idx` exists, case-folded name order
  (`utils/external_audio.py:60-115`, `external_subtitles.py:38-135`). A
  directory is never a sidecar. Subtitle language tags only from what the name
  adds and only when it names a language (`external_subtitles.py:105-135`).
- **Labels.** `Track N — Language — Title (codec, channels, rate)`, missing
  parts omitted, a title that only repeats the language not repeated
  (`player/managers/active_block.py:1722-1812`; the "Track N" prefix is this
  issue's wording, the rest is upstream's).
- **Persistence.** `AvParams::from_video` / `patch_video` map to the existing
  `Video` fields (`audio_selection`, `subtitle_selection`, `audio_delay_ms`,
  `subtitle_delay_ms`, `audio_channel_mode`, `audio_effects`, `external_audio`,
  `external_subtitles`, `is_external_*_autodiscover`, `audio_languages`,
  `subtitle_languages`, `subtitle_encoding`, the eleven flattened
  `subtitle_*` style fields, `volume`, `volume_max`, `is_muted`). `src/playlist/`
  was **not touched**: the oracle's 16 Pydantic selection dumps prove our serde
  output equals upstream's `exclude_none` file JSON, and a 42-combination
  save/reload test covers every `AudioSelection` × `SubtitleSelection`
  variant through `serialize_playlist`/`parse_playlist_text`.

### 5. Styled layer: `src/ui`, not `nsh-longbridge`

The issue's decision point ("if using `nsh-longbridge` … otherwise build
`src/ui/` form wrappers on `nsh/base` controls") is answered by the second
branch: `src/ui` already has `Button`, `Select`, `Switch`, `Slider`, `Field`,
`Dialog`, `Icon`, so the tabs are built on it. No `nsh add`, no new
dependency, no `nsh.json`/`Cargo.toml` change. `src/ui` has no `Tabs`
component and is owned by another branch, so the tab strip is a labeled row of
`src/ui` `Button`s (documented in `DESIGN.md`). Both tabs use semantic theme
tokens only; the colour values the user edits are data, not styling.

### 6. Scope, Copy and Paste

- **Scope** (`video_parameters_each.py`): "This cell" targets the controller's
  cell session, "All open cells" targets every open session id from the
  injected `targets.open()`. Each target has its own Rust handle, so a cell's
  own values are what its action starts from.
- **Copy/Paste** (`video_parameters_copy.py`'s `DEFAULT_COPY_GROUPS`, which is
  `COPY_GROUPS` minus `DEINTERLACE`, `VOLUME`, `DELAY`, `DEVICE`, `SPEED` and
  `SUBTITLE_DELAY`):
  - **audio** = upstream's `MODE` (`audio_channel_mode`) + `AUDIO_EFFECTS`. The
    volume, the delays and the device are out, as upstream leaves them out.
  - **subtitles** = `SUBTITLE_LOOK` (`size`, `margin`, `color`, `font`, `bold`)
    **and** `SUBTITLE_EFFECTS` (`outline`, `outline_color`, `shadow`,
    `shadow_color`, `background`, `background_color`) — together every field of
    `SubtitleStyle`, so one copied `style` carries both cards exactly as
    `SUBTITLE_GROUP_FIELDS` does. `SUBTITLE_DELAY` is out: a delay is one
    file's.

  Paste is disabled until one subset is copied, applies only the copied
  subsets, and sends the same commands to every target. Because the values are
  track-independent, a track id is never forced onto a cell that lacks it.
- **Cycle** (`cycleAudio` / `cycleSubtitles`): mpv's own `cycle audio` /
  `cycle sub` order — the file's tracks in `track-list` order (an attached
  external file included), then `no`, then round again. `Disabled` on a
  sound-only file resolves to `Leave` in the planner, so cycling to `no` there
  leaves the sound playing rather than ending the file (upstream's guard).
  `Default`/`Preferred` are not ids, so the first press lands on the first
  real track.

### 7. Bridge

`AudioSubParams` (nshm `player-core`) holds one handle per cell:
`create`, `destroy`, `state`, `action`, `configure`, `execute`, `catalog`,
`parseTracks`, `trackList`, `resolvePlan`, `subtitleOptions`, `audioChain`,
`discover`, `validateEffects`, `languageName`, `subtitleFileLabel`,
`delaySeconds`, `parsePreferences`. JSON in/out; a refused request answers
`{ok:false,error}` rather than throwing across the bridge, the convention
`PlaylistCodec`/`GridEngine` set. `execute` resolves the session from
`engine_handle().session(id)` and applies through `PlayerSession`; an unknown
id is `{ok:false,error:"unknown session"}`, never a panic.

`action` carries one UI change. Besides the field setters it has three that
keep track selection honest: `audioSelection` / `subtitleSelection` (plan a
choice against the track list the caller supplies), `replanSelections` (re-plan
both choices against a *refreshed* list, sending only a pick that changed) and
`externalAudio` / `externalSubtitle` (attach once, then plan). `configure`
answers `{ok, state, commands, unavailable, note?}` — the `commands` are the
re-planned chain when a **late** capability answer invalidates it, and
`ParametersController.configureSession` runs them through `execute` so the UI
self-heals without a second click. `catalog()` stays static (presets, bands,
bounds, encodings); the capability-dependent `unavailable` list travels with
the `configure` answer, because it is a property of the player, not of the
catalog.

### 8. Shell integration (snippet)

`src/runtime/` and `App.tsx` are out of this issue's ownership, so this is the
wiring the shell applies when it mounts the player:

```tsx
// shell module scope (not per-cell: the value must survive hot reload)
const parameters = createParametersController({
  bridge: rustParametersBridge(),
  targets: {
    primary: (cellId) => cellId === null ? null : sessionIdOf(cellId),
    open: () => PlayerEngine.snapshot().map((session) => session.id),
  },
  paramsForSession: (sessionId) => videoParamsOf(sessionId), // `.gpls` Video
  pickExternalAudio: () => Panel.pickVideos(),   // shell-owned panel
  pickExternalSubtitle: () => Panel.pickVideos(),// first subtitle picked
});

// once per session, when mpv first reports the file's tracks (the
// `file-loaded` / `preloaded` notification), before playback resumes:
//
// 1. tell the planner what the player and the picture can do;
// 2. apply the saved selection: re-attach its external files (the resolve
//    plans `audio-add`/`sub-add` for any the file does not have yet), then
//    select the wanted track. `applySelectionPlan` reads the session's own
//    `track-list` through the bridge and runs the plan through `execute`, so a
//    `.gpls` with `audio_selection {kind:"track",id:3}` reopens on track 3 and
//    its `external_subtitles` re-attach — the restore-on-reopen criterion has
//    an executing path, not just a pure plan.
//
// If the plan attached something, mpv reports the new track on the next
// `track-list` change: call `refreshTracks(sessionId)` then (it re-plans and
// selects the real id, idempotently). Neither step ever un-pauses, seeks or
// otherwise touches playback: a user's manual pause stands.
onFileTracksKnown(sessionId, trackJson) {
  parameters.configureSession(sessionId, { capabilities, view, limits, trackChannels });
  parameters.setTracks(
    sessionId,
    rustParametersBridge().parseTracks(trackJson),
    trackJson,
  );
  parameters.applySelectionPlan(sessionId);
}

// the filter probe answering later, and mpv reporting new tracks
onCapabilitiesProbed(sessionId, capabilities) {
  parameters.configureSession(sessionId, { capabilities });
}
onTrackListChanged(sessionId) {
  parameters.refreshTracks(sessionId);
}

// P1.7 intents: the menu item, the overlay's Parameters button and the
// audio/subtitle context menus all route here
const intents = {
  ...shellIntents,
  ...createParametersActionIntents({
    controller: parameters,
    pickExternalSubtitle: () => Panel.pickVideos(),
    sessionIdForCell: (cellId) => sessionIdOf(cellId),
  }),
};

// root render
<ActionRoot ... intents={intents}>
  {grid}
  <If when={parameters.view().isOpen}>
    <ParametersWindow controller={parameters} />
  </If>
</ActionRoot>
```

`openParameters(cellId)` opens on the **Audio** tab (upstream's overlay
Parameters entry point); `loadExternalSubtitle(cellId)` opens Subtitles, calls
the injected picker and adds the file to that cell. `tabForContext` maps an
audio/subtitle/view/general context to its tab for any other entry point.

`applySelectionPlan` is what makes "restores on reopen" real: it answers
`{ok, commands, error?}`, `{ok:false, error:"unknown session"}` for a session
that closed meanwhile, and runs nothing when the plan equals the one already
applied (a second `file-loaded` or a periodic refresh is idempotent). A
selection of `Default`/`Default` plans no command at all — `select_track(kind,
None)` means *disable*, so a default pick must never send one.

## Consequences

- The engine seam grows four methods; every existing engine test and the
  `BackendCall` matches stay untouched (0 deletions).
- The panel's correctness is proved by `cargo test` (1,230 + 138 + 11 + 10 +
  18 + 46 + 16 golden cases, plus focused unit tests for coalescing, the
  release flush, delay units, degraded headphones, attach-once/
  attach-before-select, labels, the `sub-reload` guard and the `.gpls` round
  trip) and by mounted pure-headless tests for every control, with a slider of
  each kind (level, equalizer band, subtitle size) dragged by its own thumb
  and the rest asserted at exact values and clamps.
- Python's `round()` half-to-even matters on ties; the planner uses the
  formatter and the oracle includes tie cases, so this is pinned rather than
  assumed.
- Upstream's `room_filter_broken` oracle case records the filter present (the
  generator's patch clears the "broke" event for a non-null path). The tests
  follow the recorded chain; the degraded path (no file / no filter) is
  covered by its own cases and unit test.
- **Deferred to the cloud native VM** (no fabricated images): light/dark
  screenshots of the two tabs, Retina 1×/2× `fit` vs `fill`/zoom subtitle
  consistency, a real multi-audio-track MKV switch, GBK/GB18030 mojibake
  rendering, and the actual non-modal window show/hide. See
  `docs/spike/p2.2-audio-sub-verification.md`.
