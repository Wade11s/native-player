//! The command planner: turns the parameters state into the exact calls the
//! engine makes, and applies them through `PlayerSession`'s lock.
//!
//! Two rules shape this file:
//!
//! 1. **A track or a volume change goes through the engine's typed methods**
//!    (`select_track`, `set_volume_percent`, `set_volume_max`, `set_muted`).
//!    Those are the only writers of those properties, so a raw `set aid` here
//!    would race the session's own view of the track.
//! 2. **Everything else is a property or a command on the same session**
//!    (`audio-delay`, `sub-delay`, `af`, `sub-*`, `audio-add`, `sub-add`,
//!    `af-command`), sent through the additive `set_av_property` /
//!    `run_av_command`, which hold the session's command lock and check
//!    `is_closing` inside it (ADR `0005`, ADR `0013`).
//!
//! The `af` graph is coalesced: one desired graph is built from the structured
//! state and only a graph that differs from the last one sent is set, so ten
//! identical slider updates emit no command at all and one real change emits
//! exactly one `set af`. Slider bursts are held to ≤30 Hz through an injected
//! clock (`apply_effects_at`), and the caller flushes on release.

use crate::engine::{PlayerSession, TrackKind};
use crate::playlist::AudioEffects;

use super::filters::{AudioChain, audio_chain, eq_commands};
use super::model::{AvParams, Capabilities};
use super::subtitles::{SubtitleLimits, SubtitleView, delay_seconds_text, subtitle_options};

/// The shortest gap between two coalesced `af`/subtitle-style updates:
/// 30 Hz, which is faster than a pointer reports and far below anything mpv
/// would show as a stutter (upstream sets the chain only on a real change,
/// `mpv_player/player.py:1456-1467`).
pub const COALESCE_INTERVAL_MS: i64 = 33;

/// One call the engine makes, in the order the UI's change needs it.
#[derive(Debug, Clone, PartialEq)]
pub enum SessionCommand {
    /// `mpv set <name> <value>` through `PlayerSession::set_av_property`.
    SetProperty {
        /// The mpv property name.
        name: String,
        /// The value, as mpv's CLI takes it.
        value: String,
    },
    /// `mpv <args…>` through `PlayerSession::run_av_command` (`audio-add`,
    /// `sub-add`, `af-command`, …).
    RunCommand(Vec<String>),
    /// `PlayerSession::select_track`.
    SelectTrack {
        /// Audio or subtitle.
        kind: TrackKind,
        /// The id, `None` for "no".
        id: Option<i64>,
    },
    /// `PlayerSession::set_volume_percent`.
    SetVolumePercent(f64),
    /// `PlayerSession::set_volume_max`.
    SetVolumeMax(u16),
    /// `PlayerSession::set_muted`.
    SetMuted(bool),
}

impl SessionCommand {
    /// A short description for the diagnostics line and the apply report.
    pub fn describe(&self) -> String {
        match self {
            Self::SetProperty { name, value } => format!("set {name} {value}"),
            Self::RunCommand(args) => args.join(" "),
            Self::SelectTrack { kind, id } => match id {
                Some(id) => format!("{kind:?} track {id}"),
                None => format!("{kind:?} track off"),
            },
            Self::SetVolumePercent(percent) => format!("volume {percent}"),
            Self::SetVolumeMax(percent) => format!("volume-max {percent}"),
            Self::SetMuted(muted) => format!("mute {muted}"),
        }
    }

    /// The wire shape the bridge hands TSX and takes back (JSON).
    pub fn to_json(&self) -> serde_json::Value {
        use serde_json::json;
        match self {
            Self::SetProperty { name, value } => {
                json!({"op": "set", "name": name, "value": value})
            }
            Self::RunCommand(args) => json!({"op": "command", "args": args}),
            Self::SelectTrack { kind, id } => json!({
                "op": "track",
                "kind": match kind {
                    TrackKind::Audio => "audio",
                    TrackKind::Subtitle => "subtitle",
                },
                "id": id,
            }),
            Self::SetVolumePercent(percent) => {
                json!({"op": "volume", "percent": percent})
            }
            Self::SetVolumeMax(percent) => json!({"op": "volumeMax", "percent": percent}),
            Self::SetMuted(muted) => json!({"op": "muted", "muted": muted}),
        }
    }

