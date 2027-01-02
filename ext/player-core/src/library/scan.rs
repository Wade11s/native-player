//! Looking a folder through for the files a cell steps through, ported from
//! upstream `gridplayer/utils/next_file.py` (`scan_folder`, `ScanRules`,
//! `FolderScan`) and `gridplayer/utils/folder_navigator.py`.
//!
//! Rules that are upstream's, verified against its source and its settings
//! defaults (`gridplayer/settings.py:226-227`):
//!
//! - **Hidden** entries are skipped when `is_skip_hidden` (default `true`):
//!   a name starting with `.`, a macOS `._` resource-fork file, a folder
//!   named like a system's own (`$RECYCLE.BIN`, `System Volume
//!   Information`, `lost+found`, `@eaDir`, `#recycle`, `#snapshot`) or one
//!   starting with `.Trash-` (a Linux desktop's per-user trash on a
//!   removable drive).
//! - **Links to folders are never followed** (`entry.is_dir(follow_symlinks
//!   = False)`): one to a folder above its own would go round for ever, and
//!   one elsewhere would play what was never under the root. A folder
//!   reached twice (a bind mount, a hard-linked directory) is entered once,
//!   by its `(device, inode)`.
//! - **The budget** (`folder_max_entries`, default 50000) counts every entry
//!   looked at — files *and* folders — and a scan that spends it is reported
//!   `is_truncated`, with upstream's own warning text.
//! - **A folder that cannot be read is passed over**, never an error.
//! - **Recursion is bounded by `dir_root`**: the walk starts at the root and
//!   only ever descends, so a folder outside it can never be scanned.
//!
//! The files come back in the order a person would play them: a folder's own
//! files first, then its subfolders', each group by [`natural_key`], which is
//! exactly the order [`order_key`] gives when the whole list is sorted. The
//! walk keeps upstream's depth-first order (so the same files are cut by a
//! spent budget) and [`FolderScan::is_sorted`] proves the two agree.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::extensions::{MediaKind, media_kind};
use super::natural::{MAX_MISSING_FILES, NaturalKey, order_key};

/// Upstream `_CLUTTER_DIRS`: folders a system keeps its own things in.
const CLUTTER_DIRS: &[&str] = &[
    "$recycle.bin",
    "system volume information",
    "lost+found",
    "@eadir",
    "#recycle",
    "#snapshot",
];

/// Upstream `_CLUTTER_DIR_PREFIXES`: one trash per user on a removable drive.
const CLUTTER_DIR_PREFIXES: &[&str] = &[".trash-"];

/// Upstream `ScanRules`: how a folder is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanRules {
    /// Whether hidden and system entries are passed over.
    pub is_skip_hidden: bool,
    /// How many files and folders to look at before stopping, `0` for no
    /// limit (upstream `playlist/folder_max_entries`, default 50000).
    pub max_entries: usize,
}

impl Default for ScanRules {
    fn default() -> Self {
        Self {
            is_skip_hidden: true,
            max_entries: 50_000,
        }
    }
}

/// Upstream `FolderScan`: the files found under a root, in play order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderScan {
    /// The folder that was looked through.
    pub root: PathBuf,
    /// The media files, in the order they are played in.
    pub files: Vec<PathBuf>,
    /// The sort key of each file, kept to find a file's place by.
    pub keys: Vec<Vec<super::natural::KeyStep>>,
    /// The limit was reached before every folder was looked through.
    pub is_truncated: bool,
}

impl FolderScan {
    /// The warning shown when the budget was spent, in upstream's words
    /// (`folder_navigator.py:201`): the count is the limit itself.
    pub fn truncation_notice(&self, rules: ScanRules) -> Option<String> {
        self.is_truncated.then(|| {
            format!(
                "Stopped looking after {} files and folders",
                rules.max_entries
            )
        })
    }

    /// Only the files of these kinds, in the same order (upstream
    /// `FolderScan.of_kinds`).
    pub fn of_kinds(&self, kinds: &[MediaKind]) -> Self {
        let kept: Vec<usize> = self
            .files
            .iter()
            .enumerate()
            .filter(|(_, path)| {
                path.file_name()
                    .is_some_and(|name| kinds.contains(&media_kind(&name.to_string_lossy())))
            })
            .map(|(place, _)| place)
            .collect();

        Self {
            root: self.root.clone(),
            files: kept
                .iter()
                .map(|place| self.files[*place].clone())
                .collect(),
            keys: kept.iter().map(|place| self.keys[*place].clone()).collect(),
            is_truncated: self.is_truncated,
        }
    }

