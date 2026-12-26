//! The templates of one's own: a Fixed Grid saved under a name
//! (`gridplayer/models/grid_templates.py`, commit `0d39520`),
//! GPL-3.0-or-later.
//!
//! They live in the **global** settings key [`TEMPLATE_SETTING`]
//! (`player/grid_templates`), not in a `.gpls`: upstream's `Playlist` model has
//! no template field at all (`grep -n grid_templates
//! gridplayer/models/playlist.py` finds nothing), so a template saved from one
//! playlist is offered in every other one. The store keeps them as a JSON
//! **array** of `{"name", "cols", "rows", "big"}` objects — exactly
//! `OwnGridTemplates.model_dump(mode="json")`, which is what upstream's
//! `QSettings` entry holds — with the empty list as the default.
//!
//! Three behaviours are less obvious than they look, and all three are pinned
//! by the committed oracle's `own_templates_cases`:
//!
//! - [`OwnGridTemplates::added`] **replaces in place** when the name is already
//!   there (at the index it was at), and appends otherwise.
//! - [`OwnGridTemplates::removed`] is upstream's raw Python slice
//!   `root[:index] + root[index+1:]`, negative indices and all — so `-1` on two
//!   templates duplicates the first, which is what Python does. The manager
//!   never reaches that path: `cmd_delete` guards the index first
//!   ([`super::controller`]), so only a hand-written store can.
//! - [`OwnGridTemplates::from_json`] is upstream's `model_validate`: a JSON
//!   array of objects, `big` optional (an empty list when missing), a `big`
//!   entry that is not exactly four numbers refused, a missing `name` refused,
//!   unknown keys ignored — and a wrapped `{"root": [...]}` object refused,
//!   because a `RootModel` validates its root, not a field of it.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::template::GridTemplate;

/// A Fixed Grid saved as a template, under the name it was given (upstream
/// `OwnGridTemplate`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnGridTemplate {
    /// The name it is listed under.
    pub name: String,
    /// How many columns it has.
    pub cols: i64,
    /// How many rows it has.
    pub rows: i64,
    /// Its big cells, as a [`GridTemplate`] keeps them.
    #[serde(default)]
    pub big: Vec<[i64; 4]>,
}

impl OwnGridTemplate {
    /// A template under this name.
    pub fn new(name: impl Into<String>, cols: i64, rows: i64, big: Vec<[i64; 4]>) -> Self {
        Self {
            name: name.into(),
            cols,
            rows,
            big,
        }
    }

    /// The grid it makes (upstream `OwnGridTemplate.template`).
    pub fn template(&self) -> GridTemplate {
        GridTemplate::new(self.cols, self.rows, self.big.clone())
    }
}

/// Why a stored templates value is not one (upstream's `ValidationError`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplatesError {
    /// What is wrong with it, in the user's words.
    pub message: String,
}

impl TemplatesError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for TemplatesError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.message)
    }
}

impl std::error::Error for TemplatesError {}

/// The templates of one's own, in the order they were saved in (upstream
/// `OwnGridTemplates`).
///
/// It is (de)serialized **as the JSON array itself** (`transparent`), which is
/// a Pydantic `RootModel`'s own JSON shape — the same array the setting holds —
/// so a session or a request can carry it inline.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct OwnGridTemplates {
    /// The templates.
    pub root: Vec<OwnGridTemplate>,
}

/// Upstream's slice index on a list of `len`, as Python normalises it: a
/// negative index counts from the end and clamps at zero, a positive one at
/// the length.
///
/// It takes an `i128` on purpose: callers pass a raw `i64` out of a hand-written
/// store, so `len + index` on `i64::MIN` and `index + 1` on `i64::MAX` would
/// overflow in `i64` before the clamp could help.
fn slice_index(index: i128, len: usize) -> usize {
    let len = len as i128;
    let normalised = if index < 0 { len + index } else { index };
    normalised.clamp(0, len) as usize
}

