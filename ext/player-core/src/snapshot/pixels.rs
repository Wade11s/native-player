//! `screenshot-raw`'s `mpv_node` picture: the bytes, the stride, and the
//! channel order.
//!
//! Upstream (`gridplayer/mpv_player/player.py:360-373`, GPL-3.0-or-later)
//! reads the map `screenshot-raw` answers — `w`, `h`, `stride`, `format`,
//! `data` — and accepts exactly one format, `bgr0`, handing the bytes
//! straight to `QImage` with the stride it was given:
//!
//! ```text
//! if not result or result.get("format") != "bgr0":
//!     return None
//! width, height, stride = result["w"], result["h"], result["stride"]
//! data = result["data"]
//! if width <= 0 or height <= 0 or len(data) < stride * height:
//!     return None
//! return QImage(data, width, height, stride, QImage.Format.Format_RGB32).copy()
//! ```
//!
//! `QImage`'s `bytesPerLine` may be larger than `w * 4` (padded rows) or
//! negative, in which case **the first line in memory is the bottom line** of
//! the image. This port keeps both behaviours: rows are copied through the
//! stride without the padding, and a negative stride flips the rows, so the
//! saved picture is never upside down.
//!
//! Beyond upstream, `bgra`, `rgb0` and `rgba` are accepted as well (their
//! channel orders are unambiguous), and any other format — a planar
//! `yuv420p`/`nv12`, or something new — is a clean [`SnapshotError`], never a
//! panic.
//!
//! Everything here copies the bytes into an owned `Vec<u8>` before the
//! `mpv_node` is freed: [`NodeGuard`] owns the node tree and calls
//! `mpv_free_node_contents` **exactly once** on drop, on every path (success,
//! a missing field, an unsupported format, a short buffer).

use std::ffi::CStr;

use crate::ffi::abi::{self, MpvNode, MpvNodeList};

use super::error::SnapshotError;

/// The format string of upstream's one accepted picture (`Format_RGB32`,
/// little endian: blue, green, red, a byte left out).
pub const FORMAT_BGR0: &str = "bgr0";
/// The same channels with alpha kept.
pub const FORMAT_BGRA: &str = "bgra";
/// Red, green, blue, a byte left out.
pub const FORMAT_RGB0: &str = "rgb0";
/// Red, green, blue, alpha.
pub const FORMAT_RGBA: &str = "rgba";

/// The picture `screenshot-raw` described, borrowed from the node tree.
#[derive(Debug, Clone, Copy)]
pub struct RawScreenshot<'a> {
    /// The picture's width in pixels.
    pub width: i64,
    /// The picture's height in pixels.
    pub height: i64,
    /// The row stride in bytes; may be padded past `width * 4`, and negative
    /// for bottom-up storage (the first row in memory is the bottom one).
    pub stride: i64,
    /// The `format` string (`"bgr0"` from libmpv).
    pub format: &'a str,
    /// The `data` byte array.
    pub data: &'a [u8],
}

/// A captured frame in `RGBA8`, tightly packed, top row first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedFrame {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes, red, green, blue, alpha per pixel.
    pub rgba: Vec<u8>,
}

impl CapturedFrame {
    /// A frame from an `RGBA8` buffer.
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, SnapshotError> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or_else(|| SnapshotError::Internal("the frame's size overflows".to_owned()))?;

        if rgba.len() != expected {
            return Err(SnapshotError::Internal(format!(
                "the frame is {width}x{height} but its buffer is {} bytes",
                rgba.len()
            )));
        }

        Ok(Self {
            width,
            height,
            rgba,
        })
    }

    /// A solid frame, for tests that only need the shape.
    pub fn solid(width: u32, height: u32, color: [u8; 4]) -> Self {
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for _ in 0..width as usize * height as usize {
            rgba.extend_from_slice(&color);
        }
        Self {
            width,
            height,
            rgba,
        }
    }

    /// How many bytes a row takes.
    pub fn row_bytes(&self) -> usize {
        self.width as usize * 4
    }

    /// The RGBA of the pixel at `(x, y)`; panics on an out-of-range pixel
    /// (tests only).
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let offset = (y as usize * self.width as usize + x as usize) * 4;
        [
            self.rgba[offset],
            self.rgba[offset + 1],
            self.rgba[offset + 2],
            self.rgba[offset + 3],
        ]
    }
}

