//! Window titles: the port of upstream GridPlayer's `window_title`,
//! `video_name`, `video_shown_alone` and `PlaylistManager.update_window_title`
//! at upstream commit `0d395209d6a59a98c64019ab0fbe92d147602f83`:
//!
//! - `gridplayer/player/managers/playlist.py:35-50` — `window_title` (the
//!   template, the `[*]` escaping and the app-name fallback);
//! - `gridplayer/player/managers/playlist.py:325-355` —
//!   `PlaylistManager.update_window_title` (the change-only push, the file path
//!   and the modified flag);
//! - `gridplayer/player/managers/single_mode.py:10-28` — `video_shown_alone`
//!   and `video_name` (Single Mode's big one, else the only video);
//!
//! pinned by `tests/fixtures/windowing/window_title_oracle.json`.
//!
//! Two layers, because Qt and NSH answer differently:
//!
//! - [`window_title_qt_template`] is upstream's exact string, `[*]` standing
//!   for the "playlist has changes" marker Qt substitutes. It is what the
//!   golden oracle records (`raw_qt_template`), so it is kept verbatim.
//! - [`display_title_from_template`] is what Qt *shows* for that template
//!   (`final_display_title` in the oracle): `[*]` becomes `*` while the
//!   playlist has changes and disappears otherwise, and an empty title falls
//!   back to the playlist file's name (the `[*]`-less base name) or the app's
//!   name.
//!
//! NSH's window has one plain string title and no document path or native
//! edited flag (`WindowAttributes.title`, `.nsh/types/nsh/desktop.d.ts`), so
//! the file name and the `*` marker are composed **into** the string. The raw
//! template and the separate path/modified state stay in
//! [`WindowTitleController`] so the "tell the system only of a change"
//! behavior upstream tests keeps being exercised call for call: the oracle's
//! `told_trace` replays exactly.

use std::path::Path;

/// The app's name in a title when no playlist names the window
/// (`gridplayer.version.__display_name__` upstream).
pub const DEFAULT_APP_NAME: &str = "NativePlayer";

/// Upstream `window_title(video_title, playlist_path)`: the title template,
/// `""` to leave the window to the playlist's name or the app's, and `[*]`
/// where Qt puts the `*` of a playlist with changes.
///
/// A `[*]` of a video's own name, or of the playlist file's, is said as
/// `[*][*]` so it shows as it is.
pub fn window_title_qt_template(
    video_title: Option<&str>,
    playlist_path: Option<&Path>,
    app_name: &str,
) -> String {
    let Some(video_title) = video_title else {
        return String::new();
    };

    let video_title = video_title.replace("[*]", "[*][*]");

    match playlist_path.and_then(Path::file_name).and_then(|n| n.to_str()) {
        None => format!("{video_title} - {app_name}"),
        Some(playlist_name) => {
            let playlist_name = playlist_name.replace("[*]", "[*][*]");
            format!("{video_title} - {playlist_name}[*]")
        }
    }
}

/// What Qt shows for a [`window_title_qt_template`] result: the changes
/// marker in place of a `[*]`, the playlist file's base name when the template
/// is empty, and the app's name when there is no playlist either.
///
/// The escaping upstream does is kept as it behaves: a `[*]` of a name's own
/// is said as `[*][*]` and shows as a literal `[*]`, while the playlist's own
/// `[*]` — the last lone one — is the marker (`*` while the playlist has
/// changes, nothing otherwise). The golden oracle records exactly that
/// (`odd [*] name - l.gpls*`), so the pair rule is implemented rather than a
/// plain replace.
///
/// The one place NSH diverges from Qt is a template that was **never set**:
/// Qt then shows the app's name even with a playlist open. NSH always sets a
/// title, so an empty template with a playlist shows the file's name — the
/// state upstream reaches as soon as it updates the title at all (its
/// `test_several_videos_in_a_playlist` and `test_a_playlist_keeps_its_name`
/// record exactly that). See ADR 0009.
pub fn display_title_from_template(
    raw_title: &str,
    playlist_path: Option<&str>,
    is_modified: bool,
    app_name: &str,
) -> String {
    if !raw_title.is_empty() {
        return substitute_markers(raw_title, is_modified);
    }

    match playlist_path.filter(|path| !path.is_empty()) {
        None => app_name.to_owned(),
        Some(path) => {
            let name = Path::new(path)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(path);
            if is_modified {
                format!("{name}*")
            } else {
                name.to_owned()
            }
        }
    }
}

