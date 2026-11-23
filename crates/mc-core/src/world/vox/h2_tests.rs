//! VOX H2 tests (review 2026-11-16, F6 / F7): several delivery walks a day, nothing lost from a full pocket, wear that staggers, the sword's wear.

use super::deliver::walks_allowed;
use super::gear::{condition_pct, gear_of};
use super::walk_tests::{flat, put, run, spawn, vox_of};
use super::*;
use crate::vox_ext::VoxVillager;

const POST: [i32; 3] = [24, 61, 0];

fn stack(id: i32, damage: i32) -> ItemStack {
    ItemStack::new(id, 1, damage)
}

#[test]
fn vox_h2_the_walks_a_day_follow_the_trade_and_the_level() {
    let c = VoxConfig::default();
    let of = |prof: Prof, level: i32| walks_allowed(&c, &VoxVillager { prof, level, ..VoxVillager::fresh(0) });
    assert_eq!((of(Prof::Armorer, 1), of(Prof::Armorer, 3), of(Prof::Armorer, 5)), (1, 2, 3));
    assert_eq!((of(Prof::Fletcher, 5), of(Prof::Weaponsmith, 2)), (3, 1));
    assert_eq!((of(Prof::Farmer, 1), of(Prof::Butcher, 5), of(Prof::Unemployed, 1)), (3, 3, 3), "a food role or a porter: three walks");
    let zero = VoxConfig { smith_pieces_low: 0, ..VoxConfig::default() };
    assert_eq!(walks_allowed(&zero, &VoxVillager { prof: Prof::Armorer, ..VoxVillager::fresh(0) }), 1, "never fewer than one");
}

#[test]
fn vox_h2_a_night_wears_two_pieces_and_no_guard_has_more_than_two_below_the_repair_line() {
    let mut w = flat(VoxConfig::default());
    let cfg = VoxConfig::default();
    let mut guards: Vec<_> = (0..6u64)
        .map(|_| {
            let mut m = w.new_villager(0, 0.5, 61.0, 0.5);
            // an iron set and an iron sword on the body (weapon, boots, legs, chest, helmet)
            m.living.equipment = [Some(stack(267, 0)), Some(stack(309, 0)), Some(stack(308, 0)), Some(stack(307, 0)), Some(stack(306, 0))];
            m
        })
        .collect();
    let (mut most_below, mut crossings) = (0, 0);
    for day in 0..40 {
        for (i, m) in guards.iter_mut().enumerate() {
            let before: Vec<i32> = m.living.equipment.iter().flatten().map(|s| s.metadata).collect();
            w.vox_night_wear(&cfg, &mut m.living, POST, 100 + i as u64, day);
            let after: Vec<i32> = m.living.equipment.iter().flatten().map(|s| s.metadata).collect();
            assert_eq!(before.iter().zip(&after).filter(|(a, b)| a != b).count(), 2, "guard {i} day {day}: two pieces take the night's wear");
            // the smith's loop: a piece below the line goes back and comes back sound the next day
            let mut below = 0;
            for s in m.living.equipment.iter_mut().flatten() {
                if condition_pct(s) < cfg.gear_repair_below {
                    below += 1;
                    s.metadata = 0;
                }
            }
            most_below = most_below.max(below);
            crossings += below;
        }
    }
    assert!(crossings > 0, "over 40 nights the pieces do wear below the line");
    assert!(most_below <= 2, "a guard never has more than 2 pieces below gear.repair-below at once: {most_below}");
}

#[test]
fn vox_h2_the_night_wear_reaches_the_gear_in_the_post_store_of_a_guard_that_took_it_off() {
    let mut w = flat(VoxConfig::default());
    let cfg = VoxConfig::default();
    for id in [267, 309, 308, 307, 306] {
        assert_eq!(w.vox.as_mut().unwrap().store_put(POST, Prof::Guard.id(), &stack(id, 0)), 0);
    }
    let mut m = w.new_villager(0, 0.5, 61.0, 0.5);
    w.vox_night_wear(&cfg, &mut m.living, POST, 77, 3);
    let s = w.vox.as_ref().unwrap().store_view(POST).unwrap();
    assert_eq!(s.items.iter().filter(|st| gear_of(st.id).is_some() && st.metadata > 0).count(), 2, "{:?}", s.items);
}

#[test]
fn vox_h2_a_blow_that_lands_wears_the_sword_and_nothing_without_the_work_switch() {
    let mut w = flat(VoxConfig::default());
    let mut m = w.new_villager(0, 0.5, 61.0, 0.5);
    m.living.equipment[0] = Some(stack(267, 0));
    w.vox_guard_strike_wear(&mut m.living);
    assert!(m.living.equipment[0].as_ref().unwrap().metadata > 0);
    let mut cfg = VoxConfig::default();
    cfg.parts.work = false;
    let mut w2 = flat(cfg);
    let mut q = w2.new_villager(0, 0.5, 61.0, 0.5);
    q.living.equipment[0] = Some(stack(267, 0));
    w2.vox_guard_strike_wear(&mut q.living);
    assert_eq!(q.living.equipment[0].as_ref().unwrap().metadata, 0);
    let mut plain = World::new(true);
    let mut p = plain.new_villager(0, 0.5, 61.0, 0.5);
    p.living.equipment[0] = Some(stack(267, 0));
    plain.vox_guard_strike_wear(&mut p.living);
    assert_eq!(p.living.equipment[0].as_ref().unwrap().metadata, 0, "vanilla: no wear");
}

