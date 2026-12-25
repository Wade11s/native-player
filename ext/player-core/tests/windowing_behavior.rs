//! The window behavior machines end to end: the display-sleep matrix, the
//! cursor balance invariant, and `pause_minimized` sequences.
//!
//! These are the issue's acceptance matrices, runnable with no Mac, no window
//! and no libmpv: the platform calls are behind [`PowerAssertions`] and the
//! cursor's AppKit call is left to the caller (`CursorHidePolicy` only answers
//! actions). The one real-machine assertion test lives beside the IOKit code
//! (`src/platform/macos/power.rs`) and the real AppKit path is proven by the
//! native off-screen run.

use std::cell::RefCell;
use std::rc::Rc;

use player_core::windowing::{
    CursorAction, CursorContext, CursorHidePolicy, CursorIdleAction, KeepAwake, KeepAwakeMode,
    PauseMinimized, PowerError, SessionPlayback, keep_awake_mode,
};

/// A recording power backend: ids from 500 up, every call in order.
#[derive(Debug, Clone, Default)]
struct RecordingPower {
    calls: Rc<RefCell<Vec<String>>>,
    next_id: Rc<RefCell<u32>>,
}

impl RecordingPower {
    fn new() -> Self {
        let backend = Self::default();
        *backend.next_id.borrow_mut() = 500;
        backend
    }

    fn calls(&self) -> Vec<String> {
        self.calls.borrow().clone()
    }
}

impl player_core::windowing::PowerAssertions for RecordingPower {
    fn create(&mut self, mode: KeepAwakeMode) -> Result<u32, PowerError> {
        self.calls.borrow_mut().push(format!("create:{}", mode.as_str()));
        let mut next = self.next_id.borrow_mut();
        *next += 1;
        Ok(*next)
    }

    fn release(&mut self, assertion_id: u32) {
        self.calls
            .borrow_mut()
            .push(format!("release:{assertion_id}"));
    }
}

#[test]
fn the_power_matrix_covers_every_combination_and_call_count() {
    let mut combinations = 0;
    let mut holds_screen = 0;
    let mut holds_system = 0;
    let mut holds_nothing = 0;

    for inhibit in [true, false] {
        for playing_count in [0u32, 1, 5] {
            for is_away in [true, false] {
                combinations += 1;

                let expected = match (inhibit, playing_count, is_away) {
                    (false, _, _) | (_, 0, _) => KeepAwakeMode::None,
                    (true, _, true) => KeepAwakeMode::Sleep,
                    (true, _, false) => KeepAwakeMode::Screen,
                };
                assert_eq!(
                    keep_awake_mode(inhibit, playing_count, is_away),
                    expected,
                    "(inhibit {inhibit}, playing {playing_count}, away {is_away})"
                );

                let backend = RecordingPower::new();
                let mut keep_awake = KeepAwake::new(backend.clone());
                keep_awake.set_mode(expected);
                assert_eq!(keep_awake.mode(), expected);

                match expected {
                    KeepAwakeMode::None => {
                        holds_nothing += 1;
                        assert!(backend.calls().is_empty(), "nothing is created");
                        assert_eq!(keep_awake.assertion_id(), None);
                    }
                    KeepAwakeMode::Screen => {
                        holds_screen += 1;
                        assert_eq!(backend.calls(), ["create:screen"]);
                        assert_eq!(keep_awake.assertion_id(), Some(501));
                    }
                    KeepAwakeMode::Sleep => {
                        holds_system += 1;
                        assert_eq!(backend.calls(), ["create:sleep"]);
                        assert_eq!(keep_awake.assertion_id(), Some(501));
                    }
                }

                // Repeating the same mode is free.
                let before = backend.calls();
                for _ in 0..3 {
                    keep_awake.set_mode(expected);
                }
                assert_eq!(backend.calls(), before, "an unchanged mode is free");

                drop(keep_awake);
                let released = backend
                    .calls()
                    .iter()
                    .filter(|call| call.starts_with("release:"))
                    .count();
                assert_eq!(released, usize::from(expected != KeepAwakeMode::None));
            }
        }
    }

    assert_eq!(combinations, 12, "2 settings × 3 counts × 2 window states");
    assert_eq!(holds_screen, 2, "1 and 5 playing in sight");
    assert_eq!(holds_system, 2, "1 and 5 playing away");
    assert_eq!(holds_nothing, 8, "nothing playing, or the setting off");
}

