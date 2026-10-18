//! 1.6.4 resource packs (texture packs): a zip or a folder with `pack.mcmeta` and `assets/`. The launcher copies a pack
//! into `resourcepacks/` under the data folder. Old 1.5 texture packs (no `pack.mcmeta`, `terrain.png` and friends at the
//! root) are refused: converting them to the 1.6 `assets/` layout is not something 1.6.4 does and is not done here.
//!
//! 1.6.4 selects a pack by its file name, stored as `skin:<name>` in options.txt (`ResourcePacks` reads `options.skin`);
//! the Rust client takes the path with `--resourcepack` and puts that pack over the jar's textures, under the one the player
//! chooses in the game (Options > Resource Packs..., from the game folder's own `resourcepacks/`, stored the same way).

use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackInfo {
    /// The file (zip) or folder name in `resourcepacks/`: what 1.6.4 stores in `skin:`.
    pub name: String,
    pub is_zip: bool,
    pub description: String,
    /// `pack.png` (the icon), when the pack has one.
    pub icon: Option<Vec<u8>>,
}

pub fn packs_dir(run: &Path) -> PathBuf {
    run.join("resourcepacks")
}

/// The pack's `pack.mcmeta` text and its `pack.png`, read from a zip or a folder. Refuses anything 1.6.4 would not
/// accept as a resource pack.
fn read_parts(path: &Path) -> Result<(String, Option<Vec<u8>>, bool), String> {
    if path.is_dir() {
        let meta = path.join("pack.mcmeta");
        let mcmeta = std::fs::read(&meta).map_err(|_| refuse_old(path))?;
        if !path.join("assets").is_dir() {
            return Err("This folder has no assets/ folder: it is not a 1.6.4 resource pack.".into());
        }
        let icon = std::fs::read(path.join("pack.png")).ok();
        return Ok((String::from_utf8_lossy(&mcmeta).into_owned(), icon, false));
    }
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("{}: not a zip file ({e})", path.display()))?;
    let names: Vec<String> = zip.file_names().filter_map(|n| n.ok().map(|s| s.into_owned())).collect();
    let has_assets = names.iter().any(|n| n.starts_with("assets/"));
    let mcmeta = read_entry(&mut zip, "pack.mcmeta");
    let Some(mcmeta) = mcmeta else {
        return Err(refuse_old(path));
    };
    if !has_assets {
        return Err("This zip has no assets/ folder: it is not a 1.6.4 resource pack.".into());
    }
    let icon = read_entry(&mut zip, "pack.png");
    Ok((String::from_utf8_lossy(&mcmeta).into_owned(), icon, true))
}

fn refuse_old(path: &Path) -> String {
    format!(
        "{}: no pack.mcmeta. This looks like an old 1.5-style texture pack (terrain.png and the other sheets at the \
         root). 1.6.4 resource packs need assets/ and pack.mcmeta; old packs are not converted.",
        path.display()
    )
}

