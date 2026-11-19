//! VOX-GUARD fix (playtest 0.7.16, items 5-10): the night patrol leaves the gear-up post, one gear post per patrol, a guard fights back at any activity,
//! an attack wakes the guards, combat speed and range, the arm pose bit and the villagers' door sound.

use super::walk_tests::{at, dist, flat, put, run, spawn, vox_of};
use super::*;
use crate::entity::Goal;
use crate::vox_ext::types::{duty, flag};

fn phase_of(w: &World, id: u64) -> String {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m
            .goals
            .active
            .iter()
            .map(|&i| match &m.goals.goals[i].1 {
                Goal::VoxSchedule { phase, target, .. } => format!("ph{phase}->{target:?}"),
                other => format!("{:?}", other).chars().take(12).collect::<String>(),
            })
            .collect::<Vec<_>>()
            .join("|"),
        _ => "?".into(),
    }
}

fn phase_num(w: &World, id: u64) -> Option<u8> {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m.goals.active.iter().find_map(|&i| if let Goal::VoxSchedule { phase, .. } = &m.goals.goals[i].1 { Some(*phase) } else { None }),
        _ => None,
    }
}

fn gear_target(w: &World, id: u64) -> Option<(i32, i32, i32)> {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m.goals.active.iter().find_map(|&i| match &m.goals.goals[i].1 {
            Goal::VoxSchedule { phase, target, .. } if *phase == super::schedule::PHASE_GEAR => Some(*target),
            _ => None,
        }),
        _ => None,
    }
}

fn zombie_next_to(w: &mut World, x: f64, z: f64) -> u64 {
    let mut m = w.new_animal(MobKind::Zombie, x, 61.0, z);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
    m.living.equipment[4] = Some(ItemStack::new(298, 1, 0));
    w.add_loaded_entity(Entity::PathMob(m));
    w.next_entity_id
}

fn hp(w: &World, id: u64) -> f32 {
    match w.entity_map.get(&id) {
        Some(Entity::PathMob(m)) if !m.base.removed => m.living.health,
        _ => -1.0,
    }
}

fn attacker_of(w: &World, id: u64) -> Option<u64> {
    match w.entity_map.get(&id) {
        Some(Entity::PathMob(m)) => m.living.attacker,
        _ => None,
    }
}

fn living(w: &World, id: u64) -> &LivingBase {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => &m.living,
        _ => panic!("a mob"),
    }
}

/// A vanilla village record around the origin (the villagers' `village` is found from it), beside the VOX one.
fn arena_village(w: &mut World) {
    let a = w.villages.new_village();
    w.villages.list.push(a);
    w.villages.arena[a].center = (0, 61, 0);
    w.villages.arena[a].radius = 30;
}

fn village_world() -> World {
    let mut w = flat(VoxConfig::default());
    w.vox.as_mut().unwrap().villages.push(crate::vox_ext::VoxVillage { id: 1, center: (0, 61, 0), radius: 30, ..Default::default() });
    arena_village(&mut w);
    w
}

fn post_guard_at(w: &mut World, post: [i32; 3], x: f64, z: f64, on: bool, bed_at: Option<[i32; 3]>) -> u64 {
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    put(w, post[0], post[1], post[2], crate::bp_ext::vox_blocks::GUARD_POST, 0);
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Guard;
    v.job = Some(post);
    v.locked = true;
    v.bell = Some([0, 61, 0]);
    let mut g = super::guards::new_guard(&cfg, 0);
    if on {
        v.duty = duty::ON;
        g.weapon_tier = 1;
    }
    v.guard = Some(g);
    if let Some(b) = bed_at {
        super::walk_tests::bed(w, b[0], b[2]);
        v.bed = Some(b);
    }
    let id = spawn(w, x, z, v);
    if on {
        let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) else { panic!() };
        m.living.equipment = [Some(ItemStack::new(272, 1, 0)), Some(ItemStack::new(301, 1, 0)), Some(ItemStack::new(300, 1, 0)), Some(ItemStack::new(299, 1, 0)), Some(ItemStack::new(298, 1, 0))];
        m.living.attack_damage = None;
    }
    id
}

fn six_guards(w: &mut World) -> Vec<u64> {
    (0..6).map(|i| post_guard_at(w, [-10 + 4 * i, 61, -12], 8.5 + f64::from(i), 8.5, false, None)).collect()
}

