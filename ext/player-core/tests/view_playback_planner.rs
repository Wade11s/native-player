//! The View & Playback planner through the real `ViewPlaybackParams` bridge.
//!
//! No libmpv, no window, no session: the module's own state machine is
//! driven exactly as the TSX controller drives it, and every command list and
//! `view` payload is checked. The command *transport* (`execute`) is covered
//! by `view_playback::session`'s unit tests against a `FakeMpvBackend`; here
//! the planning — the one `vf` chain, the clamps, the crop/split rules — is
//! the subject.

use player_core::playlist::enums::{
    FolderKinds, ListEndAction, ListFailAction, VideoCellViewMode, VideoDeinterlaceMode,
    VideoEndAction, VideoInitialState, VideoTransform,
};
use player_core::playlist::model::{VideoCrop, VideoPicture};
use player_core::playlist::{parse_playlist_text, serialize_playlist};
use player_core::view_playback::ViewPlaybackParams;
use serde_json::{json, Value};

/// A libmpv with every filter the panel's chains can use (as Homebrew's has),
/// including the deinterlacers' and `eq`/`lutyuv`.
const ALL_FILTERS: [&str; 15] = [
    "unsharp",
    "lutyuv",
    "lutrgb",
    "negate",
    "noise",
    "hue",
    "eq",
    "field",
    "scale",
    "convolution",
    "separatefields",
    "bwdif",
    "yadif",
    "fieldmatch",
    "decimate",
];

fn create() -> String {
    ViewPlaybackParams::create("{}".to_owned())
}

fn configure(handle: &str, config: Value) {
    let answer = answer_of(ViewPlaybackParams::configure(
        handle.to_owned(),
        config.to_string(),
    ));
    assert_eq!(answer["ok"], true, "configure: {answer}");
}

fn answer_of(raw: String) -> Value {
    serde_json::from_str(&raw).unwrap_or_else(|error| panic!("not JSON: {raw}: {error}"))
}

fn act(handle: &str, action: Value) -> Value {
    answer_of(ViewPlaybackParams::action(handle.to_owned(), action.to_string()))
}

fn state(handle: &str) -> Value {
    answer_of(ViewPlaybackParams::state(handle.to_owned()))
}

fn commands(answer: &Value) -> Vec<Value> {
    answer["commands"].as_array().cloned().unwrap_or_default()
}

fn vf_of(answer: &Value) -> Option<String> {
    commands(answer).iter().find_map(|command| {
        if command["op"] == "command"
            && command["args"][0] == "vf"
            && command["args"][1] == "set"
        {
            command["args"][2].as_str().map(str::to_owned)
        } else {
            None
        }
    })
}

fn configured(handle: &str) {
    configure(
        handle,
        json!({
            "frame_size": [1920, 1080],
            "has_filters": ALL_FILTERS,
            "has_auto_deinterlace": true,
            "is_interlaced": true,
            "file_orientation": "none",
            "length_ms": 600_000,
        }),
    );
}

#[test]
fn the_picture_chain_is_one_vf_and_an_unchanged_picture_emits_nothing() {
    let handle = create();
    configured(&handle);

    let answer = act(&handle, json!({"type": "setPictureField", "field": "brightness", "value": 50}));
    assert_eq!(answer["ok"], true);
    // The software renderer's chain: eq carries the adjustment (upstream
    // `player.py:692-728`), never an mpv adjust property.
    assert_eq!(
        vf_of(&answer).as_deref(),
        Some("lavfi=[eq=brightness=0.5:contrast=1:saturation=1:gamma=1]")
    );
    assert_eq!(answer["state"]["picture"]["brightness"], 50);

    // Ten identical updates after it: nothing, the chain already sent.
    for _ in 0..10 {
        let repeated = act(
            &handle,
            json!({"type": "setPictureField", "field": "brightness", "value": 50}),
        );
        assert!(commands(&repeated).is_empty(), "{repeated}");
    }

    // A clamp on the field itself, and the state says so.
    let clamped = act(&handle, json!({"type": "setPictureField", "field": "saturation", "value": 500}));
    assert_eq!(clamped["state"]["picture"]["saturation"], 100);
    assert!(vf_of(&clamped).unwrap().contains("saturation=2"));
}