fn read_entry(zip: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Option<Vec<u8>> {
    let mut f = zip.by_name(name).ok()?;
    let mut out = Vec::new();
    f.read_to_end(&mut out).ok()?;
    Some(out)
}

/// The description from `pack.mcmeta` (`pack.description`), as 1.6.4's `PackMetadataSection` reads it.
pub fn description_of(mcmeta: &str) -> String {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(mcmeta) else {
        return "Invalid pack.mcmeta".into();
    };
    match json.get("pack").and_then(|p| p.get("description")) {
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
        None => "Invalid pack.mcmeta (or missing 'pack' section)".into(),
    }
}

/// Checks a pack without copying it.
pub fn inspect(path: &Path) -> Result<PackInfo, String> {
    let (mcmeta, icon, is_zip) = read_parts(path)?;
    let name = path.file_name().map(|s| s.to_string_lossy().into_owned()).ok_or("the pack has no file name")?;
    Ok(PackInfo { name, is_zip, description: description_of(&mcmeta), icon })
}

/// Copies a pack into `resourcepacks/` (never over an existing one). Returns its name there.
pub fn import(run: &Path, src: &Path) -> Result<String, String> {
    let info = inspect(src)?;
    let dir = packs_dir(run);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dest = dir.join(&info.name);
    if dest.exists() {
        return Err(format!("A pack called {} is already installed.", info.name));
    }
    if src.is_dir() {
        copy_dir(src, &dest)?;
    } else {
        std::fs::copy(src, &dest).map_err(|e| format!("{}: {e}", src.display()))?;
    }
    Ok(info.name)
}

fn copy_dir(src: &Path, dest: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    for entry in std::fs::read_dir(src).map_err(|e| e.to_string())?.flatten() {
        let from = entry.path();
        let to = dest.join(entry.file_name());
        if from.is_dir() {
            copy_dir(&from, &to)?;
        } else {
            std::fs::copy(&from, &to).map_err(|e| format!("{}: {e}", from.display()))?;
        }
    }
    Ok(())
}

/// The packs installed in `resourcepacks/`, sorted by name. Packs that no longer check out are listed with the reason.
pub fn list(run: &Path) -> Vec<Result<PackInfo, String>> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(packs_dir(run)) else { return out };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for p in paths {
        let is_pack = p.is_dir() || p.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"));
        if is_pack {
            out.push(inspect(&p));
        }
    }
    out
}

/// The installed pack's path (the launcher's copy).
pub fn installed_path(run: &Path, name: &str) -> PathBuf {
    packs_dir(run).join(name)
}

/// Removes the launcher's copy of a pack (the user's original file is untouched).
pub fn remove(run: &Path, name: &str) -> Result<(), String> {
    let p = installed_path(run, name);
    if p.is_dir() {
        std::fs::remove_dir_all(&p).map_err(|e| e.to_string())
    } else {
        std::fs::remove_file(&p).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = std::fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
        for (name, bytes) in entries {
            zip.start_file(*name, opts).unwrap();
            std::io::Write::write_all(&mut zip, bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn accepts_a_1_6_pack_and_reads_its_description() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("Cool Pack.zip");
        make_zip(&src, &[("pack.mcmeta", br#"{"pack":{"description":"Shiny blocks","pack_format":1}}"#), ("assets/minecraft/textures/blocks/stone.png", b"x")]);
        let info = inspect(&src).unwrap();
        assert_eq!(info.description, "Shiny blocks");
        assert!(info.is_zip);
        assert!(info.icon.is_none());
    }

    #[test]
    fn refuses_old_packs_and_packs_without_assets() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old.zip");
        make_zip(&old, &[("terrain.png", b"x"), ("mob/pig.png", b"y")]);
        let err = inspect(&old).unwrap_err();
        assert!(err.contains("1.5-style"), "{err}");
        let no_assets = dir.path().join("bare.zip");
        make_zip(&no_assets, &[("pack.mcmeta", b"{}")]);
        assert!(inspect(&no_assets).unwrap_err().contains("assets/"));
    }

    #[test]
    fn import_copies_and_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let run = dir.path().join("run");
        let src = dir.path().join("p.zip");
        make_zip(&src, &[("pack.mcmeta", b"{\"pack\":{\"description\":\"d\"}}"), ("assets/x.png", b"1")]);
        assert_eq!(import(&run, &src).unwrap(), "p.zip");
        assert!(import(&run, &src).is_err());
        let listed = list(&run);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].as_ref().unwrap().description, "d");
        remove(&run, "p.zip").unwrap();
        assert!(list(&run).is_empty());
    }

    #[test]
    fn folder_packs_need_mcmeta_and_assets() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("FolderPack");
        std::fs::create_dir_all(folder.join("assets")).unwrap();
        std::fs::write(folder.join("pack.mcmeta"), br#"{"pack":{"description":"folder"}}"#).unwrap();
        let info = inspect(&folder).unwrap();
        assert!(!info.is_zip);
        assert_eq!(info.description, "folder");
    }
}
