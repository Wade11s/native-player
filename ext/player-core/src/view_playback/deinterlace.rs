//! The deinterlace settings, in what mpv has.
//!
//! Verbatim port of upstream `gridplayer/mpv_player/deinterlace.py` at commit
//! `0d39520`: the mode filter table, [`deinterlace_options`],
//! [`unavailable_modes`] and [`makes_field_pictures`]. The table is upstream's
//! `_MODE_FILTERS` string for string (ADR `0014` cites the file), including
//! Bob and Linear's inability to start on an odd height and the note that a
//! field-halving chain leaves mpv thinking the pixels are twice as wide (the
//! picture is drawn from the size it had before the filters).
//!
//! [`makes_field_pictures`] matters to frame stepping: a chain that makes a
//! picture of each field has twice as many pictures as the file has frames, so
//! mpv's own frame step goes half a frame (#16's handoff note in ADR `0014`).

use crate::playlist::enums::{VideoDeinterlace, VideoDeinterlaceMode};

/// Each mode's filter chain, by mode (upstream `_MODE_FILTERS`, verbatim).
pub const MODE_FILTERS: [(VideoDeinterlaceMode, &str); 10] = [
    (
        VideoDeinterlaceMode::Discard,
        "field=top,scale=h=ih*2:flags=neighbor",
    ),
    (
        VideoDeinterlaceMode::Blend,
        "convolution=0 1 0 0 2 0 0 1 0:0 1 0 0 2 0 0 1 0:0 1 0 0 2 0 0 1 0:0 0 0 0 1 0 0 0 0:0.25:0.25:0.25:1",
    ),
    (
        VideoDeinterlaceMode::Mean,
        "scale=h=ih/2:flags=area,scale=h=ih*2:flags=bilinear",
    ),
    (
        VideoDeinterlaceMode::Bob,
        "separatefields,scale=h=ih*2:flags=neighbor",
    ),
    (
        VideoDeinterlaceMode::Linear,
        "separatefields,scale=h=ih*2:flags=bilinear",
    ),
    (
        VideoDeinterlaceMode::X,
        "bwdif=mode=send_frame",
    ),
    (
        VideoDeinterlaceMode::Yadif,
        "yadif=mode=send_frame",
    ),
    (
        VideoDeinterlaceMode::Yadif2x,
        "yadif=mode=send_field",
    ),
    (
        VideoDeinterlaceMode::Phosphor,
        "bwdif=mode=send_field",
    ),
    (
        VideoDeinterlaceMode::Ivtc,
        "fieldmatch=combmatch=full,yadif=deint=interlaced,decimate",
    ),
];

/// The filter chain of `mode`, if it is one of the filters.
pub fn mode_filter(mode: VideoDeinterlaceMode) -> Option<&'static str> {
    MODE_FILTERS
        .iter()
        .find_map(|(at, chain)| (*at == mode).then_some(*chain))
}

/// The filter names a chain needs (upstream `_filter_names`).
pub fn filter_names(chain: &str) -> Vec<&str> {
    chain
        .split(',')
        .map(|part| part.split_once('=').map_or(part, |(name, _)| name))
        .collect()
}

/// What `deinterlace_options` tells mpv, kept as its two strings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeinterlaceOptions {
    /// mpv's `deinterlace` property value (`auto`, `yes` or `no`).
    pub deinterlace: &'static str,
    /// The chain entry for mpv's `vf` list, `""` for none.
    pub vf: String,
}

impl DeinterlaceOptions {
    /// The options as the bridge's JSON.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({ "deinterlace": self.deinterlace, "vf": self.vf })
    }
}

/// All mpv is to be told, so that going back from any of it gets there too
/// (upstream `deinterlace_options`).
pub fn deinterlace_options(
    deinterlace: VideoDeinterlace,
    mode: VideoDeinterlaceMode,
    has_auto: bool,
    is_interlaced: bool,
) -> DeinterlaceOptions {
    // mpv goes by what each frame says itself: only from 0.40, and only for a
    // deinterlacer of its own choosing
    if deinterlace == VideoDeinterlace::Auto
        && mode == VideoDeinterlaceMode::Auto
        && has_auto
    {
        return DeinterlaceOptions {
            deinterlace: "auto",
            vf: String::new(),
        };
    }

    if deinterlace == VideoDeinterlace::Off
        || (deinterlace == VideoDeinterlace::Auto && !is_interlaced)
    {
        return DeinterlaceOptions {
            deinterlace: "no",
            vf: String::new(),
        };
    }

    let Some(filter) = mode_filter(mode) else {
        return DeinterlaceOptions {
            deinterlace: "yes",
            vf: String::new(),
        };
    };

    DeinterlaceOptions {
        deinterlace: "no",
        vf: format!("lavfi=[{filter}]"),
    }
}


/// The modes whose filters this libmpv's FFmpeg hasn't got (upstream
/// `unavailable_modes`): none while the filters are unknown.
pub fn unavailable_modes(
    has_filters: Option<&dyn Fn(&[&str]) -> bool>,
) -> Vec<VideoDeinterlaceMode> {
    let Some(has_filters) = has_filters else {
        return Vec::new();
    };

    MODE_FILTERS
        .iter()
        .filter(|(_, chain)| !has_filters(&filter_names(chain)))
        .map(|(mode, _)| *mode)
        .collect()
}

/// The filter chains that make a picture of each field (upstream
/// `_FIELD_FILTERS`).
const FIELD_FILTERS: [&str; 2] = ["separatefields", "mode=send_field"];

/// Whether the deinterlacing told to mpv makes a picture of each field, twice
/// as many as there are frames (upstream `makes_field_pictures`).
pub fn makes_field_pictures(options: &DeinterlaceOptions, is_own_active: Option<bool>) -> bool {
    if FIELD_FILTERS.iter().any(|field| options.vf.contains(field)) {
        return true;
    }

    if options.deinterlace == "auto" {
        return is_own_active != Some(false);
    }

    options.deinterlace == "yes"
}

/// The option value [`deinterlace_options`] builds, split back into its chain
/// entry for [`crate::geometry::filters::FilterChain`].
pub fn chain_entry(options: &DeinterlaceOptions) -> String {
    options.vf.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_asks_mpv_to_go_by_the_frame() {
        let options = deinterlace_options(
            VideoDeinterlace::Auto,
            VideoDeinterlaceMode::Auto,
            true,
            true,
        );
        assert_eq!(options.deinterlace, "auto");
        assert_eq!(options.vf, "");
        assert!(makes_field_pictures(&options, None));
        assert!(makes_field_pictures(&options, Some(true)));
        assert!(!makes_field_pictures(&options, Some(false)));
    }

    #[test]
    fn an_off_video_is_told_no() {
        let options = deinterlace_options(
            VideoDeinterlace::Off,
            VideoDeinterlaceMode::Yadif,
            true,
            true,
        );
        assert_eq!(options.deinterlace, "no");
        assert_eq!(options.vf, "");
        assert!(!makes_field_pictures(&options, None));
    }
}
