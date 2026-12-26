//! The chapter rules and mpv's `chapter-list` reader (P2.5, issue #20).
//!
//! A verbatim port of the pure half of `gridplayer/utils/chapters.py` at
//! upstream commit `0d395209d6a59a98c64019ab0fbe92d147602f83` (GPL-3.0-or-later,
//! vzhd1701/gridplayer), plus upstream's `chapter-list` conversion
//! (`gridplayer/mpv_player/player.py:2676-2680`, `_chapters`).
//!
//! What makes the rules what they are:
//!
//! - **A file's chapters are wrong in every way there is** —
//!   [`clean_chapters`] is the filter for out-of-order, repeated, past-the-end
//!   and whole-video "chapters", and the tolerance that puts one starting a
//!   moment in at the beginning.
//! - **The video is in the chapter it *has just reached*.**
//!   [`chapter_index_at`] looks [`CHAPTER_TOLERANCE_MS`] ahead, so a jump that
//!   lands a frame short of a chapter start is in it, not the one before.
//! - **A jump back restarts the chapter it is in**, unless it has played past
//!   [`CHAPTER_RESTART_MS`] of it ([`previous_stop`]).
//!
//! Neither the mpv reader nor the rules translate anything: names are the
//! file's, and a chapter without one is named by the UI.

use thiserror::Error;

use super::types::{Chapter, SeekMark};

/// How near a chapter start counts as in that chapter
/// (`CHAPTER_TOLERANCE_MS`).
pub const CHAPTER_TOLERANCE_MS: i64 = 250;

/// How far into a chapter going back restarts it rather than the one before
/// (`CHAPTER_RESTART_MS`).
pub const CHAPTER_RESTART_MS: i64 = 3_000;

/// How far a site's idea of a file's length may be off (`SITE_LENGTH_SLACK_MS`).
pub const SITE_LENGTH_SLACK_MS: i64 = 5_000;

/// How far, as a share of the length, it may be off (`SITE_LENGTH_SLACK_RATIO`).
pub const SITE_LENGTH_SLACK_RATIO: f64 = 0.02;

/// A chapter rule that cannot answer: the index names no chapter.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ChapterError {
    /// `chapter_span` with an index outside the list (upstream raises
    /// `IndexError`).
    #[error("chapter {index} of {length} is out of range")]
    IndexOutOfRange {
        /// The index asked for.
        index: usize,
        /// How many chapters there are.
        length: usize,
    },
}

/// What reading mpv's `chapter-list` went wrong with.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ChapterListError {
    /// The property is not JSON at all (it never is in production: the JSON is
    /// built by the engine's own reader).
    #[error("chapter-list is not JSON: {0}")]
    NotJson(String),
    /// The property is JSON but not the array mpv documents.
    #[error("chapter-list is not an array")]
    NotAnArray,
}

/// The position of the first value greater than `key` (`bisect.bisect_right`).
fn bisect_right(values: &[i64], key: i64) -> usize {
    values.partition_point(|value| *value <= key)
}

/// Python's `round`: half to even, which is what `round(chapter["time"] *
/// 1000)` does for a `time` that lands exactly between two milliseconds.
fn round_half_to_even(value: f64) -> i64 {
    let floor = value.floor();
    let fraction = value - floor;

    let rounded = if fraction > 0.5 {
        floor + 1.0
    } else if fraction < 0.5 {
        floor
    } else if (floor % 2.0).abs() == 1.0 {
        floor + 1.0
    } else {
        floor
    };

    rounded as i64
}

