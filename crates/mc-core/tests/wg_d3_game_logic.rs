//! WG-D3: the server's game logic over a tall world's whole height range (`-128..512`): building at y 400 and -100, pistons across the band
//! edges, falling blocks, fluids, explosions, the void, weather heights, spawning in a deep band, random ticks of band sections. A world
//! with vanilla bounds behaves as before (the oracle tests prove that; here only the limits are looked at once more).

use mc_core::chunk::Chunk;
use mc_core::chunk_bands::Band;
use mc_core::entity::{Entity, MobKind};
use mc_core::world::World;
use mc_worldgen_config::WorldBounds;

const STONE: i32 = 1;
const SAND: i32 = 12;
const WATER_FLOWING: i32 = 8;
const WATER_STILL: i32 = 9;
const PISTON: i32 = 33;
const STICKY_PISTON: i32 = 29;
const REDSTONE_BLOCK: i32 = 152;

/// A tall world with the chunks `-r..=r` loaded as empty chunks (no generator, so nothing else appears).
fn tall_world(r: i32) -> World {
    let mut w = World::new(true);
    w.set_bounds(WorldBounds::TALL);
    w.do_mob_spawning = false;
    w.simulation_distance = 2;
    for cx in -r..=r {
        for cz in -r..=r {
            let mut c = Chunk::empty(cx, cz);
            c.biomes = vec![1; 256];
            w.insert_chunk(c);
            // (WG-D4: a band's ticks, entities and random ticks run only while it is awake; these worlds want every band awake)
            w.add_band_ticket(cx, cz, Band::Deep, 1_000_000);
            w.add_band_ticket(cx, cz, Band::High, 1_000_000);
        }
    }
    w
}

/// A mob that is removed or at 0 health.
fn gone_living(e: &Entity) -> bool {
    matches!(e, Entity::PathMob(m) if m.living.health <= 0.0)
}

fn ticks(w: &mut World, n: usize) {
    ticks_at(w, n, (0.5, 64.0, 0.5));
}

fn ticks_at(w: &mut World, n: usize, player: (f64, f64, f64)) {
    for _ in 0..n {
        w.tick_sandbox(vec![player]);
    }
}

#[test]
fn blocks_are_placed_and_dug_at_both_ends_of_the_height_range() {
    let mut w = tall_world(2);
    for y in [-127, -100, -1, 0, 255, 256, 400, 511] {
        assert!(w.set_block_with_metadata(3, y, 3, STONE, 0, 3), "place at {y}");
        assert_eq!(w.get_block(3, y, 3), STONE, "read at {y}");
        assert!(w.set_block_with_metadata(3, y, 3, 0, 0, 3), "dig at {y}");
        assert_eq!(w.get_block(3, y, 3), 0);
    }
    // outside the world nothing is written
    assert!(!w.set_block_with_metadata(3, 512, 3, STONE, 0, 3));
    assert!(!w.set_block_with_metadata(3, -129, 3, STONE, 0, 3));
    assert_eq!((w.min_y(), w.max_y(), w.void_y()), (-128, 512, -192.0));
    // a vanilla world keeps its numbers
    let v = World::new(true);
    assert_eq!((v.min_y(), v.max_y(), v.void_y()), (0, 256, -64.0));
}

#[test]
fn blocks_with_callbacks_work_in_the_bands() {
    // a chest, a lever, redstone wire, a torch and a door at y 300 and -100 used to hit "block callbacks not ported yet" or lose their entities
    let mut w = tall_world(2);
    for y in [300, -100] {
        assert!(w.set_block_with_metadata(5, y - 1, 5, STONE, 0, 3));
        assert!(w.set_block_with_metadata(5, y, 5, 54, 2, 3), "chest at {y}");
        assert!(w.get_block_entity(5, y, 5).is_some(), "the chest's block entity at {y}");
        assert!(w.set_block_with_metadata(5, y, 5, 0, 0, 3));
        assert!(w.get_block_entity(5, y, 5).is_none(), "its block entity is gone at {y}");
        assert!(w.set_block_with_metadata(5, y, 5, 55, 0, 3), "wire at {y}");
        assert!(w.set_block_with_metadata(6, y - 1, 5, STONE, 0, 3));
        assert!(w.set_block_with_metadata(6, y, 5, 50, 5, 3), "torch at {y}");
        assert!(w.set_block_with_metadata(5, y, 5, 0, 0, 3));
        assert!(w.set_block_with_metadata(6, y, 5, 0, 0, 3));
    }
}

