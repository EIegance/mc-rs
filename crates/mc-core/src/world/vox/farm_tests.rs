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
    v.locked = true;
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

// ---- H1 (review 2026-11-16, F5): roots, the seed cap, cell claims. Written without a compile: check the tick counts on the first run. ----

fn count(w: &World, id: u64, item: i32) -> i32 {
    vox_of(w, id).inventory.iter().filter(|s| s.id == item).map(|s| s.size).sum()
}

fn crops(w: &mut World, block: i32) -> i32 {
    (4..=8).flat_map(|x| (-1..=1).map(move |z| (x, z))).filter(|(x, z)| w.get_block(*x, 61, *z) == block).count() as i32
}

fn fill(w: &mut World, block: i32, meta: i32) {
    for x in 4..=8 {
        for z in -1..=1 {
            crop(w, x, z, block, meta);
        }
    }
}

/// Every crop block of the field ripens again (what growth does over a day), so a farmer harvests round after round inside one work window.
fn ripen(w: &mut World) {
    for x in 4..=8 {
        for z in -1..=1 {
            let id = w.get_block(x, 61, z);
            if matches!(id, 59 | 141 | 142) && w.get_block_metadata(x, 61, z) < 7 {
                crop(w, x, z, id, 7);
            }
        }
    }
}

#[test]
fn vox_h1_a_carrot_field_stays_full_over_many_harvest_rounds_and_the_pocket_grows() {
    let (mut w, id) = rig(VoxConfig { farm_check_ticks: 2, ..cfg0() }, 1, vec![]);
    // (the entity tick idles after 1200 ticks without a player position)
    w.players.push((0.0, 61.0, 0.0));
    // the review's case: a village around the composter that lost 40 % of its production
    super::super::chain_tests::village(&mut w, 0, 40);
    assert_eq!(w.vox_prod_loss(JOB), 40);
    // a field of five cells (the farmland outside the middle row is stone): a farmer reaches many harvest rounds inside one work day
    for x in 4..=8 {
        for z in [-1, 1] {
            put(&mut w, x, 60, z, 1, 0);
        }
        crop(&mut w, x, 0, 141, 7);
    }
    let mut t = 2500;
    for step in 0..60 {
        ripen(&mut w);
        run(&mut w, t, 100);
        t += 100;
        assert_eq!(crops(&mut w, 141), 5, "step {step}: every harvested cell is replanted, the field never thins");
    }
    // (a break event for each harvest: at least five rounds of the 5 cells)
    assert!(events(&w, 2001) >= 25, "{} harvests", events(&w, 2001));
    assert!(count(&w, id, 391) > 0, "the pocket grows: {:?}", vox_of(&w, id).inventory);
}

#[test]
fn vox_h1_bare_farmland_is_planted_from_the_harvest_and_seeds_never_fill_the_pocket() {
    // user 2026-11-16: no free seeds; the harvest's seeds plant the bare cells, the pocket holds at most farm.keep-seeds
    let cfg = VoxConfig { farm_keep_seeds: 4, ..cfg0() };
    let (mut w, id) = rig(cfg, 1, vec![]);
    w.players.push((0.0, 61.0, 0.0));
    // seven ripe stalks, eight bare cells at the start
    for x in 4..=8 {
        for z in -1..=1 {
            if (x + z) % 2 == 0 {
                crop(&mut w, x, z, 59, 7);
            }
        }
    }
    assert_eq!(stalks(&mut w), 7);
    let mut t = 2500;
    let mut trace = Vec::new();
    for _ in 0..60 {
        ripen(&mut w);
        run(&mut w, t, 100);
        t += 100;
        assert!(count(&w, id, 295) <= 4, "the pocket never holds more than farm.keep-seeds: {:?}", vox_of(&w, id).inventory);
        trace.push((stalks(&mut w), count(&w, id, 295)));
    }
    assert!(stalks(&mut w) > 7, "bare farmland got planted from the harvest's seeds: {trace:?}");
    // the surplus went into the composter's store and its fill: seeds still waiting, the fill, or bone meal made from it
    let s = w.vox.as_ref().unwrap().store_view(JOB).unwrap_or_else(|| panic!("the composter's store: {trace:?}"));
    let stored: i32 = s.items.iter().filter(|st| st.id == 295 || st.id == 351).map(|st| if st.id == 351 { 8 * st.size } else { st.size }).sum::<i32>() + i32::from(s.fill);
    assert!(stored > 0, "the surplus is in the store or its fill: {:?} fill {}", s.items, s.fill);
}

