//! Locks across the processes of one profile, held with `flock` (std's
//! `File::lock`):
//! - `sync.lock` next to the replica: single-flight sync (see
//!   [`crate::http`]);
//! - `session.lock` next to the session file: one token refresh at a time,
//!   so processes sharing the stored session never present a refresh token
//!   another one already rotated (see [`crate::auth`]).

use std::{
    fs::{File, OpenOptions, TryLockError},
    io,
    path::{Path, PathBuf},
};

pub const LOCK_FILE: &str = "sync.lock";
/// Serialises token refreshes and session writes across processes.
pub const SESSION_LOCK_FILE: &str = "session.lock";

/// Held while this process syncs; released on drop (or when the process
/// dies, since the kernel drops `flock` locks with the file description).
#[derive(Debug)]
pub struct SyncLock {
    _file: File,
    path: PathBuf,
}

impl SyncLock {
    fn open(dir: &Path) -> io::Result<(File, PathBuf)> {
        Self::open_file(dir, LOCK_FILE)
    }

    fn open_file(dir: &Path, name: &str) -> io::Result<(File, PathBuf)> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join(name);
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)?;
        Ok((file, path))
    }

    /// Takes the lock in `dir` if no other process (or other open file in
    /// this one) holds it.
    ///
    /// # Errors
    /// If the lock file can't be created or locked for another reason.
    pub fn try_acquire(dir: &Path) -> io::Result<Option<SyncLock>> {
        let (file, path) = Self::open(dir)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(SyncLock { _file: file, path })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(e),
        }
    }

    /// Takes the lock in `dir`, waiting for another holder to let go.
    ///
    /// # Errors
    /// If the lock file can't be created or locked.
    pub fn acquire(dir: &Path) -> io::Result<SyncLock> {
        Self::acquire_file(dir, LOCK_FILE)
    }

    /// Takes the lock file `name` in `dir` (e.g. [`SESSION_LOCK_FILE`]),
    /// waiting for another holder to let go.
    ///
    /// # Errors
    /// If the lock file can't be created or locked.
    pub fn acquire_file(dir: &Path, name: &str) -> io::Result<SyncLock> {
        let (file, path) = Self::open_file(dir, name)?;
        file.lock()?;
        Ok(SyncLock { _file: file, path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    };

    use super::*;

    #[test]
    fn one_holder_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let first = SyncLock::try_acquire(dir.path()).unwrap().expect("free");
        assert!(SyncLock::try_acquire(dir.path()).unwrap().is_none());
        assert_eq!(first.path(), dir.path().join(LOCK_FILE));
        drop(first);
        assert!(SyncLock::try_acquire(dir.path()).unwrap().is_some());
    }

    #[test]
    fn acquire_waits_for_the_holder() {
        let dir = tempfile::tempdir().unwrap();
        let held = SyncLock::acquire(dir.path()).unwrap();
        let (tx, rx) = mpsc::channel();
        let path = dir.path().to_path_buf();
        let waiter = thread::spawn(move || {
            let lock = SyncLock::acquire(&path).unwrap();
            tx.send(Instant::now()).unwrap();
            drop(lock);
        });
        assert!(
            rx.recv_timeout(Duration::from_millis(100)).is_err(),
            "must wait"
        );
        let released = Instant::now();
        drop(held);
        let got = rx.recv_timeout(Duration::from_secs(5)).expect("acquired");
        assert!(got >= released);
        waiter.join().unwrap();
    }
}
