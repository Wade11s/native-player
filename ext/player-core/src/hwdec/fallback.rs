//! When hardware decoding must give way: the two fallback triggers and the
//! render-context recovery machine.
//!
//! SPEC §8.7 and ADR `0006` name two concrete failures, and ADR `0023` pins
//! how this app detects them:
//!
//! 1. **The decoder did not engage.** `decode_mode = auto` asks for
//!    `videotoolbox-copy`; a codec VideoToolbox cannot take (an exotic pixel
//!    format, FFV1, …) makes mpv report `hwdec-current=no`. Once playback has
//!    really started (a grace window, so the first `hwdec-current` report
//!    before the decoder is probed cannot flip the mode) the monitor latches
//!    and asks for `hwdec=no`; the session keeps playing, and the same
//!    [`crate::platform::macos::videotoolbox::classify`] notice the decoder row
//!    shows becomes the one non-blocking notice of the episode.
//! 2. **4K copy-back cannot keep up.** ADR `0006` measured copy-back as the
//!    first thing to fall over (4×4K HEVC at rate 0.945): a 4K stream whose
//!    measured playback rate stays below 0.95 across a full two-second window
//!    (at least two samples, never counting pauses, loading or a seek gap)
//!    switches to software decoding with its own notice.
//!
//! Both triggers **latch**: once an episode has fallen back nobody retries on
//! every later observation (that would be a flip-flop between two decoders,
//! visible as a stutter), and the latch clears only when the user changes
//! `decode_mode` or the cell is reloaded afresh.
//!
//! The third machine is the ADR `0006` closing item: a failed GL
//! render-context creation (or a lost device) must tear the failed context
//! down and rebuild the **software** one *without closing the file* or losing
//! the position. [`RenderContextRecovery`] is that sequence as a pure state
//! machine over a [`RecoveryPort`], and [`GlContextLifecycle`] is the pure
//! Path B lifecycle the future zero-copy backend must implement (ADR `0023`
//! §5).

use std::collections::VecDeque;
use std::time::Duration;

use crate::platform::macos::videotoolbox::{classify, DecodePath};

use super::policy::{is_uhd, DecodeMode};

/// How long playback must have run before a `hwdec-current` that shows no
/// hardware decoder is trusted: mpv reports the decoder a frame or two after
/// the load, and an early `no` would otherwise flip the mode for nothing.
pub const GRACE_MS: u64 = 1_500;

/// The window the 4K copy-back rate is measured over.
pub const RATE_WINDOW_MS: u64 = 2_000;

/// The fewest position samples a rate window needs to mean anything.
pub const MIN_RATE_SAMPLES: usize = 2;

/// Below this measured playback rate (fraction of real time at the requested
/// speed, averaged over the window) copy-back is taken to be too slow.
pub const MIN_PLAYBACK_RATE: f64 = 0.95;

/// What a fallback asked the session to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FallbackAction {
    /// Send `hwdec=no`, reapply the deinterlace choreography, keep playing.
    SwitchToSoftware,
}

/// Why it asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FallbackTrigger {
    /// `hwdec-current` shows no VideoToolbox decoder after the grace window.
    DecoderNotEngaged,
    /// A 4K copy-back stream stayed under the minimum rate for a full window.
    SustainedLowRate,
}

/// One fallback decision, with the one notice to show for the episode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FallbackDecision {
    /// What to do.
    pub action: FallbackAction,
    /// Why.
    pub trigger: FallbackTrigger,
    /// The user-facing, non-blocking notice (shown once).
    pub notice: String,
}

/// Everything one observation carries: the decoder property, a position
/// sample and the state that makes that sample meaningful.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Observation<'a> {
    /// mpv's `hwdec-current`, `""` before the first frame.
    pub hwdec_current: &'a str,
    /// mpv's `time-pos` in milliseconds.
    pub position_ms: i64,
    /// Monotonic wall clock in milliseconds (the caller's own).
    pub wall_ms: u64,
    /// Whether playback is paused.
    pub paused: bool,
    /// Whether the file is still opening (no position is meaningful yet).
    pub loading: bool,
    /// The requested speed (`1.0` = real time), so a 1.5× speed is not taken
    /// for a 1.5× over-rate stream.
    pub speed: f64,
    /// The decoded picture height in pixels (`0` before the first frame).
    pub height: u32,
}

