//! Which upstream `keys` entries are keyboard chords (P1.7, issue #13).
//!
//! Upstream `params/actions.py` mixes keyboard chords and mouse sequences in
//! one `keys` list (`["Ctrl+Space", "Click"]`). The golden oracle keeps them
//! verbatim; the local manifest's `defaultKey` may only take a keyboard
//! chord, so the oracle summary this module builds filters mouse sequences
//! out.
//!
//! The set of mouse sequence words is upstream's own
//! (`gridplayer/utils/keymap.py`):
//!
//! - `click_map` (`keymap.py:96-124`): `Click`, `Right-Click`,
//!   `Middle-Click`, `Back-Click`, `Forward-Click`, `Task-Click`,
//!   `Click-4` … `Click-24`;
//! - wheel directions (`keymap.py:126-131`): `Wheel-Up`, `Wheel-Down`,
//!   `Wheel-Left`, `Wheel-Right`;
//! - dragged buttons (`keymap.py:133-136`, the click name with `Click`
//!   replaced by `Drag`): `Middle-Drag`, `Drag-4`, …;
//! - double clicks (`allowed_buttons`, `keymap.py:162-171`): `Double Click`,
//!   `Double Right-Click`, …;
//! - held keys for a drop (`HOLD_KEYS`, `keymap.py:73-77`): `Hold Shift`,
//!   `Hold Ctrl`, `Hold Alt`;
//! - modifiers on a mouse sequence (`keymap.py:95-101`): `Ctrl+Click`,
//!   `Shift+Middle-Drag`, …
//!
//! Media keys (`Media Next`, `Media Play`, `Toggle Media Play/Pause`) are
//! hardware keys, not keystrokes NSH's `keymap` binds, so they are filtered
//! too.

/// Upstream's mouse modifier names (`keymap.py:95-101`).
const MOUSE_MODIFIERS: [&str; 4] = ["Ctrl", "Alt", "Shift", "Meta"];

/// The held-key sequences (`keymap.py:73-77`).
const HOLD_KEYS: [&str; 3] = ["Hold Shift", "Hold Ctrl", "Hold Alt"];

/// Whether `sequence` is one of upstream's mouse sequences.
pub fn is_mouse_sequence(sequence: &str) -> bool {
    let text = sequence.trim();

    if HOLD_KEYS.contains(&text) {
        return true;
    }

    let mut parts = text.split('+').peekable();

    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            return is_mouse_button(part);
        }

        if !MOUSE_MODIFIERS.contains(&part) {
            return false;
        }
    }

    false
}

/// Whether `name` is one of upstream's mouse button sequences.
fn is_mouse_button(name: &str) -> bool {
    if name.starts_with("Wheel-") {
        return matches!(name, "Wheel-Up" | "Wheel-Down" | "Wheel-Left" | "Wheel-Right");
    }

    let name = name.strip_prefix("Double ").unwrap_or(name);
    button_base(name).is_some()
}

/// The base click name, accepting the `Click` and `Drag` spellings.
fn button_base(name: &str) -> Option<&str> {
    match name {
        "Click" | "Right-Click" | "Middle-Click" | "Back-Click" | "Forward-Click"
        | "Task-Click" => Some(name),
        _ => {
            if let Some(number) = name.strip_prefix("Click-")
                && (4..=24).contains(&parse_number(number))
            {
                return Some(name);
            }
            if let Some(number) = name.strip_prefix("Drag-")
                && (4..=24).contains(&parse_number(number))
            {
                return Some(name);
            }
            match name {
                "Right-Drag" | "Middle-Drag" | "Back-Drag" | "Forward-Drag" | "Task-Drag" => {
                    Some(name)
                }
                _ => None,
            }
        }
    }
}

fn parse_number(text: &str) -> u32 {
    text.parse::<u32>().unwrap_or(0)
}

/// Whether `sequence` is a media/hardware key rather than a keyboard chord
/// NSH can bind.
pub fn is_media_key(sequence: &str) -> bool {
    let text = sequence.trim();
    text.starts_with("Media ") || text == "Toggle Media Play/Pause"
}

/// Whether `sequence` is a plain keyboard chord the local manifest may carry.
pub fn is_keyboard_sequence(sequence: &str) -> bool {
    let text = sequence.trim();
    !text.is_empty() && !is_mouse_sequence(text) && !is_media_key(text)
}

/// Every keyboard chord in an upstream `keys` list, in upstream order.
pub fn keyboard_sequences(keys: &[String]) -> Vec<String> {
    keys.iter()
        .filter(|sequence| is_keyboard_sequence(sequence))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mouse_sequence_word_upstream_writes_is_recognised() {
        for sequence in [
            "Click",
            "Right-Click",
            "Middle-Click",
            "Back-Click",
            "Forward-Click",
            "Task-Click",
            "Click-4",
            "Click-24",
            "Wheel-Up",
            "Wheel-Down",
            "Wheel-Left",
            "Wheel-Right",
            "Middle-Drag",
            "Drag-4",
            "Double Click",
            "Double Right-Click",
            "Ctrl+Click",
            "Shift+Click",
            "Ctrl+Wheel-Up",
            "Shift+Alt+Click",
            "Hold Shift",
            "Hold Ctrl",
            "Hold Alt",
        ] {
            assert!(is_mouse_sequence(sequence), "{sequence} must be a mouse sequence");
        }
    }

    #[test]
    fn keyboard_chords_are_not_mouse_sequences() {
        for sequence in [
            "Ctrl+Space",
            "Ctrl+Right",
            "Ctrl+]",
            "Ctrl+'",
            "Ctrl+;",
            "Ctrl+W",
            "Ctrl+F4",
            "Ctrl+Shift+S",
            "PgUp",
            "PgDown",
            "Space",
            "F",
            "F6",
            "Q",
            "+",
            "-",
            "*",
            ",",
            ".",
            "/",
            "Shift+,",
            "Ctrl+Alt+1",
            "Shift++",
        ] {
            assert!(
                !is_mouse_sequence(sequence),
                "{sequence} must not be a mouse sequence"
            );
        }
    }

    #[test]
    fn media_keys_are_not_keyboard_chords() {
        for sequence in ["Media Next", "Media Play", "Media Pause", "Toggle Media Play/Pause"] {
            assert!(is_media_key(sequence));
            assert!(!is_keyboard_sequence(sequence));
        }
        assert!(is_keyboard_sequence("Ctrl+Space"));
    }

    #[test]
    fn a_keys_list_is_filtered_in_upstream_order() {
        let keys = vec![
            "Ctrl+Space".to_owned(),
            "Click".to_owned(),
            "Ctrl+Wheel-Up".to_owned(),
        ];
        assert_eq!(keyboard_sequences(&keys), vec!["Ctrl+Space".to_owned()]);

        let keys = vec![
            "Double Click".to_owned(),
            "N".to_owned(),
            "Media Next".to_owned(),
        ];
        assert_eq!(keyboard_sequences(&keys), vec!["N".to_owned()]);
    }

    #[test]
    fn an_unknown_modifier_prefix_is_not_a_mouse_sequence() {
        assert!(!is_mouse_sequence("Hyper+Click"));
        assert!(!is_mouse_sequence(""));
    }
}
