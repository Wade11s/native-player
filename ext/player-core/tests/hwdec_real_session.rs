//! The hardware-decoding path against **real libmpv**, silently and with no
//! window (P2.8, issue #23).
//!
//! Every probe here reproduces the shipped render path exactly: the app's own
//! [`player_core::render::source::playback_options`] with `hwdec` swapped, a
//! `MPV_RENDER_API_TYPE_SW` render context, and a memory buffer as the render
//! target (`MPV_RENDER_PARAM_SW_POINTER`) — the same off-screen target
//! `examples/vt_probe.rs` used in P0.5. Nothing creates a window, an
//! `NSOpenGLView`, a `QApplication` or a panel; every handle is `ao=null`,
//! `mute=yes`, `config=no`, `load-scripts=no` and closes only its own id.
//!
//! The five facts these tests establish:
//!
//! 1. `hwdec=no` really decodes in software (`hwdec-current=no`) and the clock
//!    advances.
//! 2. `hwdec=videotoolbox-copy` really engages VideoToolbox and the frames
//!    come back to the CPU (`classify` → `HardwareCopyBack`), and the SW
//!    renderer is **never** told `videotoolbox` (ADR `0006`: it would fall back
//!    silently and cost CPU). On a runner without VideoToolbox (a VM) the test
//!    says so and asserts the fallback classification instead of failing.
//! 3. A codec VideoToolbox cannot decode (FFV1) still plays to the end: the
//!    request degrades, the clock advances, nothing hangs (every stage is
//!    bounded).
//! 4. The BGRA channel order is identical on the software and copy-back
//!    paths: a red/blue test pattern stays red/blue (the byte offsets come from
//!    the renderer's own layout — BGRA, blue first).
//! 5. 100 open → decode → close cycles return RSS close to the baseline
//!    (printed as `CHURN RSS baseline_mb=… final_mb=… delta_mb=…`).
//!
//! The tests serialise themselves through one mutex: two probes measuring CPU
//! or RSS at once would measure each other. `cargo test --test
//! hwdec_real_session -- --nocapture --test-threads=1` prints the numbers the
//! benchmark report cites.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use player_core::engine::{MediaSource, MpvBackend, PlayerSession, RealMpvBackend};
use player_core::ffi::{
    HOMEBREW_APPLE_SILICON, HOMEBREW_INTEL, LibLoadError, LoadedLibmpv, MpvRenderContext,
    RenderParams, abi, bundle_dylib_path, env_override_path,
};
use player_core::hwdec::policy::{DecodeMode, session_open_options};
use player_core::hwdec::reload::SessionControl;
use player_core::hwdec::session::PlayerSessionControl;
use player_core::platform::macos::videotoolbox::{self, DecodePath};
use player_core::render::pixels::{AlignedBuffer, BYTES_PER_PIXEL};
use player_core::render::source::playback_options;

/// One probe at a time: these measure CPU and RSS.
fn serial() -> MutexGuard<'static, ()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The render target the colour and churn probes use: 640×360 is enough for
/// both and keeps the software conversion cheap.
const TARGET_WIDTH: u32 = 640;
const TARGET_HEIGHT: u32 = 360;

/// The render target the CPU table uses: **1920×1080**, matching P0.5's
/// methodology (ADR `0006`) so the scaler does no work on a 1080p clip and the
/// decoder's share of the CPU is what the comparison shows. A smaller target
/// would measure swscale's downscale, which dwarfs the decoder.
const TABLE_WIDTH: u32 = 1920;
const TABLE_HEIGHT: u32 = 1080;

/// The longest any probe may take before the test fails loudly rather than
/// hanging CI.
const PROBE_STAGE_TIMEOUT: Duration = Duration::from_secs(20);

