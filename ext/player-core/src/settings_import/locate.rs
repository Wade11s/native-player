//! Where a legacy GridPlayer settings file may be, computed from **injected**
//! inputs so no test ever reads the user's real home directory.
//!
//! Upstream's rules (`gridplayer/utils/app_dir.py`, commit `0d39520`):
//!
//! - `get_user_data_dir_override()` reads env `GP_USER_DATA_DIR`
//!   (`ENV_USER_DATA_DIR`), expands `~`, and makes a relative value absolute
//!   against the current directory. That directory is used verbatim.
//! - Otherwise `is_portable()` (a Windows PyInstaller build with a
//!   `portable_data` directory beside the executable) makes
//!   `<exe>/portable_data` the app directory **before** any standard location is
//!   considered (`app_dir.py:43-47`: the portable check precedes the
//!   `AppDataLocation` lookup). Every other platform uses
//!   `QStandardPaths.AppDataLocation`, which is
//!   `~/Library/Application Support/GridPlayer` on macOS and
//!   `~/.config/GridPlayer` on Linux.
//! - `_Settings` always opens `<that dir>/settings.ini` with `IniFormat`.
//!
//! The candidate order here follows that priority exactly: env override, the
//! launcher's `--user-data-dir`, the portable directory, then the standard
//! locations, then the macOS plist domains. A portable build never applies on
//! macOS (`is_portable` needs Windows **and** PyInstaller), so the portable
//! candidate is unreachable here — the ordering is kept so the rule reads the
//! same as upstream's and a test can pin it.
//!
//! The `--user-data-dir` argument is GridPlayer's own launcher flag; it is
//! offered as the same kind of explicit override.
//!
//! The macOS plist candidates are added because the issue asks for them and a
//! `NativeFormat` Qt app (or an older release) stores
//! `~/Library/Preferences/<org>.<app>.plist`; both the plain and the
//! reverse-DNS domain are tried. They are secondary: the INI is what upstream
//! writes today (see [`super`] and the verification doc).

use std::collections::BTreeSet;
use std::path::PathBuf;

/// Which reader a candidate needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// A Qt `QSettings` INI file (`settings.ini`).
    Ini,
    /// A Qt `QSettings` `NativeFormat` property list.
    Plist,
}

impl Kind {
    /// The wire name the plan JSON and the shell use.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ini => "ini",
            Self::Plist => "plist",
        }
    }
}

/// One legacy settings file that could be imported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// The absolute path.
    pub path: PathBuf,
    /// How to read it.
    pub kind: Kind,
    /// A short English description of why it is a candidate (shown in the
    /// prompt, so the user can tell which GridPlayer installation it is).
    pub origin: &'static str,
}

/// The inputs the path rules read, all injected.
#[derive(Debug, Clone, Default)]
pub struct LocateInput {
    /// The home directory (`$HOME` in production, a temporary directory in a
    /// test).
    pub home_dir: PathBuf,
    /// GridPlayer's `--user-data-dir` value, if given.
    pub user_data_dir: Option<PathBuf>,
    /// `GP_USER_DATA_DIR`, if set.
    pub env_user_data_dir: Option<PathBuf>,
    /// The executable's directory (portable Windows builds only; `None`
    /// elsewhere).
    pub portable_exe_dir: Option<PathBuf>,
}

/// The candidate paths, most explicit override first, de-duplicated.
///
/// Pure: it only joins strings, so a unit test proves the rules without a
/// file system.
pub fn candidates(input: &LocateInput) -> Vec<Candidate> {
    let mut candidates = Vec::new();

    if let Some(directory) = &input.env_user_data_dir {
        candidates.push(Candidate {
            path: directory.join("settings.ini"),
            kind: Kind::Ini,
            origin: "GP_USER_DATA_DIR",
        });
    }

    if let Some(directory) = &input.user_data_dir {
        candidates.push(Candidate {
            path: directory.join("settings.ini"),
            kind: Kind::Ini,
            origin: "--user-data-dir",
        });
    }

    // Upstream checks the portable build before `AppDataLocation`
    // (`app_dir.py:43-47`), so the same order is kept here.
    if let Some(directory) = &input.portable_exe_dir {
        candidates.push(Candidate {
            path: directory.join("portable_data/settings.ini"),
            kind: Kind::Ini,
            origin: "portable data",
        });
    }

    candidates.push(Candidate {
        path: input
            .home_dir
            .join("Library/Application Support/GridPlayer/settings.ini"),
        kind: Kind::Ini,
        origin: "macOS application support",
    });

    candidates.push(Candidate {
        path: input.home_dir.join(".config/GridPlayer/settings.ini"),
        kind: Kind::Ini,
        origin: "XDG config",
    });

    for (name, origin) in [
        ("vzhd1701.GridPlayer.plist", "macOS preferences plist"),
        (
            "com.vzhd1701.GridPlayer.plist",
            "macOS preferences plist (reverse-DNS domain)",
        ),
    ] {
        candidates.push(Candidate {
            path: input.home_dir.join("Library/Preferences").join(name),
            kind: Kind::Plist,
            origin,
        });
    }

    let mut seen = BTreeSet::new();
    candidates.retain(|candidate| seen.insert(candidate.path.clone()));
    candidates
}

