//! `.gpls` sync state (P2.4, issue #19): the settings and the per-video offsets
//! round-trip through the **real** playlist codec, and opening a playlist
//! applies them without seeking.
//!
//! The format's field names are the contract (`docs/SPEC.md` §6.3,
//! `models/playlist.py` / `models/video.py` at commit `0d39520`):
//! `seek_sync_mode` (`"disabled"`/`"percent"`/`"timecode"`), `view_sync`,
//! `pause_sync`, `rate_sync`, `bookmarks_shared`, the three `seek_step_*`
//! seconds, and each video's `sync_offset_ms`. Nothing here is hand-parsed:
//! `parse_playlist_text` and `serialize_playlist` are the codec issue #8
//! shipped, used read-only.

use std::fs;
use std::path::{Path, PathBuf};

use player_core::playlist::{parse_playlist_text, serialize_playlist};
use player_core::sync::{
    CellDescriptor, CommandOrigin, SeekSyncMode, SyncAction, SyncConfig, SyncCoordinator,
};
use serde_json::{Value, json};

/// A temporary directory with two empty local films and the playlist text.
struct Workspace {
    dir: PathBuf,
}

impl Workspace {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "np-sync-playlist-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("the temp directory is created");
        fs::write(dir.join("a.mp4"), b"").expect("a local film exists");
        fs::write(dir.join("b.mp4"), b"").expect("a local film exists");
        Self { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    fn text(&self, value: Value) -> String {
        value.to_string()
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// The playlist a synced session saves: every sync setting and two offsets.
fn synced_playlist(work: &Workspace) -> Value {
    json!({
        "format": "gridplayer-playlist",
        "version": 1,
        "settings": {
            "seek_sync_mode": "timecode",
            "view_sync": true,
            "pause_sync": true,
            "rate_sync": true,
            "bookmarks_shared": true,
            "seek_step_short": 5.0,
            "seek_step_medium": 15.0,
            "seek_step_long": 30.0
        },
        "videos": [
            {"uri": work.path("a.mp4").to_string_lossy(), "sync_offset_ms": 0},
            {"uri": work.path("b.mp4").to_string_lossy(), "sync_offset_ms": -3000}
        ]
    })
}

fn read_back(text: &str, base: &Path) -> (player_core::playlist::PlaylistDocument, String) {
    let document = parse_playlist_text(text, Some(base)).expect("the playlist loads");
    let saved = serialize_playlist(&document, Some(base));
    (document, saved)
}

#[test]
fn the_sync_settings_round_trip_through_the_gpls_codec() {
    let work = Workspace::new("settings");
    let text = work.text(synced_playlist(&work));

    let (document, saved) = read_back(&text, &work.dir);
    let settings = &document.playlist.settings;

    assert_eq!(settings.seek_sync_mode, Some(SeekSyncMode::Timecode));
    assert_eq!(settings.view_sync, Some(true));
    assert_eq!(settings.pause_sync, Some(true));
    assert_eq!(settings.rate_sync, Some(true));
    assert_eq!(
        settings.bookmarks_shared,
        Some(true),
        "bookmarks_shared is P2.5's and is preserved, not touched"
    );
    assert_eq!(settings.seek_step_short, Some(5.0));
    assert_eq!(settings.seek_step_medium, Some(15.0));
    assert_eq!(settings.seek_step_long, Some(30.0));

    // The saved text writes the mode as its exact value string.
    let saved_value: Value = serde_json::from_str(&saved).expect("the saved text is JSON");
    assert_eq!(saved_value["settings"]["seek_sync_mode"], json!("timecode"));
    assert_eq!(saved_value["settings"]["pause_sync"], json!(true));
    assert_eq!(saved_value["settings"]["rate_sync"], json!(true));
    assert_eq!(saved_value["settings"]["view_sync"], json!(true));
    assert_eq!(
        saved_value["settings"]["bookmarks_shared"],
        json!(true),
        "a round trip keeps the setting this issue does not own"
    );

    // And loading the saved text again gives the same settings.
    let (again, _) = read_back(&saved, &work.dir);
    assert_eq!(again.playlist.settings, document.playlist.settings);
}

#[test]
fn the_per_video_offsets_round_trip_and_the_config_reads_them() {
    let work = Workspace::new("offsets");
    let text = work.text(synced_playlist(&work));

    let (document, saved) = read_back(&text, &work.dir);

    assert_eq!(document.playlist.videos.len(), 2, "both local films load");
    assert_eq!(document.playlist.videos[0].sync_offset_ms, 0);
    assert_eq!(document.playlist.videos[1].sync_offset_ms, -3_000);

    let saved_value: Value = serde_json::from_str(&saved).expect("the saved text is JSON");
    assert_eq!(
        saved_value["videos"][1]["sync_offset_ms"],
        json!(-3000),
        "the offset is a file field, not derived"
    );

    // A `SyncConfig` built from the loaded playlist is the session's settings.
    let settings = &document.playlist.settings;
    let config = SyncConfig {
        seek_sync_mode: settings.seek_sync_mode.unwrap_or(SeekSyncMode::Disabled),
        view_sync: settings.view_sync.unwrap_or(false),
        pause_sync: settings.pause_sync.unwrap_or(false),
        rate_sync: settings.rate_sync.unwrap_or(false),
        seek_steps: player_core::sync::SeekSteps {
            short_s: settings.seek_step_short.unwrap_or(5.0),
            medium_s: settings.seek_step_medium.unwrap_or(15.0),
            long_s: settings.seek_step_long.unwrap_or(30.0),
        },
    };
    assert_eq!(config.seek_sync_mode, SeekSyncMode::Timecode);
    assert!(config.pause_sync && config.rate_sync && config.view_sync);
    assert_eq!(config.seek_steps.step_ms(player_core::sync::SeekSlot::Short), 5_000);
}

#[test]
fn a_playlists_sync_state_applies_to_the_coordinator_without_a_seek() {
    let work = Workspace::new("apply");
    let text = work.text(synced_playlist(&work));
    let (document, _) = read_back(&text, &work.dir);

    // The shell registers the cells it opened, with the file's offsets.
    let mut coordinator = SyncCoordinator::new();
    for (index, video) in document.playlist.videos.iter().enumerate() {
        let mut descriptor = CellDescriptor::new(format!("c{index}"), 60_000);
        descriptor.sync_offset_ms = video.sync_offset_ms;
        descriptor.uri = video.uri.clone();
        descriptor.position_ms = 0;
        coordinator.register_cell(descriptor).expect("the cell registers");
    }

    // Applying the file's settings and offsets: no seek, pause or rate.
    let settings = &document.playlist.settings;
    let config = SyncConfig {
        seek_sync_mode: settings.seek_sync_mode.unwrap_or(SeekSyncMode::Disabled),
        view_sync: settings.view_sync.unwrap_or(false),
        pause_sync: settings.pause_sync.unwrap_or(false),
        rate_sync: settings.rate_sync.unwrap_or(false),
        seek_steps: player_core::sync::SeekSteps {
            short_s: settings.seek_step_short.unwrap_or(5.0),
            medium_s: settings.seek_step_medium.unwrap_or(15.0),
            long_s: settings.seek_step_long.unwrap_or(30.0),
        },
    };
    let offsets: Vec<(String, i64)> = document
        .playlist
        .videos
        .iter()
        .enumerate()
        .map(|(index, video)| (format!("c{index}"), video.sync_offset_ms))
        .collect();

    let outcome = coordinator
        .execute(
            &SyncAction::ApplyLoadedPlaylist {
                config,
                offsets_ms: offsets,
            },
            CommandOrigin::Direct,
        )
        .expect("the playlist applies");

    assert!(outcome.commands.is_empty(), "the load itself makes no command");
    assert!(outcome.playlist_writes.is_empty(), "nor a settings write");
    assert_eq!(coordinator.model().cell("c1").expect("c1").offset(), -3_000);
    assert_eq!(coordinator.config().seek_sync_mode, SeekSyncMode::Timecode);

    // The next seek does sync, by the loaded offsets.
    let outcome = coordinator
        .execute(
            &SyncAction::UserSeek {
                cell: "c0".to_owned(),
                position_ms: 10_000,
            },
            CommandOrigin::Direct,
        )
        .expect("the seek runs");
    let seeks: Vec<(String, i64)> = outcome
        .commands
        .iter()
        .filter_map(|command| match command {
            player_core::sync::SyncCommand::Seek { cell, position_ms } => {
                Some((cell.clone(), *position_ms))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        seeks,
        vec![("c0".to_owned(), 10_000), ("c1".to_owned(), 7_000)]
    );
}

#[test]
fn a_playlist_with_every_sync_setting_off_loads_as_the_defaults() {
    let work = Workspace::new("defaults");
    let text = work.text(json!({
        "format": "gridplayer-playlist",
        "version": 1,
        "settings": {
            "seek_sync_mode": "disabled",
            "view_sync": false,
            "pause_sync": false,
            "rate_sync": false
        },
        "videos": [{"uri": work.path("a.mp4").to_string_lossy()}]
    }));

    let (document, saved) = read_back(&text, &work.dir);

    assert_eq!(
        document.playlist.settings.seek_sync_mode,
        Some(SeekSyncMode::Disabled)
    );
    assert_eq!(document.playlist.videos[0].sync_offset_ms, 0);
    let saved_value: Value = serde_json::from_str(&saved).expect("saved JSON");
    assert_eq!(saved_value["settings"]["seek_sync_mode"], json!("disabled"));
}

#[test]
fn a_missing_offset_in_a_hand_edited_file_is_zero() {
    let work = Workspace::new("hand-edited");
    let text = work.text(json!({
        "format": "gridplayer-playlist",
        "version": 1,
        "videos": [{"uri": work.path("a.mp4").to_string_lossy()}]
    }));

    let (document, _) = read_back(&text, &work.dir);

    assert_eq!(document.playlist.videos[0].sync_offset_ms, 0);
    assert_eq!(document.playlist.settings.seek_sync_mode, None);
}
