//! The playing sources, owned by the module rather than by a view (P0.3).
//!
//! A `gpuView` mount attaches a waker to the source it shows; an unmount
//! detaches it. Playback keeps running across a layout change or a TSX hot
//! reload, which is the P1.1 session ownership rule (SPEC §5.3) in its
//! smallest form: hot reload never creates or destroys an mpv core.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use nsh_core::prelude::*;

use crate::ffi::LoadedLibmpv;

use super::pixels::software_format;
use super::source::{SourceMetrics, SourceStatus, VideoSource};
use super::source_control::PlaybackOpenOptions;
use super::surface::RenderSurface;

/// What this machine's libmpv is: the Checkup row and the benchmark's
/// hardware note read it (`VideoGrid.engine()`).
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct EngineInfo {
    /// Whether a usable libmpv was found and loaded.
    pub available: bool,
    /// The dylib that was loaded.
    pub path: String,
    /// The mpv build string (`"mpv v0.42.0"`).
    pub version: String,
    /// The client API version (`"2.6"`).
    pub client_api: String,
    /// Whether this build has zimg (decides `bgra` vs `bgr0`, SPEC §7.4).
    pub has_zimg: bool,
    /// The software format the bridge will ask libmpv for.
    pub software_format: String,
    /// Why libmpv is unusable, empty when it loaded.
    pub error: String,
}

/// The benchmark's timing, from the environment (`scripts/bench_render.sh`
/// `--duration`): the measured window and the warm-up before it.
#[derive(Debug, Clone, Copy, PartialEq, JsObject)]
pub struct BenchPlan {
    /// The measured window in milliseconds (`NATIVEPLAYER_BENCH_DURATION_MS`,
    /// 15 000 by default).
    pub duration_ms: u64,
    /// The warm-up before measuring (`NATIVEPLAYER_BENCH_WARMUP_MS`, 2 000).
    pub warmup_ms: u64,
    /// Whether the long soak is wanted (`NATIVEPLAYER_SOAK=1`). The soak test
    /// itself cannot read the environment under `--target`, so the app reports
    /// it and the test reads this flag off the screen: a plain `nsh test` never
    /// plays video for three minutes.
    pub soak: bool,
}

impl Default for BenchPlan {
    fn default() -> Self {
        Self {
            duration_ms: 15_000,
            warmup_ms: 2_000,
            soak: false,
        }
    }
}

impl BenchPlan {
    /// The plan the environment asks for, clamped so a `nsh test` entry run
    /// (whose implicit test has a 30 s budget) stays inside its limit.
    pub fn from_env() -> Self {
        let read = |name: &str, default: u64, max: u64| {
            std::env::var(name)
                .ok()
                .and_then(|value| value.trim().parse::<u64>().ok())
                .map_or(default, |value| value.clamp(200, max))
        };
        Self {
            duration_ms: read("NATIVEPLAYER_BENCH_DURATION_MS", 15_000, 25_000),
            warmup_ms: read("NATIVEPLAYER_BENCH_WARMUP_MS", 2_000, 10_000),
            soak: std::env::var("NATIVEPLAYER_SOAK").is_ok_and(|value| value == "1"),
        }
    }
}

/// The process's CPU and wall time, the benchmark's own measurement
/// (`VideoGrid.usage()`): delta two calls for one run's CPU percentage.
#[derive(Debug, Clone, Copy, Default, PartialEq, JsObject)]
pub struct ProcessUsage {
    /// User plus system CPU time of the whole process (every thread), in ms.
    pub cpu_ms: u64,
    /// Wall time since the process started using the engine, in ms.
    pub wall_ms: u64,
}

/// A loaded libmpv plus what was learned about it once.
#[derive(Clone)]
struct Engine {
    library: LoadedLibmpv,
    has_zimg: bool,
    info: EngineInfo,
}

/// Every playing source, in open order.
#[derive(Default)]
pub struct SourceRegistry {
    sources: Mutex<Vec<(String, Arc<VideoSource>)>>,
    surfaces: Mutex<BTreeMap<String, Arc<dyn RenderSurface>>>,
    next_id: AtomicU64,
    engine: Mutex<Option<Engine>>,
}

