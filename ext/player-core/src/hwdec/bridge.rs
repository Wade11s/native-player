//! The `Decoding` nshm the shell calls (`player-core`'s TSX export).
//!
//! It is deliberately **stateless**: every answer is a pure function of its
//! arguments, and the persisted `player/decode_mode` value is read and written
//! through the existing `SettingsStore` handle (#15) whose schema now validates
//! that key. That is the same seam every other panel uses, it keeps exactly one
//! settings handle map in the process, and it is what makes the whole module
//! safe to call from a pure headless test with a temporary data directory —
//! there is nothing here that could touch the user's real `settings.json`.
//!
//! The members:
//!
//! | member | what it answers |
//! |---|---|
//! | `decodeMode(valueJson)` | the mode a stored setting value names (`auto` for a missing or invalid one) |
//! | `validateDecodeMode(mode)` | whether a string is one of the two modes |
//! | `policy(mode)` | the decoder, extra-frame pool and thread count that mode asks for on the software renderer |
//! | `classifyHwdec(requested, current)` | `hwdec-current` classified exactly as the decoder row does |
//! | `applyToNewFile(mode, height, active4k)` | the mode a newly opened cell gets (4K copy-back budget) |
//! | `sessionOpenOptions(mode)` | the per-file options a **new** session is created with (`createSession`'s `options_json`, pool cap included) |
//! | `mergeSessionOpenOptions(mode, existingJson)` | the same options merged into a caller's own per-file options (policy authoritative, deduped by key) |
//! | `planReloadAll(sessionsJson, mode, extraJson)` | the ordered Reload All steps per cell, plus any refusal |
//! | `recoverySequence()` | the documented recovery command order (for the shell's own driver) |
//!
//! Every answer is a JSON envelope (`{"ok": true, …}` / `{"ok": false,
//! "error": …}`), never an exception, so the shell shows a notice and keeps
//! playing.

use nsh_core::prelude::*;
use serde_json::{Value, json};

use super::fallback::{RecoveryCommand, RATE_WINDOW_MS, GRACE_MS, MIN_PLAYBACK_RATE};
use super::policy::{
    DECODE_MODE_KEY, DecodeMode, HWDEC_EXTRA_FRAMES, MAX_CONCURRENT_4K_COPY_BACK,
    VD_LAVC_THREADS, admits_copy_back, is_uhd, merge_open_options, session_open_options,
};
use super::reload::{ReloadPlan, SessionControlSnapshot, plan_reload_all};

use crate::platform::macos::videotoolbox::{DecodePath, classify};

/// A failure envelope: never an exception across the bridge.
fn failure(error: impl Into<String>) -> String {
    json!({ "ok": false, "error": error.into() }).to_string()
}

/// The wire name of a decode path.
fn path_name(path: &DecodePath) -> &'static str {
    match path {
        DecodePath::Software => "software",
        DecodePath::HardwareOnGpu => "hardware_on_gpu",
        DecodePath::HardwareCopyBack => "hardware_copy_back",
        DecodePath::Other(_) => "other",
    }
}

/// `session_open_options` as the JSON object `PlayerEngine.create_session`
/// parses (`{"hwdec":"…","hwdec-extra-frames":"0"}`, the exact shape
/// `engine::bridge::parse_options` deserializes: a map of strings, never an
/// array of pairs).
fn options_object_json(pairs: &[(String, String)]) -> Result<String, String> {
    let map: std::collections::BTreeMap<&str, &str> = pairs
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    serde_json::to_string(&map).map_err(|error| format!("the options did not serialize: {error}"))
}

/// The `options` array the envelopes carry, in `policy::decode_options` order.
fn options_array(pairs: &[(String, String)]) -> Vec<Value> {
    pairs
        .iter()
        .map(|(name, value)| json!({ "name": name, "value": value }))
        .collect()
}

/// The decode policy's TSX-facing module.
#[module]
pub struct Decoding;

#[module]
impl Decoding {
    /// The setting key the shell persists (`SettingsStore.set(handle,
    /// "player/decode_mode", "\"auto\"")`).
    pub fn setting_key() -> String {
        DECODE_MODE_KEY.to_owned()
    }