#[test]
fn effects_go_through_lavfi_and_reset_puts_back_the_defaults() {
    let handle = create();
    configured(&handle);

    let answer = act(&handle, json!({"type": "setPictureField", "field": "invert", "value": true}));
    assert_eq!(vf_of(&answer).as_deref(), Some("lavfi=[negate]"));

    let answer = act(&handle, json!({"type": "resetPicture"}));
    assert_eq!(answer["state"]["picture"], json!(VideoPicture::default()));
    assert_eq!(vf_of(&answer).as_deref(), Some(""));

    // The unavailability note: this libmpv lacks unsharp, so sharpen is listed
    // and its filter is left out rather than sent — the chain is already empty,
    // so there is no `vf` call at all.
    configure(&handle, json!({"has_filters": ["lutyuv", "lutrgb", "negate", "noise", "hue", "eq"]}));
    let answer = act(&handle, json!({"type": "setPictureField", "field": "sharpen", "value": true}));
    assert!(vf_of(&answer).is_none(), "{answer}");
    let unavailable = answer["state"]["unavailable"]["picture_fields"]
        .as_array()
        .unwrap();
    assert!(unavailable.iter().any(|name| name == "sharpen"));
}

#[test]
fn deinterlace_turn_and_flip_are_one_chain_in_upstreams_order() {
    let handle = create();
    configured(&handle);

    let answer = act(
        &handle,
        json!({"type": "setDeinterlace", "deinterlace": "on", "mode": "yadif"}),
    );
    // The property that turns mpv's own deinterlacer off, then one vf chain.
    assert!(commands(&answer).iter().any(|command| {
        command["op"] == "set" && command["name"] == "deinterlace" && command["value"] == "no"
    }));
    assert_eq!(
        vf_of(&answer).as_deref(),
        Some("lavfi=[yadif=mode=send_frame]")
    );

    // Turn 90 adds its own entry after the deinterlacer's.
    let answer = act(&handle, json!({"type": "turn", "turn": 90}));
    assert_eq!(
        vf_of(&answer).as_deref(),
        Some("lavfi=[yadif=mode=send_frame],lavfi=[transpose=clock]")
    );
    assert_eq!(answer["view"]["transform"], "rotate_90");

    // A flip then appends after the turn.
    let answer = act(&handle, json!({"type": "flip", "flip": "across"}));
    assert_eq!(
        vf_of(&answer).as_deref(),
        Some("lavfi=[yadif=mode=send_frame],lavfi=[transpose=clock],lavfi=[hflip]")
    );
    assert_eq!(answer["view"]["transform"], "transpose");

    // Reset view: the turn and flip go, the deinterlacing stays.
    let answer = act(&handle, json!({"type": "resetView"}));
    assert_eq!(
        vf_of(&answer).as_deref(),
        Some("lavfi=[yadif=mode=send_frame]")
    );
    assert_eq!(answer["view"]["transform"], "none");
    assert_eq!(answer["view"]["cell_view_mode"], "fill");
}

