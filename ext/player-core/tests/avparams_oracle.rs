//! The P2.2 golden oracle: upstream's audio filter graphs, equalizer presets,
//! subtitle option mapping, language matching, sidecar discovery and selection
//! serialization, evaluated against every recorded case.
//!
//! The fixtures are byte-identical copies of the bundle generated from the real
//! upstream modules at commit `0d39520` (`tests/fixtures/audio_sub/README.md`
//! records the SHA-256 of each). Every array is walked in full: 1,230 subtitle
//! mapping cases, 138 audio effect cases, 11 transitions, 10 validation probes,
//! 18 presets, 46 discovery listings, 16 selection variants. The counts are
//! asserted at the end of each test, so a fixture that silently shrinks fails.
//!
//! Nothing here opens libmpv, a window or a user directory: the discovery
//! oracle is a synthetic listing and the subtitle/audio values are pure
//! functions.

use std::path::Path;
use std::sync::Arc;

use player_core::avparams::external::{
    DirEntry, SUPPORTED_AUDIO_EXT, SUPPORTED_SUBTITLE_EXT, canonical_tag, discover_audio_files,
    discover_subtitle_files, language_name, normalize, parse_preferences, pick_by_language,
    subtitle_file_label, subtitle_language_tag,
};
use player_core::avparams::filters::{
    EQ_BANDS_HZ, EQ_PRESETS, audio_chain, effect_filters, eq_commands, preset, preamp_text,
};
use player_core::avparams::model::{
    AvParams, Capabilities, SubtitleStyle, clamp_audio_delay, clamp_subtitle_delay,
    effects_from_fields, is_eq_on, is_effects_on,
};
use player_core::avparams::session_params::{AvApplier, SessionCommand};
use player_core::avparams::subtitles::{
    SubtitleLimits, SUBTITLE_ENCODINGS, delay_seconds_text, subtitle_codepage, subtitle_options,
    subtitle_view, with_opacity,
};
use player_core::avparams::tracks::{
    TrackList, initial_selection_plan, resolve_audio, resolve_subtitle, TrackPick, TrackType,
};
use player_core::playlist::enums::{AudioChannelMode, SubtitleOutline};
use player_core::playlist::{
    AudioSelection, PlaylistDocument, SubtitleSelection, Video, parse_playlist_text,
    serialize_playlist,
};
use serde_json::{Value, json};

macro_rules! fixture {
    ($name:literal) => {
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/audio_sub/",
            $name
        ))
    };
}

fn eq_presets() -> Value {
    serde_json::from_str(fixture!("eq_presets.json")).expect("eq_presets.json is JSON")
}

fn audio_cases() -> Value {
    serde_json::from_str(fixture!("audio_effects_cases.json"))
        .expect("audio_effects_cases.json is JSON")
}

fn subtitle_cases() -> Value {
    serde_json::from_str(fixture!("subtitle_mapping_cases.json"))
        .expect("subtitle_mapping_cases.json is JSON")
}

fn external_oracle() -> Value {
    serde_json::from_str(fixture!("external_discovery_oracle.json"))
        .expect("external_discovery_oracle.json is JSON")
}

/// The path the oracle records for a present VLC HRTF file
/// (`np-audio-sub-oracle-bundle/README.md`, the headphones example).
const ROOM_FILE: &str = "/opt/np-oracle-vlc/libvlc/hrtfs/dodeca_and_7channel_3DSL_HRTF.sofa";

// ---------------------------------------------------------------------------
// Equalizer presets
// ---------------------------------------------------------------------------

#[test]
fn every_equalizer_preset_matches_the_oracle() {
    let oracle = eq_presets();
    let presets = oracle["presets"].as_object().expect("presets");
    assert_eq!(presets.len(), 18);

    let mut checked = 0;
    for (key, value) in presets {
        let ours = preset(key).unwrap_or_else(|| panic!("preset {key} is missing"));
        assert_eq!(ours.preamp, value["preamp"].as_f64().unwrap(), "{key}");
        let bands: Vec<f64> = value["bands"]
            .as_array()
            .unwrap()
            .iter()
            .map(|band| band.as_f64().unwrap())
            .collect();
        assert_eq!(ours.bands.to_vec(), bands, "{key}");
        checked += 1;
    }
    assert_eq!(checked, 18);
    assert_eq!(EQ_PRESETS.len(), 18);

    let hz: Vec<i64> = oracle["bands_hz"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_i64().unwrap())
        .collect();
    assert_eq!(EQ_BANDS_HZ.to_vec(), hz);
    assert_eq!(oracle["eq_off"], "off");
    assert_eq!(oracle["eq_custom"], "custom");
    assert_eq!(oracle["flat_bands"].as_array().unwrap().len(), 10);
    assert_eq!(oracle["levelling"]["values"], json!(["off", "light", "strong"]));

    // The preamp template rounds through the formatter, as upstream's
    // `{preamp:.1f}dB` does.
    let mut effects = player_core::playlist::AudioEffects::default();
    effects.eq_preamp = 0.05;
    assert_eq!(preamp_text(&effects), "0.1dB");
}

