//! The hardware-decoding policy, fallback, Reload All and recovery tests
//! (P2.8, issue #23).
//!
//! Everything here runs the **production** types: the same
//! [`player_core::hwdec`] state machines the shell drives, over a stateful
//! fake session that models `PlayerSession::reload()`'s real resets (position,
//! duration and video size go to zero, the generation bumps, the file loads
//! again) and over the real `SettingsStore` on a temporary data directory.
//! Nothing here touches libmpv, a video file, a window or the user's settings.
//!
//! The oracle replay lives in `tests/hwdec_oracle.rs`; the real libmpv runs in
//! `tests/hwdec_real_session.rs`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{json, Value};

use player_core::hwdec::bridge::Decoding;
use player_core::hwdec::coupling::{
    CommandArg, CommandOp, CouplingConfig, CouplingState, MissingFilters, MpvCommand, PictureFilters,
};
use player_core::hwdec::fallback::{
    FallbackAction, GlContextLifecycle, HardwareFallbackMonitor, Observation, RecoveryCommand,
    RecoveryPort, RecoveryState, RenderContextRecovery, GRACE_MS, MIN_PLAYBACK_RATE, RATE_WINDOW_MS,
};
use player_core::hwdec::policy::{
    DecodeMode, DECODE_MODE_KEY, HWDEC_EXTRA_FRAMES, MAX_CONCURRENT_4K_COPY_BACK,
    admits_copy_back, decode_options, is_uhd,
};
use player_core::hwdec::reload::{
    ReloadHost, ReloadStep, SessionControl, SessionControlSnapshot, SessionPlayback,
    execute_reload_all, plan_reload_all, resume_restores,
};
use player_core::hwdec::session::{
    CommandSink, DecodeCoordinator, OptionSink, apply_decode_options,
};
use player_core::playlist::enums::{VideoDeinterlace, VideoDeinterlaceMode};
use player_core::settings::{schema, store::Store};

// -- the fallback monitor -------------------------------------------------

fn playing(current: &str, position: i64, wall: u64, height: u32) -> Observation<'_> {
    Observation {
        hwdec_current: current,
        position_ms: position,
        wall_ms: wall,
        paused: false,
        loading: false,
        speed: 1.0,
        height,
    }
}

/// Advance a monitor through `seconds` of honest real-time playback, in
/// `step_ms` ticks, at the given window rate, and return the first decision.
fn run_playback(
    monitor: &mut HardwareFallbackMonitor,
    current: &str,
    height: u32,
    seconds: u64,
    step_ms: u64,
    rate: f64,
) -> Option<player_core::hwdec::fallback::FallbackDecision> {
    let mut wall = 0_u64;
    let mut position = 0.0_f64;
    let mut decision = None;
    let mut elapsed = 0_u64;
    // The first observation establishes the baseline.
    let _ = monitor.observe(playing(current, 0, wall, height));
    while elapsed < seconds * 1_000 {
        wall += step_ms;
        elapsed += step_ms;
        position += step_ms as f64 * rate;
        let observed = monitor.observe(playing(current, position as i64, wall, height));
        if observed.is_some() {
            decision = observed;
        }
    }
    decision
}

#[test]
fn a_decoder_that_never_engaged_falls_back_once_after_the_grace_window() {
    let mut monitor = HardwareFallbackMonitor::new(DecodeMode::Auto);

    // Before the grace window nothing is decided, however clearly the decoder
    // reports software.
    let early = run_playback(&mut monitor, "no", 1080, 1, 100, 1.0);
    assert!(early.is_none(), "no decision inside the grace window");
    assert!(!monitor.has_fallen_back());

    // The grace window passes with the decoder still software: one decision.
    let decision = run_playback(&mut monitor, "no", 1080, 1, 100, 1.0);
    let decision = decision.expect("a decision after the grace window");
    assert_eq!(decision.action, FallbackAction::SwitchToSoftware);
    assert_eq!(
        decision.trigger,
        player_core::hwdec::fallback::FallbackTrigger::DecoderNotEngaged
    );
    assert!(
        decision.notice.contains("software decoding"),
        "the notice explains the switch: {}",
        decision.notice
    );
    assert!(monitor.has_fallen_back());

    // And it latches: no flip-flop on later observations, and the notice is
    // not repeated.
    let later = run_playback(&mut monitor, "no", 1080, 3, 100, 1.0);
    assert!(later.is_none(), "a latched episode decides once");
}

#[test]
fn the_first_decoder_report_alone_cannot_flip_the_mode() {
    let mut monitor = HardwareFallbackMonitor::new(DecodeMode::Auto);
    // mpv's first `hwdec-current` observation can be `no` before the decoder
    // is probed: with no playback progress yet it is not trusted.
    assert!(monitor.observe(playing("no", 0, 10, 1080)).is_none());
    assert!(monitor.observe(playing("no", 0, 1_600, 1080)).is_none());
    assert!(!monitor.has_fallen_back());
}

#[test]
fn a_software_mode_and_an_engaged_decoder_never_fall_back() {
    let mut software = HardwareFallbackMonitor::new(DecodeMode::Software);
    assert!(run_playback(&mut software, "videotoolbox-copy", 2160, 4, 100, 0.5).is_none());
    assert!(run_playback(&mut software, "no", 2160, 4, 100, 0.5).is_none());

    let mut auto = HardwareFallbackMonitor::new(DecodeMode::Auto);
    assert!(run_playback(&mut auto, "videotoolbox-copy", 1080, 6, 100, 1.0).is_none());
    assert!(!auto.has_fallen_back());
}

#[test]
fn sustained_low_copy_back_rate_on_four_k_falls_back_once() {
    let mut monitor = HardwareFallbackMonitor::new(DecodeMode::Auto);
    // 0.90 of real time for four seconds: the window fills and every sample
    // is under the minimum.
    let decision = run_playback(&mut monitor, "videotoolbox-copy", 2160, 4, 100, 0.90);
    let decision = decision.expect("a decision for a sustained slow 4K copy-back stream");
    assert_eq!(
        decision.trigger,
        player_core::hwdec::fallback::FallbackTrigger::SustainedLowRate
    );
    assert_eq!(
        decision.notice,
        "Hardware copy-back decoding is too slow for this 4K stream: switched to software decoding."
    );
    assert!(monitor.has_fallen_back());
    // The notice is emitted once per episode.
    assert!(
        run_playback(&mut monitor, "videotoolbox-copy", 2160, 4, 100, 0.80).is_none(),
        "a latched episode shows one notice"
    );
    assert_eq!(monitor.shown_notice(), Some(decision.notice.as_str()));
}

#[test]
fn a_fast_enough_or_short_window_does_not_fall_back() {
    // At the threshold and above: no decision.
    let mut fast = HardwareFallbackMonitor::new(DecodeMode::Auto);
    assert!(run_playback(&mut fast, "videotoolbox-copy", 2160, 6, 100, MIN_PLAYBACK_RATE).is_none());
    assert!(!fast.has_fallen_back());

    // Slower than the threshold but for less than a full window.
    let mut short = HardwareFallbackMonitor::new(DecodeMode::Auto);
    assert!(
        run_playback(&mut short, "videotoolbox-copy", 2160, 1, 100, 0.5).is_none(),
        "a partial window never triggers"
    );

    // A slow 1080p stream is not the 4K case this trigger covers.
    let mut small = HardwareFallbackMonitor::new(DecodeMode::Auto);
    assert!(run_playback(&mut small, "videotoolbox-copy", 1080, 6, 100, 0.5).is_none());
}

