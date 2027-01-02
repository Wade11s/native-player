//! What happens to files, folders and links handed to the app: the pure
//! placement planner behind `Library.intakePaths`, and the sync path the
//! shell's menus, drop target, `openFiles` and command line all go through
//! (SPEC §10.2, §10.3, §10.5).
//!
//! # AddMode, exactly as upstream
//!
//! `gridplayer/utils/media_import.py:333` (`plan_cells`) and
//! `add_videos.py:943` (`_add_mode`) decide how many cells things get:
//!
//! | mode | cells |
//! | --- | --- |
//! | `cell_each` | one cell per thing added: a file, or a folder playing as a list |
//! | `cell_per_file` | one cell per **file**: a folder becomes one cell per file in it |
//! | `one_cell` | one cell for everything, playing as a list |
//! | `ask` | the viewer is asked; the plan reports `intent: "ask"` |
//!
//! The default is `cell_each` (`gridplayer/settings.py:233`,
//! `playlist/add_mode`). `ask` is never modal in an automated flow: the plan
//! carries the options upstream would offer (`choices_for`) **and** the
//! `cell_each` placements to apply when nobody is there to answer — the
//! documented deterministic default.
//!
//! A folder dropped is read **recursively** (`media_import.py:163`,
//! `folder_list(..., is_recursive=True)`) and keeps every media kind
//! (`list_kinds`: `same` is every kind for a list read from a folder), and it
//! plays in the cell it was dropped on as a list. `open_as_separate_cells`
//! is the "each video in its own cell" override: the folder's files are then
//! spread over cells one by one.
//!
//! # Drop action
//!
//! `playlist/drop_action_external` defaults to `insert` and
//! `playlist/drop_action_internal` to `insert` (`settings.py:231-232`), read
//! through `drag_n_drop.py:451` (`_is_replace`, with the user's switch
//! modifier). `insert` puts the new video in a cell of its own and leaves the
//! target alone; `replace` puts it in the target cell's place.
//!
//! # Links
//!
//! A streaming URL (`http://`, `https://`, `rtsp://`, …) is **never** handed
//! to mpv (SPEC §2.2, §5.6): it is reported as a rejection with the exact
//! [`STREAMING_UNSUPPORTED_MESSAGE`] notice, and every valid local file
//! beside it is still placed — a partial intake succeeds. A `.strm` file
//! (one line holding one link, `params/extensions.py`) is read, which costs
//! one small read: a link in it is rejected the same way, a local path in it
//! is placed as that path.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::playlist::enums::{AddMode, DropAction};

use super::extensions::{is_strm_file_name, media_kind};
use super::scan::{ScanRules, scan_folder};

/// The code of the notice a streaming URL gets.
pub const STREAMING_UNSUPPORTED_CODE: &str = "streaming-unsupported";

/// What the app says about a streaming URL — the exact wording the shell
/// shows (never a modal dialog).
pub const STREAMING_UNSUPPORTED_MESSAGE: &str =
    "Streaming URLs are not supported in this version — local video files only.";

/// The most of a `.strm` file that is read: one line and some slack.
const STRM_READ_LIMIT: u64 = 64 * 1024;

/// One thing handed to the intake: a file, a folder read as a list, or
/// something refused before it reaches a cell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum IntakeGroup {
    /// A file to play in a cell.
    File {
        /// Its absolute path.
        path: String,
        /// A title the caller gave it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
    },
    /// A folder, read as a list of the media files in it and under it.
    FolderList {
        /// The folder.
        root: String,
        /// What the list is called (the folder's name).
        name: String,
        /// The files found, in play order.
        items: Vec<String>,
        /// The scan hit `folder_max_entries`.
        is_truncated: bool,
        /// The warning to show when it did.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        warning: Option<String>,
    },
    /// Something the intake refuses, with the notice to show.
    Rejected {
        /// What was handed over, as it was.
        input: String,
        /// A stable code (`streaming-unsupported`, `strm-unsupported`, …).
        code: String,
        /// What to say about it.
        message: String,
    },
}

