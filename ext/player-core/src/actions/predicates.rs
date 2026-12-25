//! An upstream action entry's four conditions as one value (P1.7, issue #13).
//!
//! `params/actions.py` attaches up to four predicate specs to an action:
//!
//! | Field | Upstream use (`player/managers/actions.py`) |
//! |---|---|
//! | `show_if` | the item is in the menu at all |
//! | `enable_if` | the item is shown but greyed out |
//! | `toggle` | a two-title action's checked state (Play/Pause, Mute) |
//! | `check_if` | a choice's checked state (View Mode, Aspect Ratio) |
//!
//! A missing condition is upstream's default: shown, enabled, and an item
//! without `toggle`/`check_if` is not checked. This type reads those four
//! fields from an oracle entry and answers them through [`super::logic`], so
//! the manifest's own selectors (`src/runtime/actionPredicates.ts`) and the
//! golden oracle are checked against the same rule set.

use serde_json::Value;

use super::logic::{LogicContext, eval, eval_optional};

/// One action's conditions.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ActionPredicates {
    /// `show_if`.
    pub show_if: Option<Value>,
    /// `enable_if`.
    pub enable_if: Option<Value>,
    /// `toggle`.
    pub toggle: Option<Value>,
    /// `check_if`.
    pub check_if: Option<Value>,
}

impl ActionPredicates {
    /// Read the four conditions out of one oracle `actions` entry.
    pub fn from_entry(entry: &Value) -> Self {
        Self {
            show_if: entry.get("show_if").cloned(),
            enable_if: entry.get("enable_if").cloned(),
            toggle: entry.get("toggle").cloned(),
            check_if: entry.get("check_if").cloned(),
        }
    }

    /// Whether the item is shown.
    pub fn is_shown(&self, context: &LogicContext) -> bool {
        eval_optional(self.show_if.as_ref(), context)
    }

    /// Whether the item can be chosen (shown and enabled).
    pub fn is_enabled(&self, context: &LogicContext) -> bool {
        self.is_shown(context) && eval_optional(self.enable_if.as_ref(), context)
    }

    /// The checked state, `None` for an item that is not checkable.
    pub fn is_checked(&self, context: &LogicContext) -> Option<bool> {
        self.toggle
            .as_ref()
            .map(|toggle| eval(toggle, context))
            .or_else(|| {
                self.check_if
                    .as_ref()
                    .map(|check| eval(check, context))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn context() -> LogicContext {
        LogicContext::from_json(&json!({
            "flags": {"is_active_has_video": true, "is_active_seekable": true},
            "params": {"is_paused": false, "cell_view_mode": "fit"}
        }))
    }

    #[test]
    fn a_missing_condition_is_shown_and_enabled() {
        let predicates = ActionPredicates::from_entry(&json!({}));
        assert!(predicates.is_shown(&context()));
        assert!(predicates.is_enabled(&context()));
        assert_eq!(predicates.is_checked(&context()), None);
    }

    #[test]
    fn play_pause_uses_its_toggle_predicate() {
        let entry = json!({
            "show_if": "is_active_pausable",
            "toggle": ["is_active_param_set_to", "is_paused", false]
        });
        let predicates = ActionPredicates::from_entry(&entry);
        // `is_active_pausable` is not in this context: hidden.
        assert!(!predicates.is_shown(&context()));
        assert_eq!(predicates.is_checked(&context()), Some(true));

        let mut context = context();
        context.flags.insert("is_active_pausable".into(), true);
        assert!(predicates.is_enabled(&context));
    }

    #[test]
    fn a_choice_uses_check_if_and_an_extra_enable_if() {
        let entry = json!({
            "show_if": "is_active_has_video",
            "enable_if": ["is_active_param_set_to", "cell_view_mode", "fit"],
            "check_if": ["is_active_param_set_to", "cell_view_mode", "fill"],
            "is_choice": true
        });
        let predicates = ActionPredicates::from_entry(&entry);
        assert!(predicates.is_shown(&context()));
        assert!(predicates.is_enabled(&context()));
        assert_eq!(predicates.is_checked(&context()), Some(false));
    }
}
