//! DORMANT-MOBS: the dormant mob (`world/dormant.rs`) and the crowd push cap. A sealed pen of zombies behind a slit, the player far outside:
//! the stuck mobs go to sleep; every wake trigger wakes them (a block change in the area, the opened wall, a player or a moved target, damage,
//! fire); an open pen empties; despawn, damage and burning still happen while asleep; with the switches off the world is the vanilla one,
//! tick for tick; nothing crashes when the target leaves or the chunks go.
use super::dormant::{CRAM_KEEP, SLOW_MASK};
use super::*;
use crate::chunk::{Chunk, Section};
use crate::entity::{Entity, MobKind};

fn put(c: &mut Chunk, x: i32, y: i32, z: i32, id: i32) {
    let s = c.sections[(y >> 4) as usize].get_or_insert_with(|| Box::new(Section::new((y >> 4) << 4, true)));
    s.set_block(x, y & 15, z, id);
}

/// Stone up to y 60 over chunks -5..=5 (a path search reaches 56 blocks).
fn flat() -> World {
    let mut w = World::new(true);
    for cx in -5..=5 {
        for cz in -5..=5 {
            let mut c = Chunk::empty(cx, cz);
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..=60 {
                        put(&mut c, x, y, z, 1);
                    }
                }
            }
            w.insert_chunk(c);
        }
    }
    w.difficulty = 2;
    w
}

/// The pen: interior x, z in 0..=2, y 61..=63 (floor y 60), walls on the ring, a roof at y 64, a slit in the west wall at y 62 (eye level).
fn build_pen(w: &mut World) {
    for x in -1..=3 {
        for z in -1..=3 {
            for y in 61..=64 {
                let wall = x == -1 || x == 3 || z == -1 || z == 3;
                let slit = x == -1 && y == 62 && (0..=2).contains(&z);
                if y == 64 || (wall && !slit) {
                    w.set_block_with_metadata(x, y, z, 1, 0, 3);
                }
            }
        }
    }
}

/// Where zombie `i` starts: the pen's 3 x 3 cells in turn, each lap a little off the last (zombies at one spot do not push each other).
fn spot(i: usize) -> (f64, f64) {
    (0.4 + (i % 3) as f64 * 0.9 + (i / 9) as f64 * 0.07, 0.4 + ((i / 3) % 3) as f64 * 0.9 + (i / 9) as f64 * 0.05)
}

/// `n` zombies in the pen, the player at (`px`, 61, 1.5) in the world (a player entity and a `players` position).
fn pen(n: usize, px: f64, perf: MobPerf) -> (World, u64) {
    let mut w = flat();
    build_pen(&mut w);
    w.set_mob_perf(perf);
    for i in 0..n {
        let (x, z) = spot(i);
        let mut m = w.new_animal(MobKind::Zombie, x, 61.0, z);
        World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
        w.add_loaded_entity(Entity::PathMob(Box::new(m)));
    }
    let mut p = w.new_server_player("p", (0, 61, 0), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, px, 61.0, 1.5, -90.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    let pid = w.add_player_entity(Entity::Player(Box::new(p)));
    w.player_ids.push(pid);
    w.players = vec![(px, 61.0, 1.5)];
    (w, pid)
}

fn tick(w: &mut World, n: usize) {
    for _ in 0..n {
        w.tick_entities();
    }
}

fn mobs(w: &World) -> Vec<u64> {
    let mut v: Vec<u64> = w.entity_map.iter().filter(|(_, e)| matches!(e, Entity::PathMob(_))).map(|(id, _)| *id).collect();
    v.sort_unstable();
    v
}

fn asleep(w: &World) -> Vec<u64> {
    mobs(w).into_iter().filter(|id| matches!(&w.entity_map[id], Entity::PathMob(m) if m.mob.dorm.asleep)).collect()
}

fn mob(w: &World, id: u64) -> &crate::entity::PathMob {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m,
        _ => panic!("a mob"),
    }
}

/// Ticks until at least `want` mobs sleep (at most `max` ticks); returns the ticks used.
fn until_asleep(w: &mut World, want: usize, max: usize) -> usize {
    for t in 0..max {
        if asleep(w).len() >= want {
            return t;
        }
        w.tick_entities();
    }
    panic!("only {} asleep after {max} ticks ({:?}), {} targeted", asleep(w).len(), w.mob_perf_stats, mobs(w).iter().filter(|&&i| mob(w, i).mob.attack_target.is_some()).count());
}

