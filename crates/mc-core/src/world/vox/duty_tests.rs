//! VOX alpha 5, A5-1 tests: a guard fights back, the duty states, the watch rota, the gear visit at the post (ALPHA5 1.2).

use super::gear::gear_of;
use super::walk_tests::{at, bed, flat, run, spawn, vox_of};
use super::*;
use crate::vox_ext::types::duty;
use std::sync::Arc;
use crate::vox_ext::work::GearSlot;

const POST: [i32; 3] = [0, 61, 0];

/// The guard post block at `POST` (a guard whose post is not a post block loses its claim).
fn post_block(w: &mut World) {
    super::walk_tests::put(w, POST[0], POST[1], POST[2], crate::bp_ext::vox_blocks::GUARD_POST, 0);
}

fn village(w: &mut World) {
    w.vox.as_mut().unwrap().villages.push(crate::vox_ext::VoxVillage { id: 1, center: (0, 61, 0), radius: 30, ..Default::default() });
}

/// A level-1 guard whose post is `POST`, on duty and wearing leather and a stone sword (what the starter kit gives a guard with a smith's help).
fn post_guard(w: &mut World, x: f64, z: f64, on: bool) -> u64 {
    post_block(w);
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Guard;
    v.job = Some(POST);
    v.locked = true;
    let mut g = super::guards::new_guard(&cfg, 0);
    if on {
        v.duty = duty::ON;
        g.weapon_tier = 1;
    }
    v.guard = Some(g);
    let id = spawn(w, x, z, v);
    if on {
        let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) else { panic!() };
        m.living.equipment = [Some(ItemStack::new(272, 1, 0)), Some(ItemStack::new(301, 1, 0)), Some(ItemStack::new(300, 1, 0)), Some(ItemStack::new(299, 1, 0)), Some(ItemStack::new(298, 1, 0))];
        m.living.attack_damage = None;
    }
    id
}

/// A zombie with a helmet (it does not burn in the day) at `(x, z)`.
fn zombie_at(w: &mut World, x: f64, z: f64) -> u64 {
    let mut m = w.new_animal(MobKind::Zombie, x, 61.0, z);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
    m.living.equipment[4] = Some(ItemStack::new(298, 1, 0));
    w.add_loaded_entity(Entity::PathMob(Box::new(m)));
    w.next_entity_id
}

fn alive(w: &World, id: u64) -> Option<f32> {
    match w.entity_map.get(&id) {
        Some(Entity::PathMob(m)) if m.living.health > 0.0 && !m.base.removed => Some(m.living.health),
        _ => None,
    }
}

fn living(w: &World, id: u64) -> &LivingBase {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => &m.living,
        _ => panic!("a mob"),
    }
}

fn diag(w: &World, g: u64, z: u64) -> String {
    let f = |id: u64| match w.entity_map.get(&id) {
        Some(Entity::PathMob(m)) => format!("hp {} at ({:.1},{:.1}) target {:?} active {:?} tactive {:?}", m.living.health, m.base.x, m.base.z, m.mob.attack_target, m.goals.active, m.targets.active),
        _ => "gone".into(),
    };
    format!("guard {} | zombie {}", f(g), f(z))
}

/// The bug of A5-1: a guard at its post by day, a zombie 4 blocks away: today the guard ran from it (the villager's flee goal) and had no revenge goal, and died standing.
#[test]
fn vox_a5_a_guard_at_its_post_by_day_kills_a_zombie_four_blocks_away() {
    let mut w = flat(VoxConfig::default());
    let g = post_guard(&mut w, 0.5, 0.5, true);
    let z = zombie_at(&mut w, 4.5, 0.5);
    let mut seen = Vec::new();
    for t in 0..400 {
        run(&mut w, 6000 + t, 1);
        if t % 40 == 0 {
            seen.push(diag(&w, g, z));
        }
    }
    assert!(alive(&w, z).is_none(), "the zombie is dead: {seen:#?}");
    assert!(alive(&w, g).is_some(), "the guard lives: {seen:#?}");
}

