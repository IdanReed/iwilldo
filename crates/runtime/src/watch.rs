//! The shared-replica watcher.
//!
//! inotify (via `notify`) on the replica's directory says *something*
//! touched `replica.db*`; the store worker then asks SQLite (`PRAGMA
//! data_version`) whether another connection committed. A commit writes the
//! WAL file before it publishes the new WAL index in shared memory (which
//! inotify can't see), so a check right at the event can be too early: each
//! event schedules a short burst of re-checks. A slow fallback poll covers a
//! watcher that couldn't start or missed an event. On Windows it is what
//! notices a program that keeps the replica open: NTFS reported none of its
//! commits.

use std::{
    ffi::OsString,
    path::Path,
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

use notify::{RecommendedWatcher, RecursiveMode, Watcher};

/// Re-check delays after the most recent filesystem event.
pub const RECHECKS: [Duration; 3] = [
    Duration::from_millis(25),
    Duration::from_millis(150),
    Duration::from_millis(600),
];
/// The fallback poll interval when nothing is happening.
#[cfg(not(windows))]
pub const FALLBACK_POLL: Duration = Duration::from_secs(5);
/// The fallback poll interval when nothing is happening. Short on Windows,
/// where it bounds how late a commit is seen. Measured on Windows Server
/// 2025 (the test below): a writer that closes the replica is reported, and
/// noticed within 0.4 ms of its commit; one that keeps it open is never
/// reported, and noticed by this poll 30 to 470 ms after. The check is one
/// SQLite pragma.
#[cfg(windows)]
pub const FALLBACK_POLL: Duration = Duration::from_millis(500);

/// Keeps the inotify watch and the timer thread alive; dropping it stops
/// both.
pub struct ReplicaWatcher {
    _watcher: Option<RecommendedWatcher>,
    _stop: mpsc::Sender<Tick>,
    /// Why inotify isn't running, if it isn't (the fallback poll still is).
    pub degraded: Option<String>,
}

enum Tick {
    Event,
}

/// Watches `replica`'s directory and calls `check` whenever a foreign commit
/// may have happened.
///
/// # Panics
/// If the timer thread can't be spawned.
pub fn watch(replica: &Path, check: impl Fn() + Send + 'static) -> ReplicaWatcher {
    let (tx, rx) = mpsc::channel::<Tick>();
    let prefix: OsString = replica
        .file_name()
        .map_or_else(|| "replica.db".into(), ToOwned::to_owned);
    let dir = replica
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .to_path_buf();

    let events = tx.clone();
    let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        let Ok(event) = res else { return };
        // Windows drops notifications it has no room for and says only that
        // it did: any file may have changed.
        let dropped = cfg!(windows) && event.need_rescan();
        let ours = dropped
            || event.paths.iter().any(|p| {
                p.file_name()
                    .is_some_and(|n| n.as_encoded_bytes().starts_with(prefix.as_encoded_bytes()))
            });
        // Reads (our own checks included) report access events; skipping
        // them keeps a check from triggering the next one.
        if ours && (!event.kind.is_access() || is_close_write(&event)) {
            let _ = events.send(Tick::Event);
        }
    })
    .and_then(|mut w| w.watch(&dir, RecursiveMode::NonRecursive).map(|()| w));
    let (watcher, degraded) = match watcher {
        Ok(w) => (Some(w), None),
        Err(e) => (
            None,
            Some(format!(
                "inotify unavailable ({e}); polling every {FALLBACK_POLL:?}"
            )),
        ),
    };

    thread::Builder::new()
        .name("iwilldo-watch".into())
        .spawn(move || timer(&rx, &check))
        .expect("spawn the replica watcher thread");

    ReplicaWatcher {
        _watcher: watcher,
        _stop: tx,
        degraded,
    }
}

fn is_close_write(event: &notify::Event) -> bool {
    matches!(
        event.kind,
        notify::EventKind::Access(notify::event::AccessKind::Close(
            notify::event::AccessMode::Write
        ))
    )
}

