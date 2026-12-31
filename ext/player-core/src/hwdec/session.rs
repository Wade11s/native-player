//! The production adapters: the coupling's command sink, the coordinator that
//! owns one cell's coupling and fallback monitor, and the `SessionControl` /
//! `RecoveryPort` implementations over a real [`PlayerSession`].
//!
//! Nothing here talks to libmpv directly. Every mpv call goes through
//! [`PlayerSession`]'s typed methods, so it takes the session's one command
//! lock, the `is_closing` check inside it, the generation guard and the
//! publishing rules (SPEC §7.3) — the same seam the audio/subtitle panel
//! (issue #17) and the View & Playback applier (issue #18) use.

use std::time::{Duration, Instant};

use crate::engine::model::{PlaybackState, SessionSnapshot, SessionStatus};
use crate::engine::session::PlayerSession;

use super::coupling::{CommandArg, CommandOp, CouplingState, MpvCommand};
use super::fallback::{
    FallbackDecision, HardwareFallbackMonitor, Observation, RecoveryPort, RECOVERY_WAIT,
};
use super::policy::{DecodeMode, decode_options, handle_options};
use super::reload::{SessionControl, SessionControlSnapshot, SessionPlayback};

/// Where the coupling's commands go. The replay test never needs one (it
/// compares the values); production forwards them to a session.
pub trait CommandSink {
    /// Send one command, mapping its refused result to a message.
    fn send(&self, command: &MpvCommand) -> Result<(), String>;
}

/// The sink over a real session: `set <name> <value>` becomes
/// [`PlayerSession::set_av_property`], `seek 0 relative+exact` and
/// `vf set <chain>` become [`PlayerSession::run_av_command`] with the exact
/// argument strings mpv receives.
pub struct LibmpvCommandSink<'session> {
    session: &'session PlayerSession,
}

impl<'session> LibmpvCommandSink<'session> {
    /// A sink for one session.
    pub fn new(session: &'session PlayerSession) -> Self {
        Self { session }
    }
}

/// A `set <name> <value>` command, the exact shape the coupling itself sends
/// (`coupling.rs`'s `set_option`), so a sink cannot tell the two apart.
fn set_command(name: &str, value: &str) -> MpvCommand {
    MpvCommand::new(
        CommandOp::Async,
        vec![
            CommandArg::from("set"),
            CommandArg::from(name),
            CommandArg::from(value),
        ],
    )
}

fn args_as_strings(command: &MpvCommand) -> Vec<String> {
    command
        .args
        .iter()
        .map(|arg| match arg {
            CommandArg::Text(text) => text.clone(),
            CommandArg::Int(value) => value.to_string(),
        })
        .collect()
}

impl CommandSink for LibmpvCommandSink<'_> {
    fn send(&self, command: &MpvCommand) -> Result<(), String> {
        match command.name() {
            Some("set") => {
                let name = command
                    .args
                    .get(1)
                    .and_then(|arg| arg.as_text())
                    .ok_or_else(|| "set: the option name is not text".to_owned())?;
                let value = command
                    .args
                    .get(2)
                    .and_then(|arg| arg.as_text())
                    .ok_or_else(|| "set: the option value is not text".to_owned())?;
                self.session
                    .set_av_property(name, value)
                    .map_err(|error| error.to_string())
            }
            Some("seek") | Some("vf") => {
                let args = args_as_strings(command);
                self.session
                    .run_av_command(&args)
                    .map_err(|error| error.to_string())
            }
            other => Err(format!(
                "the coupling asked for an unsupported mpv command {other:?}"
            )),
        }
    }
}

/// Where the policy's decode options go: one `set` per option pair. The
/// blanket implementation forwards to [`CommandSink`], so a coordinator's sink
/// is an [`OptionSink`] for free, and [`PlayerSessionControl`] implements it
/// over the real session.
pub trait OptionSink {
    /// Set one mpv option/property on the handle.
    fn set_option(&self, name: &str, value: &str) -> Result<(), String>;
}

impl<T: CommandSink + ?Sized> OptionSink for T {
    fn set_option(&self, name: &str, value: &str) -> Result<(), String> {
        self.send(&set_command(name, value))
    }
}

