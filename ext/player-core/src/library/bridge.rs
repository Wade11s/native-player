//! The `Library` nshm: what TSX calls for local media (P1.3, issue #9).
//!
//! Every method answers **JSON text** rather than throwing across the bridge
//! (the same convention as `PlaylistCodec.inspect`): a scan of a folder that
//! vanished, an intake with nothing usable and a cell whose list is empty are
//! all ordinary answers, so the shell never has to distinguish "the bridge
//! threw" from "the folder is gone".
//!
//! The two heavy ones are `async` and do their filesystem work on the
//! runtime's blocking threads (`nsh_core::prelude::blocking`), never on the
//! JS/UI thread: a drive with 50,000 entries on a network share must not
//! freeze a frame.
//!
//! Surface:
//!
//! - `Library.scanFolder(root, isRecursive, skipHidden?, maxEntries?)` →
//!   `ScanSummary` JSON: the files in play order with their kinds, the
//!   truncation flag and upstream's warning.
//! - `Library.intakePaths(paths, optionsJson?)` → `IntakePlan` JSON: where
//!   each thing goes, what was refused (a streaming URL), what was skipped.
//! - `Library.classifyPaths(paths)` → the same plan without touching the
//!   files (for a drop preview before the stat).
//! - `Library.applyEffects(effectsJson)` → what the player was asked to do,
//!   the notices to show and the advances to schedule.
//! - `Library.mediaKind(name)`, `Library.supportedExtensions()` → the
//!   classification the shell shows and the filter it describes.
//! - `Library.closeAll()` → every session closed **and** the cells that played
//!   through them forgotten, so a command after it says "no session".

use nsh_core::prelude::*;
use serde::{Deserialize, Serialize};

use super::extensions::{
    SUPPORTED_AUDIO_EXT, SUPPORTED_IMAGE_EXT, SUPPORTED_VIDEO_EXT, media_kind,
};
use super::intake::{IntakeOptions, plan_paths};
use super::scan::{ScanRules, scan_folder};

/// One file a scan found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScannedFile {
    /// Its absolute path.
    pub path: String,
    /// Its file name, as it is written.
    pub name: String,
    /// The name a cell shows (the file name without its extension).
    pub title: String,
    /// `video`, `audio` or `picture`.
    pub kind: String,
}

/// What `Library.scanFolder` answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanSummary {
    /// The folder looked through.
    pub root: String,
    /// Whether subfolders were included.
    pub is_recursive: bool,
    /// The media files, in play order.
    pub files: Vec<ScannedFile>,
    /// How many files were found.
    pub count: usize,
    /// The `folder_max_entries` limit was reached.
    pub is_truncated: bool,
    /// The warning to show when it was (`null` otherwise).
    pub notice: Option<String>,
}

/// What `Library.applyEffects` answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct EffectsReport {
    /// How many effects reached the player.
    pub applied: usize,
    /// The notices to show (never blocking).
    pub notices: Vec<super::navigation::ListEffect>,
    /// The advances to schedule, with their cell.
    pub schedules: Vec<ScheduledAdvance>,
    /// The first engine error, when a call failed.
    pub error: Option<String>,
}

/// One scheduled advance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledAdvance {
    /// The cell.
    pub cell_id: String,
    /// How long to wait first.
    pub after_ms: u64,
}

/// What a scan of `root` answers, as JSON.
fn scan_json(root: &str, is_recursive: bool, rules: ScanRules) -> String {
    let path = std::path::Path::new(root);

    if !path.is_dir() {
        let summary = ScanSummary {
            root: root.to_owned(),
            is_recursive,
            files: Vec::new(),
            count: 0,
            is_truncated: false,
            notice: Some(format!("Not a folder: {root}")),
        };
        return serde_json::to_string(&summary).unwrap_or_else(|_| "{}".to_owned());
    }

    let scan = scan_folder(path, is_recursive, rules);

    let files = scan
        .files
        .iter()
        .map(|file| {
            let name = file
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let title = file
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_else(|| name.clone());

            ScannedFile {
                path: file.to_string_lossy().into_owned(),
                name: name.clone(),
                title,
                kind: media_kind(&name).as_str().to_owned(),
            }
        })
        .collect::<Vec<_>>();

    let summary = ScanSummary {
        root: root.to_owned(),
        is_recursive,
        count: files.len(),
        files,
        is_truncated: scan.is_truncated,
        notice: scan.truncation_notice(rules),
    };

    serde_json::to_string(&summary).unwrap_or_else(|_| "{}".to_owned())
}