fn count_in(w: &World, at: [i32; 3], pred: impl Fn(&ItemStack) -> bool) -> i32 {
    w.vox.as_ref().unwrap().store_view(at).map_or(0, |s| s.items.iter().filter(|st| pred(st)).map(|st| st.size).sum())
}

fn kiln_for(w: &mut World, level: i32) -> u64 {
    // (the entity tick idles after 1200 ticks without a player position)
    w.players.push((0.0, 61.0, 0.0));
    super::chain_tests::village(w, 1, 0);
    super::chain_tests::post_with(w, &[stack(272, 0)]);
    super::chain_tests::smith(w, Prof::Armorer, level)
}

#[test]
fn vox_h2_an_l5_armorer_delivers_three_pieces_in_one_day_and_an_l1_armorer_one() {
    for (level, want) in [(5, 3), (1, 1)] {
        let mut w = flat(VoxConfig::default());
        let id = kiln_for(&mut w, level);
        let mut t = 6000;
        let mut trace = Vec::new();
        for _ in 0..60 {
            run(&mut w, t, 100);
            t += 100;
            let now = (vox_of(&w, id).walks, super::chain_tests::store_ids(&w, super::chain_tests::KILN).len(), super::chain_tests::store_ids(&w, super::chain_tests::POST).len());
            if trace.last().map(|x: &(i64, (u8, usize, usize))| x.1) != Some(now) {
                trace.push((t, now));
            }
        }
        let armour = |st: &ItemStack| gear_of(st.id).is_some_and(|g| g.0 != crate::vox_ext::work::GearSlot::Weapon);
        assert_eq!(count_in(&w, super::chain_tests::POST, armour), want, "level {level}: post {:?}, trace {trace:?}, villager {:?}, items {:?}", super::chain_tests::store_ids(&w, super::chain_tests::POST), { let v = vox_of(&w, id); (v.carry, v.to, v.inventory, v.flags, super::walk_tests::at(&w, id)) }, w.entity_map.values().filter_map(|e| if let Entity::Item(i) = e { Some((i.stack.id, i.base.x as i32, i.base.z as i32)) } else { None }).collect::<Vec<_>>());
        assert_eq!(vox_of(&w, id).walks as i32, want, "level {level}: the walks of the day");
    }
}

#[test]
fn vox_h2_a_farmer_moves_96_bread_to_the_larder_in_one_day() {
    use crate::block_entity::BlockEntity;
    let mut w = flat(VoxConfig::default());
    w.players.push((0.0, 61.0, 0.0));
    super::chain_tests::village(&mut w, 0, 0);
    put(&mut w, 0, 61, 0, 216, 1);
    put(&mut w, 0, 62, 0, 1, 0);
    let chest = [5, 61, 5];
    put(&mut w, chest[0], chest[1], chest[2], 54, 0);
    let station = [-4, 61, -4];
    put(&mut w, station[0], station[1], station[2], i32::from(Prof::Farmer.workstation().unwrap()), 0);
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Farmer;
    v.job = Some(station);
    v.bell = Some([0, 61, 0]);
    v.locked = true;
    let id = spawn(&mut w, -3.5, -3.5, v);
    for _ in 0..3 {
        assert_eq!(w.vox.as_mut().unwrap().store_put(station, Prof::Farmer.id(), &ItemStack::new(297, 32, 0)), 0);
    }
    let bread = |w: &mut World| match w.get_block_entity(chest[0], chest[1], chest[2]) {
        Some(BlockEntity::Chest(ch)) => ch.inventory.iter().flatten().filter(|s| s.id == 297).map(|s| s.size).sum::<i32>(),
        _ => 0,
    };
    let mut t = 6000;
    let mut carried = 0;
    for _ in 0..60 {
        run(&mut w, t, 100);
        t += 100;
        carried = bread(&mut w);
        if carried >= 96 {
            break;
        }
    }
    assert_eq!(carried, 96, "three loads of 32; walks {}, store {}", vox_of(&w, id).walks, w.vox.as_ref().unwrap().store_count(station, 297, 0));
    assert_eq!(vox_of(&w, id).walks, 3);
}

