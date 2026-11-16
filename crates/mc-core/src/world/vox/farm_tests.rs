//! VOX alpha 5, A5-5 tests (`farm.rs`): a farmer tends its fields like 1.14 (harvest, replant, plant, bone meal at level 3, the composter), the field list.

use super::super::walk_tests::{flat, put, run, spawn, vox_of};
use super::*;
use crate::vox_ext::VoxVillager;

const JOB: [i32; 3] = [2, 61, 0];

fn cfg0() -> VoxConfig {
    VoxConfig { schedule_offset: 0, ..Default::default() }
}

/// A world with a composter at `JOB`, farmland at y 60 over x 4..=8, z -1..=1 and a farmer (level `level`, `inv` in its pocket) at its feet.
fn rig(cfg: VoxConfig, level: i32, inv: Vec<ItemStack>) -> (World, u64) {
    let mut w = flat(cfg);
    w.log_sounds = true;
    put(&mut w, JOB[0], JOB[1], JOB[2], i32::from(Prof::Farmer.workstation().unwrap()), 0);
    for x in 4..=8 {
        for z in -1..=1 {
            put(&mut w, x, 60, z, 60, 7);
        }
    }
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Farmer;
    v.job = Some(JOB);
    v.level = level;
    v.inventory = inv;
    let id = spawn(&mut w, 0.5, 0.5, v);
    (w, id)
}

fn crop(w: &mut World, x: i32, z: i32, id: i32, meta: i32) {
    put(w, x, 61, z, id, meta);
}

fn events(w: &World, event: i32) -> usize {
    w.heard.iter().filter(|e| matches!(e, EntityEvent::WorldEvent { event: ev, .. } if *ev == event)).count()
}

fn stalks(w: &mut World) -> i32 {
    (4..=8).flat_map(|x| (-1..=1).map(move |z| (x, z))).filter(|(x, z)| w.get_block(*x, 61, *z) == 59).count() as i32
}

#[test]
fn vox_a5_a_farmer_harvests_ripe_wheat_replants_it_and_plants_empty_farmland() {
    let (mut w, id) = rig(cfg0(), 1, vec![ItemStack::new(295, 4, 0)]);
    // three ripe stalks, one unripe, the rest empty farmland
    for (x, z) in [(4, -1), (5, 0), (6, 1)] {
        crop(&mut w, x, z, 59, 7);
    }
    crop(&mut w, 7, 0, 59, 2);
    run(&mut w, 4000, 3000);
    for (x, z) in [(4, -1), (5, 0), (6, 1)] {
        assert_eq!((w.get_block(x, 61, z), w.get_block_metadata(x, 61, z)), (59, 0), "replanted at {x},{z}");
    }
    assert_eq!(w.get_block_metadata(7, 61, 0), 2, "an unripe crop is left alone");
    let planted = stalks(&mut w);
    assert!(planted >= 5, "the seeds plant empty farmland ({planted} stalks)");
    let v = vox_of(&w, id);
    assert!(v.inventory.iter().any(|s| s.id == 296 && s.size >= 3), "the harvest is in the pocket: {:?}", v.inventory);
    assert!(events(&w, 2001) >= 3, "block-break particles for each stalk");
    assert!(v.flags & crate::vox_ext::types::flag::WORKED != 0);
}

#[test]
fn vox_a5_a_farmer_without_seeds_still_replants_what_it_harvests() {
    let (mut w, _id) = rig(cfg0(), 1, vec![]);
    crop(&mut w, 4, 0, 59, 7);
    run(&mut w, 4000, 1500);
    assert_eq!(w.get_block(4, 61, 0), 59, "the harvest's own seed replants");
}

#[test]
fn vox_a5_a_level_three_farmer_uses_bone_meal_from_its_store_on_an_unripe_crop() {
    let (mut w, _id) = rig(cfg0(), 3, vec![]);
    crop(&mut w, 5, 0, 59, 0);
    w.vox.as_mut().unwrap().store_put(JOB, Prof::Farmer.id(), &ItemStack::new(351, 2, 15));
    run(&mut w, 4000, 1500);
    // (the wheat grows 2..5 stages a time; a ripe one is harvested and replanted: either way the bone meal was used)
    let left = w.vox.as_ref().unwrap().store_count(JOB, 351, 15);
    assert!(left < 2, "bone meal taken from the store ({left} left)");
    assert!(events(&w, 2005) >= 1, "the growth particles");
}

