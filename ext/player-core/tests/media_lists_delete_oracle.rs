//! Golden oracle parity for the Move-to-Trash flow (P3.5, issue #29).
//!
//! The `delete_cases` bucket of `tests/fixtures/library/m3u_delete_oracle.json`
//! (444 cases) is replayed against the **production** orchestration in
//! `player_core::media_lists::delete_policy::execute_trash_flow`, over
//! recording ports: no file, cell, dialog or Trash item is touched.
//!
//! What the oracle records, and this file asserts:
//!
//! - `is_active_deletable` equals upstream's on **444/444** cases;
//! - `deletion_attempted`, `file_trashed` and `notice_nonempty` follow the
//!   policy exactly (attempt only for `trash` mode, confirmed, deletable);
//! - the cells' events are the exact ordered `(event, block_id)` list:
//!   `release` for every matching cell in grid order, then `go_on` on success
//!   or `reload` on a failed move, and `[]` when nothing was attempted;
//! - the final lists are the oracle's own;
//! - the bookmarks port is never called (`bookmarks_retained_for_file_key`);
//! - no permanent delete is ever executed and no `unlink` exists in the
//!   module at all.
//!
//! Two mapping rules are documented in the fixture's README and are worth
//! restating where a reader of the code will meet them:
//!
//! - The oracle's list items are **string** URIs (its generator built them that
//!   way), so upstream's `isinstance(item.uri, Path)` guard leaves them: the
//!   replay's lists therefore never change. The path-URI removal itself (every
//!   occurrence, duplicates included) is proved by
//!   [`path_uris_are_removed_from_every_list`] below.
//! - The generator's `directory_path_on_tmp` predicate saw a real directory
//!   that it then deleted; the replay recreates exactly that directory for the
//!   one case, inside `/tmp`, and removes it again.

use std::collections::VecDeque;
use std::path::PathBuf;

use player_core::media_lists::delete_policy::{
    ASK_BEFORE_DELETE_DEFAULT, DELETE_MODE_DEFAULT, DeleteBlock, DeleteList, DeleteListItem,
    DeleteMode, DeleteSettings, DeleteVideoParams, FlowEvent, PERMANENT_BLOCKED_NOTICE,
    TrashFlowPorts, execute_trash_flow, go_on_from_deleted, is_active_deletable,
    remove_items_matching, GoOnOutcome,
};
use serde_json::Value;

const ORACLE: &str = include_str!("fixtures/library/m3u_delete_oracle.json");

/// The directory the oracle's `directory_path_on_tmp` case saw as a folder.
const ORACLE_DIR_FIXTURE: &str = "/tmp/np-del-oracle-fixture-fixed/subdir";

fn oracle() -> Value {
    serde_json::from_str(ORACLE).expect("the oracle fixture is JSON")
}

/// A recording world: the production flow drives it, it records the calls.
struct FakeWorld {
    blocks: Vec<DeleteBlock>,
    active_id: Option<String>,
    lists: Vec<DeleteList>,
    is_deleting: bool,
    default_exists: bool,
    confirm_answers: VecDeque<bool>,
    trash_results: VecDeque<bool>,
    events: Vec<FlowEvent>,
    trash_calls: Vec<String>,
    permanent_calls: usize,
    bookmark_forget_calls: usize,
    notices: Vec<String>,
    prompts: Vec<String>,
}

