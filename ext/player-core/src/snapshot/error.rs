//! What can go wrong taking, encoding and saving a screenshot.
//!
//! Every failure is a value, never a panic: the bridge answers it as
//! `{"ok": false, "error": "…"}` and the shell shows a non-blocking toast.
//! Paths are carried as display strings so a permission error names the exact
//! folder the user's setting points at.

use std::io;
use std::path::Path;

use thiserror::Error;

/// A screenshot failure.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SnapshotError {
    /// `screenshot-raw` answered a pixel format this build does not decode
    /// (for example a planar `yuv420p`).
    #[error("unsupported pixel format {0} (this build decodes bgr0, bgra, rgb0 and rgba)")]
    UnsupportedFormat(String),

    /// The `mpv_node` map is missing a field, or a field has the wrong type.
    #[error("screenshot-raw did not return a {0} field")]
    MissingField(&'static str),

    /// The frame's byte buffer is shorter than the stride and height promise.
    #[error("the frame is {width}x{height} with stride {stride}, but only {len} bytes were given")]
    FrameTooShort {
        /// The reported width.
        width: i64,
        /// The reported height.
        height: i64,
        /// The reported (signed) stride.
        stride: i64,
        /// The byte array's real length.
        len: usize,
    },

    /// A frame whose width, height or stride is not usable.
    #[error("the frame's shape is not usable: {width}x{height}, stride {stride}")]
    BadShape {
        /// The reported width.
        width: i64,
        /// The reported height.
        height: i64,
        /// The reported (signed) stride.
        stride: i64,
    },

    /// A filesystem call failed.
    #[error("{path}: {message}")]
    Io {
        /// The path the call was made on.
        path: String,
        /// The operating system's message.
        message: String,
    },

    /// Every candidate number up to `MAX_NAME_TRIES` is taken.
    #[error("no free file name for {stem} in {directory}")]
    NoFreeName {
        /// The stem the candidates were made from.
        stem: String,
        /// The folder they were tried in.
        directory: String,
    },

    /// libmpv refused the command, or the dylib is not there.
    #[error("libmpv: {0}")]
    Mpv(String),

    /// `screenshot-raw` returned no frame (a cell with no video yet).
    #[error("there is no video frame to take a screenshot of")]
    NoFrame,

    /// The frame did not arrive within the worker's budget.
    #[error("the screenshot did not finish within {0} ms")]
    Timeout(u64),

    /// The encoding failed (a format the `image` build cannot write).
    #[error("the image could not be encoded: {0}")]
    Encode(String),

    /// Anything else, with a readable message.
    #[error("{0}")]
    Internal(String),
}

impl SnapshotError {
    /// An I/O error, naming the path it happened on.
    pub fn io(path: &Path, error: io::Error) -> Self {
        Self::Io {
            path: path.display().to_string(),
            message: error.to_string(),
        }
    }
}
