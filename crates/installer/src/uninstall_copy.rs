//! The copy of `uninstall.exe` that does the real uninstall (a program cannot delete the file it runs from). Update audit 2026-11-11, finding 1: the
//! elevated copy used to be `%TEMP%\mc-rs-uninstall-<pid>.exe` - a predictable name in a folder the normal user (or malware running as that user)
//! can write to, so it could be swapped between the copy and the start. Now:
//! - an elevated uninstall (a Program Files install) copies into a new private folder `<Windows>\Temp\mc-rs-uninstall-<random>\`: the default
//!   ACL of the `Temp` folder lets users create entries but gives them nothing in a folder an administrator created, so it is admin-only;
//! - the name always carries a random part, and the file is created with `create_new` (never opens an existing file or follows a planted link).
//!   A user-level uninstall (no elevation) still uses the user's temp folder: it runs with the user's own rights, nothing is gained by swapping it.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const COPY_PREFIX: &str = "mc-rs-uninstall-";

/// A random 64-bit nonce (std's per-process random hasher seed plus the pid, time and a counter).
pub fn nonce() -> String {
    let mut h = RandomState::new().build_hasher();
    h.write_u32(std::process::id());
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    format!("{:016x}", h.finish())
}

/// Where the copy goes: `(folder, file name)`. `private` = an elevated uninstall (own new folder below the Windows temp folder).
pub fn plan(private: bool, windows_temp: &Path, user_temp: &Path, nonce: &str) -> (PathBuf, PathBuf) {
    if private {
        let dir = windows_temp.join(format!("{COPY_PREFIX}{nonce}"));
        (dir.clone(), dir.join("uninstall.exe"))
    } else {
        (user_temp.to_path_buf(), user_temp.join(format!("{COPY_PREFIX}{nonce}.exe")))
    }
}

/// Whether `exe` is such a copy (it deletes itself after it has exited): its own private folder, or the prefixed name.
pub fn is_copy(exe: &Path) -> bool {
    let named = exe.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(COPY_PREFIX));
    let private = exe.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(COPY_PREFIX));
    named || private
}

/// The `cmd /C` text that deletes the copy after a pause (and its private folder when it has one).
#[cfg_attr(not(windows), allow(dead_code))] // (only the Windows `delete_file_later` runs it)
pub fn delete_command(file: &Path) -> String {
    let mut s = format!("ping -n 4 127.0.0.1 >nul & del /f /q \"{}\"", file.display());
    if let Some(dir) = file.parent().filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(COPY_PREFIX))) {
        s.push_str(&format!(" & rd \"{}\"", dir.display()));
    }
    s
}

/// Copies `exe` to a fresh file following [`plan`] and returns its path. The folder of a private copy is made with `create_dir` (fails when it
/// already exists, so an attacker cannot pre-create it) and the file with `create_new`.
pub fn make(exe: &Path, private: bool, windows_temp: &Path, user_temp: &Path) -> std::io::Result<PathBuf> {
    let (dir, file) = plan(private, windows_temp, user_temp, &nonce());
    if private {
        std::fs::create_dir(&dir)?;
    }
    let mut src = std::fs::File::open(exe)?;
    let mut dst = std::fs::OpenOptions::new().write(true).create_new(true).open(&file)?;
    std::io::copy(&mut src, &mut dst)?;
    dst.flush()?;
    Ok(file)
}

/// The Windows temp folder (`<Windows>\Temp`), the parent of the system folder plus `Temp`.
pub fn windows_temp() -> PathBuf {
    mc_update::sysutil::system_dir().parent().map(|w| w.join("Temp")).unwrap_or_else(|| PathBuf::from(r"C:\Windows\Temp"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_elevated_copy_gets_its_own_random_folder_below_the_windows_temp() {
        let w = Path::new("W/Temp");
        let u = Path::new("U/Temp");
        let (dir, file) = plan(true, w, u, "00aa");
        assert_eq!(dir, w.join("mc-rs-uninstall-00aa"));
        assert_eq!(file, dir.join("uninstall.exe"));
        assert!(!file.starts_with(u), "never the user's temp folder");
        let (dir, file) = plan(false, w, u, "00aa");
        assert_eq!(dir, u);
        assert_eq!(file, u.join("mc-rs-uninstall-00aa.exe"));
        assert_ne!(nonce(), nonce(), "no predictable name (the pid alone was the old one)");
    }

    #[test]
    fn the_copy_is_made_fresh_and_never_over_an_existing_file() {
        let t = tempfile::tempdir().unwrap();
        let exe = t.path().join("uninstall.exe");
        std::fs::write(&exe, b"MZ-the-uninstaller").unwrap();
        let (win, user) = (t.path().join("win"), t.path().join("user"));
        std::fs::create_dir_all(&win).unwrap();
        std::fs::create_dir_all(&user).unwrap();
        let a = make(&exe, true, &win, &user).unwrap();
        assert!(a.starts_with(&win) && a.parent().unwrap() != win, "{a:?}");
        assert_eq!(std::fs::read(&a).unwrap(), b"MZ-the-uninstaller");
        let b = make(&exe, true, &win, &user).unwrap();
        assert_ne!(a, b);
        let c = make(&exe, false, &win, &user).unwrap();
        assert_eq!(c.parent().unwrap(), user);
        // a planted file at the planned name is refused, not overwritten
        let (_, planted) = plan(false, &win, &user, "beef");
        std::fs::write(&planted, b"evil").unwrap();
        let again = std::fs::OpenOptions::new().write(true).create_new(true).open(&planted);
        assert!(again.is_err());
        assert_eq!(std::fs::read(&planted).unwrap(), b"evil");
        // a missing source is an error, not a panic
        assert!(make(&t.path().join("nope.exe"), false, &win, &user).is_err());
    }

    #[test]
    fn a_copy_is_recognised_and_deleted_with_its_folder() {
        assert!(is_copy(Path::new(r"C:\Windows\Temp\mc-rs-uninstall-0a\uninstall.exe")));
        assert!(is_copy(Path::new(r"C:\Users\x\AppData\Local\Temp\mc-rs-uninstall-0a.exe")));
        assert!(!is_copy(Path::new(r"C:\Program Files\Minecraft 1.6.4 RS\uninstall.exe")));
        let c = delete_command(Path::new("W/Temp/mc-rs-uninstall-0a/uninstall.exe"));
        assert!(c.contains("del /f /q") && c.contains("& rd \"W/Temp/mc-rs-uninstall-0a\""), "{c}");
        assert!(!delete_command(Path::new("U/Temp/mc-rs-uninstall-0a.exe")).contains("rd "));
    }
}