#[test]
fn vox_h1_a_farmer_with_nothing_to_plant_leaves_bare_farmland_bare() {
    let (mut w, id) = rig(cfg0(), 1, vec![]);
    run(&mut w, 4000, 600);
    assert_eq!((stalks(&mut w), count(&w, id, 295)), (0, 0), "no free seeds");
}

#[test]
fn vox_h1_two_farmers_never_claim_the_same_cell() {
    let (mut w, a) = rig(cfg0(), 1, vec![]);
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Farmer;
    v.job = Some(JOB);
    v.locked = true;
    let b = spawn(&mut w, 0.5, 1.5, v);
    fill(&mut w, 59, 7);
    // the claim table is sampled: a farmer holds at most one claim at a time, and both farmers got work
    for i in 0..30 {
        run(&mut w, 4000 + i * 50, 50);
        let claims = &w.vox.as_ref().unwrap().rt.places.slots;
        assert!(claims.held_by(a, super::super::places::Kind::Field).len() <= 1 && claims.held_by(b, super::super::places::Kind::Field).len() <= 1, "{:?}", claims.map);
    }
    assert!(count(&w, a, 296) > 0 && count(&w, b, 296) > 0, "both farmers harvested");
    assert_eq!(stalks(&mut w), 15, "every stalk replanted");
}

#[test]
fn vox_h1_a_full_pocket_still_replants() {
    let cfg = cfg0();
    let slots = cfg.food_inventory_slots;
    // a pocket full of something that neither stacks with wheat nor plants
    let (mut w, _id) = rig(cfg, 1, (0..slots).map(|_| ItemStack::new(4, 64, 0)).collect());
    crop(&mut w, 4, 0, 59, 7);
    run(&mut w, 4000, 1500);
    assert_eq!(w.get_block(4, 61, 0), 59, "replanted");
    // #14: the harvest the pocket could not hold lies on the ground, it did not vanish
    let dropped: i32 = w.entity_map.values().filter_map(|e| if let Entity::Item(i) = e { Some(&i.stack) } else { None }).filter(|st| st.id == 296).map(|st| st.size).sum();
    assert!(dropped > 0, "a wheat item entity lies near the field");
}

// ---- VOX-LIFE (playtest 0716 item 16): a 9x9 field, the 1.14 farmer's pacing ----

/// What one run over a 9x9 field measured (ticks counted from the first tick of the run).
#[derive(Debug, Default)]
struct FieldRun {
    /// Harvest events seen, the tick of the first and of the last one, the longest gap between two harvests.
    harvests: usize,
    first: i64,
    last: i64,
    max_gap: i64,
    /// Blocks walked (sum of the tick-to-tick steps in x, z), and how often the farmer's claim moved to another cell.
    walked: f64,
    claims: usize,
    /// Farmland cells left of the 80 at the end, stalks standing (replanted).
    farmland: usize,
    stalks: usize,
}

/// 9x9 farmland (x 4..=12, z -4..=4) with the composter in the middle (8, 61, 0) on a stone block; every cell ripe wheat; one farmer with seeds at the west edge.
fn field9(cfg: VoxConfig) -> (World, u64) {
    let mut w = flat(cfg);
    w.log_sounds = true;
    let comp = [8, 61, 0];
    put(&mut w, comp[0], comp[1], comp[2], i32::from(Prof::Farmer.workstation().unwrap()), 0);
    for x in 4..=12 {
        for z in -4..=4 {
            if (x, z) != (8, 0) {
                put(&mut w, x, 60, z, 60, 7);
                put(&mut w, x, 61, z, 59, 7);
            }
        }
    }
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Farmer;
    v.job = Some(comp);
    v.locked = true;
    v.level = 1;
    v.inventory = vec![ItemStack::new(295, 8, 0)];
    let id = spawn(&mut w, 2.5, 0.5, v);
    w.players.push((8.0, 61.0, 0.0));
    (w, id)
}

