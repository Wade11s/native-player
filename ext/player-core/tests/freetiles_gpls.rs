//! Free Tiles' `.gpls` `GridState` round trip (P3.1, issue #25).
//!
//! Issue #25's criterion: "`GridState` with `tiles`/`locked_homes`/`sizes`
//! round-trips `.gpls` with fixtures verified by upstream Python
//! `Playlist.parse()`".
//!
//! The two committed fixtures are that verification: each was parsed by
//! upstream GridPlayer's own Pydantic model from the pinned checkout (see
//! `scripts/parity/export_free_tiles_cases.py --validate-gpls`, whose log the
//! PR cites). Here the same documents go through **this build's** codec, with
//! no Python: what they hold must come back identical, `is_tiles_as_placed`
//! must never be written (upstream's `exclude=True`), and a second save must
//! be byte-identical.

use std::collections::BTreeMap;
use std::path::Path;

use player_core::freetiles::FreeLayoutSession;
use player_core::playlist::enums::{GridMode, TileResize};
use player_core::playlist::model::{GridState, GridTile, LockedHome};
use player_core::playlist::{parse_playlist_text, read_playlist, write_playlist, PlaylistDocument};
use serde_json::Value;

const FREE_MOSAIC: &str = include_str!("fixtures/freetiles/sample_free_mosaic.gpls.json");
const FIT_SHAPES: &str = include_str!("fixtures/freetiles/sample_fit_shapes.gpls.json");

fn parse(text: &str) -> PlaylistDocument {
    parse_playlist_text(text, None).expect("the fixture loads")
}

fn state_of(document: &PlaylistDocument) -> GridState {
    document.playlist.settings.grid_state.clone()
}

/// The grid state the mosaic fixture holds, as this build reads it.
fn mosaic_state() -> GridState {
    state_of(&parse(FREE_MOSAIC))
}

#[test]
fn the_committed_mosaic_fixture_holds_everything_it_should() {
    let state = mosaic_state();

    assert_eq!(state.mode, Some(GridMode::Mosaic));
    assert_eq!(state.tile_resize, Some(TileResize::Fit));
    assert_eq!(state.tile_crop, Some(20));
    assert_eq!(state.tiles.len(), 3);
    let ids: Vec<&str> = state.tiles.iter().map(|tile| tile.video_id.as_str()).collect();
    assert_eq!(ids, vec!["a", "b", "c"]);
    assert_eq!(state.tiles[0].box_shape, vec![0.05, 0.05, 0.45, 0.45]);
    assert_eq!(state.tiles[1].box_shape.len(), 4);
    assert_eq!(state.page_shape, Some(16.0 / 9.0));
    assert_eq!(state.page_height, Some(720.0));
    assert_eq!(state.locked_tiles, vec!["a".to_owned()]);
    assert_eq!(state.locked_homes.len(), 1);
    assert_eq!(state.locked_homes[0].video_id, "a");
    assert_eq!(state.locked_homes[0].page, vec![1280.0, 720.0]);
    assert_eq!(state.sizes.get("a"), Some(&1));
    assert_eq!(state.sizes.get("b"), Some(&-1));
    // Never written, true on load: upstream's `exclude=True` field.
    assert!(state.is_tiles_as_placed);
}

#[test]
fn the_committed_fit_shapes_fixture_holds_its_sizes() {
    let state = state_of(&parse(FIT_SHAPES));

    assert_eq!(state.mode, Some(GridMode::AutoShapes));
    assert_eq!(state.is_match_shapes, Some(true));
    assert_eq!(state.tile_resize, Some(TileResize::Keep));
    assert_eq!(state.sizes.get("a"), Some(&2));
    assert_eq!(state.sizes.get("c"), Some(&-1));
    assert!(state.tiles.is_empty());
    assert!(state.is_tiles_as_placed);
}

#[test]
fn is_tiles_as_placed_is_never_written_and_a_save_is_byte_stable() {
    for text in [FREE_MOSAIC, FIT_SHAPES] {
        let document = parse(text);
        let saved = document.dumps(None);
        assert!(
            !saved.contains("is_tiles_as_placed"),
            "upstream excludes the field; it must never be written"
        );

        let again = parse(&saved);
        assert_eq!(state_of(&again), state_of(&document), "the state survives");

        let saved_twice = again.dumps(None);
        assert_eq!(saved, saved_twice, "a second save is byte-identical");
    }
}

#[test]
fn a_saved_file_reads_back_through_the_codec_with_its_videos() {
    let work = tempfile::tempdir().expect("a temporary directory");
    let base = work.path();
    for name in ["clip-a.mp4", "clip-b.mp4", "clip-c.mp4"] {
        std::fs::write(base.join(name), b"not a video, only a file that is there").expect("a file");
    }
    let text = FREE_MOSAIC.replace("clip-a.mp4", base.join("clip-a.mp4").to_str().unwrap());
    let text = text.replace("clip-b.mp4", base.join("clip-b.mp4").to_str().unwrap());
    let text = text.replace("clip-c.mp4", base.join("clip-c.mp4").to_str().unwrap());

    let path = base.join("free-tiles.gpls");
    let document = parse_playlist_text(&text, Some(base)).expect("the fixture loads");
    write_playlist(&path, &document).expect("the playlist saves");

    let reloaded = read_playlist(&path).expect("the playlist reads back");
    assert_eq!(
        reloaded.playlist.videos.len(),
        3,
        "the videos are there, so none was dropped"
    );
    assert_eq!(state_of(&reloaded), state_of(&document));
    let raw = std::fs::read_to_string(&path).expect("the file is text");
    assert!(!raw.contains("is_tiles_as_placed"));
}

