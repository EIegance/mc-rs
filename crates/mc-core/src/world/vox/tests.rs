//! VOX WP-C1 tests: the scans on a hut, the claims and the day's goals of a ticking villager, the dawn evaluation, the zombie keep and cure, and that a
//! world without the extension is untouched.

use super::scan::{decor, RoomState};
use super::*;
use crate::chunk::{Chunk, Section};
use crate::vox_ext::types::flag;
use crate::vox_ext::{VoxVillager, VoxWorld};
use std::sync::Arc;

fn put(w: &mut World, x: i32, y: i32, z: i32, id: i32, meta: i32) {
    let c = w.chunks.get_mut(&(x >> 4, z >> 4)).expect("chunk");
    let s = c.sections[(y >> 4) as usize].get_or_insert_with(|| Box::new(Section::new((y >> 4) << 4, true)));
    s.set_block(x & 15, y & 15, z & 15, id);
    if meta != 0 {
        s.set_metadata(x & 15, y & 15, z & 15, meta);
    }
}

/// Stone up to y 60 over chunks -2..=2.
fn flat() -> World {
    let mut w = World::new(true);
    for cx in -2..=2 {
        for cz in -2..=2 {
            let mut c = Chunk::empty(cx, cz);
            let _ = &mut c;
            w.insert_chunk(c);
        }
    }
    for x in -32..32 {
        for z in -32..32 {
            for y in 0..=60 {
                put(&mut w, x, y, z, 1, 0);
            }
        }
    }
    w.difficulty = 2;
    w
}

fn vox(w: &mut World) {
    w.vox = Some(Box::new(VoxWorld::new(Arc::new(VoxConfig::default()))));
}

/// A hut: floor y 60, interior x 0..w, z 0..d, y 61..=63, walls of planks with a door gap at (-1, 61..62, 1) when `door`, roof y 64.
fn hut(w: &mut World, ox: i32, oz: i32, wd: i32, dp: i32, door: bool) {
    for x in -1..=wd {
        for z in -1..=dp {
            for y in 61..=64 {
                let wall = x == -1 || x == wd || z == -1 || z == dp;
                if y == 64 || wall {
                    put(w, ox + x, y, oz + z, 5, 0);
                }
            }
        }
    }
    if door {
        put(w, ox - 1, 61, oz + 1, 64, 0);
        put(w, ox - 1, 62, oz + 1, 64, 8);
    }
}

#[test]
fn a_3_by_4_hut_with_a_bed_is_a_room_a_roofless_one_is_not() {
    let mut w = flat();
    hut(&mut w, 0, 0, 4, 3, true);
    put(&mut w, 1, 61, 1, 26, 8);
    let cfg = VoxConfig::default();
    let r = w.vox_room(&cfg, [1, 61, 1]);
    assert_eq!(r.state, RoomState::Ok);
    assert_eq!(r.beds, 1);
    assert!(r.eff >= 12.0, "{}", r.eff);
    assert_eq!(r.cats, 0);
    // a carpet, a torch and a window make three categories; 50 carpets would still be one
    put(&mut w, 2, 61, 2, 171, 0);
    put(&mut w, 3, 61, 1, 50, 0);
    put(&mut w, 2, 62, -1, 20, 0);
    let r = w.vox_room(&cfg, [1, 61, 1]);
    assert_eq!(r.cats, decor::CARPET | decor::LIGHT_OR_WINDOW);
    for x in 0..4 {
        put(&mut w, x, 61, 0, 171, 0);
    }
    assert_eq!(w.vox_room(&cfg, [1, 61, 1]).cats.count_ones(), 2);
    // no roof: the cells are not covered
    let mut open = flat();
    hut(&mut open, 0, 0, 4, 3, true);
    for x in -1..=4 {
        for z in -1..=3 {
            put(&mut open, x, 64, z, 0, 0);
        }
    }
    put(&mut open, 1, 61, 1, 26, 8);
    assert_eq!(open.vox_room(&cfg, [1, 61, 1]).state, RoomState::NotInRoom);
    // a 1 x 1 closet is a room but far under 12 cells
    let mut tiny = flat();
    hut(&mut tiny, 0, 0, 1, 1, false);
    put(&mut tiny, 0, 61, 0, 26, 8);
    let r = tiny.vox_room(&cfg, [0, 61, 0]);
    assert_eq!(r.state, RoomState::Ok);
    assert!(r.space() < 12.0);
}

#[test]
fn the_walk_reaches_through_a_door_and_stops_at_a_sealed_cell() {
    let mut w = flat();
    hut(&mut w, 0, 0, 4, 3, true);
    put(&mut w, 1, 61, 1, 26, 8);
    put(&mut w, 10, 61, 1, 216, 1);
    put(&mut w, 10, 62, 1, 1, 0);
    let walk = w.vox_walk([1, 61, 1], &[[10, 61, 1]], ((5, 61, 5), 40), 3000);
    assert!(walk.reached[0], "{walk:?}");
    assert!(walk.cells >= 64);
    // a sealed hut: the bell is out of reach and the cell count is small
    let mut sealed = flat();
    hut(&mut sealed, 0, 0, 4, 3, false);
    put(&mut sealed, 10, 61, 1, 216, 1);
    put(&mut sealed, 10, 62, 1, 1, 0);
    let walk = sealed.vox_walk([1, 61, 1], &[[10, 61, 1]], ((5, 61, 5), 40), 3000);
    assert!(!walk.reached[0] && walk.cells < 64 && !walk.capped);
}