impl IntakeGroup {
    /// How many files the group contributes.
    pub fn file_count(&self) -> usize {
        match self {
            Self::File { .. } => 1,
            Self::FolderList { items, .. } => items.len(),
            Self::Rejected { .. } => 0,
        }
    }
}

/// A path the intake could not use, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedPath {
    /// What was handed over.
    pub path: String,
    /// Why it was skipped (`not found`, `no media files`, …).
    pub reason: String,
}

/// A notice the shell shows (never blocking).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntakeNotice {
    /// `"warning"` or `"info"`.
    pub severity: String,
    /// A stable code.
    pub code: String,
    /// What to say.
    pub message: String,
    /// The inputs it is about.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rejected: Vec<String>,
}

/// One cell's worth of placement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedItem {
    /// The cell to put it in: the target cell when the caller gave one,
    /// `null` for "a new cell".
    pub cell_id: Option<String>,
    /// Whether the target cell's video is replaced (drop action `replace`).
    pub replaces_target: bool,
    /// The path to play (never a streaming URL).
    pub uri: String,
    /// The name to show.
    pub title: String,
    /// `video`, `audio` or `picture`.
    pub kind: String,
    /// Whether this cell plays a **list** it starts at `list_index`.
    pub is_list: bool,
    /// Where on that list it starts.
    pub list_index: i64,
    /// The group it came from.
    pub group_index: usize,
}

/// What the plan is for: apply it, or ask the viewer first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanIntent {
    /// The placements are what happens.
    Apply,
    /// Upstream would ask the viewer; the placements are the deterministic
    /// (`cell_each`) answer for an automated flow.
    Ask,
}

/// The intake plan: what goes where, and what to say about what did not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntakePlan {
    /// The cells to fill, in order.
    pub placements: Vec<PlannedItem>,
    /// What the caller should do with it.
    pub intent: PlanIntent,
    /// The modes upstream would offer with `ask` (`choices_for`).
    pub options: Vec<String>,
    /// What could not be used.
    pub skipped: Vec<SkippedPath>,
    /// What to tell the user.
    pub notices: Vec<IntakeNotice>,
    /// Whether anything at all was placed.
    pub is_empty: bool,
}

/// How an intake was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntakeOptions {
    /// The cell the things were dropped on (or the active cell), when there
    /// is one.
    pub target_cell_id: Option<String>,
    /// The playlist's add mode (`playlist/add_mode`, `cell_each` by default).
    pub mode: AddMode,
    /// The drop action (`playlist/drop_action_external` for a drop from
    /// outside, `insert` by default).
    pub drop_action: DropAction,
    /// "Open as separate cells": a folder becomes one cell per file.
    pub open_as_separate_cells: bool,
    /// The place a list starts at.
    pub start_index: i64,
}

impl Default for IntakeOptions {
    fn default() -> Self {
        Self {
            target_cell_id: None,
            mode: AddMode::CellEach,
            drop_action: DropAction::Insert,
            open_as_separate_cells: false,
            start_index: 0,
        }
    }
}

/// Classify one input without touching the filesystem: a link is a link.
pub fn classify_input(input: &str) -> Option<IntakeGroup> {
    let trimmed = input.trim();

    if trimmed.is_empty() {
        return None;
    }

    if is_streaming_url(trimmed) {
        return Some(IntakeGroup::Rejected {
            input: trimmed.to_owned(),
            code: STREAMING_UNSUPPORTED_CODE.to_owned(),
            message: STREAMING_UNSUPPORTED_MESSAGE.to_owned(),
        });
    }

    None
}

/// Whether a URI names a network resource (upstream `is_url`:
/// `^[a-z]+://`, plus the codecs mpv would otherwise try to open).
pub fn is_streaming_url(uri: &str) -> bool {
    let lower = uri.to_ascii_lowercase();
    if let Some((scheme, _)) = lower.split_once("://") {
        if scheme != "file" {
            return true;
        }
    }
    // `webloc` files are plist documents holding a URL, never media.
    lower.ends_with(".webloc")
}

