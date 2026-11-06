//! SHINE (not vanilla; `docs/extensions/shine/PLAN.md`): emissive glow, coloured block light and masked bloom, all off by default.
//!
//! Keys (Graphics > Shine; off by default, then every light value, every shader and every draw is the vanilla one):
//! - `shine_emissive=on|off` (default off): things that should shine in the dark stay bright whatever the light level is. Terrain (redstone dust, torch
//!   flames, lava, glowstone, lit furnaces, powered repeaters ...) by a per-texel mask of the blocks atlas that the Vulkan terrain shader reads; XP orbs
//!   and redstone dust particles by their light level (both renderers).
//! - `shine_glow=0..100` (per cent, default 100): how far a glowing texel leaves the lightmap (100 = fully bright, 0 = the lightmap alone).
//! - `shine_tint=on|off` (default off; not built yet, read and written but nothing draws it): the coloured block light.
//! - `shine_bloom=on|off` (default off; not built yet): the bloom of the glowing texels only.
//!
//! The mask: a sprite of the blocks atlas that glows is named in [`rule_of`] with a rule that says which of its texels glow (all of them, the bright
//! red ones ...) and how strongly; [`emissive_mask`] makes the atlas-sized R8 mask from the sprites and its mip chain (the shader reads the level
//! the colour is read at, so a speck of glow does not flicker at a distance).

use crate::atlas::Atlas;
use crate::gfx_options::{parse_bool, parse_percent};
use std::sync::atomic::{AtomicU8, Ordering};

/// The keys in the order of the file (the tests pin the file order with it).
#[cfg_attr(not(test), allow(dead_code))]
pub const KEYS: [&str; 4] = ["shine_emissive", "shine_glow", "shine_tint", "shine_bloom"];

/// `shine_glow` in per cent: the default.
pub const DEFAULT_GLOW: u8 = 100;

/// The options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShineOptions {
    pub emissive: bool,
    pub glow: u8,
    pub tint: bool,
    pub bloom: bool,
}

impl Default for ShineOptions {
    fn default() -> Self {
        Self { emissive: false, glow: DEFAULT_GLOW, tint: false, bloom: false }
    }
}

impl ShineOptions {
    /// The glow in per cent as the renderers use it: 0 while the option is off (their "no glow", every output then as it was without Shine).
    pub fn strength(self) -> u8 {
        if self.emissive { self.glow.min(100) } else { 0 }
    }
}

/// The options from the file / environment values: a bad value warns once and keeps the default.
pub fn resolve(value: &dyn Fn(&str) -> Option<String>, warnings: &mut Vec<String>) -> ShineOptions {
    let mut o = ShineOptions::default();
    for (key, slot) in [("shine_emissive", &mut o.emissive), ("shine_tint", &mut o.tint), ("shine_bloom", &mut o.bloom)] {
        if let Some(v) = value(key) {
            match parse_bool(&v) {
                Some(b) => *slot = b,
                None => warnings.push(format!("{key} '{v}' is not on or off, using off")),
            }
        }
    }
    if let Some(v) = value("shine_glow") {
        match parse_percent(&v) {
            Some(n) => o.glow = n,
            None => warnings.push(format!("shine_glow '{v}' is not 0 to 100, using {DEFAULT_GLOW}")),
        }
    }
    o
}

/// The file's text of every key, in the order of [`KEYS`].
pub fn entries(o: &ShineOptions) -> Vec<(String, String)> {
    let onoff = |b: bool| if b { "on" } else { "off" }.to_string();
    vec![
        ("shine_emissive".into(), onoff(o.emissive)),
        ("shine_glow".into(), o.glow.to_string()),
        ("shine_tint".into(), onoff(o.tint)),
        ("shine_bloom".into(), onoff(o.bloom)),
    ]
}

// ---- the live value (read by the entity and particle light levels, which have no options at hand)

static GLOW: AtomicU8 = AtomicU8::new(0);