/// Send `mode`'s decode options ([`super::policy::decode_options`]: `hwdec` and
/// `hwdec-extra-frames=0`) through `sink`, in that order.
///
/// This is the one production seam that puts the extra-frame pool cap on a
/// **live** session's mpv handle: an existing `PlayerSession` gets it without
/// being reopened. The decoder itself still arrives through the coupling in
/// production ([`DecodeCoordinator`]); this list is what a caller applying a
/// mode directly uses.
pub fn apply_decode_options(sink: &dyn OptionSink, mode: DecodeMode) -> Result<(), String> {
    for (name, value) in decode_options(mode) {
        sink.set_option(name, value)?;
    }
    Ok(())
}

/// Apply `mode`'s decode options to a live session's handle through its own
/// typed `set_av_property` (the session's command lock, the `is_closing` check
/// and the generation guard all included).
pub fn apply_decode_mode(session: &PlayerSession, mode: DecodeMode) -> Result<(), String> {
    apply_decode_options(&PlayerSessionControl::new(session), mode)
}

/// One cell's decoder state: the coupling plus its fallback monitor.
///
/// The two share an owner because they share a fact: the monitor may decide
/// the decoder must change, and the coupling is the only thing allowed to
/// change it (so the deinterlace choreography stays upstream-consistent).
pub struct DecodeCoordinator {
    coupling: CouplingState,
    fallback: HardwareFallbackMonitor,
    mode: DecodeMode,
    /// Whether the mode's non-decoder handle options (the extra-frame pool
    /// cap) have been sent since the last mode change.
    handle_options_applied: bool,
}

impl DecodeCoordinator {
    /// A coordinator for a cell opened with `mode` and the decoder mpv reports
    /// (`""` before the first frame).
    pub fn new(mode: DecodeMode, config: super::coupling::CouplingConfig) -> Self {
        let hwdec = mode.software_render_hwdec();
        let coupling = CouplingState::new(
            config,
            crate::playlist::enums::VideoDeinterlace::Off,
            crate::playlist::enums::VideoDeinterlaceMode::Auto,
            false,
            hwdec,
            None,
        );
        Self {
            coupling,
            fallback: HardwareFallbackMonitor::new(mode),
            mode,
            handle_options_applied: false,
        }
    }

    /// The coupling state machine.
    pub fn coupling(&self) -> &CouplingState {
        &self.coupling
    }

    /// The coupling, for the parameters panel's deinterlace choices.
    pub fn coupling_mut(&mut self) -> &mut CouplingState {
        &mut self.coupling
    }

    /// The fallback monitor.
    pub fn fallback(&self) -> &HardwareFallbackMonitor {
        &self.fallback
    }

    /// The mode this coordinator was opened with (or last switched to).
    pub fn mode(&self) -> DecodeMode {
        self.mode
    }

    /// Send every pending coupling command to `sink`, then the mode's
    /// non-decoder handle options (the pool cap) once.
    pub fn flush(&mut self, sink: &dyn CommandSink) -> Result<(), String> {
        for command in self.coupling.take_commands() {
            sink.send(&command)?;
        }
        self.ensure_handle_options(sink)
    }

    /// Send the mode's [`super::policy::handle_options`] (the extra-frame pool
    /// cap) to `sink`, once per mode change. `hwdec` is deliberately **not**
    /// here: the coupling is the only thing allowed to change the decoder, so
    /// a coordinator's command stream cannot contradict it.
    pub fn ensure_handle_options(&mut self, sink: &dyn CommandSink) -> Result<(), String> {
        if self.handle_options_applied {
            return Ok(());
        }
        for (name, value) in handle_options(self.mode) {
            sink.send(&set_command(name, value))?;
        }
        self.handle_options_applied = true;
        Ok(())
    }

    /// The user changed the decode mode: both halves follow, and the coupling
    /// re-runs its pass for the new decoder.
    pub fn set_mode(&mut self, mode: DecodeMode) {
        self.mode = mode;
        // The pool cap does not depend on the mode, but a new mode is the
        // natural point to put the handle's options back on the wire (a
        // reopened handle needs them again).
        self.handle_options_applied = false;
        self.fallback.set_mode(mode);
        self.coupling
            .set_base_hwdec(mode.software_render_hwdec());
        self.coupling.apply();
    }

    /// mpv reported `hwdec-current`: feed both halves. A decision means the
    /// monitor wants the decoder switched, which this method then does through
    /// the coupling (one pass, flushed by the caller).
    pub fn observe(
        &mut self,
        observation: Observation<'_>,
    ) -> Option<FallbackDecision> {
        // mpv's own decoder report goes through the coupling first: the whole
        // choreography depends on where the frames are, and `_on_hwdec` is the
        // one place upstream learns it.
        if !observation.hwdec_current.is_empty()
            && observation.hwdec_current != self.coupling.hwdec_current()
        {
            self.coupling.on_hwdec(Some(observation.hwdec_current));
        }
        let decision = self.fallback.observe(observation);
        if decision.is_some() {
            // The one decoder the monitor ever asks for is `no`, and it goes
            // through the coupling so the filter chain is cleared first.
            self.coupling.set_base_hwdec("no");
            self.coupling.apply();
        }
        decision
    }
}

