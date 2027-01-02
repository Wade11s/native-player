//! The decoder / deinterlace coupling: the verbatim port of upstream
//! `gridplayer/mpv_player/player.py` at commit `0d39520`.
//!
//! Upstream has one choreography between three things that only work together
//! when the order is right:
//!
//! - mpv's `deinterlace` property (`auto`/`yes`/`no`);
//! - the deinterlace filter chain (`vf`), picked by
//!   [`crate::view_playback::deinterlace::deinterlace_options`];
//! - the decoder (`hwdec`): a named filter chain needs the frames **on the
//!   CPU**, so the request becomes `auto-copy` (upstream `_HWDEC_TO_CPU`) while
//!   a chain is wanted, and goes back to the requested mode when it is not.
//!
//! The order inside one pass (upstream `_apply_deinterlace`) matters:
//!
//! 1. tell `deinterlace`;
//! 2. **clear the filter first** when no chain is wanted — a chain left in
//!    `vf` would keep the frames on the CPU for nothing;
//! 3. tell `hwdec` (`_tell_decoder`), and when the file is read and not live,
//!    seek `0` **relative+exact**: a decoder switch otherwise freezes the
//!    picture until the next key frame (8 s in upstream's runs);
//! 4. only then, with the frames confirmed on the CPU
//!    (`hwdec-current` matching `no|.*-copy`), send the chain — a chain sent
//!    to a decoder that keeps frames on the GPU fails to start, and mpv leaves
//!    it in the list.
//!
//! A chain that fails to start is reported through the asynchronous callback
//! attached to the `vf set` command ([`CouplingState::on_filter_told`]); the
//! mode is then marked refused **for that session** (upstream keeps a
//! process-global set — see ADR `0023` §3 for why this port scopes it per
//! session and lets the oracle instantiate a fresh one per case) and the whole
//! choreography runs again with the mode falling back to `AUTO`.
//!
//! Every function here is a pure state machine: the mpv calls become
//! [`MpvCommand`] values a [`CommandSink`](super::session::CommandSink)
//! forwards, and the replay test (`tests/hwdec_oracle.rs`) compares them,
//! argument for argument and type for type, against the 10 472 single-action
//! cases, 60 refusal cases and 800 five-step sequences the pinned oracle
//! recorded from the real upstream code.

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::playlist::enums::{VideoDeinterlace, VideoDeinterlaceMode};
use crate::view_playback::deinterlace::{
    deinterlace_options, filter_names, unavailable_modes, DeinterlaceOptions,
};

/// The decoder deinterlacing needs while a filter chain is active (upstream
/// `_HWDEC_TO_CPU`): VideoToolbox decode with the frames copied back to memory.
pub const HWDEC_TO_CPU: &str = "auto-copy";

/// The decoder value upstream can use for a filter chain: `no` (software) or
/// any `-copy` mode (upstream `_HWDEC_ON_CPU`, `re.compile(r"no|.*-copy")`).
pub fn hwdec_on_cpu(current: &str) -> bool {
    current == "no" || current.ends_with("-copy")
}

/// One argument of an mpv command, with the JSON type upstream's recorder kept:
/// the relative seek's `0` stays an integer ([`CommandArg::Int`]) while option
/// values stay strings, so a replay cannot pass with the wrong type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandArg {
    /// A string argument.
    Text(String),
    /// An integer argument (`seek 0 relative+exact`'s `0`).
    Int(i64),
}

impl CommandArg {
    /// The string, when it is one.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            Self::Int(_) => None,
        }
    }

    /// The value as JSON, with its own type.
    pub fn to_json(&self) -> serde_json::Value {
        match self {
            Self::Text(text) => serde_json::Value::String(text.clone()),
            Self::Int(value) => serde_json::Value::from(*value),
        }
    }
}

impl From<&str> for CommandArg {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}

