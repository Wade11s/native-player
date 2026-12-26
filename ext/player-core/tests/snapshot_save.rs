//! Saving a screenshot: atomic names, no overwrites, no leftovers (P2.6).
//!
//! These tests use no libmpv and no window: a [`CapturedFrame`] is built in
//! memory and saved with the same [`save_screenshot`] the app uses, into a
//! fresh `tempfile` directory. The three properties the issue asks for are
//! proved here:
//!
//! - two (or eight) saves at once never choose the same name, and never
//!   overwrite an existing file (`%n` counts, a plain template gets " (2)");
//! - a failed write unlinks the empty reservation, so a failed screenshot
//!   leaves nothing behind;
//! - a permission failure is a readable error naming the exact folder, never a
//!   panic.

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use player_core::snapshot::{
    CapturedFrame, LocalDateTime, SaveRequest, ScreenshotFormat, ScreenshotName,
    SnapshotError, ScreenshotView, apply_view, save_screenshot, save_screenshot_with,
};
use player_core::geometry::{VideoCellViewMode, VideoTransform, ViewParams};

const NOW: LocalDateTime = LocalDateTime {
    year: 2026,
    month: 9,
    day: 24,
    hour: 13,
    minute: 5,
    second: 9,
};

fn two_tone(width: u32, height: u32) -> CapturedFrame {
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for _ in 0..width {
            if y < height / 2 {
                rgba.extend_from_slice(&[255, 0, 0, 255]);
            } else {
                rgba.extend_from_slice(&[0, 0, 255, 255]);
            }
        }
    }
    CapturedFrame::from_rgba(width, height, rgba).expect("a frame")
}

fn request(directory: PathBuf, template: &str, format: ScreenshotFormat) -> SaveRequest {
    SaveRequest {
        directory,
        name: ScreenshotName {
            template: template.to_owned(),
            title: "clip.mkv".to_owned(),
            position_ms: 3_723_456,
            now: NOW,
        },
        format,
        jpg_quality: 90,
        view: None,
    }
}

#[test]
fn eight_threads_saving_at_once_get_eight_distinct_files() {
    let holder = tempfile::tempdir().expect("a temp dir");
    let frame = Arc::new(two_tone(4, 2));
    let paths: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(Vec::new()));

    std::thread::scope(|scope| {
        for _ in 0..8 {
            let frame = Arc::clone(&frame);
            let paths = Arc::clone(&paths);
            let request = request(holder.path().to_path_buf(), "shot", ScreenshotFormat::Png);

            scope.spawn(move || {
                let saved = save_screenshot(&frame, &request).expect("a saved screenshot");
                paths.lock().expect("the paths").push(saved.path);
            });
        }
    });

    let paths = paths.lock().expect("the paths");
    assert_eq!(paths.len(), 8);

    let unique: std::collections::BTreeSet<&PathBuf> = paths.iter().collect();
    assert_eq!(unique.len(), 8, "a name was handed out twice: {paths:?}");

    // Never " (1)": the first bare name, then " (2)" onwards.
    let mut names: Vec<String> = paths
        .iter()
        .map(|path| {
            path.file_name()
                .expect("a name")
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    // The bare name and " (2)".." (8)": never " (1)".
    assert!(names.contains(&"shot.png".to_owned()), "names: {names:?}");
    assert!(!names.iter().any(|name| name == "shot (1).png"));
    assert_eq!(names.len(), 8);
    assert_eq!(
        names.iter().filter(|name| name.starts_with("shot (")).count(),
        7
    );

    for path in paths.iter() {
        let bytes = fs::read(path).expect("the written png");
        assert!(!bytes.is_empty());
        let image = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
            .expect("a decodable png")
            .to_rgba8();
        assert_eq!((image.width(), image.height()), (4, 2));
        assert_eq!(image.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(image.get_pixel(0, 1).0, [0, 0, 255, 255]);
    }
}

#[test]
fn the_counter_template_numbers_from_one_and_never_overwrites() {
    let holder = tempfile::tempdir().expect("a temp dir");
    let frame = two_tone(2, 2);

    let first = save_screenshot(
        &frame,
        &request(holder.path().to_path_buf(), "shot%n", ScreenshotFormat::Png),
    )
    .expect("the first");
    let second = save_screenshot(
        &frame,
        &request(holder.path().to_path_buf(), "shot%n", ScreenshotFormat::Png),
    )
    .expect("the second");

    assert_eq!(first.path.file_name().unwrap(), "shot0001.png");
    assert_eq!(second.path.file_name().unwrap(), "shot0002.png");
    assert_ne!(fs::read(&first.path).unwrap(), b"");
    assert_ne!(fs::read(&second.path).unwrap(), b"");
}

#[test]
fn a_failed_write_removes_the_reserved_file() {
    let holder = tempfile::tempdir().expect("a temp dir");
    let frame = two_tone(2, 2);
    let request = request(holder.path().to_path_buf(), "shot", ScreenshotFormat::Png);

    let error = save_screenshot_with(&frame, &request, |path, _frame, _format, _quality| {
        // A half-written file, then the failure a full disk would give.
        fs::write(path, b"partial").expect("the partial write");
        Err(SnapshotError::Encode("the encoder gave up".to_owned()))
    })
    .expect_err("the failure");

    assert!(matches!(error, SnapshotError::Encode(_)));
    let left: Vec<_> = fs::read_dir(holder.path())
        .expect("the directory")
        .collect::<Result<Vec<_>, _>>()
        .expect("the entries");
    assert!(left.is_empty(), "a failed save left files behind: {left:?}");
}

#[cfg(unix)]
#[test]
fn an_unwritable_folder_is_a_readable_error_naming_it() {
    use std::os::unix::fs::PermissionsExt;

    let holder = tempfile::tempdir().expect("a temp dir");
    let folder = holder.path().join("read only");
    fs::create_dir(&folder).expect("the folder");
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o500)).expect("the permissions");

    struct Restore(PathBuf);
    impl Drop for Restore {
        fn drop(&mut self) {
            let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o700));
        }
    }
    let _restore = Restore(folder.clone());

    let frame = two_tone(2, 2);
    let error = save_screenshot(
        &frame,
        &request(folder.clone(), "shot", ScreenshotFormat::Png),
    )
    .expect_err("a permission failure");

    match &error {
        SnapshotError::Io { path, .. } => {
            assert!(
                path.contains("read only"),
                "the error must name the folder, got {path}"
            );
        }
        other => panic!("expected an I/O error, got {other:?}"),
    }
}