/// The `SessionControl` half of the adapter: `PlayerSession`'s typed methods,
/// one Reload All step at a time.
pub struct PlayerSessionControl<'session> {
    session: &'session PlayerSession,
}

impl<'session> PlayerSessionControl<'session> {
    /// The adapter for one session.
    pub fn new(session: &'session PlayerSession) -> Self {
        Self { session }
    }

    /// The session snapshot, in the shape `engine` publishes.
    pub fn engine_snapshot(&self) -> SessionSnapshot {
        self.session.snapshot()
    }
}

fn playback_of(playback: PlaybackState) -> SessionPlayback {
    match playback {
        PlaybackState::Playing => SessionPlayback::Playing,
        PlaybackState::Paused => SessionPlayback::Paused,
        PlaybackState::Stopped => SessionPlayback::Stopped,
    }
}

impl SessionControl for PlayerSessionControl<'_> {
    fn snapshot(&self) -> SessionControlSnapshot {
        let snapshot = self.session.snapshot();
        // The shipped app places the picture with the renderer's own geometry
        // (ADR `0014` Decision 1), so mpv's aspect override is its default
        // (`no`) and the planner honestly plans no such step.
        let aspect_override = self
            .session
            .av_property_string("video-aspect-override")
            .ok()
            .flatten()
            .filter(|value| !value.is_empty() && value != "no");
        SessionControlSnapshot {
            id: snapshot.id,
            position_ms: snapshot.live_position_ms,
            duration_ms: snapshot.duration_ms,
            playback: playback_of(snapshot.playback),
            volume_percent: snapshot.volume_percent,
            volume_max_percent: snapshot.volume_max_percent,
            muted: snapshot.muted,
            rate: snapshot.rate,
            loop_start_ms: snapshot.loop_start_ms,
            loop_end_ms: snapshot.loop_end_ms,
            aspect_override,
        }
    }

    fn set_decode_mode(&self, mode: DecodeMode) -> Result<(), String> {
        // The whole policy list, so the reloaded stream also opens with the
        // extra-frame pool capped (`hwdec-extra-frames=0`), not just the
        // decoder. `hwdec` is first, exactly as `policy::decode_options`
        // orders it.
        apply_decode_options(self, mode)
    }

    fn reload(&self) -> Result<(), String> {
        self.session.reload().map_err(|error| error.to_string())
    }

    fn seek_absolute_ms(&self, position_ms: i64, exact: bool) -> Result<(), String> {
        self.session
            .seek_absolute_ms(position_ms, exact)
            .map_err(|error| error.to_string())
    }

    fn play(&self) -> Result<(), String> {
        self.session.play().map_err(|error| error.to_string())
    }

    fn pause(&self) -> Result<(), String> {
        self.session.pause().map_err(|error| error.to_string())
    }

    fn set_volume_percent(&self, percent: f64) -> Result<(), String> {
        self.session
            .set_volume_percent(percent)
            .map_err(|error| error.to_string())
    }

    fn set_volume_max(&self, percent: u16) -> Result<(), String> {
        self.session
            .set_volume_max(percent)
            .map_err(|error| error.to_string())
    }

    fn set_muted(&self, muted: bool) -> Result<(), String> {
        self.session.set_muted(muted).map_err(|error| error.to_string())
    }

    fn set_rate(&self, rate: f64) -> Result<(), String> {
        self.session.set_rate(rate).map_err(|error| error.to_string())
    }

    fn set_loop_range(&self, start_ms: Option<i64>, end_ms: Option<i64>) -> Result<(), String> {
        self.session
            .set_loop_range(start_ms, end_ms)
            .map_err(|error| error.to_string())
    }

    fn set_av_property(&self, name: &str, value: &str) -> Result<(), String> {
        self.session
            .set_av_property(name, value)
            .map_err(|error| error.to_string())
    }

    fn run_av_command(&self, args: &[String]) -> Result<(), String> {
        self.session
            .run_av_command(args)
            .map_err(|error| error.to_string())
    }

    fn av_property_string(&self, name: &str) -> Result<Option<String>, String> {
        self.session
            .av_property_string(name)
            .map_err(|error| error.to_string())
    }
}

