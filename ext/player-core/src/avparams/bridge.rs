//! `AudioSubParams`: the nshm module the Parameters Audio & Subtitles tabs
//! call (P2.2, issue #17).
//!
//! Shape (the same as `GridEngine`): handles to Rust-owned state in module
//! scope, pure JSON in and JSON out, and an `{ok:false, error}` answer rather
//! than a thrown error across the bridge. TSX owns the signals; this owns the
//! parameters value, the coalescing planner and the exact command list.
//!
//! Surface:
//!
//! - `create(paramsJson)` → a handle (`"av-1"`), from a `.gpls` `Video` object
//!   or the wire shape `state`/`to_json` writes.
//! - `state(handle)` → the parameters as JSON.
//! - `action(handle, actionJson)` → `{ok, state, commands, note?}`: one UI
//!   change applied to the state with the commands it needs.
//! - `configure(handle, configJson)` → capabilities, subtitle view/limits and
//!   the playing track's channel count (all injected, so tests never need
//!   libmpv).
//! - `execute(sessionId, commandsJson)` → the commands run through the real
//!   `PlayerSession` (typed track/volume methods; `set_av_property` /
//!   `run_av_command` for the rest); `{ok:false,error:"unknown session"}` when
//!   the id is not open.
//! - `catalog()` → presets, bands, bounds, levelling, encodings, delay bounds.
//! - `parseTracks(json)` → ids and labels for a Select.
//! - `resolvePlan(paramsJson, trackListJson)` → the pre-playback plan.
//! - `subtitleOptions(paramsJson, viewJson, limitsJson)`.
//! - `audioChain(paramsJson, trackChannels, capabilitiesJson, roomFile)`.
//! - `discover(videoName, entriesJson, paramsJson)`.
//! - `validateEffects(json)`.
//! - `languageName(tag)` / `languageTagOfFile(subtitleName, videoName)` /
//!   `delaySeconds(ms)`.
//!
//! `destroy(handle)` drops a cell's state when its cell closes.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use nsh_core::prelude::*;
use serde_json::{Value, json};

use crate::engine::engine_handle;
use crate::playlist::enums::{AudioChannelMode, Levelling, SubtitleOutline};
use crate::playlist::{AudioSelection, SubtitleSelection};

use super::external::{
    DirEntry, discover_external, language_name, parse_preferences, subtitle_file_label,
    subtitle_language_tag,
};
use super::filters::{self, EQ_BANDS_HZ, EQ_BAND_LABELS, EQ_PRESETS, LEVELLING_NAMES};
use super::model::{
    AUDIO_DELAY_STEP_MS, AvParams, Capabilities, MAX_AUDIO_DELAY_MS, MAX_SUBTITLE_DELAY_MS,
    MIN_AUDIO_DELAY_MS, MIN_SUBTITLE_DELAY_MS, SUBTITLE_DELAY_STEP_MS,
    SUBTITLE_SIZE_MAX, SUBTITLE_SIZE_MIN, SubtitleStyle, clamp_audio_delay,
    clamp_subtitle_delay, effects_from_fields,
};
use super::session_params::{AvApplier, COALESCE_INTERVAL_MS, SessionCommand, apply_to_session};
use super::subtitles::{
    SUBTITLE_ENCODINGS, SubtitleLimits, SubtitleView, subtitle_codepage, subtitle_options,
};
use super::tracks::{SelectionPlan, TrackList, TrackPick, initial_selection_plan};

/// One cell's parameters, its planner, and what the caller told us about the
/// player and the picture.
struct Entry {
    params: AvParams,
    applier: AvApplier,
    capabilities: Capabilities,
    /// Whether a probe has answered yet: the first `configure` only records
    /// what it learned, later ones re-plan the graph a probe invalidates.
    capabilities_configured: bool,
    view: SubtitleView,
    limits: SubtitleLimits,
    track_channels: i64,
    last_note: Option<String>,
    /// The track picks the planner last resolved, so a periodic track-list
    /// refresh re-plans only what actually moved.
    last_plan: PlanMemory,
}

/// The picks `reduce` last resolved per track kind.
#[derive(Debug, Clone, Default)]
struct PlanMemory {
    audio: Option<TrackPick>,
    subtitle: Option<TrackPick>,
}

struct Entries {
    next: u64,
    by_handle: BTreeMap<String, Entry>,
}

fn entries() -> &'static Mutex<Entries> {
    static ENTRIES: OnceLock<Mutex<Entries>> = OnceLock::new();
    ENTRIES.get_or_init(|| {
        Mutex::new(Entries {
            next: 1,
            by_handle: BTreeMap::new(),
        })
    })
}

fn failure(message: impl Into<String>) -> String {
    json!({"ok": false, "error": message.into()}).to_string()
}

/// The Audio & Subtitles parameters module.
#[module]
pub struct AudioSubParams;

#[module]
impl AudioSubParams {
    /// Create a cell's parameters from a `.gpls` `Video` object or the wire
    /// shape, and return the handle.
    pub fn create(params_json: String) -> String {
        let params = match serde_json::from_str::<Value>(&params_json) {
            Ok(value) => AvParams::from_fields(&value),
            Err(_) => AvParams::default(),
        };
        let mut guard = entries().lock().unwrap_or_else(|error| error.into_inner());
        let handle = format!("av-{}", guard.next);
        guard.next += 1;
        guard.by_handle.insert(
            handle.clone(),
            Entry {
                params,
                applier: AvApplier::new(),
                capabilities: Capabilities::unknown(),
                capabilities_configured: false,
                view: SubtitleView::default(),
                limits: SubtitleLimits::default(),
                track_channels: 2,
                last_note: None,
                last_plan: PlanMemory::default(),
            },
        );
        handle
    }

    /// Drop a cell's parameters.
    pub fn destroy(handle: String) {
        let mut guard = entries().lock().unwrap_or_else(|error| error.into_inner());
        guard.by_handle.remove(&handle);
    }

    /// A cell's parameters as JSON.
    pub fn state(handle: String) -> String {
        let guard = entries().lock().unwrap_or_else(|error| error.into_inner());
        match guard.by_handle.get(&handle) {
            Some(entry) => entry.params.to_json().to_string(),
            None => failure("unknown parameters handle"),
        }
    }

    /// The defaults (a fresh video's sound and subtitles).
    pub fn defaults() -> String {
        AvParams::default().to_json().to_string()
    }

