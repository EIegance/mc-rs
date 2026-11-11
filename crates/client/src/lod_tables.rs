//! LOD slice L3 (`docs/extensions/lod/PLAN.md` section 5, "Look"; **not vanilla**, an extension): what the distant-terrain shader needs to know about
//! blocks. For every (block state, face) the tile of the game's atlas that block shows on that face (`getSprite(face, metadata)`, the block render table),
//! for every tile where it lies in the atlas and its average colour, for every (biome, kind) the tint colour. Plain data (no Vulkan): the Vulkan glue
//! (`lod_vk`) hands it to the renderer. Rebuilt when the atlas changes (a resource reload).

use std::collections::HashMap;

use crate::atlas::Atlas;
use crate::render_world::Colormaps;

/// Tint kinds in a face-table entry (bits 16..19).
pub const TINT_NONE: u32 = 0;
pub const TINT_GRASS: u32 = 1;
pub const TINT_FOLIAGE: u32 = 2;
pub const TINT_WATER: u32 = 3;
/// Spruce leaves (fixed colour 0x619961).
pub const TINT_SPRUCE: u32 = 4;
/// Birch leaves (fixed colour 0x80A755).
pub const TINT_BIRCH: u32 = 5;

/// The shader's tables (`render_vk::lod::Tables` has the same fields).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LodTables {
    pub faces: Vec<u32>,
    pub tiles: Vec<[u32; 4]>,
    pub tints: Vec<u32>,
}

/// The tint kind of a block face (0: none). Faces: 0 bottom, 1 top, 2..5 sides.
pub fn tint_kind(id: u16, meta: u8, face: u8) -> u32 {
    match id {
        // grass: only the top takes the biome colour (the side's overlay is not drawn from far away)
        2 if face == 1 => TINT_GRASS,
        // leaves
        18 => match meta & 3 {
            1 => TINT_SPRUCE,
            2 => TINT_BIRCH,
            _ => TINT_FOLIAGE,
        },
        // water, still and flowing
        8 | 9 => TINT_WATER,
        _ => TINT_NONE,
    }
}

/// Whether the mesher must keep the biome of this face (the tint depends on it).
pub fn tinted(state: u16, face: u8) -> bool {
    matches!(tint_kind(state >> 4, (state & 15) as u8, face), TINT_GRASS | TINT_FOLIAGE | TINT_WATER)
}

/// The tint colour of a kind in a biome (`0x00RRGGBB`).
fn tint_color(colors: &Colormaps, biome: i32, kind: u32) -> u32 {
    let b = mc_core::biome::Biome::by_id(biome).or_else(|| mc_core::biome::Biome::by_id(1));
    match (kind, b) {
        (TINT_GRASS, Some(b)) => colors.grass_color(b) as u32 & 0xFF_FFFF,
        (TINT_FOLIAGE, Some(b)) => colors.foliage_color(b) as u32 & 0xFF_FFFF,
        // (1.6.4's water texture is already blue: the multiplier is white except in the swamp)
        (TINT_WATER, _) if biome == 6 => 0xE0FFAE,
        (TINT_SPRUCE, _) => 0x619961,
        (TINT_BIRCH, _) => 0x80A755,
        _ => 0xFF_FFFF,
    }
}

/// The average colour of a sprite's first frame over its pixels that are at least half opaque, `r | g << 8 | b << 16 | alpha << 24`, and whether it has
/// holes. The alpha is the sprite's mean alpha over **all** its pixels (LK-1: water's is 0.70 and stays 0.70 when the shader goes from the texel to the
/// average; it used to be 255 for every tile, which made far water more opaque and darker than the near one). A tile of opaque pixels is 255.
fn average(argb: &[u32]) -> (u32, bool) {
    let (mut r, mut g, mut b, mut n, mut holes, mut alpha) = (0u64, 0u64, 0u64, 0u64, false, 0u64);
    for &p in argb {
        let a = p >> 24;
        alpha += a as u64;
        if a < 128 {
            holes = true;
            continue;
        }
        r += ((p >> 16) & 255) as u64;
        g += ((p >> 8) & 255) as u64;
        b += (p & 255) as u64;
        n += 1;
    }
    if n == 0 {
        return (0, true);
    }
    ((r / n) as u32 | ((g / n) as u32) << 8 | ((b / n) as u32) << 16 | ((alpha / argb.len() as u64) as u32) << 24, holes)
}

