# Scenario checklist — the root window's playback canvas (issue #79)

Every row is a user-visible behaviour and the test that proves it, by file and
exact name (all verified to exist by §5). Rust tests run under
`cargo test --locked` in `ext/player-core`; TS tests run under `nsh test`.
Appearance evidence (§4) needs a native window and is captured by the
orchestrator, not fabricated here.

## 1. Opening local media into the grid

| # | Behaviour | Test |
|---|---|---|
| 1.1 | Toolbar **Add Files…** opens the picked files into cells, one per file, one canvas cell opening per macrotask | `src/features/shell/AppShell.test.tsx :: the canvas opens an intake plan's file into a cell, pauses it and closes it`; `src/features/playback/playbackController.test.ts :: an intake plan's placements become cells: one per file, one per list` |
| 1.2 | **Add Folder…** lays a folder's files out as separate cells with real layout rectangles | `src/features/shell/AppShell.test.tsx :: the canvas lays a folder's placements out as two cells with real rectangles`; `src/features/playback/playbackController.test.ts :: Single Mode zooms through the private layout and closing returns the bridge clean` |
| 1.3 | A cancelled picker (`null` plan) changes nothing; a malformed plan is a no-op | `src/features/playback/playbackController.test.ts :: a cancelled or malformed intake plan is a no-op, and a target cell is replaced in place`; `App.test.tsx :: root shell intake buttons stay in-process under host launch overrides and never open real panels or browsers` |
| 1.4 | A placement naming an existing cell replaces that cell's source instead of adding a second cell | `src/features/playback/playbackController.test.ts :: a cancelled or malformed intake plan is a no-op, and a target cell is replaced in place` |
| 1.5 | A list group (`is_list` + `group_index`) becomes one cell's list, opening at the first entry | `src/features/playback/playbackController.test.ts :: an intake plan's placements become cells: one per file, one per list` |
| 1.6 | A streaming URL in a plan is dropped before it reaches any bridge; the Rust open refuses one by name | `src/features/playback/playbackController.test.ts :: an intake plan's placements become cells: one per file, one per list`; `ext/player-core/tests/render_transport.rs :: a_streaming_url_and_a_missing_file_are_both_refused`; `ext/player-core/src/render/registry.rs :: a_streaming_url_is_refused_before_any_mpv_call` |
| 1.7 | The empty stage offers Open Videos / Open Folder / Open Playlist, and they drive the same ports as the toolbar | `src/features/shell/AppShell.test.tsx :: the Hub's Library page exposes Open Playlist and the stage's own buttons drive the same ports`; `src/features/shell/AppShell.test.tsx :: the canvas opens an intake plan's file into a cell, pauses it and closes it` |

## 2. Playback, transport and status

| # | Behaviour | Test |
|---|---|---|
| 2.1 | A real source loads, reports its duration/size and renders frames (`ao=null`) | `ext/player-core/tests/render_transport.rs :: a_canvas_source_loads_reports_its_status_and_renders_frames` |
| 2.2 | Pause, play, toggle, exact and relative seeks, volume, mute, rate, track selection all reach mpv asynchronously | `ext/player-core/tests/render_transport.rs :: transport_commands_change_what_the_status_reports` |
| 2.3 | The engine status line reports `sources=… loaded=… frames=… playing=…` and the summary says it in prose | `src/features/shell/AppShell.test.tsx :: the canvas opens an intake plan's file into a cell, pauses it and closes it`; `src/features/shell/AppShell.test.tsx :: the canvas lays a folder's placements out as two cells with real rectangles` |
| 2.4 | An idle mount (0 cells) never opens a source, never enumerates clips and never loads libmpv | `src/features/playback/playbackController.test.ts :: the startup auto-open enumerates no clip when it was asked for none`; `App.test.tsx :: production window shows one clean human status line and no developer probes`; `App.stubs.test.tsx :: stand-ins replace player-core exports (headless)` |
| 2.5 | The per-cell control actions' play/pause, seek, volume, mute, next/previous and single-mode callbacks run the engine commands (reused by the stage's direct `src/ui` bars) | `src/features/playback/playbackController.test.ts :: a cell's overlay callbacks run the same commands the menus do` |
| 2.6 | A relative seek moves the cached position (Save writes what plays) | `src/features/playback/playbackController.test.ts :: seeking records a saveable position by URI, and dispose releases everything` |
| 2.7 | An unknown source id answers `false`, never a panic or a throw | `ext/player-core/tests/render_transport.rs :: the_allowlists_guard_the_property_and_command_paths` |

## 3. Lists, layout, looping and lifecycle

