//! Parity with upstream GridPlayer's window titles, against the committed
//! golden oracle (`tests/fixtures/windowing/window_title_oracle.json`, copied
//! unchanged from the reviewed upstream run at commit
//! `0d395209d6a59a98c64019ab0fbe92d147602f83`).
//!
//! The oracle holds three things this test checks, in this order:
//!
//! 1. `window_title_direct_cases` (35): [`window_title_qt_template`] must
//!    reproduce `raw_qt_template` **exactly** for every combination of a video
//!    title (none, empty, a `[*]` of its own, Unicode) and a playlist path
//!    (`[*]` in the file name included), and the plain displayed title must
//!    match `display_title_when_(not_)modified` for every case with a video
//!    title.
//! 2. `scenario_runs` (22): every recorded `final_display_title` must be what
//!    NSH shows for the recorded raw title, path and modified flag — the
//!    upstream test bodies replayed through [`WindowTitleController`] where
//!    they drove a window, and as their own assertions where they tested a
//!    pure function.
//! 3. `told_trace`: the native calls each window scenario made, replayed
//!    call for call (title, then path, then modified, and only on a change).

use std::path::Path;

use player_core::windowing::{
    TitleBlockInput, TitleInput, WindowTitleController, WindowTitleUpdate,
    display_title_from_template, video_shown_alone, window_title_qt_template,
};

const ORACLE: &str = include_str!("fixtures/windowing/window_title_oracle.json");

fn oracle() -> serde_json::Value {
    serde_json::from_str(ORACLE).expect("the committed oracle parses")
}

fn app_name(oracle: &serde_json::Value) -> String {
    oracle["app_display_name"]
        .as_str()
        .expect("the oracle names the app")
        .to_owned()
}

fn direct_cases(oracle: &serde_json::Value) -> &Vec<serde_json::Value> {
    oracle["window_title_direct_cases"]
        .as_array()
        .expect("direct cases are an array")
}

fn scenarios(oracle: &serde_json::Value) -> &Vec<serde_json::Value> {
    oracle["scenario_runs"]
        .as_array()
        .expect("scenarios are an array")
}

fn opt_str(value: &serde_json::Value, key: &str) -> Option<String> {
    value[key].as_str().map(str::to_owned)
}

/// 1. The Qt template, 35 of 35 cases.
#[test]
fn every_direct_case_matches_the_upstream_template() {
    let oracle = oracle();
    let app = app_name(&oracle);
    let cases = direct_cases(&oracle);

    assert_eq!(cases.len(), 35, "the oracle's direct case count");

    for (index, case) in cases.iter().enumerate() {
        let video_title = opt_str(case, "video_title");
        let playlist_path = opt_str(case, "playlist_path");
        let expected = case["raw_qt_template"]
            .as_str()
            .expect("a recorded template");

        let actual = window_title_qt_template(
            video_title.as_deref(),
            playlist_path.as_deref().map(Path::new),
            &app,
        );
        assert_eq!(
            actual, expected,
            "case {index} ({video_title:?}, {playlist_path:?})"
        );
    }
}