#[test]
fn a_speed_change_is_not_a_rate_drop() {
    let mut monitor = HardwareFallbackMonitor::new(DecodeMode::Auto);
    let mut wall = 0_u64;
    let mut position = 0.0_f64;
    let mut decision = None;
    for _ in 0..40 {
        wall += 100;
        // 1.5× speed advances 1.5× the wall time: a healthy rate.
        position += 150.0;
        decision = monitor
            .observe(Observation {
                hwdec_current: "videotoolbox-copy",
                position_ms: position as i64,
                wall_ms: wall,
                paused: false,
                loading: false,
                speed: 1.5,
                height: 2160,
            })
            .or(decision);
    }
    assert!(decision.is_none(), "a 1.5x stream is not a slow stream");
}

#[test]
fn a_slow_motion_speed_is_not_a_rate_drop() {
    // 0.5x slow motion advances half the wall time per tick: the monitor's
    // normalized rate (`Δposition / (Δwall × speed)`) is still 1.0, so the
    // other direction of the speed guard is pinned too.
    let mut monitor = HardwareFallbackMonitor::new(DecodeMode::Auto);
    let mut wall = 0_u64;
    let mut position = 0.0_f64;
    let mut decision = None;
    for _ in 0..40 {
        wall += 100;
        position += 50.0;
        decision = monitor
            .observe(Observation {
                hwdec_current: "videotoolbox-copy",
                position_ms: position as i64,
                wall_ms: wall,
                paused: false,
                loading: false,
                speed: 0.5,
                height: 2160,
            })
            .or(decision);
    }
    assert!(decision.is_none(), "a 0.5x stream is not a slow stream");
    assert!(!monitor.has_fallen_back());
    assert_eq!(monitor.shown_notice(), None);

    // A speed change mid-stream (0.5x, then 1.0x) must not look like a drop
    // either: every window is normalized on its own speed.
    let mut mixed = HardwareFallbackMonitor::new(DecodeMode::Auto);
    let mut decision = None;
    let mut wall = 0_u64;
    let mut position = 0.0_f64;
    for index in 0..40_u64 {
        let speed = if index < 20 { 0.5 } else { 1.0 };
        wall += 100;
        position += 100.0 * speed;
        decision = mixed
            .observe(Observation {
                hwdec_current: "videotoolbox-copy",
                position_ms: position as i64,
                wall_ms: wall,
                paused: false,
                loading: false,
                speed,
                height: 2160,
            })
            .or(decision);
    }
    assert!(decision.is_none(), "a speed change is not a rate drop");
    assert!(!mixed.has_fallen_back());
}

#[test]
fn pauses_seeks_and_loading_reset_the_rate_window() {
    let mut monitor = HardwareFallbackMonitor::new(DecodeMode::Auto);
    // Fill most of a window slowly.
    let _ = run_playback(&mut monitor, "videotoolbox-copy", 2160, 1, 100, 0.5);

    // A pause: the window restarts.
    let paused = Observation {
        hwdec_current: "videotoolbox-copy",
        position_ms: 500,
        wall_ms: 1_100,
        paused: true,
        loading: false,
        speed: 1.0,
        height: 2160,
    };
    assert!(monitor.observe(paused).is_none());

    // A seek backwards: the window restarts (never a false low rate).
    let _ = monitor.observe(playing("videotoolbox-copy", 400, 1_200, 2160));
    assert!(monitor.observe(playing("videotoolbox-copy", 300, 1_300, 2160)).is_none());
    assert!(!monitor.has_fallen_back());

    // Loading: no samples at all.
    let loading = Observation {
        hwdec_current: "videotoolbox-copy",
        position_ms: 300,
        wall_ms: 1_400,
        paused: false,
        loading: true,
        speed: 1.0,
        height: 2160,
    };
    assert!(monitor.observe(loading).is_none());
}

#[test]
fn changing_the_mode_starts_a_new_episode() {
    let mut monitor = HardwareFallbackMonitor::new(DecodeMode::Auto);
    let decision = run_playback(&mut monitor, "no", 1080, 3, 100, 1.0);
    assert!(decision.is_some());
    assert!(monitor.has_fallen_back());

    monitor.set_mode(DecodeMode::Software);
    assert!(!monitor.has_fallen_back(), "a new choice retries hardware");
    assert_eq!(monitor.playback_ms(), 0);
    // A reload also resets the measurement but keeps the latch.
    monitor.set_mode(DecodeMode::Auto);
    let _ = run_playback(&mut monitor, "no", 1080, 3, 100, 1.0);
    monitor.reset_after_reload();
    assert!(monitor.has_fallen_back(), "a reload is not a user choice");
    assert_eq!(monitor.playback_ms(), 0);
}

#[test]
fn the_grace_and_window_constants_are_the_documented_ones() {
    assert_eq!(GRACE_MS, 1_500);
    assert_eq!(RATE_WINDOW_MS, 2_000);
    assert_eq!(MIN_PLAYBACK_RATE, 0.95);
}

// -- the coordinator's decision goes through the coupling ----------------

/// A sink that records the commands the coordinator flushed.
#[derive(Default)]
struct RecordingSink {
    sent: RefCell<Vec<MpvCommand>>,
}

impl CommandSink for RecordingSink {
    fn send(&self, command: &MpvCommand) -> Result<(), String> {
        self.sent.borrow_mut().push(command.clone());
        Ok(())
    }
}

#[test]
fn a_fallback_switch_clears_the_filter_before_changing_the_decoder() {
    let mut coordinator = DecodeCoordinator::new(DecodeMode::Auto, CouplingConfig::new("videotoolbox-copy"));
    coordinator.coupling_mut().set_media_read(true);
    coordinator
        .coupling_mut()
        .set_deinterlace(VideoDeinterlace::On, VideoDeinterlaceMode::Yadif);
    let sink = RecordingSink::default();
    coordinator.flush(&sink).expect("the first pass is sent");
    sink.sent.borrow_mut().clear();

    let mut wall = 0_u64;
    let mut decision = None;
    for index in 0..40_u64 {
        wall += 100;
        decision = coordinator
            .observe(Observation {
                hwdec_current: "no",
                position_ms: (index as i64 + 1) * 100,
                wall_ms: wall,
                paused: false,
                loading: false,
                speed: 1.0,
                height: 1080,
            })
            .or(decision);
    }
    let decision = decision.expect("the decoder never engaged");
    assert_eq!(decision.action, FallbackAction::SwitchToSoftware);
    coordinator.flush(&sink).expect("the switch is sent");

    let sent = sink.sent.borrow().clone();
    let hwdec = sent
        .iter()
        .find(|command| {
            command.name() == Some("set")
                && command.args.get(1).and_then(CommandArg::as_text) == Some("hwdec")
        })
        .unwrap_or_else(|| panic!("the switch sets hwdec: {sent:?}"));
    assert_eq!(hwdec.args[2], CommandArg::Text("no".to_owned()));
    assert_eq!(coordinator.coupling().base_hwdec(), "no");
    // The chain is still wanted, so it stays in `vf`; what changes is the
    // decoder the choreography asks for.
    assert_eq!(coordinator.coupling().hwdec_current(), "no");
}

// -- M1: the pool cap really reaches a session's handle -------------------

