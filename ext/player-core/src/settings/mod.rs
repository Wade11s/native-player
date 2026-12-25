//! Settings (P1.9, issue #15): the persisted app settings, the three-tier
//! default precedence, the recent lists and the `.gpls` document session.
//!
//! ```text
//! settings.json (data dir)              src/settings/{schema,store}.rs
//!   ├── player/…, misc/…, screenshots/…   ── the app's own settings
//!   ├── playlist/…, video_defaults/…      ── upstream's keys, same strings as a
//!   │                                        .gpls `settings` object
//!   ├── player/keymap                     ── keymap overrides (P1.7 reads them)
//!   └── recent_list_videos/_playlists     ── recent lists ({path, opened_at})
//!
//! open .gpls  → overrides = PLAYLIST_ATTRS + VIDEO_DEFAULT_ATTRS + grid_state
//!               (playlist_settings.rs, upstream _PlaylistSettings semantics)
//! new video   → rate = video's own > playlist video_defaults > global settings
//! ```
//!
//! - [`schema`] — the key registry: type, range or enum, upstream default, and
//!   the sparse [`schema::AppSettings`] reader with its typed accessors.
//! - [`store`] — [`store::Store`]: one data directory, atomic
//!   `settings.json.tmp` → `rename` writes, corrupt-file backup with a warning,
//!   and the rollback rule (a failed write changes neither disk nor memory).
//! - [`playlist_settings`] — the upstream `_PlaylistSettings` semantics:
//!   `get`/`set`/`set_from_now_on`/`reset`/`replace`/`clear`, the re-entrant
//!   `suppress` depth, `is_keeping_all`/`kept`/`keep_all`, `playlist_kwargs`
//!   and the grid attribute mappings.
//! - [`recent`] — recent videos and playlists: batch order, deduplication by
//!   path, the 20-entry cap; existence is the caller's injected answer.
//! - [`document`] — opening a `.gpls` into the shell's pieces and saving a
//!   session back with the target folder's own relative paths.
//! - [`bridge`] — the `SettingsStore` and `PlaylistSettings` nshm modules TSX
//!   imports from `player-core`.
//!
//! Everything that touches the filesystem takes an explicit directory: tests
//! open their own temporary store, so no automated run reads or writes the
//! user's real `~/Library` settings.

pub mod bridge;
pub mod document;
pub mod playlist_settings;
pub mod recent;
pub mod schema;
pub mod store;

pub use bridge::{PlaylistSettings, SettingsStore};
pub use document::{open_playlist, save_playlist};
pub use playlist_settings::{
    PlaylistSettingsSession, Tier, effective_tier, effective_value, grid_defaults,
    grid_overrides_from_state, grid_state_for_dump, grid_values_from_state,
    overrides_from_playlist, playlist_kwargs_from_overrides,
};
pub use recent::{RecentEntry, RecentKind, RecentList};
pub use schema::{AppSettings, RECENT_LIMIT, SAVE_ALL_KEY, language_setting, language_tag};
pub use store::{LoadReport, Store, SETTINGS_FILE};