#[test]
fn vox_a5_a_guard_hit_from_behind_by_a_zombie_turns_and_fights() {
    let mut w = flat(VoxConfig::default());
    let g = post_guard(&mut w, 0.5, 0.5, true);
    let z = zombie_at(&mut w, 0.5, 1.5);
    // (a zombie beside it: the revenge goal needs no range)
    run(&mut w, 6000, 120);
    let Some(Entity::PathMob(zm)) = w.entity_map.get(&z) else { return };
    assert_eq!(zm.living.attacker, Some(g), "the guard hit back");
}

#[test]
fn vox_a5_a_guard_off_duty_fights_back_with_its_fists() {
    let mut w = flat(VoxConfig::default());
    // (the sleep window with a bed: no duty wanted, so it stays off duty)
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Guard;
    v.job = Some(POST);
    bed(&mut w, 20, 20);
    v.bed = Some([20, 61, 20]);
    v.guard = Some(super::guards::new_guard(&cfg, 0));
    let g = spawn(&mut w, 0.5, 0.5, v);
    let z = zombie_at(&mut w, 0.5, 1.5);
    let mut hit = false;
    for t in 0..60 {
        run(&mut w, 23600 + t, 1);
        hit |= matches!(w.entity_map.get(&z), Some(Entity::PathMob(zm)) if zm.living.attacker == Some(g));
    }
    assert!(hit, "an off-duty guard defends itself");
    assert_eq!(vox_of(&w, g).duty, duty::OFF);
    assert_eq!(living(&w, g).attack_damage, Some(2.0), "unarmed: guard.unarmed-damage at level 1");
}

#[test]
fn vox_a5_a_guard_gears_up_at_its_post_and_takes_the_gear_off_when_the_watch_ends() {
    let mut w = flat(VoxConfig::default());
    village(&mut w);
    // by day with no rota record the guard is on duty: from far away it walks to its post and puts the gear on
    let g = post_guard(&mut w, 10.5, 10.5, false);
    run(&mut w, 6000, 5);
    assert_eq!(vox_of(&w, g).duty, duty::OFF, "still walking");
    let mut seen = Vec::new();
    for t in 0..400 {
        run(&mut w, 6005 + t, 1);
        if t % 25 == 0 {
            let p = at(&w, g);
            let goals = match &w.entity_map[&g] {
                Entity::PathMob(m) => m.goals.active.iter().map(|&i| format!("{:?}", m.goals.goals[i])).collect::<Vec<_>>(),
                _ => vec![],
            };
            seen.push(format!("t{t} duty {} at ({:.1},{:.1}) {goals:?}", vox_of(&w, g).duty, p.0, p.2));
        }
    }
    assert_eq!(vox_of(&w, g).duty, duty::ON, "{seen:#?}");
    assert!(living(&w, g).equipment.iter().all(Option::is_some), "the five places are filled from the store");
    assert_eq!(w.vox.as_ref().unwrap().stores.get(&POST).map_or(0, |s| s.items.len()), 0, "the post's store gave them");
    assert!(living(&w, g).follow_base >= 16.0);
    // the sleep window with a bed: the watch ends; back at the post it takes the gear off
    bed(&mut w, 20, 20);
    {
        let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&g) else { panic!() };
        Arc::make_mut(m.vil.vox.as_mut().unwrap()).bed = Some([20, 61, 20]);
    }
    let mut seen2 = Vec::new();
    for t in 0..480 {
        run(&mut w, 23510 + t, 1);
        if t % 20 == 0 {
            let p = at(&w, g);
            let goals = match &w.entity_map[&g] {
                Entity::PathMob(m) => m.goals.active.iter().map(|&i| format!("{:?}", m.goals.goals[i])).collect::<Vec<_>>(),
                _ => vec![],
            };
            seen2.push(format!("t{t} duty {} prof {:?} job {:?} at ({:.1},{:.1}) {goals:?}", vox_of(&w, g).duty, vox_of(&w, g).prof, vox_of(&w, g).job, p.0, p.2));
        }
    }
    assert_eq!(vox_of(&w, g).duty, duty::OFF, "{seen2:#?}");
    assert_eq!(vox_of(&w, g).duty, duty::OFF);
    assert!(living(&w, g).equipment.iter().all(Option::is_none), "no armour off duty");
    assert_eq!(w.vox.as_ref().unwrap().stores.get(&POST).map_or(0, |s| s.items.len()), 5, "the set is back in the store");
    assert_eq!(living(&w, g).follow_base, super::duty::OFF_DUTY_RANGE);
}

