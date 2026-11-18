//! VOX alpha 5 (A5-8): the looks the user draws for villagers, `hat_<profession>.png`, `badge_<level>.png` and `face_<variant>.png`
//! (`docs/extensions/villagers/TEXTURES.md`). Every file is optional: a villager draws a layer only when its file is there and decodes, else
//! nothing (the plain profession texture). The layers are boxes of their own over the villager model (`mob_models::LookLayer`), so no texture
//! is composited on the CPU.
//!
//! Where the files are: `<backports>/textures/entity/villager/vox/` (what a personal build ships), else `vendor-private/textures/Villagers/` next to
//! the backports' folder (the user's own folder, so a development run needs no copy). The folders are scanned once, when the first villager is drawn.

use crate::mob_models::LookLayer;
use crate::vox_show::VoxLook;
use mc_core::vox_ext::types::Prof;
use render_gl::Image;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The folder below the backports' root where a build holds the files.
pub const DIR: &str = "textures/entity/villager/vox";
/// The user's folder below `vendor-private/textures` (the same names, plus the `templates` folder that is never read).
pub const USER_SUBDIR: &str = "Villagers";
/// The prefix of the texture keys `Ctx::bind` resolves here (`voxlook:hat_farmer.png`).
pub const BIND_PREFIX: &str = "voxlook:";
/// The highest level that has a badge file (`badge_1.png` .. `badge_5.png`).
pub const LEVELS: usize = 5;

/// The professions that have a hat file: all but the unemployed (nothing to wear), the bandit (a guard) and the guard (it wears helmets).
pub fn hat_profs() -> impl Iterator<Item = Prof> {
    Prof::ALL.into_iter().filter(|p| !matches!(p, Prof::Unemployed | Prof::Bandit | Prof::Guard))
}

/// `hat_farmer.png`: the hat file of a profession (`None` for one that has none).
pub fn hat_file(p: Prof) -> Option<String> {
    hat_profs().any(|h| h == p).then(|| format!("hat_{}.png", p.name().to_lowercase()))
}

/// `badge_3.png`: the badge file of a level (`None` outside 1..=5).
pub fn badge_file(level: i32) -> Option<String> {
    (1..=LEVELS as i32).contains(&level).then(|| format!("badge_{level}.png"))
}

/// The variant name of a face file (`face_scar.png` is `scar`), or `None` when the name is not a face file.
pub fn face_variant(file: &str) -> Option<&str> {
    let v = file.strip_prefix("face_")?.strip_suffix(".png")?;
    (!v.is_empty() && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')).then_some(v)
}

/// What the scanned folders hold: the file name of each layer that is there.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Index {
    hats: Vec<(Prof, String)>,
    badges: [Option<String>; LEVELS],
    /// The face pool, sorted by variant name.
    faces: Vec<String>,
    /// Where a file name is (the first folder that has it).
    dirs: Vec<(String, PathBuf)>,
}

