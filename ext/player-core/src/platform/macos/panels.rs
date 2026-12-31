//! Native open and save panels (`NSOpenPanel` / `NSSavePanel`), answers as
//! plain absolute paths.
//!
//! The panels are the app's only door to user files: NSH's `Picker` reads the
//! picked files into `File` objects (right for images, wrong for multi-GB
//! videos), so the app owns the panels and answers paths only (SPEC §10.4).
//!
//! Threading is the whole difficulty. AppKit panels may only be created and
//! shown on the main thread, while the `#[module]` function that asked is a
//! task on the engine thread. So:
//!
//! 1. the engine task sends a closure to the main thread with
//!    [`run_on_main_thread`], which runs while NSH's surface is current;
//! 2. there the panel is created, configured from [`PanelSpec`] and shown as
//!    a **window sheet** of the surface's window — the NSView from
//!    `nsh_platform_macos::presenting_view`, the same hook NSH's own dialogs
//!    use, so the sheet belongs to the window the user is in. Without a
//!    visible window (a command run before one exists, an embedded surface)
//!    it is shown modeless instead of running an app-modal loop, which would
//!    re-enter the main thread's event handling;
//! 3. the completion block AppKit calls when the user answers carries the
//!    paths into a [`oneshot`] the engine task awaits.
//!
//! Nothing here blocks: the main thread returns from `beginSheet…` at once,
//! and the engine thread only ever waits as a future. A panel that cannot
//! appear answers "cancelled", never an error and never a hung task.
//!
//! Panels are never presented by automated tests. [`inspect`] builds and
//! configures a real `NSOpenPanel`/`NSSavePanel`, reads its properties back
//! and drops it, proving the AppKit configuration on the off-screen native
//! host (`nsh test --target macos --headless`) without opening anything.

use block2::RcBlock;
use nsh_core::prelude::run_on_main_thread;
use nsh_platform_macos::presenting_view;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSApplication, NSModalResponse, NSModalResponseOK, NSOpenPanel, NSSavePanel, NSWindow,
};
use objc2_foundation::{NSArray, NSString, NSURL};

use super::super::oneshot::{self, Completer};
use super::super::spec::{PanelConfig, PanelKind, PanelSpec};

/// Shows `spec`'s panel and answers the chosen absolute paths (empty when
/// cancelled, the app is not running, or no panel could be shown).
pub(crate) async fn pick(spec: PanelSpec) -> Vec<String> {
    let (receiver, completer) = oneshot::oneshot::<Vec<String>>();
    match run_on_main_thread(move || present(spec, completer)).await {
        Ok(Ok(())) => receiver.await,
        // No panel was presented: the app is not running (the headless runner)
        // or the platform has no main thread to own one. That is a cancel, not
        // an error, and the completer went with the refusal.
        Ok(Err(_)) => Vec::new(),
        Err(error) => {
            eprintln!("nativeplayer: the panel's main thread task did not run: {error}");
            Vec::new()
        }
    }
}

/// Builds, configures and reads back a panel of `spec`'s kind without ever
/// presenting it: the off-screen proof that the AppKit properties applied.
///
/// `app_running` is false (and every other field default) in a process
/// without a running `NSApplication`, such as the headless test runner: no
/// AppKit object is created there at all.
pub(crate) async fn inspect(spec: PanelSpec) -> PanelConfig {
    let read = run_on_main_thread(move || inspect_on_main_thread(&spec)).await;
    match read {
        Ok(Ok(config)) => config,
        // Not on this platform's main thread, or the app is not running: the
        // empty answer says so through `app_running`.
        Ok(Err(_)) | Err(_) => PanelConfig::default(),
    }
}

/// Why a panel could not be built on the main thread.
type Refusal = &'static str;

/// Creates the configured panel for `spec`, shows it, and delivers the answer
/// through `completer`.
fn present(spec: PanelSpec, completer: Completer<Vec<String>>) -> Result<(), Refusal> {
    // SAFETY: `run_on_main_thread` ran this on the process's main thread, the
    // only place AppKit objects may be made; `MainThreadMarker::new` proves it
    // rather than assuming it.
    let mtm = MainThreadMarker::new().ok_or("the panel needs the AppKit main thread")?;
    if running_app().is_none() {
        return Err("the app is not running");
    }

    match spec.kind {
        PanelKind::Open => {
            let panel = NSOpenPanel::openPanel(mtm);
            apply_open(&spec, &panel);
            let answered = panel.clone();
            let spec_for_finish = spec.clone();
            let handler = RcBlock::new(move |response: NSModalResponse| {
                completer.complete(spec_for_finish.finish(finish(response, open_paths(&answered))));
            });
            begin(&panel, mtm, &handler);
        }
        PanelKind::Save => {
            let panel = NSSavePanel::savePanel(mtm);
            apply_save(&spec, &panel);
            let answered = panel.clone();
            let spec_for_finish = spec.clone();
            let handler = RcBlock::new(move |response: NSModalResponse| {
                completer.complete(spec_for_finish.finish(finish(response, save_path(&answered))));
            });
            begin(&panel, mtm, &handler);
        }
    }
    Ok(())
}

