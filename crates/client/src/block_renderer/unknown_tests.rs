//! FALLBACKS F4: a block id this build does not register is meshed as the unknown block (a full opaque cube with the `mcrs_unknown` sprite), in the normal pass.

use super::*;
use crate::atlas::Sprite;

/// The block at the origin is `centre`; the six cells round it are `around`; the rest is air.
struct Cells {
    centre: i32,
    around: i32,
}

impl BlockView for Cells {
    fn get_block(&self, x: i32, y: i32, z: i32) -> i32 {
        match (x, y, z) {
            (0, 0, 0) => self.centre,
            (1, 0, 0) | (-1, 0, 0) | (0, 1, 0) | (0, -1, 0) | (0, 0, 1) | (0, 0, -1) => self.around,
            _ => 0,
        }
    }
    fn get_metadata(&self, _: i32, _: i32, _: i32) -> i32 {
        0
    }
    fn comparator_output(&self, _: i32, _: i32, _: i32) -> i32 {
        0
    }
    fn light_color(&self, _: i32, _: i32, _: i32, block_light: i32) -> i32 {
        14 << 20 | block_light.max(2) << 4
    }
    fn biome(&self, _: i32, _: i32) -> &'static Biome {
        Biome::get(1)
    }
    fn raw_brightness(&self, _: i32, _: i32, _: i32) -> i32 {
        11
    }
}

/// A 16 x 16 atlas: the unknown sprite at (4, 4), 4 wide, then missingno at (0, 0).
fn atlas() -> Atlas {
    Atlas::test_atlas(16, 16, vec![Sprite::test_sprite_uv(mc_core::fallback::UNKNOWN_SPRITE, 4, 4, 4, 16, 16), Sprite::test_sprite_uv("missingno", 0, 0, 4, 16, 16)])
}

/// The (u, v) of every vertex the block at the origin makes.
fn uvs(centre: i32, around: i32) -> (bool, Vec<(f32, f32)>) {
    let atlas = atlas();
    let colors = Colormaps { grass: vec![0xFFFFFF; 65536], foliage: vec![0xFFFFFF; 65536] };
    let w = Cells { centre, around };
    let mut r = BlockRenderer::new(&w, &atlas, &colors, true, 2);
    r.tess.begin();
    let drew = r.tesselate_in_world(centre, 0, 0, 0);
    let t = r.tess.take();
    let v = t.data.chunks_exact(8).map(|c| (f32::from_bits(c[3]), f32::from_bits(c[4]))).collect();
    (drew, v)
}

#[test]
fn an_unknown_block_is_meshed_as_a_cube_of_the_unknown_sprite() {
    let s = atlas();
    let sp = s.sprite(mc_core::fallback::UNKNOWN_SPRITE);
    for id in [174, 200 + 99, 1000, 4095] {
        assert!(mc_core::fallback::is_placeholder_block(id), "{id} is a placeholder id");
        let (drew, v) = uvs(id, 0);
        assert!(drew, "block {id} is drawn");
        assert_eq!(v.len(), 24, "six quads");
        for (u, vv) in v {
            assert!(u >= sp.u_min() as f32 - 1e-6 && u <= sp.u_max() as f32 + 1e-6 && vv >= sp.v_min() as f32 - 1e-6 && vv <= sp.v_max() as f32 + 1e-6, "block {id}: ({u}, {vv}) is inside the unknown sprite");
        }
    }
}

#[test]
fn an_unknown_block_is_opaque_to_its_neighbours() {
    // stone beside an unknown block makes no face towards it, and the unknown block buried in unknown blocks makes none
    let (_, v) = uvs(1, 1000);
    assert_eq!(v.len(), 0, "stone among unknown blocks is buried");
    let (_, v) = uvs(1000, 1000);
    assert_eq!(v.len(), 0, "an unknown block among unknown blocks is buried");
    let (drew, v) = uvs(1000, 1);
    assert!(!drew && v.is_empty());
    let (_, v) = uvs(1, 0);
    assert_eq!(v.len(), 24, "stone beside air: all six faces, as before");
}

#[test]
fn a_known_id_keeps_its_row() {
    for id in 0..4096 {
        let fb = crate::fallback_look::render(id);
        if mc_core::block::registered(id).is_some() {
            assert!(fb.is_none(), "{id} is registered: the fallback look never answers");
            assert_eq!(info(id).map(|r| r as *const _), crate::backport_blocks::render(id).map(|r| r as *const _));
        } else if (mc_core::block::MAX_VANILLA_BLOCK_ID + 1..4096).contains(&id) {
            assert!(info(id).is_some_and(|r| r.render_type == 0 && r.is_cube && r.solid_render), "{id}");
        }
    }
    assert!(std::ptr::eq(info(1).unwrap(), crate::block_render_table::by_id(1).unwrap()), "stone is the table's own row");
    assert!(info(2).is_some());
}

#[test]
fn the_unknown_sprite_index_resolves_in_the_atlas() {
    let a = atlas();
    assert!(std::ptr::eq(a.table_sprite(crate::fallback_look::UNKNOWN_SPRITE_INDEX), a.sprite(mc_core::fallback::UNKNOWN_SPRITE)));
    assert_eq!(crate::backport_blocks::sprite_name(crate::fallback_look::UNKNOWN_SPRITE_INDEX), Some("mcrs_unknown"));
    assert_eq!(crate::fallback_look::block_row().sprite(2, 5), Some("mcrs_unknown"));
}