impl Index {
    /// Scans the folders in order (the first that has a file wins); a missing folder or file is simply nothing.
    pub fn scan(dirs: &[PathBuf]) -> Index {
        let mut ix = Index::default();
        for dir in dirs {
            let Ok(rd) = std::fs::read_dir(dir) else { continue };
            let mut names: Vec<String> = rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file())).filter_map(|e| e.file_name().into_string().ok()).collect();
            names.sort();
            for n in names {
                let known = hat_profs().any(|p| hat_file(p).as_deref() == Some(n.as_str()))
                    || (1..=LEVELS as i32).any(|l| badge_file(l).as_deref() == Some(n.as_str()))
                    || face_variant(&n).is_some();
                if known && !ix.has(&n) {
                    ix.dirs.push((n, dir.clone()));
                }
            }
        }
        ix.hats = hat_profs().filter_map(|p| hat_file(p).filter(|f| ix.has(f)).map(|f| (p, f))).collect();
        for l in 1..=LEVELS {
            ix.badges[l - 1] = badge_file(l as i32).filter(|f| ix.has(f));
        }
        ix.faces = ix.dirs.iter().map(|(n, _)| n.as_str()).filter(|n| face_variant(n).is_some()).map(str::to_string).collect();
        ix.faces.sort();
        ix
    }

    fn has(&self, file: &str) -> bool {
        self.dirs.iter().any(|(n, _)| n == file)
    }

    /// The path of a file of the index.
    pub fn path(&self, file: &str) -> Option<PathBuf> {
        self.dirs.iter().find(|(n, _)| n == file).map(|(n, d)| d.join(n))
    }

    pub fn hat(&self, p: Prof) -> Option<&str> {
        self.hats.iter().find(|(h, _)| *h == p).map(|(_, f)| f.as_str())
    }

    pub fn badge(&self, level: i32) -> Option<&str> {
        self.badges.get(usize::try_from(level - 1).ok()?)?.as_deref()
    }

    /// The face of a villager: `variant` (a stable number of the villager) picks one of the pool; `None` when no face file is there.
    pub fn face(&self, variant: u32) -> Option<&str> {
        if self.faces.is_empty() {
            return None;
        }
        // (a multiplicative hash, so the neighbouring entity ids do not walk through the pool in order)
        let h = variant.wrapping_mul(0x9E37_79B1) >> 8;
        self.faces.get(h as usize % self.faces.len()).map(String::as_str)
    }

    pub fn is_empty(&self) -> bool {
        self.dirs.is_empty()
    }
}

/// The texture keys of the layers one villager wears (the keys `Ctx::bind` takes), `None` for a layer without a file.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Layers {
    pub hat: Option<String>,
    pub face: Option<String>,
    pub badge: Option<String>,
}

impl Layers {
    pub fn is_empty(&self) -> bool {
        self.hat.is_none() && self.face.is_none() && self.badge.is_none()
    }

    pub fn key(&self, l: LookLayer) -> Option<&str> {
        match l {
            LookLayer::Hat => self.hat.as_deref(),
            LookLayer::Face => self.face.as_deref(),
            LookLayer::Badge => self.badge.as_deref(),
        }
    }
}

/// The number that picks a villager's face: the server's fixed look (stable across reloads, restarts and between single player and a server), else the entity id.
pub fn face_variant_of(look: &VoxLook) -> u32 {
    look.look.map_or(look.salt as u32, u32::from)
}

/// The layers a villager wears, from an index: a villager without the overhaul (`prof` none) wears nothing.
pub fn layers_in(ix: &Index, look: &VoxLook) -> Layers {
    let Some(prof) = look.prof else { return Layers::default() };
    let key = |f: &str| format!("{BIND_PREFIX}{f}");
    Layers {
        hat: ix.hat(prof).map(key),
        face: ix.face(face_variant_of(look)).map(key),
        badge: ix.badge(i32::from(look.level)).map(key),
    }
}

static INDEX: OnceLock<Index> = OnceLock::new();

/// The folders to scan, from the backports' root (`backport::find_root`), if there is one.
fn folders(root: Option<&Path>) -> Vec<PathBuf> {
    let Some(root) = root else { return Vec::new() };
    let mut v = vec![root.join(DIR)];
    if let Some(vendor) = root.parent() {
        v.push(vendor.join("textures").join(USER_SUBDIR));
    }
    v
}

/// The index of the real folders, scanned on first use.
pub fn index() -> &'static Index {
    INDEX.get_or_init(|| Index::scan(&folders(crate::backport::root().as_deref())))
}

/// The layers a villager wears now: nothing when `vox_looks` is off or no file is there (cheap: one flag and a few lookups).
pub fn layers(look: &VoxLook) -> Layers {
    // (the files first: with none, which is every game but the user's, a villager costs one lookup)
    let ix = index();
    if ix.is_empty() || look.prof.is_none() || !crate::ext_options::vox_looks() {
        return Layers::default();
    }
    layers_in(ix, look)
}

/// The picture of a texture key's file (`hat_farmer.png`): `None` when the file is not in the index, unreadable or not a PNG.
pub fn image_in(ix: &Index, file: &str) -> Option<Image> {
    let bytes = std::fs::read(ix.path(file)?).ok()?;
    Image::decode_png(&bytes).ok().filter(|i| i.width > 0 && i.height > 0)
}