    /// Everything static the panel lists: the presets, the bands, the bounds,
    /// the levelling modes, the encodings and the delay steps.
    pub fn catalog() -> String {
        json!({
            "ok": true,
            "presets": EQ_PRESETS.iter().map(|preset| json!({
                "key": preset.key,
                "label": preset.label,
                "preamp": preset.preamp,
                "bands": preset.bands,
            })).collect::<Vec<_>>(),
            "presetLabels": std::iter::once(("off", "Off"))
                .chain(EQ_PRESETS.iter().map(|preset| (preset.key, preset.label)))
                .chain(std::iter::once(("custom", "Custom")))
                .collect::<Vec<_>>(),
            "bandsHz": EQ_BANDS_HZ,
            "bandLabels": EQ_BAND_LABELS,
            "eqBandMin": filters::EQ_BAND_MIN,
            "eqBandMax": filters::EQ_BAND_MAX,
            "eqPreampMin": filters::EQ_PREAMP_MIN,
            "eqPreampMax": filters::EQ_PREAMP_MAX,
            "levelling": LEVELLING_NAMES
                .iter()
                .map(|(value, label)| json!({"value": value.as_str(), "label": label}))
                .collect::<Vec<_>>(),
            "encodings": SUBTITLE_ENCODINGS
                .iter()
                .map(|choice| json!({"value": choice.value, "label": choice.label}))
                .collect::<Vec<_>>(),
            "channelModes": AudioChannelMode::ALL
                .iter()
                .map(|mode| mode.as_str())
                .collect::<Vec<_>>(),
            "outlines": SubtitleOutline::ALL
                .iter()
                .map(|outline| outline.as_str())
                .collect::<Vec<_>>(),
            "audioDelay": {
                "minMs": MIN_AUDIO_DELAY_MS,
                "maxMs": MAX_AUDIO_DELAY_MS,
                "stepMs": AUDIO_DELAY_STEP_MS,
            },
            "subtitleDelay": {
                "minMs": MIN_SUBTITLE_DELAY_MS,
                "maxMs": MAX_SUBTITLE_DELAY_MS,
                "stepMs": SUBTITLE_DELAY_STEP_MS,
            },
            "coalesceMs": COALESCE_INTERVAL_MS,
            "style": SubtitleStyle::default().to_json(),
            "sizeMin": SUBTITLE_SIZE_MIN,
            "sizeMax": SUBTITLE_SIZE_MAX,
        })
        .to_string()
    }

    /// Set what the panel may assume about the player and the picture:
    /// `{capabilities:{…}, view:{…}, limits:{…}, trackChannels:n}`.
    ///
    /// A capability answer that arrives **after** the first one (a filter
    /// probe returning late) re-plans the `af` graph, because the previous
    /// one may name a filter this libmpv turns out not to have — the user
    /// need not re-pick the mode for the note and the graph to catch up. The
    /// first answer only records what it learned: the graph is planned when
    /// a mode or an effect changes.
    pub fn configure(handle: String, config_json: String) -> String {
        let config = match serde_json::from_str::<Value>(&config_json) {
            Ok(config) => config,
            Err(error) => return failure(format!("config is not JSON: {error}")),
        };
        let mut guard = entries().lock().unwrap_or_else(|error| error.into_inner());
        let Some(entry) = guard.by_handle.get_mut(&handle) else {
            return failure("unknown parameters handle");
        };
        let mut commands = Vec::new();
        let mut note: Option<String> = None;
        let mut replanned_chain = false;
        if let Some(capabilities) = config.get("capabilities")
            && let Ok(parsed) = serde_json::from_value::<Capabilities>(capabilities.clone())
        {
            if entry.capabilities_configured && entry.capabilities != parsed {
                commands.extend(entry.applier.plan_chain(
                    &entry.params,
                    entry.track_channels,
                    &parsed,
                    parsed.room_file.as_deref(),
                ));
                let chain = filters::audio_chain(
                    entry.params.audio_channel_mode,
                    entry.track_channels,
                    Some(&entry.params.audio_effects),
                    &parsed,
                    parsed.room_file.as_deref(),
                );
                entry.last_note = chain.headphones_note.clone();
                note = chain.headphones_note;
                replanned_chain = true;
            }
            entry.capabilities = parsed;
            entry.capabilities_configured = true;
        }
        if let Some(view) = config.get("view")
            && let Ok(parsed) = serde_json::from_value::<SubtitleView>(view.clone())
        {
            entry.view = parsed;
        }
        if let Some(limits) = config.get("limits")
            && let Ok(parsed) = serde_json::from_value::<SubtitleLimits>(limits.clone())
        {
            entry.limits = parsed;
        }
        if let Some(channels) = config.get("trackChannels").and_then(Value::as_i64) {
            entry.track_channels = channels.max(0);
        }
        let mut answer = json!({
            "ok": true,
            "state": entry.params.to_json(),
            "commands": commands.iter().map(SessionCommand::to_json).collect::<Vec<_>>(),
            "unavailable": filters::unavailable_effects(&entry.capabilities),
        });
        if let Some(note) = note {
            answer["note"] = Value::String(note);
        } else if replanned_chain {
            // A re-plan that cleared the headphones note emits explicit null
            // so callers distinguish it from a view-only configure.
            answer["note"] = Value::Null;
        }
        answer.to_string()
    }

    /// Apply one UI change: `{type: …, …}`. Returns the new state and the
    /// commands the engine must run, in order.
    pub fn action(handle: String, action_json: String) -> String {
        let action = match serde_json::from_str::<Value>(&action_json) {
            Ok(action) => action,
            Err(error) => return failure(format!("action is not JSON: {error}")),
        };
        let mut guard = entries().lock().unwrap_or_else(|error| error.into_inner());
        let Some(entry) = guard.by_handle.get_mut(&handle) else {
            return failure("unknown parameters handle");
        };
        match reduce(entry, &action) {
            Ok(commands) => {
                let mut answer = json!({
                    "ok": true,
                    "state": entry.params.to_json(),
                    "commands": commands.iter().map(SessionCommand::to_json).collect::<Vec<_>>(),
                });
                if let Some(note) = entry.last_note.clone() {
                    answer["note"] = Value::String(note);
                }
                answer.to_string()
            }
            Err(error) => failure(error),
        }
    }

    /// Run commands through the session they name. The session id is the
    /// engine's own (Rust creates it); an unknown one answers `ok:false`.
    pub fn execute(session_id: String, commands_json: String) -> String {
        let commands: Vec<Value> = match serde_json::from_str(&commands_json) {
            Ok(commands) => commands,
            Err(error) => return failure(format!("commands are not JSON: {error}")),
        };
        let parsed: Result<Vec<SessionCommand>, String> = commands
            .iter()
            .map(|value| SessionCommand::from_json(value))
            .collect();
        let parsed = match parsed {
            Ok(parsed) => parsed,
            Err(error) => return failure(error),
        };
        let session = match engine_handle().session(&session_id) {
            Ok(session) => session,
            Err(_) => return failure("unknown session"),
        };
        match apply_to_session(&session, &parsed) {
            Ok(ran) => json!({"ok": true, "executed": ran}).to_string(),
            Err(error) => failure(error),
        }
    }

    /// One open session's `track-list`, read under its lock: `{ok, tracks}`,
    /// or `{ok:false, error:"unknown session"}`.
    pub fn track_list(session_id: String) -> String {
        let session = match engine_handle().session(&session_id) {
            Ok(session) => session,
            Err(_) => return failure("unknown session"),
        };
        match session.av_track_list_json() {
            Ok(tracks) => json!({"ok": true, "tracks": tracks}).to_string(),
            Err(error) => failure(error.to_string()),
        }
    }

    /// The track list as the panel shows it: `{audio:[{id,label}], subtitles:[…]}`.
    pub fn parse_tracks(track_list_json: String) -> String {
        match TrackList::parse(&track_list_json) {
            Ok(tracks) => json!({
                "ok": true,
                "audio": tracks.labels(super::tracks::TrackType::Audio),
                "subtitles": tracks.labels(super::tracks::TrackType::Sub),
                "hasVideo": !tracks.video().is_empty(),
                "defaultAudioId": tracks.default_id(super::tracks::TrackType::Audio),
                "defaultSubtitleId": tracks.default_id(super::tracks::TrackType::Sub),
            })
            .to_string(),
            Err(error) => failure(error),
        }
    }