/// The candidates that exist on disk, in the same order.
///
/// Read-only: it stats each path and never opens, copies or writes one.
pub fn discover(input: &LocateInput) -> Vec<Candidate> {
    candidates(input)
        .into_iter()
        .filter(|candidate| candidate.path.is_file())
        .collect()
}

/// The kind a file's contents imply, used when the user picks a file by hand.
///
/// A binary plist starts with `bplist00`; an XML plist has `<?xml`/`<plist`
/// before any `[section]`; everything else is parsed as Qt INI.
pub fn sniff(bytes: &[u8]) -> Kind {
    let head = &bytes[..bytes.len().min(256)];
    if head.starts_with(b"bplist00") {
        return Kind::Plist;
    }

    let text = String::from_utf8_lossy(head);
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    if trimmed.starts_with("<?xml") || trimmed.starts_with("<plist") || trimmed.starts_with("<!DOCTYPE plist") {
        Kind::Plist
    } else {
        Kind::Ini
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let unique = format!(
            "np-i24-locate-{}-{tag}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        );
        let path = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&path).expect("temp dir");
        path
    }

    #[test]
    fn candidates_follow_upstream_app_dir_rules() {
        let input = LocateInput {
            home_dir: PathBuf::from("/Users/example"),
            user_data_dir: Some(PathBuf::from("/Volumes/usb/gp-data")),
            env_user_data_dir: Some(PathBuf::from("/tmp/gp-env")),
            portable_exe_dir: None,
        };

        let paths: Vec<String> = candidates(&input)
            .into_iter()
            .map(|candidate| candidate.path.display().to_string().replace('\\', "/"))
            .collect();

        assert_eq!(
            paths,
            vec![
                "/tmp/gp-env/settings.ini",
                "/Volumes/usb/gp-data/settings.ini",
                "/Users/example/Library/Application Support/GridPlayer/settings.ini",
                "/Users/example/.config/GridPlayer/settings.ini",
                "/Users/example/Library/Preferences/vzhd1701.GridPlayer.plist",
                "/Users/example/Library/Preferences/com.vzhd1701.GridPlayer.plist",
            ]
        );
    }

    #[test]
    fn a_portable_build_outranks_the_standard_locations_like_upstream() {
        // `app_dir.py:43-47`: the portable check comes back before
        // `QStandardPaths.AppDataLocation` is asked for.
        let input = LocateInput {
            home_dir: PathBuf::from("/Users/example"),
            portable_exe_dir: Some(PathBuf::from("/Volumes/usb/GridPlayer")),
            ..LocateInput::default()
        };

        let origins: Vec<&str> = candidates(&input).into_iter().map(|candidate| candidate.origin).collect();

        assert_eq!(
            origins,
            vec![
                "portable data",
                "macOS application support",
                "XDG config",
                "macOS preferences plist",
                "macOS preferences plist (reverse-DNS domain)",
            ]
        );
    }

    #[test]
    fn discovery_only_answers_existing_files_and_never_writes() {
        let home = temp_dir("home");
        let preferences = home.join("Library/Preferences");
        std::fs::create_dir_all(&preferences).expect("prefs");
        let plist = preferences.join("vzhd1701.GridPlayer.plist");
        std::fs::write(&plist, b"bplist00").expect("fixture");

        let input = LocateInput {
            home_dir: home.clone(),
            ..LocateInput::default()
        };

        let found = discover(&input);

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, plist);
        assert_eq!(found[0].kind, Kind::Plist);
        // The discovery read nothing into the legacy directory.
        assert_eq!(
            std::fs::read_dir(&preferences).expect("prefs").count(),
            1
        );

        std::fs::remove_dir_all(&home).expect("cleanup");
    }

    #[test]
    fn sniff_distinguishes_plists_from_ini_text() {
        assert_eq!(sniff(b"bplist00\x01"), Kind::Plist);
        assert_eq!(sniff(b"<?xml version=\"1.0\"?><plist/>"), Kind::Plist);
        assert_eq!(sniff(b"[playlist]\ngrid_rows=2\n"), Kind::Ini);
        assert_eq!(sniff(b"\xef\xbb\xbf[player]\n"), Kind::Ini);
    }

    #[test]
    fn kind_names_are_the_wire_names() {
        assert_eq!(Kind::Ini.as_str(), "ini");
        assert_eq!(Kind::Plist.as_str(), "plist");
    }

    #[test]
    fn a_candidate_path_never_needs_to_exist_to_be_computed() {
        let input = LocateInput {
            home_dir: Path::new("/nonexistent-home").to_path_buf(),
            ..LocateInput::default()
        };
        assert_eq!(candidates(&input).len(), 4);
        assert!(discover(&input).is_empty());
    }
}
