//! The panels' configuration, as data: what each app action asks the platform
//! for, and what the platform's panel reports back.
//!
//! Keeping the request a plain struct has three payoffs. The macOS AppKit
//! code only *applies* it (and reads it back for tests), so every rule — which
//! extensions, multiple selection, the `.gpls` suffix, the button label — is
//! unit-tested here on any machine, in `cargo test`, with no window server.
//! The answer normalization ([`PanelSpec::finish`]) is the same code the
//! panels run, so a save path gains its extension in one place. And the
//! [`PanelConfig`] read-back is comparable field by field against
//! [`PanelSpec::expected_config`], which is what the off-screen native test
//! asserts against a real `NSOpenPanel`/`NSSavePanel`.

use nsh_core::prelude::*;

use super::media;
use super::paths;

/// What a configured panel does with the paths the user chooses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelKind {
    /// An `NSOpenPanel`: several files, one folder, one playlist.
    Open,
    /// An `NSSavePanel`: one new file path.
    Save,
}

impl PanelKind {
    /// Its name in a [`PanelConfig`] (`"open"`/`"save"`).
    pub fn as_str(self) -> &'static str {
        match self {
            PanelKind::Open => "open",
            PanelKind::Save => "save",
        }
    }
}

/// One panel request, complete: everything the platform needs to configure a
/// native panel, nothing it has to decide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelSpec {
    /// What the panel is for.
    pub kind: PanelKind,
    /// The window title (macOS sheets show no title bar; the message does).
    pub title: String,
    /// The label above the name field (save panels).
    pub message: String,
    /// The confirm button's label (`Open`, `Save`).
    pub prompt: String,
    /// Whether the panel enables files.
    pub can_choose_files: bool,
    /// Whether the panel enables folders.
    pub can_choose_directories: bool,
    /// Whether several items may be selected at once.
    pub allows_multiple_selection: bool,
    /// The extensions the panel enables, lower case, no dots.
    pub allowed_file_types: Vec<String>,
    /// Whether a save panel may write a type not in the list.
    pub allows_other_file_types: bool,
    /// Whether a folder may be created from the panel ("New Folder").
    pub can_create_directories: bool,
    /// Whether the user may toggle the extension's visibility.
    ///
    /// Left false: `NSSavePanel` only honors `isExtensionHidden` when the user
    /// may toggle it, and letting the user toggle would let them save a file
    /// without the extension the format requires. The extension shows and
    /// [`Self::finish`] enforces it instead.
    pub can_select_hidden_extension: bool,
    /// The name field's starting text (save panels).
    pub default_name: String,
    /// The folder the panel starts in; empty is the system's choice.
    pub directory: Option<String>,
    /// The suffix the answered path must carry (`gpls`), normalized by
    /// [`Self::finish`].
    pub required_extension: Option<String>,
}

impl PanelSpec {
    /// `Panel.pickVideos(multiple)`: the video containers of
    /// [`media::VIDEO_EXTENSIONS`].
    pub fn open_videos(multiple: bool, directory: Option<String>) -> Self {
        Self {
            kind: PanelKind::Open,
            title: "Open Videos".to_owned(),
            message: "Choose videos to play.".to_owned(),
            prompt: "Open".to_owned(),
            can_choose_files: true,
            can_choose_directories: false,
            allows_multiple_selection: multiple,
            allowed_file_types: media::VIDEO_EXTENSIONS
                .iter()
                .map(|extension| (*extension).to_owned())
                .collect(),
            allows_other_file_types: false,
            can_create_directories: false,
            can_select_hidden_extension: false,
            default_name: String::new(),
            directory: clean_directory(directory),
            required_extension: None,
        }
    }

    /// `Panel.pickFolder()`: one folder, files disabled.
    pub fn open_folder(directory: Option<String>) -> Self {
        Self {
            kind: PanelKind::Open,
            title: "Open Folder".to_owned(),
            message: "Choose a folder of videos to play.".to_owned(),
            prompt: "Open".to_owned(),
            can_choose_files: false,
            can_choose_directories: true,
            allows_multiple_selection: false,
            allowed_file_types: Vec::new(),
            allows_other_file_types: false,
            can_create_directories: true,
            can_select_hidden_extension: false,
            default_name: String::new(),
            directory: clean_directory(directory),
            required_extension: None,
        }
    }