/// Load libmpv, or report that this machine simply has none.
///
/// The canonical rule (the one `bookmarks_real_session.rs` and
/// `real_session.rs` follow): **a machine that has libmpv installed and fails
/// to load it is a real defect, not a reason to skip**. So an install at a
/// default Homebrew location or the app bundle, and any explicit
/// `NATIVEPLAYER_LIBMPV` override, must panic with the loader's own message.
/// Only a genuinely missing library skips — a GitHub macOS runner has none.
fn libmpv_available(test_name: &str) -> bool {
    match LoadedLibmpv::load() {
        Ok(_) => true,
        Err(error) => {
            let default_installed = [HOMEBREW_APPLE_SILICON, HOMEBREW_INTEL]
                .iter()
                .any(|path| Path::new(path).exists())
                || bundle_dylib_path().is_some_and(|path| path.exists());
            if default_installed && env_override_path().is_none() {
                panic!("{test_name}: libmpv is installed but failed to load: {error}");
            }
            if env_override_path().is_some() {
                // An explicit override that does not work must never be
                // silently skipped: the caller asked for that library.
                panic!(
                    "{test_name}: NATIVEPLAYER_LIBMPV is set but the library failed to load: {error}"
                );
            }
            assert!(
                matches!(
                    error,
                    LibLoadError::LibraryNotFound { .. } | LibLoadError::LibraryLoadFailed { .. }
                ),
                "{test_name}: unexpected load failure: {error:?}"
            );
            eprintln!(
                "SKIP {test_name}: libmpv unavailable ({}): {error}",
                error.problem_kind()
            );
            false
        }
    }
}

/// Whether `ffmpeg` is on PATH (the clips are generated with it); a machine
/// without it skips the test with a reason instead of failing.
fn ffmpeg_available(test_name: &str) -> bool {
    match Command::new("ffmpeg").arg("-version").output() {
        Ok(output) if output.status.success() => true,
        _ => {
            eprintln!("SKIP {test_name}: ffmpeg is not on PATH (no test clip can be generated)");
            false
        }
    }
}

/// A scratch directory of generated clips, removed when the test ends.
struct Clips {
    dir: PathBuf,
}

impl Drop for Clips {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Clips {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "np-i23-clips-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create the clip directory");
        Self { dir }
    }

    /// Run one ffmpeg encode with an argument array (never a shell string).
    fn encode(&self, name: &str, args: &[&str]) -> PathBuf {
        let path = self.dir.join(name);
        let mut command = Command::new("ffmpeg");
        command.args(["-hide_banner", "-loglevel", "error", "-y"]);
        command.args(args);
        command
            .arg(&path)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped());
        let output = command.output().expect("run ffmpeg");
        assert!(
            output.status.success(),
            "ffmpeg failed to generate {name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(path.is_file(), "ffmpeg did not write {name}");
        path
    }

    /// A 3 s H.264 640×360 clip with motion (`testsrc2`, the generator's own
    /// pattern), encoded with `libx264` and falling back to `mpeg4` only if
    /// this build has no libx264 (verified: this host has it).
    fn h264(&self) -> PathBuf {
        let base = [
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=640x360:rate=30",
            "-t",
            "3",
            "-pix_fmt",
            "yuv420p",
        ];
        let mut with_x264: Vec<&str> = base.to_vec();
        with_x264.extend(["-c:v", "libx264", "-preset", "veryfast", "-g", "60"]);
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.encode("h264-360p.mp4", &with_x264)
        })) {
            Ok(path) => path,
            Err(_) => {
                let mut with_mpeg4: Vec<&str> = base.to_vec();
                with_mpeg4.extend(["-c:v", "mpeg4", "-q:v", "5"]);
                eprintln!("INFO: libx264 unavailable; using mpeg4 for the decode probe");
                self.encode("mpeg4-360p.mp4", &with_mpeg4)
            }
        }
    }

    /// A 3 s clip whose left half is red and right half is blue, encoded with
    /// `libx264` at 4:2:0 (the format VideoToolbox decodes on this machine).
    fn quadrants(&self) -> PathBuf {
        self.encode(
            "quadrants.mp4",
            &[
                "-f",
                "lavfi",
                "-i",
                "color=c=red:s=320x360:d=3:r=30",
                "-f",
                "lavfi",
                "-i",
                "color=c=blue:s=320x360:d=3:r=30",
                "-filter_complex",
                "hstack=inputs=2",
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-pix_fmt",
                "yuv420p",
            ],
        )
    }

    /// A 3 s FFV1 clip: a lossless codec VideoToolbox never decodes, so the
    /// hardware request has to degrade (the issue's fallback case).
    fn ffv1(&self) -> PathBuf {
        self.encode(
            "unsupported.mkv",
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x180:rate=25",
                "-t",
                "3",
                "-c:v",
                "ffv1",
                "-pix_fmt",
                "yuv420p",
            ],
        )
    }

    /// A 3 s 1080p HEVC Main10 clip for the CPU table: the format P0.5
    /// measured VideoToolbox's largest saving on (ADR `0006`).
    fn hevc_1080p(&self) -> PathBuf {
        self.encode(
            "hevc10-1080p.mp4",
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=1920x1080:rate=30",
                "-t",
                "6",
                "-c:v",
                "libx265",
                "-preset",
                "veryfast",
                "-b:v",
                "8M",
                "-pix_fmt",
                "yuv420p10le",
                "-tag:v",
                "hvc1",
            ],
        )
    }

    /// A 3 s 1080p H.264 clip for the CPU/RSS table.
    fn h264_1080p(&self) -> PathBuf {
        self.encode(
            "h264-1080p.mp4",
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=1920x1080:rate=30",
                "-t",
                "3",
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-pix_fmt",
                "yuv420p",
                "-g",
                "60",
            ],
        )
    }
}

