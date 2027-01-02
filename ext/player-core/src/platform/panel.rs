//! The `Panel` module: native open and save panels answered as paths.
//!
//! TSX calls `Panel.pickVideos(true)` and awaits `string[]`; the app never
//! reads a video's bytes through the bridge (SPEC §10.4). Every method is an
//! `async fn` of a `#[module]`, so the UI thread is never blocked while the
//! user decides, and every failure mode (cancel, no running app, a panel that
//! cannot show) resolves with the empty answer instead of rejecting.
//!
//! Conventions, fixed here so the rest of the app never guesses:
//!
//! - Answers are **plain absolute POSIX paths** (`/Users/a/My Movies/x.mp4`),
//!   percent-decoded by AppKit. Paths stay paths in TSX state; a `file://` URI
//!   is built only at the `MediaSource` boundary with [`Panel::file_uri`]
//!   (SPEC §5.6).
//! - Cancel is `[]` for the open panels and `null` for the save panels: there
//!   is no path to distinguish from a real one.
//! - Selection order is the panel's order, never re-sorted.
//! - A save answer always ends with the format's extension (`.gpls`, `.png`),
//!   even if the panel did not append it.
//!
//! The macOS sheet/focus behavior and the off-screen configuration proof live
//! in [`super::macos::panels`]; this layer is the platform seam, so the crate
//! compiles (and these methods answer "nothing") where AppKit does not exist.

use nsh_core::prelude::*;

#[cfg(target_os = "macos")]
use super::macos::panels as native;
use super::media;
use super::paths;
use super::spec::PanelSpec;
#[cfg(not(target_os = "macos"))]
use fallback as native;

/// Cross-platform native open/save dialogs via NSH 0.12's `file_dialog()`
/// (GTK on Linux, Win32 on Windows). `inspect` remains macOS-only.
#[cfg(not(target_os = "macos"))]
mod fallback {
    use nsh_core::prelude::{FileFilter, file_dialog};

    use super::super::spec::{PanelConfig, PanelKind, PanelSpec};

    pub(crate) async fn pick(spec: PanelSpec) -> Vec<String> {
        let mut dialog = file_dialog().title(spec.title.clone());
        if !spec.prompt.is_empty() {
            dialog = dialog.button_label(spec.prompt.clone());
        }
        if let Some(dir) = &spec.directory {
            dialog = dialog.directory(dir);
        }
        if !spec.default_name.is_empty() {
            dialog = dialog.file_name(spec.default_name.clone());
        }
        if !spec.allowed_file_types.is_empty() {
            dialog = dialog.filter(FileFilter::new(
                spec.title.clone(),
                spec.allowed_file_types.clone(),
            ));
        }

        let raw: Vec<String> = match spec.kind {
            PanelKind::Save => match dialog.save_file().await {
                Ok(Some(path)) => vec![path.to_string_lossy().into_owned()],
                _ => Vec::new(),
            },
            PanelKind::Open if spec.can_choose_directories && !spec.can_choose_files => {
                match dialog.open_folder().await {
                    Ok(Some(path)) => vec![path.to_string_lossy().into_owned()],
                    _ => Vec::new(),
                }
            }
            PanelKind::Open if spec.allows_multiple_selection => match dialog.open_files().await {
                Ok(paths) => paths
                    .into_iter()
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect(),
                Err(_) => Vec::new(),
            },
            PanelKind::Open => match dialog.open_file().await {
                Ok(Some(path)) => vec![path.to_string_lossy().into_owned()],
                _ => Vec::new(),
            },
        };
        spec.finish(raw)
    }

    pub(crate) async fn inspect(_spec: PanelSpec) -> PanelConfig {
        PanelConfig::default()
    }
}

/// What a configured panel reports back (see [`Panel::inspect_open_panel_defaults`]).
pub use super::spec::PanelConfig;

/// The native file panels of the macOS app.
///
/// Cancel never throws: the open panels resolve `[]` and the save panels
/// resolve `null`.
#[module]
pub struct Panel;

#[module]
impl Panel {
    /// Shows the open panel with the video containers the app plays
    /// (`mp4`, `mkv`, `mov`, …) and resolves the chosen absolute paths in the
    /// panel's order. `multiple` enables selecting several files at once;
    /// `directory` starts the panel in a folder (`null`/omitted: the system's
    /// choice). `[]` when the user cancels.
    pub async fn pick_videos(multiple: bool, directory: Option<String>) -> Vec<String> {
        native::pick(PanelSpec::open_videos(multiple, directory)).await
    }

    /// Shows the open panel with folders enabled and files disabled, and
    /// resolves the chosen folder's absolute path (`[]` when cancelled).
    /// A folder is added to the grid as its playable files appear in it.
    pub async fn pick_folder(directory: Option<String>) -> Vec<String> {
        native::pick(PanelSpec::open_folder(directory)).await
    }