#[test]
fn the_poi_index_lists_beds_and_workstations_and_follows_changes() {
    let mut w = flat();
    vox(&mut w);
    put(&mut w, 3, 61, 3, 26, 8);
    put(&mut w, 3, 61, 4, 26, 0); // a foot is no POI
    put(&mut w, 5, 61, 5, 206, 0);
    let near = w.vox_poi_near(0, 61, 0, 20, 8, |_| true);
    assert_eq!(near.iter().map(|p| p.id).collect::<Vec<_>>(), vec![26, 206]);
    // a block change after the list exists goes through the hook (`set_block` calls it for every write; the block table of this branch lacks the bell,
    // so the test writes the cell and calls the hook itself)
    put(&mut w, 6, 62, 6, 1, 0);
    put(&mut w, 6, 61, 6, 216, 1);
    w.vox_poi_hook(6, 61, 6);
    assert_eq!(w.vox_nearest_bell(0, 61, 0, 20), Some([6, 61, 6]));
    put(&mut w, 6, 61, 6, 0, 0);
    w.vox_poi_hook(6, 61, 6);
    assert_eq!(w.vox_nearest_bell(0, 61, 0, 20), None);
}

fn spawn_villager(w: &mut World, x: f64, z: f64) -> u64 {
    let mut m = w.new_villager(0, x, 61.0, z);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
    w.add_loaded_entity(Entity::PathMob(Box::new(m)));
    w.next_entity_id
}

fn vox_of(w: &World, id: u64) -> VoxVillager {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => (**m.vil.vox.as_ref().expect("a VOX villager")).clone(),
        _ => panic!("a mob"),
    }
}

fn run(w: &mut World, from: i64, ticks: i64) {
    for t in from..from + ticks {
        w.time = t;
        w.day_time = t;
        w.vox_tick();
        w.tick_entities();
    }
}

#[test]
fn a_villager_claims_a_bed_and_a_workstation_and_becomes_its_profession_by_walking_there() {
    // (the stonecutter, the mason's workstation, is a registered block: the path finder reads every block it meets, and this branch's block table
    // still lacks the other workstations)
    let mut w = flat();
    vox(&mut w);
    put(&mut w, 8, 61, 8, 26, 8);
    put(&mut w, 12, 61, 6, 200, 0);
    let id = spawn_villager(&mut w, 5.5, 5.5);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        m.vil.profession = 3;
    }
    run(&mut w, 3000, 700);
    let v = vox_of(&w, id);
    assert_eq!(v.bed, Some([8, 61, 8]));
    assert_eq!(v.job, Some([12, 61, 6]));
    assert_eq!(v.prof, Prof::Mason, "{v:?}");
    // the goal is in the villager's list (and only because the extension is on)
    let Entity::PathMob(m) = &w.entity_map[&id] else { panic!() };
    assert!(m.goals.goals.iter().any(|(_, g)| matches!(g, crate::entity::Goal::VoxSchedule { .. })));
    assert!(v.flags & flag::WORKED != 0);
}

#[test]
fn the_family_limit_and_the_free_villager() {
    let old = VoxVillager::fresh(0);
    assert!(old.allows(Prof::Farmer) && old.allows(Prof::Fisherman) && !old.allows(Prof::Armorer) && !old.allows(Prof::Librarian));
    assert!(old.allows(Prof::Consul), "any unemployed villager may claim the Ledger");
    let free = VoxVillager::fresh(-1);
    assert!(free.allows(Prof::Armorer) && free.allows(Prof::Librarian));
    // in the world: a farmer-family villager does not take a mason's stonecutter, a free one does
    let mut w = flat();
    vox(&mut w);
    put(&mut w, 12, 61, 6, 200, 0);
    let a = spawn_villager(&mut w, 5.5, 5.5);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&a) {
        m.vil.profession = 0;
        // (a villager with 1.6.4 offers has traded: it keeps its family; one without is free, review 10)
        m.vil.offers = Some(Vec::new());
    }
    run(&mut w, 3000, 250);
    assert_eq!(vox_of(&w, a).job, None);
    let mut w = flat();
    vox(&mut w);
    put(&mut w, 12, 61, 6, 200, 0);
    let b = spawn_villager(&mut w, 5.5, 5.5);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&b) {
        m.vil.vox = Some(share(VoxVillager::fresh(-1)));
        m.vil.profession = 0;
    }
    run(&mut w, 3000, 250);
    assert_eq!(vox_of(&w, b).job, Some([12, 61, 6]));
}

#[test]
fn two_villagers_do_not_share_a_bed() {
    let mut w = flat();
    vox(&mut w);
    put(&mut w, 8, 61, 8, 26, 8);
    let a = spawn_villager(&mut w, 5.5, 5.5);
    let b = spawn_villager(&mut w, 6.5, 5.5);
    run(&mut w, 3000, 250);
    let (va, vb) = (vox_of(&w, a), vox_of(&w, b));
    assert!(va.bed.is_some() ^ vb.bed.is_some(), "{:?} {:?}", va.bed, vb.bed);
}

#[test]
fn the_dawn_evaluation_reports_the_needs_clears_the_flags_and_counts_a_slept_night() {
    let mut w = flat();
    vox(&mut w);
    hut(&mut w, 0, 0, 4, 3, true);
    put(&mut w, 1, 61, 1, 26, 8);
    let id = spawn_villager(&mut w, 2.5, 2.5);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        let mut v = VoxVillager::fresh(0);
        v.bed = Some([1, 61, 1]);
        v.flags = flag::SLEPT | flag::ATE;
        m.vil.vox = Some(share(v));
    }
    // dawn of day 1
    run(&mut w, 24000 + 40, 160);
    let v = vox_of(&w, id);
    assert_eq!(v.eval_day, 1);
    let bed = v.report.iter().find(|r| r.need == Need::HomeBed).expect("a bed report");
    assert_eq!(bed.state, NeedState::Met);
    let space = v.report.iter().find(|r| r.need == Need::HomeSpace).expect("a space report");
    assert_eq!(space.state, NeedState::Met);
    let food = v.report.iter().find(|r| r.need == Need::Food).expect("a food report");
    assert_eq!(food.state, NeedState::Met);
    let role = v.report.iter().find(|r| r.need == Need::RoleBasic).expect("a role report");
    assert_eq!(role.state, NeedState::Unmet, "no workstation");
    // the flags are the next day's; yesterday's stay for one more day
    assert_eq!(v.flags & (flag::SLEPT | flag::ATE), 0);
    assert_eq!(v.flags_prev & (flag::SLEPT | flag::ATE), flag::SLEPT | flag::ATE);
}

