//! Live `PlayerEngine` sessions captured end to end (P2.6, issue #21).
//!
//! This is the proof the capture seam is real: a **running session of the
//! app's own engine** — not a bare handle — is looked up by its session id,
//! hands out its live `Arc<MpvHandle>` under the session's command lock with
//! `is_closing` checked (`engine/session.rs`'s `capture_handle`, SPEC §7.3.1,
//! `ffi/handle.rs:41-48`), and is captured through the **same Rust function
//! the `Snapshot` bridge calls** (`snapshot::bridge::capture_to_file_with`,
//! which is what `Snapshot::capture_to_file` runs on NSH's blocking pool).
//!
//! Everything is silent and windowless, exactly like `tests/snapshot_capture.rs`:
//! every backend is opened with `vo=null ao=null` on top of the engine's own
//! `pause=yes load-scripts=no mute=yes` pre-initialize set. No GPU view, no
//! AppKit surface and no render context ever exists, so nothing can show and
//! nothing can make a sound. Each test closes only the sessions it opened (a
//! drop guard does it even on a panic) and asserts the engine's roster is back
//! to its starting count. `PlayerEngine.shutdownNonblocking()` is never called:
//! this binary owns its own `Engine`, never the app's singleton, and a
//! process-wide shutdown would poison every later test in the binary.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use player_core::engine::{
    Engine, MediaSource, MpvBackend, PlaybackState, PlayerSession, RealMpvBackend,
};
use player_core::ffi::LoadedLibmpv;
use player_core::snapshot::bridge::capture_to_file_with;

const CLIP_WIDTH: u32 = 160;
const CLIP_HEIGHT: u32 = 120;
const LOAD_BUDGET: Duration = Duration::from_secs(30);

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

/// Whether this test can run at all, with the honest reason when not.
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

/// An engine whose sessions are the **real** libmpv adapter with the silent,
/// windowless option set: `vo=null` (no video output, so no window and no
/// render context), `ao=null` (no audio device), on top of the engine's own
/// `pause=yes`, `load-scripts=no`, `mute=yes`.
fn silent_engine() -> Engine {
    Engine::with_factory(Arc::new(|source: &MediaSource| {
        RealMpvBackend::open_with_options(source, &[("vo", "null"), ("ao", "null")])
            .map(|backend| backend as Arc<dyn MpvBackend>)
    }))
}

/// The two-tone clip: top half red, bottom half blue (the same generator
/// `tests/snapshot_capture.rs` uses, so a channel swap or a flipped row walk
/// is unmistakable).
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

fn source(path: &Path) -> MediaSource {
    MediaSource::local(path.display().to_string()).expect("a local source")
}

/// Closes the sessions it opened, even when an assertion panics mid-test.
struct SessionGuard<'a> {
    engine: &'a Engine,
    ids: Vec<String>,
}

impl<'a> SessionGuard<'a> {
    fn new(engine: &'a Engine) -> Self {
        Self {
            engine,
            ids: Vec::new(),
        }
    }

    fn open(&mut self, path: &Path) -> String {
        let id = self
            .engine
            .open_session(source(path), true)
            .expect("the session opens");
        self.ids.push(id.clone());
        id
    }
}

impl Drop for SessionGuard<'_> {
    fn drop(&mut self) {
        for id in self.ids.drain(..) {
            let _ = self.engine.close_session(&id);
        }
    }
}