/// Qt's title substitution as upstream's escaping relies on it: `[*][*]` is a
/// literal `[*]`, and the first lone `[*]` is the changes marker (any further
/// lone one is dropped, as Qt warns and drops it).
fn substitute_markers(raw_title: &str, is_modified: bool) -> String {
    const PLACEHOLDER: &str = "[*]";

    let mut result = String::with_capacity(raw_title.len());
    let mut rest = raw_title;
    let mut has_marker = false;

    while let Some(index) = rest.find(PLACEHOLDER) {
        result.push_str(&rest[..index]);
        let after = &rest[index + PLACEHOLDER.len()..];

        if let Some(escaped) = after.strip_prefix(PLACEHOLDER) {
            // An escaped `[*]` of a name's own shows as it is.
            result.push_str(PLACEHOLDER);
            rest = escaped;
            continue;
        }

        if !has_marker {
            has_marker = true;
            if is_modified {
                result.push('*');
            }
        }
        rest = after;
    }

    result.push_str(rest);
    result
}

/// What a video is called: its title, or its file's or link's name
/// (upstream `video_name`).
///
/// Python's truthiness is kept: an empty title falls back to `uri_name`.
pub fn video_name(title: Option<&str>, uri_name: &str) -> String {
    match title.filter(|title| !title.is_empty()) {
        Some(title) => title.to_owned(),
        None => uri_name.to_owned(),
    }
}

/// The one video in sight on its own, `None` with several: the only one open,
/// or in Single Mode the one shown big, not those in the strip (upstream
/// `video_shown_alone`).
///
/// In Single Mode the big video stays the named one until Single Mode hears it
/// closed, so a big one no longer among `blocks` names nothing.
pub fn video_shown_alone<'a>(input: &'a TitleInput) -> Option<&'a TitleBlockInput> {
    if input.single_mode {
        let big = input.single_mode_video_id.as_deref()?;
        return input.blocks.iter().find(|block| block.id == big);
    }

    if input.blocks.len() == 1 {
        input.blocks.first()
    } else {
        None
    }
}

use nsh_core::prelude::*;

/// One video as the title sees it (`FakeBlock` in upstream's tests).
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct TitleBlockInput {
    /// The cell's id (upstream's `FakeBlock` identity).
    pub id: String,
    /// The video's own title, `null`/empty until one is set.
    pub title: Option<String>,
    /// What the file or link is called (`video_params.uri_name`).
    pub uri_name: String,
}

/// Everything the title depends on: the cells, Single Mode's big one, the
/// playlist file and whether it has changes.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct TitleInput {
    /// The open videos, in order (`ctx.video_blocks`).
    pub blocks: Vec<TitleBlockInput>,
    /// Whether Single Mode is on.
    pub single_mode: bool,
    /// Single Mode's big video id, `null` when it heard none.
    pub single_mode_video_id: Option<String>,
    /// The playlist file's absolute path, `null` for none.
    pub playlist_path: Option<String>,
    /// Whether the playlist has unsaved changes (Qt's `isWindowModified`).
    pub is_modified: bool,
}

/// What the native window was told, and what changed in this update.
///
/// `changes` lists `title`, `path` and `modified` in the order upstream tells
/// them, so the oracle's `told_trace` replays exactly. `display_title` is the
/// plain string NSH's window shows.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct WindowTitleUpdate {
    /// The Qt-style template (`[*]` marker), `""` when upstream leaves the
    /// title unset.
    pub raw_title: String,
    /// The plain title to give NSH's window.
    pub display_title: String,
    /// The playlist file's path, `null` for none.
    pub file_path: Option<String>,
    /// Whether the playlist has unsaved changes.
    pub modified: bool,
    /// Which of `title`, `path`, `modified` changed, in that order.
    pub changes: Vec<String>,
}

impl WindowTitleUpdate {
    /// Whether the plain title NSH shows changed (the only observable there).
    pub fn display_changed(&self) -> bool {
        self.changes.iter().any(|change| change == "title")
    }
}

/// The state machine behind the title: upstream's
/// `PlaylistManager.update_window_title`, with the native window replaced by
/// returned updates so the push can be made wherever the window lives.
///
/// It remembers what the window was last told; an update that changes nothing
/// answers `None`, and no native call is made (upstream
/// `test_the_system_is_told_only_of_a_change`: three unchanged updates, zero
/// calls).
#[derive(Debug, Clone)]
pub struct WindowTitleController {
    app_name: String,
    is_video_title_enabled: bool,
    raw_title: String,
    file_path: Option<String>,
    modified: bool,
    last_input: Option<TitleInput>,
}

impl Default for WindowTitleController {
    fn default() -> Self {
        Self::new(DEFAULT_APP_NAME)
    }
}

