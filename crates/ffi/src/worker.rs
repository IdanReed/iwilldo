//! A Rust-side effect handler on its own thread (Idid's store worker): one
//! thread owns the handler's state and serves requests in FIFO order; results
//! go back through the [`EffectRouter`](crux_core::effects::EffectRouter) via
//! [`ResolveSink`], which re-routes any follow-up effects.
//!
//! [`Worker::shutdown`] (also run on drop) closes the queue, lets the thread
//! finish every request already queued, and waits for it, so a fresh core on
//! the same files never races the previous one.
//!
//! **Panics never leave a request unresolved.** A panic in the handler's
//! start-up or in an operation is caught and logged, and that request is
//! answered with the handler's error output; the core treats it like any
//! failed operation. What happens next is the worker's [`AfterPanic`] policy:
//! keep serving, or answer every later request with an error too. A panic
//! while delivering a result (in the core's update) is logged and the worker
//! moves on to the next request.

use std::{
    any::Any,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Mutex, MutexGuard, PoisonError, Weak,
        mpsc::{Sender, channel},
    },
    thread::{self, JoinHandle},
};

use crux_core::{Request, capability::Operation, effects::ResolveSink};

use crate::log;

/// What a worker does after its handler panicked on an operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AfterPanic {
    /// Keep serving: for handlers with no state a panic could leave half
    /// updated.
    Continue,
    /// Answer that request and every later one with an error, for good: for
    /// handlers whose state a panic may have left inconsistent (the Store,
    /// mid-transaction). The core then runs unpersisted and shows the error.
    Fail,
}

pub struct Worker<Op: Operation> {
    jobs: Mutex<Option<Sender<Request<Op>>>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl<Op> Worker<Op>
where
    Op: Operation + Send + 'static,
{
    /// Start the thread. `init` runs on it (open files off the caller's
    /// thread); `run` serves each request; `error` makes the answer for a
    /// request the handler couldn't serve because it panicked.
    ///
    /// # Panics
    /// If the OS refuses to spawn a thread.
    pub fn spawn<R, S>(
        name: &str,
        sink: Weak<R>,
        after_panic: AfterPanic,
        init: impl FnOnce() -> S + Send + 'static,
        run: impl Fn(&mut S, &Op) -> Op::Output + Send + 'static,
        error: impl Fn(String) -> Op::Output + Send + 'static,
    ) -> Self
    where
        R: ResolveSink<Op> + Send + Sync + 'static,
    {
        let (jobs, queue) = channel::<Request<Op>>();
        let label = name.to_owned();
        let thread = thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                // `Err`: the handler is unusable and every request fails.
                let mut state = catch_unwind(AssertUnwindSafe(init)).map_err(|payload| {
                    let message = format!("{label} panicked starting up: {}", reason(&*payload));
                    log::error(&message);
                    message
                });
                while let Ok(mut request) = queue.recv() {
                    let mut stop = None;
                    let output = match &mut state {
                        Ok(handler) => {
                            match catch_unwind(AssertUnwindSafe(|| {
                                run(handler, &request.operation)
                            })) {
                                Ok(output) => output,
                                Err(payload) => {
                                    let message =
                                        format!("{label} panicked: {}", reason(&*payload));
                                    log::error(&message);
                                    if after_panic == AfterPanic::Fail {
                                        stop = Some(format!("{label} stopped after: {message}"));
                                    }
                                    error(message)
                                }
                            }
                        }
                        Err(message) => error(message.clone()),
                    };
                    if let Some(message) = stop {
                        state = Err(message);
                    }
                    // While the router is being torn down there is nobody to
                    // tell, but the work above still happened.
                    if let Some(sink) = sink.upgrade() {
                        // `Err` only if this request was already resolved,
                        // which a once-only request never is. A panic here is
                        // the core's (its update runs in `resolve_request`):
                        // log it and keep serving the queue.
                        let resolved = catch_unwind(AssertUnwindSafe(|| {
                            sink.resolve_request(&mut request, output)
                        }));
                        if let Err(payload) = resolved {
                            log::error(&format!(
                                "{label}: delivering a result panicked: {}",
                                reason(&*payload)
                            ));
                        }
                    }
                }
            })
            .expect("failed to spawn a worker thread");
        Worker {
            jobs: Mutex::new(Some(jobs)),
            thread: Mutex::new(Some(thread)),
        }
    }

    /// Queue a request. Never blocks on I/O. Dropped after [`Self::shutdown`].
    pub fn handle(&self, request: Request<Op>) {
        if let Some(jobs) = &*lock(&self.jobs) {
            // Err only once the thread has exited, i.e. during teardown.
            let _ = jobs.send(request);
        }
    }

    /// Stop accepting requests, finish the queued ones, and wait for the
    /// thread (unless called on it). Idempotent.
    ///
    /// Requests resolved meanwhile still route their follow-up effects, so
    /// the shell's `process_effects` must not block on the calling thread.
    pub fn shutdown(&self) {
        drop(lock(&self.jobs).take());
        let thread = lock(&self.thread).take();
        if let Some(thread) = thread
            && thread.thread().id() != thread::current().id()
        {
            let _ = thread.join();
        }
    }
}

