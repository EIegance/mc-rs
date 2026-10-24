//! Resources from the user's own client.jar (never shipped with the remake): `assets/minecraft/...` and the jar
//! root (`font.txt`, `pack.mcmeta`), like the default resource pack plus `Class.getResourceAsStream`.
//!
//! The pack stack is the `SimpleReloadableResourceManager` of the `minecraft` namespace: a `FallbackResourceManager`
//! over [default pack, the launcher's extra pack (`--resourcepack`), the pack chosen in the game (`options.skin`)], the
//! last one added looked in first (`getResource` walks the list backwards; `getResources` returns the packs in list
//! order, the default pack first). Overrides (the profile's skin and cape) come before everything. Only the
//! `assets/minecraft/` files of a pack are used; the jar root stays the jar's.
//!
//! A resource's `.mcmeta` comes from the topmost pack that has one among the packs from the top down to the pack that
//! has the resource itself (`FallbackResourceManager.getResource`): a pack's `.mcmeta` also applies to a texture of a
//! pack below it, and a texture of a higher pack hides the `.mcmeta` of the jar.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

/// One resource pack on disk: a zip or a folder (`ZippedResourcePack` / `DirectoryResourcePack`). A zip is opened on
/// first use and kept open, as `ZippedResourcePack.openZip` does until `close`.
pub struct Pack {
    pub path: PathBuf,
    zip: Option<zip::ZipArchive<std::fs::File>>,
    is_dir: bool,
}

impl Pack {
    /// `new DirectoryResourcePack(file)` / `new ZippedResourcePack(file)`: nothing is read yet.
    pub fn new(path: &Path) -> Self {
        Self { path: path.to_path_buf(), zip: None, is_dir: path.is_dir() }
    }

    fn open_zip(&mut self) -> Option<&mut zip::ZipArchive<std::fs::File>> {
        if self.zip.is_none() {
            let file = std::fs::File::open(&self.path).ok()?;
            self.zip = zip::ZipArchive::new(file).ok();
        }
        self.zip.as_mut()
    }

    /// `hasResource(path)` for a path from the pack root (`assets/minecraft/...`, `pack.mcmeta`).
    pub fn has(&mut self, name: &str) -> bool {
        if self.is_dir {
            self.path.join(name).is_file()
        } else {
            self.open_zip().is_some_and(|z| z.by_name(name).is_ok())
        }
    }

    /// `openResource(path)` read whole.
    pub fn read(&mut self, name: &str) -> Option<Vec<u8>> {
        if self.is_dir {
            std::fs::read(self.path.join(name)).ok()
        } else {
            read_zip(self.open_zip()?, name).ok()
        }
    }

    /// The names of the files whose path (from the pack root) starts with `prefix`.
    pub fn names(&mut self, prefix: &str) -> Vec<String> {
        if self.is_dir {
            let mut out = Vec::new();
            let base = self.path.clone();
            // (the folder part of the prefix is walked; the rest filters)
            let dir_part = prefix.rsplit_once('/').map_or("", |(d, _)| d);
            walk_dir(&base, &base.join(dir_part), &mut out);
            out.retain(|n| n.starts_with(prefix));
            out
        } else {
            self.open_zip().map(|z| z.file_names().flatten().filter(|n| n.starts_with(prefix) && !n.ends_with('/')).map(|n| n.to_string()).collect()).unwrap_or_default()
        }
    }

    /// `close()`: a zip is closed and opened again by the next read.
    pub fn close(&mut self) {
        self.zip = None;
    }
}

pub struct Resources {
    jar: zip::ZipArchive<std::fs::File>,
    /// The launcher's pack (`--resourcepack`): over the default pack, under the selected one.
    extra: Option<Pack>,
    /// The pack chosen in the game (`ResourcePacks.getSelectedPacks()`).
    selected: Option<Pack>,
    overrides: HashMap<String, Vec<u8>>,
    /// The launcher's assets (`assets/virtual/legacy`: `lang/*.lang`, the sounds, the icons): `BuiltInResourcePack(assetsDir)` serves a path the jar
    /// does not have from there (`getResource`: `openResource`, else the `assets` map of the directory's files).
    assets: Option<PathBuf>,
}

