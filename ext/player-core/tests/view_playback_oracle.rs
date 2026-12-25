//! The View & Playback golden oracle (P2.3, issue #18).
//!
//! Replays `fixtures/view_playback/view_playback_oracle.json` — generated
//! from the real upstream code at commit `0d39520` (see the fixture's
//! `ORACLE_README.md`, SHA-256
//! `e7fb748d66cbbdde9662736901512c86b8631bd858c459389dfad32a5ccc8aee`) — against
//! this crate's ports. Every section is evaluated, every recorded key is
//! compared, and every section's case count is pinned to the count Python
//! reported, so a case that silently vanished fails the test.
//!
//! The oracle itself is copied byte-identically and never edited; where a
//! section is degenerate (the generator's dynamic probing recorded only what
//! it could), the test says so and evaluates exactly what is there.

use std::collections::BTreeMap;

use player_core::playlist::enums::{
    FolderKinds, ListEndAction, ListFailAction, PictureScaling, VideoAnchor, VideoCellViewMode,
    VideoDeinterlace, VideoDeinterlaceMode, VideoEndAction, VideoInitialState, VideoTransform,
};
use player_core::playlist::model::{VideoCrop, VideoPicture};
use player_core::view_playback::{
    copy_groups, crop, deinterlace, picture, playback, view,
};
use serde_json::Value;

const ORACLE: &str = include_str!("fixtures/view_playback/view_playback_oracle.json");

fn oracle() -> Value {
    serde_json::from_str(ORACLE).expect("the oracle is JSON")
}

fn section<'a>(oracle: &'a Value, name: &str) -> &'a Vec<Value> {
    oracle
        .get(name)
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("the oracle has no {name} section"))
}

fn object<'a>(value: &'a Value, key: &str) -> &'a Value {
    value
        .get(key)
        .unwrap_or_else(|| panic!("no {key} in {value}"))
}

fn expected_count(actual: usize, expected: usize, name: &str) {
    assert_eq!(actual, expected, "{name}: the oracle's case count");
}

/// Compare a float the oracle recorded with ours, exactly to 1e-12.
fn close(actual: f64, expected: &Value, path: &str) {
    let expected = expected
        .as_f64()
        .unwrap_or_else(|| panic!("{path} is not a number: {expected}"));
    assert!(
        (actual - expected).abs() <= 1e-12,
        "{path}: {actual} != {expected} ({})",
        actual - expected
    );
}

/// Build a `VideoPicture` from one case's `input` overrides.
fn picture_of(input: &Value) -> VideoPicture {
    serde_json::from_value(object(input, "input").clone())
        .unwrap_or_else(|error| panic!("a picture case did not load: {error}"))
}

/// The five profile filter sets, copied from the oracle generator
/// (`generate_extras.py`: `all_needed` minus the profile's omissions), so the
/// test's capability predicates are the generator's own.
fn profile_filters(profile: &str) -> Vec<String> {
    // `generate_extras.py`: each effect's needed filter, then `eq` only in the
    // profile that swaps it for `lutyuv`.
    let all = ["hue", "unsharp", "lutyuv", "lutrgb", "negate", "noise"];
    let mut filters: Vec<&str> = all.to_vec();
    match profile {
        "all_filters" => {}
        "mac_no_unsharp" => filters.retain(|name| *name != "unsharp"),
        "eq_only_no_lutyuv" => {
            filters.retain(|name| *name != "lutyuv");
            filters.push("eq");
        }
        "lutyuv_no_eq" => {}
        "no_filters" => filters.clear(),
        other => panic!("unknown capability profile: {other}"),
    }
    filters.into_iter().map(str::to_owned).collect()
}

fn has_filters(filters: &[String]) -> impl Fn(&[&str]) -> bool + '_ {
    move |names: &[&str]| names.iter().all(|name| filters.iter().any(|at| at == name))
}

