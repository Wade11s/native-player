//! The bookmark rules (P2.5, issue #20).
//!
//! A verbatim port of `gridplayer/utils/bookmarks.py` at upstream commit
//! `0d395209d6a59a98c64019ab0fbe92d147602f83` (GPL-3.0-or-later,
//! vzhd1701/gridplayer), minus `file_key`'s YouTube-id branch (NativePlayer
//! opens local files and folders only, SPEC §1) — [`file_key`] here is the path
//! half of upstream's rule, including its `os.path.normpath` semantics.
//!
//! The three rules that matter most, and why they are what they are:
//!
//! - **A bookmark's identity within a file is its `time_ms`.** [`in_order`]
//!   keeps one per place, so two bookmarks can never share a time, and a menu
//!   item can capture its time (never its label, which may repeat) to seek to.
//! - **"At a place" means within [`BOOKMARK_SAME_MS`].** [`is_bookmarked`]
//!   refuses a second bookmark that close, [`merged`] folds lists together that
//!   close, and [`bookmark_at`] answers the nearest one a jump would go from.
//! - **"Has only just gone past" is a different tolerance from "near".**
//!   [`bookmark_on`] looks [`BOOKMARK_BACK_MS`] back and [`BOOKMARK_AHEAD_MS`]
//!   ahead, which is why Next and Previous step one bookmark at a time even
//!   when two are a second apart.

use std::collections::BTreeMap;

use crate::playlist::Bookmark;

use super::chapters::CHAPTER_TOLERANCE_MS;
use super::time_txt::{parse_time_txt, timestamp_txt};

/// How near two bookmarks are one place (`BOOKMARK_SAME_MS`).
pub const BOOKMARK_SAME_MS: i64 = 500;

/// How near a bookmark the video counts as at it (`BOOKMARK_AT_MS`).
pub const BOOKMARK_AT_MS: i64 = 1_000;

/// How far back Next and Previous count the bookmark the video is on
/// (`BOOKMARK_BACK_MS`).
pub const BOOKMARK_BACK_MS: i64 = 1_000;

/// How far ahead Next and Previous count it (`BOOKMARK_AHEAD_MS`, which
/// upstream defines as the chapter tolerance).
pub const BOOKMARK_AHEAD_MS: i64 = CHAPTER_TOLERANCE_MS;

/// What sets a timestamp apart from the name beside it (`_NAME_SEPARATORS`).
const NAME_SEPARATORS: [char; 10] = [
    ' ', '\t', '-', '\u{2013}', '\u{2014}', ':', '|', '\u{2022}', '\u{b7}', '*',
];

/// `os.path.normcase(os.path.normpath(uri))` for the path half: on macOS
/// `normcase` is the identity, so what is left is Python's `posixpath`
/// normalization, ported exactly (including its one- and two-slash rules).
pub fn file_key(uri: &str) -> String {
    posix_normpath(uri)
}

/// Python's `posixpath.normpath`, verbatim: one or two leading slashes are
/// kept, three or more collapse to one, `.` components go, `..` takes the
/// component before it where there is one, and the empty path is `.`.
pub fn posix_normpath(path: &str) -> String {
    if path.is_empty() {
        return ".".to_owned();
    }

    let initial_slashes = if path.starts_with('/') {
        if path.starts_with("//") && !path.starts_with("///") {
            2
        } else {
            1
        }
    } else {
        0
    };

    let mut components: Vec<&str> = Vec::new();

    for component in path.split('/') {
        if component.is_empty() || component == "." {
            continue;
        }

        if component == ".."
            && (initial_slashes == 0 && components.is_empty()
                || components.last().is_some_and(|last| *last == ".."))
        {
            components.push(component);
            continue;
        }

        if component == ".." {
            components.pop();
            continue;
        }

        components.push(component);
    }

    let joined = components.join("/");

    let normalized = if initial_slashes == 0 {
        joined
    } else {
        format!("{}{joined}", "/".repeat(initial_slashes))
    };

    if normalized.is_empty() {
        ".".to_owned()
    } else {
        normalized
    }
}

/// A colour as a bookmark keeps it, `#rrggbb` lowercased, or `None` for
/// something that is no colour (upstream `models/bookmark.py::bookmark_color`,
/// through the playlist codec's one implementation).
pub fn bookmark_color(color: Option<&serde_json::Value>) -> Option<String> {
    crate::playlist::model::bookmark_color(color)
}