    /// Read one wire command back. An unknown shape is an error the bridge
    /// answers as `{ok:false,error}`, never a panic.
    pub fn from_json(value: &serde_json::Value) -> Result<Self, String> {
        let object = value
            .as_object()
            .ok_or_else(|| "a command is not an object".to_owned())?;
        let op = object
            .get("op")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| "a command has no op".to_owned())?;
        match op {
            "set" => Ok(Self::SetProperty {
                name: string_field(object, "name")?,
                value: string_field(object, "value")?,
            }),
            "command" => {
                let args = object
                    .get("args")
                    .and_then(serde_json::Value::as_array)
                    .ok_or_else(|| "a command has no args".to_owned())?;
                Ok(Self::RunCommand(
                    args.iter()
                        .filter_map(serde_json::Value::as_str)
                        .map(str::to_owned)
                        .collect(),
                ))
            }
            "track" => {
                let kind = match object.get("kind").and_then(serde_json::Value::as_str) {
                    Some("audio") => TrackKind::Audio,
                    Some("subtitle") => TrackKind::Subtitle,
                    _ => return Err("a track command has no kind".to_owned()),
                };
                let id = match object.get("id") {
                    Some(serde_json::Value::Null) => None,
                    Some(value) => Some(
                        value
                            .as_i64()
                            .ok_or_else(|| "a track id is not an integer".to_owned())?,
                    ),
                    None => None,
                };
                Ok(Self::SelectTrack { kind, id })
            }
            "volume" => Ok(Self::SetVolumePercent(
                object
                    .get("percent")
                    .and_then(serde_json::Value::as_f64)
                    .ok_or_else(|| "a volume command has no percent".to_owned())?,
            )),
            "volumeMax" => Ok(Self::SetVolumeMax(
                object
                    .get("percent")
                    .and_then(serde_json::Value::as_u64)
                    .and_then(|value| u16::try_from(value).ok())
                    .ok_or_else(|| "a volume-max command has no percent".to_owned())?,
            )),
            "muted" => Ok(Self::SetMuted(
                object
                    .get("muted")
                    .and_then(serde_json::Value::as_bool)
                    .ok_or_else(|| "a mute command has no muted flag".to_owned())?,
            )),
            other => Err(format!("unknown command op: {other}")),
        }
    }
}

fn string_field(
    object: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<String, String> {
    object
        .get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("a command has no {key}"))
}

/// The planner's memory between updates: what mpv was last told, so nothing
/// is told twice and the coalescing window has a clock.
#[derive(Debug, Clone, Default)]
pub struct AvApplier {
    last_sent_af: Option<String>,
    last_chain: Option<(String, String, String)>,
    last_audio_delay: Option<i64>,
    last_subtitle_delay: Option<i64>,
    last_encoding: Option<String>,
    last_style: Option<Vec<(String, String)>>,
    last_effects: Option<AudioEffects>,
    last_tick_ms: Option<i64>,
    pending_effects: bool,
}

impl AvApplier {
    /// A fresh planner: nothing has been told to mpv yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Forget what was sent (a new file: mpv starts from its own defaults).
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// The audio delay command, when it changed. `audio-delay` is in
    /// **seconds**, computed from the integer milliseconds the model holds.
    pub fn plan_audio_delay(&mut self, params: &AvParams) -> Option<SessionCommand> {
        if self.last_audio_delay == Some(params.audio_delay_ms) {
            return None;
        }
        self.last_audio_delay = Some(params.audio_delay_ms);
        Some(SessionCommand::SetProperty {
            name: "audio-delay".to_owned(),
            value: delay_seconds_text(params.audio_delay_ms),
        })
    }