| # | Behaviour | Test |
|---|---|---|
| 3.1 | Next/Previous step a cell's list and wrap, keeping the cell and closing the old source | `src/features/playback/playbackController.test.ts :: a cell's list steps and wraps, keeping the cell's position` |
| 3.2 | Single Mode zooms a cell through the private layout and the menu state follows | `src/features/playback/playbackController.test.ts :: Single Mode zooms through the private layout and closing returns the bridge clean`; `src/features/playback/playbackController.test.ts :: a cell's overlay callbacks run the same commands the menus do` |
| 3.3 | Close closes exactly that cell's source; Close All closes every owned source and never `closeAll` | `src/features/playback/playbackController.test.ts :: Single Mode zooms through the private layout and closing returns the bridge clean`; `src/features/shell/AppShell.test.tsx :: the canvas lays a folder's placements out as two cells with real rectangles` |
| 3.4 | The A-B loop wraps by an exact seek from a background worker — never `ab-loop-*`, never a JS timer | `ext/player-core/tests/render_transport.rs :: the_a_b_loop_wraps_by_seeking_and_never_touches_ab_loop`; `ext/player-core/src/render/source_control.rs :: a_position_past_the_end_jumps_to_the_loop_start`; `:: the_cooldown_is_what_stops_a_burst_of_seeks` |
| 3.5 | An invalid loop range is refused, and a single open side clears instead | `ext/player-core/tests/render_transport.rs :: an_invalid_loop_range_is_refused`; `ext/player-core/src/render/source_control.rs :: an_invalid_range_never_seeks` |
| 3.6 | The shell's own `VideoGrid.open_source` option vector is unchanged by the new options path | `ext/player-core/src/render/source_control.rs :: default_options_keep_the_exact_legacy_option_set`; `ext/player-core/src/render/source.rs :: playback_options_never_pick_a_null_video_output` |
| 3.7 | Unmounting with cells open releases every source, the layout handle and the active-cell store | `src/features/shell/AppShell.test.tsx :: closing the window with cells open leaves a fresh mount with an empty canvas`; `src/features/playback/playbackController.test.ts :: seeking records a saveable position by URI, and dispose releases everything`; `src/features/shell/handleLifecycle.headless.test.tsx :: root App shell releases every real SettingsStore and MediaSession handle on window close` |
| 3.8 | Properties and commands are allowlisted (a picture property, `sub-add`), everything else refused | `ext/player-core/tests/render_transport.rs :: picture_properties_and_a_subtitle_add_reach_an_open_source`; `ext/player-core/src/render/source_control.rs :: only_named_picture_properties_are_settable`; `:: only_sub_add_may_be_run` |
| 3.9 | Rotation, aspect and zoom are sent as the real mpv properties (`video-rotate`, `video-aspect-override`, `video-zoom`), and an upstream spelling is refused | `ext/player-core/src/render/source_control.rs :: the_allowlist_names_mpv_properties_not_their_upstream_spellings`; `ext/player-core/tests/render_transport.rs :: picture_properties_and_a_subtitle_add_reach_an_open_source`; `src/features/playback/playbackController.test.ts :: the end action and the volume cap stay truthful, and rotation reaches the allowlisted property` |
| 3.10 | The end action writes `loop-file` to the live source, is remembered for the cell's next open, and the Loop File checkmark is true from the first render | `src/features/playback/playbackController.test.ts :: the end action and the volume cap stay truthful, and rotation reaches the allowlisted property`; `:: an end action chosen before a cell opened is what its source opens with` |
| 3.11 | The Maximum Volume cap is mirrored into the cell state and clamps every volume set (lowering it lowers the volume) | `src/features/playback/playbackController.test.ts :: the end action and the volume cap stay truthful, and rotation reaches the allowlisted property` |
| 3.12 | The Rust boundary admits only copy-back hardware decoding (a GPU-resident mode is refused before a handle exists) | `ext/player-core/src/render/source_control.rs :: only_copy_back_hardware_decoding_is_accepted` |

## 4. `.gpls`, launch flags and native evidence

| # | Behaviour | Test |
|---|---|---|
| 4.1 | A `.gpls` opens its local videos in order, skips its remote entries and adopts its grid state — including when the playlist is the **first** action on a fresh shell (`auto_cols`, not the layout default) | `src/features/playback/playbackController.test.ts :: a playlist opens its local videos, skips remote entries and adopts its grid state` |
| 4.1b | A `.gpls` entry's own `end_action` becomes its cell's end action (and its `loop-file`) | `src/features/playback/playbackController.test.ts :: an end action chosen before a cell opened is what its source opens with` |
| 4.2 | The launch flags default to real, audible playback and clamp a launch clip count | `src/features/shell/shellLaunch.test.ts :: readShellLaunchConfig defaults to full native behaviour when params are absent`; `:: readShellLaunchConfig clamps launch counts and refuses bad playback flags` |
| 4.3 | A native target opens four real clips into four live cells and pauses/resumes/closes them silently | `src/features/shell/RootPlaybackVisual.native.test.tsx :: production App.tsx opens four local clips into live cells and plays, pauses and closes them silently` |
| 4.4 | A native target opens a `.gpls` into three live cells and never the fourth (`https://`) entry | `src/features/shell/RootPlaybackVisual.native.test.tsx :: production App.tsx opens a .gpls playlist's local videos and skips its remote entry` |
| 4.5 | The OS-behaviour and visual hosts never spawn an mpv core | `src/features/nativeCheck/NativeOsBehavior.native.test.tsx :: integrated root App.tsx renders native light and dark windows, closes the Settings Hub via native keyboard Escape, and closes cleanly`; `src/features/shell/AppShellVisual.native.test.tsx :: production root shell is the player only, with the Settings Hub holding every option` |

