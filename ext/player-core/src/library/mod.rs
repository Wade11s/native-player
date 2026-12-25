//! Local media intake and list navigation (P1.3, issue #9).
//!
//! What the shell needs to turn a file, a folder, a drop or an `openFiles`
//! event into cells playing in a grid, and to step each cell through its
//! list — ported from upstream GridPlayer's Python and pinned by the oracle
//! fixture under `tests/fixtures/library/`.
//!
//! Layers, from the bottom up:
//!
//! - [`extensions`] — which files are videos, sounds or pictures, from
//!   upstream's own extension sets (the folder-scan door), wider than the
//!   panels' curated list.
//! - [`natural`] — the natural sort (`natural_key`, `order_key`,
//!   `neighbour_place`) and Unicode case folding, reproducing Python's
//!   tuple comparison exactly.
//! - [`scan`] — the folder walk: hidden and clutter skipping, no folder
//!   symlinks followed, `dir_root`-bounded recursion, `folder_max_entries`
//!   truncation, unreadable folders passed over.
//! - [`list`] — a cell's items, where it is on them, the missing-file walk and
//!   the shuffle bag.
//! - [`navigation`] — the pure end-of-file and Next/Previous/random reducers,
//!   `list_end_action` at the boundary, `list_fail_action`, the stale-event
//!   guard, and the settings table carried across files.
//! - [`intake`] — the placement planner (`AddMode`, drop action, folder
//!   lists, `.strm` files, streaming-URL rejection).
//! - [`executor`] — the only place a [`navigation::ListEffect`] becomes a
//!   `PlayerEngine` call.
//! - [`bridge`] — the `Library` nshm TSX imports.
//!
//! Everything below `executor` is pure: `cargo test` covers it with no mpv,
//! no window and no disk (except the scanner's own temp-dir tests), which is
//! what makes the oracle parity meaningful.

pub mod bridge;
pub mod executor;
pub mod extensions;
pub mod intake;
pub mod list;
pub mod natural;
pub mod navigation;
pub mod scan;

pub use bridge::{Library, ScanSummary, ScannedFile};
pub use executor::{EffectOutcome, EngineGateway, SessionGateway, execute, execute_all};
pub use extensions::{
    MediaKind, SUPPORTED_AUDIO_EXT, SUPPORTED_IMAGE_EXT, SUPPORTED_STRM_EXT, SUPPORTED_VIDEO_EXT,
    media_kind,
};
pub use intake::{
    IntakeGroup, IntakeNotice, IntakeOptions, IntakePlan, PlanIntent, PlannedItem,
    STREAMING_UNSUPPORTED_CODE, STREAMING_UNSUPPORTED_MESSAGE, SkippedPath, plan_groups,
    plan_paths,
};
pub use list::{
    ListPlace, ListResolution, PlayItem, ShuffleBag, Step, items_of_list, items_of_scan,
    list_neighbour, list_place, resolve_list_target,
};
pub use natural::{KeyStep, MAX_MISSING_FILES, NaturalKey, casefold, neighbour_place, order_key};
pub use navigation::{
    CarriedItemSettings, CellListState, END_FILE_REASON_EOF, EndFileInput, EndFileOutcome,
    EndFileReason, ListEffect, SHORT_FILE_GUARD_MS, StepOutcome, carried_item_settings,
    fail_advance, load_items_in_cell, next_file, on_end_file, play_random_file, previous_file,
    scan_kinds, step,
};
pub use scan::{FolderScan, ScanRules, cell_kinds, scan_folder};
