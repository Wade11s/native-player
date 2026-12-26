//! The real-libmpv capture proof (P2.6, issue #21).
//!
//! Everything here runs against the machine's own libmpv and ffmpeg: a tiny
//! two-tone clip (red on top, blue at the bottom) is generated with ffmpeg's
//! `drawbox` filter — no font, no `drawtext` — loaded into a **silent**
//! handle (`vo=null`, `ao=null`, `mute=yes`, paused), captured with
//! `screenshot-raw video`, encoded to PNG and JPEG, and decoded back. One
//! frame proves both channel order and orientation at once:
//!
//! - the top half's red channel must be > 240 with blue < 15 (a BGRA/RGBA mix
//!   up would put blue there);
//! - the bottom half's blue channel must be > 240 with red < 15 (a bottom-up
//!   row walk would put red there).
//!
//! No window is ever created: `vo=null` never has one, and nothing here
//! touches AppKit. The handle is destroyed with `mpv_terminate_destroy` in
//! this test's own scope; the app's engine singleton is never touched.
//!
//! **Self-skipping on CI**: when libmpv or ffmpeg is not installed the test
//! prints `SKIP: …` and returns, so a runner without them does not fail. On
//! this Mac both are installed, so the run is expected to be `ok`, never
//! `SKIP` (the verification log in `docs/spike/p2.6-snapshot-verification.md`
//! records which it was).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use player_core::ffi::LoadedLibmpv;
use player_core::snapshot::{
    CAPTURE_BUDGET, CapturedFrame, LocalDateTime, SaveRequest, ScreenshotFormat, ScreenshotName,
    SnapshotError, capture_frame, capture_on_worker, save_screenshot,
};

/// How long the clip may take to report its picture size.
const LOAD_BUDGET: Duration = Duration::from_secs(20);

const CLIP_WIDTH: u32 = 160;
const CLIP_HEIGHT: u32 = 120;

fn libmpv_available() -> bool {
    LoadedLibmpv::load().is_ok()
}

fn ffmpeg_available() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

/// Whether this test can run at all, printing the honest reason when not.
fn runnable(test: &str) -> bool {
    if !libmpv_available() {
        eprintln!("SKIP: {test}: libmpv is not installed on this machine");
        return false;
    }
    if !ffmpeg_available() {
        eprintln!("SKIP: {test}: ffmpeg is not installed on this machine");
        return false;
    }
    true
}

/// The two-tone clip: top half red, bottom half blue, 160×120, 10 fps, 2 s.
fn make_two_tone_clip(directory: &Path) -> PathBuf {
    let path = directory.join("two-tone.mp4");
    let filter = format!(
        "color=c=black:s={CLIP_WIDTH}x{CLIP_HEIGHT}:r=10:d=2,\
         drawbox=x=0:y=0:w={CLIP_WIDTH}:h={}:c=red:t=fill,\
         drawbox=x=0:y={}:w={CLIP_WIDTH}:h={}:c=blue:t=fill",
        CLIP_HEIGHT / 2,
        CLIP_HEIGHT / 2,
        CLIP_HEIGHT / 2
    );

    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", &filter])
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .arg(&path)
        .status()
        .expect("ffmpeg runs");

    assert!(status.success(), "ffmpeg could not make the test clip");
    assert!(path.is_file(), "the test clip exists");
    path
}

/// A paused, silent, windowless handle playing `path`.
fn open_silent(handle_path: &Path) -> (LoadedLibmpv, player_core::ffi::MpvHandle) {
    let library = LoadedLibmpv::load().expect("libmpv loads");

    let handle = library
        .create_initialized_handle([
            // The silent probe's options: no window, no audio device, no
            // scripts. Verified to keep `screenshot-raw` working.
            ("vo", "null"),
            ("ao", "null"),
            ("load-scripts", "no"),
            ("pause", "yes"),
            ("mute", "yes"),
            ("keep-open", "always"),
        ])
        .expect("the handle initializes");

    handle
        .command(&["loadfile", &handle_path.display().to_string()])
        .expect("the clip loads");

    (library, handle)
}

