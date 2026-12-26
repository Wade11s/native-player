//! The real macOS move to the Trash, and its Put Back (P3.5, issue #29).
//!
//! This is the one test in the whole repository that touches the real Trash,
//! and it is written to leave it exactly as it found it:
//!
//! 1. make a temporary folder of our own **inside `/tmp`**, with a uniquely
//!    named file whose content we know;
//! 2. move *only that file* with the production
//!    `-[NSFileManager trashItemAtURL:resultingItemURL:error:]` call;
//! 3. assert it is in the Trash, at the URL the system returned, with the same
//!    bytes, and gone from where it was;
//! 4. **put it straight back** by moving only that returned URL to its
//!    original path, and assert the content is identical again and the Trash
//!    no longer holds it;
//! 5. the temporary folder is removed by its own `Drop`, on panic too.
//!
//! Nothing here enumerates the Trash, and no other Trash item is read, moved
//! or removed. A failure to move (a machine with no usable Trash) fails the
//! test rather than skipping it, because a silent skip is how a broken Trash
//! path would ship.

#![cfg(target_os = "macos")]

use std::path::Path;

use player_core::media_lists::trash_macos::{move_to_trash, put_back};

/// The bytes we put in and expect back.
const CONTENT: &[u8] = b"NativePlayer issue #29 trash round trip\n";

#[test]
fn trashes_a_real_temp_file_and_puts_it_back() {
    let dir = tempfile::Builder::new()
        .prefix("np-i29-trash-test-")
        .tempdir_in("/tmp")
        .expect("a temp directory in /tmp");

    let name = format!("np-i29-trash-test-{}.txt", uuid::Uuid::new_v4());
    let original = dir.path().join(&name);
    std::fs::write(&original, CONTENT).expect("the test file");

    assert!(original.is_file());

    let trashed = move_to_trash(&original).expect("the file moves to the Trash");

    assert!(!original.exists(), "the original path is empty");
    assert!(trashed.is_file(), "the returned URL is a file: {}", trashed.display());
    assert!(
        trashed.to_string_lossy().contains("/.Trash/"),
        "the returned URL is inside the Trash: {}",
        trashed.display()
    );
    assert_eq!(
        trashed.file_name().map(|name| name.to_string_lossy().into_owned()),
        Some(name.clone()),
        "the same file name came back"
    );
    assert_eq!(
        std::fs::read(&trashed).expect("the trashed file reads"),
        CONTENT,
        "the bytes are unchanged"
    );

    // Put Back: move only the exact URL the system gave us.
    put_back(&trashed, &original).expect("the file goes back");

    assert!(original.is_file(), "the original is back");
    assert_eq!(
        std::fs::read(&original).expect("the restored file reads"),
        CONTENT,
        "the restored bytes are identical"
    );
    assert!(!trashed.exists(), "the Trash no longer holds our file");

    println!("OK: trashed and restored test file via Put Back");
}

#[test]
fn a_missing_file_is_an_error_with_a_reason() {
    let dir = tempfile::Builder::new()
        .prefix("np-i29-trash-test-")
        .tempdir_in("/tmp")
        .expect("a temp directory in /tmp");

    let missing = dir
        .path()
        .join(format!("np-i29-trash-missing-{}.txt", uuid::Uuid::new_v4()));

    assert!(!missing.exists());

    let error = move_to_trash(&missing).expect_err("a file that is not there cannot move");

    assert!(
        !error.trim().is_empty(),
        "the error has the system's reason"
    );
    assert!(!missing.exists(), "nothing appeared");
    assert!(
        Path::new(&missing).parent().is_some_and(Path::exists),
        "the temp folder is untouched"
    );

    println!("OK: missing file refused with: {error}");
}