/// First to last, and only one to a place: the first of those at one
/// (upstream `in_order`).
pub fn in_order(bookmarks: impl IntoIterator<Item = Bookmark>) -> Vec<Bookmark> {
    let mut first_at_time: BTreeMap<i64, Bookmark> = BTreeMap::new();

    for bookmark in bookmarks {
        first_at_time.entry(bookmark.time_ms).or_insert(bookmark);
    }

    first_at_time.into_values().collect()
}

/// The bookmarks with one more, in its place among them (upstream
/// `with_bookmark`, a stable `insort` by time).
pub fn with_bookmark(bookmarks: &[Bookmark], bookmark: Bookmark) -> Vec<Bookmark> {
    let mut added = bookmarks.to_vec();
    let at = added.partition_point(|kept| kept.time_ms <= bookmark.time_ms);
    added.insert(at, bookmark);
    added
}

/// Several lists of one file's bookmarks made one (upstream `merged`).
///
/// Every place any of them marks, once: where two are at the same place, the
/// first list's is kept, with the first name and the first colour there are
/// among them, so that a name or a colour given in one is not lost to one left
/// without in another.
pub fn merged(lists: &[Vec<Bookmark>]) -> Vec<Bookmark> {
    let mut result: Vec<Bookmark> = Vec::new();

    for bookmarks in lists {
        for bookmark in bookmarks {
            let same = result
                .iter()
                .position(|kept| (kept.time_ms - bookmark.time_ms).abs() < BOOKMARK_SAME_MS);

            let Some(index) = same else {
                result = with_bookmark(&result, bookmark.clone());
                continue;
            };

            let kept = &mut result[index];
            if kept.name.is_none() && bookmark.name.is_some() {
                kept.name = bookmark.name.clone();
            }
            if kept.color.is_none() && bookmark.color.is_some() {
                kept.color = bookmark.color.clone();
            }
        }
    }

    result
}

