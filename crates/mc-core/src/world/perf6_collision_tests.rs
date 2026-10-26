//! PERF-6: `block_collisions_list` with sections that read as air skipped returns the same boxes in the same order as the
//! plain per-cell scan, on random worlds (absent, empty, stone-only and mixed sections; boxes inside, across and outside
//! the height range and across chunk borders).
use super::*;
use crate::world::items::perf6_items_tests::{random_world, Lcg};

/// `block_collisions_list` as it was before PERF-6.
fn ref_block_collisions_list(w: &mut World, b: &Aabb) -> Vec<Aabb> {
    let (x0, x1) = (floor_d(b.min_x), floor_d(b.max_x + 1.0));
    let (y0, y1) = (floor_d(b.min_y), floor_d(b.max_y + 1.0));
    let (z0, z1) = (floor_d(b.min_z), floor_d(b.max_z + 1.0));
    let mut out = Vec::with_capacity(8);
    for x in x0..x1 {
        for z in z0..z1 {
            if w.is_chunk_loaded_at(x >> 4, z >> 4) {
                for y in y0 - 1..y1 {
                    let id = w.get_block(x, y, z);
                    if id == 85 || id == 113 {
                        w.fence_collisions(id, x, y, z, b, &mut out);
                    } else if block::by_id(id).is_some_and(|p| p.class == "StairsBlock") {
                        w.stairs_collisions(x, y, z, b, &mut out);
                    } else if id == 101 || id == 102 {
                        w.pane_collisions(id, x, y, z, b, &mut out);
                    } else if id == 34 {
                        w.head_collisions(x, y, z, b, &mut out);
                    } else if id == 154 {
                        w.hopper_collisions(x, y, z, b, &mut out);
                    } else if id == 117 {
                        w.brewing_collisions(x, y, z, b, &mut out);
                    } else if id == 118 {
                        w.cauldron_collisions(x, y, z, b, &mut out);
                    } else if id == 120 {
                        w.end_frame_collisions(x, y, z, b, &mut out);
                    } else if id > 0 && block::by_id(id).is_some() {
                        if let Some(c) = w.collision_box(id, x, y, z) {
                            if b.intersects(&c) {
                                out.push(c);
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

#[test]
fn block_collisions_equal_the_plain_scan() {
    for seed in 0..8u64 {
        let (mut a, mut b) = (random_world(&mut Lcg(seed), false), random_world(&mut Lcg(seed), false));
        let mut rng = Lcg(seed + 900);
        let mut non_empty = 0;
        for round in 0..600 {
            let ext = |rng: &mut Lcg, n: u32| rng.next(n) as f64 / 8.0;
            let (x, y, z) = (rng.next(60) as f64 - 30.0 + ext(&mut rng, 8), rng.next(300) as f64 - 20.0 + ext(&mut rng, 8), rng.next(60) as f64 - 30.0 + ext(&mut rng, 8));
            let (w, h) = if round % 5 == 0 { (6.0, 6.0) } else { (1.0, 2.0) };
            let bx = Aabb::new(x, y, z, x + ext(&mut rng, 8) * w / 8.0 + 0.5 * w, y + ext(&mut rng, 8) * h / 8.0 + 0.5 * h, z + ext(&mut rng, 8) * w / 8.0 + 0.5 * w);
            let got = a.block_collisions_list(&bx);
            let want = ref_block_collisions_list(&mut b, &bx);
            assert_eq!(format!("{got:?}"), format!("{want:?}"), "seed {seed} round {round} {bx:?}");
            // the shapes the slab / piston arms leave on the block table are the same
            for id in 0..256 {
                assert_eq!(format!("{:?}", a.block_bounds.get(&id)), format!("{:?}", b.block_bounds.get(&id)), "block bounds {id}, seed {seed} round {round}");
            }
            non_empty += !want.is_empty() as i32;
        }
        assert!(non_empty > 30, "non-empty {non_empty}");
    }
}