impl FakeWorld {
    fn from_input(input: &Value) -> Self {
        let mut blocks = Vec::new();
        let mut active_id = None;

        for block in input["blocks"].as_array().expect("blocks") {
            let id = block["id"].as_str().expect("block id").to_owned();

            let video_params = if block["video_params"].is_null() {
                None
            } else {
                Some(DeleteVideoParams {
                    uri: block["video_params"]["uri"].as_str().expect("uri").to_owned(),
                    uri_is_path: block["video_params"]["uri_is_path"]
                        .as_bool()
                        .expect("uri_is_path"),
                    read_as_list: block["video_params"]["read_as_list"]
                        .as_bool()
                        .expect("read_as_list"),
                })
            };

            if block["is_active"].as_bool().unwrap_or(false) {
                active_id = Some(id.clone());
            }

            blocks.push(DeleteBlock {
                id,
                is_active: block["is_active"].as_bool().unwrap_or(false),
                is_local_file: block["is_local_file"].as_bool().expect("is_local_file"),
                video_params,
                played_uri: block["played_uri"].as_str().map(str::to_owned),
            });
        }

        let mut lists = Vec::new();

        for list in input["lists"].as_array().expect("lists") {
            let items = list["uris"]
                .as_array()
                .expect("uris")
                .iter()
                .map(|uri| DeleteListItem {
                    // The oracle's generator built these with `uri` as a plain
                    // string, so upstream's `isinstance(Path)` guard leaves
                    // them (see `m3u_delete_oracle.README.md`'s replay rules).
                    uri: uri.as_str().expect("a uri").to_owned(),
                    uri_is_path: false,
                    is_added: false,
                })
                .collect();

            lists.push(DeleteList {
                id: list["lid"].as_i64().expect("lid"),
                items,
            });
        }

        let confirm_answers = input["confirm_answers"]
            .as_array()
            .expect("confirm_answers")
            .iter()
            .map(|answer| answer.as_bool().expect("a boolean"))
            .collect();

        let trash_results = input["trash_results"]
            .as_array()
            .expect("trash_results")
            .iter()
            .map(|answer| answer.as_bool().expect("a boolean"))
            .collect();

        Self {
            blocks,
            active_id,
            lists,
            is_deleting: input["start_deleting"].as_bool().unwrap_or(false),
            default_exists: input["default_exists"].as_bool().unwrap_or(true),
            confirm_answers,
            trash_results,
            events: Vec::new(),
            trash_calls: Vec::new(),
            permanent_calls: 0,
            bookmark_forget_calls: 0,
            notices: Vec::new(),
            prompts: Vec::new(),
        }
    }

    fn settings(&self, input: &Value) -> DeleteSettings {
        let mode = input["settings"]["player/delete_mode"]
            .as_str()
            .expect("delete_mode");
        let mode = DeleteMode::parse(mode)
            .unwrap_or_else(|| panic!("unknown delete_mode {mode:?}"));

        DeleteSettings {
            mode,
            ask_before_delete: input["settings"]["player/ask_before_delete"]
                .as_bool()
                .unwrap_or(ASK_BEFORE_DELETE_DEFAULT),
        }
    }

    fn list_uris(&self) -> Vec<Vec<String>> {
        self.lists
            .iter()
            .map(|list| list.items.iter().map(|item| item.uri.clone()).collect())
            .collect()
    }
}

impl TrashFlowPorts for FakeWorld {
    fn is_deleting(&self) -> bool {
        self.is_deleting
    }

    fn active_block(&self) -> Option<DeleteBlock> {
        let id = self.active_id.as_ref()?;
        self.blocks.iter().find(|block| &block.id == id).cloned()
    }

    fn blocks(&self) -> Vec<DeleteBlock> {
        self.blocks.clone()
    }

    fn is_list_path(&self, uri: &str) -> bool {
        player_core::media_lists::is_list_path(uri)
    }

    fn file_exists(&self, _path: &str) -> bool {
        self.default_exists
    }

    fn confirm(&mut self, file_name: &str) -> bool {
        self.prompts.push(file_name.to_owned());
        self.confirm_answers.pop_front().unwrap_or(false)
    }

    fn release(&mut self, block_id: &str) {
        self.events.push(FlowEvent {
            event: "release",
            block_id: block_id.to_owned(),
        });
    }

    fn reload(&mut self, block_id: &str) {
        self.events.push(FlowEvent {
            event: "reload",
            block_id: block_id.to_owned(),
        });
    }

    fn go_on_from_deleted(&mut self, block_id: &str) {
        self.events.push(FlowEvent {
            event: "go_on",
            block_id: block_id.to_owned(),
        });
    }

    fn trash(&mut self, path: &str) -> Result<(), String> {
        self.trash_calls.push(path.to_owned());

        if self.trash_results.pop_front().unwrap_or(false) {
            Ok(())
        } else {
            Err("The operation couldn't be completed. (NSFileWriteUnknownErrorDomain error 4.)"
                .to_owned())
        }
    }

    fn notice(&mut self, message: &str) {
        self.notices.push(message.to_owned());
    }

    fn remove_from_lists(&mut self, file_key: &str) -> usize {
        remove_items_matching_key(&mut self.lists, file_key)
    }

