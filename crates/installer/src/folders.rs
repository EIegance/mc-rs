//! Where the game can be installed: the choices the setup offers (the user's local app data folder by default, Program Files, the root of
//! every other fixed drive, Browse...) and the checks on a folder (not a drive root, empty or an earlier install, room for the suite).

use crate::os::{Drive, EnvDir, Os, NAME};
use mc_update::suite::{DATA_DIR, INSTALLED_MANIFEST, INSTALLED_SIGNATURE, INSTALL_INFO, STAGING_DIR};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub label: String,
    pub path: PathBuf,
    /// Free bytes on its drive (None = unknown).
    pub free: Option<u64>,
    /// Needs an administrator (Program Files).
    pub admin: bool,
    pub recommended: bool,
}

/// `C` for `C:\x`, `c:/x` and `C:`; None for a relative or UNC path.
pub fn drive_letter(p: &Path) -> Option<char> {
    let s = p.to_string_lossy();
    let b = s.as_bytes();
    (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':').then(|| (b[0] as char).to_ascii_uppercase())
}

pub fn is_drive_root(p: &Path) -> bool {
    let s = p.to_string_lossy();
    let t = s.trim_end_matches(['\\', '/']);
    t.len() == 2 && drive_letter(p).is_some()
}

pub fn free_on(drives: &[Drive], p: &Path) -> Option<u64> {
    let l = drive_letter(p)?;
    drives.iter().find(|d| drive_letter(&d.root) == Some(l)).map(|d| d.free)
}

/// The offered folders, in the order shown: local app data (recommended), Program Files, then every other fixed drive's root.
pub fn locations(os: &dyn Os, drives: &[Drive]) -> Vec<Location> {
    let mut v = Vec::new();
    let local = os.env_dir(EnvDir::LocalAppData);
    if let Some(l) = &local {
        let path = l.join(NAME);
        v.push(Location { label: "Only for me (recommended)".into(), free: free_on(drives, &path), path, admin: false, recommended: true });
    }
    if let Some(pf) = os.env_dir(EnvDir::ProgramFiles) {
        let path = pf.join(NAME);
        v.push(Location { label: "For all users (Program Files; asks for administrator rights)".into(), free: free_on(drives, &path), path, admin: true, recommended: false });
    }
    let system = local.as_deref().and_then(drive_letter);
    for d in drives {
        if drive_letter(&d.root) == system {
            continue;
        }
        let path = PathBuf::from(format!("{}\\{NAME}", d.root.to_string_lossy().trim_end_matches(['\\', '/'])));
        v.push(Location { label: format!("Drive {}", d.root.to_string_lossy().trim_end_matches(['\\', '/'])), free: Some(d.free), path, admin: false, recommended: false });
    }
    v
}

/// What Browse... picked becomes the install folder: a new `Minecraft 1.6.4 RS` folder inside it, unless it is already named so, empty, or an install.
pub fn browse_target(picked: &Path) -> PathBuf {
    let named = picked.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(NAME));
    let empty = std::fs::read_dir(picked).map(|mut rd| rd.next().is_none()).unwrap_or(false);
    if named || empty || picked.join(INSTALL_INFO).is_file() {
        picked.to_path_buf()
    } else {
        picked.join(NAME)
    }
}

/// Whether `dir` holds only what an install that stopped half way leaves (an earlier setup that was cancelled, lost its connection, ran out of disk or
/// crashed, before `install-info.json` was written; installer audit 2026-11-22, finding 1): the staging folder, the setup's own bookkeeping files,
/// an empty or first-start-only `data`, and the program files the install record lists. Anything else makes it a foreign folder. A folder with
/// `install-info.json` is not looked at here (it is an install already).
pub fn is_failed_first_install(dir: &Path) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else { return false };
    let record: Vec<String> = crate::uninstall::record_files(dir).unwrap_or_default();
    let known_top = |name: &str| record.iter().any(|r| r.split('/').next().is_some_and(|c| c.eq_ignore_ascii_case(name)));
    let mut any = false;
    for e in rd.flatten() {
        any = true;
        let name = e.file_name().to_string_lossy().to_ascii_lowercase();
        let Ok(ft) = e.file_type() else { return false };
        let base = name.split(".old").next().unwrap_or(&name).to_string();
        let ok = match name.as_str() {
            n if n == STAGING_DIR || n == INSTALLED_MANIFEST || n == INSTALLED_SIGNATURE || n == INSTALL_INFO => true,
            "uninstall.exe" | "uninstall.exe.part" | "update-apply.log" | "launcher-update.log" => true,
            n if n == DATA_DIR => {
                // (only what the setup itself puts there: nothing, or its first-start launcher.json)
                ft.is_dir()
                    && std::fs::read_dir(e.path()).is_ok_and(|rd| rd.flatten().all(|d| d.file_name().to_string_lossy().eq_ignore_ascii_case("launcher.json")))
            }
            _ => known_top(&name) || (base != name && known_top(&base)),
        };
        if !ok {
            return false;
        }
    }
    any
}