impl SourceRegistry {
    /// The app's one registry (module scope, so it survives TSX hot reload).
    pub fn global() -> &'static Self {
        static REGISTRY: OnceLock<SourceRegistry> = OnceLock::new();
        REGISTRY.get_or_init(SourceRegistry::default)
    }

    /// What this machine's libmpv is, loading it on the first call (SPEC §7.1:
    /// lazy, never at startup).
    pub fn engine_info(&self) -> EngineInfo {
        match self.engine() {
            Ok(engine) => engine.info.clone(),
            Err(error) => EngineInfo {
                available: false,
                software_format: software_format(false).to_owned(),
                error,
                ..EngineInfo::default()
            },
        }
    }

    /// Open `path` as a new source and return its id.
    ///
    /// `silent` uses `ao=null`: every automated run plays up to 16 sources and
    /// must be inaudible (AGENTS.md §4.2). P1.1 owns audio routing.
    pub fn open(&self, path: &str, silent: bool) -> Result<String, String> {
        let options = PlaybackOpenOptions {
            silent: Some(silent),
            ..PlaybackOpenOptions::default()
        };
        self.open_with_options(path, &options)
    }

    /// Open `path` with the shell's option set (issue #79's playback canvas).
    ///
    /// The local-only rule is checked before libmpv is even loaded, so a
    /// streaming URL is refused identically on a machine without mpv.
    pub fn open_with_options(
        &self,
        path: &str,
        options: &PlaybackOpenOptions,
    ) -> Result<String, String> {
        if path.contains("://") {
            return Err("streaming URLs are not supported (local files only)".to_owned());
        }
        let engine = self.engine()?;
        let id = format!(
            "source-{}",
            self.next_id.fetch_add(1, Ordering::Relaxed) + 1
        );
        let source = VideoSource::open_with(
            &engine.library,
            engine.has_zimg,
            id.clone(),
            path.to_owned(),
            options,
        )?;
        self.sources
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push((id.clone(), Arc::new(source)));
        Ok(id)
    }

    /// Register a `RenderSurface` (from a unified `PlayerEngine` session) for
    /// `VideoGpuRenderer` to draw.
    pub fn register_surface(&self, id: String, surface: Arc<dyn RenderSurface>) {
        self.surfaces
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(id, surface);
    }

    /// Unregister a `RenderSurface` when its owning session closes.
    pub fn unregister_surface(&self, id: &str) {
        self.surfaces
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(id);
    }

    /// Look up any drawable surface by id: unified `PlayerEngine` surfaces
    /// first, then legacy `VideoSource` entries.
    pub fn surface(&self, id: &str) -> Option<Arc<dyn RenderSurface>> {
        if let Some(surface) = self
            .surfaces
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(id)
            .cloned()
        {
            return Some(surface);
        }
        self.get(id).map(|source| source as Arc<dyn RenderSurface>)
    }

    /// Whether the loaded libmpv supports `zimg` (cached once per process).
    pub fn has_zimg(&self) -> bool {
        self.engine().map(|engine| engine.has_zimg).unwrap_or(false)
    }

    /// The source with this id, while it is open.
    pub fn get(&self, id: &str) -> Option<Arc<VideoSource>> {
        self.sources
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .iter()
            .find(|(open_id, _)| open_id == id)
            .map(|(_, source)| Arc::clone(source))
    }

    /// Close and shut down one source; `false` when it was not open.
    pub fn close(&self, id: &str) -> bool {
        let removed = {
            let mut sources = self
                .sources
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let position = sources.iter().position(|(open_id, _)| open_id == id);
            position.map(|position| sources.remove(position).1)
        };
        match removed {
            Some(source) => {
                source.shutdown();
                true
            }
            None => false,
        }
    }

    /// Close every source (the benchmark's reset between runs).
    pub fn close_all(&self) {
        let sources: Vec<Arc<VideoSource>> = {
            let mut sources = self
                .sources
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            sources.drain(..).map(|(_, source)| source).collect()
        };
        for source in sources {
            source.shutdown();
        }
    }

    /// How many sources are open.
    pub fn count(&self) -> usize {
        self.sources
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .len()
    }

    /// Every open source's metrics, in open order.
    pub fn metrics(&self) -> Vec<SourceMetrics> {
        self.sources
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .iter()
            .map(|(_, source)| source.metrics())
            .collect()
    }

    /// Every open source's playback status, in open order. Cached atomics
    /// only, so this is safe to call from the JS thread at any rate.
    pub fn statuses(&self) -> Vec<SourceStatus> {
        self.sources
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .iter()
            .map(|(_, source)| source.status())
            .collect()
    }

    /// The benchmark's timing for this run (see [`BenchPlan`]).
    pub fn bench_plan(&self) -> BenchPlan {
        BenchPlan::from_env()
    }

    /// The process's CPU and wall time so far.
    pub fn usage(&self) -> ProcessUsage {
        static START: OnceLock<Instant> = OnceLock::new();
        let start = START.get_or_init(Instant::now);
        ProcessUsage {
            cpu_ms: process_cpu_ms(),
            wall_ms: u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
        }
    }

    fn engine(&self) -> Result<Engine, String> {
        let mut engine = self
            .engine
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(engine) = engine.as_ref() {
            return Ok(engine.clone());
        }
        let library = LoadedLibmpv::load().map_err(|error| error.to_string())?;
        let has_zimg = probe_zimg(&library);
        let info = EngineInfo {
            available: true,
            path: library.path().to_owned(),
            version: library.runtime_version().unwrap_or_default(),
            client_api: library.client_api_string(),
            has_zimg,
            software_format: software_format(has_zimg).to_owned(),
            error: String::new(),
        };
        let loaded = Engine {
            library,
            has_zimg,
            info,
        };
        *engine = Some(loaded.clone());
        Ok(loaded)
    }
}

