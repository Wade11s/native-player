//! Putting a PNG on the macOS pasteboard — and reading it back.
//!
//! Production uses `NSPasteboard.generalPasteboard()`; the test never does.
//! The owner's rule for this repository is that an automated test must never
//! touch the user's real clipboard, so the test creates a **private, uniquely
//! named** pasteboard (`NSPasteboard.pasteboardWithUniqueName()`), writes the
//! same PNG with the *same* functions, reads it back with `types` /
//! `dataForType:`, asserts the bytes decode to the expected picture, and
//! releases the pasteboard (`releaseGlobally`). That is the same macOS
//! pasteboard code path `generalPasteboard` takes; only the pasteboard object
//! differs, so the format verification is faithful while the user's clipboard
//! is untouched (ADR `0016`).
//!
//! The write helpers take `&NSPasteboard` explicitly for exactly that reason:
//! there is no module-level "general pasteboard" shortcut a test could reach.

use objc2::msg_send;
use objc2_app_kit::{NSPasteboard, NSPasteboardTypePNG};
use objc2_foundation::NSData;

/// Put `png` on `pasteboard` as `public.png`, clearing what was there first.
///
/// `clearContents` returns the new change count; `setData:forType:` returns
/// whether the pasteboard took the data, which is the only success signal
/// AppKit gives.
pub fn write_png_to_pasteboard(pasteboard: &NSPasteboard, png: &[u8]) -> Result<(), String> {
    pasteboard.clearContents();

    let data = NSData::with_bytes(png);
    // SAFETY: `NSPasteboardTypePNG` is an AppKit constant string, valid for
    // the process's lifetime.
    let png_type = unsafe { NSPasteboardTypePNG };
    let stored = pasteboard.setData_forType(Some(&data), png_type);

    if stored {
        Ok(())
    } else {
        Err("the pasteboard refused the PNG data".to_owned())
    }
}

/// The PNG bytes on `pasteboard`, or `None` when its types do not include
/// `public.png`.
pub fn read_png_from_pasteboard(pasteboard: &NSPasteboard) -> Option<Vec<u8>> {
    if !has_png_type(pasteboard) {
        return None;
    }

    // SAFETY: as above, the AppKit constant string is valid for the process.
    let png_type = unsafe { NSPasteboardTypePNG };
    pasteboard.dataForType(png_type).map(|data| data.to_vec())
}

/// Whether `pasteboard`'s declared types include `public.png`.
pub fn has_png_type(pasteboard: &NSPasteboard) -> bool {
    let Some(types) = pasteboard.types() else {
        return false;
    };

    // SAFETY: the AppKit constant string is valid for the process.
    let wanted = unsafe { NSPasteboardTypePNG }.to_string();
    types.iter().any(|kind| kind.to_string() == wanted)
}

/// Put `png` on the **general** pasteboard: the production path.
///
/// Never called by a test (the owner's rule: no test may touch the user's real
/// clipboard); the test calls [`write_png_to_pasteboard`] with its own private
/// pasteboard instead, which is the same code from the argument inwards.
pub fn write_png_to_general_pasteboard(png: &[u8]) -> Result<(), String> {
    write_png_to_pasteboard(&NSPasteboard::generalPasteboard(), png)
}

/// Release a uniquely named pasteboard's server-side resources.
///
/// `objc2-app-kit` 0.3.2 does not generate `releaseGlobally` (it is a legacy
/// category), so the selector is sent directly. Only the private pasteboard
/// test calls this, on the pasteboard it created.
pub fn release_globally(pasteboard: &NSPasteboard) {
    // SAFETY: `releaseGlobally` is NSPasteboard's documented cleanup selector
    // and takes no arguments; the receiver is a live pasteboard object.
    unsafe {
        let _: () = msg_send![pasteboard, releaseGlobally];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::encode::encode_png;
    use crate::snapshot::pixels::CapturedFrame;
    use image::ImageFormat;

    /// Serializes the pasteboard tests: AppKit's pasteboard server is one
    /// process-wide service, so two tests touching it at once race.
    static PASTEBOARD_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// The private, uniquely named pasteboard: never the user's.
    fn private_pasteboard() -> objc2::rc::Retained<NSPasteboard> {
        NSPasteboard::pasteboardWithUniqueName()
    }

    #[test]
    fn a_png_written_to_a_private_pasteboard_reads_back_pixel_exact() {
        let _serial = PASTEBOARD_LOCK.lock().expect("the pasteboard");
        // A 3x2 frame with one red and one blue pixel, so a channel swap or a
        // row flip would show in the read-back.
        let mut rgba = Vec::new();
        for pixel in [
            [255u8, 0, 0, 255],
            [0, 0, 255, 255],
            [0, 0, 255, 255],
            [0, 255, 0, 255],
            [9, 9, 9, 255],
            [9, 9, 9, 255],
        ] {
            rgba.extend_from_slice(&pixel);
        }
        let frame = CapturedFrame::from_rgba(3, 2, rgba).expect("a frame");
        let png = encode_png(&frame).expect("a png");

        let pasteboard = private_pasteboard();

        // Never `generalPasteboard`: the process's own clipboard is not ours
        // to overwrite during a test run.
        write_png_to_pasteboard(&pasteboard, &png).expect("the pasteboard takes the png");

        assert!(
            has_png_type(&pasteboard),
            "the pasteboard's types must include public.png"
        );

        let read_back = read_png_from_pasteboard(&pasteboard).expect("the png data is there");
        let decoded = image::load_from_memory_with_format(&read_back, ImageFormat::Png)
            .expect("the read-back decodes as a PNG")
            .to_rgba8();
        assert_eq!((decoded.width(), decoded.height()), (3, 2));
        assert_eq!(decoded.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(decoded.get_pixel(1, 0).0, [0, 0, 255, 255]);
        assert_eq!(decoded.get_pixel(0, 1).0, [0, 255, 0, 255]);
        assert_eq!(decoded.get_pixel(2, 1).0, [9, 9, 9, 255]);

        release_globally(&pasteboard);
    }

    #[test]
    fn a_pasteboard_without_png_has_no_png() {
        let _serial = PASTEBOARD_LOCK.lock().expect("the pasteboard");
        let pasteboard = private_pasteboard();
        pasteboard.clearContents();
        assert!(!has_png_type(&pasteboard));
        assert!(read_png_from_pasteboard(&pasteboard).is_none());
        release_globally(&pasteboard);
    }
}
