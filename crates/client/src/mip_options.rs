//! The mipmap and anisotropic filtering options of the Vulkan terrain (slice F5; **not vanilla**, an extension): `mipmap_levels` and `anisotropic`.
//!
//! 1.6.4 has no mipmaps (`TextureUtil.upload` sets nearest filtering and one level), so both keys default to off and the picture is the
//! original's. With `mipmap_levels=1..4` the Vulkan renderer gives the blocks atlas a mip chain (made per tile by `atlas.rs`) and filters
//! the terrain linearly between levels (magnification stays nearest: close up it is the same pixel art); `anisotropic=2|4|8|16` adds
//! anisotropic filtering on top, which has nothing to act on without mip levels (so it is ignored while `mipmap_levels=0`).

/// `mipmap_levels`: the most levels (0 = off, vanilla).
pub const MAX_LEVELS: u8 = 4;

/// The accepted anisotropy values (the second key); 0 is `off`.
pub const ANISOTROPY_VALUES: [u8; 5] = [0, 2, 4, 8, 16];

/// The two keys.
#[cfg(test)]
pub const KEYS: [&str; 2] = ["mipmap_levels", "anisotropic"];

/// Whether `key` is one of the mipmap keys (so the options file does not warn about it).
#[cfg(test)]
pub fn is_mip_key(key: &str) -> bool {
    KEYS.contains(&key)
}

/// The parsed options.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct MipOptions {
    /// `mipmap_levels`: 0 (off, vanilla) to [`MAX_LEVELS`] levels below the base.
    pub levels: u8,
    /// `anisotropic`: 0 (off) or 2 / 4 / 8 / 16 samples at most (taken by the terrain shader, inside each sprite).
    pub anisotropic: u8,
}

// (read by the Vulkan backend only)
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
impl MipOptions {
    /// Whether the atlas gets a mip chain.
    pub fn on(self) -> bool {
        self.levels > 0
    }

    /// The anisotropy that is used: the key's value with mip levels, else none (a single level gives anisotropic filtering nothing to read).
    pub fn effective_anisotropy(self) -> u8 {
        if self.on() { self.anisotropic } else { 0 }
    }
}

/// `mipmap_levels` as a number 0 to 4.
pub fn parse_levels(v: &str) -> Option<u8> {
    match v.trim().to_ascii_lowercase().as_str() {
        "off" => Some(0),
        n => n.parse::<u8>().ok().filter(|n| *n <= MAX_LEVELS),
    }
}

/// `anisotropic`: `off` or 2, 4, 8, 16 (a trailing `x` is fine: `16x`).
pub fn parse_anisotropic(v: &str) -> Option<u8> {
    let v = v.trim().to_ascii_lowercase();
    let v = v.trim_end_matches('x');
    if v == "off" {
        return Some(0);
    }
    v.parse::<u8>().ok().filter(|n| *n != 0 && ANISOTROPY_VALUES.contains(n))
}

/// The file's text of a level count: `0` is vanilla.
pub fn levels_text(levels: u8) -> String {
    levels.to_string()
}

/// The file's text of an anisotropy value: `off`, `2`, `4`, `8`, `16`.
pub fn anisotropic_text(a: u8) -> String {
    if a == 0 { "off".to_string() } else { a.to_string() }
}

/// The mip options from the file / environment values: a bad value warns once and keeps the default (off).
pub fn resolve(value: &dyn Fn(&str) -> Option<String>, warnings: &mut Vec<String>) -> MipOptions {
    let mut o = MipOptions::default();
    if let Some(v) = value("mipmap_levels") {
        match parse_levels(&v) {
            Some(n) => o.levels = n,
            None => warnings.push(format!("mipmap_levels '{v}' is not a number from 0 to {MAX_LEVELS}, using 0 (off)")),
        }
    }
    if let Some(v) = value("anisotropic") {
        match parse_anisotropic(&v) {
            Some(n) => o.anisotropic = n,
            None => warnings.push(format!("anisotropic '{v}' is not off, 2, 4, 8 or 16, using off")),
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolved(pairs: &[(&str, &str)]) -> (MipOptions, Vec<String>) {
        let mut w = Vec::new();
        let o = resolve(&|k| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string()), &mut w);
        (o, w)
    }

    #[test]
    fn both_keys_default_to_off() {
        let (o, w) = resolved(&[]);
        assert_eq!(o, MipOptions { levels: 0, anisotropic: 0 });
        assert!(w.is_empty() && !o.on());
    }

    #[test]
    fn the_levels_are_0_to_4_or_off() {
        for (text, want) in [("0", 0), ("1", 1), ("4", 4), (" 3 ", 3), ("off", 0), ("OFF", 0)] {
            assert_eq!(parse_levels(text), Some(want), "{text}");
        }
        for bad in ["5", "-1", "two", "", "1.5", "16"] {
            assert_eq!(parse_levels(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_anisotropy_is_off_or_a_power_of_two_up_to_16() {
        for (text, want) in [("off", 0), ("2", 2), ("4", 4), ("8", 8), ("16", 16), ("16x", 16), ("2X", 2)] {
            assert_eq!(parse_anisotropic(text), Some(want), "{text}");
        }
        for bad in ["0", "1", "3", "32", "x", "", "-2"] {
            assert_eq!(parse_anisotropic(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_bad_value_warns_and_keeps_the_default() {
        let (o, w) = resolved(&[("mipmap_levels", "9"), ("anisotropic", "3")]);
        assert_eq!(o, MipOptions::default());
        assert_eq!(w.len(), 2);
        assert!(w[0].contains("mipmap_levels") && w[1].contains("anisotropic"));
    }

    #[test]
    fn anisotropy_needs_mip_levels() {
        let (o, _) = resolved(&[("anisotropic", "16")]);
        assert_eq!((o.anisotropic, o.effective_anisotropy()), (16, 0), "nothing to filter without levels");
        let (o, _) = resolved(&[("mipmap_levels", "2"), ("anisotropic", "16")]);
        assert_eq!((o.levels, o.effective_anisotropy()), (2, 16));
        assert!(o.on());
    }

    #[test]
    fn the_texts_parse_back() {
        for n in 0..=MAX_LEVELS {
            assert_eq!(parse_levels(&levels_text(n)), Some(n));
        }
        for a in ANISOTROPY_VALUES {
            assert_eq!(parse_anisotropic(&anisotropic_text(a)), Some(a));
        }
    }

    #[test]
    fn the_keys_are_recognised() {
        assert!(is_mip_key("mipmap_levels") && is_mip_key("anisotropic"));
        assert!(!is_mip_key("mipmaps") && !is_mip_key("fog_mode"));
    }
}
