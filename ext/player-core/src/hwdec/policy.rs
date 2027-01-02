//! The `decode_mode` setting and the decoder it asks each render path for.
//!
//! Upstream keeps two ideas apart (`player.py`'s `_hwdec` and the
//! "Hardware & software decoding" / "Decode on the CPU" choices in
//! `settings.py`): the **decoder** is `auto`, `videotoolbox-copy`, … while the
//! **user's wish** is only ever "use hardware when it helps" or "decode on the
//! CPU". This app ships the same two choices as `player/decode_mode`:
//!
//! - [`DecodeMode::Auto`] — VideoToolbox decode when this render path can take
//!   it. On the shipped software renderer that is `videotoolbox-copy`
//!   (`request_for_software_render(true)`, ADR `0006` Decision 2): the frames
//!   are decoded on the GPU's media engine and copied back for the software
//!   renderer, which is measured at −23 %…−55 % CPU (ADR `0006`).
//! - [`DecodeMode::Software`] — `hwdec=no`, always.
//!
//! **Never `videotoolbox` on the software path:** ADR `0006` measured that mpv
//! answers `hwdec-current=no` to it on a `MPV_RENDER_API_TYPE_SW` context and
//! pays for the failed attempt (4K playback rate 0.870 vs 0.986). The only
//! value this module ever returns for the shipped renderer is
//! `videotoolbox-copy` or `no`.
//!
//! The setting is **global** (not per `.gpls`), which is where upstream keeps
//! its decoder choice too, and the key is validated by the settings schema
//! (`player/decode_mode` → `auto` | `software`).

use serde::{Deserialize, Serialize};

use crate::platform::videotoolbox;

/// The global setting key (`settings.json`), upstream's own `player/` prefix.
pub const DECODE_MODE_KEY: &str = "player/decode_mode";

/// The option name the coupling itself sends for the decoder (`set hwdec …`).
const HWDEC_OPTION: &str = "hwdec";

/// mpv's extra hardware-decoder frame pool. Upstream sets `hwdec_extra_frames`
/// to **0** for its (`native wid`) path (`player.py:856-941`) because every
/// extra surface costs VRAM: `docs/findings/MPV.md:112` measured ~130 MB per
/// 1080p 10-bit stream. On copy-back the frames come back to the CPU anyway,
/// so there is nothing to pool on the GPU at all.
pub const HWDEC_EXTRA_FRAMES: &str = "0";

/// How many decode threads libmpv's software decoder gets: upstream's four
/// (not one per core), measured at 110 MB less RAM per 1080p video with no
/// frame loss (`docs/findings/MPV.md`; already in
/// [`crate::render::source::playback_options`]).
pub const VD_LAVC_THREADS: &str = "4";

/// The most 4K copy-back cells this app admits at once.
///
/// ADR `0006` measured four 4K copy-back streams at ~1.28 GB RSS total on a
/// 16 GB machine and singled the 4K copy-back rate (0.945) out as the only
/// case close to its limit, so a 3×3 4K grid cannot have copy-back on for
/// every cell. This is the policy's budget: 4K cells beyond it are decoded in
/// software instead (the same trade upstream's `video_memory_room` makes).
pub const MAX_CONCURRENT_4K_COPY_BACK: usize = 2;

/// A decoded picture height from which a stream is treated as a 4K one: 2160
/// and every letterboxed variant of it (2040, 1600 for scope) is at or above
/// it, 1440 is not (upstream's memory budget goes by the same kind of number).
pub const UHD_HEIGHT_THRESHOLD: u32 = 2000;

/// What the user asked for: hardware decoding when it helps, or the CPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DecodeMode {
    /// Hardware decode (VideoToolbox) with automatic fallback.
    Auto,
    /// Decode on the CPU.
    Software,
}

impl DecodeMode {
    /// Every mode, in the order the panel shows them.
    pub const ALL: &'static [Self] = &[Self::Auto, Self::Software];

    /// The stored string.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Software => "software",
        }
    }

    /// The mode a stored string names, if it is one of ours.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "auto" => Some(Self::Auto),
            "software" => Some(Self::Software),
            _ => None,
        }
    }

    /// The mode one stored JSON value names: a missing or invalid value is
    /// `auto` (the schema default), never an error — a hand-edited
    /// `settings.json` must not stop the app from playing.
    pub fn from_setting(value: Option<&serde_json::Value>) -> Self {
        value
            .and_then(serde_json::Value::as_str)
            .and_then(Self::parse)
            .unwrap_or(Self::Auto)
    }

    /// Whether hardware decode is wanted at all.
    pub const fn wants_hardware(self) -> bool {
        matches!(self, Self::Auto)
    }

    /// The `hwdec` value this mode requests on the shipped software renderer
    /// (ADR `0006` Path A2): `videotoolbox-copy` for `auto`, `no` for
    /// `software`. Never `videotoolbox` — see the module docs.
    pub fn software_render_hwdec(self) -> &'static str {
        videotoolbox::request_for_software_render(self.wants_hardware())
    }
}

