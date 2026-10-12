//! Resources from the user's own client.jar (never shipped with the remake): `assets/minecraft/...` and the jar
//! root (`font.txt`), like the default resource pack plus `Class.getResourceAsStream`.
//!
//! A 1.6.4 resource pack (`--resourcepack`, a zip or a folder with `pack.mcmeta`) is looked in first, then the jar:
//! `ResourceManager` with the selected pack over the default pack. Overrides (the profile's skin and cape) come before
//! both. Only the `assets/minecraft/` files of a pack are used; the jar root stays the jar's.

use std::collections::{BTreeSet, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};

pub struct Resources {
    jar: zip::ZipArchive<std::fs::File>,
    pack: Option<Pack>,
    overrides: HashMap<String, Vec<u8>>,
}

enum Pack {
    Zip(zip::ZipArchive<std::fs::File>),
    Dir(PathBuf),
}

impl Resources {
    pub fn open(path: &Path) -> Result<Self, String> {
        let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let jar = zip::ZipArchive::new(file).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self { jar, pack: None, overrides: HashMap::new() })
    }

    /// Selects a 1.6.4 resource pack: a zip or a folder that has a `pack.mcmeta`. Old 1.5 texture packs have none and
    /// are refused (the launcher refuses them too).
    pub fn use_pack(&mut self, path: &Path) -> Result<(), String> {
        if path.is_dir() {
            if !path.join("pack.mcmeta").is_file() {
                return Err(format!("{}: no pack.mcmeta, not a 1.6.4 resource pack", path.display()));
            }
            self.pack = Some(Pack::Dir(path.to_path_buf()));
        } else {
            let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("{}: {e}", path.display()))?;
            if zip.by_name("pack.mcmeta").is_err() {
                return Err(format!("{}: no pack.mcmeta, not a 1.6.4 resource pack", path.display()));
            }
            self.pack = Some(Pack::Zip(zip));
        }
        Ok(())
    }

    /// Replaces the bytes of a resource key (see `skins`): read before any pack or the jar.
    pub fn set_override(&mut self, key: &str, bytes: Vec<u8>) {
        self.overrides.insert(key.to_string(), bytes);
    }

    /// A file at the jar root (`/font.txt`). The jar only: packs do not replace it.
    pub fn root(&mut self, name: &str) -> Result<Vec<u8>, String> {
        read_zip(&mut self.jar, name)
    }

    /// The sprite names (without directory and `.png`) under `assets/minecraft/<dir>/`, from the pack and the jar.
    pub fn sprite_names(&self, dir: &str) -> Vec<String> {
        let prefix = format!("assets/minecraft/{dir}/");
        let mut names: BTreeSet<String> = BTreeSet::new();
        let mut take = |n: &str| {
            if let Some(r) = n.strip_prefix(prefix.as_str()).and_then(|r| r.strip_suffix(".png")) {
                if !r.contains('/') {
                    names.insert(r.to_string());
                }
            }
        };
        for n in self.jar.file_names().filter_map(|n| n.ok()) {
            take(&n);
        }
        match &self.pack {
            Some(Pack::Zip(z)) => {
                for n in z.file_names().filter_map(|n| n.ok()) {
                    take(&n);
                }
            }
            Some(Pack::Dir(d)) => {
                if let Ok(entries) = std::fs::read_dir(d.join("assets/minecraft").join(dir)) {
                    for e in entries.flatten() {
                        take(&format!("{prefix}{}", e.file_name().to_string_lossy()));
                    }
                }
            }
            None => {}
        }
        names.into_iter().collect()
    }

    /// An `Identifier("path")` of the default (minecraft) domain: override, then the pack, then the jar.
    pub fn get(&mut self, path: &str) -> Result<Vec<u8>, String> {
        if let Some(bytes) = self.overrides.get(path) {
            return Ok(bytes.clone());
        }
        let asset = format!("assets/minecraft/{path}");
        if let Some(bytes) = self.read_pack(&asset) {
            return Ok(bytes);
        }
        self.root(&asset)
    }

    fn read_pack(&mut self, name: &str) -> Option<Vec<u8>> {
        match &mut self.pack {
            Some(Pack::Zip(z)) => read_zip(z, name).ok(),
            Some(Pack::Dir(d)) => std::fs::read(d.join(name)).ok(),
            None => None,
        }
    }
}

