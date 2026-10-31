//! The hit chips of a block being mined come off the block's box in its current state (`handleBlockMining` reads the bounds
//! the ray trace left): a floor or ceiling trapdoor is a thin plate, so its chips leave its top (or bottom) face, not the
//! full cube - vanilla and `modern-trapdoors` alike. The table of every block's box is in `mc-core`'s `hit_chip_tests`.

use super::*;
use crate::gfx_options::ParticleOptions;
use crate::render_world::Colormaps;
use mc_core::chunk::Chunk;
use mc_core::world::World;

const X: i32 = 2;
const Y: i32 = 64;
const Z: i32 = 0;

/// Stone up to y 63 over 5 x 5 chunks around the origin: the trapdoor goes on top of it, at y 64.
fn plateau() -> World {
    let mut w = World::new(true);
    let mut blocks = vec![0u8; 16 * 16 * 128];
    for bx in 0..16 {
        for bz in 0..16 {
            for y in 0..64 {
                blocks[bx << 11 | bz << 7 | y] = 1;
            }
        }
    }
    for cx in -2..=2 {
        for cz in -2..=2 {
            let mut c = Chunk::from_blocks(&blocks, cx, cz, true);
            c.biomes.fill(1);
            w.insert_chunk(c);
        }
    }
    w
}

fn colors() -> Colormaps {
    Colormaps { grass: vec![0xFF48B518; 256 * 256], foliage: vec![0xFF48B518; 256 * 256] }
}

fn manager() -> ParticleManager {
    let mut pm = ParticleManager::new(5);
    pm.settings.camera = (X as f64 + 0.5, Y as f64 + 0.5, Z as f64 + 0.5);
    pm.settings.particles = 0;
    pm.opts = ParticleOptions { far_block_particles: true, ..ParticleOptions::default() };
    pm
}

/// The hit at `face` on the block `id` with metadata `meta` (the game's `hit_particles`: the box the ray trace left). Returns the
/// box and the one chip's y relative to the block's y.
fn chip_dy(id: i32, meta: i32, face: i32, modern: bool) -> ([f64; 6], Option<f64>) {
    let colors = colors();
    let mut w = plateau();
    w.modern_trapdoors = modern;
    assert!(w.set_block_with_metadata(X, Y, Z, id, meta, 3));
    let bounds = w.hit_chip_bounds(X, Y, Z);
    let mut pm = manager();
    pm.handle_block_mining(&mut w, &colors, X, Y, Z, face, bounds);
    let ys: Vec<f64> = pm.layers.iter().flat_map(|l| l.iter().map(|p| p.y)).collect();
    assert!(ys.len() <= 1, "one chip per hit, got {}", ys.len());
    (bounds, ys.first().map(|y| y - Y as f64))
}

/// `handleBlockMining`'s offset past the face: `var7 = 0.1F`.
const OFFSET: f64 = 0.1;

#[test]
fn a_closed_floor_trapdoors_chips_leave_its_top_face_not_the_top_of_a_cube() {
    // placed on the floor (face 1, bit 8 clear): the plate is y 0 .. 3/16, hit from above (face 1)
    let (state, dy) = chip_dy(96, 0, 1, true);
    assert_eq!(state, [0.0, 0.0, 0.0, 1.0, 0.1875, 1.0]);
    let dy = dy.expect("a chip");
    assert!((dy - (0.1875 + OFFSET)).abs() < 1e-6, "the chip at y + {dy}, want the top face (3/16) plus the offset");
    assert!(dy < 0.5, "not the top of a full cube (y + 1 + the offset): {dy}");
}

#[test]
fn a_closed_ceiling_trapdoors_chips_leave_its_bottom_face() {
    // a ceiling trapdoor (bit 8): the plate is y 13/16 .. 1, hit from below (face 0)
    let (state, dy) = chip_dy(96, 8, 0, true);
    assert_eq!(state, [0.0, 0.8125, 0.0, 1.0, 1.0, 1.0]);
    let dy = dy.expect("a chip");
    assert!((dy - (0.8125 - OFFSET)).abs() < 1e-6, "the chip at y + {dy}, want the bottom face (13/16) less the offset");
}

#[test]
fn with_modern_trapdoors_off_the_vanilla_trapdoor_still_chips_off_its_plate() {
    // 1.6.4: the ray trace's `updateShape` leaves the plate in the block's bounds, whatever the switch
    let (state, dy) = chip_dy(96, 0, 1, false);
    assert_eq!(state, [0.0, 0.0, 0.0, 1.0, 0.1875, 1.0]);
    assert!((dy.expect("a chip") - (0.1875 + OFFSET)).abs() < 1e-6);
}

#[test]
fn a_full_block_and_a_slab_use_their_own_box() {
    let (state, dy) = chip_dy(1, 0, 1, true);
    assert_eq!(state, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0], "stone");
    assert!((dy.expect("a chip") - (1.0 + OFFSET)).abs() < 1e-6);
    let (state, dy) = chip_dy(44, 0, 1, false);
    assert_eq!(state, [0.0, 0.0, 0.0, 1.0, 0.5, 1.0], "bottom slab");
    assert!((dy.expect("a chip") - (0.5 + OFFSET)).abs() < 1e-6);
}
