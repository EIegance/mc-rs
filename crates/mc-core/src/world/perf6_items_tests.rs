//! PERF-6: the per-section liquid counter stays exact, and the box scans that skip sections without liquid / without
//! blocks answer exactly what the plain per-cell scans answered (same result, same velocity bits, same Vec3 pool
//! counter, same chunks loaded), on random worlds and boxes.
use super::*;
use crate::chunk::{is_liquid_id, Chunk, Section};
use crate::entity::EntityBase;

pub(in crate::world) struct Lcg(pub u64);
impl Lcg {
    pub fn next(&mut self, n: u32) -> i32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as u32 % n) as i32
    }
}

/// Block kinds for the random worlds: stone, water (still, flowing), lava, fences, stairs, panes, cauldron, slabs, air.
const KINDS: [(i32, i32); 16] = [
    (1, 0), (9, 0), (8, 3), (11, 0), (10, 5), (85, 0), (53, 2), (102, 0), (118, 2), (44, 8), (43, 0), (0, 0), (9, 8), (8, 9),
    (20, 0), (34, 1),
];

/// A deterministic world: a 5x5 chunk area (or, with `source`, only the chunks the generator makes on demand) whose sections are
/// absent, empty, stone-only (liquid-free), liquid pockets or a random mix.
pub(in crate::world) fn random_world(rng: &mut Lcg, source: bool) -> World {
    let mut w = World::new(true);
    if source {
        w.source = Some(Box::new(ChunkSource::new_flat(rng.0 as i64, "", false)));
        return w;
    }
    for cx in -2..=2 {
        for cz in -2..=2 {
            let mut c = Chunk::empty(cx, cz);
            for sy in 0..16usize {
                let kind = rng.next(6);
                if kind == 0 {
                    continue; // absent
                }
                let mut s = Section::new((sy as i32) << 4, true);
                match kind {
                    1 => {} // present but empty
                    2 => {
                        for _ in 0..rng.next(300) + 1 {
                            s.set_block(rng.next(16), rng.next(16), rng.next(16), 1);
                        }
                    }
                    3 => {
                        // a liquid pocket in stone
                        for i in 0..4096 {
                            s.set_block(i & 15, i >> 8, i >> 4 & 15, 1);
                        }
                        let (px, py, pz) = (rng.next(12), rng.next(12), rng.next(12));
                        for _ in 0..rng.next(20) + 1 {
                            let (k, md) = KINDS[1 + rng.next(4) as usize];
                            let (x, y, z) = (px + rng.next(4), py + rng.next(4), pz + rng.next(4));
                            s.set_block(x, y, z, k);
                            s.set_metadata(x, y, z, md);
                        }
                    }
                    _ => {
                        for _ in 0..rng.next(120) {
                            let (k, md) = KINDS[rng.next(KINDS.len() as u32) as usize];
                            let (x, y, z) = (rng.next(16), rng.next(16), rng.next(16));
                            s.set_block(x, y, z, k);
                            s.set_metadata(x, y, z, md);
                        }
                    }
                }
                c.sections[sy] = Some(Box::new(s));
            }
            w.insert_chunk(c);
        }
    }
    w
}

fn random_box(rng: &mut Lcg, wide: bool, area: bool) -> Aabb {
    let span = if !wide { 6 } else if area { 8 } else { 40 };
    let base = if area { -30.0 } else { -50.0 };
    let ext = |rng: &mut Lcg, n: u32| rng.next(n) as f64 / 8.0;
    let (x, y, z) = (rng.next(if area { 60 } else { 100 }) as f64 + base + ext(rng, 8), rng.next(300) as f64 - 20.0 + ext(rng, 8), rng.next(if area { 60 } else { 100 }) as f64 + base + ext(rng, 8));
    Aabb::new(x, y, z, x + ext(rng, span * 8) + 0.1, y + ext(rng, span * 8) + 0.1, z + ext(rng, span * 8) + 0.1)
}

/// The scans as they were before PERF-6.
fn ref_contains_material(w: &mut World, b: &Aabb, m: Material) -> bool {
    let (x0, x1) = (floor_d(b.min_x), floor_d(b.max_x + 1.0));
    let (y0, y1) = (floor_d(b.min_y), floor_d(b.max_y + 1.0));
    let (z0, z1) = (floor_d(b.min_z), floor_d(b.max_z + 1.0));
    for x in x0..x1 {
        for y in y0..y1 {
            for z in z0..z1 {
                let id = w.get_block(x, y, z);
                if id != 0 && block::by_id(id).is_some_and(|p| p.material == m) {
                    return true;
                }
            }
        }
    }
    false
}

fn ref_apply_liquid_drag(w: &mut World, b: &Aabb, m: Material, e: &mut EntityBase) -> bool {
    let (x0, x1) = (floor_d(b.min_x), floor_d(b.max_x + 1.0));
    let (y0, y1) = (floor_d(b.min_y), floor_d(b.max_y + 1.0));
    let (z0, z1) = (floor_d(b.min_z), floor_d(b.max_z + 1.0));
    if !w.is_area_loaded_box(x0, y0, z0, x1, y1, z1) {
        return false;
    }
    w.vec3_pool.create_n(1);
    let mut found = false;
    let mut v = (0.0f64, 0.0f64, 0.0f64);
    for x in x0..x1 {
        for y in y0..y1 {
            for z in z0..z1 {
                let id = w.get_block(x, y, z);
                if id != 0 && block::by_id(id).is_some_and(|p| p.material == m) {
                    let surface = (y + 1) as f64 - height_loss(w.get_block_metadata(x, y, z)) as f64;
                    if y1 as f64 >= surface {
                        found = true;
                        let f = w.liquid_flow(m, x, y, z);
                        v = (v.0 + f.0, v.1 + f.1, v.2 + f.2);
                    }
                }
            }
        }
    }
    if length(v) > 0.0 {
        let n = normalize(v);
        w.vec3_pool.create_n(1);
        let s = 0.014;
        e.velocity_x += n.0 * s;
        e.velocity_y += n.1 * s;
        e.velocity_z += n.2 * s;
    }
    found
}