/// Checks a folder before installing `need` bytes there. Err = the reason, shown to the user.
pub fn check_folder(dir: &Path, need: u64, drives: &[Drive]) -> Result<(), String> {
    if drive_letter(dir).is_none() && !dir.is_absolute() {
        return Err("Pick a full folder path, for example D:\\Minecraft 1.6.4 RS.".into());
    }
    if is_drive_root(dir) {
        return Err("Pick a folder, not a whole drive. The setup makes it if it does not exist (for example D:\\Minecraft 1.6.4 RS).".into());
    }
    if dir.is_file() {
        return Err("That path is a file.".into());
    }
    if dir.is_dir() && !dir.join(INSTALL_INFO).is_file() && !is_failed_first_install(dir) {
        let empty = std::fs::read_dir(dir).map(|mut rd| rd.next().is_none()).unwrap_or(false);
        if !empty {
            return Err("That folder already has files in it and is not an installation of this program. Pick an empty or new folder.".into());
        }
    }
    if let Some(free) = free_on(drives, dir) {
        // (the staging area, the uninstaller and the data folder need a little more than the files)
        let want = need + need / 10 + (64 << 20);
        if free < want {
            return Err(format!("Not enough room: {} needed, {} free on that drive.", fmt_bytes(want), fmt_bytes(free)));
        }
    }
    Ok(())
}