impl WindowTitleController {
    /// A controller that names the window after the video and `app_name`.
    pub fn new(app_name: impl Into<String>) -> Self {
        Self {
            app_name: app_name.into(),
            is_video_title_enabled: true,
            raw_title: String::new(),
            file_path: None,
            modified: false,
            last_input: None,
        }
    }

    /// The app's name in a title.
    pub fn app_name(&self) -> &str {
        &self.app_name
    }

    /// Sets the app's name (a rename, or a test's `GridPlayer`).
    pub fn set_app_name(&mut self, app_name: impl Into<String>) {
        self.app_name = app_name.into();
    }

    /// Whether the video alone is named in the title (`_is_video_title`).
    pub fn is_video_title_enabled(&self) -> bool {
        self.is_video_title_enabled
    }

    /// The plain title the window shows right now.
    pub fn display_title(&self) -> String {
        display_title_from_template(
            &self.raw_title,
            self.file_path.as_deref(),
            self.modified,
            &self.app_name,
        )
    }

    /// Tells the controller what the window's inputs are **without** telling
    /// the window anything: the cells, the playlist and its changes, ready for
    /// the next [`Self::update`] (or a menu toggle) to use. The app sets them
    /// as the grid changes; nothing is pushed until a title differs.
    pub fn remember_input(&mut self, input: TitleInput) {
        self.last_input = Some(input);
    }

    /// Upstream `set_video_title_in_window`: turns the video's name on or off
    /// and updates the title with what the controller last saw.
    pub fn set_video_title_enabled(&mut self, is_on: bool) -> Option<WindowTitleUpdate> {
        self.is_video_title_enabled = is_on;
        let input = self.last_input.clone().unwrap_or_default();
        self.update(&input)
    }

