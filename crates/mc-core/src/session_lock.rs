//! SAVE-AUDIT 3: `session.lock`, enforced as vanilla 1.6.4 does (`AlphaWorldStorage`): opening a world writes the start time (8 bytes, big
//! endian) into the file; before each save the file is read back and, when it holds another start time, another process opened the same
//! world later: the newest owner wins and this one stops saving ("The save is being accessed from another location, aborting"), so two
//! processes cannot rewrite each other's region files. The tools (`worldgen_upgrade::world_in_use`) read the file's age: [`touch`] only
//! refreshes the modification time (the content is the owner's token), [`release`] backdates it at a clean close.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

/// The vanilla `SessionLockException` message.
pub const LOST_MESSAGE: &str = "The save is being accessed from another location, aborting";

/// The worlds this process has open: folder -> the start time it wrote.
static OWNED: Mutex<Vec<(PathBuf, i64)>> = Mutex::new(Vec::new());
/// Folders whose "lost" message was printed already (once per world).
static REPORTED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn owned() -> std::sync::MutexGuard<'static, Vec<(PathBuf, i64)>> {
    OWNED.lock().unwrap_or_else(|e| e.into_inner())
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// The start time in the folder's `session.lock`: `None` when the file is missing, short or unreadable (not a sign of another owner).
pub fn read_token(world: &Path) -> Option<i64> {
    let bytes = std::fs::read(world.join("session.lock")).ok()?;
    let b: [u8; 8] = bytes.get(..8)?.try_into().ok()?;
    Some(i64::from_be_bytes(b))
}

/// What opening a world found.
#[derive(Debug, PartialEq, Eq)]
pub enum Found {
    /// No (or an old, released) lock.
    Free,
    /// Another process touched the lock within [`crate::worldgen_upgrade::FRESH_LOCK`]: it probably still has the world open and stops saving now.
    InUse,
}

/// `AlphaWorldStorage`'s constructor: this process becomes the owner (the newest start time wins). The start time is never the one the
/// file holds, so a reopen in the same millisecond is still a new owner. Returns what was found and the start time written (the owner
/// keeps it for [`check_token`]).
pub fn acquire(world: &Path) -> (Found, i64) {
    let found = match crate::worldgen_upgrade::world_in_use(world, SystemTime::now()) {
        Some(_) if read_token(world).is_some() && !is_ours(world) => Found::InUse,
        _ => Found::Free,
    };
    let mut token = now_ms();
    if read_token(world) == Some(token) {
        token += 1;
    }
    if let Err(e) = crate::atomic_io::write_atomic(&world.join("session.lock"), &token.to_be_bytes()) {
        eprintln!("Failed to write session.lock in {}: {e}", world.display());
    }
    let mut o = owned();
    o.retain(|(d, _)| d != world);
    o.push((world.to_path_buf(), token));
    REPORTED.lock().unwrap_or_else(|e| e.into_inner()).retain(|d| d != world);
    (found, token)
}

/// `checkSessionLock` for the owner that got `token` from [`acquire`] (two owners in one process tell themselves apart by it).
pub fn check_token(world: &Path, token: i64) -> Result<(), String> {
    // (token 0 is no start time: a host that never went through `acquire` - a test's hand-built one - owns no lock and loses none)
    if token == 0 {
        return Ok(());
    }
    match read_token(world) {
        Some(t) if t != token => Err(LOST_MESSAGE.to_string()),
        _ => Ok(()),
    }
}

fn is_ours(world: &Path) -> bool {
    let t = read_token(world);
    owned().iter().any(|(d, tok)| d == world && Some(*tok) == t)
}

/// `checkSessionLock`: `Err(message)` when another process took the world after this one opened it. A world this process never
/// opened through [`acquire`] is not checked.
pub fn check(world: &Path) -> Result<(), String> {
    let mine = owned().iter().find(|(d, _)| d == world).map(|(_, t)| *t);
    let Some(mine) = mine else { return Ok(()) };
    match read_token(world) {
        Some(t) if t != mine => Err(LOST_MESSAGE.to_string()),
        _ => Ok(()),
    }
}

