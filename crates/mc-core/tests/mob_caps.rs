//! The extension mob caps (`mob-cap-*`): the cap math of `NaturalSpawner.tick` (`count > cap * chunks / 256`), configurable caps per
//! category, and the optional split of the monster cap into a pool of monsters that can see the sky and one under blocks. The
//! defaults are vanilla (the oracle tests `oracle_nightspawn` and friends run through the same code with them).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::{Entity, MobKind};
use mc_core::server;
use mc_core::world::{MobCaps, World};
use std::collections::HashSet;

#[test]
fn the_default_caps_are_vanilla() {
    let v = MobCaps::default();
    assert_eq!(v, MobCaps::VANILLA);
    assert_eq!((v.monster, v.creature, v.ambient, v.water), (70, 10, 15, 5));
    assert!(!v.split_monsters);
    assert_eq!(World::new(true).mob_caps, MobCaps::VANILLA);
}

#[test]
fn the_cap_math_is_vanillas_integer_division_over_the_spawner_chunks() {
    // one player at the default simulation distance: 17 x 17 chunks in the spawner's map
    assert_eq!(70 * 289 / 256, 79);
    assert!(!MobCaps::exceeded(70, 289, 79), "79 monsters: not above 79");
    assert!(MobCaps::exceeded(70, 289, 80), "80 monsters: above");
    assert!(!MobCaps::exceeded(10, 289, 11) && MobCaps::exceeded(10, 289, 12), "animals: 10 * 289 / 256 = 11");
    assert!(!MobCaps::exceeded(15, 289, 16) && MobCaps::exceeded(15, 289, 17), "ambient: 16");
    assert!(!MobCaps::exceeded(5, 289, 5) && MobCaps::exceeded(5, 289, 6), "water: 5");
    // two disjoint players: twice the chunks
    assert!(!MobCaps::exceeded(70, 578, 158) && MobCaps::exceeded(70, 578, 159));
    // a configured cap scales the same way; 0 switches the pool off (vanilla's own test would let the first group through)
    assert!(!MobCaps::exceeded(140, 289, 158) && MobCaps::exceeded(140, 289, 159));
    assert!(MobCaps::exceeded(0, 289, 0));
}

fn is_monster(e: &Entity) -> bool {
    matches!(e, Entity::PathMob(m) if matches!(m.kind, MobKind::Zombie | MobKind::Skeleton | MobKind::Creeper | MobKind::Spider | MobKind::CaveSpider | MobKind::Slime | MobKind::Witch | MobKind::Enderman))
}

/// Night, normal difficulty, hostile spawning only, one player in the open; `ticks` ticks. Returns how many monsters were first seen
/// (the tick they were added, where they stand) in the open sky and under blocks, and the most alive at once.
fn run(caps: MobCaps, ticks: usize) -> (usize, usize, usize) {
    let mut world = server::start_with(3, WorldGeneratorType::Default, false).world;
    world.mob_caps = caps;
    world.spawn_monsters = true;
    world.spawn_animals = false;
    world.difficulty = 2;
    world.day_time = 18000;
    let (sx, _, sz) = world.spawn_point;
    let player = ((sx + 300) as f64, 90.0, (sz + 300) as f64);
    let (mut seen, mut surface, mut underground, mut most) = (HashSet::new(), 0, 0, 0);
    for _ in 0..ticks {
        world.day_time = 18000;
        world.tick_sandbox(vec![player]);
        let mut alive = 0;
        let ids: Vec<u64> = world.entity_order.clone();
        for id in ids {
            let (is, x, y, z) = match world.entity_map.get(&id) {
                Some(e) if is_monster(e) => {
                    let b = e.base();
                    (true, b.x.floor() as i32, b.y.floor() as i32, b.z.floor() as i32)
                }
                _ => (false, 0, 0, 0),
            };
            if !is {
                continue;
            }
            alive += 1;
            if seen.insert(id) {
                if world.is_underground(x, y, z) {
                    underground += 1;
                } else {
                    surface += 1;
                }
            }
        }
        most = most.max(alive);
    }
    (surface, underground, most)
}

const TICKS: usize = 300;

#[test]
fn vanilla_caps_spawn_both_in_the_open_and_under_blocks() {
    let (surface, underground, most) = run(MobCaps::VANILLA, TICKS);
    println!("vanilla: {surface} in the open, {underground} under blocks, at most {most} alive");
    assert!(surface > 0 && underground > 0, "the world offers both kinds of spot ({surface}/{underground})");
}

#[test]
fn a_monster_cap_of_zero_spawns_none_and_a_low_cap_stops_early() {
    assert_eq!(run(MobCaps { monster: 0, ..MobCaps::VANILLA }, TICKS), (0, 0, 0));
    let (surface, underground, most) = run(MobCaps { monster: 2, ..MobCaps::VANILLA }, TICKS);
    assert!(surface + underground > 0);
    // the count is taken once per pass (vanilla), so a pass overshoots by a few groups, never by the vanilla cap
    let (vs, vu, vmost) = run(MobCaps::VANILLA, TICKS);
    assert!(most < vmost && surface + underground < vs + vu, "cap 2: {most} alive of vanilla's {vmost}");
}

#[test]
fn the_split_pools_keep_to_their_own_spots() {
    let split = MobCaps { split_monsters: true, ..MobCaps::VANILLA };
    // no surface pool: nothing spawns in the open (a mob that walks out of a cave is not counted: first sight only)
    let (surface, underground, _) = run(MobCaps { monster_surface: 0, ..split }, TICKS);
    assert_eq!(surface, 0, "surface pool 0");
    assert!(underground > 0, "the cave pool still spawns ({underground})");
    // no underground pool: nothing spawns under blocks
    let (surface, underground, _) = run(MobCaps { monster_underground: 0, ..split }, TICKS);
    assert_eq!(underground, 0, "underground pool 0");
    assert!(surface > 0, "the surface pool still spawns ({surface})");
}

#[test]
fn the_split_with_the_vanilla_numbers_is_not_stricter_than_vanilla() {
    // 70 + 70 under the split allows at least what 70 allows in one pool
    let (vs, vu, _) = run(MobCaps::VANILLA, TICKS);
    let (ss, su, _) = run(MobCaps { split_monsters: true, ..MobCaps::VANILLA }, TICKS);
    assert!(ss + su >= vs + vu, "split {}/{} vs vanilla {}/{}", ss, su, vs, vu);
}