#[test]
fn vox_a5_a_level_one_farmer_keeps_the_bone_meal() {
    let (mut w, _id) = rig(cfg0(), 1, vec![]);
    crop(&mut w, 5, 0, 59, 0);
    w.vox.as_mut().unwrap().store_put(JOB, Prof::Farmer.id(), &ItemStack::new(351, 2, 15));
    run(&mut w, 4000, 1500);
    assert_eq!((w.vox.as_ref().unwrap().store_count(JOB, 351, 15), w.get_block_metadata(5, 61, 0), events(&w, 2005)), (2, 0, 0));
}

#[test]
fn vox_a5_a_pass_without_work_composts_the_extra_seeds_and_rests() {
    let cfg = VoxConfig { farm_compost_chance: 100, ..cfg0() };
    let (mut w, id) = rig(cfg, 1, vec![ItemStack::new(295, 40, 0)]);
    // one unripe stalk; the empty farmland gets planted first, the pocket keeps 16 seeds and the rest goes into the composter
    crop(&mut w, 5, 0, 59, 1);
    run(&mut w, 4000, 4000);
    let v = vox_of(&w, id);
    let seeds: i32 = v.inventory.iter().filter(|s| s.id == 295).map(|s| s.size).sum();
    let grown = stalks(&mut w);
    let store = w.vox.as_ref().unwrap().store_view(JOB).expect("a store");
    let composted = i32::from(store.fill) + 8 * store.count(351, 15);
    assert_eq!(seeds, 16, "the pocket keeps farm.keep-seeds");
    // (every seed is in the ground, in the pocket or composted; the stalk that stood there from the start was not planted)
    assert_eq!(40 - (grown - 1) - seeds, composted, "ground {} fill {} bone meal {}", grown, store.fill, store.count(351, 15));
    assert!(store.count(351, 15) >= 1 || composted > 0, "something went into the fill");
    let f = &w.vox.as_ref().unwrap().rt.fields[&id];
    assert!(f.rest_until > 4000, "the farmer rests after the pass");
}

#[test]
fn vox_a5_the_field_list_is_capped_and_nearest_first() {
    let cfg = VoxConfig { farm_max_cells: 4, ..cfg0() };
    let (mut w, _id) = rig(cfg, 1, vec![]);
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    let cells = w.vox_field_scan(&cfg, JOB);
    assert_eq!(cells.len(), 4);
    assert_eq!(cells[0], [4, 60, 0], "the cell nearest the composter first: {cells:?}");
    let d2 = |c: &[i32; 3]| (c[0] - JOB[0]).pow(2) + (c[2] - JOB[2]).pow(2);
    assert!(cells.windows(2).all(|p| d2(&p[0]) <= d2(&p[1])), "{cells:?}");
}

#[test]
fn vox_a5_a_farmer_with_no_farmland_works_at_the_composter_and_makes_no_list_twice() {
    let mut w = flat(cfg0());
    put(&mut w, JOB[0], JOB[1], JOB[2], i32::from(Prof::Farmer.workstation().unwrap()), 0);
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Farmer;
    v.job = Some(JOB);
    let id = spawn(&mut w, 0.5, 0.5, v);
    run(&mut w, 4000, 400);
    let f = w.vox.as_ref().unwrap().rt.fields.get(&id).expect("the empty list is remembered");
    assert!(f.cells.is_empty() && f.rest_until == 24000, "{f:?}");
    assert!(!w.vox_farm_wanted(id), "no field phase today");
    w.time = 24001;
    w.day_time = 24001;
    assert!(w.vox_farm_wanted(id), "a new day makes a new list");
}

#[test]
fn vox_a5_with_village_work_off_the_alpha_two_farmer_runs_and_no_list_is_made() {
    let mut cfg = cfg0();
    cfg.parts.work = false;
    let (mut w, _id) = rig(cfg, 1, vec![ItemStack::new(295, 4, 0)]);
    crop(&mut w, 4, 0, 59, 7);
    run(&mut w, 4000, 600);
    assert!(w.vox.as_ref().unwrap().rt.fields.is_empty());
}

#[test]
fn vox_a5_the_planting_item_is_the_one_held_most() {
    let inv = vec![ItemStack::new(295, 3, 0), ItemStack::new(391, 5, 0), ItemStack::new(392, 5, 0)];
    assert_eq!(best_planting(&inv), Some(391));
    assert_eq!(best_planting(&[ItemStack::new(296, 9, 0)]), None);
    assert_eq!((crop_block(392), crop_block(296)), (Some(142), None));
    assert_eq!((compost_excess(30, 16), compost_excess(10, 16), compost_excess(5, -1)), (14, 0, 5));
}
