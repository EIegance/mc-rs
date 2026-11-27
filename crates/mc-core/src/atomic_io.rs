//! SAVE-AUDIT 5/6: one way to replace a file without a window in which it is empty, partial or missing: the bytes go to `<file>.tmp`,
//! are synced, and the temporary file is renamed over the original (`rename` replaces an existing file on Windows too). A crash, a full
//! disk or a locked file leaves the old file whole. On Unix the folder is synced afterwards so that the rename survives a power loss.

use std::io::Write;
use std::path::{Path, PathBuf};

/// `<path>.tmp` (the name is appended, an existing extension is kept: `a.dat` -> `a.dat.tmp`).
pub fn tmp_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".tmp");
    path.with_file_name(name)
}

/// Replaces `path` with `data` atomically. The temporary file is removed again when anything fails.
pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = tmp_path(path);
    let result = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        // (SAVE-LOAD-FIX S5: Windows refuses a rename over a file a scanner or backup tool holds open for a moment: retried a few times)
        let mut attempt = 1;
        while let Err(e) = std::fs::rename(&tmp, path) {
            if attempt >= 4 {
                return Err(e);
            }
            attempt += 1;
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        sync_parent(path);
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// [`write_atomic`] for text (the extension config files of the server: SAVE-FIX-D, a full disk or a crash never leaves them truncated).
pub fn write_atomic_text(path: &Path, text: impl AsRef<[u8]>) -> std::io::Result<()> {
    write_atomic(path, text.as_ref())
}

/// SAVE-LOAD-FIX: reads a file that may legitimately not exist. `Ok(None)` is only "not found"; any other error (a sharing violation
/// of an antivirus / backup tool, a permission error, a directory in its place) is retried a few times (`tries` reads, `pause` apart)
/// and then returned, so a caller never mistakes an existing-but-unreadable file for an absent one (and never overwrites it).
pub fn read_existing_retry(path: &Path, tries: u32, pause: std::time::Duration) -> std::io::Result<Option<Vec<u8>>> {
    let mut attempt = 1;
    loop {
        match std::fs::read(path) {
            Ok(b) => return Ok(Some(b)),
            // (a path below a plain file cannot exist either)
            Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => return Ok(None),
            Err(e) if attempt >= tries.max(1) => return Err(e),
            Err(_) => {
                attempt += 1;
                std::thread::sleep(pause);
            }
        }
    }
}

/// [`read_existing_retry`] with the retry the game uses (4 reads, 150 ms apart: a scanner holds a file for a moment).
pub fn read_existing(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    read_existing_retry(path, 4, std::time::Duration::from_millis(150))
}

/// Makes a rename durable (a no-op on Windows, where a folder cannot be opened for it).
fn sync_parent(path: &Path) {
    #[cfg(unix)]
    if let Some(parent) = path.parent() {
        let parent = if parent.as_os_str().is_empty() { Path::new(".") } else { parent };
        if let Ok(d) = std::fs::File::open(parent) {
            let _ = d.sync_all();
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_atomic_text_replaces_the_file_and_a_failure_leaves_it_whole() {
        let d = std::env::temp_dir().join(format!("mcrs-atomic-text-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("x-config.properties");
        write_atomic_text(&f, "one\n").unwrap();
        write_atomic_text(&f, String::from("two\n")).unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "two\n");
        std::fs::create_dir(tmp_path(&f)).unwrap();
        assert!(write_atomic_text(&f, "three").is_err());
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "two\n");
        let _ = std::fs::remove_dir_all(&d);
    }

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mcrs-atomic-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn read_existing_tells_absent_from_unreadable() {
        let d = temp("readex");
        let none = d.join("nope.dat");
        assert!(read_existing_retry(&none, 2, std::time::Duration::ZERO).unwrap().is_none());
        let f = d.join("a.dat");
        std::fs::write(&f, b"x").unwrap();
        assert_eq!(read_existing_retry(&f, 2, std::time::Duration::ZERO).unwrap().unwrap(), b"x");
        // a directory where the file should be: exists, cannot be read
        let dir = d.join("b.dat");
        std::fs::create_dir(&dir).unwrap();
        assert!(read_existing_retry(&dir, 2, std::time::Duration::ZERO).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn replaces_an_existing_file_and_leaves_no_temporary() {
        let d = temp("replace");
        let f = d.join("a.dat");
        std::fs::write(&f, b"old old old").unwrap();
        write_atomic(&f, b"new").unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"new");
        assert!(!tmp_path(&f).exists());
        write_atomic(&d.join("fresh.dat"), b"x").unwrap();
        assert_eq!(std::fs::read(d.join("fresh.dat")).unwrap(), b"x");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_failure_keeps_the_old_file_whole() {
        let d = temp("fail");
        let f = d.join("a.dat");
        std::fs::write(&f, b"keep me").unwrap();
        // the target is a folder: the rename fails after the temporary file was written
        let target = d.join("dir.dat");
        std::fs::create_dir_all(target.join("inner")).unwrap();
        assert!(write_atomic(&target, b"data").is_err());
        assert!(!tmp_path(&target).exists(), "the temporary file is removed again");
        // the folder of the temporary file is missing: nothing is created, the old file is untouched
        assert!(write_atomic(&d.join("missing").join("b.dat"), b"data").is_err());
        assert_eq!(std::fs::read(&f).unwrap(), b"keep me");
        let _ = std::fs::remove_dir_all(&d);
    }
}