/// Resolve raw inputs against the filesystem, then plan.
///
/// This is where the shell's drop, open panel, `openFiles` and command line
/// all land: one function, one behavior, one set of notices.
pub fn plan_paths(paths: &[String], options: &IntakeOptions) -> IntakePlan {
    let rules = ScanRules::default();
    let mut groups: Vec<IntakeGroup> = Vec::new();
    let mut skipped: Vec<SkippedPath> = Vec::new();

    for input in paths {
        let trimmed = input.trim();

        if trimmed.is_empty() {
            continue;
        }

        if let Some(rejected) = classify_input(trimmed) {
            groups.push(rejected);
            continue;
        }

        let path = Path::new(trimmed);

        if is_strm_file_name(trimmed) {
            match read_strm_target(path) {
                Ok(target) if is_streaming_url(&target) => groups.push(IntakeGroup::Rejected {
                    input: trimmed.to_owned(),
                    code: STREAMING_UNSUPPORTED_CODE.to_owned(),
                    message: STREAMING_UNSUPPORTED_MESSAGE.to_owned(),
                }),
                Ok(target) => {
                    if Path::new(&target).is_file() {
                        groups.push(IntakeGroup::File {
                            path: target,
                            title: None,
                        });
                    } else {
                        skipped.push(SkippedPath {
                            path: trimmed.to_owned(),
                            reason: "the path in the .strm file is not there".to_owned(),
                        });
                    }
                }
                Err(reason) => skipped.push(SkippedPath {
                    path: trimmed.to_owned(),
                    reason,
                }),
            }
            continue;
        }

        if path.is_dir() {
            // A folder is read recursively and keeps every media kind: what a
            // folder drop does upstream (`folder_list`'s `is_recursive=True`,
            // `list_kinds`).
            let scan = scan_folder(path, true, rules);

            if scan.files.is_empty() {
                skipped.push(SkippedPath {
                    path: trimmed.to_owned(),
                    reason: "no media files".to_owned(),
                });
                continue;
            }

            groups.push(IntakeGroup::FolderList {
                root: path.to_string_lossy().into_owned(),
                name: path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| trimmed.to_owned()),
                items: scan
                    .files
                    .iter()
                    .map(|file| file.to_string_lossy().into_owned())
                    .collect(),
                is_truncated: scan.is_truncated,
                warning: scan.truncation_notice(rules),
            });
            continue;
        }

        if path.is_file() {
            groups.push(IntakeGroup::File {
                path: path.to_string_lossy().into_owned(),
                title: None,
            });
            continue;
        }

        skipped.push(SkippedPath {
            path: trimmed.to_owned(),
            reason: "not found".to_owned(),
        });
    }

    let mut plan = plan_groups(&groups, options);
    plan.skipped.extend(skipped);
    plan
}

/// Read the one link a `.strm` file holds.
fn read_strm_target(path: &Path) -> Result<String, String> {
    use std::io::Read;

    let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    let mut text = String::new();
    file.take(STRM_READ_LIMIT)
        .read_to_string(&mut text)
        .map_err(|error| error.to_string())?;

    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| "the .strm file is empty".to_owned())
}