/// The bookmarks as timestamps, one to a line, the way lists of chapters are
/// written: where it is, then its name if it has one (upstream
/// `bookmarks_txt`).
pub fn bookmarks_txt(bookmarks: &[Bookmark], length_ms: i64, is_precise: bool) -> String {
    bookmarks
        .iter()
        .map(|bookmark| {
            let time_txt = timestamp_txt(bookmark.time_ms, length_ms, is_precise);
            match &bookmark.name {
                Some(name) if !name.is_empty() => format!("{time_txt} {name}"),
                _ => time_txt,
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// One timestamp found in a line of text, with whether its time was in whole
/// seconds (upstream `_timestamps`' second value).
struct FoundTimestamp {
    bookmark: Bookmark,
    is_whole_second: bool,
}

/// The digits at `at`, between `min` and `max` of them, greedily: the length
/// the regex's `\d{min,max}` would take.
fn digits_at(text: &str, at: usize, min: usize, max: usize) -> Option<(&str, usize)> {
    let bytes = text.as_bytes();
    let mut end = at;
    while end < bytes.len() && end - at < max && bytes[end].is_ascii_digit() {
        end += 1;
    }
    if end - at < min {
        return None;
    }
    Some((&text[at..end], end))
}

/// The digits at `at`, exactly `count` of them.
fn exact_digits_at(text: &str, at: usize, count: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if at + count > bytes.len() {
        return None;
    }
    if !bytes[at..at + count].iter().all(u8::is_ascii_digit) {
        return None;
    }
    Some(at + count)
}

/// Whether a match may start at `at`: the character before is none of a digit,
/// a colon or a dot (`(?<![\d:.])`).
fn may_start_at(text: &str, at: usize) -> bool {
    if at == 0 {
        return true;
    }
    !matches!(text.as_bytes()[at - 1], b'0'..=b'9' | b':' | b'.')
}

/// Whether a match may end at `at`: the character after is none of a digit or a
/// colon (`(?![\d:])`).
fn may_end_at(text: &str, at: usize) -> bool {
    !matches!(text.as_bytes().get(at), Some(b'0'..=b'9' | b':'))
}

/// The timestamp starting at `at` with a `[hh:]mm:ss` body, if there is one.
fn timestamp_body_at(text: &str, at: usize, with_hours: bool) -> Option<(usize, bool)> {
    let mut cursor = at;

    if with_hours {
        let (_, end) = digits_at(text, cursor, 1, 2)?;
        if text.as_bytes().get(end) != Some(&b':') {
            return None;
        }
        cursor = end + 1;
    }

    let (_, end) = digits_at(text, cursor, 1, 2)?;
    if text.as_bytes().get(end) != Some(&b':') {
        return None;
    }
    cursor = end + 1;

    cursor = exact_digits_at(text, cursor, 2)?;

    // The fraction, `(?:\.(\d+))?`, greedy — and given back where taking it
    // would leave the match unable to end (the regex backtracks the optional
    // group to nothing, and the `.` it passed is a character a match may end
    // before).
    let before_fraction = cursor;
    let mut has_fraction = false;
    if text.as_bytes().get(cursor) == Some(&b'.')
        && let Some((_, end)) = digits_at(text, cursor + 1, 1, usize::MAX)
    {
        cursor = end;
        has_fraction = true;
    }

    if may_end_at(text, cursor) {
        return Some((cursor, !has_fraction));
    }

    if has_fraction && may_end_at(text, before_fraction) {
        return Some((before_fraction, true));
    }

    None
}

/// The first timestamp in `line`, matched as the regex does (leftmost, then
/// longest alternative first).
fn find_timestamp(line: &str) -> Option<FoundTimestamp> {
    for (index, _) in line.char_indices() {
        if !may_start_at(line, index) {
            continue;
        }

        let found = timestamp_body_at(line, index, true)
            .or_else(|| timestamp_body_at(line, index, false));

        let Some((end, is_whole_second)) = found else {
            continue;
        };

        let time_ms = parse_time_txt(&line[index..end])?;

        let before = line[..index].trim_end();
        let before = before.trim_end_matches(['[', '(']);
        let after = line[end..].trim_start();
        let after = after.trim_start_matches([')', ']']);

        let mut name = [before, after]
            .into_iter()
            .filter(|part| !part.trim().is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        name = name.trim_matches(NAME_SEPARATORS).to_owned();

        return Some(FoundTimestamp {
            bookmark: Bookmark {
                time_ms,
                name: if name.is_empty() { None } else { Some(name) },
                color: None,
                extra: Default::default(),
            },
            is_whole_second,
        });
    }

    None
}

/// The bookmarks in timestamps, each with whether its time was in whole
/// seconds (upstream `_timestamps`).
fn timestamps(text: &str) -> Vec<FoundTimestamp> {
    text.lines().filter_map(find_timestamp).collect()
}

/// The bookmarks in timestamps, one to a line, as lists of chapters are written
/// or [`bookmarks_txt`] writes them; lines without one are passed over
/// (upstream `parse_bookmarks_txt`).
///
/// The name is the rest of the line, on either side of the time, without what
/// sets the two apart: `"0:00 - Intro"`, `"[1:02:03] Outro"` and `"Credits
/// 9:41"` all name theirs.
pub fn parse_bookmarks_txt(text: &str) -> Vec<Bookmark> {
    timestamps(text)
        .into_iter()
        .map(|found| found.bookmark)
        .collect()
}

/// Those of the bookmarks in timestamps that are not there already, nor past
/// the end, first to last; the first of any at one place (upstream
/// `new_in_txt`).
pub fn new_in_txt(bookmarks: &[Bookmark], text: &str, length_ms: i64) -> Vec<Bookmark> {
    let mut kept = bookmarks.to_vec();
    let mut new = Vec::new();

    for found in timestamps(text) {
        let bookmark = found.bookmark;
        let time_ms = bookmark.time_ms;

        if time_ms >= length_ms {
            continue;
        }

        let is_there = if found.is_whole_second {
            is_timestamp_bookmarked(&kept, time_ms)
        } else {
            is_bookmarked(&kept, time_ms)
        };

        if is_there {
            continue;
        }

        kept = with_bookmark(&kept, bookmark.clone());
        new = with_bookmark(&new, bookmark);
    }

    new
}

/// What a bookmark goes by without a name of its own: its number among its
/// file's, from 1 (upstream `default_bookmark_name`).
///
/// Upstream translates the format string (`translate("Actions", "Bookmark
/// {NUMBER}")`); the pure rule answers English, and the UI passes the label
/// through the app's own translation (`Bookmark {NUMBER}` is the message).
pub fn default_bookmark_name(index: usize) -> String {
    format!("Bookmark {}", index + 1)
}

/// Whether there is a bookmark here already, near enough (upstream
/// `is_bookmarked`).
pub fn is_bookmarked(bookmarks: &[Bookmark], time_ms: i64) -> bool {
    bookmarks
        .iter()
        .any(|bookmark| (bookmark.time_ms - time_ms).abs() < BOOKMARK_SAME_MS)
}

/// Whether there is a bookmark at a timestamp already (upstream
/// `is_timestamp_bookmarked`).
///
/// A timestamp is in whole seconds, what came after them dropped, so it stands
/// for all of its second: a bookmark anywhere in it is the one it was written
/// for, copied out and pasted back.
pub fn is_timestamp_bookmarked(bookmarks: &[Bookmark], time_ms: i64) -> bool {
    is_bookmarked(bookmarks, time_ms)
        || bookmarks
            .iter()
            .any(|bookmark| time_ms <= bookmark.time_ms && bookmark.time_ms < time_ms + 1000)
}

/// Which bookmark the video is at, the nearest, `None` where it is at none
/// (upstream `bookmark_at`).
pub fn bookmark_at(bookmarks: &[Bookmark], time_ms: i64) -> Option<usize> {
    bookmarks
        .iter()
        .enumerate()
        .filter(|(_, bookmark)| (bookmark.time_ms - time_ms).abs() <= BOOKMARK_AT_MS)
        .map(|(index, bookmark)| ((bookmark.time_ms - time_ms).abs(), index))
        .min()
        .map(|(_, index)| index)
}

/// Whether a bookmark lies inside the stretch being played (upstream
/// `is_in_stretch`).
///
/// One right on its end is outside: a jump there only comes back round.
pub fn is_in_stretch(time_ms: i64, start_ms: i64, end_ms: i64) -> bool {
    start_ms <= time_ms && time_ms < end_ms
}

/// The bookmark the video is at, or has only just gone past, the nearest
/// (upstream `_passing`).
fn passing(bookmarks: &[Bookmark], reachable: &[usize], time_ms: i64) -> Option<usize> {
    reachable
        .iter()
        .copied()
        .filter(|index| {
            let at = bookmarks[*index].time_ms;
            time_ms - BOOKMARK_BACK_MS < at && at <= time_ms + BOOKMARK_AHEAD_MS
        })
        .map(|index| ((bookmarks[index].time_ms - time_ms).abs(), index))
        .min()
        .map(|(_, index)| index)
}

/// Which of these bookmarks the video is on: at, or has only just gone past,
/// the nearest, as Next and Previous see it (upstream `bookmark_on`).
pub fn bookmark_on(bookmarks: &[Bookmark], time_ms: i64) -> Option<usize> {
    let all: Vec<usize> = (0..bookmarks.len()).collect();
    passing(bookmarks, &all, time_ms)
}

/// Which of a marker's bookmarks a click on it goes to: the one after the one
/// the video is on, round to the first after the last; the first where it is on
/// none of them (upstream `next_bookmark_round`).
pub fn next_bookmark_round(bookmarks: &[Bookmark], time_ms: i64) -> Option<usize> {
    if bookmarks.is_empty() {
        return None;
    }

    match bookmark_on(bookmarks, time_ms) {
        None => Some(0),
        Some(on) => Some((on + 1) % bookmarks.len()),
    }
}

/// The bookmarks inside the stretch being played (upstream `_reachable`).
fn reachable(bookmarks: &[Bookmark], start_ms: i64, end_ms: i64) -> Vec<usize> {
    (0..bookmarks.len())
        .filter(|index| is_in_stretch(bookmarks[*index].time_ms, start_ms, end_ms))
        .collect()
}

/// Which bookmark is next ahead, `None` where there are no more (upstream
/// `next_bookmark_index`).
pub fn next_bookmark_index(
    bookmarks: &[Bookmark],
    time_ms: i64,
    start_ms: i64,
    end_ms: i64,
) -> Option<usize> {
    let stretch = reachable(bookmarks, start_ms, end_ms);
    let here = passing(bookmarks, &stretch, time_ms);

    let ahead: Vec<usize> = match here {
        None => stretch
            .iter()
            .copied()
            .filter(|index| bookmarks[*index].time_ms > time_ms)
            .collect(),
        Some(here) => stretch.iter().copied().filter(|index| *index > here).collect(),
    };

    ahead.first().copied()
}

/// Which bookmark is behind, `None` where there are none before (upstream
/// `previous_bookmark_index`).
pub fn previous_bookmark_index(
    bookmarks: &[Bookmark],
    time_ms: i64,
    start_ms: i64,
    end_ms: i64,
) -> Option<usize> {
    let stretch = reachable(bookmarks, start_ms, end_ms);
    let here = passing(bookmarks, &stretch, time_ms);

    let behind: Vec<usize> = match here {
        None => stretch
            .iter()
            .copied()
            .filter(|index| bookmarks[*index].time_ms < time_ms)
            .collect(),
        Some(here) => stretch.iter().copied().filter(|index| *index < here).collect(),
    };

    behind.last().copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bookmarks::types::{bookmark, named_bookmark};

    #[test]
    fn a_path_is_normalized_as_python_normalizes_it() {
        // Verified against `posixpath.normpath` on this machine.
        for (input, expected) in [
            ("", "."),
            (".", "."),
            ("..", ".."),
            ("/", "/"),
            ("//", "//"),
            ("///", "/"),
            ("//a", "//a"),
            ("/a/b/", "/a/b"),
            ("a//b", "a/b"),
            ("a/./b", "a/b"),
            ("a/../b", "b"),
            ("../a", "../a"),
            ("/a/../../b", "/b"),
            ("a/..", "."),
            ("./a", "a"),
            ("a/.", "a"),
            ("/a/b/.", "/a/b"),
            ("//a//b//", "//a/b"),
            ("/./a", "/a"),
            ("./", "."),
            ("a/b/../", "a"),
            (".../a", ".../a"),
        ] {
            assert_eq!(posix_normpath(input), expected, "{input}");
        }
    }

    #[test]
    fn one_bookmark_to_a_place_keeps_the_first() {
        let list = vec![
            named_bookmark(0, "start"),
            named_bookmark(1_000, "first"),
            named_bookmark(1_000, "second"),
        ];
        let ordered = in_order(list);
        assert_eq!(ordered.len(), 2);
        assert_eq!(ordered[1].name.as_deref(), Some("first"));
    }

    #[test]
    fn merging_fills_a_missing_name_or_colour_from_a_later_list() {
        let mut bare = bookmark(10_000);
        bare.color = Some("#112233".to_owned());
        let named = named_bookmark(10_400, "Goal");

        let out = merged(&[vec![bare], vec![named]]);
        assert_eq!(out.len(), 1, "one place, not two");
        assert_eq!(out[0].name.as_deref(), Some("Goal"));
        assert_eq!(out[0].color.as_deref(), Some("#112233"));
    }

    #[test]
    fn a_timestamp_takes_its_name_from_either_side() {
        let parsed = parse_bookmarks_txt("0:00 - Intro\n[1:02:03] Outro\nCredits 9:41\nbad");
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].time_ms, 0);
        assert_eq!(parsed[0].name.as_deref(), Some("Intro"));
        assert_eq!(parsed[1].name.as_deref(), Some("Outro"));
        assert_eq!(parsed[2].name.as_deref(), Some("Credits"));
    }

    #[test]
    fn next_and_previous_step_one_bookmark_each_inside_the_loop() {
        let list = vec![
            bookmark(0),
            bookmark(15_000),
            bookmark(30_000),
            bookmark(60_000),
        ];
        assert_eq!(next_bookmark_index(&list, 0, 10_000, 50_000), Some(1));
        assert_eq!(previous_bookmark_index(&list, 30_000, 10_000, 50_000), Some(1));
        // Nothing left ahead inside the stretch.
        assert_eq!(next_bookmark_index(&list, 30_000, 10_000, 50_000), None);
        // A bookmark right on the end is outside it.
        assert_eq!(next_bookmark_index(&list, 30_000, 0, 30_000), None);
    }
}