#[test]
fn auto_deinterlace_reports_the_field_picture_handoff() {
    let handle = create();
    configured(&handle);

    let answer = act(
        &handle,
        json!({"type": "setDeinterlace", "deinterlace": "auto", "mode": "auto"}),
    );
    // mpv's own deinterlacer: "auto" with no vf, and it makes a picture of
    // each field while at work (`makes_field_pictures`), which #16 reads.
    assert_eq!(answer["state"]["deinterlace_options"]["deinterlace"], "auto");
    assert_eq!(answer["state"]["deinterlace_options"]["vf"], "");
    assert_eq!(
        answer["state"]["deinterlace_options"]["makes_field_pictures"],
        true
    );
    let unavailable = answer["state"]["unavailable"]["deinterlace_modes"]
        .as_array()
        .unwrap();
    assert!(unavailable.is_empty(), "{unavailable:?}");

    // A libmpv without the blend chain's filters marks that mode unavailable.
    configure(
        &handle,
        json!({"has_filters": ["field", "scale", "bwdif", "yadif", "separatefields"], "has_auto_deinterlace": false}),
    );
    let configured_state = state(&handle);
    let unavailable = configured_state["unavailable"]["deinterlace_modes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|mode| mode.as_str().unwrap())
        .collect::<Vec<_>>();
    assert!(unavailable.contains(&"blend"));
    assert!(unavailable.contains(&"ivtc"));
    assert!(!unavailable.contains(&"yadif"));
}

#[test]
fn crop_margins_and_a_crop_ratio_exclude_each_other_both_ways() {
    let handle = create();
    configured(&handle);

    let answer = act(&handle, json!({"type": "setCropMargins", "margins": [10, 20, 30, 40]}));
    assert_eq!(answer["view"]["crop"], json!([10, 20, 30, 40]));
    assert_eq!(answer["view"]["crop_ratio"], "");

    // A shape clears the margins (the model's normalization).
    let answer = act(&handle, json!({"type": "setCropRatio", "value": "2.35:1"}));
    assert_eq!(answer["view"]["crop_ratio"], "2.35:1");
    assert_eq!(answer["view"]["crop"], json!([0, 0, 0, 0]));

    // Margins clear the shape again.
    let answer = act(&handle, json!({"type": "setCropMargins", "margins": [1, 2, 3, 4]}));
    assert_eq!(answer["view"]["crop_ratio"], "");
    assert_eq!(answer["view"]["crop"], json!([1, 2, 3, 4]));

    // Out-of-frame margins clamp to leave a pixel, and a bad ratio is refused
    // without touching the state.
    let answer = act(&handle, json!({"type": "setCropMargins", "margins": [5000, 5000, 0, 0]}));
    assert_eq!(answer["view"]["crop"], json!([1919, 1079, 0, 0]));
    let refused = act(&handle, json!({"type": "setCropRatio", "value": "wide"}));
    assert_eq!(refused["ok"], false);
    assert_eq!(state(&handle)["view"]["crop"], json!([1919, 1079, 0, 0]));

    let cleared = act(&handle, json!({"type": "clearCrop"}));
    assert_eq!(cleared["view"]["crop_ratio"], "none");
    assert_eq!(cleared["view"]["crop"], json!([0, 0, 0, 0]));
}

#[test]
fn the_aspect_ratio_is_validated_before_it_is_committed() {
    let handle = create();
    configured(&handle);

    let refused = act(&handle, json!({"type": "setAspectRatio", "value": "16x9"}));
    assert_eq!(refused["ok"], false);
    assert_eq!(state(&handle)["view"]["aspect_ratio"], "");

    let applied = act(&handle, json!({"type": "setAspectRatio", "value": "16:9"}));
    assert_eq!(applied["ok"], true);
    assert_eq!(applied["view"]["aspect_ratio"], "16:9");

    let own = act(&handle, json!({"type": "setAspectRatio", "value": "own"}));
    assert_eq!(own["view"]["aspect_ratio"], "own");
}

#[test]
fn the_anchor_scale_shift_and_their_resets_are_the_view_payload() {
    let handle = create();
    configured(&handle);

    let answer = act(&handle, json!({"type": "setAnchor", "value": "bottom_right"}));
    assert_eq!(answer["view"]["anchor"], "bottom_right");

    let answer = act(&handle, json!({"type": "setShift", "x": 12, "y": -8}));
    assert_eq!(answer["view"]["shift"], json!([12, -8]));
    let answer = act(&handle, json!({"type": "stepShift", "dx": 3, "dy": 4}));
    assert_eq!(answer["view"]["shift"], json!([15, -4]));

    let answer = act(&handle, json!({"type": "setShiftPastEdges", "value": true}));
    assert_eq!(answer["view"]["is_shift_past_edges"], true);

    let answer = act(&handle, json!({"type": "setScale", "value": 42.0}));
    assert_eq!(answer["view"]["scale"], 10.0);

    let answer = act(&handle, json!({"type": "setZoomToCursor", "value": true}));
    assert_eq!(answer["view"]["is_zoom_to_cursor"], true);

    // One zoom press in, at the default 10% ladder: 10 -> the top is not
    // divisible, so the step starts from the current rung.
    let answer = act(&handle, json!({"type": "stepZoom", "direction": -1}));
    // The ladder starts from the rung nearest 10: 99 * 10% = 9.9.
    assert_eq!(answer["view"]["scale"].as_f64().unwrap(), 9.9);

    let answer = act(&handle, json!({"type": "resetZoom"}));
    assert_eq!(answer["view"]["scale"], 1.0);
    assert_eq!(answer["view"]["anchor"], "center");
    assert_eq!(answer["view"]["shift"], json!([0, 0]));
    assert_eq!(answer["view"]["is_shift_past_edges"], false);
    assert_eq!(answer["view"]["is_zoom_to_cursor"], false);

    let answer = act(&handle, json!({"type": "setViewMode", "value": "fit"}));
    assert_eq!(answer["view"]["cell_view_mode"], "fit");
    let answer = act(&handle, json!({"type": "setPictureScaling", "value": "pixelated"}));
    assert_eq!(answer["view"]["picture_scaling"], "pixelated");
}

#[test]
fn the_playback_calls_are_typed_and_clamped() {
    let handle = create();
    configured(&handle);

    let answer = act(&handle, json!({"type": "setRate", "value": 50.0}));
    assert_eq!(commands(&answer), vec![json!({"op": "rate", "rate": 12.0})]);
    assert_eq!(answer["state"]["playback"]["rate"], 12.0);

    for (value, transport) in [
        ("playing", "play"),
        ("paused", "pause"),
        ("stopped", "stop"),
    ] {
        let answer = act(&handle, json!({"type": "setPlaybackState", "value": value}));
        assert_eq!(
            answer["state"]["playback"]["playback_state"],
            Value::String(value.to_owned())
        );
        assert!(
            commands(&answer)
                .iter()
                .any(|command| command["op"] == "transport" && command["what"] == transport),
            "{answer}"
        );
    }

    let answer = act(&handle, json!({"type": "setEndAction", "value": "next_file"}));
    assert_eq!(answer["state"]["playback"]["end_action"], "next_file");
    assert_eq!(
        commands(&answer),
        vec![json!({"op": "end_action", "value": "next_file"})]
    );
    // The planner's own enum parse refuses an unknown one.
    let refused = act(&handle, json!({"type": "setEndAction", "value": "explode"}));
    assert_eq!(refused["ok"], false);
}

#[test]
fn the_loop_takes_a_point_and_ignores_one_that_ends_before_it_starts() {
    let handle = create();
    configured(&handle);

    let answer = act(&handle, json!({"type": "setLoopPoint", "which": "start", "ms": 5_000}));
    assert_eq!(answer["state"]["playback"]["loop_start"], 5_000);
    assert_eq!(
        commands(&answer),
        vec![json!({"op": "loop", "startMs": 5_000, "endMs": null})]
    );

    // An end before the start is ignored, with a note, and nothing is sent.
    let answer = act(&handle, json!({"type": "setLoopPoint", "which": "end", "ms": 3_000}));
    assert!(commands(&answer).is_empty());
    assert_eq!(answer["state"]["playback"]["loop_end"], Value::Null);
    assert!(answer["note"].as_str().unwrap().contains("before it starts"));

    let answer = act(&handle, json!({"type": "setLoopPoint", "which": "end", "ms": 12_000}));
    assert_eq!(
        commands(&answer),
        vec![json!({"op": "loop", "startMs": 5_000, "endMs": 12_000})]
    );

    // A time past the file's length is clamped to it.
    let answer = act(&handle, json!({"type": "setLoopPoint", "which": "end", "ms": 900_000}));
    assert_eq!(answer["state"]["playback"]["loop_end"], 600_000);

    // The toggle sets the whole video and clears it again.
    let answer = act(&handle, json!({"type": "clearLoop"}));
    assert_eq!(answer["state"]["playback"]["loop_start"], Value::Null);
    assert_eq!(commands(&answer), vec![json!({"op": "clear_loop"})]);
    let answer = act(&handle, json!({"type": "setLoopEnabled", "value": true}));
    assert_eq!(answer["state"]["playback"]["loop_start"], 0);
    assert_eq!(answer["state"]["is_loop_enabled"], true);

    // Set to Now uses the shell's position.
    let answer = act(&handle, json!({"type": "setLoopNow", "which": "end", "positionMs": 42_000}));
    assert_eq!(answer["state"]["playback"]["loop_end"], 42_000);
}

#[test]
fn the_list_rules_and_settings_are_persisted_without_player_calls() {
    let handle = create();
    configured(&handle);

    for (action, path, expected) in [
        (json!({"type": "setStartRandom", "value": true}), "is_start_random", json!(true)),
        (json!({"type": "setDirRecursive", "value": true}), "is_dir_recursive", json!(true)),
        (json!({"type": "setFolderKinds", "value": "videos"}), "folder_kinds", json!("videos")),
        (json!({"type": "setListEndAction", "value": "pause"}), "list_end_action", json!("pause")),
        (json!({"type": "setListFailAction", "value": "show_error"}), "list_fail_action", json!("show_error")),
        (json!({"type": "setListFailWait", "value": 999}), "list_fail_wait_sec", json!(300)),
        (json!({"type": "setSeekPrecision", "value": "exact_marks"}), "settings.seek_precision", json!("exact_marks")),
        (json!({"type": "setZoomStep", "value": 25}), "settings.zoom_step", json!(25.0)),
        (json!({"type": "setZoomProportional", "value": true}), "settings.zoom_proportional", json!(true)),
    ] {
        let answer = act(&handle, action);
        assert!(commands(&answer).is_empty(), "{answer}");
        let actual = if path.starts_with("settings.") {
            let key = path.trim_start_matches("settings.");
            answer["state"]["settings"][key].clone()
        } else {
            answer["state"]["playback"][path].clone()
        };
        assert_eq!(actual, expected, "{path}");
    }

    assert_eq!(state(&handle)["playback"]["folder_kinds"], "videos");
    assert_eq!(
        state(&handle)["playback"]["list_fail_wait_sec"].as_i64(),
        Some(300)
    );
}

#[test]
fn the_bridge_helpers_answer_the_typed_values() {
    assert_eq!(
        ViewPlaybackParams::zoom_stepped(1.0, 1, 10.0, false),
        1.1
    );
    assert_eq!(ViewPlaybackParams::seek_text(90_000), "1m 30s");
    assert_eq!(ViewPlaybackParams::seek_step_ms(1.5), 1_500);
    assert_eq!(ViewPlaybackParams::go_to("50%".to_owned()), "[\"percent\",0.5]");
    assert_eq!(ViewPlaybackParams::parse_time("1:05".to_owned()), "65000");
    assert_eq!(ViewPlaybackParams::loop_text("65500".to_owned()), "1:05.5");
    assert_eq!(ViewPlaybackParams::loop_text("null".to_owned()), "");
    assert_eq!(
        ViewPlaybackParams::picture_label("sepia_amount".to_owned()),
        "Sepia strength"
    );
    assert_eq!(ViewPlaybackParams::signed(0), "0");
    assert_eq!(ViewPlaybackParams::signed(-50), "-50");

    // The Crop Ratio dialog's preview comes from the same math as the oracle.
    let margins = answer_of(ViewPlaybackParams::crop_margins(
        "2.35:1".to_owned(),
        1920,
        1080,
        "none".to_owned(),
    ));
    assert_eq!(margins["crop"], json!([0, 131, 0, 132]));
    let rotated = answer_of(ViewPlaybackParams::crop_margins(
        "2.35:1".to_owned(),
        1920,
        1080,
        "transpose".to_owned(),
    ));
    assert_ne!(rotated["crop"], margins["crop"]);

    let catalog = answer_of(ViewPlaybackParams::catalog());
    assert_eq!(catalog["constants"]["min_rate"], 0.2);
    assert_eq!(catalog["constants"]["max_scale"], 10.0);
    assert_eq!(catalog["aspect_presets"].as_array().unwrap().len(), 8);
    assert_eq!(catalog["crop_presets"].as_array().unwrap().len(), 10);
    assert_eq!(catalog["rate_presets"].as_array().unwrap().len(), 7);
    assert_eq!(catalog["copy_groups"].as_array().unwrap().len(), 12);
    assert_eq!(catalog["picture_fields"].as_array().unwrap().len(), 15);
    assert_eq!(catalog["picture_property_names"].as_array().unwrap().len(), 11);
    // Every folder kind carries the extensions #9's scanner uses.
    let kinds = catalog["folder_kinds"].as_array().unwrap();
    assert_eq!(kinds.len(), FolderKinds::ALL.len());
    let videos = kinds.iter().find(|kind| kind["value"] == "videos").unwrap();
    let extensions: Vec<&str> = videos["extensions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap())
        .collect();
    assert!(extensions.contains(&"mkv"));
    assert!(extensions.contains(&"mp4"));
    assert!(!extensions.contains(&"srt"));
    let everything = kinds
        .iter()
        .find(|kind| kind["value"] == "everything")
        .unwrap();
    assert!(everything["extensions"].as_array().unwrap().len() > extensions.len());
    // The mode filter table is exposed string for string.
    assert_eq!(
        catalog["deinterlace_mode_filters"]["yadif2x"],
        "yadif=mode=send_field"
    );
}

#[test]
fn copy_and_paste_carry_only_the_groups_chosen() {
    let source = create();
    configured(&source);
    let target = create();
    configured(&target);

    // The source's view differs in three groups.
    act(&source, json!({"type": "setViewMode", "value": "fit"}));
    act(&source, json!({"type": "setCropRatio", "value": "2.35:1"}));
    act(&source, json!({"type": "setRate", "value": 2.0}));

    let payload = answer_of(ViewPlaybackParams::copy_state(
        source.clone(),
        json!(["view_mode", "crop", "speed"]).to_string(),
    ));
    assert_eq!(payload["ok"], true);
    let payload = payload["payload"].clone();

    let pasted = answer_of(ViewPlaybackParams::paste_state(
        target.clone(),
        payload.to_string(),
        json!(["view_mode", "crop"]).to_string(),
    ));
    assert_eq!(pasted["ok"], true);
    assert_eq!(pasted["state"]["view"]["cell_view_mode"], "fit");
    assert_eq!(pasted["state"]["view"]["crop_ratio"], "2.35:1");
    // Speed was not in the chosen groups: unchanged, and no rate command.
    assert_eq!(pasted["state"]["playback"]["rate"], 1.0);
    assert!(commands(&pasted).is_empty());
    // The view payload is the renderer's new placement.
    assert_eq!(pasted["view"]["cell_view_mode"], "fit");

    // A group that carries nothing from the payload leaves the target alone.
    let untouched = answer_of(ViewPlaybackParams::paste_state(
        target.clone(),
        json!({"view_mode": {"cell_view_mode": "stretch"}}).to_string(),
        json!(["aspect"]).to_string(),
    ));
    assert_eq!(untouched["state"]["view"]["cell_view_mode"], "fit");
    assert_eq!(untouched["changed"], json!([]));
}

#[test]
fn a_pasted_picture_or_speed_group_runs_its_calls() {
    let source = create();
    configured(&source);
    let target = create();
    configured(&target);

    act(&source, json!({"type": "setPictureField", "field": "invert", "value": true}));
    act(&source, json!({"type": "setRate", "value": 2.0}));
    act(&source, json!({"type": "setEndAction", "value": "next_file"}));

    let payload = answer_of(ViewPlaybackParams::copy_state(
        source.clone(),
        json!(["effects", "speed", "finished"]).to_string(),
    ))["payload"]
        .clone();
    let pasted = answer_of(ViewPlaybackParams::paste_state(
        target.clone(),
        payload.to_string(),
        json!(["effects", "speed", "finished"]).to_string(),
    ));

    // The picture's effects rebuild the one vf chain on the target.
    assert_eq!(vf_of(&pasted).as_deref(), Some("lavfi=[negate]"));
    // Speed and the end action are applied to the session, as upstream's
    // `put_play` does.
    assert_eq!(
        commands(&pasted),
        vec![
            json!({"op": "command", "args": ["vf", "set", "lavfi=[negate]"]}),
            json!({"op": "rate", "rate": 2.0}),
            json!({"op": "end_action", "value": "next_file"}),
        ]
    );
    assert_eq!(pasted["state"]["playback"]["rate"], 2.0);
    assert_eq!(pasted["state"]["playback"]["end_action"], "next_file");
}

#[test]
fn a_loop_switch_that_cannot_be_honoured_does_not_change_the_state() {
    let handle = create();
    configured(&handle);

    // An end at 0 with the start the video's own: enabling would make
    // start == end, which upstream's `set_loop` refuses.
    let answer = act(&handle, json!({"type": "setLoopPoint", "which": "end", "ms": 0}));
    assert_eq!(answer["state"]["playback"]["loop_end"], 0);
    let before = state(&handle)["playback"].clone();

    let refused = act(&handle, json!({"type": "setLoopEnabled", "value": true}));
    assert!(commands(&refused).is_empty());
    assert!(refused["note"].as_str().unwrap().contains("before it starts"));
    assert_eq!(refused["state"]["playback"], before);
}

#[test]
fn the_view_and_playback_fields_round_trip_through_a_gpls_file() {
    // A real file on disk: a playlist entry that is not there is skipped.
    let directory = tempfile::tempdir().expect("a temp directory");
    let media = directory.path().join("view.mkv");
    std::fs::write(&media, b"").expect("a placeholder media file");

    let single = json!({
        "format": "gridplayer-playlist",
        "videos": [{
            "uri": media.to_string_lossy(),
            "auto_reload_timer_min": 60,
            "network_retry_mode": "times",
        }],
    });
    let parsed = parse_playlist_text(&single.to_string(), None).expect("a one-video playlist");
    let mut document = parsed;
    assert_eq!(document.playlist.videos.len(), 1);
    // The stream card's field is present and untouched by this panel.
    assert_eq!(document.playlist.videos[0].auto_reload_timer_min, 60);

    // What the panel writes into the record: the state's fields, by name.
    {
        let video = &mut document.playlist.videos[0];
        video.cell_view_mode = VideoCellViewMode::Fit;
        video.aspect_ratio = "16:9".to_owned();
        video.crop_ratio = "2.35:1".to_owned();
        video.crop = VideoCrop::default();
        video.anchor = player_core::playlist::enums::VideoAnchor::TopLeft;
        video.shift = player_core::playlist::model::VideoShift([7, -9]);
        video.is_shift_past_edges = true;
        video.scale = 2.5;
        video.is_zoom_to_cursor = true;
        video.transform = VideoTransform::Antitranspose;
        video.picture = VideoPicture {
            brightness: 25,
            contrast: -10,
            saturation: 40,
            hue: 15,
            gamma: 5,
            sepia: true,
            sepia_amount: 70,
            ..VideoPicture::default()
        };
        video.deinterlace = player_core::playlist::enums::VideoDeinterlace::On;
        video.deinterlace_mode = VideoDeinterlaceMode::Yadif2x;
        video.rate = 1.5;
        video.playback_state = VideoInitialState::Paused;
        video.end_action = VideoEndAction::NextFile;
        video.loop_start = Some(1_000);
        video.loop_end = Some(5_000);
        video.is_start_random = true;
        video.is_dir_recursive = true;
        video.folder_kinds = FolderKinds::VideosMusic;
        video.list_end_action = ListEndAction::Pause;
        video.list_fail_action = ListFailAction::ShowError;
        video.list_fail_wait_sec = 7;
    }

    // `playback_state` is written only when `playlist/save_state` lets it be
    // (`json.rs`'s `SaveFlag::State`): upstream's own rule, documented in ADR
    // `0014`. Turn it on for this round-trip, as the shell does.
    document.playlist.settings.save_state = Some(true);
    let text = serialize_playlist(&document, None);
    let reloaded = parse_playlist_text(&text, None).expect("a re-readable playlist");
    let video = &reloaded.playlist.videos[0];

    assert_eq!(video.cell_view_mode, VideoCellViewMode::Fit);
    assert_eq!(video.aspect_ratio, "16:9");
    assert_eq!(video.crop_ratio, "2.35:1");
    assert_eq!(video.anchor, player_core::playlist::enums::VideoAnchor::TopLeft);
    assert_eq!(video.shift, player_core::playlist::model::VideoShift([7, -9]));
    assert!(video.is_shift_past_edges);
    assert_eq!(video.scale, 2.5);
    assert!(video.is_zoom_to_cursor);
    assert_eq!(video.transform, VideoTransform::Antitranspose);
    assert_eq!(video.picture.brightness, 25);
    assert_eq!(video.picture.contrast, -10);
    assert_eq!(video.picture.saturation, 40);
    assert_eq!(video.picture.hue, 15);
    assert_eq!(video.picture.gamma, 5);
    assert!(video.picture.sepia);
    assert_eq!(video.picture.sepia_amount, 70);
    assert_eq!(video.deinterlace, player_core::playlist::enums::VideoDeinterlace::On);
    assert_eq!(video.deinterlace_mode, VideoDeinterlaceMode::Yadif2x);
    assert_eq!(video.rate, 1.5);
    assert_eq!(video.playback_state, VideoInitialState::Paused);
    assert_eq!(video.end_action, VideoEndAction::NextFile);
    assert_eq!(video.loop_start, Some(1_000));
    assert_eq!(video.loop_end, Some(5_000));
    assert!(video.is_start_random);
    assert!(video.is_dir_recursive);
    assert_eq!(video.folder_kinds, FolderKinds::VideosMusic);
    assert_eq!(video.list_end_action, ListEndAction::Pause);
    assert_eq!(video.list_fail_action, ListFailAction::ShowError);
    assert_eq!(video.list_fail_wait_sec, 7);
    // The omission: the stream card's reload timer is not shown by this tab,
    // and a save/reload keeps it exactly (a real model field, not a default).
    assert_eq!(video.auto_reload_timer_min, 60);
}

#[test]
fn a_state_payload_can_be_created_and_written_back_by_the_shell() {
    // The shell hands the panel a `.gpls` `Video` object; the panel reads the
    // fields it owns and ignores the rest.
    let handle = ViewPlaybackParams::create(
        json!({
            "uri": "/media/a.mkv",
            "cell_view_mode": "stretch",
            "rate": 3.0,
            "anchor": "left",
            "auto_reload_timer_min": 60,
        })
        .to_string(),
    );
    let created = state(&handle);
    assert_eq!(created["view"]["cell_view_mode"], "stretch");
    assert_eq!(created["view"]["anchor"], "left");
    assert_eq!(created["playback"]["rate"], 3.0);
    assert!(created.get("auto_reload_timer_min").is_none());
    // A malformed value falls back to the default rather than failing the cell.
    let handle = ViewPlaybackParams::create(json!({"cell_view_mode": "hexagon"}).to_string());
    assert_eq!(state(&handle)["view"]["cell_view_mode"], "fill");

    ViewPlaybackParams::destroy(handle.clone());
    assert_eq!(
        answer_of(ViewPlaybackParams::state(handle))["ok"],
        false
    );
}
