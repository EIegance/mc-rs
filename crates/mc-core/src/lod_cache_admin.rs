//! The distant-terrain cache on disk, seen from the launcher (user 2026-11-18): `<game dir>/lodcache/<server>/<world>/` (see `mc_lod::key::client_cache_dir`), one
//! folder per server and world, single player under `local`. The launcher lists them with their sizes, deletes one or all, and prunes the ones not opened for a
//! while. A cache is only a cache: whatever is deleted is built again (from the save or the seed) the next time the world is played.
//!
//! "Opened" is `used.txt` in the folder (the game touches it each time it opens the cache); a folder without it counts from the newest file in it.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// One cache folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CacheEntry {
    /// The server folder (`local` for single player) and the world folder in it.
    pub server: String,
    pub world: String,
    pub path: PathBuf,
    pub bytes: u64,
    /// When the game last opened it.
    pub used: SystemTime,
}

/// `<game dir>/lodcache`.
pub fn cache_root(game_dir: &Path) -> PathBuf {
    game_dir.join("lodcache")
}

/// Marks a cache folder as opened now (creating it).
pub fn touch_used(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(dir.join("used.txt"), b"");
}

/// The file in a cache folder a running game holds a lock on (LOD cache fix M3): two game processes appending to one store would overwrite each other's records.
pub const LOCK_FILE: &str = "lock";

/// Locks the cache folder `dir` (created when missing) for this process: the returned file holds the lock until it is dropped (or the process ends, however it
/// ends). `ErrorKind::WouldBlock` when another process (or another open in this one) holds it. Any other error is the file system's.
pub fn try_lock_dir(dir: &Path) -> io::Result<std::fs::File> {
    std::fs::create_dir_all(dir)?;
    let f = std::fs::OpenOptions::new().create(true).write(true).truncate(false).open(dir.join(LOCK_FILE))?;
    match f.try_lock() {
        Ok(()) => Ok(f),
        Err(std::fs::TryLockError::WouldBlock) => Err(io::Error::new(io::ErrorKind::WouldBlock, "the cache folder is in use by a running game")),
        Err(std::fs::TryLockError::Error(e)) => Err(e),
    }
}

/// Whether a running game holds the lock of the cache folder `dir` (false when it has none).
pub fn is_locked(dir: &Path) -> bool {
    match std::fs::OpenOptions::new().write(true).open(dir.join(LOCK_FILE)) {
        Ok(f) => matches!(f.try_lock(), Err(std::fs::TryLockError::WouldBlock)),
        Err(_) => false,
    }
}

/// True for a symlink and, on Windows, for any reparse point (junction, mount point, cloud placeholder): such an entry is never followed.
fn is_link_meta(m: &std::fs::Metadata) -> bool {
    if m.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    false
}

/// `path` itself (not its target) is a link. A missing path is not.
fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| is_link_meta(&m))
}

/// `path` is a real directory (no link, nothing followed).
fn is_real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && !is_link_meta(&m))
}

/// Removes a link entry itself, never its target.
fn remove_link(path: &Path) -> io::Result<()> {
    // a directory symlink / junction goes with `remove_dir`, a file symlink with `remove_file`
    std::fs::remove_dir(path).or_else(|_| std::fs::remove_file(path))
}

/// Deletes a directory tree without ever following a link: a link inside is removed as a link only.
fn remove_tree(dir: &Path) -> io::Result<()> {
    remove_tree_keeping(dir, None)
}

/// [`remove_tree`] leaving the entry `keep` (a file of the top folder) in place; the folder itself then stays.
fn remove_tree_keeping(dir: &Path, keep: Option<&str>) -> io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        if keep.is_some_and(|k| e.file_name() == k) {
            continue;
        }
        let p = e.path();
        let m = std::fs::symlink_metadata(&p)?;
        if is_link_meta(&m) {
            remove_link(&p)?;
        } else if m.is_dir() {
            remove_tree(&p)?;
        } else {
            std::fs::remove_file(&p)?;
        }
    }
    if keep.is_some() {
        return Ok(());
    }
    std::fs::remove_dir(dir)
}