// ---------------------------------------------------------------------------
// Audio effects / chain
// ---------------------------------------------------------------------------

/// The effects a case's `model_dump` holds, or `None` for a chain probe with no
/// effects at all.
fn case_effects(case: &Value) -> Option<player_core::playlist::AudioEffects> {
    let object = case["model_dump"].as_object()?;
    Some(effects_from_fields(object).expect("the oracle dump is a valid model"))
}

fn room_file(case: &Value) -> Option<&'static str> {
    // The oracle's `room_filter_broken` case records the filter present: the
    // generator's `_Room` patch clears the "broke" event for a non-null path,
    // so what is recorded is the chain as sent. The absent path (a libmpv with
    // no VLC HRTF file) is the degraded fallback, proved by its own case and
    // by the sofalizer-capability test.
    match case["room_file"].as_str() {
        Some("room_file_present") | Some("room_filter_broken") => Some(ROOM_FILE),
        _ => None,
    }
}

fn chain_of(case: &Value, effects: Option<&player_core::playlist::AudioEffects>) -> Value {
    let mode = case["channel_mode_value"]
        .as_str()
        .and_then(AudioChannelMode::parse)
        .unwrap_or(AudioChannelMode::Unset);
    let channels = case["track_channels"].as_i64().unwrap_or(2);
    let capabilities = Capabilities::from_ability_name(case["abilities"].as_str().unwrap_or("unknown"));
    let chain = audio_chain(mode, channels, effects, &capabilities, room_file(case));
    json!({
        "audio-swresample-o": chain.audio_swresample_o,
        "af": chain.af,
        "audio-channels": chain.audio_channels,
    })
}

#[test]
fn every_audio_effects_case_matches_the_oracle() {
    let oracle = audio_cases();
    let cases = oracle["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), 138);

    let mut checked = 0;
    for case in cases {
        let id = case["id"].as_str().unwrap_or("?");
        let effects = case_effects(case);

        if let Some(effects) = effects.as_ref() {
            // The dump round-trips through the model exactly.
            assert_eq!(
                serde_json::to_value(effects).unwrap(),
                case["model_dump"],
                "{id}: model dump"
            );
            assert_eq!(is_eq_on(effects), case["derived"]["is_eq_on"].as_bool().unwrap(), "{id}");
            assert_eq!(is_effects_on(effects), case["derived"]["is_on"].as_bool().unwrap(), "{id}");
        }

        let capabilities =
            Capabilities::from_ability_name(case["abilities"].as_str().unwrap_or("unknown"));
        if let Some(effects) = effects.as_ref() {
            let expected: Vec<String> = case["effect_filters"]
                .as_array()
                .expect("effect_filters")
                .iter()
                .map(|filter| filter.as_str().unwrap().to_owned())
                .collect();
            assert_eq!(effect_filters(effects, &capabilities), expected, "{id}: filters");
        } else {
            assert!(case["effect_filters"].is_null(), "{id}: no effects, no filters");
        }

        assert_eq!(chain_of(case, effects.as_ref()), case["audio_chain"], "{id}: chain");
        checked += 1;
    }
    assert_eq!(checked, 138);
}

#[test]
fn every_audio_effects_transition_matches_the_oracle() {
    let oracle = audio_cases();
    let transitions = oracle["transitions"].as_array().expect("transitions");
    assert_eq!(transitions.len(), 11);

    let mut checked = 0;
    for case in transitions {
        let id = case["id"].as_str().unwrap_or("?");
        let was = effects_from_fields(case["was"].as_object().unwrap()).expect("was");
        let now = effects_from_fields(case["now"].as_object().unwrap()).expect("now");
        let expected = match &case["eq_commands"] {
            Value::Null => None,
            Value::Array(commands) => Some(
                commands
                    .iter()
                    .map(|command| {
                        command
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|arg| arg.as_str().unwrap().to_owned())
                            .collect::<Vec<_>>()
                    })
                    .collect::<Vec<_>>(),
            ),
            other => panic!("{id}: unexpected eq_commands {other}"),
        };
        assert_eq!(eq_commands(&was, &now), expected, "{id}: af-commands");

        if let Some(fallback) = case["fallback_chain_af"].as_str() {
            // What the transition falls back to: the effect filters, in their
            // order, space-joined (the channel prefix is not part of it).
            let rebuilt = effect_filters(&now, &Capabilities::unknown()).join(" ");
            assert_eq!(rebuilt, fallback, "{id}: chain reset");
        }
        checked += 1;
    }
    assert_eq!(checked, 11);
}

