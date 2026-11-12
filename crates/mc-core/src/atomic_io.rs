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
        std::fs::rename(&tmp, path)?;
        sync_parent(path);
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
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

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mcrs-atomic-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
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