fn run_field(w: &mut World, id: u64, ticks: i64) -> FieldRun {
    let mut r = FieldRun::default();
    let start = 2500;
    let (mut seen, mut last_at, mut claim) = (0usize, 0i64, None);
    let mut prev = {
        let b = w.entity_map[&id].base();
        (b.x, b.z)
    };
    for k in 0..ticks {
        w.time = start + k;
        w.day_time = start + k;
        w.vox_tick();
        w.tick_entities();
        let b = w.entity_map[&id].base();
        r.walked += ((b.x - prev.0).powi(2) + (b.z - prev.1).powi(2)).sqrt();
        prev = (b.x, b.z);
        let now = events(w, 2001);
        if now > seen {
            if seen == 0 {
                r.first = k;
            } else {
                r.max_gap = r.max_gap.max(k - last_at);
            }
            (seen, last_at, r.last) = (now, k, k);
        }
        let mine = w.vox.as_ref().unwrap().rt.places.slots.held_by(id, super::super::places::Kind::Field).first().copied();
        if mine.is_some() && mine != claim {
            r.claims += 1;
        }
        if mine.is_some() {
            claim = mine;
        }
        if seen >= 80 && k > r.last + 5 {
            break;
        }
    }
    r.harvests = seen;
    r.farmland = (4..=12).flat_map(|x| (-4..=4).map(move |z| (x, z))).filter(|c| *c != (8, 0) && w.get_block(c.0, 60, c.1) == 60).count();
    r.stalks = (4..=12).flat_map(|x| (-4..=4).map(move |z| (x, z))).filter(|c| *c != (8, 0) && w.get_block(c.0, 61, c.1) == 59).count();
    r
}

/// The tick (from the start of the run) by which all 80 cells of the 9x9 field are harvested and replanted.
const LAST_HARVEST_MAX: i64 = 1600;

#[test]
fn voxlife_a_9x9_field_is_harvested_and_replanted_without_oscillation() {
    let (mut w, id) = field9(cfg0());
    let r = run_field(&mut w, id, 4500);
    assert_eq!(r.harvests, 80, "every ripe cell is harvested: {r:?}");
    assert_eq!((r.farmland, r.stalks), (80, 80), "no trampled farmland, every cell replanted: {r:?}");
    assert!(r.last <= LAST_HARVEST_MAX, "the field is done in time: {r:?}");
    assert!(r.max_gap <= 70, "no long pause between two cells: {r:?}");
    // (it sweeps the field: a block or two a cell, not a zig-zag over the whole field every cell)
    assert!(r.walked <= 100.0, "no oscillation, short paths: {r:?}");
    // (one claim a cell, a few lost to another walk)
    assert!(r.claims <= 80 + 8, "the re-target count is bounded: {r:?}");
}

#[test]
fn voxlife_the_farmer_takes_the_cell_nearest_to_itself_not_the_next_of_the_list() {
    let (mut w, id) = field9(cfg0());
    // two ripe stalks at the two far corners, all the rest of the field young; the farmer stands beside the east one (the list starts at the composter)
    for x in 4..=12 {
        for z in -4..=4 {
            if (x, z) != (8, 0) {
                put(&mut w, x, 61, z, 59, 1);
            }
        }
    }
    put(&mut w, 4, 61, -4, 59, 7);
    put(&mut w, 12, 61, 4, 59, 7);
    if let Some(crate::entity::Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        crate::world::World::set_position_and_angles(&mut m.base, &mut m.living, 13.5, 61.0, 4.5, 0.0, 0.0);
    }
    for k in 0..400 {
        run(&mut w, 2500 + k, 1);
        let (far, near) = (w.get_block_metadata(4, 61, -4), w.get_block_metadata(12, 61, 4));
        if near == 0 || far == 0 {
            assert_eq!((near, far), (0, 7), "the cell beside the farmer comes first");
            return;
        }
    }
    panic!("nothing was harvested in 400 ticks");
}