/// The probe's symbolic fields, expanded to the values the oracle actually fed
/// Pydantic (a nine-item tuple, a 20.5 dB band, …).
fn probe_fields(fields: &Value) -> Value {
    let object = fields.as_object().expect("probe fields");
    let mut expanded = serde_json::Map::new();
    for (key, value) in object {
        if key == "eq_bands" {
            let bands = match value.as_str() {
                Some("nine_bands") => vec![json!(0.0); 9],
                Some("eleven_bands") => vec![json!(0.0); 11],
                Some("band_above_max") => {
                    let mut bands = vec![json!(0.0); 10];
                    bands[0] = json!(20.5);
                    bands
                }
                Some("band_below_min") => {
                    let mut bands = vec![json!(0.0); 10];
                    bands[0] = json!(-20.5);
                    bands
                }
                other => panic!("unknown probe marker {other:?}"),
            };
            expanded.insert("eq_bands".to_owned(), Value::Array(bands));
        } else if key.starts_with("eq_bands[") {
            let index: usize = key
                .trim_start_matches("eq_bands[")
                .trim_end_matches(']')
                .parse()
                .expect("a band index");
            let value = match value.as_str() {
                Some("True") => json!(true),
                Some("\"0.5\"") => json!("0.5"),
                Some("'0.5'") => json!("0.5"),
                other => panic!("unknown band value {other:?}"),
            };
            let mut bands = vec![json!(0.0); 10];
            bands[index] = value;
            expanded.insert("eq_bands".to_owned(), Value::Array(bands));
        } else {
            expanded.insert(key.clone(), value.clone());
        }
    }
    Value::Object(expanded)
}

#[test]
fn every_effects_validation_probe_matches_pydantic() {
    let oracle = audio_cases();
    let probes = oracle["validation_probes"].as_array().expect("probes");
    assert_eq!(probes.len(), 10);

    let mut rejected = 0;
    let mut accepted = 0;
    for probe in probes {
        let fields = probe_fields(&probe["fields"]);
        let outcome = effects_from_fields(fields.as_object().unwrap());
        match probe["outcome"].as_str().unwrap() {
            "accepted" => {
                assert!(outcome.is_ok(), "accepted: {probe}");
                accepted += 1;
            }
            "ValidationError" => {
                let errors = outcome.expect_err("a validation error");
                let expected = probe["errors"].as_array().unwrap();
                assert_eq!(errors.len(), expected.len(), "{probe}");
                for (ours, theirs) in errors.iter().zip(expected) {
                    assert_eq!(ours.kind, theirs["type"].as_str().unwrap());
                    assert_eq!(Value::Array(ours.loc.clone()), theirs["loc"]);
                    assert_eq!(ours.msg, theirs["msg"].as_str().unwrap());
                }
                rejected += 1;
            }
            other => panic!("unknown outcome {other}"),
        }
    }
    assert_eq!(rejected, 8);
    assert_eq!(accepted, 2);
}

// ---------------------------------------------------------------------------
// Subtitles
// ---------------------------------------------------------------------------

fn view_from(value: &Value) -> player_core::avparams::subtitles::SubtitleView {
    let array = |key: &str| -> Vec<i64> {
        value[key]
            .as_array()
            .unwrap_or_else(|| panic!("{key} is an array"))
            .iter()
            .map(|number| number.as_i64().unwrap())
            .collect()
    };
    let source = array("source");
    let source_size = array("source_size");
    let frame_size = array("frame_size");
    subtitle_view(
        [source[0], source[1], source[2], source[3]],
        [source_size[0], source_size[1]],
        [frame_size[0], frame_size[1]],
        value["full_height"].as_i64().unwrap(),
    )
}

/// Compare the computed view with the oracle's, to the last bits both
/// formulas produce (they are the same arithmetic, so this is exact).
fn assert_view(ours: &player_core::avparams::subtitles::SubtitleView, expected: &Value, label: &str) {
    let close = |left: f64, right: f64| (left - right).abs() <= 1e-12 * right.abs().max(1.0);
    assert!(close(ours.bottom, expected["bottom"].as_f64().unwrap()), "{label}: bottom {ours:?} {expected}");
    assert!(close(ours.height, expected["height"].as_f64().unwrap()), "{label}: height");
    assert!(
        close(ours.cut_off_each_side, expected["cut_off_each_side"].as_f64().unwrap()),
        "{label}: cut off"
    );
    assert_eq!(ours.pixels_high, expected["pixels_high"].as_i64().unwrap(), "{label}: pixels");
}

fn expected_options(case: &Value) -> Vec<(String, String)> {
    let options = case["options"].as_object().expect("options");
    case["option_order"]
        .as_array()
        .expect("option order")
        .iter()
        .map(|name| {
            let name = name.as_str().unwrap();
            (
                name.to_owned(),
                options[name]
                    .as_str()
                    .unwrap_or_else(|| panic!("{name} is a string"))
                    .to_owned(),
            )
        })
        .collect()
}

