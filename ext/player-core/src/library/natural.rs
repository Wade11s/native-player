//! The order a person puts files in, ported from upstream
//! `gridplayer/utils/next_file.py` (`natural_key`, `order_key`,
//! `neighbour_place`).
//!
//! Upstream builds a Python tuple `(natural, folded, name)`:
//!
//! ```python
//! folded = name.casefold()
//! parts = re.split(r"(\d+)", folded)          # ['track', '2', '.mkv']
//! natural = tuple(int(p) if i % 2 else p for i, p in enumerate(parts))
//! return natural, folded, name
//! ```
//!
//! so digits compare as **numbers** (`track2` before `track10`), letters
//! case-insensitively, and the name as it is settles a tie. This module
//! reproduces that exactly:
//!
//! - Parts alternate string, number, string, number … starting with a
//!   string, so a number is only ever compared with a number. A number is
//!   kept as its digits without leading zeros, compared by length and then
//!   lexicographically — arbitrary precision, so a 400-digit run never
//!   overflows and `x0`/`x00`/`x000` all compare equal as numbers and fall
//!   through to the name tiebreak, exactly as Python's `int()` does.
//! - Python compares tuples element by element and a shorter tuple that is a
//!   prefix of a longer one is **less**; `Part` lists follow the same rule
//!   before `folded` and the original name are consulted.
//! - Digit runs are ASCII digits only (`\d` in Python matches every Unicode
//!   decimal digit; a name written in Arabic-Indic or Devanagari digits sorts
//!   as text here, never as a number — documented rather than silently
//!   half-converted, and no local video file the app handles uses them).
//! - [`casefold`] is Unicode full case folding as far as it matters here:
//!   `ß`/`ẞ` → `ss`, final sigma `ς` and capital `Σ` → `σ`, `İ` → `i` plus
//!   U+0307, ASCII `A-Z` lowered, and Rust's full `to_lowercase` for every
//!   other cased character. **Known deviation, documented:** a handful of
//!   *fold-only* mappings are expansions `to_lowercase` does not make —
//!   Armenian ech-yiwn U+0587 folds to `եւ` (U+0565 U+0582), and a few other
//!   fold-only expansions likewise — so such a name compares by its lower
//!   case here instead of its fold. No local file name the app handles
//!   contains them; a full `CaseFolding.txt` table would close the gap if a
//!   parity case ever appears. The oracle fixture
//!   (`tests/fixtures/library/upstream_oracle.json`, produced by AST-extracting
//!   upstream's pure functions without executing Qt) pins 43 tricky names
//!   including leading zeros, case ties, `Straße`/`strasse`, dotted-İ and
//!   Greek final sigma.
//!
//! Folder traversal order (`order_key`) has one more rule from upstream: a
//! path is cut into one step per folder from the root, a folder's own files
//! before its subfolders (`_FILE = 0`, `_FOLDER = 1`), and a path that is
//! not under the root falls back to its file name alone.

use std::cmp::Ordering;
use std::path::Path;

/// A file step in a path's sort key: a folder's own files come before its
/// subfolders, so a file is `0` and a folder `1` (upstream `_FILE` /
/// `_FOLDER`).
pub const KEY_FILE: u8 = 0;
/// See [`KEY_FILE`].
pub const KEY_FOLDER: u8 = 1;

/// How many files in a row may be gone from a folder looked through earlier
/// before it is taken to be another folder by now (upstream
/// `MAX_MISSING_FILES`).
pub const MAX_MISSING_FILES: usize = 10;

/// Unicode full case folding, as Python's `str.casefold()` does it for the
/// characters this app sorts. See the module doc for the fold-only mappings
/// (U+0587 and its like) that `to_lowercase` makes differently: they are the
/// one deliberate gap in this port.
pub fn casefold(name: &str) -> String {
    let mut folded = String::with_capacity(name.len());

    for character in name.chars() {
        match character {
            // Full folding expands these; `to_lowercase` alone would not.
            'ß' | 'ẞ' => folded.push_str("ss"),
            // Greek final sigma folds to the ordinary one.
            'ς' | 'Σ' => folded.push('σ'),
            // Dotted capital I keeps its combining dot in the fold.
            'İ' => folded.push_str("i\u{307}"),
            'A'..='Z' => folded.push(character.to_ascii_lowercase()),
            _ => folded.extend(character.to_lowercase()),
        }
    }

    folded
}

/// One part of a natural key: a run of non-digits, or a run of digits kept
/// as canonical (leading-zero-trimmed) text.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Part {
    /// A run of non-digit characters, case-folded.
    Text(String),
    /// A run of digits without leading zeros (`""` is zero).
    Number(String),
}