#[test]
fn vox_h2_a_carrier_with_a_full_pocket_and_no_store_drops_what_it_cannot_hand_over() {
    let mut w = flat(VoxConfig::default());
    let slots = VoxConfig::default().food_inventory_slots;
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Farmer;
    v.locked = true;
    v.inventory = (0..slots).map(|_| ItemStack::new(4, 64, 0)).collect();
    v.carry = Some(ItemStack::new(297, 8, 0));
    v.to = Some([6, 61, 6]);
    spawn(&mut w, 0.5, 0.5, v);
    for i in 0..30 {
        run(&mut w, 6000 + i * 100, 100);
    }
    let dropped: i32 = w.entity_map.values().filter_map(|e| if let Entity::Item(i) = e { Some(&i.stack) } else { None }).filter(|st| st.id == 297).map(|st| st.size).sum();
    assert_eq!(dropped, 8, "the bread lies on the ground, it did not vanish");
}

/// A village with six guard posts (the rota test's rig) and a player, so the entities tick.
fn rota(w: &mut World) -> Vec<u64> {
    let v = w.villages.new_village();
    w.villages.arena[v].center = (0, 61, 0);
    w.villages.arena[v].radius = 30;
    w.villages.list.push(v);
    w.vox.as_mut().unwrap().villages.push(crate::vox_ext::VoxVillage { id: 1, center: (0, 61, 0), radius: 30, ..Default::default() });
    w.players.push((0.0, 61.0, 0.0));
    (0..6)
        .map(|i| {
            let x = 4 * i;
            put(w, x, 61, 4, crate::bp_ext::vox_blocks::GUARD_POST, 0);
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
        })
        .collect()
}

/// Worn pieces (on the body and in the guard's own post store) of the guard `id` whose post is `post`.
fn worn_pieces(w: &World, id: u64, post: [i32; 3]) -> i32 {
    let body = match &w.entity_map[&id] {
        Entity::PathMob(m) => m.living.equipment.iter().flatten().filter(|s| gear_of(s.id).is_some() && s.metadata > 0).count() as i32,
        _ => 0,
    };
    body + count_in(w, post, |s| gear_of(s.id).is_some() && s.metadata > 0)
}

#[test]
fn vox_h2_the_dawn_takes_the_wear_of_a_night_on_duty_clears_the_flag_and_the_walks() {
    use crate::vox_ext::types::flag;
    let mut w = flat(VoxConfig::default());
    let ids = rota(&mut w);
    let post = [0, 61, 4];
    for id in [267, 309, 308, 307, 306] {
        assert_eq!(w.vox.as_mut().unwrap().store_put(post, Prof::Guard.id(), &stack(id, 0)), 0);
    }
    let mut v = vox_of(&w, ids[0]);
    v.flags |= flag::NIGHT_DUTY;
    v.walks = 3;
    let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&ids[0]) else { panic!() };
    m.vil.vox = Some(share(v));
    // the dawn pass reads the flag before it is cleared, and clears the day's walks
    run(&mut w, 24100, 300);
    let after = vox_of(&w, ids[0]);
    assert_eq!(after.flags & flag::NIGHT_DUTY, 0, "the dawn cleared the flag");
    assert!(after.walks < 3, "the dawn cleared the walks: {}", after.walks);
    assert_eq!(worn_pieces(&w, ids[0], post), 2, "two pieces took the night's wear");
    assert_eq!(worn_pieces(&w, ids[1], [4, 61, 4]), 0, "a guard that was off all night wears nothing");
}

#[test]
fn vox_h2_a_night_on_duty_wears_two_pieces_a_night_of_the_guards_that_stood_it() {
    let mut w = flat(VoxConfig::default());
    let ids = rota(&mut w);
    run(&mut w, 24100, 2900);
    // the second night, through to the dawn pass after it
    run(&mut w, 27000, 21500);
    let worn: Vec<i32> = ids.iter().enumerate().map(|(i, g)| worn_pieces(&w, *g, [4 * i as i32, 61, 4])).collect();
    // (two pieces for each night on duty that a dawn pass has closed, so the counts are even)
    assert!(worn.iter().all(|n| n % 2 == 0), "two pieces a night: {worn:?}");
    assert!((4..=5).contains(&worn.iter().filter(|n| **n > 0).count()), "the guards of the night watch wore gear, the others did not: {worn:?}");
}

#[test]
fn zz_debug_deliver() {
    let mut w = flat(VoxConfig::default());
    let id = kiln_for(&mut w, 5);
    let mut t = 6000;
    let mut out = Vec::new();
    for _ in 0..30 {
        run(&mut w, t, 100);
        t += 100;
        let g = match &w.entity_map[&id] {
            Entity::PathMob(m) => m.goals.goals.iter().find_map(|(_, g)| if let crate::entity::Goal::VoxSchedule { phase, target, goto, repath, crop, task } = g { Some((*phase, *target, *goto, *repath, *crop, *task)) } else { None }),
            _ => None,
        };
        let v = vox_of(&w, id);
        out.push(format!("t{t} goal{:?} pos{:?} place{:?} walks{} carry{:?} to{:?}", g, super::walk_tests::at(&w, id), w.place_of(id), v.walks, v.carry.as_ref().map(|c| c.id), v.to));
    }
    panic!("DBG\n{}", out.join("\n"));
}
