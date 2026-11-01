//! The uninstaller: removes the program files (the ones the install record lists, plus the setup's own extras), the shortcuts and the Windows
//! entry, and deletes `data\` only when asked (the default is to keep it). A folder is only touched when it has the setup's `install-info.json`.
//! Files that cannot be deleted (a program is still running) are reported and the entry stays, so the uninstall can be run again.

use crate::install::{read_info, UNINSTALLER};
use crate::os::Os;
use mc_update::suite::{self, SuiteManifest, DATA_DIR, INSTALLED_MANIFEST, INSTALLED_SIGNATURE, INSTALL_INFO, STAGING_DIR};
use std::path::{Path, PathBuf};

/// Used when the install record is missing: the programs of the suite (nothing else is guessed).
const FALLBACK_FILES: [&str; 8] = [
    "mc-launcher.exe",
    "mc-client.exe",
    "mc_serve.exe",
    "mc-server-manager.exe",
    "mc-world-studio.exe",
    "vcruntime140.dll",
    "vcruntime140_1.dll",
    "msvcp140.dll",
];

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub files_removed: usize,
    /// Files that could not be deleted (in use, or no right).
    pub failed: Vec<PathBuf>,
    pub data_deleted: bool,
    pub data_kept: bool,
    pub warnings: Vec<String>,
    /// Everything undone (shortcuts, entry, info file); false when `failed` is not empty.
    pub complete: bool,
}

fn local(dir: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(dir.to_path_buf(), |p, c| p.join(c))
}

/// The files of the suite as last installed (the record is read without the key: only names inside the install folder, never `data/`, count).
pub fn record_files(dir: &Path) -> Option<Vec<String>> {
    let m: SuiteManifest = serde_json::from_slice(&std::fs::read(dir.join(INSTALLED_MANIFEST)).ok()?).ok()?;
    Some(m.files.into_iter().map(|f| f.path).filter(|p| suite::valid_path(p)).collect())
}

pub fn dir_size(p: &Path) -> u64 {
    let Ok(md) = std::fs::symlink_metadata(p) else { return 0 };
    if md.is_file() {
        return md.len();
    }
    if !md.is_dir() {
        return 0;
    }
    std::fs::read_dir(p).map(|rd| rd.flatten().map(|e| dir_size(&e.path())).sum()).unwrap_or(0)
}

fn remove_file_force(p: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(p) {
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            if let Ok(md) = std::fs::metadata(p) {
                let mut perm = md.permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                perm.set_readonly(false);
                let _ = std::fs::set_permissions(p, perm);
            }
            std::fs::remove_file(p)
        }
        other => other,
    }
}

/// Deletes `p` if it is there; Err only for a file that is there and stays.
fn delete(p: &Path) -> Result<bool, ()> {
    if !p.exists() {
        return Ok(false);
    }
    remove_file_force(p).map(|()| true).map_err(|_| ())
}

fn prune_empty_parents(dir: &Path, mut from: Option<&Path>) {
    while let Some(d) = from {
        if d == dir || !d.starts_with(dir) || std::fs::remove_dir(d).is_err() {
            break;
        }
        from = d.parent();
    }
}