/// Item 5: at night the patrol leaves the gear-up post: after the gear and the muster no guard works at (stands at) its post, none is near it.
#[test]
fn voxguard_the_night_patrol_leaves_the_post_after_the_gear_up() {
    let mut w = village_world();
    let ids = six_guards(&mut w);
    let posts: Vec<[i32; 3]> = ids.iter().map(|&g| vox_of(&w, g).job.unwrap()).collect();
    let mut at_post = 0;
    let mut trace = vec![];
    for k in 0..25 {
        run(&mut w, 11990 + k * 100, 100);
        trace.push(format!("t{} {}", 11990 + k * 100, ids.iter().map(|&g| format!("{} d{} ({:.0},{:.0})", phase_of(&w, g), vox_of(&w, g).duty, at(&w, g).0, at(&w, g).2)).collect::<Vec<_>>().join(" ; ")));
        if k >= 8 {
            for (i, &g) in ids.iter().enumerate() {
                assert_ne!(phase_num(&w, g), Some(super::schedule::PHASE_WORK), "guard {i} works at its post at t{}\n{}", 11990 + k * 100, trace.join("\n"));
                at_post += usize::from(dist(at(&w, g), f64::from(posts[i][0]) + 0.5, f64::from(posts[i][2]) + 0.5) < 3.0);
            }
        }
    }
    assert!(ids.iter().all(|&g| vox_of(&w, g).duty == duty::ON), "all are geared\n{}", trace.join("\n"));
    assert_eq!(at_post, 0, "nobody stands at its post while the patrol is out\n{}", trace.join("\n"));
}

/// Item 5: one post per patrol: the guards of a patrol gear up at the same post (the best-ranked member's), each patrol at its own.
#[test]
fn voxguard_a_patrol_gears_up_together_at_one_post() {
    let mut w = village_world();
    let ids = six_guards(&mut w);
    let mut seen: std::collections::HashMap<u64, std::collections::HashSet<(i32, i32, i32)>> = Default::default();
    let mut done_at: std::collections::HashMap<u64, (f64, f64, f64)> = Default::default();
    for t in 0..700 {
        run(&mut w, 11990 + t, 1);
        for &g in &ids {
            if let Some(tg) = gear_target(&w, g) {
                seen.entry(g).or_default().insert(tg);
            }
            if vox_of(&w, g).duty == duty::ON {
                done_at.entry(g).or_insert_with(|| at(&w, g));
            }
        }
    }
    let vox = w.vox.as_ref().unwrap();
    let patrols = vox.villages[0].patrols.len();
    assert!(patrols >= 1 && !vox.rt.patrol_post.is_empty(), "the muster formed the patrols and picked their posts");
    let gs = w.vox_guards_of(0);
    let mut targets = std::collections::HashSet::new();
    for g in &gs {
        let expect = vox.rt.patrol_post[&(1, g.g.patrol)];
        assert!(seen[&g.eid].contains(&(expect[0], expect[1], expect[2])), "guard {} gears up at the post of its patrol: {:?}", g.eid, seen[&g.eid]);
        targets.insert(expect);
        let d = dist(done_at[&g.eid], f64::from(expect[0]) + 0.5, f64::from(expect[2]) + 0.5);
        assert!(d < 6.0, "guard {} was geared {d:.1} blocks from the patrol's post", g.eid);
    }
    assert_eq!(targets.len(), patrols, "one gear post per patrol, not one per villager");
    assert!(targets.len() < ids.len());
}

/// Item 6: a guard at its workstation (the alpha-1 way: it works at its post by day) fights back, and the one asleep in its bed.
#[test]
fn voxguard_a_guard_at_its_workstation_or_asleep_fights_back() {
    let mut cfg = VoxConfig::default();
    cfg.parts.work = false;
    let mut w = flat(cfg);
    w.vox.as_mut().unwrap().villages.push(crate::vox_ext::VoxVillage { id: 1, center: (0, 61, 0), radius: 30, ..Default::default() });
    arena_village(&mut w);
    let g = post_guard_at(&mut w, [0, 61, 0], 0.5, 0.5, true, None);
    run(&mut w, 6000, 80);
    assert_eq!(phase_num(&w, g), Some(super::schedule::PHASE_WORK), "at its workstation: {}", phase_of(&w, g));
    let z = zombie_next_to(&mut w, 1.5, 0.5);
    run(&mut w, 6080, 100);
    assert_eq!(attacker_of(&w, z), Some(g), "the guard at work hit back");
    // asleep in its bed (the sleep window), a zombie at the bedside
    let mut w = village_world();
    let g = post_guard_at(&mut w, [0, 61, 0], 6.5, 6.5, false, Some([6, 61, 6]));
    run(&mut w, 2000, 100);
    assert!(vox_of(&w, g).flags & flag::SLEEPING_NOW != 0, "asleep: {}", phase_of(&w, g));
    let z = zombie_next_to(&mut w, 7.5, 6.5);
    run(&mut w, 2100, 150);
    assert_eq!(attacker_of(&w, z), Some(g), "the guard woken by the zombie fought back");
}