impl Resources {
    pub fn open(path: &Path) -> Result<Self, String> {
        let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let jar = zip::ZipArchive::new(file).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self { jar, extra: None, selected: None, overrides: HashMap::new(), assets: None })
    }

    /// The assets directory of the default pack (`Minecraft.assetsDir`): a resource the jar lacks is read from `<dir>/<path>`.
    pub fn set_assets_dir(&mut self, dir: Option<PathBuf>) {
        self.assets = dir;
    }

    /// The default pack's copy of `path`: the jar's, else the assets directory's.
    fn default_pack_copy(&mut self, path: &str) -> Option<Vec<u8>> {
        if let Ok(b) = read_zip(&mut self.jar, &format!("assets/minecraft/{path}")) {
            return Some(b);
        }
        let file = self.assets.as_ref()?.join(path);
        std::fs::read(file).ok()
    }

    /// The launcher's pack (`--resourcepack`): a 1.6.4 resource pack, a zip or a folder that has a `pack.mcmeta`. Old
    /// 1.5 texture packs have none and are refused (the launcher refuses them too). It sits directly over the default
    /// pack, under the pack chosen in the game.
    pub fn use_pack(&mut self, path: &Path) -> Result<(), String> {
        if !path.is_dir() {
            let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
            zip::ZipArchive::new(file).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        let mut pack = Pack::new(path);
        if !pack.has("pack.mcmeta") {
            return Err(format!("{}: no pack.mcmeta, not a 1.6.4 resource pack", path.display()));
        }
        pack.close();
        self.extra = Some(pack);
        Ok(())
    }

    /// The pack list of `Minecraft.reloadResources`: the pack chosen in the game (None: the default pack, with the
    /// launcher's pack if there is one). The previous one is closed.
    pub fn set_selected(&mut self, selected: Option<&Path>) {
        if let Some(old) = self.selected.as_mut() {
            old.close();
        }
        self.selected = selected.map(Pack::new);
    }

    /// The path of the launcher's pack, if any.
    pub fn extra_path(&self) -> Option<&Path> {
        self.extra.as_ref().map(|p| p.path.as_path())
    }

    /// The folders and zips of the packs over the default pack, the topmost first (where the sound engine looks first).
    pub fn pack_paths(&self) -> Vec<PathBuf> {
        self.selected.iter().chain(self.extra.iter()).map(|p| p.path.clone()).collect()
    }

    /// Replaces the bytes of a resource key (see `skins`): read before any pack or the jar.
    pub fn set_override(&mut self, key: &str, bytes: Vec<u8>) {
        self.overrides.insert(key.to_string(), bytes);
    }

    /// The paths (under `assets/minecraft/`) of the files of the packs over the default pack that start with `prefix` (the jar has none of the
    /// optional folders this is for). Sorted, without repeats.
    pub fn list(&mut self, prefix: &str) -> Vec<String> {
        let full = format!("assets/minecraft/{prefix}");
        let mut out: Vec<String> = Vec::new();
        for p in self.selected.iter_mut().chain(self.extra.iter_mut()) {
            out.extend(p.names(&full).into_iter().filter_map(|n| n.strip_prefix("assets/minecraft/").map(str::to_string)));
        }
        out.sort();
        out.dedup();
        out
    }

    /// A file at the jar root (`/font.txt`). The jar only: packs do not replace it.
    pub fn root(&mut self, name: &str) -> Result<Vec<u8>, String> {
        read_zip(&mut self.jar, name)
    }

    /// The `pack.mcmeta` of every pack of the stack, the default pack first (`LanguageManager.reload(packs)` walks
    /// them in this order): the file's bytes, or None where there is none.
    pub fn pack_metas(&mut self) -> Vec<Option<Vec<u8>>> {
        let mut out = vec![self.root("pack.mcmeta").ok()];
        for p in self.extra.iter_mut().chain(self.selected.iter_mut()) {
            out.push(p.read("pack.mcmeta"));
        }
        out
    }

    /// An `Identifier("path")` of the default (minecraft) domain: override, then the packs top first, then the jar.
    pub fn get(&mut self, path: &str) -> Result<Vec<u8>, String> {
        self.get_with_meta(path).map(|(bytes, _)| bytes)
    }

    /// `FallbackResourceManager.getResource`: the bytes of the resource and its `.mcmeta` (see the module comment).
    pub fn get_with_meta(&mut self, path: &str) -> Result<(Vec<u8>, Option<Vec<u8>>), String> {
        if let Some(bytes) = self.overrides.get(path) {
            return Ok((bytes.clone(), None));
        }
        let asset = format!("assets/minecraft/{path}");
        let meta_asset = format!("{asset}.mcmeta");
        // (the topmost pack that has the `.mcmeta`, found on the way down)
        let mut meta: Option<Option<Vec<u8>>> = None;
        for p in self.selected.iter_mut().chain(self.extra.iter_mut()) {
            if meta.is_none() && p.has(&meta_asset) {
                meta = Some(p.read(&meta_asset));
            }
            if p.has(&asset) {
                if let Some(bytes) = p.read(&asset) {
                    return Ok((bytes, meta.flatten()));
                }
            }
        }
        if meta.is_none() && self.jar.by_name(&meta_asset).is_ok() {
            meta = Some(read_zip(&mut self.jar, &meta_asset).ok());
        }
        let bytes = match read_zip(&mut self.jar, &asset) {
            Ok(b) => b,
            Err(e) => self.default_pack_copy(path).ok_or(e)?,
        };
        Ok((bytes, meta.flatten()))
    }

    /// `FallbackResourceManager.getResources`: every copy of the resource, the default pack's first.
    pub fn get_all(&mut self, path: &str) -> Vec<Vec<u8>> {
        let asset = format!("assets/minecraft/{path}");
        let mut out = Vec::new();
        if let Some(b) = self.default_pack_copy(path) {
            out.push(b);
        }
        for p in self.extra.iter_mut().chain(self.selected.iter_mut()) {
            if p.has(&asset) {
                if let Some(b) = p.read(&asset) {
                    out.push(b);
                }
            }
        }
        out
    }
}

