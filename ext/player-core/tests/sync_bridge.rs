//! The `Sync` nshm module's JSON envelopes (P2.4, issue #19).
//!
//! The bridge is what TSX calls, so its answers are part of the contract: an
//! `ok: true` outcome for a real action, an `ok: false` envelope (never a
//! panic) for bad JSON or an unknown handle, and the pure helpers' exact
//! values. The handle store is global, so this test removes every coordinator
//! it makes.

use player_core::sync::Sync;
use serde_json::{Value, json};

fn parse(answer: &str) -> Value {
    serde_json::from_str(answer).unwrap_or_else(|error| panic!("unreadable answer: {error}"))
}

fn cell_json(cell: &str, offset_ms: i64, duration_ms: i64) -> String {
    json!({
        "cell": cell,
        "durationMs": duration_ms,
        "positionMs": 0,
        "isPaused": false,
        "rate": 1.0,
        "syncOffsetMs": offset_ms,
        "isInitialized": true,
        "isSeekable": true,
        "isLive": false,
        "isHidden": false,
        "msPerFrame": 16.666666666666668,
        "uri": format!("/videos/{cell}.mp4"),
    })
    .to_string()
}

#[test]
fn a_handle_can_be_created_used_and_destroyed() {
    let handle = Sync::create();
    assert!(handle.starts_with("sync-"), "a readable handle: {handle}");

    let answer = parse(&Sync::register_cell(
        handle.clone(),
        cell_json("a", 0, 60_000),
    ));
    assert_eq!(answer["ok"], json!(true));

    let answer = parse(&Sync::register_cell(
        handle.clone(),
        cell_json("b", -3_000, 60_000),
    ));
    assert_eq!(answer["ok"], json!(true));

    let answer = parse(&Sync::execute(
        handle.clone(),
        json!({"kind": "setSeekSyncMode", "mode": "timecode"}).to_string(),
    ));
    assert_eq!(answer["ok"], json!(true));

    let answer = parse(&Sync::execute(
        handle.clone(),
        json!({"kind": "userSeek", "cell": "a", "positionMs": 10_000}).to_string(),
    ));
    assert_eq!(answer["ok"], json!(true));
    let commands = answer["outcome"]["commands"]
        .as_array()
        .expect("commands are an array");
    assert_eq!(commands.len(), 2, "a's own seek and b's: {commands:?}");
    assert_eq!(commands[0]["kind"], json!("seek"));
    assert_eq!(commands[0]["cell"], json!("a"));
    assert_eq!(commands[0]["positionMs"], json!(10_000));
    assert_eq!(commands[1]["cell"], json!("b"));
    assert_eq!(commands[1]["positionMs"], json!(7_000));

    let answer = parse(&Sync::snapshot(handle.clone()));
    assert_eq!(answer["ok"], json!(true));
    assert_eq!(answer["state"]["config"]["seekSyncMode"], json!("timecode"));
    assert_eq!(answer["state"]["cells"][1]["offsetTxt"], json!("-0:03"));

    let answer = parse(&Sync::cell_state(handle.clone(), "b".to_owned()));
    assert_eq!(answer["ok"], json!(true));
    assert_eq!(answer["syncOffsetMs"], json!(-3_000));
    assert_eq!(answer["sharedMs"], json!(10_000 - 3_000 - (-3_000)));

    assert!(Sync::destroy(handle.clone()), "the handle is removed");
    assert!(!Sync::destroy(handle), "and gone the second time");
}

#[test]
fn a_broadcast_echo_carries_its_token_and_is_suppressed() {
    let handle = Sync::create();
    let _ = Sync::register_cell(handle.clone(), cell_json("a", 0, 60_000));
    let _ = Sync::register_cell(handle.clone(), cell_json("b", 0, 60_000));
    let _ = Sync::execute(
        handle.clone(),
        json!({"kind": "setPauseSync", "enabled": true}).to_string(),
    );

    let answer = parse(&Sync::execute(
        handle.clone(),
        json!({"kind": "userPause", "cell": "a", "paused": true}).to_string(),
    ));
    assert_eq!(answer["ok"], json!(true));
    let token = answer["outcome"]["token"]
        .as_u64()
        .expect("a broadcast token");
    assert_eq!(
        answer["outcome"]["commands"].as_array().map(Vec::len),
        Some(2)
    );

    // The sink reports what it applied with the token: nothing more is made.
    let echo = parse(&Sync::on_session_state(
        handle.clone(),
        "b".to_owned(),
        true,
        Some(token),
    ));
    assert_eq!(echo["ok"], json!(true));
    assert_eq!(
        echo["outcome"]["commands"].as_array().map(Vec::len),
        Some(0)
    );
    assert_eq!(echo["outcome"]["suppressed"], json!(false));

    // A re-entrant broadcast (a token from another round) is refused.
    let stale = parse(&Sync::on_session_state(
        handle.clone(),
        "b".to_owned(),
        true,
        Some(token + 99),
    ));
    assert_eq!(stale["outcome"]["suppressed"], json!(true));

    Sync::destroy(handle);
}