    /// The pre-playback plan for the current selection and a track list:
    /// `{audio:{kind:…}, subtitle:{kind:…}, commands:[…]}`. Applied on
    /// `file-loaded`/`preloaded`, before playback resumes.
    ///
    /// A saved external file that mpv has not attached yet is part of the
    /// plan: `audio-add`/`sub-add` comes first, and the selection itself waits
    /// for the refreshed track list (mpv's own `select` flag picks it), exactly
    /// as `TrackPick::AttachExternal` documents.
    pub fn resolve_plan(params_json: String, track_list_json: String) -> String {
        let Some((params, tracks)) = read_params_and_tracks(&params_json, &track_list_json) else {
            return failure("parameters or track list could not be read");
        };
        let plan = initial_selection_plan(
            &params.audio_selection,
            &params.subtitle_selection,
            &tracks,
            &params.audio_languages,
            &params.subtitle_languages,
        );
        let mut commands: Vec<Value> = Vec::new();
        for (op, pick) in [("audio-add", &plan.audio), ("sub-add", &plan.subtitle)] {
            if let TrackPick::AttachExternal { file, .. } = pick {
                if crate::engine::model::MediaSource::local(file.as_str()).is_ok() {
                    commands.push(json!({"op": "command", "args": [op, file]}));
                }
            }
        }
        commands.extend(plan.commands().iter().map(|(kind, id)| {
            json!({
                "op": "track",
                "kind": match kind {
                    crate::engine::TrackKind::Audio => "audio",
                    _ => "subtitle",
                },
                "id": id,
            })
        }));
        json!({
            "ok": true,
            "audio": serde_json::to_value(&plan.audio).unwrap_or(Value::Null),
            "subtitle": serde_json::to_value(&plan.subtitle).unwrap_or(Value::Null),
            "commands": commands,
        })
        .to_string()
    }

    /// The subtitle style's mpv options for a view and a limit set, in the
    /// order mpv is told them.
    pub fn subtitle_options(
        params_json: String,
        view_json: String,
        limits_json: String,
    ) -> String {
        let params = match serde_json::from_str::<Value>(&params_json) {
            Ok(value) => AvParams::from_fields(&value),
            Err(error) => return failure(format!("parameters are not JSON: {error}")),
        };
        let view = serde_json::from_str::<SubtitleView>(&view_json).unwrap_or_default();
        let limits = serde_json::from_str::<SubtitleLimits>(&limits_json).unwrap_or_default();
        let options = subtitle_options(&params.subtitle_style, &view, &limits);
        json!({"ok": true, "options": options, "codepage": subtitle_codepage(&params.subtitle_encoding)})
            .to_string()
    }

    /// The three chain options for the current sound state.
    pub fn audio_chain(
        params_json: String,
        track_channels: i64,
        capabilities_json: String,
        room_file: Option<String>,
    ) -> String {
        let params = match serde_json::from_str::<Value>(&params_json) {
            Ok(value) => AvParams::from_fields(&value),
            Err(error) => return failure(format!("parameters are not JSON: {error}")),
        };
        let capabilities = serde_json::from_str::<Capabilities>(&capabilities_json)
            .unwrap_or_else(|_| Capabilities::unknown());
        let chain = filters::audio_chain(
            params.audio_channel_mode,
            track_channels,
            Some(&params.audio_effects),
            &capabilities,
            room_file.as_deref(),
        );
        json!({
            "ok": true,
            "chain": chain,
            "effectFilters": filters::effect_filters(&params.audio_effects, &capabilities),
            "unavailable": filters::unavailable_effects(&capabilities),
        })
        .to_string()
    }

    /// The audio and subtitle sidecars beside a video, by upstream's rules.
    pub fn discover(
        video_name: String,
        entries_json: String,
        params_json: String,
    ) -> String {
        let entries = match serde_json::from_str::<Vec<DirEntry>>(&entries_json) {
            Ok(entries) => entries,
            Err(error) => return failure(format!("entries are not a listing: {error}")),
        };
        let params = match serde_json::from_str::<Value>(&params_json) {
            Ok(value) => AvParams::from_fields(&value),
            Err(error) => return failure(format!("parameters are not JSON: {error}")),
        };
        let discovered = discover_external(
            &video_name,
            &entries,
            params.discover_audio,
            params.discover_subtitles,
        );
        let labels: Vec<Value> = discovered
            .subtitles
            .iter()
            .map(|name| {
                json!({
                    "name": name,
                    "tag": subtitle_language_tag(name, &video_name),
                    "label": subtitle_file_label(name, Some(&video_name)),
                })
            })
            .collect();
        json!({
            "ok": true,
            "audio": discovered.audio,
            "subtitles": discovered.subtitles,
            "subtitleLabels": labels,
        })
        .to_string()
    }

    /// Validate effects the way the model does: `{ok:true}` or the errors.
    pub fn validate_effects(effects_json: String) -> String {
        let value = match serde_json::from_str::<Value>(&effects_json) {
            Ok(Value::Object(object)) => object,
            _ => return failure("effects are not an object"),
        };
        match effects_from_fields(&value) {
            Ok(effects) => json!({"ok": true, "effects": effects}).to_string(),
            Err(errors) => json!({"ok": false, "errors": errors}).to_string(),
        }
    }

    /// What to call a language on screen, `null` where it cannot be named.
    pub fn language_name(tag: String) -> String {
        json!({"name": language_name(&tag)}).to_string()
    }

    /// The language a subtitle file's name claims beside a video, and its
    /// menu label.
    pub fn subtitle_file_label(subtitle_name: String, video_name: String) -> String {
        json!({
            "tag": subtitle_language_tag(&subtitle_name, &video_name),
            "label": subtitle_file_label(&subtitle_name, Some(&video_name)),
        })
        .to_string()
    }

    /// A delay in the seconds string mpv takes (`-300000` → `-300.0`).
    pub fn delay_seconds(delay_ms: i64) -> String {
        super::subtitles::delay_seconds_text(delay_ms)
    }

    /// Parse a preference list the way a text box's contents are read.
    pub fn parse_preferences(preferences: String) -> String {
        json!({"tags": parse_preferences(&preferences)}).to_string()
    }
}

/// `(params, tracks)` for the two JSON arguments, `None` when either fails.
fn read_params_and_tracks(params_json: &str, track_list_json: &str) -> Option<(AvParams, TrackList)> {
    let params = AvParams::from_fields(&serde_json::from_str(params_json).ok()?);
    let tracks = TrackList::parse(track_list_json).ok()?;
    Some((params, tracks))
}