/// Item 6: an attack on a villager wakes the guards asleep in their beds: they arm quickly (where they stand) and go to the place.
#[test]
fn voxguard_an_attack_on_the_village_wakes_the_sleeping_guards_who_arm_and_defend() {
    let mut w = village_world();
    let g = post_guard_at(&mut w, [0, 61, 0], 6.5, 6.5, false, Some([6, 61, 6]));
    let mut vv = VoxVillager::fresh(0);
    vv.prof = Prof::Farmer;
    let victim = spawn(&mut w, -20.5, -20.5, vv);
    run(&mut w, 2000, 100);
    assert!(vox_of(&w, g).flags & flag::SLEEPING_NOW != 0, "asleep first");
    assert_eq!(vox_of(&w, g).duty, duty::OFF);
    let z = zombie_next_to(&mut w, -19.5, -20.5);
    let mut geared_at = None;
    for t in 0..400 {
        run(&mut w, 2100 + t, 1);
        if geared_at.is_none() && vox_of(&w, g).duty == duty::ON {
            geared_at = Some(t);
        }
    }
    let _ = victim;
    let t = geared_at.expect("the guard armed");
    assert!(t < 150, "quickly, not a walk to the post and 20 ticks of fitting (armed after {t} ticks)");
    assert!(w.vox.as_ref().unwrap().rt.guard_alert.contains_key(&1), "the village was alerted");
    assert!(living(&w, g).equipment[0].is_some(), "a sword in hand");
    let p = at(&w, g);
    assert!(dist(p, -19.5, -20.5) < 20.0 || hp(&w, z) <= 0.0, "it went to the fight (at {:.1},{:.1}); zombie hp {}", p.0, p.2, hp(&w, z));
}

/// Items 7 and 8: the detection range and the combat speed. An on-duty guard sees a monster 18 blocks away (the old 16 did not) and walks at it at about 5 blocks a
/// second: quicker than a zombie (2.3), not above a sprinting player (5.6).
#[test]
fn voxguard_range_and_combat_speed() {
    assert_eq!((super::guards::ON_DUTY_RANGE, super::guards::OFF_DUTY_RANGE), (20.0, 10.0));
    // 44 * (0.5 * factor)^2 blocks a second (see `COMBAT_SPEED`)
    let bps = |f: f64| 44.0 * (0.5 * f) * (0.5 * f);
    assert!(bps(super::guards::COMBAT_SPEED) <= 5.6 && bps(super::guards::COMBAT_SPEED) > 44.0 * 0.23 * 0.23 * 1.5, "{}", bps(super::guards::COMBAT_SPEED));
    let mut w = village_world();
    let g = post_guard_at(&mut w, [0, 61, 0], 0.5, 0.5, true, None);
    let z = zombie_next_to(&mut w, 0.5, 18.5);
    {
        let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&z) else { panic!() };
        m.living.movement_speed = 0.0;
    }
    run(&mut w, 6000, 10);
    assert_eq!(living(&w, g).follow_base, super::guards::ON_DUTY_RANGE);
    let mut samples = vec![];
    for t in 0..60 {
        run(&mut w, 6010 + t, 1);
        samples.push(at(&w, g).2);
    }
    let Some(Entity::PathMob(m)) = w.entity_map.get(&g) else { panic!() };
    assert_eq!(m.mob.attack_target, Some(z), "a monster 18 blocks away is in range: {samples:?}");
    assert!(vox_of(&w, g).flags & flag::FIGHTING_NOW != 0, "fighting: the clients draw the attacking arms");
    let pace = samples[45] - samples[25];
    assert!(pace <= 5.7, "{pace} blocks per second is above a sprint");
    assert!(pace >= 3.5, "{pace} blocks per second is slower than a zombie: {samples:?}");
    // off duty (asleep window, no gear): the shorter range
    let mut w = village_world();
    let g2 = post_guard_at(&mut w, [0, 61, 0], 6.5, 6.5, false, Some([6, 61, 6]));
    run(&mut w, 2000, 30);
    assert_eq!(living(&w, g2).follow_base, super::guards::OFF_DUTY_RANGE);
}

/// Item 9: the fight bit of the villager metadata round-trips, and clears with the target.
#[test]
fn voxguard_the_fight_bit_of_the_metadata() {
    use crate::vox_ext::view::{pack_meta_full, unpack_meta_ex};
    let m = unpack_meta_ex(pack_meta_full(Prof::Guard, 2, false, false, 1, false, true));
    assert!(m.fighting && m.prof == Prof::Guard.id() && m.rank == 1);
    assert!(!unpack_meta_ex(pack_meta_full(Prof::Guard, 2, false, false, 1, false, false)).fighting);
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Guard;
    v.flags |= flag::FIGHTING_NOW;
    assert!(unpack_meta_ex(crate::vox_ext::view::villager_meta(&v)).fighting);
    // an unarmed guard off duty that fights: the bit is on while it has a target, off after
    let mut w = village_world();
    let g = post_guard_at(&mut w, [0, 61, 0], 6.5, 6.5, false, Some([6, 61, 6]));
    run(&mut w, 2000, 100);
    assert!(vox_of(&w, g).flags & flag::FIGHTING_NOW == 0);
    let z = zombie_next_to(&mut w, 7.5, 6.5);
    run(&mut w, 2100, 20);
    assert!(vox_of(&w, g).flags & flag::FIGHTING_NOW != 0, "fighting");
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&z) {
        m.living.health = 0.0;
    }
    run(&mut w, 2120, 400);
    assert!(vox_of(&w, g).flags & flag::FIGHTING_NOW == 0, "the fight is over");
}