/// The files below `dir`, as paths from `root` with `/`.
fn walk_dir(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk_dir(root, &p, out);
        } else if let Ok(rel) = p.strip_prefix(root) {
            out.push(rel.to_string_lossy().replace('\\', "/"));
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

    pub(crate) fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = std::fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
        for (name, bytes) in entries {
            zip.start_file(*name, opts).unwrap();
            std::io::Write::write_all(&mut zip, bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    fn jar(dir: &Path) -> PathBuf {
        let jar = dir.join("client.jar");
        make_zip(
            &jar,
            &[
                ("assets/minecraft/textures/entity/steve.png", b"jar-steve"),
                ("assets/minecraft/textures/blocks/stone.png", b"jar-stone"),
                ("assets/minecraft/textures/blocks/dirt.png", b"jar-dirt"),
                ("assets/minecraft/textures/blocks/dirt.png.mcmeta", b"jar-dirt-meta"),
                ("assets/minecraft/lang/en_US.lang", b"a=jar\n"),
                ("font.txt", b"font"),
                ("pack.mcmeta", b"jar-pack"),
            ],
        );
        jar
    }

    #[test]
    fn a_pack_overlays_the_jar_and_the_override_wins() {
        let dir = tempfile::tempdir().unwrap();
        let jar = jar(dir.path());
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
        res.set_override("profile/skin.png", b"mine".to_vec());
        assert_eq!(res.get("profile/skin.png").unwrap(), b"mine");
    }

    #[test]
    fn packs_stack_the_selected_over_the_launchers_over_the_jar() {
        let dir = tempfile::tempdir().unwrap();
        let jar = jar(dir.path());
        let extra = dir.path().join("extra.zip");
        make_zip(&extra, &[("pack.mcmeta", b"{}"), ("assets/minecraft/textures/blocks/stone.png", b"extra-stone"), ("assets/minecraft/textures/blocks/glass.png", b"extra-glass")]);
        let sel = dir.path().join("sel");
        std::fs::create_dir_all(sel.join("assets/minecraft/textures/blocks")).unwrap();
        std::fs::write(sel.join("assets/minecraft/textures/blocks/stone.png"), b"sel-stone").unwrap();
        let mut res = Resources::open(&jar).unwrap();
        res.use_pack(&extra).unwrap();
        assert_eq!(res.get("textures/blocks/stone.png").unwrap(), b"extra-stone");
        res.set_selected(Some(&sel));
        assert_eq!(res.get("textures/blocks/stone.png").unwrap(), b"sel-stone", "the last pack added is looked in first");
        assert_eq!(res.get("textures/blocks/glass.png").unwrap(), b"extra-glass", "a pack falls through to the one below");
        assert_eq!(res.get("textures/blocks/dirt.png").unwrap(), b"jar-dirt");
        assert!(res.get("textures/blocks/nothing.png").is_err());
        res.set_selected(None);
        assert_eq!(res.get("textures/blocks/stone.png").unwrap(), b"extra-stone", "deselecting restores the stack below");
        assert_eq!(res.pack_paths(), vec![extra.clone()]);
    }

    #[test]
    fn get_all_lists_the_default_pack_first() {
        let dir = tempfile::tempdir().unwrap();
        let jar = jar(dir.path());
        let sel = dir.path().join("sel.zip");
        make_zip(&sel, &[("pack.mcmeta", b"{}"), ("assets/minecraft/lang/en_US.lang", b"a=sel\n")]);
        let mut res = Resources::open(&jar).unwrap();
        res.set_selected(Some(&sel));
        assert_eq!(res.get_all("lang/en_US.lang"), vec![b"a=jar\n".to_vec(), b"a=sel\n".to_vec()]);
        assert!(res.get_all("lang/xx.lang").is_empty());
    }

    #[test]
    fn the_mcmeta_comes_from_the_topmost_pack_down_to_the_resources_own() {
        let dir = tempfile::tempdir().unwrap();
        let jar = jar(dir.path());
        // `top` has dirt.png.mcmeta but not dirt.png; `mid` has dirt.png without a .mcmeta
        let mid = dir.path().join("mid.zip");
        make_zip(&mid, &[("pack.mcmeta", b"{}"), ("assets/minecraft/textures/blocks/dirt.png", b"mid-dirt"), ("assets/minecraft/textures/blocks/stone.png", b"mid-stone")]);
        let top = dir.path().join("top.zip");
        make_zip(&top, &[("pack.mcmeta", b"{}"), ("assets/minecraft/textures/blocks/dirt.png.mcmeta", b"top-meta"), ("assets/minecraft/textures/blocks/stone.png", b"top-stone")]);
        let mut res = Resources::open(&jar).unwrap();
        // the jar alone: its own .mcmeta
        assert_eq!(res.get_with_meta("textures/blocks/dirt.png").unwrap(), (b"jar-dirt".to_vec(), Some(b"jar-dirt-meta".to_vec())));
        res.use_pack(&mid).unwrap();
        // a texture of a pack above the jar hides the jar's .mcmeta
        assert_eq!(res.get_with_meta("textures/blocks/dirt.png").unwrap(), (b"mid-dirt".to_vec(), None));
        res.set_selected(Some(&top));
        // the .mcmeta of the pack above applies to the texture of the pack below
        assert_eq!(res.get_with_meta("textures/blocks/dirt.png").unwrap(), (b"mid-dirt".to_vec(), Some(b"top-meta".to_vec())));
        // the jar's resource under a pack that has only the .mcmeta: the pack's .mcmeta, not the jar's own
        let mut only_top = Resources::open(&jar).unwrap();
        only_top.set_selected(Some(&top));
        assert_eq!(only_top.get_with_meta("textures/blocks/dirt.png").unwrap(), (b"jar-dirt".to_vec(), Some(b"top-meta".to_vec())));
        // the resource of the topmost pack: the .mcmeta of that pack only
        assert_eq!(res.get_with_meta("textures/blocks/stone.png").unwrap(), (b"top-stone".to_vec(), None));
    }

    #[test]
    fn the_pack_metas_start_with_the_default_pack() {
        let dir = tempfile::tempdir().unwrap();
        let jar = jar(dir.path());
        let sel = dir.path().join("sel.zip");
        make_zip(&sel, &[("pack.mcmeta", b"sel-meta")]);
        let mut res = Resources::open(&jar).unwrap();
        res.set_selected(Some(&sel));
        assert_eq!(res.pack_metas(), vec![Some(b"jar-pack".to_vec()), Some(b"sel-meta".to_vec())]);
    }

    #[test]
    fn a_zip_without_pack_mcmeta_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let jar = jar(dir.path());
        let old = dir.path().join("old.zip");
        make_zip(&old, &[("terrain.png", b"x")]);
        let mut res = Resources::open(&jar).unwrap();
        assert!(res.use_pack(&old).unwrap_err().contains("pack.mcmeta"));
        assert_eq!(res.get("textures/blocks/stone.png").unwrap(), b"jar-stone");
    }

    #[test]
    fn a_folder_pack_is_read_from_disk() {
        let dir = tempfile::tempdir().unwrap();
        let jar = jar(dir.path());
        let folder = dir.path().join("folder");
        std::fs::create_dir_all(folder.join("assets/minecraft/textures/blocks")).unwrap();
        std::fs::write(folder.join("pack.mcmeta"), b"{}").unwrap();
        std::fs::write(folder.join("assets/minecraft/textures/blocks/stone.png"), b"folder").unwrap();
        let mut res = Resources::open(&jar).unwrap();
        res.use_pack(&folder).unwrap();
        assert_eq!(res.get("textures/blocks/stone.png").unwrap(), b"folder");
    }
}