// -- process measurement -------------------------------------------------

/// `struct timeval` on macOS: a 64-bit seconds field and a 32-bit
/// microseconds field, padded to 16 bytes (the layout `getrusage` fills).
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Timeval {
    seconds: i64,
    microseconds: i32,
    _padding: i32,
}

/// The prefix of `struct rusage` this probe reads: only the two CPU times.
/// The full structure is larger, so a generously sized opaque tail follows it.
#[repr(C)]
struct Rusage {
    user: Timeval,
    system: Timeval,
    _rest: [u64; 20],
}

unsafe extern "C" {
    fn getrusage(who: i32, usage: *mut Rusage) -> i32;
}

const RUSAGE_SELF: i32 = 0;

/// This process's CPU time (user + system) in seconds.
fn cpu_seconds() -> f64 {
    let mut usage = Rusage {
        user: Timeval::default(),
        system: Timeval::default(),
        _rest: [0; 20],
    };
    // SAFETY: `usage` is a writable, correctly sized `struct rusage` prefix
    // (RUSAGE_SELF fills it), and the call cannot fail for RUSAGE_SELF.
    let code = unsafe { getrusage(RUSAGE_SELF, &mut usage) };
    assert_eq!(code, 0, "getrusage(RUSAGE_SELF) failed");
    let seconds = |value: Timeval| value.seconds as f64 + f64::from(value.microseconds) / 1e6;
    seconds(usage.user) + seconds(usage.system)
}

/// This process's resident set size in MB, read from `ps` with an argument
/// array.
fn rss_mb() -> f64 {
    let pid = std::process::id().to_string();
    let output = Command::new("ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()
        .expect("run ps");
    let text = String::from_utf8_lossy(&output.stdout);
    let kb: f64 = text
        .trim()
        .parse()
        .unwrap_or_else(|_| panic!("ps rss output {text:?} is not a number"));
    kb / 1024.0
}

// -- the off-screen probe ------------------------------------------------

/// What one probe measured.
#[derive(Debug, Default)]
struct ProbeResult {
    hwdec_current: String,
    frames: u64,
    first_position_ms: i64,
    last_position_ms: i64,
    cpu_seconds: f64,
    wall_seconds: f64,
    rss_mb: f64,
}

impl ProbeResult {
    /// The measured playback rate (`Δposition / Δwall`), the number the report
    /// quotes.
    fn playback_rate(&self) -> f64 {
        if self.wall_seconds <= 0.0 {
            return 0.0;
        }
        (self.last_position_ms - self.first_position_ms) as f64 / 1000.0 / self.wall_seconds
    }
}

/// One off-screen software-render probe.
struct Probe<'clip> {
    library: &'clip LoadedLibmpv,
    path: &'clip Path,
    hwdec: &'clip str,
    /// The software render target in pixels.
    target: (u32, u32),
}

impl<'clip> Probe<'clip> {
    /// A probe at the cheap colour/churn target.
    fn new(library: &'clip LoadedLibmpv, path: &'clip Path, hwdec: &'clip str) -> Self {
        Self {
            library,
            path,
            hwdec,
            target: (TARGET_WIDTH, TARGET_HEIGHT),
        }
    }

    /// A probe at the CPU table's 1080p target (P0.5's methodology).
    fn at_table_target(library: &'clip LoadedLibmpv, path: &'clip Path, hwdec: &'clip str) -> Self {
        Self {
            library,
            path,
            hwdec,
            target: (TABLE_WIDTH, TABLE_HEIGHT),
        }
    }
}