/// The chapters worth offering, in order and each only once (upstream
/// `clean_chapters`).
///
/// Files get this wrong in every way there is: out of order, twice over, past
/// the end, or one chapter covering the whole video, which is no chapter at
/// all. One that starts a moment in starts at the beginning.
pub fn clean_chapters(chapters: &[Chapter], length: i64) -> Vec<Chapter> {
    let mut sorted: Vec<&Chapter> = chapters.iter().collect();
    sorted.sort_by_key(|chapter| chapter.start_ms);

    let mut cleaned: Vec<Chapter> = Vec::new();

    for chapter in sorted {
        let mut start_ms = chapter.start_ms;

        if start_ms < 0 || (length > 0 && start_ms >= length) {
            continue;
        }

        if start_ms < CHAPTER_TOLERANCE_MS {
            start_ms = 0;
        }

        if cleaned.last().is_some_and(|kept| kept.start_ms == start_ms) {
            continue;
        }

        cleaned.push(Chapter {
            start_ms,
            name: clean_name(chapter.name.as_deref()),
        });
    }

    if !cleaned.iter().any(|chapter| chapter.start_ms > 0) {
        return Vec::new();
    }

    cleaned
}

/// A chapter's name, without the space MKV puts in front of it (upstream
/// `_clean_name`).
pub fn clean_name(name: Option<&str>) -> Option<String> {
    let name = name?.trim();

    if name.is_empty() {
        None
    } else {
        Some(name.to_owned())
    }
}

/// Whether what plays is as long as the site says, near enough (upstream
/// `is_site_length_playing`).
///
/// Either one unknown leaves nothing to go against, which counts as yes.
pub fn is_site_length_playing(length: i64, site_length_ms: i64) -> bool {
    if length <= 0 || site_length_ms <= 0 {
        return true;
    }

    let slack_ms = (site_length_ms as f64 * SITE_LENGTH_SLACK_RATIO).max(SITE_LENGTH_SLACK_MS as f64);

    ((length - site_length_ms) as f64).abs() <= slack_ms
}

/// Which chapter the video is in, `None` before the first one starts
/// (upstream `chapter_index_at`).
pub fn chapter_index_at(chapters: &[Chapter], time_ms: i64) -> Option<usize> {
    let starts: Vec<i64> = chapters.iter().map(|chapter| chapter.start_ms).collect();

    let index = bisect_right(&starts, time_ms + CHAPTER_TOLERANCE_MS);

    index.checked_sub(1)
}

/// Where a chapter starts and where the next one takes over (upstream
/// `chapter_span`).
///
/// An index outside the list is an error rather than a panic: upstream raises
/// `IndexError`, and its own oracle covers both.
pub fn chapter_span(
    chapters: &[Chapter],
    index: usize,
    length: i64,
) -> Result<(i64, i64), ChapterError> {
    let Some(chapter) = chapters.get(index) else {
        return Err(ChapterError::IndexOutOfRange {
            index,
            length: chapters.len(),
        });
    };

    if let Some(next) = chapters.get(index + 1) {
        return Ok((chapter.start_ms, next.start_ms));
    }

    Ok((chapter.start_ms, length))
}

/// The stretch between chapter starts that the video is in (upstream
/// `span_at`).
///
/// Before the first chapter that is the stretch leading up to it, which is no
/// chapter of the file's but is still somewhere to be.
pub fn span_at(chapters: &[Chapter], time_ms: i64, length: i64) -> (i64, i64) {
    match chapter_index_at(chapters, time_ms) {
        None => (
            0,
            chapters.first().map_or(length, |chapter| chapter.start_ms),
        ),
        Some(index) => chapter_span(chapters, index, length).unwrap_or((0, length)),
    }
}

/// Whether any of this stretch is inside the one being played (upstream
/// `is_span_reachable`).
pub fn is_span_reachable(span: (i64, i64), start_ms: i64, end_ms: i64) -> bool {
    span.0 < end_ms && span.1 > start_ms
}

/// Where a jump can land, between `start_ms` and `end_ms` (upstream
/// `chapter_stops`).
pub fn chapter_stops(chapters: &[Chapter], start_ms: i64, end_ms: i64) -> Vec<i64> {
    let mut stops: Vec<i64> = chapters
        .iter()
        .map(|chapter| chapter.start_ms)
        .filter(|start| start_ms < *start && *start < end_ms)
        .collect();

    stops.push(start_ms);
    stops.sort_unstable();
    stops.dedup();
    stops
}

