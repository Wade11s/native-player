//! mpv's `chapter-list` as the chapters feature reads it (P2.5, issue #20).
//!
//! The engine walks the real `mpv_node` and writes it as JSON
//! (`engine/real.rs::chapter_list_json_of`, following the `track-list` reader
//! from P1.1/P2.2); this file proves the parser on every shape that reader can
//! produce, and `tests/bookmarks_real_session.rs` proves the reader itself
//! against a real chaptered file.
//!
//! **Why no hand-built `mpv_node` tree here.** `MpvNodeRef` is a borrowed view
//! with no public constructor, and the only way to build one is to edit
//! `ffi/node.rs` — outside this issue's file allowlist and a change to the FFI
//! seam this issue must not touch. A hand-built `mpv_node` would also be a tree
//! libmpv did not allocate, which the RAII guard must never free. So the
//! boundary is tested as it really is used: the reader over real media (the
//! free of the real node included), and the parser over the reader's JSON.

use player_core::bookmarks::{
    chapter_index_at, chapter_marks, chapter_name, chapter_span, clean_chapters,
    parse_chapter_list_json, Chapter, ChapterListError,
};

#[test]
fn a_plain_chapter_list_becomes_chapters_in_the_order_mpv_reports() {
    let json = r#"[
        {"title": "Intro", "time": 0},
        {"title": " Main ", "time": 10},
        {"time": 20.25}
    ]"#;

    let chapters = parse_chapter_list_json(json).expect("a chapter list");
    assert_eq!(
        chapters,
        vec![
            Chapter::named(0, "Intro"),
            // Cleaning is `clean_chapters`' job, not the reader's.
            Chapter::named(10_000, " Main "),
            Chapter::at(20_250),
        ]
    );

    // The full pipeline the block runs on file load: read, then clean.
    let cleaned = clean_chapters(&chapters, 30_000);
    assert_eq!(cleaned[1].name.as_deref(), Some("Main"), "the space goes");
    assert_eq!(cleaned.len(), 3);
}

#[test]
fn a_title_of_the_wrong_kind_is_no_name_not_a_failed_file() {
    let json = r#"[
        {"title": 7, "time": 1},
        {"title": null, "time": 2},
        {"time": 3}
    ]"#;

    let chapters = parse_chapter_list_json(json).expect("a chapter list");
    assert_eq!(
        chapters,
        vec![Chapter::at(1_000), Chapter::at(2_000), Chapter::at(3_000)]
    );
    assert!(chapters.iter().all(|chapter| chapter.name.is_none()));
}

#[test]
fn a_time_that_is_no_number_costs_its_own_chapter_only() {
    let json = r#"[
        {"title": "First", "time": 0},
        {"title": "Broken", "time": "ten"},
        {"title": "No time"},
        {"title": "Last", "time": 42}
    ]"#;

    let chapters = parse_chapter_list_json(json).expect("a chapter list");
    assert_eq!(
        chapters,
        vec![Chapter::named(0, "First"), Chapter::named(42_000, "Last")]
    );
}

#[test]
fn negative_and_unsorted_times_are_kept_for_cleaning_to_deal_with() {
    let json = r#"[
        {"title": "Late", "time": 30},
        {"title": "Before the start", "time": -2},
        {"title": "Early", "time": 5},
        {"title": "Again", "time": 5}
    ]"#;

    let chapters = parse_chapter_list_json(json).expect("a chapter list");
    assert_eq!(chapters[1].start_ms, -2_000, "the reader does not clamp");
    assert_eq!(chapters[2].start_ms, 5_000);

    let cleaned = clean_chapters(&chapters, 60_000);
    assert_eq!(
        cleaned.iter().map(|chapter| chapter.start_ms).collect::<Vec<_>>(),
        vec![5_000, 30_000],
        "the negative one goes and the duplicate is once"
    );
}

#[test]
fn an_empty_list_and_a_missing_property_both_answer_no_chapters() {
    assert_eq!(parse_chapter_list_json("[]"), Ok(Vec::new()));
    assert_eq!(parse_chapter_list_json("null"), Ok(Vec::new()));
}

#[test]
fn a_root_that_is_not_an_array_is_an_error_not_a_panic() {
    assert_eq!(parse_chapter_list_json("{}"), Err(ChapterListError::NotAnArray));
    assert_eq!(parse_chapter_list_json("\"Intro\""), Err(ChapterListError::NotAnArray));
    assert_eq!(parse_chapter_list_json("7"), Err(ChapterListError::NotAnArray));

    let error = parse_chapter_list_json("{not json").expect_err("a parse failure");
    assert!(matches!(error, ChapterListError::NotJson(_)));
}

#[test]
fn entries_that_are_not_objects_are_passed_over() {
    let json = r#"[5, [], null, {"title": "Real", "time": 1}]"#;
    let chapters = parse_chapter_list_json(json).expect("a chapter list");
    assert_eq!(chapters, vec![Chapter::named(1_000, "Real")]);
}

#[test]
fn a_huge_time_rounds_without_overflowing() {
    // 2^40 seconds is far past any file, and must still be a number of
    // milliseconds rather than a panic or a wrap.
    let json = r#"[{"title": "Absurd", "time": 1099511627776.0}]"#;
    let chapters = parse_chapter_list_json(json).expect("a chapter list");
    assert_eq!(chapters[0].start_ms, 1_099_511_627_776_000);
}

#[test]
fn the_menus_and_the_bar_use_the_same_chapters() {
    let chapters = vec![Chapter::at(0), Chapter::named(10_000, "Main")];

    assert_eq!(chapter_name(0, &chapters[0]), "Chapter 1");
    assert_eq!(chapter_name(1, &chapters[1]), "Main");

    let marks = chapter_marks(&chapters);
    assert_eq!(marks.len(), 2);
    assert_eq!(marks[0].time_ms, 0);
    assert_eq!(marks[0].label, "Chapter 1");
    assert_eq!(marks[1].label, "Main");

    assert_eq!(
        chapter_span(&chapters, 0, 60_000),
        Ok((0, 10_000)),
        "a chapter runs until the next one"
    );
    assert_eq!(chapter_index_at(&chapters, 9_800), Some(1), "a frame short still counts");
}