/// [`check`] for a file of the world (a region file, a player file): the registered world folder above it, up to four levels
/// (`region/r.0.0.mca`, `DIM-1/region/..`, `players/NAME.dat`). Prints the message once per world.
pub fn guard_file(path: &Path) -> std::io::Result<()> {
    let world = {
        let o = owned();
        if o.is_empty() {
            return Ok(());
        }
        path.ancestors().skip(1).take(4).find(|a| o.iter().any(|(d, _)| d == a)).map(Path::to_path_buf)
    };
    let Some(world) = world else { return Ok(()) };
    check(&world).map_err(|m| {
        let mut rep = REPORTED.lock().unwrap_or_else(|e| e.into_inner());
        if !rep.contains(&world) {
            rep.push(world.clone());
            eprintln!("{m} ({}: nothing more is written to this world by this process)", world.display());
        }
        std::io::Error::other(m)
    })
}

/// A world is open and was saved: refresh the file's modification time (what `world_in_use` looks at) without touching its content.
/// Creates the file when it is missing (a world that did not go through [`acquire`]).
pub fn touch(world: &Path) {
    let lock = world.join("session.lock");
    if !lock.exists() {
        // (a lock that was deleted under a running world: this owner's own start time goes back in, not a new one that would make every later
        // save look like another owner's; a world this process never acquired gets a new start time)
        let token = owned().iter().find(|(d, _)| d == world).map_or_else(now_ms, |(_, t)| *t);
        let _ = crate::atomic_io::write_atomic(&lock, &token.to_be_bytes());
        return;
    }
    if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&lock) {
        let _ = f.set_modified(SystemTime::now());
    }
}

/// SAVE-FIX F5: how often [`heartbeat`] refreshes the lock; well inside [`crate::worldgen_upgrade::FRESH_LOCK`] (60 s).
pub const HEARTBEAT_EVERY: std::time::Duration = std::time::Duration::from_secs(20);

static BEATS: Mutex<Vec<(PathBuf, std::time::Instant)>> = Mutex::new(Vec::new());

/// SAVE-FIX F5: keeps `session.lock` fresh while a world is open, whether it ticks, is paused (the integrated server's pause, Pause When
/// Empty) or has saving switched off: [`touch`] at most every [`HEARTBEAT_EVERY`]. Without it the lock was refreshed only by saves, so the
/// tools (`world_in_use`: Studio's pack apply, the worldgen upgrade) took a world open for over a minute without a save for a free one. A world
/// whose lock another process took is left alone. Cheap to call every tick. Returns whether it touched.
pub fn heartbeat(world: &Path) -> bool {
    heartbeat_at(world, std::time::Instant::now())
}

/// [`heartbeat`] with the clock given (tests).
pub fn heartbeat_at(world: &Path, now: std::time::Instant) -> bool {
    {
        let mut beats = BEATS.lock().unwrap_or_else(|e| e.into_inner());
        match beats.iter_mut().find(|(d, _)| d == world) {
            Some((_, last)) => {
                if now.saturating_duration_since(*last) < HEARTBEAT_EVERY {
                    return false;
                }
                *last = now;
            }
            None => beats.push((world.to_path_buf(), now)),
        }
    }
    // (only a world this process opened and still owns)
    if !owned().iter().any(|(d, _)| d == world) || check(world).is_err() {
        return false;
    }
    touch(world);
    true
}