    fn forget_bookmarks(&mut self, _file_key: &str) -> usize {
        self.bookmark_forget_calls += 1;
        0
    }
}

/// Removal by an already-computed key (the flow computes it from the path).
fn remove_items_matching_key(lists: &mut [DeleteList], key: &str) -> usize {
    let mut removed = 0;

    for list in lists {
        let before = list.items.len();
        list.items
            .retain(|item| !(item.uri_is_path && player_core::bookmarks::file_key(&item.uri) == key));
        removed += before - list.items.len();
    }

    removed
}

/// The single oracle case that needs a real folder to exist on disk.
struct OracleDirectory {
    created: bool,
}

impl OracleDirectory {
    fn for_case(label: &str) -> Self {
        if label != "directory_path_on_tmp" {
            return Self { created: false };
        }

        let path = PathBuf::from(ORACLE_DIR_FIXTURE);

        if path.is_dir() {
            return Self { created: false };
        }

        std::fs::create_dir_all(&path).expect("the oracle's fixture directory");
        Self { created: true }
    }
}

impl Drop for OracleDirectory {
    fn drop(&mut self) {
        if !self.created {
            return;
        }

        let path = PathBuf::from(ORACLE_DIR_FIXTURE);
        let _ = std::fs::remove_dir(&path);
        if let Some(parent) = path.parent() {
            let _ = std::fs::remove_dir(parent);
        }
    }
}

fn events_value(events: &[FlowEvent]) -> Value {
    Value::Array(
        events
            .iter()
            .map(|event| serde_json::json!({"event": event.event, "block_id": event.block_id}))
            .collect(),
    )
}

/// The whole bucket, case by case, against the production flow.
#[test]
fn delete_cases_replay() {
    let oracle = oracle();
    let cases = oracle["buckets"]["delete_cases"]
        .as_array()
        .expect("delete_cases");

    assert_eq!(cases.len(), 444, "the pinned delete_cases count");

    let mut deletable_cases = 0;
    let mut trash_success = 0;
    let mut blocked = 0;

    for case in cases {
        let label = case["label"].as_str().expect("label");
        let input = &case["input"];
        let expected = &case["expected_nativeplayer"];
        let upstream = &case["expected_upstream"];

        let _dir = OracleDirectory::for_case(label);

        let mut world = FakeWorld::from_input(input);
        let settings = world.settings(input);

        let deletable = is_active_deletable(&world);

        assert_eq!(
            deletable,
            upstream["is_active_deletable_initial"].as_bool().expect("deletable"),
            "{label}: the predicate"
        );

        let outcome = execute_trash_flow(&mut world, settings);

        assert_eq!(
            outcome.deletion_attempted,
            expected["deletion_attempted"].as_bool().expect("attempted"),
            "{label}: deletion_attempted"
        );
        assert_eq!(
            outcome.file_trashed,
            expected["file_trashed"].as_bool().expect("trashed"),
            "{label}: file_trashed"
        );
        assert_eq!(
            outcome.notice.is_some(),
            expected["notice_nonempty"].as_bool().expect("notice"),
            "{label}: notice_nonempty ({:?})",
            outcome.notice
        );
        assert_eq!(
            events_value(&outcome.events),
            expected["expected_events"],
            "{label}: the cells' events"
        );
        let expected_lists: Vec<Vec<String>> = expected["expected_lists_final"]
            .as_array()
            .expect("lists")
            .iter()
            .map(|list| {
                list.as_array()
                    .expect("a list")
                    .iter()
                    .map(|uri| uri.as_str().expect("a uri").to_owned())
                    .collect::<Vec<_>>()
            })
            .collect();

        assert_eq!(
            world.list_uris(),
            expected_lists,
            "{label}: the lists at the end"
        );

        // The Issue #29 contract, every case.
        assert_eq!(expected["never_calls_unlink"], true, "{label}");
        assert_eq!(expected["executes_permanent_delete"], false, "{label}");
        assert_eq!(world.permanent_calls, 0, "{label}: no permanent delete");
        // "Retained" is the oracle's `bool(path)` — whether there was a file
        // at all whose bookmarks could be touched. Either way the port is
        // never called.
        assert_eq!(
            expected["bookmarks_retained_for_file_key"].as_bool().expect("retained"),
            {
                let active = input["blocks"]
                    .as_array()
                    .expect("blocks")
                    .iter()
                    .find(|block| block["is_active"].as_bool().unwrap_or(false));
                active.is_some_and(|block| !block["video_params"].is_null())
            },
            "{label}: the oracle's retained flag"
        );
        assert_eq!(
            world.bookmark_forget_calls, 0,
            "{label}: the bookmark port is never called"
        );
        assert_eq!(outcome.bookmark_removals, 0, "{label}");
        assert_eq!(outcome.permanent_deletions, 0, "{label}");

        // The move is only ever asked for when one was attempted, and only for
        // the active cell's file.
        if outcome.deletion_attempted {
            assert_eq!(world.trash_calls.len(), 1, "{label}: one move asked for");
        } else {
            assert!(world.trash_calls.is_empty(), "{label}: no move asked for");
        }

        if deletable {
            deletable_cases += 1;
        }
        if outcome.file_trashed {
            trash_success += 1;
        } else {
            blocked += 1;
        }
    }

    assert_eq!(deletable_cases, 320, "the pinned deletable cases");
    assert_eq!(trash_success, 129, "the pinned trash successes");
    assert_eq!(blocked, 315, "the pinned blocked cases");
    assert_eq!(oracle["non_vacuity"]["delete_native_trash_success"], 129);
    assert_eq!(oracle["non_vacuity"]["delete_native_blocked_no_trash"], 315);

    // `delete_upstream_prompts_nonempty` counts the oracle's own recorded
    // prompts; recompute it from the data so the metric cannot go stale.
    let prompts = cases
        .iter()
        .filter(|case| {
            case["expected_upstream"]["prompts"]
                .as_array()
                .is_some_and(|prompts| !prompts.is_empty())
        })
        .count();

    assert_eq!(prompts, 227, "the pinned prompt cases");
    assert_eq!(oracle["non_vacuity"]["delete_upstream_prompts_nonempty"], 227);
}

