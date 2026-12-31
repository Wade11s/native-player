# Development Guide

NativePlayer is a Native Shell (NSH) **mixed-mode** app: TSX screens
(`App.tsx`, `src/`) over the Rust nshm crate `ext/player-core`, imported by
the bare specifier `player-core`. All commands run from the repository root.

Toolchain baseline (pinned; see `AGENTS.md` §5 before upgrading anything):

- `nsh` **0.10.1** (`nsh --version`)
- Rust stable; `nsh-core`/`nsh-base` **0.10.1**, target-only
  `nsh-platform-macos` **=0.10.1** (must match `nsh-core`)

## The local loop

```sh
nsh check       # cargo check --all-targets, then tsc against .nsh/types
nsh build       # bundles; every warning is a finding (unknown classes, …)
nsh test        # cargo test of the app crates, then *.test.tsx headless
nsh test --target macos --headless   # the real AppKit host, off-screen
nsh run         # this machine's backend (AppKit); interactive, never in CI
cargo test --manifest-path ext/player-core/Cargo.toml   # crate unit tests
```

- **The first Rust build takes minutes** (NSH hosts are compiled and linked
  with the crate); later runs reuse the cached build.
- `nsh check` and `nsh build` catch different problems (`nsh check` is the
  only type check; `nsh build` sees what only the bundler knows). Run both.
- `.nsh/` (generated types, runner sources, default output) and `target/`
  are gitignored; never commit them.

## Test files and their modes

| File | Runs under | What it covers |
|---|---|---|
| `App.test.tsx` | `nsh test` **and** `nsh test --target macos --headless` | Rendering, the Rust version string, theme toggle, `ui` Switch/Slider interaction, reduced motion, and off-screen light + dark screenshots through the app's own toggle (real pixels on the target; headless skips the capture — it draws nothing) |
| `App.stubs.test.tsx` | `nsh test` only (skips itself on a target) | `open`'s `modules` stand-ins replacing `PlayerCore.version` |
| `src/ui/gallery.test.tsx` | both modes | The whole `src/ui` layer via the gallery: reactive Button variant / Icon tone restyling after mount, Select open/choose, Dialog open/cancel/Escape/confirm, Field edit/submit with object payloads |
| `PlaylistCodec.test.tsx` | both modes (`nsh test` proves the bridge; on a target it skips itself, see below) | `PlaylistCodec.inspect(text)` across the TSX → Rust bridge: JSON and legacy `#GRIDPLAYER` recognition, the summary shape, and the canonical error codes/messages |
| `MpvLibrary.test.tsx` | `nsh test` (asserts); `nsh test --target macos --headless` (skips the module calls — native module functions are only callable from a test file in a headless run) | The `player-core` libmpv diagnostics module across the Rust → TSX bridge: required client API, `locate()` and `probe()` status shape and consistency, with or without libmpv installed |
| `Engine.test.tsx` | `nsh test` only (skips itself on a target) | `src/runtime/engineStore.ts` against `PlayerEngine`: the two accessors are acquired once (the real crate's signals; a stand-in cannot be an accessor), every command dispatches with the engine's id and the exact typed arguments, and the pump task delivers a real (non-latching) engine change — `closeAll()`'s revision bump — to a JSX binding; the quit hook goes through its stand-in |
| `Panel.test.tsx` | both modes | The `Panel` module's path/media helpers and the AppKit panel read-back, asserted **through the probe entry** `tests/panel-probe.tsx` (a native module is only reachable from a component under `--target`): `fileUri`/`pathFromFileUri` round trips, the extension list, and the real `NSOpenPanel`/`NSSavePanel` properties read back **without presenting a panel** |

**Never switch the macOS system appearance in tests**: `open`'s `colorScheme`
option and `app.setColorScheme` change the OS appearance on a target; the
tests use the app's own toggle (`setColorScheme` from `nsh` is surface-local)
instead. `reducedMotion` in `open` is an app-engine launch option and safe.

**Overlays on a real host show asynchronously**: a `Select` popup (or any
overlay window) is a platform window of its own, and the trigger's press
step can resolve before its rows are on screen. Always `app.waitFor` an
option's text before pressing it (with an explicit `timeout` — a real host
under load can take seconds), the pattern every later issue's Selects
(`Settings`, `Parameters`) should follow. The `nsh/base` `Select` renders
its rows as ordinary views (reachable by `text:`/`label:`), so no special
step is needed once it is shown; on macOS its popup opens with the chosen
row over the trigger (`cover` default), matching the system's pop-up
buttons.

