//! Pausing while the window is away: the port of upstream GridPlayer's
//! `pause_minimized` behavior in `player/managers/window_state.py`.
//!
//! Upstream (`window_state.py:313-329`, `_update_away`) tracks the window
//! being away (minimized or in the tray) and, with `playlist/pause_minimized`
//! on, remembers `ctx.video_blocks.unpaused` — the blocks **meant to play**,
//! paused or not (`video_blocks.py:94-97`) — pauses every video
//! (`pause_on_minimize → video_blocks.cmd_all_pause`, `player.py:126`) and,
//! coming back, plays exactly the remembered ones.
//!
//! Two upstream affordances are kept:
//!
//! - A playlist can carry `playlist/pause_minimized` itself; the setting's
//!   default is `true` (`settings.py:248`).
//! - `forget_minimize_pause` (`window_state.py:196-201`) drops the whole list,
//!   for what played or paused while away (the media keys). The same is done
//!   per cell by [`PauseMinimized::on_manual_pause`], so a user who pauses an
//!   auto-paused cell while minimized keeps it paused on return instead of
//!   having it start again under them.
//!
//! A cell closed while away is skipped on return: there is nothing to resume.

use nsh_core::prelude::*;

/// The default of `playlist/pause_minimized` upstream (`settings.py:248`).
pub const DEFAULT_PAUSE_MINIMIZED: bool = true;

/// One cell's playback as the reducer sees it.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct SessionPlayback {
    /// The session's id.
    pub id: String,
    /// Whether it is meant to play right now (`unpaused` upstream).
    pub playing: bool,
}

/// What the engine should do to the sessions, after a window-state change.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct MinimizeOutcome {
    /// Sessions to pause now (the ones that were playing as the window left).
    pub paused: Vec<String>,
    /// Sessions to play again (the auto-paused ones still there, on return).
    pub resumed: Vec<String>,
    /// Whether the window is away after this change.
    pub away: bool,
    /// Whether `pause_minimized` is on.
    pub enabled: bool,
}

impl MinimizeOutcome {
    /// Whether the change asked the engine for nothing.
    pub fn is_empty(&self) -> bool {
        self.paused.is_empty() && self.resumed.is_empty()
    }
}

/// `pause_minimized`: which cells the app paused because the window went
/// away, so only those start again when it comes back.
#[derive(Debug, Clone)]
pub struct PauseMinimized {
    enabled: bool,
    away: bool,
    auto_paused: Vec<String>,
}

impl Default for PauseMinimized {
    fn default() -> Self {
        Self::new(DEFAULT_PAUSE_MINIMIZED)
    }
}

