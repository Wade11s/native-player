//! The Parameters inspector's View & Playback half (P2.3, issue #18).
//!
//! Everything here is a pure port of upstream GridPlayer's picture
//! adjustments/effects, deinterlacing, view shaping, playback rules and the
//! dialog helpers, plus the additive bridge the TSX tabs call. No libmpv is
//! loaded by this module's own tests: the commands all route through
//! `PlayerSession`'s existing lock and typed methods.
//!
//! Layering:
//!
//! - [`picture`] — `VideoPicture`'s computed values and `mpv_player/picture.py`
//!   (`properties`, the lavfi chain, the shader), verbatim.
//! - [`deinterlace`] — `mpv_player/deinterlace.py`, verbatim.
//! - [`view`] — the turn/flip helpers and the tab's value rules.
//! - [`crop`] — the Crop Ratio dialog's margins (reusing #11's geometry).
//! - [`playback`] — rate/loop/timecode/zoom/seek-step helpers, verbatim.
//! - [`copy_groups`] — Paste's groups and the fields they carry.
//! - [`state`] — one cell's value, with `.gpls` field names.
//! - [`session`] — the applier over `PlayerSession`'s typed methods.
//! - [`bridge`] — `ViewPlaybackParams`, the `#[module]` TSX imports.

pub mod bridge;
pub mod copy_groups;
pub mod crop;
pub mod deinterlace;
pub mod picture;
pub mod playback;
pub mod session;
pub mod state;
pub mod view;

pub use bridge::{ViewCommand, ViewPlaybackParams};
pub use copy_groups::{GROUPS as COPY_GROUPS, copy_payload, default_groups, fields_for};
pub use deinterlace::{
    DeinterlaceOptions, deinterlace_options, makes_field_pictures, unavailable_modes,
};
pub use picture::{lavfi_filter, plain_number, properties, unavailable_fields};
pub use playback::{
    ASPECT_RATIO_PRESETS, CROP_RATIO_PRESETS, GoTo, MAX_RATE, MAX_SCALE, MIN_RATE, MIN_SCALE,
    RATE_PRESETS, clamp_rate, go_to_of, loop_time_txt, parse_time_txt, seek_step_ms,
    seek_step_txt, zoom_stepped,
};
pub use state::{PlaybackState, SettingsState, ViewPlaybackState, ViewState};
pub use view::{
    ANCHOR_GRID, FLIP_ACROSS, FLIP_UP_DOWN, VIEW_MODES, flipped, parts_of, transform_of, turned,
};
