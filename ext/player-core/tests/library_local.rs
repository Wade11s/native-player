//! Local intake and list navigation, end to end at the crate boundary
//! (P1.3, issue #9).
//!
//! The module's unit tests cover each rule in place; this file exercises the
//! public API the way the bridge and the shell do — a real temp directory,
//! the real scanner, the real planner and the real reducers — and pins the
//! rules the issue names one by one.

use std::path::{Path, PathBuf};

use player_core::library::intake::{
    IntakeOptions, IntakePlan, STREAMING_UNSUPPORTED_CODE, STREAMING_UNSUPPORTED_MESSAGE,
    plan_paths,
};
use player_core::library::list::{ListResolution, PlayItem, items_of_list, resolve_list_target};
use player_core::library::natural::MAX_MISSING_FILES;
use player_core::library::navigation::{
    CellListState, END_FILE_REASON_EOF, EndFileInput, EndFileReason, ListEffect,
    SHORT_FILE_GUARD_MS, next_file, on_end_file, previous_file,
};
use player_core::library::scan::{ScanRules, scan_folder};
use player_core::playlist::enums::{AddMode, ListEndAction, ListFailAction, VideoEndAction};
use player_core::playlist::model::{Extra, ListItem, MediaList};

/// Write a tree of small placeholder files (the scan reads names, never
/// bytes).
fn write_tree(root: &Path, files: &[&str]) -> Vec<PathBuf> {
    let mut paths = Vec::new();

    for file in files {
        let path = root.join(file);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("a tree folder");
        }
        std::fs::write(&path, b"placeholder").expect("a tree file");
        paths.push(path);
    }

    paths
}

fn names(paths: &[PathBuf]) -> Vec<String> {
    paths
        .iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn a_folder_scan_is_natural_bounded_and_hidden_aware() {
    let dir = tempfile::tempdir().expect("a temp dir");
    write_tree(
        dir.path(),
        &[
            "clip 1.mp4",
            "clip2.mp4",
            "clip10.mp4",
            ".hidden.mp4",
            "._resource.mp4",
            "sub/nested 2.mkv",
            "sub/nested 10.mkv",
        ],
    );

    let flat = scan_folder(dir.path(), false, ScanRules::default());
    assert_eq!(
        names(&flat.files),
        vec!["clip2.mp4", "clip10.mp4", "clip 1.mp4"],
        "a folder's own files, in upstream's natural order, hidden skipped"
    );

    let recursive = scan_folder(dir.path(), true, ScanRules::default());
    assert_eq!(recursive.files.len(), 5, "subfolders included");
    assert!(recursive.is_sorted());
    assert_eq!(
        names(&recursive.files)[3..],
        ["nested 2.mkv".to_owned(), "nested 10.mkv".to_owned()]
    );

    let seen_hidden = scan_folder(
        dir.path(),
        false,
        ScanRules {
            is_skip_hidden: false,
            ..ScanRules::default()
        },
    );
    assert!(seen_hidden.files.len() > flat.files.len());
}

#[test]
fn recursion_never_leaves_the_root_even_through_a_link() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let root = dir.path().join("root");
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&root).expect("root");
    std::fs::create_dir_all(&outside).expect("outside");
    std::fs::write(root.join("inside.mp4"), b"x").expect("inside");
    std::fs::write(outside.join("outside.mp4"), b"x").expect("outside");

    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, root.join("link")).expect("a folder link");

    let scan = scan_folder(&root, true, ScanRules::default());

    assert_eq!(names(&scan.files), vec!["inside.mp4"]);
    assert!(
        scan.files.iter().all(|file| !file.starts_with(&outside)),
        "nothing outside the root was reached"
    );
}

#[test]
fn the_entry_budget_truncates_with_the_warning() {
    let dir = tempfile::tempdir().expect("a temp dir");
    write_tree(dir.path(), &["a.mp4", "b.mp4", "c.mp4", "d.mp4"]);

    let rules = ScanRules {
        is_skip_hidden: true,
        max_entries: 3,
    };
    let scan = scan_folder(dir.path(), false, rules);

    assert!(scan.is_truncated);
    assert!(scan.files.len() <= 3);
    assert_eq!(
        scan.truncation_notice(rules).as_deref(),
        Some("Stopped looking after 3 files and folders")
    );
}

#[test]
fn missing_files_are_stepped_over_within_the_missing_bound() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let paths = write_tree(dir.path(), &["a.mp4", "b.mp4", "c.mp4"]);
    let scan = scan_folder(dir.path(), false, ScanRules::default());

    // The middle one is gone: the step finds the third.
    let exists = |path: &Path| path != paths[1];
    assert_eq!(
        scan.existing_neighbour(&paths[0], 1, &exists),
        Some(paths[2].clone())
    );

    // Every one gone: bounded, and it stops at the file it started from.
    assert_eq!(
        scan.existing_neighbour(&paths[0], 1, &|_| false),
        Some(paths[0].clone())
    );
    assert_eq!(MAX_MISSING_FILES, 10);
}