#[test]
fn every_subtitle_mapping_case_matches_the_oracle() {
    let oracle = subtitle_cases();
    let cases = oracle["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), 1230);

    let mut checked = 0;
    for case in cases {
        let id = case["id"].as_str().unwrap_or("?");
        let style = SubtitleStyle::from_fields(
            case["style_input_fields"]
                .as_object()
                .expect("style input fields"),
        );
        assert_eq!(
            style.to_json(),
            case["style_model_dump"],
            "{id}: style dump ({:?})",
            case["style_label"]
        );

        let view = view_from(&case["view_input"]);
        assert_view(&view, &case["view"], id);

        let limits = SubtitleLimits::from_case_id(case["limits"].as_str().unwrap());
        assert_eq!(
            subtitle_options(&style, &view, &limits),
            expected_options(case),
            "{id}: options"
        );
        checked += 1;
    }
    assert_eq!(checked, 1230);
}

#[test]
fn every_subtitle_view_and_style_preset_matches_the_oracle() {
    let oracle = subtitle_cases();

    let views = oracle["view_inputs"].as_array().expect("view inputs");
    assert_eq!(views.len(), 18);
    let mut views_checked = 0;
    for view in views {
        assert_view(&view_from(view), &view["view"], view["id"].as_str().unwrap());
        views_checked += 1;
    }
    assert_eq!(views_checked, 18);

    let presets = oracle["style_presets"].as_array().expect("style presets");
    assert_eq!(presets.len(), 34);
    let mut presets_checked = 0;
    for preset in presets {
        let style = SubtitleStyle::from_fields(preset["fields"].as_object().unwrap());
        assert_eq!(
            style.to_json(),
            preset["model_dump"],
            "style preset {}",
            preset["label"]
        );
        presets_checked += 1;
    }
    assert_eq!(presets_checked, 34);
}

#[test]
fn every_limit_colour_codepage_and_delay_case_matches_the_oracle() {
    let oracle = subtitle_cases();

    // The four limit probes: their clamps and option names.
    let limits = oracle["limits_cases"].as_array().expect("limits");
    assert_eq!(limits.len(), 4);
    for case in limits {
        let limits = SubtitleLimits {
            has_outline_options: case["has_outline_options"].as_bool().unwrap(),
            has_border_style: case["has_border_style"].as_bool().unwrap(),
            largest_side_margin: if case["is_infinite"].as_bool().unwrap() {
                None
            } else {
                case["largest_side_margin"].as_f64()
            },
        };
        let style = SubtitleStyle {
            size: 10,
            margin: 500,
            ..SubtitleStyle::default()
        };
        let view = player_core::avparams::subtitles::SubtitleView {
            pixels_high: 100,
            ..Default::default()
        };
        let options = subtitle_options(&style, &view, &limits);
        let side_margin: i64 = options
            .iter()
            .find(|(name, _)| name == "sub-margin-x")
            .map(|(_, value)| value.parse().unwrap())
            .expect("sub-margin-x");
        match (limits.largest_side_margin, case["id"].as_str().unwrap()) {
            (Some(maximum), _) => assert!(side_margin <= maximum as i64, "{}: {side_margin}", case["id"]),
            (None, _) => assert!(side_margin > 0),
        }
        assert_eq!(
            options.iter().any(|(name, _)| name == "sub-border-style"),
            limits.has_border_style
        );
        assert_eq!(
            options.iter().any(|(name, _)| name == "sub-outline-size"),
            limits.has_outline_options
        );
    }

    let opacity = oracle["color_opacity_cases"].as_array().expect("opacity");
    assert_eq!(opacity.len(), 5);
    for case in opacity {
        let expected = case["result"].as_str().unwrap();
        assert_eq!(
            with_opacity(
                case["color"].as_str().unwrap(),
                u8::try_from(case["opacity"].as_u64().unwrap()).unwrap()
            ),
            expected
        );
        assert_eq!(case["format"], "#aarrggbb");
    }

    let colours = oracle["style_color_cases"].as_array().expect("colours");
    assert_eq!(colours.len(), 8);
    for case in colours {
        let mut fields = serde_json::Map::new();
        fields.insert("color".to_owned(), case["input"].clone());
        let style = SubtitleStyle::from_fields(&fields);
        assert_eq!(style.color, case["color"].as_str().unwrap(), "{case}");
        assert_eq!(style.to_json()["color"], case["dump"]);
    }

    let codepages = oracle["codepage_cases"].as_array().expect("codepages");
    assert_eq!(codepages.len(), 10);
    for case in codepages {
        assert_eq!(
            subtitle_codepage(case["encoding"].as_str().unwrap()),
            case["sub_codepage"].as_str().unwrap()
        );
    }

    let delays = oracle["delay_cases"].as_array().expect("delays");
    assert_eq!(delays.len(), 13);
    for case in delays {
        if let Some(ms) = case["audio_delay_ms"].as_i64() {
            let text = delay_seconds_text(ms);
            assert_eq!(text.parse::<f64>().unwrap(), case["audio_delay_option"].as_f64().unwrap());
            assert!(!text.contains('e'), "{text} is not Python's str(float)");
            assert_eq!(clamp_audio_delay(ms), ms);
        }
        if let Some(ms) = case["subtitle_delay_ms"].as_i64() {
            let text = delay_seconds_text(ms);
            assert_eq!(text.parse::<f64>().unwrap(), case["sub_delay_option"].as_f64().unwrap());
            assert!(!text.contains('e'), "{text} is not Python's str(float)");
            assert_eq!(clamp_subtitle_delay(ms), ms);
        }
    }
    // The strings the tests and the issue name explicitly.
    assert_eq!(delay_seconds_text(50), "0.05");
    assert_eq!(delay_seconds_text(-500), "-0.5");
    assert_eq!(delay_seconds_text(1), "0.001");
    assert_eq!(delay_seconds_text(0), "0.0");
    assert_eq!(delay_seconds_text(-300_000), "-300.0");
    // Bounds clamp in milliseconds, before the conversion.
    assert_eq!(clamp_audio_delay(-99_000), -60_000);
    assert_eq!(clamp_subtitle_delay(999_000), 300_000);

    // The encoding list is upstream's, in its order.
    assert_eq!(SUBTITLE_ENCODINGS.len(), 41);
    assert_eq!(SUBTITLE_ENCODINGS[0].value, "");
    assert!(SUBTITLE_ENCODINGS.iter().any(|choice| choice.value == "GB18030"));
    assert!(SUBTITLE_ENCODINGS.iter().any(|choice| choice.value == "CP949"));
}

// ---------------------------------------------------------------------------
// Sidecar discovery, languages, selections
// ---------------------------------------------------------------------------

#[test]
fn every_discovery_listing_matches_upstream() {
    let oracle = external_oracle();
    let cases = oracle["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), 46);

    let mut checked = 0;
    for case in cases {
        let video = case["video"].as_str().unwrap();
        let entries: Vec<DirEntry> = case["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| DirEntry {
                name: entry["name"].as_str().unwrap().to_owned(),
                is_file: entry["is_file"].as_bool().unwrap(),
            })
            .collect();

        let audio: Vec<String> = discover_audio_files(video, &entries);
        let expected_audio: Vec<String> = case["audio"]
            .as_array()
            .unwrap()
            .iter()
            .map(|name| name.as_str().unwrap().to_owned())
            .collect();
        assert_eq!(audio, expected_audio, "{video}: audio");

        let subtitles: Vec<String> = discover_subtitle_files(video, &entries);
        let expected_subtitles: Vec<String> = case["subtitles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|name| name.as_str().unwrap().to_owned())
            .collect();
        assert_eq!(subtitles, expected_subtitles, "{video}: subtitles");

        for label in case["subtitle_labels"].as_array().unwrap() {
            let name = label["name"].as_str().unwrap();
            assert_eq!(
                subtitle_language_tag(name, video),
                label["tag"].as_str().map(str::to_owned),
                "{name}: tag"
            );
            assert_eq!(
                subtitle_file_label(name, Some(video)),
                label["label"].as_str().unwrap(),
                "{name}: label"
            );
            assert_eq!(
                subtitle_file_label(name, None),
                label["label_alone"].as_str().unwrap(),
                "{name}: label alone"
            );
        }
        checked += 1;
    }
    assert_eq!(checked, 46);

    // A directory named like a media file is never discovered (`is_file()`).
    let entries = vec![
        DirEntry::file("Movie.mkv"),
        DirEntry::directory("Movie.EXTRA.mkv"),
        DirEntry::directory("Movie.extra.mp3"),
        DirEntry::file("Movie.en.srt"),
    ];
    assert!(discover_audio_files("Movie.mkv", &entries).is_empty());
    assert_eq!(discover_subtitle_files("Movie.mkv", &entries), vec!["Movie.en.srt"]);

    // The extension sets are upstream's.
    assert_eq!(SUPPORTED_AUDIO_EXT.len(), 56);
    assert_eq!(SUPPORTED_SUBTITLE_EXT.len(), 26);
    assert!(SUPPORTED_AUDIO_EXT.contains(&"mka"));
    assert!(SUPPORTED_SUBTITLE_EXT.contains(&"idx"));
}

#[test]
fn every_language_preference_and_pick_matches_upstream() {
    let oracle = external_oracle();

    let languages = oracle["languages"].as_array().expect("languages");
    assert_eq!(languages.len(), 45);
    for case in languages {
        let tag = case["tag"].as_str().unwrap_or("");
        assert_eq!(canonical_tag(tag), case["canonical"].as_str().unwrap(), "{tag}");
        assert_eq!(
            normalize(tag),
            case["normalize"].as_str().map(str::to_owned),
            "{tag}: normalize"
        );
        assert_eq!(
            language_name(tag),
            case["name"].as_str().map(str::to_owned),
            "{tag}: name"
        );
    }

    let preferences = oracle["preferences"].as_array().expect("preferences");
    assert_eq!(preferences.len(), 9);
    for case in preferences {
        let parsed: Vec<String> = case["parsed"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tag| tag.as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            parse_preferences(case["input"].as_str().unwrap()),
            parsed,
            "{}",
            case["input"]
        );
    }

    let picks = oracle["picked"].as_array().expect("picks");
    assert_eq!(picks.len(), 5);
    for case in picks {
        let candidates: Vec<(String, Option<String>)> = case["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pair| {
                (
                    pair[0].as_str().unwrap().to_owned(),
                    pair[1].as_str().map(str::to_owned),
                )
            })
            .collect();
        let borrowed: Vec<(&str, Option<&str>)> = candidates
            .iter()
            .map(|(key, tag)| (key.as_str(), tag.as_deref()))
            .collect();
        let preferences: Vec<String> = case["preferences"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tag| tag.as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            pick_by_language(&preferences, &borrowed),
            case["picked"].as_str().map(str::to_owned),
            "{case}"
        );
    }
}

#[test]
fn every_selection_variant_serializes_as_upstream_writes_it() {
    let oracle = external_oracle();
    let selections = oracle["selections"].as_array().expect("selections");
    assert_eq!(selections.len(), 16);

    let mut audio = 0;
    let mut subtitle = 0;
    for case in selections {
        let name = case["selection"].as_str().unwrap();
        let dump = &case["dump"];
        // The plain Pydantic dump is the model's shape; the file dump (with
        // `exclude_none=True`, as `Playlist.dumps` saves) is what `.gpls`
        // holds. Our enum serializes the file dump exactly.
        if name.starts_with("Audio") {
            let selection = match name {
                "AudioDefault" => AudioSelection::Default,
                "AudioPreferred" => AudioSelection::Preferred,
                "AudioDisabled" => AudioSelection::Disabled,
                "AudioTrackId" => AudioSelection::Track {
                    id: dump["id"].as_i64().unwrap(),
                },
                "AudioLanguage" => AudioSelection::Language {
                    tag: dump["tag"].as_str().unwrap().to_owned(),
                },
                "AudioExternal" => AudioSelection::External {
                    file: dump["file"].as_str().unwrap().to_owned(),
                    track: dump["track"].as_i64().unwrap(),
                },
                other => panic!("unknown selection {other}"),
            };
            assert_eq!(
                serde_json::to_value(&selection).unwrap(),
                case["file_dump"],
                "{name}"
            );
            audio += 1;
        } else {
            let selection = match name {
                "SubtitleDisabled" => SubtitleSelection::Disabled,
                "SubtitlePreferred" => SubtitleSelection::Preferred,
                "SubtitleDefault" => SubtitleSelection::Default,
                "SubtitleTrackId" => SubtitleSelection::Track {
                    id: dump["id"].as_i64().unwrap(),
                },
                "SubtitleLanguage" => SubtitleSelection::Language {
                    tag: dump["tag"].as_str().unwrap().to_owned(),
                },
                "SubtitleExternal" => SubtitleSelection::External {
                    file: dump["file"].as_str().unwrap().to_owned(),
                    track: dump["track"].as_i64().unwrap(),
                },
                "SubtitleSite" => SubtitleSelection::Site {
                    language: dump["language"].as_str().unwrap().to_owned(),
                    source: dump["source"].as_str().unwrap().to_owned(),
                },
                other => panic!("unknown selection {other}"),
            };
            assert_eq!(
                serde_json::to_value(&selection).unwrap(),
                case["file_dump"],
                "{name}"
            );
            subtitle += 1;
        }
    }
    assert_eq!(audio, 7);
    assert_eq!(subtitle, 9);
}

// ---------------------------------------------------------------------------
// Track resolution and the pre-playback plan
// ---------------------------------------------------------------------------

fn sample_tracks() -> TrackList {
    TrackList::parse(
        &json!([
            {"id": 1, "type": "video", "codec": "h264", "default": true},
            {"id": 2, "type": "audio", "lang": "eng", "title": "Main", "codec": "aac", "channels": 2},
            {"id": 3, "type": "audio", "lang": "jpn", "codec": "ac3", "channels": 6, "default": true},
            {"id": 4, "type": "audio", "lang": "eng", "title": "Commentary", "codec": "aac", "channels": 2},
            {"id": 5, "type": "sub", "lang": "eng", "codec": "subrip"},
            {"id": 6, "type": "sub", "lang": "fre", "codec": "ass", "default": true},
            {"id": 9, "type": "sub", "codec": "subrip", "external": true,
             "external-filename": "/media/Movie.en.srt"}
        ])
        .to_string(),
    )
    .expect("sample tracks")
}

#[test]
fn track_resolution_follows_upstream_fallbacks() {
    let tracks = sample_tracks();

    // Default: nothing is asked of mpv (mpv's own default stands). It is not
    // "disable": `select_track(kind, None)` means no track.
    assert_eq!(
        resolve_audio(&AudioSelection::Default, &tracks, "en"),
        TrackPick::Leave
    );
    assert_eq!(
        resolve_subtitle(&SubtitleSelection::Default, &tracks, "en"),
        TrackPick::Leave
    );

    // Disabled is a real "off" for a file with a picture.
    assert_eq!(
        resolve_audio(&AudioSelection::Disabled, &tracks, "en"),
        TrackPick::Disable
    );

    // A language pick uses the preference order and the first match.
    assert_eq!(
        resolve_audio(&AudioSelection::Preferred, &tracks, "ja, en"),
        TrackPick::Select { id: 3 }
    );
    // A full tag outranks the language it belongs to.
    assert_eq!(
        resolve_audio(
            &AudioSelection::Language {
                tag: "en".to_owned()
            },
            &tracks,
            ""
        ),
        TrackPick::Select { id: 2 }
    );
    // An id that is not there falls back to the preference.
    assert_eq!(
        resolve_audio(&AudioSelection::Track { id: 99 }, &tracks, "en"),
        TrackPick::Select { id: 2 }
    );
    // External tracks are kept out of the subtitle language matching, and a
    // file pick gets its own track id.
    assert_eq!(
        resolve_subtitle(
            &SubtitleSelection::External {
                file: "/media/Movie.en.srt".to_owned(),
                track: 0
            },
            &tracks,
            ""
        ),
        TrackPick::Select { id: 9 }
    );
    // Subtitles about nothing asked for show nothing.
    assert_eq!(
        resolve_subtitle(&SubtitleSelection::Preferred, &tracks, "de"),
        TrackPick::Disable
    );
    assert_eq!(
        resolve_subtitle(&SubtitleSelection::Default, &tracks, "de"),
        TrackPick::Leave
    );

    // The plan carries only the commands that are real calls.
    let plan = initial_selection_plan(
        &AudioSelection::Preferred,
        &SubtitleSelection::Disabled,
        &tracks,
        "ja",
        "",
    );
    let commands = plan.commands();
    assert_eq!(commands.len(), 2);
    assert_eq!(commands[0].1, Some(3));
    assert_eq!(commands[1].1, None);

    // Audio disabled with no picture at all is left to mpv (an audio-only
    // file would otherwise end at once).
    let audio_only = TrackList::parse(
        &json!([{"id": 1, "type": "audio", "lang": "eng", "codec": "mp3"}]).to_string(),
    )
    .unwrap();
    assert_eq!(
        resolve_audio(&AudioSelection::Disabled, &audio_only, "en"),
        TrackPick::Leave
    );

    // Labels number the tracks of their kind, 1-based.
    let labels = tracks.labels(TrackType::Audio);
    assert_eq!(labels[0].0, "2");
    assert_eq!(labels[0].1, "Track 1 \u{2014} English \u{2014} Main (aac, 2 ch)");
    let labels = tracks.labels(TrackType::Sub);
    assert_eq!(labels[2].1, "Track 3 (subrip)");
}

// ---------------------------------------------------------------------------
// Parameter persistence and the engine planner
// ---------------------------------------------------------------------------

/// A full `Video` value from the committed `.gpls` oracle, so the
/// `AvParams` ↔ `Video` mapping is proved on the real 71-field record.
fn sample_video_value() -> Value {
    let text = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/gpls/cases/save_as_different_base_dir.json"),
    )
    .expect("the full-record fixture is committed");
    let fixture: Value = serde_json::from_str(&text).expect("the fixture is JSON");
    let dump: Value = serde_json::from_str(
        fixture["expected_dumps_text"]
            .as_str()
            .expect("the expected dump"),
    )
    .expect("the expected dump is JSON");
    dump["videos"][0].clone()
}