    /// `Panel.pickPlaylist()`: one `.gpls` file.
    pub fn open_playlist(directory: Option<String>) -> Self {
        Self {
            kind: PanelKind::Open,
            title: "Open Playlist".to_owned(),
            message: "Choose a GridPlayer playlist.".to_owned(),
            prompt: "Open".to_owned(),
            can_choose_files: true,
            can_choose_directories: false,
            allows_multiple_selection: false,
            allowed_file_types: vec![media::PLAYLIST_EXTENSION.to_owned()],
            allows_other_file_types: false,
            can_create_directories: false,
            can_select_hidden_extension: false,
            default_name: String::new(),
            directory: clean_directory(directory),
            required_extension: Some(media::PLAYLIST_EXTENSION.to_owned()),
        }
    }

    /// `Panel.pickSubtitle()`: one external subtitle file.
    pub fn open_subtitle(directory: Option<String>) -> Self {
        Self {
            kind: PanelKind::Open,
            title: "Open Subtitle".to_owned(),
            message: "Choose an external subtitle file.".to_owned(),
            prompt: "Open".to_owned(),
            can_choose_files: true,
            can_choose_directories: false,
            allows_multiple_selection: false,
            allowed_file_types: ["srt", "ass", "ssa", "vtt", "sub", "idx", "sup", "smi", "lrc"]
                .iter()
                .map(|extension| (*extension).to_owned())
                .collect(),
            allows_other_file_types: false,
            can_create_directories: false,
            can_select_hidden_extension: false,
            default_name: String::new(),
            directory: clean_directory(directory),
            required_extension: None,
        }
    }

    /// `Panel.savePlaylist(name)`: a new `.gpls` file, the extension appended
    /// if the user leaves it out and hidden in the name field (macOS's own
    /// behavior for a save panel with one allowed type).
    pub fn save_playlist(default_name: &str, directory: Option<String>) -> Self {
        Self::save(
            "Save Playlist",
            "Name the GridPlayer playlist.",
            default_name,
            media::PLAYLIST_EXTENSION,
            "Playlist",
            directory,
        )
    }

    /// `Panel.saveSnapshot(name)`: a new `.png` file (SPEC §9.8).
    pub fn save_snapshot(default_name: &str, directory: Option<String>) -> Self {
        Self::save(
            "Save Snapshot",
            "Name the snapshot.",
            default_name,
            media::SNAPSHOT_EXTENSION,
            "Snapshot",
            directory,
        )
    }

    fn save(
        title: &str,
        message: &str,
        default_name: &str,
        extension: &str,
        fallback: &str,
        directory: Option<String>,
    ) -> Self {
        let default_name = paths::ensure_extension(
            &paths::sanitize_file_name(default_name, &format!("{fallback}.{extension}")),
            extension,
        );
        Self {
            kind: PanelKind::Save,
            title: title.to_owned(),
            message: message.to_owned(),
            prompt: "Save".to_owned(),
            can_choose_files: false,
            can_choose_directories: false,
            allows_multiple_selection: false,
            allowed_file_types: vec![extension.to_owned()],
            allows_other_file_types: false,
            can_create_directories: true,
            can_select_hidden_extension: false,
            default_name,
            directory: clean_directory(directory),
            required_extension: Some(extension.to_owned()),
        }
    }

    /// The paths to resolve with: the chosen ones, normalized.
    ///
    /// Absolute paths only (a panel always answers those; a relative one
    /// would be a bug upstream and is dropped rather than resolved against an
    /// unknown working directory). A save answer gains
    /// [`Self::required_extension`] if the panel did not already add it. No
    /// answer is ever an error: cancel is an empty answer.
    pub fn finish(&self, paths: Vec<String>) -> Vec<String> {
        paths
            .into_iter()
            .filter(|path| paths::is_absolute_native_path(path))
            .map(|path| match &self.required_extension {
                Some(extension) => paths::ensure_extension(&path, extension),
                None => path,
            })
            .collect()
    }