#[test]
fn a_jpeg_save_decodes_back_to_the_frame_shape() {
    let holder = tempfile::tempdir().expect("a temp dir");
    let frame = two_tone(16, 8);

    let saved = save_screenshot(
        &frame,
        &request(holder.path().to_path_buf(), "shot", ScreenshotFormat::Jpg),
    )
    .expect("the jpeg");

    assert_eq!(saved.format, ScreenshotFormat::Jpg);
    assert_eq!(saved.path.extension().unwrap(), "jpg");
    assert_eq!((saved.width, saved.height), (16, 8));

    let bytes = fs::read(&saved.path).expect("the jpeg bytes");
    let image = image::load_from_memory_with_format(&bytes, image::ImageFormat::Jpeg)
        .expect("a decodable jpeg")
        .to_rgba8();
    assert_eq!((image.width(), image.height()), (16, 8));
    assert!(image.get_pixel(0, 0).0[0] > 200, "red kept at the top");
    assert!(image.get_pixel(0, 7).0[2] > 200, "blue kept at the bottom");
}

#[test]
fn the_view_cut_is_applied_before_saving() {
    let holder = tempfile::tempdir().expect("a temp dir");
    let frame = two_tone(1920, 1080);

    let mut request = request(holder.path().to_path_buf(), "cut", ScreenshotFormat::Png);
    request.view = Some(ScreenshotView {
        size: (800, 600),
        view: Some(ViewParams {
            cell_view_mode: VideoCellViewMode::Fill,
            ..ViewParams::default()
        }),
        transform: Some(VideoTransform::None),
        frame_size: (1920, 1080),
        pixel_aspect: 1.0,
    });

    let saved = save_screenshot(&frame, &request).expect("the cut screenshot");
    // Upstream's oracle: fill in an 800x600 pane keeps 1440 of the 1920 width.
    assert_eq!((saved.width, saved.height), (1440, 1080));

    let view = request.view.as_ref().expect("the view");
    let cut = apply_view(&frame, Some(view));
    assert_eq!((cut.width, cut.height), (1440, 1080));
    // The cut is centred: the left 240 columns of red are gone, and the
    // remaining columns are the two tone rows, never flipped.
    assert_eq!(cut.pixel(0, 0), [255, 0, 0, 255]);
    assert_eq!(cut.pixel(0, 539), [255, 0, 0, 255]);
    assert_eq!(cut.pixel(0, 540), [0, 0, 255, 255]);
}