    /// The subtitle delay command, when it changed. `sub-delay` is in seconds;
    /// ±50 ms is exactly `0.05`, never `50`.
    pub fn plan_subtitle_delay(&mut self, params: &AvParams) -> Option<SessionCommand> {
        if self.last_subtitle_delay == Some(params.subtitle_delay_ms) {
            return None;
        }
        self.last_subtitle_delay = Some(params.subtitle_delay_ms);
        Some(SessionCommand::SetProperty {
            name: "sub-delay".to_owned(),
            value: delay_seconds_text(params.subtitle_delay_ms),
        })
    }

    /// The chain options for the current channel mode and effects, when they
    /// changed. Upstream sends only the options whose value moved
    /// (`_audio_chain_changes`, `mpv_player/player.py:1456-1467`).
    pub fn plan_chain(
        &mut self,
        params: &AvParams,
        track_channels: i64,
        capabilities: &Capabilities,
        room_file: Option<&str>,
    ) -> Vec<SessionCommand> {
        let chain: AudioChain = audio_chain(
            params.audio_channel_mode,
            track_channels,
            Some(&params.audio_effects),
            capabilities,
            room_file,
        );
        let next = (
            chain.audio_swresample_o.clone(),
            chain.af.clone(),
            chain.audio_channels.clone(),
        );
        let mut commands = Vec::new();
        if self.last_chain.as_ref() != Some(&next) {
            for (name, value) in chain.options() {
                let changed = match name.as_str() {
                    "audio-swresample-o" => self
                        .last_chain
                        .as_ref()
                        .is_none_or(|(previous, _, _)| previous != &value),
                    "af" => self
                        .last_chain
                        .as_ref()
                        .is_none_or(|(_, previous, _)| previous != &value),
                    _ => self
                        .last_chain
                        .as_ref()
                        .is_none_or(|(_, _, previous)| previous != &value),
                };
                if changed {
                    commands.push(SessionCommand::SetProperty { name, value });
                }
            }
            self.last_chain = Some(next);
            self.last_sent_af = Some(chain.af.clone());
        }
        commands
    }

    /// The effects update at `now_ms`, coalesced to ≤30 Hz unless `flush`.
    ///
    /// Where only the equalizer's bands/preamp moved and it is on both sides,
    /// upstream uses two `af-command`s instead of resetting the graph
    /// (`eq_commands`); anything else sets the graph anew when it differs from
    /// the last one sent. `None` for no command set means "nothing to do".
    pub fn plan_effects_at(
        &mut self,
        params: &AvParams,
        track_channels: i64,
        capabilities: &Capabilities,
        room_file: Option<&str>,
        now_ms: i64,
        flush: bool,
    ) -> Vec<SessionCommand> {
        if self.last_effects.as_ref() == Some(&params.audio_effects) {
            self.pending_effects = false;
            return Vec::new();
        }
        if !flush
            && let Some(last) = self.last_tick_ms
            && now_ms.saturating_sub(last) < COALESCE_INTERVAL_MS
        {
            // A burst still arriving: the release flush will send the last value.
            self.pending_effects = true;
            return Vec::new();
        }
        self.last_tick_ms = Some(now_ms);
        self.pending_effects = false;

        let previous = self.last_effects.clone();
        self.last_effects = Some(params.audio_effects.clone());

        if let Some(previous) = previous
            && let Some(commands) = eq_commands(&previous, &params.audio_effects)
        {
            return commands
                .into_iter()
                .map(SessionCommand::RunCommand)
                .collect();
        }

        // The whole graph, when it differs.
        let chain = audio_chain(
            params.audio_channel_mode,
            track_channels,
            Some(&params.audio_effects),
            capabilities,
            room_file,
        );
        let mut commands = Vec::new();
        if self.last_sent_af.as_ref() != Some(&chain.af) {
            self.last_sent_af = Some(chain.af.clone());
            if let Some((audio_swresample_o, af, audio_channels)) = self.last_chain.as_ref() {
                if audio_swresample_o != &chain.audio_swresample_o {
                    commands.push(SessionCommand::SetProperty {
                        name: "audio-swresample-o".to_owned(),
                        value: chain.audio_swresample_o.clone(),
                    });
                }
                if audio_channels != &chain.audio_channels {
                    commands.push(SessionCommand::SetProperty {
                        name: "audio-channels".to_owned(),
                        value: chain.audio_channels.clone(),
                    });
                }
                if af != &chain.af {
                    commands.push(SessionCommand::SetProperty {
                        name: "af".to_owned(),
                        value: chain.af.clone(),
                    });
                }
            } else {
                commands.extend(chain.options().into_iter().map(|(name, value)| {
                    SessionCommand::SetProperty { name, value }
                }));
            }
            self.last_chain = Some((
                chain.audio_swresample_o.clone(),
                chain.af.clone(),
                chain.audio_channels.clone(),
            ));
        }
        commands
    }

