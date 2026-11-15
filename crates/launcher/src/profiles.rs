//! Offline profiles (name, skin, cape) and the texture packs kept by the launcher.
//!
//! Everything lives under the launcher's data folder (`run/`): `profiles.json` holds the list, each profile's skin and
//! cape are copies in `profiles/<name>/`, and texture packs are copies in `resourcepacks/`. The user's own files are
//! only ever read. Offline accounts only (CLAUDE.md rule 4): a profile is a name and its own images, nothing is fetched.
//!
//! A profile is a player identity, not a mod selection. Mod sets (planned, item 3) are kept beside it in
//! `modsets.json` and chosen on the Play tab, and a mod's launcher settings come from its `mod.toml`, not from code.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Vanilla's username rules as the launcher applies them: 3 to 16 letters, digits or underscores.
pub fn validate_name(name: &str) -> Result<(), String> {
    let n = name.chars().count();
    if !(3..=16).contains(&n) {
        return Err("A profile name is 3 to 16 characters long.".into());
    }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err("A profile name uses only letters, digits and underscores (A-Z, a-z, 0-9, _).".into());
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Asset {
    Skin,
    Cape,
}

impl Asset {
    fn file(self) -> &'static str {
        match self {
            Asset::Skin => "skin.png",
            Asset::Cape => "cape.png",
        }
    }

    /// The sizes accepted: a skin is 64x32, or the modern 64x64 (the Rust client folds it into 64x32); a cape is 64x32 or the old 22x17 layout (the cape box's own UV area).
    pub fn accepts(self, width: u32, height: u32) -> bool {
        match self {
            Asset::Skin => matches!((width, height), (64, 32) | (64, 64)),
            Asset::Cape => matches!((width, height), (64, 32) | (22, 17)),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Asset::Skin => "skin",
            Asset::Cape => "cape",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    pub skin: bool,
    pub cape: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileStore {
    pub profiles: Vec<Profile>,
}

pub fn store_file(run: &Path) -> PathBuf {
    run.join("profiles.json")
}

pub fn profile_dir(run: &Path, name: &str) -> PathBuf {
    run.join("profiles").join(name)
}

/// The file of a profile's skin or cape, when it has one.
pub fn asset_path(run: &Path, name: &str, asset: Asset) -> Option<PathBuf> {
    let p = profile_dir(run, name).join(asset.file());
    p.is_file().then_some(p)
}

impl ProfileStore {
    pub fn load(run: &Path) -> Self {
        let path = store_file(run);
        let Ok(text) = std::fs::read_to_string(&path) else { return Self::default() };
        match serde_json::from_str(&text) {
            Ok(store) => store,
            Err(_) => {
                // a damaged file (a crash while it was written): keep it as `profiles.json.bad` instead of letting the next save erase every profile
                let mut bad = path.clone().into_os_string();
                bad.push(".bad");
                let _ = std::fs::copy(&path, bad);
                Self::default()
            }
        }
    }

    pub fn save(&self, run: &Path) -> Result<(), String> {
        std::fs::create_dir_all(run).map_err(|e| e.to_string())?;
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        mc_settings::file::write_atomic_bytes(&store_file(run), json.as_bytes()).map_err(|e| e.to_string())
    }

    pub fn find(&self, name: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.name == name)
    }

    /// Names are unique ignoring case: two profiles named "Steve" and "steve" would be the same player to 1.6.4.
    fn taken(&self, name: &str, except: Option<&str>) -> bool {
        self.profiles.iter().any(|p| p.name.eq_ignore_ascii_case(name) && Some(p.name.as_str()) != except)
    }

    pub fn create(&mut self, run: &Path, name: &str) -> Result<(), String> {
        validate_name(name)?;
        if self.taken(name, None) {
            return Err(format!("A profile called {name} already exists."));
        }
        std::fs::create_dir_all(profile_dir(run, name)).map_err(|e| e.to_string())?;
        self.profiles.push(Profile { name: name.into(), ..Profile::default() });
        self.save(run)
    }

    pub fn rename(&mut self, run: &Path, old: &str, new: &str) -> Result<(), String> {
        validate_name(new)?;
        if self.taken(new, Some(old)) {
            return Err(format!("A profile called {new} already exists."));
        }
        let idx = self.profiles.iter().position(|p| p.name == old).ok_or("No such profile.")?;
        let (from, to) = (profile_dir(run, old), profile_dir(run, new));
        if from.exists() && from != to {
            if to.exists() {
                // Only a case change of the same folder can reach here (Windows folders ignore case).
                if !old.eq_ignore_ascii_case(new) {
                    return Err(format!("The folder for {new} already exists."));
                }
            }
            std::fs::rename(&from, &to).map_err(|e| format!("{}: {e}", from.display()))?;
        }
        self.profiles[idx].name = new.into();
        self.save(run)
    }

    /// Removes the profile and its copied images (the launcher's own copies, never the user's files).
    pub fn delete(&mut self, run: &Path, name: &str) -> Result<(), String> {
        self.profiles.retain(|p| p.name != name);
        let dir = profile_dir(run, name);
        if dir.is_dir() {
            std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        self.save(run)
    }

    /// Validates the PNG bytes against the asset's size rules and copies them into the profile folder. The bytes
    /// written are the bytes validated (the source is read once).
    pub fn set_asset(&mut self, run: &Path, name: &str, asset: Asset, bytes: &[u8]) -> Result<(), String> {
        let (w, h) = png_size(bytes)?;
        if !asset.accepts(w, h) {
            let want = match asset {
                Asset::Skin => "64x32 or 64x64".to_string(),
                Asset::Cape => "64x32 or 22x17".to_string(),
            };
            return Err(format!("A {} must be {want} pixels; this PNG is {w}x{h}.", asset.label()));
        }
        let idx = self.profiles.iter().position(|p| p.name == name).ok_or("No such profile.")?;
        let dir = profile_dir(run, name);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(asset.file()), bytes).map_err(|e| e.to_string())?;
        match asset {
            Asset::Skin => self.profiles[idx].skin = true,
            Asset::Cape => self.profiles[idx].cape = true,
        }
        self.save(run)
    }

    pub fn clear_asset(&mut self, run: &Path, name: &str, asset: Asset) -> Result<(), String> {
        let idx = self.profiles.iter().position(|p| p.name == name).ok_or("No such profile.")?;
        let path = profile_dir(run, name).join(asset.file());
        if path.is_file() {
            std::fs::remove_file(&path).map_err(|e| e.to_string())?;
        }
        match asset {
            Asset::Skin => self.profiles[idx].skin = false,
            Asset::Cape => self.profiles[idx].cape = false,
        }
        self.save(run)
    }
}

/// The PNG's width and height from its header. Anything that is not a PNG is refused.
pub fn png_size(bytes: &[u8]) -> Result<(u32, u32), String> {
    const LIMIT: usize = 1 << 20;
    if bytes.len() > LIMIT {
        return Err("The image is larger than 1 MB; a skin or cape PNG is a few kilobytes.".into());
    }
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("The file is not a PNG image.".into());
    }
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let reader = decoder.read_info().map_err(|e| format!("Not a readable PNG: {e}"))?;
    let info = reader.info();
    Ok((info.width, info.height))
}

/// Decodes a PNG to 8-bit RGBA (for the previews).
pub fn png_rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16 | png::Transformations::ALPHA);
    let mut reader = dec.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0; reader.output_buffer_size().ok_or("image too large")?];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let (w, h) = (info.width, info.height);
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf[..(w * h * 4) as usize].to_vec(),
        png::ColorType::GrayscaleAlpha => buf[..(w * h * 2) as usize].chunks(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Rgb => buf[..(w * h * 3) as usize].chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::Grayscale => buf[..(w * h) as usize].iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return Err("indexed PNG was not expanded".into()),
    };
    Ok((w, h, rgba))
}