/// AppKit's running application object, or `None` where there is none.
///
/// AppKit exports its app object as the global `NSApp` (`NSApplication *`),
/// which stays `NULL` until the app is created and is `isRunning()` only once
/// it runs its event loop. Reading the global is what tells the panels apart
/// from a process that merely links AppKit — the headless test runner, where
/// creating panels would be wrong and reading a panel unanswerable. It is read
/// through `dlsym` rather than by calling `sharedApplication`, because that
/// call would *create* an app object in a process that has none.
fn running_app() -> Option<Retained<NSApplication>> {
    // SAFETY: `NSApp` is AppKit's documented global `NSApplication *`; the
    // symbol lookup is a plain `dlsym`, and the pointer is only retained when
    // it is non-null (the app object outlives this call).
    unsafe {
        let symbol = libc::dlsym(libc::RTLD_DEFAULT, c"NSApp".as_ptr());
        if symbol.is_null() {
            return None;
        }
        let raw = *(symbol.cast::<*mut AnyObject>());
        let app = Retained::retain(raw.cast::<NSApplication>())?;
        app.isRunning().then_some(app)
    }
}

/// What a panel answers for `response`: the paths it produced when the user
/// confirmed, nothing for cancel, the panel's own abort (-1001) or a panel
/// closed by the app.
fn finish(response: NSModalResponse, paths: Vec<String>) -> Vec<String> {
    if response == NSModalResponseOK {
        paths
    } else {
        Vec::new()
    }
}

/// Shows `panel` as a sheet of the surface's window, else modeless.
///
/// `panel` is retained by the completion block until AppKit releases it, so it
/// outlives the presentation without leaking.
fn begin(panel: &NSSavePanel, mtm: MainThreadMarker, handler: &RcBlock<dyn Fn(NSModalResponse)>) {
    match presenting_view(mtm).and_then(|view| view.window()) {
        Some(window) => sheet(&window, panel, handler),
        // No visible window to attach a sheet to. `beginWithCompletionHandler`
        // shows a modeless panel and returns at once; `runModal` would run a
        // nested event loop on the main thread, which NSH's own dialogs avoid.
        None => panel.beginWithCompletionHandler(handler),
    }
}

fn sheet(window: &NSWindow, panel: &NSSavePanel, handler: &RcBlock<dyn Fn(NSModalResponse)>) {
    panel.beginSheetModalForWindow_completionHandler(window, handler);
}

/// Applies the configuration every panel shares (`NSSavePanel`'s properties,
/// inherited by `NSOpenPanel`).
///
/// `allowedFileTypes`/`setAllowedFileTypes` are deprecated since macOS 12 in
/// favor of `allowedContentTypes` (UniformTypeIdentifiers). Extensions are
/// used on purpose: `.gpls` has no content type on a machine where the
/// bundle's declaration was never registered by Launch Services, and a
/// dynamic `UTType` from an extension is opaque and machine-specific, while an
/// extension list filters reliably and is exactly what the panel reports back
/// for the native test to assert. AppKit still honors the property (it is the
/// same call NSH's own file panels make). Migrating to `allowedContentTypes`
/// belongs with declaring a real `gpls` UTI in the bundle — recorded as a
/// consequence in `docs/decisions/0006-macos-video-pipeline.md`.
#[allow(deprecated)]
fn apply_shared(spec: &PanelSpec, panel: &NSSavePanel) {
    panel.setTitle(Some(&NSString::from_str(&spec.title)));
    panel.setPrompt(Some(&NSString::from_str(&spec.prompt)));
    panel.setMessage(Some(&NSString::from_str(&spec.message)));
    panel.setCanCreateDirectories(spec.can_create_directories);
    // Extension lists rather than UniformTypeIdentifiers: `gpls` is the app's
    // own type (`nsh.json` declares it) and has no dynamic UTI on a machine
    // where the app bundle was never registered by Launch Services, while
    // `allowedFileTypes` filters by extension everywhere. It is what NSH's own
    // panels set (deprecated on macOS 12+ but honored, and it is also what
    // makes a save panel append the extension).
    if !spec.allowed_file_types.is_empty() {
        let types: Vec<_> = spec
            .allowed_file_types
            .iter()
            .map(|extension| NSString::from_str(extension))
            .collect();
        panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&types)));
    }
    if let Some(directory) = &spec.directory {
        let path = NSString::from_str(directory);
        panel.setDirectoryURL(Some(&NSURL::fileURLWithPath(&path)));
    }
    // Set on open panels too (documented as unused there): the read-back then
    // compares field for field with `PanelSpec::expected_config`, instead of
    // depending on AppKit's defaults.
    panel.setAllowsOtherFileTypes(spec.allows_other_file_types);
    // Not `setExtensionHidden`: AppKit honors it only when the user may toggle
    // the extension, and toggling would let a save answer lose the extension
    // the format requires. The extension shows and is enforced on the answer
    // (`PanelSpec::finish`).
    panel.setCanSelectHiddenExtension(spec.can_select_hidden_extension);
}