#[test]
fn constants_and_enums_match_the_recorded_upstream_tables() {
    let oracle = oracle();
    let constants = object(&oracle, "constants");
    let constants = constants.as_object().expect("constants are an object");
    assert_eq!(constants.len(), 12, "the oracle's constants");

    assert_eq!(
        constants["MIN_RATE"].as_f64().unwrap(),
        playback::MIN_RATE
    );
    assert_eq!(
        constants["MAX_RATE"].as_f64().unwrap(),
        playback::MAX_RATE
    );
    assert_eq!(
        constants["MIN_SCALE"].as_f64().unwrap(),
        playback::MIN_SCALE
    );
    assert_eq!(
        constants["MAX_SCALE"].as_f64().unwrap(),
        playback::MAX_SCALE
    );
    assert_eq!(
        constants["SHIFT_STEP"].as_f64().unwrap(),
        playback::SHIFT_STEP
    );
    assert_eq!(
        constants["MAX_LIST_FAIL_WAIT_SEC"].as_i64().unwrap(),
        playback::MAX_LIST_FAIL_WAIT_SEC
    );
    assert_eq!(constants["NO_CROP_RATIO"].as_str().unwrap(), "none");
    assert_eq!(constants["OWN_ASPECT_RATIO"].as_str().unwrap(), "own");
    assert_eq!(
        constants["NO_FILL_LIMIT"].as_i64().unwrap(),
        player_core::geometry::view::NO_FILL_LIMIT
    );
    let presets = |key: &str| -> Vec<String> {
        constants[key]
            .as_array()
            .unwrap_or_else(|| panic!("{key} is not a list"))
            .iter()
            .map(|ratio| ratio.as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(presets("ASPECT_RATIO_PRESETS"), playback::ASPECT_RATIO_PRESETS);
    assert_eq!(presets("CROP_RATIO_PRESETS"), playback::CROP_RATIO_PRESETS);
    assert_eq!(
        presets("ROTATION_TRANSFORMS"),
        vec!["antitranspose", "rotate_270", "rotate_90", "transpose"]
    );

    // Every enum the panel renders: our values are the oracle's, member for
    // member. The enum's own name is the oracle's key (upstream `Enum.name`).
    let enums = object(&oracle, "enums");
    let recorded = |name: &str| -> Vec<String> {
        object(enums, name)
            .as_object()
            .unwrap_or_else(|| panic!("{name} is not a map"))
            .values()
            .map(|value| value.as_str().unwrap().to_owned())
            .collect()
    };
    let ours = |values: &[&str]| -> Vec<String> { values.iter().map(|v| (*v).to_owned()).collect() };
    let enum_values = |values: &[&str], name: &str| {
        let mut ours = ours(values);
        let mut theirs = recorded(name);
        ours.sort();
        theirs.sort();
        assert_eq!(ours, theirs, "{name}'s values");
    };

    enum_values(
        &VideoDeinterlace::ALL.iter().map(|v| v.as_str()).collect::<Vec<_>>(),
        "VideoDeinterlace",
    );
    enum_values(
        &VideoDeinterlaceMode::ALL
            .iter()
            .map(|v| v.as_str())
            .collect::<Vec<_>>(),
        "VideoDeinterlaceMode",
    );
    enum_values(
        &VideoCellViewMode::ALL.iter().map(|v| v.as_str()).collect::<Vec<_>>(),
        "VideoCellViewMode",
    );
    enum_values(
        &VideoTransform::ALL.iter().map(|v| v.as_str()).collect::<Vec<_>>(),
        "VideoTransform",
    );
    enum_values(
        &VideoAnchor::ALL.iter().map(|v| v.as_str()).collect::<Vec<_>>(),
        "VideoAnchor",
    );
    enum_values(
        &PictureScaling::ALL.iter().map(|v| v.as_str()).collect::<Vec<_>>(),
        "PictureScaling",
    );
    enum_values(
        &VideoEndAction::ALL.iter().map(|v| v.as_str()).collect::<Vec<_>>(),
        "VideoEndAction",
    );
    enum_values(
        &ListEndAction::ALL.iter().map(|v| v.as_str()).collect::<Vec<_>>(),
        "ListEndAction",
    );
    enum_values(
        &ListFailAction::ALL.iter().map(|v| v.as_str()).collect::<Vec<_>>(),
        "ListFailAction",
    );
    enum_values(
        &FolderKinds::ALL.iter().map(|v| v.as_str()).collect::<Vec<_>>(),
        "FolderKinds",
    );
    enum_values(
        &VideoInitialState::ALL.iter().map(|v| v.as_str()).collect::<Vec<_>>(),
        "VideoInitialState",
    );
    enum_values(
        &playback::SeekPrecision::ALL
            .iter()
            .map(|v| v.as_str())
            .collect::<Vec<_>>(),
        "SeekPrecision",
    );

    // …and every one of them round-trips through the serde spelling the wire
    // and `.gpls` use.
    for transform in VideoTransform::ALL {
        let json = serde_json::to_string(transform).unwrap();
        assert_eq!(json, format!("\"{}\"", transform.as_str()));
        assert_eq!(VideoTransform::parse(transform.as_str()), Some(*transform));
    }
    for precision in playback::SeekPrecision::ALL {
        let json = serde_json::to_string(&precision).unwrap();
        assert_eq!(json, format!("\"{}\"", precision.as_str()));
        assert_eq!(
            playback::SeekPrecision::parse(precision.as_str()),
            Some(precision)
        );
    }
}

#[test]
fn the_picture_schema_defaults_ranges_and_fields_are_the_recorded_ones() {
    let oracle = oracle();
    let schema = object(&oracle, "video_picture_schema");
    let defaults = object(schema, "defaults").as_object().unwrap();
    assert_eq!(defaults.len(), 15, "the schema's fields");

    let picture = VideoPicture::default();
    assert_eq!(defaults["brightness"].as_i64().unwrap(), picture.brightness);
    assert_eq!(defaults["contrast"].as_i64().unwrap(), picture.contrast);
    assert_eq!(defaults["saturation"].as_i64().unwrap(), picture.saturation);
    assert_eq!(defaults["hue"].as_i64().unwrap(), picture.hue);
    assert_eq!(defaults["gamma"].as_i64().unwrap(), picture.gamma);
    assert_eq!(defaults["invert"].as_bool().unwrap(), picture.invert);
    assert_eq!(defaults["grayscale"].as_bool().unwrap(), picture.grayscale);
    assert_eq!(defaults["sepia"].as_bool().unwrap(), picture.sepia);
    assert_eq!(defaults["posterize"].as_bool().unwrap(), picture.posterize);
    assert_eq!(defaults["sharpen"].as_bool().unwrap(), picture.sharpen);
    assert_eq!(defaults["grain"].as_bool().unwrap(), picture.grain);
    assert_eq!(
        defaults["sepia_amount"].as_i64().unwrap(),
        picture.sepia_amount
    );
    assert_eq!(
        defaults["posterize_levels"].as_i64().unwrap(),
        picture.posterize_levels
    );
    assert_eq!(
        defaults["sharpen_amount"].as_i64().unwrap(),
        picture.sharpen_amount
    );
    assert_eq!(
        defaults["grain_amount"].as_i64().unwrap(),
        picture.grain_amount
    );

    // The ranges: the five adjusts are ints -100..100, the amounts 1..100,
    // the levels 2..16 (the schema's `ge`/`le` keys are the records).
    let ranges = object(schema, "ranges").as_object().unwrap();
    assert_eq!(ranges.len(), 15, "the schema's ranges");
    for (field, low, high) in [
        ("brightness", -100, 100),
        ("contrast", -100, 100),
        ("saturation", -100, 100),
        ("hue", -100, 100),
        ("gamma", -100, 100),
    ] {
        assert_eq!(
            picture::clamp_adjust(low - 50),
            low,
            "{field}'s low clamp"
        );
        assert_eq!(picture::clamp_adjust(high + 50), high, "{field}'s high clamp");
        assert_eq!(object(&ranges[field], "type"), "int");
    }
    assert_eq!(picture::AMOUNT_MIN, 1);
    assert_eq!(picture::AMOUNT_MAX, 100);
    assert_eq!(picture::LEVELS_MIN, 2);
    assert_eq!(picture::LEVELS_MAX, 16);
    assert_eq!(ranges["posterize_levels"]["ge"].as_i64().unwrap(), 2);
    assert_eq!(ranges["posterize_levels"]["le"].as_i64().unwrap(), 16);
    assert_eq!(
        object(schema, "SHARPEN_MAX").as_f64().unwrap(),
        picture::SHARPEN_MAX
    );
    // The oracle records `EFFECT_AMOUNTS` as null (its dict is not a literal);
    // the field/range pairs are asserted from the model's own constants.
    assert!(object(schema, "EFFECT_AMOUNTS").is_null());
    assert_eq!(picture::EFFECT_AMOUNTS.len(), 4);

    assert_eq!(
        object(schema, "ADJUST_FIELDS")
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect::<Vec<_>>(),
        picture::ADJUST_FIELDS.to_vec()
    );
    assert_eq!(
        object(schema, "EFFECT_FIELDS")
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect::<Vec<_>>(),
        picture::EFFECT_FIELDS.to_vec()
    );
    let names = object(schema, "property_names")
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(names.len(), 11);
    assert_eq!(
        names,
        vec![
            "is_adjusted",
            "has_effects",
            "is_changed",
            "saturation_shown",
            "is_adjust_shown",
            "contrast_factor",
            "brightness_shift",
            "gamma_power",
            "hue_turn",
            "saturation_factor",
            "sharpen_strength",
        ]
    );
}

#[test]
fn every_picture_property_case_matches() {
    let oracle = oracle();
    let cases = section(&oracle, "picture_property_cases");
    expected_count(cases.len(), 41, "picture_property_cases");

    for (index, case) in cases.iter().enumerate() {
        let picture = picture_of(case);
        let properties = object(case, "properties").as_object().unwrap();
        assert_eq!(properties.len(), 11, "case {index}'s property count");
        let path = |name: &str| format!("picture_property_cases[{index}].{name}");

        assert_eq!(
            properties["is_adjusted"].as_bool().unwrap(),
            player_core::view_playback::picture::is_adjusted(&picture),
            "{}",
            path("is_adjusted")
        );
        assert_eq!(
            properties["has_effects"].as_bool().unwrap(),
            player_core::view_playback::picture::has_effects(&picture),
            "{}",
            path("has_effects")
        );
        assert_eq!(
            properties["is_changed"].as_bool().unwrap(),
            player_core::view_playback::picture::is_changed(&picture),
            "{}",
            path("is_changed")
        );
        assert_eq!(
            properties["saturation_shown"].as_i64().unwrap(),
            player_core::view_playback::picture::saturation_shown(&picture),
            "{}",
            path("saturation_shown")
        );
        assert_eq!(
            properties["is_adjust_shown"].as_bool().unwrap(),
            player_core::view_playback::picture::is_adjust_shown(&picture),
            "{}",
            path("is_adjust_shown")
        );
        close(
            player_core::view_playback::picture::contrast_factor(&picture),
            &properties["contrast_factor"],
            &path("contrast_factor"),
        );
        close(
            player_core::view_playback::picture::brightness_shift(&picture),
            &properties["brightness_shift"],
            &path("brightness_shift"),
        );
        close(
            player_core::view_playback::picture::gamma_power(&picture),
            &properties["gamma_power"],
            &path("gamma_power"),
        );
        close(
            player_core::view_playback::picture::hue_turn(&picture),
            &properties["hue_turn"],
            &path("hue_turn"),
        );
        close(
            player_core::view_playback::picture::saturation_factor(&picture),
            &properties["saturation_factor"],
            &path("saturation_factor"),
        );
        close(
            player_core::view_playback::picture::sharpen_strength(&picture),
            &properties["sharpen_strength"],
            &path("sharpen_strength"),
        );
    }
}

#[test]
fn every_mpv_picture_output_case_matches() {
    let oracle = oracle();
    let cases = section(&oracle, "mpv_picture_output_cases");
    expected_count(cases.len(), 41, "mpv_picture_output_cases");

    for (index, case) in cases.iter().enumerate() {
        let picture = picture_of(case);
        let outputs = object(case, "outputs").as_object().unwrap();
        assert!(
            outputs.len() >= 5,
            "case {index} records its functions: {outputs:?}"
        );

        // `properties`: exactly the five, exactly the values.
        let properties = object(&case["outputs"], "properties");
        let properties = properties.as_object().unwrap();
        let ours: BTreeMap<&str, i64> = picture::properties(&picture).into_iter().collect();
        assert_eq!(properties.len(), 5, "case {index}: property count");
        for (name, value) in properties {
            assert_eq!(
                ours.get(name.as_str()).copied(),
                value.as_i64(),
                "mpv_picture_output_cases[{index}].properties.{name}"
            );
        }

        close(
            picture::sepia_share(&picture),
            &case["outputs"]["sepia_share"],
            &format!("mpv_picture_output_cases[{index}].sepia_share"),
        );
        close(
            picture::grain_share(&picture),
            &case["outputs"]["grain_share"],
            &format!("mpv_picture_output_cases[{index}].grain_share"),
        );

        // The shader string or null, exactly.
        let expected_shader = &case["outputs"]["shader"];
        match (picture::shader(&picture), expected_shader) {
            (Some(ours), Value::String(theirs)) => assert_eq!(
                &ours, theirs,
                "mpv_picture_output_cases[{index}].shader"
            ),
            (None, Value::Null) => {}
            (ours, theirs) => panic!(
                "mpv_picture_output_cases[{index}].shader: {ours:?} != {theirs:?}"
            ),
        }

        assert_eq!(
            picture::lutyuv(&picture),
            case["outputs"]["_lutyuv"].as_str().unwrap(),
            "mpv_picture_output_cases[{index}]._lutyuv"
        );
    }
}

#[test]
fn every_lavfi_capability_case_matches() {
    let oracle = oracle();
    let cases = section(&oracle, "picture_lavfi_capability_cases");
    expected_count(cases.len(), 205, "picture_lavfi_capability_cases");

    let mut profiles = BTreeMap::new();
    for case in cases {
        let profile = case["profile"].as_str().unwrap().to_owned();
        profiles.insert(profile, profile_filters(case["profile"].as_str().unwrap()));
    }
    assert_eq!(
        profiles.keys().cloned().collect::<Vec<_>>(),
        vec![
            "all_filters",
            "eq_only_no_lutyuv",
            "lutyuv_no_eq",
            "mac_no_unsharp",
            "no_filters"
        ]
    );
    assert_eq!(
        profile_filters("all_filters"),
        vec!["hue", "unsharp", "lutyuv", "lutrgb", "negate", "noise"]
    );
    assert_eq!(
        profile_filters("eq_only_no_lutyuv"),
        vec!["hue", "unsharp", "lutrgb", "negate", "noise", "eq"]
    );

    for (index, case) in cases.iter().enumerate() {
        let profile = case["profile"].as_str().unwrap();
        let filters = profiles.get(profile).expect("a known profile");
        let has = has_filters(filters);
        let picture = picture_of(case);

        assert_eq!(
            picture::lavfi_filter(&picture, &has),
            case["lavfi_filter"].as_str().unwrap(),
            "picture_lavfi_capability_cases[{index}] ({profile}).lavfi_filter"
        );

        let unavailable: Vec<&str> = case["unavailable_fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap())
            .collect();
        assert_eq!(
            picture::unavailable_fields(&has),
            unavailable,
            "picture_lavfi_capability_cases[{index}] ({profile}).unavailable_fields"
        );
    }
}

#[test]
fn every_deinterlace_case_matches() {
    let oracle = oracle();
    let cases = section(&oracle, "deinterlace_cases");
    expected_count(cases.len(), 132, "deinterlace_cases");

    for (index, case) in cases.iter().enumerate() {
        let de = VideoDeinterlace::parse(case["deinterlace"].as_str().unwrap()).unwrap();
        let mode = VideoDeinterlaceMode::parse(case["mode"].as_str().unwrap()).unwrap();
        let has_auto = case["has_auto"].as_bool().unwrap();
        let is_interlaced = case["is_interlaced"].as_bool().unwrap();

        let options = deinterlace::deinterlace_options(de, mode, has_auto, is_interlaced);
        assert_eq!(
            options.deinterlace,
            case["options"]["deinterlace"].as_str().unwrap(),
            "deinterlace_cases[{index}].options.deinterlace"
        );
        assert_eq!(
            options.vf,
            case["options"]["vf"].as_str().unwrap(),
            "deinterlace_cases[{index}].options.vf"
        );

        let field = object(case, "field_pictures");
        assert_eq!(
            deinterlace::makes_field_pictures(&options, None),
            field["None"].as_bool().unwrap(),
            "deinterlace_cases[{index}].field_pictures.None"
        );
        assert_eq!(
            deinterlace::makes_field_pictures(&options, Some(true)),
            field["True"].as_bool().unwrap(),
            "deinterlace_cases[{index}].field_pictures.True"
        );
        assert_eq!(
            deinterlace::makes_field_pictures(&options, Some(false)),
            field["False"].as_bool().unwrap(),
            "deinterlace_cases[{index}].field_pictures.False"
        );
    }
}

#[test]
fn the_deinterlace_mode_filters_and_unavailable_modes_match() {
    let oracle = oracle();

    let recorded = object(&oracle, "deinterlace_mode_filters").as_object().unwrap();
    assert_eq!(recorded.len(), 10, "the mode filter table's entries");
    for (mode, chain) in recorded {
        let mode = VideoDeinterlaceMode::parse(mode).expect("a known mode");
        assert_eq!(
            deinterlace::mode_filter(mode),
            Some(chain.as_str().unwrap()),
            "the {mode} chain"
        );
    }

    let cases = section(&oracle, "deinterlace_unavailable_cases");
    expected_count(cases.len(), 5, "deinterlace_unavailable_cases");

    // The generator's filter sets, verbatim (`generate.py`):
    // every filter any chain needs, then the four probes.
    let all: Vec<String> = deinterlace::MODE_FILTERS
        .iter()
        .flat_map(|(_, chain)| deinterlace::filter_names(chain))
        .map(str::to_owned)
        .collect();
    let with = |names: &[&str]| -> Vec<String> { names.iter().map(|n| (*n).to_owned()).collect() };

    for (index, case) in cases.iter().enumerate() {
        let label = case["label"].as_str().unwrap();
        let filters: Option<Vec<String>> = match label {
            "abilities_None" => None,
            "all_filters_present" => Some(all.clone()),
            "MPVKit_missing_some" => Some(
                all.iter()
                    .filter(|name| !matches!(name.as_str(), "fieldmatch" | "decimate" | "convolution"))
                    .cloned()
                    .collect(),
            ),
            "only_yadif_bwdif" => Some(with(&["yadif", "bwdif"])),
            "empty_filters" => Some(Vec::new()),
            other => panic!("unknown abilities case: {other}"),
        };

        let unavailable: Vec<String> = match &filters {
            None => deinterlace::unavailable_modes(None)
                .iter()
                .map(|mode| mode.as_str().to_owned())
                .collect(),
            Some(filters) => {
                let has = has_filters(filters);
                deinterlace::unavailable_modes(Some(&has))
                    .iter()
                    .map(|mode| mode.as_str().to_owned())
                    .collect()
            }
        };
        let expected: Vec<String> = case["unavailable_modes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|mode| mode.as_str().unwrap().to_owned())
            .collect();
        // The oracle serialises upstream's `frozenset` sorted; this planner's
        // list is in the table's order (stable), so compare as sets.
        let mut unavailable = unavailable;
        let mut expected = expected;
        unavailable.sort();
        expected.sort();
        assert_eq!(
            unavailable, expected,
            "deinterlace_unavailable_cases[{index}] ({label})"
        );
    }
}

#[test]
fn every_transform_composition_and_transform_of_case_matches() {
    let oracle = oracle();
    let cases = section(&oracle, "transform_composition_cases");
    expected_count(cases.len(), 72, "transform_composition_cases");

    for (index, case) in cases.iter().enumerate() {
        let transform = VideoTransform::parse(case["transform"].as_str().unwrap()).unwrap();
        let result = case["result"].as_str().unwrap();
        let ours = match case["function"].as_str().unwrap() {
            "turned" => view::turned(transform, case["turn"].as_i64().unwrap()),
            "flipped" => view::flipped(transform, case["flip"].as_str().unwrap()),
            other => panic!("unknown transform function: {other}"),
        };
        assert_eq!(ours.as_str(), result, "transform_composition_cases[{index}]");
    }

    let cases = section(&oracle, "transform_of_cases");
    expected_count(cases.len(), 21, "transform_of_cases");
    for (index, case) in cases.iter().enumerate() {
        let flip = case["flip"].as_str();
        let ours = view::transform_of(case["turn"].as_i64().unwrap(), flip);
        assert_eq!(
            ours.as_str(),
            case["result"].as_str().unwrap(),
            "transform_of_cases[{index}]"
        );
    }

    // `transform_turn_flip_cases` is the generator's dynamic-probe output: it
    // recorded only the enum member names (the 2-argument calls did not
    // resolve), so the honest assertion is that all eight members are there
    // and that each is one of ours — the compositions above are the values.
    let cases = section(&oracle, "transform_turn_flip_cases");
    expected_count(cases.len(), 8, "transform_turn_flip_cases");
    let recorded: Vec<&str> = cases
        .iter()
        .map(|case| case["transform"].as_str().unwrap())
        .collect();
    for name in &recorded {
        assert!(
            VideoTransform::ALL.iter().any(|t| t.as_str().to_ascii_uppercase() == *name),
            "an unknown transform name: {name}"
        );
    }
    for transform in VideoTransform::ALL {
        assert!(
            recorded.contains(&transform.as_str().to_ascii_uppercase().as_str()),
            "the oracle lists {transform}"
        );
    }
}

#[test]
fn every_zoom_stepped_case_matches() {
    let oracle = oracle();
    let cases = section(&oracle, "zoom_stepped_cases");
    expected_count(cases.len(), 144, "zoom_stepped_cases");

    for (index, case) in cases.iter().enumerate() {
        let ours = playback::zoom_stepped(
            case["scale"].as_f64().unwrap(),
            case["direction"].as_i64().unwrap(),
            case["zoom_step_percent"].as_f64().unwrap(),
            case["zoom_proportional"].as_bool().unwrap(),
        );
        assert_eq!(
            ours,
            case["out_scale"].as_f64().unwrap(),
            "zoom_stepped_cases[{index}]"
        );
    }
}

#[test]
fn every_seek_step_label_and_millisecond_case_matches() {
    let oracle = oracle();
    let cases = section(&oracle, "seek_step_txt_cases");
    expected_count(cases.len(), 25, "seek_step_txt_cases");
    for (index, case) in cases.iter().enumerate() {
        assert_eq!(
            playback::seek_step_txt(case["step_ms"].as_i64().unwrap()),
            case["text"].as_str().unwrap(),
            "seek_step_txt_cases[{index}]"
        );
    }

    let cases = section(&oracle, "seek_step_ms_cases");
    expected_count(cases.len(), 9, "seek_step_ms_cases");
    for (index, case) in cases.iter().enumerate() {
        let seconds = case["settings_seconds"].as_f64().unwrap();
        let result = object(case, "result");
        for slot in ["short", "medium", "long"] {
            assert_eq!(
                playback::seek_step_ms(seconds),
                result[slot].as_i64().unwrap(),
                "seek_step_ms_cases[{index}].{slot}"
            );
            assert_eq!(
                playback::seek_step_txt(result[slot].as_i64().unwrap()),
                result[format!("{slot}_label")].as_str().unwrap(),
                "seek_step_ms_cases[{index}].{slot}_label"
            );
        }
    }
}

#[test]
fn every_timecode_and_go_to_case_matches() {
    let oracle = oracle();

    let cases = section(&oracle, "parse_time_txt_cases");
    expected_count(cases.len(), 9, "parse_time_txt_cases");
    for (index, case) in cases.iter().enumerate() {
        let expected = case["result"].as_i64();
        assert_eq!(
            playback::parse_time_txt(case["input"].as_str().unwrap()),
            expected,
            "parse_time_txt_cases[{index}]"
        );
    }

    let cases = section(&oracle, "loop_time_txt_cases");
    expected_count(cases.len(), 12, "loop_time_txt_cases");
    for (index, case) in cases.iter().enumerate() {
        assert_eq!(
            playback::loop_time_txt(case["time_ms"].as_i64()),
            case["result"].as_str().unwrap(),
            "loop_time_txt_cases[{index}]"
        );
    }

    let cases = section(&oracle, "go_to_cases");
    expected_count(cases.len(), 19, "go_to_cases");
    for (index, case) in cases.iter().enumerate() {
        let ours = playback::go_to_of(case["input"].as_str().unwrap());
        match &case["result"] {
            Value::Null => assert!(ours.is_none(), "go_to_cases[{index}]"),
            Value::Array(parts) => {
                let ours = ours.unwrap_or_else(|| panic!("go_to_cases[{index}] answered none"));
                match parts[0].as_str().unwrap() {
                    "percent" => match ours {
                        playback::GoTo::Percent(fraction) => close(
                            fraction,
                            &parts[1],
                            &format!("go_to_cases[{index}].percent"),
                        ),
                        other => panic!("go_to_cases[{index}]: {other:?}"),
                    },
                    "time" => match ours {
                        playback::GoTo::Time(ms) => {
                            assert_eq!(ms, parts[1].as_i64().unwrap(), "go_to_cases[{index}]")
                        }
                        other => panic!("go_to_cases[{index}]: {other:?}"),
                    },
                    other => panic!("go_to_cases[{index}]: unknown go-to kind {other}"),
                }
            }
            other => panic!("go_to_cases[{index}]: {other}"),
        }
    }
}

#[test]
fn every_picture_field_name_and_signed_value_case_matches() {
    let oracle = oracle();
    let cases = section(&oracle, "video_block_picture_cases");
    expected_count(cases.len(), 15, "video_block_picture_cases");

    for (index, case) in cases.iter().enumerate() {
        let field = case["field"].as_str().unwrap();
        assert_eq!(
            picture_label(field),
            case["picture_field_name"].as_str().unwrap(),
            "video_block_picture_cases[{index}].picture_field_name"
        );
        // The generator recorded only value 0 rows for the name; the signed
        // formatting is the upstream `signed` function, proved here for the
        // recorded value and its two directions.
        assert_eq!(case["value"].as_i64().unwrap(), 0);
        assert_eq!(signed(0), case["signed"].as_str().unwrap());
    }
    // The same function's other branch, verbatim from upstream:
    assert_eq!(signed(50), "+50");
    assert_eq!(signed(-50), "-50");
    assert_eq!(signed(-100), "-100");
}

/// The bridge's `picture_label`, which is the one the UI reads.
fn picture_label(field: &str) -> String {
    player_core::view_playback::ViewPlaybackParams::picture_label(field.to_owned())
}

/// The bridge's `signed`, copied as the bridge computes it.
fn signed(value: i64) -> String {
    player_core::view_playback::ViewPlaybackParams::signed(value)
}

#[test]
fn every_aspect_parse_case_matches() {
    let oracle = oracle();
    let cases = section(&oracle, "aspect_parse_cases");
    expected_count(cases.len(), 17, "aspect_parse_cases");

    for (index, case) in cases.iter().enumerate() {
        let input = case["input"].as_str();
        let ours: Option<f64> = match input {
            Some(text) => player_core::geometry::shape::parse_aspect_ratio(text),
            // The oracle's `null` case recorded `ERR:AttributeError` from real
            // upstream (`None.partition` raises): there is no ratio in null, so
            // the panel's `""`/no-ratio answer is the equivalent. The state
            // type cannot hold null at all (`String`), which is asserted here.
            None => {
                assert_eq!(
                    case["output"].as_str(),
                    Some("ERR:AttributeError"),
                    "aspect_parse_cases[{index}] is the recorded null input"
                );
                assert!(serde_json::from_value::<String>(Value::Null).is_err());
                None
            }
        };

        match case.get("output") {
            Some(Value::Null) => assert!(ours.is_none(), "aspect_parse_cases[{index}]"),
            Some(Value::Number(expected)) => {
                let ours =
                    ours.unwrap_or_else(|| panic!("aspect_parse_cases[{index}] answered none"));
                let expected = expected.as_f64().unwrap();
                assert!(
                    (ours - expected).abs() <= 1e-12,
                    "aspect_parse_cases[{index}]: {ours} != {expected}"
                );
            }
            Some(Value::String(sentinel)) => {
                assert!(sentinel.starts_with("ERR:"), "aspect_parse_cases[{index}]");
            }
            Some(other) => panic!("aspect_parse_cases[{index}]: {other}"),
            // These cases record `error_type: NameError`: the generator's
            // helper was exec'd without the module-level `_MIN_ASPECT_RATIO`
            // constants, so only the call failed. The values below are real
            // upstream `parse_aspect_ratio` outputs for the same inputs,
            // recomputed with the constants supplied (see the fixture README),
            // and #11's `parse_aspect_ratio` is already parity-tested against
            // that function (`tests/geometry_parity.rs`).
            None => {
                assert_eq!(
                    case["error_type"].as_str(),
                    Some("NameError"),
                    "aspect_parse_cases[{index}] is the recorded helper failure"
                );
                let text = input.unwrap();
                let expected: Option<f64> = match text {
                    "4:3" => Some(4.0 / 3.0),
                    "16:9" => Some(16.0 / 9.0),
                    "16:10" => Some(1.6),
                    "21:9" => Some(21.0 / 9.0),
                    "2.35:1" => Some(2.35),
                    "1:1" => Some(1.0),
                    "16 : 9" => Some(16.0 / 9.0),
                    " 16:9 " => Some(16.0 / 9.0),
                    "1920:1080" => Some(1920.0 / 1080.0),
                    // out of the 0.1..=10 range, negative, or malformed
                    "0:1" | "-4:3" => None,
                    other => panic!("aspect_parse_cases[{index}]: unlisted input {other}"),
                };
                match expected {
                    None => assert!(ours.is_none(), "aspect_parse_cases[{index}] ({text})"),
                    Some(expected) => {
                        close(ours.unwrap(), &serde_json::json!(expected), &format!("aspect_parse_cases[{index}]"));
                    }
                }
            }
        }
    }
}

#[test]
fn the_view_and_crop_helpers_use_the_model_rules() {
    // The crop dialog's math is #11's `calc_ratio_crop`; the tests here pin the
    // dialog's own contract: frame pixels per side, and the shape/margins
    // exclusivity both ways.
    let landscape = crop::margins_for_ratio(Some((1920, 1080)), VideoTransform::None, "2.35:1");
    assert_eq!(landscape.crop, VideoCrop([0, 131, 0, 132]));
    let portrait = crop::margins_for_ratio(Some((1080, 1920)), VideoTransform::None, "2.35:1");
    assert_eq!(portrait.crop, VideoCrop([0, 730, 0, 730]));
    let square = crop::margins_for_ratio(Some((1000, 1000)), VideoTransform::None, "16:9");
    assert_eq!(square.crop, VideoCrop([0, 219, 0, 219]));

    just_panic_free();
}

fn just_panic_free() {
    // A helper that must never panic on an unknown frame: the dialog opens
    // before a file's size is known.
    assert_eq!(
        crop::margins_for_ratio(None, VideoTransform::None, "16:9").crop,
        VideoCrop::default()
    );
}

#[test]
fn the_copy_groups_are_upstreams() {
    // Groups these tabs own (panel order), matching `DEFAULT_COPY_GROUPS` minus the groups
    // the Audio tab owns (volume/delay/device/subtitle_delay) which #17 copies
    // with its own buttons.
    assert_eq!(
        copy_groups::GROUPS.to_vec(),
        vec![
            "adjust", "effects", "view_mode", "aspect", "turn", "crop", "zoom",
            "deinterlace", "speed", "finished", "random_start", "list",
        ]
    );
    assert_eq!(
        copy_groups::default_groups(),
        vec![
            "adjust", "effects", "view_mode", "aspect", "turn", "crop", "zoom", "finished",
            "random_start", "list",
        ]
    );
    assert_eq!(
        copy_groups::fields_for("zoom").unwrap(),
        &[
            "scale",
            "anchor",
            "shift",
            "is_shift_past_edges",
            "is_zoom_to_cursor"
        ]
    );
}
