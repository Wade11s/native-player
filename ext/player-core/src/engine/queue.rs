//! The one queue between a working thread and NSH's engine thread.
//!
//! Signals are **not** `Send` and `Signal::set` needs an entered reactive
//! graph, so an mpv event thread can never write one (see
//! `nsh-core-0.10.1/src/element/reactive.rs`: the graph is thread-local and a
//! write off the engine thread has nothing to write to). The documented
//! crossing is a task's waker — "wakers may fire on any thread: they wake the
//! engine" (`nsh-core/src/element/task.rs`) — which is exactly what this queue
//! does:
//!
//! - any thread calls [`EventQueue::notify`], which bumps a counter and wakes
//!   the waker a pending [`EventWait`] left behind;
//! - the engine thread awaits [`EventWait`] (inside the `async fn pump` the
//!   TSX store drives), then rebuilds the session roster and writes the two
//!   globals it exposed to TSX.
//!
//! Tokens are coalesced: `notify` is a counter, so 500 mpv events between two
//! pumps are one wake-up and one publish, never 500 signal writes. That is the
//! other half of the 200 ms position throttle in
//! [`super::session::PlayerSession`]: the session decides *what* changed, this
//! queue bounds *how often* the engine thread is woken.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

/// The shared counter and the waker of the pump waiting on it.
#[derive(Debug, Default)]
struct QueueState {
    pending: usize,
    waker: Option<Waker>,
}

/// A coalescing "something changed" queue safe to notify from any thread.
#[derive(Debug, Default)]
pub struct EventQueue {
    state: Mutex<QueueState>,
}

impl EventQueue {
    /// A queue, shared between the engine and its workers.
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Tell the engine thread that state changed. Callable from any thread,
    /// never blocks on the engine, and safe to call after the engine thread
    /// stopped waiting (the token then waits for the next [`EventWait`]).
    pub fn notify(&self) {
        let waker = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            state.pending = state.pending.saturating_add(1);
            // Taken out of the state before waking: `wake` runs engine code,
            // and holding our lock across it would invite a deadlock.
            state.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// How many tokens are waiting (never consumed by a poll that found none).
    pub fn pending(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .pending
    }

    /// Wait for the next change. The returned future resolves with the number
    /// of coalesced tokens it consumed.
    ///
    /// This future is `!Send` in spirit: it is awaited on the engine thread
    /// only. Firing its waker from another thread is the supported crossing.
    pub fn wait(&self) -> EventWait<'_> {
        EventWait { queue: self }
    }
}

/// The future [`EventQueue::wait`] returns.
pub struct EventWait<'a> {
    queue: &'a EventQueue,
}

impl Future for EventWait<'_> {
    type Output = usize;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<usize> {
        let mut state = self
            .queue
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if state.pending > 0 {
            let tokens = state.pending;
            state.pending = 0;
            return Poll::Ready(tokens);
        }
        // A wake between the check above and this store would be lost, so the
        // waker is stored under the same lock `notify` takes.
        state.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Wake, Waker};
    use std::time::Duration;

    /// A waker that only counts wakes: enough to prove the crossing without an
    /// NSH engine.
    #[derive(Default)]
    struct CountingWaker(AtomicUsize);

    impl Wake for CountingWaker {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn counting_waker() -> (Arc<CountingWaker>, Waker) {
        let counter = Arc::new(CountingWaker::default());
        let waker = Waker::from(Arc::clone(&counter));
        (counter, waker)
    }

    #[test]
    fn tokens_coalesce_into_one_ready_poll() {
        let queue = EventQueue::new();
        for _ in 0..500 {
            queue.notify();
        }
        assert_eq!(queue.pending(), 500);
        let mut wait = Box::pin(queue.wait());
        let (_counter, waker) = counting_waker();
        let polled = wait.as_mut().poll(&mut Context::from_waker(&waker));
        assert_eq!(polled, Poll::Ready(500));
        assert_eq!(queue.pending(), 0);
    }

    #[test]
    fn a_notification_from_another_thread_wakes_the_waiter() {
        let queue = EventQueue::new();
        let (counter, waker) = counting_waker();
        // Prime the waiter: nothing pending, so it parks its waker.
        {
            let mut wait = Box::pin(queue.wait());
            let polled = wait.as_mut().poll(&mut Context::from_waker(&waker));
            assert!(polled.is_pending());
        }
        // The other thread: the event thread's role.
        let notifier = Arc::clone(&queue);
        let thread = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(5));
            notifier.notify();
        });
        thread.join().expect("the notifying thread");
        assert_eq!(counter.0.load(Ordering::SeqCst), 1, "the waiter was woken");
        // And the token is there for the next poll.
        let mut wait = Box::pin(queue.wait());
        let polled = wait.as_mut().poll(&mut Context::from_waker(&waker));
        assert_eq!(polled, Poll::Ready(1));
    }

    #[test]
    fn a_wake_with_no_waiter_is_kept_for_the_next_one() {
        let queue = EventQueue::new();
        queue.notify();
        let (_counter, waker) = counting_waker();
        let mut wait = Box::pin(queue.wait());
        assert_eq!(
            wait.as_mut().poll(&mut Context::from_waker(&waker)),
            Poll::Ready(1)
        );
    }
}
