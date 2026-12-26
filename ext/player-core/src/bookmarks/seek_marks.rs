//! Where the seek bar's marks are (P2.5, issue #20).
//!
//! A verbatim port of `gridplayer/models/seek_mark.py` at upstream commit
//! `0d395209d6a59a98c64019ab0fbe92d147602f83` (GPL-3.0-or-later,
//! vzhd1701/gridplayer). The bar draws and names its marks without knowing
//! where they came from; these two functions are what it asks about a time.
//!
//! **A `SeekMark` is not an `OverlayMark`.** `OverlayMark`
//! (`params/static.py`) is a status badge drawn over the picture — paused,
//! muted, speed, loop — and `playlist/overlay_marks` is the setting that shows
//! those; the seek bar's ticks are these, and they are drawn whenever the
//! source has them (`widgets/video_overlay_elements.py:1670-1787`). See ADR
//! `0020`.

use super::types::{SeekMark, SeekMarkKind};

/// The position of the first value greater than `key` (`bisect.bisect_right`).
fn bisect_right(values: &[i64], key: i64) -> usize {
    values.partition_point(|value| *value <= key)
}

/// The chapter a time falls in, with where it starts and ends (upstream
/// `chapter_at`).
///
/// `None` before the first chapter starts, which is no chapter's. The end of
/// the last chapter is the file's length.
pub fn chapter_at(marks: &[SeekMark], time_ms: i64, length: i64) -> Option<(&SeekMark, i64, i64)> {
    let chapters: Vec<&SeekMark> = marks
        .iter()
        .filter(|mark| mark.kind == SeekMarkKind::Chapter)
        .collect();

    let starts: Vec<i64> = chapters.iter().map(|mark| mark.time_ms).collect();

    let index = bisect_right(&starts, time_ms).checked_sub(1)?;

    let end_ms = starts.get(index + 1).copied().unwrap_or(length);

    Some((chapters[index], starts[index], end_ms))
}

/// The segments a time falls in, and the highlights within `near_ms` of it
/// (upstream `segments_at`).
///
/// First to start first. A highlight has no length for a time to fall in, so it
/// is found by being near enough.
pub fn segments_at(marks: &[SeekMark], time_ms: i64, near_ms: i64) -> Vec<SeekMark> {
    let mut found: Vec<SeekMark> = marks
        .iter()
        .filter(|mark| match mark.kind {
            SeekMarkKind::Segment => mark
                .end_ms
                .is_some_and(|end_ms| mark.time_ms <= time_ms && time_ms < end_ms),
            SeekMarkKind::Highlight => (mark.time_ms - time_ms).abs() <= near_ms,
            SeekMarkKind::Chapter | SeekMarkKind::Bookmark => false,
        })
        .cloned()
        .collect();

    found.sort_by_key(|mark| mark.time_ms);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks() -> Vec<SeekMark> {
        vec![
            SeekMark::chapter(0, "c0"),
            SeekMark::chapter(10_000, "c1"),
            SeekMark::segment(0, 12_000, "s0", Some("#ff0000".to_owned())),
            SeekMark::highlight(11_000, "h1"),
            SeekMark::bookmark(12_000, "bm", None),
        ]
    }

    #[test]
    fn a_time_is_in_the_chapter_that_started_before_it() {
        let all = marks();
        let (mark, start, end) = chapter_at(&all, 11_000, 30_000).expect("a chapter");
        assert_eq!(mark.label, "c1");
        assert_eq!((start, end), (10_000, 30_000));

        assert!(chapter_at(&all, -1, 30_000).is_none());
    }

    #[test]
    fn only_segments_and_near_highlights_are_found_at_a_time() {
        let all = marks();
        let found = segments_at(&all, 11_000, 500);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].kind, SeekMarkKind::Segment);
        assert_eq!(found[1].kind, SeekMarkKind::Highlight);

        // Past the segment's end and further than `near_ms` from the
        // highlight: nothing at this time.
        assert!(segments_at(&all, 12_500, 100).is_empty());
    }
}
