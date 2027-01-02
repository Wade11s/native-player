//! The app's Rust core, an nshm of its own (`nsh.json` `"dependencies"`):
//! what `App.tsx` imports from the `player-core` specifier. Its TypeScript
//! declarations are generated from these types into
//! `.nsh/types/player-core.d.ts`.
//!
//! The playback engine (libmpv sessions, playlist codec, settings store)
//! lands in the later phases. Every piece of state it will own stays in
//! Rust module scope, so TSX hot reload never interrupts playback.

use nsh_core::prelude::*;
use nsh_gpu::GpuRegistry;

/// The dynamically loaded libmpv layer (P0.2): dylib search, client and
/// render FFI bindings, RAII handles, and the diagnostics module
/// `MpvLibrary` the shell calls from TSX.
pub mod ffi;

/// The video `gpuView` bridge (P0.3): libmpv's software renderer into wgpu
/// textures, the `nativeplayer/video` renderer, and the `VideoGrid` module
/// the spike screen and the benchmark drive.
pub mod render;

/// The `.gpls` playlist codec (P1.2, issue #8).
pub mod playlist;

/// Local media intake and list navigation (P1.3, issue #9): folder scans,
/// the natural sort, per-cell lists, end-of-file reducers and the intake
/// planner.
pub mod library;

/// The playback engine (P1.1, issue #7): one libmpv session per cell, owned
/// by Rust module scope so TSX hot reload never interrupts playback.
pub mod engine;

/// The grid layout engine (P1.4, issue #10): upstream GridPlayer's layout
/// geometry and the state machine TSX draws, pure and oracle-tested.
pub mod layout;
/// Picture geometry (P1.5, issue #11): the pure port of upstream's
/// `aspect_calc.py`, for the renderer and the engine.
pub mod geometry;
/// The native file panels and the platform research helpers (P0.5, issue
/// #6): `Panel.pickVideos(...)` and friends answer absolute paths, never
/// file bytes (SPEC §10.4).
pub mod platform;
/// Window behaviors (P1.8, issue #14): upstream's window titles, the
/// display-sleep assertion, the cursor auto-hide policy and pausing while the
/// window is away, plus the visibility policy behind hidden cells.
pub mod windowing;

/// The cell overlay (P1.6, issue #12): upstream's overlay rules, the four
/// size-adaptive layouts, the marks and the line that stay with the controls
/// gone, the overlay's timing, the buffering detector, and the mouse and
/// trackpad bindings — pure Rust, proved by `cargo test`, behind the
/// `OverlayEngine` nshm.
pub mod overlay;

/// The action registry (P1.7, issue #13): upstream's predicate trees, the
/// active-cell reducer, the mouse/keyboard sequence classification and the
/// seek/rate/volume steps — pure Rust, behind the `ActionCommands` nshm.
pub mod actions;

/// Video snapshots (P2.6, issue #21): a cell's clean frame from
/// `screenshot-raw`, encoded to PNG/JPEG and saved atomically, plus the
/// pasteboard and Finder intents — behind the `Snapshot` nshm.
pub mod snapshot;

/// Settings (P1.9, issue #15): the persisted app settings with atomic writes
/// and corrupt-file recovery, the three-tier default precedence
/// (`_PlaylistSettings` semantics), the recent lists and the `.gpls` document
/// session — behind the `SettingsStore` and `PlaylistSettings` nshm modules.
pub mod settings;

/// The Parameters inspector's Audio & Subtitles half (P2.2, issue #17):
/// upstream's audio filter graphs and equalizer presets, the subtitle style
/// formulas, track selection with its fallbacks, external file discovery and
/// language matching — pure Rust behind the `AudioSubParams` nshm.
pub mod avparams;

/// Exact seeking, frame stepping and A-B loops (P2.1, issue #16): the
/// upstream `TimeAhead` mark scheduler, the seek-precision planner with its
/// forward key-frame guard, the frame-step burst queue and the loop bounds —
/// pure Rust behind the `LoopSeek` nshm (SPEC §7.5-§7.7).
pub mod looping;

/// The Parameters inspector's View & Playback half (P2.3, issue #18):
/// upstream's picture adjustments and effects, the deinterlace filter chains,
/// the turn/flip helpers, the playback timecodes and the zoom ladder — pure
/// Rust behind the `ViewPlaybackParams` nshm.
pub mod view_playback;

/// Multi-video synchronization (P2.4, issue #19): the offset/hold machine,
/// upstream's seek-sync rules across cells, the one `SyncCoordinator` with its
/// broadcast-token anti-feedback guard, and the `Sync` nshm module — pure Rust,
/// proved against the committed upstream oracle.
pub mod sync;

/// Bookmarks, chapters and seek-bar marks (P2.5, issue #20): upstream's
/// bookmark rules and playlist scoping, the global per-file `bookmarks.json`
/// library, mpv's `chapter-list`, and the `Bookmarks` nshm behind the
/// manager, the menus and the bar's ticks.
pub mod bookmarks;