/// The state a player can see, per mob and tick, bit for bit.
fn digest(w: &World) -> Vec<u64> {
    let mut v = Vec::new();
    for id in mobs(w) {
        let m = mob(w, id);
        let b = &m.base;
        for f in [b.x, b.y, b.z, b.velocity_x, b.velocity_y, b.velocity_z, b.yaw as f64, m.living.head_yaw as f64, m.living.health as f64] {
            v.push(f.to_bits());
        }
        v.push(m.mob.attack_target.unwrap_or(0));
    }
    v
}

#[test]
fn crammed_zombies_with_no_path_go_to_sleep() {
    let (mut w, _) = pen(40, -14.0, MobPerf::ON);
    let t = until_asleep(&mut w, 3, 400);
    assert!(t < 400);
    tick(&mut w, 100);
    let n = asleep(&w).len();
    assert!(n >= 3, "{n} asleep, stats {:?}", w.mob_perf_stats);
    assert!(w.mob_perf_stats.asleep_ticks > 100, "{:?}", w.mob_perf_stats);
    // an asleep mob has a target, is crammed and stands on the ground
    for id in asleep(&w) {
        let m = mob(&w, id);
        assert!(m.mob.attack_target.is_some() && m.mob.crowd >= CRAM_KEEP && m.base.on_ground);
    }
}

#[test]
fn a_mob_alone_or_near_a_player_does_not_sleep() {
    // one zombie: not crammed
    let (mut w, _) = pen(1, -14.0, MobPerf::ON);
    tick(&mut w, 300);
    assert!(asleep(&w).is_empty());
    // twelve, but the player is 6 blocks from the pen (inside the wake radius)
    let (mut w, _) = pen(40, -6.0, MobPerf::ON);
    tick(&mut w, 300);
    assert!(asleep(&w).is_empty(), "{} asleep with a player inside the radius", asleep(&w).len());
    // a skeleton never sleeps (it shoots without a path)
    let (mut w, _) = pen(40, -14.0, MobPerf::ON);
    for id in mobs(&w) {
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
            m.kind = MobKind::Skeleton;
        }
    }
    tick(&mut w, 300);
    assert!(asleep(&w).is_empty());
}

/// Asleep mobs, then `act`, then the ticks until the sleeps are ended by a wake condition (the re-check is turned off by the caller); returns that
/// tick count.
fn wakes_within(w: &mut World, within: usize, act: impl FnOnce(&mut World)) -> usize {
    let sleepers = asleep(w).len();
    assert!(sleepers > 0);
    let w0 = w.mob_perf_stats.wakes;
    act(w);
    for t in 1..=within {
        w.tick_entities();
        if w.mob_perf_stats.wakes - w0 >= sleepers as u64 {
            return t;
        }
    }
    panic!("{} of {sleepers} woke in {within} ticks after the change", w.mob_perf_stats.wakes - w0);
}

/// A pen whose mobs sleep and do not re-check for a long time.
fn sleeping_pen() -> (World, u64) {
    let (mut w, pid) = pen(40, -14.0, MobPerf::ON);
    w.dormant_recheck = 1_000_000;
    until_asleep(&mut w, 3, 400);
    tick(&mut w, 40);
    (w, pid)
}

#[test]
fn a_block_change_in_the_area_wakes_them_at_once() {
    let (mut w, _) = sleeping_pen();
    // a block placed far from the pen but in a section the search read: the content stamp changes
    let t = wakes_within(&mut w, 5, |w| {
        w.set_block_with_metadata(10, 61, 10, 1, 0, 3);
    });
    assert!(t <= SLOW_MASK as usize + 1, "woke after {t} ticks");
}

#[test]
fn an_edit_in_another_section_does_not_wake_them() {
    // the same pen twice (the world is deterministic): one edit in a section the search never read (far above the pen), one in a section it read;
    // the first wakes only the sleepers the crowd's own jostling wakes anyway, the second wakes every one
    fn run(edit: impl FnOnce(&mut World)) -> (usize, u64) {
        let (mut w, _) = sleeping_pen();
        let (n, w0) = (asleep(&w).len(), w.mob_perf_stats.wakes);
        edit(&mut w);
        tick(&mut w, 5);
        (n, w.mob_perf_stats.wakes - w0)
    }
    let (n_far, woke_far) = run(|w| {
        w.set_block_with_metadata(1, 200, 1, 1, 0, 3);
    });
    let (n_near, woke_near) = run(|w| {
        w.set_block_with_metadata(10, 61, 10, 1, 0, 3);
    });
    assert_eq!(n_far, n_near, "the same pen");
    assert!(woke_near >= n_near as u64, "{woke_near} woke of {n_near} after a change in a section the search read");
    assert!(woke_far < woke_near, "{woke_far} woke after a change outside the search's sections, {woke_near} after one inside");
}

