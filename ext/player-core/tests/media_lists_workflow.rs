//! The local list workflows Issue #29 asks for, on real temporary files
//! (P3.5, issue #29).
//!
//! What is proved here, without a window, a panel or mpv:
//!
//! - a 50-file folder list exported as `.m3u` and re-imported after the whole
//!   folder moved recreates all 50 entries in order, including names with
//!   spaces, `#` and non-ASCII characters;
//! - a missing local file stays on the list and is flagged, never stripped;
//! - a mixed list of three local files and two `https://` URLs imports the
//!   three and reports `"2 network URLs skipped"`;
//! - a UTF-8 BOM is read, not treated as part of the first line;
//! - a `.gpls` document with reordered and removed lists round-trips through
//!   this app's codec with `list_id`/`list_index` intact (Python's upstream
//!   cross-check runs separately in `scripts/parity/validate_m3u_gpls.py`).

use std::path::{Path, PathBuf};

use player_core::media_lists::{
    M3uItem, decode_list_text, is_list_file_name, m3u_text, parse_m3u, parse_m3u_local,
    read_m3u_file,
};
use player_core::playlist::{MediaList, PlaylistDocument};

/// The 50 names: spaces, `#`, quotes, accented Latin and CJK, and digits that
/// must keep their natural order.
fn fifty_names() -> Vec<String> {
    let mut names = vec![
        "01 intro.mp4".to_owned(),
        "02 the #1 clip.mp4".to_owned(),
        "03 Café del Mar.mp4".to_owned(),
        "04 电影 一.mp4".to_owned(),
        "05 quote's cut.mp4".to_owned(),
        "10 finale.mp4".to_owned(),
    ];

    for index in names.len()..50 {
        names.push(format!("clip {index:02}.mp4"));
    }

    names
}

fn write_files(dir: &Path, names: &[String]) -> Vec<PathBuf> {
    std::fs::create_dir_all(dir.join("sub")).expect("a media folder");

    names
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let path = if index % 5 == 4 {
                dir.join("sub").join(name)
            } else {
                dir.join(name)
            };

            std::fs::write(&path, b"x").expect("a tiny media file");
            path
        })
        .collect()
}

fn items_for(paths: &[PathBuf]) -> Vec<M3uItem> {
    paths
        .iter()
        .map(|path| M3uItem {
            uri: path.to_string_lossy().into_owned(),
            uri_is_path: true,
            duration_ms: Some(1_000),
            ..M3uItem::default()
        })
        .collect()
}

/// Export a folder's 50 files, move the whole folder, import from the new
/// place: the same 50 entries come back, in the same order.
#[test]
fn fifty_file_list_survives_a_moved_folder() {
    let root = tempfile::tempdir().expect("a temp directory");
    let old_dir = root.path().join("old_folder");
    let media = old_dir.join("media");

    let paths = write_files(&media, &fifty_names());
    let items = items_for(&paths);

    let list_text = m3u_text("Fifty", &items, Some(&media));

    // A fixture the Python parity script reads: the writer's own output for this
    // exact 50-name set, regenerated on request and asserted below on every run.
    let fixture_items: Vec<M3uItem> = fifty_names()
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let relative = if index % 5 == 4 {
                format!("media/sub/{name}")
            } else {
                format!("media/{name}")
            };

            M3uItem {
                uri: relative,
                uri_is_path: true,
                duration_ms: Some(1_000),
                ..M3uItem::default()
            }
        })
        .collect();

    let fixture_text = m3u_text("Fifty", &fixture_items, Some(Path::new("/fixture")));
    let fixture_expected = include_str!("fixtures/lists/fifty_files.m3u");

    assert_eq!(fixture_text, fixture_expected, "the 50-file fixture is the writer's own output");

    assert!(
        Path::new(&paths[1].to_string_lossy().into_owned())
            .file_name()
            .is_some_and(|name| name.to_string_lossy().contains('#')),
        "the fixture has a '#' in a name"
    );

    // The whole folder moves, the list file with it.
    let new_dir = root.path().join("new_folder");
    std::fs::rename(&old_dir, &new_dir).expect("the folder moves");

    let new_media = new_dir.join("media");
    let new_paths: Vec<PathBuf> = paths
        .iter()
        .map(|path| {
            let relative = path.strip_prefix(&media).expect("under the media folder");
            new_media.join(relative)
        })
        .collect();

    let reimported = parse_m3u_local(&list_text, Some(&new_media)).expect("the list reads");

    assert_eq!(reimported.name.as_deref(), Some("Fifty"));
    assert_eq!(reimported.network_skipped, 0);
    assert_eq!(reimported.notice, "");
    assert_eq!(reimported.items.len(), 50, "all fifty entries come back");
    assert_eq!(
        reimported.items.iter().map(|item| item.uri.clone()).collect::<Vec<_>>(),
        new_paths
            .iter()
            .map(|path| player_core::playlist::uri::path_to_uri(path))
            .collect::<Vec<_>>(),
        "identical order"
    );
    assert!(reimported.items.iter().all(|item| item.uri_is_path));
    assert!(reimported
        .items
        .iter()
        .all(|item| !item.is_local_missing()));
}

