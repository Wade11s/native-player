//! The engine: the module-owned map of cell sessions, and the two snapshots
//! TSX reads.
//!
//! There is exactly one engine per process, in a `OnceLock`
//! ([`super::engine_handle`]), never in a `#[class]` a TSX component owns:
//! component instances die on hot reload, an `mpv_handle` must not
//! (SPEC §5.3). Sessions are keyed by the UUID string Rust creates, so TSX
//! never invents an id it could collide with.
//!
//! Publishing is deliberately two channels (SPEC §5.4.3):
//!
//! - [`EngineRoster`] — the ordered session list with everything that changes
//!   rarely (uri, status, playback state, volume, rate, tracks, error).
//! - [`SessionProgress`] — only the throttled position of each session, so a
//!   playing cell's 5 Hz ticks re-run that cell's time text and scrubber and
//!   nothing else.
//!
//! Both are written by the engine thread only (the pump), and only when their
//! value changed: a session's dirty notification is a counter bump, never a
//! signal write from an mpv thread.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use super::backend::{BackendError, MpvBackend};
use super::model::{MediaSource, SessionError, SessionSnapshot};
use super::queue::EventQueue;
use super::real::RealMpvBackend;
use super::session::{DirtyNotifier, PlayerSession};

/// How a backend is created for a new session: the real libmpv adapter in
/// the app, a fake in Rust tests.
pub type BackendFactory =
    Arc<dyn Fn(&MediaSource) -> Result<Arc<dyn MpvBackend>, BackendError> + Send + Sync>;

/// One session's entry in the roster TSX reads (bridge DTO in
/// [`super::bridge`]).
#[derive(Debug, Clone, PartialEq)]
pub struct EngineRoster {
    /// Bumped on every roster change; lets a debug build prove one publish
    /// per change instead of one per event.
    pub revision: u64,
    /// The engine is shutting down: commands are refused.
    pub shutting_down: bool,
    /// Every session, in id order (the grid orders cells itself).
    pub sessions: Vec<SessionSnapshot>,
}

impl EngineRoster {
    /// An empty roster: what a fresh app shows before the first video.
    pub fn empty() -> Self {
        Self {
            revision: 0,
            shutting_down: false,
            sessions: Vec::new(),
        }
    }
}

/// The throttled position channel: one entry per session, replaced wholesale.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionProgress {
    /// The session's id.
    pub id: String,
    /// The published position in milliseconds (≤ 5 Hz while playing).
    pub position_ms: i64,
    /// The duration in milliseconds.
    pub duration_ms: i64,
    /// Whether the session is playing (a paused position never moves).
    pub playing: bool,
}

/// What the pump wrote last time, so an unchanged snapshot is never re-sent.
#[derive(Debug, Clone, Default)]
struct Published {
    roster: Option<EngineRoster>,
    progress: Option<Vec<SessionProgress>>,
}

/// The pending changes the pump must write.
#[derive(Debug, Clone, Default)]
pub struct Updates {
    /// The roster, when it differs from what TSX last saw.
    pub roster: Option<EngineRoster>,
    /// The positions, when they differ from what TSX last saw.
    pub progress: Option<Vec<SessionProgress>>,
}

/// The per-process playback engine.
pub struct Engine {
    sessions: Mutex<BTreeMap<String, Arc<PlayerSession>>>,
    factory: BackendFactory,
    queue: Arc<EventQueue>,
    published: Mutex<Published>,
    revision: Mutex<u64>,
    shutting_down: AtomicBool,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine")
            .field("sessions", &self.session_count())
            .field("shutting_down", &self.is_shutting_down())
            .finish()
    }
}

impl Engine {
    /// The app's engine: sessions on the real libmpv backend (libmpv itself
    /// is loaded lazily at the first open, SPEC §7.1).
    pub fn new() -> Self {
        Self::with_factory(Arc::new(|source: &MediaSource| {
            RealMpvBackend::open(source).map(|backend| backend as Arc<dyn MpvBackend>)
        }))
    }

    /// An engine on a custom backend factory: how `cargo test` runs the whole
    /// engine over [`super::backend::FakeMpvBackend`], and how a future
    /// benchmark could inject a fixture backend.
    pub fn with_factory(factory: BackendFactory) -> Self {
        Self {
            sessions: Mutex::new(BTreeMap::new()),
            factory,
            queue: EventQueue::new(),
            published: Mutex::new(Published::default()),
            revision: Mutex::new(0),
            shutting_down: AtomicBool::new(false),
        }
    }

    /// The queue a worker notifies and the pump waits on.
    pub fn queue(&self) -> &Arc<EventQueue> {
        &self.queue
    }

    /// How many sessions are open (including ones closing).
    pub fn session_count(&self) -> usize {
        self.sessions().len()
    }

    /// Whether [`Engine::shutdown_nonblocking`] ran.
    pub fn is_shutting_down(&self) -> bool {
        self.shutting_down.load(Ordering::SeqCst)
    }

    /// The ids of the open sessions, in order.
    pub fn session_ids(&self) -> Vec<String> {
        self.sessions().keys().cloned().collect()
    }

    /// One session by id.
    pub fn session(&self, id: &str) -> Result<Arc<PlayerSession>, SessionError> {
        self.sessions()
            .get(id)
            .cloned()
            .ok_or_else(|| SessionError::UnknownSession { id: id.to_owned() })
    }

