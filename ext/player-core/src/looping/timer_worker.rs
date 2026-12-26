//! The one worker that waits out a [`super::time_ahead::TimeAhead`] timeout.
//!
//! Why a thread and a condition variable rather than a JavaScript timer: the
//! loop's end is a playback event, and a `setTimeout` on the JS thread lands
//! whenever the engine thread gets to it — which is exactly the "up to half a
//! tick past the loop" this issue exists to remove. The scheduler computes the
//! wait, this worker waits it out and then re-checks the mark on the same
//! monotonic clock the scheduler used.
//!
//! Rules, and why each exists:
//!
//! - **One worker per attached session**, started on attach and stopped on
//!   detach or session close. It is a `wait_timeout` sleep, not a spin, and it
//!   holds nothing while waiting.
//! - **A generation number decides what a wake-up means.** Every `arm`, `cancel`
//!   and every new timeout bumps it; a wake-up whose generation moved on does
//!   nothing. That is the race-free way to re-arm: no window where a stale
//!   deadline fires after the scheduler already cancelled it.
//! - **The callback runs on this worker's thread, never on the mpv event
//!   thread.** It re-reads the session's cached position and only *then*
//!   decides, so a cancelled or re-aimed mark never jumps the loop.
//! - **Shutdown wakes the worker immediately** (`Condvar::notify_all`) and
//!   joins it; a worker that is not in a callback returns at once, so a close
//!   and the app's quit path are not delayed by a sleeping timer.
//!
//! Zero new crates: `std::sync::Condvar::wait_timeout` is all it needs.

use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// What the worker shares with its owner. Private: the owner's language is
/// `arm`/`cancel`, never these fields.
struct WorkerState {
    /// The armed timeout; `None` when disarmed.
    armed_ms: Option<u64>,
    /// Bumped by every arm, cancel and stop.
    generation: u64,
    /// Set by `Drop`: the worker returns without firing.
    stopping: bool,
    /// How many timeouts actually fired (a debug and test counter).
    fires: u64,
}

/// A single-shot timer worker owned by one loop scheduler.
///
/// Dropping it stops the worker and joins it; the wait is bounded by the
/// worker's own check, which the drop wakes through the condition variable.
pub struct TimerWorker {
    shared: Arc<(Mutex<WorkerState>, Condvar)>,
    handle: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for TimerWorker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TimerWorker")
            .field("armed_ms", &self.armed_timeout_ms())
            .field("fire_count", &self.fire_count())
            .finish()
    }
}

impl TimerWorker {
    /// Start the worker. `on_fire` runs on it each time an armed timeout
    /// expires; it must not block on the scheduler's own lock without the
    /// scheduler having cancelled first (the scheduler's `fire_timer` is
    /// lock-free in its own right).
    pub fn spawn(name: &str, on_fire: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        let shared = Arc::new((
            Mutex::new(WorkerState {
                armed_ms: None,
                generation: 0,
                stopping: false,
                fires: 0,
            }),
            Condvar::new(),
        ));

        let worker = Arc::clone(&shared);
        let handle = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || run(worker, on_fire))?;

        Ok(Self {
            shared,
            handle: Some(handle),
        })
    }

    /// Arm the timer for `timeout_ms` from now, replacing any earlier deadline.
    pub fn arm(&self, timeout_ms: i64) {
        let (state, wake) = &*self.shared;
        let mut state = state.lock().unwrap_or_else(|error| error.into_inner());
        state.armed_ms = Some(u64::try_from(timeout_ms.max(0)).unwrap_or(u64::MAX));
        state.generation += 1;
        drop(state);
        wake.notify_all();
    }

    /// Disarm: a deadline already reached races this, and the generation
    /// decides which one wins.
    pub fn cancel(&self) {
        let (state, wake) = &*self.shared;
        let mut state = state.lock().unwrap_or_else(|error| error.into_inner());
        state.armed_ms = None;
        state.generation += 1;
        drop(state);
        wake.notify_all();
    }

    /// Whether a deadline is pending.
    pub fn is_armed(&self) -> bool {
        self.lock_state().armed_ms.is_some()
    }

    /// The pending timeout in milliseconds.
    pub fn armed_timeout_ms(&self) -> Option<i64> {
        self.lock_state()
            .armed_ms
            .map(|ms| i64::try_from(ms).unwrap_or(i64::MAX))
    }

    /// How many timeouts fired (never counts a cancelled one).
    pub fn fire_count(&self) -> u64 {
        self.lock_state().fires
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, WorkerState> {
        self.shared
            .0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }
}