/// Turns filesystem events into checks: one now, then [`RECHECKS`] after the
/// latest event, else one every [`FALLBACK_POLL`]. Ends when the
/// [`ReplicaWatcher`] (the last sender) is dropped.
fn timer(rx: &mpsc::Receiver<Tick>, check: &dyn Fn()) {
    let mut due: Vec<Instant> = Vec::new();
    loop {
        let now = Instant::now();
        let timeout = due
            .first()
            .map_or(FALLBACK_POLL, |t| t.saturating_duration_since(now));
        match rx.recv_timeout(timeout) {
            Ok(Tick::Event) => {
                check();
                let now = Instant::now();
                due = RECHECKS.iter().map(|d| now + *d).collect();
            }
            Err(RecvTimeoutError::Timeout) => {
                check();
                let now = Instant::now();
                due.retain(|t| *t > now);
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use iwilldo_core::{Event, event::PlatformKind};

    use super::*;
    use crate::{
        Options, Runtime, dev::seed_local_space, paths::Profile, session::SessionStorage,
        store::StoreHandler,
    };

    /// Both ways another program writes: the TUI keeps the replica open, and
    /// `iwilldo add` closes it at once. Windows reports only the second, so
    /// the output says what was reported when.
    #[test]
    fn a_commit_is_noticed_within_a_second_whether_or_not_the_writer_closes() {
        const COMMITS: usize = 5;
        let dir = tempfile::tempdir().unwrap();
        let replica = dir.path().join("replica.db");
        seed_local_space(&replica, "Personal").unwrap();

        let start = Instant::now();
        let raw: Arc<Mutex<Vec<(Duration, String)>>> = Arc::default();
        let log = Arc::clone(&raw);
        let mut events = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            let what = match res {
                Ok(e) if e.kind.is_access() && !is_close_write(&e) => return,
                Ok(e) => {
                    let name = e.paths.first().and_then(|p| p.file_name());
                    format!("{:?} {name:?}", e.kind)
                }
                Err(e) => format!("error {e}"),
            };
            log.lock().unwrap().push((start.elapsed(), what));
        })
        .unwrap();
        events
            .watch(dir.path(), RecursiveMode::NonRecursive)
            .unwrap();

        let (tx, rx) = mpsc::channel();
        let store = Mutex::new(StoreHandler::open(&replica, dir.path()));
        let watcher = watch(&replica, move || {
            if store.lock().unwrap().foreign_commit() {
                let _ = tx.send(start.elapsed());
            }
        });
        assert_eq!(watcher.degraded, None);

        let writer = || {
            let mut options = Options::new(Profile::at_replica(&replica), PlatformKind::Tui);
            options.auth.storage = SessionStorage::memory(None);
            options.watch = false;
            let runtime = Runtime::start(options, |_| {}).unwrap();
            runtime.start_core();
            runtime.flush();
            runtime
        };
        for closes in [false, true] {
            let mut open = Some(writer());
            for commit in 0..COMMITS {
                let runtime = open.take().unwrap_or_else(writer);
                // Past the re-checks of the last event, at no fixed point
                // of the fallback poll.
                thread::sleep(Duration::from_millis(700 + 90 * commit as u64));
                while rx.try_recv().is_ok() {}
                raw.lock().unwrap().clear();
                let began = start.elapsed();
                runtime.send(Event::Capture {
                    text: format!("{closes} {commit}"),
                });
                runtime.flush_store();
                let committed = start.elapsed();
                if closes {
                    drop(runtime);
                } else {
                    open = Some(runtime);
                }
                let seen = rx.recv_timeout(Duration::from_secs(1)).unwrap_or_else(|_| {
                    panic!(
                        "closes {closes}, commit {commit}: not noticed; reported: {:?}",
                        raw.lock().unwrap()
                    )
                });
                let reported: Vec<String> = raw
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|(at, what)| format!("{what} +{:?}", at.saturating_sub(began)))
                    .collect();
                eprintln!(
                    "closes {closes}, commit {commit}: committed +{:?}, noticed +{:?}, reported {reported:?}",
                    committed - began,
                    seen.saturating_sub(began),
                );
            }
        }
    }
}
