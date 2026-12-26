//! The debug-log setting, end to end through the real settings store (P3.6,
//! issue #30).
//!
//! The Issue asks for "default level `info` with `debug` toggle persisted in
//! settings". The Checkup dialog's switch writes the **boolean**
//! `player/debug_logging` (`true` = debug, `false` = info) and restores it when
//! the controller is built, so the setting has to survive a real store
//! close/reopen — not just a memory map. This file proves that against the
//! **production** `settings::store::Store` and the production schema, in a
//! temporary data directory that is removed on drop.
//!
//! Why a dedicated boolean key instead of upstream's numeric
//! `logging/log_level`: upstream's default is `30`/Warning while the Issue asks
//! for Info, and a boolean is the toggle's native type (`Kind::Bool`). Leaving
//! the upstream numeric key out keeps the settings parity oracle untouched (it
//! compares every *upstream* key's default and never rejects extra app keys).
//!
//! No libmpv is loaded and no global logger is touched: these tests run
//! unskipped on GitHub's `macos-15` runners too.

use player_core::settings::schema;
use player_core::settings::store::Store;
use serde_json::json;

/// The boolean key the debug toggle persists.
const DEBUG_KEY: &str = "player/debug_logging";

/// A fresh store answers `false` (Info) — the Issue's "default level info".
#[test]
fn the_default_level_is_info_and_the_boolean_key_validates_strictly() {
    let dir = tempfile::tempdir().expect("a temporary data directory");
    let store = Store::open(dir.path());

    assert!(
        schema::is_known(DEBUG_KEY),
        "player/debug_logging is a known setting"
    );
    assert_eq!(
        store.get(DEBUG_KEY),
        json!(false),
        "a fresh store's player/debug_logging is false (Info), the Issue's default"
    );

    // A boolean is the key's only accepted shape (`Kind::Bool`).
    assert!(schema::validate(DEBUG_KEY, &json!(true)).is_ok());
    assert!(schema::validate(DEBUG_KEY, &json!(false)).is_ok());
    for rejected in [
        json!(1),
        json!(0),
        json!("true"),
        json!("false"),
        json!(10),
        json!(null),
    ] {
        assert!(
            schema::validate(DEBUG_KEY, &rejected).is_err(),
            "{rejected} is not a boolean"
        );
    }

    // The numeric upstream key is deliberately left out of this build's schema:
    // adding it would either override upstream's `30` default or fail the
    // settings parity oracle, and the toggle's type is a boolean anyway.
    assert!(
        !schema::is_known("logging/log_level"),
        "the upstream numeric key is not this build's key"
    );
}

/// `true` and `false` survive a real close and reopen.
#[test]
fn the_toggle_persists_true_and_false_across_a_real_store_close_and_reopen() {
    let dir = tempfile::tempdir().expect("a temporary data directory");

    // Debug on: `true` is written to disk, then the store is closed.
    let mut first = Store::open(dir.path());
    first
        .set(DEBUG_KEY, json!(true))
        .expect("true is a valid debug flag");
    drop(first);

    let second = Store::open(dir.path());
    assert_eq!(
        second.get(DEBUG_KEY),
        json!(true),
        "the debug choice survived the reopen"
    );

    // Debug off: `false` goes back (storing the default removes the key, so the
    // file stays sparse and a future default change reaches the user).
    let mut third = second;
    third
        .set(DEBUG_KEY, json!(false))
        .expect("false is a valid info flag");
    drop(third);

    let fourth = Store::open(dir.path());
    assert_eq!(
        fourth.get(DEBUG_KEY),
        json!(false),
        "the info choice survived the second reopen"
    );

    // A rejected write leaves the last good value (and the file) untouched.
    let mut fifth = fourth;
    assert!(
        fifth.set(DEBUG_KEY, json!("bad")).is_err(),
        "a string is not a debug flag"
    );
    assert_eq!(
        fifth.get(DEBUG_KEY),
        json!(false),
        "a rejected write changes nothing"
    );
    drop(fifth);

    let sixth = Store::open(dir.path());
    assert_eq!(
        sixth.get(DEBUG_KEY),
        json!(false),
        "the file still says false after the rejected write"
    );
}