/// Convert what `screenshot-raw` described into a tightly packed `RGBA8`
/// frame.
///
/// The length checks happen before any slice is taken, so a malformed node
/// (a short byte array, a stride smaller than a row, a negative size) is a
/// [`SnapshotError`] and never an out-of-bounds read.
pub fn frame_from_raw(raw: &RawScreenshot<'_>) -> Result<CapturedFrame, SnapshotError> {
    let (width, height, stride) = (raw.width, raw.height, raw.stride);

    if width <= 0 || height <= 0 || stride == 0 {
        return Err(SnapshotError::BadShape {
            width,
            height,
            stride,
        });
    }

    let width = u32::try_from(width)
        .map_err(|_| SnapshotError::BadShape { width, height, stride })?;
    let height_u32 = u32::try_from(height)
        .map_err(|_| SnapshotError::BadShape { width: i64::from(width), height, stride })?;

    let row_bytes = (width as usize)
        .checked_mul(4)
        .ok_or_else(|| SnapshotError::Internal("the frame's width overflows".to_owned()))?;
    let stride_abs = stride
        .checked_abs()
        .and_then(|value| usize::try_from(value).ok())
        .ok_or(SnapshotError::BadShape {
            width: i64::from(width),
            height,
            stride,
        })?;

    if stride_abs < row_bytes {
        return Err(SnapshotError::BadShape {
            width: i64::from(width),
            height,
            stride,
        });
    }

    let needed = stride_abs
        .checked_mul(height_u32 as usize)
        .ok_or_else(|| SnapshotError::Internal("the frame's buffer overflows".to_owned()))?;

    if raw.data.len() < needed {
        return Err(SnapshotError::FrameTooShort {
            width: width as i64,
            height: height as i64,
            stride,
            len: raw.data.len(),
        });
    }

    let plan = ChannelPlan::for_format(raw.format)
        .ok_or_else(|| SnapshotError::UnsupportedFormat(raw.format.to_owned()))?;

    let mut rgba = Vec::with_capacity(row_bytes * height_u32 as usize);
    let bottom_up = stride < 0;

    for row in 0..height_u32 as usize {
        // A negative stride means the first row in memory is the bottom one
        // (Qt's `bytesPerLine` convention, which upstream hands over as is).
        let source_row = if bottom_up { height_u32 as usize - 1 - row } else { row };
        let start = source_row * stride_abs;
        let row_bytes = &raw.data[start..start + row_bytes];

        for pixel in row_bytes.chunks_exact(4) {
            rgba.push(pixel[plan.red]);
            rgba.push(pixel[plan.green]);
            rgba.push(pixel[plan.blue]);
            rgba.push(plan.alpha.map_or(0xff, |alpha| pixel[alpha]));
        }
    }

    Ok(CapturedFrame {
        width,
        height: height_u32,
        rgba,
    })
}

/// Where each channel sits in a four-byte pixel of the source format.
#[derive(Debug, Clone, Copy)]
struct ChannelPlan {
    red: usize,
    green: usize,
    blue: usize,
    alpha: Option<usize>,
}

impl ChannelPlan {
    fn for_format(format: &str) -> Option<Self> {
        match format {
            FORMAT_BGR0 => Some(Self {
                red: 2,
                green: 1,
                blue: 0,
                alpha: None,
            }),
            FORMAT_BGRA => Some(Self {
                red: 2,
                green: 1,
                blue: 0,
                alpha: Some(3),
            }),
            FORMAT_RGB0 => Some(Self {
                red: 0,
                green: 1,
                blue: 2,
                alpha: None,
            }),
            FORMAT_RGBA => Some(Self {
                red: 0,
                green: 1,
                blue: 2,
                alpha: Some(3),
            }),
            _ => None,
        }
    }
}

