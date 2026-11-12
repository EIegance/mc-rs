//! The local profile's skin and cape, and the texture pack, from the launcher's flags: `--username`, `--skin <png>`,
//! `--cape <png>`, `--resourcepack <zip or folder>`. The skin and cape are read once and kept as resource overrides
//! under the keys below (the launcher's pack is the extra layer of the resource stack: see `resources`); 1.6.4 has no skin for an offline player other than the one a skin server gives, so only the
//! player with the profile's name (the local body, and other players with that name) wears them.
//!
//! The extension `MCRS|Skin` (`mc_net::skin_channel`) lets the other Rust clients of a server see the profile's skin: the client
//! uploads the 64x32 sheet of its skin (unless `--no-share-skin`) and keeps the sheets it receives in [`RemoteSkins`], by player name,
//! for the session. A vanilla server or client never takes part.

use std::collections::HashMap;
use std::path::PathBuf;

use render_gl::Image;

use crate::resources::Resources;

/// Resource keys of the profile's skin and cape (never a real path in the jar).
pub const SKIN_KEY: &str = "profile/skin.png";
pub const CAPE_KEY: &str = "profile/cape.png";

/// The flags the client was started with.
#[derive(Clone, Debug, Default)]
pub struct Setup {
    pub name: String,
    pub skin: Option<PathBuf>,
    pub cape: Option<PathBuf>,
    pub pack: Option<PathBuf>,
}

/// What the game needs to know about the local profile.
#[derive(Clone, Debug, Default)]
pub struct LocalProfile {
    pub name: String,
    pub skin: bool,
    pub cape: bool,
    /// The 64x32 RGBA sheet of the skin that can be uploaded to the server (`MCRS|Skin`): set when there is a skin and the file decodes.
    /// Whether it is sent is the option "Share My Skin" at the time of the login ([`LocalProfile::upload`]).
    pub shared: Option<Vec<u8>>,
}

impl LocalProfile {
    /// The sheet the login sends: the skin's, when sharing is on (`--no-share-skin` / Options > Extensions > Share My Skin turn it off).
    pub fn upload(&self, share: bool) -> Option<Vec<u8>> {
        if share {
            self.shared.clone()
        } else {
            None
        }
    }
}

impl Setup {
    /// Reads the skin, cape and pack into the resources. Errors name the file; a skin or cape that cannot be read is
    /// an error (the launcher checked it, so this is a broken install), not a silent default.
    pub fn install(&self, res: &mut Resources) -> Result<LocalProfile, String> {
        let mut local = LocalProfile { name: self.name.clone(), skin: false, cape: false, shared: None };
        if let Some(pack) = &self.pack {
            res.use_pack(pack)?;
        }
        if let Some(path) = &self.skin {
            let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            local.shared = shared_sheet(&bytes);
            res.set_override(SKIN_KEY, bytes);
            local.skin = true;
        }
        if let Some(path) = &self.cape {
            let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            res.set_override(CAPE_KEY, bytes);
            local.cape = true;
        }
        Ok(local)
    }
}

/// The skin sheet 1.6.4's player model indexes: 64x32. A modern 64x64 skin (1.8+) keeps the 1.6.4 layout in its top half
/// (head, hat layer, body, right arm, right leg), so that half is used, and its second-layer overlays from the bottom half
/// (jacket, right sleeve, right trouser leg) are alpha-composited onto the matching base parts so they still show. The left
/// limbs mirror the right ones, as in 1.6.4. Non-vanilla convenience: 1.6.4 itself only reads 64x32 skins.
pub fn skin_sheet(img: Image) -> Image {
    if (img.width, img.height) != (64, 64) {
        return img;
    }
    let w = 64usize;
    let mut rgba = img.rgba[..w * 32 * 4].to_vec();
    // (overlay x, overlay y, base x, base y, width, height)
    for (ox, oy, bx, by, ww, hh) in [(16usize, 32usize, 16usize, 16usize, 24usize, 16usize), (40, 32, 40, 16, 16, 16), (0, 32, 0, 16, 16, 16)] {
        for y in 0..hh {
            for x in 0..ww {
                let si = ((oy + y) * w + ox + x) * 4;
                let di = ((by + y) * w + bx + x) * 4;
                let a = img.rgba[si + 3] as u32;
                if a == 0 {
                    continue;
                }
                for c in 0..3 {
                    rgba[di + c] = ((img.rgba[si + c] as u32 * a + rgba[di + c] as u32 * (255 - a)) / 255) as u8;
                }
                rgba[di + 3] = rgba[di + 3].max(img.rgba[si + 3]);
            }
        }
    }
    Image { width: 64, height: 32, rgba }
}