/// The move is only ever attempted in Trash mode and with a confirmation; a
/// stored `permanent` mode is refused with a clear notice and nothing is
/// released.
#[test]
fn permanent_mode_is_refused_with_a_notice() {
    let mut world = FakeWorld {
        blocks: vec![local_block("c1", "/tmp/np-i29-a.mp4")],
        active_id: Some("c1".to_owned()),
        lists: Vec::new(),
        is_deleting: false,
        default_exists: true,
        confirm_answers: VecDeque::from(vec![true]),
        trash_results: VecDeque::from(vec![true]),
        events: Vec::new(),
        trash_calls: Vec::new(),
        permanent_calls: 0,
        bookmark_forget_calls: 0,
        notices: Vec::new(),
        prompts: Vec::new(),
    };

    let outcome = execute_trash_flow(
        &mut world,
        DeleteSettings {
            mode: DeleteMode::Permanent,
            ask_before_delete: true,
        },
    );

    assert_eq!(outcome.deletion_attempted, false);
    assert_eq!(outcome.file_trashed, false);
    assert_eq!(outcome.notice.as_deref(), Some(PERMANENT_BLOCKED_NOTICE));
    assert!(world.events.is_empty(), "nothing was released");
    assert!(world.trash_calls.is_empty(), "nothing was moved");
    assert!(world.prompts.is_empty(), "nobody was asked a delete question");
    assert_eq!(world.notices, vec![PERMANENT_BLOCKED_NOTICE.to_owned()]);
}

/// Cancelling the confirmation leaves the file, the cells and the lists alone.
#[test]
fn a_cancelled_confirmation_does_nothing() {
    let mut world = FakeWorld {
        blocks: vec![local_block("c1", "/tmp/np-i29-a.mp4")],
        active_id: Some("c1".to_owned()),
        lists: vec![DeleteList {
            id: 1,
            items: vec![DeleteListItem {
                uri: "/tmp/np-i29-a.mp4".to_owned(),
                uri_is_path: true,
                is_added: false,
            }],
        }],
        is_deleting: false,
        default_exists: true,
        confirm_answers: VecDeque::from(vec![false]),
        trash_results: VecDeque::from(vec![true]),
        events: Vec::new(),
        trash_calls: Vec::new(),
        permanent_calls: 0,
        bookmark_forget_calls: 0,
        notices: Vec::new(),
        prompts: Vec::new(),
    };

    let outcome = execute_trash_flow(&mut world, DeleteSettings::default());

    assert_eq!(outcome.deletion_attempted, false);
    assert!(world.events.is_empty());
    assert!(world.trash_calls.is_empty());
    assert_eq!(world.list_uris(), vec![vec!["/tmp/np-i29-a.mp4".to_owned()]]);
}

