//! Measure libmpv's decode modes with the **software** renderer (P0.5, issue
//! #6): the `hwdec=no` baseline the app ships versus `hwdec=videotoolbox`
//! and `hwdec=videotoolbox-copy`.
//!
//! This is the measurement behind `docs/decisions/0006-macos-video-pipeline.md`
//! (Path A / Path A2) and the numbers the P2.8 hardware path (#23) starts from.
//! It plays real clips with the **same options the app's render worker uses**
//! (`player_core::render::playback_options`, `hwdec` swapped), renders into the
//! software buffer, and reports:
//!
//! - `hwdec-current` per stream: the only honest answer to which decoder ran;
//! - frames rendered per second and mpv's playback rate (1.000 = real time);
//! - process CPU as a percentage of one core (`getrusage(RUSAGE_SELF)`);
//! - peak RSS sampled from `ps` every second.
//!
//! Every stream is silent (`ao=null`): nothing in this probe can make a sound.
//! It needs a libmpv dylib and clips; it is a local measurement tool, never a
//! test (CI has neither, and this is not part of `cargo test`).
//!
//! ```sh
//! # 5 s 1080p H.264 + HEVC (Main10) clips, then measure 4 streams for 8 s
//! # each mode (VideoToolbox encodes keep the encode fast):
//! ffmpeg -hide_banner -loglevel error -y \
//!   -f lavfi -i testsrc2=size=1920x1080:rate=30 -t 5 \
//!   -c:v h264_videotoolbox -b:v 6M -pix_fmt yuv420p /tmp/np-vt/h264-1080p.mp4
//! ffmpeg -hide_banner -loglevel error -y \
//!   -f lavfi -i testsrc2=size=1920x1080:rate=30 -t 5 \
//!   -c:v hevc_videotoolbox -b:v 6M -pix_fmt p010le -tag:v hvc1 /tmp/np-vt/hevc10-1080p.mp4
//!
//! cargo run --release --manifest-path ext/player-core/Cargo.toml --example vt_probe -- \
//!   --clips /tmp/np-vt/h264-1080p.mp4,/tmp/np-vt/hevc10-1080p.mp4
//! ```

#[cfg(target_os = "macos")]
fn main() {
    macos::run();
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("vt_probe measures the macOS VideoToolbox path; nothing to do here.");
}

#[cfg(target_os = "macos")]
mod macos {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    use std::ffi::c_int;

    use player_core::ffi::{self, LoadedLibmpv, MpvHandle, RenderParams, abi};
    use player_core::platform::macos::videotoolbox::{self, DecodePath};
    use player_core::render::source::playback_options;

    /// The software render target: 1080p, so the scaler does no work and only
    /// decode + format conversion is measured (4K clips land here too; the
    /// comparison is about the decoder, at a constant render cost).
    const TARGET_WIDTH: c_int = 1920;
    const TARGET_HEIGHT: c_int = 1080;
    const STRIDE: usize = TARGET_WIDTH as usize * 4;

    /// How long each configuration is measured (after a warm-up).
    const WARMUP: Duration = Duration::from_secs(2);

    /// The modes the app must choose between on the software render path.
    const MODES: [&str; 3] = ["no", "videotoolbox", "videotoolbox-copy"];

    struct Options {
        clips: Vec<String>,
        streams: usize,
        seconds: f64,
    }

    pub(super) fn run() {
        let options = match parse_args() {
            Ok(options) => options,
            Err(message) => {
                eprintln!("vt_probe: {message}\n\n{}", USAGE);
                std::process::exit(2);
            }
        };
        let library = match LoadedLibmpv::load() {
            Ok(library) => library,
            Err(error) => {
                eprintln!("vt_probe: libmpv is not available: {error}");
                std::process::exit(1);
            }
        };
        println!(
            "vt_probe: libmpv {} (client API {}) at {}\n\
             machine: {} · streams: {} · {:.0}s per configuration · target {}×{}\n",
            library.runtime_version().unwrap_or_default(),
            library.client_api_string(),
            library.path(),
            machine(),
            options.streams,
            options.seconds,
            TARGET_WIDTH,
            TARGET_HEIGHT
        );
        println!(
            "{:<18} {:<10} {:>7} {:>7} {:>9} {:>8} {:>9}  hwdec-current",
            "clip", "mode", "fps", "rate", "cpu %", "rss MB", "frames"
        );
        for clip in &options.clips {
            for mode in MODES {
                match measure(&library, clip, mode, &options) {
                    Ok(run) => println!("{}", run.line(clip, mode)),
                    Err(error) => println!("{:<18} {:<10}     —  {error}", short_name(clip), mode),
                }
            }
        }
        println!(
            "\nThe software renderer cannot keep frames on the GPU: a `videotoolbox`\n\
             request becomes {}. Path B's zero-copy question is about the render\n\
             context, not the decoder (see the ADR).",
            videotoolbox::VIDEOTOOLBOX_COPY
        );
    }