impl From<String> for CommandArg {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl From<i64> for CommandArg {
    fn from(value: i64) -> Self {
        Self::Int(value)
    }
}

/// How upstream sent one command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandOp {
    /// `mpv_command_async` — the fire-and-forget path every `command` and
    /// `set_option` takes (the oracle's `"command_async"`).
    Async,
    /// `mpv_command` — the blocking path upstream uses only where mpv is
    /// waiting on itself (a hook). Recorded as `"mpv_command_sync"`.
    Sync,
}

impl CommandOp {
    /// The oracle's own name for the operation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Async => "command_async",
            Self::Sync => "mpv_command_sync",
        }
    }
}

/// One mpv command the choreography wants sent, with its callback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MpvCommand {
    /// Which mpv entry point upstream used.
    pub op: CommandOp,
    /// The argument array, in order and with its types.
    pub args: Vec<CommandArg>,
    /// The `_on_filter_told` mode when a refusal callback is attached — only
    /// the `vf set` of a deinterlace chain carries one.
    pub callback: Option<VideoDeinterlaceMode>,
}

impl MpvCommand {
    /// A command with no callback.
    pub fn new(op: CommandOp, args: Vec<CommandArg>) -> Self {
        Self {
            op,
            args,
            callback: None,
        }
    }

    /// The command's first argument (mpv's command name), when it has one.
    pub fn name(&self) -> Option<&str> {
        self.args.first().and_then(CommandArg::as_text)
    }

    /// The `vf set` chain a refusal callback belongs to, when this is one.
    pub fn filter_chain(&self) -> Option<&str> {
        if self.name() != Some("vf") {
            return None;
        }
        self.args.get(2).and_then(CommandArg::as_text)
    }
}

/// The renderer-side picture filters that share mpv's one `vf` list with the
/// deinterlace chain (upstream `_picture_filters`).
///
/// Upstream's dict is built in the insertion order `adjust`, `turn`, `flip`
/// and `_filter_chain` joins its values in that order. A `serde_json` map is a
/// `BTreeMap` without the `preserve_order` feature, i.e. alphabetical
/// (`adjust`, `flip`, `turn`) — which would silently reorder the chain. The
/// three fields below are named, and [`PictureFilters::chain_entries`] returns
/// them in upstream's order always.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PictureFilters {
    /// The picture adjustments (`brightness`, `hue`, …) as one `lavfi` chain.
    pub adjust: String,
    /// The turn (`lavfi=[rotate=…]`), or `""`.
    pub turn: String,
    /// The flip (`lavfi=[hflip]`/`[vflip]`), or `""`.
    pub flip: String,
}

impl PictureFilters {
    /// The three entries in upstream's insertion order, empty ones included so
    /// a caller can zip them with their names.
    pub fn chain_entries(&self) -> [&str; 3] {
        [&self.adjust, &self.turn, &self.flip]
    }

    /// The same, read from a JSON object by **name** in the fixed order, so
    /// the map's own iteration order can never reach the chain.
    pub fn from_json(value: &serde_json::Value) -> Result<Self, String> {
        let Some(map) = value.as_object() else {
            return Err("picture_filters must be an object".to_owned());
        };
        for key in map.keys() {
            if !matches!(key.as_str(), "adjust" | "turn" | "flip") {
                return Err(format!("unknown picture filter {key}"));
            }
        }
        let field = |name: &str| -> Result<String, String> {
            match map.get(name) {
                None => Ok(String::new()),
                Some(serde_json::Value::String(text)) => Ok(text.clone()),
                Some(_) => Err(format!("picture filter {name} must be a string")),
            }
        };
        Ok(Self {
            adjust: field("adjust")?,
            turn: field("turn")?,
            flip: field("flip")?,
        })
    }
}

/// What libmpv's FFmpeg has, as far as the deinterlace filters go (upstream's
/// `abilities.known()`), for
/// [`crate::view_playback::deinterlace::unavailable_modes`].
pub trait FilterAbilities: Send + Sync + std::fmt::Debug {
    /// Whether every filter named is available.
    fn has_filters(&self, names: &[&str]) -> bool;
}