#[test]
fn voxlife_a_cell_behind_walls_is_given_up_fast_and_the_rest_of_the_field_goes_on() {
    let (mut w, id) = field9(cfg0());
    for x in 4..=12 {
        for z in -4..=4 {
            if (x, z) != (8, 0) {
                put(&mut w, x, 61, z, 59, 1);
            }
        }
    }
    // a ripe stalk walled in on all four sides (two blocks high), and a ripe one in the open
    put(&mut w, 11, 61, -3, 59, 7);
    for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        for y in 61..=63 {
            put(&mut w, 11 + dx, y, -3 + dz, 1, 0);
        }
    }
    put(&mut w, 5, 61, 3, 59, 7);
    let mut done_at = None;
    for k in 0..900 {
        run(&mut w, 2500 + k, 1);
        if w.get_block_metadata(5, 61, 3) == 0 {
            done_at = Some(k);
            break;
        }
    }
    let at = done_at.expect("the open stalk is harvested");
    assert!(at <= 600, "the open stalk is not held up by the walled-in one ({at} ticks)");
    let claims = &w.vox.as_ref().unwrap().rt.places.slots;
    assert!(claims.held_by(id, super::super::places::Kind::Field).len() <= 1, "{:?}", claims.map);
}

/// Playtest review (MED): a field behind a wall with one gap far off needs a detour (the straight-line distance grows for a while). The farmer walks round
/// and harvests; the detour is no reason to drop the cell from today's list.
#[test]
fn voxlife_a_detour_round_a_fence_does_not_empty_the_field() {
    let (mut w, id) = field9(cfg0());
    for x in 4..=12 {
        for z in -4..=4 {
            if (x, z) != (8, 0) {
                put(&mut w, x, 61, z, 59, 1);
            }
        }
    }
    // a wall across the field at x = 9 from z -4 to 3 (gap at z = 4), the ripe stalk east of it, beside the composter's row
    for z in -4..=3 {
        for y in 61..=63 {
            put(&mut w, 9, y, z, 1, 0);
        }
    }
    put(&mut w, 11, 61, 0, 59, 7);
    let mut done_at = None;
    for k in 0..1800 {
        run(&mut w, 2500 + k, 1);
        if w.get_block_metadata(11, 61, 0) == 0 {
            done_at = Some(k);
            break;
        }
    }
    let at = done_at.expect("the stalk behind the wall is harvested after the detour");
    assert!(at <= 1500, "{at}");
    let _ = id;
}

// ---- VOX-LIFE-2 (playtest 0717 item 23): empty farmland is planted from the pocket or the station's store ----

#[test]
fn voxlife2_a_farmer_plants_all_the_empty_farmland_from_the_station_store() {
    let (mut w, id) = rig(cfg0(), 1, vec![]);
    w.players.push((0.0, 61.0, 0.0));
    // a new field: 15 empty farmland cells, nothing in the pocket, 20 seeds that the player put into the station
    w.vox.as_mut().unwrap().store_put(JOB, Prof::Farmer.id(), &ItemStack::new(295, 20, 0));
    assert_eq!(stalks(&mut w), 0);
    run(&mut w, 4000, 3500);
    assert_eq!(stalks(&mut w), 15, "every empty cell is planted");
    assert_eq!(count(&w, id, 295), 0, "the seeds came out of the store, not out of the air");
    // (what the farmer composted at the end of its pass is gone from the store too: 5 were left over, at most)
    let left = w.vox.as_ref().unwrap().store_count(JOB, 295, 0);
    assert!(left <= 5, "{left} seeds left in the store");
}

#[test]
fn voxlife2_the_store_gives_carrots_and_potatoes_too_and_the_pocket_goes_first() {
    let (mut w, id) = rig(cfg0(), 1, vec![ItemStack::new(392, 2, 0)]);
    w.players.push((0.0, 61.0, 0.0));
    w.vox.as_mut().unwrap().store_put(JOB, Prof::Farmer.id(), &ItemStack::new(391, 30, 0));
    run(&mut w, 4000, 3500);
    // two potatoes from the pocket first (the best planting item of a pocket), then the carrots of the store: both crops stand
    assert_eq!(crops(&mut w, 142), 2, "the pocket's potatoes");
    assert_eq!(crops(&mut w, 141), 13, "the store's carrots do the rest");
    assert_eq!(count(&w, id, 392), 0);
}

#[test]
fn voxlife2_without_seeds_anywhere_the_empty_farmland_stays_empty() {
    let (mut w, id) = rig(cfg0(), 1, vec![]);
    w.players.push((0.0, 61.0, 0.0));
    w.vox.as_mut().unwrap().store_put(JOB, Prof::Farmer.id(), &ItemStack::new(297, 5, 0));
    run(&mut w, 4000, 1500);
    assert_eq!((stalks(&mut w), count(&w, id, 295)), (0, 0), "bread is no seed");
}