/// Bytes of the files under `dir`, and the newest modification time among them (links are not followed).
fn scan(dir: &Path) -> (u64, SystemTime) {
    let mut bytes = 0;
    let mut newest = SystemTime::UNIX_EPOCH;
    let Ok(rd) = std::fs::read_dir(dir) else { return (0, newest) };
    for e in rd.flatten() {
        let Ok(m) = e.path().symlink_metadata() else { continue };
        if is_link_meta(&m) {
            continue;
        }
        if m.is_dir() {
            let (b, t) = scan(&e.path());
            bytes += b;
            newest = newest.max(t);
        } else {
            bytes += m.len();
            newest = newest.max(m.modified().unwrap_or(SystemTime::UNIX_EPOCH));
        }
    }
    (bytes, newest)
}

/// Every cache folder under `root` (`<game dir>/lodcache`), most recently used first.
pub fn list(root: &Path) -> Vec<CacheEntry> {
    let mut out = Vec::new();
    let Ok(servers) = std::fs::read_dir(root) else { return out };
    // a server folder must be a real folder: a link there would lead the world loop out of the cache
    for s in servers.flatten().filter(|e| is_real_dir(&e.path())) {
        let Ok(worlds) = std::fs::read_dir(s.path()) else { continue };
        // a world entry that is a link is listed (size 0, never followed) so that it can be removed as a link
        for w in worlds.flatten().filter(|e| e.path().symlink_metadata().is_ok_and(|m| m.is_dir() || is_link_meta(&m))) {
            let link = is_link(&w.path());
            let newest = if link { w.path().symlink_metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH) } else { SystemTime::UNIX_EPOCH };
            let (bytes, newest) = if link { (0, newest) } else { scan(&w.path()) };
            let used = if link { newest } else { std::fs::metadata(w.path().join("used.txt")).and_then(|m| m.modified()).unwrap_or(newest) };
            out.push(CacheEntry { server: s.file_name().to_string_lossy().into_owned(), world: w.file_name().to_string_lossy().into_owned(), path: w.path(), bytes, used });
        }
    }
    out.sort_by(|a, b| b.used.cmp(&a.used).then_with(|| a.path.cmp(&b.path)));
    out
}

/// Deletes one cache folder; refuses a path that is not a `<server>/<world>` folder strictly inside the canonical `root`, or whose server folder is a
/// link. A world folder that is itself a link is removed as a link (its target stays); nothing is ever deleted through a link.
pub fn delete_entry(root: &Path, entry: &CacheEntry) -> io::Result<()> {
    let bad = || io::Error::new(io::ErrorKind::InvalidInput, "not a cache folder");
    let server = entry.path.parent().ok_or_else(bad)?;
    let name = entry.path.file_name().ok_or_else(bad)?;
    if server.parent() != Some(root) || server.file_name().is_none() || !is_real_dir(server) {
        return Err(bad());
    }
    // the server folder is a real folder, so canonicalizing it resolves no link
    let canon_root = std::fs::canonicalize(root)?;
    let canon_server = std::fs::canonicalize(server)?;
    if canon_server.parent() != Some(canon_root.as_path()) {
        return Err(bad());
    }
    let target = canon_server.join(name);
    let m = std::fs::symlink_metadata(&target).map_err(|_| bad())?;
    if is_link_meta(&m) {
        remove_link(&target)?;
    } else if m.is_dir() {
        // (M3: a folder a running game holds the lock of is not deleted: its store would lose the files under it; the lock is held while the files go)
        let guard = try_lock_dir(&target)?;
        let r = remove_tree_keeping(&target, Some(LOCK_FILE));
        drop(guard);
        r?;
        let _ = std::fs::remove_file(target.join(LOCK_FILE));
        remove_tree(&target)?;
    } else {
        return Err(bad());
    }
    // (an empty server folder goes with its last world)
    let _ = std::fs::remove_dir(&canon_server);
    Ok(())
}