impl Probe<'_> {
    /// Play for `seconds` and report what libmpv did.
    fn run(&self, seconds: f64) -> ProbeResult {
        let silent = true;
        let has_zimg = false;
        let mut options = playback_options(silent, has_zimg);
        // The one variable under test, plus the extra-frame pool pinned to
        // zero (ADR 0006's memory rule).
        for option in &mut options {
            if option.0 == "hwdec" {
                option.1 = self.hwdec;
            }
        }
        options.push(("hwdec-extra-frames", "0"));

        let handle = self
            .library
            .create_initialized_handle(options.iter().copied())
            .expect("mpv_initialize");

        let mut result = ProbeResult::default();
        {
            let mut create = RenderParams::new();
            create.push_api_type(abi::RENDER_API_TYPE_SW);
            let mut context =
                MpvRenderContext::create(&handle, &mut create).expect("the software render context");

            let (width, height) = self.target;
            let stride = width as usize * BYTES_PER_PIXEL;
            let needed = stride * height as usize;
            let mut pixels = AlignedBuffer::new(needed);

            handle
                .command(&["loadfile", &self.path.to_string_lossy(), "replace"])
                .expect("loadfile");
            handle
                .set_property_string("pause", "no")
                .expect("unpause");

            let deadline = Instant::now() + Duration::from_secs_f64(seconds);
            let started = Instant::now();
            let cpu_started = cpu_seconds();
            let mut last_update = Instant::now();
            while Instant::now() < deadline {
                let flags = context.update();
                if flags & abi::RENDER_UPDATE_FRAME == 0 {
                    // No new frame: the app's render worker waits on the
                    // update callback's signal, so rendering here would only
                    // measure this probe's own spin.
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                }
                let mut draw = RenderParams::new();
                draw.push_sw_size(width as i32, height as i32);
                draw.push_sw_format("bgra");
                draw.push_sw_stride(stride);
                // SAFETY: the buffer is `stride * height` bytes, 64-byte
                // aligned, and stays alive until `render` returns.
                unsafe { draw.push_sw_pointer(pixels.as_mut_ptr()) };
                draw.push_block_for_target_time(false);
                context
                    .render(&mut draw)
                    .expect("mpv_render_context_render");
                result.frames += 1;

                if last_update.elapsed() >= Duration::from_millis(50) {
                    last_update = Instant::now();
                    if let Ok(current) = handle.get_property_string("hwdec-current")
                        && !current.is_empty()
                    {
                        result.hwdec_current = current;
                    }
                    if let Ok(position) = handle.get_property_f64("time-pos")
                        && position.is_finite()
                    {
                        let position_ms = (position * 1000.0).round() as i64;
                        if result.first_position_ms == 0 && position_ms > 0 {
                            result.first_position_ms = position_ms;
                        }
                        if position_ms > result.last_position_ms {
                            result.last_position_ms = position_ms;
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            result.wall_seconds = started.elapsed().as_secs_f64();
            result.cpu_seconds = cpu_seconds() - cpu_started;
            result.rss_mb = rss_mb();
            assert!(
                started.elapsed() < PROBE_STAGE_TIMEOUT,
                "the probe overran its bounded stage"
            );
        }

        // The render context is dropped (its own thread would free it in the
        // app); then the core is terminated exactly as `render::source` does.
        handle.terminate_destroy();
        if result.hwdec_current.is_empty() {
            result.hwdec_current = "no".to_owned();
        }
        result
    }

    /// Render one frame and answer the BGRA pixels plus the stride.
    fn one_frame(&self) -> (AlignedBuffer, usize) {
        let mut options = playback_options(true, false);
        for option in &mut options {
            if option.0 == "hwdec" {
                option.1 = self.hwdec;
            }
        }
        options.push(("hwdec-extra-frames", "0"));
        let handle = self
            .library
            .create_initialized_handle(options.iter().copied())
            .expect("mpv_initialize");

        let (width, height) = self.target;
        let stride = width as usize * BYTES_PER_PIXEL;
        let needed = stride * height as usize;
        let mut pixels = AlignedBuffer::new(needed);
        {
            let mut create = RenderParams::new();
            create.push_api_type(abi::RENDER_API_TYPE_SW);
            let mut context =
                MpvRenderContext::create(&handle, &mut create).expect("the software render context");
            handle
                .command(&["loadfile", &self.path.to_string_lossy(), "replace"])
                .expect("loadfile");
            handle
                .set_property_string("pause", "no")
                .expect("unpause");

            let deadline = Instant::now() + PROBE_STAGE_TIMEOUT;
            let mut rendered = 0_u64;
            while Instant::now() < deadline && rendered < 12 {
                let flags = context.update();
                if flags & abi::RENDER_UPDATE_FRAME == 0 {
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                }
                let mut draw = RenderParams::new();
                draw.push_sw_size(width as i32, height as i32);
                draw.push_sw_format("bgra");
                draw.push_sw_stride(stride);
                // SAFETY: as above: the buffer outlives the render call.
                unsafe { draw.push_sw_pointer(pixels.as_mut_ptr()) };
                draw.push_block_for_target_time(false);
                context
                    .render(&mut draw)
                    .expect("mpv_render_context_render");
                rendered += 1;
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(rendered > 0, "no frame was rendered");
        }
        handle.terminate_destroy();
        (pixels, stride)
    }
}

/// One BGRA pixel as `(red, green, blue)`, read by the renderer's own byte
/// layout (blue first).
fn rgb_at(pixels: &AlignedBuffer, stride: usize, x: usize, y: usize) -> (u8, u8, u8) {
    let offset = y * stride + x * BYTES_PER_PIXEL;
    let bytes = pixels.as_slice();
    (bytes[offset + 2], bytes[offset + 1], bytes[offset])
}

/// The average of a small square around `(x, y)`, so 4:2:0 chroma error does
/// not decide the assertion.
fn average_rgb(pixels: &AlignedBuffer, stride: usize, x: usize, y: usize) -> (u8, u8, u8) {
    let mut sums = (0_u32, 0_u32, 0_u32);
    let mut count = 0_u32;
    for dy in 0..5 {
        for dx in 0..5 {
            let (r, g, b) = rgb_at(pixels, stride, x + dx, y + dy);
            sums.0 += u32::from(r);
            sums.1 += u32::from(g);
            sums.2 += u32::from(b);
            count += 1;
        }
    }
    (
        (sums.0 / count) as u8,
        (sums.1 / count) as u8,
        (sums.2 / count) as u8,
    )
}

// -- the tests -----------------------------------------------------------

/// A paused, silent, **window-less** production session on `source`.
///
/// This is the `PlayerSession` seam the shell uses: `MediaSource` (whose
/// `options` the real backend applies before every `loadfile`), the real
/// backend, and the session's own command lock. `vo=null` keeps it entirely
/// off screen — the pool cap is an option on the handle, not something the
/// software renderer owns.
fn open_production_session(id: &str, source: MediaSource) -> std::sync::Arc<PlayerSession> {
    let backend = RealMpvBackend::open_with_options(
        &source,
        &[
            ("ao", "null"),
            ("vo", "null"),
            ("mute", "yes"),
            ("config", "no"),
            ("load-scripts", "no"),
        ],
    )
    .expect("the real backend");
    let dirty = std::sync::Arc::new(|| {});
    PlayerSession::open(
        id.to_owned(),
        source,
        backend as std::sync::Arc<dyn MpvBackend>,
        dirty,
        false,
    )
    .expect("open the production session")
}

#[test]
fn software_mode_decodes_on_the_cpu_and_advances() {
    let test_name = "software_mode_decodes_on_the_cpu_and_advances";
    let _guard = serial();
    if !libmpv_available(test_name) {
        return;
    }
    if !ffmpeg_available(test_name) {
        return;
    }
    let clips = Clips::new("software");
    let clip = clips.h264();
    let library = LoadedLibmpv::load().expect("libmpv");

    let result = Probe::new(&library, &clip, videotoolbox::SOFTWARE).run(2.0);

    println!(
        "SOFTWARE probe: hwdec-current={:?} frames={} rate={:.3} cpu_s={:.3} rss_mb={:.1}",
        result.hwdec_current,
        result.frames,
        result.playback_rate(),
        result.cpu_seconds,
        result.rss_mb
    );
    assert_eq!(result.hwdec_current, "no", "software decode is reported");
    let report = videotoolbox::classify(videotoolbox::SOFTWARE, &result.hwdec_current);
    assert_eq!(report.path, DecodePath::Software);
    assert!(!report.hardware_decode);
    assert!(result.frames > 0, "frames were rendered");
    assert!(
        result.last_position_ms > result.first_position_ms,
        "the clock advanced: {} -> {}",
        result.first_position_ms,
        result.last_position_ms
    );
    assert!(
        result.playback_rate() > 0.5,
        "playback ran near real time: {:.3}",
        result.playback_rate()
    );
}

/// Poll one property until it reads `expected`, answering the last value seen.
///
/// The production backend's `set` is `mpv_command_async` (fire and forget), so
/// an option applied through `MediaSource.options` or `set_av_property` is
/// visible on the handle a moment later — never in the same instruction.
fn wait_property_string(session: &PlayerSession, name: &str, expected: &str) -> String {
    let deadline = Instant::now() + PROBE_STAGE_TIMEOUT;
    let mut last = String::new();
    while Instant::now() < deadline {
        if let Ok(Some(value)) = session.av_property_string(name) {
            last = value;
            if last == expected {
                return last;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    last
}

#[test]
fn the_production_session_handle_reads_the_pool_cap_back_as_zero() {
    let test_name = "the_production_session_handle_reads_the_pool_cap_back_as_zero";
    let _guard = serial();
    if !libmpv_available(test_name) {
        return;
    }
    if !ffmpeg_available(test_name) {
        return;
    }
    let clips = Clips::new("poolcap");
    let clip = clips.h264();

    // The production open seam: what `PlayerEngine.create_session(uri,
    // options_json)` fills in is exactly `policy::session_open_options`, and
    // `RealMpvBackend::load` applies those options before the first
    // `loadfile`.
    let mode = DecodeMode::Auto;
    let source =
        MediaSource::with_options(clip.to_string_lossy().as_ref(), session_open_options(mode))
            .expect("a local source with the decode options");
    let session = open_production_session("poolcap-auto", source);

    let opened = wait_property_string(&session, "hwdec-extra-frames", "0");
    println!(
        "POOL CAP readback hwdec-extra-frames={opened:?} mode={} (create_session options_json)",
        mode.as_str()
    );
    assert_eq!(opened, "0", "a new production session carries the pool cap");

    let decoder = wait_property_string(&session, "hwdec", "videotoolbox-copy");
    assert_eq!(
        decoder, "videotoolbox-copy",
        "auto asks the software renderer for copy-back, never `videotoolbox`: {decoder}"
    );

    // The production Reload All port applies a mode to the **live** handle:
    // the decoder and the pool cap, through the session's typed setters.
    let control = PlayerSessionControl::new(&session);
    control
        .set_decode_mode(DecodeMode::Software)
        .expect("the production session control applies the mode");
    let after_mode = wait_property_string(&session, "hwdec-extra-frames", "0");
    let after_hwdec = wait_property_string(&session, "hwdec", "no");
    println!(
        "POOL CAP readback hwdec-extra-frames={after_mode:?} hwdec={after_hwdec:?} mode=software (live Reload All port)"
    );
    assert_eq!(
        after_mode, "0",
        "a live session keeps the pool cap after a mode change"
    );
    assert_eq!(after_hwdec, "no", "software mode decodes on the CPU");

    // The shell's one-call live seam agrees.
    player_core::hwdec::apply_decode_mode(&session, DecodeMode::Auto)
        .expect("apply the mode directly");
    assert_eq!(
        wait_property_string(&session, "hwdec-extra-frames", "0"),
        "0"
    );

    // The handle still decodes after the option work.
    session.play().expect("play");
    let deadline = Instant::now() + PROBE_STAGE_TIMEOUT;
    let mut position_ms = 0;
    while Instant::now() < deadline {
        position_ms = session.live_position_ms();
        if position_ms > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    println!("POOL CAP decode advanced to position_ms={position_ms}");
    assert!(
        position_ms > 0,
        "the session decoded and advanced: {position_ms} ms"
    );

    // Only this test's own session is closed (never a global shutdown).
    session.close();
}

#[test]
fn copy_back_engages_videotoolbox_and_never_asks_for_gpu_frames() {
    let test_name = "copy_back_engages_videotoolbox_and_never_asks_for_gpu_frames";
    let _guard = serial();
    if !libmpv_available(test_name) {
        return;
    }
    if !ffmpeg_available(test_name) {
        return;
    }
    let clips = Clips::new("copyback");
    let clip = clips.h264();
    let library = LoadedLibmpv::load().expect("libmpv");

    let requested = videotoolbox::request_for_software_render(true);
    let result = Probe::new(&library, &clip, requested).run(2.0);

    println!(
        "COPY-BACK probe: requested={requested} hwdec-current={:?} frames={} rate={:.3} cpu_s={:.3} rss_mb={:.1}",
        result.hwdec_current,
        result.frames,
        result.playback_rate(),
        result.cpu_seconds,
        result.rss_mb
    );

    // The SW render context must never claim GPU-resident frames, whatever the
    // runner does.
    assert_ne!(
        result.hwdec_current, "videotoolbox",
        "ADR 0006: videotoolbox cannot be honored on a software render context"
    );

    let report = videotoolbox::classify(requested, &result.hwdec_current);
    if report.path == DecodePath::HardwareCopyBack {
        assert!(report.hardware_decode, "VideoToolbox decoded");
        assert!(!report.frames_on_gpu, "the frames came back to the CPU");
        assert!(
            result.frames > 0 && result.last_position_ms > result.first_position_ms,
            "copy-back playback advanced: {} -> {}",
            result.first_position_ms,
            result.last_position_ms
        );
    } else {
        // A VM without VideoToolbox: the coordinator's fallback is what runs in
        // production, and it must treat this as software.
        eprintln!(
            "INFO: videotoolbox-copy not available on this runner; exercising fallback observation"
        );
        assert_eq!(report.path, DecodePath::Software);
        assert!(!report.notice.is_empty(), "the fallback is announced");
        assert!(result.frames > 0, "the file still rendered");
    }
}

#[test]
fn an_unsupported_codec_falls_back_without_hanging() {
    let test_name = "an_unsupported_codec_falls_back_without_hanging";
    let _guard = serial();
    if !libmpv_available(test_name) {
        return;
    }
    if !ffmpeg_available(test_name) {
        return;
    }
    let clips = Clips::new("ffv1");
    let clip = clips.ffv1();
    let library = LoadedLibmpv::load().expect("libmpv");

    // Both requests: copy-back (what auto mode sends) and the GPU-resident one
    // that can never work here (ADR 0006). Neither may hang.
    for hwdec in [
        videotoolbox::request_for_software_render(true),
        videotoolbox::VIDEOTOOLBOX,
    ] {
        let result = Probe::new(&library, &clip, hwdec).run(1.5);
        println!(
            "FALLBACK probe: requested={hwdec} hwdec-current={:?} frames={} rate={:.3}",
            result.hwdec_current,
            result.frames,
            result.playback_rate()
        );
        assert_ne!(
            result.hwdec_current, "videotoolbox",
            "the SW renderer never gets GPU frames"
        );
        assert!(result.frames > 0, "frames were rendered");
        assert!(
            result.last_position_ms > result.first_position_ms,
            "FFV1 played on rather than hanging: {} -> {}",
            result.first_position_ms,
            result.last_position_ms
        );
        let report = videotoolbox::classify(hwdec, &result.hwdec_current);
        assert!(
            !report.frames_on_gpu,
            "the fallback is truthful about where the frames are"
        );
    }
}

#[test]
fn the_bgra_channel_order_is_identical_on_both_paths() {
    let test_name = "the_bgra_channel_order_is_identical_on_both_paths";
    let _guard = serial();
    if !libmpv_available(test_name) {
        return;
    }
    if !ffmpeg_available(test_name) {
        return;
    }
    let clips = Clips::new("colour");
    let clip = clips.quadrants();
    let library = LoadedLibmpv::load().expect("libmpv");

    let requested = videotoolbox::request_for_software_render(true);
    let mut measured: Vec<(&str, (u8, u8, u8), (u8, u8, u8))> = Vec::new();
    for hwdec in [videotoolbox::SOFTWARE, requested] {
        let (pixels, stride) = Probe::new(&library, &clip, hwdec).one_frame();
        // The clip is 640x360 with red on the left half and blue on the right;
        // the render target is the same size and `keepaspect=no`, so the
        // quadrants land where the clip put them.
        let left = average_rgb(&pixels, stride, 120, 170);
        let right = average_rgb(&pixels, stride, 500, 170);
        println!("COLOUR probe: hwdec={hwdec} left={left:?} right={right:?}");
        measured.push((hwdec, left, right));
    }

    for (hwdec, left, right) in &measured {
        let (r, g, b) = *left;
        assert!(
            r > 150 && b < 100 && g < 130,
            "{hwdec}: the left quadrant is red, not blue (r={r} g={g} b={b})"
        );
        let (r, g, b) = *right;
        assert!(
            b > 150 && r < 100 && g < 130,
            "{hwdec}: the right quadrant is blue, not red (r={r} g={g} b={b})"
        );
    }

    // Both renders were checked above. On a VM without VideoToolbox the two
    // requests engage the same software decoder, and the same assertions still
    // prove the channel order; on this Mac the second one is real copy-back.
    let distinct = measured[0].1 != measured[1].1 || measured[0].2 != measured[1].2;
    if distinct {
        eprintln!("INFO: the two paths produced slightly different pixels (different decoders)");
    }
}

#[test]
fn a_hundred_open_close_cycles_return_rss_near_the_baseline() {
    let test_name = "a_hundred_open_close_cycles_return_rss_near_the_baseline";
    let _guard = serial();
    if !libmpv_available(test_name) {
        return;
    }
    if !ffmpeg_available(test_name) {
        return;
    }
    let clips = Clips::new("churn");
    let clip = clips.h264();
    let library = LoadedLibmpv::load().expect("libmpv");
    let hwdec = videotoolbox::request_for_software_render(true);

    // Three warm-up cycles so the first open's allocator growth is not charged
    // to the loop.
    for _ in 0..3 {
        let result = Probe::new(&library, &clip, hwdec).run(0.2);
        assert!(result.frames > 0, "a warm-up cycle rendered");
    }
    let baseline = rss_mb();
    let mut checkpoints = Vec::new();
    for cycle in 1..=100 {
        // A fresh handle needs a moment to open the decoder before its first
        // frame exists: 150 ms is one frame at 30 fps plus that warm-up.
        let result = Probe::new(&library, &clip, hwdec).run(0.15);
        assert!(result.frames > 0, "cycle {cycle} rendered a frame");
        if cycle % 25 == 0 {
            let value = rss_mb();
            checkpoints.push((cycle, value));
            println!("CHURN checkpoint cycle={cycle} rss_mb={value:.1}");
        }
    }
    let final_rss = rss_mb();
    let delta = final_rss - baseline;
    println!(
        "CHURN RSS baseline_mb={baseline:.1} final_mb={final_rss:.1} delta_mb={delta:.1} cycles=100"
    );
    println!("CHURN checkpoints={checkpoints:?}");
    assert!(
        delta < 300.0,
        "100 open/close cycles grew RSS by {delta:.1} MB (baseline {baseline:.1}, final {final_rss:.1})"
    );
}

#[test]
fn the_offscreen_cpu_rss_table_is_measured() {
    let test_name = "the_offscreen_cpu_rss_table_is_measured";
    let _guard = serial();
    if !libmpv_available(test_name) {
        return;
    }
    if !ffmpeg_available(test_name) {
        return;
    }
    let clips = Clips::new("cpu");
    let h264 = clips.h264_1080p();
    let hevc = clips.hevc_1080p();
    let library = LoadedLibmpv::load().expect("libmpv");

    // 1 and 4 simultaneous silent streams of H.264, and 4 of HEVC Main10 (the
    // format P0.5 measured the largest saving on), software decode versus
    // copy-back, 2.5 s each after the probe's own warm-up.
    let mut matrix: Vec<(&PathBuf, &str, usize)> = vec![(&h264, "h264", 1), (&h264, "h264", 4)];
    if cfg!(debug_assertions) {
        // A debug build's own decode path cannot keep four 10-bit HEVC streams
        // near real time, so that row would measure the debug build rather
        // than the decoder: the release run measures it.
        eprintln!("INFO: the HEVC row is measured in release builds (this is a debug build)");
    } else {
        matrix.push((&hevc, "hevc", 4));
    }
    for (clip, codec, streams) in matrix {
        for hwdec in [
            videotoolbox::SOFTWARE,
            videotoolbox::request_for_software_render(true),
        ] {
            let results: Vec<ProbeResult> = std::thread::scope(|scope| {
                let handles: Vec<_> = (0..streams)
                    .map(|_| {
                        let library = &library;
                        scope.spawn(move || Probe::at_table_target(library, clip, hwdec).run(2.5))
                    })
                    .collect();
                handles
                    .into_iter()
                    .map(|handle| handle.join().expect("the probe thread"))
                    .collect()
            });

            let frames: u64 = results.iter().map(|result| result.frames).sum();
            let cpu: f64 = results.iter().map(|result| result.cpu_seconds).sum();
            let wall = results
                .iter()
                .map(|result| result.wall_seconds)
                .fold(0.0_f64, f64::max);
            let rates: Vec<f64> = results.iter().map(ProbeResult::playback_rate).collect();
            let rate = rates.iter().sum::<f64>() / rates.len() as f64;
            let rss = rss_mb();
            println!(
                "CPU TABLE streams={streams} hwdec={hwdec} frames={frames} cpu_pct_of_one_core={:.1} \
                 wall_s={wall:.2} mean_rate={rate:.3} rss_mb={rss:.1} codec={codec}",
                cpu / wall * 100.0
            );
            for result in &results {
                assert!(
                    result.frames > 0,
                    "every stream rendered a frame (hwdec {hwdec})"
                );
            }
            assert!(
                rate > 0.6,
                "the streams played near real time at {streams}× (hwdec {hwdec}): {rate:.3}"
            );
        }
    }
}
