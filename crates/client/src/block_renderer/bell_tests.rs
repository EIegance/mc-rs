//! VOX bell (playtest 0.7.16 item 14): the wall form is gone, and the selection box of a hanging bell is the lifted box of its model, not the floor bell's.

use super::*;
use crate::atlas::Sprite;
use mc_core::bp_ext::vox_blocks as vb;

/// The bell at the origin with metadata `meta`; the rest is air.
struct Bell {
    meta: i32,
}

impl BlockView for Bell {
    fn get_block(&self, x: i32, y: i32, z: i32) -> i32 {
        if (x, y, z) == (0, 0, 0) {
            vb::BELL
        } else {
            0
        }
    }
    fn get_metadata(&self, _: i32, _: i32, _: i32) -> i32 {
        self.meta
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

fn atlas() -> Atlas {
    Atlas::test_atlas(16, 16, vec![Sprite::test_sprite_uv("missingno", 0, 0, 4, 16, 16)])
}

/// The selection box and the bounding box of the mesh (x, y, z of every vertex) of a bell of metadata `meta`.
fn boxes(meta: i32) -> ([f64; 6], [f64; 6], usize) {
    let atlas = atlas();
    let colors = Colormaps { grass: vec![0xFFFFFF; 65536], foliage: vec![0xFFFFFF; 65536] };
    let w = Bell { meta };
    let mut r = BlockRenderer::new(&w, &atlas, &colors, true, 2);
    let sel = r.selection_box(vb::BELL, 0, 0, 0);
    r.tess.begin();
    assert!(r.tesselate_in_world(vb::BELL, 0, 0, 0), "the bell is drawn");
    let t = r.tess.take();
    let mut bb = [f64::MAX, f64::MAX, f64::MAX, f64::MIN, f64::MIN, f64::MIN];
    let mut n = 0;
    for c in t.data.chunks_exact(8) {
        n += 1;
        for k in 0..3 {
            let v = f64::from(f32::from_bits(c[k]));
            bb[k] = bb[k].min(v);
            bb[3 + k] = bb[3 + k].max(v);
        }
    }
    (sel, bb, n)
}

fn close(a: [f64; 6], b: [f64; 6]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
}

#[test]
fn the_selection_box_of_a_hanging_bell_is_the_lifted_box_of_its_model() {
    // the floor bell: its box starts at the floor
    let (sel, mesh, _) = boxes(vb::BELL_FREE);
    assert!(close(sel, vb::BELL_SHAPE), "floor box {sel:?}");
    assert!((mesh[1] - 0.0).abs() < 1e-4 && (mesh[4] - 9.0 / 16.0).abs() < 1e-4, "floor model {mesh:?}");
    // the hanging bell: the box moved up 5 pixels with the model, up to the hanger at the top of the cell
    let (sel, mesh, _) = boxes(vb::BELL_CEILING);
    assert!(close(sel, [0.25, 5.0 / 16.0, 0.25, 0.75, 1.0, 0.75]), "hanging box {sel:?}");
    assert!((mesh[1] - sel[1]).abs() < 1e-4 && (mesh[4] - sel[4]).abs() < 1e-4, "the box spans the model in y: box {sel:?} model {mesh:?}");
    // the model is within the box across too
    assert!(mesh[0] >= sel[0] - 1e-4 && mesh[3] <= sel[3] + 1e-4 && mesh[2] >= sel[2] - 1e-4 && mesh[5] <= sel[5] + 1e-4, "{mesh:?} within {sel:?}");
}

#[test]
fn a_bell_of_the_dropped_wall_form_is_drawn_and_boxed_as_the_hanging_one() {
    let (hsel, hmesh, hn) = boxes(vb::BELL_CEILING);
    for meta in vb::BELL_LEGACY_WALL {
        let (sel, mesh, n) = boxes(meta);
        assert!(close(sel, hsel) && close(mesh, hmesh), "meta {meta}: {sel:?} {mesh:?}");
        assert_eq!(n, hn, "meta {meta}: no beam vertices");
    }
    // the floor bell has no hanger: fewer vertices than a hanging one
    let (_, _, floor) = boxes(vb::BELL_FREE);
    assert!(floor < hn);
}