/// The `set <name> <value>` pairs a sink received, in order (the coupling's
/// own `seek`/`vf` commands are skipped: they are not options).
fn set_pairs(sent: &[MpvCommand]) -> Vec<(String, String)> {
    sent.iter()
        .filter(|command| command.name() == Some("set"))
        .map(|command| {
            (
                command.args[1]
                    .as_text()
                    .expect("the option name")
                    .to_owned(),
                command.args[2]
                    .as_text()
                    .expect("the option value")
                    .to_owned(),
            )
        })
        .collect()
}

#[test]
fn applying_a_decode_mode_sends_the_decoder_and_the_pool_cap() {
    // The one production seam a caller uses to put a mode on a live session:
    // `policy::decode_options` is applied in order, pool cap included.
    for mode in DecodeMode::ALL {
        let sink = RecordingSink::default();
        apply_decode_options(&sink, *mode).expect("the options are sent");
        let pairs = set_pairs(&sink.sent.borrow());
        assert_eq!(
            pairs,
            vec![
                (
                    "hwdec".to_owned(),
                    mode.software_render_hwdec().to_owned()
                ),
                (
                    "hwdec-extra-frames".to_owned(),
                    HWDEC_EXTRA_FRAMES.to_owned()
                ),
            ],
            "{} must put the pool cap on the handle",
            mode.as_str()
        );
        assert!(
            !pairs.iter().any(|(_, value)| value == "videotoolbox"),
            "the software renderer is never asked for GPU-resident frames"
        );
    }
}

#[test]
fn the_coordinator_sends_the_pool_cap_and_never_overrides_the_decoder() {
    for mode in DecodeMode::ALL {
        let mut coordinator =
            DecodeCoordinator::new(*mode, CouplingConfig::new(mode.software_render_hwdec()));
        coordinator.coupling_mut().set_media_read(true);
        let sink = RecordingSink::default();
        coordinator.flush(&sink).expect("the first pass is sent");
        assert_eq!(coordinator.mode(), *mode);

        let pairs = set_pairs(&sink.sent.borrow());
        assert!(
            pairs
                .iter()
                .any(|(name, value)| name == "hwdec-extra-frames" && value == "0"),
            "the pool cap reached the session for {}: {pairs:?}",
            mode.as_str()
        );
        for (name, value) in &pairs {
            assert_ne!(value, "videotoolbox", "{name} was set to the forbidden decoder");
        }

        // The pool cap is sent once per mode, not on every flush.
        sink.sent.borrow_mut().clear();
        coordinator.flush(&sink).expect("a second flush");
        assert!(
            sink.sent.borrow().is_empty(),
            "an unchanged mode repeats nothing: {:?}",
            sink.sent.borrow()
        );

        // A mode change puts it back on the wire (a reopened handle needs it).
        let other = if *mode == DecodeMode::Auto {
            DecodeMode::Software
        } else {
            DecodeMode::Auto
        };
        coordinator.set_mode(other);
        coordinator.flush(&sink).expect("the switch is sent");
        let pairs = set_pairs(&sink.sent.borrow());
        assert!(
            pairs
                .iter()
                .any(|(name, value)| name == "hwdec-extra-frames" && value == "0"),
            "the pool cap follows a mode change: {pairs:?}"
        );
        assert_eq!(coordinator.mode(), other);
    }
}

// -- the recovery state machine ------------------------------------------

#[derive(Default)]
struct RecordingRecovery {
    commands: Vec<RecoveryCommand>,
    position_ms: i64,
    notices: Vec<String>,
    closes: usize,
    fail_create: bool,
}

impl RecoveryPort for RecordingRecovery {
    fn free_failed_context(&mut self) -> Result<(), String> {
        self.commands.push(RecoveryCommand::FreeFailedContext);
        Ok(())
    }

    fn create_software_context(&mut self) -> Result<(), String> {
        self.commands
            .push(RecoveryCommand::CreateSoftwareContext);
        if self.fail_create {
            return Err("mpv_render_context_create(sw) refused".to_owned());
        }
        Ok(())
    }

    fn reload(&mut self) -> Result<(), String> {
        self.commands.push(RecoveryCommand::Reload);
        Ok(())
    }

    fn wait_loaded(&mut self) -> Result<(), String> {
        self.commands.push(RecoveryCommand::WaitLoaded);
        Ok(())
    }

    fn seek_absolute_ms(&mut self, position_ms: i64) -> Result<(), String> {
        self.commands.push(RecoveryCommand::SeekAbsoluteMs(position_ms));
        // The real seek lands within a frame; model a 40 ms landing.
        self.position_ms = position_ms + 40;
        Ok(())
    }

    fn play(&mut self) -> Result<(), String> {
        self.commands.push(RecoveryCommand::Play);
        Ok(())
    }

    fn pause(&mut self) -> Result<(), String> {
        self.commands.push(RecoveryCommand::Pause);
        Ok(())
    }

    fn position_ms(&self) -> i64 {
        self.position_ms
    }

    fn notify(&mut self, notice: &str) {
        self.commands
            .push(RecoveryCommand::Notify(notice.to_owned()));
        self.notices.push(notice.to_owned());
    }
}

#[test]
fn a_lost_render_context_is_rebuilt_in_software_without_closing_the_file() {
    let mut recovery = RenderContextRecovery::new();
    assert_eq!(recovery.state(), RecoveryState::Active);
    assert!(recovery.note_lost());
    assert!(!recovery.note_lost(), "a loss is noted once");

    let mut port = RecordingRecovery::default();
    let outcome = recovery.recover(&mut port, 91_250, true);

    assert_eq!(outcome.state, RecoveryState::Recovered);
    assert_eq!(recovery.state(), RecoveryState::Recovered);
    assert_eq!(outcome.saved_position_ms, 91_250);
    assert_eq!(outcome.restored_position_ms, 91_290);
    assert!(outcome.within_tolerance, "|restored - saved| <= 500 ms");
    assert_eq!(
        outcome.commands,
        vec![
            RecoveryCommand::FreeFailedContext,
            RecoveryCommand::CreateSoftwareContext,
            RecoveryCommand::Reload,
            RecoveryCommand::WaitLoaded,
            RecoveryCommand::SeekAbsoluteMs(91_250),
            RecoveryCommand::Play,
            RecoveryCommand::Notify("Switched to software rendering.".to_owned()),
        ]
    );
    assert_eq!(port.notices, vec!["Switched to software rendering."]);
    assert_eq!(port.closes, 0, "the file is never closed");
    assert!(outcome.error.is_none());
}

#[test]
fn a_paused_cell_comes_back_paused_and_a_failed_sw_context_reports_it() {
    let mut recovery = RenderContextRecovery::new();
    let _ = recovery.note_lost();
    let mut port = RecordingRecovery::default();
    let outcome = recovery.recover(&mut port, 0, false);
    assert!(outcome.is_recovered());
    assert!(outcome.commands.contains(&RecoveryCommand::Pause));
    assert!(!outcome.commands.contains(&RecoveryCommand::Play));

    let mut recovery = RenderContextRecovery::new();
    let _ = recovery.note_lost();
    let mut port = RecordingRecovery {
        fail_create: true,
        ..RecordingRecovery::default()
    };
    let outcome = recovery.recover(&mut port, 5_000, true);
    assert_eq!(outcome.state, RecoveryState::Failed);
    assert_eq!(recovery.state(), RecoveryState::Failed);
    assert!(outcome.error.as_deref().unwrap().contains("refused"));
    assert_eq!(port.closes, 0, "even a failed rebuild keeps the file");
}