/// The world was closed cleanly: backdate the file so the next tool need not wait out the fresh-lock age, and give the world up. The
/// file of a newer owner is left alone.
pub fn release(world: &Path) {
    let lost = check(world).is_err();
    owned().retain(|(d, _)| d != world);
    BEATS.lock().unwrap_or_else(|e| e.into_inner()).retain(|(d, _)| d != world);
    if lost {
        return;
    }
    if let Ok(f) = std::fs::OpenOptions::new().write(true).open(world.join("session.lock")) {
        let _ = f.set_modified(SystemTime::UNIX_EPOCH);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mcrs-session-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("region")).unwrap();
        d
    }

    /// SAVE-FIX F5: a world open for 70 s (paused, no save) stays "in use" for the tools because the heartbeat refreshes the lock every 20 s.
    #[test]
    fn the_heartbeat_keeps_an_open_world_in_use_through_a_long_pause() {
        let w = temp("beat");
        let lock = w.join("session.lock");
        let age = |secs: u64| {
            let f = std::fs::OpenOptions::new().write(true).open(&lock).unwrap();
            f.set_modified(SystemTime::now() - std::time::Duration::from_secs(secs)).unwrap();
        };
        // a world this process never opened is not touched
        assert!(!heartbeat(&w));
        acquire(&w);
        let t0 = std::time::Instant::now();
        // (first call after the open: the open itself just wrote the lock, the first beat is due at +20 s)
        let secs = std::time::Duration::from_secs;
        age(70);
        assert!(crate::worldgen_upgrade::world_in_use(&w, SystemTime::now()).is_none(), "an unrefreshed lock goes stale after 60 s");
        assert!(heartbeat_at(&w, t0), "the first call beats");
        assert!(crate::worldgen_upgrade::world_in_use(&w, SystemTime::now()).is_some());
        age(70);
        assert!(!heartbeat_at(&w, t0 + secs(10)), "not again within 20 s");
        assert!(crate::worldgen_upgrade::world_in_use(&w, SystemTime::now()).is_none());
        assert!(heartbeat_at(&w, t0 + secs(21)));
        assert!(crate::worldgen_upgrade::world_in_use(&w, SystemTime::now()).is_some());
        // another process took the world: no beat from the old owner
        age(70);
        let mine = read_token(&w).unwrap();
        std::fs::write(&lock, (mine + 5).to_be_bytes()).unwrap();
        age(70);
        assert!(!heartbeat_at(&w, t0 + secs(60)));
        assert!(crate::worldgen_upgrade::world_in_use(&w, SystemTime::now()).is_none(), "its lock was not refreshed by us");
        release(&w);
    }

    #[test]
    fn the_newest_owner_wins_and_the_old_one_is_refused() {
        let w = temp("newest");
        assert_eq!(acquire(&w).0, Found::Free);
        assert!(check(&w).is_ok());
        assert!(guard_file(&w.join("region").join("r.0.0.mca")).is_ok());
        // another process opens the world later: it writes its own start time
        let mine = read_token(&w).unwrap();
        std::fs::write(w.join("session.lock"), (mine + 5).to_be_bytes()).unwrap();
        assert_eq!(check(&w).unwrap_err(), LOST_MESSAGE);
        assert!(guard_file(&w.join("region").join("r.0.0.mca")).is_err(), "no region file is written by the old owner");
        assert!(guard_file(&w.join("DIM-1").join("region").join("r.0.0.mca")).is_err());
        // releasing must not backdate the newer owner's lock
        release(&w);
        let age = std::fs::metadata(w.join("session.lock")).unwrap().modified().unwrap();
        assert!(age > SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(3600), "the newer owner's lock was left alone");
        assert!(check(&w).is_ok(), "a released world is not checked");
        let _ = std::fs::remove_dir_all(&w);
    }

    #[test]
    fn touch_keeps_the_owner_and_a_second_open_in_the_same_millisecond_is_a_new_owner() {
        let w = temp("touch");
        acquire(&w);
        let t1 = read_token(&w).unwrap();
        touch(&w);
        assert_eq!(read_token(&w), Some(t1), "the save refreshes the age, not the content");
        assert!(check(&w).is_ok());
        // a second open of the same world (a second process): the world was in use, the token differs
        assert_eq!(acquire(&w).0, Found::Free, "this process's own lock is not 'another program'");
        let t2 = read_token(&w).unwrap();
        assert_ne!(t1, t2);
        release(&w);
        assert_eq!(acquire(&w).0, Found::Free, "a released world is free");
        let _ = std::fs::remove_dir_all(&w);
    }

    #[test]
    fn a_deleted_lock_comes_back_with_the_owners_token_and_saves_go_on() {
        let w = temp("deleted");
        let (_, token) = acquire(&w);
        std::fs::remove_file(w.join("session.lock")).unwrap();
        touch(&w);
        assert_eq!(read_token(&w), Some(token), "the owner's start time, not a new one");
        assert!(check_token(&w, token).is_ok());
        assert!(guard_file(&w.join("region").join("r.0.0.mca")).is_ok());
        // a host that never acquired a lock (token 0) loses none
        assert!(check_token(&w, 0).is_ok());
        let _ = std::fs::remove_dir_all(&w);
    }

    #[test]
    fn another_programs_fresh_lock_is_reported_and_an_unreadable_lock_is_not_a_loss() {
        let w = temp("inuse");
        // another process wrote its start time just now (fresh)
        std::fs::write(w.join("session.lock"), 12345i64.to_be_bytes()).unwrap();
        assert_eq!(acquire(&w).0, Found::InUse);
        std::fs::remove_file(w.join("session.lock")).unwrap();
        assert!(check(&w).is_ok(), "a missing file is not another owner");
        std::fs::write(w.join("session.lock"), b"x").unwrap();
        assert!(check(&w).is_ok(), "a short file is not another owner");
        release(&w);
        // a world never opened by this process is not checked
        assert!(check(&temp("never")).is_ok());
        let _ = std::fs::remove_dir_all(&w);
    }
}