/// The picture `Ctx::bind` uploads for a `voxlook:` key; a file that went bad since the scan is a clear 2 x 2 (nothing drawn).
pub fn bind_image(file: &str) -> Image {
    image_in(index(), file).unwrap_or(Image { width: 2, height: 2, rgba: vec![0; 16] })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::vox_ext::types::Prof;

    fn png(w: u32) -> Vec<u8> {
        mc_art_image::encode_png(&mc_art_image::Image::new(w, w, vec![200; (w * w * 4) as usize]).unwrap())
    }

    fn put(dir: &Path, name: &str, bytes: &[u8]) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(name), bytes).unwrap();
    }

    fn look(prof: Option<Prof>, level: u8, salt: i32) -> VoxLook {
        VoxLook { prof, level, salt, ..VoxLook::default() }
    }

    #[test]
    fn file_names_follow_the_profession_level_and_variant() {
        assert_eq!(hat_file(Prof::Farmer).as_deref(), Some("hat_farmer.png"));
        assert_eq!(hat_file(Prof::Consul).as_deref(), Some("hat_consul.png"));
        assert_eq!(hat_file(Prof::Unemployed), None);
        assert_eq!(hat_file(Prof::Guard), None);
        assert_eq!(badge_file(1).as_deref(), Some("badge_1.png"));
        assert_eq!(badge_file(5).as_deref(), Some("badge_5.png"));
        assert_eq!(badge_file(0), None);
        assert_eq!(badge_file(6), None);
        assert_eq!(face_variant("face_scar.png"), Some("scar"));
        assert_eq!(face_variant("face_.png"), None);
        assert_eq!(face_variant("hat_farmer.png"), None);
        assert_eq!(face_variant("face_a b.png"), None);
    }

    #[test]
    fn the_scan_finds_what_is_there_and_ignores_the_rest() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("v");
        put(&d, "hat_farmer.png", &png(64));
        put(&d, "badge_2.png", &png(64));
        put(&d, "face_b.png", &png(64));
        put(&d, "face_a.png", &png(64));
        put(&d, "hat_unemployed.png", &png(64));
        put(&d, "notes.txt", b"x");
        put(&d.join("templates"), "hat_mason.png", &png(64));
        let ix = Index::scan(&[d]);
        assert_eq!(ix.hat(Prof::Farmer), Some("hat_farmer.png"));
        assert_eq!(ix.hat(Prof::Mason), None, "the templates folder is not read");
        assert_eq!(ix.hat(Prof::Unemployed), None);
        assert_eq!(ix.badge(2), Some("badge_2.png"));
        assert_eq!(ix.badge(1), None);
        assert_eq!(ix.badge(0), None);
        assert_eq!(ix.badge(-3), None);
        assert_eq!(ix.badge(9), None);
        assert_eq!(ix.faces, vec!["face_a.png".to_string(), "face_b.png".to_string()]);
    }

    #[test]
    fn the_first_folder_wins_and_a_missing_folder_is_nothing() {
        let t = tempfile::tempdir().unwrap();
        let (a, b) = (t.path().join("a"), t.path().join("b"));
        put(&a, "hat_cleric.png", &png(64));
        put(&b, "hat_cleric.png", &png(32));
        put(&b, "hat_mason.png", &png(32));
        let ix = Index::scan(&[t.path().join("missing"), a.clone(), b.clone()]);
        assert_eq!(ix.path("hat_cleric.png"), Some(a.join("hat_cleric.png")));
        assert_eq!(ix.path("hat_mason.png"), Some(b.join("hat_mason.png")));
        assert!(Index::scan(&[t.path().join("missing")]).is_empty());
        assert!(Index::scan(&[]).is_empty());
    }

    #[test]
    fn a_villager_wears_only_the_layers_that_have_a_file() {
        let t = tempfile::tempdir().unwrap();
        put(t.path(), "hat_farmer.png", &png(64));
        put(t.path(), "badge_3.png", &png(64));
        let ix = Index::scan(&[t.path().to_path_buf()]);
        let l = layers_in(&ix, &look(Some(Prof::Farmer), 3, 7));
        assert_eq!(l, Layers { hat: Some("voxlook:hat_farmer.png".into()), face: None, badge: Some("voxlook:badge_3.png".into()) });
        assert_eq!(l.key(LookLayer::Hat), Some("voxlook:hat_farmer.png"));
        assert_eq!(l.key(LookLayer::Face), None);
        // another profession and level: nothing
        assert!(layers_in(&ix, &look(Some(Prof::Mason), 1, 7)).is_empty());
        // no overhaul on this villager: nothing
        assert!(layers_in(&ix, &look(None, 3, 7)).is_empty());
        // an empty index: nothing for anybody
        assert!(layers_in(&Index::default(), &look(Some(Prof::Farmer), 3, 7)).is_empty());
    }

    #[test]
    fn the_face_is_stable_per_villager_and_spreads_over_the_pool() {
        let t = tempfile::tempdir().unwrap();
        for f in ["face_1.png", "face_2.png", "face_3.png"] {
            put(t.path(), f, &png(64));
        }
        let ix = Index::scan(&[t.path().to_path_buf()]);
        assert_eq!(ix.face(41), ix.face(41));
        let seen: std::collections::HashSet<_> = (0..60u32).filter_map(|i| ix.face(i)).collect();
        assert_eq!(seen.len(), 3);
        // a negative entity id is just another number
        assert!(ix.face(-5i32 as u32).is_some());
        assert_eq!(Index::default().face(3), None);
    }

    /// Sync audit 1116 (1): the face follows the server's fixed look (metadata 19), never the network entity id, which is new at every load.
    #[test]
    fn the_face_follows_the_servers_look_not_the_entity_id() {
        let t = tempfile::tempdir().unwrap();
        for f in ["face_1.png", "face_2.png", "face_3.png", "face_4.png"] {
            put(t.path(), f, &png(64));
        }
        let ix = Index::scan(&[t.path().to_path_buf()]);
        let with = |look: Option<u8>, id: i32| VoxLook { prof: Some(Prof::Farmer), level: 2, salt: id, look, ..VoxLook::default() };
        for l in [0u8, 37, 200, 255] {
            // after a chunk reload (a new entity id) and for a second client (another id again): the same face
            let first = layers_in(&ix, &with(Some(l), 11)).face;
            assert!(first.is_some());
            for id in [12, 5000, -3] {
                assert_eq!(layers_in(&ix, &with(Some(l), id)).face, first, "look {l} id {id}");
            }
        }
        // the looks spread over the pool
        let seen: std::collections::HashSet<_> = (0..=255u8).filter_map(|l| layers_in(&ix, &with(Some(l), 1)).face).collect();
        assert_eq!(seen.len(), 4);
        // a server that sends no look: the entity id picks, as before
        assert_eq!(layers_in(&ix, &with(None, 41)).face, ix.face(41).map(|f| format!("{BIND_PREFIX}{f}")));
    }

    #[test]
    fn an_unreadable_file_falls_back_to_nothing_drawn() {
        let t = tempfile::tempdir().unwrap();
        put(t.path(), "hat_farmer.png", b"not a png");
        put(t.path(), "hat_mason.png", &png(64));
        let ix = Index::scan(&[t.path().to_path_buf()]);
        assert!(image_in(&ix, "hat_farmer.png").is_none());
        assert_eq!(image_in(&ix, "hat_mason.png").map(|i| (i.width, i.height)), Some((64, 64)));
        assert!(image_in(&ix, "hat_cleric.png").is_none());
        // the file went away after the scan
        std::fs::remove_file(t.path().join("hat_mason.png")).unwrap();
        assert!(image_in(&ix, "hat_mason.png").is_none());
    }

    #[test]
    fn the_folders_are_the_builds_and_the_users() {
        let f = folders(Some(Path::new("game/vendor-private/backports")));
        assert_eq!(f, vec![Path::new("game/vendor-private/backports").join(DIR), Path::new("game/vendor-private/textures/Villagers").to_path_buf()]);
        assert!(folders(None).is_empty());
    }
}