/// The pure planner: what each group becomes.
pub fn plan_groups(groups: &[IntakeGroup], options: &IntakeOptions) -> IntakePlan {
    let mut notices: Vec<IntakeNotice> = Vec::new();
    let mut rejected: Vec<String> = Vec::new();

    for group in groups {
        match group {
            IntakeGroup::Rejected {
                input,
                code,
                message,
            } => {
                if code == STREAMING_UNSUPPORTED_CODE {
                    rejected.push(input.clone());
                } else {
                    notices.push(IntakeNotice {
                        severity: "warning".to_owned(),
                        code: code.clone(),
                        message: message.clone(),
                        rejected: vec![input.clone()],
                    });
                }
            }
            IntakeGroup::FolderList {
                is_truncated,
                warning,
                ..
            } => {
                if *is_truncated {
                    notices.push(IntakeNotice {
                        severity: "info".to_owned(),
                        code: "folder-truncated".to_owned(),
                        message: warning.clone().unwrap_or_else(|| {
                            "Stopped looking after the folder's entry limit".to_owned()
                        }),
                        rejected: Vec::new(),
                    });
                }
            }
            IntakeGroup::File { .. } => {}
        }
    }

    if !rejected.is_empty() {
        notices.insert(
            0,
            IntakeNotice {
                severity: "warning".to_owned(),
                code: STREAMING_UNSUPPORTED_CODE.to_owned(),
                message: STREAMING_UNSUPPORTED_MESSAGE.to_owned(),
                rejected,
            },
        );
    }

    let playable: Vec<usize> = groups
        .iter()
        .enumerate()
        .filter(|(_, group)| !matches!(group, IntakeGroup::Rejected { .. }))
        .map(|(index, _)| index)
        .collect();

    let choices = choices_for(groups);
    let intent = if options.mode == AddMode::Ask {
        PlanIntent::Ask
    } else {
        PlanIntent::Apply
    };

    // `ask` applies `cell_each` when nobody answers (documented default).
    let mode = if options.mode == AddMode::Ask {
        AddMode::CellEach
    } else {
        options.mode
    };

    // The cells to fill, in order: the group each came from, the file that
    // loads, the name shown, whether the cell plays a list, and where on it
    // it starts.
    let mut sequence: Vec<(usize, String, String, bool, i64)> = Vec::new();

    match mode {
        AddMode::OneCell => {
            let items: Vec<(usize, String, String)> = playable
                .iter()
                .flat_map(|index| {
                    group_items(&groups[*index])
                        .into_iter()
                        .map(move |(uri, title)| (*index, uri, title))
                })
                .collect();

            if let Some((group_index, uri, title)) = items.first().cloned() {
                if items.len() == 1
                    && !matches!(groups[group_index], IntakeGroup::FolderList { .. })
                {
                    sequence.push((group_index, uri, title, false, 0));
                } else {
                    let name = joint_name(groups, &playable);
                    sequence.push((
                        group_index,
                        uri,
                        if name.is_empty() { title } else { name },
                        items.len() > 1,
                        options.start_index.max(0),
                    ));
                }
            }
        }
        AddMode::CellPerFile | AddMode::CellEach => {
            let separate_folders = options.open_as_separate_cells || mode == AddMode::CellPerFile;

            for group_index in &playable {
                match &groups[*group_index] {
                    IntakeGroup::FolderList { items, name, .. } => {
                        if separate_folders {
                            for item in items {
                                sequence.push((
                                    *group_index,
                                    item.clone(),
                                    file_title(item),
                                    false,
                                    0,
                                ));
                            }
                        } else if let Some(first) = items.first() {
                            sequence.push((
                                *group_index,
                                first.clone(),
                                name.clone(),
                                items.len() > 1,
                                options.start_index.max(0),
                            ));
                        }
                    }
                    IntakeGroup::File { path, title } => {
                        sequence.push((
                            *group_index,
                            path.clone(),
                            title.clone().unwrap_or_else(|| file_title(path)),
                            false,
                            0,
                        ));
                    }
                    IntakeGroup::Rejected { .. } => {}
                }
            }
        }
        AddMode::Ask => unreachable!("`ask` is planned as `cell_each`"),
    }

    // Which cell each placement goes in. One thing alone keeps the cell it
    // was dropped on; several take cells of their own, except that a
    // `replace` drop puts the first in the target's place.
    let single = sequence.len() == 1;
    let mut placements: Vec<PlannedItem> = Vec::new();

    for (position, (group_index, uri, title, is_list, list_index)) in
        sequence.into_iter().enumerate()
    {
        let keeps_target = options.target_cell_id.is_some()
            && (single || (position == 0 && options.drop_action == DropAction::Replace));

        let kind = Path::new(&uri)
            .file_name()
            .map(|name| media_kind(&name.to_string_lossy()).as_str().to_owned())
            .unwrap_or_else(|| media_kind(&uri).as_str().to_owned());

        placements.push(PlannedItem {
            cell_id: keeps_target
                .then(|| options.target_cell_id.clone())
                .flatten(),
            replaces_target: keeps_target && options.drop_action == DropAction::Replace,
            uri,
            title,
            kind,
            is_list,
            list_index,
            group_index,
        });
    }

    let is_empty = placements.is_empty();

    IntakePlan {
        placements,
        intent,
        options: choices
            .iter()
            .map(|mode| mode.as_str().to_owned())
            .collect(),
        skipped: Vec::new(),
        notices,
        is_empty,
    }
}