    /// The mode a stored setting value names: a missing, null or invalid value
    /// is `auto`, the schema default.
    pub fn decode_mode(value_json: String) -> String {
        let value = if value_json.trim().is_empty() {
            None
        } else {
            match serde_json::from_str::<Value>(&value_json) {
                Ok(value) => Some(value),
                Err(_) => {
                    // A bare string (`software`, without its quotes) is what a
                    // caller naturally passes; accept it rather than refusing.
                    return match DecodeMode::parse(value_json.trim()) {
                        Some(mode) => json!({ "ok": true, "mode": mode.as_str() }).to_string(),
                        None => failure(format!(
                            "player/decode_mode value {value_json:?} is not JSON"
                        )),
                    };
                }
            }
        };
        let mode = DecodeMode::from_setting(value.as_ref());
        json!({ "ok": true, "mode": mode.as_str() }).to_string()
    }

    /// Whether a string is one of the two modes, with the mode's stored value.
    pub fn validate_decode_mode(mode: String) -> String {
        match DecodeMode::parse(&mode) {
            Some(mode) => json!({ "ok": true, "mode": mode.as_str() }).to_string(),
            None => failure(format!(
                "not a decode mode: {mode:?} (expected \"auto\" or \"software\")"
            )),
        }
    }

    /// The decoder and handle options `mode` asks for on the software renderer.
    pub fn policy(mode: String) -> String {
        let Some(mode) = DecodeMode::parse(&mode) else {
            return failure(format!("not a decode mode: {mode:?}"));
        };
        let options: Vec<Value> = super::policy::decode_options(mode)
            .into_iter()
            .map(|(name, value)| json!({ "name": name, "value": value }))
            .collect();
        json!({
            "ok": true,
            "mode": mode.as_str(),
            "hwdec": mode.software_render_hwdec(),
            "software_render": true,
            "hwdec_extra_frames": HWDEC_EXTRA_FRAMES,
            "vd_lavc_threads": VD_LAVC_THREADS,
            "max_concurrent_4k_copy_back": MAX_CONCURRENT_4K_COPY_BACK,
            "grace_ms": GRACE_MS,
            "rate_window_ms": RATE_WINDOW_MS,
            "min_playback_rate": MIN_PLAYBACK_RATE,
            "options": options,
        })
        .to_string()
    }

    /// The per-file options a **newly created** session must be opened with:
    /// `hwdec` (the decoder this mode asks for) and `hwdec-extra-frames=0`
    /// (the pool cap), in the exact `options_json` shape
    /// `PlayerEngine.create_session(uri, options_json)` takes — so a copy-back
    /// cell never opens with mpv's default extra-frame pool.
    pub fn session_open_options(mode: String) -> String {
        let Some(mode) = DecodeMode::parse(&mode) else {
            return failure(format!("not a decode mode: {mode:?}"));
        };
        let pairs = session_open_options(mode);
        let options_json = match options_object_json(&pairs) {
            Ok(json) => json,
            Err(error) => return failure(error),
        };
        json!({
            "ok": true,
            "mode": mode.as_str(),
            "hwdec": mode.software_render_hwdec(),
            "hwdec_extra_frames": HWDEC_EXTRA_FRAMES,
            "options": options_array(&pairs),
            "options_json": options_json,
        })
        .to_string()
    }

    /// The same options merged into a caller's own per-file options (a JSON
    /// object of strings): policy values win, keys are deduped and every
    /// unrelated option the caller passed survives.
    pub fn merge_session_open_options(mode: String, existing_json: String) -> String {
        let Some(mode) = DecodeMode::parse(&mode) else {
            return failure(format!("not a decode mode: {mode:?}"));
        };
        let existing: std::collections::BTreeMap<String, String> =
            match serde_json::from_str(&existing_json) {
                Ok(existing) => existing,
                Err(error) => {
                    return failure(format!(
                        "per-file options must be a JSON object of strings: {error}"
                    ));
                }
            };
        let pairs = merge_open_options(existing.into_iter().collect(), mode);
        let options_json = match options_object_json(&pairs) {
            Ok(json) => json,
            Err(error) => return failure(error),
        };
        json!({
            "ok": true,
            "mode": mode.as_str(),
            "hwdec": mode.software_render_hwdec(),
            "hwdec_extra_frames": HWDEC_EXTRA_FRAMES,
            "options": options_array(&pairs),
            "options_json": options_json,
        })
        .to_string()
    }

