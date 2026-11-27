//! The worlds of a profile: list, backup to a zip, restore, delete.

use crate::profiles::{copy_tree, has_level};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub struct WorldInfo {
    pub name: String,
    pub size: u64,
    pub files: u64,
    /// `size` and `files` are measured (the quick list leaves them at 0 until [`measure`] has run, off the UI thread).
    pub sized: bool,
    pub dims: Vec<&'static str>,
}

/// The folder name prefix of a half-done import or restore (`<prefix><name>`): never listed as a server or a world, and swept at the start.
pub const TMP_PREFIX: &str = ".mgr-tmp-";

/// The folders of the profile with a `level.dat`, with their sizes (walks every file: not for the UI thread of a big world, see [`list_quick`]).
#[cfg_attr(not(test), allow(dead_code))]
pub fn list(profile_dir: &Path) -> Vec<WorldInfo> {
    let mut v = list_quick(profile_dir);
    for w in &mut v {
        let (files, size) = tree_size(&profile_dir.join(&w.name));
        (w.files, w.size, w.sized) = (files, size, true);
    }
    v
}

/// [`list`] without the sizes (a directory listing only).
pub fn list_quick(profile_dir: &Path) -> Vec<WorldInfo> {
    let mut v: Vec<WorldInfo> = std::fs::read_dir(profile_dir)
        .map(|d| {
            d.flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && !e.file_name().to_string_lossy().starts_with(TMP_PREFIX) && has_level(&e.path()))
                .map(|e| WorldInfo {
                    name: e.file_name().to_string_lossy().to_string(),
                    size: 0,
                    files: 0,
                    sized: false,
                    dims: ["DIM-1", "DIM1"].into_iter().filter(|n| e.path().join(n).is_dir()).collect(),
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|w| w.name.to_lowercase());
    v
}

/// `(name, files, bytes)` of each named world folder (the background size scan of the Worlds tab).
pub fn measure(profile_dir: &Path, names: &[String]) -> Vec<(String, u64, u64)> {
    names
        .iter()
        .map(|n| {
            let (f, b) = tree_size(&profile_dir.join(n));
            (n.clone(), f, b)
        })
        .collect()
}

/// `(files, bytes)` of a tree. Links and junctions are not followed (a looped junction must not recurse for ever).
pub fn tree_size(dir: &Path) -> (u64, u64) {
    let (mut files, mut bytes) = (0, 0);
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let Ok(t) = e.file_type() else { continue };
            if t.is_symlink() {
                continue;
            }
            if t.is_dir() {
                let (f, b) = tree_size(&e.path());
                files += f;
                bytes += b;
            } else if let Ok(m) = e.metadata() {
                files += 1;
                bytes += m.len();
            }
        }
    }
    (files, bytes)
}

/// `YYYYMMDD-HHMMSS` (UTC) of a unix time.
pub fn stamp(unix_secs: u64) -> String {
    let days = (unix_secs / 86_400) as i64;
    let rem = unix_secs % 86_400;
    // civil from days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}{m:02}{d:02}-{:02}{:02}{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

pub fn now_stamp() -> String {
    stamp(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0))
}

/// Zips `<profile>/<world>` into `backups_dir/<world>-<stamp>.zip` (entries `<world>/...`, `session.lock` left out). Returns the zip.
pub fn backup(profile_dir: &Path, world: &str, backups_dir: &Path, stamp: &str) -> Result<PathBuf, String> {
    let src = profile_dir.join(world);
    if !has_level(&src) {
        return Err(format!("'{world}' is not a world (no level.dat)."));
    }
    std::fs::create_dir_all(backups_dir).map_err(|e| format!("{}: {e}", backups_dir.display()))?;
    // (SAVE-FIX-D F11: the zip can be as large as the world: not started when the drive would be left nearly full, a running server's saves would fail)
    check_backup_space(tree_size(&src).1 / 2, mc_update::sysutil::free_space(backups_dir))?;
    let zip_path = backups_dir.join(format!("{world}-{stamp}.zip"));
    // written under `.zip.part`, synced, then renamed: a closed program or a power cut never leaves a short file that looks like a backup
    // (a task never runs twice at once, so every `.part` still here is a leftover)
    sweep_parts(backups_dir);
    let part = backups_dir.join(format!("{world}-{stamp}.zip.part"));
    let file = std::fs::File::create(&part).map_err(|e| format!("{}: {e}", part.display()))?;
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let result = add_dir(&mut zip, &src, world, opts)
        .and_then(|_| zip.finish().map_err(|e| e.to_string()))
        .and_then(|w| w.into_inner().map_err(|e| e.to_string()))
        .and_then(|f| f.sync_all().map_err(|e| e.to_string()))
        .and_then(|()| std::fs::rename(&part, &zip_path).map_err(|e| format!("{}: {e}", zip_path.display())));
    if let Err(e) = result {
        let _ = std::fs::remove_file(&part);
        return Err(format!("backup of '{world}': {e}"));
    }
    Ok(zip_path)
}