/// The options one playback handle gets for `mode`, in the order they are set
/// before `mpv_initialize`: the decoder, and the extra-frame pool upstream
/// pins to zero.
pub fn decode_options(mode: DecodeMode) -> Vec<(&'static str, &'static str)> {
    vec![
        (HWDEC_OPTION, mode.software_render_hwdec()),
        ("hwdec-extra-frames", HWDEC_EXTRA_FRAMES),
    ]
}

/// [`decode_options`] without the decoder itself: the options a live session
/// must carry *besides* the coupling's own `set hwdec` commands (today the
/// extra-frame pool cap). The coupling owns `hwdec`; nothing else may set it.
pub fn handle_options(mode: DecodeMode) -> Vec<(&'static str, &'static str)> {
    decode_options(mode)
        .into_iter()
        .filter(|(name, _)| *name != HWDEC_OPTION)
        .collect()
}

/// The per-file options a **newly created** session must be opened with, in
/// the exact shape `PlayerEngine.create_session`'s `options_json` takes (an
/// object of option-string pairs applied before every `loadfile`):
/// `hwdec-extra-frames=0` is in place from the very first load, so a
/// copy-back cell never opens with mpv's default pool.
pub fn session_open_options(mode: DecodeMode) -> Vec<(String, String)> {
    decode_options(mode)
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

/// Merge the policy's [`session_open_options`] into a caller's option list
/// **deduped by key, with the policy authoritative**: a caller's own
/// `hwdec-extra-frames=6` becomes `0`, a caller's duplicate key is kept once,
/// and every unrelated option (colour management, a device, `audio-file`, …)
/// survives untouched. The policy's pairs come last so a per-file `set` loop
/// (`RealMpvBackend::load`) ends on them.
pub fn merge_open_options(
    existing: Vec<(String, String)>,
    mode: DecodeMode,
) -> Vec<(String, String)> {
    let policy = session_open_options(mode);
    let mut merged: Vec<(String, String)> = Vec::with_capacity(existing.len() + policy.len());
    for (name, value) in existing {
        let replaced = policy.iter().any(|(policy_name, _)| *policy_name == name)
            || merged.iter().any(|(kept, _)| *kept == name);
        if !replaced {
            merged.push((name, value));
        }
    }
    merged.extend(policy);
    merged
}

/// Whether a cell of this decoded height may copy frames back while
/// `active_4k` other 4K copy-back cells are playing ([`MAX_CONCURRENT_4K_COPY_BACK`]).
pub fn admits_copy_back(height: u32, active_4k: usize) -> bool {
    !is_uhd(height) || active_4k < MAX_CONCURRENT_4K_COPY_BACK
}

/// Whether a decoded height counts as 4K for the copy-back budget.
pub fn is_uhd(height: u32) -> bool {
    height >= UHD_HEIGHT_THRESHOLD
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_modes_are_upstreams_two_choices() {
        assert_eq!(DecodeMode::Auto.as_str(), "auto");
        assert_eq!(DecodeMode::Software.as_str(), "software");
        assert_eq!(DecodeMode::ALL.len(), 2);
        assert_eq!(DecodeMode::parse("auto"), Some(DecodeMode::Auto));
        assert_eq!(DecodeMode::parse("software"), Some(DecodeMode::Software));
        assert_eq!(DecodeMode::parse("hardware only"), None);
        assert_eq!(DecodeMode::parse(""), None);
    }

    #[test]
    fn an_invalid_or_missing_setting_is_auto() {
        use serde_json::json;
        assert_eq!(DecodeMode::from_setting(None), DecodeMode::Auto);
        assert_eq!(DecodeMode::from_setting(Some(&json!(null))), DecodeMode::Auto);
        assert_eq!(DecodeMode::from_setting(Some(&json!(7))), DecodeMode::Auto);
        assert_eq!(
            DecodeMode::from_setting(Some(&json!("hardware"))),
            DecodeMode::Auto
        );
        assert_eq!(
            DecodeMode::from_setting(Some(&json!("software"))),
            DecodeMode::Software
        );
        assert_eq!(
            DecodeMode::from_setting(Some(&json!("auto"))),
            DecodeMode::Auto
        );
    }

    #[test]
    fn the_software_renderer_is_only_ever_asked_for_copy_back_or_no() {
        let expected_auto = videotoolbox::request_for_software_render(true);
        for mode in DecodeMode::ALL {
            let requested = mode.software_render_hwdec();
            assert!(
                requested == expected_auto || requested == videotoolbox::SOFTWARE,
                "{} asked for {requested}",
                mode.as_str()
            );
            assert_ne!(
                requested,
                videotoolbox::VIDEOTOOLBOX,
                "videotoolbox does nothing on the software path (ADR 0006)"
            );
        }
        assert_eq!(DecodeMode::Auto.software_render_hwdec(), expected_auto);
        #[cfg(target_os = "macos")]
        assert_eq!(expected_auto, videotoolbox::VIDEOTOOLBOX_COPY);
        #[cfg(not(target_os = "macos"))]
        assert_eq!(expected_auto, videotoolbox::AUTO_COPY);
        assert_eq!(DecodeMode::Software.software_render_hwdec(), "no");
    }

    #[test]
    fn the_handle_options_pin_the_extra_frames_to_zero() {
        let options = decode_options(DecodeMode::Auto);
        assert_eq!(
            options,
            vec![
                ("hwdec", DecodeMode::Auto.software_render_hwdec()),
                ("hwdec-extra-frames", "0")
            ]
        );
        assert_eq!(
            decode_options(DecodeMode::Software),
            vec![("hwdec", "no"), ("hwdec-extra-frames", "0")]
        );
        assert_eq!(VD_LAVC_THREADS, "4");
    }

    #[test]
    fn a_new_sessions_options_carry_the_pool_cap_for_both_modes() {
        for mode in DecodeMode::ALL {
            let options = session_open_options(*mode);
            assert!(options.contains(&(
                "hwdec-extra-frames".to_owned(),
                HWDEC_EXTRA_FRAMES.to_owned()
            )));
            assert!(options.contains(&(
                "hwdec".to_owned(),
                mode.software_render_hwdec().to_owned()
            )));
            assert_eq!(options.len(), 2, "nothing else is a session option");
        }
        assert_eq!(session_open_options(DecodeMode::Auto)[1].1, "0");
        assert_eq!(session_open_options(DecodeMode::Software)[1].1, "0");
    }

    #[test]
    fn merging_keeps_the_policy_authoritative_and_every_other_option() {
        let caller = vec![
            ("hwdec-extra-frames".to_owned(), "6".to_owned()),
            ("audio-file".to_owned(), "/tmp/other.m4a".to_owned()),
            ("hwdec".to_owned(), "auto".to_owned()),
            ("audio-file".to_owned(), "/tmp/duplicate.m4a".to_owned()),
        ];
        let merged = merge_open_options(caller, DecodeMode::Software);
        assert_eq!(
            merged,
            vec![
                ("audio-file".to_owned(), "/tmp/other.m4a".to_owned()),
                ("hwdec".to_owned(), "no".to_owned()),
                ("hwdec-extra-frames".to_owned(), "0".to_owned()),
            ]
        );
        // Deduped by key: the pool cap appears once, with the policy's value.
        assert_eq!(
            merged
                .iter()
                .filter(|(name, _)| name == "hwdec-extra-frames")
                .count(),
            1
        );
        assert_eq!(
            merge_open_options(Vec::new(), DecodeMode::Auto),
            session_open_options(DecodeMode::Auto)
        );
    }

    #[test]
    fn the_handle_options_leave_the_decoder_to_the_coupling() {
        for mode in DecodeMode::ALL {
            let options = handle_options(*mode);
            assert_eq!(options, vec![("hwdec-extra-frames", HWDEC_EXTRA_FRAMES)]);
            assert!(!options.iter().any(|(name, _)| *name == HWDEC_OPTION));
        }
    }

    #[test]
    fn the_four_k_copy_back_budget_is_two_cells() {
        assert!(admits_copy_back(1080, 0));
        assert!(admits_copy_back(1080, 8), "1080p cells are not 4K");
        assert_eq!(MAX_CONCURRENT_4K_COPY_BACK, 2);
        assert!(admits_copy_back(2160, 0));
        assert!(admits_copy_back(2160, 1));
        assert!(!admits_copy_back(2160, 2));
        assert!(is_uhd(2000));
        assert!(!is_uhd(1999));
        assert!(!is_uhd(1440));
    }
}