fn loaded_grid(w: &World) -> Vec<(i32, i32)> {
    let mut v = Vec::new();
    for cx in -8..=8 {
        for cz in -8..=8 {
            if w.has_chunk(cx, cz) {
                v.push((cx, cz));
            }
        }
    }
    v
}

#[test]
fn liquid_ids_are_exactly_the_liquid_materials() {
    for id in 0..4096 {
        let liquid = block::by_id(id).is_some_and(|p| matches!(p.material, Material::Water | Material::Lava));
        assert_eq!(is_liquid_id(id), liquid, "id {id}");
    }
}

#[test]
fn counters_equal_a_recount_under_random_block_sets() {
    let mut rng = Lcg(7);
    let ids: Vec<i32> = block::all().iter().map(|b| b.id).chain([0, 0, 0, 8, 9, 10, 11, 8, 9]).collect();
    let mut s = Section::new(0, true);
    for round in 0..40 {
        for _ in 0..rng.next(900) {
            let id = ids[rng.next(ids.len() as u32) as usize];
            s.set_block(rng.next(16), rng.next(16), rng.next(16), id);
        }
        let (mut non_air, mut liquid) = (0, 0);
        for i in 0..4096 {
            let id = s.get_block(i & 15, i >> 8, i >> 4 & 15);
            non_air += (id != 0) as i32;
            liquid += block::by_id(id).is_some_and(|p| matches!(p.material, Material::Water | Material::Lava)) as i32;
        }
        assert_eq!((s.non_air_block_count(), s.liquid_block_count()), (non_air, liquid), "round {round}");
        // the recount of a section filled from outside agrees
        let mut t = s.clone();
        t.recount_blocks();
        assert_eq!((t.non_air_block_count(), t.liquid_block_count()), (non_air, liquid), "recount, round {round}");
    }
    // overwriting a liquid with a liquid, a liquid with air, air with a liquid
    let mut s = Section::new(0, true);
    s.set_block(1, 1, 1, 9);
    s.set_block(1, 1, 1, 11);
    assert_eq!(s.liquid_block_count(), 1);
    s.set_block(1, 1, 1, 0);
    assert_eq!((s.liquid_block_count(), s.non_air_block_count()), (0, 0));
    s.set_block(2, 2, 2, 8);
    s.set_block(2, 2, 2, 1);
    assert_eq!((s.liquid_block_count(), s.non_air_block_count()), (0, 1));
}

#[test]
fn contains_material_equals_the_plain_scan() {
    for seed in 0..6u64 {
        for source in [false, true] {
            let (mut a, mut b) = (random_world(&mut Lcg(seed), source), random_world(&mut Lcg(seed), source));
            let mut rng = Lcg(seed + 100);
            let (mut hits, mut misses) = (0, 0);
            for round in 0..if source { 25 } else { 400 } {
                let bx = random_box(&mut rng, round % 7 == 0, !source);
                let m = [Material::Water, Material::Lava, Material::Stone, Material::Wood][rng.next(4) as usize];
                let got = a.contains_material_pub(&bx, m);
                let want = ref_contains_material(&mut b, &bx, m);
                assert_eq!(got, want, "seed {seed} source {source} round {round} {bx:?} {m:?}");
                assert_eq!(loaded_grid(&a), loaded_grid(&b), "chunks loaded, seed {seed} source {source} round {round}");
                if want { hits += 1 } else { misses += 1 }
            }
            if !source {
                assert!(hits > 20 && misses > 20, "hits {hits} misses {misses}");
            }
        }
    }
}

#[test]
fn apply_liquid_drag_equals_the_plain_scan() {
    for seed in 0..6u64 {
        for source in [false, true] {
            let (mut a, mut b) = (random_world(&mut Lcg(seed), source), random_world(&mut Lcg(seed), source));
            let mut rng = Lcg(seed + 500);
            let mut found_n = 0;
            for round in 0..if source { 20 } else { 1500 } {
                let bx = random_box(&mut rng, round % 9 == 0, !source);
                let m = if rng.next(3) == 0 { Material::Lava } else { Material::Water };
                let (mut ea, mut eb) = (EntityBase::new(), EntityBase::new());
                let got = a.apply_liquid_drag_pub(&bx, m, &mut ea);
                let want = ref_apply_liquid_drag(&mut b, &bx, m, &mut eb);
                assert_eq!(got, want, "seed {seed} source {source} round {round} {bx:?}");
                for (p, q) in [(ea.velocity_x, eb.velocity_x), (ea.velocity_y, eb.velocity_y), (ea.velocity_z, eb.velocity_z)] {
                    assert_eq!(p.to_bits(), q.to_bits(), "velocity, seed {seed} round {round}");
                }
                assert_eq!(format!("{:?}", a.vec3_pool), format!("{:?}", b.vec3_pool), "pool counter, round {round}");
                assert_eq!(loaded_grid(&a), loaded_grid(&b), "chunks loaded");
                found_n += want as i32;
            }
            if !source {
                assert!(found_n > 3, "found {found_n}");
            }
        }
    }
}