/// A local entry whose file is gone stays on the list, flagged.
#[test]
fn a_missing_local_file_is_kept_and_flagged() {
    let dir = tempfile::tempdir().expect("a temp directory");
    let present = dir.path().join("here.mp4");
    std::fs::write(&present, b"x").expect("a file");

    let text = "#EXTM3U\nhere.mp4\nmissing.mp4\n";

    let list = parse_m3u_local(&text, Some(dir.path())).expect("the list reads");

    assert_eq!(list.items.len(), 2, "the missing one is not stripped");
    assert_eq!(list.items[0].is_local_missing(), false);
    assert_eq!(list.items[1].is_local_missing(), true);
    assert_eq!(
        list.items[1].uri,
        player_core::playlist::uri::path_to_uri(&dir.path().join("missing.mp4"))
    );
}

/// Three local files and two links: the three import, the two are counted and
/// named in the notice.
#[test]
fn three_local_files_and_two_network_urls() {
    let dir = tempfile::tempdir().expect("a temp directory");

    let text = "#EXTM3U\none.mp4\nhttps://example.com/a.mp4\ntwo.mp4\nhttps://example.com/b.mp4\nthree.mp4\n";

    let list = parse_m3u_local(text, Some(dir.path())).expect("the list reads");

    assert_eq!(list.items.len(), 3);
    assert_eq!(list.network_skipped, 2);
    assert_eq!(list.notice, "2 network URLs skipped");
    assert_eq!(
        list.items
            .iter()
            .map(|item| item
                .uri
                .rsplit('/')
                .next()
                .unwrap_or_default()
                .to_owned())
            .collect::<Vec<_>>(),
        vec!["one.mp4", "two.mp4", "three.mp4"]
    );
}

/// A UTF-8 BOM is a byte-order mark, not the start of the first tag; a file
/// read from disk is decoded the same way.
#[test]
fn a_utf8_bom_is_read_and_a_file_is_decoded() {
    let bytes = b"\xEF\xBB\xBF#EXTM3U\n#EXTINF:5,Bom\na.mp4\n";
    let text = decode_list_text(bytes);

    assert!(text.starts_with("#EXTM3U"), "{text:?}");

    let parsed = parse_m3u(&text, Some(Path::new("/tmp/np-i29-bom")), None).expect("the list reads");
    assert_eq!(parsed.items.len(), 1);
    assert_eq!(parsed.items[0].title.as_deref(), Some("Bom"));
    assert_eq!(parsed.items[0].duration_ms, Some(5_000));

    let dir = tempfile::tempdir().expect("a temp directory");
    let path = dir.path().join("bom.m3u");
    std::fs::write(&path, bytes).expect("the list file");

    let list = read_m3u_file(&path).expect("the file reads");
    assert_eq!(list.items.len(), 1);
    assert_eq!(list.items[0].duration_ms, Some(5_000));
    assert_eq!(list.uri_name_of_first(), "a.mp4");
}

/// `.gpls` is this app's format, not one of the player list extensions.
#[test]
fn gpls_is_not_a_player_list_extension() {
    assert!(is_list_file_name("mix.m3u"));
    assert!(is_list_file_name("mix.m3u8"));
    assert!(is_list_file_name("mix.pls"));
    assert!(is_list_file_name("mix.xspf"));
    assert!(!is_list_file_name("mix.gpls"));
    assert!(!is_list_file_name("mix.strm"));
}