/// The intake options a caller may pass as JSON: `{"targetCellId": "cell-1",
/// "mode": "cell_each", "dropAction": "insert", "openAsSeparateCells": false,
/// "startIndex": 0}`. Unknown or misspelled values fall back to the
/// documented defaults rather than failing an intake.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct IntakeOptionsInput {
    target_cell_id: Option<String>,
    mode: Option<String>,
    drop_action: Option<String>,
    open_as_separate_cells: bool,
    start_index: i64,
}

impl IntakeOptionsInput {
    fn into_options(self) -> IntakeOptions {
        use crate::playlist::enums::{AddMode, DropAction};

        IntakeOptions {
            target_cell_id: self.target_cell_id,
            mode: self
                .mode
                .as_deref()
                .and_then(AddMode::parse)
                .unwrap_or(AddMode::CellEach),
            drop_action: self
                .drop_action
                .as_deref()
                .and_then(DropAction::parse)
                .unwrap_or(DropAction::Insert),
            open_as_separate_cells: self.open_as_separate_cells,
            start_index: self.start_index.max(0),
        }
    }
}

fn parse_options(options_json: Option<&str>) -> IntakeOptions {
    let Some(text) = options_json.filter(|text| !text.trim().is_empty()) else {
        return IntakeOptions::default();
    };

    serde_json::from_str::<IntakeOptionsInput>(text)
        .map(IntakeOptionsInput::into_options)
        .unwrap_or_default()
}

/// Local media: folder scans, the intake planner and the list effects the
/// player runs. Nothing here opens a window, reads a video's bytes or blocks
/// the UI thread.
#[module]
pub struct Library;

#[module]
impl Library {
    /// Look `root` through for the media files a cell steps through, in play
    /// order, and answer a `ScanSummary` JSON. `skipHidden` defaults to the
    /// upstream `playlist/folder_skip_hidden` (`true`) and `maxEntries` to
    /// `playlist/folder_max_entries` (`50000`, `0` for no limit).
    ///
    /// Runs on a blocking thread: a folder on a network share never freezes a
    /// frame.
    pub async fn scan_folder(
        root: String,
        is_recursive: bool,
        skip_hidden: Option<bool>,
        max_entries: Option<i64>,
    ) -> String {
        let rules = ScanRules {
            is_skip_hidden: skip_hidden.unwrap_or(true),
            max_entries: usize::try_from(max_entries.unwrap_or(50_000).max(0)).unwrap_or(50_000),
        };

        blocking(move || scan_json(&root, is_recursive, rules))
            .await
            .unwrap_or_else(|error| {
                serde_json::to_string(&ScanSummary {
                    root: String::new(),
                    is_recursive,
                    files: Vec::new(),
                    count: 0,
                    is_truncated: false,
                    notice: Some(format!("The folder scan failed: {error}")),
                })
                .unwrap_or_else(|_| "{}".to_owned())
            })
    }

    /// Plan what happens to these paths — files, folders, `.strm` files and
    /// links — and answer an `IntakePlan` JSON. A streaming URL is refused
    /// with the exact notice and a valid local file beside it is still
    /// placed.
    ///
    /// Runs on a blocking thread: folders are scanned and `.strm` files read
    /// there, never on the UI thread.
    pub async fn intake_paths(paths: Vec<String>, options_json: Option<String>) -> String {
        let options = parse_options(options_json.as_deref());

        blocking(move || {
            let plan = plan_paths(&paths, &options);
            serde_json::to_string(&plan).unwrap_or_else(|_| "{}".to_owned())
        })
        .await
        .unwrap_or_else(|error| {
            format!(
                r#"{{"placements":[],"intent":"apply","options":[],"skipped":[],"notices":[{{"severity":"error","code":"intake-failed","message":"The intake failed: {}","rejected":[]}}],"is_empty":true}}"#,
                error.to_string().replace('"', "'")
            )
        })
    }