#[test]
fn locked_tiles_are_written_in_stacking_order() {
    // Upstream writes `locked_tiles` as `[i for i in self._free.tiles if i in
    // locked]` (`grid.py:458`): the tiles' z-order, not alphabetical.
    let mut session = FreeLayoutSession::new(GridMode::Free, 1280.0, 720.0);
    session.set_videos(&["zeta".to_owned(), "alpha".to_owned(), "mike".to_owned()]);
    session.set_locked("zeta", true);
    session.set_locked("alpha", true);

    let state = session.grid_state();
    assert_eq!(
        state.locked_tiles,
        vec!["zeta".to_owned(), "alpha".to_owned()],
        "stacking order, not sorted"
    );
    let mut sorted = state.locked_tiles.clone();
    sorted.sort();
    assert_ne!(sorted, state.locked_tiles, "the two orders really differ");
}

#[test]
fn a_session_writes_and_reads_a_grid_state_back() {
    let mut session = FreeLayoutSession::new(GridMode::Mosaic, 1280.0, 720.0);
    session.shapes.insert("a".to_owned(), 16.0 / 9.0);
    session.set_videos(&["a".to_owned(), "b".to_owned(), "c".to_owned()]);
    session.free.fill(1280.0, 720.0);
    session.set_locked("a", true);
    session.step_cell_size("b", -1);
    session.tile_crop = 25;
    session.is_reordered = true;

    let state = session.grid_state();
    assert_eq!(state.tiles.len(), 3);
    assert_eq!(state.locked_homes.len(), 1);
    assert_eq!(state.sizes.get("b"), Some(&-1));

    // Through the file and back into a fresh session.
    let json = serde_json::to_string(&state).expect("the state serializes");
    assert!(!json.contains("is_tiles_as_placed"));
    let reloaded: GridState = serde_json::from_str(&json).expect("the state reads back");
    let mut other = FreeLayoutSession::new(GridMode::Free, 1280.0, 720.0);
    other.load_grid_state(&reloaded);
    let again = other.grid_state();

    assert_eq!(again.tiles, state.tiles);
    assert_eq!(again.locked_tiles, state.locked_tiles);
    assert_eq!(again.locked_homes, state.locked_homes);
    assert_eq!(again.sizes, state.sizes);
    assert_eq!(again.page_shape, state.page_shape);
    assert_eq!(again.page_height, state.page_height);
    assert_eq!(again.mode, state.mode);
    assert_eq!(again.tile_resize, state.tile_resize);
    assert_eq!(again.tile_crop, state.tile_crop);
    assert_eq!(again.is_reordered, state.is_reordered);
}

#[test]
fn a_state_written_by_hand_keeps_only_the_fields_it_sets() {
    // `model_fields_set` semantics: an omitted attribute must stay omitted,
    // so the next load takes it from the global settings (SPEC §6.3).
    let state = GridState {
        mode: Some(GridMode::Free),
        tiles: vec![GridTile {
            video_id: "a".to_owned(),
            box_shape: vec![0.0, 0.0, 1.0, 1.0],
            extra: Default::default(),
        }],
        page_shape: Some(16.0 / 9.0),
        page_height: Some(720.0),
        locked_tiles: vec!["a".to_owned()],
        locked_homes: vec![LockedHome {
            video_id: "a".to_owned(),
            box_shape: vec![0.0, 0.0, 1.0, 1.0],
            page: vec![1280.0, 720.0],
            extra: Default::default(),
        }],
        sizes: BTreeMap::from([("a".to_owned(), 1)]),
        ..GridState::default()
    };
    let file = state.to_file_value().expect("a file value");
    let object = file.as_object().expect("an object");
    assert!(object.contains_key("tiles"));
    assert!(object.contains_key("locked_homes"));
    assert!(!object.contains_key("rows"), "unset fields stay unwritten");
    assert!(!object.contains_key("cols"));
    assert!(!object.contains_key("is_fit"));
    assert!(!object.contains_key("is_tiles_as_placed"));

    let text = serde_json::to_string(&file).unwrap();
    let back: GridState = serde_json::from_value(file).expect("reads back");
    assert_eq!(back.tiles, state.tiles);
    assert_eq!(back.sizes, state.sizes);
    assert!(back.is_tiles_as_placed);
    assert!(text.contains("\"locked_tiles\":[\"a\"]"));
}

#[test]
fn the_fixtures_are_small_enough_to_commit() {
    for (name, text) in [
        ("sample_free_mosaic.gpls.json", FREE_MOSAIC),
        ("sample_fit_shapes.gpls.json", FIT_SHAPES),
    ] {
        assert!(
            text.len() < 20_000,
            "{name} is {} bytes (SPEC §4.5 keeps fixtures under 20 KB)",
            text.len()
        );
        let value: Value = serde_json::from_str(text).expect("valid JSON");
        assert_eq!(value["format"], "gridplayer-playlist");
        assert_eq!(value["version"], 1);
    }
}

/// The fixtures live beside the oracle, and the codec reads them from disk as
/// well as from `include_str!`.
#[test]
fn the_fixture_files_are_there() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/freetiles");
    for name in ["sample_free_mosaic.gpls.json", "sample_fit_shapes.gpls.json"] {
        let path = fixtures.join(name);
        assert!(path.exists(), "{} is missing", path.display());
        let document = read_playlist(&path).expect("the fixture loads from disk");
        assert!(!document.playlist.settings.grid_state.is_tiles_as_placed.eq(&false));
    }
}