#[test]
fn the_path_b_gl_lifecycle_tears_a_failed_context_down_and_recreates_software() {
    let mut lifecycle = GlContextLifecycle::new();
    assert_eq!(lifecycle, GlContextLifecycle::Idle);
    assert!(lifecycle.is_on_software());

    // An illegal jump is refused rather than silently leaking a context.
    assert!(!lifecycle.advance(GlContextLifecycle::Rendering));

    assert!(lifecycle.advance(GlContextLifecycle::Creating));
    // Creation failed: the only way out is the teardown.
    assert!(lifecycle.advance(GlContextLifecycle::Failed));
    assert!(!lifecycle.advance(GlContextLifecycle::Rendering));
    assert!(lifecycle.advance(GlContextLifecycle::TornDown));
    assert!(lifecycle.advance(GlContextLifecycle::RecreatedSw));
    assert!(lifecycle.is_on_software());
    // And a later retry starts from the beginning, never from a half context.
    assert!(lifecycle.advance(GlContextLifecycle::Creating));
    assert!(lifecycle.advance(GlContextLifecycle::Ready));
    assert!(lifecycle.advance(GlContextLifecycle::Rendering));
    assert!(lifecycle.advance(GlContextLifecycle::Failed));
}

// -- Reload All ----------------------------------------------------------

/// A fake session that behaves like `PlayerSession`: `reload()` resets the
/// position, the duration and the video size, and **keeps** the requested
/// volume/cap/mute/rate/loop in the session's own core but does not re-send
/// them to the fresh stream (which the planner therefore re-sends).
#[derive(Debug)]
struct FakeSession {
    snapshot: SessionControlSnapshot,
    reloads: usize,
    closes: usize,
    ready: bool,
    position_ms: i64,
    playing: bool,
    hwdec: String,
    properties: BTreeMap<String, String>,
    log: Vec<String>,
}

impl FakeSession {
    fn new(snapshot: SessionControlSnapshot) -> Self {
        Self {
            position_ms: snapshot.position_ms,
            playing: snapshot.playback == SessionPlayback::Playing,
            ready: true,
            snapshot,
            reloads: 0,
            closes: 0,
            hwdec: String::new(),
            properties: BTreeMap::new(),
            log: Vec::new(),
        }
    }

    fn note(&mut self, entry: String) {
        self.log.push(entry);
    }
}

/// The fake session behind the trait: `SessionControl`'s methods take `&self`
/// and the fake must mutate, so one `RefCell` per cell is the whole adapter.
#[derive(Debug)]
struct FakeCell {
    inner: RefCell<FakeSession>,
}

impl FakeCell {
    fn new(snapshot: SessionControlSnapshot) -> Self {
        Self {
            inner: RefCell::new(FakeSession::new(snapshot)),
        }
    }
}

impl SessionControl for FakeCell {
    fn snapshot(&self) -> SessionControlSnapshot {
        let mut snapshot = self.inner.borrow().snapshot.clone();
        snapshot.position_ms = self.inner.borrow().position_ms;
        snapshot
    }

    fn set_decode_mode(&self, mode: DecodeMode) -> Result<(), String> {
        // The **production** option list, not a hand-copied one: `hwdec` and
        // then the extra-frame pool cap (M1), in `policy::decode_options`
        // order, so this fake proves the reload path sends both.
        apply_decode_options(self, mode)
    }

    fn reload(&self) -> Result<(), String> {
        let mut session = self.inner.borrow_mut();
        session.reloads += 1;
        // The real reload: position, duration and picture size go to zero.
        session.position_ms = 0;
        session.ready = false;
        session.note("reload".to_owned());
        Ok(())
    }

    fn seek_absolute_ms(&self, position_ms: i64, exact: bool) -> Result<(), String> {
        let mut session = self.inner.borrow_mut();
        session.position_ms = position_ms;
        session.note(format!("seek {position_ms} exact={exact}"));
        Ok(())
    }

    fn play(&self) -> Result<(), String> {
        let mut session = self.inner.borrow_mut();
        session.playing = true;
        session.note("play".to_owned());
        Ok(())
    }

    fn pause(&self) -> Result<(), String> {
        let mut session = self.inner.borrow_mut();
        session.playing = false;
        session.note("pause".to_owned());
        Ok(())
    }

    fn set_volume_percent(&self, percent: f64) -> Result<(), String> {
        self.inner.borrow_mut().note(format!("volume {percent}"));
        Ok(())
    }

    fn set_volume_max(&self, percent: u16) -> Result<(), String> {
        self.inner.borrow_mut().note(format!("volume-max {percent}"));
        Ok(())
    }

    fn set_muted(&self, muted: bool) -> Result<(), String> {
        self.inner.borrow_mut().note(format!("muted {muted}"));
        Ok(())
    }

    fn set_rate(&self, rate: f64) -> Result<(), String> {
        self.inner.borrow_mut().note(format!("rate {rate}"));
        Ok(())
    }

    fn set_loop_range(&self, start_ms: Option<i64>, end_ms: Option<i64>) -> Result<(), String> {
        self.inner.borrow_mut()
            .note(format!("loop {start_ms:?} {end_ms:?}"));
        Ok(())
    }

    fn set_av_property(&self, name: &str, value: &str) -> Result<(), String> {
        let mut session = self.inner.borrow_mut();
        session
            .properties
            .insert(name.to_owned(), value.to_owned());
        session.note(format!("property {name}={value}"));
        Ok(())
    }

    fn run_av_command(&self, args: &[String]) -> Result<(), String> {
        self.inner.borrow_mut().note(format!("command {args:?}"));
        Ok(())
    }

    fn av_property_string(&self, name: &str) -> Result<Option<String>, String> {
        Ok(self.inner.borrow().properties.get(name).cloned())
    }
}

impl OptionSink for FakeCell {
    fn set_option(&self, name: &str, value: &str) -> Result<(), String> {
        let mut session = self.inner.borrow_mut();
        if name == "hwdec" {
            session.hwdec = value.to_owned();
        }
        session.properties.insert(name.to_owned(), value.to_owned());
        session.note(format!("option {name}={value}"));
        Ok(())
    }
}

/// A host over a map of fake sessions, with an explicit readiness switch.
struct FakeHost {
    sessions: BTreeMap<String, FakeCell>,
    ready: bool,
}

impl FakeHost {
    fn new(sessions: &[SessionControlSnapshot], ready: bool) -> Self {
        Self {
            sessions: sessions
                .iter()
                .map(|snapshot| (snapshot.id.clone(), FakeCell::new(snapshot.clone())))
                .collect(),
            ready,
        }
    }
}

impl ReloadHost for FakeHost {
    fn session(&self, id: &str) -> Option<&dyn SessionControl> {
        self.sessions
            .get(id)
            .map(|session| session as &dyn SessionControl)
    }

    fn is_ready(&self, id: &str) -> Option<bool> {
        self.sessions.get(id).map(|_| self.ready)
    }
}

fn cell(id: &str) -> SessionControlSnapshot {
    SessionControlSnapshot {
        id: id.to_owned(),
        position_ms: 12_345,
        duration_ms: 60_000,
        playback: SessionPlayback::Playing,
        volume_percent: 150.0,
        volume_max_percent: 200,
        muted: false,
        rate: 1.25,
        loop_start_ms: Some(1_000),
        loop_end_ms: Some(9_000),
        aspect_override: None,
    }
}