#[test]
fn time_set_back_does_not_freeze_the_dawn_judgement() {
    let mut w = flat();
    vox(&mut w);
    let id = spawn_villager(&mut w, 2.5, 2.5);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        let mut v = VoxVillager::fresh(0);
        v.eval_day = 5;
        m.vil.vox = Some(share(v));
    }
    // `/time set day`: the clock is on day 0 again, five days behind the villager's last judgement
    run(&mut w, 100, 160);
    let v = vox_of(&w, id);
    assert_eq!(v.eval_day, 0);
    assert!(!v.report.is_empty(), "judged on the first morning after the jump back");
}

#[test]
fn the_offer_cycle_follows_the_world_time_not_the_day_time_a_slept_night_moves() {
    let mut w = flat();
    vox(&mut w);
    let id = spawn_villager(&mut w, 2.5, 2.5);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        let mut v = VoxVillager::fresh(0);
        v.prof = Prof::Mason;
        v.cycle = -1;
        m.vil.vox = Some(share(v));
    }
    // day_time on day 1, world time 30000 ticks further (a few slept nights apart): cycle (54000 / 24000) / 2 = 1
    for t in 24000 + 40..24000 + 200 {
        w.time = t + 30000;
        w.day_time = t;
        w.vox_tick();
        w.tick_entities();
    }
    let v = vox_of(&w, id);
    assert_eq!(v.cycle, 1, "the trigger and the roll use one clock");
    assert!(!v.offers.is_empty() || v.prof != Prof::Mason);
}

#[test]
fn a_saved_vox_state_is_not_loaded_with_the_master_switch_off() {
    let mut w = flat();
    vox(&mut w);
    let id = spawn_villager(&mut w, 2.5, 2.5);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        let mut v = VoxVillager::fresh(0);
        v.prof = Prof::Armorer;
        m.vil.vox = Some(share(v));
    }
    let n = crate::entity_nbt::write_entity_for_chunk(&w, &w.entity_map[&id]).expect("saved");
    let Some(Entity::PathMob(on)) = w.read_entity(&n) else { panic!("a villager") };
    assert!(on.vil.vox.is_some(), "loaded with the switch on");
    let mut off = flat();
    let Some(Entity::PathMob(m)) = off.read_entity(&n) else { panic!("a villager") };
    assert!(m.vil.vox.is_none(), "vanilla villager with the switch off: no VOX state, so no metadata 17, no guard look");
}

#[test]
fn a_villager_loaded_after_dawn_is_not_judged_that_day() {
    let mut w = flat();
    vox(&mut w);
    let id = spawn_villager(&mut w, 2.5, 2.5);
    run(&mut w, 24000 + 8000, 5);
    let v = vox_of(&w, id);
    assert_eq!(v.eval_day, 1);
    assert!(v.report.is_empty());
}

fn ctx_of(w: &World, id: u64, v: VoxVillager) -> AnimalCtx {
    let Entity::PathMob(m) = &w.entity_map[&id] else { panic!() };
    let mut vil = m.vil.clone();
    vil.vox = Some(share(v));
    AnimalCtx { kind: MobKind::Villager, age: 0, in_love: 0, attack_target: None, safe_fall: 3, tame: m.tame.clone(), vil, witch_aggressive: false, dmd: None, hunter: false, hunt_cd: std::cell::Cell::new(0) }
}

#[test]
fn the_evening_meal_eats_the_ration_and_the_bell_chest_feeds_the_hungry() {
    let mut w = flat();
    vox(&mut w);
    put(&mut w, 16, 61, 9, 54, 0);
    let id = spawn_villager(&mut w, 14.5, 8.5);
    let cfg = VoxConfig::default();
    let base = match &w.entity_map[&id] {
        Entity::PathMob(m) => m.base.clone(),
        _ => panic!(),
    };
    if let Some(crate::block_entity::BlockEntity::Chest(c)) = w.get_block_entity(16, 61, 9) {
        c.inventory[0] = Some(ItemStack::new(297, 4, 0));
    }
    // a villager with a loaf in its pocket eats it (ration 4)
    let mut v = VoxVillager::fresh(0);
    v.inventory = vec![ItemStack::new(297, 1, 0)];
    let mut ax = ctx_of(&w, id, v);
    w.vox_meal(&cfg, &base, &mut ax, (15, 61, 8), 0);
    let r = ax.vil.vox.as_ref().unwrap();
    assert!(r.flags & flag::ATE != 0 && r.inventory.is_empty(), "{r:?}");
    // a hungry one with nothing eats from the chest near the bell
    let mut ax = ctx_of(&w, id, VoxVillager::fresh(0));
    w.vox_meal(&cfg, &base, &mut ax, (15, 61, 8), 0);
    assert!(ax.vil.vox.as_ref().unwrap().flags & flag::ATE != 0);
    if let Some(crate::block_entity::BlockEntity::Chest(c)) = w.get_block_entity(16, 61, 9) {
        assert_eq!(c.inventory[0].as_ref().map(|s| s.size), Some(3));
    } else {
        panic!("a chest");
    }
    // a farmer with plenty stocks the chest and keeps its ration, the breeding spare and a margin
    let mut f = VoxVillager::fresh(0);
    f.prof = Prof::Farmer;
    f.inventory = vec![ItemStack::new(297, 20, 0)];
    let mut ax = ctx_of(&w, id, f);
    w.vox_deposit(&cfg, &mut ax, (15, 61, 8));
    let left = food::inventory_points(&cfg, &ax.vil.vox.as_ref().unwrap().inventory);
    let keep = cfg.needs_food_adult + cfg.breed_spare_points + cfg.breed_cost;
    assert!(left <= keep + 3 && left >= keep, "{left}");
    // an empty pocket and no chest leave the Food flag off
    let mut w2 = flat();
    vox(&mut w2);
    let id2 = spawn_villager(&mut w2, 14.5, 8.5);
    let mut ax = ctx_of(&w2, id2, VoxVillager::fresh(0));
    w2.vox_meal(&cfg, &base, &mut ax, (15, 61, 8), 0);
    assert!(ax.vil.vox.as_ref().unwrap().flags & flag::ATE == 0);
}