/// The test/bench form: the filters this build is told it has not got
/// (upstream's `has_filters` is false exactly when a name is missing).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MissingFilters {
    /// The missing filter names.
    pub names: Vec<String>,
}

impl MissingFilters {
    /// From names, for the replay and the unit tests.
    pub fn new(names: &[&str]) -> Self {
        Self {
            names: names.iter().map(|name| (*name).to_owned()).collect(),
        }
    }
}

impl FilterAbilities for MissingFilters {
    fn has_filters(&self, names: &[&str]) -> bool {
        !names
            .iter()
            .any(|name| self.names.iter().any(|missing| missing == name))
    }
}

/// What the handle was configured with: the inputs that do not change while a
/// file plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CouplingConfig {
    /// The requested decoder (`hwdec`), i.e. what [`super::policy::DecodeMode`]
    /// resolves to on the software renderer (`videotoolbox-copy` or `no`).
    pub base_hwdec: String,
    /// Whether this libmpv deinterlaces by frame metadata of its own (`auto`).
    pub has_auto_deinterlace: bool,
    /// The renderer's picture filters (`adjust`, `turn`, `flip`).
    pub picture_filters: PictureFilters,
    /// The options the user's `mpv.conf` already set (upstream `_conf_names`):
    /// those are not re-sent, except `hwdec`, which the coupling owns.
    pub conf_names: BTreeSet<String>,
}

impl Default for CouplingConfig {
    fn default() -> Self {
        Self {
            base_hwdec: crate::platform::videotoolbox::request_for_software_render(true).to_owned(),
            has_auto_deinterlace: true,
            picture_filters: PictureFilters::default(),
            conf_names: BTreeSet::new(),
        }
    }
}

impl CouplingConfig {
    /// A config for `base_hwdec` with everything else at its defaults.
    pub fn new(base_hwdec: impl Into<String>) -> Self {
        Self {
            base_hwdec: base_hwdec.into(),
            ..Self::default()
        }
    }
}

/// The three mpv options the choreography owns (upstream
/// `_deinterlace_options`), kept as the last values told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CouplingOptions {
    /// mpv's `deinterlace` value (`auto`/`yes`/`no`).
    pub deinterlace: String,
    /// The deinterlace chain entry in `vf` (`""` for none).
    pub vf: String,
    /// The `hwdec` value last told.
    pub hwdec: String,
}

/// The decoder / deinterlace state machine for **one** session.
#[derive(Debug, Clone)]
pub struct CouplingState {
    config: CouplingConfig,
    deinterlace: VideoDeinterlace,
    mode: VideoDeinterlaceMode,
    is_interlaced: bool,
    is_media_read: bool,
    is_live: bool,
    is_closing: bool,
    hwdec_current: String,
    options: CouplingOptions,
    filters_sent: Option<String>,
    refused: BTreeSet<VideoDeinterlaceMode>,
    abilities: Option<Arc<dyn FilterAbilities>>,
    commands: Vec<MpvCommand>,
    last_refusal: Option<String>,
}

impl CouplingState {
    /// Build the state the way upstream's `__init__` does
    /// (`player.py:807-811`): `deinterlace` starts at `"no"` even when the
    /// video wants `auto`, `vf` is empty, and `hwdec` is what the choreography
    /// would ask for with no chain.
    pub fn new(
        config: CouplingConfig,
        deinterlace: VideoDeinterlace,
        mode: VideoDeinterlaceMode,
        is_interlaced: bool,
        hwdec_current: impl Into<String>,
        abilities: Option<Arc<dyn FilterAbilities>>,
    ) -> Self {
        let mut state = Self {
            config,
            deinterlace,
            mode,
            is_interlaced,
            is_media_read: true,
            is_live: false,
            is_closing: false,
            hwdec_current: hwdec_current.into(),
            options: CouplingOptions {
                deinterlace: "no".to_owned(),
                vf: String::new(),
                hwdec: String::new(),
            },
            filters_sent: Some(String::new()),
            refused: BTreeSet::new(),
            abilities,
            commands: Vec::new(),
            last_refusal: None,
        };
        let wanted = state.wanted();
        state.options.hwdec = state.hwdec_for(&wanted.vf);
        state
    }