#[test]
fn every_parameter_round_trips_through_the_video_model_and_the_gpls_text() {
    let base = sample_video_value();
    let mut video: Video = serde_json::from_value(base.clone()).expect("a Video record");

    let mut params = AvParams {
        audio_selection: AudioSelection::Language {
            tag: "jpn".to_owned(),
        },
        subtitle_selection: SubtitleSelection::Site {
            language: "en".to_owned(),
            source: "auto".to_owned(),
        },
        audio_delay_ms: -1250,
        subtitle_delay_ms: 250,
        audio_channel_mode: AudioChannelMode::Headphones,
        subtitle_encoding: "GB18030".to_owned(),
        external_audio: vec!["/media/Movie.en.ac3".to_owned()],
        external_subtitles: vec!["/media/Movie.en.srt".to_owned()],
        audio_languages: "ja, en".to_owned(),
        subtitle_languages: "en".to_owned(),
        discover_audio: false,
        discover_subtitles: false,
        volume: 1.5,
        volume_max: 200,
        is_muted: false,
        ..AvParams::from_video(&video)
    };
    params.audio_effects = player_core::avparams::filters::with_preset(
        &params.audio_effects,
        "rock",
    );
    params.audio_effects = player_core::avparams::filters::with_band(
        &params.audio_effects,
        4,
        3.0,
    );
    params.subtitle_style = SubtitleStyle {
        size: 150,
        margin: 100,
        color: "#123456".to_owned(),
        font: "JetBrains Mono".to_owned(),
        bold: true,
        outline: SubtitleOutline::Thick,
        outline_color: "#112233".to_owned(),
        shadow: false,
        shadow_color: "#445566".to_owned(),
        background: true,
        background_color: "#000080".to_owned(),
    };
    params.patch_video(&mut video);

    // The `.gpls` text saves and reads back every field. A real file is
    // needed: a local entry that is not there is skipped on load.
    let directory = tempfile::tempdir().expect("a temp directory");
    let media = directory.path().join("oracle.mkv");
    std::fs::write(&media, b"").expect("a placeholder media file");
    video.uri = media.to_string_lossy().into_owned();
    let single = json!({"format": "gridplayer-playlist", "videos": [video]});
    let parsed = parse_playlist_text(&single.to_string(), None).expect("a one-video playlist");
    let first = parsed.playlist.videos.first().expect("one video");
    assert_eq!(first.audio_selection, params.audio_selection);
    assert_eq!(first.subtitle_selection, params.subtitle_selection);
    assert_eq!(first.audio_delay_ms, -1250);
    assert_eq!(first.subtitle_delay_ms, 250);
    assert_eq!(
        AvParams::from_video(first),
        params,
        "every stored field comes back"
    );

    // And every selection variant survives a save/reload.
    let mut document: PlaylistDocument = parsed;
    let variants = vec![
        AudioSelection::Default,
        AudioSelection::Preferred,
        AudioSelection::Disabled,
        AudioSelection::Track { id: 3 },
        AudioSelection::Language {
            tag: "ja".to_owned(),
        },
        AudioSelection::External {
            file: "/media/Movie.ac3".to_owned(),
            track: 2,
        },
    ];
    let subtitle_variants = vec![
        SubtitleSelection::Disabled,
        SubtitleSelection::Preferred,
        SubtitleSelection::Default,
        SubtitleSelection::Track { id: 4 },
        SubtitleSelection::Language {
            tag: "en".to_owned(),
        },
        SubtitleSelection::External {
            file: "/media/Movie.en.srt".to_owned(),
            track: 0,
        },
        SubtitleSelection::Site {
            language: "en".to_owned(),
            source: "own".to_owned(),
        },
    ];
    for audio in &variants {
        for subtitle in &subtitle_variants {
            document.playlist.videos[0].audio_selection = audio.clone();
            document.playlist.videos[0].subtitle_selection = subtitle.clone();
            let text = serialize_playlist(&document, None);
            let reloaded = parse_playlist_text(&text, None).expect("a re-readable playlist");
            let video = reloaded.playlist.videos.first().expect("one video");
            assert_eq!(&video.audio_selection, audio, "{audio:?}");
            assert_eq!(&video.subtitle_selection, subtitle, "{subtitle:?}");
        }
    }
    assert_eq!(variants.len() * subtitle_variants.len(), 42);
}

