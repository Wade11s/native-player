//! Hardware decode classification and software-render `hwdec` requests
//! (P0.5 research, the decision input for P2.8 / issue #23; extended to
//! cross-platform copy-back defaults for Linux and Windows releases).
//!
//! mpv's `hwdec-current` is the only truthful answer to "is this frame
//! hardware decoded?". On macOS the three primary values are:
//!
//! - `no` — software decode: always available;
//! - `videotoolbox-copy` — VideoToolbox decoded, frames copied back to CPU
//!   memory: works with the software renderer (ADR `0006`);
//! - `videotoolbox` — VideoToolbox decoded with frames kept on the GPU:
//!   only possible with an OpenGL render context.
//!
//! On Linux and Windows, [`AUTO_COPY`] (`auto-copy`) asks mpv to select the
//! platform's copy-back hardware decoder (VAAPI / D3D11VA / NVDEC) and fall
//! back cleanly to software decoding when unavailable.

/// mpv's `hwdec=no`: software decoding, always available.
pub const SOFTWARE: &str = "no";

/// mpv's `hwdec=videotoolbox`: ask for VideoToolbox with GPU-resident frames.
pub const VIDEOTOOLBOX: &str = "videotoolbox";

/// mpv's `hwdec=videotoolbox-copy`: VideoToolbox decode with CPU copy-back.
pub const VIDEOTOOLBOX_COPY: &str = "videotoolbox-copy";

/// mpv's `hwdec=auto-copy`: platform copy-back hardware decode on Linux/Windows.
pub const AUTO_COPY: &str = "auto-copy";

/// Which decoder libmpv actually used for a frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodePath {
    /// `hwdec-current` is `no` (or empty before the first frame): the CPU
    /// decodes.
    Software,
    /// `hwdec-current` is `videotoolbox`: VideoToolbox decodes and the picture
    /// stays on the GPU, so a renderer can sample it without a copy.
    HardwareOnGpu,
    /// `hwdec-current` is a copy-back hardware decoder (`videotoolbox-copy`,
    /// `vaapi-copy`, `d3d11va-copy`, `nvdec-copy`, `dxva2-copy`, …).
    HardwareCopyBack,
    /// Any other value libmpv reports (kept verbatim for the diagnostics screen).
    Other(String),
}

/// What [`classify`] concluded about one playback session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeReport {
    /// The `hwdec` value the app asked for.
    pub requested: String,
    /// The `hwdec-current` value libmpv reported.
    pub current: String,
    /// What that means.
    pub path: DecodePath,
    /// Whether the decoder is a hardware one.
    pub hardware_decode: bool,
    /// Whether decoded frames stay on the GPU (no CPU copy per frame).
    pub frames_on_gpu: bool,
    /// A user-facing notice when the request could not be honored, empty when
    /// the requested decoder is the active one.
    pub notice: String,
}

/// Classifies `current` (`hwdec-current`) against what the app requested.
///
/// `requested` is the `hwdec` option value (`no`, `videotoolbox-copy`,
/// `auto-copy`, …) and only decides whether a fallback notice is due; the
/// active decoder always comes from `current`, never from what was asked
/// (SPEC §8.7: never claim hardware decode that did not engage).
pub fn classify(requested: &str, current: &str) -> DecodeReport {
    let current = current.trim();
    let path = match current {
        "" | SOFTWARE => DecodePath::Software,
        VIDEOTOOLBOX => DecodePath::HardwareOnGpu,
        VIDEOTOOLBOX_COPY => DecodePath::HardwareCopyBack,
        other if other.ends_with("-copy") => DecodePath::HardwareCopyBack,
        other => DecodePath::Other(other.to_owned()),
    };
    let hardware_decode = matches!(
        path,
        DecodePath::HardwareOnGpu | DecodePath::HardwareCopyBack
    );
    let frames_on_gpu = path == DecodePath::HardwareOnGpu;
    let req = requested.trim();
    let notice = if req == current
        || req == SOFTWARE
        || (req == AUTO_COPY && path == DecodePath::HardwareCopyBack)
    {
        // The request and the active decoder agree (or software was asked
        // for): nothing to tell the user.
        String::new()
    } else if req == VIDEOTOOLBOX && !hardware_decode {
        "VideoToolbox is unavailable for this file: playing with software decoding.".to_owned()
    } else if !hardware_decode {
        format!(
            "Hardware decoding ({requested}) is unavailable for this file: playing with software decoding."
        )
    } else {
        format!("{requested} engaged as {current}: frames are copied back for rendering.")
    };
    DecodeReport {
        requested: requested.to_owned(),
        current: current.to_owned(),
        path,
        hardware_decode,
        frames_on_gpu,
        notice,
    }
}

