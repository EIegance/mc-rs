//! `ResourcePacks` (the repository of `.minecraft/resourcepacks`): which packs the folder holds, what their
//! `pack.mcmeta` and `pack.png` say, and which one is selected. 1.6.4 selects ONE pack, by its file name, stored as
//! `skin:<name>` in options.txt ("Default" for none; a name that is not in the folder selects nothing).
//!
//! `reload()` is called when the screen opens and every 20 ticks while it is open (the folder is looked at again, so a
//! pack dropped in shows up): a pack whose `file name:folder|zip:last modified` is already known is kept as it is;
//! a new one is loaded, and one whose `pack.mcmeta` cannot be read (missing, not JSON, no `description`, no
//! `pack_format`...) is left out of the list. A pack with valid JSON but no `pack` section is listed with a red text.

use std::path::{Path, PathBuf};

use render_gl::Image;

use crate::pack_meta::{self, PackMetadata};
use crate::resources::Pack;

/// `Formatting.RED` + the text the entry shows for a pack with no `pack` section.
pub const INVALID_DESCRIPTION: &str = "\u{a7}cInvalid pack.mcmeta (or missing 'pack' section)";

/// `ResourcePacks.UnopenedPack`.
#[derive(Clone, Debug)]
pub struct UnopenedPack {
    pub path: PathBuf,
    pub is_dir: bool,
    /// `File.lastModified()` in milliseconds (0 when unknown).
    pub modified: i64,
    pub metadata: Option<PackMetadata>,
    /// `pack.png`, or the default pack's when the pack has none or it does not decode.
    pub icon: Option<Image>,
}

impl UnopenedPack {
    /// `File.getName()`: also what `getName()` shows and what `skin:` stores.
    pub fn name(&self) -> String {
        self.path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())
    }

    /// `toString()`, which `equals` and `hashCode` use.
    pub fn key(&self) -> String {
        format!("{}:{}:{}", self.name(), if self.is_dir { "folder" } else { "zip" }, self.modified)
    }

    /// `getDescription()`.
    pub fn description(&self) -> String {
        self.metadata.as_ref().map_or_else(|| INVALID_DESCRIPTION.to_string(), |m| m.description.clone())
    }

    /// `load()`: the metadata and the icon; an error is an exception in vanilla and the pack is not listed.
    fn load(path: &Path, is_dir: bool, modified: i64, default_icon: Option<&Image>) -> Result<Self, String> {
        let mut pack = Pack::new(path);
        let bytes = pack.read("pack.mcmeta").ok_or_else(|| format!("{}: no pack.mcmeta", path.display()))?;
        let metadata = pack_meta::read_pack(&bytes)?;
        let icon = pack.read("pack.png").and_then(|b| Image::decode_png(&b).ok()).or_else(|| default_icon.cloned());
        pack.close();
        Ok(Self { path: path.to_path_buf(), is_dir, modified, metadata, icon })
    }
}

/// `ResourcePacks.FILE_FILTER`: a `.zip` file, or a folder with a `pack.mcmeta`.
fn accepts(path: &Path) -> bool {
    let zip = path.is_file() && path.file_name().is_some_and(|n| n.to_string_lossy().ends_with(".zip"));
    let folder = path.is_dir() && path.join("pack.mcmeta").is_file();
    zip || folder
}

fn modified_ms(path: &Path) -> i64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as i64)
}

/// `ResourcePacks`.
pub struct ResourcePacks {
    directory: PathBuf,
    /// The default pack's `pack.png` and `pack.mcmeta` section (the "Default" entry, and the icon of a pack without one).
    pub default_icon: Option<Image>,
    pub default_metadata: Option<PackMetadata>,
    available: Vec<UnopenedPack>,
    selected: Vec<UnopenedPack>,
}

impl ResourcePacks {
    /// `new ResourcePacks(dir, defaultPack, serializers, options)`: the folder is made, scanned, and the pack named
    /// `options.skin` (if the folder has it) is selected.
    pub fn new(directory: &Path, default_icon: Option<Image>, default_metadata: Option<PackMetadata>, skin: &str) -> Self {
        let mut r = Self { directory: directory.to_path_buf(), default_icon, default_metadata, available: Vec::new(), selected: Vec::new() };
        r.mkdirs();
        r.reload();
        for p in &r.available {
            if p.name() == skin {
                r.selected.push(p.clone());
            }
        }
        r
    }