impl<'a> Observation<'a> {
    /// A playing observation at real time.
    pub fn playing(hwdec_current: &'a str, position_ms: i64, wall_ms: u64) -> Self {
        Self {
            hwdec_current,
            position_ms,
            wall_ms,
            paused: false,
            loading: false,
            speed: 1.0,
            height: 0,
        }
    }
}

/// One rate sample inside the current window.
#[derive(Debug, Clone, Copy, PartialEq)]
struct RateSample {
    rate: f64,
    wall_ms: u64,
}

/// The fallback monitor for one session (or one cell's would-be session).
#[derive(Debug, Clone)]
pub struct HardwareFallbackMonitor {
    mode: DecodeMode,
    fell_back: bool,
    /// Milliseconds of playback observed while not paused and not loading.
    playback_ms: u64,
    /// Whether a position past zero was ever seen: the first frame's proof.
    saw_progress: bool,
    /// The previous position/wall pair, for the next rate sample.
    last: Option<(i64, u64)>,
    /// The current window's samples, oldest first.
    window: VecDeque<RateSample>,
    /// The decoder the last observation reported, for the trigger's message.
    current: String,
    /// The notice already shown in this episode, so it is emitted once.
    shown_notice: Option<String>,
}

impl HardwareFallbackMonitor {
    /// The monitor for `mode` (a fresh episode: no fallback yet).
    pub fn new(mode: DecodeMode) -> Self {
        Self {
            mode,
            fell_back: false,
            playback_ms: 0,
            saw_progress: false,
            last: None,
            window: VecDeque::new(),
            current: String::new(),
            shown_notice: None,
        }
    }

    /// The mode being monitored.
    pub fn mode(&self) -> DecodeMode {
        self.mode
    }

    /// Whether this episode already fell back (the latch).
    pub fn has_fallen_back(&self) -> bool {
        self.fell_back
    }

    /// Milliseconds of playback observed in this episode.
    pub fn playback_ms(&self) -> u64 {
        self.playback_ms
    }

    /// A user changed the mode: a new episode, and hardware is tried again.
    pub fn set_mode(&mut self, mode: DecodeMode) {
        self.mode = mode;
        self.reset_episode();
    }

    /// Forget the window and the grace window but keep the mode: a reload
    /// starts a new episode (the decoder is probed again) yet a latch that a
    /// switch caused survives until the switch is reset explicitly.
    pub fn reset_after_reload(&mut self) {
        self.playback_ms = 0;
        self.saw_progress = false;
        self.last = None;
        self.window.clear();
        self.shown_notice = None;
    }

    /// Clear the latch and everything measured: a new `decode_mode` choice.
    pub fn reset_episode(&mut self) {
        self.fell_back = false;
        self.reset_after_reload();
    }

    /// Observe one tick and answer what the session should do, at most once
    /// per episode.
    pub fn observe(&mut self, observation: Observation<'_>) -> Option<FallbackDecision> {
        if !observation.hwdec_current.is_empty() {
            self.current = observation.hwdec_current.to_owned();
        }
        if self.mode != DecodeMode::Auto || self.fell_back {
            return None;
        }

        // A paused or still-loading player has no rate and no decoder verdict.
        if observation.paused || observation.loading {
            self.last = None;
            self.window.clear();
            return None;
        }

        if observation.position_ms > 0 {
            self.saw_progress = true;
        }

        // The grace window measures time the player was really playing, not
        // wall time since the load: a paused or loading cell never ages out.
        if let Some((_, last_wall)) = self.last
            && observation.wall_ms > last_wall
        {
            self.playback_ms = self
                .playback_ms
                .saturating_add(observation.wall_ms - last_wall);
        }

        let verdict = classify(
            self.mode.software_render_hwdec(),
            observation.hwdec_current,
        );

        // 1. The decoder never engaged.
        if verdict.path == DecodePath::Software
            && !verdict.current.is_empty()
            && self.saw_progress
            && self.playback_ms >= GRACE_MS
        {
            self.fell_back = true;
            let notice = if verdict.notice.is_empty() {
                format!(
                    "VideoToolbox is unavailable for this file: playing with software decoding."
                )
            } else {
                verdict.notice
            };
            return Some(self.decide(FallbackTrigger::DecoderNotEngaged, notice));
        }

        // 2. Sustained under-rate on 4K copy-back.
        if verdict.path == DecodePath::HardwareCopyBack && is_uhd(observation.height) {
            self.push_rate_sample(&observation);
            if self.window_is_slow() {
                self.fell_back = true;
                let notice = "Hardware copy-back decoding is too slow for this 4K stream: \
                     switched to software decoding."
                    .to_owned();
                return Some(self.decide(FallbackTrigger::SustainedLowRate, notice));
            }
        } else {
            // Any other decoder or a smaller picture: the rate is not the
            // trigger, so the window is stale.
            self.window.clear();
        }

        self.last = Some((observation.position_ms, observation.wall_ms));
        None
    }