#[test]
fn vox_a5_the_gear_moves_between_body_and_store_wears_at_night_and_a_worn_out_piece_stays() {
    let mut w = flat(VoxConfig::default());
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    let mut m = w.new_villager(0, 0.5, 61.0, 0.5);
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Guard;
    v.job = Some(POST);
    v.guard = Some(super::guards::new_guard(&cfg, 0));
    // a day's duty: the starter kit is seeded once and worn as it is
    w.vox_gear_up(&cfg, &mut m.living, &mut v, POST, None, false);
    assert!(m.living.equipment.iter().flatten().all(|s| s.metadata == 0 && gear_of(s.id).is_some()));
    assert_eq!(w.vox.as_ref().unwrap().stores[&POST].items.len(), 0);
    w.vox_gear_down(&cfg, &mut m.living, &mut v, POST);
    assert_eq!(w.vox.as_ref().unwrap().stores[&POST].items.len(), 5);
    assert_eq!(m.living.attack_damage, Some(2.0));
    // a night's duty: the gear goes on as it is, the wear comes at the dawn (H2: two of the five pieces, real item damage)
    w.vox_gear_up(&cfg, &mut m.living, &mut v, POST, None, true);
    assert!(m.living.equipment.iter().flatten().all(|s| s.metadata == 0), "{:?}", m.living.equipment);
    w.vox_night_wear(&cfg, &mut m.living, POST, 1, 0);
    assert_eq!(m.living.equipment.iter().flatten().filter(|s| s.metadata > 0).count(), 2, "{:?}", m.living.equipment);
    w.vox_gear_down(&cfg, &mut m.living, &mut v, POST);
    // a used-up helmet is not worn: the next set lacks it; the others are
    {
        let st = w.vox.as_mut().unwrap().stores.get_mut(&POST).unwrap();
        for s in st.items.iter_mut().filter(|s| gear_of(s.id).is_some_and(|g| g.0 == GearSlot::Helmet)) {
            s.metadata = 55;
        }
    }
    w.vox_gear_up(&cfg, &mut m.living, &mut v, POST, None, false);
    assert!(m.living.equipment[4].is_none(), "worn out: waits for a smith");
    assert!(m.living.equipment[3].is_some());
    assert_eq!(w.vox.as_ref().unwrap().stores[&POST].items.len(), 1, "the used-up helmet stays in the store");
}

#[test]
fn vox_a5_the_best_sound_piece_of_a_slot_is_chosen() {
    let mut w = flat(VoxConfig::default());
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    let mut m = w.new_villager(0, 0.5, 61.0, 0.5);
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Guard;
    v.guard = Some(super::guards::new_guard(&cfg, 0));
    let vox = w.vox.as_mut().unwrap();
    for (id, dmg) in [(298, 0), (306, 10), (306, 3), (276, 0)] {
        vox.store_put(POST, Prof::Guard.id(), &ItemStack::new(id, 1, dmg));
    }
    w.vox_gear_up(&cfg, &mut m.living, &mut v, POST, None, false);
    let h = m.living.equipment[4].as_ref().unwrap();
    assert_eq!((h.id, h.metadata), (306, 3), "iron beats leather, the less worn iron helmet first");
    assert_eq!(m.living.equipment[0].as_ref().map(|s| s.id), Some(276));
    assert_eq!(v.guard.as_ref().unwrap().weapon_tier, 3);
    // (the store is seeded only when it does not exist: this one had pieces, no kit was added)
    assert!(m.living.equipment[3].is_none());
}