impl OptionSink for PlayerSessionControl<'_> {
    fn set_option(&self, name: &str, value: &str) -> Result<(), String> {
        self.session
            .set_av_property(name, value)
            .map_err(|error| error.to_string())
    }
}

/// The `RecoveryPort` half: a failed render context is rebuilt on the same
/// session. The wait is bounded by [`RECOVERY_WAIT`] and polls the session's
/// own status; it never calls libmpv outside the session's lock.
pub struct PlayerSessionRecovery<'session> {
    session: &'session PlayerSession,
}

impl<'session> PlayerSessionRecovery<'session> {
    /// The recovery port for one session.
    pub fn new(session: &'session PlayerSession) -> Self {
        Self { session }
    }
}

impl RecoveryPort for PlayerSessionRecovery<'_> {
    fn free_failed_context(&mut self) -> Result<(), String> {
        self.session
            .free_render_context()
            .map_err(|error| error.to_string())
    }

    fn create_software_context(&mut self) -> Result<(), String> {
        self.session
            .set_av_property("hwdec", "no")
            .map_err(|error| error.to_string())?;
        self.session
            .create_software_render_context()
            .map_err(|error| error.to_string())
    }

    fn reload(&mut self) -> Result<(), String> {
        self.session.reload().map_err(|error| error.to_string())
    }

    fn wait_loaded(&mut self) -> Result<(), String> {
        let deadline = Instant::now() + RECOVERY_WAIT;
        loop {
            let snapshot = self.session.snapshot();
            match snapshot.status {
                SessionStatus::Ready => return Ok(()),
                SessionStatus::Error => {
                    return Err(snapshot
                        .error
                        .clone()
                        .unwrap_or_else(|| "the reload failed".to_owned()));
                }
                _ => {}
            }
            if Instant::now() >= deadline {
                return Err("the reload did not finish reading the file".to_owned());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn seek_absolute_ms(&mut self, position_ms: i64) -> Result<(), String> {
        self.session
            .seek_absolute_ms(position_ms, true)
            .map_err(|error| error.to_string())
    }

    fn play(&mut self) -> Result<(), String> {
        self.session.play().map_err(|error| error.to_string())
    }

    fn pause(&mut self) -> Result<(), String> {
        self.session.pause().map_err(|error| error.to_string())
    }

    fn position_ms(&self) -> i64 {
        self.session.snapshot().live_position_ms
    }

    fn notify(&mut self, _notice: &str) {
        // The shell shows the notice; the recovery command list already names
        // it, and the session has no UI channel of its own.
    }
}

/// The mpv property names this module reads, in one place so a rename cannot
/// silently stop a fallback trigger from working.
pub mod properties {
    /// The decoder libmpv actually uses.
    pub const HWDEC_CURRENT: &str = "hwdec-current";
    /// The decoded picture height (`video-params/h`).
    pub const VIDEO_PARAMS_HEIGHT: &str = "video-params/h";
    /// The picture's position in the file.
    pub const TIME_POS: &str = "time-pos";
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{BackendCall, FakeMpvBackend, MediaSource, MpvBackend};
    use std::sync::Arc;

    #[test]
    fn player_session_recovery_invokes_render_context_and_sets_hwdec_no() {
        let backend = FakeMpvBackend::new();
        let source = MediaSource::local("/tmp/recovery-test.mp4").expect("local source");
        let notifier = Arc::new(|| {});
        let session = PlayerSession::open(
            "rec-1".to_owned(),
            source,
            Arc::clone(&backend) as Arc<dyn MpvBackend>,
            notifier,
            false,
        )
        .expect("open session");

        let mut recovery = PlayerSessionRecovery::new(&session);
        recovery
            .free_failed_context()
            .expect("free_failed_context succeeds");
        recovery
            .create_software_context()
            .expect("create_software_context succeeds");

        let calls = backend.calls();
        assert!(
            calls.contains(&BackendCall::FreeRenderContext),
            "expected FreeRenderContext in {calls:?}"
        );
        assert!(
            calls.contains(&BackendCall::CreateSoftwareRenderContext),
            "expected CreateSoftwareRenderContext in {calls:?}"
        );
        let props = backend.custom_property_calls();
        assert!(
            props.contains(&("hwdec".to_owned(), "no".to_owned())),
            "expected hwdec=no property write in {props:?}"
        );
    }
}