    /// Whether a coalesced update is still waiting for its flush.
    pub fn has_pending_effects(&self) -> bool {
        self.pending_effects
    }

    /// The subtitle style and delay commands, as mpv properties.
    /// `sub-delay` is planned separately; this is the style only.
    pub fn plan_subtitle_style(
        &mut self,
        params: &AvParams,
        view: &SubtitleView,
        limits: &SubtitleLimits,
    ) -> Vec<SessionCommand> {
        let options = subtitle_options(&params.subtitle_style, view, limits);
        if self.last_style.as_ref() == Some(&options) {
            return Vec::new();
        }
        let previous = self.last_style.replace(options.clone());
        options
            .into_iter()
            .filter(|(name, value)| {
                previous
                    .as_ref()
                    .is_none_or(|last| !last.iter().any(|(key, last_value)| key == name && last_value == value))
            })
            .map(|(name, value)| SessionCommand::SetProperty { name, value })
            .collect()
    }

    /// The `sub-codepage` command when the encoding changed. Upstream settles
    /// the codepage when the input opens (`mpv_player/player.py:965-967`), so
    /// a change on an already-loaded file re-opens the subtitle file.
    ///
    /// `sub-reload` is only for a subtitle that is showing: with none, mpv
    /// refuses the command and the caller would report a refusal even though
    /// the codepage did apply. `has_selected_subtitle` comes from the caller,
    /// which knows the track list; without a subtitle showing, the codepage
    /// alone is set and the next subtitle load uses it.
    pub fn plan_encoding(
        &mut self,
        params: &AvParams,
        has_selected_subtitle: bool,
    ) -> Vec<SessionCommand> {
        if self.last_encoding.as_ref() == Some(&params.subtitle_encoding) {
            return Vec::new();
        }
        self.last_encoding = Some(params.subtitle_encoding.clone());
        let mut commands = vec![SessionCommand::SetProperty {
            name: "sub-codepage".to_owned(),
            value: super::subtitles::subtitle_codepage(&params.subtitle_encoding),
        }];
        if has_selected_subtitle {
            commands.push(SessionCommand::RunCommand(vec!["sub-reload".to_owned()]));
        }
        commands
    }
}

