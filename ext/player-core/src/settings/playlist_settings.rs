//! The three-tier precedence (upstream `playlist_settings.py`): the global
//! [`AppSettings`] under this playlist's overrides under a video's own explicit
//! parameters.
//!
//! ```text
//! video's own stored parameter  >  playlist override  >  global setting
//! ```
//!
//! A `.gpls` stores only what it is sure about:
//!
//! - `settings` holds the playlist-scoped values the user changed
//!   ([`overrides_from_playlist`] — `PLAYLIST_ATTRS` + `VIDEO_DEFAULT_ATTRS` +
//!   the grid attributes the file actually stored);
//! - a video's own JSON holds that video's explicit parameters.
//!
//! Opening a playlist installs the file's `settings` into a
//! [`PlaylistSettingsSession`]; a video added afterwards is built from
//! `video_defaults` (tier 2), while a video the file stores with `rate: 1.0`
//! keeps 1.0 (tier 1) — the issue's acceptance case.
//!
//! # `suppress_capture`
//!
//! Upstream's context manager saves `prev` and restores it, so a nested block
//! never un-suppresses its outer one. [`PlaylistSettingsSession`] keeps the same
//! contract as a **depth counter**: `begin_suppress` increments,
//! `end_suppress` decrements, and `set` is a no-op while the depth is positive.
//! Balanced begin/end pairs therefore leave `is_suppressed() == false` exactly
//! when upstream's boolean is `False`, including the nested sequences the oracle
//! fixture records. No TSX caller suppresses capture yet: the eventual P2
//! parameter-panel wrapper will pair exactly one begin and one end in a
//! `try/finally`, so an exception cannot leave capture suppressed. Today the
//! depth counter is exercised by this module's tests and the oracle fixture.
//!
//! # `set_from_now_on`
//!
//! "Don't ask again": the value always goes to the global settings, and the
//! playlist's own override is updated **only when it already had one**. While
//! capture is suppressed neither happens for this session — the global write is
//! the caller's own step, done before this session sees it (see
//! `src/features/settings/playlistSession.ts`).

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use super::schema::{SAVE_ALL_KEY, default_value};
use crate::playlist::defaults::GRID_SETTING_KEYS;
use crate::playlist::model::{GridState, PLAYLIST_ATTRS, Playlist, VIDEO_DEFAULT_ATTRS};

/// The playlist-scoped settings of the open playlist, with capture suppression.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlaylistSettingsSession {
    overrides: BTreeMap<String, Value>,
    suppress_depth: u32,
}

impl PlaylistSettingsSession {
    /// A session whose playlist overrides nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// A session over a `.gpls` `settings` object (an open playlist).
    pub fn with_overrides(overrides: BTreeMap<String, Value>) -> Self {
        Self {
            overrides,
            suppress_depth: 0,
        }
    }

    /// The playlist's own values, as the file would store them.
    pub fn as_dict(&self) -> BTreeMap<String, Value> {
        self.overrides.clone()
    }

    /// Whether this playlist sets `key` itself.
    pub fn is_overridden(&self, key: &str) -> bool {
        self.overrides.contains_key(key)
    }

    /// Whether capture is suppressed (a nested block is open).
    pub fn is_suppressed(&self) -> bool {
        self.suppress_depth > 0
    }

    /// The suppression depth (0 when capture is on).
    pub fn suppress_depth(&self) -> u32 {
        self.suppress_depth
    }

    /// Start a suppressed block. Pairs with [`Self::end_suppress`]; nesting adds
    /// up, so an inner block never ends its outer one.
    pub fn begin_suppress(&mut self) {
        self.suppress_depth = self.suppress_depth.saturating_add(1);
    }

    /// End a suppressed block (an unmatched end is a no-op, never a panic or an
    /// underflow).
    pub fn end_suppress(&mut self) {
        self.suppress_depth = self.suppress_depth.saturating_sub(1);
    }