impl OwnGridTemplates {
    /// No templates.
    pub fn new() -> Self {
        Self::default()
    }

    /// These templates, in this order.
    pub fn from_list(root: Vec<OwnGridTemplate>) -> Self {
        Self { root }
    }

    /// How many there are.
    pub fn len(&self) -> usize {
        self.root.len()
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.root.is_empty()
    }

    /// They iterate in their saved order.
    pub fn iter(&self) -> impl Iterator<Item = &OwnGridTemplate> {
        self.root.iter()
    }

    /// One by index, `None` past the ends.
    pub fn get(&self, index: i64) -> Option<&OwnGridTemplate> {
        if index < 0 || index as usize >= self.root.len() {
            return None;
        }
        self.root.get(index as usize)
    }

    /// With this one at the end, or in the place of one of its name
    /// (upstream `added`).
    pub fn added(&self, template: OwnGridTemplate) -> Self {
        let mut root = self.root.clone();
        match root.iter().position(|own| own.name == template.name) {
            Some(index) => root[index] = template,
            None => root.push(template),
        }
        Self { root }
    }

    /// Without the one at this index (upstream `removed`, raw Python slicing).
    ///
    /// The indices are Python's, so an index past the ends returns the whole
    /// list and `-1` duplicates the first: `root[:index] + root[index + 1:]`,
    /// with both slices normalised separately, computed in `i128` so neither
    /// `index + 1` nor `len + index` can overflow.
    pub fn removed(&self, index: i64) -> Self {
        let len = self.root.len();
        let head = slice_index(index as i128, len);
        let tail = slice_index(index as i128 + 1, len);
        let mut root: Vec<OwnGridTemplate> = self.root[..head].to_vec();
        root.extend_from_slice(&self.root[tail..]);
        Self { root }
    }

    /// Renamed in place, keeping its index (this build's rename: upstream's
    /// manager only re-saves under a new name, see ADR `0025`).
    ///
    /// `None` when the index is not one of them; [`Err`] when another template
    /// already has that name, so a rename can never create a duplicate.
    pub fn renamed(&self, index: i64, name: &str) -> Result<Option<Self>, TemplatesError> {
        let Some(own) = self.get(index) else {
            return Ok(None);
        };
        if self
            .iter()
            .any(|other| other.name == name && other.name != own.name)
        {
            return Err(TemplatesError::new(format!(
                "there is a template \u{201c}{name}\u{201d} already"
            )));
        }
        let mut renamed = own.clone();
        renamed.name = name.to_owned();
        let mut root = self.root.clone();
        root[index as usize] = renamed;
        Ok(Some(Self { root }))
    }

    /// The templates as the store keeps them: a JSON array of objects, `big`
    /// always written (`model_dump(mode="json")`).
    pub fn to_json(&self) -> Vec<Value> {
        self.root
            .iter()
            .map(|own| {
                serde_json::json!({
                    "name": own.name,
                    "cols": own.cols,
                    "rows": own.rows,
                    "big": own
                        .big
                        .iter()
                        .map(|cell| serde_json::json!(cell))
                        .collect::<Vec<_>>(),
                })
            })
            .collect()
    }

    /// The JSON text the store keeps.
    pub fn to_json_text(&self) -> String {
        Value::Array(self.to_json()).to_string()
    }