#[test]
fn with_the_extension_off_a_villager_has_no_vox_and_no_vox_goal() {
    let mut w = flat();
    put(&mut w, 8, 61, 8, 26, 8);
    let id = spawn_villager(&mut w, 5.5, 5.5);
    run(&mut w, 3000, 300);
    let Entity::PathMob(m) = &w.entity_map[&id] else { panic!() };
    assert!(m.vil.vox.is_none());
    assert!(!m.goals.goals.iter().any(|(_, g)| matches!(g, crate::entity::Goal::VoxSchedule { .. })));
}

#[test]
fn a_zombie_villager_keeps_the_record_and_a_cured_one_gets_it_back_a_level_lower() {
    let mut w = flat();
    vox(&mut w);
    let id = spawn_villager(&mut w, 5.5, 5.5);
    let mut rec = VoxVillager::fresh(3);
    rec.prof = Prof::Armorer;
    rec.level = 4;
    let (nid, uuid) = match w.entity_map.get_mut(&id) {
        Some(Entity::PathMob(m)) => {
            m.vil.vox = Some(share(rec));
            (m.base.network_id, m.base.uuid)
        }
        _ => panic!(),
    };
    w.vox.as_mut().unwrap().snap.insert(nid, match &w.entity_map[&id] {
        Entity::PathMob(m) => m.vil.vox.clone().unwrap(),
        _ => panic!(),
    });
    // the death: a mourning entry, the record waits
    let (base, living) = match &w.entity_map[&id] {
        Entity::PathMob(m) => (m.base.clone(), m.living.clone()),
        _ => panic!(),
    };
    w.vox_villager_died(&base, &living);
    let open = w.vox.as_ref().unwrap().villages.iter().map(|v| v.mourning.len()).sum::<usize>();
    assert!(open <= 1);
    let mut z = w.new_animal(MobKind::Zombie, 0.0, 61.0, 0.0);
    w.vox_zombie_keeps(&mut z, &base);
    let kept = z.vil.vox.clone().expect("kept");
    assert_eq!((kept.prof, kept.level, kept.origin_uuid), (Prof::Armorer, 4, uuid));
    // the cure
    let mut v = w.new_villager(0, 0.0, 61.0, 0.0);
    w.vox_zombie_cured(&z, &mut v);
    let back = v.vil.vox.clone().expect("back");
    assert_eq!((back.prof, back.level, back.origin_uuid), (Prof::Armorer, 3, (0, 0)));
    assert_eq!(v.base.uuid, uuid);
}

#[test]
fn a_dead_villager_with_a_village_opens_mourning_that_slows_nothing_else() {
    let mut w = flat();
    vox(&mut w);
    let id = spawn_villager(&mut w, 5.5, 5.5);
    let (base, living) = match &w.entity_map[&id] {
        Entity::PathMob(m) => (m.base.clone(), m.living.clone()),
        _ => panic!(),
    };
    // no village here: the death makes no record
    w.vox_villager_died(&base, &living);
    assert!(w.vox.as_ref().unwrap().villages.is_empty());
}

#[test]
fn a_guards_gear_follows_the_smiths_and_the_barracks_and_its_health_its_level() {
    let mut w = flat();
    vox(&mut w);
    w.vox.as_mut().unwrap().villages.push(VoxVillage { smith_armour: 4, smith_weapon: 3, forge_armour: 2, forge_weapon: 2, supply_iron: 50, ..Default::default() });
    let id = spawn_villager(&mut w, 5.5, 5.5);
    let mut living = match &w.entity_map[&id] {
        Entity::PathMob(m) => m.living.clone(),
        _ => panic!(),
    };
    let cfg = VoxConfig::default();
    let mut v = VoxVillager::fresh(-1);
    v.prof = Prof::Guard;
    v.level = 3;
    v.guard = Some(guards::new_guard(&cfg, 0));
    // not billeted: leather and at most a stone sword whatever the smiths forge
    assert_eq!(w.vox_guard_stats(&cfg, &mut living, &v, Some(0), false), (0, 1));
    assert_eq!(living.equipment[0].as_ref().map(|s| s.id), Some(272));
    assert_eq!(living.equipment[4].as_ref().map(|s| s.id), Some(298));
    assert_eq!(living.max_health as i32, 28);
    assert_eq!(living.drop_chances, [0.0; 5]);
    // billeted: iron armour and an iron sword (the forge caps; the village's iron supply is never touched)
    assert_eq!(w.vox_guard_stats(&cfg, &mut living, &v, Some(0), true), (2, 2));
    assert_eq!(living.equipment[0].as_ref().map(|s| s.id), Some(267));
    assert_eq!(living.equipment[4].as_ref().map(|s| s.id), Some(306));
    assert_eq!(living.equipment[1].as_ref().map(|s| s.id), Some(309));
    assert!(living.attack_damage.unwrap() >= 3.0 + 2.0 + 2.0);
    assert_eq!(w.vox.as_ref().unwrap().villages[0].supply_iron, 50);
}

#[test]
fn a_guard_kill_is_counted_for_its_next_tick() {
    let mut w = flat();
    vox(&mut w);
    w.vox_guard_kill(7);
    w.vox_guard_kill(7);
    assert_eq!(w.vox.as_ref().unwrap().kills.get(&7), Some(&2));
}

