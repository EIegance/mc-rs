//! WG-PERF-1: the faster vein placement, the liquid-spread cell cache and the compact block tables give exactly what
//! the straight versions give: the same blocks, the same metadata, the same `Random` state afterwards.

use mc_core::block;
use mc_core::chunk::Chunk;
use mc_core::feature::VeinFeature;
use mc_core::world::World;
use mc_jvm::JavaRandom;

/// A small deterministic generator for the test data (not the game's).
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }
}

/// (2 * radius + 1)^2 chunks around the origin, 128 high, filled from `pick(rng)` per cell.
fn world_of(seed: u64, radius: i32, pick: fn(&mut Lcg) -> u8) -> World {
    let mut world = World::new(true);
    let mut rng = Lcg(seed);
    for cx in -radius..=radius {
        for cz in -radius..=radius {
            let mut blocks = vec![0u8; 16 * 16 * 128];
            for b in blocks.iter_mut() {
                *b = pick(&mut rng);
            }
            world.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
        }
    }
    world
}

/// Mostly stone, with air pockets, dirt, netherrack, gravel and water.
fn mixed(rng: &mut Lcg) -> u8 {
    match rng.below(20) {
        0..=11 => 1,
        12..=14 => 0,
        15 => 3,
        16 => 87,
        17 => 13,
        18 => 9,
        _ => 16,
    }
}

fn all_blocks(world: &mut World) -> Vec<(i32, i32)> {
    let mut v = Vec::new();
    for x in -40..56 {
        for z in -40..56 {
            for y in -2..140 {
                v.push((world.get_block(x, y, z), world.get_block_metadata(x, y, z)));
            }
        }
    }
    v
}

#[test]
fn vein_place_equals_reference() {
    let mut rng = Lcg(77);
    let mut veins = 0;
    let mut changed_total = 0usize;
    for round in 0..12u64 {
        let mut a = world_of(round, 3, mixed);
        let mut b = world_of(round, 3, mixed);
        let before = all_blocks(&mut a);
        for _ in 0..40 {
            // sizes around the table / lane limits and far beyond them (a box of more than 24 cells takes the plain loops)
            let size = [0, 1, 2, 5, 6, 7, 8, 16, 32, 33, 64, 100, 150, 200][rng.below(14) as usize];
            let block = [3, 13, 16, 15, 14, 73, 56, 21, 153][rng.below(9) as usize];
            let replaceable = [1, 87, 3, 0][rng.below(4) as usize];
            // inside the loaded area with a margin of a vein's reach; y from far below to above the top of the data
            let x = rng.below(48) as i32 - 24;
            let z = rng.below(48) as i32 - 24;
            let y = rng.below(150) as i32 - 10;
            let seed = rng.next() as i64;
            let (ra, rb) = (JavaRandom::new(seed), JavaRandom::new(seed));
            let (fa, fb) = (VeinFeature { block, size, replaceable }, VeinFeature { block, size, replaceable });
            // (a vein of 100+ reaches 13+ cells from its centre; keep those near the middle of the area)
            let (x, z) = if size > 40 { (x.clamp(-4, 12), z.clamp(-4, 12)) } else { (x, z) };
            let ok_a = fa.place(&mut a, &ra, x, y, z);
            let ok_b = fb.place_reference(&mut b, &rb, x, y, z);
            assert_eq!(ok_a, ok_b);
            assert_eq!(ra.next_long(), rb.next_long(), "Random state after vein {veins}: size {size} at {x} {y} {z}");
            veins += 1;
        }
        let (after_a, after_b) = (all_blocks(&mut a), all_blocks(&mut b));
        assert_eq!(after_a, after_b, "round {round}: blocks differ");
        changed_total += after_a.iter().zip(&before).filter(|(p, q)| p != q).count();
    }
    // (the data must have given the veins something to replace)
    assert!(changed_total > 5000, "only {changed_total} cells changed in {veins} veins");
}

/// The block-id lists as bitmaps and the compact block tables against the rows of the block table.
#[test]
fn compact_block_tables_equal_the_rows() {
    for id in 0..4096 {
        let p = block::registered(id);
        // (a placeholder, an id above vanilla this build lacks, is the opaque unknown block: FALLBACKS F2)
        assert_eq!(block::opacity(id), block::by_id(id).map_or(0, |b| b.opacity), "opacity {id}");
        assert_eq!(block::light(id), p.map_or(0, |b| b.light), "light {id}");
        assert_eq!(block::ticks_randomly(id), p.is_some_and(|b| b.ticks_randomly), "ticks_randomly {id}");
        assert_eq!(block::has_block_entity(id), p.is_some_and(|b| b.has_block_entity), "has_block_entity {id}");
    }
}

#[test]
#[should_panic(expected = "ArrayIndexOutOfBounds")]
fn compact_block_tables_still_throw_outside_the_array() {
    block::opacity(4096);
}

#[test]
#[should_panic(expected = "ArrayIndexOutOfBounds")]
fn ticks_randomly_still_throws_for_negative_ids() {
    block::ticks_randomly(-1);
}

/// Water and lava terrain: stone, air, water, lava, doors, ladders, signs, sugar cane, portals, fences, glass.
fn wet(rng: &mut Lcg) -> u8 {
    match rng.below(24) {
        0..=7 => 1,
        8..=12 => 0,
        13 => 8,
        14 => 9,
        15 => 10,
        16 => 11,
        17 => 64,
        18 => 65,
        19 => 63,
        20 => 83,
        21 => 90,
        22 => 85,
        _ => 20,
    }
}

#[test]
fn liquid_spread_cache_equals_direct_reads() {
    let mut rng = Lcg(5);
    let mut cells = 0;
    let mut non_trivial = 0;
    for round in 0..40u64 {
        let mut w = world_of(1000 + round, 1, wet);
        for _ in 0..200 {
            // in the middle chunk, so that the 11 x 11 box is in the loaded area (the cache is used)
            let (x, y, z) = (rng.below(16) as i32, 1 + rng.below(126) as i32, rng.below(16) as i32);
            for lava in [false, true] {
                let direct = w.liquid_spread_probe(lava, x, y, z, false);
                let cached = w.liquid_spread_probe(lava, x, y, z, true);
                assert_eq!(direct, cached, "spread at {x} {y} {z} lava {lava}");
                cells += 1;
                if direct.0.iter().any(|&d| d != 1000) {
                    non_trivial += 1;
                }
            }
        }
    }
    assert!(non_trivial > 500, "only {non_trivial} of {cells} spreads found a way");
}