/// The sheet to upload for a skin file: decoded and folded like the local body's ([`skin_sheet`]); None (with a note) when it is
/// not a PNG the client can read or is not 64x32 / 64x64.
pub fn shared_sheet(png: &[u8]) -> Option<Vec<u8>> {
    match Image::decode_png(png) {
        Ok(img) if matches!((img.width, img.height), (64, 32) | (64, 64)) => {
            let sheet = skin_sheet(img);
            (sheet.rgba.len() == mc_net::skin_channel::SHEET_BYTES).then_some(sheet.rgba)
        }
        Ok(img) => {
            eprintln!("[skin] not shared: the skin is {}x{} (64x32 or 64x64 are shared)", img.width, img.height);
            None
        }
        Err(e) => {
            eprintln!("[skin] not shared: {e}");
            None
        }
    }
}

/// The key of a remote player's skin texture.
pub const REMOTE_PREFIX: &str = "remote/skin/";
/// The skins of this many players are kept at most (a server could name many); past that the one used least recently makes room.
pub const MAX_REMOTE_SKINS: usize = 256;

struct SkinEntry {
    key: &'static str,
    image: Image,
    /// The tick of the last use (a store or a lookup for drawing), for the least-recently-used eviction.
    used: std::cell::Cell<u64>,
}

/// The skins other players shared (`MCRS|Skin`), by player name, for the session. Each is a texture under the key
/// `remote/skin/<name>`, a `&'static str` like the other skin keys: a key is made once per name (leaked; a name that comes back after
/// its skin was evicted gets the same key again).
#[derive(Default)]
pub struct RemoteSkins {
    by_name: HashMap<String, SkinEntry>,
    clock: std::cell::Cell<u64>,
    /// The keys of skins dropped to make room: their textures are stale (see [`Self::take_evicted`]).
    evicted: Vec<&'static str>,
    keys: HashMap<String, &'static str>,
}

impl RemoteSkins {
    fn tick(&self) -> u64 {
        let t = self.clock.get() + 1;
        self.clock.set(t);
        t
    }

    /// Keeps `rgba` (the 64x32 sheet) as `name`'s skin; the key whose texture is now stale (None: refused - wrong size or name). With
    /// [`MAX_REMOTE_SKINS`] kept, the least recently used skin is dropped (its key is in [`Self::take_evicted`]).
    pub fn insert(&mut self, name: &str, rgba: Vec<u8>) -> Option<&'static str> {
        if rgba.len() != mc_net::skin_channel::SHEET_BYTES || !mc_net::skin_channel::valid_name(name) {
            return None;
        }
        let image = Image { width: 64, height: 32, rgba };
        let now = self.tick();
        if let Some(entry) = self.by_name.get_mut(name) {
            entry.image = image;
            entry.used.set(now);
            return Some(entry.key);
        }
        if self.by_name.len() >= MAX_REMOTE_SKINS {
            let oldest = self.by_name.iter().min_by_key(|(_, e)| e.used.get()).map(|(n, _)| n.clone());
            if let Some(entry) = oldest.and_then(|n| self.by_name.remove(&n)) {
                self.evicted.push(entry.key);
            }
        }
        let key = match self.keys.get(name) {
            Some(k) => *k,
            None => {
                let k: &'static str = Box::leak(format!("{REMOTE_PREFIX}{name}").into_boxed_str());
                self.keys.insert(name.to_string(), k);
                k
            }
        };
        self.by_name.insert(name.to_string(), SkinEntry { key, image, used: std::cell::Cell::new(now) });
        Some(key)
    }

    /// A new connection (or none): the skins of the old server's players are forgotten (names are not unique across servers, and the cap counts
    /// only the current server's players). Returns the texture keys that were made from them.
    pub fn clear(&mut self) -> Vec<&'static str> {
        self.evicted.clear();
        self.by_name.drain().map(|(_, e)| e.key).collect()
    }

    /// The keys of the skins dropped since the last call: the caller frees their textures.
    pub fn take_evicted(&mut self) -> Vec<&'static str> {
        std::mem::take(&mut self.evicted)
    }

    /// The texture key of `name`'s shared skin (counts as a use).
    pub fn key(&self, name: &str) -> Option<&'static str> {
        let e = self.by_name.get(name)?;
        e.used.set(self.tick());
        Some(e.key)
    }

    /// The sheet behind a key.
    pub fn image(&self, key: &str) -> Option<&Image> {
        let name = key.strip_prefix(REMOTE_PREFIX)?;
        self.by_name.get(name).map(|e| &e.image)
    }
}

