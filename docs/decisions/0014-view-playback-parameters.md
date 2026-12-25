# ADR 0014 — View & Playback parameters (P2.3, issue #18)

**Status:** accepted (P2.3). **Supersedes nothing.** Builds on ADR `0013`
(Audio & Subtitles parameters, #17) and ADR `0004` (picture geometry, #11).

## Context

Issue #18 completes the Parameters inspector: the View tab (fitting, shape,
crop, turn, zoom, position, picture adjustments/effects, deinterlacing) and the
Playback tab (speed, start state, end action, loop, list/folder rules, seek
precision). The Audio & Subtitles half (#17) is frozen at
`1dd0526b1ee3e56243325ced2ea59fb1f872170f`; this branch is stacked on it.

Two architectural facts constrain the design:

1. **Placement is ours, not libmpv's.** The renderer draws each cell from the
   `gpuView` quad using #11's `calc_view_placement`/`calc_render_size` geometry
   (ADR `0004`, ADR `0006`). Crop, anchor, shift, scale, shape and mode are
   inputs to that geometry. Sending them to mpv as options would double-place
   the picture (upstream's VLC path sends geometry to VLC; its mpv path does
   not use `video-aspect-override` for placement either).
2. **The picture is drawn by libmpv's software renderer.** `video/…` frames
   arrive as CPU buffers and are uploaded into wgpu textures (ADR `0006`), so
   `brightness`/`contrast`/… are not GPU properties here: upstream's software
   path is the applicable one (`mpv_player/player.py:692-728, 1520-1536,
   1719-1722`), i.e. the `vf` `lavfi` chain. The GPU shader path
   (`_effects_shader_file`, `change-list glsl-shaders`) needs a shader file and
   a GPU renderer; it is ported and oracle-tested for a future path but never
   sent by the panel today.

## Decision

### 1. A new pure Rust module behind one nshm (`ext/player-core/src/view_playback/`)

| file | ported from (upstream `0d39520`) |
|---|---|
| `picture.rs` | `models/video_picture.py` computed properties; `mpv_player/picture.py` `properties`, `_eq`, `_lutyuv`, `_sepia_lutyuv`, `_posterize_lutrgb`, `lavfi_filter`, `unavailable_fields`, `shader`, `plain_number` |
| `deinterlace.rs` | `mpv_player/deinterlace.py`: `_MODE_FILTERS`, `unavailable_modes`, `deinterlace_options`, `makes_field_pictures` |
| `view.rs` | `dialogs/video_parameters_view.py`: `FLIP_ACROSS`, `FLIP_UP_DOWN`, `TRANSFORM_PARTS`, `_TRANSFORMS`, `transform_of`, `turned`, `flipped_parts`, `flipped`, `VIEW_MODES` |
| `crop.rs` | dialog glue over #11's `geometry::shape::calc_ratio_crop` (itself a port of `utils/aspect_calc.py:calc_ratio_crop`) |
| `playback.rs` | `utils/step_sizes.py` (`zoom_stepped`, `_clamped`, `seek_step_ms`, `seek_step_txt`), `utils/time_txt.py` (`parse_time_txt`, `timestamp_txt`), `dialogs/video_parameters_playback.py` (`go_to_of`, `loop_time_txt`) |
| `copy_groups.rs` | `dialogs/video_parameters_copy.py:52-84` + `player/managers/video_parameters.py:220-268` |
| `state.rs` | the `.gpls` `Video` field names and the `Video::normalize` crop rule |
| `session.rs` | the applier over `PlayerSession`'s typed methods (the #17 pattern) |
| `bridge.rs` | `ViewPlaybackParams`: `create/state/action/configure/execute/catalog/copyState/pasteState` plus pure helpers |

`lib.rs` gains exactly two additive lines (`pub mod view_playback;` and
`registry.module::<view_playback::ViewPlaybackParams>();`), 0 deletions.

### 2. Units and field names (verified upstream, not guessed)

- **`crop` is frame pixels per side**, `VideoCrop(Left, Top, Right, Bottom)`
  (`params/static.py:280-284`; `geometry::shape::calc_crop_region` clamps by
  pixels). The tab's labels say `(px)`; the Crop Ratio dialog's preview says
  "video pixels". Never a percentage.
- **`shift` is whole frame pixels** from the anchor's place (`VideoShift`,
  `static.py:299-301`; geometry ADR `0004`).
