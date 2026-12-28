//! The video `gpuView` bridge (P0.3): libmpv's software renderer feeding
//! wgpu surfaces on macOS.
//!
//! Layering, from the bottom up:
//!
//! - [`pixels`] — stride/format/quad math, pure and unit-tested everywhere.
//! - [`ring`] — the frame hand-off between a source's render worker and the
//!   view's renderer (a lock for handles only, never across mpv or wgpu).
//! - [`source`] — one playing source: mpv handle, software render context,
//!   event thread, render worker (SPEC §7.3–§7.4).
//! - [`renderer`] — the [`nsh_gpu::GpuRenderer`] TSX's `gpuView` mounts.
//! - [`registry`] — the module-owned sources, so a view mount never owns
//!   playback.
//!
//! [`VideoGpuRenderer`] is registered from `lib.rs` as
//! [`RENDERER_NAME`] (`"nativeplayer/video"`) and drawn in TSX with
//! `gpuView("nativeplayer/video", { props: ["sourceId", "cells", "visible"] })`.
//! [`VideoGrid`] is the small control surface the spike screen and the
//! benchmark drive.

use nsh_core::prelude::*;

pub mod pixels;
pub mod registry;
pub mod renderer;
pub mod ring;
pub mod source;
pub mod source_control;

pub use registry::{BenchPlan, EngineInfo, ProcessUsage, SourceRegistry, sources};
pub use renderer::{RENDERER_NAME, VideoGpuRenderer};
pub use source::{SourceMetrics, SourceStatus, VideoSource};

/// The P0.3 control surface for video cells: opening and closing local
/// sources, their metrics, and the process CPU time the benchmark measures.
#[module]
pub struct VideoGrid;

#[module]
impl VideoGrid {
    /// What this machine's libmpv is (loading it on the first call). A machine
    /// without one reports `available: false` and a diagnostic; nothing throws.
    pub fn engine() -> EngineInfo {
        sources().engine_info()
    }

    /// Open the local file at `path` and return the source id a `gpuView` binds
    /// with `sourceId`. `silent` uses `ao=null` (required for automated runs).
    pub fn open_source(path: String, silent: bool) -> Result<String, String> {
        sources().open(&path, silent)
    }

    /// Close one source: both threads join, the render context is freed on the
    /// render thread and the core terminates on a background thread.
    pub fn close_source(id: String) -> bool {
        sources().close(&id)
    }

    /// Close every source.
    pub fn close_all() {
        sources().close_all();
    }

    /// Every open source's metrics (frame counts, `time-pos`, errors), in open
    /// order — the benchmark's proof that frames really rendered.
    pub fn metrics() -> Vec<SourceMetrics> {
        sources().metrics()
    }

    /// The process's CPU and wall time; delta two calls to measure a run.
    pub fn usage() -> ProcessUsage {
        sources().usage()
    }

    /// The benchmark's timing for this run (`NATIVEPLAYER_BENCH_DURATION_MS`,
    /// `NATIVEPLAYER_BENCH_WARMUP_MS`; see `scripts/bench_render.sh`).
    pub fn bench_plan() -> BenchPlan {
        sources().bench_plan()
    }

    /// The local clips the P0.3 benchmark plays (`testdata/clip-*.mp4` from
    /// `scripts/make_test_media.sh`). Empty when they have not been generated.
    pub fn test_media() -> Vec<String> {
        sources().test_media()
    }

    // -- the root shell's playback canvas (issue #79) -------------------

    /// Open a local file with the shell's option set: decode policy, initial
    /// volume and mute, `loop-file`, `volume-max`.
    ///
    /// `options_json` is [`source_control::PlaybackOpenOptions`]'s JSON (`null`
    /// for the defaults). A streaming URL is refused here, before it can reach
    /// libmpv.
    pub fn open_source_with_options(
        path: String,
        options_json: Option<String>,
    ) -> Result<String, String> {
        let mut options =
            source_control::PlaybackOpenOptions::from_json(options_json.as_deref())?;
        // The shell's playback canvas always caps at 200 % unless it says
        // otherwise: upstream's playlist `volume_max` lives in this range.
        options
            .volume_max_percent
            .get_or_insert(source_control::MAX_VOLUME_PERCENT);
        sources().open_with_options(&path, &options)
    }

