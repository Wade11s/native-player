//! The Parameters inspector's Audio & Subtitles half (P2.2, issue #17).
//!
//! Everything here is a pure port of upstream GridPlayer's audio effects,
//! subtitle styling, track selection and sidecar discovery, plus the additive
//! bridge the TSX panel calls. No libmpv is loaded by this module's own tests;
//! the commands all route through `PlayerSession`'s existing lock.
//!
//! Layering:
//!
//! - [`model`] — the per-cell value, read from and written into the `.gpls`
//!   `Video` fields, with upstream's ranges and Pydantic-compatible
//!   validation.
//! - [`filters`] — the `af` graph and the equalizer's `af-command`s, copied
//!   string for string from `mpv_player/audio_effects.py` /
//!   `mpv_player/player.py`.
//! - [`subtitles`] — `sub_*` options, the scale/position formulas, the
//!   codepage `+` rule and the encoding list.
//! - [`tracks`] — `track-list` parsing, labels, and the selection resolver
//!   with upstream's fallbacks.
//! - [`external`] — sidecar discovery and the language matching.
//! - [`session_params`] — the command planner (coalesced `af`, delay units)
//!   and the applier that uses `PlayerSession`'s typed methods.
//! - [`bridge`] — `AudioSubParams`, the `#[module]` TSX imports.

pub mod bridge;
pub mod external;
pub mod filters;
pub mod model;
pub mod session_params;
pub mod subtitles;
pub mod tracks;

pub use bridge::AudioSubParams;
pub use model::{
    AUDIO_DELAY_STEP_MS, AvParams, Capabilities, MAX_AUDIO_DELAY_MS, MAX_SUBTITLE_DELAY_MS,
    MIN_AUDIO_DELAY_MS, MIN_SUBTITLE_DELAY_MS, SUBTITLE_DELAY_STEP_MS, SubtitleStyle,
    ValidationError,
};
pub use session_params::{AvApplier, COALESCE_INTERVAL_MS, SessionCommand, apply_to_session};
pub use subtitles::{EncodingChoice, SubtitleLimits, SubtitleView};
pub use tracks::{SelectionPlan, TrackInfo, TrackList, TrackPick, TrackType};