- **`scale` is a multiplier of the fit**, `1.0`–`10.0` (`MIN_SCALE`,
  `MAX_SCALE`, `static.py`; `utils/step_sizes.py` clamps to hundredths).
- **`loop_start`/`loop_end` are milliseconds** (`models/video.py:193-194`);
  `None` means the video's own end. A range that would end before it starts is
  ignored (upstream `player/managers/video_parameters_playback.py:160-190`,
  `set_loop`), and so is `start == end`.
- **`is_start_random`** is the `.gpls` field (`models/video.py`; the legacy
  `random_loop` spelling is migrated by the codec, not this panel).
- **Seek precision is global, not per-video**: `settings.py:99`
  `"player/mpv_seek_precision"`. `models/video.py` has **no** `seek_precision`
  field, so the tab edits an injected setting rather than a `Video` field.
- **The stream card is out of scope**: `auto_reload_timer_min` is not shown
  (issue #18's scope). It stays a real `Video` field and a save/reload keeps it
  (`view_playback_planner.rs::the_view_and_playback_fields_round_trip_through_a_gpls_file`).
- **`playback_state` is written only when `playlist/save_state` allows it**
  (`playlist/model.rs` `SaveFlag::State`, upstream's own rule); the round-trip
  test turns it on, and the shell owns the setting (#15).

### 3. What goes to mpv, what goes to the renderer

- **mpv** gets exactly what upstream's software path sends:
  - one `vf` chain, in upstream's order (`player.py:1719-1722`):
    deinterlacing's entry, then the picture's `lavfi` adjust/effects, then the
    turn, then the flip — built with #11's `geometry::filters::FilterChain`, the
    same order and the same `_TURN_FILTERS`/`_FLIP_FILTERS` tables;
  - the `deinterlace` property (`player.py:1670-1717`);
  - the typed playback calls (`set_rate`, `play`/`pause`/`stop`,
    `set_end_action`, `set_loop_range`, `clear_loop`) — never a raw `set
    pause`/`seek`.
  The chain is a single owner: it is re-planned from the state and sent only
  when it changed, so ten identical slider updates emit nothing and one real
  change emits exactly one `vf set` (test:
  `the_picture_chain_is_one_vf_and_an_unchanged_picture_emits_nothing`).
- **The renderer** gets a `view` object on the report (`ViewPlaybackReport.view`)
  carrying mode, shape, scaling, crop, crop ratio, anchor, shift, past-edges,
  scale, zoom-to-cursor and transform. The TS controller hands it to the
  injected `ViewSink`; the shell forwards it to #4's `VideoGrid`/#11's layout
  input. It is never translated into an mpv property.
- **Neither** gets the list/folder rules (`is_dir_recursive`, `folder_kinds`,
  `list_end_action`, `list_fail_action`, `list_fail_wait_sec`) or
  `is_start_random`: those are `.gpls` state that #9's navigation and #16's
  engine read.

`makes_field_pictures` (whether the deinterlacing makes a picture of each
field, so mpv's own frame step is half a frame) is exposed in the state and
shown by the tab. **Handoff note to #16:** when it is `true`, frame stepping
must step by two pictures per frame (`mpv_player/deinterlace.py`'s docstring);
the panel only reports it.

### 4. Settings are injected (no dependency on #15's `src/settings/`)

`src/settings/` does not exist on this branch (it is #15's). The controller and
the Rust state carry the values, with upstream's defaults from
`playlist/defaults.rs` (`settings.py`'s `_default_settings`):

| setting key | default | shown by | persisted by the shell |
|---|---|---|---|
| `playlist/zoom_step` | `10` (%) | View → Zoom Step | `SettingsStore` (#15) |
| `playlist/zoom_proportional` | `false` | View → Proportional zoom steps | `SettingsStore` (#15) |
| `player/mpv_seek_precision` | `"exact"` | Playback → Seek Precision | `SettingsStore` (#15) |
| `playlist/seek_step_short` | `5.0` s | (labels via `seekStepMs`/`seekText`) | #13's action steps |
| `playlist/seek_step_medium` | `30.0` s | same | same |
| `playlist/seek_step_long` | `90.0` s | same | same |

The controller's `onSettings(settings)` callback fires on each change; tests
record it. Nothing imports `src/settings/`.

### 5. Copy/Paste groups

Panel-order group list for the groups these tabs own and `DEFAULT_COPY_GROUPS`
(`video_parameters_copy.py:52-84`) restricted to the groups these two tabs
own; the Audio and Subtitles halves keep #17's dedicated Copy buttons, which
carry exactly upstream's remaining default groups.

| group | fields (upstream `video_parameters.py:220-268`) |
|---|---|
| `adjust` | brightness, contrast, saturation, hue, gamma |
| `effects` | invert, grayscale, sepia, posterize, sharpen, grain, sepia_amount, posterize_levels, sharpen_amount, grain_amount |
| `view_mode` | cell_view_mode |
| `aspect` | aspect_ratio |
| `turn` | transform |
| `crop` | crop_ratio, crop |
| `zoom` | scale, anchor, shift, is_shift_past_edges, is_zoom_to_cursor |
| `deinterlace` | deinterlace, deinterlace_mode |
| `speed` | rate |
| `finished` | end_action, is_dir_recursive |
| `random_start` | is_start_random |
| `list` | list_end_action, list_fail_action, list_fail_wait_sec |

Default = every group but `deinterlace` and `speed` (upstream also excludes
`volume`, `delay`, `device`, `subtitle_delay`, which #17 owns). Paste applies
only the selected groups, to the panel's scope (This cell / All open cells);
`copyState`/`pasteState` in Rust are the single source of the field mapping,
and a pasted crop ratio clears the margins it came with (`normalize`).

**Cross-instance OS clipboard envelope (deferred to shell mount):** JSON copy via `Clipboard.writeText`/`readText` between app instances is deferred until the shell mounts the Parameters window (when a second instance can exist); copy/paste here is in-memory like upstream `video_parameters_copy.py` and #17, and tests never touch the OS clipboard.

### 6. Crop Ratio dialog

`dialogs/crop.py`: presets from `CROP_RATIO_PRESETS` plus the issue's common
shapes; the margins are computed at Apply time by `calc_ratio_crop` (frame
pixels, symmetric on the too-long axis) and shown in the dialog before Apply.
Apply commits `crop_ratio` and the model's normalization clears `crop`; custom
margins clear `crop_ratio`. "Copy to all videos" sends the same ratio to every
open session. `src/ui`'s `Dialog` is controlled (`open` + `onOpenChange`), so
Escape and a backdrop press close it and it reopens.

### 7. UI composition

`ParametersPanelContent` keeps its four tabs and Header, now with the copy
groups row and a "Copy View & Playback" button; `ViewTab`/`PlaybackTab`/
`CropRatioDialog` are new files in `src/features/parameters/`. The 3×3 anchor
grid is nine `src/ui` buttons with explicit `Anchor …` labels and a semantic
`primary` selected state. Every control has a visible label, an
`accessibilityLabel` and a unique `testID`; only `src/ui` controls and
semantic theme tokens are used (no hex colours). `parametersController` gains
an optional `viewPlayback` sub-controller and forwards open/forget/paste;
#17's methods and tests are unchanged.

### 8. Shell integration (verified symbol names)

```tsx
import {
  ParametersWindow,
  createParametersController,
  createViewPlaybackController,
  rustParametersBridge,
  rustViewPlaybackBridge,
  createParametersActionIntents,
} from "./features/parameters";

const vp = createViewPlaybackController({
  bridge: rustViewPlaybackBridge(),
  targets,                    // { primary(cellId), open(cellId) }
  scope: () => parameters.view().scope,
  cellId: () => parameters.view().cellId,
  paramsForSession: (id) => videoForSession(id),   // the `.gpls` Video record
  configForSession: (id) => ({
    frame_size: frameSizeOf(id),
    file_orientation: trackOrientationOf(id),
    has_filters: filterProbe(id),      // null until probed
    has_auto_deinterlace: mpvHasAutoDeinterlace,
    is_interlaced: lastDemuxerFieldIsInterlaced(id),
    own_deinterlace_active: mpvDeinterlaceActive(id),
    length_ms: durationOf(id),
  }),
  viewSink: { apply: (sessionId, view) => grid.setView(sessionId, view) },
  onSettings: (settings) => settingsStore.set({
    "playlist/zoom_step": settings.zoom_step,
    "playlist/zoom_proportional": settings.zoom_proportional,
    "player/mpv_seek_precision": settings.seek_precision,
  }),
  position: () => engine.positionOf(activeCell),
});

const parameters = createParametersController({
  bridge: rustParametersBridge(),
  targets,
  paramsForSession,
  viewPlayback: vp,
});

// When the shell mounts the player (future shell step, at ActionRoot root level):
<If when={parameters.view().isOpen}>
  <ParametersWindow controller={parameters} />
</If>
// …and the intents are already spread from
// `createParametersActionIntents({ controller: parameters, … })`.
```

`ViewSink.apply` receives the `ViewParamsWire` shape (`view` in `types.ts`);
the shell maps it onto `VideoGrid`'s placement input (#11), not onto mpv.
Writing the value back into a `Video` record is the shell's own step (it owns
the `.gpls` writer): the state's field names are the `Video` fields, so it is a
direct assignment, and `state.normalize()` has already applied the crop rule.

### 9. Verification and deferrals

- Pure Rust: 638 lib unit tests plus the new integration suites
  `view_playback_oracle.rs` (15 tests, every oracle section, counts pinned) and
  `view_playback_planner.rs` (16 tests through the real bridge, including a
  `.gpls` round-trip that keeps `auto_reload_timer_min`). No libmpv is opened by
  these tests.
- Pure headless TSX: `ViewPlayback.test.tsx` (17 mounted tests) drives every
  View/Playback control, with real `app.drag` on the zoom, zoom-step, picture,
  speed and failure-wait sliders; `Parameters.test.tsx` (19 tests) is #17's,
  with only its two placeholder assertions updated to the real tabs.
- **Native screenshots are deferred** to the orchestrator's cloud
  `native-cloud` workflow (`workflow_dispatch`), per the owner policy
  (`AGENTS.md` §4): this branch runs no `nsh test --target`, no native host, no
  `nsh run`, and creates no PNGs. The DESIGN motion inventory below lists what
  to check there (light and dark View/Playback tab, Crop Ratio dialog).
- Deferred scope unchanged (SPEC §1): no streaming, no SponsorBlock, no
  multi-process decoding, no App Sandbox. The `MediaSource` seam is untouched.

## Consequences

- The panel never guesses at mpv plumbing: placement is one typed sink, the
  picture is one `vf` chain, and playback is the session's own methods.
- The Rust planner is testable with zero libmpv and zero windows, so the whole
  View/Playback surface is covered in CI (`cargo test` + pure headless
  `nsh test`).
- A GPU shader picture path remains a future option without re-porting: the
  shader strings and property maps are already oracle-exact.