/// Sets the live glow (`ShineOptions::strength`: 0 = off).
pub fn set_live(o: &ShineOptions) {
    GLOW.store(o.strength(), Ordering::Relaxed);
}

/// The live glow in per cent; 0 when `shine_emissive` is off.
pub fn glow() -> u8 {
    GLOW.load(Ordering::Relaxed)
}

/// The block light (0..=240, the lightmap's `x`) of a thing that glows: the vanilla one raised towards the full 240 by the glow (`glow` per cent). 0 per
/// cent returns `block` untouched.
pub fn glow_block_light(block: i32, glow: u8) -> i32 {
    if glow == 0 {
        return block;
    }
    let (b, g) = (block.clamp(0, 240), i32::from(glow.min(100)));
    b + ((240 - b) * g + 50) / 100
}

// ---- the emissive mask

/// Which texels of a sprite glow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// Every texel (lava, glowstone, fire, the portal, a lit lamp, redstone dust: its vertex colour carries the power).
    Whole,
    /// A torch's flame: red channel 170 and up (the stick is brown below that).
    Flame,
    /// Saturated red (a powered repeater's torch, a comparator's, a powered rail's studs, the ore's specks).
    Red,
    /// A furnace's fire: red 190 and up with no blue.
    Fire,
    /// A lit jack o'lantern's face: yellow, green of the red or above.
    LitFace,
    /// The eye in an end portal frame.
    Green,
}

impl Rule {
    /// Whether the texel (non-transparent) glows.
    pub fn lit(self, r: u8, g: u8, b: u8) -> bool {
        let (r, g, b) = (i32::from(r), i32::from(g), i32::from(b));
        match self {
            Rule::Whole => true,
            Rule::Flame => r >= 170,
            Rule::Red => r >= 160 && g <= 40 && b <= 40,
            Rule::Fire => r >= 190 && b <= 60,
            Rule::LitFace => r - g <= 20 && g >= 0x90 && b <= 0x70,
            Rule::Green => g >= 0x80 && g >= r + 16 && g >= b + 16,
        }
    }
}

/// The rule and the strength (0..=255 of the mask; the shader scales it by `shine_glow`) of the blocks atlas' sprite called `name`, `None` for a sprite
/// that does not glow. Only the lit variants are named: a repeater off, a furnace off and a redstone torch off do not glow.
pub fn rule_of(name: &str) -> Option<(Rule, u8)> {
    Some(match name {
        "lava_still" | "lava_flow" | "glowstone" | "fire_layer_0" | "fire_layer_1" | "redstone_lamp_on" | "portal" | "redstone_dust_cross" | "redstone_dust_line"
        | "redstone_dust_cross_overlay" | "redstone_dust_line_overlay" => (Rule::Whole, 255),
        "torch_on" | "redstone_torch_on" => (Rule::Flame, 255),
        "repeater_on" | "comparator_on" | "rail_golden_powered" | "rail_detector_powered" | "rail_activator_powered" => (Rule::Red, 255),
        // (lit and unlit redstone ore share one sprite in 1.6.4: a gentler glow, so an unlit ore is not a lamp)
        "redstone_ore" => (Rule::Red, 140),
        "furnace_front_on" => (Rule::Fire, 255),
        "pumpkin_face_on" => (Rule::LitFace, 255),
        "endframe_eye" => (Rule::Green, 255),
        _ => return None,
    })
}

/// The levels of the mask below the base: enough for the sprites' own size (a tile is 16 texels: past level 4 one texel would mix neighbouring sprites).
pub const MASK_MIPS: u32 = 4;

/// The emissive mask of an atlas: the base level and its box-filtered chain, one byte per texel (`levels[k]` is `(width >> k) x (height >> k)`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmissiveMask {
    pub width: u32,
    pub height: u32,
    pub levels: Vec<Vec<u8>>,
}