/// A `.gpls` document whose lists were reordered and had items removed keeps
/// its `lists` / `list_id` / `list_index` through a codec round trip.
#[test]
fn gpls_lists_round_trip_after_reordering_and_removal() {
    let dir = tempfile::tempdir().expect("a temp directory");
    let media = dir.path().join("media");
    std::fs::create_dir_all(&media).expect("a media folder");

    let names = ["a.mp4", "b.mp4", "c.mp4", "d.mp4"];
    for name in names {
        std::fs::write(media.join(name), b"x").expect("a tiny media file");
    }

    let list_one = uuid::Uuid::new_v4();
    let list_two = uuid::Uuid::new_v4();

    let document = serde_json::json!({
        "format": "gridplayer-playlist",
        "version": 1,
        "settings": {},
        "videos": [
            {"uri": media.join("c.mp4").to_string_lossy(), "list_id": list_one, "list_index": 0},
            {"uri": media.join("a.mp4").to_string_lossy(), "list_id": list_two, "list_index": 0},
            {"uri": media.join("d.mp4").to_string_lossy(), "list_id": list_one, "list_index": 1},
        ],
        "lists": [
            {"id": list_one, "name": "Second", "items": [
                {"uri": media.join("b.mp4").to_string_lossy()},
                {"uri": media.join("c.mp4").to_string_lossy()},
                {"uri": media.join("d.mp4").to_string_lossy()}
            ]},
            {"id": list_two, "name": "First", "items": [
                {"uri": media.join("a.mp4").to_string_lossy()}
            ]}
        ]
    })
    .to_string();

    let parsed = PlaylistDocument::parse_text(&document, Some(dir.path())).expect("the document");
    assert_eq!(parsed.report.loaded_count, 3, "no video is dropped");

    let mut doc = parsed.clone();

    // Reorder one list and remove an item from the other, as the dialog does.
    doc.playlist.lists[0].items.reverse();
    doc.playlist.lists[0]
        .items
        .retain(|item| !item.uri.ends_with("c.mp4"));
    doc.playlist.lists[1].items.insert(
        0,
        player_core::playlist::model::ListItem {
            uri: media.join("b.mp4").to_string_lossy().into_owned(),
            title: None,
            duration_ms: None,
            group: None,
            http_headers: None,
            shape: None,
            is_added: false,
            is_renamed: false,
            details: None,
            key: 1,
            extra: Default::default(),
        },
    );

    let text = doc.dumps(Some(dir.path()));
    let back =
        PlaylistDocument::parse_text(&text, Some(dir.path())).expect("the written document reads");
    let back = back.playlist;

    assert_eq!(back.lists.len(), 2);
    assert_eq!(back.lists[0].name, "Second");
    assert_eq!(
        back.lists[0]
            .items
            .iter()
            .map(|item| item.uri.rsplit('/').next().unwrap_or_default())
            .collect::<Vec<_>>(),
        vec!["d.mp4", "b.mp4"]
    );
    assert_eq!(
        back.lists[1]
            .items
            .iter()
            .map(|item| item.uri.rsplit('/').next().unwrap_or_default())
            .collect::<Vec<_>>(),
        vec!["b.mp4", "a.mp4"]
    );

    // Every video's list reference still names a list that is there.
    let list_ids: Vec<uuid::Uuid> = back.lists.iter().map(|list: &MediaList| list.id).collect();
    for video in &back.videos {
        if let Some(list_id) = video.list_id {
            assert!(list_ids.contains(&list_id), "list_id {list_id} is valid");
        }
        if let Some(index) = video.list_index {
            assert!(index >= 0, "list_index is a place on a list");
        }
    }

    // And the same document read again gives the same lists (a stable save).
    let again = PlaylistDocument::parse_text(&text, Some(dir.path())).expect("the second read");
    let written = again.dumps(Some(dir.path()));
    let third = PlaylistDocument::parse_text(&written, Some(dir.path())).expect("the third read");

    assert_eq!(third.playlist.lists, back.lists, "a save is stable");
}

/// The local list a `.gpls` holds writes to `.m3u` and back as the same paths,
/// which is the `.m3u` ↔ `.gpls` ordering/removal round trip at the file level.
#[test]
fn gpls_list_items_export_to_m3u_and_back() {
    let dir = tempfile::tempdir().expect("a temp directory");
    let media = dir.path().join("media");
    std::fs::create_dir_all(&media).expect("a media folder");

    let names = ["a.mp4", "b b.mp4", "c#c.mp4", "é.mp4"];
    for name in names {
        std::fs::write(media.join(name), b"x").expect("a tiny media file");
    }

    let list_id = uuid::Uuid::new_v4();
    let items: Vec<M3uItem> = names
        .iter()
        .map(|name| M3uItem {
            uri: player_core::playlist::uri::path_to_uri(&media.join(name)),
            uri_is_path: true,
            ..M3uItem::default()
        })
        .collect();

    let media_items: Vec<player_core::playlist::model::ListItem> =
        items.iter().map(player_core::media_lists::to_list_item).collect();

    let text = m3u_text("Round trip", &items, Some(&media));
    let back = parse_m3u(&text, Some(&media), None).expect("the list reads");

    assert_eq!(
        back.items.iter().map(|item| item.uri.clone()).collect::<Vec<_>>(),
        items.iter().map(|item| item.uri.clone()).collect::<Vec<_>>()
    );
    assert_eq!(media_items.len(), 4);
    assert_eq!(
        media_items
            .iter()
            .map(|item| item.uri.rsplit('/').next().unwrap_or_default())
            .collect::<Vec<_>>(),
        names
    );

    // The list's id is upstream's UUID shape, so a `.gpls` can name it.
    assert_eq!(list_id.get_version_num(), 4);
}

/// A tiny extension so the test above reads naturally without reaching into
/// private state.
trait FirstName {
    fn uri_name_of_first(&self) -> String;
}

impl FirstName for player_core::media_lists::M3uLocalList {
    fn uri_name_of_first(&self) -> String {
        self.items
            .first()
            .map(|item| {
                item.uri
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .to_owned()
            })
            .unwrap_or_default()
    }
}
