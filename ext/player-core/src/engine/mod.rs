//! The playback engine: one libmpv session per cell, owned by Rust module
//! scope (P1.1, issue #7).
//!
//! Why it lives here rather than in TSX: a TSX component instance (and any
//! `#[class]` it owns) is torn down on a hot reload, and an `mpv_handle` must
//! survive that (SPEC §5.3). The engine is a `OnceLock<Engine>` in
//! [`engine::engine_handle`], and TSX only ever reads two `Signal` accessors
//! and calls commands.
//!
//! Layering, from the bottom up:
//!
//! - [`model`] — `MediaSource`, playback state, end actions, the volume
//!   multiplier ↔ percent conversion, integer-millisecond units.
//! - [`backend`] — the [`backend::MpvBackend`] seam and its recording fake, so
//!   command ordering, the closing guard, stale-generation discards and the
//!   200 ms throttle are proven by `cargo test` with no libmpv.
//! - [`session`] — one cell's state machine: the single command lock with
//!   `is_closing` checked inside it, the generation counter, position
//!   publishing, and the end-of-file actions that only affect this cell.
//! - [`real`] — the real adapter: one `mpv_wait_event` thread per handle, the
//!   SPEC §7.3 teardown order, `mpv_terminate_destroy` on a background thread.
//! - [`queue`] — the one cross-thread crossing: a coalescing token queue whose
//!   waker the engine thread awaits (signals are not `Send`, so an mpv thread
//!   may never write one).
//! - [`engine`] — the map of sessions, the roster/progress snapshots, and the
//!   non-blocking quit path.
//! - [`bridge`] — `PlayerEngine`, the `#[module]` TSX imports: commands plus
//!   `roster()` / `progress()` accessors and the `pump()` task that keeps them
//!   current.

pub mod backend;
pub mod bridge;
pub mod engine;
pub mod model;
pub mod queue;
pub mod real;
pub mod session;

pub use backend::{
    BackendCall, BackendEvent, BackendEventKind, EndFileEvent, EndFileReason, EventSink,
    FakeMpvBackend, MpvBackend,
};
pub use bridge::{
    EngineRosterView, PlayerEngine, SessionProgressView, SessionSummary,
};
pub use engine::{engine_handle, BackendFactory, Engine, EngineRoster, SessionProgress, Updates};
pub use model::{
    clamp_rate, volume_multiplier_to_percent, volume_percent_to_multiplier, BackendError,
    MediaSource, PlaybackState, SessionError, SessionSnapshot, SessionStatus, TrackKind,
    VideoEndAction, DEFAULT_END_ACTION, DEFAULT_MUTED, DEFAULT_RATE, DEFAULT_VOLUME_MAX_PERCENT,
    DEFAULT_VOLUME_PERCENT, MAX_RATE, MAX_VOLUME_PERCENT, MIN_RATE, VOLUME_MAXIMUMS,
};
pub use queue::{EventQueue, EventWait};
pub use real::{pre_init_options, RealMpvBackend};
pub use session::{DirtyNotifier, PlayerSession, POSITION_REPORT_INTERVAL};