#[cfg(test)]
impl EmissiveMask {
    /// Whether any texel glows.
    pub fn any(&self) -> bool {
        self.levels[0].iter().any(|&v| v != 0)
    }
}

/// The mask of the atlas' sprites (the first frame of each; the rules name stills and whole-sprite animations only). All zero when no sprite glows.
pub fn emissive_mask(atlas: &Atlas) -> EmissiveMask {
    let (w, h) = (atlas.width.max(1) as u32, atlas.height.max(1) as u32);
    let mut base = vec![0u8; (w * h) as usize];
    for s in &atlas.sprites {
        let Some((rule, weight)) = rule_of(&s.name) else { continue };
        let Some(frame) = s.frames.first() else { continue };
        for ty in 0..s.height.max(0) {
            for tx in 0..s.width.max(0) {
                let (x, y) = (s.x + tx, s.y + ty);
                if x < 0 || y < 0 || x as u32 >= w || y as u32 >= h {
                    continue;
                }
                let Some(&px) = frame.get((ty * s.width + tx) as usize) else { continue };
                let (a, r, g, b) = ((px >> 24) as u8, (px >> 16) as u8, (px >> 8) as u8, px as u8);
                if a != 0 && rule.lit(r, g, b) {
                    base[(y as u32 * w + x as u32) as usize] = weight;
                }
            }
        }
    }
    chain(w, h, base)
}