fn list_state(uris: &[&str]) -> CellListState {
    let mut list: MediaList = serde_json::from_str(
        r#"{"id": "cccccccc-cccc-4ccc-8ccc-cccccccccccc", "name": "list", "items": []}"#,
    )
    .expect("a minimal list");

    list.items = uris
        .iter()
        .enumerate()
        .map(|(index, uri)| ListItem {
            uri: (*uri).to_owned(),
            title: None,
            duration_ms: None,
            group: None,
            http_headers: None,
            shape: None,
            is_added: false,
            is_renamed: false,
            details: None,
            key: index as i64,
            extra: Extra::new(),
        })
        .collect();

    CellListState::from_list("cell-1", &list)
}

fn eof(state: &CellListState) -> EndFileInput {
    EndFileInput {
        cell_id: state.cell_id.clone(),
        load_generation: 1,
        current_generation: 1,
        reason: EndFileReason::Eof,
        eof_reached: true,
        time_pos_ms: 4000,
        duration_ms: 5000,
    }
}

#[test]
fn the_end_of_file_action_is_what_upstream_does() {
    let all = |_: &PlayItem| true;

    for (action, expected_len) in [
        (VideoEndAction::LoopFile, 2),
        (VideoEndAction::NextFile, 2),
        (VideoEndAction::PreviousFile, 2),
        (VideoEndAction::ShuffleFile, 2),
        (VideoEndAction::Pause, 1),
        (VideoEndAction::Stop, 1),
        (VideoEndAction::Close, 1),
    ] {
        let mut state = list_state(&["/v/a.mp4", "/v/b.mp4", "/v/c.mp4"]);
        state.end_action = action;
        let input = eof(&state);
        let outcome = on_end_file(&mut state, &input, &all);

        assert_eq!(outcome.effects.len(), expected_len, "{action:?}");
        assert!(!outcome.is_stale);
    }
}

#[test]
fn the_list_end_action_only_applies_at_the_end_and_only_to_a_wrap() {
    let all = |_: &PlayItem| true;

    for (action, expect_load) in [
        (ListEndAction::StartOver, true),
        (ListEndAction::Pause, false),
        (ListEndAction::Stop, false),
        (ListEndAction::Close, false),
    ] {
        let mut state = list_state(&["/v/a.mp4", "/v/b.mp4"]);
        state.end_action = VideoEndAction::NextFile;
        state.list_end_action = action;
        state.list_index = Some(1);

        let input = eof(&state);
        let outcome = on_end_file(&mut state, &input, &all);
        assert_eq!(
            matches!(outcome.effects.first(), Some(ListEffect::LoadPath { .. })),
            expect_load,
            "{action:?}"
        );

        // A viewer's Next always wraps, whatever the action.
        state.list_index = Some(1);
        let effects = next_file(&mut state, &all);
        assert!(matches!(
            effects.first(),
            Some(ListEffect::LoadPath { start_index: 0, .. })
        ));
    }
}

#[test]
fn a_previous_press_steps_back_rather_than_restarting() {
    // Upstream has no restart threshold: `Previous` always steps back, and
    // even a file that played to 99 % goes to the item before.
    let all = |_: &PlayItem| true;
    let mut state = list_state(&["/v/a.mp4", "/v/b.mp4"]);
    state.list_index = Some(1);

    let effects = previous_file(&mut state, &all);
    assert!(matches!(
        effects.first(),
        Some(ListEffect::LoadPath { uri, start_index: 0, .. }) if uri == "/v/a.mp4"
    ));
}

#[test]
fn a_failed_item_shows_an_error_then_advances_after_the_wait() {
    let all = |_: &PlayItem| true;
    let mut state = list_state(&["/v/a.mp4", "/v/b.mp4"]);
    state.list_fail_action = ListFailAction::ShowError;

    let mut input = eof(&state);
    input.reason = EndFileReason::Error;

    let outcome = on_end_file(&mut state, &input, &all);
    assert!(matches!(
        outcome.effects.as_slice(),
        [ListEffect::Notify { code, .. }] if code == "list-item-failed"
    ));

    state.list_fail_action = ListFailAction::PlayNext;
    state.list_fail_wait_sec = 2;
    let outcome = on_end_file(&mut state, &input, &all);
    assert!(matches!(
        outcome.effects.last(),
        Some(ListEffect::ScheduleFailAdvance { after_ms: 2000, .. })
    ));
}

#[test]
fn a_stale_generation_is_ignored_and_the_cell_does_not_move() {
    let all = |_: &PlayItem| true;
    let mut state = list_state(&["/v/a.mp4", "/v/b.mp4"]);

    let mut input = eof(&state);
    input.current_generation = 2;

    let outcome = on_end_file(&mut state, &input, &all);
    assert!(outcome.is_stale);
    assert!(matches!(
        outcome.effects.as_slice(),
        [ListEffect::IgnoreStaleEnd { .. }]
    ));
    assert_eq!(state.list_index, Some(0));
}

