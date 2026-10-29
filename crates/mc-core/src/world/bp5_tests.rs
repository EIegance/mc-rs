//! The backports of BP-5 (mobs and combat) on a world: animals following food (`bp_tempt`), the arrow's start velocity (`bp_arrow_momentum`), the
//! rod's pull (`bp_rod_pull`, with the bobber tests in `fishing.rs`) and the blocks a blast drops (`bp_explosion_drops`). With the set empty (a
//! world's default) every one of them is 1.6.4's.

use super::*;
use crate::chunk::Chunk;
use crate::entity::{Entity, Goal, MobKind, PlayerEntity};
use crate::item::ItemStack;
use mc_backports::{Backports, Feature};

/// A plateau of `fill` (y 0..=63) over 7 x 7 chunks, the backports `b`, animals kept, and a survival player at (8.5, 64, 8.5).
fn plateau(b: Backports, fill: u8) -> (World, PlayerEntity) {
    let mut w = World::new(true);
    let mut blocks = vec![0u8; 16 * 16 * 256];
    for bx in 0..16 {
        for bz in 0..16 {
            for y in 0..64 {
                blocks[bx << 11 | bz << 7 | y] = fill;
            }
        }
    }
    // (an entity ticks only with the 65 x 65 blocks around it loaded)
    for cx in -3..=3 {
        for cz in -3..=3 {
            w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
        }
    }
    w.backports = b;
    w.spawn_animals = true;
    w.do_mob_spawning = false;
    w.spawn_point = (8, 63, 8);
    let mut p = w.new_server_player("t", (8, 64, 8), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, 8.5, 64.0, 8.5, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    (w, p)
}

fn join(w: &mut World, p: PlayerEntity) -> u64 {
    let id = w.add_player_entity(Entity::Player(Box::new(p)));
    w.player_ids.push(id);
    id
}

fn hold(w: &mut World, player: u64, item: Option<i32>) {
    let Some(Entity::Player(p)) = w.entity_map.get_mut(&player) else { panic!("the player") };
    let sel = p.selected_slot as usize;
    p.inventory.items[sel] = item.map(|i| ItemStack::new(i, 1, 0));
}

fn place(w: &mut World, player: u64, x: f64, z: f64) {
    let Some(Entity::Player(p)) = w.entity_map.get_mut(&player) else { panic!("the player") };
    p.base.set_position(x, 64.0, z);
}

fn animal(w: &mut World, kind: MobKind, x: f64, z: f64) -> u64 {
    let mut m = w.new_animal(kind, x, 64.0, z);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, 64.0, z, 0.0, 0.0);
    w.add_loaded_entity(Entity::PathMob(m));
    w.next_entity_id
}

fn tick(w: &mut World, id: u64, n: usize) {
    for _ in 0..n {
        w.tick_entity_with_player_tick(id, &mut |_, _| {});
    }
}

/// The player the animal's tempt goal follows, if one is running.
fn follows(w: &World, id: u64) -> Option<u64> {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m.goals.goals.iter().find_map(|(_, g)| match g {
            Goal::Tempt { active: true, player, .. } => *player,
            _ => None,
        }),
        _ => panic!("a mob"),
    }
}

const WHEAT: i32 = 296;

#[test]
fn a_cow_follows_wheat_again_at_once_when_the_player_comes_back() {
    let (mut w, p) = plateau(Backports::all(), 1);
    let pid = join(&mut w, p);
    let cow = animal(&mut w, MobKind::Cow, 2.5, 8.5);
    hold(&mut w, pid, Some(WHEAT));
    tick(&mut w, cow, 12);
    assert_eq!(follows(&w, cow), Some(pid), "it follows the wheat");
    // out of reach (more than 10 blocks): the goal ends
    place(&mut w, pid, 28.5, 8.5);
    tick(&mut w, cow, 3);
    assert_eq!(follows(&w, cow), None, "out of range");
    // back within 10 blocks: modern has no pause, it follows within the selector's check interval of 3 ticks
    place(&mut w, pid, 8.5, 8.5);
    tick(&mut w, cow, 4);
    assert_eq!(follows(&w, cow), Some(pid), "re-acquired without a pause");
    // the same for the item put away for a moment
    hold(&mut w, pid, None);
    tick(&mut w, cow, 3);
    assert_eq!(follows(&w, cow), None);
    hold(&mut w, pid, Some(WHEAT));
    tick(&mut w, cow, 4);
    assert_eq!(follows(&w, cow), Some(pid));
}

