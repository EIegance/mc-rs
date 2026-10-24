//! EXT-CTM (not vanilla): reads the CTM rules of the resource packs (`ctm_pack.rs`) and the images of their tiles. Every `.properties` file under
//! `optifine/ctm/` and `mcpatcher/ctm/` of a pack is a rule; one that cannot be used (a method that is not supported, a tile that is not there)
//! is left out with a message on stderr, the others still work.

use crate::atlas::LoadedSprite;
use crate::ctm_pack::{self, Method, PackCtm};
use crate::resources::Resources;
use render_gl::Image;
use std::collections::HashMap;

/// The rules and the sprites to stitch for them (`ctm:<path>`; the 47 tiles of a `ctm_compact` rule are `ctm:<file>#<n>`).
pub struct Loaded {
    pub pack: PackCtm,
    pub sprites: Vec<(String, LoadedSprite)>,
}

/// The name of the sprite of the tile image at `path` (under `assets/minecraft/`, without `.png`).
fn sprite_name(path: &str) -> String {
    format!("ctm:{path}")
}

/// The first frame of a tile image: the image's top `width` x `width` pixels.
fn load_tile(res: &mut Resources, path: &str) -> Option<(usize, Vec<u32>)> {
    let bytes = res.get(&format!("{path}.png")).ok()?;
    let img = Image::decode_png(&bytes).ok()?;
    let w = img.width as usize;
    if w == 0 || (img.height as usize) < w {
        return None;
    }
    let mut px = Vec::with_capacity(w * w);
    for y in 0..w {
        for x in 0..w {
            px.push(img.argb(x as u32, y as u32));
        }
    }
    Some((w, px))
}