/// Removes the install. `delete_data` also deletes `<dir>\data`.
pub fn uninstall(os: &dyn Os, dir: &Path, delete_data: bool) -> Result<Report, String> {
    let info = read_info(dir).ok_or_else(|| format!("{} was not made by this setup ({INSTALL_INFO} is missing); nothing was removed.", dir.display()))?;
    let mut r = Report::default();
    let listed = record_files(dir);
    if listed.is_none() {
        r.warnings.push("The install record is missing, so only the known programs were removed.".into());
    }
    let rels: Vec<String> = listed.unwrap_or_else(|| FALLBACK_FILES.iter().map(|s| s.to_string()).collect());
    for rel in &rels {
        let p = local(dir, rel);
        // (a leftover `.old` copy of an updated program goes with it)
        let mut old = p.as_os_str().to_owned();
        old.push(".old");
        let _ = delete(Path::new(&old));
        match delete(&p) {
            Ok(true) => {
                r.files_removed += 1;
                prune_empty_parents(dir, p.parent());
            }
            Ok(false) => {}
            Err(()) => r.failed.push(p),
        }
    }
    let _ = std::fs::remove_dir_all(dir.join(STAGING_DIR));
    if !r.failed.is_empty() {
        r.warnings.push("Some files are in use. Close the game, the launcher, the Server Manager and World Studio and run the uninstall again.".into());
        r.data_kept = dir.join(DATA_DIR).exists();
        return Ok(r);
    }
    for lnk in &info.shortcuts {
        if let Err(()) = delete(lnk) {
            r.warnings.push(format!("The shortcut {} could not be deleted.", lnk.display()));
        }
    }
    if let Some(menu) = &info.start_menu_dir {
        let _ = std::fs::remove_dir(menu);
    }
    if info.uninstall_entry {
        if let Err(e) = os.remove_uninstall_entry(info.scope) {
            r.warnings.push(format!("The entry in Windows' app list could not be removed: {e}"));
        }
    }
    let data = dir.join(DATA_DIR);
    if delete_data {
        match std::fs::remove_dir_all(&data) {
            Ok(()) => r.data_deleted = true,
            Err(_) if !data.exists() => {}
            Err(e) => {
                r.failed.push(data.clone());
                r.warnings.push(format!("The data folder could not be deleted completely: {e}"));
            }
        }
    } else {
        r.data_kept = data.exists();
    }
    if !r.failed.is_empty() {
        return Ok(r);
    }
    for name in [INSTALLED_MANIFEST, INSTALLED_SIGNATURE, INSTALL_INFO] {
        let _ = delete(&dir.join(name));
    }
    // (the uninstall.exe that started this copy may need a moment to exit)
    for _ in 0..20 {
        if delete(&dir.join(UNINSTALLER)).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    // the folder itself goes only when nothing of the user's is left in it
    let _ = std::fs::remove_dir(dir);
    r.complete = true;
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::install::testkit::*;
    use crate::install::{install, Options, Source};
    use crate::os::{FakeOs, Scope};
    use std::sync::atomic::AtomicBool;

    fn installed(t: &Path, os: &FakeOs, name: &str) -> PathBuf {
        let (v, p, exe) = offline(t, &suite_files());
        let dir = t.join(name);
        let k = key();
        install(os, &Options { dir: dir.clone(), desktop_shortcut: true }, &v, &Source::Offline(p), &exe, Some(&k), &AtomicBool::new(false), &mut |_| {}).unwrap();
        dir
    }

    fn user_data(dir: &Path) {
        std::fs::create_dir_all(dir.join("data/client-rust/saves/W")).unwrap();
        std::fs::write(dir.join("data/client-rust/saves/W/level.dat"), b"world").unwrap();
    }

    #[test]
    fn the_default_removes_the_program_and_keeps_the_data() {
        let t = tempfile::tempdir().unwrap();
        let os = FakeOs::new(t.path());
        let dir = installed(t.path(), &os, "A");
        user_data(&dir);
        let r = uninstall(&os, &dir, false).unwrap();
        assert!(r.complete && r.data_kept && !r.data_deleted && r.failed.is_empty(), "{r:?}");
        assert_eq!(r.files_removed, suite_files().len());
        assert_eq!(std::fs::read(dir.join("data/client-rust/saves/W/level.dat")).unwrap(), b"world");
        // only data remains
        let left: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(left, vec!["data".to_string()]);
        // shortcuts and the app-list entry are gone, the Start menu folder too
        assert!(os.registry.borrow().is_empty());
        assert!(!t.path().join("user/Programs").join(crate::os::NAME).exists());
        assert!(!t.path().join("user/Desktop").join(format!("{}.lnk", crate::os::NAME)).exists());
    }

    #[test]
    fn deleting_the_data_too_removes_the_whole_folder_and_only_on_request() {
        let t = tempfile::tempdir().unwrap();
        let os = FakeOs::new(t.path());
        let dir = installed(t.path(), &os, "A");
        user_data(&dir);
        let r = uninstall(&os, &dir, true).unwrap();
        assert!(r.complete && r.data_deleted && !r.data_kept);
        assert!(!dir.exists());
    }

    #[test]
    fn a_file_of_the_user_in_the_install_folder_survives() {
        let t = tempfile::tempdir().unwrap();
        let os = FakeOs::new(t.path());
        let dir = installed(t.path(), &os, "A");
        std::fs::write(dir.join("my notes.txt"), b"keep").unwrap();
        std::fs::create_dir_all(dir.join("vendor-private/mine")).unwrap();
        std::fs::write(dir.join("vendor-private/mine/x.txt"), b"keep").unwrap();
        let r = uninstall(&os, &dir, true).unwrap();
        assert!(r.complete);
        assert_eq!(std::fs::read(dir.join("my notes.txt")).unwrap(), b"keep");
        assert_eq!(std::fs::read(dir.join("vendor-private/mine/x.txt")).unwrap(), b"keep");
        assert!(!dir.join("mc-launcher.exe").exists() && !dir.join("vendor-private/1.6.4").exists());
    }

    #[test]
    fn a_folder_that_is_not_ours_is_refused_and_untouched() {
        let t = tempfile::tempdir().unwrap();
        let os = FakeOs::new(t.path());
        let dir = t.path().join("Documents");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("mc-launcher.exe"), b"x").unwrap();
        assert!(uninstall(&os, &dir, true).unwrap_err().contains("not made by this setup"));
        assert!(dir.join("mc-launcher.exe").exists());
    }

    #[test]
    fn a_tampered_record_cannot_reach_outside_the_install_or_into_data() {
        let t = tempfile::tempdir().unwrap();
        let os = FakeOs::new(t.path());
        let dir = installed(t.path(), &os, "A");
        user_data(&dir);
        let outside = t.path().join("outside.txt");
        std::fs::write(&outside, b"mine").unwrap();
        let m = std::fs::read_to_string(dir.join(INSTALLED_MANIFEST)).unwrap();
        let evil = m.replacen("mc-client.exe", "../outside.txt", 1).replacen("mc-world-studio.exe", "data/client-rust/saves/W/level.dat", 1);
        std::fs::write(dir.join(INSTALLED_MANIFEST), evil).unwrap();
        let r = uninstall(&os, &dir, false).unwrap();
        assert!(r.complete);
        assert_eq!(std::fs::read(&outside).unwrap(), b"mine");
        assert_eq!(std::fs::read(dir.join("data/client-rust/saves/W/level.dat")).unwrap(), b"world");
    }

    #[test]
    fn without_a_record_only_the_known_programs_go() {
        let t = tempfile::tempdir().unwrap();
        let os = FakeOs::new(t.path());
        let dir = installed(t.path(), &os, "A");
        std::fs::remove_file(dir.join(INSTALLED_MANIFEST)).unwrap();
        let r = uninstall(&os, &dir, false).unwrap();
        assert!(r.warnings.iter().any(|w| w.contains("record is missing")));
        assert!(!dir.join("mc-launcher.exe").exists());
        assert!(dir.join("vendor-private/1.6.4/1.6.4.json").exists(), "assets are not guessed");
        assert!(r.complete);
    }

    #[cfg(unix)]
    #[test]
    fn files_that_cannot_be_deleted_keep_the_entry_so_it_can_be_run_again() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let os = FakeOs::new(t.path());
        let dir = installed(t.path(), &os, "A");
        // (a directory that cannot be written to: its files cannot be deleted; running as root would delete them anyway)
        let sub = dir.join("vendor-private/1.6.4");
        std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o555)).unwrap();
        if std::fs::write(sub.join("probe"), b"x").is_ok() {
            std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o755)).unwrap();
            return;
        }
        let r = uninstall(&os, &dir, false).unwrap();
        std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!r.complete && !r.failed.is_empty());
        assert!(!os.registry.borrow().is_empty(), "the entry stays");
        assert!(dir.join(INSTALL_INFO).exists());
        assert_eq!(read_info(&dir).unwrap().scope, Scope::User);
        let r = uninstall(&os, &dir, false).unwrap();
        assert!(r.complete, "{r:?}");
    }
}
