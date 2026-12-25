//! A one-shot answer from an AppKit completion handler to an async module
//! function.
//!
//! `NSOpenPanel`/`NSSavePanel` answer through a block that AppKit calls on the
//! main thread once the user closes the panel; the `#[module] pub async fn`
//! that opened it is a task on the engine thread. Between them there must be
//! exactly one wake-up and no blocking call on either thread: the engine task
//! awaits, the main thread completes. [`oneshot`] is that seam — small enough
//! to test in `cargo test` (no AppKit, no executor dependency) and free of the
//! `Send`/`Sync` traps a channel that only ever carries one value would drag
//! in.
//!
//! If the completer is dropped without an answer (the panel was never shown,
//! the main thread task never ran, the app is quitting), the receiver resolves
//! with `T::default()` instead of hanging the task forever: a panel that
//! cannot appear is a cancel, never a stuck UI.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Waker};

/// The state one answer is delivered through.
struct State<T> {
    /// The answer, until the receiver takes it.
    value: Option<T>,
    /// The completer is gone without an answer: resolve with the default.
    closed: bool,
    /// The receiver's waker, once it has polled and is waiting.
    waker: Option<Waker>,
}

/// The waiting side: a future of the answer.
#[must_use = "a receiver does nothing unless awaited"]
pub(crate) struct Receiver<T> {
    shared: Arc<Mutex<State<T>>>,
}

/// The answering side: one value, or nothing (then the default is used).
pub(crate) struct Completer<T> {
    shared: Arc<Mutex<State<T>>>,
}

/// A receiver and the completer that answers it.
pub(crate) fn oneshot<T>() -> (Receiver<T>, Completer<T>) {
    let shared = Arc::new(Mutex::new(State {
        value: None,
        closed: false,
        waker: None,
    }));
    (
        Receiver {
            shared: Arc::clone(&shared),
        },
        Completer { shared },
    )
}

impl<T> Completer<T> {
    /// Delivers `value`, waking the receiver. Later values are ignored: the
    /// first answer is the answer.
    pub(crate) fn complete(&self, value: T) {
        let waker = {
            let mut state = lock(&self.shared);
            let first = state.value.is_none() && !state.closed;
            if first {
                state.value = Some(value);
            }
            if first { state.waker.take() } else { None }
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl<T> Drop for Completer<T> {
    fn drop(&mut self) {
        let waker = {
            let mut state = lock(&self.shared);
            let unanswered = state.value.is_none() && !state.closed;
            if unanswered {
                state.closed = true;
                state.waker.take()
            } else {
                None
            }
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl<T: Default> Future for Receiver<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        let mut state = lock(&self.shared);
        if let Some(value) = state.value.take() {
            return Poll::Ready(value);
        }
        if state.closed {
            return Poll::Ready(T::default());
        }
        // Keep the stored waker when it is the same one (the executor may
        // poll the same future again without a new waker).
        let same_waker = state
            .waker
            .as_ref()
            .is_some_and(|waker| waker.will_wake(cx.waker()));
        if !same_waker {
            state.waker = Some(cx.waker().clone());
        }
        Poll::Pending
    }
}

/// The mutex, ignoring poisoning: a panic in a panel's completion handler
/// must not turn every later panel into a panic of its own.
fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(|error| error.into_inner())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::thread;
    use std::time::Duration;

    use super::*;

    /// A minimal executor: park the thread, wake it with the future's waker.
    /// The standard library's `Wake` is all a test needs.
    struct Unpark(thread::Thread);

    impl std::task::Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }

    fn block_on<T>(future: impl Future<Output = T>) -> T {
        let waker = Waker::from(Arc::new(Unpark(thread::current())));
        let mut cx = Context::from_waker(&waker);
        let mut future = std::pin::pin!(future);
        loop {
            match future.as_mut().poll(&mut cx) {
                Poll::Ready(value) => return value,
                Poll::Pending => thread::park(),
            }
        }
    }

    #[test]
    fn an_answer_before_the_await_is_kept() {
        let (receiver, completer) = oneshot::<Vec<String>>();
        completer.complete(vec!["/a.mp4".to_owned()]);
        assert_eq!(block_on(receiver), ["/a.mp4"]);
    }

    #[test]
    fn an_answer_from_another_thread_wakes_the_receiver() {
        let (receiver, completer) = oneshot::<String>();
        let answering = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            completer.complete("chosen".to_owned());
        });
        assert_eq!(block_on(receiver), "chosen");
        answering.join().expect("the answering thread");
    }

    #[test]
    fn a_dropped_completer_is_a_cancel_not_a_hang() {
        let (receiver, completer) = oneshot::<Vec<String>>();
        drop(completer);
        assert!(block_on(receiver).is_empty());
    }

    #[test]
    fn the_first_answer_wins_and_a_late_completer_drop_is_harmless() {
        let (receiver, completer) = oneshot::<u32>();
        completer.complete(1);
        completer.complete(2);
        drop(completer);
        assert_eq!(block_on(receiver), 1);
    }

    #[test]
    fn dropping_the_receiver_does_not_wake_or_panic() {
        let (receiver, completer) = oneshot::<u32>();
        drop(receiver);
        completer.complete(3);
        drop(completer);
    }
}