impl SourceRegistry {
    /// The local clips the P0.3 benchmark plays (`testdata/clip-*.mp4`,
    /// generated by `scripts/make_test_media.sh` into a gitignored directory —
    /// SPEC §4.5). Sorted, absolute, and empty when they have not been made.
    ///
    /// The benchmark harness's own convenience: paths are resolved from the
    /// working directory or the executable's, so a `nsh test` run started
    /// anywhere in the app finds the app's clips. P1.1 replaces this with the
    /// playlist/media model.
    pub fn test_media(&self) -> Vec<String> {
        use std::path::{Path, PathBuf};
        let mut starts: Vec<PathBuf> = Vec::new();
        if let Ok(directory) = std::env::current_dir() {
            starts.push(directory);
        }
        if let Ok(executable) = std::env::current_exe()
            && let Some(directory) = executable.parent()
        {
            starts.push(directory.to_path_buf());
        }
        for start in starts {
            let mut directory: Option<&Path> = Some(&start);
            for _ in 0..6 {
                let Some(current) = directory else { break };
                let candidate = current.join("testdata");
                if candidate.is_dir()
                    && let Ok(entries) = std::fs::read_dir(&candidate)
                {
                    let mut clips: Vec<String> = entries
                        .filter_map(Result::ok)
                        .map(|entry| entry.path())
                        .filter(|path| {
                            path.extension()
                                .is_some_and(|extension| extension.eq_ignore_ascii_case("mp4"))
                        })
                        .filter_map(|path| path.to_str().map(str::to_owned))
                        .collect();
                    clips.sort();
                    if !clips.is_empty() {
                        return clips;
                    }
                }
                directory = current.parent();
            }
        }
        Vec::new()
    }
}

/// The app's one source registry.
pub fn sources() -> &'static SourceRegistry {
    SourceRegistry::global()
}

/// Whether this libmpv has zimg, upstream `abilities.py`'s probe
/// (`option_info("zimg-scaler")`): `option-info/<name>` is readable as a node
/// and reported as missing by an mpv built without the option.
///
/// A failed probe answers `false`, which selects `"bgr0"`: the format that
/// works on a build without zimg, and the one whose fourth byte the shader
/// ignores anyway (SPEC §8.3).
fn probe_zimg(library: &LoadedLibmpv) -> bool {
    let Ok(handle) = library.create_silent_probe_handle() else {
        return false;
    };
    handle.get_property_node("option-info/zimg-scaler").is_ok()
}

