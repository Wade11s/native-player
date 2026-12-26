//! Hardware decoding on the software renderer (P2.8, issue #23): the decoder /
//! deinterlace coupling, the `decode_mode` setting, the fallback monitor, the
//! Reload All planner and the render-context recovery machine.
//!
//! # Why this module has no renderer in it
//!
//! ADR `0006` measured the four ways a picture can reach a cell and ADR `0023`
//! re-verified them against the pinned `nsh-gpu` 0.10.1 / `wgpu` 30.0.2: only
//! `hwdec=videotoolbox-copy` (Path A2) can feed the shipped
//! `MPV_RENDER_API_TYPE_SW` renderer — the GPU-resident `videotoolbox` mode
//! needs an OpenGL 3.2 Core render context, and wgpu 30 exposes no way to wrap
//! the IOSurface it would produce. So the hardware path here is a **decoder**
//! decision plus upstream's deinterlace choreography, and no file under
//! `render/` changes: [`crate::render::source::playback_options`] keeps
//! `hwdec=no` as the safe default for its direct callers, and the coordinator
//! tells each session the mode it may use.
//!
//! # The pieces
//!
//! | file | what it is |
//! |---|---|
//! | [`policy`] | `decode_mode` (`auto` / `software`), its setting key, the `hwdec` value each mode requests on a software render context, and the 4K copy-back budget |
//! | [`coupling`] | the verbatim port of upstream `gridplayer/mpv_player/player.py`'s decoder / deinterlace state machine (`_hwdec_for`, `_apply_deinterlace`, `_tell_*`, `_send_filters`, `_on_filter_told`, `_on_hwdec`) — proved 100 % against the pinned oracle |
//! | [`fallback`] | the decoder-did-not-engage and sustained-4K-copy-back monitors with their latches, the recovery state machine over a port, and the pure Path B GL lifecycle |
//! | [`reload`] | Reload All: what each cell must get back after `reload()`, planned from snapshots and executed over an injectable [`reload::SessionControl`] port |
//! | [`session`] | the thin production adapters: the mpv command sink over `PlayerSession`, the per-cell [`session::DecodeCoordinator`], and the `SessionControl` / `RecoveryPort` implementations |
//! | [`bridge`] | the `Decoding` nshm the shell calls |
//!
//! Every state machine here is pure: commands are values ([`coupling::MpvCommand`]),
//! time is a parameter, and the outside world is a trait. `cargo test` proves
//! them without libmpv, a video file, a window or a GPU; the real libmpv
//! integration lives in `tests/hwdec_real_session.rs` and runs with `ao=null`
//! into an off-screen software render target.

pub mod bridge;
pub mod coupling;
pub mod fallback;
pub mod policy;
pub mod reload;
pub mod session;

pub use coupling::{
    CommandArg, CommandOp, CouplingConfig, CouplingState, FilterAbilities, MissingFilters,
    MpvCommand, PictureFilters,
};
pub use fallback::{
    FallbackAction, FallbackDecision, FallbackTrigger, GlContextLifecycle, HardwareFallbackMonitor,
    Observation, RecoveryCommand, RecoveryOutcome, RecoveryPort, RecoveryState,
    RenderContextRecovery,
};
pub use policy::{DECODE_MODE_KEY, DecodeMode};
pub use reload::{
    CellReloadPlan, CellReloadOutcome, PendingRestore, ReloadHost, ReloadOutcome, ReloadPlan,
    ReloadStep, SessionControl, SessionControlSnapshot, SessionPlayback, execute_reload_all,
    plan_reload_all, resume_restores,
};
pub use bridge::Decoding;
pub use session::{
    CommandSink, DecodeCoordinator, LibmpvCommandSink, OptionSink, PlayerSessionControl,
    apply_decode_mode, apply_decode_options,
};