/// Item 10: a door a villager opens or closes makes the quiet sound with the overhaul on, and vanilla's event 1003 with it off.
#[test]
fn voxguard_a_villagers_door_is_half_as_loud() {
    let door = |w: &mut World| {
        put(w, 0, 61, 0, 64, 0);
        put(w, 0, 62, 0, 64, 8);
    };
    let mut w = flat(VoxConfig::default());
    door(&mut w);
    w.log_sounds = true;
    w.door_update_open_state_by(0, 61, 0, true, true);
    let vol: Vec<f32> = w.heard.iter().filter_map(|e| if let EntityEvent::Sound { name: "random.door_open", volume, .. } = e { Some(*volume) } else { None }).collect();
    assert_eq!(vol, [super::super::village_blocks::VILLAGER_DOOR_VOLUME]);
    assert!((0.4..=0.6).contains(&vol[0]));
    w.heard.clear();
    w.door_update_open_state_by(0, 61, 0, false, true);
    assert!(w.heard.iter().any(|e| matches!(e, EntityEvent::Sound { name: "random.door_close", .. })));
    // a player's door (and redstone's): the vanilla event, full volume
    w.heard.clear();
    w.door_update_open_state(0, 61, 0, true);
    assert!(w.heard.iter().any(|e| matches!(e, EntityEvent::WorldEvent { event: 1003, .. })) && !w.heard.iter().any(|e| matches!(e, EntityEvent::Sound { .. })));
    // the overhaul off: a villager's door is the vanilla event too
    let mut w = World::new(true);
    for cx in -1..=1 {
        for cz in -1..=1 {
            w.insert_chunk(crate::chunk::Chunk::empty(cx, cz));
        }
    }
    door(&mut w);
    w.log_sounds = true;
    w.door_update_open_state_by(0, 61, 0, true, true);
    assert!(w.heard.iter().any(|e| matches!(e, EntityEvent::WorldEvent { event: 1003, .. })) && !w.heard.iter().any(|e| matches!(e, EntityEvent::Sound { .. })));
}

// ---- diagnostics (removed before the preland) ----

fn diag_case(tod: i64, on: bool, bed_at: Option<[i32; 3]>, alarm: bool, zdist: f64) -> String {
    let mut w = village_world();
    let gx = bed_at.map_or(0.5, |b| f64::from(b[0]) + 0.5);
    let gz = bed_at.map_or(0.5, |b| f64::from(b[2]) + 0.5);
    let gid = post_guard_at(&mut w, [0, 61, 0], gx, gz, on, bed_at);
    run(&mut w, tod, 80);
    if alarm {
        w.vox.as_mut().unwrap().rt.alarm.insert(1, (w.time + 2000, w.time + 4000));
    }
    let z = zombie_next_to(&mut w, gx + zdist, gz);
    let mut log = vec![];
    for k in 0..10 {
        run(&mut w, tod + 80 + k * 30, 30);
        log.push(format!("g{:.0} z{:.0} {} d{}", hp(&w, gid), hp(&w, z), phase_of(&w, gid), vox_of(&w, gid).duty));
    }
    format!("tod{tod} on{on} bed{:?} alarm{alarm} zd{zdist}: attacker-of-z {:?} | {}", bed_at, attacker_of(&w, z), log.join(" ; "))
}

#[test]
fn voxguard_diag_fight() {
    let mut out = vec![];
    for &(tod, on, bed, alarm, zd) in &[
        (6000, true, None, false, 1.0),
        (6000, false, None, false, 1.0),
        (6000, false, None, false, 6.0),
        (13500, true, None, false, 1.0),
        (13500, true, None, false, 8.0),
        (2000, false, Some([6, 61, 6]), false, 1.0),
        (2000, false, Some([6, 61, 6]), false, 6.0),
        (2000, false, Some([6, 61, 6]), true, 6.0),
        (18000, false, Some([6, 61, 6]), false, 1.0),
    ] {
        out.push(diag_case(tod, on, bed, alarm, zd));
    }
    panic!("DIAG\n{}", out.join("\n"));
}