/// A failed move reloads the released cells, keeps the lists and says why.
#[test]
fn a_failed_move_reloads_and_never_deletes_permanently() {
    let mut world = FakeWorld {
        blocks: vec![local_block("c1", "/tmp/np-i29-a.mp4")],
        active_id: Some("c1".to_owned()),
        lists: vec![DeleteList {
            id: 1,
            items: vec![DeleteListItem {
                uri: "/tmp/np-i29-a.mp4".to_owned(),
                uri_is_path: true,
                is_added: false,
            }],
        }],
        is_deleting: false,
        default_exists: true,
        confirm_answers: VecDeque::from(vec![true]),
        trash_results: VecDeque::from(vec![false]),
        events: Vec::new(),
        trash_calls: Vec::new(),
        permanent_calls: 0,
        bookmark_forget_calls: 0,
        notices: Vec::new(),
        prompts: Vec::new(),
    };

    let outcome = execute_trash_flow(&mut world, DeleteSettings::default());

    assert_eq!(outcome.deletion_attempted, true);
    assert_eq!(outcome.file_trashed, false);
    assert_eq!(
        events_value(&outcome.events),
        serde_json::json!([
            {"event": "release", "block_id": "c1"},
            {"event": "reload", "block_id": "c1"},
        ])
    );

    let notice = outcome.notice.expect("a notice");
    assert!(notice.contains("np-i29-a.mp4"), "{notice}");
    assert!(notice.contains("error 4"), "{notice}");
    assert_eq!(world.list_uris(), vec![vec!["/tmp/np-i29-a.mp4".to_owned()]]);
    assert_eq!(world.permanent_calls, 0);
}

/// Every occurrence of a path-URI item is taken off every list, duplicates
/// included — the rule the oracle's string-URI lists cannot exercise.
#[test]
fn path_uris_are_removed_from_every_list() {
    let mut lists = vec![
        DeleteList {
            id: 1,
            items: vec![
                path_item("/tmp/media/a.mp4"),
                path_item("/tmp/media/b.mp4"),
                path_item("/tmp/media/a.mp4"),
            ],
        },
        DeleteList {
            id: 2,
            items: vec![path_item("/tmp/media/other.mp4"), path_item("/tmp/media/a.mp4")],
        },
    ];

    let removed = remove_items_matching(&mut lists, "/tmp/media/a.mp4");

    assert_eq!(removed, 3);
    assert_eq!(lists[0].items.len(), 1);
    assert_eq!(lists[0].items[0].uri, "/tmp/media/b.mp4");
    assert_eq!(lists[1].items.len(), 1);
    assert_eq!(lists[1].items[0].uri, "/tmp/media/other.mp4");
}

/// After the file is gone the cell goes on to the item that took its place;
/// with nothing after it the cell closes (never reopening the deleted file);
/// and the stale guard leaves a cell the viewer reloaded alone.
#[test]
fn go_on_from_deleted_advances_or_closes_and_ignores_a_stale_cell() {
    let items: Vec<String> = ["a", "b", "c"]
        .iter()
        .map(|name| format!("/tmp/{name}.mp4"))
        .collect();

    assert_eq!(
        go_on_from_deleted(&items, Some(0), "/tmp/a.mp4", false),
        GoOnOutcome::Next("/tmp/b.mp4".to_owned())
    );
    assert_eq!(
        go_on_from_deleted(&items, Some(1), "/tmp/b.mp4", false),
        GoOnOutcome::Next("/tmp/c.mp4".to_owned())
    );
    assert_eq!(
        go_on_from_deleted(&items, Some(2), "/tmp/c.mp4", false),
        GoOnOutcome::Closed
    );
    assert_eq!(
        go_on_from_deleted(&["/tmp/a.mp4".to_owned()], Some(0), "/tmp/a.mp4", false),
        GoOnOutcome::Closed
    );
    // The viewer loaded another file meanwhile: nothing happens.
    assert_eq!(
        go_on_from_deleted(&items, Some(0), "/tmp/a.mp4", true),
        GoOnOutcome::Stale
    );
}