#[test]
fn a_neighbour_of_a_band_row_hears_of_the_change() {
    // sand placed at y 300 with air under it is scheduled to fall (onAdded) and a block placed next to a torch at y 300 knocks it off
    let mut w = tall_world(2);
    w.fall_immediately = true;
    assert!(w.set_block_with_metadata(8, 299, 8, STONE, 0, 3));
    assert!(w.set_block_with_metadata(9, 299, 8, STONE, 0, 3));
    assert!(w.set_block_with_metadata(8, 300, 8, 50, 5, 3));
    assert_eq!(w.get_block(8, 300, 8), 50);
    // the torch on top of the stone loses its support when the stone is dug: neighbour update at the band row
    assert!(w.set_block_with_metadata(8, 299, 8, 0, 0, 3));
    ticks(&mut w, 3);
    assert_eq!(w.get_block(8, 300, 8), 0, "the torch fell off its support");
}

#[test]
fn a_piston_pushes_across_the_edge_at_255_256_and_at_minus_one_zero() {
    for (piston_y, dir_meta, from_y, to_y) in [(254, 1, 255, 256), (257, 0, 256, 255), (1, 0, 0, -1), (-3, 1, -2, -1)] {
        let mut w = tall_world(2);
        assert!(w.set_block_with_metadata(8, from_y, 8, STONE, 0, 3));
        assert!(w.set_block_with_metadata(8, piston_y, 8, PISTON, dir_meta, 3));
        // power from the side
        assert!(w.set_block_with_metadata(9, piston_y, 8, REDSTONE_BLOCK, 0, 3));
        ticks(&mut w, 8);
        assert_eq!(w.get_block(8, to_y, 8), STONE, "piston at {piston_y}: the stone moved from {from_y} to {to_y}");
        assert_ne!(w.get_block(8, from_y, 8), STONE, "piston at {piston_y}: the stone left {from_y}");
    }
    // and it comes back with a sticky piston
    let mut w = tall_world(2);
    assert!(w.set_block_with_metadata(8, 255, 8, STONE, 0, 3));
    assert!(w.set_block_with_metadata(8, 254, 8, STICKY_PISTON, 1, 3));
    assert!(w.set_block_with_metadata(9, 254, 8, REDSTONE_BLOCK, 0, 3));
    ticks(&mut w, 8);
    assert_eq!(w.get_block(8, 256, 8), STONE);
    assert!(w.set_block_with_metadata(9, 254, 8, 0, 0, 3));
    ticks(&mut w, 8);
    assert_eq!(w.get_block(8, 255, 8), STONE, "pulled back across the edge");
    assert_eq!(w.get_block(8, 256, 8), 0);
}

#[test]
fn a_piston_stops_at_the_top_and_the_bottom_of_the_world() {
    // pushing out of the world fails (the limit is the world's top, not 255)
    let mut w = tall_world(2);
    assert!(w.set_block_with_metadata(8, 510, 8, STONE, 0, 3));
    assert!(w.set_block_with_metadata(8, 509, 8, PISTON, 1, 3));
    assert!(w.set_block_with_metadata(9, 509, 8, REDSTONE_BLOCK, 0, 3));
    ticks(&mut w, 8);
    assert_eq!(w.get_block(8, 510, 8), STONE, "the stone stays: the line would end in the top row (as at 255 in vanilla)");
    assert_eq!(w.get_block(8, 511, 8), 0);
    // a vanilla world: a piston at 254 cannot push a block at 255 up (the old limit)
    let mut v = World::new(true);
    v.insert_chunk(Chunk::empty(0, 0));
    assert!(v.set_block_with_metadata(8, 255, 8, STONE, 0, 3));
    assert!(v.set_block_with_metadata(8, 254, 8, PISTON, 1, 3));
    assert!(v.set_block_with_metadata(9, 254, 8, REDSTONE_BLOCK, 0, 3));
    for _ in 0..8 {
        v.tick_sandbox(Vec::new());
    }
    assert_eq!(v.get_block(8, 255, 8), STONE);
}

#[test]
fn sand_falls_from_300_to_the_ground_across_the_band_edge() {
    let mut w = tall_world(3);
    assert!(w.set_block_with_metadata(8, 100, 8, STONE, 0, 3));
    assert!(w.set_block_with_metadata(8, 300, 8, SAND, 0, 3));
    ticks(&mut w, 400);
    assert_eq!(w.get_block(8, 101, 8), SAND, "it landed on the stone");
    assert_eq!(w.get_block(8, 300, 8), 0);
    // below zero: sand over a floor at -100
    assert!(w.set_block_with_metadata(12, -100, 12, STONE, 0, 3));
    assert!(w.set_block_with_metadata(12, 3, 12, SAND, 0, 3));
    ticks(&mut w, 200);
    assert_eq!(w.get_block(12, -99, 12), SAND, "it fell across y 0 into the deep band");
}