pub fn fmt_bytes(n: u64) -> String {
    const G: f64 = (1u64 << 30) as f64;
    const M: f64 = (1u64 << 20) as f64;
    if n as f64 >= G {
        format!("{:.1} GB", n as f64 / G)
    } else {
        format!("{:.0} MB", n as f64 / M)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::os::FakeOs;

    fn drives() -> Vec<Drive> {
        vec![
            Drive { root: "C:\\".into(), free: 50 << 30, total: 200 << 30 },
            Drive { root: "D:\\".into(), free: 400 << 30, total: 1000 << 30 },
            Drive { root: "E:\\".into(), free: 1 << 30, total: 2 << 30 },
        ]
    }

    #[test]
    fn the_offered_folders_are_appdata_program_files_and_the_other_drives() {
        let t = tempfile::tempdir().unwrap();
        let mut os = FakeOs::new(t.path());
        // (the fake's local app data is a temp path: on a Windows PC that is on C: and C: would not be offered again as a root; give it no drive)
        os.drives = drives();
        os.local_app_data = PathBuf::from("/appdata");
        let l = locations(&os, &os.drives);
        assert!(l[0].recommended && !l[0].admin && l[0].path.ends_with(NAME));
        assert!(l[1].admin && l[1].path.to_string_lossy().contains("Program Files"));
        let drive_paths: Vec<String> = l[2..].iter().map(|x| x.path.to_string_lossy().into_owned()).collect();
        assert_eq!(drive_paths, vec!["C:\\Minecraft 1.6.4 RS", "D:\\Minecraft 1.6.4 RS", "E:\\Minecraft 1.6.4 RS"]);
        assert_eq!(l[3].free, Some(400 << 30));
        assert!(l[3].label.contains("D:"));
    }

    #[test]
    fn the_system_drive_is_not_offered_as_a_root_again() {
        let t = tempfile::tempdir().unwrap();
        let mut os = FakeOs::new(t.path());
        os.local_app_data = PathBuf::from(r"C:\Users\gib\AppData\Local");
        os.program_files = PathBuf::from(r"C:\Program Files");
        let l = locations(&os, &drives());
        let paths: Vec<String> = l.iter().map(|x| x.path.to_string_lossy().replace('/', "\\")).collect();
        assert_eq!(paths, vec![r"C:\Users\gib\AppData\Local\Minecraft 1.6.4 RS", r"C:\Program Files\Minecraft 1.6.4 RS", r"D:\Minecraft 1.6.4 RS", r"E:\Minecraft 1.6.4 RS"]);
        assert_eq!(l[0].free, Some(50 << 30));
    }

    #[test]
    fn folder_checks_refuse_roots_files_foreign_folders_and_too_little_room() {
        let t = tempfile::tempdir().unwrap();
        let d = drives();
        let need = 900 << 20;
        assert!(check_folder(Path::new("D:\\"), need, &d).unwrap_err().contains("not a whole drive"));
        assert!(check_folder(Path::new("D:"), need, &d).is_err());
        assert!(check_folder(Path::new("relative\\dir"), need, &d).is_err());
        assert!(check_folder(Path::new("D:\\Minecraft 1.6.4 RS"), need, &d).is_ok());
        assert!(check_folder(Path::new("E:\\Minecraft 1.6.4 RS"), need, &d).unwrap_err().contains("Not enough room"));
        assert!(check_folder(Path::new("Z:\\Minecraft 1.6.4 RS"), need, &d).is_ok(), "an unknown drive is not blocked");
        let full = t.path().join("docs");
        std::fs::create_dir_all(&full).unwrap();
        std::fs::write(full.join("a.txt"), b"x").unwrap();
        assert!(check_folder(&full, 1, &[]).unwrap_err().contains("already has files"));
        std::fs::write(full.join(INSTALL_INFO), b"{}").unwrap();
        assert!(check_folder(&full, 1, &[]).is_ok(), "an earlier install can be installed over");
        let file = t.path().join("f");
        std::fs::write(&file, b"x").unwrap();
        assert!(check_folder(&file, 1, &[]).unwrap_err().contains("file"));
        assert!(check_folder(&t.path().join("new"), 1, &[]).is_ok());
    }

    #[test]
    fn a_folder_with_only_a_failed_first_install_is_accepted_but_a_foreign_one_is_not() {
        let t = tempfile::tempdir().unwrap();
        // a cancelled / failed web install: only the staging folder (blobs, a half download, the lock)
        let failed = t.path().join("failed");
        std::fs::create_dir_all(failed.join(STAGING_DIR).join("blobs")).unwrap();
        std::fs::write(failed.join(STAGING_DIR).join("blobs").join("ab12.part"), b"half").unwrap();
        assert!(is_failed_first_install(&failed));
        assert!(check_folder(&failed, 1, &[]).is_ok(), "setup resumes into it");
        // a crash after the swap, before the info file: the program files the record lists, the record, the uninstaller and a first-start data folder
        let swapped = t.path().join("swapped");
        std::fs::create_dir_all(swapped.join("data")).unwrap();
        std::fs::create_dir_all(swapped.join("vendor-private/1.6.4")).unwrap();
        std::fs::write(swapped.join("data/launcher.json"), b"{}").unwrap();
        std::fs::write(swapped.join("mc-launcher.exe"), b"MZ").unwrap();
        std::fs::write(swapped.join("mc-launcher.exe.old"), b"MZ").unwrap();
        std::fs::write(swapped.join("vendor-private/1.6.4/a.json"), b"{}").unwrap();
        std::fs::write(swapped.join("uninstall.exe"), b"MZ").unwrap();
        let m = mc_update::suite::testing::manifest_for("0.7.0", &[("mc-launcher.exe", b"MZ"), ("vendor-private/1.6.4/a.json", b"{}")]);
        std::fs::write(swapped.join(INSTALLED_MANIFEST), serde_json::to_vec(&m).unwrap()).unwrap();
        assert!(is_failed_first_install(&swapped));
        assert!(check_folder(&swapped, 1, &[]).is_ok());
        // a user's own file next to it, or a data folder with worlds: foreign
        std::fs::write(swapped.join("my-notes.txt"), b"x").unwrap();
        assert!(!is_failed_first_install(&swapped));
        assert!(check_folder(&swapped, 1, &[]).unwrap_err().contains("already has files"));
        let worlds = t.path().join("worlds");
        std::fs::create_dir_all(worlds.join(STAGING_DIR)).unwrap();
        std::fs::create_dir_all(worlds.join("data/saves")).unwrap();
        std::fs::write(worlds.join("data/saves/level.dat"), b"x").unwrap();
        assert!(!is_failed_first_install(&worlds));
        // an empty folder is not "a failed install" (it is simply empty)
        let empty = t.path().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert!(!is_failed_first_install(&empty) && check_folder(&empty, 1, &[]).is_ok());
    }

    #[test]
    fn browse_adds_the_product_folder_unless_the_pick_already_is_one() {
        let t = tempfile::tempdir().unwrap();
        let busy = t.path().join("Games");
        std::fs::create_dir_all(&busy).unwrap();
        std::fs::write(busy.join("x"), b"1").unwrap();
        assert_eq!(browse_target(&busy), busy.join(NAME));
        let empty = t.path().join("Empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert_eq!(browse_target(&empty), empty);
        let named = t.path().join(NAME);
        assert_eq!(browse_target(&named), named);
        let inst = t.path().join("Old");
        std::fs::create_dir_all(&inst).unwrap();
        std::fs::write(inst.join(INSTALL_INFO), b"{}").unwrap();
        assert_eq!(browse_target(&inst), inst);
    }

    #[test]
    fn sizes_read_naturally() {
        assert_eq!(fmt_bytes(300 << 20), "300 MB");
        assert_eq!(fmt_bytes(3 << 30), "3.0 GB");
        assert_eq!(drive_letter(Path::new("d:/x")), Some('D'));
        assert_eq!(drive_letter(Path::new("/usr")), None);
    }
}