    /// Upstream `update_window_title`: composes the title, the playlist path
    /// and the modified flag, and answers what to tell the window — `None`
    /// when it already knows all three.
    pub fn update(&mut self, input: &TitleInput) -> Option<WindowTitleUpdate> {
        self.last_input = Some(input.clone());

        let alone = if self.is_video_title_enabled {
            video_shown_alone(input)
        } else {
            None
        };
        let video_title = alone.map(|block| video_name(block.title.as_deref(), &block.uri_name));
        let playlist_path = input
            .playlist_path
            .as_deref()
            .filter(|path| !path.is_empty());
        let raw_title = window_title_qt_template(
            video_title.as_deref(),
            playlist_path.map(Path::new),
            &self.app_name,
        );
        let is_modified = if playlist_path.is_some() {
            input.is_modified
        } else {
            false
        };

        let mut changes = Vec::new();
        if raw_title != self.raw_title {
            changes.push("title".to_owned());
        }
        if playlist_path.map(str::to_owned) != self.file_path {
            changes.push("path".to_owned());
        }
        if is_modified != self.modified {
            changes.push("modified".to_owned());
        }

        self.raw_title = raw_title.clone();
        self.file_path = playlist_path.map(str::to_owned);
        self.modified = is_modified;

        if changes.is_empty() {
            return None;
        }

        Some(WindowTitleUpdate {
            display_title: self.display_title(),
            raw_title,
            file_path: self.file_path.clone(),
            modified: self.modified,
            changes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(id: &str, title: Option<&str>, uri_name: &str) -> TitleBlockInput {
        TitleBlockInput {
            id: id.to_owned(),
            title: title.map(str::to_owned),
            uri_name: uri_name.to_owned(),
        }
    }

    #[test]
    fn a_video_title_gains_the_app_name() {
        assert_eq!(
            window_title_qt_template(Some("Sunset"), None, "GridPlayer"),
            "Sunset - GridPlayer"
        );
    }

    #[test]
    fn a_playlist_gains_the_changes_marker() {
        assert_eq!(
            window_title_qt_template(Some("Sunset"), Some(Path::new("/a/list.gpls")), "GridPlayer"),
            "Sunset - list.gpls[*]"
        );
    }

    #[test]
    fn no_video_title_leaves_the_title_to_the_platform() {
        assert_eq!(
            window_title_qt_template(None, Some(Path::new("/a/list.gpls")), "GridPlayer"),
            ""
        );
    }

    #[test]
    fn a_placeholder_of_a_name_own_shows_as_it_is() {
        assert_eq!(
            window_title_qt_template(
                Some("odd [*] name"),
                Some(Path::new("/a/show[*].gpls")),
                "GridPlayer"
            ),
            "odd [*][*] name - show[*][*].gpls[*]"
        );
        assert_eq!(
            display_title_from_template(
                "odd [*][*] name - show[*][*].gpls[*]",
                Some("/a/show[*].gpls"),
                true,
                "GridPlayer"
            ),
            "odd [*] name - show[*].gpls*"
        );
        assert_eq!(
            display_title_from_template(
                "odd [*][*] name - show[*][*].gpls[*]",
                Some("/a/show[*].gpls"),
                false,
                "GridPlayer"
            ),
            "odd [*] name - show[*].gpls"
        );
    }

    #[test]
    fn an_empty_template_falls_back_to_the_playlist_then_the_app() {
        assert_eq!(
            display_title_from_template("", Some("/a/list.gpls"), false, "GridPlayer"),
            "list.gpls"
        );
        assert_eq!(
            display_title_from_template("", Some("/a/list.gpls"), true, "GridPlayer"),
            "list.gpls*"
        );
        assert_eq!(
            display_title_from_template("", None, false, "GridPlayer"),
            "GridPlayer"
        );
    }

    #[test]
    fn a_name_goes_by_the_title_then_the_file() {
        assert_eq!(video_name(Some("Sunset"), "clip.mp4"), "Sunset");
        assert_eq!(video_name(None, "clip.mp4"), "clip.mp4");
        assert_eq!(video_name(Some(""), "clip.mp4"), "clip.mp4");
    }

    #[test]
    fn the_only_video_is_shown_alone() {
        let one = TitleInput {
            blocks: vec![block("one", Some("Sunset"), "clip.mp4")],
            ..TitleInput::default()
        };
        assert_eq!(video_shown_alone(&one).map(|block| block.id.as_str()), Some("one"));

        let several = TitleInput {
            blocks: vec![block("a", None, "a.mp4"), block("b", None, "b.mp4")],
            ..TitleInput::default()
        };
        assert!(video_shown_alone(&several).is_none());
        assert!(video_shown_alone(&TitleInput::default()).is_none());
    }

    #[test]
    fn single_mode_names_the_big_one_and_not_a_closed_one() {
        let single = |big: Option<&str>| TitleInput {
            blocks: vec![block("a", None, "a.mp4"), block("b", None, "b.mp4")],
            single_mode: true,
            single_mode_video_id: big.map(str::to_owned),
            ..TitleInput::default()
        };

        assert_eq!(
            video_shown_alone(&single(Some("b"))).map(|block| block.id.as_str()),
            Some("b")
        );
        assert!(video_shown_alone(&single(Some("gone"))).is_none());
        assert!(video_shown_alone(&single(None)).is_none());
    }

    #[test]
    fn an_unchanged_title_tells_nothing() {
        let mut controller = WindowTitleController::new("GridPlayer");
        let input = TitleInput {
            blocks: vec![block("one", Some("Sunset"), "clip.mp4")],
            ..TitleInput::default()
        };

        let first = controller.update(&input).expect("the first update is a change");
        assert_eq!(first.raw_title, "Sunset - GridPlayer");
        assert_eq!(first.display_title, "Sunset - GridPlayer");
        assert_eq!(first.changes, ["title"]);

        for _ in 0..3 {
            assert_eq!(controller.update(&input), None);
        }
    }

    #[test]
    fn turning_the_video_title_off_keeps_the_playlists_name() {
        let mut controller = WindowTitleController::new("GridPlayer");
        let input = TitleInput {
            blocks: vec![block("one", Some("Sunset"), "clip.mp4")],
            playlist_path: Some("/a/list.gpls".to_owned()),
            ..TitleInput::default()
        };

        let first = controller.update(&input).expect("the first update is a change");
        assert_eq!(first.changes, ["title", "path"]);

        let off = controller
            .set_video_title_enabled(false)
            .expect("turning it off changes the title");
        assert_eq!(off.raw_title, "");
        assert_eq!(off.display_title, "list.gpls");
        assert_eq!(off.changes, ["title"]);

        let on = controller
            .set_video_title_enabled(true)
            .expect("turning it on changes the title back");
        assert_eq!(on.raw_title, "Sunset - list.gpls[*]");
        assert_eq!(on.display_title, "Sunset - list.gpls");
    }

    #[test]
    fn a_playlist_that_goes_away_clears_the_modified_flag() {
        let mut controller = WindowTitleController::new("GridPlayer");
        let with_playlist = TitleInput {
            blocks: vec![block("one", Some("Sunset"), "clip.mp4")],
            playlist_path: Some("/a/list.gpls".to_owned()),
            is_modified: true,
            ..TitleInput::default()
        };
        controller.update(&with_playlist);

        let without = TitleInput {
            playlist_path: None,
            is_modified: true,
            ..with_playlist
        };
        let update = controller.update(&without).expect("a change");
        assert_eq!(update.changes, ["title", "path", "modified"]);
        assert!(!update.modified);
        assert_eq!(update.display_title, "Sunset - GridPlayer");
    }
}