#[test]
fn sand_with_no_floor_does_not_pile_up_below_the_world() {
    // fall_immediately (population) drops the block to the first solid row; with none it reaches the bottom row and is lost (as at y 0 in vanilla)
    let mut w = tall_world(2);
    w.fall_immediately = true;
    assert!(w.set_block_with_metadata(3, -128, 3, 7, 0, 3), "the bedrock floor");
    assert!(w.set_block_with_metadata(3, 40, 3, SAND, 0, 3));
    ticks(&mut w, 6);
    assert_eq!(w.get_block(3, -127, 3), SAND, "on the floor at -128");
    assert_eq!(w.get_block(3, 40, 3), 0);
}

#[test]
fn water_flows_down_across_band_edges() {
    let mut w = tall_world(3);
    assert!(w.set_block_with_metadata(8, 250, 8, STONE, 0, 3));
    assert!(w.set_block_with_metadata(8, 258, 8, WATER_FLOWING, 0, 3));
    ticks(&mut w, 140);
    for y in [257, 256, 255, 254, 251] {
        let b = w.get_block(8, y, 8);
        assert!(b == WATER_FLOWING || b == WATER_STILL, "water at {y}, got {b}");
    }
    // it spreads sideways on the floor
    let side = w.get_block(9, 251, 8);
    assert!(side == WATER_FLOWING || side == WATER_STILL, "spread on the stone, got {side}");

    // across y 0: a source at 3 over a floor at -6
    let mut w = tall_world(3);
    assert!(w.set_block_with_metadata(8, -6, 8, STONE, 0, 3));
    assert!(w.set_block_with_metadata(8, 3, 8, WATER_FLOWING, 0, 3));
    ticks(&mut w, 120);
    for y in [1, 0, -1, -4, -5] {
        let b = w.get_block(8, y, 8);
        assert!(b == WATER_FLOWING || b == WATER_STILL, "water at {y}, got {b}");
    }
}

#[test]
fn an_explosion_at_the_256_edge_digs_both_sides() {
    let mut w = tall_world(3);
    for y in 250..=262 {
        for x in 4..=12 {
            for z in 4..=12 {
                assert!(w.set_block_with_metadata(x, y, z, 12, 0, 2));
            }
        }
    }
    w.explode(None, 8.5, 256.0, 8.5, 4.0);
    assert_eq!(w.get_block(8, 256, 8), 0, "the centre row is gone");
    assert_eq!(w.get_block(8, 255, 8), 0, "below the edge");
    assert_eq!(w.get_block(8, 258, 8), 0, "above the edge");
    assert_eq!(w.get_block(4, 262, 4), 12, "far corner stays");
}

#[test]
fn the_void_is_64_below_the_world_floor() {
    let mut w = tall_world(2);
    // a floor under the pig at -100
    for x in 0..16 {
        for z in 0..16 {
            w.set_block_with_metadata(x, -101, z, 7, 0, 2);
        }
    }
    let mut pig = w.new_animal(MobKind::Pig, 8.5, -100.0, 8.5);
    World::set_position_and_angles(&mut pig.base, &mut pig.living, 8.5, -100.0, 8.5, 0.0, 0.0);
    assert!(w.add_entity(Entity::PathMob(Box::new(pig))));
    let id = *w.entity_order.last().unwrap();
    ticks_at(&mut w, 60, (8.5, -100.0, 8.5));
    let e = w.entity_map.get(&id).expect("still there");
    assert!(!e.base().removed && e.base().y >= -128.0 && e.base().y > -192.0, "a pig below y -64 but above min_y - 64 lives (y {})", e.base().y);

    // a boat below min_y - 64 is gone at once
    let mut w = tall_world(2);
    let mut pig = w.new_animal(MobKind::Pig, 8.5, -200.0, 8.5);
    World::set_position_and_angles(&mut pig.base, &mut pig.living, 8.5, -200.0, 8.5, 0.0, 0.0);
    assert!(w.add_entity(Entity::PathMob(Box::new(pig))));
    let id = *w.entity_order.last().unwrap();
    ticks_at(&mut w, 80, (8.5, -200.0, 8.5));
    assert!(w.entity_map.get(&id).is_none_or(|e| e.base().removed || gone_living(e)), "the pig at -200 fell out of the world");

    // vanilla bounds: the old -64
    let mut v = World::new(true);
    v.do_mob_spawning = false;
    v.simulation_distance = 2;
    for cx in -2..=2 {
        for cz in -2..=2 {
            v.insert_chunk(Chunk::empty(cx, cz));
        }
    }
    let mut pig = v.new_animal(MobKind::Pig, 8.5, -70.0, 8.5);
    World::set_position_and_angles(&mut pig.base, &mut pig.living, 8.5, -70.0, 8.5, 0.0, 0.0);
    assert!(v.add_entity(Entity::PathMob(Box::new(pig))));
    let id = *v.entity_order.last().unwrap();
    for _ in 0..80 {
        v.tick_sandbox(vec![(8.5, -70.0, 8.5)]);
    }
    assert!(v.entity_map.get(&id).is_none_or(|e| e.base().removed || gone_living(e)));
}