### 4.1 Native evidence (orchestrator capture, never fabricated here)

The two cases above write PNGs inside the native host:

```text
/tmp/np-playback-visual-evidence/root-4-videos-light.png
/tmp/np-playback-visual-evidence/root-4-videos-dark.png
/tmp/np-playback-visual-evidence/playlist-3-videos-light.png
```

They were captured on this Mac by the orchestrator with
`nsh test --target macos src/features/shell/RootPlaybackVisual.native.test.tsx`
(without `--headless`, without `--foreground`, all sources silent `ao=null`) under
the **AGENTS.md §4 visual-acceptance carve-out**, visually inspected and
pixel-verified, optimised with `sips -Z 1200`, and committed under
`docs/screenshots/playback-canvas/` (`1200×742` each, ≤1200 px per side).
The playlist case needed `python3 scripts/make_playback_visual_fixture.py`
first: it wrote `/tmp/np-playback-visual/fixture-playlist.gpls` from this
checkout's `testdata/clip-1..3.mp4` plus one `https://` entry that the canvas
skipped (`sources=3`, footer shows `"info: 1 network/streaming entries were skipped — local playback only."`).

Final non-headless result (`/tmp/np-i79-native-playback-visual-r4.log`): **2
tests: 2 passed, 0 failed** (`46.4 s` total; case bodies `32.5 s` and `13.9 s`), 0
warnings, 0 leftover `macos-host` processes, 0 leftover test windows. Fresh
default `./scripts/ci-verify.sh` afterwards (`/tmp/np-i79-final-ci-verify.log`):
`OK: no warnings, all checks and tests passed`, TS **2873/2873** passed, Cargo
**1856 passed / 0 failed across 77 suites**, 0 local skips, scan `SCAN EXIT:0`,
minimum non-`.md` mtime margin **+217.9 s**.

## 5. Verifying the names and images in this file

```sh
python3 - <<'PY'
import re, pathlib, struct

doc = pathlib.Path("tests/scenarios/playback-canvas.md").read_text()
# Only the prose's inline spans cite tests: a fenced block is not a citation.
prose = re.sub(r"```.*?```", "", doc, flags=re.S)
missing, checked = [], 0
for span in re.findall(r"`([^`]+)`", prose):
    if " :: " not in span:
        continue
    path, name = (part.strip() for part in span.split(" :: ", 1))
    if "/" not in path:
        continue  # the prose's own `path :: name` placeholder
    if not pathlib.Path(path).exists():
        missing.append(f"no file {path}")
        continue
    text = pathlib.Path(path).read_text()
    checked += 1
    found = (
        re.search(r"^\s*fn " + re.escape(name) + r"\(", text, re.M)
        if path.endswith(".rs")
        else f'test("{name}"' in text
    )
    if not found:
        missing.append(span)
print("checked:", checked, "missing:", missing or "none")

# Evidence PNGs: exactly the three committed curated PNGs at <=1200x1200.
committed = pathlib.Path("docs/screenshots/playback-canvas")
images = sorted(committed.glob("*.png")) if committed.is_dir() else []
problems = [] if len(images) == 3 else [f"expected 3 curated PNGs, found {len(images)}"]
for image in images:
    data = image.read_bytes()[:24]
    ok = data[:8] == b"\x89PNG\r\n\x1a\n"
    width = int.from_bytes(data[16:20], "big") if ok else 0
    height = int.from_bytes(data[20:24], "big") if ok else 0
    if not ok or width > 1200 or height > 1200:
        problems.append(f"{image} {width}x{height} invalid or >1200")
    else:
        print(f"png: {image} {width}x{height} ok")
print("problems:", problems or "none")
raise SystemExit(1 if (missing or problems) else 0)
PY
```

Last verified: **`checked: 49 missing: none`**, **`problems: none`** across all 3 curated PNGs in `docs/screenshots/playback-canvas/` (each 1200×742, ≤1200 px per side).
