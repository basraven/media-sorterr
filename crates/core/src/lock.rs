//! Cross-process mutation lock.
//!
//! The file-backed state assumes one mutating process at a time. Within a
//! process the planner/executor mutexes and the server's plan lock serialize
//! work; this advisory file lock extends that guarantee across a running server
//! and offline CLI commands sharing a work/archive directory.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use anyhow::{bail, Context, Result};
use fs2::FileExt;

const LOCK_FILE_NAME: &str = ".mutation.lock";

#[derive(Debug)]
struct HeldLock {
    file: File,
    depth: usize,
}

fn held_locks() -> &'static Mutex<HashMap<PathBuf, HeldLock>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, HeldLock>>> = OnceLock::new();
    LOCKS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Advisory exclusive lock for mutations sharing a work directory.
///
/// The lock is reentrant inside one process: the server may hold it for an
/// active job while a settings update or plan edit from the same process
/// re-enters, while another CLI process is rejected immediately.
#[derive(Debug)]
pub struct ProcessLock {
    lock_path: PathBuf,
}

impl ProcessLock {
    /// Acquire the process-wide mutation lock for `work_root`, or fail clearly
    /// when another process is already mutating the same state.
    pub fn try_acquire(work_root: &Path) -> Result<Self> {
        fs::create_dir_all(work_root)
            .with_context(|| format!("create work directory {}", work_root.display()))?;
        let root = std::path::absolute(work_root)
            .with_context(|| format!("resolve work directory {}", work_root.display()))?;
        let lock_path = root.join(LOCK_FILE_NAME);

        let mut locks = held_locks()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(held) = locks.get_mut(&lock_path) {
            held.depth += 1;
            return Ok(Self { lock_path });
        }

        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .with_context(|| format!("open mutation lock {}", lock_path.display()))?;
        match file.try_lock_exclusive() {
            Ok(()) => {
                locks.insert(lock_path.clone(), HeldLock { file, depth: 1 });
                Ok(Self { lock_path })
            }
            Err(err) if err.kind() == ErrorKind::WouldBlock => bail!(
                "another media-sorterr process is already modifying this archive/work directory \
                 (lock: {}). Wait for it to finish, then retry.",
                lock_path.display()
            ),
            Err(err) => {
                Err(err).with_context(|| format!("lock mutation file {}", lock_path.display()))
            }
        }
    }
}

impl Drop for ProcessLock {
    fn drop(&mut self) {
        let mut locks = held_locks()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let remove = match locks.get_mut(&self.lock_path) {
            Some(held) => {
                held.depth = held.depth.saturating_sub(1);
                held.depth == 0
            }
            None => false,
        };
        if remove {
            if let Some(held) = locks.remove(&self.lock_path) {
                let _ = fs2::FileExt::unlock(&held.file);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reentrant_acquire_and_drop() {
        let dir = tempfile::tempdir().unwrap();
        let first = ProcessLock::try_acquire(dir.path()).unwrap();
        let second = ProcessLock::try_acquire(dir.path()).unwrap();
        drop(second);
        drop(first);
        // A fresh acquisition still works after all guards are dropped.
        let _third = ProcessLock::try_acquire(dir.path()).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn held_lock_blocks_another_file_handle() {
        let dir = tempfile::tempdir().unwrap();
        let held = ProcessLock::try_acquire(dir.path()).unwrap();
        let other = OpenOptions::new()
            .read(true)
            .write(true)
            .open(dir.path().join(LOCK_FILE_NAME))
            .unwrap();
        assert!(
            other.try_lock_exclusive().is_err(),
            "a held process lock must block another handle"
        );
        drop(held);
        other.try_lock_exclusive().unwrap();
        fs2::FileExt::unlock(&other).unwrap();
    }
}