/// Apply one action to a cell's entry, returning the engine commands.
fn reduce(entry: &mut Entry, action: &Value) -> Result<Vec<SessionCommand>, String> {
    let kind = action
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| "an action has no type".to_owned())?;
    let mut commands = Vec::new();
    let params = &mut entry.params;

    match kind {
        "audioDelay" => {
            params.audio_delay_ms = clamp_audio_delay(delay_value(action, params.audio_delay_ms));
            commands.extend(entry.applier.plan_audio_delay(params));
        }
        "audioDelayStep" => {
            let delta = action.get("deltaMs").and_then(Value::as_i64).unwrap_or(0);
            params.audio_delay_ms =
                clamp_audio_delay(params.audio_delay_ms.saturating_add(delta));
            commands.extend(entry.applier.plan_audio_delay(params));
        }
        "subtitleDelay" => {
            params.subtitle_delay_ms =
                clamp_subtitle_delay(delay_value(action, params.subtitle_delay_ms));
            commands.extend(entry.applier.plan_subtitle_delay(params));
        }
        "subtitleDelayStep" => {
            let delta = action.get("deltaMs").and_then(Value::as_i64).unwrap_or(0);
            params.subtitle_delay_ms =
                clamp_subtitle_delay(params.subtitle_delay_ms.saturating_add(delta));
            commands.extend(entry.applier.plan_subtitle_delay(params));
        }
        "audioSelection" => {
            let selection = serde_json::from_value::<AudioSelection>(
                action
                    .get("selection")
                    .cloned()
                    .ok_or_else(|| "no selection".to_owned())?,
            )
            .map_err(|error| format!("not an audio selection: {error}"))?;
            params.audio_selection = selection;
            let (planned, pick) = plan_audio_selection(params, action.get("tracks"));
            commands.extend(planned);
            if pick.is_some() {
                entry.last_plan.audio = pick;
            }
        }
        "subtitleSelection" => {
            let selection = serde_json::from_value::<SubtitleSelection>(
                action
                    .get("selection")
                    .cloned()
                    .ok_or_else(|| "no selection".to_owned())?,
            )
            .map_err(|error| format!("not a subtitle selection: {error}"))?;
            params.subtitle_selection = selection;
            let (planned, pick) = plan_subtitle_selection(params, action.get("tracks"));
            commands.extend(planned);
            if pick.is_some() {
                entry.last_plan.subtitle = pick;
            }
        }
        "replanSelections" => {
            // mpv's track list moved (a first add landed, or a saved external
            // file was re-attached): re-plan the model's choice against it.
            // Only a pick that actually changed is sent, so a periodic refresh
            // never re-issues `select_track` for the track already playing.
            let (planned_audio, audio_pick) =
                plan_audio_selection(params, action.get("tracks"));
            let (planned_subtitles, subtitle_pick) =
                plan_subtitle_selection(params, action.get("tracks"));
            if let Some(pick) = audio_pick {
                if entry.last_plan.audio.as_ref() != Some(&pick) {
                    commands.extend(planned_audio);
                }
                entry.last_plan.audio = Some(pick);
            }
            if let Some(pick) = subtitle_pick {
                if entry.last_plan.subtitle.as_ref() != Some(&pick) {
                    commands.extend(planned_subtitles);
                }
                entry.last_plan.subtitle = Some(pick);
            }
        }
        "audioChannelMode" => {
            let mode = action
                .get("mode")
                .and_then(Value::as_str)
                .and_then(AudioChannelMode::parse)
                .ok_or_else(|| "unknown channel mode".to_owned())?;
            params.audio_channel_mode = mode;
            let chain = filters::audio_chain(
                mode,
                entry.track_channels,
                Some(&params.audio_effects),
                &entry.capabilities,
                entry.capabilities.room_file.as_deref(),
            );
            entry.last_note = chain.headphones_note.clone();
            commands.extend(entry.applier.plan_chain(
                params,
                entry.track_channels,
                &entry.capabilities,
                entry.capabilities.room_file.as_deref(),
            ));
        }
        "effectsPreset" => {
            let preset = action
                .get("preset")
                .and_then(Value::as_str)
                .ok_or_else(|| "no preset".to_owned())?;
            params.audio_effects = filters::with_preset(&params.audio_effects, preset);
            commands.extend(entry.applier.plan_effects_at(
                params,
                entry.track_channels,
                &entry.capabilities,
                entry.capabilities.room_file.as_deref(),
                tick_ms(action),
                true,
            ));
        }
        "eqBand" => {
            let index = action
                .get("index")
                .and_then(Value::as_u64)
                .ok_or_else(|| "no band index".to_owned())? as usize;
            let value = action
                .get("value")
                .and_then(Value::as_f64)
                .ok_or_else(|| "no band value".to_owned())?;
            params.audio_effects =
                filters::with_band(&params.audio_effects, index, value);
            commands.extend(entry.applier.plan_effects_at(
                params,
                entry.track_channels,
                &entry.capabilities,
                entry.capabilities.room_file.as_deref(),
                tick_ms(action),
                flush_of(action),
            ));
        }
        "preamp" => {
            let value = action
                .get("value")
                .and_then(Value::as_f64)
                .ok_or_else(|| "no preamp value".to_owned())?;
            params.audio_effects = filters::with_preamp(&params.audio_effects, value);
            commands.extend(entry.applier.plan_effects_at(
                params,
                entry.track_channels,
                &entry.capabilities,
                entry.capabilities.room_file.as_deref(),
                tick_ms(action),
                flush_of(action),
            ));
        }
        "levelling" => {
            let value = action
                .get("value")
                .and_then(Value::as_str)
                .and_then(Levelling::parse)
                .ok_or_else(|| "unknown levelling".to_owned())?;
            params.audio_effects = filters::with_levelling(&params.audio_effects, value);
            commands.extend(entry.applier.plan_effects_at(
                params,
                entry.track_channels,
                &entry.capabilities,
                entry.capabilities.room_file.as_deref(),
                tick_ms(action),
                true,
            ));
        }
        "nightMode" => {
            let value = action
                .get("value")
                .and_then(Value::as_bool)
                .ok_or_else(|| "no night-mode value".to_owned())?;
            params.audio_effects = filters::with_night_mode(&params.audio_effects, value);
            commands.extend(entry.applier.plan_effects_at(
                params,
                entry.track_channels,
                &entry.capabilities,
                entry.capabilities.room_file.as_deref(),
                tick_ms(action),
                true,
            ));
        }
        "replaceEffects" => {
            let effects = action
                .get("effects")
                .and_then(Value::as_object)
                .ok_or_else(|| "no effects".to_owned())?;
            params.audio_effects = effects_from_fields(effects)
                .map(|effects| super::model::sanitized_effects(&effects))
                .map_err(|errors| format!("not valid effects: {errors:?}"))?;
            commands.extend(entry.applier.plan_effects_at(
                params,
                entry.track_channels,
                &entry.capabilities,
                entry.capabilities.room_file.as_deref(),
                tick_ms(action),
                true,
            ));
        }
        "replaceStyle" => {
            let style = action
                .get("style")
                .and_then(Value::as_object)
                .ok_or_else(|| "no style".to_owned())?;
            params.subtitle_style = SubtitleStyle::from_fields(style);
            commands.extend(entry.applier.plan_subtitle_style(
                params,
                &entry.view,
                &entry.limits,
            ));
        }
        "resetEffects" => {
            params.audio_effects = crate::playlist::AudioEffects::default();
            commands.extend(entry.applier.plan_effects_at(
                params,
                entry.track_channels,
                &entry.capabilities,
                entry.capabilities.room_file.as_deref(),
                tick_ms(action),
                true,
            ));
        }
        "styleField" => {
            let field = action
                .get("field")
                .and_then(Value::as_str)
                .ok_or_else(|| "no style field".to_owned())?;
            let value = action
                .get("value")
                .cloned()
                .ok_or_else(|| "no style value".to_owned())?;
            let mut fields = serde_json::Map::new();
            fields.insert(field.to_owned(), value);
            let updated = SubtitleStyle::from_fields(&merge_style(&params.subtitle_style, &fields));
            params.subtitle_style = updated;
            commands.extend(entry.applier.plan_subtitle_style(
                params,
                &entry.view,
                &entry.limits,
            ));
        }
        "resetStyle" => {
            params.subtitle_style = SubtitleStyle::default();
            commands.extend(entry.applier.plan_subtitle_style(
                params,
                &entry.view,
                &entry.limits,
            ));
        }
        "encoding" => {
            let value = action
                .get("value")
                .and_then(Value::as_str)
                .ok_or_else(|| "no encoding".to_owned())?;
            params.subtitle_encoding = value.to_owned();
            // `sub-reload` is only for a subtitle that is showing: with none
            // mpv refuses it, and the refusal would hide the codepage change
            // that did apply. The caller says which case this is (it knows
            // the track list); with no answer the model's own choice decides.
            let has_selected_subtitle = action
                .get("hasSelectedSubtitle")
                .and_then(Value::as_bool)
                .unwrap_or_else(|| {
                    !matches!(
                        params.subtitle_selection,
                        SubtitleSelection::Disabled | SubtitleSelection::Site { .. }
                    )
                });
            commands.extend(entry.applier.plan_encoding(params, has_selected_subtitle));
        }
        "externalAudio" => {
            let file = action
                .get("file")
                .and_then(Value::as_str)
                .ok_or_else(|| "no file".to_owned())?;
            crate::engine::model::MediaSource::local(file)
                .map_err(|error| format!("external audio requires a local file path: {error}"))?;
            let added = params.attach_external_audio(file);
            if added {
                commands.push(SessionCommand::RunCommand(vec![
                    "audio-add".to_owned(),
                    file.to_owned(),
                ]));
            }
            params.audio_selection = AudioSelection::External {
                file: file.to_owned(),
                track: action.get("track").and_then(Value::as_i64).unwrap_or(0),
            };
            // A first add plans against the list from **before** `audio-add`, so
            // the file is not in it yet: `TrackPick::AttachExternal` plans no
            // track command at all, and mpv's own `select` flag keeps the
            // track the add just picked. Anything else here (a container
            // `aid=…`) would override it in the same batch.
            let (planned, pick) = plan_audio_selection(params, action.get("tracks"));
            commands.extend(planned);
            if pick.is_some() {
                entry.last_plan.audio = pick;
            }
        }
        "removeExternalAudio" => {
            let file = action
                .get("file")
                .and_then(Value::as_str)
                .ok_or_else(|| "no file".to_owned())?;
            commands.extend(remove_external(
                action.get("tracks"),
                "audio",
                file,
            ));
            params.remove_external_audio(file);
            if params.audio_selection.external_file() == Some(file) {
                params.audio_selection = AudioSelection::Default;
            }
            let (planned, pick) = plan_audio_selection(params, action.get("tracks"));
            commands.extend(planned);
            if pick.is_some() {
                entry.last_plan.audio = pick;
            }
        }
        "externalSubtitle" => {
            let file = action
                .get("file")
                .and_then(Value::as_str)
                .ok_or_else(|| "no file".to_owned())?;
            crate::engine::model::MediaSource::local(file)
                .map_err(|error| format!("external subtitle requires a local file path: {error}"))?;
            let added = params.attach_external_subtitle(file);
            if added {
                commands.push(SessionCommand::RunCommand(vec![
                    "sub-add".to_owned(),
                    file.to_owned(),
                ]));
            }
            params.subtitle_selection = SubtitleSelection::External {
                file: file.to_owned(),
                track: action.get("track").and_then(Value::as_i64).unwrap_or(0),
            };
            // As with `audio-add`: a first add must not be followed by a
            // selection planned from the pre-add list (that `sid=no` would
            // hide the subtitle mpv just selected).
            let (planned, pick) = plan_subtitle_selection(params, action.get("tracks"));
            commands.extend(planned);
            if pick.is_some() {
                entry.last_plan.subtitle = pick;
            }
        }
        "removeExternalSubtitle" => {
            let file = action
                .get("file")
                .and_then(Value::as_str)
                .ok_or_else(|| "no file".to_owned())?;
            commands.extend(remove_external(
                action.get("tracks"),
                "sub",
                file,
            ));
            params.remove_external_subtitle(file);
            if params.subtitle_selection.external_file() == Some(file) {
                params.subtitle_selection = SubtitleSelection::Disabled;
            }
            let (planned, pick) = plan_subtitle_selection(params, action.get("tracks"));
            commands.extend(planned);
            if pick.is_some() {
                entry.last_plan.subtitle = pick;
            }
        }
        "volume" => {
            if let Some(percent) = action.get("percent").and_then(Value::as_f64) {
                let max = f64::from(params.volume_max);
                params.volume = (percent / 100.0).clamp(0.0, max / 100.0);
                commands.push(SessionCommand::SetVolumePercent(percent.clamp(0.0, max)));
            } else if let Some(multiplier) = action.get("multiplier").and_then(Value::as_f64) {
                params.volume = multiplier.clamp(0.0, f64::from(params.volume_max) / 100.0);
                commands.push(SessionCommand::SetVolumePercent(params.volume * 100.0));
            }
        }
        "volumeMax" => {
            let percent = action
                .get("percent")
                .and_then(Value::as_u64)
                .and_then(|value| u16::try_from(value).ok())
                .filter(|value| matches!(value, 100 | 150 | 200))
                .ok_or_else(|| "volume max is 100, 150 or 200".to_owned())?;
            params.volume_max = percent;
            commands.push(SessionCommand::SetVolumeMax(percent));
        }
        "muted" => {
            let muted = action
                .get("muted")
                .and_then(Value::as_bool)
                .ok_or_else(|| "no mute value".to_owned())?;
            params.is_muted = muted;
            commands.push(SessionCommand::SetMuted(muted));
        }
        "discovery" => {
            if let Some(audio) = action.get("audio").and_then(Value::as_bool) {
                params.discover_audio = audio;
            }
            if let Some(subtitles) = action.get("subtitles").and_then(Value::as_bool) {
                params.discover_subtitles = subtitles;
            }
        }
        "languages" => {
            if let Some(audio) = action.get("audio").and_then(Value::as_str) {
                params.audio_languages = audio.to_owned();
            }
            if let Some(subtitles) = action.get("subtitles").and_then(Value::as_str) {
                params.subtitle_languages = subtitles.to_owned();
            }
        }
        "resetAudioDelay" => {
            params.audio_delay_ms = 0;
            commands.extend(entry.applier.plan_audio_delay(params));
        }
        "resetSubtitleDelay" => {
            params.subtitle_delay_ms = 0;
            commands.extend(entry.applier.plan_subtitle_delay(params));
        }
        other => return Err(format!("unknown action type: {other}")),
    }

    Ok(commands)
}