#[test]
fn the_planner_runs_against_a_fake_session() {
    use player_core::engine::{FakeMpvBackend, MediaSource, PlayerSession};

    let backend = FakeMpvBackend::new();
    backend.set_fake_track_list(
        &json!([{"id": 2, "type": "audio", "lang": "jpn", "codec": "ac3", "channels": 6}])
            .to_string(),
    );
    let session = PlayerSession::open(
        "oracle".to_owned(),
        MediaSource::local("/tmp/oracle.mkv").expect("a local path"),
        backend.clone(),
        Arc::new(|| {}),
        false,
    )
    .expect("a fake session");

    // The track list read goes through the same lock.
    let tracks = TrackList::parse(&session.av_track_list_json().expect("track list")).unwrap();
    assert_eq!(tracks.audio().len(), 1);

    let mut applier = AvApplier::new();
    let mut params = AvParams {
        audio_channel_mode: AudioChannelMode::Mono,
        ..AvParams::default()
    };
    let mut commands = Vec::new();
    commands.extend(applier.plan_audio_delay(&params));
    commands.extend(applier.plan_subtitle_delay(&params));
    commands.extend(applier.plan_chain(&params, 2, &Capabilities::unknown(), None));
    commands.extend(applier.plan_subtitle_style(
        &params,
        &player_core::avparams::subtitles::SubtitleView::default(),
        &SubtitleLimits::default(),
    ));
    params.audio_delay_ms = 50;
    commands.extend(applier.plan_audio_delay(&params));
    commands.push(SessionCommand::SelectTrack {
        kind: player_core::engine::TrackKind::Audio,
        id: Some(2),
    });
    let ran = player_core::avparams::session_params::apply_to_session(&session, &commands)
        .expect("the commands apply");
    assert_eq!(ran.len(), commands.len());

    let property_names: Vec<String> = backend
        .custom_property_calls()
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert!(property_names.contains(&"audio-delay".to_owned()));
    assert!(property_names.contains(&"sub-delay".to_owned()));
    assert!(property_names.contains(&"af".to_owned()));
    assert!(property_names.contains(&"sub-scale".to_owned()));
    assert!(property_names.contains(&"sub-pos".to_owned()));
    // `sub-delay` was sent once, at 0; the second plan sent 0.05 only.
    let delays: Vec<String> = backend
        .custom_property_calls()
        .into_iter()
        .filter(|(name, _)| name == "audio-delay")
        .map(|(_, value)| value)
        .collect();
    assert_eq!(delays, vec!["0.0".to_owned(), "0.05".to_owned()]);
    assert!(backend.calls().iter().any(|call| matches!(
        call,
        player_core::engine::BackendCall::Track {
            kind: player_core::engine::TrackKind::Audio,
            id: Some(2)
        }
    )));

    // Closing the session refuses further commands: no access after teardown.
    session.close();
    assert!(session.set_av_property("audio-delay", "0.1").is_err());
}
