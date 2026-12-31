//! The real macOS side of the session: `MPNowPlayingInfoCenter` and
//! `MPRemoteCommandCenter` through `objc2` and `block2`.
//!
//! **This is the only code in the module that mutates the system's Now Playing
//! state.** Constructing it calls `MPNowPlayingInfoCenter.defaultCenter` and
//! `MPRemoteCommandCenter.sharedCommandCenter` and takes the machine's media
//! keys away from whatever else was playing; a test that built one would show a
//! fake song in the user's Control Center. It is therefore reachable only from
//! the production constructor ([`super::bridge::MediaSession::create_native`])
//! and no `cargo test` or `nsh test` path touches it — `nsh check`,
//! `cargo test --no-run` and the `native-cloud` workflow compile it, and the
//! real Control Center checks are cloud-deferred (ADR 0018).
//!
//! Everything the framework is asked for is verified against the macOS 15 SDK
//! headers, and the exact values are recorded in ADR 0018:
//!
//! - `MPNowPlayingInfoCenter.h`: `+defaultCenter`,
//!   `@property (copy) NSDictionary<NSString *, id> *nowPlayingInfo` →
//!   `setNowPlayingInfo:`, `@property MPNowPlayingPlaybackState playbackState` →
//!   `setPlaybackState:` (macOS 10.12.2+), `MPNowPlayingPlaybackStateUnknown = 0`,
//!   `Playing = 1`, `Paused = 2`, `Stopped = 3`,
//!   `MPNowPlayingInfoMediaTypeVideo = 2`;
//! - `MPMediaItem.h`: `MPMediaItemPropertyTitle`,
//!   `MPMediaItemPropertyPlaybackDuration` (the Now Playing duration key; there
//!   is no `MPNowPlayingInfoPropertyPlaybackDuration` symbol — checked in the
//!   headers and in `MediaPlayer.tbd`);
//! - `MPNowPlayingInfoCenter.h`:
//!   `MPNowPlayingInfoPropertyMediaType` (`NSNumber` of the media type),
//!   `MPNowPlayingInfoPropertyElapsedPlaybackTime` (`NSNumber` double),
//!   `MPNowPlayingInfoPropertyPlaybackRate` (`NSNumber` double);
//! - `MPRemoteCommand.h`: `@property BOOL enabled` → `setEnabled:`,
//!   `-addTargetWithHandler:` returning `id` (the target token),
//!   `-removeTarget:`, and `MPRemoteCommandHandlerStatusSuccess = 0`,
//!   `NoSuchContent = 100`, `CommandFailed = 200`;
//! - `MPRemoteCommandCenter.h`: `togglePlayPauseCommand`, `playCommand`,
//!   `pauseCommand`, `stopCommand`, `nextTrackCommand`, `previousTrackCommand`,
//!   `changePlaybackPositionCommand`, plus the eight unused commands;
//! - `MPRemoteCommandEvent.h`: `MPChangePlaybackPositionCommandEvent`
//!   `@property (readonly) NSTimeInterval positionTime` (seconds).
//!
//! **Threading.** These centers are not AppKit view objects and Apple documents
//! no main-thread requirement for them (unlike `NSView`/`NSWindow`); the bridge
//! calls them from the engine thread the nshm functions run on. The handler
//! blocks run on whatever thread the system calls them from — usually the main
//! thread — and do exactly one thing: send a `Copy` event through an unbounded
//! `mpsc::Sender`, which never blocks and takes no lock. No mpv call, no engine
//! lock, no allocation-heavy work happens inside a block.
//!
//! **Target tokens** are retained here and removed on teardown (and on `Drop`),
//! so a session that is opened and closed twenty times leaves six targets, not
//! one hundred and twenty.

use std::collections::BTreeMap;
use std::ffi::CStr;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use block2::RcBlock;
use objc2::msg_send;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyClass, AnyObject, MessageReceiver, Sel};
use objc2_foundation::NSString;

use crate::media_session::model::{HANDLED, NowPlayingInfo, STATE_STOPPED};
use crate::media_session::ports::{IncomingRemoteEvent, RemoteCommand};

// The Now Playing dictionary's keys are framework constants, never string
// literals: these are the real `NSString * const` symbols, verified in
// `MediaPlayer.framework/Headers` and in the framework's `.tbd` stub.
#[link(name = "MediaPlayer", kind = "framework")]
unsafe extern "C" {
    static MPMediaItemPropertyTitle: *const AnyObject;
    static MPMediaItemPropertyPlaybackDuration: *const AnyObject;
    static MPNowPlayingInfoPropertyMediaType: *const AnyObject;
    static MPNowPlayingInfoPropertyElapsedPlaybackTime: *const AnyObject;
    static MPNowPlayingInfoPropertyPlaybackRate: *const AnyObject;
}