    /// The filter abilities this libmpv reports (upstream `abilities.known()`;
    /// `None` while they are not known yet).
    pub fn set_abilities(&mut self, abilities: Option<Arc<dyn FilterAbilities>>) {
        self.abilities = abilities;
    }

    /// Replace the missing filters the abilities report (the replay's
    /// `set_flags` action and the production probe both take this route).
    pub fn set_missing_filters(&mut self, names: &[&str]) {
        self.abilities = Some(Arc::new(MissingFilters::new(names)));
    }

    /// What the `filters_sent` bookkeeping starts as (upstream
    /// `_filters_sent = config.filters_sent`).
    pub fn set_filters_sent(&mut self, sent: Option<String>) {
        self.filters_sent = sent;
    }

    /// The requested decoder (upstream `self._hwdec`).
    pub fn base_hwdec(&self) -> &str {
        &self.config.base_hwdec
    }

    /// Change the requested decoder (a `decode_mode` change); the caller runs
    /// [`CouplingState::apply`] afterwards.
    pub fn set_base_hwdec(&mut self, hwdec: impl Into<String>) {
        self.config.base_hwdec = hwdec.into();
    }

    /// The video's own deinterlace setting.
    pub fn deinterlace(&self) -> VideoDeinterlace {
        self.deinterlace
    }

    /// The chosen deinterlace mode.
    pub fn mode(&self) -> VideoDeinterlaceMode {
        self.mode
    }

    /// Whether the frame probe has found interlacing.
    pub fn set_interlaced(&mut self, is_interlaced: bool) {
        self.is_interlaced = is_interlaced;
    }

    /// Whether the file has been read (upstream `_is_media_read`).
    pub fn set_media_read(&mut self, is_media_read: bool) {
        self.is_media_read = is_media_read;
    }

    /// Whether this is a live stream (upstream `media_input.is_live`).
    pub fn set_live(&mut self, is_live: bool) {
        self.is_live = is_live;
    }

    /// Whether the session is closing: every command is then dropped, while
    /// the bookkeeping still updates (upstream's `_is_closing` guard).
    pub fn set_closing(&mut self, is_closing: bool) {
        self.is_closing = is_closing;
    }

    /// Whether the session is closing.
    pub fn is_closing(&self) -> bool {
        self.is_closing
    }

    /// Replace the picture filters **without sending** — the assignment only.
    ///
    /// This is what upstream's own driver does when it sets
    /// `_picture_filters` directly (the oracle's `set_flags`), and what a
    /// caller uses when it wants the next [`CouplingState::apply`] to carry
    /// them (the pre-play pass).
    pub fn set_picture_filters(&mut self, filters: PictureFilters) {
        self.config.picture_filters = filters;
    }

    /// Replace the picture filters and send the chain at once — upstream's
    /// `set_picture`/`set_transform`/`set_flip_in_mpv` each assign the entry
    /// and call `_send_filters()`.
    pub fn apply_picture_filters(&mut self, filters: PictureFilters) {
        self.config.picture_filters = filters;
        self.send_filters();
    }

    /// The picture filters currently joined into `vf`.
    pub fn picture_filters(&self) -> &PictureFilters {
        &self.config.picture_filters
    }

    /// The last `hwdec` value mpv reported (`hwdec-current`).
    pub fn hwdec_current(&self) -> &str {
        &self.hwdec_current
    }

    /// The three options as last told.
    pub fn options(&self) -> &CouplingOptions {
        &self.options
    }

    /// The chain last handed to mpv, `None` after a refusal (mpv kept the list
    /// it had, so the next send goes whatever it is).
    pub fn filters_sent(&self) -> Option<&str> {
        self.filters_sent.as_deref()
    }