    /// The value in effect for `key`: the playlist's own, else the global one.
    pub fn get(&self, key: &str, globals: &BTreeMap<String, Value>) -> Value {
        self.overrides
            .get(key)
            .cloned()
            .or_else(|| globals.get(key).cloned())
            .or_else(|| default_value(key))
            .unwrap_or(Value::Null)
    }

    /// Record the playlist's own value. A no-op while capture is suppressed
    /// (loading a file's defaults must not capture them as if the user chose
    /// them).
    pub fn set(&mut self, key: &str, value: Value) {
        if self.is_suppressed() {
            return;
        }

        self.overrides.insert(key.to_owned(), value);
    }

    /// "Don't ask again": the global value changes; this playlist's own value
    /// changes only if it had one.
    ///
    /// [`Self::set`] answers a refused write, so a suppressed session records
    /// nothing even here — matching upstream, where `Settings().set` is the
    /// caller's step and the override write goes through `set`.
    pub fn set_from_now_on(&mut self, key: &str, value: Value) -> Result<(), String> {
        super::schema::validate(key, &value)?;

        if self.is_overridden(key) {
            self.set(key, value);
        }

        Ok(())
    }

    /// Drop the playlist's own value, so the global one applies again.
    pub fn reset(&mut self, key: &str) {
        self.overrides.remove(key);
    }

    /// Replace every override (opening a playlist).
    pub fn replace(&mut self, overrides: BTreeMap<String, Value>) {
        self.overrides = overrides;
    }

    /// Drop every override (closing a playlist).
    pub fn clear(&mut self) {
        self.overrides.clear();
    }

    /// Whether the playlist keeps every setting (`playlist/save_all_settings`).
    pub fn is_keeping_all(&self, globals: &BTreeMap<String, Value>) -> bool {
        self.get(SAVE_ALL_KEY, globals)
            .as_bool()
            .unwrap_or(false)
    }

    /// What the file keeps: its own values, or every playlist-scoped value while
    /// it keeps all of them.
    pub fn kept(&self, globals: &BTreeMap<String, Value>) -> BTreeMap<String, Value> {
        if !self.is_keeping_all(globals) {
            return self.overrides.clone();
        }

        let mut kept = BTreeMap::new();
        for (key, _) in PLAYLIST_ATTRS.iter().chain(VIDEO_DEFAULT_ATTRS.iter()) {
            kept.insert((*key).to_owned(), self.get(key, globals));
        }
        kept
    }

    /// `keep_all`: every value the playlist has of its own as it is now, the
    /// grid's as the grid is — **existing overrides win** over the live grid.
    pub fn keep_all(
        &mut self,
        globals: &BTreeMap<String, Value>,
        live_grid: &BTreeMap<String, Value>,
    ) {
        let mut overrides = self.kept(globals);

        for (key, value) in live_grid {
            if !value.is_null() {
                overrides.insert(key.clone(), value.clone());
            }
        }

        overrides.extend(self.overrides.clone());
        self.overrides = overrides;
    }

    /// The `settings` object a save writes (`playlist_kwargs`): playlist keys
    /// flat, video defaults nested under `video_defaults`, **present only when
    /// non-empty**.
    pub fn playlist_kwargs(&self, globals: &BTreeMap<String, Value>) -> Value {
        playlist_kwargs_from_overrides(&self.kept(globals))
    }

    /// The grid's live attributes with the playlist's own values where it has
    /// them and the global settings elsewhere.
    pub fn applied_grid_state(
        &self,
        live: &GridState,
        globals: &BTreeMap<String, Value>,
    ) -> GridState {
        let mut applied = live.clone();
        let live_values = grid_values_from_state(live);

        for (index, key) in GRID_SETTING_KEYS.iter().enumerate() {
            let value = if self.is_overridden(key) {
                live_values
                    .get(*key)
                    .cloned()
                    .unwrap_or(Value::Null)
            } else {
                globals
                    .get(*key)
                    .cloned()
                    .or_else(|| default_value(key))
                    .unwrap_or(Value::Null)
            };
            set_grid_attribute(&mut applied, index, &value);
        }

        applied
    }
}