#[test]
fn a_file_shorter_than_a_position_report_is_marked_short() {
    let all = |_: &PlayItem| true;
    let mut state = list_state(&["/v/a.mp4"]);
    state.end_action = VideoEndAction::LoopFile;

    let mut input = eof(&state);
    input.duration_ms = SHORT_FILE_GUARD_MS - 1;
    input.time_pos_ms = 0;

    let outcome = on_end_file(&mut state, &input, &all);
    assert!(outcome.is_short_file);
    assert!(matches!(
        outcome.effects.as_slice(),
        [ListEffect::SeekZero { .. }, ListEffect::Play { .. }]
    ));
    assert_eq!(END_FILE_REASON_EOF, 0);
}

#[test]
fn a_linked_list_item_resolves_from_the_playlists_lists() {
    let mut list: MediaList = serde_json::from_str(
        r#"{"id": "dddddddd-dddd-4ddd-8ddd-dddddddddddd", "name": "channel", "items": []}"#,
    )
    .expect("a minimal list");
    list.items = vec![ListItem {
        uri: "/v/one.mp4".to_owned(),
        title: None,
        duration_ms: None,
        group: None,
        http_headers: None,
        shape: None,
        is_added: false,
        is_renamed: false,
        details: None,
        key: 1,
        extra: Extra::new(),
    }];

    let id = list.id.to_string();
    let lists = vec![list];

    assert_eq!(
        resolve_list_target(Some(&id), Some(0), &lists),
        Some(ListResolution::PlaysListItem {
            list_id: id.clone(),
            index: 0,
            uri: "/v/one.mp4".to_owned(),
        })
    );
    assert_eq!(items_of_list(&lists[0]).len(), 1);
}

fn placements(plan: &IntakePlan) -> Vec<String> {
    plan.placements
        .iter()
        .map(|item| item.uri.clone())
        .collect()
}

#[test]
fn add_modes_place_things_the_way_upstream_does() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let files = write_tree(dir.path(), &["clip.mp4", "track.flac"]);
    let folder = dir.path().join("folder");
    write_tree(&folder, &["one.mp4", "two.mp4"]);

    let inputs: Vec<String> = vec![
        files[0].to_string_lossy().into_owned(),
        files[1].to_string_lossy().into_owned(),
        folder.to_string_lossy().into_owned(),
    ];

    let cell_each = plan_paths(&inputs, &IntakeOptions::default());
    assert_eq!(cell_each.placements.len(), 3, "one cell per thing");
    assert!(
        cell_each.placements[2].is_list,
        "the folder plays as a list"
    );

    let per_file = IntakeOptions {
        mode: AddMode::CellPerFile,
        ..IntakeOptions::default()
    };
    let cell_per_file = plan_paths(&inputs, &per_file);
    assert_eq!(cell_per_file.placements.len(), 4, "one cell per file");

    let one_cell = IntakeOptions {
        mode: AddMode::OneCell,
        ..IntakeOptions::default()
    };
    let all_in_one = plan_paths(&inputs, &one_cell);
    assert_eq!(all_in_one.placements.len(), 1);
    assert!(all_in_one.placements[0].is_list);
    assert!(!placements(&all_in_one).is_empty());
}

#[test]
fn a_streaming_url_is_refused_while_local_files_beside_it_are_placed() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let files = write_tree(dir.path(), &["local clip #1.mp4"]);

    let plan = plan_paths(
        &[
            "https://example.com/live.m3u8".to_owned(),
            files[0].to_string_lossy().into_owned(),
        ],
        &IntakeOptions::default(),
    );

    assert_eq!(plan.placements.len(), 1, "the local file is placed");
    assert_eq!(
        plan.placements[0].uri,
        files[0].to_string_lossy().into_owned()
    );
    assert_eq!(plan.notices.len(), 1);
    assert_eq!(plan.notices[0].code, STREAMING_UNSUPPORTED_CODE);
    assert_eq!(plan.notices[0].message, STREAMING_UNSUPPORTED_MESSAGE);
    assert_eq!(
        plan.notices[0].rejected,
        vec!["https://example.com/live.m3u8".to_owned()]
    );
    assert!(plan.skipped.is_empty());
}

#[test]
fn odd_file_names_intake_as_the_paths_they_are() {
    let dir = tempfile::tempdir().expect("a temp dir");
    #[cfg(not(windows))]
    let names_written = [
        "a clip with spaces.mp4",
        "100% done.mp4",
        "take#2.mp4",
        "why?.mp4",
        "-leading-dash.mp4",
        "字幕 日本語.mp4",
    ];
    #[cfg(windows)]
    let names_written = [
        "a clip with spaces.mp4",
        "100% done.mp4",
        "take#2.mp4",
        "-leading-dash.mp4",
        "字幕 日本語.mp4",
    ];
    let paths = write_tree(dir.path(), &names_written);
    let inputs: Vec<String> = paths
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();

    let plan = plan_paths(&inputs, &IntakeOptions::default());
    let placed = placements(&plan);

    assert_eq!(placed.len(), names_written.len());
    for path in &paths {
        assert!(
            placed.contains(&path.to_string_lossy().into_owned()),
            "{} is placed as the plain path it is",
            path.display()
        );
    }
}