    /// Shows the open panel filtered to GridPlayer `.gpls` playlists and
    /// resolves the chosen path (`[]` when cancelled).
    pub async fn pick_playlist(directory: Option<String>) -> Vec<String> {
        native::pick(PanelSpec::open_playlist(directory)).await
    }

    /// Shows the open panel filtered to external subtitle files and resolves
    /// the chosen path (`[]` when cancelled).
    pub async fn pick_subtitle(directory: Option<String>) -> Vec<String> {
        native::pick(PanelSpec::open_subtitle(directory)).await
    }

    /// Shows the save panel for a new `.gpls` playlist, with `defaultName` in
    /// the name field and the extension appended when the user leaves it out,
    /// and resolves the chosen absolute path (`null` when cancelled). The file
    /// is **not** created: the playlist writer does that. Overwrite
    /// confirmation is the panel's own, never a second dialog.
    pub async fn save_playlist(default_name: String, directory: Option<String>) -> Option<String> {
        single(native::pick(PanelSpec::save_playlist(&default_name, directory)).await)
    }

    /// Shows the save panel for a `.png` snapshot and resolves the chosen
    /// absolute path (`null` when cancelled).
    pub async fn save_snapshot(default_name: String, directory: Option<String>) -> Option<String> {
        single(native::pick(PanelSpec::save_snapshot(&default_name, directory)).await)
    }

    /// The `file://` URI of an absolute path, percent-encoded (spaces, `#`,
    /// `%` and non-ASCII survive). The one conversion used where a path
    /// becomes a `MediaSource` for libmpv (SPEC §5.6).
    pub fn file_uri(path: String) -> String {
        paths::file_uri(&path)
    }

    /// The absolute path a local `file://` URI (or a plain absolute path)
    /// names, or `null` for another scheme, another host or a malformed URI.
    pub fn path_from_file_uri(uri: String) -> Option<String> {
        paths::path_from_file_uri(&uri)
    }

    /// Whether `path` is a file the app plays (video or audio container),
    /// used by the folder scan and drag intake so the panel and the scans
    /// accept exactly the same files.
    pub fn is_media(path: String) -> bool {
        media::is_media(&path)
    }

    /// The video extensions the open panel enables, lower case and without
    /// dots, for the shell to describe what it accepts.
    pub fn video_extensions() -> Vec<String> {
        media::VIDEO_EXTENSIONS
            .iter()
            .map(|extension| (*extension).to_owned())
            .collect()
    }

    /// Configures a real `NSOpenPanel` for `Panel.pickVideos(true)`, **reads
    /// its properties back and drops it without showing it**: the native
    /// (off-screen) proof that the AppKit configuration applies, used by the
    /// `--target macos --headless` test and by diagnostics. `app_running` is
    /// false where no `NSApplication` runs (the headless runner), and every
    /// other field is then its default.
    pub async fn inspect_open_panel_defaults() -> PanelConfig {
        native::inspect(PanelSpec::open_videos(true, None)).await
    }

    /// Configures a real `NSSavePanel` for `Panel.savePlaylist(defaultName)`,
    /// reads it back and drops it without showing it (see
    /// [`Panel::inspect_open_panel_defaults`]).
    pub async fn inspect_save_panel_defaults(default_name: String) -> PanelConfig {
        native::inspect(PanelSpec::save_playlist(&default_name, None)).await
    }
}

/// The one path a save panel answered, if any.
fn single(paths: Vec<String>) -> Option<String> {
    paths.into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_cross_the_same_conventions_the_panels_use() {
        assert_eq!(
            Panel::file_uri("/Users/a/My Movies/x.mp4".to_owned()),
            "file:///Users/a/My%20Movies/x.mp4"
        );
        assert_eq!(
            Panel::path_from_file_uri("file:///Users/a/My%20Movies/x.mp4".to_owned()).as_deref(),
            Some("/Users/a/My Movies/x.mp4")
        );
        assert_eq!(
            Panel::path_from_file_uri("https://x/y.mp4".to_owned()),
            None
        );
        assert!(Panel::is_media("/a/x.MKV".to_owned()));
        assert!(!Panel::is_media("/a/x.gpls".to_owned()));
        assert_eq!(
            Panel::video_extensions().len(),
            media::VIDEO_EXTENSIONS.len()
        );
        assert!(Panel::video_extensions().contains(&"mp4".to_owned()));
        assert_eq!(single(Vec::new()), None);
        assert_eq!(
            single(vec!["/a.gpls".to_owned()]).as_deref(),
            Some("/a.gpls")
        );
    }
}