    /// `mkdirs()`: a plain file in the way is deleted.
    fn mkdirs(&self) {
        if !self.directory.is_dir() {
            let _ = std::fs::remove_file(&self.directory);
            let _ = std::fs::create_dir_all(&self.directory);
        }
    }

    /// `discoverAvailablePacks()`: `File.listFiles(filter)` is in the file system's order (Windows lists NTFS order, which
    /// `read_dir` gives as well); elsewhere the order is whatever the directory gives, so the names are sorted.
    fn discover(&self) -> Vec<PathBuf> {
        let Ok(rd) = std::fs::read_dir(&self.directory) else { return Vec::new() };
        let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| accepts(p)).collect();
        if !cfg!(windows) {
            v.sort();
        }
        v
    }

    /// `reload()`.
    pub fn reload(&mut self) {
        let mut found: Vec<UnopenedPack> = Vec::new();
        for path in self.discover() {
            let is_dir = path.is_dir();
            let modified = modified_ms(&path);
            let candidate_key = format!("{}:{}:{}", path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()), if is_dir { "folder" } else { "zip" }, modified);
            if let Some(known) = self.available.iter().find(|p| p.key() == candidate_key) {
                found.push(known.clone());
            } else if let Ok(p) = UnopenedPack::load(&path, is_dir, modified, self.default_icon.as_ref()) {
                found.push(p);
            }
        }
        self.available = found;
    }

    /// `getAvailablePacks()`.
    pub fn available(&self) -> &[UnopenedPack] {
        &self.available
    }

    /// `getSelectedPacks()` (zero or one).
    pub fn selected(&self) -> &[UnopenedPack] {
        &self.selected
    }

    /// `getSelectedPackName()`: what `options.skin` stores.
    pub fn selected_name(&self) -> String {
        self.selected.first().map_or_else(|| "Default".to_string(), |p| p.name())
    }

    /// `setSelectedPacks(pack)`: the available pack at `index`, or none (the Default entry).
    pub fn set_selected(&mut self, index: Option<usize>) {
        self.selected.clear();
        if let Some(p) = index.and_then(|i| self.available.get(i)) {
            self.selected.push(p.clone());
        }
    }

    /// `isEntrySelected` for the entries after "Default": `getSelectedPacks().contains(pack)` (equal by `toString`).
    pub fn is_selected(&self, index: usize) -> bool {
        self.available.get(index).is_some_and(|a| self.selected.iter().any(|s| s.key() == a.key()))
    }

    /// `getDirectory()`.
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// The path of the selected pack (what the resource stack opens), if any.
    pub fn selected_path(&self) -> Option<&Path> {
        self.selected.first().map(|p| p.path.as_path())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = std::fs::File::create(path).unwrap();
        let mut z = zip::ZipWriter::new(file);
        let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
        for (name, bytes) in entries {
            z.start_file(*name, opts).unwrap();
            std::io::Write::write_all(&mut z, bytes).unwrap();
        }
        z.finish().unwrap();
    }

    const GOOD: &[u8] = br#"{"pack":{"pack_format":1,"description":"A good pack"}}"#;

    fn folder(dir: &Path) -> ResourcePacks {
        ResourcePacks::new(dir, None, None, "Default")
    }

    #[test]
    fn the_folder_is_made_and_only_zips_and_folders_with_a_mcmeta_count() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("resourcepacks");
        let r = folder(&dir);
        assert!(dir.is_dir() && r.available().is_empty());
        zip(&dir.join("a.zip"), &[("pack.mcmeta", GOOD)]);
        zip(&dir.join("b.ZIP"), &[("pack.mcmeta", GOOD)]); // the suffix test is case-sensitive
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        std::fs::create_dir_all(dir.join("f1")).unwrap();
        std::fs::write(dir.join("f1/pack.mcmeta"), GOOD).unwrap();
        std::fs::create_dir_all(dir.join("f2")).unwrap(); // no pack.mcmeta
        let mut r = folder(&dir);
        r.reload();
        let names: Vec<String> = r.available().iter().map(|p| p.name()).collect();
        assert_eq!(names.len(), 2, "{names:?}");
        assert!(names.contains(&"a.zip".to_string()) && names.contains(&"f1".to_string()));
    }

    #[test]
    fn a_plain_file_in_the_way_of_the_folder_is_replaced() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("resourcepacks");
        std::fs::write(&dir, b"in the way").unwrap();
        let _ = folder(&dir);
        assert!(dir.is_dir());
    }

    #[test]
    fn an_unreadable_mcmeta_leaves_the_pack_out_and_a_missing_section_gets_the_red_text() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("rp");
        std::fs::create_dir_all(&dir).unwrap();
        zip(&dir.join("nometa.zip"), &[("assets/x", b"1")]);
        zip(&dir.join("badjson.zip"), &[("pack.mcmeta", b"{nope")]);
        zip(&dir.join("nodesc.zip"), &[("pack.mcmeta", br#"{"pack":{"pack_format":1}}"#)]);
        zip(&dir.join("nosection.zip"), &[("pack.mcmeta", br#"{"other":{}}"#)]);
        zip(&dir.join("good.zip"), &[("pack.mcmeta", GOOD)]);
        std::fs::write(dir.join("notazip.zip"), b"garbage").unwrap();
        let r = folder(&dir);
        let mut names: Vec<(String, String)> = r.available().iter().map(|p| (p.name(), p.description())).collect();
        names.sort();
        assert_eq!(
            names,
            vec![("good.zip".to_string(), "A good pack".to_string()), ("nosection.zip".to_string(), INVALID_DESCRIPTION.to_string())]
        );
        // (`Formatting.RED` + the text)
        assert_eq!(INVALID_DESCRIPTION, "\u{a7}cInvalid pack.mcmeta (or missing 'pack' section)");
    }

    #[test]
    fn options_skin_selects_by_file_name_and_an_unknown_name_selects_nothing() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("rp");
        std::fs::create_dir_all(&dir).unwrap();
        zip(&dir.join("one.zip"), &[("pack.mcmeta", GOOD)]);
        zip(&dir.join("two.zip"), &[("pack.mcmeta", GOOD)]);
        let r = ResourcePacks::new(&dir, None, None, "two.zip");
        assert_eq!(r.selected_name(), "two.zip");
        assert!(r.selected_path().unwrap().ends_with("two.zip"));
        let i_one = r.available().iter().position(|p| p.name() == "one.zip").unwrap();
        let i_two = r.available().iter().position(|p| p.name() == "two.zip").unwrap();
        assert!(r.is_selected(i_two) && !r.is_selected(i_one));
        for name in ["Default", "gone.zip", ""] {
            let r = ResourcePacks::new(&dir, None, None, name);
            assert_eq!(r.selected_name(), "Default", "skin:{name}");
            assert!(r.selected().is_empty());
        }
    }

    #[test]
    fn selecting_and_deselecting_changes_the_name_options_stores() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("rp");
        std::fs::create_dir_all(&dir).unwrap();
        zip(&dir.join("one.zip"), &[("pack.mcmeta", GOOD)]);
        let mut r = ResourcePacks::new(&dir, None, None, "Default");
        r.set_selected(Some(0));
        assert_eq!(r.selected_name(), "one.zip");
        r.set_selected(Some(7)); // (no such entry: the list is cleared, as the exception path does)
        assert_eq!(r.selected_name(), "Default");
        r.set_selected(Some(0));
        r.set_selected(None);
        assert_eq!(r.selected_name(), "Default");
    }

    #[test]
    fn reload_keeps_known_packs_drops_gone_ones_and_notices_a_changed_file() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("rp");
        std::fs::create_dir_all(&dir).unwrap();
        zip(&dir.join("one.zip"), &[("pack.mcmeta", GOOD)]);
        let mut r = ResourcePacks::new(&dir, None, None, "Default");
        assert_eq!(r.available()[0].description(), "A good pack");
        // a new pack dropped in shows up
        zip(&dir.join("two.zip"), &[("pack.mcmeta", br#"{"pack":{"pack_format":1,"description":"Two"}}"#)]);
        r.reload();
        assert_eq!(r.available().len(), 2);
        // a changed file (other last-modified time) is loaded again
        let one = dir.join("one.zip");
        zip(&one, &[("pack.mcmeta", br#"{"pack":{"pack_format":1,"description":"Changed"}}"#)]);
        let f = std::fs::OpenOptions::new().write(true).open(&one).unwrap();
        f.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(120)).unwrap();
        drop(f);
        r.reload();
        let d: Vec<String> = r.available().iter().filter(|p| p.name() == "one.zip").map(|p| p.description()).collect();
        assert_eq!(d, vec!["Changed".to_string()]);
        // a deleted pack is gone from the list but stays selected until another is chosen (`reload` leaves the selection alone)
        r.set_selected(r.available().iter().position(|p| p.name() == "two.zip"));
        std::fs::remove_file(dir.join("two.zip")).unwrap();
        r.reload();
        assert_eq!(r.available().len(), 1);
        assert_eq!(r.selected_name(), "two.zip");
        assert!(!r.is_selected(0));
    }

    #[test]
    fn the_icon_is_the_packs_or_the_default() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("rp");
        std::fs::create_dir_all(&dir).unwrap();
        let png = |c: u8| {
            let mut out = Vec::new();
            let mut enc = png::Encoder::new(&mut out, 2, 2);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&[c; 16]).unwrap();
            drop(w);
            out
        };
        zip(&dir.join("with.zip"), &[("pack.mcmeta", GOOD), ("pack.png", &png(200))]);
        zip(&dir.join("without.zip"), &[("pack.mcmeta", GOOD)]);
        zip(&dir.join("broken.zip"), &[("pack.mcmeta", GOOD), ("pack.png", b"not a png")]);
        // a header that claims a 100000 x 100000 picture: refused before anything is allocated, the pack is listed with the default icon
        let huge = {
            let mut ihdr = Vec::new();
            ihdr.extend_from_slice(&100_000u32.to_be_bytes());
            ihdr.extend_from_slice(&100_000u32.to_be_bytes());
            ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
            let mut c = 0xFFFF_FFFFu32;
            for b in b"IHDR".iter().chain(ihdr.iter()) {
                c ^= *b as u32;
                for _ in 0..8 {
                    c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
                }
            }
            let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
            out.extend_from_slice(b"IHDR");
            out.extend_from_slice(&ihdr);
            out.extend_from_slice(&(!c).to_be_bytes());
            // a one-byte-ish IDAT: the decoder reads the header chunks up to the first image data
            out.extend_from_slice(&[0, 0, 0, 2, b'I', b'D', b'A', b'T', 0x78, 0x01, 0xec, 0x1a, 0x7e, 0xd2]);
            out
        };
        zip(&dir.join("huge.zip"), &[("pack.mcmeta", GOOD), ("pack.png", &huge)]);
        let default = Image::decode_png(&png(9)).unwrap();
        let r = ResourcePacks::new(&dir, Some(default), None, "Default");
        let px = |n: &str| r.available().iter().find(|p| p.name() == n).unwrap().icon.as_ref().unwrap().rgba[0];
        assert_eq!(px("with.zip"), 200);
        assert_eq!(px("without.zip"), 9);
        assert_eq!(px("broken.zip"), 9);
        assert_eq!(px("huge.zip"), 9);
    }
}

/// The resource stack behind the selection: what `Minecraft.reloadResources` leaves must be what a fresh start with the same
/// selection reads (no GL here: the stitched atlas, the language and the pack list).
#[cfg(test)]
mod reload_tests {
    use super::*;
    use crate::atlas::Atlas;
    use crate::resources::Resources;

    fn png(w: u32, h: u32, rgba: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
        let mut raw = Vec::new();
        for y in 0..h {
            for x in 0..w {
                raw.extend_from_slice(&rgba(x, y));
            }
        }
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut wr = enc.write_header().unwrap();
        wr.write_image_data(&raw).unwrap();
        drop(wr);
        out
    }

    fn zip(path: &Path, entries: &[(&str, Vec<u8>)]) {
        let file = std::fs::File::create(path).unwrap();
        let mut z = zip::ZipWriter::new(file);
        let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
        for (name, bytes) in entries {
            z.start_file(*name, opts).unwrap();
            std::io::Write::write_all(&mut z, bytes).unwrap();
        }
        z.finish().unwrap();
    }

    const META: &str = r#"{"pack":{"pack_format":1,"description":"x"}}"#;
    const ANIM: &str = r#"{"animation":{"frametime":3,"frames":[0,1,{"index":2,"time":5}]}}"#;

    /// A jar with a few block sprites (a strip with its own `.mcmeta` too), a language file, `pack.mcmeta`.
    fn make_jar(dir: &Path) -> PathBuf {
        let jar = dir.join("client.jar");
        zip(
            &jar,
            &[
                ("assets/minecraft/textures/blocks/stone.png", png(16, 16, |_, _| [10, 10, 10, 255])),
                ("assets/minecraft/textures/blocks/dirt.png", png(16, 16, |_, _| [20, 20, 20, 255])),
                ("assets/minecraft/textures/blocks/glass.png", png(16, 16, |_, _| [30, 30, 30, 255])),
                ("assets/minecraft/textures/blocks/lava_still.png", png(16, 64, |_, y| [40 + (y / 16) as u8, 0, 0, 255])),
                ("assets/minecraft/textures/blocks/lava_still.png.mcmeta", ANIM.as_bytes().to_vec()),
                ("assets/minecraft/lang/en_US.lang", b"gui.done=Done\nresourcePack.title=Select Resource Pack\n".to_vec()),
                ("pack.mcmeta", META.as_bytes().to_vec()),
            ],
        );
        jar
    }

    fn make_pack(dir: &Path) -> PathBuf {
        let p = dir.join("resourcepacks");
        std::fs::create_dir_all(&p).unwrap();
        zip(
            &p.join("alpha.zip"),
            &[
                ("pack.mcmeta", META.as_bytes().to_vec()),
                ("assets/minecraft/textures/blocks/stone.png", png(16, 16, |_, _| [200, 1, 1, 255])),
                // an HD sprite next to the 16 x 16 ones
                ("assets/minecraft/textures/blocks/dirt.png", png(32, 32, |x, _| [2, 100 + x as u8, 2, 255])),
                // a strip with no `.mcmeta` of its own: the jar's does not apply to a texture of a higher pack, so it is not an animation
                ("assets/minecraft/textures/blocks/lava_still.png", png(16, 64, |_, _| [9, 9, 9, 255])),
                // a `.mcmeta` that does not read: the sprite is left out
                ("assets/minecraft/textures/blocks/glass.png", png(16, 16, |_, _| [5, 5, 5, 255])),
                ("assets/minecraft/textures/blocks/glass.png.mcmeta", br#"{"animation":{"frametime":0}}"#.to_vec()),
                ("assets/minecraft/lang/en_US.lang", b"gui.done=Finished\n".to_vec()),
            ],
        );
        p
    }

    /// The stitched atlas as bytes plus the placement of each sprite (name, x, y, width, frames), to compare two stacks.
    type Print = (Vec<u8>, Vec<(String, i32, i32, i32, usize)>);

    fn fingerprint(res: &mut Resources) -> Print {
        let a = Atlas::stitch(res, 16384);
        let sprites = a.sprites.iter().map(|s| (s.name.clone(), s.x, s.y, s.width, s.frames.len())).collect();
        (a.image(0).rgba, sprites)
    }

    #[test]
    fn a_reload_leaves_what_a_fresh_start_with_the_same_selection_reads() {
        let t = tempfile::tempdir().unwrap();
        let jar = make_jar(t.path());
        let packs_dir = make_pack(t.path());
        // fresh start, Default
        let mut fresh_default = Resources::open(&jar).unwrap();
        let default_print = fingerprint(&mut fresh_default);
        // fresh start with the pack (options.skin = alpha.zip)
        let repo = ResourcePacks::new(&packs_dir, None, None, "alpha.zip");
        let mut fresh_alpha = Resources::open(&jar).unwrap();
        fresh_alpha.set_selected(repo.selected_path());
        let alpha_print = fingerprint(&mut fresh_alpha);
        assert_ne!(alpha_print, default_print, "the pack changes the atlas");
        // the running game: Default, then the pack is clicked, then Default again
        let mut repo = ResourcePacks::new(&packs_dir, None, None, "Default");
        let mut running = Resources::open(&jar).unwrap();
        running.set_selected(repo.selected_path());
        assert_eq!(fingerprint(&mut running), default_print);
        repo.set_selected(Some(0));
        running.set_selected(repo.selected_path());
        assert_eq!(fingerprint(&mut running), alpha_print, "reload == fresh start with the pack");
        repo.set_selected(None);
        running.set_selected(repo.selected_path());
        assert_eq!(fingerprint(&mut running), default_print, "deselecting == a fresh Default start");
    }

    #[test]
    fn the_packs_sprites_are_stitched_as_texture_atlas_sprite_load_reads_them() {
        let t = tempfile::tempdir().unwrap();
        let jar = make_jar(t.path());
        let packs_dir = make_pack(t.path());
        let mut res = Resources::open(&jar).unwrap();
        res.set_selected(Some(&packs_dir.join("alpha.zip")));
        let a = Atlas::stitch(&mut res, 16384);
        // stone: the pack's pixels; dirt: 32 x 32
        assert_eq!(a.sprite("stone").frames[0][0], 0xFFC80101);
        assert_eq!((a.sprite("dirt").width, a.sprite("dirt").frames[0].len()), (32, 32 * 32));
        // lava_still: the pack's strip has no `.mcmeta` of its own and is not square: left out (missingno)
        assert_eq!(a.sprite("lava_still").name, "missingno");
        // glass: an unreadable `.mcmeta` leaves the sprite out as well
        assert_eq!(a.sprite("glass").name, "missingno");
        // the jar alone: the strip animates with the jar's `.mcmeta`
        let mut jar_only = Resources::open(&jar).unwrap();
        let b = Atlas::stitch(&mut jar_only, 16384);
        let lava = b.sprite("lava_still");
        assert_eq!((lava.name.as_str(), lava.frames.len()), ("lava_still", 4));
        let anim = lava.anim.as_ref().unwrap();
        assert_eq!((anim.index.clone(), anim.time.clone(), anim.default_time), (vec![0, 1, 2], vec![-1, -1, 5], 3));
        assert_eq!(b.sprite("glass").name, "glass");
    }

    #[test]
    fn a_pack_with_its_own_mcmeta_animates() {
        let t = tempfile::tempdir().unwrap();
        let jar = make_jar(t.path());
        let dir = t.path().join("resourcepacks");
        std::fs::create_dir_all(&dir).unwrap();
        zip(
            &dir.join("anim.zip"),
            &[
                ("pack.mcmeta", META.as_bytes().to_vec()),
                ("assets/minecraft/textures/blocks/lava_still.png", png(16, 48, |_, y| [100 + (y / 16) as u8, 0, 0, 255])),
                ("assets/minecraft/textures/blocks/lava_still.png.mcmeta", br#"{"animation":{"frames":[2,0]}}"#.to_vec()),
            ],
        );
        let mut res = Resources::open(&jar).unwrap();
        res.set_selected(Some(&dir.join("anim.zip")));
        let a = Atlas::stitch(&mut res, 16384);
        let lava = a.sprite("lava_still");
        assert_eq!(lava.frames.len(), 3);
        let anim = lava.anim.as_ref().unwrap();
        assert_eq!((anim.index.clone(), anim.default_time), (vec![2, 0], 1));
        // a frame index past the strip is refused (`invalid frameindex 3`): the sprite is left out
        zip(
            &dir.join("anim.zip"),
            &[
                ("pack.mcmeta", META.as_bytes().to_vec()),
                ("assets/minecraft/textures/blocks/lava_still.png", png(16, 48, |_, _| [1, 1, 1, 255])),
                ("assets/minecraft/textures/blocks/lava_still.png.mcmeta", br#"{"animation":{"frames":[3]}}"#.to_vec()),
            ],
        );
        let mut res = Resources::open(&jar).unwrap();
        res.set_selected(Some(&dir.join("anim.zip")));
        assert_eq!(Atlas::stitch(&mut res, 16384).sprite("lava_still").name, "missingno");
    }

    #[test]
    fn the_language_of_a_pack_replaces_the_lines_of_the_default_pack() {
        let t = tempfile::tempdir().unwrap();
        let jar = make_jar(t.path());
        let packs_dir = make_pack(t.path());
        let mut res = Resources::open(&jar).unwrap();
        let lang = crate::lang::Lang::load_many(&res.get_all("lang/en_US.lang"));
        assert_eq!((lang.translate("gui.done"), lang.translate("resourcePack.title")), ("Done".into(), "Select Resource Pack".into()));
        res.set_selected(Some(&packs_dir.join("alpha.zip")));
        let lang = crate::lang::Lang::load_many(&res.get_all("lang/en_US.lang"));
        assert_eq!(lang.translate("gui.done"), "Finished");
        assert_eq!(lang.translate("resourcePack.title"), "Select Resource Pack", "lines the pack lacks stay the default pack's");
    }
}