    /// Classify the paths without touching the filesystem: which are links
    /// the app refuses, and which are local paths (a drop preview).
    pub fn classify_paths(paths: Vec<String>) -> String {
        let mut rejected: Vec<String> = Vec::new();
        let mut local: Vec<String> = Vec::new();

        for path in paths {
            if super::intake::is_streaming_url(path.trim()) {
                rejected.push(path);
            } else {
                local.push(path);
            }
        }

        serde_json::to_string(&serde_json::json!({
            "local": local,
            "rejected": rejected,
            "notice": if rejected.is_empty() {
                serde_json::Value::Null
            } else {
                serde_json::Value::String(
                    super::intake::STREAMING_UNSUPPORTED_MESSAGE.to_owned()
                )
            },
            "code": super::intake::STREAMING_UNSUPPORTED_CODE,
        }))
        .unwrap_or_else(|_| "{}".to_owned())
    }

    /// Close every engine session and forget the cells that played through
    /// them.
    ///
    /// This is `PlayerEngine.closeAll()` plus the cell → session map: the
    /// engine closes the sessions but cannot reach the map, and a map left
    /// holding dead ids makes a later `Play`/`Stop` for a cell report a
    /// session that is gone instead of "no session". The shell calls this
    /// where it used to call `PlayerEngine.closeAll()` alone.
    pub fn close_all() {
        crate::engine::bridge::PlayerEngine::close_all();
        super::executor::EngineGateway::clear();
    }

    /// Run `ListEffect`s through the engine and answer an `EffectsReport`
    /// JSON: how many reached the player, the notices to show, the advances
    /// to schedule, and the first error.
    pub fn apply_effects(effects_json: String) -> String {
        let effects: Vec<super::navigation::ListEffect> = match serde_json::from_str(&effects_json)
        {
            Ok(effects) => effects,
            Err(error) => {
                return serde_json::to_string(&EffectsReport {
                    error: Some(format!("Could not read the effects: {error}")),
                    ..EffectsReport::default()
                })
                .unwrap_or_else(|_| "{}".to_owned());
            }
        };

        let mut gateway = super::executor::EngineGateway;
        let mut report = EffectsReport::default();

        for effect in &effects {
            let outcome = super::executor::execute(&mut gateway, effect);

            if outcome.applied {
                report.applied += 1;
            }
            if let Some(notice) = outcome.notice {
                report.notices.push(notice);
            }
            if let Some(after_ms) = outcome.schedule_after_ms {
                let cell_id = match effect {
                    super::navigation::ListEffect::ScheduleFailAdvance { cell_id, .. } => {
                        cell_id.clone()
                    }
                    _ => String::new(),
                };
                report
                    .schedules
                    .push(ScheduledAdvance { cell_id, after_ms });
            }
            if report.error.is_none() {
                report.error = outcome.error;
            }
        }

        serde_json::to_string(&report).unwrap_or_else(|_| "{}".to_owned())
    }

    /// What a file is by its name alone: `video`, `audio` or `picture`.
    pub fn media_kind(name: String) -> String {
        media_kind(&name).as_str().to_owned()
    }

