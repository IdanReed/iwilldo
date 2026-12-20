//! Single-flight sync across the processes sharing a replica: `sync.lock`
//! next to the replica, held with `flock` (std's `File::try_lock`) for the
//! duration of a sync. Nothing syncs yet (M0); this is the API.

use std::{
    fs::{File, OpenOptions, TryLockError},
    io,
    path::{Path, PathBuf},
};

pub const LOCK_FILE: &str = "sync.lock";

/// Held while this process syncs; released on drop (or when the process
/// dies, since the kernel drops `flock` locks with the file description).
#[derive(Debug)]
pub struct SyncLock {
    _file: File,
    path: PathBuf,
}

impl SyncLock {
    /// Takes the lock in `dir` if no other process (or other open file in
    /// this one) holds it.
    ///
    /// # Errors
    /// If the lock file can't be created or locked for another reason.
    pub fn try_acquire(dir: &Path) -> io::Result<Option<SyncLock>> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join(LOCK_FILE);
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(SyncLock { _file: file, path })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(e),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
mod tests {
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
}