impl Ord for Part {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Text(one), Self::Text(other)) => one.cmp(other),
            (Self::Number(one), Self::Number(other)) => {
                // Arbitrary precision: length first, then digits.
                one.len().cmp(&other.len()).then_with(|| one.cmp(other))
            }
            // Unreachable for keys built by [`natural_key`] (positions
            // alternate), defined so the ordering is total.
            (Self::Text(_), Self::Number(_)) => Ordering::Less,
            (Self::Number(_), Self::Text(_)) => Ordering::Greater,
        }
    }
}

impl PartialOrd for Part {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// A name's sort key: the natural parts, the case-folded name, and the name
/// as it is — upstream's `(natural, folded, name)` tuple.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NaturalKey {
    /// Alternating text and number runs (`re.split(r"(\d+)", folded)`).
    pub parts: Vec<Part>,
    /// The whole name, case-folded.
    pub folded: String,
    /// The name as it is written.
    pub original: String,
}

impl NaturalKey {
    /// Upstream `natural_key`.
    pub fn new(name: &str) -> Self {
        let folded = casefold(name);

        // `re.split(r"(\d+)", folded)` always yields an odd-length list that
        // starts and ends with a (possibly empty) text run: `"123"` is
        // `["", "123", ""]` and `"a1"` is `["a", "1", ""]`. Keeping the
        // empty runs is what makes a name that starts with a number sort
        // before one that starts with a letter (the empty string is less)
        // and what makes the prefix rule match Python's tuple comparison.
        let mut parts = Vec::new();
        let mut characters = folded.chars().peekable();

        parts.push(Part::Text(take_run(&mut characters, false)));

        loop {
            let digits = take_run(&mut characters, true);
            if digits.is_empty() {
                break;
            }
            parts.push(Part::Number(canonical_digits(&digits)));
            parts.push(Part::Text(take_run(&mut characters, false)));
        }

        Self {
            parts,
            folded,
            original: name.to_owned(),
        }
    }
}

/// Take the next run of digits (`digits`) or of everything else.
fn take_run(characters: &mut std::iter::Peekable<std::str::Chars<'_>>, digits: bool) -> String {
    let mut run = String::new();

    while let Some(character) = characters.peek().copied() {
        if character.is_ascii_digit() != digits {
            break;
        }
        run.push(character);
        characters.next();
    }

    run
}

fn canonical_digits(digits: &str) -> String {
    let trimmed = digits.trim_start_matches('0');
    if trimmed.is_empty() {
        String::new()
    } else {
        trimmed.to_owned()
    }
}

impl Ord for NaturalKey {
    fn cmp(&self, other: &Self) -> Ordering {
        // Python compares the tuples element by element; a shorter prefix is
        // less, then the folded name and the name as written settle a tie.
        for (one, other) in self.parts.iter().zip(&other.parts) {
            match one.cmp(other) {
                Ordering::Equal => continue,
                ordering => return ordering,
            }
        }

        self.parts
            .len()
            .cmp(&other.parts.len())
            .then_with(|| self.folded.cmp(&other.folded))
            .then_with(|| self.original.cmp(&other.original))
    }
}

impl PartialOrd for NaturalKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// One step of a path's sort key: a folder (`KEY_FOLDER`) or the file
/// itself (`KEY_FILE`), keyed by its name.
pub type KeyStep = (u8, NaturalKey);

/// Where a file under a root comes in the order they are played in —
/// upstream `order_key`.
pub fn order_key(path: &Path, root: &Path) -> Vec<KeyStep> {
    let relative = path.strip_prefix(root).ok();
    let parts: Vec<String> = match relative {
        Some(relative) => relative
            .components()
            .filter_map(|component| match component {
                std::path::Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
                // `.`/`..`/root markers do not name a step (Python's
                // `PurePath.parts` keeps only named components too, but `.`
                // normalizes away).
                _ => None,
            })
            .collect(),
        None => Vec::new(),
    };

    if parts.is_empty() {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        return vec![(KEY_FILE, NaturalKey::new(&name))];
    }

    let mut key: Vec<KeyStep> = parts[..parts.len() - 1]
        .iter()
        .map(|folder| (KEY_FOLDER, NaturalKey::new(folder)))
        .collect();
    key.push((KEY_FILE, NaturalKey::new(&parts[parts.len() - 1])));
    key
}

/// The place so many on from one, not yet taken round an end — upstream
/// `neighbour_place`.
///
/// For a file that is not among the list any more, counted from where it
/// would be: the one there now is the one after it, and the one before it
/// the one before that.
pub fn neighbour_place(place: i64, is_found: bool, step: i64) -> i64 {
    if !is_found && step > 0 {
        return place + step - 1;
    }

    place + step
}

