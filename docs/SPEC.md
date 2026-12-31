# NativePlayer Specification

- **Status**: Approved scope baseline for phased implementation. Binding execution/agent/testing rules live in [`AGENTS.md`](../AGENTS.md) (owner-confirmed pre-work decisions); where older text in this SPEC or sub-issues differs on verification mechanics, `AGENTS.md` and §11 govern.
- **Platform**: macOS only (Apple Silicon `arm64` primary target; Intel/universal2 optional in Phase 3)
- **Media scope**: Local video and audio files, local folders (per-cell rotation), and local media lists. **No streaming or online URL resolution in v1.**
- **UI / app framework**: Native Shell (NSH) **mixed mode** — TypeScript/TSX screens running in NSH's native runtime (QuickJS) plus a Rust `nshm` crate under `ext/`
- **Playback engine**: libmpv via dynamically loaded C client API (`client.h` + `render.h`), rendered into NSH `gpuView` (`wgpu`) surfaces
- **License**: GPL-3.0-or-later (see [`LICENSE`](../LICENSE))
- **Upstream reference**: [`vzhd1701/gridplayer`](https://github.com/vzhd1701/gridplayer) (GPL-3.0-or-later). This specification was researched against master commit `0d395209d6a59a98c64019ab0fbe92d147602f83` (`v0.7.0` release era, version string `0.7.0` dated 2026-12-19). Implementation parity baselines pin this exact full commit hash for golden tests (recorded in `scripts/parity/baseline.json`).
- **Issue tracking**: [Pinned Tracking Issue #1](https://github.com/Wade11s/native-player/issues/1), [GitHub Milestones](https://github.com/Wade11s/native-player/milestones), and [§13](#13-milestones-issues-and-phase-exit-gates).

---

## 1. Overview and Product Goals

NativePlayer is a native macOS multi-video grid player: it plays many local videos side by side, each in its own cell of a configurable grid, with per-cell playback, aspect ratio, zoom/crop/pan, audio and subtitle tracks, loops, and synchronized seeking. It is a ground-up rewrite of GridPlayer's **UI shell and playback orchestration** on Native Shell and Rust, keeping GridPlayer's strongest asset — **`.gpls` playlist compatibility and battle-tested local playback semantics** — while dropping historical cross-platform and streaming complexity that does not serve local macOS playback.

### Product goals

1. **Native macOS feel and footprint**: native AppKit window behavior, native menu bar and context menus, native open/save panels, trackpad gestures, system media keys, and Control Center Now Playing integration. Small distribution without an embedded Python or Qt GUI runtime.
2. **Many videos at once, smoothly**: independent libmpv instances per cell, hardware decoding via VideoToolbox when beneficial, clean frame pacing, and overlays that never fight the video surface.
3. **Behavioral fidelity for local playback**: keep GridPlayer's local semantics — frame-accurate loops and stepping, picture fitting/crop/anchor/zoom, four-tier overlay adaptation, sync modes and offsets, and bookmarks — verified by golden-sample tests derived from upstream code and tests.
4. **Playlist compatibility**: `.gpls` files created by GridPlayer open in NativePlayer and round-trip without silently losing settings or fields.
5. **Incremental, testable delivery**: four phases with hard exit gates (§13.3). Each phase leaves `main` green on automated checks and usable in a real macOS window.

### Non-negotiable engineering principles

- **Components run once (NSH rule)**: signals are read in JSX bindings or closures. Props are never destructured in a way that snapshots reactive values. Event handlers take a single object argument (or component-specific documented payload).
- **Single owner per piece of state**: Rust owns playback sessions, positions, loops, playlist runtime, and persisted settings; TSX owns ephemeral view state (open dialogs, active tab, slider drag preview, input drafts). Mirrors of Rust state in TSX signals are read-only views updated by listeners/accessors, never a second writer.
- **Main thread never waits on mpv or disk**: all libmpv blocking calls, file scans, file encodings, and file I/O run on dedicated worker threads or NSH runtime `blocking(...)` tasks. UI event handlers enqueue work and return immediately.
- **Never invent an API**: TSX props and methods are verified against `.nsh/types` and official element docs before use; Rust NSH methods against the matching crate version source. Never silence type errors with `as any` or `@ts-ignore`.
- **Features built on `src/ui/`**: pages and overlays import styled controls from the app's styled layer (our `src/ui/` or the chosen community library `nsh-longbridge` — one coherent layer), styled with semantic theme tokens, never raw hex colors in feature code, and icons from one SVG family via `ui` `Icon` (never emoji or text glyphs like `▶` or `✕`).

---

## 2. Scope and Non-Goals

### 2.1 In scope for v1

- **Local files**: open via native open panel (multi-select), Finder drag-and-drop (files and folders), Finder file association / Open With (`openFiles`), and command-line positional arguments. Audio-only local files are accepted and playable (with transport and track controls; video area displays cover/status placeholder).
- **Local folders**: scan folder for supported video files (natural numeric-aware sort, hidden-file filtering per `folder_skip_hidden`, optional recursion with `dir_root` and `is_dir_recursive`), rotate sequentially within one cell, next/previous/random navigation, `list_end_action` behavior.
- **Playback engine**: libmpv only, in-process per cell. Software render callback path as guaranteed baseline; VideoToolbox hardware decode path added and made default-where-supported in Phase 2.8 with automatic fallback. Per-cell play/pause/stop, exact seek modes, frame step, speed (`0.2×`–`12×`), volume with cap (`100/150/200%`) and mute, A-B loop fragments and end actions, audio tracks/devices/external tracks/channel modes/delay/EQ/levelling/night mode, subtitle tracks/external subtitles/encoding/delay/styling, picture aspect/crop/ratio/anchor/shift/zoom/rotate/flip/transform/picture adjustments/deinterlace.
- **Grid layouts**: all six upstream `GridMode` values delivered across phases (`auto_rows`, `auto_cols`, and `fixed` in Phase 1; `auto_shapes`, `free`, and `mosaic` completed by Phase 3.1 — Phase 1 falls back cleanly with a notice for unimplemented modes), proportional row/column weights, draggable grid dividers, `rowspan`/`colspan` geometry, drag-and-drop tile rearrangement (`insert` vs `replace`), Single Mode (spotlight + side strip settings), named templates and grid structure editing (Phase 3).
- **Overlay & controls**: four size-adaptive overlay tiers (Full / Compact / Strip / Mini) with hysteresis, visibility and fade rules, seek bar with loop/bookmark/chapter marks, loading spinner and error details/reload UI, vertical right-side volume bar per upstream design.
- **Commands, menus, input**: one typed action/command system; native macOS application menu and per-cell context menus; keyboard shortcuts with `notEditing` behavior and persisted user overrides; graphical keyboard and mouse/trackpad gesture editors (Phase 3).
- **Data & persistence**: `.gpls` JSON v1 read/write and legacy `#GRIDPLAYER` read, relative path support, legacy field migrations, unknown-field preservation, global settings JSON with atomic writes, playlist `video_defaults` override precedence, recent files/playlists, unsaved-changes prompts (window close and Quit), bookmarks persistence and `.gpls` integration, local `.m3u` import/export (local path subset only).
- **macOS integration**: window bounds restoration and fullscreen, display sleep prevention (IOKit assertions), cursor auto-hide, hidden/minimized cell pacing and optional `pause_minimized`, Now Playing metadata and media keys, legacy GridPlayer `QSettings` settings importer (plist/ini), diagnostics Checkup & log/support bundle export, runtime i18n, signed/notarized non-sandboxed DMG distribution and update checking/release CI.

### 2.2 Explicitly Deferred / Out of Scope

Deferred items are documented so extension seams exist, but have **no implementation issues** in current milestones:

1. **Streaming and online URL playback**: `yt-dlp`, `streamlink`, web URL resolvers, local `stream_proxy` (m3u8/mpd rewriting, header/cookie injection, live DASH→HLS, `http_hls` wrapping), browser cookie extraction/keyring access, Deno/Node/QuickJS discovery for yt-dlp's `yt_dlp_ejs`, yt-dlp hot updates, IPTV/YouTube playlist URLs, and network retry/cache settings.
2. **SponsorBlock**: SponsorBlock in GridPlayer queries segments by **YouTube video ID** through `yt-dlp` (`utils/sponsorblock.py`); it has no meaning for arbitrary local files. The generic `TimeAhead` timer scheduler (§7.5) and seek-bar mark rendering (§9.4) are built as local features and would serve SponsorBlock later.
3. **Windows and Linux ports**: Win32 child-HWND airspace / layered-child hooks, Direct3D 11/12 interop, Windows SMTC and Job Objects, X11/Wayland selection, compositor presence checks, GTK `gpuView` readback behavior, glibc malloc arena tuning, Flatpak/Snap portals, MPRIS, AppImage/deb/rpm/Flatpak/Snap packaging.
4. **libVLC alternative engine and multi-process decoder isolation**: v1 commits to libmpv in-process (upstream `MPV.md` explicitly found decoder throughput, not GIL, is the bottleneck for MPV). If crash isolation is needed later, a native Rust worker-process helper + shared memory frames is the preferred design over Python `multiprocessing`.
5. **HDR passthrough**: NSH `gpuView` frame targets are 8-bit unsigned normalized sRGB (`Rgba8Unorm`/`Bgra8Unorm`). HDR/Dolby Vision content is tone-mapped to SDR by libmpv in v1.
6. **Mac App Store distribution and App Sandbox**: v1 ships non-sandboxed `.dmg` outside the App Store (like upstream). Sandboxed App Store distribution would require security-scoped bookmarks to reopen arbitrary local files stored in `.gpls` playlists.

---

## 3. Baselines, Toolchain, and Licensing

### 3.1 Version baselines

- **NSH CLI and Rust crates**: develop against the project-pinned `nsh` CLI (research host runs `nsh 0.10.1 (b799cb0)`). All `nsh-*` crates in `ext/player-core/Cargo.toml` — including target-only `nsh-platform-macos` and `nsh-gpu` — must match the exact version and source of `nsh-core` resolved for the app; the NSH host build rejects mismatched platform crate versions. Use exact `=x.y.z` pins where NSH generated hosts use `=<version>`.
- **Rust**: stable toolchain supporting edition `2024` (research host: `cargo 1.102.0`). `cargo test` runs in `ext/player-core` which carries its own empty `[workspace]` table per mixed-template convention (or documented workspace membership — pick the mixed template default).
- **libmpv minimum**: client API ≥ 2.2 (libmpv ≥ 0.37), checked at load time via `mpv_client_api_version()` using `((major) << 16) | minor` encoding cross-checked against upstream `mpv.py`.
  - Development machine baseline: Homebrew `mpv 0.42.0_1` providing `/opt/homebrew/lib/libmpv.2.dylib`.
  - Release baseline: pinned MPVKit macOS full-GPL build linked into one `libmpv` dylib (upstream uses MPVKit linked into one dylib for macOS 12+).
  - Version-specific capability probes use upstream's `abilities.py` approach (ask libmpv via `option-info`/capability probes rather than assuming features from version numbers alone; note `MPV.md` findings such as `deinterlace=auto` from 0.40 and GL fence leak in libmpv 0.40/0.41 fixed in 0.42).
- **macOS target**: macOS 14+ (matching upstream's current macOS floor); minimum deployment target and `LSMinimumSystemVersion` set consistently in packaging.

### 3.2 Licensing and attribution

- GridPlayer is licensed **GPL-3.0-or-later** and distributes a **full GPL build of libmpv** (upstream explicitly declined an LGPL libmpv split).
- NativePlayer derives from GridPlayer's domain logic, formats, tests, and (when ported) algorithms such as `aspect_calc`, `free_tiles`, and `.gpls` model rules. NativePlayer is therefore licensed **GPL-3.0-or-later**:
  - Root `LICENSE` contains the GPL-3.0 text; source files ported from upstream carry appropriate copyright attribution comments naming `vzhd1701/gridplayer` and GPL-3.0-or-later.
  - Release `.dmg` and GitHub Releases provide the corresponding complete source (the tagged repository commit) and identify the exact libmpv binary build, version, and corresponding source / build recipe (MPVKit tag and build script) per GPL obligations for linked GPL libraries.
  - Upstream translator credits are preserved in `docs/i18n.md` and the app's About / Translations view; generated translation dictionaries derived from GridPlayer catalogs are distributed under GPL-3.0.
  - NativePlayer uses its **own name, bundle identifier (`com.wade11s.nativeplayer`), and original application icon**, so users do not confuse it with upstream GridPlayer (and both apps can be installed side by side without sharing settings).

---

## 4. Upstream Architecture Review and Reusable Assets

### 4.1 What to reuse (specifications, algorithms, and test assets)

Upstream is larger than its reputation as a "small player": ~168,000 lines of own Python (including ~13,000-line vendored `vlc.py` and ~2,200-line `mpv.py`) across 412 files, plus ~143,000 lines of tests across 426 Python test files. Its `docs/` contain unusually candid engineering postmortems.

Assets to mine directly (at the pinned parity baseline commit):

| Asset | Location in upstream | How we use it |
|---|---|---|
| `.gpls` schema & migrations | `gridplayer/models/playlist.py`, `video.py`, `grid_state.py`, `overlay_rules.py`, `video_uri.py` | Exact JSON envelope, field names, defaults precedence, migration rules, path relativization (§6) |
| Picture geometry | `gridplayer/utils/aspect_calc.py` (~1,405 lines) | Port pure functions to Rust; verify with ≥500 generated input/output golden cases (§7.10, §11.2) |
| Grid layout & free tiles | `gridplayer/player/managers/grid.py`, `gridplayer/utils/layout/free_tiles.py`, `utils/cell_map.py` | Extract pure layout rules into Rust geometry modules; golden replay tests (§9.3, #10, #25) |
| libmpv lifecycle & render knowledge | `gridplayer/mpv_player/player.py`, `renderer.py`, `abilities.py`, `subtitles.py`, `audio_effects.py`, `deinterlace.py` | Thread/lock rules, SW format and `vf` filter strings, delay unit conversions, subtitle scale math, probe pattern |
| Time prediction (`TimeAhead`) | `gridplayer/widgets/video_block_time_ahead.py` | Frame-precise loop/mark scheduling independent of 200 ms time reports (§7.5) |
| Findings docs | `docs/findings/MPV.md`, `MPV_PERFORMANCE.md`, `MPV_DIRECT_CRASHES.md`, `OVERLAY.md`, `VLC.md`, `VLC_WAITS.md`, `KNOWN_ISSUES.md` | Read **before** implementing each subsystem; encode "Turned down" and "Found" items as requirements |
| Architecture critique | `docs/reviews/ARCHITECTURE_REVIEW.md` | Explains upstream's structural debt (see §4.2) |
| Tests & real-app scenarios | `tests/test_*.py` (~350 unit test files) and `tests/real_app/scenarios/*.py` (~75 scenario modules) | Fixture generators and manual/semiautomated acceptance scenario checklists (§11.5) |
| Translations | `gridplayer/resources/translations/*.qm` and `params/languages*.py` | Runtime i18n dictionaries via `lconvert` → `.ts` XML → filtered JSON (P3.4, #28) |

### 4.2 What NOT to port structurally

Upstream's own architecture review (`docs/reviews/ARCHITECTURE_REVIEW.md`) identifies structural problems that a rewrite must **not** copy:

- **`Player` hand-wiring 32 managers and 116 string signal connections**: Qt slot connection order becomes implicit behavior, typos fail only at runtime, and features touch 5–13 files.
  - **NativePlayer replacement**: a typed Rust playback engine owning sessions (`PlayerSession`) with explicit modules (`engine`, `playlist`, `layout`, `geometry`, `settings`, `bookmarks`, `sync`) and a single typed command/action entry (`ActionId` + `Target` in TSX mapped to typed Rust commands). Cross-cell coordination goes through one `SyncCoordinator` in Rust with origin tags, never signal chains.
- **Flat, untyped string command namespace (`ctx.commands`) and `[ALL]` signal-per-command**: replaced by typed commands with explicit target (`Cell(id)`, `Active`, `All`) (§5.5).
- **Settings as two global singletons mutated through multiple signal families**: replaced by one Rust `SettingsStore` (persisted state owner) plus explicit `playlist_overrides` map (upstream `PlaylistSettings._overrides` concept made first-class and tested).
- **Import-time string translation**: forbidden (P3.4). All labels resolve through `t()` at render/menu-build time.
- **Event-filter order defined by position in a list of manager names**: not needed in NSH; pointer/key events are handled by declarative view hierarchy and explicit gesture handlers with documented precedence.

### 4.3 Upstream pitfalls encoded as requirements

These are verified upstream lessons that NativePlayer MUST respect by default (not rediscover):

1. **Threading with libmpv**:
   - GUI thread never waits on mpv; render thread never waits on mpv core.
   - Every command sent to mpv takes one session lock (upstream `_telling`) and checks `_is_closing` **inside** that lock, because termination frees the handle immediately while mpv's internal threads may still be winding down.
   - Shutdown order: stop drawing → free render context on render thread → `mpv_terminate_destroy` on another thread. Cleanup of a stuck render thread has a bounded timeout (upstream waits 5 s then abandons rather than freezing the app).
2. **Software render pixel format & zimg**:
   - With zimg available, upstream renders `"bgra"`; zimg leaves byte 4 as `0` (which upstream handles via opaque painting). Our wgpu shader forces alpha = `1.0` (or uses opaque color output) so byte 4 can never make the picture transparent.
   - Without zimg (e.g. MPVKit builds on macOS), libmpv's OSD/subtitle renderer fails on `"bgra"` (`osd: Failed rendering OSD`) and works with `"bgr0"` (libswscale fills the fourth byte). Format choice is probed at startup via `has_zimg` (§7.4).
3. **Hidden cells must still drain mpv's frame queue**:
   - Do NOT simply stop calling `mpv_render_context_render` when a cell is hidden (Single Mode non-strip cells, minimized window): mpv's internal render queue backs up and playback/audio timing stalls.
   - Call `mpv_render_context_render` with `MPV_RENDER_PARAM_SKIP_RENDERING = 1` and `block_for_target_time = 0` (upstream `SoftwareRenderCalls.skip()`), and resume real drawing within ~50 ms of becoming visible.
4. **Rotation/flip and subtitles (render-path dependent)**:
   - libmpv's **software renderer ignores `video-rotate` and shaders** (`player.py` line ~113). On the SW path, turn and flip must be applied via `vf` filters before OSD subtitles render (`lavfi=[transpose=clock]` etc., §8.4).
   - Painting/flipping final rendered pixels flips subtitles too. Never flip final CPU pixels in our wgpu shader if subtitles are already burned into the frame.
5. **Fast seek trap**: `relative+keyframes` seek forward can jump back to `0` when there is no following keyframe (`MPV.md` "Turned down"). Port upstream's corrected seek guard (`SeekAim` logic in `player.py`) (§7.6).
6. **Short loops and time-report cadence**: mpv time reports arrive roughly every 200 ms (upstream `TIME_REPORT_MS = 200`); VLC's 250–500 ms notes are irrelevant since VLC is out of scope. Loop ends cannot rely on the next report; use `TimeAhead` (§7.5). Intervals under ~170 ms have upstream-documented edge cases that P2.1 tests explicitly.
7. **Overlay compositing rules**: never use opaque-window or alpha-hack workarounds (upstream tried and removed them). Keep volume as a vertical bar on the right; keep Next/Previous buttons stationary while next item loads; compute buffering spinner from time standing still while playing (1 s), not from a spinner-in-settings toggle (§9.4).
8. **Resize quiet period**: pushing render target size changes continuously during divider drags causes frame tearing/lag; apply upstream's 150 ms quiet-period debounce to expensive render buffer reallocation while stretching/fitting the last frame live (§8.5).
9. **Library loading is lazy**: finding a dylib takes ~1 ms, loading it 7–94 ms. Only load libmpv on first video open (or on diagnostics probe), never at import time of unrelated modules (§7.1).
10. **Exit budget**: NSH `Application.on("quit")` listeners' returned promises are awaited for at most **200 ms total**, and cannot keep the app running. Engine shutdown on quit must be non-blocking in that hook (background teardown threads continue or OS reclaims process) (§7.3).

---

## 5. System Architecture

### 5.1 Process and crate topology

Single native macOS process for the player, plus libmpv worker threads per cell:

```text
NativePlayer.app (one macOS process)
├── NSH native engine (AppKit NSViews on main/UI thread)
│   ├── Main window (Window) — native menu bar + TitleBar + Grid canvas
│   └── Secondary panel windows / Dialogs (Parameters inspector, Settings, Bookmarks…)
├── QuickJS VM(s) running TSX (reactive UI state & composition only)
│   └── Imports typed Rust bindings from specifier "player-core"
└── Rust crate ext/player-core (#[native_module("player-core")])
    ├── Engine singleton (OnceLock<Engine>) — survives TSX HMR
    │   ├── SyncCoordinator (cross-cell pause/rate/seek/view coordination)
    │   ├── BTreeMap<CellId, Arc<PlayerSession>> (one libmpv handle per cell)
    │   ├── SettingsStore (settings.json atomic persistence + playlist_overrides)
    │   └── BookmarkStore, RecentListsStore
    ├── Renderers registered via registry.gpu_renderer("nativeplayer/video", ...)
    │   └── GpuRenderer implementations (SW texture upload / Phase 2.8 Metal+IOSurface)
    ├── NativeComponent registration (optional helper views, if ever needed)
    ├── Platform macOS services (NSOpenPanel/NSSavePanel, IOKit power assertions,
    │   NSCursor, MPNowPlayingInfoCenter/MPRemoteCommandCenter, NSFileManager trash, MediaPlayer)
    └── Playlist codec (.gpls JSON v1, legacy #GRIDPLAYER, migrations, relative paths)
```

Key topology rules:

- **No Python sidecar, no Qt, no embedded web runtime for playback.** Streaming is out of scope (§2.2), so the entire app is one Rust binary embedding NSH and loading `libmpv.2.dylib` dynamically.
- **TSX entry imports `player-core`** via the bare specifier registered by `#[native_module("player-core")]` (listed in `nsh.json` `"dependencies": { "player-core": { "path": "ext/player-core" } }`).
- **Rust crates in `ext/`**: keep one primary crate `ext/player-core` for v1. Split additional crates only if compile times or subsystem independence genuinely justify it (each needs its own `#[native_module]` and `nsh.json` entry). Note `#[native_components(macos)]` and `gpu_renderer` registrations live at the crate root or `#[native_module]` function as appropriate — verified on NSH 0.10.1 that `ext/` crates' `#[native_components]` are collected by generated hosts (`app_components` calls `__nsh_native_components_macos` on `app_<crate>`).

### 5.2 Repository layout

Planned root layout (created progressively from Phase 0.1 onward):

```text
NativePlayer/
├── LICENSE                      # GPL-3.0
├── README.md                    # Overview, quick start, links to SPEC and tracker
├── DESIGN.md                    # Visual language, semantic tokens, motion tokens, per-screen motion inventory
├── CHANGELOG.md                 # Keep-a-Changelog (Phase 3.8; can start earlier)
├── nsh.json                     # Mixed manifest (no "rust" root entry; "dependencies" -> ext/player-core)
├── nsh.lock
├── tsconfig.json
├── .cargo/
│   └── config.toml              # Target rpath rustflags (added/verified in P3.7)
├── App.tsx                      # Window mount, root providers, Menu.setApplicationMenu, keymap owner
├── App.test.tsx                 # Headless smoke/integration tests
├── locales/                     # nsh/i18n locale dictionaries + manifest.json (P1.9 basic, P3.4 full)
├── src/
│   ├── ui/                      # App's styled control layer wrapping nsh/base (or nsh-longbridge if adopted)
│   ├── runtime/                 # Typed Rust accessor acquisition (once at module scope), action manifest, dispatch
│   └── features/
│       ├── grid/                # GridCanvas, VideoCell, EmptyCell, grid lines & drop previews
│       ├── cell/                # VideoOverlay (4 tiers), volume bar, seek bar + marks, error/loading views
│       ├── menus/               # Context menu builder & menu item mappers
│       ├── parameters/          # Parameters window tabs: Playback / Audio / Subtitles / View
│       ├── settings/            # Settings dialog + keymap/gesture editors (P3.3)
│       ├── bookmarks/           # Bookmark dialogs / library manager
│       ├── playlist/            # Cell playlist view and list tools
│       ├── diagnostics/         # Checkup & support bundle UI (P3.6)
│       └── update/              # Update notice UI (P3.8)
├── ext/
│   └── player-core/
│       ├── Cargo.toml           # nsh-core, nsh-base, nsh-gpu, target nsh-platform-macos, libloading, serde, etc.
│       └── src/
│           ├── lib.rs           # #[native_module("player-core")] and #[native_components(macos)] if used
│           ├── ffi/             # Minimal client.h / render.h FFI bindings via libloading
│           ├── engine/          # Engine, PlayerSession, command queue, SyncCoordinator, TimeAhead
│           ├── render/          # SwRenderSource, VideoGpuRenderer (wgpu), HW renderer (P2.8)
│           ├── playlist/        # .gpls model, migrations, legacy parser, relative paths
│           ├── geometry/        # Picture aspect/crop/shift/scale math, grid layout, free_tiles (P3.1)
│           ├── media/           # Local scanner, natural sort, list/folder navigation, external track discovery
│           ├── settings.rs      # Global settings store & overrides & import mapping
│           ├── bookmark.rs      # Bookmark library and .gpls integration
│           └── platform/
│               └── macos/       # panels.rs, power.rs, cursor.rs, media_session.rs, trash.rs, keymap_utils
├── packaging/                   # mpvkit.lock.json, fetch/audit/package scripts, entitlements, icon (P3.7)
├── scripts/                     # parity exporters, make_test_media.sh, package_macos.sh, i18n converter
├── tests/                       # fixtures (.gpls, legacy plists, golden JSON), scenarios checklists
└── docs/
    ├── SPEC.md                  # This document (canonical spec)
    ├── decisions/               # ADRs (0001 pipeline, 0002 loop mechanism, 0003 update strategy)
    ├── spike/                   # Spike benchmark & verification notes (P0.3, P0.4)
    ├── benchmarks/              # Phase 2.8 benchmark reports
    └── i18n.md                  # Key convention, regeneration, attribution
```

### 5.3 State ownership and HMR survival

| State | Single owner | Where it lives | How TSX observes |
|---|---|---|---|
| libmpv handles, open files, transport state, position/duration, tracks | Rust engine | `PlayerSession` in module-level `Engine` (`OnceLock`) | `Signal` accessors (`Signal<T>` from `cx` functions) and/or typed listener callbacks mirroring into TSX signals |
| Loops, `TimeAhead` timers, seek/step queues, sync offsets, `SyncCoordinator` locks | Rust engine | `PlayerSession` + `SyncCoordinator` | Updated fields in session state snapshots |
| Grid `GridState` (mode, rows/cols, weights, cells, `video_order`, `tiles`, locks) | Rust engine | `PlaylistDocument` / `Engine.grid_state` | Reactive `Signal<GridSnapshot>` |
| Playlist `video_defaults` overrides (`PlaylistSettings` overrides) | Rust engine | `SettingsStore.playlist_overrides` | Included in effective settings snapshot |
| Persisted global settings | Rust `SettingsStore` | `settings.json` on disk | `Signal<SettingsSnapshot>`; TSX writes only via `settings_set` commands |
| Active cell id / last-interacted cell | TSX UI store (or Rust UI-context state — pick TSX UI store for selection chrome; pass explicit `cellId` into engine commands) | `src/runtime/store.ts` signal | Local signal; cleared/reassigned deterministically when target closes |
| Open/close of dialogs, active tab in Parameters, text field drafts, slider `scrubbing` flag | TSX | Local component/page `signal(...)` | Local bindings |
| Screen navigation/dialog stack | TSX | Local signal | Local bindings |

HMR rules:

- **Engine and sessions live in Rust globals, not in `#[class]` instances held by TSX components.** In TSX hot reload, component instances and their owned resources are torn down; if an mpv handle belonged to a TSX component or a `#[class]` owned by it, hot reload would stop playback.
- `gpuView` elements are recreated or rebound on hot reload as UI elements, but must attach to the existing `PlayerSession` by `cell_id` prop and keep rendering its latest frames. `PlayerSession` outlives any individual `gpuView` mount.
- Rust `Signal` accessors returned to TSX are obtained **once** per store module scope (`const cellStates = await Engine.cellStates();` or initialized in a store init function called once) and never called repeatedly inside JSX render paths (`mixed.md` warns each call creates a Rust effect living until released). TSX observes updates one JS turn after Rust sets the signal.

### 5.4 Rust–TSX bridge contract

Four bridge shapes are used deliberately (never JSON-string-RPC-everything by default where typed bindings exist):

1. **`#[module]` synchronous pure functions**: small pure calculations, formatters, validation (e.g. `validate_aspect_ratio(text)`), keystore/migration helpers. Must not perform blocking I/O or mpv waits (NSH synchronous module calls run inside the TS call without `cx` or reactive graph access).
2. **`#[module]` `async fn` functions**: user intents that perform I/O, panel presentation, mpv commands returning results, screenshot jobs, or playlist file read/write. TSX sees `Promise<T>`. Use `blocking(...)` for blocking filesystem/panel/codec work and handle `Abort` / stale-result tokens on callers (`resource(...)` or explicit generation checks after `await`).
3. **Reactive state (`cx: &mut ModuleCx -> Signal<T>`)**: coarse lists/rosters and per-cell view snapshots. Design rule:
   - Keep `time-pos` progress updates out of a single monolithic signal that invalidates every text node in the window; prefer per-cell signals or per-cell entries read narrowly so one cell's 5 Hz tick only re-runs that cell's time/slider bindings.
   - Smooth visual scrubber progress (optional) uses `AnimatedValue` / `AnimatedRef` bridges so native animations run without JS per frame; numeric text still updates on the 200 ms cadence.
4. **`gpuView` components**: props (`cellId`, geometry transform uniforms, visibility flag) cross as JSON scalars/objects via `set_prop`. Pixel buffers never cross as JSON. Commands back from renderer use `GpuFrame::emit` / `on<Name>` events sparingly (not per video frame for position — position comes from mpv property observations on the engine event thread, not the render loop).

Payload conventions:

- Times in Rust state snapshots cross to TSX as integer milliseconds (`position_ms`, `duration_ms`, `loop_start`, `loop_end` nullable) matching upstream `Video.current_position` / `loop_start` / `loop_end` units, with explicit `/ 1000.0` only at libmpv property boundaries that take seconds (`time-pos`, `audio-delay`, `sub-delay`).
- All exported structs derive `serde` with `#[serde(rename_all = "camelCase")]` **for Rust↔TS bridge DTOs** so TSX uses idiomatic camelCase, while `.gpls` file models keep **exact snake_case** field names matching upstream `Video`/`Playlist` JSON. Do not mix the two serde naming policies in one struct: define explicit file-format structs vs bridge view DTOs (clean separation, prevents accidental snake_case in TS props or camelCase in `.gpls`).

### 5.5 Action and command model

One command pipeline serves overlay buttons, application menus, context menus, keyboard shortcuts, and gestures:

```text
Trigger (Menu onSelect / Menu.popup onSelect / keymap.bind / Gesture / Button onPress)
  → dispatchAction(actionId, { contextCellId })          (TSX runtime/actions.ts)
      ├── Checks isEnabled(state, target)                (disabled guard applies to shortcuts too)
      ├── Resolves Target:
      │     "contextCell" → cell under pointer/right-click
      │     "active"      → Active Cell
      │     "all"         → all open loaded cells
      │     "none"        → app-level (open file dialog, settings, window fullscreen)
      └── Calls typed Rust #[module] engine command(s) with explicit target CellId list
            → SyncCoordinator (if cross-cell) → PlayerSession command (locked, closing-checked)
```

- **Action manifest entry**: `id` (stable string, matching upstream action name where action corresponds), `title` (English source string passed to `t()` at build time), `category`, `defaultKeys` (upstream default key sequence(s) mapped to NSH keystroke syntax), `repeat` (`true` for hold-to-seek/volume), `when` (`"notEditing"` for transport/edit keys), `menuPlacement`, `isEnabled`, `isChecked`, `run`.
- **Target semantics**: right-click context menus pass `contextCellId` and commands from that menu operate on that cell explicitly (document and test that right-clicking cell B while cell A is active never changes cell A by accident). Menus in the top menu bar operate on `Active Cell` (or `All` for explicitly global commands like Pause All / Grid layout).
- **No string-to-signal routing**: TSX never emits string event names into a global bus to find handlers. All playback commands enter `player-core` directly through typed functions.

### 5.6 `MediaSource` seam for future streaming

The engine loads media through one Rust struct:

```rust
pub struct MediaSource {
    pub uri: String,                       // local: file:// URI (canonical encoding); future: https:// direct URL
    pub options: Vec<(String, String)>,    // per-file mpv options; local: usually empty; future: http-header-fields, etc.
}
```

- `loadfile` is always issued in array/argv command form (`["loadfile", uri_or_path, "replace"]` or explicit mpv option object per verified `mpv_command_node` API) — never concatenated shell-like strings.
- libmpv itself plays both local files and direct URLs. Streaming complexity in GridPlayer is **resolution of page URLs into direct media streams plus headers/proxy**, which is intentionally deferred (§2.2). Adding streaming later means writing an external resolver that produces `MediaSource` values (and optionally running a local HTTP proxy for manifests) — `PlayerSession`, renderers, loops, sync, and overlays remain unchanged.
- For v1, `MediaSource` only accepts local file URLs/paths; non-`file` network URLs at intake produce a friendly notice and are not passed to mpv.

---

## 6. Data Model and File Format Specifications

### 6.1 `.gpls` JSON v1 envelope and encoding

Verified against `gridplayer/models/playlist.py`:

- **Format identifiers**: `FORMAT_ID = "gridplayer-playlist"`, `FORMAT_VERSION = 1`.
- **Envelope keys**:
  - `"format"` (string, required — must equal `"gridplayer-playlist"`, else invalid playlist).
  - `"version"` (optional integer): omitted means `1` (not "latest"). Reject with invalid-playlist error if value is boolean, non-integer, or `< 1`. Reject with **UnsupportedPlaylistVersion** error (`"Playlist format version {version} is not supported"`) if `> 1`.
  - `"settings"` (**optional object — OMITTED entirely when empty**: `Playlist().dumps()` produces exactly `{\n  "format": "gridplayer-playlist",\n  "version": 1\n}\n` with no `"settings"` key — verified by running upstream oracle; on read absent/`None` → `{}`): serialized playlist parameters from `Playlist` fields **excluding** `videos`, `bookmarks`, `lists`, and `snapshots` (upstream `_params_data` uses `model_dump(exclude_none=True, exclude={"videos","bookmarks","lists"})` — `Playlist`'s scalar settings fields default to `None`, so only explicitly present non-null fields appear — and moves `snapshots` to top level when non-empty and `grid_state` via `_grid_state_data()` (§6.3); on read upstream explicitly pops `videos`/`snapshots`/`bookmarks`/`lists` out of `settings` so they are never read from inside `settings`). `"settings"` contains keys such as:
    - `"grid_state"`: object (upstream `GridState` fields, §6.3).
    - `"window_state"`: optional `WindowState` (NamedTuple, array form — §6.3).
    - `"video_defaults"`: optional object of playlist-level video default overrides (§6.4).
    - `"seek_sync_mode"`, `"view_sync"`, `"pause_sync"`, `"rate_sync"`, `"bookmarks_shared"`, `"seek_step_short"`, `"seek_step_medium"`, `"seek_step_long"`, `"zoom_step"`, `"zoom_proportional"`, `"folder_skip_hidden"`, `"folder_max_entries"`, `"shuffle_avoid_open"`, `"single_mode_strip"`, `"single_mode_strip_side"`, `"single_mode_crop"`, `"show_grid_lines"`, `"grid_line_snap"`, `"overlay_*"` fields, `"unsaved_changes"`, `"save_window"`, `"save_position"`, `"save_state"`, `"save_paths_relative"`, `"save_all_settings"`, `"drop_action_internal"`, `"drop_action_external"`, `"add_mode"`, etc. (all nullable on read; absent uses `SettingsStore` defaults).
  - `"videos"` (optional array of video objects): each object contains `"uri"` plus `Video` fields. Defaults apply via §6.4 when fields are absent.
  - `"bookmarks"` (optional array of `FileBookmarks` objects: each `{ uri, bookmarks: [...] }` — verified in `_file_bookmarks_data` with `uri` written via `_dump_uri`).
  - `"lists"` (optional array of `MediaList` objects for linked cell lists; local subset supported semantically, all fields preserved for round-trip). Linked items are serialized via upstream `lists_as_saved()` / `linked_items` rules — P1.2 implements local list round-trip and tests with fixtures.
  - `"snapshots"` (optional object mapping stringified integer indices → `Snapshot { grid_state, videos }`).
- **Encoding and formatting**:
  - Read: UTF-8 with optional leading BOM tolerated (`utf-8-sig` / `.lstrip("\ufeff")`). Leading whitespace allowed.
  - Write: UTF-8 **without** BOM, non-ASCII characters unescaped (`ensure_ascii=False` equivalent in `serde_json` — note `serde_json::to_string_pretty` writes UTF-8 non-ASCII unescaped by default; verify indentation is **2 spaces** — `serde_json` `PrettyFormatter::with_indent(b"  ")` is required because serde_json default pretty indent is 2 spaces — confirm in test) and a trailing newline (`"\n"`).
  - File write is atomic: write `<filename>.tmp-<pid>` in the same directory and rename over destination (preserving filesystem atomic rename semantics).

Example verified `.gpls` v1 playlist (local paths are **plain path strings**, not `file://` URLs — see `uri` rules below):

```json
{
  "format": "gridplayer-playlist",
  "version": 1,
  "settings": {
    "grid_state": {
      "mode": "fixed",
      "rows": 2,
      "cols": 2
    },
    "save_paths_relative": true,
    "video_defaults": {
      "muted": true,
      "rate": 1.0
    }
  },
  "videos": [
    {
      "id": "11111111-1111-4111-8111-111111111111",
      "uri": "../videos/Clip A.mp4",
      "current_position": 12500,
      "loop_start": 5000,
      "loop_end": 15000,
      "end_action": "loop_file",
      "cell_view_mode": "fit",
      "volume": 0.8,
      "is_muted": true,
      "rate": 1.0
    }
  ]
}
```

**`uri` and `FilePath` exact rules (verified by running upstream):**

- **`_dump_uri` on save**: if `uri` is a `str` containing `"://"` it is written verbatim (`http://...`, `https://...`); otherwise (`Path` or plain string local path) it is written as a **plain POSIX path string** — `relativize_uri` (`os.path.relpath` with `.as_posix()`, e.g. `"../videos/Clip A.mp4"`) when `save_paths_relative` and absolute path and `base_dir` given, else `str(uri)`. **Not** `file://` URLs.
- **`parse_uri` on load** (`models/video_uri.py`): if `"://" in uri` → return string as-is; otherwise `Path(uri)` — if relative and `base_dir` given, return `Path(os.path.normpath(base_dir.absolute() / path))` (**`normpath` collapses `..` WITHOUT `resolve()`, so symlinks stay portable**), else `path.absolute()`.
- **`VideoURI` type = `str | AbsoluteFilePath`** where `AbsoluteFilePath` is `pydantic.FilePath` (validates **file exists on disk**!). Consequences:
  - `Path` inputs (all plain paths, relative or absolute) go through `FilePath` existence validation.
  - Strings containing `"://"` (including `file://...` strings!) stay `str` and do **not** undergo `FilePath` existence check.
  - Per-entry failures in `_parse_json_videos` are caught, logged, and **skipped**.
- **Missing local file handling (`_video_on_its_list`)**: when `Video(**video_args)` fails `ValidationError` (e.g. file missing from disk), upstream **retains the video if and only if** `video_args` has a `list_id` whose string form exists in loaded `lists` (`uri` is a `Path` and `str(list_id)` in `lists` — it builds `Video` with `uri` as string and reassigns `video.uri = path` so the cell survives to continue along its list). Otherwise the missing local file is **dropped at load time**. (NativePlayer shows a clear non-blocking notice and preserves skipped raw records on save — see §6.7 so an unplugged drive never causes playlist data loss.)
- **Unknown/extra fields**: upstream `Video` and `Playlist` use Pydantic default `extra="ignore"` — unknown keys are **silently dropped** on load/dump (verified: `model_extra` is `None`). NativePlayer preserves unknown keys on round-trip (§6.7).

### 6.2 Legacy `#GRIDPLAYER` format

Upstream `.parse` dispatches non-JSON text to `_parse_legacy` (`playlist.py`). Support **read-only** in P1.2; always save as JSON v1.

Rules (from `_parse_legacy`, `_parse_params`, `_parse_videos`):

- Strip blank lines (upstream `[pl.strip() for pl in playlist_txt.splitlines() if pl.strip()]`). First non-empty line must be `#GRIDPLAYER` (else invalid).
- `#P:{json}` lines (`line.startswith("#P:")`): parse JSON payload `line[3:]` via `Playlist.model_validate_json` — upstream uses `next((model_validate_json(c[3:]) for c in playlist_in if c.startswith("#P:")), cls())`, so the **FIRST `#P:` line wins** (and if that first one raises `ValidationError`, `parse` raises — verify oracle/tests).
- `#V{index}:{json}` lines (`line.startswith("#V")`): `line[2:]` split once on `:` into integer index and JSON object; map index → per-video parameter dict (`_parse_video_params`).
- Non-empty lines **not** starting with `#`: video URI/path strings in file order (`_parse_video_paths`). Zip by enumeration index `idx` with `#V{idx}` param maps, resolve `uri` via `parse_uri(uri, base_dir)` and defaults via `Video` rules.
- Per-entry validation failures log and skip that video rather than failing the entire file (matching upstream `try: Video(...) except ValidationError`).

### 6.3 Verified enum values and special JSON shapes

All string enums in `gridplayer/params/static.py` inherit `AutoName(Enum)` where `_generate_next_value_` returns `name.lower()`. Verified values:

| Enum | Exact string values |
|---|---|
| `GridMode` | `auto_rows`, `auto_cols`, `auto_shapes`, `fixed`, `free`, `mosaic` |
| `VideoCellViewMode` | `fill`, `fit`, `stretch` |
| `VideoEndAction` | `loop_file`, `next_file`, `previous_file`, `shuffle_file`, `pause`, `stop`, `close` |
| `VideoInitialState` | `playing`, `paused`, `stopped` |
| `SeekSyncMode` | `disabled`, `percent`, `timecode` |
| `VideoTransform` | `rotate_90`, `rotate_180`, `rotate_270`, `hflip`, `vflip`, `transpose`, `antitranspose`, `none` |
| `VideoDeinterlace` | `auto`, `on`, `off` |
| `OverlayShow` | `pointer`, `always`, `never` |
| `DropAction` | `insert`, `replace` |
| `ListEndAction` | `start_over`, `pause`, `stop`, `close` |
| `UnsavedChangesMode` | `ask`, `discard`, `auto_save_discard`, `auto_save_ask` |
| `SeekPrecision` | `exact`, `exact_marks`, `fast` |
| `VideoAnchor` | `center`, `top`, `bottom`, `left`, `right`, `top_left`, `top_right`, `bottom_left`, `bottom_right` |
| `FolderKinds` | `same`, `videos`, `music`, `pictures`, `videos_music`, `videos_pictures`, `music_pictures`, `everything` |
| `PictureScaling` | `smooth`, `pixelated` |
| `TileResize` | `fit`, `keep` |
| `AudioChannelMode` | `unset`, `stereo`, `rstereo`, `left`, `right`, `dolbys`, `headphones`, `mono` |
| `AudioTrackMode` | `default`, `preferred`, `disabled` (plus explicit `audio_selection` model objects — see below) |
| `SubtitleTrackMode` | `disabled`, `preferred`, `default` (plus explicit `subtitle_selection` model objects) |
| `ListFailAction` | `show_error`, `play_next` |
| `AddMode` | `cell_each` (default), `one_cell`, `cell_per_file`, `ask` |
| `StripMode` | `off`, `swap`, `fixed` |
| `StripSide` | `auto`, `right`, `left`, `bottom`, `top` |
| `VideoDeinterlaceMode` | `auto`, `discard`, `blend`, `mean`, `bob`, `linear`, `x`, `yadif`, `yadif2x`, `phosphor`, `ivtc` |
| `Levelling` | `off`, `light`, `strong` |

Other verified constants (`params/static.py`):

- `MIN_SCALE = 1.0`, `MAX_SCALE = 10.0`
- `MIN_RATE = 0.2`, `MAX_RATE = 12`
- `MIN_AUDIO_DELAY_MS = -60000`, `MAX_AUDIO_DELAY_MS = 60000`
- `MIN_SUBTITLE_DELAY_MS = -300000`, `MAX_SUBTITLE_DELAY_MS = 300000`
- `VOLUME_MAXIMUMS = (100, 150, 200)`, `VOLUME_PERCENT = 100`

Special Pydantic JSON serialization shapes:

- **`VideoCrop`**: `NamedTuple(Left, Top, Right, Bottom)` (ints; semantic unit — pixels vs percentage — verified from `aspect_calc.py` and crop tests). Pydantic `model_dump(mode="json")` serializes `NamedTuple` as a **JSON array of 4 numbers** `[left, top, right, bottom]`, NOT an object. Rust representation: tuple struct `[i32; 4]` or custom serde that accepts the 4-element array (and optionally object with capitalized keys defensively on read, though only array is written by upstream). Confirm via golden fixture in #8.
- **`WindowState`**: `NamedTuple(is_maximized: bool, is_fullscreen: bool, geometry: str)` → **3-element JSON array** `[is_maximized, is_fullscreen, geometry]`. `geometry` is Qt's encoded window geometry byte string (base64/hex string — Qt-specific opaque blob): NativePlayer never decodes it; it round-trips the string unchanged and uses NSH `restoreBounds` for live window placement (§10.2).
- **UUIDs**: `Video.id` (`UUID4` default `uuid4`) and `list_id` serialize as lowercase hyphenated strings; `GridCell.video_id` is `str`. Rust uses `uuid` crate (`Uuid` with `serde` feature) or validated strings.
- **Color**: `pydantic_extra_types.color.Color` serializes in JSON mode to **CSS named color string when exact match, else hex** (verified by oracle: `"#ffffff"` → `"white"`, `"#ff0000"` → `"red"`). Rust `Color` should accept named colors and hex/rgb strings on read (store string transparently and preserve input form losslessly); oracle tests comparing `expected_dumps_json` should compare colors semantically or use canonical named inputs so named-color normalization doesn't produce false mismatches.
- **Audio/Subtitle selection (`audio_selection`, `subtitle_selection`)**: tagged `"kind"` JSON objects (verified by oracle): `{"kind": "default"}`, `{"kind": "preferred"}`, `{"kind": "disabled"}`, and `{"kind": "external", "file": "<path string>", "track": <int, default 0>}` — `file` resolved/relativized via `parse_uri`/`_dump_uri` with `base_dir`.
- **`Bookmark` JSON shape**: `{"time_ms": <int, required>, "name": <str|null>, "color": <str|null>}` (`models/bookmark.py`, verified).
- **`GridState` fields** (from `models/grid_state.py`):
  - `mode` (`GridMode`), `is_fit` (bool), `is_match_shapes` (bool), `crop` (int), `is_reordered` (bool), `is_linked` (bool), `size` (int), `rows` (int), `cols` (int), `preallocate` (bool), `tile_resize` (`TileResize`: `fit`/`keep`), `tile_crop` (int).
  - `cells`: array of `GridCell { video_id: string, row: int, col: int, rowspan: int = 1, colspan: int = 1 }`.
  - `video_order`: array of `string` (video UUIDs).
  - `sizes`: object mapping video id string → integer size step (Fit Shapes).
  - `col_weights`: array of floats; `row_weights`: array of floats; `line_weights`: array of float arrays.
  - `strip_share`: float or null (Single Mode strip share).
  - `tiles`: array of `GridTile { video_id: string, box: [left, top, right, bottom] floats }`; `page_shape`: float|null; `page_height`: float|null.
  - `locked_tiles`: array of strings; `locked_homes`: array of `LockedHome { video_id: string, box: [4 floats], page: [floats] }`.
  - `is_tiles_as_placed` has `exclude=True` in upstream — **never written** to `.gpls` and defaults true in memory on load.
- **`shift` (`VideoShift`)**: NamedTuple serialized as **2-element JSON array `[x, y]`** (verified by oracle: default `[0, 0]`, input `[15, -25]` → `[15, -25]`; video pixels per docstring).
- **`GridState` dump filtering** (`_grid_state_data()`): dumps with `exclude_none=True`, then removes every attr in `GRID_STATE_ATTR.values()` that is **not in `state.model_fields_set`** (only explicitly present grid settings stored — inherited ones omitted so next load uses global settings); removes `cells`/`video_order` if empty and `sizes`/`tiles`/`locked_tiles`/`locked_homes`/`col_weights`/`row_weights`/`line_weights` if empty; omits `grid_state` from `settings` if resulting dict is empty. In Rust, track explicitly-present `GridState` setting attrs (or `Option<T>` with `skip_serializing_if` driven by presence) to match oracle round-trips.
- **`Video` complete exact field list** (73 fields — introspected from real `Video.model_fields`; use these exact names, never non-existent variants like `audio_delay` or `external_audio_autodiscover` which upstream silently ignores!):
  `id`, `uri`, `title`, `color`, `current_position`, `loop_start`, `loop_end`, `sync_offset_ms`, `end_action`, `picture_time_sec`, `is_dir_recursive`, `folder_kinds`, `dir_root`, `list_id`, `list_index`, `list_end_action`, `list_fail_action`, `list_fail_wait_sec`, `read_as_list`, `http_headers`, `is_start_random`, `rate`, `cell_view_mode`, `aspect_ratio`, `is_muted`, `playback_state`, `scale`, `is_zoom_to_cursor`, `picture_scaling`, `crop`, `crop_ratio`, `anchor`, `shift`, `is_shift_past_edges`, `volume`, `volume_max`, `transform`, `deinterlace`, `deinterlace_mode`, `picture`, `stream_quality`, `quality_adapt_delay_sec`, `network_retry_mode`, `network_retry_times`, **`auto_reload_timer_min`**, `video_track_id`, `audio_selection`, `audio_channel_mode`, **`audio_delay_ms`**, `audio_effects` (nested `AudioEffects` struct from `models/audio_effects.py` — inspect exact fields in code for serde round-trip), `audio_languages`, `audio_device`, `external_audio`, **`is_external_audio_autodiscover`**, `subtitle_selection`, **`subtitle_delay_ms`**, `subtitle_size`, `subtitle_margin`, `subtitle_color`, `subtitle_font`, `subtitle_bold`, `subtitle_outline`, `subtitle_outline_color`, `subtitle_shadow`, `subtitle_shadow_color`, `subtitle_background`, `subtitle_background_color`, `subtitle_languages`, `subtitle_encoding`, `external_subtitles`, `is_external_subtitle_autodiscover`.
  - **`volume` vs `volume_max` units (verified from model properties)**: `volume` is a **multiplier float** (`1.0` = 100%, `0.8` = 80%) and `volume_max` is **integer percent** (`100` from `VOLUME_MAXIMUMS = (100, 150, 200)`). Computed properties: `volume_limit = volume_max / VOLUME_PERCENT` (`VOLUME_PERCENT = 100` → multiplier) and `played_volume = min(volume, volume_limit)` (non-destructive cap!). mpv `volume` takes percent → `played_volume * 100` (verify `volume-max` handling in `player.py` for P1.1/#7). (Upstream `volume` validator behavior for unusual values is tested via golden fixtures.)
  - **`VideoPicture` (`picture` field) exact defaults verified by oracle (15 fields)**: `{"brightness": 0, "contrast": 0, "saturation": 0, "hue": 0, "gamma": 0, "invert": false, "grayscale": false, "sepia": false, "posterize": false, "sharpen": false, "grain": false, "sepia_amount": 50, "posterize_levels": 6, "sharpen_amount": 50, "grain_amount": 50}` — use these exact field names in Rust serde (do NOT write subset shapes that drop `invert`/`sepia`/`sharpen` etc.; inspect `models/video_picture.py` for `extra` behavior — if upstream drops unknown keys on `VideoPicture` too, model all 15 fields explicitly!).
  - Streaming-specific fields (`http_headers`, `stream_quality`, `quality_adapt_delay_sec`, `network_retry_mode`, `network_retry_times`, `auto_reload_timer_min`): preserve via `extra` or optional fields skipped from UI, ignored by local playback logic.
- **`Playlist` complete exact field list** (`settings` candidate keys before exclusions): `grid_state`, `window_state`, `videos`, `snapshots`, `bookmarks`, `lists`, `seek_sync_mode`, `view_sync`, `pause_sync`, `rate_sync`, `bookmarks_shared`, `seek_step_short`, `seek_step_medium`, `seek_step_long`, `zoom_step`, `zoom_proportional`, `folder_skip_hidden`, `folder_max_entries`, `shuffle_avoid_open`, `shuffle_on_load`, `disable_mouse_click_events`, `disable_mouse_wheel_events`, `pause_background_videos`, `single_mode_strip`, `single_mode_strip_side`, `single_mode_crop`, `pause_minimized`, `show_overlay_border`, `show_grid_lines`, `grid_line_snap`, `tile_snaps`, `tile_overlap`, `tile_pull`, `tile_animate`, `tile_auto_lock`, `tile_ask_arrange`, `background`, `background_color`, `background_title_bar_theme`, `overlay_show`, `overlay_delayed`, `overlay_delay`, `overlay_timeout`, `overlay_keep_pointed`, `overlay_fade`, `overlay_on_load`, `overlay_on_keys`, `overlay_line`, `overlay_marks`, `overlay_marks_shown`, `overlay_opacity`, `overlay_parts`, `unsaved_changes`, `save_window`, `save_position`, `save_state`, `save_paths_relative`, `save_all_settings`, `drop_action_internal`, `drop_action_external`, `add_mode`, `warn_many_cells`, `list_view`, `list_thumbnails`, `list_get_info`, `list_update`, `video_defaults`. Malformed entries in `"lists"` (or malformed items inside a list) are skipped per `_parse_json_lists` without failing the whole playlist (port with tests).

### 6.4 Defaults and `video_defaults` resolution (verified by running upstream)

Upstream mechanism (`playlist_settings.py`, `models/playlist.py`, `player/managers/playlist.py`):

- `Video` defaults use `session_field("video_defaults/<key>")` = `default_factory=lambda: PlaylistSettings().get("video_defaults/<key>")` — reading the **session `PlaylistSettings` override map**, falling back to global `Settings().get(...)` (`_default_settings` in `settings.py`).
- **Crucial timing fact (verified by oracle case `video_defaults_inheritance`)**: `Playlist.parse` constructs `Video(**video_args)` **before** `load_playlist` installs `playlist.video_defaults` into `PlaylistSettings`. Therefore **existing entries in `.gpls` `"videos"` that omit a field get the GLOBAL `Settings` default, NOT `settings.video_defaults`** (oracle: `video_defaults.rate: 1.75` in file still gave `rate: 1.0` on entry omitting `rate`!).
- **Where `video_defaults` DOES apply**: `load_playlist` computes `overrides = overrides_from_playlist(playlist)` (maps non-null `PlaylistVideoDefaults` attrs via `VIDEO_DEFAULT_ATTRS` reverse map to `"video_defaults/..."` keys and non-null `Playlist` `PLAYLIST_ATTRS` attrs to setting keys) plus `grid_overrides_from_state(playlist.grid_state)`, then `PlaylistSettings().replace(overrides)`. Those overrides supply defaults for **new videos subsequently added to the playlist** and session-scoped settings. On save, non-null `Playlist` fields serialize into `settings` (with `video_defaults` non-null fields nested under `settings.video_defaults`, omitted if empty).

Exact `PlaylistVideoDefaults` attr vs `Video` field name differences (bridge via explicit table — never string-guess):
- `muted` → `Video.is_muted` (key `video_defaults/muted`)
- `zoom_to_cursor` → `Video.is_zoom_to_cursor` (`video_defaults/zoom_to_cursor`)
- `shift_past_edges` → `Video.is_shift_past_edges` (`video_defaults/shift_past_edges`)
- `picture_time` → `Video.picture_time_sec` (`video_defaults/picture_time`)
- `dir_recursive` → `Video.is_dir_recursive` (`video_defaults/dir_recursive`)
- `list_fail_wait` → `Video.list_fail_wait_sec` (`video_defaults/list_fail_wait`)
- `random_loop` → `Video.is_start_random` (`video_defaults/random_loop`)
- `initial_state` → `Video.playback_state` (`video_defaults/initial_state`)
- `quality_adapt_delay` → `Video.quality_adapt_delay_sec` (`video_defaults/quality_adapt_delay`)
- `audio_mode` (`PlaylistVideoDefaults`) vs `audio_channel_mode` (`Video` — check each `Video` field's exact `session_field("...")` literal in `models/video.py` lines ~180–340: build ONE explicit Rust `VIDEO_FIELD_SESSION_KEY` table directly from those string literals, never derive by renaming!)

Global upstream defaults of note (full 217-key `_default_settings` exported to Rust `defaults.rs` from verified table):
- `video_defaults/muted = true` (**new videos default to muted**), `video_defaults/volume = 1.0` (multiplier), `video_defaults/volume_max = 100`, `video_defaults/rate = 1.0`, `video_defaults/end_action = "loop_file"`, `video_defaults/cell_view_mode = "fill"`, `video_defaults/subtitle_track_mode = "disabled"`, `video_defaults/picture_time = 5`, `video_defaults/list_fail_action = "play_next"`, `video_defaults/list_fail_wait = 2`, `video_defaults/list_end_action = "start_over"`.
- Playlist globals: `playlist/add_mode = "cell_each"`, `playlist/drop_action_internal = "insert"`, `playlist/drop_action_external = "insert"`, `playlist/folder_skip_hidden = true`, `playlist/folder_max_entries = 50000`, `playlist/unsaved_changes = "ask"`, `playlist/overlay_show = "pointer"`, `playlist/overlay_timeout = 3`, `playlist/overlay_delay = 0.3`, `playlist/pause_minimized = true`.

Rust `PlaylistDocument` load steps:
1. Legacy pre-migrations on raw `serde_json::Value` (§6.5), then parse `settings` (`grid_state`, `video_defaults`, etc.).
2. Parse each `videos` entry filling omitted fields from global defaults table (via explicit `Video` field → `session_field` key table). Return load report (`skipped_missing_local`, `skipped_invalid`, `skipped_non_local`).
3. Build `playlist_overrides: Map<String, Value>` from non-null `Playlist`/`PlaylistVideoDefaults` attrs via `VIDEO_DEFAULT_ATTRS`/`PLAYLIST_ATTRS` reverse maps + `grid_overrides_from_state` (explicit `GridState` attrs only) — drives defaults for newly added videos and effective session settings (`save_position` etc. via playlist value if Some else global default).

### 6.5 Legacy field migrations

Applied on raw `serde_json::Value` before typed deserialization (mirroring Pydantic `@model_validator(mode="before")` and field validators). Source functions in upstream must be read and ported with unit tests for every branch:

| Legacy input | Migration rule (upstream source) |
|---|---|
| `paused` (bool) when `initial_state` absent | Remove `paused`; set `initial_state` to `"paused"` if true else `"playing"` (`PlaylistVideoDefaults._migrate_paused_default` and `Video` equivalent — check `Video` validator too) |
| `repeat` present when `end_action` absent | `end_action = repeat`; remove `repeat` (always removed even if `end_action` present per upstream `else: data.pop("repeat", None)`) |
| `end_action` legacy strings | `_LEGACY_END_ACTION`: `"none"`→`"stop"`, `"single_file"`→`"loop_file"`, `"dir"`→`"next_file"`, `"dir_shuffle"`→`"shuffle_file"`; other strings unchanged (`migrate_end_action`) |
| `aspect` old key (playlist defaults / `Video` `old_key="aspect"`) | Remove `aspect`; if `cell_view_mode` absent, set `cell_view_mode` via `LEGACY_VIEW_MODES.get(value, value)` — exact `LEGACY_VIEW_MODES` verified: `{"fit": "fill", "none": "fit", "stretch": "stretch"}` (legacy mode tokens, **NOT** ratio strings! `"16:9"` fails `cell_view_mode` validation — oracle `legacy_aspect_ratio_string_rejected`) |
| `disable_click_pause` / `disable_wheel_seek` (`Playlist`) | Rename to `disable_mouse_click_events` / `disable_mouse_wheel_events` only if new key absent; pop old keys regardless (`_migrate_legacy_mouse_flags`) |
| `disable_overlay` / `overlay_hide_on_timeout` (`Playlist`) | Compute via `overlay_from_legacy(disable_overlay, overlay_hide_on_timeout)`; if `overlay_show` absent in input, apply resulting settings keys via `setdefault` (`_migrate_legacy_overlay`); port `models/overlay_rules.py` faithfully (`OverlayShow` values are `pointer`/`always`/`never`) |
| `track_changes` (bool) (`Playlist`) | If `unsaved_changes` absent: `false` → `"discard"`, `true` → `"ask"`; pop `track_changes` (`_migrate_legacy_track_changes`) |
| Legacy audio/subtitle selection spread keys | Port `Video` model's legacy selection validator (`_audio_selection_from_legacy` and subtitle counterpart in `models/video.py`) into the same pre-pass — read exact legacy keys from `models/video.py` lines ~100–183 and test each |
| `Video` other validators | Read all `@field_validator` / `@model_validator` on `Video` (range clamps on `rate`/`scale`/delays, crop/ratio handling, `dir_root`/`list_id` normalization) and mirror semantics |

### 6.6 Path resolution and relative paths

- **`base_dir`**: absolute parent directory of the `.gpls` file (`Path(filename).absolute().parent` upstream). When parsing text without a file on disk (API `parse_playlist(text, base_dir)`), `base_dir` is passed explicitly (defaults to app data dir or current directory only if `None` semantics match upstream — prefer explicit path from callers).
- **On load**: resolve relative `uri`, `dir_root`, external audio/subtitle file paths, file-selection paths inside `audio_selection`/`subtitle_selection`, and `snapshots` URIs against `base_dir` (mirroring `_parsed_video_uri`, `_resolve_dir_root`, `_resolve_external_files`, `_resolve_file_selection`, `_resolve_snapshot_uris` in `playlist.py` and `parse_uri` in `models/video_uri.py`).
- **On save**:
  - Effective `save_paths_relative` = `playlist.save_paths_relative` if non-null else `SettingsStore` default (mirrors `_effective_flag`).
  - Effective `base_dir` = parent of target filename (`save(filename)` recomputes for Save As — never cache old directory).
  - Apply upstream `relativize_uri` / `_dump_uri` / `_dump_dir_root` / `_dump_external_files` / `_dump_file_selection` / `_relativize_snapshot_uris` rules so relative paths point to the same original files regardless of which directory the playlist is saved into.
- **Path/URI escaping**: non-ASCII and special characters (` `, `#`, `%`, `?`) in plain local path strings (absolute and relative — canonical `_dump_uri` form) must round-trip identically (`parse_uri` only treats strings with `"://"` as strings/URLs, so plain paths with `#` and `%` become `Path` objects and are never mis-parsed as URL fragments/queries — verified by oracle `utf8_bom_and_unicode_existing_files`). Also test `file://` strings to confirm they follow the `str` `"://"` branch per upstream semantics.

### 6.7 Error isolation and unknown-field preservation

- **Whole-file errors**: invalid JSON syntax, non-object top level, wrong `"format"`, invalid `"version"` type/range, `"settings"` present but not a dict → return structured `PlaylistError` (friendly user message + detail) and never partially mutate current grid.
- **Whole-playlist validation failures vs per-video failures**: envelope errors raise `ValueError("Playlist format is not valid")` (including `version` 0/true/string/<1, bad `format`, non-dict `settings`, non-JSON, non-object root); `version > 1` raises `UnsupportedPlaylistVersion("Playlist format version N is not supported")` (all 11 error probes in oracle bundle). Invalid `settings.video_defaults` field values (e.g. `cell_view_mode` invalid enum) raise upstream `ValidationError` (map to `InvalidPlaylist` error kind in Rust, distinct from `UnsupportedPlaylistVersion`). Individual entries inside `"videos"` (non-object, bad field types, or missing local files without a list link) are logged and **skipped per entry**; valid siblings load (`invalid_entries_partial_skip` and `missing_local_file_without_list_skipped` oracle cases).
- **Missing local files policy in NativePlayer (safe superset)**: follow upstream loaded set (`Playlist.parse` oracle `video_count` — existing files and list-linked missing files load into `videos`; unlinked missing files are NOT placed into playable sessions so `videos_loaded` matches upstream oracle). Additionally, to avoid **data loss when an external drive is unplugged**, keep skipped missing-local raw entries (with absolute normalized `uri`) in a non-serialized document side-list `skipped_missing_local_raw: Vec<Value>` and **re-append them unchanged on `.gpls` save**, plus show a non-blocking UI notice "N missing local files were skipped (kept in playlist file)". Unit-test that skipped-missing entries round-trip on save without appearing in playable sessions.
- **Load report struct**: `{ loaded_count, skipped_invalid: Vec<{ index, reason }>, skipped_missing_local: Vec<String>, skipped_non_local: Vec<String> }` for UI Toast/notice.
- **Non-local URIs on load**: `.gpls` files saved by GridPlayer may contain `http://`/`https://`/streaming entries. Because NativePlayer is local-only, entries whose resolved URI is not a local file URI are **not loaded into playback**; they are reported in `skipped_non_local` with a clear notice ("N network/streaming entries were skipped — local playback only"). To keep Save behavior honest and non-surprising: preserve raw skipped entries in a `deferred_non_local_videos: Vec<Value>` side-list on the document and append them back unchanged on `.gpls` save (never altering `videos` order of loaded local items beyond documented placement), so opening and saving a mixed playlist in NativePlayer does not destroy the user's streaming entries. Document and unit-test this preservation rule.
- **Unknown-field preservation (safe superset — upstream ignores and drops unknown keys)**: upstream Pydantic models use default `extra="ignore"` (verified `model_extra` is `None` for unknown keys), so NativePlayer's `#[serde(flatten)] pub extra: BTreeMap<String, serde_json::Value>` on playlist settings, `Video`, `GridState`, `VideoPicture`, `Bookmark`, `FileBookmarks`, `MediaList` structs is a backward-compatible superset (GridPlayer re-opening a NativePlayer-saved file simply ignores unknown keys). Note: for strict `expected_dumps_json` oracle equality comparisons, compare against upstream normalized fields or assert `extra` keys match input extras explicitly.
  - Internal Rust-only bookkeeping fields (e.g. runtime `CellId`, dirty flags, render stats, UI selection) must **never** be serialized into `.gpls`. Keep runtime state in separate wrapper structs from serde file DTOs.
  - `is_tiles_as_placed` has `exclude=True` upstream — mark `#[serde(skip)]` in Rust so it is never written and defaults to `true` on load.

### 6.8 Global settings and key-value persistence

- **Storage file**: `${dataDir}/settings.json`, human-readable UTF-8 JSON with 2-space indent. `${dataDir}` resolution order:
  1. `--user-data-dir PATH` CLI argument (relative path resolved against process launch cwd, matching upstream README).
  2. `NATIVEPLAYER_DATA_DIR` environment variable (test/portable hook) — note upstream also honors `GP_USER_DATA_DIR` for its own dir; NativePlayer uses its own env var so running NativePlayer does not hijack GridPlayer's data dir unless explicitly imported.
  3. NSH host's app data directory (`process.dataDir` in TSX) — verify Rust path equals `process.dataDir` (`~/Library/Application Support/<bundle-id>` or NSH's chosen path) in a startup assertion/log so Rust `std::fs` and TSX `fs/promises` never disagree.
- **Atomic writes & corruption recovery**: temp file + rename. On invalid JSON at startup, rename corrupt file to `settings.json.corrupt-<timestamp>` and start from defaults with a user-visible non-blocking warning; never loop-crash on launch.
- **Settings shape**: typed Rust `AppSettings` struct with `#[serde(default)]` and `extra` flatten, organized by sections in `Settings` UI (General, Playback Defaults, Overlay, Mouse & Gestures, Grid & Saving, Advanced/Data paths) and mapped to upstream `QSettings` keys via one explicit table in `settings.rs` (reusing upstream key names like `playlist/grid_mode`, `playlist/save_position`, `playlist/save_all_settings`, `video_defaults/rate` etc. internally where helpful so importer and override maps share exact key strings).
  - Important distinction: in `.gpls` `"settings"` JSON, grid state is nested under `"grid_state"` (the `Playlist.grid_state` model field); in global `QSettings`/`settings.json`, upstream stores flat keys like `"playlist/grid_mode"`, `"playlist/grid_rows"` mapped via `GRID_STATE_ATTR` in `params/settings_bindings.py`. Implement one explicit conversion layer between flat settings keys and `GridState` fields (with unit tests for every `GRID_STATE_ATTR` mapping), never mix the two shapes.
- **Three-tier settings resolution**: Global default → `playlist_overrides` (`PlaylistSettings._overrides` equivalent, including `video_defaults` subset) → per-video explicit fields. `Playlist.is_overridden(key)` and `reset(key)` supported. `save_all_settings` flag (upstream `PlaylistSettings.is_keeping_all()`): when true, saving `.gpls` captures current effective values for all `PLAYLIST_ATTRS` and `VIDEO_DEFAULT_ATTRS` plus grid state into `settings`/`video_defaults`; when false, saves only explicit playlist overrides (plus non-null model fields per P1.2 `_params_data`). Port `playlist_settings.py` logic into Rust and test both modes (upstream `tests/test_playlist_save_all.py` is the reference suite — port its core cases!).
- **Legacy settings import (P2.9, #24)**:
  - Read-only from `~/Library/Preferences/vzhd1701.GridPlayer.plist` and `com.vzhd1701.GridPlayer.plist` candidates (also offer manual file picker for `.plist` or `.ini` — upstream `QSettings` with `setOrganizationName("vzhd1701")` and `setApplicationName("GridPlayer")` on macOS NativeFormat is a plist; portable/`--user-data-dir` may use `.ini`).
  - Parse binary/XML plist via `plist` crate and Qt INI format (`@ByteArray`, `@Variant` scalar handling, hex `\xNN` unescaping) without Qt.
  - **macOS Qt shortcut modifier mapping**: on macOS Qt `QKeySequence` PortableText `Ctrl+...` corresponds to **Command (⌘)** in many Qt shortcut tables while `Qt::CTRL` vs `Qt::META` mapping differs by API (`utils/keymap.py` and `utils/own_keys.py` must be read to see exactly what string format GridPlayer persists). Write table-driven tests from real PyQt6-generated keymap overrides on macOS proving `Cmd+O` imports to NSH `mod+o` and physical Control keys map correctly — never guess.
  - Filter out streaming, VLC/driver, window-system, and non-macOS settings with counted summary; back up current `settings.json` before applying manual re-import.

---

## 7. Playback Engine Specification (libmpv)

### 7.1 Dynamic library loading

- Use `libloading` to load libmpv at runtime (no compile-time `#[link(name = "mpv")]`).
- Search order (first successful `dlopen`/load wins, path recorded for Checkup):
  1. `NATIVEPLAYER_LIBMPV` environment variable (explicit dylib path — highest priority for testing override; if set but unloadable, fail with diagnostic error naming it rather than silently falling back so tests/dev overrides are deterministic — document this behavior in dev docs).
  2. Bundled `<executable_dir>/../Frameworks/libmpv.2.dylib` (`std::env::current_exe()` parent `.app/Contents/MacOS` → `../Frameworks/libmpv.2.dylib`). Production bundles always load this before Homebrew.
  3. `/opt/homebrew/lib/libmpv.2.dylib` (Apple Silicon Homebrew).
  4. `/usr/local/lib/libmpv.2.dylib` (Intel Homebrew/MacPorts compatibility path if present).
  5. `dlopen("libmpv.2.dylib")` / system library fallback.
- Structured `LibLoadError` taxonomy: `Missing`, `LoadFailed { path, reason }`, `TooOld { client_api_version }`, `SymbolMissing { symbol }` (mirrors upstream `LibProblem` distinction).
- Minimum version: client API ≥ 2.2 (`MPV_CLIENT_API_VERSION` packing verified against upstream `mpv.py`).
- Lazy loading: locate library quickly at startup for Checkup/settings availability, but `dlopen` and bind heavy symbols at first video open or explicit diagnostics check (upstream `media_libs.py` pattern).

### 7.2 Per-cell session model and mpv options

- One `mpv_create()` handle per `PlayerSession` (one cell's playback slot). Never share one mpv handle across cells (tracks, speed, volume, loops are independent).
- Pre-initialize options set via `mpv_set_option_string` **before** `mpv_initialize` (verify each via `mpv` option naming — cross-check upstream `player.py` options):
  - `vo` for playback handles: leave default/`libmpv` render API compatible — **never set `vo="null"` on playback handles** (`vo="null"` is used by upstream only for throwaway device-list/abilities probes). libmpv selects its `libmpv` render API output when an `mpv_render_context` is attached; ensure no user `mpv.conf` override sneaks `wid`/`vo=gpu` in (do not load user `mpv.conf` by default: set `config` option appropriately per libmpv embed docs — verify upstream option name for config load and set explicit options after defaults).
  - `ao` default system audio output (CoreAudio on macOS), not `"null"`.
  - `load_scripts=no` (upstream disables mpv built-in scripts and user scripts so scripts cannot seek or change tracks behind the app's back — `MPV.md`).
  - Subtitle defaults aligned with upstream (`sub-ass-override` per `subtitles.py` / `MPV.md` — `sub-ass-override=yes` noted there), `sub-pos` etc. applied per §7.9.
  - Hardware decode default per `decode_mode` setting (`auto`/`software`): `hwdec` configured before playback (§8.7). Note `MPV_RENDER_API_TYPE_SW` ignores `video-rotate` and shaders and interacts with hwdec via copy-back (§7.4, §8.7).
  - Optional `mpv.conf` user overrides file under app Experimental settings: deferred or minimal — if supported later, validate each option via `option-info` like upstream `conf.py` so an invalid option in config never prevents mpv from initializing.
- Handle properties and events via `MPV_FORMAT_*` typed getters/setters and `mpv_node` (`track-list`, `chapter-list`, `video-params`); free all node allocations via `mpv_free_node_contents` / `mpv_free` with RAII wrappers.

### 7.3 Threading, locking, and shutdown discipline

Per `PlayerSession` enforced invariants:

1. **One command mutex (`telling`)**: every call into libmpv on that handle acquires `session.lock` and checks `session.is_closing` **after acquiring the lock** before touching the handle. Poisoned mutex recovery (`unwrap_or_else(|e| e.into_inner())`) so one panicking caller never deadlocks all future closes.
2. **No blocking waits on UI or TSX threads**: mutating commands use `mpv_command_async` / `mpv_set_property_async` (or `mpv_command_node` queued on the session's command worker thread). Blocking `mpv_command`/`mpv_get_property` calls run only on session worker threads with `is_closing` awareness.
3. **Event loop thread**: one dedicated Rust thread per session runs `mpv_wait_event(handle, timeout_s)` (woken promptly via `mpv_set_wakeup_callback` registered before loop starts — callback only signals a condvar/wake pipe, never touches JS or locks session mutex!). Process `MPV_EVENT_PROPERTY_CHANGE`, `MPV_EVENT_FILE_LOADED`, `MPV_EVENT_PLAYBACK_RESTART`, `MPV_EVENT_SEEK`, `MPV_EVENT_END_FILE` (inspect `reason`: `eof`, `stop`, `quit`, `error`, `redirect`), `MPV_EVENT_SHUTDOWN`. On `MPV_EVENT_SHUTDOWN`, mark handle unusable under lock so no thread calls mpv afterwards.
4. **State publication**: session event thread updates atomic/shared `SessionState` and throttles `Signal` pushes of `time-pos` to ≤ 5 Hz (200 ms) while playing; pushes immediately on `pause`, `speed`, `seek`/`playback-restart`, `file-loaded`, `end-file`, track changes, volume/mute changes.
5. **Session teardown protocol**:
   - Acquire lock, set `is_closing = true` (under lock — required so no in-flight command touches handle after this point), release lock.
   - Signal render bridge to stop scheduling draws and detach `gpuView` source (renderer `Drop` or close method clears buffers and texture).
   - Free `mpv_render_context` on the render thread (or dedicated render worker that owns GL context) — bounded wait (5 s max per upstream cleanup rule; if stuck in a GPU driver call, log and detach rather than freezing UI).
   - Call `mpv_terminate_destroy(handle)` on a background thread. Once `mpv_terminate_destroy` is called, no other thread touches that handle pointer; event thread observes `MPV_EVENT_SHUTDOWN` / exit and joins with timeout.
6. **App quit path**: `Application.on("quit")` handler in Rust/TSX runs `engine.shutdown_for_quit_nonblocking()` which sets global closing flag, stops new commands, posts best-effort stop/terminate to worker threads, and **returns immediately** (well under NSH's 200 ms quit-listener budget). OS process teardown finishes cleanup.

### 7.4 Software render callback contract

Baseline guaranteed rendering path uses libmpv's software renderer (`MPV_RENDER_API_TYPE_SW`, string `"sw"`):

- Create `mpv_render_context_create` after `mpv_initialize` on a session render worker.
- Render parameters array (type ids verified from `render.h`; upstream cross-check values `SW_SIZE = 17`, `SW_FORMAT = 18`, `SW_STRIDE = 19`, `SW_POINTER = 20`):
  - `MPV_RENDER_PARAM_SW_SIZE`: `[c_int width, c_int height]` (pixel dimensions of target cell backing buffer, rounded even for encoder/color alignment friendliness).
  - `MPV_RENDER_PARAM_SW_FORMAT`: pointer to NUL-terminated string `"bgra"` (when zimg present) or `"bgr0"` (when zimg absent, e.g. MPVKit on macOS — upstream `renderer.py` rule, §4.3 #2).
  - `MPV_RENDER_PARAM_SW_STRIDE`: `size_t` stride in bytes (`width * 4` as upstream; must satisfy mpv's stride alignment requirement — upstream uses `width * 4` directly, verify if mpv requires 16/32-byte aligned stride by rounding stride up to multiple of 64 for safety and setting `size` width accordingly while telling wgpu texture bytes-per-row aligned to **256** per `wgpu` `queue.write_texture` `bytes_per_row` requirement!). **Important**: wgpu requires `bytes_per_row` to be a multiple of 256 for `write_texture`; handle this in Rust by rendering into an mpv buffer whose stride is rounded up to a multiple of 256 (pass that larger stride to `MPV_RENDER_PARAM_SW_STRIDE` while `SW_SIZE` width stays logical pixel width, or copy rows into a 256-aligned staging buffer) — test with odd widths like `1001 px` so wgpu never panics on `Queue::write_texture` alignment!
  - `MPV_RENDER_PARAM_SW_POINTER`: pointer to buffer bytes (`u8*`, buffer length `stride * height`).
  - `MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME`: `c_int = 0` (`false`) — never let render thread sleep on audio clock; pacing comes from mpv's render update callback + `GpuWaker`.
  - For hidden-cell drain: `MPV_RENDER_PARAM_SKIP_RENDERING = 1` (`c_int`) alongside `block_for_target_time = 0` (upstream `_skip` array), still invoking `mpv_render_context_render` so mpv advances its queue.
- Update callback: `mpv_render_context_set_update_callback` registers a C callback receiving opaque pointer (stable `Arc`/`Box` raw pointer kept alive until `mpv_render_context_free`). Inside callback: only set atomic dirty flag and notify render worker channel + call `GpuWaker::wake()` clone. Never call `mpv_render_context_render` or mpv APIs from inside the callback.
- Render worker loop: on wake/dirty signal, ensure CGL/main requirements aren't applicable to SW (SW render can run on render worker thread — verify libmpv SW render thread-safety and keep all render-context calls for one context on one consistent thread for predictability, matching upstream render thread design). Render into back slot → mark slot ready → `GpuWaker::wake()`.
- When no render context exists or before first frame arrives: clear `frame.target()` to opaque black (`0,0,0,1`) so cells never show garbage or transparent holes (upstream "no black flash" status rule: loading overlay covers first frame; in P1.6 we hide loading overlay only on first decoded frame / `playback-restart` / `file-loaded` for audio-only per upstream `MPV.md` "Loaded at its first frame ... No black flash between the status and the picture").

### 7.5 Time reporting and `TimeAhead` scheduling

- Position source of truth between reports: last reported `time-pos` (seconds float from mpv → ms integer) plus monotonic `Instant` of report for smooth local interpolation where UI needs smoother progress bar (`position_est_ms = last_pos_ms + (now - last_instant).as_millis() * rate` **only while playing and not stalled** — show text quantized to whole seconds or 0.1 s per upstream `time_txt` so text doesn't jitter; loop decisions never use UI interpolated values, only `TimeAhead` engine logic).
- `TimeAhead` (port of `gridplayer/widgets/video_block_time_ahead.py` to Rust per-cell cancellable timer task):
  - Verified constants: `REACH_MS = 600`, `_OVERDUE_FACTOR = 1.25`, `_GAPS_KEPT = 6`, `_GAP_MAX_S = 2 * REACH_MS / 1000 = 1.2`, `_PAST_MS = 1`.
  - On every `time-pos` report: cancel pending timer; record gap from last report timestamp if `gap <= 1.2 s` into bounded deque of last 6 gaps; compute next target mark (e.g. `loop_end`); if mark is within `REACH_MS` (600 ms) ahead of current reported position and not overdue relative to typical gaps, arm one-shot timer to fire at predicted monotonic reach instant; otherwise wait for next report.
  - Cancel timer immediately on: any new report, seek start/completion, pause, rate change, loop settings change, or new file load (`forget_reports`).
  - On timer fire: check fresh `time-pos` from atomic cache updated on event thread (no blocking mpv call needed): if `time_pos_ms >= mark_ms - PAST_MS` (apply upstream exact past/aim predicate from source lines ~70+ — read whole file in implementation and mirror) execute mark action (exact seek to `loop_start` for loop end, or end-of-file action); else re-arm for remaining delta. If reports were overdue (last report older than `1.25 * avg_gap`), do not fire early — reschedule for next expected report instead.

### 7.6 Seeking and frame stepping

- `SeekPrecision` (`exact`, `exact_marks`, `fast` — §6.3):
  - Exact seeks call mpv `seek <seconds> exact` (or `absolute+exact` — verify upstream exact flag string in `player.py`, typically `mpv.seek(target_s, reference="absolute")` with `options={"exact": ...}` or `command("seek", ...)`: use explicit mpv `seek` command flags `absolute+exact` / `relative+exact` verified against upstream `player.py` command call).
  - Fast seeks use relative/keyframe flags with upstream's guard against jumping to start when no keyframe follows (`MPV.md` "Turned down": do not pass bare `relative+keyframes` forward blindly; port upstream's exact seek wrapper logic and tests for near-EOF seeks).
  - `exact_marks` uses fast seek for ordinary scrubbing/navigation seeks and exact seek for: bookmarks, chapters, loop points/loop jumps, frame steps, sync seeks, and position restoration on reload (upstream `SeekAim` classification).
- Slider scrubbing: while pointer drags seek slider, local `scrubbing` state displays dragged time and suppresses incoming position updates to slider value; on release send one exact seek (or configured scrub mode). Live-preview scrubbing during drag (if enabled later per `seek_sync_scrub` behavior) must throttle seeks to ≥ 80–100 ms intervals and never queue unbounded backlogs (coalesce to latest target).
- Frame stepping (`frame-step`, `frame-back-step`):
  - Ensure `pause = yes` before stepping (pause session without triggering cross-cell sync broadcast — internal origin tag).
  - Serialize step commands per session; allow burst input to queue bounded step count or coalesce consecutive steps safely so 10 rapid presses produce 10 frames.
  - Watchdog timeout per upstream `player.py` step constant (read exact constant below `_NEXT_FRAME_S = 0.006`) releases a stuck step so next step is not blocked forever.
  - Confirm step completion via `playback-restart` / `time-pos` change to update position immediately.

### 7.7 End-of-file actions and looping

- `VideoEndAction` values: `loop_file`, `next_file`, `previous_file`, `shuffle_file`, `pause`, `stop`, `close`.
  - `loop_file`: repeat current file from beginning (or `loop_start` if loop A-B active — verify upstream loop priority rule: A-B fragment loop vs whole-file loop in `video_block.py` and test). Use exact seek to 0/start and unpause.
  - `next_file` / `previous_file` / `shuffle_file`: advance through current cell's list/folder (§7.12) or adjacent containing folder per upstream `next_file` fallback; at end of list honor `list_end_action` (`start_over`, `pause`, `stop`, `close`).
  - `pause`: pause at end (last frame held visible — ensure cell doesn't blank to black on pause-at-EOF).
  - `stop`: stop session (`playback_state = stopped`), keep file loaded per upstream behavior (check upstream whether `stop` unloads or seeks to 0 — mirror upstream `Stop` action behavior).
  - `close`: remove video from cell (close session; cell becomes empty or collapses per grid `preallocate`/lock policy).
- `picture_time_sec` (model field, mapped from `video_defaults/picture_time`): when file ends or is a still picture, duration in seconds to display the still before end action (`0` per model comment means stay as long as left there — read exact semantics in `player.py` / `video_block.py` and mirror). Port still-timer cancellation on user action.
- A-B loop range (`loop_start`, `loop_end` integer ms): enforce valid ordered range and minimum spacing per upstream `short_loops` rules; P2.1 compares upstream's `TimeAhead` + exact seek loop jump vs libmpv native `ab-loop-a`/`ab-loop-b` properties and records decision in `docs/decisions/0002-loop-mechanism.md` with measured landing offsets over `short_loops.py` scenarios. Loop jump always seeks with exact precision and preserves `rate` and playback state (if loop was playing, stays playing).

### 7.8 Audio specification

All mpv property/option and filter mappings below must be cross-checked against `gridplayer/mpv_player/audio_effects.py` and `player.py` before coding — never invent filter graphs:

- **Tracks**: `aid` property (`int` or `"no"` via string property `aid = "no"` — verify upstream uses `aid` property or `audio` deprecated alias; use `aid` per modern mpv and confirm in `player.py`). Track list from `track-list` filtering `type == "audio"`; label formatting (track number, language name, title, codec/channels) per upstream conventions.
- **Selection persistence**: `audio_selection` model (`AudioDefault`, `AudioPreferred`, `AudioDisabled`, `AudioExternal` variants with exact serde shape verified in golden fixtures) and `audio_track_mode` / `audio_languages` defaults from `PlaylistVideoDefaults` (`audio_mode` vs `audio_track_mode` — use exact field names from `models/playlist.py` / `video.py` verified by fixtures).
- **Timing rule**: set initial track (`aid`/`sid`), audio device (`audio-device`), and track selection on `on_preloaded` / before file playback begins (`MPV.md`: tracks, audio device go in before anything is decoded so mpv opens the right output device and doesn't briefly show/play wrong stream).
- **External audio**: `audio-add <path>`, `audio-remove <id>`; `external_audio` model field and `external_audio_autodiscover` matching rules ported from `utils/external_audio.py` (only local files in same directory matching upstream naming/prefix rules). Re-attach saved external tracks from `.gpls` with relative-path resolution on load.
- **Delay**: UI/model ms (`-60000..=60000` bounds) ↔ mpv `audio-delay` seconds (`value_ms as f64 / 1000.0`). Explicit unit test.
- **Volume**: mpv `volume` property (0..`volume_max`), `volume-max` property or softvol setting verified from `player.py` so volumes >100% work cleanly and respect cap. `volume_max` selectable cap in `{100, 150, 200}` (`VOLUME_MAXIMUMS`); setting cap below current volume clamps audible output while preserving underlying volume per model comment (`volume_max`: "one lowered below its volume holds it there as it plays, its volume kept" — mirror that exact non-destructive hold behavior!). `is_muted` maps to mpv `mute` independent of `volume`.
- **Channel modes**: `AudioChannelMode` values (`unset`, `stereo`, `rstereo`, `left`, `right`, `dolbys`, `headphones`, `mono`) — port filter/remap expressions from `player.py` (inspect `_audio_filters` / channel filter builder in upstream source). `headphones` room effect uses `sofalizer` when filter + required HRIR file are available; Homebrew builds often lack `sofalizer` (`No such filter: 'sofalizer'`, verified comment in `player.py` line ~261) — probe once, catch filter-add failure safely (upstream `_ROOM_FILTER_BROKE` pattern), and fall back to **plain stereo mix** (never leave audio graph broken and silent!) and indicate degraded availability in UI. `AudioChannelMode` `dolbys` label/meaning per upstream `player.py` mapping (do not guess).
- **Equalizer (`equalizer`) and `audio_levelling` / `night_mode`**: port exact `af` filter strings and preset string format from `models/audio_effects.py` (`EQ_OFF`) and `mpv_player/audio_effects.py`. Compose into one deterministic `af` string from structured state and only send to mpv when string changes (avoid resetting audio pipeline on no-op updates).

### 7.9 Subtitle specification

Ground truth: `gridplayer/mpv_player/subtitles.py`, `models/subtitle_style.py`, `models/subtitle_selection.py`, `dialogs/subtitle_*.py`.

- **Track & selection**: `sid` (`"no"` to disable subtitles; numeric track id string for selection; `cycle sub` behavior per upstream custom cycle — prefer explicit cycle over filtered track list including external tracks). `SubtitleSelection` variants (`SubtitleDefault`, `SubtitlePreferred`, `SubtitleDisabled`, `SubtitleExternal`) and `SubtitleTrackMode` (`disabled`, `preferred`, `default`) persisted in `.gpls` exact shape.
- **External subtitles**: `sub-add <path>` and `sub-remove` via mpv command; automatic discovery next to local video via `external_subtitles` / `external_subtitle_autodiscover` rules ported from `utils/external_subtitles.py` (base-name and language-suffix matching, supported subtitle extensions from `params/extensions.py`). Paths relativized/resolved via §6.6.
- **Encoding (`sub-codepage`)**: subtitle encoding dropdown options sourced from upstream `dialogs/subtitle_encoding.py` list (values accepted by mpv/iconv such as exact upstream strings). Changing encoding on an already-loaded external subtitle applies per upstream method (inspect whether `sub-codepage` set + reload sub via `sub-reload` mpv command — mpv has `sub-reload` command; verify upstream uses it or removes/re-adds `sub-add` — copy upstream exact technique). Invalid codepage never crashes session.
- **Delay**: stored/UI milliseconds (`-300000..=300000` bounds from `MIN_SUBTITLE_DELAY_MS`/`MAX_SUBTITLE_DELAY_MS`) ↔ mpv `sub-delay` **seconds** (`ms / 1000.0`). Positive/negative sign convention matches mpv (positive delays subtitles later); unit test sign.
- **Style**: port `mpv_player/subtitles.py` property mapping and calculations:
  - Use upstream's screen-consistent approach (`MPV.md`: subtitles stay the same size on screen and position on show in Fill and zoom via `sub-pos`, `sub-scale`, `sub-margin-x`): compute `sub-scale` and `sub-margin-x` from cell view dimensions, scale factor, and font size per upstream formula (read exact function in `subtitles.py`, port to pure Rust with golden tests).
  - Color/border/shadow/background/bold/font fields: map each `SubtitleStyle` field to exact mpv option/property names and color string format used in `subtitles.py` (e.g. `sub-color`, `sub-border-color`, `sub-border-size`, `sub-shadow-color`, `sub-back-color`, `sub-bold`, `sub-font` — verify names and hex alpha ordering, mpv uses `#RRGGBBAA` or `#AARRGGBB` depending on property — **copy conversion function from `subtitles.py` verbatim in logic and test with golden strings**, never assume CSS alpha order!).
  - `sub-ass-override` set per upstream (`yes` per `MPV.md`) so custom style choices override embedded ASS styling where upstream does. Rotation/flip of subtitles stays upright because flips/turns on SW path run in `vf` before OSD (§8.4).

### 7.10 Picture adjustments and deinterlacing

- **Geometry parameters** (all fields on `Video` — exact names in §6.3):
  - `cell_view_mode` (`fill` / `fit` / `stretch`), `aspect_ratio` (string, e.g. `"16:9"`, empty = own), `crop` (`[l,t,r,b]` array), `crop_ratio` (string, mutually exclusive with non-empty crop margins per model rule), `anchor` (9 values), `shift` (video pixels — `VideoShift` shape verified via fixture), `is_shift_past_edges`, `scale` (`1.0`–`10.0`), `is_zoom_to_cursor`, `picture_scaling` (`smooth` → linear sampler, `pixelated` → nearest sampler), `transform` (8 values).
- **Geometry application**:
  - Port `aspect_calc.py` pure math to Rust returning source UV rect + destination rect (§P1.5 #11, golden parity ≥500 cases ≤0.5 px / ≤0.001 UV error). Apply in wgpu quad vertex/UV transform for instant aspect/crop/scale/pan/anchor updates without touching mpv.
  - Input source aspect must account for track display aspect/SAR from mpv (`video-params` properties — check upstream `ViewParams` inputs) and post-turn orientation.
- **Transforms and filters** (subtitle-safe, §8.4): on SW render path apply turn and flip via `vf` chain with exact upstream constants:
  - `_TURN_FILTERS`: 90 → `lavfi=[transpose=clock]`, 180 → `lavfi=[hflip,vflip]`, 270 → `lavfi=[transpose=cclock]` (combined `(file_turn + user_turn) % 360` per `_turn_by`).
  - `_FLIP_FILTERS`: hflip → `lavfi=[hflip]`, vflip → `lavfi=[vflip]`.
  - `transpose` and `antitranspose` `VideoTransform` values: verify upstream exact mapping (`player.py` `_TURNS` / transform→degrees/flip mapping — `TRANSPOSE` = mirror across diagonal = rotate 90 + hflip combination; use upstream exact mapping and tests).
  - Compose deinterlace + turn + flip into one `vf` string in upstream order using upstream `_send_filters` escaping so `lavfi=[hflip,vflip]` inner commas are never split by mpv's filter list parser.
- **Picture color adjustments**: `models/video_picture.py` fields (`Video.picture`, serde shape confirmed by fixture) mapped to exact mpv color/equalizer properties in upstream (`player.py` / `quality.py` / `utils/picture_effects.py` — inspect and port scale/range mapping and Reset defaults).
- **Deinterlacing**: `deinterlace` (`auto`/`on`/`off`) and `deinterlace_mode` (`VideoDeinterlaceMode` values extracted from `params/static.py` and mapped via `mpv_player/deinterlace.py`):
  - `auto`/`off`/`on` mapped to mpv `deinterlace` property values per upstream (`yes`/`no`/`auto` string booleans in mpv `deinterlace` — verify upstream assignment).
  - Named mode filters mapped via upstream `deinterlace.py`; modes whose filters this libmpv lacks disabled in UI (`abilities.py` probe). Deinterlace changes must transition cleanly (upstream notes deinterlace-by-filter changes go via hwdec copy path on HW; on SW path apply filter chain cleanly without restart; on P2.8 HW path follow upstream `auto-copy` transition rule documented in `deinterlace.py` / `MPV.md` if applicable).

### 7.11 Multi-video synchronization

State (playlist-owned, persisted in `.gpls` `settings`): `pause_sync` (bool), `rate_sync` (bool), `view_sync` (bool), `seek_sync_mode` (`disabled`/`percent`/`timecode`), `seek_step_short`/`medium`/`long` (float step sizes — units verified from `utils/step_sizes.py`), and per-`Video` `sync_offset_ms` (int ms, default 0).

Coordinator design (Rust `SyncCoordinator`):

- All cross-cell side effects originate from explicit user commands tagged with `origin` (`DirectUser`, `SyncBroadcast { batch_id }`). Sessions report their state changes to coordinator only for commands tagged `DirectUser` (or local physical input), never for changes applied under a `SyncBroadcast` batch — eliminates feedback loops deterministically.
- **Pause sync**: user play/pause/stop on one cell broadcasts same state to participating cells. Check upstream which cells participate (all loaded cells vs playing-capable cells) and what enabling `pause_sync` does to mixed initial states (`video_block_sync.py` / manager tests — mirror).
- **Rate sync**: `rate` changes propagate to all participating cells; new file loaded while `rate_sync` active adopts group rate per upstream rule.
- **Seek sync**:
  - `percent`: absolute seeks map source position fraction `pos/duration` to target `fraction * target_duration`. Relative seeks (arrow/seek step buttons) follow upstream rule (check whether relative seeks add same seconds delta or percent in `seek_sync` code — read source and document).
  - `timecode`: align by absolute timecode plus `sync_offset_ms` per video. Exact sign formula verified from upstream seek-sync code and `tests/real_app/scenarios/sync_offset.py` (`Video.sync_offset_ms` docstring: "the same moment this much later in its file than at 0"). Reset `sync_offset_ms` to `0` on loading a different file into cell (explicit model rule).
- **View sync (`view_sync`)**: picture geometry changes (view mode, aspect ratio, crop, scale, anchor, shift, transform — exact field set per upstream `view_sync` handling) propagate to other cells with origin guard.
- Sync settings applied during `.gpls` load are applied **after** initial positions seek or inside one `load` batch token so restoring a saved playlist never triggers cascading seeks.

### 7.12 Local folder and list navigation

- **Media extensions**: take upstream `SUPPORTED_VIDEO_EXT` (and audio extension set for audio-only acceptance) from `gridplayer/params/extensions.py` — generate a checked-in Rust constant set via script from upstream file so extension coverage matches (video set for `folder_kinds` video filtering).
- **Scanner**: runs on background worker thread. Returns sorted local file entries with title/filename and extension; applies:
  - `folder_skip_hidden` (skip dot-prefixed files/dirs per upstream setting).
  - Natural numeric-aware case-insensitive sort matching upstream `list_files.py` ordering (golden parity tests on 20+ edge strings: `a1`, `a01`, `a001`, `a2`, `a10`, case variants, leading zeros, numbers at end, decimals/punctuation — match upstream tie-break rule).
  - `is_dir_recursive` + `dir_root` traversal and boundary rules (`folder_navigator.py` / `next_file.py`).
  - `folder_max_entries` truncation cap with notice when exceeded.
  - `folder_kinds` filtering for local scope (`same` resolved to effective kind, `videos` video extensions; support `everything` local files only if desired and clearly labeled — keep music/picture kinds out of local video menu or wire their extension sets cleanly via upstream `FolderKinds` mapping if included).
- **List state per session**: `items: Vec<ListItem>`, `list_index` (current position, -1/null when empty), explicit playlist-level list link (`list_id` referencing `lists` in playlist model + `list_index` into that list's items — mirror `_video_on_its_list` and `linked_items` semantics from `models/playlist.py` for local items).
- **Fallback navigation for single file**: pressing Next/Previous on a file not in an explicit list navigates sibling files in its containing folder (filtered by `folder_kinds`, ordered naturally, honoring `is_dir_recursive`) — GridPlayer's convenient folder-hopping behavior (`utils/next_file.py`). Wrap-around behavior and `Previous` restart threshold (restarting current file if played beyond N seconds — check upstream constant) ported and tested.
- **Failure during rotation**: unreadable/corrupt file triggers session error; `list_fail_action` and `list_fail_wait_sec` (model field name with `_sec`) control whether and after how many seconds error display to advance to next item (extract `ListFailAction` enum values from `params/static.py` before implementing). Guard with session load generation so a slow failure from a previously replaced file never advances the new list.

---

## 8. Rendering and Compositing Specification

### 8.1 Why NSH built-in `<Video>` is rejected

NSH `Video` element backends per official docs: `AVPlayerLayer`/`AVPlayerView` on macOS, Media Foundation on Windows, GStreamer `GtkPicture`/`GtkVideo` on Linux. It is a simple single-clip view (props `src`, `paused`, `muted`, `volume`, `rate`, `repeat`, `objectFit`; ref `seek(seconds)`). It cannot provide GridPlayer's requirements: libmpv demuxers/hwdec matrix, exact frame stepping, frame-accurate A-B loops, subtitle encoding/delay/ASS style controls, external audio tracks and EQ/channel filters, deinterlace modes, `mpv.conf` options, or synchronized multi-player control. (On Linux `rate` isn't even supported per docs.) NativePlayer therefore uses `libmpv` + custom `gpuView` surfaces.

### 8.2 `gpuView` and wgpu pipeline

- Registration in `#[native_module("player-core")]`:

```rust
registry.gpu_renderer("nativeplayer/video", VideoGpuRenderer::new);
```

  with `nsh-gpu` dependency matching NSH version (`use nsh_gpu::{GpuContext, GpuFrame, GpuRegistry, GpuRenderer, wgpu};`).
- TSX declaration via `gpuView("nativeplayer/video", { props: [...], events: [...] })` imported from `nsh`. Component is a leaf box placed inside cell container `View` (children/overlays of outer cell `View` draw above `gpuView` on macOS per NSH design: `gpuView` presents its IOSurface as sublayer contents under the view's children).
- Props passed to `gpuView` (all JSON-compatible scalars/small objects):
  - `cellId: string` (binds renderer instance to `PlayerSession` in Rust engine — how `set_prop` finds which `PlayerSession` frame source to pull from when renderer instance is created/mounted).
  - Geometry uniform payload (`viewTransform`: source UV rect `[u0, v0, u1, v1]` or affine matrix, destination rect `[x, y, w, h]` in points, `filter` mode `linear`/`nearest`).
  - `visible: boolean` (whether cell is currently visible in viewport/Single Mode so renderer knows whether to draw or skip).
- Frame lifecycle:
  - Each `VideoGpuRenderer` instance in Rust finds/binds its `PlayerSession`'s `FrameProducer` via `cellId` and clones `GpuContext::waker()` (`GpuWaker`) in `prepare` so the session render worker can call `waker.wake()` whenever a new decoded frame is ready (without enabling `animating() = true`, avoiding unnecessary 60/120 Hz redraws).
  - `prepare` builds reusable `wgpu::RenderPipeline` (WGSL shader string embedded with `include_str!` or const), sampler, bind group layouts.
  - `render(&mut self, frame: &mut GpuFrame)`:
    - Acquire current ready frame slot from session producer (lock held only to swap ready/back buffer handles — never hold lock during encoding or GPU submission).
    - Upload pixels to texture (reuse allocated `wgpu::Texture` when `(width, height)` unchanged; create new texture sized to frame and cached if size changed). Respect wgpu `bytes_per_row` 256-byte alignment rule via padded stride or row copy (§7.4).
    - Encode render pass clearing `frame.target()` to opaque black and drawing the picture quad with UV/position uniforms computed from geometry (or destination viewport via scissor/viewport if destination rect is sub-box).
    - Release frame slot reference back to pool via `frame.on_gpu_done(move || ...)` RAII closure so buffer/IOSurface resources stay alive until wgpu finishes executing this frame's command buffer (NSH `GpuFrame::on_gpu_done` documented for exactly this).
  - If no new frame since last render and size/props unchanged: NSH only calls `render` when due; still draw last retained texture/frame into `target` (NSH clears target before calling renderer? Clear in our `render` always and draw last texture — ensures consistent output).
  - Renderer callbacks must never panic (guard array indexing, sizes = max(1, w/h)); NSH catches renderer panics and stops that view, but our code prevents them via checked math.

Mounting strategy decision (P0.3 benchmark):
- Compare (A) one `gpuView` per cell vs (B) one shared `gpuView` for whole grid drawing sub-rects. Choose per measured GUI/CPU overhead and layout simplicity, and record numbers in `docs/spike/p0.3-render-benchmark.md`.
  - Upstream finding: on macOS/Qt, one shared surface for the window outperformed per-cell surfaces at 36 cells (GUI thread 14.5% vs 51%). In NSH, `gpuView` renders off-main-thread into IOSurfaces composited by AppKit/CoreAnimation, which changes the tradeoff — measure rather than assume.

### 8.3 Texture formats and alpha handling

- `frame.format()` is `Bgra8Unorm` or `Rgba8Unorm` (8-bit sRGB-encoded, per NSH `nsh-gpu` docs — check `frame.format()` at `render` time because docs note it can be RGBA or BGRA by platform, and pipeline target format must be created/rebuilt for `frame.format()`).
- Intermediate frame texture from mpv SW path:
  - Using `bgra` or `bgr0` mpv buffer with `wgpu::TextureFormat::Bgra8Unorm` texture → WGSL `textureSample` returns RGBA with R/B already ordered correctly (texture format `Bgra8Unorm` handles memory B,G,R layout natively!).
  - Force output alpha to `1.0` in fragment shader (`let c = textureSample(...); return vec4<f32>(c.rgb, 1.0);` — use non-premultiplied or premultiplied consistently: NSH `nsh-gpu` docs say colors in `target` are sRGB with premultiplied alpha; opaque output `vec4(c.rgb, 1.0)` satisfies premultiplied requirement trivially since alpha is 1).
  - This guarantees zero byte-4 values from zimg or `bgr0` can never cause transparency/see-through holes.
- Sampler: `mag_filter`/`min_filter` = `Linear` by default, `Nearest` when `picture_scaling == "pixelated"`; address modes `ClampToEdge` on U and V so crop/zoom/UV offsets never wrap or smear neighboring pixels across edges (black bars come from clearing target to black outside picture quad).

### 8.4 GPU UV transform vs mpv `vf` filters (rotation/flip/subtitle rule)

Two categories of geometry transforms with different rules on SW render:

| Transform type | Where applied (SW render baseline) | Why |
|---|---|---|
| Aspect fit/fill/stretch, crop margins / `crop_ratio` (within source pixels), pan/`shift`, zoom `scale`, anchor placement | **wgpu quad UV/viewport transform** | Pure viewport mapping of already-rendered pixels; instant (<16 ms), no mpv reconfiguration, does not mirror text (uniform scale/translate preserves text orientation; crop only cuts edges) |
| Rotation (`transform` 90/180/270 and file orientation tag) and mirror flips (`hflip`, `vflip`, `transpose`, `antitranspose`) | **mpv `vf` filter chain before OSD subtitles** on SW render (`_TURN_FILTERS` / `_FLIP_FILTERS` via `lavfi=[...]` per upstream) | SW renderer ignores `video-rotate` and shaders, and mpv renders subtitles into the SW buffer — flipping pixels after mpv renders would mirror subtitle text! Running inside mpv `vf` keeps subtitles upright and readable |

- Keep `FilterChainState { deinterlace, turn, flip }` inside `PlayerSession` (Rust) and serialize through `_send_filters`-equivalent function producing exact `vf` string with proper `lavfi=[...]` quoting/escaping so inner commas never break the filter list. Only set mpv `vf` when composed string actually changes.
- Crop interacts with transform: crop coordinates in `Video` model — verify from upstream `aspect_calc.py` and `player.py` whether `crop` applies to stored frame dimensions or rotated/shown frame dimensions ("turns and flips ... as the frame is stored" note in `MPV.md` about flips matching VLC). Document exact coordinate basis in geometry module and cover with parity fixtures.
- In Phase 2.8 hardware OpenGL render path, `video-rotate` is handled by mpv GL pipeline where upstream uses it — implement backend-specific `apply_transform(...)` on the session bridge so backend switches never double-apply rotation/flip (track current transform per backend).

### 8.5 Hidden cells, visibility, and resize debouncing

- Compute per-cell `visible` flag from layout (P1.4) and window state (`onModeChange` minimized flag / NSH `lifecycle`): pass as `visible` prop to `gpuView` and to session render bridge.
- When `visible == false`:
  - Render worker calls `mpv_render_context_render` with `skip_rendering = 1`, `block_for_target_time = 0` (consumes/drains frames from mpv render queue without pixel scaling/upload work).
  - `GpuRenderer` skips texture upload and draws opaque/last frame only on view appearance transition; no `GpuWaker::wake()` spam from discarded frames.
  - On transition `false → true`: set dirty/force-render flag so latest frame renders and draws immediately (target: visible picture back within 50 ms per upstream `MPV.md`).
- Resize debounce:
  - `frame.width()` / `frame.height()` from `gpuView` give target pixel dimensions continuously during drag.
  - Keep drawing existing frame stretched via quad viewport every render (live visual feedback with zero lag).
  - Reallocate SW render buffer size (and notify mpv render size change) only after **150 ms** without further size changes (upstream 150 ms quiet-period rule), avoiding constant large-buffer reallocations while divider drags.

### 8.6 Retina scale and coordinate math

- NSH layout coordinates are in **points**; `GpuFrame` exposes both pixel dimensions (`frame.width()`, `frame.height()` in physical pixels) and `frame.scale()` (pixels per point, typically `2.0` on Retina, `1.0` on non-Retina external displays) plus `frame.size()` (points).
- Geometry math in Rust works in logical track pixels for aspect/crop/pan and converts view point sizes from cell `onLayout` (`bounds.width`/`height` in points) consistently; pixel buffer backing size for mpv SW render is `(round(points_w * scale), round(points_h * scale))` so video is rendered at native Retina sharpness, not blurry 1x upscaled.
- Handle window moving between Retina (2x) and external non-Retina (1x) monitors: `gpuView` size/scale changes trigger frame target texture/buffer resize through the same debounce path; subtitle scale/margin formulas (`sub-scale`, `sub-margin-x`) use screen-relative values per upstream `subtitles.py` so on-screen subtitle point size stays consistent.

### 8.7 Phase 2.8 hardware zero-copy path and fallback

Design target from upstream findings + NSH macOS `gpuView` presentation:

- Upstream facts (`MPV.md`):
  - macOS requires **OpenGL 3.2 Core** context profile for mpv VideoToolbox GPU interop (in default 2.1 profile mpv lacks VideoToolbox interop and copies every frame).
  - `MPV_RENDER_API_TYPE_OPENGL` requires an OpenGL context made current on the render thread calling `mpv_render_context_render` and `get_proc_address` resolving GL symbols.
  - NSH `gpuView` on macOS sets each frame's IOSurface as sublayer contents (no copy to screen).
- Zero-copy pipeline to implement and verify:
  1. Per-cell (or shared render-thread pool — design in P2.8 with minimal cross-thread CGL sharing complexity; per-session GL context owned by its render worker is simplest and isolates contexts) `CGLContextObj` created with `kCGLOGLPVersion_3_2_Core` and shared group only if explicitly needed.
  2. FBO backed by texture attached to an `IOSurface` (`IOSurfaceCreate` + `CGLTexImageIOSurface2D`). Pass `MPV_RENDER_PARAM_OPENGL_FBO` (`{ fbo, w, h, internal_format }`) to `mpv_render_context_render`.
  3. Wrap the same `IOSurface` as a Metal texture (`MTLDevice.makeTexture(descriptor:iosurface:plane:)`) — if creating a standalone Metal texture from `frame`'s wgpu device requires the underlying `MTLDevice` pointer (check `nsh-gpu` `GpuContext` exposes `device()` — NSH 0.10.1 `GpuContext` exposes `device()` and `queue()`; verify in local `nsh-gpu` source whether `adapter()`/`instance()` exist — wrapping raw `MTLTexture` into `wgpu` via `wgpu::hal` or performing a Metal blit into `frame` texture via hal command buffer access; **verify exact `wgpu` version interop APIs in pinned crate source during P0.5 spike and document in ADR `0001`**).
  4. Cross-API GPU synchronization: after mpv OpenGL render into FBO, insert GL fence sync or flush before Metal/wgpu samples the IOSurface, and signal completion before returning the surface to mpv's pool; use `frame.on_gpu_done(...)` to hold surface/texture retain until wgpu's frame command buffer completes. Never CPU-spin `glFinish` per frame on render thread if a fence/SharedEvent avoids blocking (measure).
  5. Verify `libmpv` GL fence leak note for libmpv **0.40 and 0.41** (`MPV.md`: leak fixed in 0.42; upstream `FrameFences` deletes last fence of each frame drawn): if runtime libmpv reports version in affected range, implement equivalent fence cleanup or document minimum recommended libmpv version (`0.42+` recommended for HW GL path; dev machine has `0.42.0`).
- Fallback rules:
  - `hwdec-current` observed: if requested `videotoolbox` fails to engage (unsupported codec/format), fall back to software decode (`hwdec = no` + SW render or `videotoolbox-copy`) seamlessly, recording actual active decoder for UI tooltip/Checkup.
  - GL context/render failure or surface creation failure: destroy failed render context on render thread, recreate SW render context, reload same file seeking back to saved `position_ms` (and restoring paused/playing, rate, loop, volume), show one non-blocking notice "Switched to software rendering".

### 8.8 Known display limits

- `gpuView` target is 8-bit sRGB; HDR tone-maps to SDR (§2.2).
- Subtitle rendering in SW path happens inside mpv before frames reach wgpu — subtitles are part of picture pixels and scale with video if our shader zooms UVs! **Important check**: upstream `MPV.md` says "Subtitles stay on show and the same size on screen in Fill and zoom (`sub-pos`, `sub-scale`, `sub-margin-x`)" — for upstream's Copy/Shared paths mpv renders into frame too, and `sub-scale` counteracts `scale`! P2.2 must port upstream's `sub-scale` compensation math from `subtitles.py` so when user zooms `scale = 2.0` via UV, `sub-scale` is adjusted inversely (`~ 1/scale` relative to base) so subtitles stay legible at constant screen size (or are positioned per upstream rule). Test zoom + subtitles visually in both SW and HW paths.
- Hardware reset recovery (surviving macOS GPU restart mid-playback without reloading) is a known stretch item — graceful fallback covers session-level failures; full automatic context-loss recovery across driver resets is not a release blocker if reload restores all state.

---

## 9. UI and UX Specification

### 9.1 Design system, theme tokens, and `ui` layer

- **`DESIGN.md`** maintained from Phase 0.1 onward per NSH skill rules: visual direction, semantic theme tokens (`cssVars` theme file referenced by `nsh.json` `"theme"`), typography/density (compact desktop controls, video cells edge-to-edge), motion tokens (`duration-fast`, `duration-normal`, easing, press scale, overlay fade duration), and **every screen's motion inventory written before its code**.
- **Theme tokens**: define semantic roles (`background`, `foreground`, `card`, `muted`, `muted-foreground`, `border`, `primary`, `primary-foreground`, `accent`, `popover`, `popover-foreground`, `destructive`, plus app-specific media roles such as `video-bg`, `overlay-surface`, `overlay-text`, `overlay-accent` added to theme file so token classes like `bg-overlay-surface` are typed and resolved). Use Tailwind token classes (`bg-background`, `text-foreground`, `bg-overlay-surface`) and `token()` — no raw hex/RGB/HSL in feature presentation code. Playing-cell highlight color or user video `color` label is data/user-selected color and may be passed as data value per NSH token rules.
- **Light and dark**: default media theme dark for video contrast, support system light/dark (`colorScheme` environment + `setColorScheme` per settings) — parameters/settings dialogs and menus checked in both light and dark screenshots before completion.
- **`src/ui/` layer**:
  - Phase 0.1–1 builds core styled wrappers on `nsh/base`: `Button` (`variant`, `size`, `iconOnly` + required `accessibilityLabel` for icon-only buttons), `Slider`, `Switch`, `Checkbox`, `Select`, `Dialog`, `Field`, `Tooltip` wrapper/usage via host `tooltip` prop where supported, `Icon` (single SVG icon set — e.g. lucide SVG assets bundled in `src/ui/icons/` — never emoji or Unicode `▶`/`✕` characters in finished UI).
  - Parts styling rule: `nsh/base` controls are behavior-only and draw nothing until styled — every part (`trackClass`, `thumbClass`, `popupClass`, etc.) styled and visually verified.
  - `nsh-longbridge` decision gate at P2.2: may be installed (`nsh add github:longbridge/nsh-longbridge`) for dense parameter/settings forms. If installed, per its rules it **becomes** the app's styled `ui` layer — features use its components directly (or domain compositions in `src/ui/`) and do not mix raw `nsh/base` controls where library equivalents exist. Its built-in strings get `setTranslator` for i18n (P3.4).

### 9.2 Main window anatomy and layout

```text
AppKit Main Window (id "main", restoreBounds: true)
├── Native macOS menu bar (Menu.setApplicationMenu — system top bar, always available even if titleBar hidden)
├── Window title bar (native titleBar or NSH TitleBar — chosen in DESIGN.md; native recommended for standard traffic lights)
└── Grid Root View (flex-1, bg-background or video-bg)
    ├── GridCanvas (absolute-positioned cells from Rust layout rects)
    │   ├── CellContainer #1 (position absolute from rect, rounded clip optional 0px default sharp video wall)
    │   │   ├── gpuView("nativeplayer/video") filling cell
    │   │   ├── EmptyCell placeholder (when no session/video in slot)
    │   │   ├── Drop indicator overlay (data-drag-over styles, target slot/insertion line)
    │   │   ├── Active cell indicator (subtle accent border or header accent per settings)
    │   │   └── VideoOverlay (tiers Full/Compact/Strip/Mini + persistent marks/line + loading/error banners)
    │   ├── CellContainer #2 ... #N
    │   └── Grid divider handles (hit-width ~8 pt, invisible until hover/drag, cursor feedback)
    └── Empty-grid state (when 0 videos and !preallocate: centered clean prompt with Open Files / Open Folder buttons and drop hint)
```

- Layout coordinates: Rust layout engine returns pixel/point rects `{ x, y, width, height }` in points for given container `(width, height)` (container `onLayout` reports `{ bounds }` with width/height — pass debounced/appropriate sizes to Rust layout store). Position cell wrappers with absolute `left`/`top`/`width`/`height` (style values in points) — deterministic across weights, spans, and future Free Tiles.
- Keep `gpuView` identity stable across cell rearrangements (key by stable slot/session identity) and verify swapping positions changes frame/view location **without** recreating mpv handles or restarting playback.

### 9.3 Grid modes, weights, empty cells, and drag-and-drop

- **`GridState` fields** honored (§6.3): `mode`, `rows`, `cols`, `size`, `is_fit`, `is_linked`, `preallocate`, `cells` (`row`, `col`, `rowspan`, `colspan`), `video_order`, `col_weights`, `row_weights`, `line_weights`, `crop` / `tile_crop` where applicable.
- **Mode behavior and phase availability**:
  - Phase 1 native: `auto_rows` (choose row count for `n` items — extract upstream formula from `grid.py`), `auto_cols`, `fixed` (`rows`×`cols`).
  - Phase 1 fallback (with non-blocking info notice on open; original value preserved in model and round-trip tested): `auto_shapes`, `free`, `mosaic` rendered temporarily as nearest `auto_cols` layout.
  - Phase 3.1 native completion: `auto_shapes` (Fit Shapes, `sizes`, `is_match_shapes`), `free` (Free Tiles `tiles`, `page_shape`, `page_height`, `locked_tiles`, `locked_homes`), `mosaic`. After #25 merges, **zero** modes fall back and all 6 render natively.
- **Weights & dividers**: normalized `col_weights` (sum to 1) and `row_weights` (sum to 1); dragging divider at boundary `k` adjusts shares of adjacent tracks subject to minimum share (e.g. min cell dimension ~60 pt or upstream minimum — read upstream `grid_lines.py`), snapping to equal shares when `grid_line_snap` enabled within threshold. Reset command restores equal weights.
- **Merged cells**: layout honors `rowspan` and `colspan` in `cells` from load. Merge/split edit operations (Phase 3.2, matching upstream `grid_edit.py` capabilities) mutate `cells` transactionally with invariants: no overlapping cells unless upstream explicitly supports overlap mode, every `video_id` in `video_order` placed at most once, `.gpls` output passes upstream `Playlist.parse()`.
- **Drop actions**:
  - Internal tile drag: `drop_action_internal` (`insert` = insert at target position and shift order, `replace`/`swap` per upstream — check how upstream `DropAction` `insert`/`replace` interacts with tile drag vs file drop: read `drag_n_drop.py` and `layout_drag.py` and document exact mapping; when swapping two loaded cells, swap their `GridState` positions without restarting mpv sessions).
  - External file drop: `drop_action_external` (`insert` vs `replace` — read upstream meaning for external drop) and `AddMode` for multiple files (fill empty slots vs new cells vs replace active; upstream defaults verified from `settings.py`/`add_videos.py`).
  - Visual feedback: during drag over a valid target show clear highlight (outline + subtle accent wash via token classes and `data-drag-over:` variant per NSH drag-and-drop docs; insertion line if insert mode); Escape cancels drag cleanly (NSH core handles Escape for built-in `dragValue` drags).

### 9.4 Adaptive cell overlay

Thresholds and rules from upstream `docs/findings/OVERLAY.md` (logical points, 16 px slack hysteresis):

| Tier | Size condition (logical points) | Contents |
|---|---|---|
| **Full** | ≥ 560 × 300 | Title, Parameters, Close; Play/Pause, Previous, Next, seek bar (+ time labels), vertical volume bar on right; plus size/grid-tile controls (Full includes the size and tile buttons that Compact omits — wire grid mode/size quick menu and cell expand/single-mode button) and optional marks/progress line per settings |
| **Compact** | ≥ 300 × 160 | All Full controls **except** the size and tile buttons |
| **Strip** | ≥ 160 × 90 | Title, Parameters, Close; Play/Pause, Previous, Next, and the bar (time/slider strip) — no volume bar or size buttons |
| **Mini** | < 160 × 90 | Play/Pause, Previous, Next, Close, and a seek line along the bottom edge |

- **Hysteresis formula**: tier changes only when `(width, height)` crosses into a new band with ≥ 16 px slack (for example, leaving Full downward requires width < `560 - 16` or height < `300 - 16`; entering Full upward requires width ≥ `560` and height ≥ `300` — implement and document exact asymmetric/slack rule so widening then shrinking by 2 px around a threshold never oscillates; unit-test boundary sweep with 1 px steps up and down).
- **Seek bar & marks**:
  - Slider with immediate drag feedback (`scrubbing` state); formatted time `current / total` (`utils/time_txt.py` formatting rules).
  - Persistent marks (`overlay_marks`, `overlay_marks_shown` from `models/overlay_marks.py`): bookmark ticks, chapter ticks, loop A-B region band — drawn as non-interactive overlays positioned by percentage over the seek track, never blocking slider pointer input.
  - `overlay_line` setting: shows thin progress line at bottom edge even when full overlay is hidden (per `OVERLAY.md` "the progress line and the marks that stay when the overlay hides").
- **Volume bar**: vertical bar on right side (upstream explicitly kept vertical bar, dropped drawing level inside speaker icon box); speaker icon button toggles mute; bar drag adjusts volume within 0..`volume_max`, displays cap behavior cleanly.
- **Loading / Next-Previous stability**: while next file loads (`loading` state), Previous and Next buttons **stay in place and remain enabled/clickable** (so user can skip past a slow file); Play/Pause is dimmed/disabled; time text, seek bar, and volume controls hidden until item ready (upstream `OVERLAY.md` exact rule).
- **Spinner and error**:
  - Buffering spinner is independent of overlay parts/show settings (always shown when loading/stalled regardless of `overlay_show` = `never`). Stalled condition per upstream: while playing (`!paused`), reported `time-pos` has not advanced for **1.0 s** (or 2.5 frames duration for slow/slideshow frame rates per upstream rule).
  - Error status displays title + concise reason and actions `Reload` (reopen current `MediaSource` at last position if appropriate — check upstream reload semantics) and `Next` (advance list) plus `Details` opening error details dialog with copyable technical mpv error and path (`utils/error_txts.py` friendly vs technical split). For local files common errors include file moved/deleted, unsupported codec, permission denied, invalid playlist path.

### 9.5 Overlay visibility, motion, and fade

Settings/model fields (`Playlist` fields mirrored in `SettingsStore` defaults):

- `overlay_show` (`OverlayShow`): `pointer` (show on pointer activity, hide after timeout), `always` (stay shown subject to upstream playing rules — read `models/overlay_rules.py` for exact difference between `always` and `pointer` when playing vs paused and mirror), `never` (hide interactive controls during playback; loading/spinner/error and stopped cells still surface their actions per `OVERLAY.md`: "Stopped, loading and failed cells show what they offer").
- `overlay_delayed` and `overlay_delay`: delay before hiding/showing per upstream `overlay_rules.py` — read upstream `overlay_rules.py` to implement exact condition (e.g. whether delay applies before appearing or before auto-hiding).
- `overlay_timeout`: idle seconds before hiding after pointer stops.
- `overlay_keep_pointed`: keep overlay visible while pointer rests over it (vs only on movement) per upstream semantics — verify in `widgets/video_overlay.py`.
- `overlay_fade`: animate opacity between 0 and `overlay_opacity` using NSH style transition with motion token duration (honor `reduceMotion()` — instant transition or minimal crossfade when reduced motion on); container `opacity` in `[0, 1]` from `overlay_opacity` percent. Never use window-level alpha hacks.
- `overlay_on_load`: briefly show overlay on load (off by default per `OVERLAY.md`). `overlay_on_keys`: show overlay on key presses affecting cell.
- Paused/stopped cells keep overlay visible (or follow upstream auto-hide rules when paused — check `overlay_rules.py` and mirror).

### 9.6 Mouse and trackpad gesture specification

Defaults come from upstream `gridplayer/params/gestures.py` and `settings.py` (`GESTURE_*` constants) — implementer must extract exact upstream defaults into a table in code with a comment citing source lines, rather than assuming. Mechanics and NSH mappings:

| Input | NSH event / API | Behavior rules |
|---|---|---|
| Left click (`button` primary) | `onPress` (`e.clickCount`, `e.position`, `e.modifiers`) | Default click action (upstream default — typically Play/Pause toggle unless `disable_mouse_click_events` or click disabled). Single-click delayed by cancellable timer (~250 ms system double-click interval) when double-click has a bound action so double-click does not cause an extra pause/play toggle |
| Left double-click | `onPress` with `e.clickCount === 2` (verified in P0.4) | Cancel pending single-click timer; run double-click default action from upstream (typically Fullscreen — verify `gestures.py`) |
| Right click | `onContextMenu` (`e.pagePosition`) | Open cell context menu via `Menu.popup(items, e.pagePosition)` targeting that cell (`contextCellId`) |
| Middle / side buttons | `onAuxClick` (`e.button`: `"middle"`, `"back"`, `"forward"`, `"other"`, `"right"`) | Default bindings from upstream `gestures.py` (verify e.g. middle click action, back/forward navigation) |
| Mouse wheel / trackpad scroll | `onWheel` (`e.delta`, `e.deltaMode` = `"lines"` mouse or `"points"` trackpad, `e.modifiers`) | Normalize deltas (1 notch step for `"lines"`; pixel accumulation with threshold per notch-equivalent for `"points"` so trackpad inertia doesn't jump wildly — document formula). Nearest-listener capture prevents outer `Scroll` scrolling. Respect `disable_mouse_wheel_events` / `disable_wheel_seek` migrated flag. Modifier combinations (Ctrl/Alt/Shift/Meta per `gestures.py`) map to zoom/seek/volume as upstream defaults |
| Trackpad pinch | `onPinch` (`e.delta` fractional scale change, `e.modifiers`, `e.position`) | Zoom picture smoothly (`scale` clamped `1.0..10.0`) about cursor when `is_zoom_to_cursor` else anchor — NSH supports `onPinch` natively on macOS |
| Hover & mouse movement | `onMouseMove` (`e.position`, `e.pressedButton`, `e.modifiers` — max 1/frame per NSH), `onMouseEnter`, `onMouseLeave` | Reset overlay hide timer & show overlay on movement (unless overlay rules suppress); reveal cursor if auto-hidden; drive pan when pan gesture active |
| Drag to pan / zoom-select / tile drag | `PanResponder` from `nsh` or `onMouseMove` with `pressedButton` tracking verified in P0.4 | Pan picture when zoomed/pan gesture (`GESTURE_PAN`) active; `GESTURE_ZOOM_SELECT` draws selection rect overlay to zoom into region (implement region selection in Phase 2.3 or 3.3 — basic pan/zoom commands in P1.5); tile rearrange drag starts from drag handle or upstream-defined drag gesture without conflicting with click/pan (rule documented from upstream `drag_n_drop.py`) |

- Every gesture respects `disable_mouse_click_events` and `disable_mouse_wheel_events` playlist flags.
- Keymap bindings use `keymap.bind` with `{ when: "notEditing", repeat: ... }` so typing in `Input` fields never triggers transport/seek/volume keys.

### 9.7 Menus and shortcut presentation

- **Application menu** (`Menu.setApplicationMenu` from `nsh/desktop`, built inside root `effect` so `checked`/`disabled`/`label` follow signals):
  - First submenu = App menu (AppKit titles it with app name): `About NativePlayer` (action opens About dialog), separator, `Settings…` (`shortcut: "mod+,"`), optional `Check for Updates…` (Phase 3.8 — can include earlier as link to Releases page if desired, mark scope accordingly), separator, `Services` if role supported (check `MenuRole` union in `.nsh/types` — only use roles in type), separator, standard `Hide`/`Hide Others`/`Show All` roles if in `MenuRole`, separator, custom `Quit NativePlayer` item with `shortcut: "mod+q"` calling our `requestQuit()` flow so unsaved-changes prompt works (NSH `role: "quit"` quits immediately bypassing prompts — use custom item with shortcut like NSH `nsh/desktop` Quitting doc recommends!).
  - Standard top-level menus for local playback (order and names mirror upstream `params/menu.py` where applicable — e.g. `File`, `Playback`, `Video`, `Audio`, `Subtitles`, `Bookmarks` or under Playback per upstream, `Playlist`, `View`/`Window`, `Help`). Include standard macOS Window menu items (`Minimize`, `Zoom`, `Fullscreen`) using supported `MenuRole` values from `.nsh/types` or explicit handlers.
  - Menu items: `label`, `shortcut` (formatted by NSH automatically — verify `MenuItem.shortcut` expects `mod+s` style; `MenuItem` also uses `when` field for `notEditing` — pass `when: "notEditing"` on MenuItems too so menu shortcuts don't fire while editing text inputs!). Use `submenu` arrays for tracks, aspect presets, grid modes — never fake nested menus by inline expanding.
- **Shortcut double-dispatch prevention (critical)**: NSH `MenuItem.shortcut` and `keymap.bind` can both fire for the same keystroke if both registered. P1.7 must run a focused test pressing `Space` and `mod+s` and verify **exactly one** action dispatch per physical press. Choose and enforce one canonical owner per shortcut (recommended: application menu items use `shortcut` for display/dispatch only for menu-owned global actions like `mod+q`/`mod+,`/`mod+s`/`mod+o`, and cell playback keys use `keymap.bind` without duplicating in a firing `MenuItem` — if `MenuItem` requires `shortcut` for display and also fires, use `keymap.bind` for cell keys and omit `MenuItem.shortcut` or find NSH non-firing label field — verify `.nsh/types` `MenuItem` fields for display-only shortcut label; document chosen solution and unit-test single dispatch).
- **Context menus**: `Menu.popup(items, e.pagePosition)` at right-click point. Keep structure parallel to upstream `params/menu.py` context menu sections for muscle memory, restricted to implemented local features (no dead menu items — items for Phase 2 features either omitted until implemented or explicitly disabled with planned label; prefer omitting until implemented so menus never feel broken).

### 9.8 Dialogs and panels inventory

All overlays/dialogs follow NSH rules: controlled `open` + `onOpenChange` kept in sync, Escape/backdrop dismissal flags set as props (`closeOnEscape`), initial focus left to Dialog (no manual `.focus()` on mount), visible `Field` labels + `accessibilityLabel`, `onChange({ value })` / `onChange({ checked })` object payloads verified per component type in `.nsh/types`, `AlertDialog.show` for destructive/cancel confirmations (promise `{ action }`, with `app.onDialog` test stubs).

Inventory and phase:

| Dialog / panel | Phase / issue | Content (macOS local scope) |
|---|---|---|
| Native open/save panels (`NSOpenPanel` / `NSSavePanel`) | P0.5 #6 | Multi-file open (video extensions), single/multi folder choose, save `.gpls`, save `.m3u` (P3.5), save screenshot, choose legacy settings plist/ini (P2.9); returns paths only |
| Error details dialog | P1.6 #12 | Friendly summary, file path, raw mpv error, Copy Details, Reload, Close |
| Settings dialog | P1.9 #15 (+ P2.9 import button, P3.3 shortcut button, P3.4 language) | Tabs/sidebar sections: General, Playback Defaults, Overlay, Mouse & Gestures, Grid & Saving, Shortcuts (opens/links editor P3.3), About/Licenses info (or separate About dialog) |
| About dialog | P1.9/P3.4 | App version, NSH version, libmpv runtime version & loaded path (live info), license GPL-3.0 notice + license text view (`TextView` markdown or scrollable text), links to GitHub repo/issues (`openUrl`), upstream attribution & translator credits (P3.4) |
| Parameters inspector | Shell P2.2 #17; Audio/Subtitles P2.2; View/Playback P2.3 #18 | Non-modal floating `Window` from `nsh/desktop` (id `"parameters"`, shared signals, ~720×560 default size, remembered bounds via `restoreBounds`) OR modal-less `Dialog` — non-modal floating `Window` recommended so user watches picture while adjusting. Tabs: Playback / Audio / Subtitles / View; top bar target scope (`This Video` / `All Open Videos`) and Copy/Paste Parameters menu |
| Audio Delay / Subtitle Delay dialogs | P2.2 #17 | Numeric ms input, ±50 ms / ±500 ms step buttons (verify upstream steps), Reset; can also live inline in respective Parameters tabs plus separate shortcut-opened dialog matching upstream shortcuts |
| Subtitle Encoding chooser | P2.2 #17 | Dropdown/list of supported encodings from upstream list + current value indicator + Apply/reload behavior |
| Crop Ratio dialog | P2.3 #18 | Ratio presets + custom ratio + clear, applied to `crop_ratio` (clearing custom `crop`) with apply-to-all option |
| Sync Offset dialog | P2.4 #19 | Per-cell offset display in ms/s, ± step buttons (per upstream `sync_offset.py`), reset offsets, frame-align assist while paused |
| Add URLs? | — | **Not included** (streaming deferred). Instead `Open Files…` / `Open Folder…` and `Open Playlist…` native panels cover local needs |
| Bookmarks dialogs | P2.5 #20 core; P3.5 #29 full library | Rename/bookmark label prompt (`Dialog` with `Input` or `AlertDialog.show` `input`), Bookmarks library manager (search, filter scope, sort, rename, delete, jump/open-and-seek), import/export bookmark JSON |
| Sync / Loop point quick editors | P2.1 #16, P2.3 #18 | Loop A/B timecode display & set-at-current buttons inside Playback tab / playback context menu |
| Cell Playlist manager | P3.5 #29 | Virtualized item list for active cell's folder/list, current highlight, Play Selected, Remove from List (in-memory), Reveal in Finder, order/shuffle controls |
| Grid Templates & Grid Edit UI | P3.2 #26 | Save Current as Template (name input), Apply built-in/own templates list, Rename/Delete own templates, Add/Remove row/col, Merge/Split cells (exact subset from upstream `grid_edit.py`) |
| Keyboard & Gesture editor | P3.3 #27 | Search, category & "Only overridden" filters, virtualized action rows with `keymap.label` badges, modal key recorder (suspends app shortcuts while open!), conflict resolution dialog, mouse gesture mapping table, Reset/Export/Import keymap |
| Checkup / Diagnostics & Support bundle | P3.6 #30 | App/system info, libmpv path & version, VideoToolbox support, filter capabilities & active SW pixel format, self-check decode probe result, data/log paths & write checks, Copy Report, Open Logs/Data Folder, Export zip with privacy opt-in for playlist paths |

`nsh/base` `Select`, `Tabs`, `Switch`, `Checkbox`, `Slider` used in these dialogs must each have automated `nsh test` coverage that presses the trigger, selects an option/item by its label, and waits for/asserts the resulting value change (per NSH testing rules — not just checking a heading renders).

### 9.9 Motion inventory, accessibility, and keyboard rules

- Every screen's `DESIGN.md` motion inventory lists: state change, native NSH tool (style transition, `LayoutAnimation`, motion/keyframe, `AnimatedValue`, gesture-driven binding), motion token duration/easing/distance, and reduced-motion fallback. Verified line-by-line using headless `nsh test` and native off-screen runs (`nsh test --target macos --headless` with `app.screenshot(path)` — never occupying the user's screen and never using `agent-desktop`), with light and dark off-screen screenshots run through NSH Design Guides finishing checklist (radius, typography, spacing, alignment, color/token use, hover, pressed, disabled/loading states, motion).
- Overlay motion specifics: fade uses opacity style transition with `duration-fast`/`overlay-fade` token; spinner uses native rotation animation (NSH animated rotation style) or `motions` loop paused when reduced motion; play/pause icon swap crossfades quickly or swaps cleanly without jump; volume bar hover/press uses token transition.
- Accessibility:
  - All actions work by keyboard (Tab order into dialogs, arrow keys in radio groups/tabs/menus where native controls provide it, Enter/Space to activate, Escape to close/cancel overlays).
  - Visible keyboard focus ring (`focus-visible:` classes on controls).
  - Every interactive element has role and accessible name (`accessibilityLabel` for icon-only buttons and standalone switches/sliders — sliders should also expose value semantics via native slider props; check `.nsh/types` for `accessibilityValue` / slider props and set min/max/value as appropriate).
  - Honor `reduceMotion()` from `nsh` and `announce` for non-visual status changes if helpful (e.g. snapshot saved — visual toast plus accessible status).

---

## 10. macOS Platform Integration Specification

### 10.1 `nsh.json` configuration

Canonical fields (exact `nsh.json` keys verified against NSH `docs/project-structure.md` and `nsh check`):

- `"name": "NativePlayer"`, `"id": "com.wade11s.nativeplayer"`, `"version"`: semantic version (`"0.1.0"` initial), `"build"`: integer build number (bumped on release per `docs/RELEASING.md`).
- `"dependencies"`: `{ "player-core": { "path": "ext/player-core" } }` (and `"nsh-longbridge"` only if adopted at P2.2). No `"rust"` or `"root"` keys (mixed mode recognition per `mixed.md`).
- `"theme"`: path to app's theme JSON (`cssVars` with `theme`, `light`, `dark`).
- `"window"`: main window launch config (width/height default ~1280×800, min size per NSH schema keys — verify `window` keys in `docs/project-structure.md`).
- `"fileTypes"`: array of document type entries — at minimum:
  - `{ "name": "GridPlayer Playlist", "extensions": ["gpls"], "role": "viewer", "mimeTypes": ["application/json"]? (omit MIME unless certain macOS doesn't need it; macOS uses `contentTypes`/`extensions` — use only keys in NSH spec, `contentTypes` for UTIs like `"public.movie"` and video UTIs where appropriate) }`
  - Video entries listing common video extensions from upstream `params/extensions.py` (`mp4`, `m4v`, `mov`, `mkv`, `avi`, `webm`, `mpg`, `mpeg`, `ts`, `m2ts`, `mts`, `wmv`, `flv`, `3gp`, `ogv`, etc. — full set generated from upstream video extensions list, plus `contentTypes` such as `"public.movie"` where appropriate per NSH `fileTypes` docs; `role: "viewer"`).
- `"singleInstance"`: **omitted / `false`** (see §10.2 multi-instance policy).
- `"capabilities"`: **omitted** in v1 (standalone app unrestricted — local files anywhere user selects/drops are readable without extra grant plumbing; `network` not needed except update check via `fetch`/`openUrl` which work unrestricted when `capabilities` is omitted). If capabilities are ever declared later, grant `fs.read` roots including `${homeDir}` or document user-picked path grants and `network` for update check hosts — adding `capabilities` is a deliberate reviewed change requiring `nsh test` capability-failure cases.
- Optional `macos` metadata keys (`macos.infoPlist` for `LSApplicationCategoryType` / copyright if supported per NSH `packaging.md` — verified before writing).

### 10.2 File associations, `openFiles`, and multi-instance policy

- With `fileTypes` declared, `nsh package` registers document types in `Info.plist` (`CFBundleDocumentTypes`) and system associations (macOS Launch Services); "Open With → NativePlayer" and dragging a file onto Dock icon deliver files via `Application.on("openFiles", ({ paths }) => ...)` (listener receives **all** paths including ones that launched the app; up to 64 early files buffered until listener attaches per NSH docs — attach listener at module/root startup before heavy UI mount or read initial batch promptly).
- Register listener once at app bootstrap so both cold-start (launch via double-click) and warm-start (app already running, user double-clicks another `.mp4`) route through `intake_paths` (P1.3 #9) without duplicating events.
- **Multi-instance policy on macOS**: NSH docs state on macOS Launch Services runs one instance of an app bundle and opens files through `openFiles` (`secondInstance` is not reported on macOS). We **do not** set `"singleInstance": true` (which is mainly Windows mutex / Linux GApplication semantics, and we don't want to prevent separate processes unnecessarily):
  - Normal Finder open routes to the running app instance's main window and adds/replaces videos per current `AddMode` rules (do not clear a playing grid unexpectedly when double-clicking a file if upstream adds — verify upstream behavior on macOS `openFiles` / `macos_fileopen.py` and mirror!).
  - Users can explicitly launch a separate process with macOS `open -n -a NativePlayer` (document in README and FAQ; each process uses its own `settings.json` safely — guard concurrent settings writes via atomic rename and last-writer-wins, acceptable for explicit separate processes; do not share mpv sessions across processes).
  - Multiple independent grids within one process via `nsh/desktop` multi-window are **not** part of v1 core scope (keeps `CellId` ownership and active-cell semantics simple); floating secondary `Window`s are used for Parameters inspector only and share the single main grid's state.

### 10.3 Command-line interface

Support upstream-aligned CLI behavior (`gridplayer [options] [FILE|FOLDER|PLAYLIST ...]`):

- Positional arguments: local file paths, folder paths, `.gpls` playlists (and local `.m3u` after P3.5). Relative paths resolved against launch `cwd`. Filenames beginning with `-` passed after `--` separator are treated as paths, not flags (upstream README convention).
- Options supported:
  - `--user-data-dir PATH` (store settings, logs, and bookmark store in `PATH` instead of default data directory — precedence over env/default per §6.8, matching upstream).
  - `--help` / `-h`: print concise usage text to stdout and exit `0` **before** initializing GUI windows.
  - `--version` / `-v` (verify non-conflicting flag — upstream uses `--version`): print version and exit `0` before GUI.
  - Unknown options: print error to stderr and exit with non-zero status (upstream README: "Unrecognized options are rejected with an error").
  - Streaming URLs (`http://...` positional arg): reject with clear stderr message and non-zero exit or show in-app notice if GUI already launched — choose deterministic non-zero exit before GUI for pure CLI URL invocation, documented.
- Upstream options intentionally **not** supported (Linux/VLC/self-check specific): `--platform {auto,xcb,wayland}` (reject with unknown option error), and `--self-check` GUI-less decode check is replaced by in-app Checkup (P3.6 #30) — document in README CLI section.

### 10.4 Native file/folder open and save panels

- Implemented in Rust (`ext/player-core/src/platform/macos/panels.rs`) using `NSOpenPanel` and `NSSavePanel` via `objc2-app-kit` (never `Picker.pickImages` — NSH `Picker` only picks images and loads bytes into `File` objects).
- Presentation: prefer `beginSheetModalForWindow:completionHandler:` attached to current NSH window's `NSWindow` (`nsh_platform_macos::presenting_view(mtm)` hook returns an NSView from which `window()` is obtained — check exact `presenting_view` signature in pinned `nsh-platform-macos` crate source) using `run_on_main_thread` task and `block2` completion block bridging to Rust `oneshot` channel resolved by `async fn` module method. Fallback to `runModal` app-modal loop only if window is unavailable (e.g. command-line pre-window open shouldn't happen since open panel is triggered from UI or after window exists).
- Filter types via UTIs (`UTType` / `allowedContentTypes`) or `allowedFileTypes` extension strings: on macOS 14+ `allowedContentTypes` with UTType conforming to movie (`public.movie`), audio (`public.audio` for audio tracks), and explicit extensions for `.gpls` (UTType created with `UTType importedAs` / exported declaration — since `.gpls` is JSON text with custom extension, UTType from extension via `UTType(filenameExtension: "gpls")` handles it cleanly without Info.plist UTType export conflicts).
- Return values: plain absolute POSIX path strings (`panel.URLs` mapped via `URL.path` — `URL.path` percent-decodes filesystem paths natively and handles non-ASCII cleanly) or `null`/`[]` on cancel. Never read file contents into JS for opening videos.

### 10.5 External drag and drop

- Use NSH `onFileDragEnter` / `onFileDragLeave` / `onFileDrop` view props (events `FileDragEnter`, `FileDragLeave`, `FileDrop` in `ops.rs` — `FileDropAt` payload carries drop point where backend provides it; `FileContents` for web links/content — inspect `.nsh/types` exact TypeScript interfaces for `onFileDrop` payload before coding!).
- Convert incoming `file:` URLs to filesystem paths with `fileURLToPath` from `url` standard module (LLRT-compatible implementation in NSH — verify handling of `#`/`%`/spaces) and handle directories by checking `fs/promises.stat` (`isDirectory()`) on background task or Rust `intake_paths` (recommended: pass raw decoded paths to Rust `intake_paths` once, which stats and scans folders on worker thread — single path intake for drag, open panel, CLI, and `openFiles`).
- Per-cell drop targeting: drop handlers placed on each cell container (and grid background for appending into grid) determine target slot/cell and apply `drop_action_external` / `AddMode` rules; show `data-drag-over:` highlight on eligible drop cells during `onFileDragEnter` and clear on `onFileDragLeave`/drop. Track hover count or reset on window leave so highlight never sticks when drag exits window.
- Dropped web links (`https://...` URLs) or `.webloc` files: show friendly notice that streaming URLs are not supported in this local-only version; never open browser or pass to mpv network demuxer silently.

### 10.6 Display/system sleep prevention (IOKit)

- Implement in Rust `platform/macos/power.rs` via `IOKit.framework` (`#[link(name = "IOKit", kind = "framework")]`):
  - `IOPMAssertionCreateWithName(assertionType: CFString, level: IOPMAssertionLevel = kIOPMAssertionLevelOn (255), reasonForActivity: CFString, assertionID: *mut u32)` and `IOPMAssertionRelease(assertionID)`.
  - Assertion type: match upstream `utils/keepawake_macos.py` / `keepawake.py` (likely `kIOPMAssertionTypePreventUserIdleDisplaySleep` `"PreventUserIdleDisplaySleep"` and/or system sleep type for audio-only playback — inspect upstream constant and mirror: video watching prevents display sleep; audio-only local playback follows upstream rule).
- Managed by Rust engine state observer (`0 → ≥1` active-playing cells creates one process assertion; `≥1 → 0` releases it; drop on process exit is automatic via OS power assertion cleanup, plus explicit release on clean shutdown). Setting toggle in Settings allows user to disable sleep prevention (mirrors upstream screensaver/keep-awake setting).
- Verify with `pmset -g assertions` in manual acceptance tests (process name / assertion type appears while playing and disappears within a second after pausing all videos).

### 10.7 Cursor auto-hide

- Implement via AppKit `NSCursor` class methods `hide` and `unhide` on main thread (`run_on_main_thread`):
  - **`NSCursor.hide`/`unhide` are reference-counted globally in AppKit.** Maintain a single boolean `cursor_hidden_by_us` in a Rust mutex/state so we only call `NSCursor.unhide` when `cursor_hidden_by_us == true` (exactly one balanced `unhide` per `hide`), never calling `unhide` blindly when macOS itself hid cursor. Also listen to app deactivation / window `onFocusChange({ focused: false })` to force unhide so cursor never stays invisible over other apps.
- Trigger policy per upstream `player/managers/mouse_hide.py` (extract default timeout and conditions — typically playing video + pointer over video surface + idle beyond timeout; in fullscreen vs windowed rules per upstream): pointer movement above small jitter threshold immediately unhides and resets idle timer. Setting toggle + timeout stored in `SettingsStore`.

### 10.8 Now Playing and media keys

Implemented in Rust `platform/macos/media_session.rs` with `MediaPlayer.framework` (`MPNowPlayingInfoCenter` + `MPRemoteCommandCenter`), `objc2` / `objc2-foundation` and `block2` matching `objc2` version resolved by NSH in `Cargo.lock`:

- **Now Playing metadata dictionary** set via `setNowPlayingInfo:` (keys via extern framework constants — link exact symbols, don't hardcode wrong strings):
  - `MPMediaItemPropertyTitle`: current item title (track title from file metadata if available via `metadata` mpv property or filename stem per upstream `media_session_macos.py` — inspect upstream and match).
  - Optional `MPMediaItemPropertyArtist`/`AlbumTitle` or folder name per upstream.
  - `MPNowPlayingInfoPropertyPlaybackDuration` (`NSNumber` double seconds), `MPNowPlayingInfoPropertyElapsedPlaybackTime` (`NSNumber` double seconds), `MPNowPlayingInfoPropertyPlaybackRate` (`NSNumber` double: `0.0` when paused, session `rate` when playing — macOS uses rate to extrapolate progress between updates).
  - Set `MPNowPlayingInfoCenter.playbackState` property to `MPPlaybackStatePlaying` (playing) or `MPPlaybackStatePaused` (paused) — verify enum integer constants from MediaPlayer headers.
  - Clear (`setNowPlayingInfo:nil`, `playbackState` stopped) when no session is eligible.
  - Update cadence: on active target change, file loaded, pause/play, rate change, seek completion, and periodic ~1–2 s refresh while playing (never per frame).
- **Remote commands** on `MPRemoteCommandCenter.sharedCommandCenter`:
  - Commands enabled and handled via `addTargetWithHandler:` (retain returned target tokens; remove all on teardown): `playCommand`, `pauseCommand`, `togglePlayPauseCommand`, `stopCommand` (if upstream maps), `nextTrackCommand`, `previousTrackCommand`, `changePlaybackPositionCommand` (`positionTime` double seconds → exact seek).
  - Return proper `MPRemoteCommandHandlerStatus` (`Success` = 0, failure code for rejected command per MediaPlayer headers).
  - Handler blocks run on main thread → only enqueue command into Rust engine queue (non-blocking, never lock session `_telling` inside ObjC callback).
  - Targets registered **once** in Rust engine global lifetime (not per cell or per render — prevent stacking duplicate handlers; test opening/closing 20 cells then pressing Pause once pauses once).
- **Target cell policy**: mirror upstream `utils/media_session.py` / `media_session_macos.py` (active cell vs last playing cell — read source and document); metadata shown in Control Center always corresponds to the cell media keys control so behavior is predictable.

### 10.9 Application data, logs, and legacy settings import

- Data directory layout (`${dataDir}` per §6.8):
  - `settings.json` — global settings (written by Rust `SettingsStore`, atomic).
  - `bookmarks.json` — global per-file bookmark library (`FileBookmarks` list — atomic writes, §P2.5).
  - `logs/` — rotating logs `nativeplayer.log` (+ `.1`–`.3` at ~10 MB) and `panic.log` (P3.6).
  - NSH `Storage` key-value store also exists for small UI flags, but prefer explicit typed JSON files via Rust for settings/bookmarks so `--user-data-dir` and diagnostics export paths are fully deterministic and inspectable.
- Legacy GridPlayer `QSettings` import (P2.9 #24): detailed rules in §6.8. Reads binary/XML `.plist` via `plist` crate and Qt INI via parser, maps local keys and `keymap_overrides`, converts Qt macOS shortcut strings to NSH keystrokes with table-driven tests from real PyQt6 output, ignores non-local settings with summary report, backs up existing NativePlayer settings before manual re-import, never writes to legacy files.

---

## 11. Testing, Parity, and Performance Specification

### 11.1 Local verification loop, headless modes, and `e2e` tiers

Owner-confirmed testing policy (see `AGENTS.md` §4, including its visual-acceptance carve-out): **NSH built-in `nsh test` in headless mode first; `e2e` second; `agent-desktop` (and all physical mouse/keyboard desktop automation) strictly forbidden.** Routine non-visual verification runs pure headless or with windows kept off-screen, so it **never occupies the user's display or steals keyboard focus** and can run at any time without asking. **Exception for visual acceptance**: when an acceptance criterion requires visual evidence (screenshots, light/dark appearance, layout spacing/overlap checks, overlay/dialog layering over video, or other visual aspects), a scoped local non-headless run (`nsh test --target macos <single-visual-test-file>` without `--headless` and without `--foreground`) is permitted under all safety guardrails in `AGENTS.md` §4.

**Tier 1a — Pure headless `nsh test` (primary workhorse):**

- Commands: `nsh test`, `nsh test <file>`, `nsh test --filter "..."`, `nsh test --junit test-results.xml`. Runs without any window, files run in parallel (`-j`), links app Rust crate registries in NSH's headless runner.
- Supports NSH native test facilities (verified in official `docs/testing-and-trace.md` and `nsh test --help` for 0.10.1):
  - **Native module stand-ins** via `open(entry, { modules: { "player-core": { ... } } })` — replaces exports or members of `player-core` (and other native modules) with values (keep synchronous function shape) or functions (return Promises). Only the specified keys are replaced; other exports stay real. Headless-only (NSH rejects `modules` with `ERR_NSH_TEST_UNSUPPORTED` under `--target`).
  - **Network stubbing** (`network` routes — default fail closed unless `"live"` given; irrelevant to local-only playback except update checks later).
  - **Manual clock** (`open(entry, { clock: { time } })` + `await app.clock.runFor(ms)` / `fastForward(ms)` / `setSystemTime`) — drives timers, animations, `waitFor` deterministically without real sleeps (ideal for overlay timeouts, fades, single/double-click disambiguation, `TimeAhead`-adjacent UI scheduling).
  - Playwright-style selectors (`id:`, `label:`, `role:`, `text:`, regex, `>>`, `nth=`), `app.press` (second press within 500 ms counts as double click), `app.onDialog`, `app.openedUrls()` (URLs recorded, never opened in browser), isolated test clipboard, and Jest-style `expect(...)`.
- Proves: UI composition, signal reactivity, command dispatch, dialog/menu flows, settings/store updates, and module call contracts. Does **not** mount AppKit views on a real display or render `gpuView` IOSurfaces on a screen.

**Tier 1b — Native off-screen AppKit host: `nsh test --target macos --headless`:**

- Verified from NSH 0.10.1 `nsh test --help` (`--headless` flag with `--target`): runs the **real macOS AppKit development host linked with our Rust crate**, with *nothing shown on this machine's screen, nothing left running after the run ends* (windows stay off the screen; host rendering and pictures are the platform's own).
- Provides real platform input, real platform dialogs (`app.dialogs()` / `onDialog` presses native alert buttons), isolated clipboard/URL handling, and **`app.screenshot(path)` / `app.window(id).screenshot(path)`** capturing native window renders — used to produce light and dark visual evidence **off-screen** without `nsh run` windows or `agent-desktop`.
- Important constraints: `modules` and `host.handlers` are **unsupported with `--target`** (reject with `ERR_NSH_TEST_UNSUPPORTED`); put `modules`-based tests in separate files run by default `nsh test`. With `--target` (or `--trace`), test files run sequentially. Do not pass `--foreground` and do not pass `--headed`.
- Tests in this mode run against real `player-core`: idle UI tests never create mpv handles (lazy library loading §7.1); explicit playback integration tests open small `testdata/` clips with audio disabled (`ao="null"` pre-init option or engine test audio-null config — never audible speaker output) and use `app.screenshot` + off-screen pixel/frame assertions to verify picture presence, aspect/geometry, overlay layering, and subtitle orientation.

**Tier 1c — Scoped local non-headless visual acceptance (owner carve-out in `AGENTS.md` §4):**

- Allowed on the local Mac **only** for visual acceptance (screenshots, appearance/layout/layering visual verification): `nsh test --target macos <single-visual-test-file>` without `--headless` and without `--foreground`. Non-visual suites stay pure headless (Tier 1a).
- Must obey every `AGENTS.md` §4 guardrail: isolated `/tmp` `dataDir` + safe `ShellLaunchOverrides` via `host.params`, silent media (`ao="null"`, volume `0`), recorded-only `openUrl` (`app.openedUrls()`), no real clipboard/Trash/user-profile/global media-key access, NSH test-driver input only, `pressClose()` + `dispose()` cleanup in `finally`, verified zero leftover windows and zero `*-macos-host` processes afterwards, followed by pure headless `./scripts/ci-verify.sh` green.
- Screenshots committed from this tier are genuine `app.screenshot` captures (visually and pixel verified, ≤1200 px wide) in new `docs/screenshots/...` paths, never fabricated or used to overwrite historical evidence; pure headless tests remain responsible for merge-gating behavioral assertions on GitHub `check`.

**Rust tests:**

- `cargo test` (and `cargo check --all-targets`) inside `ext/player-core`: pure logic tests with an injectable fake mpv backend plus real-libmpv dynamic-load integration tests (`ao="null"`, SW render into memory buffers, RAII handle cleanup). `nsh test` also compiles/runs app Rust crate tests per NSH's loop.

**Tier 2 — `e2e` framework (`e2e` + `@e2e-dev/desktop`) for cross-feature end-to-end flows:**

- Exact version pinning (desktop engine is experimental per its README): `e2e@0.26.1` and `@e2e-dev/desktop@0.1.1` with **no `^`** in `package.json` `devDependencies` (upgrades only via reviewed chore PRs). Run with `npx e2e ...` (Node `v26` on dev machine satisfies `>=24.8.0`). Keep `e2e.config.ts` and `e2e/tests/*.e2e.ts` type-clean alongside `nsh check` via clean tsconfig `include`/`exclude` configuration (never `@ts-ignore`); gitignore `node_modules/` and `.e2e/`.
- Config uses `desktop({ physicalInput: false })` (default): `app.open()` launches the built `.app` **in the background** and drives it via the macOS Accessibility API and the app's own event queue — **pointer and keyboard focus of the user are untouched**. Never pass `--headed` or enable `physicalInput: true` in routine tests.
- Isolation: every test launches with a fresh temporary `--user-data-dir` (passed via fixture/launcher `launchArguments`) and cleans it up; `workers: 1` for desktop targets; never read or drive a user-opened running instance.
- Known `@e2e-dev/desktop` constraints to respect: **macOS application menu bar is not readable** (verify menu contents/enablement in `nsh test`; in `e2e` trigger commands via keyboard shortcuts); unsupported APIs (`getByPlaceholder`, `toBeInViewport`, `toBeEmpty`, `blur`, `longPress`, `dragTo`, `setInputFiles`, tap `modifiers`, `selectOption({ index })`, `app.clearState()`, `app.back()`, `video: 'on'`) fail explicitly. Use deterministic `screen`/`getByRole`/`getByLabel`/`getByTestId` locators and `expect` assertions (`testID` maps to AppKit `AXIdentifier`), all assertions at test end, one behavior per test, each test passing standalone twice.
- Host prerequisites: run `npx e2e doctor` before local `e2e` runs (checks driver, **Accessibility** and **Screen Recording** permissions of the host process, and `appPath`). If permissions are missing, ask the user once to grant them in System Settings — never install or fall back to `agent-desktop`. Live MCP sessions via `e2e` MCP leave `headed` false/unset and always end with `close_session`.
- Prefer deterministic locator steps over LLM `agent.act` steps in pass/fail suites (no external model API keys required for tests).

**CI and branch protection:**

- `P0.1` (#2) includes a lightweight `.github/workflows/ci.yml` on `macos-15` (arm64, free on public repositories) running `cargo test --locked` (in `ext/player-core`), `nsh check`, `nsh build`, headless `nsh test --junit test-results.xml`, and Python packaging/release/benchmark self-tests (NSH headless tests need no display per official docs). Native visual acceptance runs on demand through `.github/workflows/native-cloud-test.yml` (`workflow_dispatch`).
- Branch protection on `main` is enabled after the first CI run, requiring PR + green status checks (`strict: false`) and squash merges (with `--auto` for `allow_auto_merge`). Optional `@e2e-dev/desktop` checks are not configured in-repo (there is no `package.json`); automated verification relies on headless `nsh test` and `native-cloud`.

**Hardened release checks:** NSH hardens release bundles (`eval`/`Function` removed, shared prototypes frozen). `nsh test` already tests hardened bundles per NSH sandbox docs; verify packaged build smoke test (off-screen/CLI checks such as `codesign`, `spctl`, and headless launch smoke) and never rely on `eval` or string-generated code in app or dependencies.

### 11.2 Python golden-master parity harness

Pure upstream algorithms are translated to Rust with **mechanical differential testing**, not eyeballed similarity:

- Upstream checkout pinned in `.cache/gridplayer-upstream` (gitignored, persistent across reboots unlike `/tmp`), cloned from `https://github.com/vzhd1701/gridplayer` at exact commit **`0d395209d6a59a98c64019ab0fbe92d147602f83`** recorded in `scripts/parity/baseline.json`. Python runs in isolated `uv` temp environments with temporary `HOME`, `QT_QPA_PLATFORM=offscreen`, and temporary data dirs — never touching real user preferences or system Python packages.
- Scripts under `scripts/parity/` run with `uv` in an **isolated temporary environment** (never modify user's global Python):
  - Install exact upstream runtime deps needed for model imports (`pydantic` matching pyproject range, `pydantic-extra-types`, `pycountry`, `PyQt6` only where module imports `PyQt6` — `uv run --with ...` in temp venv; run with `QT_QPA_PLATFORM=offscreen` and create a minimal `QCoreApplication` if `QSettings` in `settings.py` requires it, using a temporary `--user-data-dir` so tests never touch real user preferences!).
  - Export input → expected-output JSON fixtures into `tests/fixtures/parity/` (committed compact JSON so `cargo test` runs offline on any machine without Python).
- Parity suites:
  - `aspect_calc.py` geometry: ≥ 500 randomized + boundary cases across view modes, custom ratios, crop margins/ratios, anchors, shifts, scales, transforms, portrait/anamorphic/SAR inputs (P1.5 #11).
  - `free_tiles.py` operation sequences: ≥ 100 sequences replayed on `FreeTiles` in Python vs Rust, asserting resulting tile boxes/homes within `1e-4` share tolerance (P3.1 #25).
  - Natural sort and folder ordering (`list_files.py` comparator): ≥ 50 tricky filename arrays (P1.3 #9).
  - `subtitles.py` `sub-scale`/`sub-margin-x`/color format conversion cases (P2.2 #17), filter graph composition cases from `audio_effects.py`/`deinterlace.py` (P2.2/P2.3), `time_txt.py` formatting cases (P1.6).
  - `GridState` / `Playlist` settings mapping (`settings_bindings.py` `GRID_STATE_ATTR` round-trips between flat keys and `grid_state` model, P1.2/P1.9).

### 11.3 `.gpls` corpus testing

- Fixture corpus in `tests/fixtures/gpls/` (each case stored as input `.gpls` + normalized expected JSON or assertions): generated by running upstream `Playlist.dumps()` / `Playlist.parse()` at the pinned baseline commit, plus hand-built hostile inputs.
- Required coverage (also listed in #8 acceptance):
  - Empty/minimal playlist; full multi-video playlist with merged cells (`rowspan`/`colspan`), weights, `video_defaults`, `snapshots`, `bookmarks`, local `lists`.
  - `VideoCrop`, `WindowState`, `VideoShift`, `Color`, `AudioSelection`/`SubtitleSelection` variants — all shapes verified from actual Pydantic dumps.
  - Legacy migrations each individually and combined (`paused`, `repeat`, `aspect`, `end_action` legacy names, `disable_click_pause`, `disable_wheel_seek`, `disable_overlay`, `overlay_hide_on_timeout`, `track_changes`, legacy audio/subtitle keys).
  - Legacy `#GRIDPLAYER` text format (`#P:`, multiple `#V<idx>:` indices out of order vs path order, BOM, CRLF line endings).
  - UTF-8 BOM, non-ASCII filenames, relative paths with `..` and subdirectories, `Save As` into deeper/different directory.
  - Invalid entries mixed with valid ones; wrong `format`; `version` omitted/`1`/`2`/`0`/`true`/`"1"` cases.
  - Unknown extra keys at playlist, `Video`, `GridState` levels and non-local `http(s)` video entries — verify open→save round-trip preserves unknown keys and (per §6.7) preserves raw non-local video entries in place of documented policy without feeding them to mpv.
- **Reverse compatibility check**: dev script validates Rust-serialized `.gpls` files through upstream `Playlist.parse()` (raises on any schema violation upstream rejects). Run in local parity script and record result in PR/issue evidence.

### 11.4 `nsh test` UI and interaction testing

Follow NSH testing guide (`docs/testing-and-trace.md` and local `.nsh/types` test declarations — look up exact test API method names before writing tests):

- **Isolate module dependencies with NSH's built-in `modules` stand-ins** in pure headless `nsh test`: pass `open("./App.tsx", { modules: { "player-core": { "<ExportName>": <value-or-async-fn> } } })` so UI tests never spawn real mpv sessions, never play audio, and never depend on developer-machine files. Each `open` creates a fresh engine and app instance (tests in one file run sequentially; separate files run in parallel on separate engines), and apps opened by a test close when it ends. Stand-in keys must name real exports/members from `.nsh/types` (typos only log a warning — verify stand-in calls in assertions so a wrong key name cannot silently pass against a real function!). For `cargo test` Rust unit tests, keep an injectable `MpvBackend` trait fake for state-machine tests. Never use `modules` in files run with `--target`.
- For every overlay and control added by a feature: press its trigger, press option/item by label (or `label:` selector), and wait/assert expected state:
  - Example patterns per NSH skill: `await app.press("label:Theme")`, `await app.press("Dark")`, `await app.waitFor("...")`; use `accessibilityLabel` on icon-only buttons and `Select`s so `label:...` selectors find them reliably; use `testID` on parts not reachable by label.
  - `AlertDialog.show` tests via `app.onDialog((dialog) => "Save")` choosing buttons by label to exercise Cancel/Save/Discard branches.
  - Slider interactions: use documented test API methods (`nsh/test` reference — check whether `press`, `type`, `drag`/`scroll` or slider value helpers exist; use real API from `.nsh/types`).
- Test keyboard single-dispatch and `notEditing` behavior with actual key simulation supported by test runner (look up method on `app` in `.nsh/types`); if test runner simulates key bindings, assert one command per press.
- Tests never leave timers/effects running past component unmount (unmount cleanup verified — `open` cleanup hooks or closing app per `nsh/test` docs).

### 11.5 Scenario acceptance checklist (automated headless/off-screen first)

Upstream's `tests/real_app/scenarios/` contains ~75 scenario modules that drove real VLC/MPV playback on real desktops. Since our architecture differs (no Qt/VLC, direct libmpv Rust), port their **behavioral assertions** primarily into **automated tests** — `nsh test` headless (pure UI/state logic with `modules` stand-ins) and `nsh test --target macos --headless` (off-screen real AppKit host + real libmpv decode with `ao="null"`, position/loop/assertion state read from Rust signals, and `app.screenshot` verification) — plus **`e2e`** for cross-feature user flows on the built `.app`. Record each scenario's automated test location and latest result in a concise index per phase under `tests/scenarios/` (manual steps only as a supplementary reference for the human at milestone exit gates, never driven with `agent-desktop`).

Map of local-relevant upstream scenarios by phase:

| NativePlayer phase | Upstream scenario files to convert to acceptance steps |
|---|---|
| Phase 1 (MVP) | `playback.py`, `navigation.py`, `reopen_closed_video.py` (reopen closed is P3.3 unless included), `aspect_ratio.py`, `crop_ratio.py` (P2.3 full, basic P1.5), `video_view.py`, `pixel_shape.py`, `grid_lines.py`, `grid_edit.py` (P1 basics + P3.2), `grid_templates.py` (P3.2), `grid_fit_sizes.py`, `grid_cell_size.py`, `single_mode_crop.py`, `single_mode_fixed_strip.py`, `single_mode_show_big.py`, `single_mode_strip.py`, `click_events_off.py`, `duplicate.py` (open same file in multiple cells — local duplicates must work!), `settings.py` (local subset), `window` behaviors (tests in `tests/test_window_title.py`) |
| Phase 2 (Precision & params) | `short_loops.py`, `mpv_frame_steps.py`, `mpv_seeking.py`, `mpv_transport.py`, `mpv_basics.py`, `mpv_subtitles.py` (mpv-specific subtitle checks minus stream-only), `subtitle_style.py`, `subtitle_delay` / audio delay (covered by parameter scenarios), `audio_effects.py`, `tracks.py`, `dubs.py` (external audio), `external_audio_jump.py`, `volume_past_full.py`, `video_parameters_*.py` local cases (`video_parameters.py`, `video_parameters_audio.py`, `video_parameters_subtitles.py`, `video_parameters_view.py`? use exact existing names — `video_parameters_playback.py`, `video_parameters_time.py`, `video_parameters_synced.py`, `video_parameters_unloaded.py`, `video_parameters_each` unit tests), `sync_offset.py`, `seek_sync_scrub.py`, `marks.py`, `picture.py`, `picture_effects.py`? (verify exact names: `picture.py` and `picture_effects.py`? `picture.py` and `picture_effects` — check directory listing: `picture.py`, `pictures.py` — verify and cite exact names), `mpv_low_video_memory.py` (adapt to software fallback concept), `mpv_hidden_cells.py` (hidden cell pacing), `mpv_deinterlace.py` |
| Phase 3 (Advanced layouts & polish) | `free_tiles.py`, `free_tiles_arrange.py`, `free_tiles_edit.py`, `free_tiles_fill.py`, `free_tiles_gaps.py`, `free_tiles_lock.py`, `free_tiles_over.py`, `free_tiles_push.py`, `mosaic.py`, `grid_own_templates.py`, `grid_templates.py`, `free_tiles_lock` etc., keymap/gesture unit tests (`tests/test_keymap_gestures.py`), translation timing (`tests/test_translation_timing.py`), `browser_cookies` / `streams` / `live*` / `hls*` / `ytdlp*` scenarios are **explicitly out of scope** (skip). |

Also every release phase captures screenshots (light and dark) of main grid, overlay tiers, Settings, and Parameters tabs via `app.screenshot(path)` — off-screen in `nsh test --target macos --headless` (cloud `native-cloud` or local off-screen where permitted), or via scoped local non-headless visual acceptance (Tier 1c, `AGENTS.md` §4 guardrails) when local visual evidence is chosen — and includes them in the milestone's closing summary (committed under `docs/screenshots/` and linked). Context menus are native NSMenus outside window capture — verify their structure and `checked`/`disabled` state in `nsh test` and via shortcut triggering in `e2e`.

### 11.6 Performance targets and measurement

Initial engineering targets to validate during Spike and Phase 2 (treat as budgets to measure and report, adjusting only with recorded hardware-specific evidence):

- **UI responsiveness**: opening a native menu, opening Settings/Parameters, dragging grid divider, or toggling play/pause never blocks main thread on mpv or disk. Main-thread handler budget target < 16 ms (well inside NSH's 2000 ms call budget and upstream GUI-latency goals).
- **Playback rate stability**: local files play at correct rate (`rate = 1.0` → `time-pos` advances within ±1% of wall clock over 60 s at low load; under overload CPU-bound software decode, upstream lets load show rather than silently desyncing audio/video — document frame-drop behavior of mpv render loop and keep audio/video sync).
- **Target loads to measure** (Apple Silicon baseline — record exact chip model, e.g. M1/M2/M3/M4, macOS version, and release vs debug build):
  - 1×, 4×, 9×, 16× 1080p30 H.264 local files.
  - 4× 2160p30 HEVC local files.
  - Metrics: process CPU %, RSS memory MB, frame updates/sec per cell, audio continuity, resize frame smoothness.
  - Report both Phase 1 software render baseline and Phase 2.8 hardware decode path (`docs/benchmarks/p2.8-hardware-decoding.md`); hardware path target ≥ 40% CPU reduction at 9×1080p30 vs software baseline on same clips (verify on hardware, record actual numbers).
- **Memory hygiene**: opening and closing 16 videos repeatedly (100 cycles) returns RSS within ~10–15% of post-launch baseline after ~10 s idle (no accumulating `wgpu::Texture`, `IOSurface`, `mpv_node` or thread leaks). Every `mpv_command_ret`/`mpv_get_property` returning `MPV_FORMAT_NODE` frees node contents via RAII guard exactly once.

---

## 12. Packaging, Code Signing, and Distribution

### 12.1 libmpv build strategy: dev Homebrew vs release MPVKit

- **Development**: dynamic loading picks up `/opt/homebrew/lib/libmpv.2.dylib` (Homebrew `mpv` already installed on primary dev machine, version `0.42.0_1` — supports client API well above 2.2). Do not hardcode Homebrew paths into release artifacts.
- **Release**: bundle MPVKit's prebuilt single-file macOS `libmpv` dylib (`MPVKit` linked into one dylib per upstream `MPV.md`; full GPL build with FFmpeg statically inside).
  - Pin exact MPVKit version/tag, download URL, SHA-256, and architecture slice in `packaging/mpvkit.lock.json`; fetch script verifies SHA-256 every time.
  - Copy into `NativePlayer.app/Contents/Frameworks/libmpv.2.dylib` after `nsh package --target macos`.
  - Runtime `libloading` search order (§7.1) puts `Contents/Frameworks/libmpv.2.dylib` **ahead of** Homebrew paths, and Checkup reports the actual loaded path so any regression is immediately visible.

### 12.2 `otool -L` dependency audit

- `scripts/audit_dylib_deps.sh` runs `otool -L` on bundled `libmpv.2.dylib` and parses dependency paths:
  - Allow `/usr/lib/...` and `/System/Library/...` (and `@rpath/...` / `@loader_path/...` only if every referenced bundled dependency is itself bundled in `Contents/Frameworks` and audited recursively).
  - Fail build on `/opt/homebrew/...`, `/usr/local/...`, or any absolute user/developer path — prevents accidentally shipping an app that only runs on developer machines.
  - Also run `otool -L` on main app executable `Contents/MacOS/<binary>` to ensure it links only NSH's expected system frameworks and no Homebrew dylibs.

### 12.3 rpath configuration

- Main executable needs `LC_RPATH` entry `@executable_path/../Frameworks` so any `@rpath` references inside `libmpv.2.dylib` resolve into `Contents/Frameworks`:
  - Root `.cargo/config.toml` target `rustflags = ["-C", "link-arg=-Wl,-rpath,@executable_path/../Frameworks"]` for `aarch64-apple-darwin` (and `x86_64-apple-darwin` if built), because crate-level `rustc-link-arg` does not propagate to NSH's generated host binaries (`nsh run`/`nsh check`/`nsh test`/`nsh package`).
  - Packaging script also checks `otool -l` and adds idempotently via `install_name_tool -add_rpath @executable_path/../Frameworks` and removes accidental `/opt/homebrew/lib` rpaths with `-delete_rpath` (ignore error only when rpath not present).
- Verify all NSH commands still run cleanly with root `rustflags` set (`nsh run` host binary also gains a harmless extra rpath entry; confirm no SIP/hardened issue — rpath relative to executable is standard and safe).

### 12.4 Code signing and notarization order

- Two modes in `scripts/package_macos.sh`:
  - **Ad-hoc** (default local test): `SIGN_IDENTITY="-"` (`codesign --force --sign - ...` — no Apple timestamp needed), no notarization. Gatekeeper quarantine bypass via right-click Open or documented `xattr -d com.apple.quarantine` for local testers (same caveat upstream README gives for its unsigned DMG).
  - **Developer ID release**: `SIGN_IDENTITY="Developer ID Application: <Name> (<TEAM_ID>)"`, `--options runtime` (Hardened Runtime) and `--timestamp` (Apple secure timestamp).
- **Order** (NSH docs + Apple best practice):
  1. Copy `libmpv.2.dylib` (and any other bundled dylibs, deepest first) into `Contents/Frameworks/` and fix install names/rpaths **before** signing.
  2. Sign `libmpv.2.dylib` first with entitlements (none or minimal library entitlements — no sandbox).
  3. Sign `NativePlayer.app` bundle last with `packaging/entitlements.plist` (minimal hardened-runtime entitlements; no App Sandbox). Never use `--deep` to sign; sign inner executables/dylibs explicitly inside-out.
  4. Verify with `codesign --verify --deep --strict --verbose=2 NativePlayer.app` and inspect flags (`codesign -dvv` shows `flags=... runtime`).
- **Notarization (Developer ID only)**:
  - Build signed DMG containing `.app` and `/Applications` symlink.
  - Submit via `xcrun notarytool submit <dmg> --keychain-profile "$NOTARYTOOL_PROFILE" --wait` (or App Store Connect API key flags `--key` / `--key-id` / `--issuer` in CI from protected secrets files — never CLI password literals).
  - Require final status `Accepted` (if `Invalid`, fetch `notarytool log` and print to stderr for debugging, fail script).
  - Staple: `xcrun stapler staple <dmg>` (also staple `.app` via zip before DMG if submitting app separately — submitting DMG staples DMG; staple `.app` if distributed standalone too) and validate `xcrun stapler validate`.
  - Assess with `spctl -a -vv -t exec NativePlayer.app` and `spctl -a -vv -t open --context context:primary-signature <dmg>` — both must be `accepted` with source `Notarized Developer ID`.
  - Simulate browser quarantine (`xattr -w com.apple.quarantine ...` on copied `.app` + `open` via Launch Services) to verify real first-launch experience.

### 12.5 DMG layout and non-sandboxed distribution

- Non-sandboxed `.dmg` outside App Store: **no `com.apple.security.app-sandbox` entitlement**. Consequences:
  - Absolute local paths stored in `.gpls` playlists open directly without security-scoped bookmarks — simpler and matches user expectations when moving playlists between GridPlayer and NativePlayer.
  - User-selected or dropped files work with plain POSIX paths (no per-path sandbox grant expiry).
- DMG built natively with `hdiutil` (`UDZO` compressed): volume name `NativePlayer`, contains `NativePlayer.app` and symlink `Applications → /Applications`, optional small `README` or license link. `create-dmg`/ImageMagick not required (matches upstream commit `0d39520` direction). Sign DMG itself with Developer ID + timestamp before notarization.
- App metadata in `Info.plist`: `CFBundleIdentifier` (`com.wade11s.nativeplayer`), version/build, `CFBundleDocumentTypes` for `.gpls` and video types, icon, category `public.app-category.video`, `NSHumanReadableCopyright` including GPL-3.0 notice and upstream attribution credit. Verify macOS minimum version matches VideoToolbox/OpenGL baseline and NSH host requirements.

### 12.6 GPL compliance checklist

Before publishing any binary release:

- [ ] `LICENSE` (GPL-3.0 text) included in repo and linked/shown in app About → License view.
- [ ] Release tag on GitHub contains **complete corresponding source** (Rust crates, TSX sources, build scripts, `nsh.json`, packaging scripts, parity scripts) needed to rebuild the binary, plus clear `README.md` build instructions (`docs/DEVELOPMENT.md` and `packaging/README.md`).
- [ ] Exact libmpv source availability documented: MPVKit release tag/commit used to build the bundled dylib + link to MPVKit's source/build scripts and a note of which libmpv version it contains (`mpv-version` recorded in release notes and Checkup). Because libmpv is dynamically linked, users can also replace `libmpv.2.dylib` in `Contents/Frameworks` with a compatible rebuilt version (and relaunch after clearing signature cache — document LGPL/GPL dynamic replacement note per NSH `nshm.md` note on dynamic libraries; users re-signing ad-hoc locally is explained).
- [ ] File headers / `NOTICE` or `docs/ATTRIBUTION.md` attribute ported algorithms/models and formats to GridPlayer by `vzhd1701` (GPL-3.0-or-later) and credit community translators.
- [ ] Release notes and About dialog state GPL-3.0-or-later license and provide URL to source repository (`https://github.com/Wade11s/native-player`).
- [ ] Original branding: NativePlayer name and icon, not passing off as official GridPlayer release.

---

## 13. Milestones, Issues, and Phase Exit Gates

### 13.1 Milestones and tracking overview

- **Tracking Issue (pinned)**: [#1 — [Tracking] NativePlayer macOS Local Player — Implementation Roadmap](https://github.com/Wade11s/native-player/issues/1)
- **Milestone #1**: [Phase 0 · Rendering & Playback Core Spike](https://github.com/Wade11s/native-player/milestone/1) — 5 sub-issues
- **Milestone #2**: [Phase 1 · Local Multi-Video MVP](https://github.com/Wade11s/native-player/milestone/2) — 9 sub-issues
- **Milestone #3**: [Phase 2 · Precision, Parameters & macOS Experience](https://github.com/Wade11s/native-player/milestone/3) — 9 sub-issues
- **Milestone #4**: [Phase 3 · Advanced Layouts, Polish & Release](https://github.com/Wade11s/native-player/milestone/4) — 8 sub-issues

Issue dependency references (`Depends on #N`) in GitHub issues form a directed acyclic graph in topological order (every dependency has a lower issue number than the issue depending on it). Parallel work can proceed across independent branches once an issue's dependencies are merged.

### 13.2 Sub-issue index

| Code | Issue | Milestone | Title | Builds on |
|---|---|---|---|---|
| P0.1 | [#2](https://github.com/Wade11s/native-player/issues/2) | P0 | Scaffold macOS mixed-mode NSH project, design foundations, and verification loop | — |
| P0.2 | [#3](https://github.com/Wade11s/native-player/issues/3) | P0 | Implement libmpv dynamic loader and safe Rust FFI wrapper in player-core | — |
| P0.3 | [#4](https://github.com/Wade11s/native-player/issues/4) | P0 | Bridge mpv software frames to gpuView (wgpu) with multi-instance pacing | #2, #3 |
| P0.4 | [#5](https://github.com/Wade11s/native-player/issues/5) | P0 | Verify overlay compositing, native context menus, and desktop input gestures over gpuView | #4 |
| P0.5 | [#6](https://github.com/Wade11s/native-player/issues/6) | P0 | Implement native macOS open/save panels and run VideoToolbox rendering research | #2, #3, #4 |
| P1.1 | [#7](https://github.com/Wade11s/native-player/issues/7) | P1 | Build multi-instance mpv session engine, state ownership, and reactive store bridge | #3, #4 |
| P1.2 | [#8](https://github.com/Wade11s/native-player/issues/8) | P1 | Implement .gpls v1 and legacy #GRIDPLAYER codecs with upstream compatibility | #2 |
| P1.3 | [#9](https://github.com/Wade11s/native-player/issues/9) | P1 | Local media sources, folder scanning, per-cell playlist navigation, and file intake | #7, #6 |
| P1.4 | [#10](https://github.com/Wade11s/native-player/issues/10) | P1 | Implement grid layout engine (Auto/Fixed/Weights) and tile drag-and-drop | #7, #5 |
| P1.5 | [#11](https://github.com/Wade11s/native-player/issues/11) | P1 | Port picture geometry (aspect, crop, anchor, shift, zoom, transforms) with golden-sample parity | #4, #8 |
| P1.6 | [#12](https://github.com/Wade11s/native-player/issues/12) | P1 | Adaptive per-cell overlay, loading/error states, and mouse/trackpad controls | #5, #7, #9, #11 |
| P1.7 | [#13](https://github.com/Wade11s/native-player/issues/13) | P1 | Unified action registry, macOS application/context menus, keymaps, and active cell | #10, #12 |
| P1.8 | [#14](https://github.com/Wade11s/native-player/issues/14) | P1 | macOS window management, display sleep prevention, cursor auto-hide, and hidden-cell pacing | #7, #9 |
| P1.9 | [#15](https://github.com/Wade11s/native-player/issues/15) | P1 | Settings persistence, playlist overrides, recent lists, and unsaved-session flow | #8, #13 |
| P2.1 | [#16](https://github.com/Wade11s/native-player/issues/16) | P2 | Exact seeking, frame stepping, A-B loops, and TimeAhead mark scheduling | #7, #15 |
| P2.2 | [#17](https://github.com/Wade11s/native-player/issues/17) | P2 | Parameters panel: Audio & Subtitles (tracks, external files, delay, EQ, styling) | #7, #13 |
| P2.3 | [#18](https://github.com/Wade11s/native-player/issues/18) | P2 | Parameters panel: View & Playback (geometry, color, deinterlace, end actions) | #11, #17 |
| P2.4 | [#19](https://github.com/Wade11s/native-player/issues/19) | P2 | Multi-video synchronization modes and per-cell sync offset | #16, #8 |
| P2.5 | [#20](https://github.com/Wade11s/native-player/issues/20) | P2 | Bookmarks, chapters, and seek-bar marks | #16, #17, #13 |
| P2.6 | [#21](https://github.com/Wade11s/native-player/issues/21) | P2 | Video snapshots to file and clipboard with Finder reveal | #7, #13 |
| P2.7 | [#22](https://github.com/Wade11s/native-player/issues/22) | P2 | macOS Now Playing info and media key integration | #7, #13, #14 |
| P2.8 | [#23](https://github.com/Wade11s/native-player/issues/23) | P2 | Hardware-decoding render path and multi-stream performance hardening | #6, #16 |
| P2.9 | [#24](https://github.com/Wade11s/native-player/issues/24) | P2 | Legacy GridPlayer settings importer (macOS plist and ini) | #15 |
| P3.1 | [#25](https://github.com/Wade11s/native-player/issues/25) | P3 | Free Tiles and Mosaic layouts with geometry parity tests | #10, #18 |
| P3.2 | [#26](https://github.com/Wade11s/native-player/issues/26) | P3 | Grid templates and grid structure editing (merge/split cells) | #10, #25 |
| P3.3 | [#27](https://github.com/Wade11s/native-player/issues/27) | P3 | Keyboard shortcut and mouse gesture customization UI | #13 |
| P3.4 | [#28](https://github.com/Wade11s/native-player/issues/28) | P3 | Full i18n support and translation import from upstream Qt catalogs | #13 |
| P3.5 | [#29](https://github.com/Wade11s/native-player/issues/29) | P3 | Bookmark library manager, local list import/export, and safe file-to-Trash action | #20, #9 |
| P3.6 | [#30](https://github.com/Wade11s/native-player/issues/30) | P3 | Diagnostics: Checkup view, file logging, and support bundle export | #15, #23 |
| P3.7 | [#31](https://github.com/Wade11s/native-player/issues/31) | P3 | Release packaging: MPVKit bundling, codesign, notarization, and DMG | #23, #15 |
| P3.8 | [#32](https://github.com/Wade11s/native-player/issues/32) | P3 | Update mechanism and GitHub Release CI workflow | #31 |

### 13.3 Phase exit gates

A phase is **done** only when all its sub-issues are closed AND the phase exit gate below is verified on real hardware using the owner-approved verification stack (`nsh test` headless, `nsh test --target macos --headless` real off-screen AppKit host with real Rust crate and libmpv, `e2e` in background mode second, and CLI `codesign`/`spctl` checks for packaging — never `agent-desktop` and never foreground windows occupying the screen). Execution mode is **`autopilot-full`** (owner-confirmed): the orchestrator verifies and records each phase's exit-gate report on GitHub and **immediately continues to the next phase without pausing for user confirmation**, stopping only after all 31 sub-issues are complete (external-credential-only verification items in P3.7/P3.8 are documented honestly without blocking progress — see `AGENTS.md` §3.4).

- **Phase 0 Exit Gate (Spike)**:
  - 4–9 local video files decode and render concurrently through `gpuView` for ≥3 minutes without UI hangs, deadlocks, or audio/video desync; closing/opening cells repeatedly (20×) causes no leaks or crashes.
  - Native overlays, context menus, and dialogs compose above moving video with working input; double-click vs single-click disambiguation, wheel without outer scroll, trackpad pinch, side/middle mouse buttons, and Finder drops verified (P0.4 report).
  - Native `NSOpenPanel`/`NSSavePanel` wrappers return exact local paths without blocking UI; VideoToolbox/GL research ADR `docs/decisions/0001-macos-video-pipeline.md` written with measurements and clear MVP/Phase 2.8 path choice.
  - `nsh check`, `nsh build`, `nsh test`, and `cargo test` pass.

- **Phase 1 Exit Gate (MVP)**:
  - All 5 local intake paths work (Open Files panel, Open Folder panel, Finder drag-and-drop of files/folders, `openFiles` association, CLI arguments) feeding one Rust `intake_paths` pipeline.
  - Grid modes Phase 1 subset + Single Mode + drag-and-drop rearrangement work without restarting playing sessions; picture geometry parity suite (≥500 cases) passes; four-tier overlay adapts with 16 px hysteresis without flicker and passes interaction tests.
  - `.gpls` v1 round-trip and legacy `#GRIDPLAYER` read verified against Pydantic-generated fixtures and reverse-checked with upstream `Playlist.parse()`; `video_defaults` precedence, relative paths, legacy migrations, and non-local entry handling all tested.
  - Native menus/context menus/keymaps single-dispatch and respect `notEditing`; window bounds persist, display sleep assertions verified via `pmset -g assertions`, hidden cells drain frames via `skip_rendering` and resume < 50–100 ms, unsaved-changes prompts work on window close and Quit.
  - HMR during playing videos does not stop or restart playback.

- **Phase 2 Exit Gate (Precision & Experience)**:
  - Frame stepping on burned-in frame-counter clip lands exact frame counts; A-B loops measured within one frame via loop decision ADR and `TimeAhead` tests; fast seek never jumps to 0 at EOF.
  - All four Parameters tabs functional with copy/paste and per-cell/all scope; external audio and subtitles auto-discover and respect encoding/delay/style settings without subtitle mirroring on zoom/flip/rotate.
  - Multi-video sync modes (`percent`, `timecode`, `disabled`) and `pause_sync`/`rate_sync`/`view_sync` operate with zero feedback loops (`cargo test` and real scenarios); `sync_offset_ms` sign and reset rules match upstream.
  - Bookmarks/chapters/marks render and jump with exact seeks (duplicate labels safe); snapshots pass color/orientation tests and land on file + clipboard with Finder reveal; Now Playing widget and media keys work and don't stack duplicate handlers.
  - Hardware decode path (`P2.8`) measured against software baseline with recorded release-build benchmark report (`docs/benchmarks/p2.8-hardware-decoding.md`) and automatic fallback verified; legacy GridPlayer settings import verified on PyQt6-generated plists/inis including macOS shortcut modifier mapping.

- **Phase 3 Exit Gate (Release)**:
  - All 6 `GridMode` values render natively (Free Tiles parity ≥100 sequences passes; no fallback notices remain).
  - Shortcut and mouse gesture editors record, resolve conflicts, persist, and update menus live; i18n switches runtime strings and menus across locales without interrupting playback and attributes upstream translators.
  - Bookmark library manager, local `.m3u` import/export, per-cell playlist view, and macOS Trash-based Move to Trash (never hard-unlink) verified.
  - Checkup, rotating logs, panic capture, and support bundle zip export verified (playlist paths excluded by default).
  - Self-contained MPVKit `.app` passes `otool -L` audit, runs with Homebrew mpv removed, and Developer ID build passes `codesign --verify --deep --strict`, Apple notarization, stapling, and `spctl` Gatekeeper acceptance on quarantined `.dmg` install.
  - GitHub Actions release workflow builds/tests on tags and publishes signed/notarized DMG, `SHA256SUMS.txt`, and stable update manifest (prereleases excluded from stable update channel); chosen update flow documented in `docs/decisions/0003-update-strategy.md`.

---

## 14. Appendix A — Deferred Future Work and Extension Seams

This appendix records deferred work from earlier design discussions so that when priorities change, no rediscovery is needed and no rework of the local core is required.

### 14.1 Streaming URLs and online playlists (largest future addition)

- **Why deferred**: `yt-dlp` and `streamlink` are Python libraries with no equivalent Rust replacement ecosystem (~1,700+ extractors and site-specific streamlink plugins). Upstream also relies on an external JS engine (Deno/Node/QuickJS) for `yt_dlp_ejs` signature solving (`utils/js_runtime.py`), hot-swappable yt-dlp updates (`utils/ytdlp_runtime.py`, `ytdlp_update.py`), browser cookie decryption across OS keyrings (`utils/cookies.py`, `browser_cookies.py`), and a non-trivial local HTTP rewriting proxy (`utils/stream_proxy/`: m3u8/mpd rewrite, header/cookie injection, live DASH→HLS in `dash_live.py`, `http_hls` wrapping in `mp4.py`).
- **Seam already preserved**:
  - `MediaSource { uri, options }` (§5.6) feeds `loadfile` with optional per-file mpv options (`http-header-fields`, etc.) — libmpv already plays URLs.
  - `TimeAhead` (§7.5) and generic marks (§9.4) are not stream-specific.
- **Recommended future architecture**:
  - Isolate a Python **resolver sidecar** (upstream `url_resolve` + `stream_proxy` + cookies modules with `PyQt6` signal calls stripped to plain callbacks — **no PyQt6 GUI import**), bundled as standalone binary or embedded Python distribution, communicating over stdio JSON-RPC with Rust `ResolverClient`.
  - Later migration off Python is optional: rewrite `stream_proxy` in Rust (`axum`/`hyper` + `reqwest`) and call external `yt-dlp` / `streamlink` CLIs from Rust `std::process::Command` (prefer Rust `Command` over TSX `process.spawn` for long-lived processes — TSX `process.spawn` has a 32-children-per-VM quota and `process.run` 30 s default timeout).
  - Add explicit `capabilities` for `network` hosts if any capability restriction is introduced at that time (currently omitted = unrestricted for standalone app).

### 14.2 SponsorBlock

- Applies only to YouTube video IDs (`utils/sponsorblock.py` queries SponsorBlock API by hash of YouTube ID via `yt-dlp` settings).
- When streaming returns: HTTP API calls can be made directly from Rust (`reqwest`), segment data stored per cell and skipped via exact seek + `TimeAhead` timers (§7.5) — skip categories/colors in `params/sponsorblock.py`, reuse seek-bar marks in §9.4.

### 14.3 libVLC engine and multi-process crash isolation

- Keep optional second engine behind a clean internal `PlayerBackend` trait in Rust (if one is introduced for tests — `MpvBackend` test fake from #7 already establishes a seam; generalize only if actually needed).
- If decoder crashes threaten kiosk video-wall uptime, spawn native Rust **worker helper processes** (not Python `multiprocessing`): share frames via shared memory (`shm`/memfd equivalent on macOS) or pass window surfaces per platform, with kill-on-close process groups and bounded restart (upstream `multiprocess/` uses Job Objects on Windows, parent-death signals on Linux, safe shared memory; on macOS use `posix_spawn` + kqueue/proc lifecycle monitoring).

### 14.4 Windows and Linux ports

- Port `platform` services behind Rust trait modules (file dialogs via `rfd`/native dialogs or platform panels; keep-awake `SetThreadExecutionState` / logind inhibit; Now Playing / media keys via WinRT SMTC and `zbus` MPRIS).
- Rendering on Windows must avoid child-HWND airspace problems (NSH Windows draws Direct2D UI into window; `NativeComponent` `window()` child HWNDs sit **above** everything NSH draws and would hide overlays — prefer `gpuView` with D3D12/D3D11 shared textures on Windows per `docs/dev/gpu-views.md`, or `draw`-based components for CPU frames). Linux `gpuView` currently reads back into `GdkMemoryTexture` per `gpu-views.md` — benchmark carefully at 4K.
- Revisit cross-platform packaging formats (NSIS/portable on Windows; AppImage/Flatpak/deb on Linux with XDG portals).

### 14.5 Other deferred items

- **HDR passthrough**: requires non-8-bit `gpuView` targets or native HDR Metal layer presentation; upstream track of `gpuView` formats and HDR support needed first.
- **Mac App Store (MAS) build**: App Sandbox entitlement + `com.apple.security.files.user-selected.read-only` + `files.bookmarks.app-scope` security-scoped bookmarks persisted for `.gpls` paths; App Sandbox also restricts spawning external helpers and dlopen paths.
- **Plugin system**: upstream architecture review discusses plugin registries as long-term direction; NativePlayer's action/command registry and layout modules provide a cleaner internal foundation, but no public plugin ABI in v1.
- **Gamepad support** (`docs/plans/GAMEPAD.md` in upstream is an unbuilt plan there too): excluded.

---

## 15. Appendix B — Upstream Source and Test Reference Map

Quick lookup for implementers (all paths relative to upstream repo root `vzhd1701/gridplayer` at pinned baseline commit):

| Domain | Upstream implementation files | Upstream tests / scenarios |
|---|---|---|
| App init / CLI / QSettings | `gridplayer/main/init_app.py`, `init_app_env.py`, `init_cli.py`, `init_log.py`, `self_check.py`, `run.py`, `gridplayer/settings.py`, `gridplayer/version.py` | `tests/test_settings*.py` (check exact names in `tests/`), `tests/real_app/scenarios/settings.py` |
| Player window & managers | `gridplayer/player/player.py`, `player/manager.py`, `player/managers/*.py` (32 managers: `grid.py`, `active_block.py`, `add_videos.py`, `drag_n_drop.py`, `layout_drag.py`, `single_mode.py`, `playlist.py`, `bookmarks.py`, `snapshots.py`, `delete_file.py`, `media_session.py`, `tray.py`, `screensaver.py`, `mouse_hide.py` etc.) | `tests/test_active_block_held.py`, `tests/test_window_title.py`, scenario `navigation.py`, `duplicate.py` |
| Actions, menus, keys, gestures | `gridplayer/params/actions.py` (~3,989 lines), `params/menu.py`, `params/gestures.py`, `models/keymap_overrides.py`, `utils/keymap.py`, `utils/own_keys.py`, `widgets/keymap_tree_view.py` | `tests/test_keymap_gestures.py`, `tests/test_menu_*.py` (e.g. `test_menu_subtitle_track.py`), `tests/test_translation_timing.py` |
| MPV engine | `gridplayer/mpv_player/player.py` (~2,773 lines), `renderer.py`, `libmpv.py`, `abilities.py`, `conf.py`, `deinterlace.py`, `subtitles.py`, `audio_effects.py`, `quality.py`, `picture.py`, `gl_context.py`, `mpv.py` (vendored) | `tests/real_app/scenarios/mpv_basics.py`, `mpv_transport.py`, `mpv_seeking.py`, `mpv_frame_steps.py`, `mpv_hidden_cells.py`, `mpv_deinterlace.py`, `mpv_subtitles.py`, `mpv_view.py`, `mpv_low_video_memory.py` |
| Overlay & cell UI | `gridplayer/widgets/video_block.py` (~3,324 lines), `video_block_*.py` (`video_block_sync.py`, `video_block_time_ahead.py`, `video_block_subtitles.py`, etc.), `video_overlay.py`, `video_overlay_elements.py`, `video_overlay_spinner.py`, `video_status.py`, `models/overlay_rules.py`, `overlay_parts.py`, `overlay_marks.py` | `tests/test_overlay_bars.py`, `test_overlay_parts.py`, `test_overlay_child.py`, `docs/findings/OVERLAY.md`, scenario `video_view.py` |
| Geometry & grid layouts | `gridplayer/utils/aspect_calc.py`, `cell_map.py`, `layout/` (incl. `free_tiles.py`), `grid_templates.py`, `models/grid_state.py`, `models/grid_templates.py`, `models/tile_snaps.py`, `utils/layout/` | `tests/test_crop_ratio.py`, `test_grid_layout.py`, `test_grid_lines.py`, `test_tile_drag_of.py`, `test_grid_templates.py`, `test_view_fill_limit.py`, scenarios `aspect_ratio.py`, `pixel_shape.py`, `free_tiles_*.py`, `mosaic.py`, `grid_fit_sizes.py` |
| `.gpls` & local lists | `gridplayer/models/playlist.py`, `video.py`, `video_uri.py`, `media_list.py`, `playlist_settings.py`, `params/settings_bindings.py`, `utils/list_files.py`, `list_navigator.py`, `next_file.py`, `folder_navigator.py`, `list_order.py`, `utils/bookmarks.py`, `chapters.py` | `tests/test_playlist_save_all.py`, `test_playlist_bookmarks.py`, `test_list_files.py`, `tests/` `test_*list*` files, `models/media_list.py` fixtures |
| Sync & loop timing | `gridplayer/widgets/video_block_time_ahead.py`, `video_block_sync.py`, `utils/step_sizes.py`, `dialogs/sync_offset.py` | `tests/real_app/scenarios/sync_offset.py`, `seek_sync_scrub.py`, `short_loops.py`, `video_parameters_synced.py` |
| Audio & subtitles | `gridplayer/models/audio_effects.py`, `audio_selection.py`, `subtitle_selection.py`, `subtitle_style.py`, `utils/external_audio.py`, `external_subtitles.py`, `track_language.py`, `dialogs/video_parameters_audio.py`, `video_parameters_subtitles.py`, `audio_delay.py`, `subtitle_delay.py`, `subtitle_encoding.py`, `mpv_player/audio_effects.py`, `subtitles.py` | `tests/test_audio_device_selection.py`, `test_subtitle_selection.py`, `test_subtitle_style.py`, scenarios `audio_effects.py`, `tracks.py`, `dubs.py`, `subtitle_style.py`, `external_audio_jump.py`, `volume_past_full.py` |
| Picture & params | `gridplayer/models/video_picture.py`, `utils/picture_effects.py`, `dialogs/video_parameters_view.py`, `video_parameters_playback.py`, `video_parameters_time.py`, `video_parameters_copy.py`, `video_parameters_each.py`, `dialogs/crop.py`, `mpv_player/deinterlace.py`, `quality.py` | `tests/test_crop_ratio.py`, scenarios `picture.py`, `video_parameters_*.py` |
| Snapshots, trash, files | `gridplayer/utils/screenshots.py`, `utils/pictures.py`, `utils/trash.py`, `player/managers/snapshots.py`, `delete_file.py` | `tests/` tests matching snapshot/screenshot/delete/trash names |
| Integration docs & findings | `docs/findings/MPV.md`, `MPV_PERFORMANCE.md`, `MPV_DIRECT_CRASHES.md`, `VLC.md`, `VLC_WAITS.md`, `OVERLAY.md`, `KNOWN_ISSUES.md`, `docs/reviews/ARCHITECTURE_REVIEW.md`, `docs/TRANSLATIONS.md` | `tests/real_app/` harness (`composed.py`, `driver.py`, `media.py`, `run.py`, `scenarios/`) |

---

*End of NativePlayer SPEC. Changes to scope or architecture after Phase 0 should be proposed as edits to this file linked from the relevant issue and the Tracking Issue (#1).*