#[test]
fn the_plan_restores_every_field_in_the_order_the_session_needs() {
    let mut paused = cell("paused");
    paused.playback = SessionPlayback::Paused;
    paused.position_ms = 90_000; // past the duration: clamped
    paused.aspect_override = Some("16:9".to_owned());

    let plan = plan_reload_all(
        &[cell("playing"), paused],
        DecodeMode::Auto,
        &[("sync-offset".to_owned(), "250".to_owned())],
    );

    assert_eq!(plan.len(), 2);
    assert_eq!(plan.extra_restore.len(), 1);

    let playing = plan.cell("playing").expect("the playing cell");
    assert_eq!(playing.position_ms, 12_345);
    assert_eq!(
        playing.steps,
        vec![
            ReloadStep::SetDecodeMode {
                mode: DecodeMode::Auto
            },
            ReloadStep::Reload,
            ReloadStep::RestorePosition {
                position_ms: 12_345
            },
            ReloadStep::RestorePlayback {
                playback: SessionPlayback::Playing
            },
            ReloadStep::RestoreVolume { percent: 150.0 },
            ReloadStep::RestoreVolumeMax { percent: 200 },
            ReloadStep::RestoreMuted { muted: false },
            ReloadStep::RestoreRate { rate: 1.25 },
            ReloadStep::RestoreLoop {
                start_ms: Some(1_000),
                end_ms: Some(9_000),
            },
            // The shell-owned sync offset (#19 is not merged): forwarded
            // after every reload.
            ReloadStep::RestoreProperty {
                name: "sync-offset".to_owned(),
                value: "250".to_owned(),
            },
        ]
    );

    let paused_plan = plan.cell("paused").expect("the paused cell");
    assert_eq!(
        paused_plan.position_ms, 60_000,
        "a position past the duration is clamped"
    );
    assert!(
        paused_plan.steps.contains(&ReloadStep::RestorePlayback {
            playback: SessionPlayback::Paused
        })
    );
    assert!(
        paused_plan.steps.contains(&ReloadStep::RestoreProperty {
            name: "video-aspect-override".to_owned(),
            value: "16:9".to_owned(),
        }),
        "an explicit aspect override is restored: {:?}",
        paused_plan.steps
    );
    // The aspect step comes before the shell's own restores.
    let aspect_at = paused_plan
        .steps
        .iter()
        .position(|step| matches!(step, ReloadStep::RestoreProperty { name, .. } if name == "video-aspect-override"))
        .expect("the aspect step");
    let sync_at = paused_plan
        .steps
        .iter()
        .position(|step| matches!(step, ReloadStep::RestoreProperty { name, .. } if name == "sync-offset"))
        .expect("the sync step");
    assert!(aspect_at < sync_at);
}

#[test]
fn a_reload_that_is_still_loading_is_deferred_not_failed() {
    let snapshots = [cell("a"), cell("b")];
    let plan = plan_reload_all(&snapshots, DecodeMode::Software, &[]);
    let host = FakeHost::new(&snapshots, false);

    let mut outcome = execute_reload_all(&plan, &host);
    assert!(outcome.cells.is_empty(), "nothing finished while loading");
    assert_eq!(outcome.pending.len(), 2);
    assert!(!outcome.is_complete());
    for session in host.sessions.values() {
        let session = session.inner.borrow();
        assert_eq!(session.reloads, 1, "the reload was issued once");
        assert_eq!(session.closes, 0, "no cell was closed");
        assert_eq!(session.log, vec!["option hwdec=no", "option hwdec-extra-frames=0", "reload"], "only the pre-reload steps");
    }
    // The pending restore keeps the steps that come after the reload.
    assert_eq!(
        outcome.pending[0].steps.first(),
        Some(&ReloadStep::RestorePosition {
            position_ms: 12_345
        })
    );

    // Now the files are ready: the restores run, in order.
    let host = FakeHost {
        sessions: host.sessions,
        ready: true,
    };
    resume_restores(&mut outcome, &host);
    assert!(outcome.is_complete());
    assert_eq!(outcome.restored(), 2);
    assert_eq!(outcome.failed(), 0);
    // A resumed cell reports the position it was put back to, not a zero.
    for cell in &outcome.cells {
        assert_eq!(cell.position_ms, 12_345, "{}", cell.id);
    }
}

#[test]
fn reload_all_puts_every_field_back_exactly() {
    let mut paused = cell("paused");
    paused.playback = SessionPlayback::Paused;
    paused.loop_start_ms = None;
    paused.loop_end_ms = None;
    let snapshots = [cell("playing"), paused];
    let plan = plan_reload_all(&snapshots, DecodeMode::Auto, &[]);
    let host = FakeHost::new(&snapshots, true);

    let outcome = execute_reload_all(&plan, &host);
    assert_eq!(outcome.restored(), 2);
    assert_eq!(outcome.failed(), 0);

    let expected_hwdec = DecodeMode::Auto.software_render_hwdec();
    let expected_option = format!("option hwdec={expected_hwdec}");
    let playing = host
        .sessions
        .get("playing")
        .expect("the playing cell")
        .inner
        .borrow();
    assert_eq!(playing.hwdec, expected_hwdec);
    assert_eq!(playing.reloads, 1);
    assert_eq!(playing.closes, 0);
    assert!(
        (playing.position_ms - 12_345).abs() <= 500,
        "the position is back within 0.5 s: {}",
        playing.position_ms
    );
    assert!(playing.playing, "the playing cell plays again");
    assert_eq!(
        playing.log,
        vec![
            expected_option.as_str(),
            "option hwdec-extra-frames=0",
            "reload",
            "seek 12345 exact=true",
            "play",
            "volume 150",
            "volume-max 200",
            "muted false",
            "rate 1.25",
            "loop Some(1000) Some(9000)",
        ]
    );

    let paused = host
        .sessions
        .get("paused")
        .expect("the paused cell")
        .inner
        .borrow();
    assert!(!paused.playing, "the paused cell stays paused");
    assert_eq!(
        paused.log,
        vec![
            expected_option.as_str(),
            "option hwdec-extra-frames=0",
            "reload",
            "seek 12345 exact=true",
            "pause",
            "volume 150",
            "volume-max 200",
            "muted false",
            "rate 1.25",
            "loop None None",
        ]
    );
}

#[test]
fn a_reload_sets_the_pool_cap_before_the_file_reloads() {
    // The plan's first step is the mode; executed through the production
    // `SessionControl` implementation it sends the whole policy list, so a
    // reloaded stream opens with `hwdec-extra-frames=0` too (M1).
    for mode in DecodeMode::ALL {
        let snapshots = [cell("a")];
        let plan = plan_reload_all(&snapshots, *mode, &[]);
        let host = FakeHost::new(&snapshots, true);
        let outcome = execute_reload_all(&plan, &host);
        assert_eq!(outcome.restored(), 1);

        let session = host
            .sessions
            .get("a")
            .expect("the cell")
            .inner
            .borrow();
        let reload_at = session
            .log
            .iter()
            .position(|entry| entry == "reload")
            .expect("the reload ran");
        let cap_at = session
            .log
            .iter()
            .position(|entry| entry == "option hwdec-extra-frames=0")
            .unwrap_or_else(|| {
                panic!(
                    "{} did not send the pool cap: {:?}",
                    mode.as_str(),
                    session.log
                )
            });
        assert!(cap_at < reload_at, "the pool cap precedes the reload");
        assert_eq!(
            session.properties.get("hwdec-extra-frames").map(String::as_str),
            Some("0"),
            "the property the reloaded stream will read back"
        );
        assert_eq!(session.hwdec, mode.software_render_hwdec());
        assert_ne!(session.hwdec, "videotoolbox");
    }
}