/// The settings' two values are upstream's exactly, and the defaults are the
/// ones the schema stores.
#[test]
fn delete_mode_follows_upstream() {
    assert_eq!(DeleteMode::default().as_str(), DELETE_MODE_DEFAULT);
    assert_eq!(DELETE_MODE_DEFAULT, "trash");
    assert_eq!(ASK_BEFORE_DELETE_DEFAULT, true);

    assert_eq!(DeleteMode::parse("trash"), Some(DeleteMode::Trash));
    assert_eq!(DeleteMode::parse("permanent"), Some(DeleteMode::Permanent));
    assert_eq!(DeleteMode::parse("disabled"), None, "there is no disabled mode");
    assert_eq!(DeleteMode::Trash.as_str(), "trash");
    assert_eq!(DeleteMode::Permanent.as_str(), "permanent");
}

/// No production source of this module can delete a file: the only removal
/// token allowed is the Trash call itself, and these are all absent.
#[test]
fn no_production_source_deletes_a_file() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/media_lists");

    let forbidden = [
        "remove_file",
        "unlink(",
        "removeItemAtURL",
        "removeItemAtPath",
        "fs::remove",
        "remove_dir_all",
    ];

    let mut scanned = 0;

    for entry in std::fs::read_dir(&root).expect("the module's sources") {
        let path = entry.expect("an entry").path();

        if path.extension().and_then(|ext| ext.to_str()) != Some("rs") {
            continue;
        }

        let source = std::fs::read_to_string(&path).expect("a Rust source");
        // Comments talk about what is forbidden; code must not do it.
        let code: String = source
            .lines()
            .map(|line| line.split("//").next().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n");

        for token in forbidden {
            assert!(
                !code.contains(token),
                "{}: production code contains {token:?}",
                path.display()
            );
        }

        scanned += 1;
    }

    assert!(scanned >= 6, "every module source was scanned ({scanned})");
}

/// The UI half of the same guard: the view, the controllers and their ports
/// have no file-deleting API at all, so "Remove from List" cannot reach the
/// disk and nothing can bypass the Trash.
#[test]
fn no_ui_source_deletes_a_file() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../src/features/libraryTools");

    let forbidden = [
        "remove_file",
        "unlink(",
        "rmSync",
        "unlinkSync",
        "node:fs",
        "removeItemAtURL",
    ];

    let mut scanned = 0;

    for entry in std::fs::read_dir(&root).expect("the feature's sources") {
        let path = entry.expect("an entry").path();

        let is_source = path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension == "ts" || extension == "tsx");

        if !is_source {
            continue;
        }

        let source = std::fs::read_to_string(&path).expect("a TS source");

        // Strip `//` and `/* … */` comments: prose may name what code must not.
        let mut code = String::new();
        let mut in_block = false;

        for line in source.lines() {
            let mut rest = line;

            while !rest.is_empty() {
                if in_block {
                    match rest.find("*/") {
                        Some(index) => {
                            rest = &rest[index + 2..];
                            in_block = false;
                        }
                        None => rest = "",
                    }
                } else {
                    match rest.find("/*") {
                        Some(index) => {
                            code.push_str(&rest[..index]);
                            code.push('\n');
                            rest = &rest[index + 2..];
                            in_block = true;
                        }
                        None => {
                            let cut = rest.find("//").unwrap_or(rest.len());
                            code.push_str(&rest[..cut]);
                            code.push('\n');
                            rest = "";
                        }
                    }
                }
            }
        }

        for token in forbidden {
            assert!(
                !code.contains(token),
                "{}: UI code contains {token:?}",
                path.display()
            );
        }

        scanned += 1;
    }

    assert!(scanned >= 8, "every feature source was scanned ({scanned})");
}

fn local_block(id: &str, uri: &str) -> DeleteBlock {
    DeleteBlock {
        id: id.to_owned(),
        is_active: true,
        is_local_file: true,
        video_params: Some(DeleteVideoParams {
            uri: uri.to_owned(),
            uri_is_path: true,
            read_as_list: false,
        }),
        played_uri: None,
    }
}

fn path_item(uri: &str) -> DeleteListItem {
    DeleteListItem {
        uri: uri.to_owned(),
        uri_is_path: true,
        is_added: false,
    }
}