/// Reads the rules of the packs. A message for every file that could not be used goes to stderr and to the returned list.
pub fn load(res: &mut Resources) -> (Loaded, Vec<String>) {
    let mut messages = Vec::new();
    let mut files: Vec<String> = res.list("optifine/ctm/").into_iter().chain(res.list("mcpatcher/ctm/")).filter(|f| f.ends_with(".properties")).collect();
    files.sort();
    files.dedup();
    let mut images: HashMap<String, Option<(usize, Vec<u32>)>> = HashMap::new();
    let mut rules = Vec::new();
    let mut sprites: Vec<(String, LoadedSprite)> = Vec::new();
    let mut made: std::collections::HashSet<String> = std::collections::HashSet::new();
    'files: for f in files {
        let Ok(bytes) = res.get(&f) else { continue };
        let mut rule = match ctm_pack::parse_rule(&f, &String::from_utf8_lossy(&bytes)) {
            Ok(r) => r,
            Err(e) => {
                messages.push(format!("{f}: {e}"));
                continue;
            }
        };
        // the tile images
        let mut tiles: Vec<Option<(String, usize, Vec<u32>)>> = Vec::new();
        for src in &rule.tile_srcs {
            let Some(cands) = src else {
                tiles.push(None);
                continue;
            };
            let mut found = None;
            for c in cands {
                let img = images.entry(c.clone()).or_insert_with(|| load_tile(res, c)).clone();
                if let Some((w, px)) = img {
                    found = Some((c.clone(), w, px));
                    break;
                }
            }
            match found {
                Some(t) => tiles.push(Some(t)),
                None => {
                    messages.push(format!("{f}: the tile '{}' is missing", cands[0]));
                    continue 'files;
                }
            }
        }
        if rule.method == Method::CtmCompact {
            let imgs: Vec<&(String, usize, Vec<u32>)> = tiles.iter().take(5).flatten().collect();
            if imgs.len() < 5 || imgs.iter().any(|t| t.1 != imgs[0].1 || t.1 % 2 != 0) {
                messages.push(format!("{f}: the 5 tiles of ctm_compact must be there and equally large"));
                continue;
            }
            let w = imgs[0].1;
            let baked = ctm_pack::bake_compact(&imgs.iter().map(|t| t.2.clone()).collect::<Vec<_>>(), w);
            rule.tiles = Vec::new();
            for (k, px) in baked.into_iter().enumerate() {
                let name = format!("ctm:{f}#{k}");
                if made.insert(name.clone()) {
                    sprites.push((name.clone(), LoadedSprite { width: w as i32, frames: vec![px], anim: None }));
                }
                rule.tiles.push(Some(name));
            }
        } else {
            rule.tiles = Vec::new();
            for t in tiles {
                match t {
                    None => rule.tiles.push(None),
                    Some((path, w, px)) => {
                        let name = sprite_name(&path);
                        if made.insert(name.clone()) {
                            sprites.push((name.clone(), LoadedSprite { width: w as i32, frames: vec![px], anim: None }));
                        }
                        rule.tiles.push(Some(name));
                    }
                }
            }
        }
        rules.push(rule);
    }
    for m in &messages {
        eprintln!("Connected textures: {m}");
    }
    (Loaded { pack: PackCtm::new(rules), sprites }, messages)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::Path;

    /// An empty jar (only a `pack.mcmeta`) in `dir`.
    fn empty_jar(dir: &Path) -> std::path::PathBuf {
        let jar = dir.join("client.jar");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
        zip.start_file("pack.mcmeta", zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(&mut zip, b"{}").unwrap();
        zip.finish().unwrap();
        jar
    }

    fn test_pack_dir() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/ctm_pack")
    }

    /// The test pack of `testdata/ctm_pack` (written by `tools/scripts/gen_ctm_testpack.py`) over an empty jar.
    pub(crate) fn resources(dir: &Path) -> Resources {
        let mut res = Resources::open(&empty_jar(dir)).unwrap();
        res.use_pack(&test_pack_dir()).unwrap();
        res
    }

    /// Red channel of a pixel.
    fn red(p: u32) -> u32 {
        (p >> 16) & 255
    }

    #[test]
    fn the_test_pack_loads_and_the_overlay_is_left_out_with_a_message() {
        let dir = tempfile::tempdir().unwrap();
        let mut res = resources(dir.path());
        let (l, messages) = load(&mut res);
        let mut sources: Vec<&str> = l.pack.rules.iter().map(|r| r.source.rsplit('/').next().unwrap()).collect();
        sources.sort();
        assert_eq!(sources, ["brick.properties", "cobble.properties", "fixedtop.properties", "glass.properties", "hv.properties", "planks.properties", "sand.properties", "sandstone.properties", "shelf.properties", "vh.properties"]);
        assert_eq!(messages.len(), 1, "{messages:?}");
        assert!(messages[0].contains("overlay.properties") && messages[0].contains("not supported"), "{messages:?}");
        // the glass tiles: ctm:<path>, red = the tile's number, green = the group
        let sprite = |n: &str| &l.sprites.iter().find(|(name, _)| name == n).unwrap_or_else(|| panic!("{n}")).1;
        let t = sprite("ctm:optifine/ctm/glass/26");
        assert_eq!((t.width, red(t.frames[0][0]), (t.frames[0][0] >> 8) & 255), (4, 26, 10));
        // the compact set is made into 47 tiles
        let n = l.sprites.iter().filter(|(name, _)| name.contains("cobble.properties#")).count();
        assert_eq!(n, 47);
        // (a fully connected tile is the compact tile 1, a lone one tile 0, the four inside corners tile 4)
        assert_eq!(red(sprite("ctm:optifine/ctm/cobble/cobble.properties#26").frames[0][5]), 1);
        assert_eq!(red(sprite("ctm:optifine/ctm/cobble/cobble.properties#0").frames[0][5]), 0);
        assert_eq!(red(sprite("ctm:optifine/ctm/cobble/cobble.properties#46").frames[0][5]), 4);
        // the rules of a pack come out in the same order each time
        let again = load(&mut res).0;
        assert_eq!(again.pack.rules.iter().map(|r| r.source.clone()).collect::<Vec<_>>(), l.pack.rules.iter().map(|r| r.source.clone()).collect::<Vec<_>>());
    }

    #[test]
    fn a_pack_without_ctm_files_gives_no_rules() {
        let dir = tempfile::tempdir().unwrap();
        let mut res = Resources::open(&empty_jar(dir.path())).unwrap();
        let (l, messages) = load(&mut res);
        assert!(l.pack.is_empty() && l.sprites.is_empty() && messages.is_empty());
    }

    fn walk(d: &Path, root: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, root, out);
            } else {
                out.push((p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"), std::fs::read(&p).unwrap()));
            }
        }
    }

    #[test]
    fn a_zip_pack_is_read_like_a_folder() {
        // the same files in a zip: the list and the reads go through the archive
        let dir = tempfile::tempdir().unwrap();
        let src = test_pack_dir();
        let mut files = Vec::new();
        walk(&src, &src, &mut files);
        let packzip = dir.path().join("pack.zip");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&packzip).unwrap());
        for (name, bytes) in &files {
            zip.start_file(name.as_str(), zip::write::SimpleFileOptions::default()).unwrap();
            std::io::Write::write_all(&mut zip, bytes).unwrap();
        }
        zip.finish().unwrap();
        let mut res = Resources::open(&empty_jar(dir.path())).unwrap();
        res.use_pack(&packzip).unwrap();
        let (l, messages) = load(&mut res);
        assert_eq!((l.pack.rules.len(), messages.len()), (10, 1));
    }

    #[test]
    fn a_rule_with_a_missing_tile_is_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("pack");
        std::fs::create_dir_all(pack.join("assets/minecraft/mcpatcher/ctm/x")).unwrap();
        std::fs::write(pack.join("pack.mcmeta"), "{}").unwrap();
        std::fs::write(pack.join("assets/minecraft/mcpatcher/ctm/x/x.properties"), "method=fixed\ntiles=7\nmatchBlocks=1\n").unwrap();
        let mut res = Resources::open(&empty_jar(dir.path())).unwrap();
        res.use_pack(&pack).unwrap();
        let (l, messages) = load(&mut res);
        assert!(l.pack.is_empty());
        assert!(messages.len() == 1 && messages[0].contains("missing"), "{messages:?}");
    }
}