    /// Whether the walk's order and sorting by `order_key` agree (they must:
    /// a test asserts it over tricky trees).
    pub fn is_sorted(&self) -> bool {
        self.keys.windows(2).all(|pair| pair[0] <= pair[1])
    }

    /// Where the current file is among them, or would be, and whether it is
    /// there (upstream `FolderScan._place`).
    pub fn place(&self, current: &Path) -> (usize, bool) {
        let key = order_key(current, &self.root);
        let place = self.keys.partition_point(|known| *known < key);

        // A name told apart by its case alone sorts beside the file it names
        // where the case does not count; it is a file of its own only where
        // it does.
        for found in [Some(place), place.checked_sub(1)].into_iter().flatten() {
            if found < self.files.len() && (self.keys[found] == key || self.files[found] == current)
            {
                return (found, true);
            }
        }

        (place, false)
    }

    /// The file so many places on from the current one, round the end back to
    /// the start (upstream `FolderScan.neighbour`).
    pub fn neighbour(&self, current: &Path, step: i64) -> Option<PathBuf> {
        if self.files.is_empty() {
            return None;
        }

        let (place, is_found) = self.place(current);
        let target = super::natural::neighbour_place(place as i64, is_found, step);
        let (wrapped, _) = super::natural::wrapped_place(target, self.files.len());

        Some(self.files[wrapped].clone())
    }

    /// The next file along that is still there, `None` where there is none,
    /// or too many in a row are gone for these to be the files there are now
    /// (upstream `FolderScan.existing_neighbour`, bounded by
    /// [`MAX_MISSING_FILES`]).
    pub fn existing_neighbour(
        &self,
        current: &Path,
        step: i64,
        exists: &dyn Fn(&Path) -> bool,
    ) -> Option<PathBuf> {
        let mut file = self.neighbour(current, step)?;

        for _ in 0..MAX_MISSING_FILES {
            if file == current || exists(&file) {
                return Some(file);
            }
            file = self.neighbour(&file, step)?;
        }

        None
    }
}

/// Upstream `cell_kinds`: the kinds of file a cell steps through from the
/// one playing.
pub fn cell_kinds(kinds: crate::playlist::enums::FolderKinds, current: &Path) -> Vec<MediaKind> {
    use crate::playlist::enums::FolderKinds;

    let current_name = current
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();

    match kinds {
        FolderKinds::Same => vec![media_kind(&current_name)],
        FolderKinds::Videos => vec![MediaKind::Video],
        FolderKinds::Music => vec![MediaKind::Audio],
        FolderKinds::Pictures => vec![MediaKind::Picture],
        FolderKinds::VideosMusic => vec![MediaKind::Video, MediaKind::Audio],
        FolderKinds::VideosPictures => vec![MediaKind::Video, MediaKind::Picture],
        FolderKinds::MusicPictures => vec![MediaKind::Audio, MediaKind::Picture],
        FolderKinds::Everything => MediaKind::ALL.to_vec(),
    }
}

/// Upstream `scan_folder`: the media files in a folder, and in its subfolders
/// if asked for.
pub fn scan_folder(root: &Path, is_recursive: bool, rules: ScanRules) -> FolderScan {
    let mut files: Vec<PathBuf> = Vec::new();
    let mut budget = Budget::new(rules.max_entries);

    // Depth first, a folder's subfolders put on in reverse so the first of
    // them is the next one looked into (upstream `scan_folder`).
    let mut folders: Vec<PathBuf> = vec![root.to_path_buf()];
    let mut seen: HashSet<(u64, u64)> = HashSet::new();

    while !folders.is_empty() && !budget.is_spent {
        let Some(folder) = folders.pop() else {
            break;
        };

        let (folder_files, subfolders) =
            folder_entries(&folder, &rules, &mut seen, is_recursive, &mut budget);

        files.extend(folder_files);
        folders.extend(subfolders.into_iter().rev());
    }

    let is_truncated = budget.is_spent || !folders.is_empty();
    let keys = files.iter().map(|path| order_key(path, root)).collect();

    FolderScan {
        root: root.to_path_buf(),
        files,
        keys,
        is_truncated,
    }
}

/// How many more files and folders may be looked at (upstream `_Budget`).
struct Budget {
    left: Option<usize>,
    is_spent: bool,
}

impl Budget {
    fn new(limit: usize) -> Self {
        Self {
            left: (limit > 0).then_some(limit),
            is_spent: false,
        }
    }