/// A group's files, with the title each is shown by.
fn group_items(group: &IntakeGroup) -> Vec<(String, String)> {
    match group {
        IntakeGroup::File { path, title } => vec![(
            path.clone(),
            title.clone().unwrap_or_else(|| file_title(path)),
        )],
        IntakeGroup::FolderList { items, .. } => items
            .iter()
            .map(|item| (item.clone(), file_title(item)))
            .collect(),
        IntakeGroup::Rejected { .. } => Vec::new(),
    }
}

/// A file's name without its extension — what a cell shows for it when the
/// list has no title of its own.
fn file_title(path: &str) -> String {
    Path::new(path)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_owned())
}

/// The name of a list made of several things: the folder the first of them
/// is in, as upstream's `_joint_name` does.
fn joint_name(groups: &[IntakeGroup], playable: &[usize]) -> String {
    let Some(first) = playable.first() else {
        return String::new();
    };

    match &groups[*first] {
        IntakeGroup::FolderList { name, .. } => name.clone(),
        IntakeGroup::File { path, .. } => Path::new(path)
            .parent()
            .and_then(|parent| parent.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        IntakeGroup::Rejected { .. } => String::new(),
    }
}

/// The ways of putting the groups into cells that come out different —
/// upstream `choices_for`.
pub fn choices_for(groups: &[IntakeGroup]) -> Vec<AddMode> {
    let mut choices = vec![AddMode::CellEach];

    if groups.len() > 1 {
        choices.push(AddMode::OneCell);
    }

    if groups
        .iter()
        .any(|group| matches!(group, IntakeGroup::FolderList { items, .. } if items.len() > 1))
    {
        choices.push(AddMode::CellPerFile);
    }

    choices
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str) -> IntakeGroup {
        IntakeGroup::File {
            path: path.to_owned(),
            title: None,
        }
    }

    fn folder(root: &str, items: &[&str]) -> IntakeGroup {
        IntakeGroup::FolderList {
            root: root.to_owned(),
            name: "clips".to_owned(),
            items: items.iter().map(|item| (*item).to_owned()).collect(),
            is_truncated: false,
            warning: None,
        }
    }

    #[test]
    fn cell_each_gives_one_cell_per_thing() {
        let groups = [
            file("/v/a.mp4"),
            file("/v/b.mp4"),
            folder("/v/clips", &["/v/clips/1.mp4", "/v/clips/2.mp4"]),
        ];
        let plan = plan_groups(&groups, &IntakeOptions::default());

        assert_eq!(plan.placements.len(), 3);
        assert_eq!(plan.intent, PlanIntent::Apply);
        assert!(!plan.placements[0].is_list, "a file plays on its own");
        assert!(plan.placements[2].is_list, "a folder plays as a list");
        assert_eq!(plan.placements[2].uri, "/v/clips/1.mp4");
    }

    #[test]
    fn cell_per_file_gives_one_cell_per_file() {
        let groups = [
            folder("/v/clips", &["/v/clips/1.mp4", "/v/clips/2.mp4"]),
            file("/v/a.mp4"),
        ];
        let options = IntakeOptions {
            mode: AddMode::CellPerFile,
            ..IntakeOptions::default()
        };

        let plan = plan_groups(&groups, &options);
        assert_eq!(plan.placements.len(), 3);
        assert!(plan.placements.iter().all(|placement| !placement.is_list));
    }

    #[test]
    fn one_cell_puts_everything_in_one_cell_as_a_list() {
        let groups = [file("/v/a.mp4"), file("/v/b.mp4")];
        let options = IntakeOptions {
            mode: AddMode::OneCell,
            ..IntakeOptions::default()
        };

        let plan = plan_groups(&groups, &options);
        assert_eq!(plan.placements.len(), 1);
        assert!(plan.placements[0].is_list);
        assert_eq!(plan.placements[0].uri, "/v/a.mp4");
    }

    #[test]
    fn ask_reports_the_options_and_plans_the_deterministic_default() {
        let groups = [
            folder("/v/clips", &["/v/clips/1.mp4", "/v/clips/2.mp4"]),
            file("/v/a.mp4"),
        ];
        let options = IntakeOptions {
            mode: AddMode::Ask,
            ..IntakeOptions::default()
        };

        let plan = plan_groups(&groups, &options);
        assert_eq!(plan.intent, PlanIntent::Ask);
        assert_eq!(plan.options, vec!["cell_each", "one_cell", "cell_per_file"]);
        // The deterministic default is `cell_each`: two cells.
        assert_eq!(plan.placements.len(), 2);
    }

    #[test]
    fn a_target_cell_is_kept_for_a_single_thing_and_replaced_only_on_replace() {
        let groups = [folder("/v/clips", &["/v/clips/1.mp4", "/v/clips/2.mp4"])];

        let options = IntakeOptions {
            target_cell_id: Some("cell-3".to_owned()),
            ..IntakeOptions::default()
        };

        let plan = plan_groups(&groups, &options);
        assert_eq!(plan.placements.len(), 1);
        assert_eq!(plan.placements[0].cell_id.as_deref(), Some("cell-3"));
        assert!(
            !plan.placements[0].replaces_target,
            "insert keeps the video"
        );

        let mut replace = options.clone();
        replace.drop_action = DropAction::Replace;
        let plan = plan_groups(&groups, &replace);
        assert_eq!(plan.placements[0].cell_id.as_deref(), Some("cell-3"));
        assert!(plan.placements[0].replaces_target);
    }

    #[test]
    fn open_as_separate_cells_spreads_a_folder_over_cells() {
        let groups = [folder("/v/clips", &["/v/clips/1.mp4", "/v/clips/2.mp4"])];
        let options = IntakeOptions {
            open_as_separate_cells: true,
            ..IntakeOptions::default()
        };

        let plan = plan_groups(&groups, &options);
        assert_eq!(plan.placements.len(), 2);
        assert!(plan.placements.iter().all(|item| !item.is_list));
    }

    #[test]
    fn a_streaming_url_is_rejected_and_local_files_still_placed() {
        let groups = [
            file("/v/a.mp4"),
            IntakeGroup::Rejected {
                input: "https://example.com/live.m3u8".to_owned(),
                code: STREAMING_UNSUPPORTED_CODE.to_owned(),
                message: STREAMING_UNSUPPORTED_MESSAGE.to_owned(),
            },
        ];

        let plan = plan_groups(&groups, &IntakeOptions::default());
        assert_eq!(plan.placements.len(), 1, "the local file is placed");
        assert_eq!(plan.placements[0].uri, "/v/a.mp4");
        assert_eq!(plan.notices.len(), 1);
        assert_eq!(plan.notices[0].code, "streaming-unsupported");
        assert_eq!(plan.notices[0].message, STREAMING_UNSUPPORTED_MESSAGE);
        assert_eq!(
            plan.notices[0].rejected,
            vec!["https://example.com/live.m3u8".to_owned()]
        );
    }

    #[test]
    fn streaming_schemes_are_recognized() {
        for url in [
            "http://a/b.mp4",
            "HTTPS://a/b.mp4",
            "rtsp://a/b",
            "rtmp://a/b",
            "smb://a/b",
            "https://a/watch?v=1",
        ] {
            assert!(is_streaming_url(url), "{url}");
        }
        assert!(!is_streaming_url("/v/a.mp4"));
        assert!(!is_streaming_url("clip.mp4"));
    }

    #[test]
    fn a_missing_path_is_skipped_not_placed() {
        let plan = plan_paths(
            &[
                "/definitely/not/here.mp4".to_owned(),
                "https://example.com/x.m3u8".to_owned(),
            ],
            &IntakeOptions::default(),
        );

        assert!(plan.placements.is_empty());
        assert_eq!(plan.skipped.len(), 1);
        assert_eq!(plan.skipped[0].reason, "not found");
        assert_eq!(plan.notices[0].code, "streaming-unsupported");
    }

    #[test]
    fn a_folder_is_read_recursively_in_natural_order() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir_all(dir.path().join("sub")).expect("sub");
        std::fs::write(dir.path().join("clip10.mp4"), b"x").expect("clip10");
        std::fs::write(dir.path().join("clip2.mp4"), b"x").expect("clip2");
        std::fs::write(dir.path().join(".hidden.mp4"), b"x").expect("hidden");
        std::fs::write(dir.path().join("sub/nested.mp4"), b"x").expect("nested");

        let plan = plan_paths(
            &[dir.path().to_string_lossy().into_owned()],
            &IntakeOptions::default(),
        );

        assert_eq!(plan.placements.len(), 1);
        assert!(plan.placements[0].is_list);
        let group_name = Path::new(&plan.placements[0].uri)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap();
        assert_eq!(group_name, "clip2.mp4", "the list starts at its first file");
    }

    #[test]
    fn a_strm_file_is_read_and_its_link_rejected() {
        let dir = tempfile::tempdir().expect("temp dir");
        let strm = dir.path().join("channel.strm");
        std::fs::write(&strm, "https://example.com/live.m3u8\n").expect("strm");

        let plan = plan_paths(
            &[strm.to_string_lossy().into_owned()],
            &IntakeOptions::default(),
        );
        assert!(plan.placements.is_empty());
        assert_eq!(plan.notices[0].code, "streaming-unsupported");
        assert_eq!(plan.notices[0].rejected.len(), 1);
    }

    #[test]
    fn a_strm_file_pointing_at_a_local_path_places_that_path() {
        let dir = tempfile::tempdir().expect("temp dir");
        let media = dir.path().join("clip.mp4");
        std::fs::write(&media, b"x").expect("media");
        let strm = dir.path().join("local.strm");
        std::fs::write(&strm, format!("\n{}\n", media.to_string_lossy())).expect("strm");

        let plan = plan_paths(
            &[strm.to_string_lossy().into_owned()],
            &IntakeOptions::default(),
        );
        assert_eq!(plan.placements.len(), 1);
        assert_eq!(plan.placements[0].uri, media.to_string_lossy().into_owned());
    }

    #[test]
    fn paths_with_spaces_percent_hash_question_and_leading_dash_intake() {
        let dir = tempfile::tempdir().expect("temp dir");
        #[cfg(not(windows))]
        let names = [
            "a clip with spaces.mp4",
            "100% done.mp4",
            "take#2.mp4",
            "why?.mp4",
            "-leading-dash.mp4",
            "字幕 日本語.mp4",
        ];
        #[cfg(windows)]
        let names = [
            "a clip with spaces.mp4",
            "100% done.mp4",
            "take#2.mp4",
            "-leading-dash.mp4",
            "字幕 日本語.mp4",
        ];
        let mut paths = Vec::new();
        for name in names {
            let path = dir.path().join(name);
            std::fs::write(&path, b"x").expect("file");
            paths.push(path.to_string_lossy().into_owned());
        }

        let plan = plan_paths(&paths, &IntakeOptions::default());
        assert_eq!(plan.placements.len(), names.len());
        // Passed as the plain path it is: no `file://`, no escaping.
        assert!(
            plan.placements
                .iter()
                .any(|item| item.uri.ends_with("take#2.mp4"))
        );
        assert!(
            plan.placements
                .iter()
                .any(|item| item.uri.ends_with("-leading-dash.mp4"))
        );
    }

    #[test]
    fn file_titles_drop_the_extension() {
        assert_eq!(file_title("/v/clip 1.mp4"), "clip 1");
        assert_eq!(file_title("/v/archive.tar.gz"), "archive.tar");
    }
}