/// Wait for the handle to know its picture size (and therefore for a frame).
fn wait_for_video(handle: &player_core::ffi::MpvHandle) {
    let started = Instant::now();
    loop {
        if let Ok(width) = handle.get_property_i64("video-params/w") {
            if width > 0 {
                // One more frame's worth of settle time for the decoder.
                std::thread::sleep(Duration::from_millis(150));
                return;
            }
        }
        assert!(
            started.elapsed() < LOAD_BUDGET,
            "the clip never reported a picture"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn pixel(frame: &CapturedFrame, x: u32, y: u32) -> [u8; 4] {
    frame.pixel(x, y)
}

fn save_request(directory: PathBuf, template: &str, format: ScreenshotFormat) -> SaveRequest {
    SaveRequest {
        directory,
        name: ScreenshotName {
            template: template.to_owned(),
            title: "two-tone.mp4".to_owned(),
            position_ms: 0,
            now: LocalDateTime {
                year: 2026,
                month: 9,
                day: 24,
                hour: 13,
                minute: 5,
                second: 9,
            },
        },
        format,
        jpg_quality: 90,
        view: None,
    }
}

#[test]
fn a_two_tone_clip_saves_a_png_and_a_jpeg_with_the_right_channels() {
    const TEST: &str = "a_two_tone_clip_saves_a_png_and_a_jpeg_with_the_right_channels";
    if !runnable(TEST) {
        return;
    }

    let holder = tempfile::tempdir().expect("a temp dir");
    let clip = make_two_tone_clip(holder.path());
    let (library, handle) = open_silent(&clip);
    wait_for_video(&handle);

    let frame = capture_frame(&handle, &library).expect("the frame");
    assert_eq!((frame.width, frame.height), (CLIP_WIDTH, CLIP_HEIGHT));

    let top = pixel(&frame, CLIP_WIDTH / 2, CLIP_HEIGHT / 4);
    let bottom = pixel(&frame, CLIP_WIDTH / 2, CLIP_HEIGHT * 3 / 4);
    assert!(
        top[0] > 240 && top[2] < 15,
        "the top half must be red, got {top:?}"
    );
    assert!(
        bottom[2] > 240 && bottom[0] < 15,
        "the bottom half must be blue (not flipped, not channel-swapped), got {bottom:?}"
    );
    assert_eq!(top[3], 255, "the frame is opaque");

    let shots = holder.path().join("shots");
    let png = save_screenshot(
        &frame,
        &save_request(shots.clone(), "%F_%P", ScreenshotFormat::Png),
    )
    .expect("the png");
    assert_eq!(png.path.file_name().unwrap(), "two-tone_00-00-00.000.png");
    assert_eq!((png.width, png.height), (CLIP_WIDTH, CLIP_HEIGHT));

    let png_bytes = std::fs::read(&png.path).expect("the png bytes");
    let png_image = image::load_from_memory_with_format(&png_bytes, image::ImageFormat::Png)
        .expect("a decodable png")
        .to_rgba8();
    assert_eq!((png_image.width(), png_image.height()), (CLIP_WIDTH, CLIP_HEIGHT));
    let png_top = png_image.get_pixel(CLIP_WIDTH / 2, CLIP_HEIGHT / 4).0;
    let png_bottom = png_image.get_pixel(CLIP_WIDTH / 2, CLIP_HEIGHT * 3 / 4).0;
    assert!(png_top[0] > 240 && png_top[2] < 15, "png top {png_top:?}");
    assert!(
        png_bottom[2] > 240 && png_bottom[0] < 15,
        "png bottom {png_bottom:?}"
    );

    let jpg = save_screenshot(
        &frame,
        &save_request(shots, "%F_%P", ScreenshotFormat::Jpg),
    )
    .expect("the jpeg");
    assert_eq!(jpg.path.file_name().unwrap(), "two-tone_00-00-00.000.jpg");
    let jpg_bytes = std::fs::read(&jpg.path).expect("the jpeg bytes");
    let jpg_image = image::load_from_memory_with_format(&jpg_bytes, image::ImageFormat::Jpeg)
        .expect("a decodable jpeg")
        .to_rgba8();
    assert_eq!((jpg_image.width(), jpg_image.height()), (CLIP_WIDTH, CLIP_HEIGHT));
    let jpg_top = jpg_image.get_pixel(CLIP_WIDTH / 2, CLIP_HEIGHT / 4).0;
    let jpg_bottom = jpg_image.get_pixel(CLIP_WIDTH / 2, CLIP_HEIGHT * 3 / 4).0;
    assert!(jpg_top[0] > 240 && jpg_top[2] < 15, "jpeg top {jpg_top:?}");
    assert!(
        jpg_bottom[2] > 240 && jpg_bottom[0] < 15,
        "jpeg bottom {jpg_bottom:?}"
    );

    eprintln!(
        "PIXELS: top={top:?} bottom={bottom:?} png_top={png_top:?} png_bottom={png_bottom:?} \
         jpeg_top={jpg_top:?} jpeg_bottom={jpg_bottom:?}"
    );

    handle.terminate_destroy();
}

#[test]
fn twenty_captures_on_the_worker_do_not_grow_without_bound() {
    const TEST: &str = "twenty_captures_on_the_worker_do_not_grow_without_bound";
    if !runnable(TEST) {
        return;
    }

    let holder = tempfile::tempdir().expect("a temp dir");
    let clip = make_two_tone_clip(holder.path());
    let (_library, handle) = open_silent(&clip);
    wait_for_video(&handle);
    let handle = Arc::new(handle);

    let baseline = resident_kib();
    let mut top_red = 0;
    let mut bottom_blue = 0;

    for round in 0..20 {
        let frame = capture_on_worker(Arc::clone(&handle))
            .unwrap_or_else(|error| panic!("capture {round} failed: {error}"));
        assert_eq!((frame.width, frame.height), (CLIP_WIDTH, CLIP_HEIGHT));
        if pixel(&frame, CLIP_WIDTH / 2, CLIP_HEIGHT / 4)[0] > 240 {
            top_red += 1;
        }
        if pixel(&frame, CLIP_WIDTH / 2, CLIP_HEIGHT * 3 / 4)[2] > 240 {
            bottom_blue += 1;
        }
    }
    assert_eq!(top_red, 20);
    assert_eq!(bottom_blue, 20);

    let after = resident_kib();
    // Indicative, not a proof: the RAII guard (and its counter test) is the
    // proof that every node is freed once. A leak of 20 frames (160×120×4 =
    // 75 KiB each) would show as > 1.5 MiB; the bound leaves allocator noise.
    if let (Some(before), Some(after)) = (baseline, after) {
        let grown = after.saturating_sub(before);
        eprintln!("RSS: before={before} KiB after={after} KiB grown={grown} KiB");
        assert!(
            grown < 8 * 1024,
            "20 captures grew the process by {grown} KiB"
        );
    }

    let handle = Arc::try_unwrap(handle).expect("the only handle reference");
    handle.terminate_destroy();
}

#[test]
fn a_handle_with_no_video_is_a_clean_error_not_a_panic() {
    const TEST: &str = "a_handle_with_no_video_is_a_clean_error_not_a_panic";
    if !libmpv_available() {
        eprintln!("SKIP: {TEST}: libmpv is not installed on this machine");
        return;
    }

    let library = LoadedLibmpv::load().expect("libmpv loads");
    let handle = library
        .create_initialized_handle([("vo", "null"), ("ao", "null"), ("load-scripts", "no")])
        .expect("the handle initializes");

    let error = capture_frame(&handle, &library).expect_err("no frame yet");
    assert!(matches!(error, SnapshotError::NoFrame | SnapshotError::Mpv(_)), "{error:?}");

    handle.terminate_destroy();
}

#[test]
fn the_capture_budget_is_short_enough_to_notice() {
    assert!(CAPTURE_BUDGET >= Duration::from_millis(500));
    assert!(CAPTURE_BUDGET <= Duration::from_secs(30));
}

/// The process's resident set in KiB, when `ps` answers (indicative only).
fn resident_kib() -> Option<u64> {
    let pid = std::process::id().to_string();
    let output = Command::new("ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout).trim().parse().ok()
}