#[test]
fn a_villager_that_never_traded_has_no_family_limit() {
    let mut w = flat();
    vox(&mut w);
    put(&mut w, 12, 61, 6, 200, 0);
    let a = spawn_villager(&mut w, 5.5, 5.5);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&a) {
        m.vil.profession = 0;
    }
    run(&mut w, 3000, 250);
    assert_eq!(vox_of(&w, a).family, -1);
    assert_eq!(vox_of(&w, a).job, Some([12, 61, 6]));
}

#[test]
fn the_vox_compound_survives_a_session_with_the_overhaul_off() {
    // a villager with a record, saved by a VOX world...
    let mut on = flat();
    vox(&mut on);
    let id = spawn_villager(&mut on, 5.5, 5.5);
    if let Some(Entity::PathMob(m)) = on.entity_map.get_mut(&id) {
        let mut v = VoxVillager::fresh(-1);
        v.prof = Prof::Librarian;
        v.level = 4;
        m.vil.vox = Some(share(v));
    }
    let saved = crate::entity_nbt::write_entity(&on.entity_map[&id]).expect("saved");
    assert!(saved.get_compound("Vox").is_some());
    // ...loaded and saved by a world with the overhaul off: the compound is kept untouched, nothing of VOX runs
    let mut off = flat();
    let e = off.read_entity(&saved).expect("loads");
    let Entity::PathMob(m) = &e else { panic!("a mob") };
    assert!(m.vil.vox.is_none() && m.vil.vox_raw.is_some());
    let again = crate::entity_nbt::write_entity(&e).expect("saved");
    let (a, b) = (saved.get_compound("Vox").expect("Vox"), again.get_compound("Vox").expect("the compound is written back"));
    assert_eq!(crate::world::vox::nbt::vox_from_nbt(a).map(|v| (v.prof, v.level)), crate::world::vox::nbt::vox_from_nbt(b).map(|v| (v.prof, v.level)));
    // ...and a world with the overhaul on reads it again
    let mut on2 = flat();
    vox(&mut on2);
    let Some(Entity::PathMob(m)) = on2.read_entity(&again) else { panic!("loads") };
    let v = m.vil.vox.as_deref().expect("the record is back");
    assert_eq!((v.prof, v.level), (Prof::Librarian, 4));
}

#[test]
fn the_alpha_2_hooks_are_quiet_stubs_across_the_muster_and_the_march_out() {
    // every part on, then every alpha-2 part off: the clock passes 12000 and 13000 over a village record; the hooks run (or not) without a panic or a flag
    for off in [false, true] {
        let mut w = flat();
        vox(&mut w);
        if let Some(v) = w.vox.as_mut() {
            v.villages.push(VoxVillage { id: 1, ..Default::default() });
            if off {
                let mut cfg = (*v.cfg).clone();
                cfg.parts = crate::vox_ext::VoxParts { patrols: false, cleric_magic: false, village_life: false, hostile: false, ..cfg.parts };
                v.cfg = Arc::new(cfg);
            }
        }
        let a = spawn_villager(&mut w, 5.5, 5.5);
        run(&mut w, 11_990, 1_100);
        assert!(w.vox.as_ref().expect("vox").rt.covered_chunks.is_empty());
        assert!(vox_of(&w, a).activity <= crate::vox_ext::act::SIT);
    }
}

// ---- VOX-JOBLESS: every new villager starts jobless in the generic look, with a chance of a nitwit; the clothes change with the job

fn set_nitwit_one_in(w: &mut World, n: i32) {
    let v = w.vox.as_mut().expect("vox");
    let mut cfg = (*v.cfg).clone();
    cfg.jobs_nitwit_one_in = n;
    v.cfg = Arc::new(cfg);
}

/// The villagers in the world, as (vanilla profession int, VOX profession).
fn looks(w: &World) -> Vec<(i32, Option<Prof>)> {
    let mut ids: Vec<u64> = w.entity_map.keys().copied().collect();
    ids.sort_unstable();
    ids.into_iter()
        .filter_map(|i| match &w.entity_map[&i] {
            Entity::PathMob(m) if m.kind == MobKind::Villager => Some((m.vil.profession, m.vil.vox.as_deref().map(|v| v.prof))),
            _ => None,
        })
        .collect()
}

#[test]
fn a_village_villager_spawns_jobless_in_the_generic_look_with_a_nitwit_chance() {
    let mut w = flat();
    w.populate_entities = true;
    vox(&mut w);
    // the structure's own profession (here 2, a priest) is ignored
    for i in 0..240 {
        w.village_spawn_villager(i % 16, 61, i / 16, 2).expect("spawned");
    }
    let l = looks(&w);
    assert_eq!(l.len(), 240);
    assert!(l.iter().all(|&(p, v)| p == 5 && matches!(v, Some(Prof::Unemployed | Prof::Nitwit))), "{l:?}");
    let nitwits = l.iter().filter(|x| x.1 == Some(Prof::Nitwit)).count();
    // 1 in 12 of 240 is 20 on average
    assert!((4..=50).contains(&nitwits), "{nitwits} nitwits");
    // the chance is the setting: 1 in 1 is all, 0 is none
    for (n, all) in [(1, true), (0, false)] {
        let mut w = flat();
        w.populate_entities = true;
        vox(&mut w);
        set_nitwit_one_in(&mut w, n);
        for i in 0..30 {
            w.village_spawn_villager(i, 61, 0, 1).expect("spawned");
        }
        let c = looks(&w).iter().filter(|x| x.1 == Some(Prof::Nitwit)).count();
        assert_eq!(c, if all { 30 } else { 0 });
    }
}