    /// Open `source` in a new session and return its id.
    ///
    /// The id is a UUID created here, in Rust: TSX never invents one. A
    /// failed open leaves no session behind and has already torn the backend
    /// down.
    pub fn open_session(
        &self,
        source: MediaSource,
        autoplay: bool,
    ) -> Result<String, SessionError> {
        if self.is_shutting_down() {
            return Err(SessionError::ShuttingDown);
        }
        let backend = (self.factory)(&source).map_err(SessionError::Backend)?;
        let id = uuid::Uuid::new_v4().to_string();
        let dirty = self.dirty_notifier();
        let session = PlayerSession::open(id.clone(), source, backend, dirty, autoplay)?;
        if let Some(surface) = session.render_surface() {
            crate::render::sources().register_surface(id.clone(), surface);
        }
        self.sessions().insert(id.clone(), session);
        self.bump_revision();
        self.queue.notify();
        Ok(id)
    }

    /// Close one session: it leaves the roster first, then its backend is shut
    /// down (bounded, SPEC §7.3.5).
    pub fn close_session(&self, id: &str) -> Result<(), SessionError> {
        crate::render::sources().unregister_surface(id);
        let session = self.sessions().remove(id);
        match session {
            Some(session) => {
                session.close();
                self.bump_revision();
                self.queue.notify();
                Ok(())
            }
            None => Err(SessionError::UnknownSession { id: id.to_owned() }),
        }
    }

    /// Close every session, waiting for each bounded teardown: the clean
    /// shutdown of a test or an explicit "close all".
    pub fn close_all(&self) {
        let sessions: Vec<Arc<PlayerSession>> =
            std::mem::take(&mut *self.sessions()).into_values().collect();
        for session in sessions {
            crate::render::sources().unregister_surface(session.id());
            session.close();
        }
        self.bump_revision();
        self.queue.notify();
    }

    /// The quit path (SPEC §7.3.6): flag the engine, mark every session
    /// closing, hand the teardown to one detached thread and return at once.
    ///
    /// It must stay well under NSH's 200 ms quit-listener budget, so nothing
    /// here joins, waits, or calls libmpv synchronously: it locks each session
    /// briefly, wakes its event thread and posts a non-blocking shutdown.
    pub fn shutdown_nonblocking(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
        let sessions: Vec<Arc<PlayerSession>> =
            std::mem::take(&mut *self.sessions()).into_values().collect();
        for session in &sessions {
            crate::render::sources().unregister_surface(session.id());
            session.begin_close_nonblocking();
        }
        if sessions.is_empty() {
            self.queue.notify();
            return;
        }
        self.queue.notify();
        // One detached thread for all of them: it may block in
        // `mpv_terminate_destroy` for as long as libmpv needs, and the app
        // quits without it.
        let spawned = std::thread::Builder::new()
            .name("np-quit-teardown".to_owned())
            .spawn(move || {
                for session in sessions {
                    session.close();
                }
            });
        if let Err(error) = spawned {
            eprintln!("nativeplayer: cannot spawn the quit teardown thread: {error}");
        }
    }

    /// The current roster (no publishing).
    pub fn roster(&self) -> EngineRoster {
        EngineRoster {
            revision: *self.revision.lock().unwrap_or_else(|error| error.into_inner()),
            shutting_down: self.is_shutting_down(),
            sessions: self
                .sessions()
                .values()
                .map(|session| session.snapshot())
                .collect(),
        }
    }

    /// The current throttled positions (no publishing).
    pub fn progress(&self) -> Vec<SessionProgress> {
        self.sessions()
            .values()
            .map(|session| {
                let snapshot = session.snapshot();
                SessionProgress {
                    id: snapshot.id,
                    position_ms: snapshot.position_ms,
                    duration_ms: snapshot.duration_ms,
                    playing: snapshot.playback == super::model::PlaybackState::Playing,
                }
            })
            .collect()
    }

    /// Compute what changed since the last publish and remember it.
    ///
    /// Reaping happens here too: a session whose end action was `close`, or
    /// whose libmpv core shut down, leaves the roster on the next publish
    /// instead of lingering as a dead cell.
    pub fn take_updates(&self) -> Updates {
        self.reap_finished();
        let roster = self.roster();
        let progress = self.progress();
        let mut published = self
            .published
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let roster_changed = published.roster.as_ref() != Some(&roster);
        let progress_changed = published.progress.as_ref() != Some(&progress);
        let updates = Updates {
            roster: roster_changed.then(|| {
                published.roster = Some(roster.clone());
                roster
            }),
            progress: progress_changed.then(|| {
                published.progress = Some(progress.clone());
                progress
            }),
        };
        updates
    }

    /// Drop sessions that asked to be closed (end action `close`, or a dead
    /// libmpv core).
    fn reap_finished(&self) {
        let doomed: Vec<String> = self
            .sessions()
            .iter()
            .filter(|(_, session)| session.wants_close())
            .map(|(id, _)| id.clone())
            .collect();
        for id in doomed {
            crate::render::sources().unregister_surface(&id);
            if let Some(session) = self.sessions().remove(&id) {
                // Close off the engine/JS thread so reaping never stalls UI.
                let _ = std::thread::Builder::new()
                    .name("mpv-reap".to_owned())
                    .spawn(move || session.close());
                self.bump_revision();
            }
        }
    }

    /// The notifier sessions call after releasing their lock.
    fn dirty_notifier(&self) -> DirtyNotifier {
        let queue = Arc::clone(&self.queue);
        Arc::new(move || queue.notify())
    }

    fn bump_revision(&self) {
        let mut revision = self
            .revision
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *revision += 1;
    }

    fn sessions(&self) -> MutexGuard<'_, BTreeMap<String, Arc<PlayerSession>>> {
        self.sessions
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

/// The process-wide engine, created on first use (no libmpv is touched until
/// the first session opens).
pub fn engine_handle() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(Engine::new)
}