    /// The configuration a correctly configured panel reports back.
    ///
    /// The macOS probe reads the same fields off the real AppKit object, so a
    /// property that silently fails to apply (a renamed selector, a macOS
    /// version ignoring a deprecated setter) fails the native test instead of
    /// shipping.
    pub fn expected_config(&self) -> PanelConfig {
        PanelConfig {
            kind: self.kind.as_str().to_owned(),
            app_running: true,
            can_choose_files: self.can_choose_files,
            can_choose_directories: self.can_choose_directories,
            allows_multiple_selection: self.allows_multiple_selection,
            allows_other_file_types: self.allows_other_file_types,
            can_create_directories: self.can_create_directories,
            // AppKit ignores the hidden-extension flag unless the user may
            // toggle it (we do not allow that), so a configured panel reports
            // the extension visible.
            extension_hidden: false,
            can_select_hidden_extension: self.can_select_hidden_extension,
            allowed_file_types: self.allowed_file_types.clone(),
            name_field_value: self.default_name.clone(),
            prompt: self.prompt.clone(),
            message: self.message.clone(),
            title: self.title.clone(),
        }
    }
}

/// A directory the panel may start in: an absolute path, else the system's
/// choice.
fn clean_directory(directory: Option<String>) -> Option<String> {
    directory.filter(|path| paths::is_absolute_native_path(path))
}