/// The legacy GridPlayer settings import (P2.9, issue #24): Qt `QSettings`
/// INI and plist reading, upstream's legacy-key migrations, the validated
/// mapping onto this build's settings schema, the one-time first-launch offer
/// and the manual import's backup — pure Rust behind the `LegacyImport` nshm.
pub mod settings_import;

/// Now Playing and media keys (P2.7, issue #22): upstream's `MediaState` and
/// `NowPlayingSession`, the `MPNowPlayingInfoCenter` / `MPRemoteCommandCenter`
/// adapter, and the `MediaSession` nshm TSX drives — pure Rust core, every
/// system call behind a host seam the tests replace.
pub mod media_session;

/// Free Tiles, Mosaic and Fit Shapes (P3.1, issue #25): upstream's
/// `free_tiles.py`, `arrange.py` and the Mosaic arranger as pure Rust, the
/// `.gpls` `GridState` conversion both ways, and the `FreeTilesEngine` nshm.
pub mod freetiles;

/// Hardware decoding on the software renderer (P2.8, issue #23): the decoder /
/// deinterlace coupling from upstream, the `decode_mode` setting, the fallback
/// monitors, Reload All's state preservation and the `Decoding` nshm.
pub mod hwdec;

/// Update checks and the release channel (P3.8, issue #32): the SemVer and
/// `latest.json` rules, upstream GridPlayer's version/due helpers replayed by
/// the golden oracle, the pure automatic/manual transitions and the `Updates`
/// nshm. The network fetch and opening the release page are TSX ports, so the
/// module is pure and testable headless.
pub mod updates;

/// Grid templates and grid structure editing (P3.2, issue #26): upstream's six
/// built-in `GridTemplate` presets, the user's own templates in the global
/// `player/grid_templates` setting, and the merge/split/move/resize commands
/// over issue #10's `layout::grid::GridLayout` — pure Rust, proved against the
/// committed upstream oracle, behind the `GridTemplates` nshm.
pub mod grid_templates;

/// Local list files and safe file deletion (P3.5, issue #29): the `.m3u`
/// reader/writer, upstream's list order, bookmark backups, and Move to Trash
/// through macOS's own `NSFileManager` — never a permanent delete.
pub mod media_lists;

/// Diagnostics (P3.6, issue #30): the Checkup screen's checks, the rotating
/// file log and its panic hook, and the support bundle — the pure upstream
/// rules the Checkup oracle proves, plus the probes over isolated libmpv
/// handles, behind the `Diagnostics` nshm.
pub mod diagnostics;

