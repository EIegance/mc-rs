//! The local profile's skin and cape, and the texture pack, from the launcher's flags: `--username`, `--skin <png>`,
//! `--cape <png>`, `--resourcepack <zip or folder>`. The skin and cape are read once and kept as resource overrides
//! under the keys below; 1.6.4 has no skin for an offline player other than the one a skin server gives, so only the
//! player with the profile's name (the local body, and other players with that name) wears them.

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
}

impl Setup {
    /// Reads the skin, cape and pack into the resources. Errors name the file; a skin or cape that cannot be read is
    /// an error (the launcher checked it, so this is a broken install), not a silent default.
    pub fn install(&self, res: &mut Resources) -> Result<LocalProfile, String> {
        let mut local = LocalProfile { name: self.name.clone(), skin: false, cape: false };
        if let Some(pack) = &self.pack {
            res.use_pack(pack)?;
        }
        if let Some(path) = &self.skin {
            let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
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
