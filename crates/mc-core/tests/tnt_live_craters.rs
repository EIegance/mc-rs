//! D204: the craters of a live world (the sandbox and `mc_serve`: `World::seed_unpinned`, `World.random` clock-seeded as
//! `new Random()` is) have the size and spread the original's have. The reference is the oracle's own run: `worldtntcrater`
//! (oracle/golden, ScenarioTntcrater) lights 24 primed TNTs (fuse 20) on a flat dirt floor, each spawned at the middle of the block
//! above it, and the original server's bowls hold 125.50 dirt cells on average (standard deviation 2.90, 118 .. 130, depth 3,
//! radius 5). The server path is identical to the golden bit for bit (`oracle_tntcrater` in mc-server); what this checks is that
//! the live path, which differs only in its seeds, does not draw a constant (every ray at full strength would give a sphere, a
//! frozen Random the same bowl every time). The bowl depends on the height the TNT blows at (a hundredth of a block moves the mean by
//! five cells), so the TNTs are entities that hop and land as the oracle's did.

use mc_core::chunk::Chunk;
use mc_core::entity::{Entity, PrimedTntEntity};
use mc_core::world::World;

const MEAN: f64 = 125.50;
const STDEV: f64 = 2.90;

/// A dirt plateau (y 0..=63, the surface is y 64) over 13 x 13 chunks around the origin (an entity ticks only where the 65 x 65 blocks around it are loaded).
fn plateau(seed: i64) -> World {
    let mut w = World::new(true);
    let mut blocks = vec![0u8; 16 * 16 * 256];
    for bx in 0..16 {
        for bz in 0..16 {
            for y in 0..64 {
                blocks[bx << 11 | bz << 7 | y] = 3;
            }
        }
    }
    for cx in -6..=6 {
        for cz in -6..=6 {
            w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
        }
    }
    w.seed_unpinned(seed);
    w
}

/// Primed TNTs (fuse 20) at the middle of the blocks above the floor at the given sites, ticked until they have blown: the dirt
/// cells gone around each site.
fn bowls(w: &mut World, sites: &[(i32, i32)]) -> Vec<Vec<(i32, i32, i32)>> {
    for &(x, z) in sites {
        let mut t = PrimedTntEntity::new(x as f64 + 0.5, 64.5, z as f64 + 0.5);
        t.fuse = 20;
        assert!(w.add_entity(Entity::PrimedTnt(t)));
    }
    for _ in 0..40 {
        w.tick_server();
        w.tick_entities();
    }
    assert!(!w.entities().any(|e| matches!(e, Entity::PrimedTnt(_))), "every TNT has blown");
    sites
        .iter()
        .map(|&(x, z)| {
            let mut gone = Vec::new();
            for dx in -7..=7 {
                for dz in -7..=7 {
                    for y in 56..64 {
                        if w.get_block(x + dx, y, z + dz) == 0 {
                            gone.push((dx, y, dz));
                        }
                    }
                }
            }
            gone
        })
        .collect()
}

/// A grid of sites 20 apart (a bowl is 5 wide, a blast reaches entities 8 away): the bowls do not touch.
fn grid() -> Vec<(i32, i32)> {
    (-2..=2).flat_map(|i| (-2..=2).map(move |j| (i * 20, j * 20))).collect()
}

#[test]
fn live_bowls_have_the_originals_size_and_spread() {
    let mut counts = Vec::new();
    for seed in [11i64, 2_000_003, 123_456_789_012, -77, 9_999_999_999, 424_242] {
        let mut w = plateau(seed);
        counts.extend(bowls(&mut w, &grid()).iter().map(|b| b.len() as f64));
    }
    let n = counts.len() as f64;
    let mean = counts.iter().sum::<f64>() / n;
    let sd = (counts.iter().map(|c| (c - mean) * (c - mean)).sum::<f64>() / (n - 1.0)).sqrt();
    eprintln!(
        "live bowls: n {n}, mean {mean:.2} (oracle {MEAN}), stdev {sd:.2} (oracle {STDEV}), min {} max {}",
        counts.iter().cloned().fold(f64::MAX, f64::min),
        counts.iter().cloned().fold(f64::MIN, f64::max)
    );
    // (the oracle's mean has a standard error of 0.6, ours about 0.3. The oracle pins every TNT's hop to `new Random(7000 + k)`, whose first
    // float hardly changes from one k to the next: its 24 TNTs all drift the same way, and the bowl depends on the drift (the Rust
    // port with the same pins has 125.51 over 1500 bowls, the oracle 125.50). Live TNTs drift every way (`Math.random`): 124.3 over
    // 1500 bowls, and a wider spread)
    assert!((mean - MEAN).abs() < 2.5, "mean {mean} against the original's {MEAN}");
    assert!(sd > 1.0 && sd < 5.5, "stdev {sd} against the original's {STDEV}");
}

#[test]
fn live_worlds_do_not_repeat_each_others_bowls() {
    let a = bowls(&mut plateau(5), &[(0, 0)]);
    let b = bowls(&mut plateau(6), &[(0, 0)]);
    assert_ne!(a, b, "two live worlds with different clocks made the same bowl");
    // and one world does not repeat itself blast after blast
    let mut w = plateau(7);
    let both = bowls(&mut w, &[(0, 0), (40, 0), (-40, 0)]);
    assert!(both[0] != both[1] || both[1] != both[2], "the same bowl three times");
}

#[test]
fn live_seeds_are_not_the_oracles_constants() {
    let pinned = World::new(true);
    let (a, b) = (plateau(5), plateau(6));
    assert_ne!(a.random.internal_seed(), pinned.random.internal_seed(), "World.random is clock-seeded in live play");
    assert_ne!(a.random.internal_seed(), b.random.internal_seed());
    let draws = |w: &World| (w.math_random.next_double(), w.math_random.next_double());
    assert_ne!(draws(&a), draws(&pinned), "Math.random() is unseeded in live play");
    assert_ne!(draws(&a), draws(&b));
    let fire = |w: &World| (w.explosion_random.next_int_bounded(1 << 20), w.explosion_random.next_int_bounded(1 << 20));
    assert_ne!(fire(&a), fire(&pinned), "Explosion's own Random is unseeded in live play");
    assert_ne!(fire(&a), fire(&b));
}

/// The oracle pins a TNT's hop to `new Random(7000 + k)`, whose first floats are nearly equal for consecutive k: every TNT goes
/// the same way. A live world's TNTs go every way (`Math.random()`).
#[test]
fn live_tnts_hop_every_way() {
    let mut w = plateau(99);
    let mut v = Vec::new();
    for k in 0..6 {
        assert!(w.add_entity(Entity::PrimedTnt(PrimedTntEntity::new(10.5 * k as f64, 70.0, 0.5))));
    }
    for e in w.entities() {
        if let Entity::PrimedTnt(t) = e {
            v.push((t.base.velocity_x, t.base.velocity_z));
            let speed = (t.base.velocity_x.powi(2) + t.base.velocity_z.powi(2)).sqrt();
            assert!((speed - 0.02f32 as f64).abs() < 1e-6, "a hop of 0.02 in some direction, got {speed}");
        }
    }
    let spread = v.iter().map(|p| p.0).fold(f64::MIN, f64::max) - v.iter().map(|p| p.0).fold(f64::MAX, f64::min);
    assert!(spread > 0.005, "the TNTs all hopped the same way ({v:?})");
}