/// A place wrapped round a list of `count` items, and whether wrapping was
/// needed (Python's `%` is a Euclidean modulo; Rust's `%` is not, so this
/// is the port of `place % count`).
pub fn wrapped_place(place: i64, count: usize) -> (usize, bool) {
    if count == 0 {
        return (0, false);
    }

    let count = count as i64;
    let mut wrapped = place % count;
    if wrapped < 0 {
        wrapped += count;
    }

    (wrapped as usize, !(0..count).contains(&place))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(order: &[&str]) -> Vec<String> {
        order.iter().map(|name| (*name).to_owned()).collect()
    }

    fn sorted(mut names: Vec<String>) -> Vec<String> {
        names.sort_by_key(|name| NaturalKey::new(name));
        names
    }

    #[test]
    fn numbers_compare_as_numbers() {
        // Upstream's own order: `clip2` before `clip10` (numbers count), and
        // `clip 1` after both — `"clip"` is a prefix of `"clip "`, so the
        // shorter text run sorts first (oracle `natural_sorted_names`).
        assert_eq!(
            sorted(names(&["clip 1.mp4", "clip10.mp4", "clip2.mp4"])),
            names(&["clip2.mp4", "clip10.mp4", "clip 1.mp4"])
        );
    }

    #[test]
    fn the_name_as_written_settles_a_tie() {
        // Same folded key; uppercase sorts before lowercase, as Python does.
        assert_eq!(
            sorted(names(&["a.mkv", "A.mkv"])),
            names(&["A.mkv", "a.mkv"])
        );
    }

    #[test]
    fn huge_numbers_do_not_overflow() {
        let huge = "9".repeat(400);
        let slightly_bigger = format!("1{}", "0".repeat(400));
        let order = sorted(vec![
            format!("x{slightly_bigger}.mp4"),
            format!("x{huge}.mp4"),
        ]);
        assert_eq!(order[0], format!("x{huge}.mp4"));
        assert_eq!(order[1], format!("x{slightly_bigger}.mp4"));
    }

    #[test]
    fn ordering_places_files_before_subfolders() {
        let root = Path::new("root");
        let mut keys = [
            order_key(Path::new("root/sub/a.mp4"), root),
            order_key(Path::new("root/a.mp4"), root),
            order_key(Path::new("root/sub/10.mp4"), root),
        ];
        keys.sort();
        let rendered: Vec<Vec<String>> = keys
            .iter()
            .map(|key| {
                key.iter()
                    .map(|(step, natural)| format!("{step}:{}", natural.original))
                    .collect()
            })
            .collect();
        assert_eq!(
            rendered,
            vec![
                vec!["0:a.mp4".to_owned()],
                vec!["1:sub".to_owned(), "0:10.mp4".to_owned()],
                vec!["1:sub".to_owned(), "0:a.mp4".to_owned()],
            ]
        );
    }

    #[test]
    fn a_path_outside_the_root_keys_by_its_file_name() {
        let key = order_key(Path::new("other/a.mp4"), Path::new("root"));
        assert_eq!(key.len(), 1);
        assert_eq!(key[0].0, KEY_FILE);
        assert_eq!(key[0].1.original, "a.mp4");
    }

    #[test]
    fn neighbour_place_matches_upstream() {
        assert_eq!(neighbour_place(-1, true, -1), -2);
        assert_eq!(neighbour_place(-1, true, 1), 0);
        assert_eq!(neighbour_place(-1, false, 1), -1);
        assert_eq!(neighbour_place(-1, false, 2), 0);
        assert_eq!(neighbour_place(0, true, -1), -1);
    }

    #[test]
    fn wrapping_uses_euclidean_modulo() {
        assert_eq!(wrapped_place(-1, 3), (2, true));
        assert_eq!(wrapped_place(3, 3), (0, true));
        assert_eq!(wrapped_place(2, 3), (2, false));
        assert_eq!(wrapped_place(0, 0), (0, false));
    }

    #[test]
    fn casefold_handles_the_tricky_characters() {
        assert_eq!(casefold("Straße"), "strasse");
        assert_eq!(casefold("STRASSE"), "strasse");
        assert_eq!(casefold("Σίσυφος"), "σίσυφοσ");
        assert_eq!(casefold("İstanbul"), "i\u{307}stanbul");
        assert_eq!(casefold("ФИЛЬМ"), "фильм");
        assert_eq!(casefold("ÄÖÜ"), "äöü");
    }
}