#[test]
fn the_pure_helpers_answer_upstream_s_values() {
    let offsets = [0_i64, 3_000, -3_000, 100, 86_399_999];
    for offset in offsets {
        let answer = parse(&Sync::offset_text(offset));
        assert_eq!(answer["ok"], json!(true));
        assert_eq!(
            answer["text"].as_str(),
            Some(player_core::sync::offset_txt(offset).as_str())
        );
    }
    assert_eq!(parse(&Sync::offset_text(0))["text"], json!("0:00"));
    assert_eq!(parse(&Sync::offset_text(-3_000))["text"], json!("-0:03"));

    // Seconds to milliseconds, half to even.
    assert_eq!(parse(&Sync::seek_step_ms(5.0))["ms"], json!(5_000));
    assert_eq!(parse(&Sync::seek_step_ms(1.5))["ms"], json!(1_500));
    assert_eq!(parse(&Sync::seek_step_ms(0.25))["ms"], json!(250));
    assert_eq!(parse(&Sync::seek_step_ms(0.0005))["ms"], json!(0));

    let config = json!({
        "seekSyncMode": "timecode",
        "viewSync": false,
        "pauseSync": true,
        "rateSync": false,
        "seekSteps": {"shortS": 1.5, "mediumS": 15.0, "longS": 30.0},
    })
    .to_string();
    assert_eq!(
        parse(&Sync::step_for_slot(config.clone(), "short".to_owned()))["ms"],
        json!(1_500)
    );
    assert_eq!(
        parse(&Sync::step_for_slot(config, "long".to_owned()))["ms"],
        json!(30_000)
    );
    assert_eq!(
        parse(&Sync::step_for_slot("{}".to_owned(), "huge".to_owned()))["ok"],
        json!(false)
    );
}

#[test]
fn a_playlist_s_sync_settings_are_read_from_its_json() {
    let playlist = json!({
        "format": "gridplayer-playlist",
        "version": 1,
        "settings": {
            "seek_sync_mode": "timecode",
            "pause_sync": true,
            "rate_sync": false,
            "view_sync": true,
            "seek_step_short": 2.0,
            "seek_step_medium": 10.0,
            "seek_step_long": 60.0
        },
        "videos": [
            {"uri": "/videos/a.mp4", "sync_offset_ms": -3_000},
            {"uri": "/videos/b.mp4", "sync_offset_ms": 0}
        ]
    })
    .to_string();

    let answer = parse(&Sync::config_from_playlist(playlist.clone()));
    assert_eq!(answer["ok"], json!(true), "{answer}");
    assert_eq!(answer["config"]["seekSyncMode"], json!("timecode"));
    assert_eq!(answer["config"]["pauseSync"], json!(true));
    assert_eq!(answer["config"]["rateSync"], json!(false));
    assert_eq!(answer["config"]["viewSync"], json!(true));
    assert_eq!(answer["config"]["seekSteps"]["shortS"], json!(2.0));

    let answer = parse(&Sync::offsets_from_playlist(playlist));
    assert_eq!(answer["ok"], json!(true));
    assert_eq!(answer["offsets"][0]["syncOffsetMs"], json!(-3_000));
    assert_eq!(answer["offsets"][1]["uri"], json!("/videos/b.mp4"));
}

#[test]
fn bad_json_and_unknown_handles_are_envelopes_never_panics() {
    let answer = parse(&Sync::register_cell("sync-nope".to_owned(), "{}".to_owned()));
    assert_eq!(answer["ok"], json!(false));
    assert!(answer["error"].as_str().unwrap_or_default().contains("handle"));

    let handle = Sync::create();
    let answer = parse(&Sync::register_cell(handle.clone(), "not json".to_owned()));
    assert_eq!(answer["ok"], json!(false));
    assert!(
        answer["error"]
            .as_str()
            .unwrap_or_default()
            .contains("not valid")
    );

    let answer = parse(&Sync::execute(
        handle.clone(),
        json!({"kind": "noSuchAction"}).to_string(),
    ));
    assert_eq!(answer["ok"], json!(false));

    let answer = parse(&Sync::execute(
        handle.clone(),
        json!({"kind": "userSeek", "cell": "missing", "positionMs": 0}).to_string(),
    ));
    assert_eq!(answer["ok"], json!(false));
    assert!(
        answer["error"]
            .as_str()
            .unwrap_or_default()
            .contains("missing")
    );

    let answer = parse(&Sync::cell_state(handle.clone(), "missing".to_owned()));
    assert_eq!(answer["ok"], json!(false));

    let answer = parse(&Sync::config_from_playlist("{".to_owned()));
    assert_eq!(answer["ok"], json!(false));

    assert!(Sync::destroy(handle));
}