    fn take(&mut self) -> bool {
        match self.left {
            None => true,
            Some(0) => {
                self.is_spent = true;
                false
            }
            Some(left) => {
                self.left = Some(left - 1);
                true
            }
        }
    }
}

/// A folder's media files and the subfolders to look into, each sorted by
/// name (upstream `_folder_entries`).
fn folder_entries(
    folder: &Path,
    rules: &ScanRules,
    seen: &mut HashSet<(u64, u64)>,
    is_recursive: bool,
    budget: &mut Budget,
) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut files: Vec<(NaturalKey, PathBuf)> = Vec::new();
    let mut subfolders: Vec<(NaturalKey, PathBuf)> = Vec::new();

    let Ok(entries) = std::fs::read_dir(folder) else {
        // A folder that cannot be read is passed over.
        return (Vec::new(), Vec::new());
    };

    for entry in entries.flatten() {
        if !budget.take() {
            break;
        }

        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };

        if rules.is_skip_hidden && is_hidden(name) {
            continue;
        }

        let path = entry.path();

        if is_recursive && is_folder_to_enter(&path, seen) {
            subfolders.push((NaturalKey::new(name), path));
        } else if super::extensions::is_media_file_name(name) && is_file(&path) {
            files.push((NaturalKey::new(name), path));
        }
    }

    files.sort_by(|one, other| one.0.cmp(&other.0));
    subfolders.sort_by(|one, other| one.0.cmp(&other.0));

    (
        files.into_iter().map(|(_, path)| path).collect(),
        subfolders.into_iter().map(|(_, path)| path).collect(),
    )
}

/// Whether an entry is a regular file. A link to a file **is** followed, as
/// upstream's `entry.is_file()` does; only links to folders are refused.
fn is_file(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|metadata| metadata.is_file())
}

/// Whether a folder may be entered (upstream `_is_folder_to_enter`): never a
/// link to a folder, never the same folder twice.
fn is_folder_to_enter(path: &Path, seen: &mut HashSet<(u64, u64)>) -> bool {
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return false;
    };

    // A link is passed over: one to a folder above it would go round for
    // ever, and one elsewhere would play what was never under the root.
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return false;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;

        let folder_id = (metadata.dev(), metadata.ino());
        if !seen.insert(folder_id) {
            return false;
        }
    }
    #[cfg(not(unix))]
    {
        let _ = seen;
    }

    true
}