#[test]
fn an_opened_pen_empties_and_the_mobs_chase() {
    let (mut w, _) = sleeping_pen();
    let t = wakes_within(&mut w, 8, |w| {
        for z in 0..=2 {
            for y in 61..=62 {
                w.set_block_with_metadata(-1, y, z, 0, 0, 3);
            }
        }
    });
    assert!(t <= 5, "woke after {t} ticks");
    tick(&mut w, 120);
    let out = mobs(&w).iter().filter(|&&id| mob(&w, id).base.x < -1.5).count();
    assert!(out >= 15, "{out} of 40 left the opened pen in 120 ticks");
    let nearer = mobs(&w).iter().filter(|&&id| mob(&w, id).base.x < -6.0).count();
    assert!(nearer >= 8, "{nearer} chasing past x -6");
}

#[test]
fn a_player_coming_close_or_a_target_that_moves_wakes_them() {
    let (mut w, pid) = sleeping_pen();
    // the player steps 3 blocks to the side: the target's cell changes
    let t = wakes_within(&mut w, 6, |w| {
        if let Some(Entity::Player(p)) = w.entity_map.get_mut(&pid) {
            p.base.z += 3.0;
        }
    });
    assert!(t <= SLOW_MASK as usize + 1, "target moved: woke after {t}");
    // and back, asleep again; then the player walks within 8 blocks
    if let Some(Entity::Player(p)) = w.entity_map.get_mut(&pid) {
        p.base.z -= 3.0;
    }
    until_asleep(&mut w, 3, 600);
    tick(&mut w, 40);
    let t = wakes_within(&mut w, 6, |w| {
        if let Some(Entity::Player(p)) = w.entity_map.get_mut(&pid) {
            p.base.x = -7.0;
        }
        w.players = vec![(-7.0, 61.0, 1.5)];
    });
    assert!(t <= SLOW_MASK as usize + 1, "player near: woke after {t}");
}

#[test]
fn damage_and_fire_wake_a_sleeper_at_once_and_still_hurt() {
    let (mut w, _) = sleeping_pen();
    let sleepers = asleep(&w);
    let (hit, burn) = (sleepers[0], *sleepers.last().unwrap());
    assert_ne!(hit, burn);
    // damage: a hit from the world (an explosion, say) lowers the health; the next tick it is awake
    let Some(Entity::PathMob(mut m)) = w.entity_map.remove(&hit) else { panic!() };
    let h0 = m.living.health;
    World::living_take_damage(&mut w, &mut m.base, &mut m.living, 2.0, false, false, None);
    assert!(m.living.health < h0);
    w.entity_map.insert(hit, Entity::PathMob(m));
    // fire: burning takes health (the base tick) and wakes
    let w_before = w.mob_perf_stats.wakes;
    let h1 = mob(&w, burn).living.health;
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&burn) {
        m.base.on_fire_timer = 200;
    }
    w.tick_entities();
    assert!(w.mob_perf_stats.wakes >= w_before + 2, "damage and fire woke {} mobs", w.mob_perf_stats.wakes - w_before);
    assert!(!mob(&w, burn).mob.dorm.asleep, "burning mob still asleep");
    tick(&mut w, 40);
    assert!(mob(&w, burn).living.health < h1, "fire still hurts: {} -> {}", h1, mob(&w, burn).living.health);
}

#[test]
fn a_sleeper_despawns_as_any_mob_does() {
    let (mut w, _) = sleeping_pen();
    let n = mobs(&w).len();
    // the nearest player (the position list `checkDespawn` reads) is 400 blocks away: every mob that is ticked is removed, asleep or not
    w.players = vec![(400.0, 61.0, 1.5)];
    tick(&mut w, 2);
    assert!(mobs(&w).len() < n, "{} of {n} mobs left, {:?}", mobs(&w).len(), w.mob_perf_stats);
    assert!(mobs(&w).is_empty(), "{} left", mobs(&w).len());
}