/// Free space that stays after a backup (a running server still has to save).
pub const BACKUP_MIN_FREE: u64 = 512 << 20;

/// `Err` when a file of about `world_bytes` would leave less than [`BACKUP_MIN_FREE`] free; `free` None = unknown, allowed.
pub fn check_backup_space(world_bytes: u64, free: Option<u64>) -> Result<(), String> {
    match free {
        Some(free) if free < world_bytes.saturating_add(BACKUP_MIN_FREE) => Err(format!(
            "Not enough free disk space for the backup: about {} MB are needed and {} MB are free (at least {} MB must stay free).",
            world_bytes >> 20,
            free >> 20,
            BACKUP_MIN_FREE >> 20
        )),
        _ => Ok(()),
    }
}

/// Removes the unfinished backups (`*.zip.part`) a closed program left.
fn sweep_parts(backups_dir: &Path) {
    if let Ok(rd) = std::fs::read_dir(backups_dir) {
        for e in rd.flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".zip.part")) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn add_dir<W: Write + std::io::Seek>(zip: &mut zip::ZipWriter<W>, dir: &Path, prefix: &str, opts: zip::write::SimpleFileOptions) -> Result<(), String> {
    let mut entries: Vec<_> = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().to_string();
        let path = e.path();
        let entry = format!("{prefix}/{name}");
        // links and junctions are not followed (one to another drive would copy that drive into the zip, a looped one never ends; after a
        // restore it would be a real folder): left out, with a line in the log
        if e.file_type().is_ok_and(|t| t.is_symlink()) {
            eprintln!("backup: skipped the link {}", path.display());
            continue;
        }
        if path.is_dir() {
            zip.add_directory(format!("{entry}/"), opts).map_err(|e| e.to_string())?;
            add_dir(zip, &path, &entry, opts)?;
        } else if name != "session.lock" {
            zip.start_file(&entry, opts).map_err(|e| e.to_string())?;
            let mut f = std::fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let mut buf = vec![0u8; 1 << 16];
            loop {
                let n = f.read(&mut buf).map_err(|e| format!("{}: {e}", path.display()))?;
                if n == 0 {
                    break;
                }
                zip.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}

/// The backups of a profile (`<world>-<stamp>.zip`), newest first, with their sizes.
pub fn list_backups(backups_dir: &Path) -> Vec<(PathBuf, u64)> {
    let mut v: Vec<(PathBuf, u64)> = std::fs::read_dir(backups_dir)
        .map(|d| {
            d.flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "zip"))
                .map(|e| (e.path(), e.metadata().map(|m| m.len()).unwrap_or(0)))
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| b.0.file_name().cmp(&a.0.file_name()));
    v
}

/// Restores a backup zip into the profile. The zip is extracted next to the world under a temporary name and only renamed to the world's
/// name at the very end, so a failure (or a closed program) never leaves a half world under the real name. A world folder of the same name
/// is not overwritten: it is renamed `<world>.before-restore-<stamp>` just before (delete it on the Worlds tab when it is not needed).
/// The zip must hold a world (`<world>/level.dat`). Returns the world's name.
pub fn restore(profile_dir: &Path, zip_path: &Path, stamp: &str) -> Result<String, String> {
    let file = std::fs::File::open(zip_path).map_err(|e| format!("{}: {e}", zip_path.display()))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("{}: not a readable zip ({e})", zip_path.display()))?;
    // the single top-level folder
    let mut top: Option<String> = None;
    let mut has_level_file = false;
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(path) = entry.enclosed_name() else { return Err(format!("unsafe path in the zip: {}", entry.name().map(|n| n.to_string()).unwrap_or_default())) };
        let first = path.components().next().map(|c| c.as_os_str().to_string_lossy().to_string()).unwrap_or_default();
        if path.components().count() == 2 && !entry.is_dir() && path.file_name().is_some_and(|n| n == "level.dat" || n == "level.dat_old") {
            has_level_file = true;
        }
        match &top {
            None => top = Some(first),
            Some(t) if *t != first => return Err("the zip holds more than one top-level folder: it is not a world backup".to_string()),
            _ => {}
        }
    }
    let world = top.ok_or("the zip is empty")?;
    crate::profiles::valid_world_folder(&world).map_err(|e| format!("the world folder in the zip: {e}"))?;
    if !has_level_file {
        return Err(format!("the zip has no {world}/level.dat: it is not a world backup (nothing was changed)."));
    }
    let dest = profile_dir.join(&world);
    // extract under a temporary folder name: <profile>/.mgr-tmp-<world>-<stamp>/<world>/...
    let tmp = profile_dir.join(format!("{TMP_PREFIX}{world}-{stamp}"));
    let _ = std::fs::remove_dir_all(&tmp);
    let extracted = (|| -> Result<(), String> {
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
            let Some(rel) = entry.enclosed_name() else { continue };
            let out = tmp.join(rel);
            if entry.is_dir() {
                std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            } else {
                if let Some(p) = out.parent() {
                    std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
                }
                let mut f = std::fs::File::create(&out).map_err(|e| format!("{}: {e}", out.display()))?;
                std::io::copy(&mut entry, &mut f).map_err(|e| format!("{}: {e}", out.display()))?;
            }
        }
        // (M2: the restored world is another world to the clients' caches: a new identity at its next start)
        drop_identity(&tmp.join(&world))
    })();
    if let Err(e) = extracted {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e);
    }
    // the swap: the old world aside, the new one in; a failed second rename puts the old one back (`level-name` must not point at nothing)
    let mut moved_away: Option<PathBuf> = None;
    if dest.exists() {
        let moved = profile_dir.join(format!("{world}.before-restore-{stamp}"));
        if let Err(e) = std::fs::rename(&dest, &moved) {
            let _ = std::fs::remove_dir_all(&tmp);
            return Err(format!("could not move the existing world away: {e}"));
        }
        moved_away = Some(moved);
    }
    if let Err(e) = std::fs::rename(tmp.join(&world), &dest) {
        let back = match &moved_away {
            Some(moved) => std::fs::rename(moved, &dest).map_err(|e2| format!(" (the old world stays as {}: {e2})", moved.display())).err().unwrap_or_default(),
            None => String::new(),
        };
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(format!("could not put the restored world in place: {e}{back}"));
    }
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(world)
}