#[test]
fn every_mode_switch_holds_the_new_assertion_before_letting_the_old_go() {
    let modes = [
        KeepAwakeMode::None,
        KeepAwakeMode::Sleep,
        KeepAwakeMode::Screen,
    ];
    let mut switches = 0;

    for from in modes {
        for to in modes {
            let backend = RecordingPower::new();
            let mut keep_awake = KeepAwake::new(backend.clone());
            keep_awake.set_mode(from);
            let created = backend
                .calls()
                .iter()
                .filter(|call| call.starts_with("create:"))
                .count();
            let released_before = backend
                .calls()
                .iter()
                .filter(|call| call.starts_with("release:"))
                .count();

            keep_awake.set_mode(to);
            let calls = backend.calls();
            let new_creates = calls
                .iter()
                .filter(|call| call.starts_with("create:"))
                .count()
                - created;
            let new_releases = calls
                .iter()
                .filter(|call| call.starts_with("release:"))
                .count()
                - released_before;

            if from == to {
                assert_eq!((new_creates, new_releases), (0, 0), "{from:?} → {to:?}");
            } else {
                switches += 1;
                assert_eq!(
                    new_creates,
                    usize::from(to != KeepAwakeMode::None),
                    "{from:?} → {to:?} creates for the new mode"
                );
                assert_eq!(
                    new_releases,
                    usize::from(from != KeepAwakeMode::None),
                    "{from:?} → {to:?} releases the old one"
                );

                // The create, when there is one, comes before the release.
                if new_creates == 1 && new_releases == 1 {
                    let create_at = calls
                        .iter()
                        .rposition(|call| call.starts_with("create:"))
                        .expect("a create");
                    let release_at = calls
                        .iter()
                        .rposition(|call| call.starts_with("release:"))
                        .expect("a release");
                    assert!(
                        create_at < release_at,
                        "{from:?} → {to:?}: no gap, the new one first"
                    );
                }
            }
        }
    }

    assert_eq!(switches, 6, "three modes, six ordered changes");
}

fn context(playing: bool, over_video: bool) -> CursorContext {
    CursorContext {
        playing,
        pointer_over_video: over_video,
        ..CursorContext::default()
    }
}

#[test]
fn every_context_combination_is_balanced_and_never_hides_without_a_playing_video() {
    let booleans = [true, false];
    let mut combinations = 0;
    let mut hid = 0;

    for playing in booleans {
        for over_video in booleans {
            for kept_overlay in booleans {
                for modal in booleans {
                    for away in booleans {
                        for focused in booleans {
                            combinations += 1;

                            let mut policy = CursorHidePolicy::default();
                            policy.set_context(CursorContext {
                                playing,
                                pointer_over_video: over_video,
                                pointer_over_kept_overlay: kept_overlay,
                                modal_open: modal,
                                window_away: away,
                                focused,
                            });

                            let may_hide =
                                playing && over_video && !kept_overlay && !modal && !away && focused;
                            let restarts_timer =
                                playing && over_video && kept_overlay && !modal && !away && focused;

                            if !may_hide {
                                let expected = if restarts_timer {
                                    CursorIdleAction::RestartTimer
                                } else {
                                    CursorIdleAction::Stop
                                };
                                assert_eq!(
                                    policy.on_idle(),
                                    expected,
                                    "(playing {playing}, video {over_video}, kept {kept_overlay}, \
                                     modal {modal}, away {away}, focused {focused})"
                                );
                                assert!(!policy.is_hidden());
                                continue;
                            }

                            hid += 1;
                            assert_ne!(policy.on_idle(), CursorIdleAction::Stop);
                            // Activity always shows it again, once.
                            assert_eq!(policy.on_activity(), CursorAction::Unhide);
                            assert_eq!(policy.on_activity(), CursorAction::None);
                            assert_eq!(policy.hide_calls(), policy.unhide_calls());
                            assert!(!policy.is_hidden());
                        }
                    }
                }
            }
        }
    }

    assert_eq!(combinations, 64, "six booleans");
    assert_eq!(
        hid, 1,
        "exactly one combination hides: playing over the video, focused, no modal, not away"
    );
}