/// Read the `screenshot-raw` map's `w`, `h`, `stride`, `format` and `data`
/// fields, and convert them into a frame.
///
/// The node tree is borrowed; the bytes are copied, so the caller may free the
/// node as soon as this returns.
pub fn frame_from_node(node: &MpvNode) -> Result<CapturedFrame, SnapshotError> {
    if node.format != abi::format::NODE_MAP {
        return Err(SnapshotError::MissingField("map"));
    }

    let width = map_get(node, "w")
        .and_then(as_i64)
        .ok_or(SnapshotError::MissingField("w"))?;
    let height = map_get(node, "h")
        .and_then(as_i64)
        .ok_or(SnapshotError::MissingField("h"))?;
    let stride = map_get(node, "stride")
        .and_then(as_i64)
        .ok_or(SnapshotError::MissingField("stride"))?;
    let format = map_get(node, "format")
        .and_then(as_str)
        .ok_or(SnapshotError::MissingField("format"))?;
    let data = map_get(node, "data")
        .and_then(as_byte_array)
        .ok_or(SnapshotError::MissingField("data"))?;

    frame_from_raw(&RawScreenshot {
        width,
        height,
        stride,
        format,
        data,
    })
}

/// `mpv_free_node_contents`, the one release a node tree gets.
pub type NodeRelease = unsafe extern "C" fn(*mut MpvNode);

/// An `mpv_node` tree libmpv filled, released **exactly once** on drop.
///
/// The guard exists instead of `ffi::MpvNodeGuard` for one reason: the
/// release is a seam, so a test can count it with a stub and prove the
/// exactly-once rule on a synthetic tree, without libmpv. Production passes
/// `mpv_free_node_contents` from the loaded dylib's symbol table.
pub struct NodeGuard {
    node: MpvNode,
    release: NodeRelease,
    released: bool,
}

impl NodeGuard {
    /// Take ownership of a node tree libmpv filled.
    pub fn new(node: MpvNode, release: NodeRelease) -> Self {
        Self {
            node,
            release,
            released: false,
        }
    }

    /// The node tree.
    pub fn node(&self) -> &MpvNode {
        &self.node
    }

    /// Release the tree now; later drops do nothing. Idempotent on purpose,
    /// so a caller that wants the bytes freed before the guard's scope ends
    /// cannot free them twice.
    pub fn release_now(&mut self) {
        if self.released {
            return;
        }
        self.released = true;
        // SAFETY: the node was filled by libmpv (or a test's stand-in
        // allocator with the same contract) and is released once, here.
        unsafe { (self.release)(&mut self.node) };
    }
}

impl Drop for NodeGuard {
    fn drop(&mut self) {
        self.release_now();
    }
}

/// Look up a key in a `MPV_FORMAT_NODE_MAP` node.
fn map_get<'a>(node: &'a MpvNode, key: &str) -> Option<&'a MpvNode> {
    if node.format != abi::format::NODE_MAP {
        return None;
    }

    // SAFETY: `list` is the union member valid for map nodes, and mpv keeps
    // it non-NULL for `MPV_FORMAT_NODE_MAP`.
    let list = unsafe { node.u.list.as_ref() }?;

    map_list_get(list, key)
}

/// Look up a key in an `mpv_node_list` directly (same rules as [`map_get`]).
fn map_list_get<'a>(list: &'a MpvNodeList, key: &str) -> Option<&'a MpvNode> {
    let count = usize::try_from(list.num).unwrap_or(0);
    if count == 0 || list.values.is_null() || list.keys.is_null() {
        return None;
    }

    for index in 0..count {
        // SAFETY: mpv keeps `num` values and `num` keys; `index` is below
        // `num`.
        let key_pointer = unsafe { *list.keys.add(index) };
        if key_pointer.is_null() {
            continue;
        }
        // SAFETY: map keys are NUL-terminated strings owned by mpv, valid
        // while the node tree lives.
        let candidate = unsafe { CStr::from_ptr(key_pointer) };
        if candidate.to_bytes() == key.as_bytes() {
            // SAFETY: as above, `index` is inside the value array.
            return Some(unsafe { &*list.values.add(index) });
        }
    }

    None
}

/// The string value of a `MPV_FORMAT_STRING` node.
fn as_str(node: &MpvNode) -> Option<&str> {
    if node.format != abi::format::STRING {
        return None;
    }
    // SAFETY: `string` is the union member valid for string nodes.
    let pointer = unsafe { node.u.string };
    if pointer.is_null() {
        return None;
    }
    // SAFETY: NUL-terminated, owned by mpv, valid while the tree lives.
    unsafe { CStr::from_ptr(pointer) }.to_str().ok()
}

/// The integer value of a `MPV_FORMAT_INT64` node.
fn as_i64(node: &MpvNode) -> Option<i64> {
    if node.format != abi::format::INT64 {
        return None;
    }
    // SAFETY: `int64` is the union member valid for INT64.
    Some(unsafe { node.u.int64 })
}