/// The mip chain of a base level (a 2 x 2 box average per step; an odd edge takes its last row / column as it is).
fn chain(w: u32, h: u32, base: Vec<u8>) -> EmissiveMask {
    let mut levels = vec![base];
    let mut dims = (w, h);
    for _ in 0..MASK_MIPS {
        if dims.0 < 2 || dims.1 < 2 {
            break;
        }
        let (nw, nh) = (dims.0 / 2, dims.1 / 2);
        let prev = levels.last().expect("a base level");
        let mut next = vec![0u8; (nw * nh) as usize];
        for y in 0..nh {
            for x in 0..nw {
                let at = |dx: u32, dy: u32| u32::from(prev[((y * 2 + dy) * dims.0 + x * 2 + dx) as usize]);
                next[(y * nw + x) as usize] = ((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8;
            }
        }
        levels.push(next);
        dims = (nw, nh);
    }
    EmissiveMask { width: w, height: h, levels }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(text: &str) -> (ShineOptions, Vec<String>) {
        let map: std::collections::HashMap<String, String> =
            text.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).collect();
        let mut w = Vec::new();
        let o = resolve(&|k| map.get(k).cloned(), &mut w);
        (o, w)
    }

    #[test]
    fn the_defaults_are_off_and_the_strength_is_zero_while_off() {
        let (o, w) = opts("");
        assert!(w.is_empty());
        assert_eq!(o, ShineOptions { emissive: false, glow: 100, tint: false, bloom: false });
        assert_eq!(o.strength(), 0);
        let (o, _) = opts("shine_glow=40");
        assert_eq!(o.strength(), 0, "the glow alone does nothing");
        let (o, _) = opts("shine_emissive=on\nshine_glow=40");
        assert_eq!(o.strength(), 40);
    }

    #[test]
    fn a_bad_value_warns_and_keeps_the_default() {
        let (o, w) = opts("shine_emissive=maybe\nshine_glow=101\nshine_bloom=2");
        assert_eq!(o, ShineOptions::default());
        assert_eq!(w.len(), 3, "{w:?}");
    }

    #[test]
    fn the_entries_follow_the_key_order() {
        let keys: Vec<String> = entries(&ShineOptions::default()).into_iter().map(|(k, _)| k).collect();
        assert_eq!(keys, KEYS);
    }

    #[test]
    fn the_glow_raises_the_block_light_towards_the_full_240() {
        assert_eq!(glow_block_light(37, 0), 37, "off is untouched");
        assert_eq!(glow_block_light(0, 100), 240);
        assert_eq!(glow_block_light(240, 100), 240);
        assert_eq!(glow_block_light(120, 50), 180);
        assert!((0..=240).all(|b| (0..=100).all(|g| (b..=240).contains(&glow_block_light(b, g as u8)))));
    }

    #[test]
    fn the_rules_name_the_lit_variants_only() {
        for lit in ["torch_on", "redstone_torch_on", "repeater_on", "comparator_on", "furnace_front_on", "pumpkin_face_on", "lava_still", "glowstone", "redstone_dust_cross", "endframe_eye", "rail_golden_powered"] {
            assert!(rule_of(lit).is_some(), "{lit}");
        }
        for dark in ["torch_off", "redstone_torch_off", "repeater_off", "comparator_off", "furnace_front_off", "pumpkin_face_off", "stone", "redstone_lamp_off", "rail_golden", "water_still"] {
            assert!(rule_of(dark).is_none(), "{dark}");
        }
    }

    #[test]
    fn the_texel_rules_pick_the_flame_and_not_the_stick() {
        // torch_on of the 1.6.4 jar: the flame ffd800 ff8f00 ffff97 ffffff, the stick 7c623e .. 9f7f50
        for (r, g, b) in [(0xff, 0xd8, 0x00), (0xff, 0x8f, 0x00), (0xff, 0xff, 0x97), (0xff, 0xff, 0xff)] {
            assert!(Rule::Flame.lit(r, g, b), "{r:x} {g:x} {b:x}");
        }
        for (r, g, b) in [(0x7c, 0x62, 0x3e), (0x93, 0x73, 0x44), (0x9f, 0x7f, 0x50), (0x4c, 0x3d, 0x26)] {
            assert!(!Rule::Flame.lit(r, g, b));
        }
        // a powered repeater's red torch against its grey stone
        assert!(Rule::Red.lit(0xff, 0x00, 0x03) && Rule::Red.lit(0xab, 0x03, 0x01) && !Rule::Red.lit(0xb0, 0xb0, 0xb0) && !Rule::Red.lit(0x8f, 0x03, 0x03));
        // the furnace's fire and not its stone, the pumpkin's glow and not its rind
        assert!(Rule::Fire.lit(0xfc, 0xa1, 0x00) && Rule::Fire.lit(0xcd, 0x00, 0x00) && !Rule::Fire.lit(0xf3, 0xf3, 0xf3));
        assert!(Rule::LitFace.lit(0xb0, 0xa3, 0x31) && Rule::LitFace.lit(0xf9, 0xff, 0x3a) && !Rule::LitFace.lit(0xe9, 0xb4, 0x16) && !Rule::LitFace.lit(0xa0, 0x5a, 0x0b));
        assert!(Rule::Green.lit(0x82, 0xba, 0x74) && !Rule::Green.lit(0x18, 0x35, 0x3e));
    }

    /// An atlas of `w` x `h` of 16 x 16 sprites (name, x, y, texels) and a transparent `missingno` at the end.
    fn atlas_of(w: i32, h: i32, list: Vec<(&str, i32, i32, Vec<u32>)>) -> Atlas {
        use crate::atlas::Sprite;
        let mut sprites: Vec<Sprite> = list
            .into_iter()
            .map(|(n, x, y, texels)| {
                let mut s = Sprite::test_sprite(n, x, y, 16);
                s.frames = vec![texels];
                s
            })
            .collect();
        sprites.push(Sprite::test_sprite("missingno", 0, 0, 16));
        Atlas::test_atlas(w, h, sprites)
    }

    /// An atlas of 32 x 16 with a torch sprite (flame texel at 7,6) at 0,0 and a stone-like sprite at 16,0.
    fn small_atlas() -> Atlas {
        let mut torch = vec![0u32; 256];
        torch[6 * 16 + 7] = 0xFFFF_D800;
        torch[9 * 16 + 7] = 0xFF93_7344;
        let stone = vec![0xFF7F_7F7Fu32; 256];
        atlas_of(32, 16, vec![("torch_on", 0, 0, torch), ("stone", 16, 0, stone)])
    }

    #[test]
    fn the_mask_marks_the_flame_texel_of_the_sprite_and_nothing_else() {
        let m = emissive_mask(&small_atlas());
        assert_eq!((m.width, m.height), (32, 16));
        let lit: Vec<usize> = m.levels[0].iter().enumerate().filter(|(_, v)| **v != 0).map(|(i, _)| i).collect();
        assert_eq!(lit, vec![6 * 32 + 7], "the flame texel only: not the stick, not the stone");
        assert_eq!(m.levels[0][6 * 32 + 7], 255);
        assert!(m.any());
        // the chain: 16 x 8, 8 x 4, 4 x 2, 2 x 1; the flame spreads over a quarter of its 2 x 2
        assert_eq!(m.levels.len(), 5);
        assert_eq!(m.levels[1].len(), 16 * 8);
        assert_eq!(m.levels[2].len(), 8 * 4);
        assert_eq!(m.levels[4].len(), 2);
        assert_eq!(m.levels[1][3 * 16 + 3], 64);
    }

    #[test]
    fn a_whole_sprite_glows_everywhere_it_is_drawn_and_an_empty_atlas_has_no_mask() {
        let lava = vec![0xFFCF_5A0Fu32; 256];
        let a = atlas_of(16, 16, vec![("lava_still", 0, 0, lava)]);
        let m = emissive_mask(&a);
        assert!(m.levels[0].iter().all(|&v| v == 255));
        assert!(m.levels[4].iter().all(|&v| v == 255), "a whole sprite stays whole in every level");
        let a = atlas_of(16, 16, vec![("stone", 0, 0, vec![0xFF7F_7F7Fu32; 256])]);
        let m = emissive_mask(&a);
        assert!(!m.any());
    }

    #[test]
    fn the_real_sprites_of_the_jar_glow_where_the_rules_say() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let jar = root.join("vendor-private/1.6.4/client.jar");
        if !jar.exists() {
            eprintln!("no client jar: skipped");
            return;
        }
        let mut res = crate::resources::Resources::open(&jar).expect("resources");
        let atlas = Atlas::stitch(&mut res, 16384);
        let count = |name: &str| {
            let s = atlas.sprites.iter().find(|s| s.name == name).unwrap_or_else(|| panic!("{name} is not stitched"));
            let (rule, _) = rule_of(name).unwrap();
            s.frames[0].iter().filter(|&&p| p >> 24 != 0 && rule.lit((p >> 16) as u8, (p >> 8) as u8, p as u8)).count()
        };
        // (counted from the PNGs of the 1.6.4 jar)
        assert_eq!(count("torch_on"), 4);
        assert_eq!(count("redstone_torch_on"), 12);
        assert_eq!(count("repeater_on"), 16);
        assert_eq!(count("comparator_on"), 16);
        assert_eq!(count("furnace_front_on"), 42);
        assert_eq!(count("pumpkin_face_on"), 57);
        assert_eq!(count("endframe_eye"), 12);
        assert_eq!(count("rail_golden_powered"), 26);
        assert_eq!(count("lava_still"), 256);
        let m = emissive_mask(&atlas);
        assert!(m.any());
        // the dark twins do not glow: nothing of them is in the mask
        for dark in ["torch_off", "redstone_torch_off", "repeater_off", "furnace_front_off", "pumpkin_face_off"] {
            if let Some(s) = atlas.sprites.iter().find(|s| s.name == dark) {
                for ty in 0..s.height {
                    for tx in 0..s.width {
                        assert_eq!(m.levels[0][((s.y + ty) * m.width as i32 + s.x + tx) as usize], 0, "{dark}");
                    }
                }
            }
        }
    }
}