    /// Upstream's `model_validate`: the templates a stored value holds.
    ///
    /// Takes a JSON value — the array, or its text through
    /// [`Self::from_json_text`] — and refuses anything that is not one, with
    /// the reason.
    pub fn from_json(value: &Value) -> Result<Self, TemplatesError> {
        let Value::Array(items) = value else {
            return Err(TemplatesError::new(
                "the templates must be a JSON array of templates",
            ));
        };

        let mut root = Vec::with_capacity(items.len());
        for item in items {
            let Value::Object(object) = item else {
                return Err(TemplatesError::new("a template must be a JSON object"));
            };
            let name = match object.get("name") {
                Some(Value::String(name)) => name.clone(),
                Some(_) => return Err(TemplatesError::new("a template's \"name\" must be text")),
                None => return Err(TemplatesError::new("a template needs a \"name\"")),
            };
            let number = |key: &str| -> Result<i64, TemplatesError> {
                match object.get(key) {
                    Some(Value::Number(number)) => number.as_i64().ok_or_else(|| {
                        TemplatesError::new(format!("a template's \"{key}\" must be a whole number"))
                    }),
                    Some(_) => Err(TemplatesError::new(format!(
                        "a template's \"{key}\" must be a whole number"
                    ))),
                    None => Err(TemplatesError::new(format!(
                        "a template needs \"{key}\""
                    ))),
                }
            };
            let cols = number("cols")?;
            let rows = number("rows")?;

            let big = match object.get("big") {
                None => Vec::new(),
                Some(Value::Array(cells)) => {
                    let mut big = Vec::with_capacity(cells.len());
                    for cell in cells {
                        let Value::Array(parts) = cell else {
                            return Err(TemplatesError::new(
                                "a big cell must be an array of four numbers",
                            ));
                        };
                        let parts: Vec<i64> = parts
                            .iter()
                            .map(|part| {
                                part.as_i64().ok_or_else(|| {
                                    TemplatesError::new(
                                        "a big cell must be an array of four numbers",
                                    )
                                })
                            })
                            .collect::<Result<_, _>>()?;
                        let Ok(cell) = <[i64; 4]>::try_from(parts) else {
                            return Err(TemplatesError::new(
                                "a big cell must be an array of four numbers",
                            ));
                        };
                        big.push(cell);
                    }
                    big
                }
                Some(_) => {
                    return Err(TemplatesError::new(
                        "a template's \"big\" must be an array",
                    ))
                }
            };

            root.push(OwnGridTemplate {
                name,
                cols,
                rows,
                big,
            });
        }

        Ok(Self { root })
    }