#[test]
fn vox_a5_the_gear_set_is_lost_when_the_guard_dies() {
    let mut w = flat(VoxConfig::default());
    let mut m = w.new_villager(0, 0.5, 61.0, 0.5);
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Guard;
    v.job = Some(POST);
    let vox = w.vox.as_mut().unwrap();
    vox.store_put(POST, Prof::Guard.id(), &ItemStack::new(306, 1, 0));
    vox.snap.insert(m.base.network_id, Arc::new(v));
    w.vox_villager_died(&m.base, &m.living);
    assert!(w.vox.as_ref().unwrap().stores.is_empty(), "the set goes with its guard");
    m.living.health = 0.0;
}

#[test]
fn vox_a5_a_guard_without_a_post_or_with_the_switch_off_keeps_the_old_always_geared_way() {
    let mut off = VoxConfig::default();
    off.parts.work = false;
    let mut w = flat(off);
    let g = post_guard(&mut w, 0.5, 0.5, false);
    run(&mut w, 6000, 60);
    assert_eq!(vox_of(&w, g).duty, duty::OFF, "no duty states without vox-village-work");
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    let v = vox_of(&w, g);
    assert!(!super::duty::duty_applies(&cfg, &v));
    let mut v2 = VoxVillager::fresh(0);
    v2.prof = Prof::Guard;
    assert!(!super::duty::duty_applies(&VoxConfig::default(), &v2), "no post: no duty");
    let _ = at(&w, g);
}

/// A guard with its own post at `(x, 61, 4)` in the village at the origin.
fn rota_guard(w: &mut World, x: i32) -> u64 {
    super::walk_tests::put(w, x, 61, 4, crate::bp_ext::vox_blocks::GUARD_POST, 0);
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Guard;
    v.job = Some([x, 61, 4]);
    v.locked = true;
    v.guard = Some(super::guards::new_guard(&cfg, 0));
    let id = spawn(w, f64::from(x) + 0.5, 6.5, v);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        m.base.uuid = (i64::from(x) + 1, 0x5eed_0000 + i64::from(x));
    }
    id
}

#[test]
fn vox_a5_a_third_of_the_guards_stand_the_day_watch_and_more_stand_the_night() {
    let mut w = flat(VoxConfig::default());
    let v = w.villages.new_village();
    w.villages.arena[v].center = (0, 61, 0);
    w.villages.arena[v].radius = 30;
    w.villages.list.push(v);
    village(&mut w);
    // (the entity tick idles after 1200 ticks without a player position)
    w.players.push((0.0, 61.0, 0.0));
    let ids: Vec<u64> = (0..6).map(|i| rota_guard(&mut w, 4 * i)).collect();
    let on = |w: &World| ids.iter().filter(|g| vox_of(w, **g).duty == duty::ON).count();
    // the dawn pass counts the guards (sorted hashes), then the day: a third of six, all from the day watch (the shifts, `shifts.rs`: the night watch rests until 6000; day 2,
    // not day 1: the morning after the full moon of day 0 every guard sleeps in)
    run(&mut w, 48100, 2900);
    assert_eq!(w.vox.as_ref().unwrap().villages[0].guard_watch.len(), 6);
    assert!(w.vox.as_ref().unwrap().villages[0].guard_watch.windows(2).all(|p| p[0] < p[1]));
    let state = |w: &World| ids.iter().map(|g| { let v = vox_of(w, *g); (v.duty, v.prof, v.job.is_some()) }).collect::<Vec<_>>();
    assert_eq!(on(&w), 2, "the day watch {:?} {:?}", state(&w), w.vox.as_ref().unwrap().villages[0].guard_watch);
    // the night: the night watch, half of the guards (the day watch rests)
    run(&mut w, 51000, 11500);
    assert_eq!(on(&w), 3, "the night watch {:?} {:?}", state(&w), ids.iter().map(|g| match &w.entity_map[g] { Entity::PathMob(m) => m.goals.active.iter().map(|&i| format!("{:?}", m.goals.goals[i].1)).collect::<Vec<_>>(), _ => vec![] }).collect::<Vec<_>>());
    // (gear matches duty: the guards on duty wear it, the others do not)
    for g in &ids {
        let worn = living(&w, *g).equipment.iter().flatten().count();
        assert_eq!(worn > 0, vox_of(&w, *g).duty == duty::ON, "gear follows duty");
    }
}