    /// Every extension a folder scan accepts, as JSON:
    /// `{"video":[...],"audio":[...],"pictures":[...]}` — for the shell to
    /// describe what it accepts, never to re-implement the check.
    pub fn supported_extensions() -> String {
        serde_json::to_string(&serde_json::json!({
            "video": SUPPORTED_VIDEO_EXT,
            "audio": SUPPORTED_AUDIO_EXT,
            "pictures": SUPPORTED_IMAGE_EXT,
        }))
        .unwrap_or_else(|_| "{}".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_parse_with_documented_defaults() {
        let defaults = parse_options(None);
        assert_eq!(defaults.mode, crate::playlist::enums::AddMode::CellEach);
        assert_eq!(
            defaults.drop_action,
            crate::playlist::enums::DropAction::Insert
        );
        assert!(!defaults.open_as_separate_cells);

        let given = parse_options(Some(
            r#"{"targetCellId":"cell-2","mode":"one_cell","dropAction":"replace","openAsSeparateCells":true,"startIndex":3}"#,
        ));
        assert_eq!(given.target_cell_id.as_deref(), Some("cell-2"));
        assert_eq!(given.mode, crate::playlist::enums::AddMode::OneCell);
        assert_eq!(
            given.drop_action,
            crate::playlist::enums::DropAction::Replace
        );
        assert!(given.open_as_separate_cells);
        assert_eq!(given.start_index, 3);

        // A misspelled value falls back instead of failing an intake.
        let typo = parse_options(Some(r#"{"mode":"cell_eachh"}"#));
        assert_eq!(typo.mode, crate::playlist::enums::AddMode::CellEach);
    }

    #[test]
    fn a_scan_summary_is_json_with_play_order() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(dir.path().join("clip10.mp4"), b"x").expect("clip10");
        std::fs::write(dir.path().join("clip2.mp4"), b"x").expect("clip2");
        std::fs::write(dir.path().join(".hidden.mp4"), b"x").expect("hidden");

        let json = scan_json(&dir.path().to_string_lossy(), false, ScanRules::default());
        let summary: ScanSummary = serde_json::from_str(&json).expect("a scan summary");

        assert_eq!(summary.count, 2);
        assert_eq!(summary.files[0].name, "clip2.mp4");
        assert_eq!(summary.files[1].name, "clip10.mp4");
        assert_eq!(summary.files[0].title, "clip2");
        assert_eq!(summary.files[0].kind, "video");
        assert!(!summary.is_truncated);
        assert!(summary.notice.is_none());
    }

    #[test]
    fn a_missing_folder_is_an_answer_not_a_panic() {
        let json = scan_json("/definitely/not/here", false, ScanRules::default());
        let summary: ScanSummary = serde_json::from_str(&json).expect("a scan summary");

        assert_eq!(summary.count, 0);
        assert!(summary.notice.unwrap().contains("Not a folder"));
    }

    #[test]
    fn classify_paths_separates_links_from_local_files() {
        let json = Library::classify_paths(vec![
            "/v/a.mp4".to_owned(),
            "https://example.com/live.m3u8".to_owned(),
        ]);
        let value: serde_json::Value = serde_json::from_str(&json).expect("json");

        assert_eq!(value["local"], serde_json::json!(["/v/a.mp4"]));
        assert_eq!(
            value["rejected"],
            serde_json::json!(["https://example.com/live.m3u8"])
        );
        assert_eq!(value["code"], "streaming-unsupported");
        assert_eq!(
            value["notice"],
            super::super::intake::STREAMING_UNSUPPORTED_MESSAGE
        );
    }

    #[test]
    fn apply_effects_reports_notices_and_schedules_without_a_player() {
        let effects = serde_json::json!([
            {
                "kind": "notify",
                "cell_id": "cell-1",
                "severity": "error",
                "code": "list-item-failed",
                "message": "Could not play a.mp4"
            },
            {
                "kind": "schedule_fail_advance",
                "cell_id": "cell-1",
                "after_ms": 2000
            },
            { "kind": "ignore_stale_end", "cell_id": "cell-1" }
        ]);

        let json = Library::apply_effects(effects.to_string());
        let report: EffectsReport = serde_json::from_str(&json).expect("a report");

        assert_eq!(report.applied, 0);
        assert_eq!(report.notices.len(), 1);
        assert_eq!(report.schedules.len(), 1);
        assert_eq!(report.schedules[0].cell_id, "cell-1");
        assert_eq!(report.schedules[0].after_ms, 2000);
        assert!(report.error.is_none());
    }

    #[test]
    fn media_kind_crosses_the_bridge_as_the_upstream_value() {
        assert_eq!(Library::media_kind("clip.mkv".to_owned()), "video");
        assert_eq!(Library::media_kind("track.flac".to_owned()), "audio");
        assert_eq!(Library::media_kind("cover.png".to_owned()), "picture");
    }

    #[test]
    fn the_extension_lists_are_the_scans_own() {
        let value: serde_json::Value =
            serde_json::from_str(&Library::supported_extensions()).expect("json");

        assert!(
            value["video"]
                .as_array()
                .is_some_and(|list| list.iter().any(|item| item == "mkv"))
        );
        assert!(
            value["pictures"]
                .as_array()
                .is_some_and(|list| list.iter().any(|item| item == "png"))
        );
    }
}