/// `overrides_from_playlist`: every setting the file actually stores —
/// `PLAYLIST_ATTRS`, `VIDEO_DEFAULT_ATTRS` and the grid attributes
/// `grid_state` holds (`grid_overrides_from_state`).
///
/// Implemented by [`Playlist::playlist_overrides`], the codec's own version of
/// the same three steps, so there is one reader of the file's settings.
pub fn overrides_from_playlist(playlist: &Playlist) -> BTreeMap<String, Value> {
    playlist.playlist_overrides()
}

/// `playlist_kwargs_from_overrides`: the `.gpls` `settings` object.
///
/// `video_defaults` is written only when at least one video default is set
/// (upstream: "Plain dict … keeps this module importable without
/// models.playlist").
pub fn playlist_kwargs_from_overrides(overrides: &BTreeMap<String, Value>) -> Value {
    let mut kwargs = Map::new();
    let mut video_defaults = Map::new();

    for (key, attr) in PLAYLIST_ATTRS {
        if let Some(value) = overrides.get(*key) {
            kwargs.insert((*attr).to_owned(), value.clone());
        }
    }

    for (key, attr) in VIDEO_DEFAULT_ATTRS {
        if let Some(value) = overrides.get(*key) {
            video_defaults.insert((*attr).to_owned(), value.clone());
        }
    }

    if !video_defaults.is_empty() {
        kwargs.insert("video_defaults".to_owned(), Value::Object(video_defaults));
    }

    Value::Object(kwargs)
}

/// `grid_values_from_state`: all twelve grid setting attributes, with `null` for
/// an attribute the file did not store.
///
/// Upstream's live `GridState` always has all twelve; ours keeps `None` for
/// "not stored", so `null` here *is* "the file left it to the global default".
pub fn grid_values_from_state(state: &GridState) -> BTreeMap<String, Value> {
    let mut values = BTreeMap::new();

    for (index, key) in GRID_SETTING_KEYS.iter().enumerate() {
        values.insert((*key).to_owned(), grid_attribute(state, index));
    }

    values
}

/// `grid_overrides_from_state`: only the grid attributes the file **actually
/// stored** become overrides, so an old playlist never pins a setting that did
/// not exist when it was written.
pub fn grid_overrides_from_state(state: &GridState) -> BTreeMap<String, Value> {
    grid_values_from_state(state)
        .into_iter()
        .filter(|(_, value)| !value.is_null())
        .collect()
}

/// `grid_defaults`: all twelve grid attributes from the global settings.
pub fn grid_defaults(globals: &BTreeMap<String, Value>) -> BTreeMap<String, Value> {
    let mut values = BTreeMap::new();

    for key in GRID_SETTING_KEYS {
        let value = globals
            .get(*key)
            .cloned()
            .or_else(|| default_value(key))
            .unwrap_or(Value::Null);
        values.insert((*key).to_owned(), value);
    }

    values
}

/// `grid_state_for_dump`: the `grid_state` a save writes.
///
/// Only the attributes the session overrides are explicit — or all twelve while
/// the playlist keeps everything — so a setting the user never touched stays
/// inherited when the file is opened again. `cells`, `video_order`, `sizes`, the
/// weights, `strip_share`, `tiles`, the page and the locked tiles are always
/// written: they are the grid itself, not settings.
pub fn grid_state_for_dump(
    live: &GridState,
    session: &PlaylistSettingsSession,
    is_keeping_all: bool,
) -> GridState {
    let mut dumped = live.clone();

    for (index, key) in GRID_SETTING_KEYS.iter().enumerate() {
        let is_explicit = is_keeping_all || session.is_overridden(key);

        if !is_explicit {
            set_grid_attribute(&mut dumped, index, &Value::Null);
        }
    }

    dumped
}

