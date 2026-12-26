//! Qt `QVariant` semantics the legacy files carry, and the Python conversions
//! upstream's migrations rely on.
//!
//! Qt INI stores everything as text and converts on read. Two conversions
//! matter for the migrations:
//!
//! - `QSettings.value(key, type=bool)`, which upstream's overlay migration
//!   uses. Its golden oracle (214 cases, commit `0d39520`) pins the rule the
//!   oracle generator implemented: `true`/`1` are true, everything else is
//!   false. A real-Qt probe on macOS (recorded in the verification doc) shows
//!   `QVariant::toBool()` treats any other non-empty string as true; the two
//!   rules differ only for corrupt non-boolean legacy values, and the oracle is
//!   the acceptance target, so this function follows it. Real files only ever
//!   hold `true`/`false` (Qt writes them lowercased), where both agree.
//! - `str(value).lower()`, which the `track_changes` and `paused` migrations
//!   use, is Python's `str()` spelling: `True`/`False`, integers without a
//!   decimal point, and the raw text of a string.
//!
//! A value that is not a `QSettings` scalar (an array, an object) has no
//! meaningful bool or `str()` for these migrations; they are reported as
//! unusable instead of guessed.

use serde_json::Value;

/// Python truthiness for a JSON value: `null`/`false`/`0`/`""`/`[]`/`{}` false.
pub fn python_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|value| value != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// `QSettings.value(key, type=bool)` for a stored value, `None` when the key is
/// absent (`contains` was false).
///
/// The rule the golden oracle pins: `true`/`1` are true, `false`/`0`/anything
/// else is false; a number is true when it is not zero.
pub fn qt_bool(value: Option<&Value>) -> Option<bool> {
    let value = value?;

    Some(match value {
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|value| value != 0.0),
        Value::String(text) => text == "true" || text == "1",
        Value::Null => false,
        Value::Array(_) | Value::Object(_) => python_truthy(value),
    })
}

/// Python `str(value).lower()` for the scalar shapes a `QSettings` file holds.
///
/// `None` for an array or an object: upstream's `str()` would print a Python
/// repr, which no migration can usefully compare against `"true"`/`"false"`.
pub fn python_str_lower(value: &Value) -> Option<String> {
    Some(match value {
        Value::Null => "none".to_owned(),
        Value::Bool(flag) => (if *flag { "true" } else { "false" }).to_owned(),
        Value::Number(number) => number.to_string().to_lowercase(),
        Value::String(text) => text.to_lowercase(),
        Value::Array(_) | Value::Object(_) => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn qt_bool_follows_the_oracle_rule() {
        for (value, expected) in [
            (json!(true), Some(true)),
            (json!(false), Some(false)),
            (json!("true"), Some(true)),
            (json!("1"), Some(true)),
            (json!("false"), Some(false)),
            (json!("0"), Some(false)),
            (json!("existing_new_val"), Some(false)),
            (json!(0), Some(false)),
            (json!(2), Some(true)),
        ] {
            assert_eq!(qt_bool(Some(&value)), expected, "{value}");
        }

        assert_eq!(qt_bool(None), None);
    }

    #[test]
    fn python_str_lower_matches_the_migration_inputs() {
        assert_eq!(python_str_lower(&json!(true)).as_deref(), Some("true"));
        assert_eq!(python_str_lower(&json!(false)).as_deref(), Some("false"));
        assert_eq!(python_str_lower(&json!("FALSE")).as_deref(), Some("false"));
        assert_eq!(python_str_lower(&json!(1)).as_deref(), Some("1"));
        assert_eq!(python_str_lower(&json!(1.5)).as_deref(), Some("1.5"));
        assert_eq!(python_str_lower(&json!(["x"])), None);
    }
}