/// Where the next chapter starts, `None` where the last one is playing
/// (upstream `next_stop`).
pub fn next_stop(chapters: &[Chapter], time_ms: i64, start_ms: i64, end_ms: i64) -> Option<i64> {
    chapter_stops(chapters, start_ms, end_ms)
        .into_iter()
        .find(|stop| *stop > time_ms + CHAPTER_TOLERANCE_MS)
}

/// Where going back a chapter lands: this one's start, or the one before
/// (upstream `previous_stop`).
pub fn previous_stop(chapters: &[Chapter], time_ms: i64, start_ms: i64, end_ms: i64) -> i64 {
    let stops = chapter_stops(chapters, start_ms, end_ms);

    let index = bisect_right(&stops, time_ms + CHAPTER_TOLERANCE_MS)
        .saturating_sub(1)
        .max(0);

    if time_ms - stops.get(index).copied().unwrap_or(start_ms) > CHAPTER_RESTART_MS {
        return stops.get(index).copied().unwrap_or(start_ms);
    }

    stops
        .get(index.saturating_sub(1))
        .copied()
        .unwrap_or(start_ms)
}

/// What a chapter is called in a menu: its name, or its number (`Chapter 1`)
/// where it has none (upstream `ChapterControl.name`,
/// `widgets/video_block_chapters.py:110-116`).
///
/// The number label is English here; the UI translates `Chapter {NUMBER}`.
pub fn chapter_name(index: usize, chapter: &Chapter) -> String {
    match &chapter.name {
        Some(name) if !name.is_empty() => name.clone(),
        _ => format!("Chapter {}", index + 1),
    }
}

/// The chapters as the bar marks them, in order (upstream `update_seek_marks`,
/// `widgets/video_block.py:2811-2822`).
pub fn chapter_marks(chapters: &[Chapter]) -> Vec<SeekMark> {
    chapters
        .iter()
        .enumerate()
        .map(|(index, chapter)| SeekMark::chapter(chapter.start_ms, chapter_name(index, chapter)))
        .collect()
}

/// One chapter as mpv's `chapter-list` reports it: `{title, time}` in seconds.
fn chapter_from_value(value: &serde_json::Value) -> Option<Chapter> {
    let object = value.as_object()?;

    let seconds = object.get("time")?.as_f64()?;
    if !seconds.is_finite() {
        return None;
    }

    let name = object
        .get("title")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);

    Some(Chapter {
        start_ms: round_half_to_even(seconds * 1000.0),
        name,
    })
}