/// The tables for an atlas and the colour maps. The most tiles are `render_vk::lod::MAX_TILES`; more sprites than that fall back to tile 0.
pub fn build(atlas: &Atlas, colors: &Colormaps, max_tiles: usize) -> LodTables {
    let mut faces = vec![0u32; 65536 * 6];
    // tile 0: nothing (an unknown face draws nothing)
    let mut tiles: Vec<[u32; 4]> = vec![[0, 0, 0, 0]];
    let mut slot_of: HashMap<(i32, i32), u32> = HashMap::new();
    for id in 1..4096i32 {
        let Some(br) = crate::backport_blocks::render(id) else { continue };
        for meta in 0..16i32 {
            for face in 0..6i32 {
                let idx = br.sprite_index(face, meta);
                if idx == 0 {
                    continue;
                }
                let spr = atlas.table_sprite(idx);
                let slot = *slot_of.entry((spr.x, spr.y)).or_insert_with(|| {
                    if tiles.len() >= max_tiles {
                        return 0;
                    }
                    let (avg, holes) = spr.frames.first().map_or((0xFF80_8080, false), |f| average(f));
                    tiles.push([(spr.x as u32 & 0xFFFF) | (spr.y as u32) << 16, spr.width as u32, avg, holes as u32]);
                    (tiles.len() - 1) as u32
                });
                if slot == 0 {
                    continue;
                }
                let kind = tint_kind(id as u16, meta as u8, face as u8);
                faces[((id as usize) << 4 | meta as usize) * 6 + face as usize] = slot | kind << 16;
            }
        }
    }
    let mut tints = vec![0xFF_FFFFu32; 256 * 8];
    for biome in 0..256i32 {
        for kind in 1..6u32 {
            tints[biome as usize * 8 + kind as usize] = tint_color(colors, biome, kind);
        }
    }
    LodTables { faces, tiles, tints }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atlas::{Atlas, Sprite};

    fn colors() -> Colormaps {
        Colormaps { grass: vec![0xFF30_8040; 256 * 256], foliage: vec![0xFF20_6030; 256 * 256] }
    }

    #[test]
    fn grass_tops_leaves_and_water_are_tinted_and_the_rest_is_not() {
        assert_eq!(tint_kind(2, 0, 1), TINT_GRASS);
        assert_eq!(tint_kind(2, 0, 2), TINT_NONE, "the side's overlay is dropped");
        assert_eq!(tint_kind(18, 0, 1), TINT_FOLIAGE);
        assert_eq!(tint_kind(18, 1, 3), TINT_SPRUCE);
        assert_eq!(tint_kind(18, 2 | 4, 3), TINT_BIRCH, "the decay bit does not matter");
        assert_eq!(tint_kind(9, 0, 1), TINT_WATER);
        assert_eq!(tint_kind(1, 0, 1), TINT_NONE);
        assert!(tinted(2 << 4, 1) && tinted(18 << 4, 0) && tinted(8 << 4, 4));
        assert!(!tinted(2 << 4, 4), "the biome only splits quads of tinted faces");
        assert!(!tinted(18 << 4 | 1, 0), "spruce leaves have a fixed colour");
    }

    #[test]
    fn an_average_skips_the_holes() {
        let (c, holes) = average(&[0xFF10_2030, 0xFF30_4050, 0x0000_0000, 0x00FF_FFFF]);
        assert!(holes);
        assert_eq!(c & 255, 0x20, "red");
        assert_eq!((c >> 8) & 255, 0x30, "green");
        assert_eq!((c >> 16) & 255, 0x40, "blue");
        assert_eq!(c >> 24, 127, "the alpha is the mean over all pixels, holes included");
        // water: 0.70 alpha everywhere stays 0.70, and it is not a hole
        let (c, holes) = average(&[0xB210_2030; 16]);
        assert!(!holes);
        assert_eq!(c >> 24, 0xB2);
        let (c, holes) = average(&[0xFF00_0000; 4]);
        assert!(!holes);
        assert_eq!(c, 0xFF00_0000);
        assert_eq!(average(&[0; 3]), (0, true));
    }

    #[test]
    fn water_looks_the_same_whatever_its_meta_so_the_fill_height_can_live_there() {
        // LK-1: the mip stores a coarse water voxel's fill height (1..=16 sixteenths) in the meta nibble of its state
        for id in [8, 9] {
            let br = crate::backport_blocks::render(id).expect("water has a render row");
            for face in 0..6 {
                let s0 = br.sprite_index(face, 0);
                assert_ne!(s0, 0);
                for meta in 1..16 {
                    assert_eq!(br.sprite_index(face, meta), s0, "water {id} face {face} meta {meta}");
                }
            }
        }
    }

    #[test]
    fn the_tints_follow_the_colour_maps_and_the_swamp() {
        let c = colors();
        assert_eq!(tint_color(&c, 1, TINT_GRASS), 0x30_8040);
        assert_eq!(tint_color(&c, 4, TINT_FOLIAGE), 0x20_6030);
        assert_eq!(tint_color(&c, 6, TINT_WATER), 0xE0FFAE);
        assert_eq!(tint_color(&c, 1, TINT_WATER), 0xFF_FFFF);
        assert_eq!(tint_color(&c, 1, TINT_SPRUCE), 0x619961);
        assert_eq!(tint_color(&c, 200, TINT_GRASS), 0x30_8040, "an unknown biome reads as plains");
    }

    #[test]
    fn stone_gets_a_tile_whose_place_and_average_come_from_its_sprite() {
        // an atlas with just the sprites the table names: every face of stone (id 1) is "stone"
        let mut sprites = vec![Sprite::test_sprite("stone", 32, 16, 16)];
        sprites.push(Sprite::test_sprite("missingno", 0, 0, 16));
        let atlas = Atlas::test_atlas(64, 64, sprites);
        let t = build(&atlas, &colors(), 4096);
        let e = t.faces[(1 << 4) * 6 + 1];
        let tile = t.tiles[(e & 0xFFFF) as usize];
        assert_eq!(e >> 16, TINT_NONE);
        assert_eq!(tile[0], 32 | 16 << 16, "x | y << 16");
        assert_eq!(tile[1], 16, "edge");
        // all six faces of stone share the tile
        let tiles: std::collections::HashSet<u32> = (0..6).map(|f| t.faces[(1 << 4) * 6 + f] & 0xFFFF).collect();
        assert_eq!(tiles.len(), 1);
        // air has no entry
        assert_eq!(t.faces[0], 0);
        // grass's top is tinted
        assert_eq!(t.faces[(2 << 4) * 6 + 1] >> 16, TINT_GRASS);
        assert_eq!(t.tints.len(), 2048);
    }

    #[test]
    fn a_full_tile_table_falls_back_to_nothing() {
        let sprites = vec![Sprite::test_sprite("stone", 16, 0, 16), Sprite::test_sprite("dirt", 32, 0, 16), Sprite::test_sprite("missingno", 0, 0, 16)];
        let atlas = Atlas::test_atlas(64, 64, sprites);
        let t = build(&atlas, &colors(), 2);
        assert!(t.tiles.len() <= 2);
        assert!(t.faces.iter().all(|&e| (e & 0xFFFF) < 2));
    }
}