`open`'s `modules` stand-ins are **headless-only**: under `--target` the
option is rejected with `ERR_NSH_TEST_UNSUPPORTED`, which
`App.stubs.test.tsx` catches to skip itself. Keep it that way: files that
pass `modules` must self-skip under a target; files that must pass on both
modes never pass `modules`. Tests in both files open the app as a desktop
(`platform: "macos"`, `width`, `height`), which every desktop target honors.

Under `nsh test --target macos --headless` the windows stay off the screen
and nothing the run started is left running after it. Smoke screenshots the
tests write go to gitignored `.nsh/` (`p0.1-light.png`, `p0.1-dark.png`);
curated screenshots for PRs are copied (resized ≤ 1600 px wide with `sips`)
into `docs/screenshots/p0.1/` and committed.

## The `.gpls` playlist codec (`ext/player-core/src/playlist/`)

Pure Rust, no Qt and no mpv: `cargo test` covers it with no player running.
It reads GridPlayer's JSON v1 playlists and the older `#GRIDPLAYER` text, and
writes JSON v1 only (`docs/SPEC.md` §6 is the specification).

Entry points: `parse_playlist_text(text, base_dir)`, `read_playlist(path)`,
`write_playlist(path, &document)` (temp file + rename, so a crash never leaves a
half-written playlist), and `PlaylistDocument` for everything around them.

Two save flavours, on purpose:

- `PlaylistDocument::upstream_dumps()` — value-for-value what upstream
  `Playlist.dumps()` writes. This is what the golden fixtures assert.
- `PlaylistDocument::dumps()` — what the app saves: the same document **plus**
  the entries upstream dropped (a local file that is not there, e.g. an
  unplugged drive), so opening and saving never loses them. GridPlayer reads
  such a file happily.