#[test]
fn a_first_failure_style_sequence_never_leaves_the_cursor_hidden() {
    // Hide, lose focus, come back, hide, minimize, restore, hide, quit.
    let mut policy = CursorHidePolicy::default();
    policy.set_context(context(true, true));

    assert_eq!(policy.on_idle(), CursorIdleAction::Hide);
    assert!(policy.is_hidden());
    assert_eq!(
        policy.set_context(CursorContext {
            focused: false,
            ..context(true, true)
        }),
        CursorAction::Unhide
    );
    assert!(!policy.is_hidden());

    // The window has the focus again; activity restarts the timer.
    policy.set_context(context(true, true));
    assert_eq!(policy.on_activity(), CursorAction::None);
    assert_eq!(policy.on_idle(), CursorIdleAction::Hide);
    assert_eq!(
        policy.set_context(CursorContext {
            window_away: true,
            ..context(true, true)
        }),
        CursorAction::Unhide
    );
    assert!(!policy.is_hidden());

    assert_eq!(
        policy.set_context(CursorContext {
            window_away: false,
            focused: true,
            ..context(true, true)
        }),
        CursorAction::None
    );
    assert_eq!(policy.on_idle(), CursorIdleAction::Hide);
    assert_eq!(policy.force_show(), CursorAction::Unhide);

    assert_eq!(policy.hide_calls(), 3);
    assert_eq!(policy.unhide_calls(), 3);
    assert!(!policy.is_hidden());
}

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
fn pause_minimized_sequences_cover_the_acceptance_matrix() {
    // With the setting on: only playing cells pause and only they resume.
    for playing in [
        vec![],
        vec![("a", true)],
        vec![("a", false)],
        vec![("a", true), ("b", false), ("c", true)],
        vec![("a", false), ("b", false)],
    ] {
        let mut pause = PauseMinimized::new(true);
        let away = pause.on_away(true, &sessions(&playing));

        let expected_paused: Vec<String> = playing
            .iter()
            .filter(|(_, is_playing)| *is_playing)
            .map(|(id, _)| (*id).to_owned())
            .collect();
        assert_eq!(away.paused, expected_paused);
        if expected_paused.is_empty() {
            assert!(away.is_empty());
        }

        // The engine paused them; coming back resumes exactly those.
        let paused_states: Vec<(&str, bool)> = playing
            .iter()
            .map(|(id, _)| (*id, false))
            .collect();
        let back = pause.on_away(false, &sessions(&paused_states));
        assert_eq!(back.resumed, expected_paused);
        assert!(pause.auto_paused().is_empty());
    }

    // With `pause_minimized` off: no pause, no resume, ever.
    let mut pause = PauseMinimized::new(false);
    assert!(pause.on_away(true, &sessions(&[("a", true)])).is_empty());
    assert!(pause.on_away(false, &sessions(&[("a", false)])).is_empty());

    // A manual pause while away keeps that cell paused on return.
    let mut pause = PauseMinimized::new(true);
    pause.on_away(true, &sessions(&[("a", true), ("b", true)]));
    pause.on_manual_pause("a");
    let back = pause.on_away(false, &sessions(&[("a", false), ("b", false)]));
    assert_eq!(back.resumed, ["b"]);

    // A closed cell is not resumed.
    let mut pause = PauseMinimized::new(true);
    pause.on_away(true, &sessions(&[("a", true), ("b", true)]));
    let back = pause.on_away(false, &sessions(&[("b", false)]));
    assert_eq!(back.resumed, ["b"]);
}