impl PauseMinimized {
    /// A reducer with the setting on or off, and the window on screen.
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            away: false,
            auto_paused: Vec::new(),
        }
    }

    /// Turns the setting on or off (`window_state.set_pause_minimized`).
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.auto_paused.clear();
        }
    }

    /// Whether the setting is on.
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Whether the window is away.
    pub fn is_away(&self) -> bool {
        self.away
    }

    /// The sessions the app paused by itself, still remembered.
    pub fn auto_paused(&self) -> &[String] {
        &self.auto_paused
    }

    /// The window went away or came back (`away_changed` upstream), with the
    /// sessions as they are now.
    ///
    /// Going away pauses the cells that are playing and remembers them; coming
    /// back plays again only those still there and still paused. A change to
    /// the same state is no change (upstream `_update_away` returns early).
    pub fn on_away(&mut self, is_away: bool, sessions: &[SessionPlayback]) -> MinimizeOutcome {
        if is_away == self.away {
            return MinimizeOutcome {
                away: self.away,
                enabled: self.enabled,
                ..MinimizeOutcome::default()
            };
        }

        self.away = is_away;

        if !self.enabled {
            self.auto_paused.clear();
            return MinimizeOutcome {
                away: is_away,
                enabled: false,
                ..MinimizeOutcome::default()
            };
        }

        if is_away {
            self.auto_paused = sessions
                .iter()
                .filter(|session| session.playing)
                .map(|session| session.id.clone())
                .collect();
            return MinimizeOutcome {
                paused: self.auto_paused.clone(),
                resumed: Vec::new(),
                away: true,
                enabled: true,
            };
        }

        let resumed: Vec<String> = self
            .auto_paused
            .iter()
            .filter(|id| {
                sessions
                    .iter()
                    .any(|session| &&session.id == id && !session.playing)
            })
            .cloned()
            .collect();
        self.auto_paused.clear();

        MinimizeOutcome {
            paused: Vec::new(),
            resumed,
            away: false,
            enabled: true,
        }
    }

    /// The user paused this session by hand: it is not the app's to resume.
    pub fn on_manual_pause(&mut self, session_id: &str) {
        self.auto_paused.retain(|id| id != session_id);
    }

    /// Forgets everything that was auto-paused (upstream
    /// `forget_minimize_pause`): nothing starts again on return.
    pub fn forget(&mut self) {
        self.auto_paused.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sessions(states: &[(&str, bool)]) -> Vec<SessionPlayback> {
        states
            .iter()
            .map(|(id, playing)| SessionPlayback {
                id: (*id).to_owned(),
                playing: *playing,
            })
            .collect()
    }

    #[test]
    fn the_default_is_on() {
        assert!(PauseMinimized::default().enabled());
        assert_eq!(DEFAULT_PAUSE_MINIMIZED, true);
    }

    #[test]
    fn going_away_pauses_only_what_plays() {
        let mut pause = PauseMinimized::new(true);
        let outcome = pause.on_away(true, &sessions(&[("a", true), ("b", false), ("c", true)]));

        assert_eq!(outcome.paused, ["a", "c"]);
        assert!(outcome.resumed.is_empty());
        assert!(outcome.away);
        assert_eq!(pause.auto_paused(), ["a", "c"]);
    }

    #[test]
    fn coming_back_plays_again_only_what_it_paused() {
        let mut pause = PauseMinimized::new(true);
        pause.on_away(true, &sessions(&[("a", true), ("b", false)]));

        // The engine paused both auto-paused cells meanwhile.
        let outcome = pause.on_away(false, &sessions(&[("a", false), ("b", false)]));
        assert_eq!(outcome.resumed, ["a"]);
        assert!(pause.auto_paused().is_empty());

        // The manual pause of "b" was never the app's doing.
        assert!(!outcome.resumed.contains(&"b".to_owned()));
    }

    #[test]
    fn a_cell_closed_while_away_is_not_resumed() {
        let mut pause = PauseMinimized::new(true);
        pause.on_away(true, &sessions(&[("a", true), ("b", true)]));

        let outcome = pause.on_away(false, &sessions(&[("b", false)]));
        assert_eq!(outcome.resumed, ["b"]);
    }

    #[test]
    fn a_manual_pause_while_away_stays_paused() {
        let mut pause = PauseMinimized::new(true);
        pause.on_away(true, &sessions(&[("a", true), ("b", true)]));

        // The user pauses "a" while the window is minimized.
        pause.on_manual_pause("a");

        let outcome = pause.on_away(false, &sessions(&[("a", false), ("b", false)]));
        assert_eq!(outcome.resumed, ["b"]);
    }

    #[test]
    fn forgetting_leaves_everything_as_it_is() {
        let mut pause = PauseMinimized::new(true);
        pause.on_away(true, &sessions(&[("a", true)]));
        pause.forget();

        let outcome = pause.on_away(false, &sessions(&[("a", false)]));
        assert!(outcome.is_empty());
    }

    #[test]
    fn the_setting_off_pauses_nothing() {
        let mut pause = PauseMinimized::new(false);
        let outcome = pause.on_away(true, &sessions(&[("a", true)]));

        assert!(outcome.is_empty());
        assert!(!outcome.enabled);
        assert!(outcome.away, "the window is still away for the screensaver");

        let back = pause.on_away(false, &sessions(&[("a", true)]));
        assert!(back.is_empty());
        assert!(!back.away);
    }

    #[test]
    fn the_same_state_twice_asks_for_nothing() {
        let mut pause = PauseMinimized::new(true);
        assert!(pause.on_away(false, &sessions(&[("a", true)])).is_empty());

        pause.on_away(true, &sessions(&[("a", true)]));
        assert!(pause.on_away(true, &sessions(&[("a", true)])).is_empty());
    }

    #[test]
    fn turning_it_off_mid_away_resumes_nothing() {
        let mut pause = PauseMinimized::new(true);
        pause.on_away(true, &sessions(&[("a", true)]));
        pause.set_enabled(false);

        assert!(pause.auto_paused().is_empty());
        let outcome = pause.on_away(false, &sessions(&[("a", false)]));
        assert!(outcome.is_empty());
    }
}