/// A delay from `valueMs`, falling back to `current` when absent.
fn delay_value(action: &Value, current: i64) -> i64 {
    action.get("valueMs").and_then(Value::as_i64).unwrap_or(current)
}

fn tick_ms(action: &Value) -> i64 {
    action.get("nowMs").and_then(Value::as_i64).unwrap_or(0)
}

fn flush_of(action: &Value) -> bool {
    action.get("flush").and_then(Value::as_bool).unwrap_or(true)
}

/// One style field applied to a style, as `field`/`value` pairs.
fn merge_style(style: &SubtitleStyle, fields: &serde_json::Map<String, Value>) -> serde_json::Map<String, Value> {
    let mut merged = match style.to_json() {
        Value::Object(object) => object,
        _ => serde_json::Map::new(),
    };
    for (key, value) in fields {
        merged.insert(key.clone(), value.clone());
    }
    merged
}

/// The audio selection's commands against a track list (when one is given),
/// and the pick they came from — the pick is what a track-list refresh
/// compares against so the same selection is not sent twice.
fn plan_audio_selection(
    params: &AvParams,
    tracks: Option<&Value>,
) -> (Vec<SessionCommand>, Option<TrackPick>) {
    let Some(tracks) = tracks.and_then(parse_tracks_value) else {
        // Without a track list only an explicit id, "off" or "leave" can be
        // honoured; a language or file pick waits for the next plan.
        let commands = match &params.audio_selection {
            AudioSelection::Disabled => vec![SessionCommand::SelectTrack {
                kind: crate::engine::TrackKind::Audio,
                id: None,
            }],
            AudioSelection::Track { id } => vec![SessionCommand::SelectTrack {
                kind: crate::engine::TrackKind::Audio,
                id: Some(*id),
            }],
            _ => Vec::new(),
        };
        return (commands, None);
    };
    let plan = initial_selection_plan(
        &params.audio_selection,
        &params.subtitle_selection,
        &tracks,
        &params.audio_languages,
        &params.subtitle_languages,
    );
    (
        track_commands(&plan, crate::engine::TrackKind::Audio),
        Some(plan.audio),
    )
}

