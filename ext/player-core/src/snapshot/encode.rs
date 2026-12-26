//! Encoding a captured frame: PNG lossless, or JPEG at the setting's quality.
//!
//! Upstream hands the frame to Qt's `QImage.save(path, "PNG" | "JPG", quality)`
//! (`gridplayer/utils/screenshots.py`, `_write_frame`). This port encodes with
//! the `image` crate instead — `png` and `jpeg` features only, so the build
//! stays lean and no format upstream does not have (webp) can be produced.
//!
//! A JPEG has no alpha channel, so the frame's alpha is dropped there (and
//! documented in the ADR); a PNG keeps it. The screenshot's view
//! ([`super::cut::ScreenshotView`]) is applied first: the frame is cut to the
//! part on show and reshaped when it is rotated, which is what upstream does
//! before it saves.

use std::path::Path;

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::imageops::FilterType;
use image::{ExtendedColorType, ImageEncoder, RgbaImage};

use super::cut::ScreenshotView;
use super::error::SnapshotError;
use super::naming::ScreenshotFormat;
use super::pixels::CapturedFrame;

/// The filter a reshaped frame is resized with.
///
/// Upstream asks Qt for `SmoothTransformation`, a bilinear-ish filter; the
/// triangle filter is `image`'s bilinear one, so a screenshot's reshaped size
/// looks like the one upstream makes. The scale is only ever a sub-pixel
/// reshape for a rotated frame, never a zoom.
pub const RESHAPE_FILTER: FilterType = FilterType::Triangle;

/// The frame with the screenshot's view applied: cut to the part on show,
/// then reshaped if a rotated frame asks for it.
///
/// `None` (the usual case) returns the frame unchanged. The cut and the new
/// size come from [`super::cut::ScreenshotView::cut`] and are clamped to the
/// image's bounds, so a frame is never read outside itself.
pub fn apply_view(frame: &CapturedFrame, view: Option<&ScreenshotView>) -> CapturedFrame {
    let Some(view) = view else {
        return frame.clone();
    };

    let (rect, new_size) = view.cut(i64::from(frame.width), i64::from(frame.height));
    if rect.is_none() && new_size.is_none() {
        return frame.clone();
    }

    let mut image = RgbaImage::from_raw(frame.width, frame.height, frame.rgba.clone())
        .unwrap_or_else(|| RgbaImage::new(frame.width, frame.height));

    if let Some([x, y, width, height]) = rect {
        let (image_width, image_height) = (i64::from(image.width()), i64::from(image.height()));
        let x = x.clamp(0, image_width.saturating_sub(1));
        let y = y.clamp(0, image_height.saturating_sub(1));
        let width = width.clamp(1, image_width - x);
        let height = height.clamp(1, image_height - y);
        image = image::imageops::crop_imm(
            &image,
            u32::try_from(x).unwrap_or(0),
            u32::try_from(y).unwrap_or(0),
            u32::try_from(width).unwrap_or(1),
            u32::try_from(height).unwrap_or(1),
        )
        .to_image();
    }

    if let Some([width, height]) = new_size {
        image = image::imageops::resize(
            &image,
            u32::try_from(width).unwrap_or(1).max(1),
            u32::try_from(height).unwrap_or(1).max(1),
            RESHAPE_FILTER,
        );
    }

    CapturedFrame {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    }
}

/// Encode a frame as PNG (lossless, alpha kept).
pub fn encode_png(frame: &CapturedFrame) -> Result<Vec<u8>, SnapshotError> {
    let mut bytes = Vec::new();
    PngEncoder::new(&mut bytes)
        .write_image(
            &frame.rgba,
            frame.width,
            frame.height,
            ExtendedColorType::Rgba8,
        )
        .map_err(|error| SnapshotError::Encode(error.to_string()))?;
    Ok(bytes)
}

/// Encode a frame as JPEG at `quality` (clamped to 1..=100; alpha dropped).
pub fn encode_jpeg(frame: &CapturedFrame, quality: i64) -> Result<Vec<u8>, SnapshotError> {
    let rgb: Vec<u8> = frame
        .rgba
        .chunks_exact(4)
        .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
        .collect();

    let mut bytes = Vec::new();
    let quality = u8::try_from(quality.clamp(1, 100)).unwrap_or(90);
    JpegEncoder::new_with_quality(&mut bytes, quality)
        .encode(&rgb, frame.width, frame.height, ExtendedColorType::Rgb8)
        .map_err(|error| SnapshotError::Encode(error.to_string()))?;
    Ok(bytes)
}

/// Encode a frame in the requested format.
pub fn encode_frame(
    frame: &CapturedFrame,
    format: ScreenshotFormat,
    jpg_quality: i64,
) -> Result<Vec<u8>, SnapshotError> {
    match format {
        ScreenshotFormat::Png => encode_png(frame),
        ScreenshotFormat::Jpg => encode_jpeg(frame, jpg_quality),
    }
}

/// The writer [`super::naming::save_screenshot`] uses: encode, then write the
/// bytes to the reserved path.
pub fn write_frame_file(
    path: &Path,
    frame: &CapturedFrame,
    format: ScreenshotFormat,
    jpg_quality: i64,
) -> Result<(), SnapshotError> {
    let bytes = encode_frame(frame, format, jpg_quality)?;
    std::fs::write(path, bytes).map_err(|error| SnapshotError::io(path, error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::ImageFormat;

    fn two_tone() -> CapturedFrame {
        // Top row red, bottom row blue, two pixels wide.
        let mut rgba = Vec::new();
        for _ in 0..2 {
            rgba.extend_from_slice(&[255, 0, 0, 255]);
        }
        for _ in 0..2 {
            rgba.extend_from_slice(&[0, 0, 255, 255]);
        }
        CapturedFrame {
            width: 2,
            height: 2,
            rgba,
        }
    }

    #[test]
    fn the_png_round_trip_is_pixel_exact() {
        let frame = two_tone();
        let bytes = encode_png(&frame).expect("a png");
        let decoded = image::load_from_memory_with_format(&bytes, ImageFormat::Png)
            .expect("a png image")
            .to_rgba8();
        assert_eq!(decoded.width(), 2);
        assert_eq!(decoded.height(), 2);
        assert_eq!(decoded.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(decoded.get_pixel(1, 1).0, [0, 0, 255, 255]);
    }

    #[test]
    fn the_jpeg_round_trip_keeps_the_picture_the_right_way_up() {
        let frame = CapturedFrame::solid(8, 8, [200, 40, 10, 255]);
        let bytes = encode_jpeg(&frame, 90).expect("a jpeg");
        let decoded = image::load_from_memory_with_format(&bytes, ImageFormat::Jpeg)
            .expect("a jpeg image")
            .to_rgba8();
        assert_eq!((decoded.width(), decoded.height()), (8, 8));
        let pixel = decoded.get_pixel(4, 4).0;
        assert!(pixel[0] > 180, "red kept, got {pixel:?}");
        assert!(pixel[2] < 60, "blue not swapped in, got {pixel:?}");
    }

    #[test]
    fn every_quality_is_clamped_and_never_fails() {
        let frame = CapturedFrame::solid(4, 4, [1, 2, 3, 4]);
        for quality in [-10, 0, 1, 90, 100, 500] {
            assert!(encode_jpeg(&frame, quality).is_ok(), "quality {quality}");
        }
        assert!(encode_frame(&frame, ScreenshotFormat::Png, 90).is_ok());
    }
}