    /// The notice this episode already showed, if any.
    pub fn shown_notice(&self) -> Option<&str> {
        self.shown_notice.as_deref()
    }

    fn decide(&mut self, trigger: FallbackTrigger, notice: String) -> FallbackDecision {
        self.shown_notice = Some(notice.clone());
        FallbackDecision {
            action: FallbackAction::SwitchToSoftware,
            trigger,
            notice,
        }
    }

    fn push_rate_sample(&mut self, observation: &Observation<'_>) {
        let Some((last_position, last_wall)) = self.last else {
            self.window.clear();
            return;
        };
        let wall_delta = observation.wall_ms.saturating_sub(last_wall);
        let position_delta = observation.position_ms - last_position;

        // A zero-length tick, a seek (the position jumped, forwards or back)
        // or a pause leaves no honest rate: the window restarts.
        if wall_delta == 0 || position_delta < 0 {
            self.window.clear();
            return;
        }

        let speed = if observation.speed.is_finite() && observation.speed > 0.0 {
            observation.speed
        } else {
            1.0
        };
        let expected = wall_delta as f64 * speed;
        if expected <= 0.0 {
            self.window.clear();
            return;
        }

        // A forward jump far past the wall time is a seek, not a rate.
        let rate = position_delta as f64 / expected;
        if rate > 4.0 {
            self.window.clear();
            return;
        }

        self.window.push_back(RateSample {
            rate,
            wall_ms: observation.wall_ms,
        });
        while let Some(oldest) = self.window.front() {
            if observation.wall_ms.saturating_sub(oldest.wall_ms) > RATE_WINDOW_MS {
                self.window.pop_front();
            } else {
                break;
            }
        }
    }

    fn window_is_slow(&self) -> bool {
        let Some(newest) = self.window.back() else {
            return false;
        };
        let Some(oldest) = self.window.front() else {
            return false;
        };
        if newest.wall_ms.saturating_sub(oldest.wall_ms) < RATE_WINDOW_MS {
            return false;
        }
        if self.window.len() < MIN_RATE_SAMPLES {
            return false;
        }
        self.window.iter().all(|sample| sample.rate < MIN_PLAYBACK_RATE)
    }
}

/// One step a recovery asks of its port, recorded so a fake can assert the
/// exact order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryCommand {
    /// Free the failed render context (on its own render thread).
    FreeFailedContext,
    /// Create the software (`MPV_RENDER_API_TYPE_SW`) render context.
    CreateSoftwareContext,
    /// Reload the file on the same handle (never a close).
    Reload,
    /// Wait for the reload's `file-loaded` hook.
    WaitLoaded,
    /// Seek back to the saved position, exactly.
    SeekAbsoluteMs(i64),
    /// Resume or hold.
    Play,
    /// Hold.
    Pause,
    /// The one user-facing notice.
    Notify(String),
}