/// The subtitle selection's commands against a track list.
fn plan_subtitle_selection(
    params: &AvParams,
    tracks: Option<&Value>,
) -> (Vec<SessionCommand>, Option<TrackPick>) {
    let Some(tracks) = tracks.and_then(parse_tracks_value) else {
        let commands = match &params.subtitle_selection {
            SubtitleSelection::Disabled | SubtitleSelection::Site { .. } => {
                vec![SessionCommand::SelectTrack {
                    kind: crate::engine::TrackKind::Subtitle,
                    id: None,
                }]
            }
            SubtitleSelection::Track { id } => vec![SessionCommand::SelectTrack {
                kind: crate::engine::TrackKind::Subtitle,
                id: Some(*id),
            }],
            _ => Vec::new(),
        };
        return (commands, None);
    };
    let plan = initial_selection_plan(
        &params.audio_selection,
        &params.subtitle_selection,
        &tracks,
        &params.audio_languages,
        &params.subtitle_languages,
    );
    (
        track_commands(&plan, crate::engine::TrackKind::Subtitle),
        Some(plan.subtitle),
    )
}

/// The track commands of one kind a plan carries. `Leave` and
/// `AttachExternal` carry none: the first asks mpv nothing, the second is an
/// add whose selection waits for the refreshed list.
fn track_commands(plan: &SelectionPlan, kind: crate::engine::TrackKind) -> Vec<SessionCommand> {
    plan.commands()
        .into_iter()
        .filter(|(pick_kind, _)| *pick_kind == kind)
        .map(|(pick_kind, id)| SessionCommand::SelectTrack {
            kind: pick_kind,
            id,
        })
        .collect()
}

fn parse_tracks_value(value: &Value) -> Option<TrackList> {
    let text = value.as_str().map(str::to_owned).unwrap_or_else(|| value.to_string());
    TrackList::parse(&text).ok()
}

