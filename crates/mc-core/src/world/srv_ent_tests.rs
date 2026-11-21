//! SRV-ENT-PERF: the entity-code speed-ups answer exactly what the code they replaced answered: `is_in_wall_eyes` (the cells asked once, the axes
//! floored twice) and `block::registered` / `block::is_solid` (the fast paths for air and the vanilla table).
use super::*;
use crate::entity::{EntityBase, MobKind};
use crate::math_helper::floor_d;

struct Lcg(u64);

impl Lcg {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
    fn f(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * (self.next(1_000_000) as f64 / 1_000_000.0)
    }
}

/// `Entity.isInWall` as it was: the eight points in turn, each read.
fn in_wall_plain(w: &mut World, e: &EntityBase, eye_y: f64) -> bool {
    for k in 0..8 {
        let ox = ((k % 2) as f32 - 0.5f32) * e.width * 0.8f32;
        let oy = (((k >> 1) % 2) as f32 - 0.5f32) * 0.1f32;
        let oz = (((k >> 2) % 2) as f32 - 0.5f32) * e.width * 0.8f32;
        let x = floor_d(e.x + ox as f64);
        let y = floor_d(eye_y + oy as f64);
        let z = floor_d(e.z + oz as f64);
        if w.is_solid_block(x, y, z) {
            return true;
        }
    }
    false
}

#[test]
fn in_wall_matches_the_eight_point_loop() {
    let mut rng = Lcg(7);
    let mut w = World::new(true);
    for cx in -2..2 {
        for cz in -2..2 {
            w.insert_chunk(crate::chunk::Chunk::empty(cx, cz));
        }
    }
    // a scatter of blocks of every kind of answer: solid, glass (not solid), a slab, plants, water, air and a block above vanilla
    for _ in 0..400 {
        let (x, y, z) = (rng.next(32) as i32 - 16, 60 + rng.next(8) as i32, rng.next(32) as i32 - 16);
        let id = [1, 3, 20, 44, 31, 9, 0, 174, 85, 5][rng.next(10) as usize];
        w.set_block_with_metadata(x, y, z, id, 0, 0);
    }
    let mut walls = 0;
    for i in 0..3000 {
        let kind = [MobKind::Zombie, MobKind::Pig, MobKind::Villager, MobKind::Creeper][i % 4];
        let mut m = w.new_animal(kind, 0.0, 64.0, 0.0);
        let (x, y, z) = (rng.f(-15.9, 15.9), rng.f(59.0, 68.0), rng.f(-15.9, 15.9));
        World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, 0.0, 0.0);
        // (widths from a sliver to a big one, so the points fall into one cell up to eight)
        m.base.width = [0.1f32, 0.6, 0.9, 1.4, 2.5][i % 5];
        let eyes = y + rng.f(0.0, 2.0);
        let a = in_wall_plain(&mut w, &m.base, eyes);
        let b = w.is_in_wall_eyes(&m.base, eyes);
        assert_eq!(a, b, "case {i} at {x} {y} {z} eyes {eyes} width {}", m.base.width);
        walls += usize::from(a);
    }
    assert!(walls > 100 && walls < 2900, "the scatter must give both answers ({walls})");
}

#[test]
fn in_wall_over_an_unloaded_chunk_and_odd_positions_agrees() {
    let mut w = World::new(true);
    w.insert_chunk(crate::chunk::Chunk::empty(0, 0));
    // (a column that is not loaded reads as air, not as a crash)
    w.empty_for_missing = true;
    let mut m = w.new_animal(MobKind::Zombie, 0.0, 64.0, 0.0);
    for (x, y, z) in [(40.0, 64.0, 40.0), (f64::NAN, 64.0, 1.0), (1.0, f64::INFINITY, 1.0), (1.0, -5.0, 1.0), (1.0, 400.0, 1.0)] {
        World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, 0.0, 0.0);
        let a = in_wall_plain(&mut w, &m.base, y + 1.6);
        let b = w.is_in_wall_eyes(&m.base, y + 1.6);
        assert_eq!(a, b, "at {x} {y} {z}");
    }
}

#[test]
fn registered_answers_the_same_for_every_id() {
    // (air, the vanilla table, the gaps, the extension tables and the placeholders above vanilla)
    for id in 0..4096 {
        let r = crate::block::registered(id);
        let by = crate::block::by_id(id);
        if id == 0 {
            assert!(r.is_none() && by.is_none(), "air");
        }
        if let Some(b) = r {
            assert_eq!(b.id, id, "the row of {id}");
        }
        assert_eq!(crate::block::is_solid(id), by.is_some_and(|b| b.is_solid), "is_solid({id})");
    }
    assert!(std::panic::catch_unwind(|| crate::block::registered(-1)).is_err(), "a negative id panics like Java");
    assert!(std::panic::catch_unwind(|| crate::block::registered(4096)).is_err(), "an id past the table panics like Java");
}

/// SRV-PERF-3: `compute_value` (no `Vec` per operation, the base itself for no modifier) gives the bits of the old three `of_operation` loops, for lists of 0..30
/// modifiers of any mix of operations (the big sets take the sorted path).
#[test]
fn compute_value_matches_the_of_operation_loops() {
    use crate::entity::{compute_value, AttrMod, ModList};
    let old = |base: f64, mods: &ModList| {
        let mut base = base;
        for m in mods.of_operation(0) {
            base += m.amount;
        }
        let mut r = base;
        for m in mods.of_operation(1) {
            r += base * m.amount;
        }
        for m in mods.of_operation(2) {
            r *= 1.0 + m.amount;
        }
        r
    };
    let mut s = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s
    };
    let mut cases = 0;
    for n in 0..30usize {
        for _ in 0..40 {
            let mut l = ModList::new();
            for _ in 0..n {
                let amount = (next() % 20001) as f64 / 1000.0 - 10.0;
                let operation = (next() % 4) as i32; // 3 = an operation no sum visits
                l.push(AttrMod { name: mc_jvm::JString::from("t"), amount, operation, id: (next() as i64, next() as i64) });
            }
            for base in [0.0, 0.1, 0.7, -3.5, f64::NAN, f64::INFINITY] {
                let (a, b) = (compute_value(base, &l), old(base, &l));
                assert!(a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan()), "n {n} base {base}: {a} vs {b}");
                cases += 1;
            }
        }
    }
    assert!(cases > 7000);
}