/// One grid setting attribute by its `GRID_STATE_ATTR` position.
fn grid_attribute(state: &GridState, index: usize) -> Value {
    let value = match index {
        0 => state.mode.map(|mode| Value::from(mode.as_str())),
        1 => state.size.map(Value::from),
        2 => state.is_fit.map(Value::from),
        3 => state.is_match_shapes.map(Value::from),
        4 => state.crop.map(Value::from),
        5 => state.is_reordered.map(Value::from),
        6 => state.is_linked.map(Value::from),
        7 => state.rows.map(Value::from),
        8 => state.cols.map(Value::from),
        9 => state.preallocate.map(Value::from),
        10 => state.tile_resize.map(|resize| Value::from(resize.as_str())),
        11 => state.tile_crop.map(Value::from),
        _ => None,
    };

    value.unwrap_or(Value::Null)
}

/// Set one grid setting attribute by its `GRID_STATE_ATTR` position (`null`
/// clears it, so a dump leaves it to the defaults).
pub fn set_grid_attribute(state: &mut GridState, index: usize, value: &Value) {
    // Values reach here from a validated settings file and from the codec's own
    // model, so a wrong type is a bug in this crate, not user input: the
    // defaults are the safe answer rather than a panic.
    let boolean = value.as_bool();
    let integer = value.as_i64();

    match index {
        0 => {
            state.mode = value
                .as_str()
                .and_then(crate::playlist::enums::GridMode::parse);
        }
        1 => state.size = integer,
        2 => state.is_fit = boolean,
        3 => state.is_match_shapes = boolean,
        4 => state.crop = integer,
        5 => state.is_reordered = boolean,
        6 => state.is_linked = boolean,
        7 => state.rows = integer,
        8 => state.cols = integer,
        9 => state.preallocate = boolean,
        10 => {
            state.tile_resize = value
                .as_str()
                .and_then(crate::playlist::enums::TileResize::parse);
        }
        11 => state.tile_crop = integer,
        _ => {}
    }
}

/// The three-tier resolution the issue's acceptance case names:
/// a video's own explicit parameter, else the playlist's override, else the
/// global setting, else `null`.
pub fn effective_value(
    key: &str,
    video_explicit: Option<&Value>,
    overrides: &BTreeMap<String, Value>,
    globals: &BTreeMap<String, Value>,
) -> Value {
    video_explicit
        .cloned()
        .or_else(|| overrides.get(key).cloned())
        .or_else(|| globals.get(key).cloned())
        .or_else(|| default_value(key))
        .unwrap_or(Value::Null)
}

/// The tier a resolution came from, for diagnostics and tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    /// The video's own stored parameter.
    Video,
    /// The open playlist's override.
    Playlist,
    /// The global setting.
    Global,
}

/// Which tier answers `key` (the defaults table counts as the global tier).
pub fn effective_tier(
    key: &str,
    video_explicit: Option<&Value>,
    overrides: &BTreeMap<String, Value>,
) -> Tier {
    if video_explicit.is_some() {
        Tier::Video
    } else if overrides.contains_key(key) {
        Tier::Playlist
    } else {
        Tier::Global
    }
}

/// The `.gpls` `settings` object and `grid_state` a save writes, from a session
/// and the live grid — the one place both come from, so a save cannot write a
/// `settings` key and a `grid_state` key that disagree.
pub fn document_settings_for_save(
    session: &PlaylistSettingsSession,
    globals: &BTreeMap<String, Value>,
    live_grid: &GridState,
) -> (Value, GridState) {
    let kwargs = session.playlist_kwargs(globals);
    let grid = grid_state_for_dump(live_grid, session, session.is_keeping_all(globals));
    (kwargs, grid)
}

