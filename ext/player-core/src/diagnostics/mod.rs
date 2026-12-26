//! Diagnostics (P3.6, issue #30): the Checkup screen, the rotating file log and
//! the support bundle.
//!
//! Why the pieces are shaped this way:
//!
//! - [`checkup`] is the **pure** half — upstream's `checkup.py`,
//!   `dialogs/checkup.py`, `main/self_check.py` and `mpv_player/abilities.py`
//!   rules without a byte of I/O. Everything it does is replayed against
//!   `tests/fixtures/diagnostics/checkup_oracle.json` (640 upstream cases), and
//!   the Checkup bridge calls the same functions, so a rule cannot be "correct
//!   in the test, different on screen".
//! - [`probe`] is the **measured** half: version strings, zimg and the software
//!   pixel format, the filter set, VideoToolbox's own answer, the free space,
//!   and a real decode of a committed one-second clip. Every libmpv probe opens
//!   its own throwaway silent handle and closes it again; nothing here touches
//!   the app's playback sessions or the user's `mpv.conf`.
//! - [`logging`] is the file log: one line per record with a UTC timestamp, a
//!   level and a target, rotation at 10 MB keeping three files, credential
//!   redaction, and a panic hook that records into `panic.log` and still chains
//!   to the hook that was there.
//! - [`bundle`] is the support archive: the report, the redacted settings, at
//!   most three log files, the panic record, and the playlist **only** when the
//!   user ticks the box — written atomically with a pure-Rust deflate.
//! - [`report`] is the one text formatter (upstream's `report_text`) plus the
//!   private-pasteboard helper that makes the clipboard testable without
//!   touching the user's clipboard.
//! - [`bridge`] is `Diagnostics`, the nshm TSX calls; the blocking work runs on
//!   NSH's blocking pool so the Checkup list fills in while frames keep
//!   painting.
//!
//! Nothing in this module makes a network call: the checkup and the bundle are
//! entirely local, which is what the issue asks for.

pub mod bridge;
pub mod bundle;
pub mod checkup;
pub mod logging;
pub mod probe;
pub mod report;