/// The session/render side a recovery drives. Implemented over
/// [`super::session::PlayerSessionControl`] in production and by a recorder in
/// tests.
pub trait RecoveryPort {
    /// Free the failed render context before anything else touches mpv.
    fn free_failed_context(&mut self) -> Result<(), String>;
    /// Create the software render context.
    fn create_software_context(&mut self) -> Result<(), String>;
    /// Reload the current file (`loadfile` again, no `stop`).
    fn reload(&mut self) -> Result<(), String>;
    /// Wait for the reload to finish reading the file.
    fn wait_loaded(&mut self) -> Result<(), String>;
    /// Seek to the saved position.
    fn seek_absolute_ms(&mut self, position_ms: i64) -> Result<(), String>;
    /// Start playing.
    fn play(&mut self) -> Result<(), String>;
    /// Hold.
    fn pause(&mut self) -> Result<(), String>;
    /// Read the live position, for the tolerance check.
    fn position_ms(&self) -> i64;
    /// Show one non-blocking notice.
    fn notify(&mut self, notice: &str);
}

/// Where the recovery machine is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryState {
    /// A context is live and drawing.
    Active,
    /// The context failed (creation refused, or the device was lost).
    Lost,
    /// Freeing the failed context.
    TearingDown,
    /// Creating the software context.
    RecreatingSw,
    /// Reloading and seeking back to the saved position.
    RestoringPosition,
    /// The software context is live again and restored.
    Recovered,
    /// Even the software context could not be created: the file stays loaded
    /// and the shell shows the error; nothing else is retried.
    Failed,
}

/// What one recovery ended with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryOutcome {
    /// Where the machine ended (`Recovered` or `Failed`).
    pub state: RecoveryState,
    /// The position the session reported after the seek.
    pub restored_position_ms: i64,
    /// The position that was saved before the loss.
    pub saved_position_ms: i64,
    /// Whether the restore landed within [`RecoveryOutcome::TOLERANCE_MS`].
    pub within_tolerance: bool,
    /// The error, when the recovery failed.
    pub error: Option<String>,
    /// The exact commands the port was asked to run, in order.
    pub commands: Vec<RecoveryCommand>,
}

impl RecoveryOutcome {
    /// SPEC §8.7/issue #23's restore tolerance: half a second.
    pub const TOLERANCE_MS: i64 = 500;

    /// Whether the file was never closed and the software context is live.
    pub fn is_recovered(&self) -> bool {
        self.state == RecoveryState::Recovered
    }
}

/// The recovery state machine for one session's render context.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderContextRecovery {
    state: RecoveryState,
}

impl Default for RenderContextRecovery {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderContextRecovery {
    /// An `Active` machine (a context was live).
    pub fn new() -> Self {
        Self {
            state: RecoveryState::Active,
        }
    }

    /// Where it is now.
    pub fn state(&self) -> RecoveryState {
        self.state
    }

    /// Note that the live context failed: the machine leaves `Active` once.
    pub fn note_lost(&mut self) -> bool {
        if self.state != RecoveryState::Active {
            return false;
        }
        self.state = RecoveryState::Lost;
        true
    }