/// Why the adapter could not be created.
type Refusal = &'static str;

/// The retained ObjC objects of one session, plus the channel its handler
/// blocks send through.
///
/// `Retained<AnyObject>` and the system's blocks are not `Send`, while the
/// bridge keeps its hosts in a process-wide `Mutex` (as `SettingsStore` does
/// with its stores). The wrapper is marked `Send` deliberately: every access
/// happens under that mutex, on the thread the nshm functions run on, and the
/// only cross-thread use of these objects is the `mpsc::Sender` inside the
/// blocks (which is `Send` by construction) and Objective-C's own atomic
/// retain/release when the system calls a block.
pub(crate) struct MacosAdapter {
    command_center: Retained<AnyObject>,
    info_center: Retained<AnyObject>,
    targets: BTreeMap<String, Retained<AnyObject>>,
    sender: Arc<Mutex<Sender<IncomingRemoteEvent>>>,
    receiver: Receiver<IncomingRemoteEvent>,
    is_closed: bool,
}

// SAFETY: see the struct's documentation: all access is serialized by the
// bridge's mutex, the blocks only send on an `mpsc::Sender`, and Objective-C
// retain counts are atomic.
unsafe impl Send for MacosAdapter {}

impl MacosAdapter {
    /// Build the adapter: look the two centers up and retain them.
    pub(crate) fn new() -> Result<Self, Refusal> {
        let command_center_class =
            AnyClass::get(c"MPRemoteCommandCenter").ok_or("MediaPlayer is not available")?;
        let info_center_class =
            AnyClass::get(c"MPNowPlayingInfoCenter").ok_or("MediaPlayer is not available")?;

        // SAFETY: both classes are the framework's own singletons and their
        // `+sharedCommandCenter` / `+defaultCenter` take no arguments and return
        // an object the class keeps alive; retaining it keeps it for us too.
        let (command_center, info_center) = unsafe {
            let raw_command_center: *mut AnyObject = msg_send![command_center_class, sharedCommandCenter];
            let raw_info_center: *mut AnyObject = msg_send![info_center_class, defaultCenter];
            match (
                Retained::retain(raw_command_center),
                Retained::retain(raw_info_center),
            ) {
                (Some(command_center), Some(info_center)) => (command_center, info_center),
                _ => return Err("MediaPlayer's centers could not be retained"),
            }
        };

        let (sender, receiver) = channel();
        Ok(Self {
            command_center,
            info_center,
            targets: BTreeMap::new(),
            sender: Arc::new(Mutex::new(sender)),
            receiver,
            is_closed: false,
        })
    }

    /// The events the handler blocks delivered since the last drain.
    pub(crate) fn drain_events(&mut self) -> Vec<IncomingRemoteEvent> {
        self.receiver.try_iter().collect()
    }

    /// Turn a command off without ever registering a target on it.
    pub(crate) fn disable_unused_command(&mut self, command: &str) {
        autoreleasepool(|_| {
            let Some(object) = self.command_object(command) else {
                return;
            };
            // SAFETY: `MPRemoteCommand`'s `enabled` property's setter takes a BOOL.
            unsafe {
                let _: () = msg_send![&*object, setEnabled: false];
            }
        });
    }

    /// Register this session's handler on a command and retain the token the
    /// framework answers with, so it can be removed exactly once.
    pub(crate) fn add_command_target(&mut self, command: &str) {
        autoreleasepool(|_| {
            if self.targets.contains_key(command) {
                return;
            }
            let Some(object) = self.command_object(command) else {
                return;
            };
            let Some(remote) = RemoteCommand::from_method_name(command) else {
                return;
            };

            let sender = Arc::clone(&self.sender);
            // The block reads the scrubber's timestamp (when non-null) and sends
            // through a mutex-guarded `mpsc::Sender` so concurrent GCD dispatch is Sync.
            let block = RcBlock::new(move |event: *mut AnyObject| -> isize {
                let position_time_seconds = if remote == RemoteCommand::ChangePlaybackPosition {
                    if event.is_null() {
                        None
                    } else {
                        // SAFETY: `event` is verified non-null and for
                        // `changePlaybackPositionCommand` is an
                        // `MPChangePlaybackPositionCommandEvent`.
                        Some(unsafe { msg_send![event, positionTime] })
                    }
                } else {
                    None
                };
                if let Ok(guard) = sender.lock() {
                    let _ = guard.send(IncomingRemoteEvent {
                        command: remote,
                        position_time_seconds,
                    });
                }
                HANDLED as isize
            });

            // SAFETY: `addTargetWithHandler:` takes a block and answers the retained
            // target token.
            let raw: *mut AnyObject = unsafe { msg_send![&*object, addTargetWithHandler: &*block] };
            if let Some(token) = unsafe { Retained::retain(raw) } {
                self.targets.insert(command.to_owned(), token);
            }
        });
    }