/// The bytes of a `MPV_FORMAT_BYTE_ARRAY` node.
fn as_byte_array(node: &MpvNode) -> Option<&[u8]> {
    if node.format != abi::format::BYTE_ARRAY {
        return None;
    }
    // SAFETY: `ba` is the union member valid for byte arrays.
    let byte_array = unsafe { node.u.ba.as_ref() }?;
    if byte_array.data.is_null() || byte_array.size == 0 {
        return Some(&[]);
    }
    // SAFETY: mpv guarantees `data` points at `size` readable bytes for as
    // long as the node tree lives.
    Some(unsafe { std::slice::from_raw_parts(byte_array.data.cast::<u8>(), byte_array.size) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ffi::abi::{MpvByteArray, MpvNodeList, MpvNodeUnion};
    use std::ffi::{CString, c_char, c_void};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// The releases the guard made; the test asserts one per guard.
    static RELEASES: AtomicUsize = AtomicUsize::new(0);

    /// Serializes the tests that count releases: the counter is one process
    /// global, and `cargo test` runs its threads in parallel.
    static RELEASE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// A counting release: the test's stand-in for `mpv_free_node_contents`.
    unsafe extern "C" fn counting_release(node: *mut MpvNode) {
        RELEASES.fetch_add(1, Ordering::SeqCst);
        // SAFETY: the caller owns a valid node; the stub only clears it so a
        // second release would be visible as a changed format.
        unsafe { (*node).format = abi::format::NONE };
    }

    fn releases() -> usize {
        RELEASES.load(Ordering::SeqCst)
    }

    #[test]
    fn bgr0_normal_stride_swaps_blue_and_red() {
        // One red pixel: bgr0 stores B=0, G=0, R=255, X=255.
        let data = [0u8, 0, 255, 255];
        let frame = frame_from_raw(&RawScreenshot {
            width: 1,
            height: 1,
            stride: 4,
            format: FORMAT_BGR0,
            data: &data,
        })
        .expect("a frame");
        assert_eq!(frame.pixel(0, 0), [255, 0, 0, 255]);
    }

    #[test]
    fn padded_stride_does_not_leak_padding_bytes() {
        // Two pixels, one row, stride 16 with 8 bytes of 0xAA padding.
        let mut data = vec![0u8, 0, 255, 255, 255, 0, 0, 255];
        data.extend_from_slice(&[0xAA; 8]);
        let frame = frame_from_raw(&RawScreenshot {
            width: 2,
            height: 1,
            stride: 16,
            format: FORMAT_BGR0,
            data: &data,
        })
        .expect("a frame");
        assert_eq!(frame.rgba.len(), 8);
        assert_eq!(frame.pixel(0, 0), [255, 0, 0, 255]);
        assert_eq!(frame.pixel(1, 0), [0, 0, 255, 255]);
        assert!(!frame.rgba.contains(&0xAA));
    }

    #[test]
    fn a_negative_stride_flips_the_rows_the_right_way_up() {
        // Two rows of one pixel each, stored bottom-up: memory holds the
        // bottom (blue) row first, the top (red) row second.
        let data = [255u8, 0, 0, 255, 0, 0, 255, 255];
        let frame = frame_from_raw(&RawScreenshot {
            width: 1,
            height: 2,
            stride: -4,
            format: FORMAT_BGR0,
            data: &data,
        })
        .expect("a frame");
        assert_eq!(frame.pixel(0, 0), [255, 0, 0, 255], "top row is red");
        assert_eq!(frame.pixel(0, 1), [0, 0, 255, 255], "bottom row is blue");
    }

    #[test]
    fn rgba_and_rgb0_keep_their_channel_orders() {
        let rgba = [10u8, 20, 30, 40];
        let frame = frame_from_raw(&RawScreenshot {
            width: 1,
            height: 1,
            stride: 4,
            format: FORMAT_RGBA,
            data: &rgba,
        })
        .expect("a frame");
        assert_eq!(frame.pixel(0, 0), [10, 20, 30, 40]);

        let bgra = [30u8, 20, 10, 40];
        let frame = frame_from_raw(&RawScreenshot {
            width: 1,
            height: 1,
            stride: 4,
            format: FORMAT_BGRA,
            data: &bgra,
        })
        .expect("a frame");
        assert_eq!(frame.pixel(0, 0), [10, 20, 30, 40]);

        let rgb0 = [10u8, 20, 30, 0];
        let frame = frame_from_raw(&RawScreenshot {
            width: 1,
            height: 1,
            stride: 4,
            format: FORMAT_RGB0,
            data: &rgb0,
        })
        .expect("a frame");
        assert_eq!(frame.pixel(0, 0), [10, 20, 30, 255]);
    }

    #[test]
    fn an_unsupported_format_and_a_short_buffer_are_errors_not_panics() {
        let data = [0u8; 4];
        let unsupported = frame_from_raw(&RawScreenshot {
            width: 1,
            height: 1,
            stride: 4,
            format: "yuv420p",
            data: &data,
        });
        assert_eq!(
            unsupported,
            Err(SnapshotError::UnsupportedFormat("yuv420p".to_owned()))
        );

        let short = frame_from_raw(&RawScreenshot {
            width: 4,
            height: 4,
            stride: -64,
            format: FORMAT_BGR0,
            data: &data,
        });
        assert!(matches!(short, Err(SnapshotError::FrameTooShort { .. })));

        let tiny_stride = frame_from_raw(&RawScreenshot {
            width: 4,
            height: 1,
            stride: 8,
            format: FORMAT_BGR0,
            data: &data,
        });
        assert!(matches!(tiny_stride, Err(SnapshotError::BadShape { .. })));
    }

    /// A synthetic `screenshot-raw` map: the same shape libmpv answers, built
    /// from owned heap storage so it needs no mpv and nothing moves out from
    /// under the raw pointers.
    struct SyntheticMap {
        _keys: Vec<CString>,
        _key_pointers: Vec<*mut c_char>,
        _values: Vec<MpvNode>,
        _list: Box<MpvNodeList>,
        _data: Box<MpvByteArray>,
        _pixels: Vec<u8>,
        _format_string: CString,
        root: MpvNode,
    }

    impl SyntheticMap {
        fn new(width: i64, height: i64, stride: i64, format: &str, pixels: Vec<u8>) -> Self {
            let format_string = CString::new(format).expect("a format");
            let keys: Vec<CString> = ["w", "h", "stride", "format", "data"]
                .iter()
                .map(|key| CString::new(*key).expect("a key"))
                .collect();
            let key_pointers: Vec<*mut c_char> = keys
                .iter()
                .map(|key| key.as_ptr().cast_mut())
                .collect();

            // Every pointer below is into a heap allocation (a `Vec`'s
            // buffer, a `Box`, or a `CString`'s buffer), which moving the
            // struct does not move.
            let data = Box::new(MpvByteArray {
                data: pixels.as_ptr().cast_mut().cast::<c_void>(),
                size: pixels.len(),
            });

            let values = vec![
                MpvNode {
                    u: MpvNodeUnion { int64: width },
                    format: abi::format::INT64,
                },
                MpvNode {
                    u: MpvNodeUnion { int64: height },
                    format: abi::format::INT64,
                },
                MpvNode {
                    u: MpvNodeUnion { int64: stride },
                    format: abi::format::INT64,
                },
                MpvNode {
                    u: MpvNodeUnion {
                        string: format_string.as_ptr().cast_mut(),
                    },
                    format: abi::format::STRING,
                },
                MpvNode {
                    u: MpvNodeUnion {
                        ba: (&*data as *const MpvByteArray).cast_mut(),
                    },
                    format: abi::format::BYTE_ARRAY,
                },
            ];

            let list = Box::new(MpvNodeList {
                num: 5,
                values: values.as_ptr().cast_mut(),
                keys: key_pointers.as_ptr().cast_mut(),
            });

            let root = MpvNode {
                u: MpvNodeUnion {
                    list: (&*list as *const MpvNodeList).cast_mut(),
                },
                format: abi::format::NODE_MAP,
            };

            Self {
                _keys: keys,
                _key_pointers: key_pointers,
                _values: values,
                _list: list,
                _data: data,
                _pixels: pixels,
                _format_string: format_string,
                root,
            }
        }

        fn node(&self) -> &MpvNode {
            &self.root
        }
    }

    #[test]
    fn a_synthetic_mpv_node_tree_parses_and_is_released_exactly_once() {
        let _serial = RELEASE_LOCK.lock().expect("the release counter");
        let before = releases();
        let map = SyntheticMap::new(2, 1, 8, FORMAT_BGR0, vec![0, 0, 255, 255, 0, 255, 0, 255]);

        let frame = {
            let guard = NodeGuard::new(
                MpvNode {
                    u: map.node().u,
                    format: map.node().format,
                },
                counting_release,
            );
            let frame = frame_from_node(guard.node()).expect("a frame");
            // `guard` drops here: the release must run exactly once.
            frame
        };

        assert_eq!(releases(), before + 1);
        assert_eq!(frame.pixel(0, 0), [255, 0, 0, 255]);
        assert_eq!(frame.pixel(1, 0), [0, 255, 0, 255]);
    }

    #[test]
    fn the_guard_releases_once_even_when_released_early() {
        let _serial = RELEASE_LOCK.lock().expect("the release counter");
        let before = releases();
        {
            let map = SyntheticMap::new(1, 1, 4, FORMAT_BGR0, vec![0, 0, 255, 255]);
            let mut guard = NodeGuard::new(
                MpvNode {
                    u: map.node().u,
                    format: map.node().format,
                },
                counting_release,
            );
            guard.release_now();
            guard.release_now();
        }
        assert_eq!(releases(), before + 1);
    }

    #[test]
    fn a_synthetic_node_missing_a_field_is_a_clean_error_and_still_frees() {
        let _serial = RELEASE_LOCK.lock().expect("the release counter");
        let before = releases();
        let map = SyntheticMap::new(1, 1, 4, FORMAT_BGR0, vec![0, 0, 255, 255]);
        // Look up a key that is not there: the same path a truncated
        // `screenshot-raw` map takes.
        let missing = map_get(map.node(), "planes").is_none();
        {
            let _guard = NodeGuard::new(
                MpvNode {
                    u: map.node().u,
                    format: map.node().format,
                },
                counting_release,
            );
        }
        assert!(missing);
        assert_eq!(releases(), before + 1);

        let not_a_map = MpvNode {
            u: MpvNodeUnion { int64: 0 },
            format: abi::format::INT64,
        };
        assert_eq!(
            frame_from_node(&not_a_map),
            Err(SnapshotError::MissingField("map"))
        );
        // A map without the keys: values are checked one by one.
        let empty_list = MutexBox::new(MpvNodeList {
            num: 0,
            values: std::ptr::null_mut(),
            keys: std::ptr::null_mut(),
        });
        let empty = MpvNode {
            u: MpvNodeUnion {
                list: empty_list.pointer(),
            },
            format: abi::format::NODE_MAP,
        };
        assert!(matches!(
            frame_from_node(&empty),
            Err(SnapshotError::MissingField("w"))
        ));
    }

    /// A box that test code can point a node at without moving it.
    struct MutexBox<T>(Box<T>);

    impl<T> MutexBox<T> {
        fn new(value: T) -> Self {
            Self(Box::new(value))
        }

        fn pointer(&self) -> *mut T {
            (&*self.0 as *const T).cast_mut()
        }
    }

    #[test]
    fn solid_frames_have_the_shape_they_claim() {
        let frame = CapturedFrame::solid(2, 3, [1, 2, 3, 4]);
        assert_eq!(frame.row_bytes(), 8);
        assert_eq!(frame.pixel(1, 2), [1, 2, 3, 4]);
        assert!(CapturedFrame::from_rgba(2, 3, vec![0u8; 8]).is_err());
        assert!(CapturedFrame::from_rgba(0, 0, vec![]).is_ok());
    }

    #[test]
    fn the_node_reader_reads_the_types_libmpv_answers() {
        let flag = MpvNode {
            u: MpvNodeUnion { flag: 1 },
            format: abi::format::FLAG,
        };
        assert_eq!(as_i64(&flag), None);
        assert_eq!(as_str(&flag), None);
        assert_eq!(as_byte_array(&flag), None);
    }

    #[test]
    fn an_empty_byte_array_is_no_data_not_a_panic() {
        let empty = MpvNode {
            u: MpvNodeUnion {
                ba: std::ptr::null_mut(),
            },
            format: abi::format::BYTE_ARRAY,
        };
        assert_eq!(as_byte_array(&empty), None);
    }
}