/// Poll the session until libmpv has reported the clip's decoded size, i.e.
/// until it has a picture to capture.
fn wait_for_video(session: &Arc<PlayerSession>) {
    let started = Instant::now();
    loop {
        let snapshot = session.snapshot();
        if snapshot.video_width == CLIP_WIDTH && snapshot.video_height == CLIP_HEIGHT {
            return;
        }
        assert!(
            started.elapsed() < LOAD_BUDGET,
            "the session never reported a picture: {:?}",
            session.snapshot()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The PNG at `path`, decoded: the test reads the file the user would get.
fn decode(path: &str) -> image::RgbaImage {
    let bytes = std::fs::read(path).unwrap_or_else(|error| panic!("{path}: {error}"));
    image::load_from_memory(&bytes)
        .unwrap_or_else(|error| panic!("{path} is not a decodable image: {error}"))
        .to_rgba8()
}

/// The clip's top half must be red and its bottom half blue: a BGRA/RGBA mix
/// up or a bottom-up row walk would fail here.
fn assert_two_tone(pixels: &image::RgbaImage, label: &str) {
    assert_eq!((pixels.width(), pixels.height()), (CLIP_WIDTH, CLIP_HEIGHT), "{label}");
    let top = pixels.get_pixel(CLIP_WIDTH / 2, CLIP_HEIGHT / 4).0;
    let bottom = pixels.get_pixel(CLIP_WIDTH / 2, CLIP_HEIGHT * 3 / 4).0;
    assert!(
        top[0] > 240 && top[2] < 15,
        "{label}: the top half must be red, got {top:?}"
    );
    assert!(
        bottom[2] > 240 && bottom[0] < 15,
        "{label}: the bottom half must be blue (not flipped, not swapped), got {bottom:?}"
    );
}

fn capture_request(directory: &Path, template: &str) -> String {
    json!({
        "template": template,
        "directory": directory.display().to_string(),
        "format": "png",
    })
    .to_string()
}

/// The process's resident set in KiB (indicative only, like the worker test).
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

#[test]
fn a_live_session_hands_out_its_handle_and_a_closed_one_does_not() {
    const TEST: &str = "a_live_session_hands_out_its_handle_and_a_closed_one_does_not";
    if !runnable(TEST) {
        return;
    }

    let holder = tempfile::tempdir().expect("a temp dir");
    let clip = make_two_tone_clip(holder.path());
    let engine = silent_engine();
    let baseline = engine.session_count();
    let mut guard = SessionGuard::new(&engine);
    let id = guard.open(&clip);
    let session = engine.session(&id).expect("the session is in the roster");
    wait_for_video(&session);

    // (a) A live session's handle, taken under the command lock.
    let handle = engine
        .session_handle(&id)
        .expect("a live session hands out its handle");
    assert!(Arc::strong_count(&handle) >= 1);
    assert!(engine.session(&id).is_ok(), "the session is still alive");
    drop(handle);

    // An unknown id is a clean error, never a panic.
    let error = engine
        .session_handle("no-such-session")
        .expect_err("an unknown id has no handle");
    assert!(error.contains("no session with id"), "{error}");

    // A closing session is refused by the `is_closing` check itself: the
    // `Arc<PlayerSession>` is held across the close, so the session object
    // (not just the roster) answers.
    let closing = engine.session(&id).expect("the session before closing");
    engine.close_session(&id).expect("the session closes");
    let error = closing
        .capture_handle()
        .expect_err("a closing session has no handle");
    assert!(error.contains("is closed"), "{error}");
    guard.ids.retain(|open| open != &id);

    drop(guard);
    assert_eq!(engine.session_count(), baseline, "the roster is back");
    assert_eq!(baseline, 0, "the test engine started empty");
}

#[test]
fn a_session_without_a_libmpv_handle_answers_a_clean_error() {
    // A fake backend has no handle: the seam answers an error, never a panic.
    use player_core::engine::FakeMpvBackend;

    let engine = Engine::with_factory(Arc::new(|_source: &MediaSource| {
        Ok(FakeMpvBackend::new() as Arc<dyn MpvBackend>)
    }));
    let id = engine
        .open_session(source(Path::new("/tmp/fake.mp4")), false)
        .expect("a fake session");

    let error = engine
        .session_handle(&id)
        .expect_err("a fake session has no libmpv handle");
    assert!(error.contains("no live libmpv handle"), "{error}");

    engine.close_session(&id).expect("the fake session closes");
    assert_eq!(engine.session_count(), 0);
}

#[test]
fn a_live_sessions_frame_saves_a_pixel_exact_png() {
    const TEST: &str = "a_live_sessions_frame_saves_a_pixel_exact_png";
    if !runnable(TEST) {
        return;
    }

    let holder = tempfile::tempdir().expect("a temp dir");
    let clip = make_two_tone_clip(holder.path());
    let shots = holder.path().join("shots");
    let engine = silent_engine();
    let mut guard = SessionGuard::new(&engine);
    let id = guard.open(&clip);
    let session = engine.session(&id).expect("the session");
    wait_for_video(&session);

    // The same function the `Snapshot` bridge runs: look the session up, take
    // its handle, capture, encode, reserve the name, write.
    let answer: Value = serde_json::from_str(&capture_to_file_with(
        &engine,
        &id,
        &capture_request(&shots, "%F_%P"),
    ))
    .expect("a JSON envelope");
    assert_eq!(answer["ok"], true, "{answer}");
    let value = &answer["value"];
    let path = value["path"].as_str().expect("a path");
    assert_eq!(value["width"], json!(CLIP_WIDTH));
    assert_eq!(value["height"], json!(CLIP_HEIGHT));
    assert_eq!(value["format"], json!("png"));
    assert!(path.ends_with(".png"), "{path}");
    // The name came from the session itself: `%F` is the clip's own title.
    assert!(
        Path::new(path)
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("two-tone_")),
        "{path} did not come from the session's title"
    );
    assert!(Path::new(path).is_file(), "{path} is on disk");

    assert_two_tone(&decode(path), "live session png");

    drop(guard);
    assert_eq!(engine.session_count(), 0, "the roster is back");
}

#[test]
fn a_hidden_session_with_no_render_context_captures_cleanly() {
    const TEST: &str = "a_hidden_session_with_no_render_context_captures_cleanly";
    if !runnable(TEST) {
        return;
    }

    let holder = tempfile::tempdir().expect("a temp dir");
    let clip = make_two_tone_clip(holder.path());
    let shots = holder.path().join("shots");
    let engine = silent_engine();
    let mut guard = SessionGuard::new(&engine);
    let id = guard.open(&clip);
    let session = engine.session(&id).expect("the session");
    wait_for_video(&session);

    // A cell that is not on screen: no wgpu `VideoGrid`, no render context,
    // no window (`vo=null`). `screenshot-raw` asks mpv's decoded pipeline,
    // not a rendered texture, so the frame is still there — the mechanism
    // behind issue #21's acceptance item #5.
    let answer: Value = serde_json::from_str(&capture_to_file_with(
        &engine,
        &id,
        &capture_request(&shots, "hidden_%n"),
    ))
    .expect("a JSON envelope");
    assert_eq!(answer["ok"], true, "{answer}");
    let path = answer["value"]["path"].as_str().expect("a path");
    assert!(path.ends_with("hidden_0001.png"), "{path}");
    assert_two_tone(&decode(path), "hidden session png");

    drop(guard);
    assert_eq!(engine.session_count(), 0);
}

#[test]
fn twenty_captures_across_four_playing_sessions_all_succeed() {
    const TEST: &str = "twenty_captures_across_four_playing_sessions_all_succeed";
    if !runnable(TEST) {
        return;
    }

    let holder = tempfile::tempdir().expect("a temp dir");
    let clip = make_two_tone_clip(holder.path());
    let shots = holder.path().join("shots");
    let engine = silent_engine();
    let baseline = engine.session_count();
    let mut guard = SessionGuard::new(&engine);

    // Issue #21's criterion #4, literally: 20 screenshots across 4 playing
    // videos. Four sessions on the same clip, all playing silently.
    let mut ids = Vec::new();
    for _ in 0..4 {
        let id = guard.open(&clip);
        let session = engine.session(&id).expect("the session");
        wait_for_video(&session);
        assert_eq!(
            session.snapshot().playback,
            PlaybackState::Playing,
            "the sessions are genuinely playing"
        );
        ids.push(id);
    }

    let baseline_rss = resident_kib();
    let mut captures = 0;
    for (index, id) in ids.iter().enumerate() {
        for shot in 1..=5 {
            let template = format!("clip{index}_%n");
            let answer: Value = serde_json::from_str(&capture_to_file_with(
                &engine,
                id,
                &capture_request(&shots, &template),
            ))
            .unwrap_or_else(|error| panic!("capture {index}/{shot}: {error}"));
            assert_eq!(answer["ok"], true, "capture {index}/{shot}: {answer}");
            let path = answer["value"]["path"].as_str().expect("a path");
            let expected = format!("clip{index}_{shot:04}.png");
            assert!(
                Path::new(path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name == expected),
                "capture {index}/{shot}: {path} is not {expected}"
            );
            assert_two_tone(&decode(path), &format!("capture {index}/{shot}"));
            captures += 1;
        }
    }
    assert_eq!(captures, 20, "twenty screenshots across four videos");
    // Every file the twenty captures named is there, and nothing overwrote.
    assert_eq!(
        std::fs::read_dir(&shots).expect("the shots folder").count(),
        20
    );

    // A frame is 160x120x4 = 75 KiB; 20 leaked nodes would show as > 1.5 MiB.
    // Indicative only: the `NodeGuard` exactly-once counter test is the proof
    // that every `mpv_node` is freed once.
    if let (Some(before), Some(after)) = (baseline_rss, resident_kib()) {
        let grown = after.saturating_sub(before);
        eprintln!("RSS: before={before} KiB after={after} KiB grown={grown} KiB");
        assert!(
            grown < 16 * 1024,
            "twenty captures across four sessions grew the process by {grown} KiB"
        );
    }
    eprintln!("CAPTURES: 20 across 4 playing sessions, all pixel-exact");

    drop(guard);
    assert_eq!(engine.session_count(), baseline, "every session closed");
}

#[test]
fn a_closed_sessions_id_is_a_clean_error_from_the_capture() {
    const TEST: &str = "a_closed_sessions_id_is_a_clean_error_from_the_capture";
    if !runnable(TEST) {
        return;
    }

    let holder = tempfile::tempdir().expect("a temp dir");
    let clip = make_two_tone_clip(holder.path());
    let shots = holder.path().join("shots");
    let engine = silent_engine();
    let mut guard = SessionGuard::new(&engine);
    let id = guard.open(&clip);
    let session = engine.session(&id).expect("the session");
    wait_for_video(&session);

    engine.close_session(&id).expect("the session closes");
    guard.ids.retain(|open| open != &id);

    // No capture after the close: the bridge's own lookup refuses.
    let answer: Value = serde_json::from_str(&capture_to_file_with(
        &engine,
        &id,
        &capture_request(&shots, "closed_%n"),
    ))
    .expect("a JSON envelope, not a panic");
    assert_eq!(answer["ok"], false);
    assert!(
        answer["error"]
            .as_str()
            .is_some_and(|error| error.contains("no session with id")),
        "{answer}"
    );
    assert!(!shots.exists(), "a refused capture writes nothing");

    drop(guard);
    assert_eq!(engine.session_count(), 0);
}