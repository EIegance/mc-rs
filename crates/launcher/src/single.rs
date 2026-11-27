//! One launcher window per data folder (install audit 2026-11-27, finding 7). Two windows over the same `launcher.json` / `profiles.json` both
//! offer the import of an old install (two imports give every world twice), save their settings last-writer-wins and truncate each other's
//! `launcher-console.log`. The first window holds an exclusive lock on `launcher.lock` (released by the system when the program ends, however it
//! ends); a second program finds it taken, asks the first to come to the front through a small request file (`launcher.focus`, polled by the
//! first) and exits. The child modes of the launcher (`--apply-update`, the self-update helper, the elevated step) never take the lock
//! ([`needs_lock`]): they run beside or after a window by design.

use std::fs::File;
use std::path::{Path, PathBuf};

const LOCK_FILE: &str = "launcher.lock";
const FOCUS_FILE: &str = "launcher.focus";

/// Holds the lock while it lives.
pub struct Guard {
    _file: File,
}

pub enum Lock {
    /// This program is the only one: keep the guard until the end.
    Held(#[allow(dead_code)] Guard),
    /// Another launcher window runs on this data folder.
    Taken,
    /// The lock file cannot be made (a read-only folder): go on without the protection.
    Unavailable,
}

/// Whether a program started with `args` is a normal launcher window (the only start that takes the lock): the child modes are not.
pub fn needs_lock(args: &[String]) -> bool {
    matches!(crate::update_cli::parse(args), crate::update_cli::Cli::Normal)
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
        // another folder is another launcher
        let other = tempfile::tempdir().unwrap();
        assert!(matches!(acquire(other.path()), Lock::Held(_)));
        assert!(!take_focus_request(t.path()));
        request_focus(t.path());
        assert!(take_focus_request(t.path()), "the first window sees the request");
        assert!(!take_focus_request(t.path()), "once");
        drop(first);
        assert!(matches!(acquire(t.path()), Lock::Held(_)), "the lock is free when the first program has ended");
    }

    #[test]
    fn child_modes_skip_the_lock_and_a_normal_start_takes_it() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(needs_lock(&a(&[])));
        assert!(needs_lock(&a(&["--apply-update"])), "without a folder it is a normal start");
        assert!(!needs_lock(&a(&["--apply-update", "/x/update-staging"])));
        assert!(!needs_lock(&a(&["--apply-update", "/x/s", "--then-connect", "h:1"])));
        assert!(!needs_lock(&a(&["--apply-self-update", "/i", "mc-launcher.exe", "abc"])));
        assert!(!needs_lock(&a(&[crate::elevated_update::FLAG, "/i", "base"])));
    }
}