#[test]
fn off_the_cow_waits_out_1_6_4s_pause() {
    let (mut w, p) = plateau(Backports::none(), 1);
    let pid = join(&mut w, p);
    let cow = animal(&mut w, MobKind::Cow, 2.5, 8.5);
    hold(&mut w, pid, Some(WHEAT));
    tick(&mut w, cow, 12);
    assert_eq!(follows(&w, cow), Some(pid));
    place(&mut w, pid, 28.5, 8.5);
    tick(&mut w, cow, 3);
    assert_eq!(follows(&w, cow), None);
    place(&mut w, pid, 8.5, 8.5);
    tick(&mut w, cow, 30);
    assert_eq!(follows(&w, cow), None, "100 ticks of delay, counted at the selector's pace");
}

#[test]
fn the_nearest_player_holding_the_food_is_followed_not_the_nearest_player() {
    for (b, want_far) in [(Backports::all(), true), (Backports::none(), false)] {
        let (mut w, p) = plateau(b, 1);
        let near = join(&mut w, p);
        let far = {
            let mut q = w.new_server_player("far", (8, 64, 8), 0, 0);
            World::set_position_and_angles(&mut q.base, &mut q.living, 9.5, 64.0, 8.5, 0.0, 0.0);
            join(&mut w, q)
        };
        place(&mut w, near, 4.5, 8.5);
        place(&mut w, far, 9.5, 8.5);
        let cow = animal(&mut w, MobKind::Cow, 3.5, 8.5);
        hold(&mut w, near, None);
        hold(&mut w, far, Some(WHEAT));
        tick(&mut w, cow, 12);
        assert_eq!(follows(&w, cow), want_far.then_some(far), "{b:?}");
    }
}

#[test]
fn the_wider_food_lists_and_the_horses_goals_come_with_the_switch() {
    let (mut w, p) = plateau(Backports::all(), 1);
    let pid = join(&mut w, p);
    // a chicken follows melon seeds, a pig a potato, a horse a golden carrot; a cow does not follow seeds
    for (kind, item, want) in [
        (MobKind::Chicken, 362, true),
        (MobKind::Chicken, 361, true),
        (MobKind::Chicken, 295, true),
        (MobKind::Pig, 392, true),
        (MobKind::Pig, 391, true),
        (MobKind::Horse, 396, true),
        (MobKind::Horse, 322, true),
        (MobKind::Cow, 295, false),
        (MobKind::Horse, WHEAT, false),
    ] {
        hold(&mut w, pid, Some(item));
        let id = animal(&mut w, kind, 4.5, 8.5);
        tick(&mut w, id, 12);
        assert_eq!(follows(&w, id).is_some(), want, "{kind:?} with item {item}");
        w.remove_entity_now(id);
    }
    // 1.6.4: seeds only for the chicken, carrots for the pig, nothing for the horse
    let (mut w, p) = plateau(Backports::none(), 1);
    let pid = join(&mut w, p);
    for (kind, item, want) in [(MobKind::Chicken, 362, false), (MobKind::Chicken, 295, true), (MobKind::Pig, 392, false), (MobKind::Pig, 391, true), (MobKind::Horse, 396, false)] {
        hold(&mut w, pid, Some(item));
        let id = animal(&mut w, kind, 4.5, 8.5);
        tick(&mut w, id, 12);
        assert_eq!(follows(&w, id).is_some(), want, "1.6.4 {kind:?} with item {item}");
        w.remove_entity_now(id);
    }
}

#[test]
fn a_tempt_with_no_player_in_the_world_does_nothing() {
    let (mut w, _p) = plateau(Backports::all(), 1);
    let cow = animal(&mut w, MobKind::Cow, 2.5, 8.5);
    tick(&mut w, cow, 10);
    assert_eq!(follows(&w, cow), None);
}