/// The front of a 1.6.4 skin laid out as the figure stands: head, body, arms and legs (the left arm and leg use the
/// right ones' UV in the 64x32 layout, mirrored). Returns a 16x32 RGBA picture, one texel per pixel.
pub fn skin_front(w: u32, rgba: &[u8]) -> Vec<u8> {
    // (source x, source y, width, height, destination x, destination y, mirrored)
    const PARTS: [(u32, u32, u32, u32, u32, u32, bool); 6] = [
        (8, 8, 8, 8, 4, 0, false),    // head front
        (20, 20, 8, 12, 4, 8, false), // body front
        (44, 20, 4, 12, 0, 8, false), // right arm front
        (44, 20, 4, 12, 12, 8, true), // left arm front (mirrored)
        (4, 20, 4, 12, 4, 20, false), // right leg front
        (4, 20, 4, 12, 8, 20, true),  // left leg front (mirrored)
    ];
    let mut out = vec![0u8; 16 * 32 * 4];
    for (sx, sy, sw, sh, dx, dy, mirror) in PARTS {
        for y in 0..sh {
            for x in 0..sw {
                let src_x = if mirror { sx + sw - 1 - x } else { sx + x };
                let si = (((sy + y) * w + src_x) * 4) as usize;
                let di = (((dy + y) * 16 + dx + x) * 4) as usize;
                if si + 4 <= rgba.len() {
                    out[di..di + 4].copy_from_slice(&rgba[si..si + 4]);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_bytes(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            writer.write_image_data(rgba).unwrap();
        }
        out
    }

    #[test]
    fn names_follow_vanilla_rules() {
        assert!(validate_name("Steve_01").is_ok());
        assert!(validate_name("ab").is_err());
        assert!(validate_name("abcdefghijklmnopq").is_err());
        assert!(validate_name("has space").is_err());
        assert!(validate_name("dash-name").is_err());
        assert!(validate_name("ünïcode").is_err());
        assert!(validate_name("abcdefghijklmnop").is_ok());
    }

    #[test]
    fn png_sizes_and_sheet_rules() {
        let skin = png_bytes(64, 32, &vec![0; 64 * 32 * 4]);
        assert_eq!(png_size(&skin).unwrap(), (64, 32));
        assert!(png_size(b"GIF89a....").is_err());
        assert!(Asset::Skin.accepts(64, 32));
        assert!(Asset::Skin.accepts(64, 64));
        assert!(!Asset::Skin.accepts(32, 32));
        assert!(Asset::Cape.accepts(22, 17));
        assert!(!Asset::Cape.accepts(10, 10));
    }

    #[test]
    fn a_damaged_store_is_kept_as_bad_and_saves_are_atomic() {
        let dir = tempfile::tempdir().unwrap();
        let run = dir.path();
        let mut store = ProfileStore::default();
        store.create(run, "Alex").unwrap();
        store.save(run).unwrap();
        assert!(!run.join("profiles.json.tmp").exists());
        assert_eq!(ProfileStore::load(run).profiles.len(), 1);
        std::fs::write(store_file(run), "{\"profiles\": [{\"na").unwrap();
        assert!(ProfileStore::load(run).profiles.is_empty());
        assert_eq!(std::fs::read_to_string(run.join("profiles.json.bad")).unwrap(), "{\"profiles\": [{\"na", "the damaged file is kept");
    }

    #[test]
    fn profiles_create_rename_assets_delete() {
        let dir = tempfile::tempdir().unwrap();
        let run = dir.path();
        let mut store = ProfileStore::default();
        store.create(run, "Alex").unwrap();
        assert!(store.create(run, "alex").is_err(), "names are unique ignoring case");
        assert!(store.create(run, "x").is_err());
        let skin = png_bytes(64, 32, &vec![9; 64 * 32 * 4]);
        assert!(store.set_asset(run, "Alex", Asset::Cape, &png_bytes(10, 10, &[0; 400])).is_err());
        store.set_asset(run, "Alex", Asset::Skin, &skin).unwrap();
        assert!(asset_path(run, "Alex", Asset::Skin).is_some());
        assert_eq!(std::fs::read(asset_path(run, "Alex", Asset::Skin).unwrap()).unwrap(), skin);
        store.rename(run, "Alex", "Bobby").unwrap();
        assert!(profile_dir(run, "Bobby").join("skin.png").is_file());
        // The store survives a reload.
        let reloaded = ProfileStore::load(run);
        assert_eq!(reloaded.profiles, vec![Profile { name: "Bobby".into(), skin: true, cape: false }]);
        store.delete(run, "Bobby").unwrap();
        assert!(!profile_dir(run, "Bobby").exists());
        assert!(store.profiles.is_empty());
    }

    #[test]
    fn skin_front_places_the_limbs() {
        let mut rgba = vec![0u8; 64 * 32 * 4];
        // A red pixel on the head front (8,8) and a blue one on the right arm front (44,20).
        rgba[((8 * 64 + 8) * 4) as usize] = 255;
        rgba[((20 * 64 + 44) * 4 + 2) as usize] = 255;
        let front = skin_front(64, &rgba);
        assert_eq!(front[4 * 4], 255); // head at (4,0): red
        assert_eq!(front[(8 * 16) * 4 + 2], 255); // right arm at (0,8): blue
        // The left arm mirrors the right: the pixel of the first column lands in the last column.
        assert_eq!(front[((8 * 16 + 15) * 4 + 2) as usize], 255);
    }
}