/// The identity files of a world's distant-terrain caches: the world id the clients key their client-built LOD folder by (`mc_core::lod_seed::WORLD_ID_FILE`) and
/// the uid of the server-fed store (`<world>/lod/uid.txt`, mc-server `lod_service`). A copy of a world must not carry them (LOD cache fix M2): two worlds, or a world
/// and its restored backup, with one id would share (and mix) the clients' cached far terrain. The server makes new ones at its next start.
const IDENTITY_FILES: [&str; 2] = ["mcrs-world-id.txt", "lod/uid.txt"];

/// Removes the identity files of the world folder `dir` (a missing one is fine).
pub fn drop_identity(dir: &Path) -> Result<(), String> {
    for f in IDENTITY_FILES {
        let p = dir.join(f);
        match std::fs::remove_file(&p) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", p.display())),
        }
    }
    Ok(())
}

pub fn delete(profile_dir: &Path, world: &str) -> Result<(), String> {
    let dir = profile_dir.join(world);
    if world.is_empty() || world.contains(['/', '\\']) || !has_level(&dir) {
        return Err(format!("'{world}' is not a world folder."));
    }
    std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))
}

/// Copies a world folder into the profile under a new name (a duplicate to try something on).
pub fn duplicate(profile_dir: &Path, world: &str, new_name: &str) -> Result<(), String> {
    crate::profiles::valid_world_folder(new_name)?;
    let dest = profile_dir.join(new_name);
    if dest.exists() {
        return Err(format!("'{new_name}' exists already."));
    }
    check_backup_space(tree_size(&profile_dir.join(world)).1, mc_update::sysutil::free_space(profile_dir))?;
    copy_tree(&profile_dir.join(world), &dest, &["session.lock"])?;
    // (M2: the copy is another world: it gets its own identity at its first start, the clients' cached far terrain of the original is not shown for it)
    drop_identity(&dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SAVE-FIX-D F11: a backup needs the world's (compressed) size plus a reserve; an unknown free size does not block.
    #[test]
    fn a_backup_below_the_free_space_is_refused() {
        assert!(check_backup_space(1 << 30, Some(2 << 30)).is_ok());
        let e = check_backup_space(1 << 30, Some((1 << 30) + (100 << 20))).unwrap_err();
        assert!(e.contains("Not enough free disk space"), "{e}");
        assert!(check_backup_space(1 << 30, None).is_ok());
        assert!(check_backup_space(0, Some(0)).is_err(), "the reserve must stay free");
        assert!(check_backup_space(u64::MAX, Some(u64::MAX - 1)).is_err(), "no overflow");
    }

    fn write(p: &Path, text: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    #[test]
    fn stamps_are_utc_dates() {
        assert_eq!(stamp(0), "19700101-000000");
        assert_eq!(stamp(1_792_540_800 + 3661), "20261021-010101");
        assert_eq!(stamp(951_782_400), "20000229-000000");
    }

    #[test]
    fn a_failed_restore_puts_the_old_world_back() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = tmp.path().join("p");
        write(&profile.join("world/level.dat"), "OLD");
        // a zip whose second entry cannot be created ("a" is a file, then a folder inside it)
        let zip_path = tmp.path().join("bad.zip");
        {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            for (n, body) in [("world/level.dat", "NEW"), ("world/a", "x"), ("world/a/b", "y")] {
                z.start_file(n, o).unwrap();
                z.write_all(body.as_bytes()).unwrap();
            }
            z.finish().unwrap();
        }
        assert!(restore(&profile, &zip_path, "20261020-130000").is_err());
        assert_eq!(std::fs::read_to_string(profile.join("world/level.dat")).unwrap(), "OLD", "the original world is back under its name");
        assert!(!profile.join("world.before-restore-20261020-130000").exists());
        assert!(!profile.join("world/a").exists(), "nothing of the partial restore is left");
    }

    #[test]
    fn a_zip_without_level_dat_is_refused_and_nothing_moves() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = tmp.path().join("p");
        write(&profile.join("world/level.dat"), "OLD");
        let zip_path = tmp.path().join("notaworld.zip");
        {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
            z.start_file("world/readme.txt", zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(b"x").unwrap();
            z.finish().unwrap();
        }
        let e = restore(&profile, &zip_path, "20261122-100000").unwrap_err();
        assert!(e.contains("level.dat"), "{e}");
        assert_eq!(std::fs::read_to_string(profile.join("world/level.dat")).unwrap(), "OLD");
        assert_eq!(std::fs::read_dir(&profile).unwrap().count(), 1, "no moved-aside folder, no temporary folder");
    }

    #[test]
    fn a_restore_builds_the_world_under_a_temporary_name_and_leaves_none_behind() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = tmp.path().join("p");
        write(&profile.join("world/level.dat"), "L1");
        write(&profile.join("world/region/r.mca"), "R");
        let zip = backup(&profile, "world", &tmp.path().join("b"), "20261122-100000").unwrap();
        // a leftover of a closed program (same temporary name) is swept; temporary folders are not worlds
        write(&profile.join(format!("{TMP_PREFIX}world-20261122-110000/world/level.dat")), "HALF");
        assert_eq!(list(&profile).len(), 1, "a half-done folder is not listed as a world");
        restore(&profile, &zip, "20261122-110000").unwrap();
        let names: Vec<String> = std::fs::read_dir(&profile).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        assert!(!names.iter().any(|n| n.starts_with(TMP_PREFIX)), "{names:?}");
        assert_eq!(std::fs::read_to_string(profile.join("world/region/r.mca")).unwrap(), "R");
    }

    #[test]
    fn the_quick_list_has_no_sizes_and_the_scan_fills_them_without_following_links() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = tmp.path().join("p");
        write(&profile.join("world/level.dat"), "12345");
        write(&profile.join("world/region/r.mca"), "123");
        let q = list_quick(&profile);
        assert_eq!((q.len(), q[0].sized, q[0].files), (1, false, 0));
        assert_eq!(measure(&profile, &["world".to_string()]), [("world".to_string(), 2, 8)]);
        #[cfg(unix)]
        {
            // a link back to the profile folder: the walk must end and not count it
            std::os::unix::fs::symlink(&profile, profile.join("world/loop")).unwrap();
            assert_eq!(tree_size(&profile.join("world")), (2, 8));
        }
    }

    #[test]
    fn a_world_is_backed_up_restored_and_deleted() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = tmp.path().join("p");
        let w = profile.join("world");
        write(&w.join("level.dat"), "L1");
        write(&w.join("session.lock"), "lock");
        write(&w.join("region/r.0.0.mca"), "R1");
        write(&w.join("DIM-1/region/r.0.0.mca"), "N1");
        write(&profile.join("server.properties"), "level-name=world\n");
        let info = list(&profile);
        assert_eq!(info.len(), 1);
        assert_eq!((info[0].name.as_str(), info[0].files, info[0].dims.clone()), ("world", 4, vec!["DIM-1"]));

        let backups = tmp.path().join("backups/p");
        let zip = backup(&profile, "world", &backups, "20261020-120000").unwrap();
        assert_eq!(zip.file_name().unwrap(), "world-20261020-120000.zip");
        assert_eq!(list_backups(&backups).len(), 1);
        let names: Vec<String> = {
            let mut a = zip::ZipArchive::new(std::fs::File::open(&zip).unwrap()).unwrap();
            (0..a.len()).map(|i| a.by_index(i).unwrap().name().unwrap().to_string()).collect()
        };
        assert!(names.contains(&"world/DIM-1/region/r.0.0.mca".to_string()) && !names.iter().any(|n| n.contains("session.lock")), "{names:?}");

        // change the world, restore: the changed one is kept under another name
        write(&w.join("level.dat"), "L2");
        let restored = restore(&profile, &zip, "20261020-130000").unwrap();
        assert_eq!(restored, "world");
        assert_eq!(std::fs::read_to_string(w.join("level.dat")).unwrap(), "L1");
        assert_eq!(std::fs::read_to_string(w.join("DIM-1/region/r.0.0.mca")).unwrap(), "N1");
        let kept = profile.join("world.before-restore-20261020-130000");
        assert_eq!(std::fs::read_to_string(kept.join("level.dat")).unwrap(), "L2");
        assert_eq!(list(&profile).len(), 2);

        delete(&profile, "world.before-restore-20261020-130000").unwrap();
        assert_eq!(list(&profile).len(), 1);
        assert!(delete(&profile, "../p").is_err() && delete(&profile, "nothing").is_err());
        duplicate(&profile, "world", "world copy").unwrap();
        assert!(profile.join("world copy/DIM-1/region/r.0.0.mca").is_file());
        assert!(duplicate(&profile, "world", "world copy").is_err());
    }

    /// S5: the world folders the manager makes itself or that were imported can be restored from their backups.
    #[test]
    fn a_backup_of_any_world_folder_the_manager_can_hold_restores() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = tmp.path().join("p");
        write(&profile.join("world/level.dat"), "L1");
        // the duplicate button twice: "world copy", "world copy (2)"
        duplicate(&profile, "world", "world copy").unwrap();
        duplicate(&profile, "world", "world copy (2)").unwrap();
        let long = format!("{}.before-restore-20261120-110000", "a".repeat(40));
        write(&profile.join("Bob's World!/level.dat"), "L3");
        write(&profile.join(&long).join("level.dat"), "L4");
        for (i, name) in ["world copy (2)", "Bob's World!", long.as_str()].into_iter().enumerate() {
            let zip = backup(&profile, name, &tmp.path().join("b"), &format!("2026112{i}-100000")).unwrap();
            assert_eq!(restore(&profile, &zip, "20261121-120000").unwrap(), name);
            assert!(has_level(&profile.join(name)));
        }
        // a name that is not one path component is still refused
        for bad in ["a/b", "..", "a:b", "", ".hidden"] {
            assert!(valid_world_folder_for_test(bad).is_err(), "{bad}");
        }
    }

    fn valid_world_folder_for_test(n: &str) -> Result<(), String> {
        crate::profiles::valid_world_folder(n)
    }

    /// S6: the backup is built under `.zip.part`; only a finished one has the `.zip` name, and a leftover part is never listed.
    #[test]
    fn an_unfinished_backup_is_not_listed_and_is_swept() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = tmp.path().join("p");
        write(&profile.join("world/level.dat"), "L1");
        let backups = tmp.path().join("b");
        write(&backups.join("world-20261001-100000.zip.part"), "PK-cut-short");
        assert!(list_backups(&backups).is_empty(), "a part is no backup");
        let zip = backup(&profile, "world", &backups, "20261120-100000").unwrap();
        assert_eq!(list_backups(&backups).len(), 1);
        let names: Vec<String> = std::fs::read_dir(&backups).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        assert_eq!(names, [zip.file_name().unwrap().to_string_lossy().to_string()], "no part left");
        assert!(restore(&profile, &zip, "20261120-110000").is_ok());
    }

    /// S7: a link inside a world is left out of a backup and a duplicate (a looped one must not make the backup fail).
    #[cfg(unix)]
    #[test]
    fn links_inside_a_world_are_not_followed_by_backup_and_duplicate() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = tmp.path().join("p");
        let w = profile.join("world");
        write(&w.join("level.dat"), "L1");
        write(&tmp.path().join("elsewhere/big.bin"), "BIG");
        std::os::unix::fs::symlink(tmp.path().join("elsewhere"), w.join("far")).unwrap();
        std::os::unix::fs::symlink(&profile, w.join("loop")).unwrap();
        let zip = backup(&profile, "world", &tmp.path().join("b"), "20261120-100000").unwrap();
        let mut a = zip::ZipArchive::new(std::fs::File::open(&zip).unwrap()).unwrap();
        let names: Vec<String> = (0..a.len()).map(|i| a.by_index(i).unwrap().name().unwrap().to_string()).collect();
        assert!(names.contains(&"world/level.dat".to_string()) && !names.iter().any(|n| n.contains("far") || n.contains("loop") || n.contains("big")), "{names:?}");
        duplicate(&profile, "world", "copy").unwrap();
        assert!(profile.join("copy/level.dat").is_file() && !profile.join("copy/far").exists() && !profile.join("copy/loop").exists());
    }

    #[test]
    fn a_duplicate_and_a_restored_world_do_not_keep_the_cache_identity() {
        // LOD cache fix M2
        let tmp = tempfile::tempdir().unwrap();
        let profile = tmp.path().join("p");
        let w = profile.join("world");
        write(&w.join("level.dat"), "L1");
        write(&w.join("mcrs-world-id.txt"), "00000000000000ab\n");
        write(&w.join("lod/uid.txt"), "00000000000000cd\n");
        write(&w.join("lod/version.txt"), "5\n");
        duplicate(&profile, "world", "copy").unwrap();
        let c = profile.join("copy");
        assert!(c.join("level.dat").is_file() && c.join("lod/version.txt").is_file(), "the rest is copied");
        assert!(!c.join("mcrs-world-id.txt").exists() && !c.join("lod/uid.txt").exists(), "the identity is not");
        assert!(w.join("mcrs-world-id.txt").is_file() && w.join("lod/uid.txt").is_file(), "the original keeps its own");
        // a backup holds the ids (a copy of the folder); the restore drops them
        let zip = backup(&profile, "world", &tmp.path().join("b"), "20261120-100000").unwrap();
        let restored = restore(&profile, &zip, "20261120-110000").unwrap();
        let r = profile.join(restored);
        assert_eq!(std::fs::read_to_string(r.join("level.dat")).unwrap(), "L1");
        assert!(!r.join("mcrs-world-id.txt").exists() && !r.join("lod/uid.txt").exists());
        // the world that was moved away keeps its own
        assert!(profile.join("world.before-restore-20261120-110000/mcrs-world-id.txt").is_file());
        // an old world without the files: nothing to remove
        drop_identity(&r).unwrap();
    }
}
