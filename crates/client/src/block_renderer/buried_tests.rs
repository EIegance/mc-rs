//! SOD-23: `tesselate_in_world` skips a full opaque cube whose six neighbours are full opaque cubes (`buried_plain_cube`); it must leave the renderer and its
//! tessellator as `update_shape` + `tesselate_block` do, for every block the table lets through.

use super::*;
use crate::atlas::Sprite;
use std::collections::HashMap;

/// The block at the origin is `centre` (id, metadata); the six cells round it are `around`; the rest is air.
struct Cells {
    centre: (i32, i32),
    around: i32,
}

impl BlockView for Cells {
    fn get_block(&self, x: i32, y: i32, z: i32) -> i32 {
        match (x, y, z) {
            (0, 0, 0) => self.centre.0,
            (1, 0, 0) | (-1, 0, 0) | (0, 1, 0) | (0, -1, 0) | (0, 0, 1) | (0, 0, -1) => self.around,
            _ => 0,
        }
    }
    fn get_metadata(&self, x: i32, y: i32, z: i32) -> i32 {
        if (x, y, z) == (0, 0, 0) { self.centre.1 } else { 0 }
    }
    fn comparator_output(&self, _: i32, _: i32, _: i32) -> i32 {
        0
    }
    fn light_color(&self, x: i32, y: i32, z: i32, block_light: i32) -> i32 {
        (3 + (x + 2 * y + 3 * z).rem_euclid(5)) << 20 | block_light.max(2) << 4
    }
    fn biome(&self, _: i32, _: i32) -> &'static Biome {
        Biome::get(1)
    }
    fn raw_brightness(&self, _: i32, _: i32, _: i32) -> i32 {
        11
    }
}

type State = (bool, bool, [f64; 6], bool, Vec<u32>, (bool, bool, bool, bool));

/// What the renderer and the tessellator hold afterwards: a vertex is emitted at the end, so the brightness / colour the tessellator kept shows in it.
fn state(r: &mut BlockRenderer<'_, Cells>, drew: bool) -> State {
    r.tess.vertex_uv(0.0, 0.0, 0.0, 0.0, 0.0);
    let t = r.tess.take();
    (drew, r.ambient_occlusion, [r.min_x, r.min_y, r.min_z, r.max_x, r.max_y, r.max_z], r.max_ambient_occlusion, t.data, (t.textured, t.colored, t.has_brightness, t.has_normals))
}

#[test]
fn a_buried_cube_leaves_the_state_the_full_path_leaves() {
    let atlas = Atlas::test_atlas(8, 8, vec![Sprite::test_sprite("missingno", 0, 0, 4)]);
    let colors = Colormaps { grass: vec![0xFFFFFF; 65536], foliage: vec![0xFFFFFF; 65536] };
    let table = plain_cube_table();
    let ids: Vec<i32> = (0..4096).filter(|&i| table[i as usize]).collect();
    assert!(ids.contains(&1) && ids.contains(&2) && ids.contains(&4) && !ids.contains(&18) && !ids.contains(&20) && !ids.contains(&0), "{ids:?}");
    let (mut skipped, mut total) = (0, 0);
    let mut by_result: HashMap<bool, usize> = HashMap::new();
    for &id in &ids {
        for meta in 0..16 {
            for around in [1, 0, 20, 18] {
                for (fancy, ao) in [(true, 2), (true, 1), (false, 0), (false, 2)] {
                    let w = Cells { centre: (id, meta), around };
                    let (mut a, mut b) = (BlockRenderer::new(&w, &atlas, &colors, fancy, ao), BlockRenderer::new(&w, &atlas, &colors, fancy, ao));
                    // (a stale state to be overwritten: what an earlier block left)
                    for r in [&mut a, &mut b] {
                        r.tess.begin();
                        r.tess.brightness(77);
                        r.ambient_occlusion = true;
                        r.max_ambient_occlusion = true;
                    }
                    let fast = a.tesselate_in_world(id, 0, 0, 0);
                    b.update_shape(id, 0, 0, 0);
                    let slow = b.tesselate_block(id, 0, 0, 0);
                    skipped += a.buried_plain_cube(id, 0, 0, 0) as usize;
                    total += 1;
                    let (sa, sb) = (state(&mut a, fast), state(&mut b, slow));
                    assert!(sa == sb, "block {id}:{meta} around {around} fancy {fancy} ao {ao}: differs");
                    *by_result.entry(slow).or_default() += 1;
                }
            }
        }
    }
    // (stone among stone is skipped; air or glass beside a block gives faces, which the full path draws as before)
    assert!(skipped > total / 8 && skipped < total, "{skipped} of {total}");
    assert!(by_result[&true] > 0 && by_result[&false] > 0);
}

/// MESH-BITMASK (`skip_buried`) takes the full box for every plain cube of layer 0 without asking `update_shape`: it must give the full box for every
/// such id and metadata, whatever the neighbours are.
#[test]
fn a_plain_cube_of_layer_0_is_the_full_box_for_every_metadata() {
    let atlas = Atlas::test_atlas(8, 8, vec![Sprite::test_sprite("missingno", 0, 0, 4)]);
    let colors = Colormaps { grass: vec![0xFFFFFF; 65536], foliage: vec![0xFFFFFF; 65536] };
    let mut n = 0;
    for id in 0..4096 {
        let (_, plain) = burial_class(id, true);
        if !plain {
            continue;
        }
        n += 1;
        assert_eq!(burial_class(id, false), (solid_render_table()[id as usize], true));
        for meta in 0..16 {
            for around in [1, 0, 54] {
                let w = Cells { centre: (id, meta), around };
                let mut r = BlockRenderer::new(&w, &atlas, &colors, true, 2);
                r.update_shape(id, 0, 0, 0);
                assert_eq!([r.min_x, r.min_y, r.min_z, r.max_x, r.max_y, r.max_z], [0.0, 0.0, 0.0, 1.0, 1.0, 1.0], "block {id}:{meta}");
                assert!(r.block_shape(id) == [0.0, 0.0, 0.0, 1.0, 1.0, 1.0] && info(id).unwrap().shape == r.block_shape(id));
            }
        }
    }
    assert!(n > 20, "{n} plain cubes");
    // leaves follow the graphics setting, and are never plain
    assert_eq!(burial_class(18, true), (false, false));
    assert_eq!(burial_class(18, false), (true, false));
}