impl Drop for TimerWorker {
    /// Stop the worker and join it.
    ///
    /// The join is bounded in practice by the lock-order invariant documented
    /// on `SessionLoop::lock`: the worker's callback is run **outside** this
    /// worker's internal state lock and outside the runtime mutex where it
    /// re-checks a mark, and no runtime-lock holder blocks on libmpv, so
    /// `stopping` is observed at the next loop top or wait return without
    /// waiting on a stalled command. The condvar is notified before the join
    /// so a worker parked on its deadline wakes at once
    /// (`dropping_the_worker_stops_it_promptly` pins < 200 ms).
    fn drop(&mut self) {
        {
            let (state, wake) = &*self.shared;
            let mut state = state.lock().unwrap_or_else(|error| error.into_inner());
            state.stopping = true;
            state.armed_ms = None;
            state.generation += 1;
            drop(state);
            wake.notify_all();
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// The worker loop: wait for an armed deadline, wake on any change, fire once
/// per expiry.
fn run(shared: Arc<(Mutex<WorkerState>, Condvar)>, on_fire: impl Fn()) {
    let (state, wake) = &*shared;

    loop {
        // Wait until something is armed (or we are stopping).
        let (generation, deadline) = {
            let mut state = state.lock().unwrap_or_else(|error| error.into_inner());
            loop {
                if state.stopping {
                    return;
                }
                if let Some(timeout_ms) = state.armed_ms {
                    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
                    break (state.generation, deadline);
                }
                state = wake.wait(state).unwrap_or_else(|error| error.into_inner());
            }
        };

        // Wait out the deadline, re-checking the generation on every wake.
        let mut state = state.lock().unwrap_or_else(|error| error.into_inner());
        loop {
            if state.stopping {
                return;
            }
            if state.generation != generation || state.armed_ms.is_none() {
                // Re-armed or cancelled: whatever was due no longer is.
                break;
            }

            let now = Instant::now();
            if now >= deadline {
                state.armed_ms = None;
                state.fires += 1;
                drop(state);
                // Outside the lock: the callback is the scheduler's business.
                on_fire();
                break;
            }

            let wait = deadline.saturating_duration_since(now);
            state = wake
                .wait_timeout(state, wait)
                .unwrap_or_else(|error| error.into_inner())
                .0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn an_armed_timeout_fires_once_and_disarms() {
        let (fires, fired) = mpsc::channel::<Instant>();
        let worker = TimerWorker::spawn("np-test-timer", move || {
            let _ = fires.send(Instant::now());
        })
        .expect("spawn the timer worker");

        let armed_at = Instant::now();
        worker.arm(30);
        assert!(worker.is_armed());
        assert_eq!(worker.armed_timeout_ms(), Some(30));

        let fired_at = fired
            .recv_timeout(Duration::from_secs(2))
            .expect("the timer fires");
        assert!(fired_at.duration_since(armed_at) >= Duration::from_millis(25));
        assert_eq!(worker.fire_count(), 1);
        assert!(!worker.is_armed(), "a single-shot timer disarms");
        assert!(
            fired.try_recv().is_err(),
            "and never fires a second time by itself"
        );
    }

    #[test]
    fn a_cancelled_timeout_never_fires() {
        let (fires, fired) = mpsc::channel::<()>();
        let worker = TimerWorker::spawn("np-test-timer-cancel", move || {
            let _ = fires.send(());
        })
        .expect("spawn the timer worker");

        worker.arm(200);
        worker.cancel();
        assert!(!worker.is_armed());
        // Longer than the armed timeout, short enough to keep the suite quick.
        assert!(
            fired.recv_timeout(Duration::from_millis(400)).is_err(),
            "a cancelled timer must never call back"
        );
        assert_eq!(worker.fire_count(), 0);
    }

    #[test]
    fn re_arming_wakes_the_worker_and_only_the_last_deadline_fires() {
        // Assert on the monotonic timestamp recorded inside the callback, never on
        // a relative `recv_timeout` window: when a loaded CI runner preempts the
        // test thread after `arm`, a relative negative window starts late and can
        // overlap the second (legitimate) deadline. Deadlines are also spaced far
        // apart (1.5 s vs 2.5 s) so the first timeout is unmistakably distinct.
        let (fires, fired) = mpsc::channel::<Instant>();
        let worker = TimerWorker::spawn("np-test-timer-rearm", move || {
            let _ = fires.send(Instant::now());
        })
        .expect("spawn the timer worker");

        worker.arm(1_500);
        let second_arm_at = Instant::now();
        worker.arm(2_500);
        assert!(worker.is_armed());

        // Generous upper bound for heavily loaded runners; lower bound proves no
        // fire from the earlier 1.5 s deadline (or an un-replaced arm) escaped.
        let fired_at = fired
            .recv_timeout(Duration::from_secs(20))
            .expect("the re-armed deadline fires");
        let after_second_arm = fired_at.saturating_duration_since(second_arm_at);
        assert!(
            after_second_arm >= Duration::from_millis(2_400),
            "fired too soon after re-arm ({after_second_arm:?}) — stale or shortened deadline fired"
        );
        assert_eq!(worker.fire_count(), 1);
        assert!(!worker.is_armed(), "a single-shot timer disarms");
        assert!(fired.try_recv().is_err(), "and never fires a second time");
    }

    #[test]
    fn dropping_the_worker_stops_it_promptly_without_a_fire() {
        let (fires, fired) = mpsc::channel::<()>();
        let worker = TimerWorker::spawn("np-test-timer-drop", move || {
            let _ = fires.send(());
        })
        .expect("spawn the timer worker");
        worker.arm(5_000);

        let started = Instant::now();
        drop(worker);
        let elapsed = started.elapsed();

        assert!(
            elapsed < Duration::from_millis(200),
            "dropping a sleeping timer took {elapsed:?}"
        );
        assert!(
            fired.recv_timeout(Duration::from_millis(100)).is_err(),
            "a dropped worker never calls back"
        );
    }
}