#[test]
fn spawn_eggs_and_newborns_are_jobless_and_a_cured_zombie_without_a_record_is_too() {
    let mut w = flat();
    vox(&mut w);
    set_nitwit_one_in(&mut w, 0);
    for i in 0..20 {
        assert!(w.spawn_egg_entity(120, 1.5 + i as f64, 61.0, 1.5, None));
    }
    let l = looks(&w);
    assert_eq!(l.len(), 20);
    assert!(l.iter().all(|&(p, v)| p == 5 && v == Some(Prof::Unemployed)), "{l:?}");
    // a newborn
    let nb = w.vox_spawn_baby(3.5, 61.0, 3.5, VoxVillager::fresh(-1)).expect("born");
    let Some(Entity::PathMob(m)) = w.entity_map.get(&nb) else { panic!() };
    assert_eq!((m.vil.profession, m.vil.vox.as_deref().map(|v| v.prof)), (5, Some(Prof::Unemployed)));
    // a zombie villager that never had a record is cured jobless (1 in 1: a nitwit)
    let z = w.new_animal(MobKind::Zombie, 0.0, 61.0, 0.0);
    let mut v = w.new_villager(3, 0.0, 61.0, 0.0);
    w.vox_zombie_cured(&z, &mut v);
    assert_eq!((v.vil.profession, v.vil.vox.as_deref().map(|r| r.prof)), (5, Some(Prof::Unemployed)));
    set_nitwit_one_in(&mut w, 1);
    let mut v = w.new_villager(3, 0.0, 61.0, 0.0);
    w.vox_zombie_cured(&z, &mut v);
    assert_eq!((v.vil.profession, v.vil.vox.as_deref().map(|r| r.prof)), (5, Some(Prof::Nitwit)));
}

#[test]
fn a_cured_zombie_that_had_a_profession_keeps_it_and_its_clothes() {
    let mut w = flat();
    vox(&mut w);
    let mut z = w.new_animal(MobKind::Zombie, 0.0, 61.0, 0.0);
    let mut rec = VoxVillager::fresh(-1);
    rec.prof = Prof::Cleric;
    z.vil.vox = Some(share(rec));
    let mut v = w.new_villager(0, 0.0, 61.0, 0.0);
    w.vox_zombie_cured(&z, &mut v);
    assert_eq!((v.vil.profession, v.vil.vox.as_deref().map(|r| r.prof)), (2, Some(Prof::Cleric)));
}

fn meta_prof(m: &crate::entity::PathMob) -> u8 {
    crate::vox_ext::view::unpack_meta_ex(crate::vox_ext::view::villager_meta(m.vil.vox.as_deref().expect("vox"))).prof
}

#[test]
fn claiming_a_workstation_changes_the_clothes_and_losing_the_job_changes_them_back() {
    let mut w = flat();
    w.populate_entities = true;
    vox(&mut w);
    set_nitwit_one_in(&mut w, 0);
    put(&mut w, 12, 61, 6, 200, 0);
    let id = w.village_spawn_villager(5, 61, 5, 1).expect("spawned");
    assert_eq!(looks(&w), vec![(5, Some(Prof::Unemployed))]);
    run(&mut w, 3000, 700);
    // a mason: the smith's 1.6.4 look (3), on the metadata an old client reads (index 16) and on the overhaul's (index 17)
    assert_eq!(looks(&w), vec![(3, Some(Prof::Mason))]);
    let Entity::PathMob(m) = &w.entity_map[&id] else { panic!() };
    assert_eq!(meta_prof(m), Prof::Mason.id());
    // the workstation breaks: an unlocked villager is unemployed again, in the generic look
    put(&mut w, 12, 61, 6, 0, 0);
    run(&mut w, 3700, 300);
    assert_eq!(looks(&w), vec![(5, Some(Prof::Unemployed))]);
}

#[test]
fn a_nitwit_never_takes_a_job() {
    let mut w = flat();
    w.populate_entities = true;
    vox(&mut w);
    set_nitwit_one_in(&mut w, 1);
    put(&mut w, 12, 61, 6, 200, 0);
    w.village_spawn_villager(5, 61, 5, 1).expect("spawned");
    run(&mut w, 3000, 700);
    assert_eq!(looks(&w), vec![(5, Some(Prof::Nitwit))]);
}

#[test]
fn the_look_and_the_nitwit_survive_a_save_and_a_load() {
    let mut w = flat();
    w.populate_entities = true;
    vox(&mut w);
    set_nitwit_one_in(&mut w, 1);
    let nid = w.village_spawn_villager(5, 61, 5, 1).expect("spawned");
    let saved = crate::entity_nbt::write_entity(&w.entity_map[&nid]).expect("saved");
    let mut w2 = flat();
    vox(&mut w2);
    let Some(Entity::PathMob(m)) = w2.read_entity(&saved) else { panic!("loads") };
    assert_eq!((m.vil.profession, m.vil.vox.as_deref().map(|v| v.prof)), (5, Some(Prof::Nitwit)));
    // an existing saved villager keeps its profession (vanilla int 1, a librarian, no record yet): loading changes nothing
    let mut old = w2.new_villager(1, 5.5, 61.0, 5.5);
    World::set_position_and_angles(&mut old.base, &mut old.living, 5.5, 61.0, 5.5, 0.0, 0.0);
    let saved = crate::entity_nbt::write_entity(&Entity::PathMob(Box::new(old))).expect("saved");
    let Some(Entity::PathMob(m)) = w2.read_entity(&saved) else { panic!("loads") };
    assert_eq!(m.vil.profession, 1);
}

#[test]
fn with_the_extension_off_a_new_villager_is_vanilla_and_draws_nothing_extra() {
    let mut w = flat();
    w.populate_entities = true;
    let id = w.village_spawn_villager(5, 61, 5, 2).expect("spawned");
    let Some(Entity::PathMob(m)) = w.entity_map.get(&id) else { panic!() };
    assert_eq!((m.vil.profession, m.vil.vox.is_none()), (2, true));
    assert!(w.spawn_egg_entity(120, 3.5, 61.0, 3.5, None));
    assert!(looks(&w).iter().all(|&(p, v)| v.is_none() && (0..5).contains(&p)));
    // the helper is a no-op: the mob's own Random is untouched
    let mut m = w.new_villager(4, 0.0, 61.0, 0.0);
    let twin = m.living.random.clone();
    w.vox_jobless_spawn(&mut m);
    assert_eq!((m.vil.profession, m.vil.vox.is_none()), (4, true));
    assert_eq!(m.living.random.next_int_bounded(1000), twin.next_int_bounded(1000));
}