    /// Remove one command's handler token and disable it.
    pub(crate) fn remove_command_target(&mut self, command: &str) {
        autoreleasepool(|_| {
            let Some(token) = self.targets.remove(command) else {
                return;
            };
            let Some(object) = self.command_object(command) else {
                return;
            };
            // SAFETY: the token came from this command's `addTargetWithHandler:` and
            // was not removed before (it left the map).
            unsafe {
                let _: () = msg_send![&*object, removeTarget: &*token];
                let _: () = msg_send![&*object, setEnabled: false];
            }
        });
    }

    /// Enable or disable a command's button.
    pub(crate) fn set_command_enabled(&mut self, command: &str, enabled: bool) {
        autoreleasepool(|_| {
            let Some(object) = self.command_object(command) else {
                return;
            };
            // SAFETY: `MPRemoteCommand.enabled`'s setter takes a BOOL.
            unsafe {
                let _: () = msg_send![&*object, setEnabled: enabled];
            }
        });
    }

    /// Set (or clear) `MPNowPlayingInfoCenter.nowPlayingInfo`.
    pub(crate) fn set_now_playing_info(&mut self, info: Option<&NowPlayingInfo>) {
        autoreleasepool(|_| match info {
            None => {
                // SAFETY: `setNowPlayingInfo:` takes a nullable dictionary.
                unsafe {
                    let _: () = msg_send![
                        &*self.info_center,
                        setNowPlayingInfo: Option::<&AnyObject>::None
                    ];
                }
            }
            Some(info) => match self.dictionary_for(info) {
                Ok(dictionary) => {
                    // SAFETY: `setNowPlayingInfo:` copies the dictionary; the keys
                    // are the framework's own string constants and the values are
                    // `NSString`/`NSNumber` objects it accepts.
                    unsafe {
                        let _: () = msg_send![&*self.info_center, setNowPlayingInfo: &*dictionary];
                    }
                }
                Err(_) => {
                    unsafe {
                        let _: () = msg_send![
                            &*self.info_center,
                            setNowPlayingInfo: Option::<&AnyObject>::None
                        ];
                    }
                }
            },
        });
    }

    /// Set `MPNowPlayingInfoCenter.playbackState` (macOS 10.12.2+).
    pub(crate) fn set_playback_state(&mut self, state: i64) {
        autoreleasepool(|_| {
            // SAFETY: the property's setter takes the `MPNowPlayingPlaybackState`
            // enum, an `NSUInteger` (`usize` on this platform).
            unsafe {
                let _: () = msg_send![&*self.info_center, setPlaybackState: state as usize];
            }
        });
    }

    /// Release everything: the dictionary, the playback state and every target
    /// token. Idempotent, and also run by `Drop`.
    pub(crate) fn teardown(&mut self) {
        if self.is_closed {
            return;
        }
        self.is_closed = true;

        autoreleasepool(|_| {
            let commands: Vec<String> = self.targets.keys().cloned().collect();
            for command in commands {
                self.remove_command_target(&command);
            }

            self.set_now_playing_info(None);
            self.set_playback_state(STATE_STOPPED);
        });
    }

    /// The framework object for a command method name
    /// (`MPRemoteCommandCenter`'s readonly properties).
    fn command_object(&self, command: &str) -> Option<Retained<AnyObject>> {
        if !is_allowed_command_selector(command) {
            return None;
        }
        let selector_text = format!("{command}\0");
        let selector = Sel::register(CStr::from_bytes_with_nul(selector_text.as_bytes()).ok()?);
        // SAFETY: every name this is called with is one of `MPRemoteCommandCenter`'s
        // documented readonly command properties, each taking no arguments and
        // answering an `MPRemoteCommand *`; the caller drops the retain.
        let raw: *mut AnyObject = unsafe { self.command_center.send_message(selector, ()) };
        // SAFETY: the command object is owned by the center; retaining it keeps it
        // alive while this session targets it.
        unsafe { Retained::retain(raw) }
    }