/// What a configured panel reports: the read-back the native test asserts and
/// the shell can show while diagnosing a panel that misbehaves.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct PanelConfig {
    /// `"open"` or `"save"`; empty when no panel could be configured.
    pub kind: String,
    /// Whether a running `NSApplication` was there to own the panel. False in
    /// the headless test runner, where no panel exists at all.
    pub app_running: bool,
    /// `NSOpenPanel.canChooseFiles`.
    pub can_choose_files: bool,
    /// `NSOpenPanel.canChooseDirectories`.
    pub can_choose_directories: bool,
    /// `NSOpenPanel.allowsMultipleSelection`.
    pub allows_multiple_selection: bool,
    /// `NSSavePanel.allowsOtherFileTypes`.
    pub allows_other_file_types: bool,
    /// `NSSavePanel.canCreateDirectories`.
    pub can_create_directories: bool,
    /// `NSSavePanel.isExtensionHidden`.
    pub extension_hidden: bool,
    /// `NSSavePanel.canSelectHiddenExtension`.
    pub can_select_hidden_extension: bool,
    /// `NSSavePanel.allowedFileTypes`, as the panel reports them.
    pub allowed_file_types: Vec<String>,
    /// `NSSavePanel.nameFieldStringValue`: the save panel's starting file name
    /// (empty for the open panels, whose name field is not ours to set).
    pub name_field_value: String,
    /// `NSSavePanel.prompt` (the confirm button's label).
    pub prompt: String,
    /// `NSSavePanel.message` (the label above the name field).
    pub message: String,
    /// `NSSavePanel.title`.
    pub title: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn abs(relative: &str) -> String {
        #[cfg(windows)]
        {
            format!(r"C:\{}", relative.replace('/', r"\"))
        }
        #[cfg(not(windows))]
        {
            format!("/{relative}")
        }
    }

    #[test]
    fn open_videos_enables_video_containers_only() {
        let dir = abs("tmp");
        let spec = PanelSpec::open_videos(true, Some(dir.clone()));
        assert_eq!(spec.kind, PanelKind::Open);
        assert!(spec.can_choose_files && !spec.can_choose_directories);
        assert!(spec.allows_multiple_selection);
        assert!(spec.allowed_file_types.contains(&"mp4".to_owned()));
        assert!(spec.allowed_file_types.contains(&"mkv".to_owned()));
        assert!(!spec.allowed_file_types.contains(&"gpls".to_owned()));
        assert_eq!(spec.directory.as_deref(), Some(dir.as_str()));
        // Single selection is what the user asked for, not a default.
        assert!(!PanelSpec::open_videos(false, None).allows_multiple_selection);
        assert_eq!(PanelSpec::open_videos(false, None).directory, None);
        // A relative directory is the system's choice, never the CWD.
        assert_eq!(
            PanelSpec::open_videos(false, Some("Movies".to_owned())).directory,
            None
        );
    }

    #[test]
    fn folder_and_playlist_panels_pick_the_right_thing() {
        let folder = PanelSpec::open_folder(None);
        assert!(!folder.can_choose_files && folder.can_choose_directories);
        assert!(!folder.allows_multiple_selection, "one folder");
        assert!(folder.allowed_file_types.is_empty());
        assert!(folder.can_create_directories);

        let playlist = PanelSpec::open_playlist(None);
        assert!(playlist.can_choose_files && !playlist.can_choose_directories);
        assert_eq!(playlist.allowed_file_types, ["gpls"]);
        let sample = abs("a/list.GPLS");
        assert_eq!(playlist.finish(vec![sample.clone()]), [sample]);
    }

    #[test]
    fn save_panels_name_and_extend_the_file() {
        let spec = PanelSpec::save_playlist("My Grid", None);
        assert_eq!(spec.kind, PanelKind::Save);
        assert_eq!(spec.default_name, "My Grid.gpls");
        assert!(!spec.allows_other_file_types);
        assert!(!spec.can_select_hidden_extension);
        assert!(spec.can_create_directories);
        assert_eq!(spec.allowed_file_types, ["gpls"]);
        assert_eq!(spec.prompt, "Save");

        // An empty or unusable name still opens a valid save panel.
        assert_eq!(
            PanelSpec::save_playlist("  ", None).default_name,
            "Playlist.gpls"
        );
        assert_eq!(
            PanelSpec::save_playlist("a/b", None).default_name,
            "ab.gpls"
        );
        assert_eq!(
            PanelSpec::save_playlist("x.gpls", None).default_name,
            "x.gpls"
        );
        assert_eq!(
            PanelSpec::save_snapshot("shot", None).default_name,
            "shot.png"
        );
        assert_eq!(
            PanelSpec::save_snapshot("", None).default_name,
            "Snapshot.png"
        );
    }

    #[test]
    fn answers_are_normalized_and_never_an_error() {
        let one = abs("a/one.mp4");
        let two = abs("a/two.mkv");
        let open = PanelSpec::open_videos(true, None);
        assert_eq!(
            open.finish(vec![one.clone(), two.clone()]),
            [one, two],
            "selection order is kept"
        );
        assert!(open.finish(Vec::new()).is_empty(), "cancel is empty");
        assert!(
            open.finish(vec!["relative.mp4".to_owned()]).is_empty(),
            "a relative answer is dropped, not invented"
        );

        let list_base = abs("a/list");
        let list_gpls = abs("a/list.gpls");
        let save = PanelSpec::save_playlist("list", None);
        assert_eq!(save.finish(vec![list_base]), [list_gpls.clone()]);
        assert_eq!(save.finish(vec![list_gpls.clone()]), [list_gpls]);
        assert!(save.finish(Vec::new()).is_empty());
    }

    #[test]
    fn expected_config_matches_the_spec_field_for_field() {
        for spec in [
            PanelSpec::open_videos(true, None),
            PanelSpec::open_folder(None),
            PanelSpec::open_playlist(None),
            PanelSpec::save_playlist("Grid", None),
            PanelSpec::save_snapshot("Shot", None),
        ] {
            let expected = spec.expected_config();
            assert!(expected.app_running);
            assert_eq!(expected.kind, spec.kind.as_str());
            assert_eq!(expected.allowed_file_types, spec.allowed_file_types);
            assert_eq!(expected.name_field_value, spec.default_name);
            assert_eq!(expected.prompt, spec.prompt);
            assert_eq!(expected.message, spec.message);
            assert_eq!(expected.title, spec.title);
            assert_eq!(expected.can_choose_files, spec.can_choose_files);
            assert_eq!(
                expected.allows_multiple_selection,
                spec.allows_multiple_selection
            );
        }
        assert_eq!(PanelConfig::default().kind, "");
        assert!(!PanelConfig::default().app_running);
    }
}