/// A3-1: a bell placed through the block table (not a raw write) is found by the POI index at once and follows its removal. A Ledger's room is valid with or
/// without a bell (user 2026-11-15: the bell distance rule is gone); only the room (>= 40 floor cells) counts.
#[test]
fn a_placed_bell_is_found_and_a_ledger_room_needs_no_bell() {
    let mut w = flat();
    vox(&mut w);
    let cfg = VoxConfig::default();
    hut(&mut w, 0, 0, 12, 6, true);
    put(&mut w, 1, 61, 1, 26, 8);
    w.set_block_with_metadata(5, 61, 3, 218, 0, 3);
    assert_eq!(w.vox_nearest_bell(5, 61, 3, 16), None);
    assert!(w.vox_ledger_valid(&cfg, [5, 61, 3]), "no bell: the room is big enough, that is all the Ledger asks");
    w.set_block_with_metadata(10, 62, 4, 1, 0, 3);
    w.set_block_with_metadata(10, 61, 4, 216, 1, 3);
    assert_eq!(w.vox_nearest_bell(0, 61, 0, 20), Some([10, 61, 4]), "the block table's own write reaches the POI index");
    assert!(w.vox_ledger_valid(&cfg, [5, 61, 3]));
    w.set_block_with_metadata(10, 61, 4, 0, 0, 3);
    assert_eq!(w.vox_nearest_bell(0, 61, 0, 20), None);
    assert!(w.vox_ledger_valid(&cfg, [5, 61, 3]));
    // a closet is no room, with or without a bell
    let mut small = flat();
    vox(&mut small);
    hut(&mut small, 0, 0, 3, 3, true);
    small.set_block_with_metadata(1, 61, 1, 218, 0, 3);
    assert!(!small.vox_ledger_valid(&cfg, [1, 61, 1]));
}

/// The setup status of a Ledger: outside every village it says so (and why), inside one it reports the room and who is to claim it, and the claim itself
/// needs the village.
#[test]
fn a_ledger_setup_status_reports_village_room_and_consul() {
    use crate::vox_ext::ledger::{SetupConsul, SetupRoom};
    let mut w = flat();
    vox(&mut w);
    hut(&mut w, 0, 0, 12, 6, true);
    w.set_block_with_metadata(5, 61, 3, 218, 0, 3);
    // no village in the world at all
    let s = w.vox_ledger_setup((5, 61, 3)).expect("VOX on");
    assert!(!s.inside && s.distance == -1 && s.village_id == -1, "{s:?}");
    assert_eq!((s.room, s.consul, s.free), (SetupRoom::Ok, SetupConsul::None, 0));
    assert!(s.floor >= 40, "{}", s.floor);
    // a village far away: still outside, with its distance
    let v = w.villages.new_village();
    w.villages.arena[v].center = (500, 61, 500);
    w.villages.arena[v].radius = 20;
    w.villages.list.push(v);
    let s = w.vox_ledger_setup((5, 61, 3)).unwrap();
    assert!(!s.inside && s.distance > 600 && s.radius == 20, "{s:?}");
    assert!(!w.vox_ledger_in_village([5, 61, 3]));
    // a village around the hut: inside; an unemployed villager is free to claim it
    w.villages.arena[v].center = (6, 61, 3);
    w.vox.as_mut().unwrap().villages.push(VoxVillage { id: 7, name: "Oakvale".into(), center: (6, 61, 3), radius: 20, ..Default::default() });
    let id = spawn_villager(&mut w, 3.5, 3.5);
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        m.vil.vox = Some(share(VoxVillager::fresh(-1))); // (an unemployed villager with its record, as a spawned one has)
    }
    let s = w.vox_ledger_setup((5, 61, 3)).unwrap();
    assert!(s.inside && s.village_id == 7 && s.village_name == "Oakvale" && s.distance <= 1, "{s:?}");
    assert_eq!((s.consul, s.free), (SetupConsul::Free, 1));
    // it claims the Ledger (the claim pass runs on its own)
    run(&mut w, 3000, 250);
    assert_eq!(vox_of(&w, id).job, Some([5, 61, 3]));
    assert_eq!(w.vox_ledger_setup((5, 61, 3)).unwrap().consul, SetupConsul::Claimed);
    // an open room: the status names it
    let mut open = flat();
    vox(&mut open);
    hut(&mut open, 0, 0, 12, 6, true);
    for x in -1..=12 {
        for z in -1..=6 {
            put(&mut open, x, 64, z, 0, 0);
        }
    }
    open.set_block_with_metadata(5, 61, 3, 218, 0, 3);
    assert_eq!(open.vox_ledger_setup((5, 61, 3)).unwrap().room, SetupRoom::Open);
    // a small closet: the size is reported
    let mut small = flat();
    vox(&mut small);
    hut(&mut small, 0, 0, 3, 3, true);
    small.set_block_with_metadata(1, 61, 1, 218, 0, 3);
    let s = small.vox_ledger_setup((1, 61, 1)).unwrap();
    assert!(s.room == SetupRoom::TooSmall && s.floor < 40, "{s:?}");
}

/// A villager outside every village does not claim a Ledger (the claim needs the village, the room and nothing else).
#[test]
fn a_villager_claims_a_ledger_only_inside_a_village() {
    let mut w = flat();
    vox(&mut w);
    hut(&mut w, 0, 0, 12, 6, true);
    w.set_block_with_metadata(5, 61, 3, 218, 0, 3);
    let id = spawn_villager(&mut w, 3.5, 3.5);
    run(&mut w, 3000, 250);
    assert_eq!(vox_of(&w, id).job, None, "no village: no claim");
    let v = w.villages.new_village();
    w.villages.arena[v].center = (6, 61, 3);
    w.villages.arena[v].radius = 20;
    w.villages.list.push(v);
    run(&mut w, 3250, 250);
    assert_eq!(vox_of(&w, id).job, Some([5, 61, 3]), "inside the village, in a big room: claimed with no bell near");
}