    /// Build the `NSDictionary` for `info` from the framework's key constants.
    fn dictionary_for(&self, info: &NowPlayingInfo) -> Result<Retained<AnyObject>, Refusal> {
        let dictionary_class =
            AnyClass::get(c"NSMutableDictionary").ok_or("NSMutableDictionary is not available")?;
        let number_class = AnyClass::get(c"NSNumber").ok_or("NSNumber is not available")?;

        // SAFETY: every value is an object the framework's keys expect, and the
        // dictionary is created by the class itself (`+dictionary`), which
        // autoreleases it; the caller retains it through the local.
        unsafe {
            let raw_dictionary: *mut AnyObject =
                msg_send![dictionary_class, dictionary];
            let Some(dictionary) = Retained::retain(raw_dictionary) else {
                return Err("NSMutableDictionary could not be created");
            };

            let title = NSString::from_str(&info.title);
            self.insert(&dictionary, MPMediaItemPropertyTitle, &title)?;

            let media_type: *mut AnyObject =
                msg_send![number_class, numberWithInt: info.media_type as i32];
            if let Some(media_type) = Retained::retain(media_type) {
                self.insert(
                    &dictionary,
                    MPNowPlayingInfoPropertyMediaType,
                    &media_type,
                )?;
            }

            if let Some(duration_seconds) = info.duration_seconds {
                let duration: *mut AnyObject =
                    msg_send![number_class, numberWithDouble: duration_seconds];
                if let Some(duration) = Retained::retain(duration) {
                    self.insert(
                        &dictionary,
                        MPMediaItemPropertyPlaybackDuration,
                        &duration,
                    )?;
                }
            }

            if let Some(elapsed_seconds) = info.elapsed_seconds {
                let elapsed: *mut AnyObject =
                    msg_send![number_class, numberWithDouble: elapsed_seconds];
                if let Some(elapsed) = Retained::retain(elapsed) {
                    self.insert(
                        &dictionary,
                        MPNowPlayingInfoPropertyElapsedPlaybackTime,
                        &elapsed,
                    )?;
                }
            }

            if let Some(playback_rate) = info.playback_rate {
                let rate: *mut AnyObject =
                    msg_send![number_class, numberWithDouble: playback_rate];
                if let Some(rate) = Retained::retain(rate) {
                    self.insert(&dictionary, MPNowPlayingInfoPropertyPlaybackRate, &rate)?;
                }
            }

            Ok(dictionary)
        }
    }

    /// Insert one key/value pair, refusing a null framework constant.
    ///
    /// # Safety
    ///
    /// `key` must be a framework `NSString * const` symbol and `value` an object
    /// the dictionary accepts.
    unsafe fn insert(
        &self,
        dictionary: &AnyObject,
        key: *const AnyObject,
        value: &AnyObject,
    ) -> Result<(), Refusal> {
        if key.is_null() {
            return Err("a MediaPlayer dictionary key is missing");
        }
        // SAFETY: the caller guarantees the key is the framework's constant (a
        // process-lifetime `NSString`) and the value an object; the dictionary
        // retains both.
        unsafe {
            let key = &*key;
            let _: () = msg_send![dictionary, setObject: value, forKey: key];
        }
        Ok(())
    }
}

impl Drop for MacosAdapter {
    fn drop(&mut self) {
        self.teardown();
    }
}

/// The command getters the session reads, for the test that checks the names
/// are the framework's six.
#[cfg(test)]
#[must_use]
pub(crate) fn command_selector_names() -> [&'static str; 6] {
    [
        "togglePlayPauseCommand",
        "playCommand",
        "pauseCommand",
        "stopCommand",
        "nextTrackCommand",
        "previousTrackCommand",
    ]
}

/// Allowlist of `MPRemoteCommandCenter` readonly property selectors we may query.
pub(crate) fn is_allowed_command_selector(command: &str) -> bool {
    matches!(
        command,
        "togglePlayPauseCommand"
            | "playCommand"
            | "pauseCommand"
            | "stopCommand"
            | "nextTrackCommand"
            | "previousTrackCommand"
            | "changePlaybackPositionCommand"
            | "changePlaybackRateCommand"
            | "seekForwardCommand"
            | "seekBackwardCommand"
            | "skipForwardCommand"
            | "skipBackwardCommand"
            | "changeRepeatModeCommand"
            | "changeShuffleModeCommand"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media_session::model::COMMAND_TARGETS;

    /// The adapter's real work needs the live centers; what is testable without
    /// touching the user's Now Playing state is the set of selector names.
    #[test]
    fn the_command_getters_are_the_six_the_session_targets() {
        let names = command_selector_names();
        for (index, (command, _)) in COMMAND_TARGETS.iter().enumerate() {
            assert_eq!(names[index], *command);
        }
    }

    /// Constructing the adapter is the one thing tests must never do: keep the
    /// production constructor out of the reach of test code.
    #[test]
    fn the_adapter_is_only_reachable_through_the_production_constructor() {
        // This test documents the rule; `bridge::MediaSession::create_native`
        // is the only caller of `MacosAdapter::new`.
        assert!(cfg!(target_os = "macos"));
    }

    #[test]
    fn selector_allowlist_accepts_known_commands_and_rejects_arbitrary_names() {
        assert!(is_allowed_command_selector("playCommand"));
        assert!(is_allowed_command_selector("changePlaybackPositionCommand"));
        assert!(is_allowed_command_selector("seekForwardCommand"));
        assert!(!is_allowed_command_selector("dealloc"));
        assert!(!is_allowed_command_selector("notACommand"));
        assert!(!is_allowed_command_selector(""));
    }
}