#[test]
fn a_target_that_disconnects_or_a_world_that_unloads_is_no_crash() {
    let (mut w, pid) = sleeping_pen();
    // the player leaves
    w.entity_map.remove(&pid);
    w.player_ids.retain(|&i| i != pid);
    w.entity_order.retain(|&i| i != pid);
    w.players.clear();
    tick(&mut w, 30);
    assert!(asleep(&w).is_empty(), "nobody to wait for");
    // the chunks go (a mob in an unloaded area is not ticked at all)
    let (mut w, _) = sleeping_pen();
    for cx in -5..=5 {
        for cz in -5..=5 {
            w.chunks.remove(&(cx, cz));
        }
    }
    tick(&mut w, 5);
}

#[test]
fn the_safety_recheck_wakes_a_sleeper_which_sleeps_again() {
    let (mut w, _) = pen(40, -14.0, MobPerf::ON);
    until_asleep(&mut w, 3, 400);
    let w0 = w.mob_perf_stats.wakes;
    tick(&mut w, 3 * super::dormant::RECHECK_TICKS as usize);
    assert!(w.mob_perf_stats.wakes > w0, "no re-check in 60 ticks");
    // and they are asleep again (the entry still says no path)
    assert!(!asleep(&w).is_empty(), "{:?}", w.mob_perf_stats);
    assert!(w.mob_perf_stats.asleep_ticks > w.mob_perf_stats.wakes * 5, "{:?}", w.mob_perf_stats);
}

#[test]
fn an_empty_world_and_empty_inventory_cases_run() {
    let mut w = flat();
    w.set_mob_perf(MobPerf::ON);
    tick(&mut w, 5);
    let (mut w, _) = pen(0, -14.0, MobPerf::ON);
    tick(&mut w, 5);
    assert_eq!(w.mob_perf_stats.asleep_ticks, 0);
}

#[test]
fn switched_off_is_the_vanilla_world_tick_for_tick() {
    // (the default of `World::new` is OFF: the same scene with the switches set to OFF explicitly, and one that never heard of them, agree bit for bit;
    // the existing mob suites run on `OFF` and prove the vanilla side)
    let (mut a, _) = pen(40, -14.0, MobPerf::OFF);
    let (mut b, _) = {
        let mut w = flat();
        build_pen(&mut w);
        for i in 0..40 {
            let (x, z) = spot(i);
            let mut m = w.new_animal(MobKind::Zombie, x, 61.0, z);
            World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
            w.add_loaded_entity(Entity::PathMob(Box::new(m)));
        }
        let mut p = w.new_server_player("p", (0, 61, 0), 0, 0);
        World::set_position_and_angles(&mut p.base, &mut p.living, -14.0, 61.0, 1.5, -90.0, 0.0);
        p.base.on_ground = true;
        p.spawn_protection_ticks = 0;
        let pid = w.add_player_entity(Entity::Player(Box::new(p)));
        w.player_ids.push(pid);
        w.players = vec![(-14.0, 61.0, 1.5)];
        (w, pid)
    };
    for t in 0..300 {
        a.tick_entities();
        b.tick_entities();
        assert_eq!(digest(&a), digest(&b), "tick {t}");
    }
    assert_eq!(a.mob_perf_stats.asleep_ticks + a.mob_perf_stats.push_skips + a.mob_perf_stats.awake_ticks, 0, "off: nothing counted");
    assert!(asleep(&a).is_empty());
    // and the switches do act: with them on the same scene diverges (a sanity check of the test itself)
    let (mut c, _) = pen(40, -14.0, MobPerf::ON);
    tick(&mut c, 300);
    assert!(c.mob_perf_stats.asleep_ticks > 0 && c.mob_perf_stats.push_skips > 0, "{:?}", c.mob_perf_stats);
}

#[test]
fn the_push_cap_keeps_the_crowd_the_same_shape_with_fewer_scans() {
    // 60 zombies in the sealed pen (a crowd of 6 to a block, the player 6.5 blocks off: no sleep, only the cap acts)
    fn run(perf: MobPerf) -> (f64, f64, MobPerfStats) {
        let (mut w, _) = pen(60, -5.0, perf);
        for _ in 0..200 {
            w.tick_entities();
        }
        let ids = mobs(&w);
        let (mut r, mut sd) = (0.0, 0.0);
        for &id in &ids {
            let b = &mob(&w, id).base;
            let d = (b.x - 1.5).hypot(b.z - 1.5);
            r += d;
            sd += d * d;
        }
        let n = ids.len() as f64;
        (r / n, (sd / n - (r / n) * (r / n)).max(0.0).sqrt(), w.mob_perf_stats)
    }
    let (r_off, s_off, st_off) = run(MobPerf::OFF);
    let (r_on, s_on, st_on) = run(MobPerf { dormant: false, push_cap: true });
    assert_eq!(st_off.push_skips + st_off.push_scans, 0);
    assert!(st_on.push_skips > st_on.push_scans / 3, "the cap skipped {} scans of {}", st_on.push_skips, st_on.push_scans + st_on.push_skips);
    assert!((r_on - r_off).abs() < 0.25 * r_off.max(0.5), "mean radius {r_off:.3} off vs {r_on:.3} on, stats {st_on:?}");
    assert!((s_on - s_off).abs() < 0.25 * s_off.max(0.3), "radius spread {s_off:.3} off vs {s_on:.3} on");
}