    /// Classify `hwdec-current` against the requested decoder, exactly as the
    /// decoder row and the fallback monitor do.
    pub fn classify_hwdec(requested: String, current: String) -> String {
        let report = classify(&requested, &current);
        json!({
            "ok": true,
            "requested": report.requested,
            "current": report.current,
            "path": path_name(&report.path),
            "decoder": match &report.path {
                DecodePath::Other(name) => name.clone(),
                _ => String::new(),
            },
            "hardware_decode": report.hardware_decode,
            "frames_on_gpu": report.frames_on_gpu,
            "notice": report.notice,
        })
        .to_string()
    }

    /// The mode a newly opened cell gets: `auto` unless its 4K copy-back budget
    /// is already taken (ADR `0006`'s 3×3-4K warning, ADR `0023` §4).
    pub fn apply_to_new_file(mode: String, height: u32, active_4k: u32) -> String {
        let Some(mode) = DecodeMode::parse(&mode) else {
            return failure(format!("not a decode mode: {mode:?}"));
        };
        let effective = if mode == DecodeMode::Auto && !admits_copy_back(height, active_4k as usize) {
            DecodeMode::Software
        } else {
            mode
        };
        json!({
            "ok": true,
            "requested": mode.as_str(),
            "mode": effective.as_str(),
            "hwdec": effective.software_render_hwdec(),
            "is_uhd": is_uhd(height),
            "budget_applied": effective != mode,
        })
        .to_string()
    }

    /// The ordered Reload All plan for these cells, as JSON. Nothing is
    /// executed here: the shell drives the steps through `PlayerSession`
    /// (`set_av_property`/`run_av_command`/`seek_absolute_ms`/…) once the
    /// reloaded file reports ready, which is why this can be called from a
    /// pure headless test.
    ///
    /// `sessions_json` is an array of `{id, position_ms, duration_ms,
    /// playback, volume_percent, volume_max_percent, muted, rate,
    /// loop_start_ms, loop_end_ms, aspect_override}`; `extra_json` is an array
    /// of `[property, value]` pairs for shell-owned restores (the sync offset
    /// hook until #19 merges) and may be empty.
    pub fn plan_reload_all(sessions_json: String, mode: String, extra_json: String) -> String {
        let Some(mode) = DecodeMode::parse(&mode) else {
            return failure(format!("not a decode mode: {mode:?}"));
        };
        let snapshots: Vec<SessionControlSnapshot> = match serde_json::from_str(&sessions_json) {
            Ok(snapshots) => snapshots,
            Err(error) => return failure(format!("sessions are not JSON: {error}")),
        };
        let extra: Vec<(String, String)> = match serde_json::from_str(&extra_json) {
            Ok(extra) => extra,
            Err(error) => return failure(format!("extra restores are not JSON: {error}")),
        };
        let plan: ReloadPlan = plan_reload_all(&snapshots, mode, &extra);
        match serde_json::to_value(&plan) {
            Ok(plan) => json!({
                "ok": true,
                "mode": mode.as_str(),
                "hwdec": mode.software_render_hwdec(),
                "plan": plan,
                "cell_count": plan_json_len(&plan),
            })
            .to_string(),
            Err(error) => failure(format!("the plan did not serialize: {error}")),
        }
    }

    /// The recovery order for the shell's own driver (a render context that
    /// failed is rebuilt in software, the file never closed).
    pub fn recovery_sequence() -> String {
        let commands: Vec<Value> = vec![
            json!({ "kind": "free_failed_context" }),
            json!({ "kind": "create_software_context" }),
            json!({ "kind": "reload" }),
            json!({ "kind": "wait_loaded" }),
            json!({ "kind": "seek_absolute_ms", "position_from_snapshot": true }),
            json!({ "kind": "play_or_pause" }),
            json!({ "kind": "notify", "notice": "Switched to software rendering." }),
        ];
        debug_assert_eq!(
            [
                RecoveryCommand::FreeFailedContext,
                RecoveryCommand::CreateSoftwareContext,
                RecoveryCommand::Reload,
                RecoveryCommand::WaitLoaded,
                RecoveryCommand::SeekAbsoluteMs(0),
                RecoveryCommand::Play,
                RecoveryCommand::Notify("Switched to software rendering.".to_owned()),
            ]
            .len(),
            commands.len()
        );
        json!({ "ok": true, "commands": commands }).to_string()
    }
}

fn plan_json_len(plan: &Value) -> usize {
    plan.get("cells")
        .and_then(Value::as_array)
        .map_or(0, Vec::len)
}
