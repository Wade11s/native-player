//! The unified action registry's pure Rust half (P1.7, issue #13).
//!
//! Issue #13 replaces upstream GridPlayer's flat string-based command bus
//! (`gridplayer/player/manager.py`, `[ALL]` signal per command) with one
//! typed pipeline:
//!
//! ```text
//! Menu onSelect / keymap.bind / cell button
//!   → dispatchAction(actionId, { contextCellId })      (src/runtime/actions.ts)
//!       ├── isEnabled(state, target)                    the disabled guard
//!       ├── resolve target: active | all | contextCell | none
//!       └── typed engine command or an injected UI intent
//! ```
//!
//! This module is the part of that pipeline which is pure and belongs to
//! Rust: the upstream predicate trees, the active-cell reducer, the
//! mouse/keyboard sequence classification and the seek/rate/volume steps.
//! The manifest, menus, keymaps and the injected `ActionContext` live in
//! TSX (`src/runtime/actions.ts`, `actionMenus.ts`, `actionKeymap.ts`).
//!
//! # Modules
//!
//! - [`logic`] — upstream's `AND`/`OR`/`NOT` predicate trees over a typed
//!   flag/parameter context, with no `eval` and no panic on unknown input.
//! - [`predicates`] — an oracle entry's `show_if`/`enable_if`/`toggle`/
//!   `check_if` answered by [`logic`].
//! - [`active_cell`] — the active cell's press/load/close reducer
//!   (upstream `player/managers/active_block.py` semantics).
//! - [`keys`] — which upstream `keys` entries are mouse sequences or media
//!   keys (`utils/keymap.py`), and which are keyboard chords.
//! - [`steps`] — the seek-step, playback-rate and volume numbers
//!   (`settings.py`, `step_sizes.py`, `video_block.py`,
//!   `video_block_audio.py`).
//! - [`bridge`] — the `ActionCommands` nshm
//!   (`registry.module::<ActionCommands>()`), which also embeds the golden
//!   oracle for the TSX parity test.
//!
//! # Why the oracle is a fixture
//!
//! The 606-action JSON is generated once from upstream's real Python
//! (`tests/fixtures/actions/upstream_actions.json`, provenance in its
//! README) and committed unchanged. `tests/actions_oracle.rs` asserts its
//! shape and evaluates representative trees; `ActionCommands.keymapOracle()`
//! hands the keyboard-only subset to the TSX shortcut-parity test. No Python
//! runs at test time and no shortcut is retyped by hand.

pub mod active_cell;
pub mod bridge;
pub mod keys;
pub mod logic;
pub mod predicates;
pub mod steps;

pub use active_cell::{ActiveCellEvent, ActiveCellState, reduce as reduce_active_cell};
pub use bridge::ActionCommands;
pub use keys::{is_keyboard_sequence, is_media_key, is_mouse_sequence, keyboard_sequences};
pub use logic::{LogicContext, eval as eval_logic};
pub use predicates::ActionPredicates;
pub use steps::{
    MAX_RATE, MIN_RATE, SeekStep, VOLUME_MAXIMUMS, VOLUME_STEP_PERCENT, next_rate,
    next_volume_percent, seek_step_label, seek_step_ms,
};