/// Deletes every cache folder under `root`; returns how many. A folder a running game holds the lock of stays (M3).
pub fn delete_all(root: &Path) -> io::Result<usize> {
    let all = list(root);
    let mut n = 0;
    for e in &all {
        match delete_entry(root, e) {
            Ok(()) => n += 1,
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {}
            Err(err) => return Err(err),
        }
    }
    Ok(n)
}

/// Deletes the cache folders not opened for `max_age` (0 days = never prune); returns the entries removed.
pub fn prune_older_than(root: &Path, max_age: Duration, now: SystemTime) -> Vec<CacheEntry> {
    if max_age.is_zero() {
        return Vec::new();
    }
    let mut gone = Vec::new();
    for e in list(root) {
        if now.duration_since(e.used).is_ok_and(|age| age > max_age) && delete_entry(root, &e).is_ok() {
            gone.push(e);
        }
    }
    gone
}

/// The client-built cache folders (`client-built-<world>`) one server may keep next to each other (audit 1124 S6: a server sending a new world id at every join made
/// a fresh folder, each up to the cache size).
pub const KEYED_FOLDERS_PER_SERVER: usize = 4;

/// Deletes the least recently used `client-built-*` folders of the server folder `server_dir` (`<root>/<server>`) beyond `keep` of them; `current` (the folder
/// being opened) and a folder a running game holds the lock of stay. Returns the entries removed.
pub fn trim_keyed_folders(root: &Path, server_dir: &Path, keep: usize, current: &Path) -> Vec<CacheEntry> {
    let mut gone = Vec::new();
    let mut kept = 0;
    // (`list` is most recently used first)
    for e in list(root).into_iter().filter(|e| e.path.parent() == Some(server_dir) && e.world.starts_with("client-built-")) {
        if e.path == current || kept < keep {
            kept += 1;
            continue;
        }
        if delete_entry(root, &e).is_ok() {
            gone.push(e);
        } else {
            kept += 1;
        }
    }
    gone
}

/// The most all cache folders together may take (S8: each folder has its own budget, and every deleted world, restored copy or server address leaves one
/// behind). 10 GB; the oldest folders go first.
pub const TOTAL_CAP_BYTES: u64 = 10 << 30;

/// Deletes the least recently used cache folders until the rest fits in `cap` bytes (0 = no cap); returns the entries removed. A folder a running game holds
/// the lock of stays (and counts), so does anything that cannot be deleted. Independent of the prune age: it also runs with the age set to "never".
pub fn prune_to_total(root: &Path, cap: u64) -> Vec<CacheEntry> {
    if cap == 0 {
        return Vec::new();
    }
    let all = list(root); // most recently used first
    let mut total: u64 = all.iter().map(|e| e.bytes).sum();
    let mut gone = Vec::new();
    for e in all.iter().rev() {
        if total <= cap {
            break;
        }
        if delete_entry(root, e).is_ok() {
            total = total.saturating_sub(e.bytes);
            gone.push(e.clone());
        }
    }
    gone
}

/// The prune age of the launcher setting `lod_cache_prune_days` (0: never).
pub fn days(d: u32) -> Duration {
    Duration::from_secs(u64::from(d) * 86_400)
}