fn apply_open(spec: &PanelSpec, panel: &NSOpenPanel) {
    apply_shared(spec, panel);
    panel.setCanChooseFiles(spec.can_choose_files);
    panel.setCanChooseDirectories(spec.can_choose_directories);
    panel.setResolvesAliases(true);
    panel.setAllowsMultipleSelection(spec.allows_multiple_selection);
}

fn apply_save(spec: &PanelSpec, panel: &NSSavePanel) {
    apply_shared(spec, panel);
    panel.setNameFieldStringValue(&NSString::from_str(&spec.default_name));
}

/// The absolute paths of the open panel's selection, in the order the panel
/// lists them.
///
/// `NSURL.path` percent-decodes the file URL natively, so spaces, `#`, `%` and
/// non-ASCII names arrive exactly as they are on disk; a URL without a
/// filesystem path (an iCloud placeholder the panel resolved) is left out
/// rather than guessed at.
fn open_paths(panel: &NSOpenPanel) -> Vec<String> {
    panel
        .URLs()
        .iter()
        .filter_map(|url| url.path().map(|path| path.to_string()))
        .collect()
}

/// The save panel's chosen path, once.
fn save_path(panel: &NSSavePanel) -> Vec<String> {
    panel
        .URL()
        .and_then(|url| url.path().map(|path| path.to_string()))
        .into_iter()
        .collect()
}

/// Builds and configures the panel, reads it back, and drops it unshown.
fn inspect_on_main_thread(spec: &PanelSpec) -> Result<PanelConfig, Refusal> {
    // SAFETY: as `present`; nothing is shown, so no completion handler exists
    // and no panel is left behind when this returns.
    let mtm = MainThreadMarker::new().ok_or("the panel needs the AppKit main thread")?;
    if running_app().is_none() {
        return Err("the app is not running");
    }
    let config = match spec.kind {
        PanelKind::Open => {
            let panel = NSOpenPanel::openPanel(mtm);
            apply_open(spec, &panel);
            read_back(spec, &panel, Some(&panel))
        }
        PanelKind::Save => {
            let panel = NSSavePanel::savePanel(mtm);
            apply_save(spec, &panel);
            read_back(spec, &panel, None)
        }
    };
    Ok(config)
}

/// The configuration a live (unshown) panel reports.
#[allow(deprecated)]
fn read_back(spec: &PanelSpec, panel: &NSSavePanel, open: Option<&NSOpenPanel>) -> PanelConfig {
    PanelConfig {
        kind: spec.kind.as_str().to_owned(),
        app_running: true,
        can_choose_files: open.is_some_and(|open_panel| open_panel.canChooseFiles()),
        can_choose_directories: open.is_some_and(|open_panel| open_panel.canChooseDirectories()),
        allows_multiple_selection: open
            .is_some_and(|open_panel| open_panel.allowsMultipleSelection()),
        allows_other_file_types: panel.allowsOtherFileTypes(),
        can_create_directories: panel.canCreateDirectories(),
        extension_hidden: panel.isExtensionHidden(),
        can_select_hidden_extension: panel.canSelectHiddenExtension(),
        allowed_file_types: panel
            .allowedFileTypes()
            .map(|types| {
                types
                    .iter()
                    .map(|extension| extension.to_string())
                    .collect()
            })
            .unwrap_or_default(),
        // The open panel's name field is AppKit's own placeholder ("Untitled");
        // it is not part of what this app configures.
        name_field_value: open
            .is_none()
            .then(|| panel.nameFieldStringValue().to_string())
            .unwrap_or_default(),
        prompt: panel.prompt().to_string(),
        message: panel.message().to_string(),
        title: panel.title().to_string(),
    }
}

/// Keeps the AppKit imports honest: both panel classes are referenced through
/// their real types above, and this pins the surface-test's expectation that
/// the sheet path goes through `NSWindow`.
#[cfg(test)]
mod tests {
    /// AppKit is linked and exports `NSApp`, but `cargo test` is no app: the
    /// guard answers "no running app" rather than building a panel that could
    /// never be shown (which is also what the headless `nsh test` engine sees).
    #[test]
    fn a_test_process_has_no_running_app() {
        // SAFETY: a plain symbol lookup.
        let symbol = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"NSApp".as_ptr()) };
        assert!(!symbol.is_null(), "AppKit is linked, so NSApp is exported");
        assert!(
            super::running_app().is_none(),
            "no NSApplication runs in a test process"
        );
    }

    #[test]
    fn cancelling_answers_nothing() {
        // `finish` is pure: exercise the response mapping without AppKit.
        assert!(super::finish(0, vec!["/a.mp4".to_owned()]).is_empty());
        assert!(super::finish(-1001, vec!["/a.mp4".to_owned()]).is_empty());
        assert_eq!(
            super::finish(1, vec!["/a.mp4".to_owned()]),
            ["/a.mp4"],
            "NSModalResponseOK is 1"
        );
        assert_eq!(super::NSModalResponseOK, 1);
    }
}