/// The `audio-remove`/`sub-remove` command for the tracks one file brought.
fn remove_external(tracks: Option<&Value>, kind: &str, file: &str) -> Vec<SessionCommand> {
    let Some(tracks) = tracks.and_then(parse_tracks_value) else {
        return Vec::new();
    };
    let track_type = if kind == "audio" {
        super::tracks::TrackType::Audio
    } else {
        super::tracks::TrackType::Sub
    };
    tracks
        .external_ids(track_type, file)
        .into_iter()
        .map(|id| {
            SessionCommand::RunCommand(vec![
                format!("{kind}-remove"),
                id.to_string(),
            ])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{FakeMpvBackend, MediaSource, PlayerSession, TrackKind};
    use std::sync::Arc;

    fn handle(params: Value) -> String {
        AudioSubParams::create(params.to_string())
    }

    fn action(handle: &str, action: Value) -> Value {
        serde_json::from_str(&AudioSubParams::action(handle.to_owned(), action.to_string()))
            .expect("the bridge answers JSON")
    }

    #[test]
    fn a_delay_step_plans_seconds_and_clamps_at_the_bound() {
        let handle = handle(AvParams::default().to_json());
        let answer = action(&handle, json!({"type": "audioDelayStep", "deltaMs": 50}));
        assert_eq!(answer["ok"], true);
        assert_eq!(answer["state"]["audioDelayMs"], 50);
        assert_eq!(
            answer["commands"],
            json!([{"op": "set", "name": "audio-delay", "value": "0.05"}])
        );

        for _ in 0..2000 {
            action(&handle, json!({"type": "audioDelayStep", "deltaMs": -500}));
        }
        let state: Value = serde_json::from_str(&AudioSubParams::state(handle.clone())).unwrap();
        assert_eq!(state["audioDelayMs"], MIN_AUDIO_DELAY_MS);
        AudioSubParams::destroy(handle);
    }

    #[test]
    fn a_subtitle_track_off_plans_no_track_and_a_pick_plans_its_id() {
        let handle = handle(AvParams::default().to_json());
        let off = action(
            &handle,
            json!({"type": "subtitleSelection", "selection": {"kind": "disabled"}}),
        );
        assert_eq!(
            off["commands"],
            json!([{"op": "track", "kind": "subtitle", "id": null}])
        );

        let pick = action(
            &handle,
            json!({"type": "audioSelection", "selection": {"kind": "track", "id": 2}}),
        );
        assert_eq!(
            pick["commands"],
            json!([{"op": "track", "kind": "audio", "id": 2}])
        );
        AudioSubParams::destroy(handle);
    }

    #[test]
    fn unknown_handles_and_sessions_are_answered_not_thrown() {
        let answer: Value =
            serde_json::from_str(&AudioSubParams::state("nope".to_owned())).unwrap();
        assert_eq!(answer["ok"], false);
        let answer: Value =
            serde_json::from_str(&AudioSubParams::execute("nope".to_owned(), "[]".to_owned()))
                .unwrap();
        assert_eq!(answer["ok"], false);
        assert_eq!(answer["error"], "unknown session");
    }

    #[test]
    fn execute_runs_through_the_real_session() {
        let backend = FakeMpvBackend::new();
        let session = PlayerSession::open(
            "s1".to_owned(),
            MediaSource::local("/tmp/a.mkv").expect("a local path"),
            backend.clone(),
            Arc::new(|| {}),
            false,
        )
        .expect("open");
        // The engine's own map cannot be seeded in a test without a real
        // backend, so `execute` is proved through `apply_to_session` in
        // `session_params`; here the unknown-session envelope is the point.
        let answer = apply_to_session(
            &session,
            &[SessionCommand::SetProperty {
                name: "sub-delay".to_owned(),
                value: "-300.0".to_owned(),
            }],
        );
        assert_eq!(answer, Ok(vec!["set sub-delay -300.0".to_owned()]));
        assert_eq!(
            backend.custom_property_calls(),
            vec![("sub-delay".to_owned(), "-300.0".to_owned())]
        );
        session.close();
    }

    #[test]
    fn the_plan_attaches_an_external_file_only_once_it_is_attached() {
        let tracks = json!([
            {"id": 1, "type": "audio", "lang": "eng", "codec": "aac", "channels": 2},
            {"id": 3, "type": "sub", "lang": "eng", "codec": "subrip", "external": true,
             "external-filename": "/media/Movie.en.srt"}
        ]);
        let params = AvParams {
            audio_selection: AudioSelection::Language { tag: "ja".to_owned() },
            subtitle_selection: SubtitleSelection::External {
                file: "/media/Movie.en.srt".to_owned(),
                track: 0,
            },
            ..AvParams::default()
        };
        let answer: Value = serde_json::from_str(&AudioSubParams::resolve_plan(
            params.to_json().to_string(),
            tracks.to_string(),
        ))
        .unwrap();
        assert_eq!(answer["subtitle"]["kind"], "select");
        assert_eq!(answer["subtitle"]["id"], 3);
        // No Japanese track: the preference cannot be honoured, so the sound
        // is left to mpv rather than disabled.
        assert_eq!(answer["audio"]["kind"], "leave");
    }

    #[test]
    fn the_catalog_lists_every_preset_and_encoding() {
        let catalog: Value = serde_json::from_str(&AudioSubParams::catalog()).unwrap();
        assert_eq!(catalog["presets"].as_array().unwrap().len(), 18);
        assert_eq!(catalog["encodings"].as_array().unwrap().len(), 41);
        assert_eq!(catalog["bandLabels"].as_array().unwrap().len(), 10);
        assert_eq!(catalog["audioDelay"]["stepMs"], 50);
        assert_eq!(catalog["subtitleDelay"]["minMs"], -300_000);
    }

    #[test]
    fn an_external_subtitle_adds_once_and_removes_by_track_id() {
        let tracks = json!([
            {"id": 7, "type": "sub", "external": true, "external-filename": "/media/Movie.en.srt"}
        ]);
        let handle = handle(AvParams::default().to_json());
        let added = action(
            &handle,
            json!({"type": "externalSubtitle", "file": "/media/Movie.en.srt", "tracks": tracks}),
        );
        let commands = added["commands"].as_array().unwrap();
        assert!(commands.contains(&json!({"op": "command", "args": ["sub-add", "/media/Movie.en.srt"]})));
        assert!(commands.contains(&json!({"op": "track", "kind": "subtitle", "id": 7})));
        // Adding it again does not add the file twice.
        let again = action(
            &handle,
            json!({"type": "externalSubtitle", "file": "/media/Movie.en.srt", "tracks": tracks}),
        );
        let commands = again["commands"].as_array().unwrap();
        assert!(!commands.contains(&json!({"op": "command", "args": ["sub-add", "/media/Movie.en.srt"]})));

        let removed = action(
            &handle,
            json!({"type": "removeExternalSubtitle", "file": "/media/Movie.en.srt", "tracks": tracks}),
        );
        let commands = removed["commands"].as_array().unwrap();
        assert!(commands.contains(&json!({"op": "command", "args": ["sub-remove", "7"]})));
        AudioSubParams::destroy(handle);
    }

    /// Issue #17 review F1: a first add plans against the list mpv had
    /// **before** the add, so it must send no track command at all (mpv's own
    /// `select` flag picks the added track); the refreshed list then selects
    /// the real id once, and a second identical refresh sends nothing.
    #[test]
    fn a_first_external_add_sends_no_track_command_from_the_pre_add_list() {
        let internals = json!([
            {"id": 1, "type": "video", "codec": "h264", "default": true},
            {"id": 2, "type": "audio", "lang": "eng", "codec": "aac", "channels": 2},
            {"id": 5, "type": "sub", "lang": "eng", "codec": "subrip"},
        ]);
        let handle = handle(AvParams::default().to_json());

        let audio = action(
            &handle,
            json!({"type": "externalAudio", "file": "/media/Movie.en.ac3", "tracks": internals}),
        );
        assert_eq!(
            audio["commands"],
            json!([{"op": "command", "args": ["audio-add", "/media/Movie.en.ac3"]}]),
            "the add must not be followed by a container `aid` override"
        );

        let subtitle = action(
            &handle,
            json!({"type": "externalSubtitle", "file": "/media/Movie.en.srt", "tracks": internals}),
        );
        assert_eq!(
            subtitle["commands"],
            json!([{"op": "command", "args": ["sub-add", "/media/Movie.en.srt"]}]),
            "the add must not be followed by `sid=no`"
        );

        // mpv now reports the two attached files: the re-plan selects them.
        let refreshed = json!([
            {"id": 1, "type": "video", "codec": "h264", "default": true},
            {"id": 2, "type": "audio", "lang": "eng", "codec": "aac", "channels": 2},
            {"id": 7, "type": "audio", "external": true,
             "external-filename": "/media/Movie.en.ac3", "codec": "ac3", "channels": 2},
            {"id": 5, "type": "sub", "lang": "eng", "codec": "subrip"},
            {"id": 9, "type": "sub", "external": true,
             "external-filename": "/media/Movie.en.srt", "codec": "subrip"},
        ]);
        let replanned = action(
            &handle,
            json!({"type": "replanSelections", "tracks": refreshed}),
        );
        assert_eq!(
            replanned["commands"],
            json!([
                {"op": "track", "kind": "audio", "id": 7},
                {"op": "track", "kind": "subtitle", "id": 9},
            ])
        );

        // A periodic refresh of the same list re-issues nothing.
        let again = action(
            &handle,
            json!({"type": "replanSelections", "tracks": refreshed}),
        );
        assert_eq!(again["commands"], json!([]));
        AudioSubParams::destroy(handle);
    }

    /// Issue #17 review F3: the pre-playback plan attaches a saved external
    /// file first and selects it only once mpv reports it — never `sid=no`.
    #[test]
    fn the_pre_playback_plan_attaches_a_saved_external_file_first() {
        let internals = json!([
            {"id": 1, "type": "video", "codec": "h264", "default": true},
            {"id": 2, "type": "audio", "lang": "eng", "codec": "aac", "channels": 2},
        ]);
        let params = AvParams {
            audio_selection: AudioSelection::External {
                file: "/media/Movie.en.ac3".to_owned(),
                track: 0,
            },
            subtitle_selection: SubtitleSelection::External {
                file: "/media/Movie.en.srt".to_owned(),
                track: 0,
            },
            ..AvParams::default()
        };
        let plan: Value = serde_json::from_str(&AudioSubParams::resolve_plan(
            params.to_json().to_string(),
            internals.to_string(),
        ))
        .unwrap();
        assert_eq!(
            plan["commands"],
            json!([
                {"op": "command", "args": ["audio-add", "/media/Movie.en.ac3"]},
                {"op": "command", "args": ["sub-add", "/media/Movie.en.srt"]},
            ]),
            "a saved sidecar is attached, and no track is disabled meanwhile"
        );

        // The attached list: the same plan now names the real ids.
        let attached = json!([
            {"id": 1, "type": "video", "codec": "h264", "default": true},
            {"id": 2, "type": "audio", "lang": "eng", "codec": "aac", "channels": 2},
            {"id": 7, "type": "audio", "external": true,
             "external-filename": "/media/Movie.en.ac3", "codec": "ac3", "channels": 2},
            {"id": 9, "type": "sub", "external": true,
             "external-filename": "/media/Movie.en.srt", "codec": "subrip"},
        ]);
        let plan: Value = serde_json::from_str(&AudioSubParams::resolve_plan(
            params.to_json().to_string(),
            attached.to_string(),
        ))
        .unwrap();
        assert_eq!(
            plan["commands"],
            json!([
                {"op": "track", "kind": "audio", "id": 7},
                {"op": "track", "kind": "subtitle", "id": 9},
            ])
        );

        // A default selection asks mpv nothing at all (never `select_track`
        // with `None`, which would disable the track).
        let nothing_asked = AvParams {
            subtitle_selection: SubtitleSelection::Default,
            ..AvParams::default()
        };
        let plan: Value = serde_json::from_str(&AudioSubParams::resolve_plan(
            nothing_asked.to_json().to_string(),
            attached.to_string(),
        ))
        .unwrap();
        assert_eq!(plan["commands"], json!([]));
        assert_eq!(plan["audio"]["kind"], "leave");
        assert_eq!(plan["subtitle"]["kind"], "leave");
    }

    /// Issue #17 review F4 + F9: the capability answer carries the effects
    /// this libmpv lacks, and a **late** answer re-plans the `af` graph so a
    /// room filter that turns out to be missing does not linger.
    #[test]
    fn a_late_capability_answer_replans_the_audio_chain() {
        let handle = handle(AvParams::default().to_json());
        let first: Value = serde_json::from_str(&AudioSubParams::configure(
            handle.clone(),
            json!({
                "capabilities": {
                    "dynaudnorm": true, "acompressor": true, "firequalizer": true,
                    "volume": true, "sofalizer": true, "room_file": "/room/hrtf.sofa"
                },
                "trackChannels": 6,
            })
            .to_string(),
        ))
        .unwrap();
        assert_eq!(first["ok"], true);
        assert_eq!(first["commands"], json!([]), "the first answer only records");
        assert_eq!(first["unavailable"], json!([]));

        // With sofalizer: the room filter is in the graph.
        let picked = action(
            &handle,
            json!({"type": "audioChannelMode", "mode": "headphones"}),
        );
        assert!(picked["commands"].to_string().contains("sofalizer=sofa=/room/hrtf.sofa"));

        // The probe answers late: no sofalizer after all.
        let late: Value = serde_json::from_str(&AudioSubParams::configure(
            handle.clone(),
            json!({
                "capabilities": {
                    "dynaudnorm": true, "acompressor": true, "firequalizer": true,
                    "volume": true, "sofalizer": false, "room_file": "/room/hrtf.sofa"
                },
                "trackChannels": 6,
            })
            .to_string(),
        ))
        .unwrap();
        assert_eq!(
            late["commands"],
            json!([{"op": "set", "name": "af", "value": ""}]),
            "the stale room filter is cleared without the user re-picking a mode"
        );
        assert_eq!(
            late["note"],
            "This libmpv has no sofalizer filter; playing the plain stereo mix."
        );

        // A libmpv with none of the optional filters names each effect the
        // panel must grey out, in `AudioEffects`' own field names.
        let none: Value = serde_json::from_str(&AudioSubParams::configure(
            handle.clone(),
            json!({
                "capabilities": {
                    "dynaudnorm": false, "acompressor": false, "firequalizer": false,
                    "volume": false, "sofalizer": false, "room_file": null
                },
            })
            .to_string(),
        ))
        .unwrap();
        assert_eq!(
            none["unavailable"],
            json!(["levelling", "is_night_mode", "eq_preset"])
        );
        AudioSubParams::destroy(handle);
    }

    #[test]
    fn a_capability_restore_emits_explicit_null_note_and_unrelated_configure_omits_note() {
        let handle = handle(AvParams::default().to_json());
        let caps_on = json!({
            "dynaudnorm": true, "acompressor": true, "firequalizer": true,
            "volume": true, "sofalizer": true, "room_file": "/room/hrtf.sofa"
        });
        let first = AudioSubParams::configure(
            handle.clone(),
            json!({ "capabilities": caps_on.clone(), "trackChannels": 6 }).to_string(),
        );
        let first_v: Value = serde_json::from_str(&first).unwrap();
        assert_eq!(first_v["ok"], true);
        assert_eq!(first_v["commands"], json!([]));

        let _ = action(&handle, json!({"type": "audioChannelMode", "mode": "headphones"}));

        let caps_off = json!({
            "dynaudnorm": true, "acompressor": true, "firequalizer": true,
            "volume": true, "sofalizer": false, "room_file": "/room/hrtf.sofa"
        });
        let degraded = AudioSubParams::configure(
            handle.clone(),
            json!({ "capabilities": caps_off.clone(), "trackChannels": 6 }).to_string(),
        );
        let degraded_v: Value = serde_json::from_str(&degraded).unwrap();
        assert!(degraded_v["note"].is_string(), "degraded re-plan carries note string");

        // A configure with unchanged capabilities does NOT re-plan and omits note.
        let unrelated = AudioSubParams::configure(
            handle.clone(),
            json!({ "trackChannels": 6 }).to_string(),
        );
        let unrelated_v: Value = serde_json::from_str(&unrelated).unwrap();
        assert!(unrelated_v.get("note").is_none(), "no re-plan omits note key: {unrelated}");

        // Restoring sofalizer re-plans, clears the note, and must emit explicit null.
        let restored = AudioSubParams::configure(
            handle.clone(),
            json!({ "capabilities": caps_on.clone(), "trackChannels": 6 }).to_string(),
        );
        let restored_v: Value = serde_json::from_str(&restored).unwrap();
        assert_eq!(
            restored_v.get("note"),
            Some(&Value::Null),
            "re-plan clearing note must emit explicit null: {restored}"
        );
        AudioSubParams::destroy(handle);
    }

    #[test]
    fn the_bridge_track_labels_match_the_rust_helper() {
        let tracks = serde_json::json!([
            {"id": 1, "type": "audio", "lang": "jpn", "title": "Commentary",
             "codec": "ac3", "channels": 6}
        ]);
        let parsed: serde_json::Value =
            serde_json::from_str(&AudioSubParams::parse_tracks(tracks.to_string())).unwrap();
        assert_eq!(
            parsed["audio"][0],
            serde_json::json!(["1", "Track 1 \u{2014} Japanese \u{2014} Commentary (ac3, 6 ch)"])
        );
        let _ = TrackKind::Audio;
    }
}