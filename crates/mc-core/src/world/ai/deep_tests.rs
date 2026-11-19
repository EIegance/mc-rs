//! DEEP-PATHING: the navigation below y 0. Java's `(int) y` truncates toward zero, so a mob standing at y -50.0 read its own row as -49 (the
//! `(int)(minY + 0.5)` of `getPathableYPos`), one above every node of its path, and never advanced along one. In a world with rows below 0 the
//! navigation floors; in vanilla bounds it keeps the truncation.
use super::*;
use crate::chunk::Chunk;
use crate::entity::{Entity, MobKind};

/// A stone floor at `floor` over x, z -16..48 with a chasm across it (x 9..=11, z up to 9: no floor, so no node; the line of sight stays clear, a
/// mob must see the player to hunt him), a roof 6 above the floor (no sky: nothing burns), the player at (`px`, floor + 1, 2.5) and a mob of
/// `kind` at (2.5, floor + 1, 2.5): the way round the chasm leads through z 10. In a deep world the bounds are `TALL`; with `deep` off the
/// same scene sits at vanilla height (`floor` 43).
fn scene(deep: bool, floor: i32, kind: MobKind, px: f64) -> (World, u64, u64) {
    let mut w = World::new(true);
    if deep {
        w.set_bounds(mc_worldgen_config::WorldBounds::TALL);
    }
    for cx in -5..=5 {
        for cz in -5..=5 {
            w.insert_chunk(Chunk::empty(cx, cz));
        }
    }
    for x in -16..48 {
        for z in -16..48 {
            if !((9..=11).contains(&x) && z <= 9) {
                w.set_block_with_metadata(x, floor, z, 1, 0, 2);
            }
            w.set_block_with_metadata(x, floor + 6, z, 1, 0, 2);
        }
    }
    let feet = (floor + 1) as f64;
    let mut p = w.new_server_player("deep", (0, floor + 1, 0), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, px, feet, 2.5, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    let pid = w.add_player_entity(Entity::Player(Box::new(p)));
    w.player_ids.push(pid);
    let mut m = w.new_animal(kind, 2.5, feet, 2.5);
    World::set_position_and_angles(&mut m.base, &mut m.living, 2.5, feet, 2.5, 0.0, 0.0);
    m.base.on_ground = true;
    let mid = w.add_entity_id(Entity::PathMob(Box::new(m))).expect("the chunk is loaded");
    (w, pid, mid)
}

/// The least horizontal distance between the mob and the player over `ticks` ticks (the mob may leave the world: a creeper blows up).
fn closest(deep: bool, floor: i32, kind: MobKind, px: f64, ticks: usize) -> f64 {
    let (mut w, pid, mid) = scene(deep, floor, kind, px);
    let mut best = f64::MAX;
    for _ in 0..ticks {
        w.tick_entities();
        let (Some(m), Some(p)) = (w.entity_map.get(&mid), w.entity_map.get(&pid)) else { break };
        let (m, p) = (m.base(), p.base());
        best = best.min(((m.x - p.x).powi(2) + (m.z - p.z).powi(2)).sqrt());
    }
    best
}

#[test]
fn a_zombie_walks_round_a_chasm_to_the_player_in_the_deep() {
    let d = closest(true, -61, MobKind::Zombie, 26.5, 700);
    assert!(d < 2.5, "a zombie at y -60 reaches the player (closest {d:.2})");
}

#[test]
fn a_zombie_does_the_same_at_vanilla_height() {
    // (the control: the scene itself works)
    let d = closest(false, 43, MobKind::Zombie, 26.5, 700);
    assert!(d < 2.5, "a zombie at y 44 reaches the player (closest {d:.2})");
}

#[test]
fn a_skeleton_approaches_in_the_deep() {
    let d = closest(true, -61, MobKind::Skeleton, 18.0, 300);
    assert!(d < 15.3, "a skeleton at y -60 comes within its 15 block range, starting at 15.5 (closest {d:.2})");
}

#[test]
fn a_creeper_approaches_in_the_deep() {
    let d = closest(true, -61, MobKind::Creeper, 16.5, 700);
    assert!(d < 4.0, "a creeper at y -60 reaches the player (closest {d:.2})");
}

#[test]
fn the_navigation_reads_the_row_of_a_mob_on_the_floor_below_zero() {
    for (deep, floor) in [(true, -61), (true, -1), (true, 43), (false, 43)] {
        let (mut w, _pid, mid) = scene(deep, floor, MobKind::Zombie, 26.5);
        let Some(Entity::PathMob(m)) = w.entity_map.get(&mid) else { panic!("a mob") };
        let (e, l) = (m.base.clone(), m.living.clone());
        let nav = Navigation::new();
        assert_eq!(w.nav_surface_y(&e, &l, &nav), floor + 1, "its row (deep {deep}, floor {floor})");
        assert_eq!(w.path_trunc(e.shape.min_y + 0.5), floor + 1);
    }
    // the truncation stays the vanilla one in vanilla bounds, and floors where rows reach below 0
    let (w, ..) = scene(false, 43, MobKind::Zombie, 26.5);
    assert_eq!(w.path_trunc(-0.5), 0);
    let (w, ..) = scene(true, -61, MobKind::Zombie, 26.5);
    assert_eq!(w.path_trunc(-0.5), -1);
    assert_eq!(w.path_trunc(-49.5), -50);
    assert_eq!(w.path_trunc(12.9), 12);
}
