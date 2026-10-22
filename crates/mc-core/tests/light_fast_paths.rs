//! SERVER_PERF SP6: the vanilla light engine's fast paths (`update_light`'s one-chunk reads, the flat `light_info` table) do what
//! the accessor-only engine does. Two worlds hold the same random chunks (random blocks, random light levels, so the BFS meets
//! every branch: both passes, both light types, chunk edges, the section range edges, missing sections); the same random
//! `updateLight` calls run on one through `update_light` and on the other through `update_light_generic`: after every call the
//! light data and the renderer's dirty log must be equal.

use mc_core::block;
use mc_core::chunk::{Chunk, Section};
use mc_core::world::{LightType, World};
use mc_jvm::JavaRandom;

const BLOCKS: [i32; 12] = [0, 0, 0, 1, 18, 20, 9, 50, 89, 3, 79, 34];

fn random_chunk(r: &JavaRandom, cx: i32, cz: i32, has_sky: bool, density: i32) -> Chunk {
    let mut c = Chunk::empty(cx, cz);
    for sy in 0..16 {
        if r.next_int_bounded(8) == 0 {
            continue; // a missing section
        }
        let mut s = Section::new(sy * 16, has_sky);
        for i in 0..4096 {
            let (x, y, z) = (i & 15, i >> 8, i >> 4 & 15);
            if r.next_int_bounded(3) == 0 {
                s.set_block(x, y, z, BLOCKS[r.next_int_bounded(BLOCKS.len() as i32) as usize]);
            }
            if r.next_int_bounded(density) == 0 {
                s.set_block_light(x, y, z, r.next_int_bounded(16));
                if has_sky {
                    s.set_sky_light(x, y, z, r.next_int_bounded(16));
                }
            }
        }
        c.sections[sy as usize] = Some(Box::new(s));
    }
    for h in c.height_map.iter_mut() {
        *h = r.next_int_bounded(256);
    }
    c
}

fn world(seed: i64, has_sky: bool, density: i32) -> World {
    let r = JavaRandom::new(seed);
    let mut w = World::new(has_sky);
    for cx in -2..=2 {
        for cz in -2..=2 {
            w.insert_chunk(random_chunk(&r, cx, cz, has_sky, density));
        }
    }
    w.track_dirty = true;
    w
}

fn same_light(a: &World, b: &World, what: &str) {
    for cx in -2..=2 {
        for cz in -2..=2 {
            let (ca, cb) = (a.chunk(cx, cz).unwrap(), b.chunk(cx, cz).unwrap());
            for sy in 0..16 {
                match (&ca.sections[sy], &cb.sections[sy]) {
                    (None, None) => {}
                    (Some(sa), Some(sb)) => {
                        assert!(sa.block_light == sb.block_light && sa.sky_light == sb.sky_light, "{what}: light of section {cx},{sy},{cz}");
                    }
                    _ => panic!("{what}: section {cx},{sy},{cz} exists on one side only"),
                }
            }
            assert_eq!(ca.height_map, cb.height_map, "{what}: height map {cx},{cz}");
        }
    }
    assert_eq!(a.light_dirty, b.light_dirty, "{what}: the dirty log");
}

fn run(seed: i64, has_sky: bool, density: i32, steps: i32) {
    let (mut fast, mut generic) = (world(seed, has_sky, density), world(seed, has_sky, density));
    let r = JavaRandom::new(seed ^ 0x5DEECE66D);
    for step in 0..steps {
        // cells whose 17-block area is loaded (chunks -2..2 are x / z -32..47), mostly the middle ones, with y on the section edges too
        let (x, z) = (r.next_int_bounded(48) - 16, r.next_int_bounded(48) - 16);
        let y = match r.next_int_bounded(6) {
            0 => r.next_int_bounded(3),
            1 => 253 + r.next_int_bounded(3),
            2 => r.next_int_bounded(4) * 16 + 15 - r.next_int_bounded(2),
            _ => r.next_int_bounded(256),
        };
        let t = if has_sky && r.next_int_bounded(2) == 0 { LightType::Sky } else { LightType::Block };
        fast.update_light(t, x, y, z);
        generic.update_light_generic(t, x, y, z);
        if step % 8 == 7 || step + 1 == steps {
            same_light(&fast, &generic, &format!("step {step} ({t:?} {x},{y},{z})"));
        }
    }
    // the runs are not vacuous: the relights changed cells
    assert!(fast.light_dirty.len() > 1000, "only {} light changes", fast.light_dirty.len());
}

#[test]
fn update_light_fast_equals_accessors_dense_with_sky() {
    run(1, true, 1, 400);
}

#[test]
fn update_light_fast_equals_accessors_sparse_with_sky() {
    run(2, true, 6, 400);
}

#[test]
fn update_light_fast_equals_accessors_without_sky() {
    run(3, false, 3, 400);
}

#[test]
fn light_info_is_opacity_and_light() {
    for id in 0..4096 {
        assert_eq!(block::light_info(id), (block::opacity(id), block::light(id)), "block {id}");
    }
}

#[test]
#[should_panic(expected = "ArrayIndexOutOfBoundsException")]
fn light_info_panics_like_the_arrays_above_4095() {
    block::light_info(4096);
}

#[test]
#[should_panic(expected = "ArrayIndexOutOfBoundsException")]
fn light_info_panics_like_the_arrays_below_zero() {
    block::light_info(-1);
}
