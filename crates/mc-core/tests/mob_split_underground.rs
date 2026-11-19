//! The extension mob-cap split (`mob-cap-split-monsters`, PT9-SPAWN): a position is underground exactly when its block's sky light is 0,
//! surface otherwise (not "no sky above the feet"). Synthetic superflat worlds: the ground is at y 0..3, air from y 4 up.

use mc_core::entity::{Entity, MobKind};
use mc_core::server;
use mc_core::world::{LightType, World};

const STONE: i32 = 1;
const LOG: i32 = 17;
const LEAVES: i32 = 18;
const PLANKS: i32 = 5;
const AIR: i32 = 0;

/// Feet height of a standing mob on the superflat ground.
const FEET: i32 = 4;

/// The superflat world with every chunk the tests touch loaded, and their 17-block light neighbourhood (the light engine only
/// updates where the area is loaded: `is_area_loaded`, vanilla's `isAreaLoaded`).
fn flat_world() -> World {
    let mut w = server::start_flat(42, "", false).world;
    for cx in -2..=8 {
        for cz in -2..=2 {
            w.load_chunk(cx, cz);
        }
    }
    w
}

/// Fills the inclusive box `xs` x `ys` x `zs` with block `id` (metadata 0, flags 2).
fn fill(w: &mut World, xs: (i32, i32), ys: (i32, i32), zs: (i32, i32), id: i32) {
    for x in xs.0..=xs.1 {
        for y in ys.0..=ys.1 {
            for z in zs.0..=zs.1 {
                w.set_block_with_metadata(x, y, z, id, 0, 2);
            }
        }
    }
}

/// Open field at `x0` (feet at FEET): the open-sky test point.
fn open_field(w: &mut World, x0: i32) -> (i32, i32, i32) {
    let _ = w;
    (x0, FEET, 0)
}

/// A tree: a log trunk, a 5x5 leaf canopy 3 blocks above the feet block (y 8) with a 3x3 cap (y 9). Feet point next to the trunk.
fn tree(w: &mut World, x0: i32) -> (i32, i32, i32) {
    fill(w, (x0, x0), (FEET, FEET + 3), (0, 0), LOG);
    fill(w, (x0 - 2, x0 + 2), (FEET + 4, FEET + 4), (-2, 2), LEAVES);
    fill(w, (x0 - 1, x0 + 1), (FEET + 5, FEET + 5), (-1, 1), LEAVES);
    (x0 + 1, FEET, 0)
}

/// A floating 5x5 stone platform 3 blocks above the feet block; the point is under its centre.
fn platform(w: &mut World, x0: i32) -> (i32, i32, i32) {
    fill(w, (x0 - 2, x0 + 2), (FEET + 3, FEET + 3), (-2, 2), STONE);
    (x0, FEET, 0)
}

/// A closed 5x5 wooden room (floor, four walls, roof) on the ground; the point is inside, on its floor.
fn room(w: &mut World, x0: i32) -> (i32, i32, i32) {
    let (floor_y, roof_y) = (FEET + 6, FEET + 10);
    fill(w, (x0 - 2, x0 + 2), (floor_y, floor_y), (-2, 2), PLANKS);
    fill(w, (x0 - 2, x0 + 2), (floor_y + 1, roof_y - 1), (-2, 2), AIR);
    for y in floor_y + 1..roof_y {
        for x in x0 - 2..=x0 + 2 {
            for z in -2..=2 {
                if x == x0 - 2 || x == x0 + 2 || z == -2 || z == 2 {
                    w.set_block_with_metadata(x, y, z, PLANKS, 0, 2);
                }
            }
        }
    }
    fill(w, (x0 - 2, x0 + 2), (roof_y, roof_y), (-2, 2), PLANKS);
    (x0, floor_y + 1, 0)
}

/// A sealed cave: a 5x5x5 stone block with a 3x3x3 air pocket in its middle, no opening to the sky or the ground.
fn cave(w: &mut World, x0: i32) -> (i32, i32, i32) {
    let base = FEET + 10;
    fill(w, (x0 - 2, x0 + 2), (base, base + 4), (-2, 2), STONE);
    fill(w, (x0 - 1, x0 + 1), (base + 1, base + 3), (-1, 1), AIR);
    (x0, base + 1, 0)
}

#[test]
fn an_open_field_is_surface() {
    let mut w = flat_world();
    let (x, y, z) = open_field(&mut w, 0);
    assert!(w.get_light(LightType::Sky, x, y, z) > 0);
    assert!(!w.is_underground(x, y, z));
}

#[test]
fn under_a_tree_canopy_is_surface() {
    let mut w = flat_world();
    let (x, y, z) = tree(&mut w, 20);
    let light = w.get_light(LightType::Sky, x, y, z);
    assert!(light > 0, "the canopy's edge lets light in: {light}");
    assert!(!w.is_underground(x, y, z));
}

#[test]
fn under_a_floating_platform_three_blocks_up_is_surface() {
    let mut w = flat_world();
    let (x, y, z) = platform(&mut w, 40);
    let light = w.get_light(LightType::Sky, x, y, z);
    assert!(light > 0, "the open sides light the underside: {light}");
    assert!(!w.is_underground(x, y, z));
}

#[test]
fn inside_a_closed_roofed_room_is_underground() {
    let mut w = flat_world();
    let (x, y, z) = room(&mut w, 60);
    assert_eq!(w.get_light(LightType::Sky, x, y, z), 0, "a closed room has no sky light");
    assert!(w.is_underground(x, y, z));
}

#[test]
fn inside_a_sealed_cave_is_underground() {
    let mut w = flat_world();
    let (x, y, z) = cave(&mut w, 80);
    assert_eq!(w.get_light(LightType::Sky, x, y, z), 0);
    assert!(w.is_underground(x, y, z));
}

#[test]
fn the_height_limits_follow_the_world_not_the_light() {
    let mut w = flat_world();
    assert!(w.is_underground(0, -1, 0), "below the world is underground");
    assert!(!w.is_underground(0, 256, 0), "above the world is surface");
    assert!(!w.is_underground(0, 255, 0), "the top block of an open column is surface");
}

#[test]
fn the_pool_counts_use_the_sky_light_rule() {
    let mut w = flat_world();
    // three zombies in the field, two inside the closed room, one under the platform (surface), one in the cave (underground)
    let (fx, fy, fz) = open_field(&mut w, 0);
    let (rx, ry, rz) = room(&mut w, 60);
    let (px, py, pz) = platform(&mut w, 40);
    let (cx, cy, cz) = cave(&mut w, 80);
    let add = |w: &mut World, x: i32, y: i32, z: i32| {
        let m = w.new_animal(MobKind::Zombie, x as f64 + 0.5, y as f64, z as f64 + 0.5);
        assert!(w.add_entity(Entity::PathMob(Box::new(m))));
    };
    for dx in 0..3 {
        add(&mut w, fx + dx, fy, fz + 3);
    }
    add(&mut w, rx, ry, rz);
    add(&mut w, rx + 1, ry, rz);
    add(&mut w, px, py, pz + 1);
    add(&mut w, cx, cy, cz);
    assert_eq!(w.split_monster_counts(), (4, 3));
}

#[test]
fn the_default_caps_do_not_split() {
    // the extension is off: the vanilla cap is the only pool and the split test is never asked
    let w = flat_world();
    assert!(!w.mob_caps.split_monsters);
}