/// `getrusage(RUSAGE_SELF)` user plus system time in milliseconds — the whole
/// process, every thread (each source runs an event and a render thread).
fn process_cpu_ms() -> u64 {
    #[cfg(unix)]
    {
        // SAFETY: `getrusage` initializes the struct it is handed and takes no
        // other pointer; the arguments are the documented constants.
        unsafe {
            let mut usage: libc::rusage = std::mem::zeroed();
            if libc::getrusage(libc::RUSAGE_SELF, &mut usage) != 0 {
                return 0;
            }
            let time_ms = |time: libc::timeval| {
                i64::from(time.tv_sec) * 1000 + i64::from(time.tv_usec) / 1000
            };
            let total = time_ms(usage.ru_utime) + time_ms(usage.ru_stime);
            u64::try_from(total).unwrap_or(0)
        }
    }
    #[cfg(not(unix))]
    {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engine_info_is_consistent_with_or_without_libmpv() {
        // GitHub's runners have no Homebrew mpv, so this asserts the shape and
        // the pairing of the fields, not that a library exists.
        let info = sources().engine_info();
        assert!(
            info.software_format == "bgra" || info.software_format == "bgr0",
            "unexpected software format {:?}",
            info.software_format
        );
        assert_eq!(info.software_format, software_format(info.has_zimg));
        if info.available {
            assert!(info.error.is_empty());
            assert!(!info.path.is_empty());
            assert!(!info.client_api.is_empty());
        } else {
            assert!(!info.error.is_empty());
            assert!(info.path.is_empty());
        }
    }

    #[test]
    fn test_media_lists_only_existing_mp4_files() {
        // Empty on a fresh checkout (clips are generated, never committed), so
        // this asserts consistency, not that the benchmark can run.
        for clip in sources().test_media() {
            assert!(clip.ends_with(".mp4"), "{clip}");
            assert!(
                std::path::Path::new(&clip).is_file(),
                "listed clip does not exist: {clip}"
            );
        }
    }

    #[test]
    fn an_unknown_source_is_not_found() {
        assert!(sources().get("source-does-not-exist").is_none());
        assert!(!sources().close("source-does-not-exist"));
    }

    #[test]
    fn opening_a_missing_file_fails_with_its_path() {
        let error = sources()
            .open("/nonexistent/definitely-not-a-video.mp4", true)
            .expect_err("a missing file must not open");
        assert!(error.contains("no such file"), "{error}");
    }

    #[test]
    fn a_streaming_url_is_refused_before_any_mpv_call() {
        // The local-only rule (SPEC §10.5) is checked before the engine is
        // loaded, so this holds on a machine without libmpv too.
        for url in [
            "https://example.com/live.m3u8",
            "rtmp://example.com/live",
            "ftp://example.com/a.mp4",
        ] {
            let error = sources()
                .open(url, true)
                .expect_err("a streaming URL must not open");
            assert!(
                error.contains("streaming URLs are not supported"),
                "{url}: {error}"
            );
        }
    }

    #[test]
    fn the_benchmark_plan_has_documented_defaults_and_limits() {
        // The environment is process wide; assert the plan is inside the
        // limits the harness can afford, whatever it holds.
        let plan = BenchPlan::from_env();
        assert!((200..=25_000).contains(&plan.duration_ms), "{plan:?}");
        assert!((200..=10_000).contains(&plan.warmup_ms), "{plan:?}");
        let default = BenchPlan::default();
        assert_eq!(
            (default.duration_ms, default.warmup_ms, default.soak),
            (15_000, 2_000, false)
        );
        assert!(default.duration_ms + default.warmup_ms < 30_000);
    }

    #[test]
    fn process_cpu_time_grows() {
        let first = sources().usage();
        // Burn a little CPU so the counter has somewhere to go.
        let mut total = 0u64;
        for value in 0..2_000_000u64 {
            total = total.wrapping_add(value % 7);
        }
        assert!(total < u64::MAX);
        let second = sources().usage();
        assert!(second.cpu_ms >= first.cpu_ms);
        assert!(second.wall_ms >= first.wall_ms);
    }
}
