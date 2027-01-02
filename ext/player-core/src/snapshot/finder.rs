//! Showing a screenshot in Finder, without a shell string.
//!
//! "Show in Finder" and "Open Screenshots Folder" go through macOS's own
//! `/usr/bin/open` with an **argv array** — never a shell command built from
//! the path — so a folder called `我的 文件夹/截图 (1).png` is one argument and
//! an embedded quote or quote-like character can never split it. (The issue
//! allows `NSWorkspace` too; `open -R` is the documented reveal, and it keeps
//! the port a plain injected trait.)
//!
//! The launcher is a seam: [`OpenCommandLauncher`] is the production one, and
//! the tests pass a recording launcher, so **no test ever spawns a process**
//! and never opens Finder, Preview or TextEdit.

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

/// What runs the argv (the production one is `/usr/bin/open`).
pub trait FinderLauncher {
    /// Run `argv` and answer the launcher's failure, if any.
    fn launch(&self, argv: &[OsString]) -> Result<(), String>;
}

/// The production launcher: `/usr/bin/open` with an argv array.
///
/// Never called by a test. Marking a file (`-R`) needs the file to exist;
/// opening a folder needs it to be a directory. Both are the user's own
/// screenshot folder, which the screenshot just wrote.
pub struct OpenCommandLauncher;

impl FinderLauncher for OpenCommandLauncher {
    fn launch(&self, argv: &[OsString]) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        let (program, args): (&str, Vec<OsString>) = ("/usr/bin/open", argv.to_vec());

        #[cfg(target_os = "linux")]
        let (program, args): (&str, Vec<OsString>) = {
            if argv.first().is_some_and(|arg| arg == "-R") {
                let target = argv
                    .get(1)
                    .map(Path::new)
                    .and_then(|p| p.parent())
                    .filter(|p| !p.as_os_str().is_empty())
                    .map(|p| p.as_os_str().to_owned())
                    .unwrap_or_else(|| argv.get(1).cloned().unwrap_or_default());
                ("xdg-open", vec![target])
            } else {
                ("xdg-open", argv.to_vec())
            }
        };

        #[cfg(target_os = "windows")]
        let (program, args): (&str, Vec<OsString>) = {
            if argv.first().is_some_and(|arg| arg == "-R") {
                let mut select_args = vec![OsString::from("/select,")];
                if let Some(path) = argv.get(1) {
                    select_args.push(path.clone());
                }
                ("explorer.exe", select_args)
            } else {
                ("explorer.exe", argv.to_vec())
            }
        };

        #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
        let (program, args): (&str, Vec<OsString>) = ("/usr/bin/open", argv.to_vec());

        let mut child = Command::new(program)
            .args(&args)
            .spawn()
            .map_err(|error| format!("could not run {program}: {error}"))?;
        // Reap off the JS thread so launching the file manager never blocks UI and leaves no zombie.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
}

/// Validates a local filesystem path before passing it to `/usr/bin/open`.
pub fn validate_finder_path(path: &Path) -> Result<(), String> {
    let text = path.to_string_lossy();
    if text.is_empty() {
        return Err("path must not be empty".to_owned());
    }
    if text.contains('\0') {
        return Err("path must not contain NUL bytes".to_owned());
    }
    if text.contains("://") {
        return Err("path must be a local filesystem path, not a URL".to_owned());
    }
    if text.starts_with('-') {
        return Err("path must not start with '-'".to_owned());
    }
    Ok(())
}

/// The argv that reveals `path` in a Finder window (**no** shell string).
pub fn reveal_argv(path: &Path) -> Vec<OsString> {
    vec![OsString::from("-R"), path.as_os_str().to_owned()]
}

/// The argv that opens `path` (a folder) in Finder.
pub fn open_folder_argv(path: &Path) -> Vec<OsString> {
    vec![path.as_os_str().to_owned()]
}

/// Reveal `path` in Finder (select it).
pub fn reveal_in_finder(launcher: &dyn FinderLauncher, path: &Path) -> Result<(), String> {
    validate_finder_path(path)?;
    launcher.launch(&reveal_argv(path))
}

/// Open `path` (the screenshots folder) in Finder.
pub fn open_folder(launcher: &dyn FinderLauncher, path: &Path) -> Result<(), String> {
    validate_finder_path(path)?;
    launcher.launch(&open_folder_argv(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Records the argv it was asked to run; spawns nothing.
    #[derive(Default)]
    struct RecordingLauncher {
        launched: Mutex<Vec<Vec<OsString>>>,
    }

    impl FinderLauncher for RecordingLauncher {
        fn launch(&self, argv: &[OsString]) -> Result<(), String> {
            self.launched
                .lock()
                .expect("the recorder")
                .push(argv.to_vec());
            Ok(())
        }
    }

    #[test]
    fn reveal_passes_the_path_untouched_with_spaces_and_non_ascii() {
        let launcher = RecordingLauncher::default();
        let path = Path::new("/tmp/我的 文件夹/截图 (1).png");

        reveal_in_finder(&launcher, path).expect("the recording launch");

        let launched = launcher.launched.lock().expect("the recorder");
        assert_eq!(launched.len(), 1);
        assert_eq!(
            launched[0],
            vec![OsString::from("-R"), OsString::from("/tmp/我的 文件夹/截图 (1).png")]
        );
        // One argument, not three: the path was never split on its space.
        assert_eq!(launched[0].len(), 2);
    }

    #[test]
    fn opening_the_folder_is_one_argument_and_never_a_shell_string() {
        let launcher = RecordingLauncher::default();
        let path = Path::new("/tmp/shots dir");

        open_folder(&launcher, path).expect("the recording launch");

        let launched = launcher.launched.lock().expect("the recorder");
        assert_eq!(launched[0], vec![OsString::from("/tmp/shots dir")]);
        assert_eq!(open_folder_argv(path).len(), 1);
        assert_eq!(reveal_argv(path).len(), 2);
    }

    #[test]
    fn a_launcher_failure_is_a_readable_error() {
        struct Failing;
        impl FinderLauncher for Failing {
            fn launch(&self, _argv: &[OsString]) -> Result<(), String> {
                Err("open exited with exit status: 1".to_owned())
            }
        }

        let error = reveal_in_finder(&Failing, Path::new("/tmp/x.png")).expect_err("a failure");
        assert!(error.contains("open exited"));
    }
}