fn read_zip(zip: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Result<Vec<u8>, String> {
    let mut f = zip.by_name(name).map_err(|e| format!("{name}: {e}"))?;
    let mut out = Vec::new();
    f.read_to_end(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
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
    fn a_pack_overlays_the_jar_and_the_override_wins() {
        let dir = tempfile::tempdir().unwrap();
        let jar = dir.path().join("client.jar");
        make_zip(
            &jar,
            &[
                ("assets/minecraft/textures/entity/steve.png", b"jar-steve"),
                ("assets/minecraft/textures/blocks/stone.png", b"jar-stone"),
                ("assets/minecraft/textures/blocks/dirt.png", b"jar-dirt"),
                ("font.txt", b"font"),
            ],
        );
        let pack = dir.path().join("pack.zip");
        make_zip(
            &pack,
            &[
                ("pack.mcmeta", br#"{"pack":{"description":"x"}}"#),
                ("assets/minecraft/textures/blocks/stone.png", b"pack-stone"),
                ("assets/minecraft/textures/blocks/glass.png", b"pack-glass"),
                ("assets/minecraft/textures/entity/steve.png", b"pack-steve"),
                ("font.txt", b"pack-font"),
            ],
        );
        let mut res = Resources::open(&jar).unwrap();
        res.use_pack(&pack).unwrap();
        assert_eq!(res.get("textures/blocks/stone.png").unwrap(), b"pack-stone", "the pack is looked in first");
        assert_eq!(res.get("textures/blocks/dirt.png").unwrap(), b"jar-dirt", "the jar is the fallback");
        assert_eq!(res.get("textures/entity/steve.png").unwrap(), b"pack-steve");
        assert_eq!(res.root("font.txt").unwrap(), b"font", "the jar root is not replaced by a pack");
        assert_eq!(res.sprite_names("textures/blocks"), vec!["dirt", "glass", "stone"]);
        res.set_override("profile/skin.png", b"mine".to_vec());
        assert_eq!(res.get("profile/skin.png").unwrap(), b"mine");
    }

    #[test]
    fn a_zip_without_pack_mcmeta_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let jar = dir.path().join("client.jar");
        make_zip(&jar, &[("assets/minecraft/textures/blocks/stone.png", b"x")]);
        let old = dir.path().join("old.zip");
        make_zip(&old, &[("terrain.png", b"x")]);
        let mut res = Resources::open(&jar).unwrap();
        assert!(res.use_pack(&old).unwrap_err().contains("pack.mcmeta"));
        assert_eq!(res.get("textures/blocks/stone.png").unwrap(), b"x");
    }

    #[test]
    fn a_folder_pack_is_read_from_disk() {
        let dir = tempfile::tempdir().unwrap();
        let jar = dir.path().join("client.jar");
        make_zip(&jar, &[("assets/minecraft/textures/blocks/stone.png", b"jar")]);
        let folder = dir.path().join("folder");
        std::fs::create_dir_all(folder.join("assets/minecraft/textures/blocks")).unwrap();
        std::fs::write(folder.join("pack.mcmeta"), b"{}").unwrap();
        std::fs::write(folder.join("assets/minecraft/textures/blocks/stone.png"), b"folder").unwrap();
        let mut res = Resources::open(&jar).unwrap();
        res.use_pack(&folder).unwrap();
        assert_eq!(res.get("textures/blocks/stone.png").unwrap(), b"folder");
    }
}