    /// Run the whole recovery: free, recreate software, reload, seek back,
    /// restore the play/pause state, notify once. Never closes the file.
    pub fn recover(
        &mut self,
        port: &mut dyn RecoveryPort,
        saved_position_ms: i64,
        was_playing: bool,
    ) -> RecoveryOutcome {
        let saved_position_ms = saved_position_ms.max(0);
        let mut commands = Vec::new();

        if self.state != RecoveryState::Lost && self.state != RecoveryState::Active {
            return RecoveryOutcome {
                state: self.state,
                restored_position_ms: port.position_ms(),
                saved_position_ms,
                within_tolerance: false,
                error: Some(format!("recovery is already in {:?}", self.state)),
                commands,
            };
        }
        self.state = RecoveryState::TearingDown;

        let result = (|| -> Result<(), String> {
            step(
                &mut commands,
                RecoveryCommand::FreeFailedContext,
                port,
                |port| port.free_failed_context(),
            )?;
            self.state = RecoveryState::RecreatingSw;
            step(
                &mut commands,
                RecoveryCommand::CreateSoftwareContext,
                port,
                |port| port.create_software_context(),
            )?;
            self.state = RecoveryState::RestoringPosition;
            step(&mut commands, RecoveryCommand::Reload, port, |port| {
                port.reload()
            })?;
            step(
                &mut commands,
                RecoveryCommand::WaitLoaded,
                port,
                |port| port.wait_loaded(),
            )?;
            step(
                &mut commands,
                RecoveryCommand::SeekAbsoluteMs(saved_position_ms),
                port,
                |port| port.seek_absolute_ms(saved_position_ms),
            )?;
            if was_playing {
                step(&mut commands, RecoveryCommand::Play, port, |port| port.play())?;
            } else {
                step(&mut commands, RecoveryCommand::Pause, port, |port| {
                    port.pause()
                })?;
            }
            step(
                &mut commands,
                RecoveryCommand::Notify("Switched to software rendering.".to_owned()),
                port,
                |port| {
                    port.notify("Switched to software rendering.");
                    Ok(())
                },
            )?;
            Ok(())
        })();

        match result {
            Ok(()) => {
                self.state = RecoveryState::Recovered;
                let restored_position_ms = port.position_ms();
                RecoveryOutcome {
                    state: RecoveryState::Recovered,
                    restored_position_ms,
                    saved_position_ms,
                    within_tolerance: (restored_position_ms - saved_position_ms).abs()
                        <= RecoveryOutcome::TOLERANCE_MS,
                    error: None,
                    commands,
                }
            }
            Err(error) => {
                self.state = RecoveryState::Failed;
                RecoveryOutcome {
                    state: RecoveryState::Failed,
                    restored_position_ms: port.position_ms(),
                    saved_position_ms,
                    within_tolerance: false,
                    error: Some(error),
                    commands,
                }
            }
        }
    }
}

/// Record one command and run its step: the order is the assertion the fake
/// port checks.
fn step(
    commands: &mut Vec<RecoveryCommand>,
    command: RecoveryCommand,
    port: &mut dyn RecoveryPort,
    apply: impl FnOnce(&mut dyn RecoveryPort) -> Result<(), String>,
) -> Result<(), String> {
    commands.push(command);
    apply(port)
}

/// The Path B (zero-copy) render context's pure lifecycle, as ADR `0023` §5
/// specifies it for the future backend: a failed OpenGL context creation tears
/// the attempt down and rebuilds the software context **without closing the
/// file**.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlContextLifecycle {
    /// Nothing created yet.
    Idle,
    /// Creating the CGL 3.2 Core context and the IOSurface-backed FBO.
    Creating,
    /// Context and FBO created, first frame pending.
    Ready,
    /// Drawing frames.
    Rendering,
    /// Creation or rendering failed.
    Failed,
    /// The failed context's resources were freed.
    TornDown,
    /// The software (`MPV_RENDER_API_TYPE_SW`) context is live again.
    RecreatedSw,
}

impl GlContextLifecycle {
    /// The lifecycle's start.
    pub fn new() -> Self {
        Self::Idle
    }

    /// Move to `next`, or refuse an order that would leak a context. Every
    /// accepted transition is listed in `tests/hwdec_policy.rs`.
    pub fn advance(&mut self, next: Self) -> bool {
        use GlContextLifecycle::*;
        let current = *self;
        let allowed = matches!(
            (current, next),
            (Idle, Creating)
                | (Creating, Ready)
                | (Creating, Failed)
                | (Ready, Rendering)
                | (Ready, Failed)
                | (Rendering, Failed)
                | (Failed, TornDown)
                | (TornDown, RecreatedSw)
                // A later retry may create a GL context again from the
                // software fallback, but only through the full sequence.
                | (RecreatedSw, Creating)
        );
        if allowed {
            *self = next;
        }
        allowed
    }

    /// Whether the software context is live, i.e. nothing was opened in GL.
    pub fn is_on_software(&self) -> bool {
        matches!(
            self,
            Self::Idle | Self::Failed | Self::TornDown | Self::RecreatedSw
        )
    }
}

impl Default for GlContextLifecycle {
    fn default() -> Self {
        Self::new()
    }
}

/// How long a [`RenderContextRecovery`] may wait for a reload before the cell
/// is reported as failed (the shell's Reload All bound; the recovery itself
/// polls through its port).
pub const RECOVERY_WAIT: Duration = Duration::from_millis(400);