/// mpv's `chapter-list`, as the engine reads it into JSON, turned into
/// chapters (upstream `_chapters`, `gridplayer/mpv_player/player.py:2676`).
///
/// An entry with no usable `time` is left out rather than failing the file: a
/// chapter list is metadata, and one bad entry costs its own chapter, not the
/// video's. An empty array and a missing property (`null`) both answer no
/// chapters.
pub fn parse_chapter_list_json(json: &str) -> Result<Vec<Chapter>, ChapterListError> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|error| ChapterListError::NotJson(error.to_string()))?;

    if value.is_null() {
        return Ok(Vec::new());
    }

    let Some(items) = value.as_array() else {
        return Err(ChapterListError::NotAnArray);
    };

    Ok(items.iter().filter_map(chapter_from_value).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapters(starts: &[i64]) -> Vec<Chapter> {
        starts.iter().copied().map(Chapter::at).collect()
    }

    #[test]
    fn a_whole_video_chapter_is_no_chapter() {
        assert!(clean_chapters(&chapters(&[0]), 60_000).is_empty());
        assert!(clean_chapters(&chapters(&[0, 0, 100]), 60_000).is_empty());
    }

    #[test]
    fn chapters_are_sorted_deduped_and_cut_at_the_end() {
        let listed = chapters(&[60_000, 100, 0, 60_000, 70_000]);
        let cleaned = clean_chapters(&listed, 120_000);

        // 100ms starts at the beginning, and the repeat at 60s is the same
        // chapter twice.
        assert_eq!(
            cleaned,
            vec![Chapter::at(0), Chapter::at(60_000), Chapter::at(70_000)]
        );
    }

    #[test]
    fn a_chapter_name_loses_only_the_space_in_front_of_it() {
        let mut listed = vec![Chapter::named(10_000, "  Intro  ")];
        listed.push(Chapter::named(20_000, "   "));

        let cleaned = clean_chapters(&listed, 60_000);
        assert_eq!(cleaned[0].name.as_deref(), Some("Intro"));
        assert_eq!(cleaned[1].name, None, "a name of spaces is no name");
    }

    #[test]
    fn the_video_is_in_the_chapter_it_has_just_reached() {
        let listed = chapters(&[0, 10_000, 20_000]);
        assert_eq!(chapter_index_at(&listed, 0), Some(0));
        // Up to the tolerance short of a start is still the chapter before.
        assert_eq!(chapter_index_at(&listed, 9_700), Some(0));
        // A chapter start a moment away (within the tolerance) counts as
        // reached.
        assert_eq!(chapter_index_at(&listed, 9_800), Some(1));
        assert_eq!(chapter_index_at(&chapters(&[10_000]), 0), None);
    }

    #[test]
    fn going_back_restarts_the_chapter_unless_it_has_played_on() {
        let listed = chapters(&[0, 10_000, 20_000]);
        assert_eq!(previous_stop(&listed, 20_000, 0, 60_000), 10_000);
        assert_eq!(previous_stop(&listed, 26_000, 0, 60_000), 20_000);
        assert_eq!(previous_stop(&listed, 0, 0, 60_000), 0);
    }

    #[test]
    fn the_next_stop_stays_inside_the_loop() {
        let listed = chapters(&[0, 10_000, 20_000, 30_000]);
        assert_eq!(next_stop(&listed, 0, 0, 25_000), Some(10_000));
        assert_eq!(next_stop(&listed, 20_000, 0, 25_000), None);
        assert_eq!(next_stop(&listed, 25_000, 20_000, 40_000), Some(30_000));
    }

    #[test]
    fn a_chapter_span_needs_a_chapter() {
        assert_eq!(chapter_span(&[], 0, 60_000), Err(ChapterError::IndexOutOfRange { index: 0, length: 0 }));
        assert_eq!(span_at(&[], 0, 60_000), (0, 60_000));
        assert_eq!(span_at(&chapters(&[10_000]), 0, 60_000), (0, 10_000));
    }

    #[test]
    fn mpv_chapters_round_time_to_the_millisecond() {
        let json = r#"[
            {"title": "Intro", "time": 0.0},
            {"title": null, "time": 10.5},
            {"time": 20.0005},
            {"title": "Bad", "time": null},
            {"title": "Bad", "time": "20"}
        ]"#;

        let parsed = parse_chapter_list_json(json).expect("an array of chapters");
        assert_eq!(
            parsed,
            vec![
                Chapter::named(0, "Intro"),
                Chapter::at(10_500),
                // 20.0005 s is 20000.5 ms: half to even is 20000, as Python's
                // `round` gives.
                Chapter::at(20_000),
            ]
        );
    }

    #[test]
    fn a_chapter_list_that_is_not_a_list_is_an_error_not_a_panic() {
        assert_eq!(
            parse_chapter_list_json("{}"),
            Err(ChapterListError::NotAnArray)
        );
        assert!(matches!(
            parse_chapter_list_json("not json"),
            Err(ChapterListError::NotJson(_))
        ));
        assert_eq!(parse_chapter_list_json("null"), Ok(Vec::new()));
        assert_eq!(parse_chapter_list_json("[]"), Ok(Vec::new()));
    }

    #[test]
    fn an_unnamed_chapter_is_named_by_its_number() {
        let listed = vec![Chapter::at(0), Chapter::named(10_000, "Main")];
        assert_eq!(chapter_name(0, &listed[0]), "Chapter 1");
        assert_eq!(chapter_name(1, &listed[1]), "Main");

        let marks = chapter_marks(&listed);
        assert_eq!(marks.len(), 2);
        assert_eq!(marks[0].label, "Chapter 1");
        assert_eq!(marks[1].time_ms, 10_000);
    }
}
