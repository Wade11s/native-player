//! Running the planner's calls through the engine's own session methods.
//!
//! A mirror of `avparams::session_params::apply_to_session`: every call is a
//! typed method on [`PlayerSession`] (which holds the session's lock and
//! checks `is_closing` inside it, ADR `0005`), so the panel never sends a raw
//! command for what the engine already owns:
//!
//! - `set_av_property` / `run_av_command` for the `vf` chain and the
//!   `deinterlace` property (the P2.2 seam, ADR `0013`);
//! - `set_rate`, `play`/`pause`/`stop`, `set_end_action`, `set_loop_range`
//!   and `clear_loop` for the playback tab.
//!
//! Pure planner tests call this with a `FakeMpvBackend` session, so nothing
//! here needs libmpv.

use crate::engine::PlayerSession;

use super::bridge::ViewCommand;

#[cfg(test)]
use crate::playlist::enums::VideoEndAction;

/// Apply the commands in order; stop at the first refusal.
pub fn apply_to_session(session: &PlayerSession, commands: &[ViewCommand]) -> Result<Vec<String>, String> {
    let mut ran = Vec::new();

    for command in commands {
        let outcome = match command {
            ViewCommand::SetProperty { name, value } => {
                session.set_av_property(name, value).map_err(|error| error.to_string())
            }
            ViewCommand::RunCommand(args) => {
                session.run_av_command(args).map_err(|error| error.to_string())
            }
            ViewCommand::Rate(rate) => session.set_rate(*rate).map_err(|error| error.to_string()),
            ViewCommand::Transport("play") => session.play().map_err(|error| error.to_string()),
            ViewCommand::Transport("pause") => session.pause().map_err(|error| error.to_string()),
            ViewCommand::Transport(_) => session.stop().map_err(|error| error.to_string()),
            ViewCommand::EndAction(action) => {
                let engine_action = crate::engine::VideoEndAction::parse(action.as_str())
                    .map_err(|error| error.to_string())?;
                session
                    .set_end_action(engine_action)
                    .map_err(|error| error.to_string())
            }
            ViewCommand::Loop { start_ms, end_ms } => session
                .set_loop_range(*start_ms, *end_ms)
                .map_err(|error| error.to_string()),
            ViewCommand::ClearLoop => session.clear_loop().map_err(|error| error.to_string()),
        };

        match outcome {
            Ok(()) => ran.push(command.describe()),
            Err(error) => return Err(format!("{}: {error}", command.describe())),
        }
    }

    Ok(ran)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{FakeMpvBackend, MediaSource};
    use std::sync::Arc;

    fn session() -> (Arc<FakeMpvBackend>, Arc<PlayerSession>) {
        let backend = FakeMpvBackend::new();
        let session = PlayerSession::open(
            "t".to_owned(),
            MediaSource::local("/tmp/a.mkv").expect("a local path"),
            backend.clone(),
            Arc::new(|| {}),
            false,
        )
        .expect("open");
        (backend, session)
    }

    #[test]
    fn a_rate_change_goes_through_the_sessions_own_clamp() {
        let (_, session) = session();
        let ran = apply_to_session(&session, &[ViewCommand::Rate(50.0)]).expect("applied");
        assert_eq!(ran, vec!["speed 50".to_owned()]);
        // The session holds the clamped rate (12 at most).
        assert_eq!(session.snapshot().rate, 12.0);
    }

    #[test]
    fn the_vf_chain_is_one_property_set() {
        let (backend, session) = session();
        apply_to_session(
            &session,
            &[ViewCommand::RunCommand(vec![
                "vf".to_owned(),
                "set".to_owned(),
                "lavfi=[hflip]".to_owned(),
            ])],
        )
        .expect("applied");
        assert!(
            backend
                .custom_command_calls()
                .iter()
                .any(|args| args.first().map(String::as_str) == Some("vf"))
        );
    }

    #[test]
    fn an_end_action_and_a_loop_reach_the_session() {
        let (_, session) = session();
        apply_to_session(
            &session,
            &[
                ViewCommand::EndAction(VideoEndAction::NextFile),
                ViewCommand::Loop {
                    start_ms: Some(1_000),
                    end_ms: Some(5_000),
                },
            ],
        )
        .expect("applied");
        assert_eq!(session.snapshot().end_action, crate::engine::VideoEndAction::NextFile);
    }
}