/// The cape sheet the model's UVs index: 64x32. A 22x17 cape is the cape box's own UV area (the top-left corner of
/// the sheet), so it is placed there; anything else is cut to the 64x32 corner.
pub fn cape_sheet(img: Image) -> Image {
    if (img.width, img.height) == (64, 32) {
        return img;
    }
    let mut rgba = vec![0u8; 64 * 32 * 4];
    for y in 0..img.height.min(32) {
        for x in 0..img.width.min(64) {
            let si = ((y * img.width + x) * 4) as usize;
            let di = ((y * 64 + x) * 4) as usize;
            rgba[di..di + 4].copy_from_slice(&img.rgba[si..si + 4]);
        }
    }
    Image { width: 64, height: 32, rgba }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(first: u8) -> Vec<u8> {
        let mut s = vec![0u8; mc_net::skin_channel::SHEET_BYTES];
        s[0] = first;
        s
    }

    #[test]
    fn clearing_forgets_every_shared_skin_and_frees_the_cap() {
        let mut r = RemoteSkins::default();
        let a = r.insert("Alex", sheet(1)).unwrap();
        for i in 0..MAX_REMOTE_SKINS - 1 {
            r.insert(&format!("P{i}"), sheet(2)).unwrap();
        }
        // (the cap is reached: the skin used least recently, Alex's, makes room for the new one)
        assert!(r.insert("Late", sheet(3)).is_some());
        assert_eq!(r.take_evicted(), vec![a]);
        let keys = r.clear();
        assert_eq!(keys.len(), MAX_REMOTE_SKINS);
        assert!(!keys.contains(&a));
        assert_eq!((r.key("Alex"), r.image(a).is_none()), (None, true), "another server's Alex has no skin of the old one");
        assert!(r.insert("Late", sheet(3)).is_some(), "a new server's players are accepted again");
        // (the same name gets the same key again: nothing more is leaked)
        assert_eq!(r.insert("Alex", sheet(4)), Some(a));
        assert!(r.clear().len() == 2 && r.clear().is_empty());
    }

    #[test]
    fn a_shared_skin_is_found_by_name_and_replaced_in_place() {
        let mut r = RemoteSkins::default();
        assert_eq!(r.key("Alex"), None);
        let k = r.insert("Alex", sheet(1)).expect("kept");
        assert_eq!(k, "remote/skin/Alex");
        assert_eq!(r.key("Alex"), Some(k));
        assert_eq!(r.image(k).unwrap().rgba[0], 1);
        assert_eq!((r.image(k).unwrap().width, r.image(k).unwrap().height), (64, 32));
        // a new skin keeps the key (the texture under it is stale)
        assert_eq!(r.insert("Alex", sheet(2)), Some(k));
        assert_eq!(r.image(k).unwrap().rgba[0], 2);
        assert_eq!(r.key("alex"), None, "names are exact");
        assert!(r.image("textures/entity/steve.png").is_none());
    }

    #[test]
    fn a_bad_sheet_or_name_is_refused() {
        let mut r = RemoteSkins::default();
        assert_eq!(r.insert("Alex", vec![0; 10]), None);
        assert_eq!(r.insert("", sheet(1)), None);
        assert_eq!(r.insert("a\nb", sheet(1)), None);
    }

    #[test]
    fn past_the_cap_the_least_recently_used_skin_makes_room() {
        let mut r = RemoteSkins::default();
        for i in 0..MAX_REMOTE_SKINS {
            assert!(r.insert(&format!("p{i}"), sheet(1)).is_some());
        }
        assert!(r.take_evicted().is_empty());
        // p0 was drawn lately: p1 is the oldest now
        assert!(r.key("p0").is_some());
        let k = r.insert("newcomer", sheet(1)).expect("a new player is not refused");
        assert_eq!(k, "remote/skin/newcomer");
        assert_eq!(r.take_evicted(), vec!["remote/skin/p1"]);
        assert!(r.key("p1").is_none() && r.key("p0").is_some());
        assert!(r.insert("p3", sheet(9)).is_some(), "a known player may still change its skin");
        assert!(r.take_evicted().is_empty());
        // an evicted name that comes back gets its key again (no second leak) and pushes the oldest one out
        let again = r.insert("p1", sheet(2)).unwrap();
        assert_eq!(again, "remote/skin/p1");
        assert_eq!(r.take_evicted().len(), 1);
        assert_eq!(r.by_name.len(), MAX_REMOTE_SKINS);
    }

    #[test]
    fn the_profiles_skin_is_shared_as_a_64x32_sheet() {
        let mut rgba = vec![0u8; 64 * 64 * 4];
        rgba[(20 * 64 + 20) * 4..(20 * 64 + 20) * 4 + 4].copy_from_slice(&[10, 20, 30, 255]);
        let png = encode_test_png(64, 64, &rgba);
        let sheet = shared_sheet(&png).expect("a 64x64 skin is folded");
        assert_eq!(sheet.len(), mc_net::skin_channel::SHEET_BYTES);
        assert_eq!(&sheet[(20 * 64 + 20) * 4..(20 * 64 + 20) * 4 + 4], &[10, 20, 30, 255]);
        assert!(shared_sheet(&encode_test_png(64, 32, &vec![5; 64 * 32 * 4])).is_some());
        assert!(shared_sheet(&encode_test_png(32, 32, &vec![5; 32 * 32 * 4])).is_none(), "other sizes are not shared");
        // the toggle (the launcher's, the game's Extensions screen): off shares nothing, and it can be switched on after the start
        let png = encode_test_png(64, 32, &vec![5; 64 * 32 * 4]);
        let local = LocalProfile { shared: shared_sheet(&png), ..LocalProfile::default() };
        assert!(local.upload(true).is_some());
        assert!(local.upload(false).is_none());
        assert!(LocalProfile::default().upload(true).is_none(), "no skin, nothing to send");
        assert!(shared_sheet(b"not a png").is_none());
        assert!(shared_sheet(&[]).is_none());
    }

    /// A stored (uncompressed) PNG of `rgba`.
    fn encode_test_png(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
        fn crc(data: &[u8]) -> u32 {
            let mut c = 0xFFFF_FFFFu32;
            for &b in data {
                c ^= b as u32;
                for _ in 0..8 {
                    c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
                }
            }
            !c
        }
        fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]) {
            out.extend_from_slice(&(body.len() as u32).to_be_bytes());
            let mut c = kind.to_vec();
            c.extend_from_slice(body);
            out.extend_from_slice(&c);
            out.extend_from_slice(&crc(&c).to_be_bytes());
        }
        let mut raw = Vec::new();
        for y in 0..h as usize {
            raw.push(0);
            raw.extend_from_slice(&rgba[y * w as usize * 4..(y + 1) * w as usize * 4]);
        }
        // zlib with stored blocks
        let mut z = vec![0x78, 0x01];
        let mut chunks = raw.chunks(65535).peekable();
        while let Some(c) = chunks.next() {
            z.push(u8::from(chunks.peek().is_none()));
            z.extend_from_slice(&(c.len() as u16).to_le_bytes());
            z.extend_from_slice(&(!(c.len() as u16)).to_le_bytes());
            z.extend_from_slice(c);
        }
        let (mut a, mut b) = (1u32, 0u32);
        for &x in &raw {
            a = (a + x as u32) % 65521;
            b = (b + a) % 65521;
        }
        z.extend_from_slice(&((b << 16) | a).to_be_bytes());
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&w.to_be_bytes());
        ihdr.extend_from_slice(&h.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        chunk(&mut out, b"IHDR", &ihdr);
        chunk(&mut out, b"IDAT", &z);
        chunk(&mut out, b"IEND", &[]);
        out
    }

    #[test]
    fn a_small_cape_sits_in_the_top_left_of_the_sheet() {
        let mut rgba = vec![0u8; 22 * 17 * 4];
        rgba[0] = 200; // (0,0) red
        let last = (16 * 22 + 21) * 4; // bottom-right corner of the 22x17 cape
        rgba[last] = 100;
        let sheet = cape_sheet(Image { width: 22, height: 17, rgba });
        assert_eq!((sheet.width, sheet.height), (64, 32));
        assert_eq!(sheet.rgba[0], 200);
        assert_eq!(sheet.rgba[(16 * 64 + 21) * 4], 100);
        assert_eq!(sheet.rgba[(20 * 64 + 40) * 4 + 3], 0, "the rest stays transparent");
    }

    #[test]
    fn a_full_cape_is_kept() {
        let rgba: Vec<u8> = (0..64 * 32 * 4).map(|i| (i % 251) as u8).collect();
        let sheet = cape_sheet(Image { width: 64, height: 32, rgba: rgba.clone() });
        assert_eq!(sheet.rgba, rgba);
    }

    #[test]
    fn a_64x64_skin_becomes_the_1_6_4_sheet_with_its_overlays() {
        let mut rgba = vec![0u8; 64 * 64 * 4];
        let px = |x: usize, y: usize| (y * 64 + x) * 4;
        rgba[px(20, 20)..px(20, 20) + 4].copy_from_slice(&[10, 20, 30, 255]); // body base
        rgba[px(20, 36)..px(20, 36) + 4].copy_from_slice(&[200, 100, 50, 255]); // jacket over it
        rgba[px(1, 1)..px(1, 1) + 4].copy_from_slice(&[7, 7, 7, 255]); // head
        let sheet = skin_sheet(Image { width: 64, height: 64, rgba });
        assert_eq!((sheet.width, sheet.height), (64, 32));
        let at = |x: usize, y: usize| (y * 64 + x) * 4;
        assert_eq!(&sheet.rgba[at(20, 20)..at(20, 20) + 4], &[200, 100, 50, 255]);
        assert_eq!(&sheet.rgba[at(1, 1)..at(1, 1) + 4], &[7, 7, 7, 255]);
    }
}
