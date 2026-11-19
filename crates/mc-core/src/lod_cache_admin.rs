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

/// Bytes of the files under `dir`, and the newest modification time among them.
fn scan(dir: &Path) -> (u64, SystemTime) {
    let mut bytes = 0;
    let mut newest = SystemTime::UNIX_EPOCH;
    let Ok(rd) = std::fs::read_dir(dir) else { return (0, newest) };
    for e in rd.flatten() {
        let Ok(m) = e.metadata() else { continue };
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
    for s in servers.flatten().filter(|e| e.path().is_dir()) {
        let Ok(worlds) = std::fs::read_dir(s.path()) else { continue };
        for w in worlds.flatten().filter(|e| e.path().is_dir()) {
            let (bytes, newest) = scan(&w.path());
            let used = std::fs::metadata(w.path().join("used.txt")).and_then(|m| m.modified()).unwrap_or(newest);
            out.push(CacheEntry { server: s.file_name().to_string_lossy().into_owned(), world: w.file_name().to_string_lossy().into_owned(), path: w.path(), bytes, used });
        }
    }
    out.sort_by(|a, b| b.used.cmp(&a.used).then_with(|| a.path.cmp(&b.path)));
    out
}

/// Deletes one cache folder; refuses a path that is not a `<server>/<world>` folder of `root`.
pub fn delete_entry(root: &Path, entry: &CacheEntry) -> io::Result<()> {
    let ok = entry.path.parent().and_then(Path::parent) == Some(root) && entry.path.is_dir();
    if !ok {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a cache folder"));
    }
    std::fs::remove_dir_all(&entry.path)?;
    // (an empty server folder goes with its last world)
    if let Some(server) = entry.path.parent() {
        let _ = std::fs::remove_dir(server);
    }
    Ok(())
}

/// Deletes every cache folder under `root`; returns how many.
pub fn delete_all(root: &Path) -> io::Result<usize> {
    let all = list(root);
    let mut n = 0;
    for e in &all {
        delete_entry(root, e)?;
        n += 1;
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

    #[test]
    fn sizes_read_like_a_launcher() {
        assert_eq!(human(0), "0 B");
        assert_eq!(human(812 * 1024), "812 KB");
        assert_eq!(human(1_500_000_000), "1.4 GB");
        assert_eq!(human(3 * 1024 * 1024), "3.0 MB");
    }
}