    /// The modes whose chain was refused this session, sorted as the oracle
    /// sorts upstream's set (`sorted(mode.value)`).
    pub fn refused_modes(&self) -> Vec<VideoDeinterlaceMode> {
        let mut modes: Vec<_> = self.refused.iter().copied().collect();
        modes.sort_by_key(|mode| mode.as_str());
        modes
    }

    /// Whether upstream would refuse `mode`: refused at runtime here, or its
    /// filters missing from this libmpv.
    pub fn is_refused(&self, mode: VideoDeinterlaceMode) -> bool {
        self.refused.contains(&mode) || self.unavailable().contains(&mode)
    }

    /// The modes this libmpv has no filters for (upstream
    /// `unavailable_modes(abilities.known())`).
    pub fn unavailable(&self) -> Vec<VideoDeinterlaceMode> {
        let Some(abilities) = self.abilities.as_ref() else {
            return Vec::new();
        };
        let probe = |names: &[&str]| abilities.has_filters(names);
        unavailable_modes(Some(&probe))
    }

    /// Upstream `_deinterlace_wanted`: what mpv should be told now, with a
    /// refused or unavailable mode falling back to `AUTO`.
    pub fn wanted(&self) -> DeinterlaceOptions {
        let mode = if self.is_refused(self.mode) {
            VideoDeinterlaceMode::Auto
        } else {
            self.mode
        };
        deinterlace_options(
            self.deinterlace,
            mode,
            self.config.has_auto_deinterlace,
            self.is_interlaced,
        )
    }

    /// Upstream `_hwdec_for`: the decoder a filter chain needs.
    pub fn hwdec_for(&self, video_filter: &str) -> String {
        if !video_filter.is_empty() && self.config.base_hwdec != "no" {
            HWDEC_TO_CPU.to_owned()
        } else {
            self.config.base_hwdec.clone()
        }
    }

    /// The video's deinterlace setting and mode, from the parameters panel
    /// (upstream `set_deinterlace`), followed by one full pass.
    pub fn set_deinterlace(&mut self, deinterlace: VideoDeinterlace, mode: VideoDeinterlaceMode) {
        self.deinterlace = deinterlace;
        self.mode = mode;
        self.apply();
    }

    /// Upstream `_apply_deinterlace`: the whole order, in one place.
    pub fn apply(&mut self) {
        let wanted = self.wanted();
        let video_filter = wanted.vf.clone();

        self.tell_deinterlace("deinterlace", &wanted.deinterlace);

        if video_filter.is_empty() {
            self.tell_filter("");
        }

        let hwdec = self.hwdec_for(&video_filter);
        self.tell_decoder(&hwdec);

        // With the file open: a chain sent before it has no decoder to start
        // on, and one sent while the frames are still on the GPU fails.
        if !video_filter.is_empty() && self.is_media_read && hwdec_on_cpu(&self.hwdec_current) {
            self.tell_filter(&video_filter);
        }
    }

    /// Upstream `_on_filter_told`: a chain that could not start is refused for
    /// the rest of the session and the choreography runs again.
    pub fn on_filter_told(&mut self, mode: VideoDeinterlaceMode, error: Option<&str>) {
        let Some(error) = error else {
            return;
        };
        if self.is_closing {
            return;
        }

        self.last_refusal = Some(format!("Deinterlace mode {} can't start: {error}", mode.as_str()));
        self.refused.insert(mode);
        // mpv kept the list it had, and the next one goes whatever it is.
        self.filters_sent = None;
        self.apply();
    }

    /// Upstream `_on_hwdec`: mpv reported the decoder, so the choreography runs
    /// again with the frames where they now are.
    pub fn on_hwdec(&mut self, value: Option<&str>) {
        let Some(value) = value else {
            return;
        };
        self.hwdec_current = value.to_owned();
        self.apply();
    }

    /// The commands the state machine wants sent since the last take.
    pub fn take_commands(&mut self) -> Vec<MpvCommand> {
        std::mem::take(&mut self.commands)
    }

