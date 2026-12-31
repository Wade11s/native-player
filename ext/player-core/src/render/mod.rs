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
pub mod surface;

pub use registry::{BenchPlan, EngineInfo, ProcessUsage, SourceRegistry, sources};
pub use renderer::{RENDERER_NAME, VideoGpuRenderer};
pub use source::{SourceMetrics, SourceStatus, VideoSource};
pub use surface::{RenderPipeline, RenderSurface};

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

    /// Close one source: checks the unified `PlayerEngine` first, then the
    /// legacy `SourceRegistry`.
    pub fn close_source(id: String) -> bool {
        if crate::engine::engine_handle().close_session(&id).is_ok() {
            return true;
        }
        sources().close(&id)
    }

    /// Close every source across both `PlayerEngine` and the legacy registry.
    pub fn close_all() {
        crate::engine::engine_handle().close_all();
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
        // Local playback only: refuse streaming URLs and invalid options before
        // checking the filesystem or loading libmpv.
        if path.contains("://") {
            return Err("streaming URLs are not supported (local files only)".to_owned());
        }
        let mut options =
            source_control::PlaybackOpenOptions::from_json(options_json.as_deref())?;
        if !std::path::Path::new(&path).is_file() {
            return Err(format!("no such file: {path}"));
        }
        options
            .volume_max_percent
            .get_or_insert(source_control::MAX_VOLUME_PERCENT);

        let mut pairs: Vec<(String, String)> = Vec::new();
        if options.is_silent() {
            pairs.push(("ao".to_owned(), "null".to_owned()));
            pairs.push(("mute".to_owned(), "yes".to_owned()));
        }
        if let Some(hwdec) = &options.hwdec {
            pairs.push(("hwdec".to_owned(), hwdec.clone()));
        }
        if let Some(frames) = &options.hwdec_extra_frames {
            pairs.push(("hwdec-extra-frames".to_owned(), frames.clone()));
        }
        if let Some(loop_file) = &options.loop_file {
            pairs.push(("loop-file".to_owned(), loop_file.clone()));
        }
        if let Some(muted) = options.muted {
            pairs.push(("mute".to_owned(), if muted { "yes" } else { "no" }.to_owned()));
        }
        if let Some(volume) = options.volume_percent {
            let clamped = volume.clamp(0.0, source_control::MAX_VOLUME_PERCENT as f64);
            pairs.push(("volume".to_owned(), format!("{clamped:.2}")));
        }
        if let Some(max) = options.volume_max_percent {
            let clamped = max.clamp(
                source_control::MIN_VOLUME_MAX_PERCENT,
                source_control::MAX_VOLUME_PERCENT,
            );
            pairs.push(("volume-max".to_owned(), clamped.to_string()));
        }

        let source = crate::engine::MediaSource::with_options(path, pairs)
            .map_err(|error| error.to_string())?;
        let engine = crate::engine::engine_handle();
        let id = engine
            .open_session(source, true)
            .map_err(|error| error.to_string())?;
        if let Ok(session) = engine.session(&id) {
            if let Some(max) = options.volume_max_percent {
                let clamped = max.clamp(
                    source_control::MIN_VOLUME_MAX_PERCENT,
                    source_control::MAX_VOLUME_PERCENT,
                ) as u16;
                let _ = session.set_volume_max(clamped);
            }
            if let Some(volume) = options.volume_percent {
                let _ = session.set_volume_percent(volume);
            }
            if let Some(muted) = options.muted {
                let _ = session.set_muted(muted);
            } else if options.is_silent() {
                let _ = session.set_muted(true);
            }
            let end_action = if options.loop_file.as_deref() == Some("inf") {
                crate::engine::VideoEndAction::LoopFile
            } else {
                crate::engine::VideoEndAction::Pause
            };
            let _ = session.set_end_action(end_action);
        }
        Ok(id)
    }

    /// Every open source's playback status (unified `PlayerEngine` sessions
    /// first, then any legacy `SourceRegistry` sources). Reads cached state
    /// only: never a synchronous mpv call on the JS thread.
    pub fn statuses() -> Vec<SourceStatus> {
        let mut out: Vec<SourceStatus> = crate::engine::engine_handle()
            .session_ids()
            .into_iter()
            .filter_map(|id| crate::engine::engine_handle().session(&id).ok())
            .map(|session| {
                let snap = session.snapshot();
                SourceStatus {
                    id: snap.id,
                    path: snap.uri,
                    source_width: snap.video_width,
                    source_height: snap.video_height,
                    time_pos_ms: snap.live_position_ms,
                    duration_ms: snap.duration_ms,
                    paused: snap.playback != crate::engine::PlaybackState::Playing,
                    muted: snap.muted,
                    volume_percent: snap.volume_percent.round() as i64,
                    rate: snap.rate,
                    loaded: matches!(
                        snap.status,
                        crate::engine::SessionStatus::Ready | crate::engine::SessionStatus::Ended
                    ),
                    eof: snap.status == crate::engine::SessionStatus::Ended,
                    frames_rendered: session.frames_rendered(),
                    audio_track: snap.audio_track,
                    subtitle_track: snap.subtitle_track,
                    hwdec_current: session.hwdec_current().unwrap_or_default(),
                    error: snap.error.unwrap_or_default(),
                }
            })
            .collect();
        out.extend(sources().statuses());
        out
    }

    /// Start or resume one source.
    pub fn play(id: String) -> bool {
        if let Some(session) = engine_session(&id) {
            return session.play().is_ok();
        }
        source_of(&id).is_some_and(|source| source.play())
    }

    /// Pause one source.
    pub fn pause(id: String) -> bool {
        if let Some(session) = engine_session(&id) {
            return session.pause().is_ok();
        }
        source_of(&id).is_some_and(|source| source.pause())
    }

    /// Flip one source's pause flag.
    pub fn toggle_pause(id: String) -> bool {
        if let Some(session) = engine_session(&id) {
            return session.toggle_pause().is_ok();
        }
        source_of(&id).is_some_and(|source| source.toggle_pause())
    }

    /// Stop one source, keeping its file loaded.
    pub fn stop_source(id: String) -> bool {
        if let Some(session) = engine_session(&id) {
            return session.stop().is_ok();
        }
        source_of(&id).is_some_and(|source| source.stop())
    }

    /// Seek one source to an absolute position (`exact` for frame accuracy).
    pub fn seek_absolute(id: String, position_ms: i64, exact: bool) -> bool {
        if let Some(session) = engine_session(&id) {
            return session.seek_absolute_ms(position_ms, exact).is_ok();
        }
        source_of(&id).is_some_and(|source| source.seek_absolute(position_ms, exact))
    }

    /// Seek one source by a relative number of milliseconds.
    pub fn seek_relative(id: String, delta_ms: i64, exact: bool) -> bool {
        if let Some(session) = engine_session(&id) {
            return session.seek_relative_ms(delta_ms, exact).is_ok();
        }
        source_of(&id).is_some_and(|source| source.seek_relative(delta_ms, exact))
    }

    /// Set one source's volume in percent (`0`–`200`).
    pub fn set_volume_percent(id: String, percent: i64) -> bool {
        if let Some(session) = engine_session(&id) {
            return session.set_volume_percent(percent as f64).is_ok();
        }
        source_of(&id).is_some_and(|source| source.set_volume_percent(percent))
    }

    /// Mute or unmute one source.
    pub fn set_muted(id: String, muted: bool) -> bool {
        if let Some(session) = engine_session(&id) {
            return session.set_muted(muted).is_ok();
        }
        source_of(&id).is_some_and(|source| source.set_muted(muted))
    }

    /// Flip one source's mute flag.
    pub fn toggle_mute(id: String) -> bool {
        if let Some(session) = engine_session(&id) {
            let muted = session.snapshot().muted;
            return session.set_muted(!muted).is_ok();
        }
        source_of(&id).is_some_and(|source| source.toggle_mute())
    }

    /// Set one source's playback speed (`0.2`–`12.0`).
    pub fn set_rate(id: String, rate: f64) -> bool {
        if let Some(session) = engine_session(&id) {
            return session.set_rate(rate).is_ok();
        }
        source_of(&id).is_some_and(|source| source.set_rate(rate))
    }

    /// Store one source's A-B loop range, in milliseconds (`null` clears it).
    ///
    /// The jump is an exact seek from the source's own background worker —
    /// libmpv's `ab-loop-*` is never set (ADR `0002`).
    pub fn set_loop_range(id: String, start_ms: Option<i64>, end_ms: Option<i64>) -> bool {
        if let (Some(start), Some(end)) = (start_ms, end_ms)
            && (start < 0 || end <= start)
        {
            return false;
        }
        if let Some(session) = engine_session(&id) {
            return session.set_loop_range(start_ms, end_ms).is_ok();
        }
        source_of(&id).is_some_and(|source| source.set_loop_range(start_ms, end_ms))
    }

    /// Clear one source's A-B loop range.
    pub fn clear_loop(id: String) -> bool {
        if let Some(session) = engine_session(&id) {
            return session.clear_loop().is_ok();
        }
        source_of(&id).is_some_and(|source| source.clear_loop())
    }

    /// Select one source's audio or subtitle track (`null` turns it off).
    pub fn select_track(id: String, kind: String, track_id: Option<i64>) -> bool {
        if let Some(session) = engine_session(&id) {
            let track_kind = match kind.as_str() {
                "audio" => crate::engine::TrackKind::Audio,
                "subtitle" => crate::engine::TrackKind::Subtitle,
                _ => return false,
            };
            return session.select_track(track_kind, track_id).is_ok();
        }
        source_of(&id).is_some_and(|source| source.select_track(&kind, track_id))
    }

    /// Write one picture property from `source_control::ALLOWED_PROPERTIES`.
    pub fn set_source_property(id: String, name: String, value: String) -> bool {
        if let Some(session) = engine_session(&id) {
            if !source_control::is_allowed_property(&name) {
                return false;
            }
            if name == "loop-file" {
                let end_action = if value == "inf" {
                    crate::engine::VideoEndAction::LoopFile
                } else {
                    crate::engine::VideoEndAction::Pause
                };
                let _ = session.set_end_action(end_action);
            }
            return session.set_av_property(&name, &value).is_ok();
        }
        source_of(&id).is_some_and(|source| source.set_source_property(&name, &value))
    }

    /// Run the shell's one allowed command (`["sub-add", path]`).
    pub fn run_source_command(id: String, args_json: String) -> bool {
        if let Some(session) = engine_session(&id) {
            let Ok(args) = source_control::parse_sub_add(&args_json) else {
                return false;
            };
            return session.run_av_command(&args).is_ok();
        }
        source_of(&id).is_some_and(|source| source.run_source_command(&args_json))
    }
}

/// One unified `PlayerEngine` session, when `id` belongs to the engine.
fn engine_session(id: &str) -> Option<std::sync::Arc<crate::engine::PlayerSession>> {
    crate::engine::engine_handle().session(id).ok()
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