/// A size as the launcher shows it: `812 KB`, `1.4 GB`.
pub fn human(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{bytes} B")
    } else if v >= 100.0 {
        format!("{v:.0} {}", UNITS[u])
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(root: &Path, server: &str, world: &str, kb: usize, age_days: Option<u64>) {
        let d = root.join(server).join(world);
        std::fs::create_dir_all(d.join("d0")).unwrap();
        std::fs::write(d.join("d0").join("r.0.0.lod"), vec![1u8; kb * 1024]).unwrap();
        if let Some(days) = age_days {
            touch_used(&d);
            let t = SystemTime::now() - Duration::from_secs(days * 86_400);
            std::fs::OpenOptions::new().write(true).open(d.join("used.txt")).unwrap().set_modified(t).unwrap();
        }
    }

    #[test]
    fn a_folder_a_running_game_holds_the_lock_of_is_not_deleted() {
        // LOD cache fix M3
        let dir = tempfile::tempdir().unwrap();
        let root = cache_root(dir.path());
        make(&root, "host_25565", "client-built-aa", 10, Some(1));
        make(&root, "host_25565", "client-built-bb", 10, Some(2));
        let held = try_lock_dir(&root.join("host_25565").join("client-built-aa")).unwrap();
        assert!(is_locked(&root.join("host_25565").join("client-built-aa")) && !is_locked(&root.join("host_25565").join("client-built-bb")));
        assert_eq!(try_lock_dir(&root.join("host_25565").join("client-built-aa")).unwrap_err().kind(), io::ErrorKind::WouldBlock, "a second writer is refused");
        let l = list(&root);
        let aa = l.iter().find(|e| e.world == "client-built-aa").unwrap().clone();
        assert_eq!(delete_entry(&root, &aa).unwrap_err().kind(), io::ErrorKind::WouldBlock);
        assert!(aa.path.join("d0").join("r.0.0.lod").is_file(), "nothing of it was deleted");
        assert!(prune_older_than(&root, days(1), SystemTime::now() + Duration::from_secs(30 * 86_400)).iter().all(|e| e.world != "client-built-aa"));
        // (the prune took the free one with it: made again)
        make(&root, "host_25565", "client-built-bb", 10, Some(2));
        assert_eq!(delete_all(&root).unwrap(), 1, "the other one goes");
        assert!(aa.path.is_dir());
        drop(held);
        assert!(!is_locked(&aa.path));
        delete_entry(&root, &aa).unwrap();
        assert!(!aa.path.exists(), "the lock file goes with the folder once it is free");
    }

    /// Audit 1124 S6: a server that changes its world id at every join keeps at most a few client-built folders; the one in use and a locked one stay.
    #[test]
    fn the_keyed_folders_of_one_server_are_trimmed_to_the_newest_few() {
        let dir = tempfile::tempdir().unwrap();
        let root = cache_root(dir.path());
        for i in 0..8u64 {
            make(&root, "host_25565", &format!("client-built-{i:02}"), 1, Some(10 - i));
        }
        make(&root, "host_25565", "other-world", 1, Some(100));
        make(&root, "elsewhere", "client-built-zz", 1, Some(100));
        let server = root.join("host_25565");
        let current = server.join("client-built-00"); // the oldest, but the one being opened
        let held = try_lock_dir(&server.join("client-built-01")).unwrap();
        let gone = trim_keyed_folders(&root, &server, 4, &current);
        assert!(current.is_dir(), "the folder in use stays");
        assert!(server.join("client-built-01").is_dir(), "a locked folder stays");
        assert!(server.join("other-world").is_dir() && root.join("elsewhere").join("client-built-zz").is_dir(), "other folders are not touched");
        for i in [7, 6, 5, 4] {
            assert!(server.join(format!("client-built-{i:02}")).is_dir(), "{i} is among the newest");
        }
        assert_eq!(gone.len(), 2, "{:?}", gone.iter().map(|e| &e.world).collect::<Vec<_>>());
        drop(held);
    }

    /// S8: the folders together stay under a cap, the least recently used go first, a locked one stays.
    #[test]
    fn the_total_cap_evicts_the_oldest_folders_first() {
        let dir = tempfile::tempdir().unwrap();
        let root = cache_root(dir.path());
        make(&root, "local", "a", 100, Some(1));
        make(&root, "host_1", "b", 100, Some(3));
        make(&root, "host_2", "c", 100, Some(2));
        make(&root, "host_2", "d", 100, Some(30));
        let each = list(&root)[0].bytes;
        assert!(each >= 100 * 1024);
        assert!(prune_to_total(&root, 0).is_empty(), "0 = no cap");
        assert!(prune_to_total(&root, each * 4 + 100).is_empty(), "under the cap: nothing goes");
        let gone = prune_to_total(&root, each * 3 + 100);
        assert_eq!(gone.iter().map(|e| e.world.as_str()).collect::<Vec<_>>(), ["d"], "the oldest goes");
        // two more must go; the oldest of what is left is locked by a running game: it stays and the next one goes instead
        let held = try_lock_dir(&root.join("host_1").join("b")).unwrap();
        let gone = prune_to_total(&root, each * 2 + 100);
        assert_eq!(gone.iter().map(|e| e.world.as_str()).collect::<Vec<_>>(), ["c"]);
        assert!(root.join("host_1").join("b").is_dir() && root.join("local").join("a").is_dir());
        drop(held);
        assert_eq!(list(&root).len(), 2);
    }

    #[test]
    fn the_list_has_sizes_and_the_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let root = cache_root(dir.path());
        assert!(list(&root).is_empty(), "no cache folder yet");
        make(&root, "host_25565", "client-built-aa", 10, Some(40));
        make(&root, "host_25565", "client-built-bb", 20, Some(1));
        make(&root, "local", "world-1", 5, None);
        let l = list(&root);
        assert_eq!(l.len(), 3);
        assert!(l[0].used >= l[1].used && l[1].used >= l[2].used, "most recently used first");
        assert_eq!(l.iter().find(|e| e.world == "client-built-bb").unwrap().bytes, 20 * 1024);
        assert_eq!(l.iter().map(|e| e.bytes).sum::<u64>(), 35 * 1024);
    }

    /// The prune rule: older than the age goes (also a folder without `used.txt`, by its newest file), newer stays, 0 days prunes nothing.
    #[test]
    fn prune_removes_only_the_folders_not_used_for_the_age() {
        let dir = tempfile::tempdir().unwrap();
        let root = cache_root(dir.path());
        make(&root, "host_1", "old", 10, Some(40));
        make(&root, "host_1", "recent", 10, Some(29));
        make(&root, "host_2", "older", 10, Some(100));
        make(&root, "local", "fresh-no-marker", 10, None);
        assert!(prune_older_than(&root, days(0), SystemTime::now()).is_empty(), "0 days: never");
        let gone = prune_older_than(&root, days(30), SystemTime::now());
        let names: Vec<&str> = gone.iter().map(|e| e.world.as_str()).collect();
        assert_eq!(names.len(), 2, "{names:?}");
        assert!(names.contains(&"old") && names.contains(&"older"));
        assert!(root.join("host_1").join("recent").exists() && root.join("local").join("fresh-no-marker").exists());
        assert!(!root.join("host_2").exists(), "an emptied server folder goes too");
        assert!(root.join("host_1").exists());
        // a folder with no marker whose files are old counts from its newest file
        let old_t = SystemTime::now() - Duration::from_secs(90 * 86_400);
        let f = root.join("local").join("fresh-no-marker").join("d0").join("r.0.0.lod");
        std::fs::OpenOptions::new().write(true).open(&f).unwrap().set_modified(old_t).unwrap();
        assert_eq!(prune_older_than(&root, days(30), SystemTime::now()).len(), 1);
        assert!(!root.join("local").join("fresh-no-marker").exists());
    }

    #[test]
    fn delete_one_and_delete_all_stay_inside_the_cache_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = cache_root(dir.path());
        make(&root, "host_1", "a", 1, Some(0));
        make(&root, "host_1", "b", 1, Some(0));
        make(&root, "host_2", "c", 1, Some(0));
        let l = list(&root);
        let a = l.iter().find(|e| e.world == "a").unwrap().clone();
        delete_entry(&root, &a).unwrap();
        assert!(!root.join("host_1").join("a").exists() && root.join("host_1").join("b").exists());
        // a path outside the layout is refused
        let outside = dir.path().join("saves");
        std::fs::create_dir_all(&outside).unwrap();
        let bad = CacheEntry { server: "x".into(), world: "saves".into(), path: outside.clone(), bytes: 0, used: SystemTime::now() };
        assert!(delete_entry(&root, &bad).is_err() && outside.exists());
        let shallow = CacheEntry { path: root.join("host_1"), ..bad.clone() };
        assert!(delete_entry(&root, &shallow).is_err() && root.join("host_1").exists());
        assert_eq!(delete_all(&root).unwrap(), 2);
        assert!(list(&root).is_empty());
        assert_eq!(delete_all(&dir.path().join("none")).unwrap(), 0);
    }

    /// Makes `link` point at `target`: a symlink on unix, a junction (`mklink /J`) on Windows. False when it cannot be created here.
    fn link_dir(link: &Path, target: &Path) -> bool {
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(target, link).is_ok()
        }
        #[cfg(windows)]
        {
            std::process::Command::new("cmd").arg("/C").arg("mklink").arg("/J").arg(link).arg(target).output().is_ok_and(|o| o.status.success())
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = (link, target);
            false
        }
    }

    fn precious(dir: &Path) -> PathBuf {
        let p = dir.join("precious");
        std::fs::create_dir_all(p.join("sub")).unwrap();
        std::fs::write(p.join("sub").join("keep.dat"), b"keep").unwrap();
        std::fs::write(p.join("top.dat"), b"keep").unwrap();
        p
    }

    fn assert_kept(p: &Path) {
        assert!(p.join("sub").join("keep.dat").exists() && p.join("top.dat").exists(), "the link target was touched");
    }

    #[test]
    fn a_server_folder_link_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let root = cache_root(dir.path());
        std::fs::create_dir_all(&root).unwrap();
        let target = precious(dir.path());
        if !link_dir(&root.join("evil"), &target) {
            eprintln!("skipped: cannot create a link here");
            return;
        }
        make(&root, "host_1", "a", 1, Some(100));
        assert_eq!(list(&root).len(), 1, "the link's subfolders are not worlds");
        // a forged entry below the link is refused
        let forged = CacheEntry { server: "evil".into(), world: "sub".into(), path: root.join("evil").join("sub"), bytes: 0, used: SystemTime::UNIX_EPOCH };
        assert!(delete_entry(&root, &forged).is_err());
        assert_kept(&target);
        assert_eq!(prune_older_than(&root, days(30), SystemTime::now()).len(), 1);
        assert_kept(&target);
        make(&root, "host_1", "b", 1, Some(0));
        assert_eq!(delete_all(&root).unwrap(), 1);
        assert_kept(&target);
    }

    #[test]
    fn a_world_folder_link_is_removed_as_a_link_only() {
        let dir = tempfile::tempdir().unwrap();
        let root = cache_root(dir.path());
        std::fs::create_dir_all(root.join("host_1")).unwrap();
        let target = precious(dir.path());
        if !link_dir(&root.join("host_1").join("moved"), &target) {
            eprintln!("skipped: cannot create a link here");
            return;
        }
        let l = list(&root);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].bytes, 0, "the target's size is not counted");
        delete_entry(&root, &l[0]).unwrap();
        assert!(!root.join("host_1").join("moved").exists(), "the link is gone");
        assert_kept(&target);
        // a link inside a real world folder is not followed by the delete either
        make(&root, "host_1", "real", 1, Some(100));
        assert!(link_dir(&root.join("host_1").join("real").join("inner"), &target));
        assert_eq!(prune_older_than(&root, days(30), SystemTime::now()).len(), 1);
        assert!(!root.join("host_1").join("real").exists());
        assert_kept(&target);
    }

    #[test]
    fn sizes_read_like_a_launcher() {
        assert_eq!(human(0), "0 B");
        assert_eq!(human(812 * 1024), "812 KB");
        assert_eq!(human(1_500_000_000), "1.4 GB");
        assert_eq!(human(3 * 1024 * 1024), "3.0 MB");
    }
}