    const USAGE: &str = "\
usage: vt_probe [--clips a.mp4,b.mkv] [--streams N] [--seconds S]

  --clips    comma-separated clip paths (default: /tmp/np-vt/h264-1080p.mp4,
             /tmp/np-vt/hevc10-1080p.mp4)
  --streams  simultaneous handles per configuration (default: 4)
  --seconds  measured wall time per configuration (default: 8)";

    fn parse_args() -> Result<Options, String> {
        let mut options = Options {
            clips: vec![
                "/tmp/np-vt/h264-1080p.mp4".to_owned(),
                "/tmp/np-vt/hevc10-1080p.mp4".to_owned(),
            ],
            streams: 4,
            seconds: 8.0,
        };
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--clips" => {
                    let value = args.next().ok_or("--clips needs a value")?;
                    options.clips = value.split(',').map(str::to_owned).collect();
                }
                "--streams" => {
                    let value = args.next().ok_or("--streams needs a value")?;
                    options.streams = value.parse().map_err(|_| "--streams is a number")?;
                }
                "--seconds" => {
                    let value = args.next().ok_or("--seconds needs a value")?;
                    options.seconds = value.parse().map_err(|_| "--seconds is a number")?;
                }
                other => return Err(format!("unknown option `{other}`")),
            }
        }
        if options.streams == 0 {
            return Err("--streams must be at least 1".to_owned());
        }
        for clip in &options.clips {
            if !std::path::Path::new(clip).exists() {
                return Err(format!("clip `{clip}` does not exist"));
            }
        }
        Ok(options)
    }

    fn machine() -> String {
        let os = std::process::Command::new("sw_vers")
            .arg("-productVersion")
            .output()
            .ok()
            .and_then(|out| String::from_utf8(out.stdout).ok())
            .map(|version| format!("macOS {}", version.trim()))
            .unwrap_or_else(|| "macOS".to_owned());
        let model = std::process::Command::new("sysctl")
            .args(["-n", "machdep.cpu.brand_string"])
            .output()
            .ok()
            .and_then(|out| String::from_utf8(out.stdout).ok())
            .map(|model| model.trim().to_owned())
            .unwrap_or_else(|| "unknown CPU".to_owned());
        format!("{model} · {os}")
    }

    /// One measured configuration.
    struct Run {
        /// Frames all streams rendered in the measured window.
        frames: u64,
        /// Wall time of the measured window.
        wall: Duration,
        /// Process user+system CPU time over the window.
        cpu: Duration,
        /// Peak RSS of the process at the end of the window.
        rss_kb: u64,
        /// mpv's `time-pos` advance over the window, per stream (first one).
        time_pos: f64,
        /// `hwdec-current` of every stream, as classified.
        decoders: Vec<DecodePath>,
    }

    impl Run {
        fn line(&self, clip: &str, mode: &str) -> String {
            let fps = self.frames as f64 / self.wall.as_secs_f64();
            let rate = self.time_pos / self.wall.as_secs_f64();
            let cpu = self.cpu.as_secs_f64() / self.wall.as_secs_f64() * 100.0;
            let decoders: Vec<&str> = self
                .decoders
                .iter()
                .map(|path| match path {
                    DecodePath::Software => "no",
                    DecodePath::HardwareOnGpu => "videotoolbox",
                    DecodePath::HardwareCopyBack => "videotoolbox-copy",
                    DecodePath::Other(name) => name.as_str(),
                })
                .collect();
            format!(
                "{:<18} {:<10} {:>7.2} {:>7.3} {:>8.1}% {:>8} {:>9}  {}",
                short_name(clip),
                mode,
                fps,
                rate,
                cpu,
                self.rss_kb / 1024,
                self.frames,
                decoders.join(",")
            )
        }
    }

    fn short_name(clip: &str) -> String {
        clip.rsplit('/').next().unwrap_or(clip).to_owned()
    }

    /// Plays `clip` on `streams` handles with `hwdec=mode`, renders 2 s to warm
    /// up, then measures `seconds` of real playback.
    fn measure(
        library: &LoadedLibmpv,
        clip: &str,
        mode: &str,
        options: &Options,
    ) -> Result<Run, String> {
        let stopping = Arc::new(AtomicBool::new(false));
        let frames = Arc::new(AtomicU64::new(0));
        let handles: Vec<Arc<MpvHandle>> = (0..options.streams)
            .map(|_| open(library, mode).map(Arc::new))
            .collect::<Result<_, _>>()?;

        // One render worker per handle, the order libmpv requires: the render
        // context is created, used and freed on its own thread. It creates the
        // context *before* loading the file: with `vo=libmpv` mpv can only
        // configure video once a render context is there, and a file opened
        // first ends with a video-output error.
        let mut workers = Vec::with_capacity(handles.len());
        let mut ready = Vec::with_capacity(handles.len());
        for handle in &handles {
            let handle = Arc::clone(handle);
            let stopping = Arc::clone(&stopping);
            let frames = Arc::clone(&frames);
            let clip = clip.to_owned();
            let (ready_tx, ready_rx) = std::sync::mpsc::channel();
            let worker = std::thread::Builder::new()
                .name("vt-probe-render".to_owned())
                .spawn(move || render_worker(&handle, &clip, &stopping, &frames, ready_tx))
                .map_err(|error| error.to_string())?;
            workers.push(worker);
            ready.push(ready_rx);
        }
        let mut failure = None;
        for receiver in ready {
            match receiver.recv_timeout(Duration::from_secs(20)) {
                Ok(Ok(())) => {}
                Ok(Err(error)) => failure = Some(error),
                Err(error) => failure = Some(format!("a stream did not start: {error}")),
            }
        }
        if let Some(error) = failure {
            stopping.store(true, Ordering::SeqCst);
            for handle in &handles {
                handle.wakeup();
            }
            for worker in workers {
                let _ = worker.join();
            }
            return Err(error);
        }
        std::thread::sleep(WARMUP);

        // The measured window starts after the warm-up: the frame counter is
        // reset, or the warm-up's frames would inflate the rate.
        frames.store(0, Ordering::SeqCst);
        let usage_before = process_usage();
        let started = Instant::now();
        // Playback rate from `time-pos` deltas: the clips loop, so a wrap
        // (a negative delta) is skipped instead of counted as a rewind.
        let mut advanced = 0.0f64;
        let mut previous = handles[0].get_property_f64("time-pos").unwrap_or_default();
        while started.elapsed() < Duration::from_secs_f64(options.seconds) {
            std::thread::sleep(Duration::from_millis(100));
            let now = handles[0].get_property_f64("time-pos").unwrap_or(previous);
            let delta = now - previous;
            if delta > 0.0 {
                advanced += delta;
            }
            previous = now;
        }
        let wall = started.elapsed();
        let cpu = process_usage().saturating_sub(usage_before);
        let rss_kb = resident_kb();
        let rendered = frames.swap(0, Ordering::SeqCst);

        // Which decoder really ran: read while the file is still playing.
        let decoders = handles
            .iter()
            .map(|handle| {
                let current = handle
                    .get_property_string("hwdec-current")
                    .unwrap_or_default();
                videotoolbox::classify(mode, &current).path
            })
            .collect();
        stopping.store(true, Ordering::SeqCst);
        for handle in &handles {
            handle.wakeup();
        }
        for worker in workers {
            let _ = worker.join();
        }
        for handle in handles {
            match Arc::try_unwrap(handle) {
                Ok(handle) => handle.terminate_destroy(),
                Err(_) => eprintln!("vt_probe: a handle is still referenced"),
            }
        }
        Ok(Run {
            frames: rendered,
            wall,
            cpu,
            rss_kb,
            time_pos: advanced,
            decoders,
        })
    }

    /// A silent, looping playback handle with the app's own software-render
    /// options, `hwdec` swapped for `mode`. The file is loaded later, by the
    /// render worker, once its render context exists.
    fn open(library: &LoadedLibmpv, mode: &str) -> Result<MpvHandle, String> {
        let mut handle = MpvHandle::create(library).map_err(|error| error.to_string())?;
        for (name, value) in playback_options(true, true) {
            if name == "hwdec" {
                // Set from `mode` below, so the measurement can never
                // silently fall back to the app's software default.
                continue;
            }
            handle
                .set_option_string(name, value)
                .map_err(|error| format!("mpv option `{name}={value}`: {error}"))?;
        }
        handle
            .set_option_string("hwdec", mode)
            .map_err(|error| format!("mpv option `hwdec={mode}`: {error}"))?;
        handle.initialize().map_err(|error| error.to_string())?;
        Ok(handle)
    }

    /// Loads the clip once the render context exists, then renders every frame
    /// mpv signals into a throwaway software buffer (the app's render worker
    /// without the texture upload: decode and conversion are what this probe
    /// compares).
    fn render_worker(
        handle: &Arc<MpvHandle>,
        clip: &str,
        stopping: &AtomicBool,
        frames: &AtomicU64,
        ready: std::sync::mpsc::Sender<Result<(), String>>,
    ) {
        let mut params = RenderParams::new();
        params.push_api_type(abi::RENDER_API_TYPE_SW);
        let mut context = match ffi::MpvRenderContext::create(handle, &mut params) {
            Ok(context) => context,
            Err(error) => {
                let _ = ready.send(Err(format!("mpv_render_context_create(sw): {error}")));
                return;
            }
        };
        if let Err(error) = handle.command(&["loadfile", clip, "replace"]) {
            let _ = ready.send(Err(format!("loadfile `{clip}`: {error}")));
            return;
        }
        // Wait for the file rather than sleeping blindly: the first frames (and
        // the decoder's choice) only exist once mpv loaded it.
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if Instant::now() >= deadline {
                let _ = ready.send(Err(format!("`{clip}` did not load within 10 s")));
                return;
            }
            let event = handle.wait_event(0.05);
            match event.id() {
                abi::event::FILE_LOADED => break,
                abi::event::END_FILE => {
                    let _ = ready.send(Err(format!("mpv ended `{clip}` before it loaded")));
                    return;
                }
                _ => {}
            }
        }
        let _ = ready.send(Ok(()));

        let mut buffer = vec![0u8; STRIDE * TARGET_HEIGHT as usize];
        while !stopping.load(Ordering::SeqCst) {
            let flags = context.update();
            if flags & abi::RENDER_UPDATE_FRAME == 0 {
                // Let the render call block for pacing; here only a stalled
                // stream waits.
                std::thread::sleep(Duration::from_millis(1));
                continue;
            }
            let mut draw = RenderParams::new();
            draw.push_sw_size(TARGET_WIDTH, TARGET_HEIGHT);
            draw.push_sw_format("bgra");
            draw.push_sw_stride(STRIDE);
            // SAFETY: `buffer` is stride * height bytes, 64-byte aligned, and
            // outlives the call; libmpv finishes writing before it returns.
            unsafe { draw.push_sw_pointer(buffer.as_mut_ptr()) };
            // Block until the frame's target display time: this probe measures
            // *playback* at real time, so mpv's own pacing applies (the app
            // disables it to drive its own display link, SPEC §7.4).
            draw.push_block_for_target_time(true);
            match context.render(&mut draw) {
                Ok(()) => {
                    // Tell mpv the frame reached the screen: without it the
                    // update flag stays set and the same picture is "rendered"
                    // again on every poll, which would measure a spin, not
                    // playback (SPEC §7.4's swap report).
                    context.report_swap();
                    frames.fetch_add(1, Ordering::SeqCst);
                }
                Err(error) => {
                    eprintln!("vt_probe: render: {error}");
                    break;
                }
            }
        }
        // The order libmpv requires: free the context on its render thread
        // before the handle is terminated.
        drop(context);
    }

    /// The process's user+system CPU time so far.
    fn process_usage() -> Duration {
        // SAFETY: `getrusage` fills the caller's struct; RUSAGE_SELF is this
        // process.
        let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
        let status = unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) };
        if status != 0 {
            return Duration::ZERO;
        }
        Duration::from_secs(usage.ru_utime.tv_sec as u64 + usage.ru_stime.tv_sec as u64)
            + Duration::from_micros(usage.ru_utime.tv_usec as u64 + usage.ru_stime.tv_usec as u64)
    }

    /// The process's resident memory in KiB, from `ps`.
    fn resident_kb() -> u64 {
        let pid = std::process::id().to_string();
        std::process::Command::new("ps")
            .args(["-o", "rss=", "-p", &pid])
            .output()
            .ok()
            .and_then(|out| String::from_utf8(out.stdout).ok())
            .and_then(|text| text.trim().parse().ok())
            .unwrap_or(0)
    }
}