/// What the nshm exports to TSX, imported from `player-core`.
#[native_module("player-core")]
fn native(registry: &mut Registry) {
    registry.module::<PlayerCore>();
    registry.module::<ffi::MpvLibrary>();
    registry.module::<render::VideoGrid>();
    // The renderer TSX's `gpuView("nativeplayer/video", …)` draws with; NSH
    // runs one instance per mount on the surface's render thread.
    registry.gpu_renderer(render::RENDERER_NAME, render::VideoGpuRenderer::new);
    // The `.gpls` codec (P1.2, issue #8): `PlaylistCodec.inspect(text)`.
    registry.module::<playlist::PlaylistCodec>();
    // The playback engine (P1.1, issue #7): `PlayerEngine` — session
    // commands plus the `roster()` / `progress()` accessors.
    registry.module::<engine::PlayerEngine>();
    // The grid layout engine (P1.4, issue #10): `GridEngine` — a layout
    // handle, snapshots as JSON, and the reducer actions TSX applies.
    registry.module::<layout::GridEngine>();
    // The native open/save panels (P0.5, issue #6): paths only, no bytes.
    registry.module::<platform::Panel>();
    // Local media (P1.3, issue #9): `Library.scanFolder(...)`,
    // `Library.intakePaths(...)`, `Library.applyEffects(...)`.
    registry.module::<library::Library>();
    // The cell overlay (P1.6, issue #12): `OverlayEngine.rulesFromSettings`,
    // `.layoutFor`, `.reduce`, `.overlayTrace`, `.wheelNotches`, `.mouseAction`.
    registry.module::<overlay::OverlayEngine>();
    // Native window behaviors (P1.8, issue #14): `Windowing.updateTitle(...)`,
    // `powerRefresh(...)`, the cursor policy and `sessionAway(...)`.
    registry.module::<windowing::Windowing>();
    // The action registry (P1.7, issue #13): `ActionCommands` — the pure
    // predicates, active cell, keystroke classification and step helpers.
    registry.module::<actions::ActionCommands>();
    // Settings (P1.9, issue #15): `SettingsStore` — one handle per data
    // directory, atomic `settings.json` writes, recent lists, keymap
    // overrides — and `PlaylistSettings` — opening/saving a `.gpls` with its
    // playlist overrides and the three-tier resolution.
    registry.module::<snapshot::Snapshot>();
    registry.module::<settings::SettingsStore>();
    registry.module::<settings::PlaylistSettings>();
    // The Parameters inspector's Audio & Subtitles tabs (P2.2, issue #17):
    // `AudioSubParams` — the parameters value, the coalesced command planner,
    // tracks/labels, sidecar discovery and the `execute` that routes through
    // `PlayerSession`'s lock.
    registry.module::<avparams::AudioSubParams>();
    // Loop, seek precision and frame stepping (P2.1, issue #16): `LoopSeek` —
    // one runtime per attached session, the loop bounds, precision-aware seeks
    // and the frame-step queue.
    registry.module::<looping::LoopSeek>();
    // The Parameters inspector's View & Playback tabs (P2.3, issue #18):
    // `ViewPlaybackParams` — the parameters value, the one `vf` chain, the
    // playback/loop calls, the crop ratio math and the copy groups.
    registry.module::<view_playback::ViewPlaybackParams>();
    // Multi-video synchronization (P2.4, issue #19): `Sync` — one coordinator
    // per handle, its cells, the viewer's actions as planned session commands,
    // and the offset helpers.
    registry.module::<sync::Sync>();
    // Bookmarks, chapters and the seek bar's marks (P2.5, issue #20):
    // `Bookmarks` — one handle per data directory, the playlist registry, the
    // confirmation query, and a session's chapters.
    registry.module::<bookmarks::Bookmarks>();
    // The legacy GridPlayer settings import (P2.9, issue #24):
    // `LegacyImport.discover(...)`, `.analyze(path)`, `.applyImport(...)`,
    // `.markOffered(...)`, `.offeredState(...)`, `.settingsExists(...)`.
    registry.module::<settings_import::bridge::LegacyImport>();
    // Now Playing and media keys (P2.7, issue #22): `MediaSession` — a handle
    // per session, the in-memory host for tests, and `createNative` for the
    // real macOS Now Playing center (`poll` drains the keys it forwards).
    registry.module::<media_session::MediaSession>();
    // Free Tiles, Mosaic and Fit Shapes (P3.1, issue #25): `FreeTilesEngine` —
    // the six modes' layouts, tile drags with their guides, the arrange loop
    // and the `.gpls` grid state.
    registry.module::<freetiles::bridge::FreeTilesEngine>();
    // Hardware decoding (P2.8, issue #23): `Decoding` — the `decode_mode`
    // policy, `hwdec-current` classification, the 4K copy-back budget, the
    // Reload All plan and the recovery order. Pure and stateless: the mode is
    // persisted through `SettingsStore`, whose schema owns the key.
    registry.module::<hwdec::Decoding>();
    // Update checks and the release channel (P3.8, issue #32): `Updates` —
    // the SemVer/tag rules, `latest.json` validation, the due gate, the
    // automatic and manual outcomes and the offer click model. Pure and
    // stateless: settings go through `SettingsStore`, the fetch and the
    // browser open are TSX ports.
    registry.module::<updates::Updates>();
    // Grid templates and structure editing (P3.2, issue #26): `GridTemplates`
    // — the six built-in presets, the user's own templates, and the
    // merge/split/move/resize commands, as JSON in and JSON out (one request
    // object each, no handle), so the shell and a headless test drive the same
    // code.
    registry.module::<grid_templates::bridge::GridTemplates>();
    // Local lists, list order, bookmark backups and Move to Trash (P3.5,
    // issue #29): `MediaLists.parse_m3u_local`, `.export_m3u`,
    // `.sort_list_items`, `.move_to_trash` and the bookmark backup pair.
    registry.module::<media_lists::MediaLists>();
    // Diagnostics (P3.6, issue #30): `Diagnostics` — the Checkup rows and
    // probes, the plain-text report, the rotating file log and the support
    // bundle. Every blocking probe runs on NSH's blocking pool; nothing here
    // is on the UI thread or touches playback.
    registry.module::<diagnostics::bridge::Diagnostics>();
}

/// The crate's version, as the shell shows it.
fn crate_version() -> String {
    env!("CARGO_PKG_VERSION").to_owned()
}

/// Whether the macOS platform hook crate is linked (always, on this
/// target). The phases that register native components, panels and dialogs
/// through `nsh-platform-macos` come later; this keeps the target-only
/// dependency exercised and its pin to `nsh-core` checked from P0.1.
#[cfg(target_os = "macos")]
pub fn macos_platform_linked() -> bool {
    // A link-time reference is enough; nothing of the platform runs yet.
    // (Never called: `quit_app` would terminate the host.)
    let _quit: fn() = nsh_platform_macos::quit_app;
    true
}

/// The player engine's public identity and metadata.
#[module]
pub struct PlayerCore;

// A module: `PlayerCore.version()`. The struct's doc comment is the
// module's in TS, each function's its own.
#[module]
impl PlayerCore {
    /// The `player-core` crate's version (the app's engine core).
    pub fn version() -> String {
        crate_version()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn version_is_a_non_empty_semver_string() {
        let version = super::crate_version();
        assert!(!version.is_empty(), "version must not be empty");
        crate::updates::version::parse_semver(&version)
            .unwrap_or_else(|error| panic!("version must be strict semver ({version}): {error}"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_platform_crate_is_linked() {
        assert!(super::macos_platform_linked());
    }
}