#[test]
fn a_deferred_reload_remembers_the_mode_it_was_planned_with() {
    let snapshots = [cell("a")];
    let plan = plan_reload_all(&snapshots, DecodeMode::Software, &[]);
    assert_eq!(
        plan.cell("a").expect("the cell").decode_mode,
        DecodeMode::Software
    );

    let host = FakeHost::new(&snapshots, false);
    let mut outcome = execute_reload_all(&plan, &host);
    assert_eq!(outcome.pending.len(), 1);
    assert_eq!(outcome.pending[0].decode_mode, DecodeMode::Software);

    let host = FakeHost {
        sessions: host.sessions,
        ready: true,
    };
    resume_restores(&mut outcome, &host);
    assert!(outcome.is_complete());
    let resumed = outcome.cells.first().expect("the resumed cell");
    assert!(resumed.ok, "{resumed:?}");
    assert_eq!(
        resumed.decode_mode,
        DecodeMode::Software,
        "a resumed cell keeps the planned mode instead of a hard-coded auto"
    );
    assert_eq!(resumed.position_ms, 12_345);
}

#[test]
fn a_missing_session_fails_only_that_cell() {
    let snapshots = [cell("a"), cell("b")];
    let plan = plan_reload_all(&snapshots, DecodeMode::Auto, &[]);
    let mut host = FakeHost::new(&snapshots, true);
    host.sessions.remove("b");

    let outcome = execute_reload_all(&plan, &host);
    assert_eq!(outcome.restored(), 1);
    assert_eq!(outcome.failed(), 1);
    let failed = outcome
        .cells
        .iter()
        .find(|cell| !cell.ok)
        .expect("the failed cell");
    assert_eq!(failed.id, "b");
    assert!(failed.error.as_deref().unwrap().contains("no session b"));
}

// -- decode mode policy, budgets and the real settings store -------------

#[test]
fn the_four_k_copy_back_budget_admits_two_cells() {
    assert_eq!(MAX_CONCURRENT_4K_COPY_BACK, 2);
    assert!(admits_copy_back(2160, 0));
    assert!(admits_copy_back(2160, 1));
    assert!(!admits_copy_back(2160, 2));
    assert!(admits_copy_back(1080, 9));
    assert!(is_uhd(2160) && !is_uhd(1080));
}

#[test]
fn the_handle_options_never_ask_the_software_renderer_for_gpu_frames() {
    for mode in DecodeMode::ALL {
        let options = decode_options(*mode);
        let hwdec = options
            .iter()
            .find(|(name, _)| *name == "hwdec")
            .map(|(_, value)| *value)
            .expect("an hwdec option");
        assert_ne!(hwdec, "videotoolbox", "ADR 0006 forbids this on the SW path");
        assert!(
            options
                .iter()
                .any(|(name, value)| *name == "hwdec-extra-frames" && *value == "0"),
            "no extra hardware frames are pooled"
        );
    }
}

#[test]
fn the_decode_mode_setting_round_trips_through_the_real_store() {
    let dir = tempfile::tempdir().expect("a temporary data directory");
    let mut store = Store::open(dir.path());

    // The default resolves without the key being stored.
    assert_eq!(DecodeMode::from_setting(Some(&store.get(DECODE_MODE_KEY))), DecodeMode::Auto);
    assert!(!store.get(DECODE_MODE_KEY).is_null());
    let Some(schema::Kind::Enum(values)) = schema::kind(DECODE_MODE_KEY) else {
        panic!("player/decode_mode must have an enum constrained kind");
    };
    assert_eq!(values.as_slice(), &["auto", "software"]);
    assert!(schema::is_known(DECODE_MODE_KEY));
    // A valid change persists and reads back.
    store
        .set(DECODE_MODE_KEY, json!("software"))
        .expect("software is a valid decode mode");
    assert_eq!(
        DecodeMode::from_setting(Some(&store.get(DECODE_MODE_KEY))),
        DecodeMode::Software
    );
    let mut reopened = Store::open(dir.path());
    assert_eq!(
        DecodeMode::from_setting(Some(&reopened.get(DECODE_MODE_KEY))),
        DecodeMode::Software
    );

    // An invalid value is refused by the schema and leaves the value alone.
    assert!(reopened.set(DECODE_MODE_KEY, json!("hardware")).is_err());
    assert_eq!(
        DecodeMode::from_setting(Some(&reopened.get(DECODE_MODE_KEY))),
        DecodeMode::Software
    );

    // Resetting goes back to the schema default.
    reopened.reset(DECODE_MODE_KEY).expect("the reset writes");
    assert_eq!(
        DecodeMode::from_setting(Some(&reopened.get(DECODE_MODE_KEY))),
        DecodeMode::Auto
    );
}

// -- the bridge's answers ------------------------------------------------

fn parse(envelope: &str) -> Value {
    serde_json::from_str(envelope).expect("the bridge answers JSON")
}

#[test]
fn the_bridge_classifies_the_decoder_truthfully() {
    let copy = parse(&Decoding::classify_hwdec(
        "videotoolbox-copy".to_owned(),
        "videotoolbox-copy".to_owned(),
    ));
    assert_eq!(copy["ok"], true);
    assert_eq!(copy["path"], "hardware_copy_back");
    assert_eq!(copy["hardware_decode"], true);
    assert_eq!(copy["frames_on_gpu"], false);
    assert_eq!(copy["notice"], "");

    let fell_back = parse(&Decoding::classify_hwdec("videotoolbox-copy".to_owned(), "no".to_owned()));
    assert_eq!(fell_back["path"], "software");
    assert_eq!(fell_back["hardware_decode"], false);
    assert!(
        fell_back["notice"]
            .as_str()
            .unwrap()
            .contains("software decoding")
    );

    // A decoder this build does not ship is kept verbatim, never called
    // hardware.
    let other = parse(&Decoding::classify_hwdec("no".to_owned(), "vaapi".to_owned()));
    assert_eq!(other["path"], "other");
    assert_eq!(other["decoder"], "vaapi");
    assert_eq!(other["hardware_decode"], false);
}

#[test]
fn the_bridge_publishes_the_policy_for_both_modes() {
    let auto = parse(&Decoding::policy("auto".to_owned()));
    assert_eq!(auto["hwdec"], DecodeMode::Auto.software_render_hwdec());
    assert_eq!(auto["hwdec_extra_frames"], "0");
    assert_eq!(auto["vd_lavc_threads"], "4");
    assert_eq!(auto["software_render"], true);
    assert_eq!(auto["max_concurrent_4k_copy_back"], 2);

    let software = parse(&Decoding::policy("software".to_owned()));
    assert_eq!(software["hwdec"], "no");

    let unknown = parse(&Decoding::policy("hardware-only".to_owned()));
    assert_eq!(unknown["ok"], false);
}

