//! Now Playing and media keys (P2.7, issue #22): the app as the system's media
//! player, so Control Center, the keyboard's media keys and headset buttons
//! control the playing cell.
//!
//! The port of upstream GridPlayer at commit
//! `0d395209d6a59a98c64019ab0fbe92d147602f83`:
//!
//! - [`model`] — the six media key strings, `PlaybackStatus`, `MediaState`, the
//!   player context, the profiles and the pure helpers (titles, stems, scrub
//!   conversion);
//! - [`ports`] — the one [`ports::MediaSessionHost`] every system and player
//!   call goes through, so the call order is testable and the real macOS
//!   adapter is never constructed by a test;
//! - [`core`] — upstream's `NowPlayingSession` and `MediaSessionManager`, whose
//!   event-for-event trace is replayed against the golden oracle
//!   (`tests/fixtures/media_session/now_playing_oracle.json`);
//! - [`bridge`] — the `MediaSession` module TSX imports, with an in-memory host
//!   by default and the real one only through the explicit production
//!   constructor;
//! - `macos` — the MediaPlayer.framework adapter (`MPNowPlayingInfoCenter` +
//!   `MPRemoteCommandCenter`), compiled on macOS only.
//!
//! **Why this module is a sibling of `platform/`** and not inside
//! `platform/macos/`: nothing here is needed by another platform module, the
//! pure half must build and test on any host, and keeping it out of
//! `platform/mod.rs` keeps that file's ownership untouched (ADR 0018).
//!
//! **Safety rule this module is built around**: creating the real adapter
//! mutates the user's Now Playing center — it takes their media keys from
//! Spotify/Music/Safari and shows a fake song in their Control Center. So every
//! automated test uses [`testing::RecordingHost`] or the bridge's in-memory
//! host, and the real adapter is reachable only from
//! [`bridge::MediaSession::create_native`], which only the shell calls (ADR
//! 0018; the native Control Center checks are cloud-deferred).

pub mod bridge;
pub mod core;
pub mod model;
pub mod ports;
pub mod testing;

#[cfg(target_os = "macos")]
mod macos;

pub use bridge::{CreateConfig, MEDIA_SESSION_FILE, MediaSession};
pub use core::{
    CoreSnapshot, MediaSessionCore, NowPlayingSession, build_now_playing_info, progress_cell,
    scrub_available, scrub_target,
};
pub use model::{
    CellMediaInfo, ContextData, HANDLED, KEY_NEXT, KEY_PAUSE, KEY_PLAY,
    KEY_PLAY_PAUSE, KEY_PREVIOUS, KEY_STOP, MEDIA_KEYS, MEDIA_TYPE_VIDEO, MediaKeyActionMap,
    MediaKeyTargetPolicy, MediaSessionConfig, MediaSessionContext, MediaState, NowPlayingInfo,
    PlaybackStatus, REFRESH_MS, group_thousands, python_path_name, python_path_stem,
    scrub_position_ms, video_shown_alone,
};
pub use ports::{IncomingRemoteEvent, MediaEffect, MediaSessionHost, RemoteCommand, SystemState};