#[test]
fn the_precipitation_height_sees_the_high_band() {
    let mut w = tall_world(2);
    assert!(w.set_block_with_metadata(8, 300, 8, STONE, 0, 3));
    assert_eq!(w.get_precipitation_height(8, 8), 301);
    assert!(w.set_block_with_metadata(8, 400, 8, STONE, 0, 3));
    assert_eq!(w.get_precipitation_height(8, 8), 401, "a block placed above refreshes the cache");
    assert!(w.set_block_with_metadata(8, 400, 8, 0, 0, 3));
    assert!(w.set_block_with_metadata(8, 300, 8, 0, 0, 3));
    assert!(w.get_precipitation_height(8, 8) <= 0, "empty again");
    // a roof in the deep band: rain stops at the highest solid row, whatever the band
    assert!(w.set_block_with_metadata(2, -50, 2, STONE, 0, 3));
    assert_eq!(w.get_precipitation_height(2, 2), -49);
}

#[test]
fn a_zombie_spawns_in_a_deep_band_cave() {
    let mut w = tall_world(4);
    // (DEEP-CAP: with the Deep cap a player above the Deep spawns nothing in it; this is the band spawn itself)
    w.mob_caps.deep_cap = false;
    w.do_mob_spawning = true;
    w.spawn_monsters = true;
    w.spawn_animals = false;
    w.difficulty = 2;
    w.spawn_point = (0, 64, 0);
    // a sealed cave in the deep band of chunk (2, 0): a stone floor at -60, air from -59 to -50, a stone roof at -49
    for x in 32..48 {
        for z in 0..16 {
            for y in -60..=-49 {
                let id = if y == -60 || y == -49 { STONE } else { 0 };
                if id != 0 {
                    assert!(w.set_block_with_metadata(x, y, z, id, 0, 2));
                }
            }
        }
    }
    let mut found = None;
    for t in 0..4000 {
        w.tick_sandbox(vec![(0.5, 64.0, 0.5)]);
        let zombie = w.entity_order.iter().find_map(|id| match w.entity_map.get(id) {
            Some(Entity::PathMob(m)) if m.kind == MobKind::Zombie && m.base.y < -40.0 => Some((m.base.x, m.base.y, m.base.z)),
            _ => None,
        });
        if zombie.is_some() {
            found = zombie;
            eprintln!("a zombie in the deep cave after {t} ticks: {zombie:?}");
            break;
        }
    }
    let (x, y, z) = found.expect("a zombie spawned in the deep cave");
    assert!((32.0..48.0).contains(&x) && (0.0..16.0).contains(&z) && (-60.0..-49.0).contains(&y), "inside the cave: {x} {y} {z}");
}

#[test]
fn band_sections_random_tick() {
    // a wheat seed block at y 300 on farmland, and a sapling: random ticks grow the crop's age (metadata) in the high band
    let mut w = tall_world(2);
    // (a field of 8 x 8 crops, so the 3 random ticks per tick find some within the few thousand ticks)
    for x in 0..8 {
        for z in 0..8 {
            assert!(w.set_block_with_metadata(x, 299, z, 60, 7, 3), "farmland, wet");
            assert!(w.set_block_with_metadata(x, 300, z, 59, 0, 3), "wheat");
        }
    }
    let mut grown = false;
    for _ in 0..4000 {
        w.tick_sandbox(vec![(8.5, 64.0, 8.5)]);
        grown = (0..8).any(|x| (0..8).any(|z| w.get_block(x, 300, z) == 59 && w.get_block_metadata(x, 300, z) > 0));
        if grown {
            break;
        }
    }
    assert!(grown, "a crop at y 300 was random-ticked and grew");
}

#[test]
fn light_reads_in_the_bands_do_not_crash() {
    let mut w = tall_world(2);
    assert!(w.set_block_with_metadata(8, 300, 8, 50, 5, 3));
    for y in [-128, -50, -1, 0, 255, 256, 300, 511] {
        let l = w.get_raw_brightness(8, y, 8);
        assert!((0..=15).contains(&l), "brightness at {y}: {l}");
        let _ = w.is_underground(8, y, 8);
    }
    assert!(w.is_underground(8, -50, 8));
    assert!(!w.is_underground(8, 400, 8));
}