#[test]
fn a_shot_arrow_keeps_the_shooters_movement_only_with_the_switch_on() {
    let shoot = |b: Backports, moved: (f64, f64, f64), ground: bool| {
        let (mut w, mut p) = plateau(b, 1);
        p.base.on_ground = ground;
        p.base.prev_x = p.base.x - moved.0;
        p.base.prev_y = p.base.y - moved.1;
        p.base.prev_z = p.base.z - moved.2;
        let a = w.new_shot_arrow(&p, 2.0);
        (a.base.velocity_x, a.base.velocity_y, a.base.velocity_z)
    };
    let off = shoot(Backports::none(), (0.0, 0.0, 0.0), true);
    // the same shot (the arrow's own Random draws the same spread) for a shooter that ran 0.2 blocks in the tick
    let off_moving = shoot(Backports::none(), (0.2, 0.3, -0.1), false);
    assert_eq!((off.0.to_bits(), off.1.to_bits(), off.2.to_bits()), (off_moving.0.to_bits(), off_moving.1.to_bits(), off_moving.2.to_bits()), "1.6.4: the shooter's movement is ignored");
    let on = shoot(Backports::all(), (0.2, 0.3, -0.1), false);
    assert!((on.0 - off.0 - 0.2).abs() < 1e-12 && (on.1 - off.1 - 0.3).abs() < 1e-12 && (on.2 - off.2 + 0.1).abs() < 1e-12, "{on:?} {off:?}");
    // on the ground the vertical part is left out
    let grounded = shoot(Backports::all(), (0.2, 0.3, -0.1), true);
    assert!((grounded.1 - off.1).abs() < 1e-12 && (grounded.0 - off.0 - 0.2).abs() < 1e-12);
    // a shooter who runs forward (yaw 0 is +z) makes the arrow faster, which the hit's ceil(speed * damage) turns into more damage
    let fwd = shoot(Backports::all(), (0.0, 0.0, 0.28), true);
    let speed = |v: (f64, f64, f64)| (v.0 * v.0 + v.1 * v.1 + v.2 * v.2).sqrt();
    assert!(speed(fwd) > speed(off) + 0.27);
    assert!(crate::math_helper::ceil_d(speed(fwd) * 2.0) >= crate::math_helper::ceil_d(speed(off) * 2.0), "the damage (ceil(speed * 2)) does not fall");
    // a teleport is no movement
    let tp = shoot(Backports::all(), (50.0, 0.0, 0.0), true);
    assert_eq!(tp.0.to_bits(), off.0.to_bits());
    // another switch alone adds nothing
    let other = shoot(Backports::none().with(Feature::Tempt, true), (0.2, 0.3, -0.1), false);
    assert_eq!(other.0.to_bits(), off.0.to_bits());
}

/// Dirt (3) drops one dirt (3); a primed TNT at the top of a dirt plateau blows a crater: the items dropped vs the blocks lost.
fn crater(b: Backports, source: Option<u64>, tnt: bool) -> (usize, usize) {
    let (mut w, _p) = plateau(b, 3);
    let count = |w: &mut World| (0..16).flat_map(|x| (0..16).flat_map(move |z| (50..64).map(move |y| (x, y, z)))).filter(|&(x, y, z)| w.get_block(x, y, z) == 3).count();
    let before = count(&mut w);
    if tnt {
        let mut t = crate::entity::PrimedTntEntity::new(8.5, 64.5, 8.5);
        t.fuse = 0;
        t.base.velocity_y = 0.0;
        w.tnt_tick(&mut t);
        assert!(t.base.removed, "the fuse ran out");
    } else {
        w.explode(source, 8.5, 64.5, 8.5, 4.0);
    }
    let lost = before - count(&mut w);
    let dropped: usize = w.entity_map.values().map(|e| if let Entity::Item(i) = e { i.stack.size as usize } else { 0 }).sum();
    (lost, dropped)
}

#[test]
fn tnt_drops_every_block_with_the_switch_on_and_one_in_four_with_it_off() {
    let (lost, dropped) = crater(Backports::all(), None, true);
    assert!(lost > 40, "a crater ({lost})");
    assert_eq!(dropped, lost, "every destroyed block dropped");
    let (lost, dropped) = crater(Backports::none(), None, true);
    assert!(lost > 40);
    assert!(dropped < lost * 6 / 10, "1.6.4: about one in four ({dropped} of {lost})");
    assert!(dropped > 0, "(a quarter of them is not none)");
}