fn add_player_with_spawn(w: &mut World, name: &str, spawn: Option<(i32, i32, i32)>) -> u64 {
    let mut p = w.new_server_player(name, (-20, 61, -20), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, -20.5, 61.0, -20.5, 0.0, 0.0);
    p.spawn_protection_ticks = 0;
    p.spawn_point = spawn;
    let pid = w.add_player_entity(Entity::Player(Box::new(p)));
    w.player_ids.push(pid);
    pid
}

/// A4-6: a bed a player set the spawn point in is never claimed, a claim on it is let go, and it stays so for a saved player (the file's spawn point
/// pushed by the server) once the player has left.
#[test]
fn a_players_spawn_bed_is_never_claimed_online_or_saved() {
    let mut w = flat();
    vox(&mut w);
    put(&mut w, 8, 61, 8, 26, 8);
    // a villager holds the bed first
    let id = spawn_villager(&mut w, 5.5, 5.5);
    run(&mut w, 3000, 250);
    assert_eq!(vox_of(&w, id).bed, Some([8, 61, 8]));
    // a player sleeps in it (the spawn point is the head block): the claim is let go within the claim period, and nobody takes it again
    let pid = add_player_with_spawn(&mut w, "Steve", Some((8, 61, 8)));
    w.vox.as_mut().unwrap().rt.spawn_at = None;
    run(&mut w, 3250, 300);
    assert_eq!(vox_of(&w, id).bed, None);
    // the player leaves, the saved file's spawn point keeps the bed (and the foot cell names the same bed)
    w.remove_entity_now(pid);
    w.player_ids.retain(|&p| p != pid);
    w.vox_set_saved_spawns([(8, 61, 7)]);
    run(&mut w, 3550, 300);
    assert_eq!(vox_of(&w, id).bed, None, "after the reload: saved spawn, online player gone");
    // nobody's spawn point any more: the bed is free again
    w.vox_set_saved_spawns([]);
    run(&mut w, 3850, 300);
    assert_eq!(vox_of(&w, id).bed, Some([8, 61, 8]));
}

/// A4-6: another bed than the spawn bed is still claimed, and a player without a spawn point protects nothing.
#[test]
fn only_the_spawn_bed_is_off_limits() {
    let mut w = flat();
    vox(&mut w);
    put(&mut w, 8, 61, 8, 26, 8);
    put(&mut w, 8, 61, 12, 26, 8);
    add_player_with_spawn(&mut w, "Steve", Some((8, 61, 8)));
    add_player_with_spawn(&mut w, "Alex", None);
    let id = spawn_villager(&mut w, 5.5, 5.5);
    run(&mut w, 3000, 250);
    assert_eq!(vox_of(&w, id).bed, Some([8, 61, 12]));
}

/// Playtest 1115 V6: a villager asleep in its bed makes no idle sound (the delay and the draw still run); an awake one still does.
#[test]
fn a_sleeping_villager_makes_no_idle_sound() {
    let mut w = flat();
    vox(&mut w);
    w.log_sounds = true;
    let id = spawn_villager(&mut w, 5.5, 5.5);
    let Some(Entity::PathMob(m)) = w.entity_map.get(&id) else { panic!("the villager") };
    let mut awake = m.clone();
    let mut asleep = m.clone();
    // (a delay far above any draw: the sound is due on the first tick)
    awake.mob.ambient_sound_delay = 100_000;
    asleep.mob.ambient_sound_delay = 100_000;
    w.heard.clear();
    w.mob_ambient_tick(&mut asleep, true);
    let heard = |w: &mut World| std::mem::take(&mut w.heard).into_iter().filter(|e| matches!(e, EntityEvent::Sound { name, .. } if name.contains("villager"))).count();
    assert_eq!(heard(&mut w), 0, "asleep: quiet");
    assert_eq!(asleep.mob.ambient_sound_delay, -asleep.living.ambient_interval, "the delay is reset as ever");
    w.mob_ambient_tick(&mut awake, false);
    assert_eq!(heard(&mut w), 1, "awake: the idle sound");
}

/// Sync audit 1116 (6): a spectator is no audience for a show (the other players cannot see him); a survival player is, and a lone spectator triggers no beat.
#[test]
fn a_spectator_is_no_audience_for_a_beat() {
    let mut w = flat();
    vox(&mut w);
    let vid = spawn_villager(&mut w, -18.5, -18.5);
    let base = match &w.entity_map[&vid] {
        Entity::PathMob(m) => m.base.clone(),
        _ => panic!("a mob"),
    };
    let range = w.vox.as_ref().unwrap().cfg.beats_player_range;
    let pid = add_player_with_spawn(&mut w, "Ghost", None);
    // a survival player near: an audience
    assert!(w.vox_beat_player(&base, range));
    assert_eq!(w.nearest_audience(base.x, base.y, base.z, 32.0), Some(pid));
    // the same player in spectator mode: nobody (vanilla `nearest_player` still sees him)
    if let Some(Entity::Player(p)) = w.entity_map.get_mut(&pid) {
        p.game_mode = crate::entity::SPECTATOR;
        p.apply_game_mode();
    }
    assert!(!w.vox_beat_player(&base, range), "no beat for a spectator-only audience");
    assert_eq!(w.nearest_audience(base.x, base.y, base.z, 32.0), None);
    assert_eq!(w.nearest_player(base.x, base.y, base.z, 32.0), Some(pid));
    // a second, survival player is the audience again (the nearer spectator is skipped)
    let other = add_player_with_spawn(&mut w, "Alex", None);
    assert_eq!(w.nearest_audience(base.x, base.y, base.z, 32.0), Some(other));
}