#[test]
fn push_period_steps() {
    assert_eq!([0u8, 7, 8, 23, 24, 255].map(super::dormant::push_period), [1, 1, 2, 2, 4, 4]);
}

/// FARM-DROPS: 12 items (a different item each: none merges) and 6 XP orbs dropped into the middle of `n` crammed zombies in the open-topped pen, the
/// player 14 blocks off (orbs are drawn to a player within 8). The state of every item and orb, bit for bit, per tick, for 60 ticks.
fn pinned_drops(n: usize, perf: MobPerf, fused: bool, fill: bool) -> Vec<Vec<u64>> {
    let (mut w, _) = pen(n, -14.0, perf);
    w.push_fused = fused;
    for x in 0..=2 {
        for z in 0..=2 {
            w.set_block_with_metadata(x, 64, z, 0, 0, 3);
        }
    }
    if fill {
        // (the crowd has been at it for a while: the crowd counts are up, the push cap is at its 4x)
        tick(&mut w, 40);
    }
    let mut ids = Vec::new();
    for k in 0..12usize {
        let (x, z) = (0.3 + (k % 4) as f64 * 0.7, 0.3 + (k / 4) as f64 * 0.9);
        let mut it = crate::entity::ItemEntity::new(x, 62.0 + (k % 3) as f64 * 0.4, z, crate::item::ItemStack::new([280, 281, 282, 287, 288, 289, 295, 296, 297, 318, 319, 320][k], 1, 0));
        it.velocity_set = true;
        it.base.velocity_x = 0.03 * (k as f64 - 5.0);
        it.base.velocity_z = 0.02 * (5.0 - k as f64);
        w.add_loaded_entity(Entity::Item(it));
        ids.push(w.next_entity_id);
    }
    for k in 0..6usize {
        let (x, z) = (0.5 + (k % 3) as f64 * 0.8, 0.6 + (k / 3) as f64 * 1.2);
        w.add_loaded_entity(Entity::XpOrb(crate::entity::XpOrbEntity::new(x, 62.5, z, 3, 77 + k as i64)));
        ids.push(w.next_entity_id);
    }
    let mut out = Vec::new();
    for _ in 0..60 {
        w.tick_entities();
        let mut row = Vec::new();
        for id in &ids {
            match w.entity_map.get(id) {
                Some(e) => {
                    let b = e.base();
                    for f in [b.x, b.y, b.z, b.velocity_x, b.velocity_y, b.velocity_z] {
                        row.push(f.to_bits());
                    }
                }
                None => row.push(u64::MAX),
            }
        }
        out.push(row);
    }
    out
}

/// Items and XP orbs in a crowd are no part of it: whatever the crowd does and whichever of the mob switches is on (the push cap, the sleeps, the
/// fused push), they fall and slide exactly as with no mob there at all (`EntityItem.canBePushed` is false; the cap multiplies only the push between
/// mobs).
#[test]
fn a_crowds_drops_move_as_if_the_crowd_were_not_there() {
    for fill in [false, true] {
        let alone = pinned_drops(0, MobPerf::OFF, true, fill);
        assert!(alone.last().unwrap().iter().any(|&v| v != u64::MAX), "the items exist");
        for (name, perf, fused) in [
            ("vanilla", MobPerf::OFF, false),
            ("fused", MobPerf::OFF, true),
            ("cap", MobPerf { dormant: false, push_cap: true }, true),
            ("dormant", MobPerf { dormant: true, push_cap: false }, true),
            ("both", MobPerf::ON, true),
        ] {
            let crowd = pinned_drops(100, perf, fused, fill);
            for (t, (a, c)) in alone.iter().zip(&crowd).enumerate() {
                assert_eq!(a, c, "{name} (filled {fill}): tick {t}: the drops differ from the drops with no mob");
            }
        }
    }
}