impl<Op: Operation> Drop for Worker<Op> {
    fn drop(&mut self) {
        drop(lock(&self.jobs).take());
        if let Some(thread) = lock(&self.thread).take()
            && thread.thread().id() != thread::current().id()
        {
            let _ = thread.join();
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A panic payload's message (`panic!` with a literal or a format string).
fn reason(payload: &(dyn Any + Send)) -> &str {
    payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("(no message)")
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        mpsc::{Receiver, Sender},
    };
    use std::time::Duration;

    use crux_core::{Command, Request, ResolveError};
    use iwilldo_spike_core::{Event, ListId, StoreOperation, StoreResult, TaskRow};

    use super::*;
    use crate::store;

    type Answers<Op> = Receiver<(Op, <Op as Operation>::Output)>;

    /// Records what each request was answered with; panics delivering the
    /// answer to `panic_on` (a core whose update panics).
    struct Recorder<Op: Operation> {
        answers: Mutex<Sender<(Op, Op::Output)>>,
        panic_on: Option<Op>,
    }

    impl<Op> ResolveSink<Op> for Recorder<Op>
    where
        Op: Operation + Clone + PartialEq,
    {
        fn resolve_request(
            &self,
            request: &mut Request<Op>,
            output: Op::Output,
        ) -> Result<(), ResolveError> {
            assert!(
                self.panic_on.as_ref() != Some(&request.operation),
                "the core's update panicked"
            );
            let _ = lock(&self.answers).send((request.operation.clone(), output));
            Ok(())
        }
    }

    fn recorder<Op: Operation>(panic_on: Option<Op>) -> (Arc<Recorder<Op>>, Answers<Op>) {
        let (tx, rx) = channel();
        let sink = Recorder {
            answers: Mutex::new(tx),
            panic_on,
        };
        (Arc::new(sink), rx)
    }

    /// The core's request for `op`.
    fn store_request(op: StoreOperation) -> Request<StoreOperation> {
        let mut command: Command<iwilldo_spike_core::Effect, Event> =
            Command::request_from_shell(op).then_send(|_| Event::ReplicaChanged);
        match command.effects().next().expect("one request") {
            iwilldo_spike_core::Effect::Store(request) => request,
            other => panic!("expected a Store request, got {other:?}"),
        }
    }

    fn put(title: &str) -> StoreOperation {
        StoreOperation::Put {
            rows: vec![TaskRow {
                id: title.to_owned(),
                title: title.to_owned(),
                done: false,
                list: ListId::Inbox,
                ord: 0,
            }],
        }
    }

    /// The next answer; a hang fails the test instead of blocking it.
    fn answer<Op: Operation>(answers: &Answers<Op>) -> (Op, Op::Output) {
        answers
            .recv_timeout(Duration::from_secs(10))
            .expect("the request was never resolved")
    }

    fn is_error(result: &StoreResult, containing: &str) -> bool {
        matches!(result, StoreResult::Error { message } if message.contains(containing))
    }

    #[test]
    fn a_store_panic_fails_that_request_and_every_later_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("iwilldo.db");
        let (sink, answers) = recorder(None);
        let worker = Worker::spawn(
            "test-store",
            Arc::downgrade(&sink),
            AfterPanic::Fail,
            move || store::Store::open(&path),
            // The real handler, except that putting "boom" panics, as a
            // store bug would.
            |db, op: &StoreOperation| match op {
                StoreOperation::Put { rows } if rows.iter().any(|r| r.id == "boom") => {
                    panic!("injected store bug")
                }
                _ => db.execute(op),
            },
            |message| StoreResult::Error { message },
        );
        worker.handle(store_request(put("a")));
        worker.handle(store_request(put("boom")));
        worker.handle(store_request(put("b")));
        worker.handle(store_request(StoreOperation::Load));
        assert_eq!(answer(&answers), (put("a"), StoreResult::Written));
        let (op, result) = answer(&answers);
        assert_eq!(op, put("boom"));
        assert!(is_error(&result, "injected store bug"), "{result:?}");
        // The store is in an unknown state: nothing more reaches it.
        for expected in [put("b"), StoreOperation::Load] {
            let (op, result) = answer(&answers);
            assert_eq!(op, expected);
            assert!(is_error(&result, "stopped after"), "{result:?}");
        }
        worker.shutdown();
    }

    #[test]
    fn a_panic_starting_up_fails_every_request() {
        let (sink, answers) = recorder(None);
        let worker = Worker::spawn(
            "test-store",
            Arc::downgrade(&sink),
            AfterPanic::Continue,
            || -> store::Store { panic!("cannot start") },
            store::Store::execute,
            |message| StoreResult::Error { message },
        );
        worker.handle(store_request(StoreOperation::Load));
        worker.handle(store_request(put("a")));
        for expected in [StoreOperation::Load, put("a")] {
            let (op, result) = answer(&answers);
            assert_eq!(op, expected);
            assert!(is_error(&result, "cannot start"), "{result:?}");
        }
        worker.shutdown();
    }

    #[test]
    fn a_panic_delivering_a_result_does_not_stop_the_worker() {
        let (sink, answers) = recorder(Some(put("boom")));
        let worker = Worker::spawn(
            "test-store",
            Arc::downgrade(&sink),
            AfterPanic::Fail,
            || (),
            |(), _: &StoreOperation| StoreResult::Written,
            |message| StoreResult::Error { message },
        );
        worker.handle(store_request(put("boom")));
        worker.handle(store_request(put("a")));
        assert_eq!(answer(&answers), (put("a"), StoreResult::Written));
        worker.shutdown();
    }

    #[test]
    fn shutdown_finishes_queued_requests_and_is_idempotent() {
        let (sink, answers) = recorder(None);
        let worker = Worker::spawn(
            "test-store",
            Arc::downgrade(&sink),
            AfterPanic::Fail,
            || (),
            |(), _: &StoreOperation| {
                std::thread::sleep(Duration::from_millis(20));
                StoreResult::Written
            },
            |message| StoreResult::Error { message },
        );
        for title in ["a", "b", "c"] {
            worker.handle(store_request(put(title)));
        }
        worker.shutdown();
        worker.shutdown();
        let done: Vec<_> = answers.try_iter().map(|(op, _)| op).collect();
        assert_eq!(done, [put("a"), put("b"), put("c")]);
        // After shutdown, requests are dropped rather than queued.
        worker.handle(store_request(put("late")));
        assert!(answers.recv_timeout(Duration::from_millis(100)).is_err());
    }
}