/// A JSON patch for `AppSettings::set_many` from the session's own overrides.
///
/// The open flow installs a file's overrides through the session's `replace`,
/// and the oracle exercises this patch; a future P2 parameter-panel loader is
/// what will hand the file's values to the globals when "keep all" is on.
pub fn overrides_patch(overrides: &BTreeMap<String, Value>) -> Value {
    json!(overrides)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn globals() -> BTreeMap<String, Value> {
        let mut globals = BTreeMap::new();
        for (key, _) in PLAYLIST_ATTRS.iter().chain(VIDEO_DEFAULT_ATTRS.iter()) {
            globals.insert((*key).to_owned(), default_value(key).unwrap_or(Value::Null));
        }
        for key in GRID_SETTING_KEYS {
            globals.insert((*key).to_owned(), default_value(key).unwrap_or(Value::Null));
        }
        globals
    }

    #[test]
    fn get_falls_back_from_the_playlist_to_the_global_setting() {
        let globals = globals();
        let mut session = PlaylistSettingsSession::new();

        assert_eq!(
            session.get("video_defaults/rate", &globals),
            json!(1.0),
            "nothing overridden: the global default",
        );

        session.set("video_defaults/rate", json!(1.5));
        assert_eq!(session.get("video_defaults/rate", &globals), json!(1.5));
    }

    #[test]
    fn set_is_a_no_op_while_capture_is_suppressed() {
        let mut session = PlaylistSettingsSession::new();
        session.set("playlist/save_position", json!(true));

        session.begin_suppress();
        session.set("playlist/save_position", json!(false));
        session.set("playlist/save_window", json!(true));
        assert!(session.is_suppressed());
        session.end_suppress();

        assert!(!session.is_suppressed());
        assert_eq!(
            session.as_dict(),
            BTreeMap::from([("playlist/save_position".to_owned(), json!(true))]),
        );
    }

    #[test]
    fn a_nested_suppressed_block_never_ends_its_outer_one() {
        let mut session = PlaylistSettingsSession::new();
        session.begin_suppress();
        session.begin_suppress();
        assert_eq!(session.suppress_depth(), 2);
        session.end_suppress();
        assert!(session.is_suppressed(), "the outer block is still open");
        session.set("playlist/save_position", json!(true));
        assert!(session.as_dict().is_empty(), "capture still suppressed");
        session.end_suppress();
        assert!(!session.is_suppressed());
        session.set("playlist/save_position", json!(true));
        assert!(session.is_overridden("playlist/save_position"));
    }

    #[test]
    fn an_unmatched_end_is_a_no_op() {
        let mut session = PlaylistSettingsSession::new();
        session.end_suppress();
        assert!(!session.is_suppressed());
        assert_eq!(session.suppress_depth(), 0);
    }

    #[test]
    fn set_from_now_on_touches_the_playlist_only_if_it_had_a_value() {
        let mut session = PlaylistSettingsSession::new();

        session
            .set_from_now_on("playlist/overlay_timeout", json!(10))
            .unwrap();
        assert!(
            !session.is_overridden("playlist/overlay_timeout"),
            "the playlist had no value of its own",
        );

        session.set("video_defaults/rate", json!(1.5));
        session
            .set_from_now_on("video_defaults/rate", json!(2.0))
            .unwrap();
        assert_eq!(session.get("video_defaults/rate", &globals()), json!(2.0));

        assert!(
            session
                .set_from_now_on("video_defaults/rate", json!("fast"))
                .is_err(),
            "a refused value never reaches the playlist",
        );
    }

    #[test]
    fn kept_is_the_overrides_unless_the_playlist_keeps_all() {
        let globals = globals();
        let mut session = PlaylistSettingsSession::new();
        session.set("playlist/save_window", json!(false));
        assert_eq!(session.kept(&globals).len(), 1);

        session.set(SAVE_ALL_KEY, json!(true));
        let kept = session.kept(&globals);
        assert_eq!(kept.len(), PLAYLIST_ATTRS.len() + VIDEO_DEFAULT_ATTRS.len());
        assert_eq!(kept[SAVE_ALL_KEY], json!(true));
        assert_eq!(kept["video_defaults/rate"], json!(1.0));
    }

    #[test]
    fn keep_all_lets_existing_overrides_win_over_the_live_grid() {
        let globals = globals();
        let mut session = PlaylistSettingsSession::new();
        session.replace(BTreeMap::from([
            (SAVE_ALL_KEY.to_owned(), json!(true)),
            ("playlist/grid_mode".to_owned(), json!("fixed")),
        ]));

        let live = BTreeMap::from([
            ("playlist/grid_mode".to_owned(), json!("auto_rows")),
            ("playlist/grid_rows".to_owned(), json!(4)),
        ]);
        session.keep_all(&globals, &live);

        assert_eq!(
            session.as_dict()["playlist/grid_mode"],
            json!("fixed"),
            "the playlist's own value wins over the live one",
        );
        assert_eq!(session.as_dict()["playlist/grid_rows"], json!(4));
        assert_eq!(
            session.as_dict().len(),
            PLAYLIST_ATTRS.len() + VIDEO_DEFAULT_ATTRS.len() + 2,
            "every kept value plus the two grid attributes (the mode it overrode and the live row count)",
        );
    }

    #[test]
    fn the_kwargs_nest_video_defaults_only_when_there_are_some() {
        let empty = playlist_kwargs_from_overrides(&BTreeMap::new());
        assert_eq!(empty, json!({}));

        let overrides = BTreeMap::from([
            ("video_defaults/rate".to_owned(), json!(1.5)),
            ("playlist/save_position".to_owned(), json!(true)),
        ]);
        assert_eq!(
            playlist_kwargs_from_overrides(&overrides),
            json!({"save_position": true, "video_defaults": {"rate": 1.5}}),
        );
    }

    #[test]
    fn the_three_tiers_resolve_video_then_playlist_then_global() {
        let globals = BTreeMap::from([("video_defaults/rate".to_owned(), json!(1.0))]);
        let overrides = BTreeMap::from([("video_defaults/rate".to_owned(), json!(1.5))]);

        assert_eq!(
            effective_value("video_defaults/rate", None, &overrides, &globals),
            json!(1.5),
        );
        assert_eq!(
            effective_value("video_defaults/rate", Some(&json!(1.0)), &overrides, &globals),
            json!(1.0),
            "the video's own value wins",
        );
        assert_eq!(
            effective_value("video_defaults/rate", None, &BTreeMap::new(), &globals),
            json!(1.0),
        );
        assert_eq!(
            effective_tier("video_defaults/rate", Some(&json!(1.0)), &overrides),
            Tier::Video,
        );
        assert_eq!(
            effective_tier("video_defaults/rate", None, &overrides),
            Tier::Playlist,
        );
        assert_eq!(
            effective_tier("video_defaults/rate", None, &BTreeMap::new()),
            Tier::Global,
        );
    }

    #[test]
    fn the_grid_helpers_read_and_write_the_same_twelve_attributes() {
        let mut state = GridState::default();
        state.mode = Some(crate::playlist::enums::GridMode::Fixed);
        state.rows = Some(2);
        state.cols = Some(7);
        state.is_fit = Some(true);

        let values = grid_values_from_state(&state);
        assert_eq!(values.len(), 12);
        assert_eq!(values["playlist/grid_mode"], json!("fixed"));
        assert_eq!(values["playlist/grid_cols"], json!(7));
        assert_eq!(values["playlist/grid_size"], Value::Null);

        let overrides = grid_overrides_from_state(&state);
        assert_eq!(
            overrides.keys().collect::<Vec<_>>(),
            [
                "playlist/grid_cols",
                "playlist/grid_fit",
                "playlist/grid_mode",
                "playlist/grid_rows",
            ],
        );

        let mut applied = GridState::default();
        set_grid_attribute(&mut applied, 7, &json!(5));
        assert_eq!(applied.rows, Some(5));
        set_grid_attribute(&mut applied, 7, &Value::Null);
        assert_eq!(applied.rows, None);
    }
}
