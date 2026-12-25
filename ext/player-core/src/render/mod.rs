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

pub use registry::{BenchPlan, EngineInfo, ProcessUsage, SourceRegistry, sources};
pub use renderer::{RENDERER_NAME, VideoGpuRenderer};
pub use source::{SourceMetrics, VideoSource};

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
