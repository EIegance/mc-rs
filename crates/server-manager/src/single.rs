//! One manager per data folder. Two windows over the same `servers/` folder each see every server as stopped: a Delete / Restore in the
//! second removes the world of a server the first one runs. The first window holds an exclusive lock on `manager.lock` (released by the
//! system when the program ends, however it ends); a second program finds it taken, asks the first to come to the front through a small
//! request file (`manager.focus`, polled by the first) and exits.

use std::fs::File;
use std::path::{Path, PathBuf};

const LOCK_FILE: &str = "manager.lock";
const FOCUS_FILE: &str = "manager.focus";

/// Holds the lock while it lives.
pub struct Guard {
    _file: File,
}

pub enum Lock {
    /// This program is the only one: keep the guard until the end.
    Held(#[allow(dead_code)] Guard),
    /// Another manager runs on this data folder.
    Taken,
    /// The lock file cannot be made (a read-only folder): go on without the protection.
    Unavailable,
}

pub fn acquire(dir: &Path) -> Lock {
    let _ = std::fs::create_dir_all(dir);
    let file = match File::options().create(true).truncate(false).write(true).open(dir.join(LOCK_FILE)) {
        Ok(f) => f,
        Err(_) => return Lock::Unavailable,
    };
    match file.try_lock() {
        Ok(()) => Lock::Held(Guard { _file: file }),
        Err(std::fs::TryLockError::WouldBlock) => Lock::Taken,
        Err(std::fs::TryLockError::Error(_)) => Lock::Unavailable,
    }
}

fn focus_path(dir: &Path) -> PathBuf {
    dir.join(FOCUS_FILE)
}

/// The second program: asks the first window to come to the front.
pub fn request_focus(dir: &Path) {
    let _ = std::fs::write(focus_path(dir), b"focus\n");
}

/// The first window: true once when a second program asked for the front (the request is consumed).
pub fn take_focus_request(dir: &Path) -> bool {
    std::fs::remove_file(focus_path(dir)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_program_finds_the_lock_taken_and_the_first_is_asked_to_focus() {
        let t = tempfile::tempdir().unwrap();
        let first = acquire(t.path());
        assert!(matches!(first, Lock::Held(_)));
        assert!(matches!(acquire(t.path()), Lock::Taken), "a second program on the same folder is refused");
        // another folder is another manager
        let other = tempfile::tempdir().unwrap();
        assert!(matches!(acquire(other.path()), Lock::Held(_)));
        assert!(!take_focus_request(t.path()));
        request_focus(t.path());
        assert!(take_focus_request(t.path()), "the first window sees the request");
        assert!(!take_focus_request(t.path()), "once");
        drop(first);
        assert!(matches!(acquire(t.path()), Lock::Held(_)), "the lock is free when the first program has ended");
    }
}