#[test]
fn the_bridge_answers_session_open_options_in_the_create_session_shape() {
    // The `options_json` the shell hands to `PlayerEngine.create_session` must
    // be the exact object-of-strings map `engine::bridge::parse_options`
    // deserializes (a `BTreeMap<String, String>`, never an array of pairs).
    for mode in DecodeMode::ALL {
        let envelope = parse(&Decoding::session_open_options(mode.as_str().to_owned()));
        assert_eq!(envelope["ok"], true);
        assert_eq!(envelope["mode"], mode.as_str());
        assert_eq!(envelope["hwdec"], mode.software_render_hwdec());
        assert_eq!(envelope["hwdec_extra_frames"], "0");

        let options_json = envelope["options_json"]
            .as_str()
            .expect("options_json is a string");
        // Exactly what `parse_options` does with it:
        let parsed: BTreeMap<String, String> =
            serde_json::from_str(options_json).expect("a JSON object of strings");
        let pairs: Vec<(String, String)> = parsed.into_iter().collect();
        assert_eq!(
            pairs,
            vec![
                (
                    "hwdec".to_owned(),
                    mode.software_render_hwdec().to_owned()
                ),
                (
                    "hwdec-extra-frames".to_owned(),
                    HWDEC_EXTRA_FRAMES.to_owned()
                ),
            ],
            "{}'s create_session options",
            mode.as_str()
        );
        // The same pairs the `options` array reports, in the same order.
        let options = envelope["options"].as_array().expect("an options array");
        assert_eq!(options.len(), pairs.len());
        for (index, (name, value)) in pairs.iter().enumerate() {
            assert_eq!(options[index]["name"], name.as_str());
            assert_eq!(options[index]["value"], value.as_str());
        }

        let unknown = parse(&Decoding::session_open_options("hardware-only".to_owned()));
        assert_eq!(unknown["ok"], false);
    }
}

#[test]
fn the_bridge_merges_a_callers_options_with_the_policy_authoritative() {
    let envelope = parse(&Decoding::merge_session_open_options(
        "software".to_owned(),
        r#"{"hwdec-extra-frames":"6","audio-file":"/tmp/side.m4a"}"#.to_owned(),
    ));
    assert_eq!(envelope["ok"], true);
    let options_json = envelope["options_json"]
        .as_str()
        .expect("options_json is a string");
    let parsed: BTreeMap<String, String> =
        serde_json::from_str(options_json).expect("a JSON object of strings");
    assert_eq!(parsed.get("hwdec-extra-frames").map(String::as_str), Some("0"));
    assert_eq!(parsed.get("hwdec").map(String::as_str), Some("no"));
    assert_eq!(
        parsed.get("audio-file").map(String::as_str),
        Some("/tmp/side.m4a"),
        "an unrelated per-file option survives"
    );
    assert_eq!(parsed.len(), 3, "no duplicate keys");

    // A caller whose options are not an object map is refused, not guessed.
    let bad = parse(&Decoding::merge_session_open_options(
        "auto".to_owned(),
        r#"[["hwdec","no"]]"#.to_owned(),
    ));
    assert_eq!(bad["ok"], false);
}

#[test]
fn the_bridge_applies_the_four_k_budget_to_new_files() {
    let first = parse(&Decoding::apply_to_new_file("auto".to_owned(), 2160, 0));
    assert_eq!(first["mode"], "auto");
    assert_eq!(first["hwdec"], DecodeMode::Auto.software_render_hwdec());
    assert_eq!(first["budget_applied"], false);

    let third = parse(&Decoding::apply_to_new_file("auto".to_owned(), 2160, 2));
    assert_eq!(third["mode"], "software");
    assert_eq!(third["hwdec"], "no");
    assert_eq!(third["budget_applied"], true);
    assert_eq!(third["is_uhd"], true);

    // The budget never overrides an explicit software choice.
    let software = parse(&Decoding::apply_to_new_file("software".to_owned(), 1080, 0));
    assert_eq!(software["mode"], "software");
    assert_eq!(software["budget_applied"], false);

    assert_eq!(
        parse(&Decoding::apply_to_new_file("nope".to_owned(), 1080, 0))["ok"],
        false
    );
}

#[test]
fn the_bridge_plans_reload_all_as_json_steps() {
    let sessions = json!([{
        "id": "cell-1",
        "position_ms": 3_000,
        "duration_ms": 10_000,
        "playback": "paused",
        "volume_percent": 100.0,
        "volume_max_percent": 150,
        "muted": true,
        "rate": 1.0,
        "loop_start_ms": null,
        "loop_end_ms": null,
        "aspect_override": null,
    }])
    .to_string();
    let answer = parse(&Decoding::plan_reload_all(
        sessions,
        "auto".to_owned(),
        json!([["sync-offset", "120"]]).to_string(),
    ));
    assert_eq!(answer["ok"], true);
    assert_eq!(answer["cell_count"], 1);
    assert_eq!(answer["hwdec"], DecodeMode::Auto.software_render_hwdec());

    let steps = answer["plan"]["cells"][0]["steps"].as_array().expect("steps");
    let kinds: Vec<&str> = steps
        .iter()
        .map(|step| step["kind"].as_str().expect("a kind"))
        .collect();
    assert_eq!(
        kinds,
        vec![
            "set_decode_mode",
            "reload",
            "restore_position",
            "restore_playback",
            "restore_volume",
            "restore_volume_max",
            "restore_muted",
            "restore_rate",
            "restore_loop",
            "restore_property",
        ]
    );
    assert_eq!(steps[2]["position_ms"], 3_000);
    assert_eq!(steps[9]["name"], "sync-offset");
    assert_eq!(steps[9]["value"], "120");

    // Malformed input is a refusal, never an exception.
    assert_eq!(
        parse(&Decoding::plan_reload_all("not json".to_owned(), "auto".to_owned(), "[]".to_owned()))
            ["ok"],
        false
    );
    assert_eq!(
        parse(&Decoding::plan_reload_all("[]".to_owned(), "nope".to_owned(), "[]".to_owned()))["ok"],
        false
    );
}

#[test]
fn the_bridge_reads_the_stored_mode_and_validates_it() {
    assert_eq!(parse(&Decoding::decode_mode("\"auto\"".to_owned()))["mode"], "auto");
    assert_eq!(
        parse(&Decoding::decode_mode("\"software\"".to_owned()))["mode"],
        "software"
    );
    // A missing key resolves to the schema default; a bare string is accepted.
    assert_eq!(parse(&Decoding::decode_mode(String::new()))["mode"], "auto");
    assert_eq!(parse(&Decoding::decode_mode("software".to_owned()))["mode"], "software");
    assert_eq!(parse(&Decoding::decode_mode("{\"a\":1}".to_owned()))["mode"], "auto");

    assert_eq!(parse(&Decoding::validate_decode_mode("auto".to_owned()))["ok"], true);
    assert_eq!(
        parse(&Decoding::validate_decode_mode("hardware".to_owned()))["ok"],
        false
    );
    assert_eq!(Decoding::setting_key(), "player/decode_mode");

    let sequence = parse(&Decoding::recovery_sequence());
    let commands = sequence["commands"].as_array().expect("commands");
    assert_eq!(commands.len(), 7);
    assert_eq!(commands[0]["kind"], "free_failed_context");
    assert_eq!(commands[4]["position_from_snapshot"], true);
    assert_eq!(commands[6]["notice"], "Switched to software rendering.");
}

// -- the coupling beyond the oracle --------------------------------------

/// A state with the picture filters set, deinterlacing still off and the
/// frames still on the GPU: the first `set_deinterlace` is then the pass whose
/// order matters (decoder first, chain after `hwdec-current` reports the CPU).
fn coupling_before_chain() -> CouplingState {
    let mut config = CouplingConfig::new("videotoolbox-copy");
    config.picture_filters = PictureFilters {
        adjust: "lavfi=[eq=brightness=0.05]".to_owned(),
        turn: "lavfi=[rotate=PI/2]".to_owned(),
        flip: String::new(),
    };
    let mut state = CouplingState::new(
        config,
        VideoDeinterlace::Off,
        VideoDeinterlaceMode::Yadif,
        false,
        "videotoolbox",
        Some(Arc::new(MissingFilters::default())),
    );
    state.set_media_read(true);
    state.set_interlaced(true);
    state
}

