//! The worlds of a profile: list, backup to a zip, restore, delete.

use crate::profiles::{copy_tree, has_level};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub struct WorldInfo {
    pub name: String,
    pub size: u64,
    pub files: u64,
    pub dims: Vec<&'static str>,
}

/// The folders of the profile with a `level.dat`.
pub fn list(profile_dir: &Path) -> Vec<WorldInfo> {
    let mut v: Vec<WorldInfo> = std::fs::read_dir(profile_dir)
        .map(|d| {
            d.flatten()
                .filter(|e| e.path().is_dir() && has_level(&e.path()))
                .map(|e| {
                    let (files, size) = tree_size(&e.path());
                    WorldInfo {
                        name: e.file_name().to_string_lossy().to_string(),
                        size,
                        files,
                        dims: ["DIM-1", "DIM1"].into_iter().filter(|n| e.path().join(n).is_dir()).collect(),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|w| w.name.to_lowercase());
    v
}

/// `(files, bytes)` of a tree.
pub fn tree_size(dir: &Path) -> (u64, u64) {
    let (mut files, mut bytes) = (0, 0);
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                let (f, b) = tree_size(&p);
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
    let zip_path = backups_dir.join(format!("{world}-{stamp}.zip"));
    let file = std::fs::File::create(&zip_path).map_err(|e| format!("{}: {e}", zip_path.display()))?;
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let result = add_dir(&mut zip, &src, world, opts).and_then(|_| zip.finish().map(|_| ()).map_err(|e| e.to_string()));
    if let Err(e) = result {
        let _ = std::fs::remove_file(&zip_path);
        return Err(format!("backup of '{world}': {e}"));
    }
    Ok(zip_path)
}

fn add_dir<W: Write + std::io::Seek>(zip: &mut zip::ZipWriter<W>, dir: &Path, prefix: &str, opts: zip::write::SimpleFileOptions) -> Result<(), String> {
    let mut entries: Vec<_> = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().to_string();
        let path = e.path();
        let entry = format!("{prefix}/{name}");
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

/// Restores a backup zip into the profile. A world folder of the same name is not overwritten: it is renamed
/// `<world>.before-restore-<stamp>` first (delete it on the Worlds tab when it is not needed). Returns the world's name.
pub fn restore(profile_dir: &Path, zip_path: &Path, stamp: &str) -> Result<String, String> {
    let file = std::fs::File::open(zip_path).map_err(|e| format!("{}: {e}", zip_path.display()))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("{}: not a readable zip ({e})", zip_path.display()))?;
    // the single top-level folder
    let mut top: Option<String> = None;
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(path) = entry.enclosed_name() else { return Err(format!("unsafe path in the zip: {}", entry.name().map(|n| n.to_string()).unwrap_or_default())) };
        let first = path.components().next().map(|c| c.as_os_str().to_string_lossy().to_string()).unwrap_or_default();
        match &top {
            None => top = Some(first),
            Some(t) if *t != first => return Err("the zip holds more than one top-level folder: it is not a world backup".to_string()),
            _ => {}
        }
    }
    let world = top.ok_or("the zip is empty")?;
    crate::profiles::valid_name(&world).map_err(|e| format!("the world folder in the zip: {e}"))?;
    let dest = profile_dir.join(&world);
    let mut moved_away: Option<PathBuf> = None;
    if dest.exists() {
        let moved = profile_dir.join(format!("{world}.before-restore-{stamp}"));
        std::fs::rename(&dest, &moved).map_err(|e| format!("could not move the existing world away: {e}"))?;
        moved_away = Some(moved);
    }
    let result = (|| -> Result<(), String> {
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
            let Some(rel) = entry.enclosed_name() else { continue };
            let out = profile_dir.join(rel);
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
        Ok(())
    })();
    // (M2: the restored world is another world to the clients' caches: a new identity at its next start)
    let result = result.and_then(|()| drop_identity(&dest));
    if let Err(e) = result {
        let _ = std::fs::remove_dir_all(&dest);
        // the world that was moved away comes back: `level-name` must not point at nothing (the next start would generate a new world there)
        let back = match &moved_away {
            Some(moved) => std::fs::rename(moved, &dest).map_err(|e2| format!(" (the old world stays as {}: {e2})", moved.display())).err().unwrap_or_default(),
            None => String::new(),
        };
        return Err(format!("{e}{back}"));
    }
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
    crate::profiles::valid_name(new_name)?;
    let dest = profile_dir.join(new_name);
    if dest.exists() {
        return Err(format!("'{new_name}' exists already."));
    }
    copy_tree(&profile_dir.join(world), &dest, &["session.lock"])?;
    // (M2: the copy is another world: it gets its own identity at its first start, the clients' cached far terrain of the original is not shown for it)
    drop_identity(&dest)
}

#[cfg(test)]
mod tests {
    use super::*;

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