/// Apply commands through `PlayerSession`'s own lock and closing guard.
///
/// Returns the commands that ran in order; the first failure stops the rest
/// and comes back as the error string, so a UI can show mpv's message.
pub fn apply_to_session(
    session: &PlayerSession,
    commands: &[SessionCommand],
) -> Result<Vec<String>, String> {
    let mut ran = Vec::new();
    for command in commands {
        let outcome = match command {
            SessionCommand::SetProperty { name, value } => {
                session.set_av_property(name, value).map_err(|error| error.to_string())
            }
            SessionCommand::RunCommand(args) => {
                session.run_av_command(args).map_err(|error| error.to_string())
            }
            SessionCommand::SelectTrack { kind, id } => {
                session.select_track(*kind, *id).map_err(|error| error.to_string())
            }
            SessionCommand::SetVolumePercent(percent) => session
                .set_volume_percent(*percent)
                .map_err(|error| error.to_string()),
            SessionCommand::SetVolumeMax(percent) => session
                .set_volume_max(*percent)
                .map_err(|error| error.to_string()),
            SessionCommand::SetMuted(muted) => session
                .set_muted(*muted)
                .map_err(|error| error.to_string()),
        };
        match outcome {
            Ok(()) => ran.push(command.describe()),
            Err(error) => return Err(format!("{}: {error}", command.describe())),
        }
    }
    Ok(ran)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{FakeMpvBackend, MediaSource};
    use crate::playlist::enums::AudioChannelMode;
    use std::sync::Arc;

    fn session() -> (Arc<FakeMpvBackend>, Arc<PlayerSession>) {
        let backend = FakeMpvBackend::new();
        let session = PlayerSession::open(
            "t".to_owned(),
            MediaSource::local("/tmp/a.mkv").expect("a local path"),
            backend.clone(),
            Arc::new(|| {}),
            false,
        )
        .expect("open");
        (backend, session)
    }

    #[test]
    fn ten_identical_effect_updates_emit_no_command_and_one_change_emits_one_af() {
        let mut applier = AvApplier::new();
        let mut params = AvParams::default();
        params.audio_effects = super::super::filters::with_preset(
            &params.audio_effects,
            "rock",
        );
        let caps = Capabilities::unknown();

        // First apply establishes the graph.
        let first = applier.plan_effects_at(&params, 2, &caps, None, 0, true);
        assert_eq!(first.len(), 3, "the three chain options");
        // Ten identical updates, spread past the window: nothing.
        for tick in 0..10 {
            let commands =
                applier.plan_effects_at(&params, 2, &caps, None, 100 + tick * 100, true);
            assert!(commands.is_empty(), "tick {tick}: {commands:?}");
        }
        // One real band change: exactly one af set.
        params.audio_effects = super::super::filters::with_band(&params.audio_effects, 4, 3.0);
        let commands = applier.plan_effects_at(&params, 2, &caps, None, 2000, true);
        assert_eq!(
            commands,
            vec![SessionCommand::RunCommand(vec![
                "af-command".to_owned(),
                "gp-eq".to_owned(),
                "gain_entry".to_owned(),
                super::super::filters::gain_entry_text(&params.audio_effects),
                "Parsed_firequalizer_0".to_owned(),
            ])],
            "the equalizer's bands move in place"
        );
        // A levelling change resets the graph: exactly one af set.
        params.audio_effects.levelling = crate::playlist::enums::Levelling::Strong;
        let commands = applier.plan_effects_at(&params, 2, &caps, None, 3000, true);
        assert_eq!(commands.len(), 1, "{commands:?}");
        assert!(matches!(
            &commands[0],
            SessionCommand::SetProperty { name, value } if name == "af" && value.contains("dynaudnorm=f=150")
        ));
    }

    #[test]
    fn a_slider_burst_inside_the_window_coalesces_until_released() {
        let mut applier = AvApplier::new();
        let mut params = AvParams::default();
        let caps = Capabilities::unknown();
        // The first value establishes the graph, as the panel's first paint
        // does: the three chain options, sent once.
        assert_eq!(applier.plan_effects_at(&params, 2, &caps, None, 0, true).len(), 3);
        for (index, tick) in [10_i64, 20, 30].into_iter().enumerate() {
            params.audio_effects = super::super::filters::with_preset(
                &params.audio_effects,
                if index % 2 == 0 { "rock" } else { "pop" },
            );
            let commands = applier.plan_effects_at(&params, 2, &caps, None, tick, false);
            assert!(commands.is_empty(), "tick {tick} coalesced");
            assert!(applier.has_pending_effects());
        }
        let commands = applier.plan_effects_at(&params, 2, &caps, None, 40, true);
        assert!(!commands.is_empty(), "the release flush sends the last value");
        assert!(!applier.has_pending_effects());
    }

    #[test]
    fn delays_are_seconds_and_only_sent_when_they_change() {
        let mut applier = AvApplier::new();
        let mut params = AvParams::default();
        assert_eq!(
            applier.plan_audio_delay(&params),
            Some(SessionCommand::SetProperty {
                name: "audio-delay".to_owned(),
                value: "0.0".to_owned()
            })
        );
        assert_eq!(applier.plan_audio_delay(&params), None);
        params.audio_delay_ms = 50;
        assert_eq!(
            applier.plan_audio_delay(&params),
            Some(SessionCommand::SetProperty {
                name: "audio-delay".to_owned(),
                value: "0.05".to_owned()
            })
        );
        params.subtitle_delay_ms = -300_000;
        assert_eq!(
            applier.plan_subtitle_delay(&params).expect("a change").describe(),
            "set sub-delay -300.0"
        );
    }

    #[test]
    fn commands_run_through_the_sessions_own_methods() {
        let (backend, session) = session();
        let commands = vec![
            SessionCommand::SelectTrack {
                kind: TrackKind::Audio,
                id: Some(2),
            },
            SessionCommand::SetVolumePercent(120.0),
            SessionCommand::SetVolumeMax(200),
            SessionCommand::SetMuted(true),
            SessionCommand::SetProperty {
                name: "audio-delay".to_owned(),
                value: "0.05".to_owned(),
            },
            SessionCommand::RunCommand(vec!["audio-add".to_owned(), "/tmp/b.ac3".to_owned()]),
        ];
        let ran = apply_to_session(&session, &commands).expect("all commands");
        assert_eq!(ran.len(), 6);
        assert_eq!(
            backend.custom_property_calls(),
            vec![("audio-delay".to_owned(), "0.05".to_owned())]
        );
        assert_eq!(
            backend.custom_command_calls(),
            vec![vec!["audio-add".to_owned(), "/tmp/b.ac3".to_owned()]]
        );
        assert!(backend.calls().iter().any(|call| matches!(
            call,
            crate::engine::BackendCall::Track {
                kind: TrackKind::Audio,
                id: Some(2)
            }
        )));
        session.close();
    }

    #[test]
    fn an_encoding_change_reloads_only_a_subtitle_that_is_showing() {
        let mut applier = AvApplier::new();
        let mut params = AvParams::default();
        params.subtitle_encoding = "GB18030".to_owned();

        // Subtitles off: the codepage is set, and mpv is never asked to
        // reload a subtitle it does not have (it would refuse the command).
        assert_eq!(
            applier.plan_encoding(&params, false),
            vec![SessionCommand::SetProperty {
                name: "sub-codepage".to_owned(),
                value: "GB18030".to_owned(),
            }]
        );
        // Nothing changed: nothing is sent at all.
        assert!(applier.plan_encoding(&params, true).is_empty());

        // A subtitle is showing: codepage, then the reload that applies it.
        params.subtitle_encoding = "UTF-8".to_owned();
        assert_eq!(
            applier
                .plan_encoding(&params, true)
                .iter()
                .map(SessionCommand::describe)
                .collect::<Vec<_>>(),
            vec!["set sub-codepage UTF-8".to_owned(), "sub-reload".to_owned()]
        );
    }

    #[test]
    fn a_channel_mode_change_keeps_the_room_filter_out_when_sofalizer_is_missing() {
        let mut applier = AvApplier::new();
        let mut params = AvParams::default();
        params.audio_channel_mode = AudioChannelMode::Headphones;
        let caps = Capabilities {
            sofalizer: false,
            room_file: None,
            ..Capabilities::unknown()
        };
        let commands = applier.plan_chain(&params, 6, &caps, None);
        let af = commands.iter().find_map(|command| match command {
            SessionCommand::SetProperty { name, value } if name == "af" => Some(value.clone()),
            _ => None,
        });
        assert_eq!(af.as_deref(), Some(""), "the plain mix, never silence");
        let chain = audio_chain(
            AudioChannelMode::Headphones,
            6,
            Some(&params.audio_effects),
            &caps,
            None,
        );
        assert!(chain.headphones_degraded);
        assert!(!chain.af.contains("sofalizer"));
    }
}