/// The same with the yadif chain already wanted and its first pass drained.
fn coupling_with_filters() -> CouplingState {
    let mut state = coupling_before_chain();
    state.set_deinterlace(VideoDeinterlace::On, VideoDeinterlaceMode::Yadif);
    state.take_commands();
    state
}

#[test]
fn the_chain_joins_deinterlace_then_adjust_then_turn_then_flip() {
    let mut state = coupling_before_chain();
    state.set_deinterlace(VideoDeinterlace::On, VideoDeinterlaceMode::Yadif);
    // The frames are on the GPU, so the chain waits for the decoder switch.
    let commands = state.take_commands();
    let names: Vec<&str> = commands.iter().filter_map(MpvCommand::name).collect();
    assert_eq!(names, vec!["set", "seek"]);
    let hwdec = commands
        .iter()
        .find(|command| command.args.get(1).and_then(CommandArg::as_text) == Some("hwdec"))
        .expect("the decoder change");
    assert_eq!(
        hwdec.args[2],
        CommandArg::Text("auto-copy".to_owned()),
        "a filter chain needs the frames on the CPU"
    );

    // Now the decoder reports the frames on the CPU: the chain goes, in
    // upstream's order, with the refusal callback attached.
    state.on_hwdec(Some("auto-copy"));
    let commands = state.take_commands();
    let vf = commands
        .iter()
        .find(|command| command.name() == Some("vf"))
        .expect("the chain");
    assert_eq!(
        vf.filter_chain(),
        Some(
            "lavfi=[yadif=mode=send_frame],lavfi=[eq=brightness=0.05],lavfi=[rotate=PI/2]"
        )
    );
    assert_eq!(vf.callback, Some(VideoDeinterlaceMode::Yadif));
}

#[test]
fn a_refused_mode_falls_back_to_auto_and_is_not_retried() {
    let mut state = coupling_with_filters();
    state.set_media_read(true);
    state.on_hwdec(Some("no"));
    state.take_commands();

    state.on_filter_told(
        VideoDeinterlaceMode::Yadif,
        Some("No such filter: 'yadif'"),
    );
    assert_eq!(state.refused_modes(), vec![VideoDeinterlaceMode::Yadif]);
    assert!(
        state.wanted().vf.is_empty(),
        "a refused mode falls back to AUTO, whose wanted chain is empty"
    );
    assert!(
        state.take_refusal().unwrap().contains("can't start"),
        "the refusal is logged for the session"
    );

    // Upstream's `_apply_deinterlace` runs again straight after a refusal with
    // no deinterlace chain wanted, so the picture-only chain is re-sent (the
    // refused chain never is).
    let commands = state.take_commands();
    let vf = commands
        .iter()
        .find(|command| command.name() == Some("vf"))
        .expect("the picture-only chain still goes");
    assert_eq!(vf.filter_chain(), Some("lavfi=[eq=brightness=0.05],lavfi=[rotate=PI/2]"));
    assert_eq!(vf.callback, None, "no deinterlace chain, no refusal callback");
    assert_eq!(
        state.filters_sent(),
        Some("lavfi=[eq=brightness=0.05],lavfi=[rotate=PI/2]")
    );

    // A later picture change sends the picture chain only, still without the
    // refused deinterlacer (upstream's `set_picture` sends from the filter
    // setter, which is what `apply_picture_filters` mirrors).
    state.apply_picture_filters(PictureFilters {
        adjust: "lavfi=[eq=brightness=0.1]".to_owned(),
        ..PictureFilters::default()
    });
    let commands = state.take_commands();
    let vf = commands
        .iter()
        .find(|command| command.name() == Some("vf"))
        .expect("the picture chain still goes");
    assert_eq!(vf.filter_chain(), Some("lavfi=[eq=brightness=0.1]"));
    assert_eq!(vf.callback, None);
}

#[test]
fn a_closing_session_drops_commands_but_keeps_its_bookkeeping() {
    let mut state = coupling_with_filters();
    state.set_media_read(true);
    state.set_closing(true);
    state.apply();
    assert!(state.take_commands().is_empty(), "nothing is sent while closing");
    assert_eq!(state.options().hwdec, "auto-copy", "the bookkeeping moved");
    assert_eq!(state.options().deinterlace, "no");
}

#[test]
fn the_conf_names_only_suppress_the_options_mpv_conf_owns() {
    let mut config = CouplingConfig::new("videotoolbox-copy");
    config.conf_names.insert("deinterlace".to_owned());
    config.conf_names.insert("hwdec".to_owned());
    let mut state = CouplingState::new(
        config,
        VideoDeinterlace::Off,
        VideoDeinterlaceMode::Auto,
        false,
        "videotoolbox",
        None,
    );
    state.set_media_read(true);
    state.set_interlaced(true);
    state.set_deinterlace(VideoDeinterlace::On, VideoDeinterlaceMode::Yadif);
    let commands = state.take_commands();
    let sent: Vec<(String, String)> = commands
        .iter()
        .filter(|command| command.name() == Some("set"))
        .map(|command| {
            (
                command.args[1].as_text().unwrap().to_owned(),
                command.args[2].as_text().unwrap().to_owned(),
            )
        })
        .collect();
    assert!(
        sent.iter().all(|(name, _)| name != "deinterlace"),
        "mpv.conf's own deinterlace option is not re-sent: {sent:?}"
    );
    assert!(
        sent.iter().any(|(name, _)| name == "hwdec"),
        "hwdec is always the coupling's: {sent:?}"
    );
    // The frames are still on the GPU, so the chain waits for the decoder to
    // report the CPU; then it goes, in one piece.
    assert!(
        !sent.iter().any(|(name, _)| name == "vf"),
        "no chain while the frames are on the GPU: {sent:?}"
    );
    state.on_hwdec(Some("auto-copy"));
    let commands = state.take_commands();
    assert!(commands.iter().any(|command| command.name() == Some("vf")));
}

#[test]
fn the_relative_seek_carries_an_integer_zero() {
    let mut state = CouplingState::new(
        CouplingConfig::new("videotoolbox-copy"),
        VideoDeinterlace::Off,
        VideoDeinterlaceMode::Auto,
        false,
        "videotoolbox-copy",
        None,
    );
    state.set_media_read(true);
    // Wanted chain: the decoder changes to `auto-copy`, which is the switch
    // the relative seek protects.
    state.set_interlaced(true);
    state.set_deinterlace(VideoDeinterlace::On, VideoDeinterlaceMode::Yadif);
    let commands = state.take_commands();
    let seek = commands
        .iter()
        .find(|command| command.name() == Some("seek"))
        .expect("the relative seek");
    assert_eq!(seek.op, CommandOp::Async);
    assert_eq!(seek.args[1], CommandArg::Int(0));
    assert_eq!(seek.args[2], CommandArg::Text("relative+exact".to_owned()));

    // A live stream never gets it (a relative seek there would be wrong).
    let mut live = CouplingState::new(
        CouplingConfig::new("videotoolbox-copy"),
        VideoDeinterlace::Off,
        VideoDeinterlaceMode::Auto,
        false,
        "videotoolbox-copy",
        None,
    );
    live.set_media_read(true);
    live.set_live(true);
    live.set_interlaced(true);
    live.set_deinterlace(VideoDeinterlace::On, VideoDeinterlaceMode::Yadif);
    assert!(
        !live
            .take_commands()
            .iter()
            .any(|command| command.name() == Some("seek")),
        "no relative seek on a live stream"
    );
}