/// 2. The displayed title. Every case with a video title matches both the
/// unmodified and the modified expectation; the five `video_title: null` cases
/// keep the documented NSH rule (a playlist shows its file name, since NSH
/// always sets a title) instead of Qt's "never set" fallback to the app name.
#[test]
fn every_direct_case_with_a_video_title_matches_the_displayed_title() {
    let oracle = oracle();
    let app = app_name(&oracle);
    let mut with_title = 0;
    let mut without_title = 0;

    for (index, case) in direct_cases(&oracle).iter().enumerate() {
        let video_title = opt_str(case, "video_title");
        let playlist_path = opt_str(case, "playlist_path");
        let raw = window_title_qt_template(
            video_title.as_deref(),
            playlist_path.as_deref().map(Path::new),
            &app,
        );

        let not_modified = case["display_title_when_not_modified"]
            .as_str()
            .expect("a recorded display title");
        let modified = case["display_title_when_modified"]
            .as_str()
            .expect("a recorded display title");

        if video_title.is_some() {
            with_title += 1;
            assert_eq!(
                display_title_from_template(&raw, playlist_path.as_deref(), false, &app),
                not_modified,
                "case {index} unmodified ({video_title:?}, {playlist_path:?})"
            );
            assert_eq!(
                display_title_from_template(&raw, playlist_path.as_deref(), true, &app),
                modified,
                "case {index} modified ({video_title:?}, {playlist_path:?})"
            );
        } else {
            without_title += 1;
            // Qt never had a title set here and shows the app's name; NSH
            // always sets one, and shows the playlist's name (the state
            // upstream reaches on its first update — see ADR 0009).
            let expected_unmodified = match playlist_path.as_deref() {
                None => app.clone(),
                Some(path) => Path::new(path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .expect("a file name")
                    .to_owned(),
            };
            assert_eq!(
                display_title_from_template(&raw, playlist_path.as_deref(), false, &app),
                expected_unmodified,
                "case {index} unmodified, no video title"
            );
            let expected_modified = match playlist_path.as_deref() {
                None => app.clone(),
                Some(_) => format!("{expected_unmodified}*"),
            };
            assert_eq!(
                display_title_from_template(&raw, playlist_path.as_deref(), true, &app),
                expected_modified,
                "case {index} modified, no video title"
            );
        }
    }

    assert_eq!(with_title, 30, "the oracle's cases with a video title");
    assert_eq!(without_title, 5, "the oracle's cases without one");
}

/// 3. Every recorded scenario's final displayed title is what NSH shows for
/// the title it recorded, its recorded file path and modified flag.
#[test]
fn every_recorded_scenario_display_matches_the_fallback_rule() {
    let oracle = oracle();
    let app = app_name(&oracle);
    let scenarios = scenarios(&oracle);
    assert_eq!(scenarios.len(), 22, "the oracle's scenario count");

    for (index, scenario) in scenarios.iter().enumerate() {
        let name = scenario["name"].as_str().expect("a scenario name");
        let raw = scenario["final_raw_qt_title"]
            .as_str()
            .expect("a recorded raw title");
        let file_path = scenario["window_file_path"]
            .as_str()
            .expect("a recorded file path");
        let modified = scenario["window_modified"]
            .as_bool()
            .expect("a recorded modified flag");
        let expected = scenario["final_display_title"]
            .as_str()
            .expect("a recorded display title");

        assert_eq!(
            display_title_from_template(
                raw,
                Some(file_path).filter(|path| !path.is_empty()),
                modified,
                &app
            ),
            expected,
            "scenario {index} {name}"
        );
    }
}

/// What the native window was told, in upstream's order: `title`, `path`,
/// `modified`, each only when it changed (the oracle's `told_trace`).
#[derive(Default)]
struct RecordingWindow {
    told: Vec<serde_json::Value>,
}

impl RecordingWindow {
    fn apply(&mut self, update: &WindowTitleUpdate) {
        for change in &update.changes {
            match change.as_str() {
                "title" => self.told.push(serde_json::json!(["title", update.raw_title])),
                "path" => self.told.push(serde_json::json!([
                    "path",
                    update.file_path.clone().unwrap_or_default()
                ])),
                "modified" => self.told.push(serde_json::json!(["modified", update.modified])),
                other => panic!("the controller reported an unknown change {other:?}"),
            }
        }
    }

    fn update(&mut self, controller: &mut WindowTitleController, input: &TitleInput) {
        if let Some(update) = controller.update(input) {
            self.apply(&update);
        }
    }

    fn set_video_title_enabled(&mut self, controller: &mut WindowTitleController, is_on: bool) {
        if let Some(update) = controller.set_video_title_enabled(is_on) {
            self.apply(&update);
        }
    }
}

fn block(id: &str, title: Option<&str>, uri_name: &str) -> TitleBlockInput {
    TitleBlockInput {
        id: id.to_owned(),
        title: title.map(str::to_owned),
        uri_name: uri_name.to_owned(),
    }
}

/// The upstream test bodies: `(oracle index, replay)`.
type Replay = fn(&mut WindowTitleController, &mut RecordingWindow);

#[test]
fn the_upstream_window_scenarios_replay_call_for_call() {
    let oracle = oracle();
    let scenarios = scenarios(&oracle);

    let replays: [(usize, Replay); 14] = [
        (7, |controller, window| {
            let input = TitleInput {
                blocks: vec![block("one", Some("Sunset"), "clip.mp4")],
                ..TitleInput::default()
            };
            window.update(controller, &input);
        }),
        (8, |controller, window| {
            let input = TitleInput {
                blocks: vec![block("one", None, "clip.mp4")],
                ..TitleInput::default()
            };
            window.update(controller, &input);
        }),
        (9, |controller, window| {
            let input = TitleInput {
                blocks: vec![block("a", Some("a"), "a.mp4"), block("b", Some("b"), "b.mp4")],
                ..TitleInput::default()
            };
            window.update(controller, &input);
        }),
        (10, |controller, window| {
            let input = TitleInput {
                blocks: vec![block("a", Some("a"), "a.mp4"), block("b", Some("b"), "b.mp4")],
                playlist_path: Some("/a/list.gpls".to_owned()),
                ..TitleInput::default()
            };
            window.update(controller, &input);
        }),
        (11, |controller, window| {
            let input = TitleInput {
                blocks: vec![block("one", Some("Sunset"), "clip.mp4")],
                playlist_path: Some("/a/list.gpls".to_owned()),
                is_modified: true,
                ..TitleInput::default()
            };
            window.update(controller, &input);
        }),
        (12, |controller, window| {
            let mut input = TitleInput {
                blocks: vec![block("one", Some("Sunset"), "clip.mp4")],
                ..TitleInput::default()
            };
            window.update(controller, &input);
            input.blocks[0].title = Some("Sunrise".to_owned());
            window.update(controller, &input);
        }),
        (13, |controller, window| {
            let mut input = TitleInput {
                blocks: vec![block("one", Some("Sunset"), "clip.mp4")],
                ..TitleInput::default()
            };
            window.update(controller, &input);
            input.blocks.push(block("b", Some("b"), "b.mp4"));
            window.update(controller, &input);
        }),
        (14, |controller, window| {
            let input = TitleInput {
                blocks: vec![block("one", Some("odd [*] name"), "clip.mp4")],
                playlist_path: Some("/a/l.gpls".to_owned()),
                is_modified: true,
                ..TitleInput::default()
            };
            window.update(controller, &input);
        }),
        (15, |controller, window| {
            let input = TitleInput {
                blocks: vec![block("one", Some("Sunset"), "clip.mp4")],
                ..TitleInput::default()
            };
            controller.remember_input(input);
            window.set_video_title_enabled(controller, false);
        }),
        (16, |controller, window| {
            let input = TitleInput {
                blocks: vec![block("one", Some("Sunset"), "clip.mp4")],
                playlist_path: Some("/a/list.gpls".to_owned()),
                ..TitleInput::default()
            };
            controller.remember_input(input);
            window.set_video_title_enabled(controller, false);
        }),
        (17, |controller, window| {
            let input = TitleInput {
                blocks: vec![block("one", Some("Sunset"), "clip.mp4")],
                ..TitleInput::default()
            };
            controller.remember_input(input);
            window.set_video_title_enabled(controller, false);
            window.set_video_title_enabled(controller, true);
        }),
        (19, |controller, window| {
            let input = TitleInput {
                blocks: vec![block("one", Some("Clip"), "clip.mp4")],
                playlist_path: Some("/a/show[*].gpls".to_owned()),
                is_modified: true,
                ..TitleInput::default()
            };
            window.update(controller, &input);
        }),
        (20, |controller, window| {
            let input = TitleInput {
                blocks: vec![block("one", Some("Sunset"), "clip.mp4")],
                ..TitleInput::default()
            };
            window.update(controller, &input);
            for _ in 0..3 {
                window.update(controller, &input);
            }
        }),
        (21, |controller, window| {
            let input = TitleInput {
                blocks: vec![block("one", Some("Sunset"), "clip.mp4")],
                playlist_path: Some("/a/list.gpls".to_owned()),
                ..TitleInput::default()
            };
            window.update(controller, &input);
            for _ in 0..3 {
                window.update(controller, &input);
            }
        }),
    ];

    let app = app_name(&oracle);

    for (index, replay) in replays {
        let scenario = &scenarios[index];
        let name = scenario["name"].as_str().expect("a scenario name");
        let mut controller = WindowTitleController::new(&app);
        let mut window = RecordingWindow::default();

        replay(&mut controller, &mut window);

        let expected_trace = scenario["told_trace"]
            .as_array()
            .expect("a recorded trace");
        assert_eq!(
            &window.told, expected_trace,
            "scenario {index} {name}: the window was told the same calls"
        );

        let expected_display = scenario["final_display_title"]
            .as_str()
            .expect("a recorded display title");
        assert_eq!(
            controller.display_title(),
            expected_display,
            "scenario {index} {name}: the displayed title"
        );
    }
}

/// The scenarios that tested a pure function rather than a window: their
/// assertions are the oracle's own (`source`), replayed here.
#[test]
fn the_upstream_pure_scenarios_keep_their_assertions() {
    let app = "GridPlayer";

    // TestTheTitle
    assert_eq!(window_title_qt_template(None, None, app), "");
    assert_eq!(
        window_title_qt_template(None, Some(Path::new("list.gpls")), app),
        ""
    );
    assert_eq!(
        window_title_qt_template(Some("Sunset"), None, app),
        "Sunset - GridPlayer"
    );
    assert_eq!(
        window_title_qt_template(Some("Sunset"), Some(Path::new("/a/list.gpls")), app),
        "Sunset - list.gpls[*]"
    );

    // TestTheVideoShownAlone and the closed big video.
    let ctx = |ids: &[&str], single_mode: bool, big: Option<&str>| TitleInput {
        blocks: ids
            .iter()
            .map(|id| block(id, Some(id), &format!("{id}.mp4")))
            .collect(),
        single_mode,
        single_mode_video_id: big.map(str::to_owned),
        ..TitleInput::default()
    };

    let alone = |input: &TitleInput| {
        video_shown_alone(input).map(|block| block.id.clone())
    };

    assert_eq!(alone(&ctx(&["one"], false, None)).as_deref(), Some("one"));
    assert_eq!(alone(&ctx(&["a", "b"], false, None)), None);
    assert_eq!(alone(&ctx(&[], false, None)), None);
    assert_eq!(alone(&ctx(&["a", "b"], true, Some("b"))).as_deref(), Some("b"));
    assert_eq!(alone(&ctx(&["a", "b"], true, Some("gone"))), None);
}