    /// Upstream's `model_validate` on the stored text.
    pub fn from_json_text(text: &str) -> Result<Self, TemplatesError> {
        let value: Value = serde_json::from_str(text)
            .map_err(|error| TemplatesError::new(format!("the templates are not JSON: {error}")))?;
        Self::from_json(&value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a() -> OwnGridTemplate {
        OwnGridTemplate::new("A", 2, 2, vec![[0, 0, 2, 1]])
    }

    fn b() -> OwnGridTemplate {
        OwnGridTemplate::new("B", 3, 2, vec![])
    }

    #[test]
    fn adding_appends_or_replaces_where_the_name_is() {
        let empty = OwnGridTemplates::new();
        assert_eq!(empty.added(a()).root, vec![a()]);

        let two = OwnGridTemplates::from_list(vec![a(), b()]);
        assert_eq!(two.added(b()).root, vec![a(), b()]);

        // A replaced one keeps its index.
        let replaced = two.added(OwnGridTemplate::new("A", 5, 4, vec![[1, 1, 2, 2]]));
        assert_eq!(replaced.root[0].cols, 5);
        assert_eq!(replaced.root[1], b());
    }

    #[test]
    fn removing_is_the_python_slice() {
        let two = OwnGridTemplates::from_list(vec![a(), b()]);
        assert_eq!(two.removed(0).root, vec![b()]);
        assert_eq!(two.removed(1).root, vec![a()]);
        // Past the end: both slices are the whole list vs nothing.
        assert_eq!(two.removed(2).root, vec![a(), b()]);
        assert_eq!(two.removed(3).root, vec![a(), b()]);
        assert_eq!(two.removed(-3).root, vec![a(), b()]);
        // Python's `root[:-1] + root[0:]` really does duplicate the first.
        assert_eq!(two.removed(-1).root, vec![a(), a(), b()]);
        assert_eq!(OwnGridTemplates::new().removed(0).root, vec![]);
    }

    #[test]
    fn removing_handles_extreme_indices_without_overflow() {
        // Python's `root[:index] + root[index + 1:]` run on `["A", "B"]` for
        // every index that used to be able to overflow `index + 1`
        // (`i64::MAX`) or `len + index` (`i64::MIN`).
        let two = OwnGridTemplates::from_list(vec![a(), b()]);
        let expected: Vec<(i64, Vec<OwnGridTemplate>)> = vec![
            (-20, vec![a(), b()]),
            (-3, vec![a(), b()]),
            (-1, vec![a(), a(), b()]),
            (0, vec![b()]),
            (1, vec![a()]),
            (2, vec![a(), b()]),
            (3, vec![a(), b()]),
            (i64::MIN, vec![a(), b()]),
            (i64::MAX, vec![a(), b()]),
        ];
        for (index, root) in expected {
            assert_eq!(two.removed(index).root, root, "removed({index})");
        }

        // No templates at all: every index is the empty list.
        for index in [i64::MIN, -1, 0, 1, i64::MAX] {
            assert_eq!(
                OwnGridTemplates::new().removed(index).root,
                Vec::<OwnGridTemplate>::new(),
                "removed({index}) on none"
            );
        }
    }

    #[test]
    fn renaming_keeps_the_index_and_refuses_a_taken_name() {
        let two = OwnGridTemplates::from_list(vec![a(), b()]);
        let renamed = two
            .renamed(1, "Wide")
            .expect("a free name is fine")
            .expect("the index is one of them");
        assert_eq!(renamed.root[0], a());
        assert_eq!(renamed.root[1].name, "Wide");
        assert_eq!(renamed.root[1].cols, 3);

        assert!(two.renamed(0, "B").is_err());
        assert_eq!(two.renamed(9, "C"), Ok(None));
        // Renaming to its own name is not a clash.
        assert_eq!(two.renamed(0, "A").unwrap().unwrap().root, two.root);
    }

    #[test]
    fn a_stored_value_is_validated_the_way_upstream_validates_it() {
        let ok = OwnGridTemplates::from_json(&serde_json::json!([
            {"name": "T", "cols": 3, "rows": 2, "big": [[0, 0, 1, 2]]}
        ]))
        .expect("a well-formed template");
        assert_eq!(ok.root[0].big, vec![[0, 0, 1, 2]]);

        // `big` is optional and comes back as an empty list.
        let without_big = OwnGridTemplates::from_json(&serde_json::json!([
            {"name": "T", "cols": 3, "rows": 2}
        ]))
        .expect("big is optional");
        assert_eq!(without_big.to_json()[0]["big"], serde_json::json!([]));

        // Unknown keys are ignored, as Pydantic's default extra is.
        let extra = OwnGridTemplates::from_json(&serde_json::json!([
            {"name": "T", "cols": 3, "rows": 2, "colour": "red"}
        ]))
        .expect("an unknown key is ignored");
        assert_eq!(extra.root[0].name, "T");

        for broken in [
            serde_json::json!("not-a-list"),
            serde_json::json!({"root": [{"name": "T", "cols": 3, "rows": 2}]}),
            serde_json::json!([{"cols": 3, "rows": 2}]),
            serde_json::json!([{"name": "T", "cols": 3, "rows": 2, "big": [[0, 0, 2]]}]),
            serde_json::json!([{"name": "T", "cols": 3, "rows": 2, "big": [[0, 0, 2, 2, 2]]}]),
            serde_json::json!([{"name": "T", "cols": "3", "rows": 2}]),
        ] {
            assert!(
                OwnGridTemplates::from_json(&broken).is_err(),
                "{broken} should be refused"
            );
        }

        assert!(OwnGridTemplates::from_json_text("[]").is_ok());
        assert!(OwnGridTemplates::from_json_text("[not json").is_err());
    }

    #[test]
    fn the_stored_text_round_trips() {
        let templates = OwnGridTemplates::from_list(vec![a(), b()]);
        let text = templates.to_json_text();
        assert_eq!(OwnGridTemplates::from_json_text(&text), Ok(templates));
    }
}