/// The `hwdec` value to request for a software render context: `hwdec=no` pins
/// software decode so a user's `mpv.conf` cannot switch on a path the renderer
/// cannot take; `videotoolbox-copy` on macOS (ADR `0006`) and `auto-copy` on
/// Linux/Windows are the copy-back hardware modes that feed a CPU buffer.
pub fn request_for_software_render(hardware: bool) -> &'static str {
    if !hardware {
        return SOFTWARE;
    }
    #[cfg(target_os = "macos")]
    {
        VIDEOTOOLBOX_COPY
    }
    #[cfg(not(target_os = "macos"))]
    {
        AUTO_COPY
    }
}

/// The `hwdec` value to request for an OpenGL render context (P2.8's
/// zero-copy candidate).
pub fn request_for_opengl_render(hardware: bool) -> &'static str {
    if hardware { VIDEOTOOLBOX } else { SOFTWARE }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn software_is_software() {
        for current in ["no", "", "  "] {
            let report = classify(SOFTWARE, current);
            assert_eq!(report.path, DecodePath::Software);
            assert!(!report.hardware_decode && !report.frames_on_gpu);
            assert!(
                report.notice.is_empty(),
                "no notice when software was asked"
            );
        }
    }

    #[test]
    fn videotoolbox_with_and_without_copy_back() {
        let gpu = classify(VIDEOTOOLBOX, "videotoolbox");
        assert_eq!(gpu.path, DecodePath::HardwareOnGpu);
        assert!(gpu.hardware_decode && gpu.frames_on_gpu);
        assert!(gpu.notice.is_empty(), "the request was honored");

        let copy = classify(VIDEOTOOLBOX, "videotoolbox-copy");
        assert_eq!(copy.path, DecodePath::HardwareCopyBack);
        assert!(copy.hardware_decode, "VideoToolbox did decode");
        assert!(!copy.frames_on_gpu, "frames came back to the CPU");
        assert!(
            copy.notice.contains("copied back"),
            "the copy is reported: {}",
            copy.notice
        );
    }

    #[test]
    fn auto_copy_matches_cross_platform_copy_back_backends() {
        for current in ["vaapi-copy", "d3d11va-copy", "nvdec-copy"] {
            let report = classify(AUTO_COPY, current);
            assert_eq!(report.path, DecodePath::HardwareCopyBack);
            assert!(report.hardware_decode && !report.frames_on_gpu);
            assert!(report.notice.is_empty(), "{current}: {}", report.notice);
        }
    }

    #[test]
    fn a_hardware_request_that_falls_back_says_so() {
        let report = classify(VIDEOTOOLBOX, "no");
        assert_eq!(report.path, DecodePath::Software);
        assert!(report.notice.contains("VideoToolbox is unavailable"));
        let copy_request = classify(VIDEOTOOLBOX_COPY, "no");
        assert!(copy_request.notice.contains("videotoolbox-copy"));
        assert!(!copy_request.hardware_decode);
    }

    #[test]
    fn unknown_decoders_are_kept_verbatim() {
        let report = classify(SOFTWARE, "vaapi");
        assert_eq!(report.path, DecodePath::Other("vaapi".to_owned()));
        assert!(!report.hardware_decode && !report.frames_on_gpu);
        assert!(report.requested == SOFTWARE && report.current == "vaapi");
    }

    #[test]
    fn the_requests_match_the_render_mode() {
        assert_eq!(request_for_software_render(false), SOFTWARE);
        #[cfg(target_os = "macos")]
        assert_eq!(request_for_software_render(true), VIDEOTOOLBOX_COPY);
        #[cfg(not(target_os = "macos"))]
        assert_eq!(request_for_software_render(true), AUTO_COPY);
        assert_eq!(request_for_opengl_render(false), SOFTWARE);
        assert_eq!(request_for_opengl_render(true), VIDEOTOOLBOX);
        // A software-render request can never claim GPU-resident frames.
        assert!(!classify(request_for_software_render(true), VIDEOTOOLBOX_COPY).frames_on_gpu);
    }
}