#[test]
fn other_blasts_stay_as_in_1_6_4_and_the_flag_is_used_up_by_one_explosion() {
    // a blast with no TNT, minecart or creeper behind it (a ghast, a wither, a bed, an end crystal)
    let (lost, dropped) = crater(Backports::all(), None, false);
    assert!(lost > 40);
    assert!(dropped < lost * 6 / 10, "{dropped} of {lost}");
    // the flag a source sets is taken by the next explosion only
    let (mut w, _p) = plateau(Backports::all(), 3);
    w.explosion_drop_all_next = true;
    w.explode(None, 8.5, 64.5, 8.5, 4.0);
    assert!(!w.explosion_drop_all_next, "taken");
    // the switch off: the TNT's flag stays false
    let (mut w, _p) = plateau(Backports::none(), 3);
    let mut t = crate::entity::PrimedTntEntity::new(8.5, 64.5, 8.5);
    t.fuse = 0;
    w.tnt_tick(&mut t);
    assert!(!w.explosion_drop_all_next);
}

/// Reels in a bobber hooked to `victim` (placed 5 blocks east of the thrower): the victim's velocity change and whether the tracker will send it.
fn reel(b: Backports, victim: impl FnOnce(&mut World) -> u64) -> ((f64, f64, f64), bool, f64) {
    let (mut w, mut thrower) = plateau(b, 1);
    let vid = victim(&mut w);
    let mut bob = w.new_bobber_by(&thrower);
    let (vx, vy, vz) = {
        let base = w.entity_map[&vid].base();
        (base.x, base.y, base.z)
    };
    bob.base.set_position(vx, vy, vz);
    bob.hooked_entity = Some(vid);
    let (dx, dy, dz) = (thrower.base.x - vx, thrower.base.y - vy, thrower.base.z - vz);
    let d = crate::math_helper::sqrt_d(dx * dx + dy * dy + dz * dz) as f64;
    let lift = crate::math_helper::sqrt_d(d) as f64 * 0.08;
    let wear = w.bobber_retrieve(&mut bob, &mut thrower);
    assert_eq!(wear, 3, "a hooked entity wears the rod by 3");
    let e = w.entity_map[&vid].base();
    ((e.velocity_x - dx * 0.1, e.velocity_y - dy * 0.1, e.velocity_z - dz * 0.1), e.damaged, lift)
}

fn a_player_at(w: &mut World, x: f64) -> u64 {
    let mut q = w.new_server_player("victim", (8, 64, 8), 0, 0);
    World::set_position_and_angles(&mut q.base, &mut q.living, x, 64.0, 8.5, 0.0, 0.0);
    q.base.damaged = false;
    q.base.velocity_x = 0.0;
    q.base.velocity_y = 0.0;
    q.base.velocity_z = 0.0;
    join(w, q)
}

#[test]
fn reeling_in_pulls_a_hooked_player_by_a_tenth_and_sends_it() {
    let ((rx, ry, rz), sent, lift) = reel(Backports::all(), |w| a_player_at(w, 13.5));
    assert!(rx.abs() < 1e-12 && ry.abs() < 1e-12 && rz.abs() < 1e-12, "modern: exactly (thrower - hook) * 0.1, no lift ({rx} {ry} {rz})");
    assert!(sent, "the player's client gets the velocity (packet 28)");
    assert!(lift > 0.0);
    // 1.6.4: the lift on y, and a player's velocity is never sent
    let ((rx, ry, rz), sent, lift) = reel(Backports::none(), |w| a_player_at(w, 13.5));
    assert!(rx.abs() < 1e-12 && rz.abs() < 1e-12 && (ry - lift).abs() < 1e-12);
    assert!(!sent);
}

#[test]
fn reeling_in_pulls_a_hooked_animal_in_both_modes() {
    for b in [Backports::all(), Backports::none()] {
        let (rx, _, rz) = reel(b, |w| animal(w, MobKind::Cow, 13.5, 8.5)).0;
        assert!(rx.abs() < 1e-12 && rz.abs() < 1e-12, "{b:?}");
    }
    let (_, _, lift) = reel(Backports::none(), |w| animal(w, MobKind::Cow, 13.5, 8.5));
    let (_, ry, _) = reel(Backports::none(), |w| animal(w, MobKind::Cow, 13.5, 8.5)).0;
    assert!((ry - lift).abs() < 1e-12, "1.6.4's lift");
}

#[test]
fn a_hook_that_lost_its_target_pulls_nothing() {
    let (mut w, mut thrower) = plateau(Backports::all(), 1);
    let mut bob = w.new_bobber_by(&thrower);
    bob.hooked_entity = Some(9999);
    assert_eq!(w.bobber_retrieve(&mut bob, &mut thrower), 3);
    assert!(bob.base.removed && thrower.fish_hook.is_none());
}