/// Upstream `_is_hidden`: a dot file everywhere but Windows, a macOS `._`
/// resource-fork file, or a system's own clutter folder.
pub fn is_hidden(name: &str) -> bool {
    if name.starts_with("._") {
        return true;
    }

    let folded = super::natural::casefold(name);

    if CLUTTER_DIRS.contains(&folded.as_str())
        || CLUTTER_DIR_PREFIXES
            .iter()
            .any(|prefix| folded.starts_with(prefix))
    {
        return true;
    }

    name.starts_with('.')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_tree(root: &Path, files: &[&str]) {
        for file in files {
            let path = root.join(file);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).expect("tree parent");
            }
            std::fs::write(&path, b"x").expect("tree file");
        }
    }

    #[test]
    fn hidden_names_are_recognized() {
        assert!(is_hidden(".hidden.mp4"));
        assert!(is_hidden("._clip.mp4"));
        assert!(is_hidden("$RECYCLE.BIN"));
        assert!(is_hidden(".Trash-501"));
        assert!(is_hidden("@eaDir"));
        assert!(!is_hidden("clip.mp4"));
        assert!(is_hidden("..weird.mp4"));
    }

    #[test]
    fn a_flat_scan_orders_naturally_and_skips_hidden() {
        let dir = tempfile::tempdir().expect("temp dir");
        write_tree(
            dir.path(),
            &[
                "clip10.mp4",
                "clip2.mp4",
                "clip 1.mp4",
                ".hidden.mp4",
                "notes.txt",
                "sub/nested.mp4",
            ],
        );

        let scan = scan_folder(
            dir.path(),
            false,
            ScanRules {
                is_skip_hidden: true,
                max_entries: 0,
            },
        );
        let names: Vec<String> = scan
            .files
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();

        assert_eq!(names, vec!["clip2.mp4", "clip10.mp4", "clip 1.mp4"]);
        assert!(!scan.is_truncated);

        let with_hidden = scan_folder(
            dir.path(),
            false,
            ScanRules {
                is_skip_hidden: false,
                max_entries: 0,
            },
        );
        assert!(with_hidden.files.len() > scan.files.len());
    }

    #[test]
    fn recursion_stays_under_the_root_and_orders_files_before_subfolders() {
        let dir = tempfile::tempdir().expect("temp dir");
        write_tree(
            dir.path(),
            &[
                "root/a.mp4",
                "root/sub/b.mp4",
                "root/sub2/c.mp4",
                "root/2.mp4",
            ],
        );

        let scan = scan_folder(&dir.path().join("root"), true, ScanRules::default());
        let relative: Vec<String> = scan
            .files
            .iter()
            .map(|path| {
                path.strip_prefix(dir.path().join("root"))
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();

        assert_eq!(relative, vec!["2.mp4", "a.mp4", "sub/b.mp4", "sub2/c.mp4"]);
        assert!(scan.is_sorted());
    }

    #[test]
    fn a_symlinked_folder_is_never_followed() {
        let dir = tempfile::tempdir().expect("temp dir");
        let outside = dir.path().join("outside");
        let inside = dir.path().join("inside");
        std::fs::create_dir_all(&outside).expect("outside");
        std::fs::create_dir_all(&inside).expect("inside");
        std::fs::write(outside.join("secret.mp4"), b"x").expect("outside file");
        std::fs::write(inside.join("clip.mp4"), b"x").expect("inside file");

        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, inside.join("link")).expect("symlink");

        let scan = scan_folder(&inside, true, ScanRules::default());
        let names: Vec<String> = scan
            .files
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();

        assert_eq!(names, vec!["clip.mp4"]);
        assert!(
            scan.files.iter().all(|path| !path.ends_with("secret.mp4")),
            "no traversal outside the root"
        );
    }

    #[test]
    fn the_budget_truncates_with_upstream_wording() {
        let dir = tempfile::tempdir().expect("temp dir");
        write_tree(dir.path(), &["a.mp4", "b.mp4", "c.mp4"]);

        let rules = ScanRules {
            is_skip_hidden: true,
            max_entries: 2,
        };
        let scan = scan_folder(dir.path(), false, rules);

        assert!(scan.is_truncated);
        assert_eq!(
            scan.truncation_notice(rules).as_deref(),
            Some("Stopped looking after 2 files and folders")
        );
        assert!(scan.files.len() <= 2);
    }

    #[test]
    fn a_missing_file_is_stepped_over_within_the_missing_bound() {
        let dir = tempfile::tempdir().expect("temp dir");
        write_tree(dir.path(), &["a.mp4", "b.mp4", "c.mp4"]);
        let scan = scan_folder(dir.path(), false, ScanRules::default());

        let current = dir.path().join("a.mp4");
        let gone: Vec<PathBuf> = vec![dir.path().join("b.mp4")];
        let exists = |path: &Path| !gone.iter().any(|gone| gone == path);

        assert_eq!(
            scan.existing_neighbour(&current, 1, &exists),
            Some(dir.path().join("c.mp4"))
        );
        // Everything gone: the walk is bounded by MAX_MISSING_FILES and
        // comes back round to the file it started from (upstream's
        // `file_path == current` stop), never looping for ever.
        assert_eq!(
            scan.existing_neighbour(&current, 1, &|_| false),
            Some(current.clone())
        );
        assert_eq!(MAX_MISSING_FILES, 10);
    }

    #[test]
    fn an_unreadable_folder_is_passed_over() {
        let dir = tempfile::tempdir().expect("temp dir");
        let scan = scan_folder(
            &dir.path().join("does-not-exist"),
            false,
            ScanRules::default(),
        );
        assert!(scan.files.is_empty());
    }

    #[test]
    fn of_kinds_filters_in_the_same_order() {
        let dir = tempfile::tempdir().expect("temp dir");
        write_tree(dir.path(), &["clip.mp4", "track.mp3", "cover.png"]);
        let scan = scan_folder(dir.path(), false, ScanRules::default());

        let videos = scan.of_kinds(&[MediaKind::Video]);
        let names: Vec<String> = videos
            .files
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["clip.mp4"]);

        let sound = scan.of_kinds(&[MediaKind::Audio]);
        assert_eq!(sound.files.len(), 1);
        assert!(sound.files[0].ends_with("track.mp3"));
    }

    #[test]
    fn cell_kinds_resolves_same_to_the_playing_file() {
        use crate::playlist::enums::FolderKinds;

        assert_eq!(
            cell_kinds(FolderKinds::Same, Path::new("/a/track.mp3")),
            vec![MediaKind::Audio]
        );
        assert_eq!(
            cell_kinds(FolderKinds::VideosMusic, Path::new("/a/x")),
            vec![MediaKind::Video, MediaKind::Audio]
        );
    }
}