    /// The commands without clearing them (for the production coordinator,
    /// which forwards them on its own cadence).
    pub fn commands(&self) -> &[MpvCommand] {
        &self.commands
    }

    /// The refusal message of the last failed chain, if any (the honest text
    /// for the session log; upstream logs the same line).
    pub fn take_refusal(&mut self) -> Option<String> {
        self.last_refusal.take()
    }

    // -- the private choreography --------------------------------------

    fn tell_deinterlace(&mut self, option: &str, value: &str) {
        let slot = match option {
            "deinterlace" => &mut self.options.deinterlace,
            "hwdec" => &mut self.options.hwdec,
            other => {
                debug_assert!(false, "unknown deinterlace option {other}");
                return;
            }
        };
        if slot == value {
            return;
        }
        *slot = value.to_owned();
        self.set_option(option, value);
    }

    fn set_option(&mut self, name: &str, value: &str) {
        // mpv.conf's own, but for the decoder, which deinterlacing needs its way.
        if self.config.conf_names.contains(name) && name != "hwdec" {
            return;
        }
        self.command(vec![
            CommandArg::from("set"),
            CommandArg::from(name),
            CommandArg::from(value),
        ]);
    }

    fn tell_decoder(&mut self, hwdec: &str) {
        if hwdec == self.options.hwdec {
            return;
        }

        self.tell_deinterlace("hwdec", hwdec);

        if self.is_media_read && !self.is_live {
            // A decoder switch otherwise freezes the picture until the next
            // key frame: the relative exact seek re-reads the frame at once.
            self.command(vec![
                CommandArg::from("seek"),
                CommandArg::Int(0),
                CommandArg::from("relative+exact"),
            ]);
        }
    }

    fn tell_filter(&mut self, video_filter: &str) {
        if video_filter == self.options.vf {
            return;
        }
        self.options.vf = video_filter.to_owned();
        self.send_filters();
    }

    /// Upstream `_filter_chain`: the deinterlace entry first, then the
    /// picture's, in the one `vf` list mpv has.
    pub fn filter_chain(&self) -> String {
        let mut parts: Vec<&str> = Vec::with_capacity(4);
        if !self.options.vf.is_empty() {
            parts.push(&self.options.vf);
        }
        for entry in self.config.picture_filters.chain_entries() {
            if !entry.is_empty() {
                parts.push(entry);
            }
        }
        parts.join(",")
    }

    /// Upstream `_send_filters` (the asynchronous form).
    fn send_filters(&mut self) {
        let chain = self.filter_chain();
        if self.filters_sent.as_deref() == Some(chain.as_str()) {
            return;
        }

        // The record is updated before the command is (or is not) sent:
        // upstream's `_filters_sent = chain` runs first, and a closing session
        // drops the command while the bookkeeping must still match mpv's list.
        self.filters_sent = Some(chain.clone());

        // The picture's filters are lavfi's own and always there: only the
        // deinterlace chain can fail to start, so only it takes a callback.
        let callback = (!self.options.vf.is_empty()).then_some(self.mode);
        self.command_with_callback(
            vec![
                CommandArg::from("vf"),
                CommandArg::from("set"),
                CommandArg::from(chain),
            ],
            callback,
        );
    }

    /// Push one command unless the session is closing (upstream `command`
    /// returns `false` there; the bookkeeping above has already happened).
    fn command(&mut self, args: Vec<CommandArg>) {
        self.command_with_callback(args, None);
    }

    fn command_with_callback(
        &mut self,
        args: Vec<CommandArg>,
        callback: Option<VideoDeinterlaceMode>,
    ) {
        if self.is_closing {
            return;
        }
        self.commands.push(MpvCommand {
            op: CommandOp::Async,
            args,
            callback,
        });
    }
}

/// The filter names a chain needs, for a production abilities probe (upstream
/// `_filter_names`, already ported as
/// [`crate::view_playback::deinterlace::filter_names`]).
pub fn chain_filter_names(chain: &str) -> Vec<&str> {
    filter_names(chain)
}