`PlaylistCodec.inspect(text)` returns a JSON summary (`ok`, `videoCount`,
`localCount`, `nonLocalCount`, `format`, `errorCode`, `errorMessage`) and never
throws — that is what a UI shows instead of an exception. Under `--target` a
module member is not callable from a test file, so `PlaylistCodec.test.tsx`
skips itself there (the codec's behaviour is covered in Rust).

### Golden oracle fixtures

`tests/fixtures/gpls/` holds real upstream output, generated by running
`Playlist.parse` / `dumps` / `save` / `read` on upstream commit `0d39520` — never
hand-written. `tests/fixtures/gpls/cases/<name>.json` has each case's
`input_text` (with `${BASE_DIR}` standing for the temp directory the test
creates), `expected_dumps_text`, and `expected_videos_model_dump` (the loaded
model: the values the player runs with). `base_files/` holds the tiny dummy
files upstream's `FilePath` validation needs. `tests/fixtures/parity/` holds the
global settings default table and the key↔attribute maps the codec resolves
defaults and overrides from.

`ext/player-core/tests/gpls_oracle.rs` walks all of it: one test per positive
case (30), one per error probe (11), plus a guard test so a new fixture cannot be
silently ignored. Beyond the fixtures, unit tests assert the rules upstream
applies *per entry* and therefore cannot show in one file-level dump: a broken
list item or bookmark is dropped on its own, a bookmark colour that is not
`#rrggbb` only loses its colour, `eq_preamp` stops at 8 dB, `ListItem.key` is
never written back, and saving → reading → saving is a fixed point even with the
entries NativePlayer preserves. `tests/fixtures/parity/settings_bindings_maps.json`
also carries upstream's enum tables, which `enums.rs` checks value for value.

Regenerating (needs a checkout of upstream at the pinned commit):

```sh
# from an existing export bundle, no Python packages needed
./scripts/parity/export_gpls_fixtures.py \
    --from-bundle .cache/np-gpls-oracle-bundle --out tests/fixtures

# or from the upstream checkout itself (isolated env, temp HOME/QSettings)
uv run --isolated --with 'pydantic>=2.12.5,<3' \
    --with 'pydantic-extra-types>=2.10.6,<3' --with 'pycountry>=24.6.1' \
    --with 'PyQt6==6.12.1' scripts/parity/export_gpls_fixtures.py \
    --upstream .cache/gridplayer-upstream --out tests/fixtures
```

The other direction — files **we** write must load in real GridPlayer:

```sh
cargo run --example emit_gpls -- /tmp/np-rust-gpls   # what NativePlayer saves
PYTHONPATH=.cache/gridplayer-upstream \
uv run --isolated --with 'pydantic>=2.12.5,<3' \
    --with 'pydantic-extra-types>=2.10.6,<3' --with 'pycountry>=24.6.1' \
    --with 'PyQt6==6.12.1' scripts/parity/check_rust_dumps_in_upstream.py \
    --upstream .cache/gridplayer-upstream
```

Both scripts set a temporary `HOME`, `GP_USER_DATA_DIR` and an offscreen Qt
platform, so the developer's real GridPlayer preferences are never read or
written.

### Picture-geometry oracle

`tests/fixtures/geometry/` holds 1,571 input→output cases from **upstream's own**
`gridplayer/utils/aspect_calc.py` at the same pinned commit, for the 26 pure
fitting/crop/anchor/shift/zoom/VLC-geometry functions the Rust port in
`ext/player-core/src/geometry/` reproduces. Each case stores the arguments by
their Python signature names and the encoded result (`manifest.json` and
`README.md` explain the encoding and the units); `errors.json` records the three
inputs that make upstream raise, which the port answers instead of panicking.

`ext/player-core/tests/geometry_parity.rs` runs every case through the Rust
function of the same name and compares field by field — whole numbers, strings
and `null` exactly, floats within 1e-6 (the largest difference seen is 4.5e-13).
A function or case the harness does not know how to encode fails the test, so
nothing is silently skipped.

```sh
# regenerate from upstream and prove the committed data is what it produces
uv run --isolated --python 3.12 scripts/parity/export_geometry_oracle.py \
    --out /tmp/np-geometry-oracle --upstream .cache/gridplayer-upstream
diff -r /tmp/np-geometry-oracle tests/fixtures/geometry \
    --exclude=replay_oracle.py

# or check the committed bundle against upstream, without writing anything
uv run --isolated --python 3.12 tests/fixtures/geometry/replay_oracle.py \
    --bundle tests/fixtures/geometry --upstream .cache/gridplayer-upstream
```

The geometry's coordinate basis, the squeeze model for rotations and the
subtitle-safe turn/flip filter rule are recorded in
[`decisions/0004-picture-geometry.md`](decisions/0004-picture-geometry.md).

## libmpv (playback engine)

The engine is libmpv loaded at runtime; the crate **never** links it
(`ext/player-core` has no `build.rs` and no `#[link]`), so `cargo test` and CI
run on machines without mpv. See
[`docs/decisions/0000-libmpv-dynamic-loading.md`](decisions/0000-libmpv-dynamic-loading.md).

- **Search order** (SPEC §7.1): `NATIVEPLAYER_LIBMPV` → the bundle's
  `Contents/Frameworks/libmpv.2.dylib` → `/opt/homebrew/lib` →
  `/usr/local/lib` → `libmpv.2.dylib` by `dlopen` search.
- **`NATIVEPLAYER_LIBMPV` is authoritative**: when it is set but missing or
  unloadable, loading fails with a structured error naming that path and does
  **not** fall back to Homebrew. Example (all real-libmpv tests then self-skip
  with the structured error printed):

  ```sh
  NATIVEPLAYER_LIBMPV=/nonexistent/libmpv.2.dylib \
      cargo test --manifest-path ext/player-core/Cargo.toml --test mpv_ffi -- --nocapture
  ```

- **Tests**: `ext/player-core/tests/mpv_ffi.rs` exercises the real library
  (versions, 50 create/destroy cycles, async command round-trip, property
  observation, a software render pass) and **self-skips** when the default
  search finds no libmpv — but fails loudly on a machine that has libmpv
  installed and cannot load it. Every handle is created with `ao=null`, so the
  suite is silent by construction.
- **C ABI ground truth**: `scripts/verify_mpv_ffi_layout.sh` compiles
  `scripts/mpv-abi-probe.c` against the installed headers and writes
  `ext/player-core/tests/fixtures/mpv_abi_layout.json` (struct
  sizes/alignments/offsets, enum constants, primitive sizes). `cargo test`
  checks the Rust bindings against that committed fixture, so CI needs neither
  Homebrew nor the headers. After a libmpv upgrade:

  ```sh
  ./scripts/verify_mpv_ffi_layout.sh          # regenerate + commit the fixture
  ./scripts/verify_mpv_ffi_layout.sh --check  # fails when it is stale
  ```

## Playback engine sessions (P1.1, issue #7)

`ext/player-core/src/engine/` owns one libmpv **session per cell** in Rust
module scope (`PlayerEngine`, a `#[module]` over a `OnceLock<Engine>`), so a TSX
hot reload, an overlay re-render or a layout reshuffle never touches playback.
The design and its reasons are in
[`docs/decisions/0005-session-engine-bridge.md`](decisions/0005-session-engine-bridge.md).

- **Commands** (`src/runtime/engineStore.ts` wraps them): `createSession(uri,
  optionsJson?)` → id (a Rust UUID), `createSessionPaused`, `closeSession`,
  `closeAll`, `play`, `pause`, `togglePause`, `stop`, `seekAbsolute`,
  `seekRelative`, `reload`, `setVolumePercent` / `setVolumeMultiplier` /
  `setVolumeMax`, `setMuted`, `toggleMute`, `setRate`, `setLoopRange`,
  `clearLoop`, `setEndAction`, `selectTrack`, `shutdownNonblocking`. Every one
  takes the session id, checks `is_closing` under the session's lock, and
  throws a friendly `Error` when refused.
- **Reading state**: `PlayerEngine.roster()` and `PlayerEngine.progress()` are
  `cx`-taking accessors (`Promise<Accessor<…>>`). Acquire them **once**
  (`engineAccessors()`), never in a component body, and read them in JSX
  bindings. Progress is throttled to 5 Hz while playing (upstream
  `TIME_REPORT_MS = 200`) and flushed on pause/play, seek, rate change, load and
  end of file.
- **The pump must run** for the screen to follow playback: call
  `startEnginePump()` once from the root. It loops `PlayerEngine.pump()`, an
  `async` module function that awaits the engine's cross-thread queue on the
  engine thread and writes the two signals there. An mpv event thread never
  writes a signal (signals are not `Send`, and NSH's graph is thread-local).
- **Quit**: `PlayerEngine.shutdownNonblocking()` marks every session closing,
  posts teardown and returns in well under 5 ms — inside NSH's 200 ms
  `Application.on("quit")` budget. The shell (issue #15) calls it; nothing waits
  on libmpv there. Teardown is bounded on **both** paths (blocking close and
  the quit thread): a hung `mpv_terminate_destroy` is abandoned after 5 s and
  the loop moves on to the next cell.
- **Test isolation (never break this)**: `nsh test` runs one runner chunk's
  files sequentially **in one OS process**, so the `OnceLock<Engine>` is shared
  by every test file in that chunk. Never call the real
  `PlayerEngine.shutdownNonblocking()` (or anything else that latches
  process-wide state) from a `*.test.tsx`: a later file would get
  `ShuttingDown` with no clue why. `Engine.test.tsx` proves the quit-hook
  binding through a `modules` stand-in; the real pump/queue/shutdown semantics
  are `cargo test`'s job on isolated `Engine` instances
  (`tests/session_engine.rs`, `src/engine/queue.rs`). `closeAll()` is safe —
  it does not latch shutdown.
- **Deliberately deferred**: opening a session is synchronous on the engine
  thread (dlopen + `mpv_initialize`). It is bounded (`load-scripts=no`, no
  config loading, upstream initializes on its main thread too), but an **async
  open** belongs to later engine wiring (`Engine::factory` already hands back
  the backend before the session joins the roster). Recorded in ADR 0005.
- **Tests**: `cargo test` runs the whole state machine over `FakeMpvBackend`
  (`src/engine/session/tests.rs`, `tests/session_engine.rs`): command ordering,
  the closing guard, stale-generation discards, the 200 ms throttle, volume-cap
  behaviour, rate bounds, the per-cell end actions, concurrent close, the
  quit path and the pump-queue wake on every roster change.
  `tests/real_session.rs` drives the real library with `ao=null` and a
  generated PCM WAV (silent by construction) and self-skips when no libmpv is
  installed.

## Video `gpuView` bridge (P0.3)

`ext/player-core/src/render/` renders libmpv's software frames into NSH
`gpuView` (wgpu) surfaces; the measured results and the mounting decision are
in [`docs/spike/p0.3-render-benchmark.md`](spike/p0.3-render-benchmark.md) and
[`docs/decisions/0001-gpuview-video-mounting.md`](decisions/0001-gpuview-video-mounting.md).

- **Renderer**: registered in `lib.rs` as `registry.gpu_renderer("nativeplayer/video", …)`.
  TSX declares it with `gpuView("nativeplayer/video", { props: ["sourceId", "cells", "visible"] })`:
  one view per cell (`sourceId`), or one view for a whole grid (`cells`, a
  `[{ id, x, y, w, h }]` array of `0..1` rectangles).
- **Sources are module owned** (`VideoGrid` module / `SourceRegistry`): opening
  a source creates one mpv core with two threads (one `mpv_wait_event` thread,
  one render worker that owns the `mpv_render_context`); a view mount only
  attaches a `GpuWaker`. Closing frees the render context on the render worker,
  then terminates the core on a background thread with a 5 s bound.
- **Tests**: `cargo test` covers the pure parts (stride/format/quad math, the
  frame ring, option sets, the quiet-period rule) with no GPU and no libmpv, so
  CI stays green without either.
- **Benchmark and soak** (dev machine only, never CI):

  ```sh
  ./scripts/make_test_media.sh 16 30            # gitignored testdata/clip-*.mp4
  ./scripts/bench_render.sh                     # 1/4/9/16 × per-cell/shared
  NATIVEPLAYER_SOAK=1 nsh test bench/soak.test.tsx --target macos --headless
  ```

  `bench/RenderBenchApp.tsx` is an entry, not a `*.test.tsx`, so the default
  `nsh test` never decodes video. `bench/soak.test.tsx` is a test file but
  returns immediately unless the app reports `soak:on` (from
  `NATIVEPLAYER_SOAK=1` via `VideoGrid.benchPlan()`). Both run off screen in the
  native host.

## Native panels and the VideoToolbox spike (P0.5)

`ext/player-core/src/platform/` answers paths, never bytes:

- `paths.rs` / `media.rs` — `file://` URI ↔ absolute POSIX path (RFC 3986
  percent-encoding), extension rules, the file types the panels enable.
- `spec.rs` — a panel request as data (`PanelSpec`) and the property read-back
  (`PanelConfig`); the macOS layer only applies and reports.
- `panel.rs` — the `Panel` module (`Panel.pickVideos(true)`,
  `Panel.pickFolder()`, `Panel.pickPlaylist()`, `Panel.savePlaylist(name)`,
  `Panel.saveSnapshot(name)`), all `Promise`s that resolve to paths and never
  throw. Cancel is `[]` (open panels) or `null` (save panels).
- `macos/panels.rs` — real `NSOpenPanel`/`NSSavePanel` as sheets of the current
  NSH window (`nsh_platform_macos::presenting_view`, run through
  `run_on_main_thread`), the answer bridged by a one-shot future. Without a
  running `NSApplication` (the headless runner) nothing is created and the
  methods answer "cancelled".
- `macos/videotoolbox.rs` — `classify(requested, current)` turns
  `hwdec-current` into `Software` / `HardwareOnGpu` / `HardwareCopyBack` and
  the one fallback notice P2.8 needs.

**Never present a panel from a test.** A panel waits for a human click, so a
test that showed one would hang. `Panel.inspectOpenPanelDefaults()` /
`inspectSavePanelDefaults(name)` build, configure, read back and drop a real
panel on the native host; `Panel.test.tsx` asserts those values off screen and
opens no dialog.

```sh
nsh test Panel.test.tsx                              # headless: appRunning=no
nsh test --target macos --headless Panel.test.tsx    # real AppKit read-back
```

**VideoToolbox research** (measure, then decide — the decision is
[`docs/decisions/0006-macos-video-pipeline.md`](decisions/0006-macos-video-pipeline.md),
SPEC §5.2's "ADR 0001", and the raw numbers are in
[`docs/spike/p0.5-videotoolbox-notes.md`](spike/p0.5-videotoolbox-notes.md)):

```sh
cargo run --release --manifest-path ext/player-core/Cargo.toml --example vt_probe -- \
  --clips /tmp/np-vt/h264-1080p.mp4,/tmp/np-vt/hevc10-1080p.mp4 --streams 4 --seconds 8
```

It is an example, not a test: it needs a libmpv dylib and clips, never runs in
CI, and plays every stream with `ao=null`. It reports `hwdec-current`, fps,
playback rate, process CPU and RSS per mode (`no`, `videotoolbox`,
`videotoolbox-copy`).

## Project layout

```text
App.tsx              the entry (mount, window, error boundary, shell)
nsh.json            manifest: id, window, theme, fileTypes, dependencies
theme.json          semantic tokens (cssVars: theme/light/dark) — see DESIGN.md
tsconfig.json       extends the generated .nsh/tsconfig.json
src/ui/             the app's styled layer over nsh/base (Button, Switch, …)
src/features/       feature modules (shell, playback, settings, bookmarks, sync, loop, parameters, decoding, updates, diagnostics, i18n, …)
src/assets/icons/   the single SVG icon family
ext/player-core/    the Rust nshm crate (#[native_module("player-core")])
ext/player-core/src/render/   libmpv SW frames → gpuView (wgpu) bridge
bench/              the P0.3 benchmark entry and its soak test (not CI)
ext/player-core/src/engine/     one libmpv playback session per cell (issue #7)
src/runtime/        the TSX store over player-core (engineStore.ts) and actions
tests/panel-probe.tsx  the P0.5 panel read-back entry (only a test opens it)
tests/scenarios/    manual/automated scenario checklists per feature
ext/player-core/src/platform/   native panels + path/media rules (P0.5)
ext/player-core/src/playlist/   the .gpls codec (issue #8)
ext/player-core/src/geometry/   the picture-geometry port (issue #11)
ext/player-core/tests/          the golden oracle suites
tests/fixtures/gpls/            upstream-generated .gpls fixtures
tests/fixtures/geometry/        upstream-generated picture-geometry cases
tests/fixtures/parity/          settings tables the codec resolves defaults from
scripts/parity/                 the fixture exporters and the upstream cross-checks
```

Design standards, semantic tokens and the per-screen motion inventories live
in [`DESIGN.md`](DESIGN.md); the product/engineering specification in
[`SPEC.md`](SPEC.md).

## CI

`.github/workflows/ci.yml` runs one job (`check`) on an arm64 `macos-15`
runner on every branch push (PR heads; branch-protection `check` matches by name on the commit SHA) and on push to `main`. It installs `nsh` 0.10.1
from the upstream release archive (asserting both `uname -m` = `arm64` and
the version), restores the `CARGO_TARGET_DIR` cache (the NSH host builds),
and runs everything through `scripts/ci-verify.sh` — which runs `nsh check`,
`nsh build`, headless `nsh test --junit test-results.xml`, and
`cargo test --locked`, and **fails on any warning** those tools print
(they exit 0 on warnings themselves). Its `scan` mode exists for
self-testing the warning matcher:

```sh
./scripts/ci-verify.sh            # the full CI run, locally
./scripts/ci-verify.sh scan FILE  # only scan FILE for warning lines
```

## Translations (P3.4, issue #28)

The app's own text lives in `locales/en-US.yml` and `locales/zh-CN.yml` (issue
#15); the 18 languages GridPlayer's community translated are generated from
upstream's Qt catalogs into `src/features/i18n/catalogs/*.ts` and merged into
`nsh/i18n` by `initializeI18n()` (`addTranslations`). `locales/` stays
hand-written; never put a generated manifest or README there, because
`nsh-i18n` reads every `.yml`/`.json` file in that directory as a locale file.
The design is recorded in `docs/decisions/0021-i18n-and-upstream-catalogs.md`
and the developer guide in `docs/i18n.md`.

```sh
# 1. Upstream checkout, read-only (AGENTS.md §7): 0d395209d6a59a98c64019ab0fbe92d147602f83
git -C .cache/gridplayer-upstream rev-parse HEAD

# 2. Regenerate the catalogs, manifest and required sources (pure stdlib)
python3 scripts/i18n/import_upstream_qm.py

# 3. Run locally and in reviews after regenerating translations (exit 0 when current; not run automatically in CI)
python3 scripts/i18n/import_upstream_qm.py --check

# 4. Optional whole-catalog cross-check in an isolated Qt environment
UV_CACHE_DIR=/tmp/np-uv-cache uv run --with PySide6 \
    python scripts/i18n/import_upstream_qm.py --verify-qm

# 5. The dictionary's Rust-side proof (statuses 1+2 in, 0/3 out, texts match)
cd ext/player-core && cargo test --locked --test i18n_catalogs
```

`--check` also reconciles the status counts it computes from the `.ts` XML with
the golden oracle under `ext/player-core/tests/fixtures/i18n/`, so the
`lrelease` rule cannot drift silently. `--verify-qm` recompiles each upstream
`.ts` with `lrelease` and compares the bytes with the committed `.qm` (18/18
byte-identical on Qt 6.12.1); PySide6 wheels ship `lrelease`/`lupdate` but not
`lconvert`, so its `.qm` → `.ts` text comparison runs only where a full Qt
install provides one. A new dynamically-built source string goes into
`EXTRA_REQUIRED_SOURCES` (or `EXTRA_CONTEXT_SOURCES`) in the script, followed by
a regeneration; strings written in a literal `tSource`/`tc`/`tPlural` call and
the `ActionDef` titles of `src/runtime/actions.ts` are picked up automatically.