    /// Every open source's playback status, in open order. Reads cached
    /// atomics only: never a synchronous mpv call on the JS thread.
    pub fn statuses() -> Vec<SourceStatus> {
        sources().statuses()
    }

    /// Start or resume one source.
    pub fn play(id: String) -> bool {
        source_of(&id).is_some_and(|source| source.play())
    }

    /// Pause one source.
    pub fn pause(id: String) -> bool {
        source_of(&id).is_some_and(|source| source.pause())
    }

    /// Flip one source's pause flag.
    pub fn toggle_pause(id: String) -> bool {
        source_of(&id).is_some_and(|source| source.toggle_pause())
    }

    /// Stop one source, keeping its file loaded.
    pub fn stop_source(id: String) -> bool {
        source_of(&id).is_some_and(|source| source.stop())
    }

    /// Seek one source to an absolute position (`exact` for frame accuracy).
    pub fn seek_absolute(id: String, position_ms: i64, exact: bool) -> bool {
        source_of(&id).is_some_and(|source| source.seek_absolute(position_ms, exact))
    }

    /// Seek one source by a relative number of milliseconds.
    pub fn seek_relative(id: String, delta_ms: i64, exact: bool) -> bool {
        source_of(&id).is_some_and(|source| source.seek_relative(delta_ms, exact))
    }

    /// Set one source's volume in percent (`0`–`200`).
    pub fn set_volume_percent(id: String, percent: i64) -> bool {
        source_of(&id).is_some_and(|source| source.set_volume_percent(percent))
    }

    /// Mute or unmute one source.
    pub fn set_muted(id: String, muted: bool) -> bool {
        source_of(&id).is_some_and(|source| source.set_muted(muted))
    }

    /// Flip one source's mute flag.
    pub fn toggle_mute(id: String) -> bool {
        source_of(&id).is_some_and(|source| source.toggle_mute())
    }

    /// Set one source's playback speed (`0.2`–`12.0`).
    pub fn set_rate(id: String, rate: f64) -> bool {
        source_of(&id).is_some_and(|source| source.set_rate(rate))
    }

    /// Store one source's A-B loop range, in milliseconds (`null` clears it).
    ///
    /// The jump is an exact seek from the source's own background worker —
    /// libmpv's `ab-loop-*` is never set (ADR `0002`).
    pub fn set_loop_range(id: String, start_ms: Option<i64>, end_ms: Option<i64>) -> bool {
        source_of(&id).is_some_and(|source| source.set_loop_range(start_ms, end_ms))
    }

    /// Clear one source's A-B loop range.
    pub fn clear_loop(id: String) -> bool {
        source_of(&id).is_some_and(|source| source.clear_loop())
    }

    /// Select one source's audio or subtitle track (`null` turns it off).
    pub fn select_track(id: String, kind: String, track_id: Option<i64>) -> bool {
        source_of(&id).is_some_and(|source| source.select_track(&kind, track_id))
    }

    /// Write one picture property from `source_control::ALLOWED_PROPERTIES`.
    pub fn set_source_property(id: String, name: String, value: String) -> bool {
        source_of(&id).is_some_and(|source| source.set_source_property(&name, &value))
    }

    /// Run the shell's one allowed command (`["sub-add", path]`).
    pub fn run_source_command(id: String, args_json: String) -> bool {
        source_of(&id).is_some_and(|source| source.run_source_command(&args_json))
    }
}

/// One open source, or `None` once it closed: every control method answers
/// `false` rather than throwing, so a cell that closed between a press and its
/// command is a no-op.
fn source_of(id: &str) -> Option<std::sync::Arc<VideoSource>> {
    sources().get(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_renderer_name_is_the_one_tsx_declares() {
        assert_eq!(RENDERER_NAME, "nativeplayer/video");
    }

    #[test]
    fn closing_an_unknown_source_is_false_not_a_panic() {
        assert!(!VideoGrid::close_source("source-unknown".to_owned()));
    }

    #[test]
    fn the_module_reports_the_engine_and_no_sources() {
        // Read-only: the registry is process wide, so tests never open a
        // source that another test would then see.
        let info = VideoGrid::engine();
        assert_eq!(info.available, info.error.is_empty());
        assert!(VideoGrid::usage().wall_ms < u64::MAX);
    }
}
