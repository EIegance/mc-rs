//! Regression tests of the VOX bug audit 2026-11-15 (the high and medium findings, one scenario each).

use super::*;
use crate::block_entity::BlockEntity;
use crate::chunk::{Chunk, Section};
use crate::entity::PathMob;
use crate::item::ItemStack;
use crate::nbt::{Nbt, NbtCompound};
use crate::vox_ext::{VoxVillage, VoxWorld};
use std::sync::Arc;

fn put(w: &mut World, x: i32, y: i32, z: i32, id: i32) {
    let c = w.chunks.get_mut(&(x >> 4, z >> 4)).expect("chunk");
    let s = c.sections[(y >> 4) as usize].get_or_insert_with(|| Box::new(Section::new((y >> 4) << 4, true)));
    s.set_block(x & 15, y & 15, z & 15, id);
}

fn world(with_vox: bool) -> World {
    let mut w = World::new(true);
    for cx in -2..=2 {
        for cz in -2..=2 {
            w.insert_chunk(Chunk::empty(cx, cz));
        }
    }
    for x in -32..32 {
        for z in -32..32 {
            for y in 0..=60 {
                put(&mut w, x, y, z, 1);
            }
        }
    }
    w.difficulty = 2;
    if with_vox {
        install(&mut w);
    }
    w
}

fn install(w: &mut World) {
    w.vox = Some(Box::new(VoxWorld::new(Arc::new(VoxConfig::default()))));
}

fn spawn(w: &mut World, x: f64, z: f64, make: impl FnOnce(&mut PathMob)) -> u64 {
    let mut m = w.new_villager(0, x, 61.0, z);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
    make(&mut m);
    w.add_entity_id(Entity::PathMob(Box::new(m))).expect("the chunk is loaded")
}

fn mob(w: &World, id: u64) -> &PathMob {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m,
        _ => panic!("a mob"),
    }
}

fn village(w: &mut World, last_day: i64, happiness: i32) {
    let v = w.villages.new_village();
    w.villages.arena[v].center = (5, 61, 5);
    w.villages.arena[v].radius = 20;
    w.villages.list.push(v);
    w.vox.as_mut().expect("VOX").villages.push(VoxVillage { id: 1, happiness, last_day, last_cycle: -1, center: (5, 61, 5), radius: 20, ..Default::default() });
}

/// Finding 1: the spawn area's villagers load while the overhaul is still off; installing it afterwards turns their raw records into records.
#[test]
fn a_villager_loaded_before_the_overhaul_was_installed_gets_its_record() {
    let mut on = world(true);
    let id = spawn(&mut on, 5.5, 5.5, |m| {
        let mut v = VoxVillager::fresh(-1);
        v.prof = Prof::Librarian;
        v.level = 4;
        m.vil.vox = Some(share(v));
    });
    let saved = crate::entity_nbt::write_entity(&on.entity_map[&id]).expect("saved");
    // the world loads its chunk with the switch still off
    let mut w = world(false);
    let e = w.read_entity(&saved).expect("loads");
    w.add_loaded_entity(e);
    let id = w.next_entity_id;
    assert!(mob(&w, id).vil.vox.is_none() && mob(&w, id).vil.vox_raw.is_some());
    install(&mut w);
    w.vox_adopt_loaded(false);
    let m = mob(&w, id);
    let v = m.vil.vox.as_deref().expect("the record is read");
    assert!(m.vil.vox_raw.is_none() && v.prof == Prof::Librarian && v.level == 4);
    // and the villager ticks as a VOX villager (not "newer format")
    for t in 1..=50 {
        w.time = t;
        w.day_time = t;
        w.vox_tick();
        w.tick_entities();
    }
    assert_eq!(mob(&w, id).vil.vox.as_deref().map(|v| v.prof), Some(Prof::Librarian));
}

#[test]
fn adopting_leaves_a_newer_format_raw_and_makes_a_new_world_villager_jobless() {
    let mut w = world(false);
    let mut raw = NbtCompound::new();
    raw.put("V", Nbt::Byte(99));
    let newer = spawn(&mut w, 5.5, 5.5, |m| m.vil.vox_raw = Some(Arc::new(raw)));
    let plain = spawn(&mut w, -5.5, 5.5, |_| {});
    install(&mut w);
    w.vox_adopt_loaded(true);
    assert!(mob(&w, newer).vil.vox.is_none() && mob(&w, newer).vil.vox_raw.is_some());
    let v = mob(&w, plain).vil.vox.as_deref().expect("jobless record");
    assert!(matches!(v.prof, Prof::Unemployed | Prof::Nitwit));
    // an existing world's villager without a record is left to the tick (its family is kept there)
    let mut w = world(false);
    let plain = spawn(&mut w, 5.5, 5.5, |_| {});
    install(&mut w);
    w.vox_adopt_loaded(false);
    assert!(mob(&w, plain).vil.vox.is_none());
    // no overhaul: nothing happens
    let mut off = world(false);
    off.vox_adopt_loaded(true);
}

/// Finding 2: a villager's chest edit marks its chunk changed (the autosave writes it).
#[test]
fn a_villager_taking_from_or_putting_into_a_chest_marks_the_chunk_dirty() {
    let mut w = world(true);
    let cfg = VoxConfig::default();
    let c = [5, 61, 5];
    put(&mut w, 5, 61, 5, 54);
    if let Some(BlockEntity::Chest(ch)) = w.get_block_entity(5, 61, 5) {
        ch.inventory[0] = Some(ItemStack::new(297, 4, 0));
    }
    let dirty = |w: &mut World| w.chunks.get_mut(&(0, 0)).expect("chunk").dirty;
    w.chunks.get_mut(&(0, 0)).expect("chunk").dirty = false;
    let mut inv = Vec::new();
    assert!(w.vox_chest_take(&cfg, c, &mut inv, 5) > 0);
    assert!(dirty(&mut w), "the take is saved");
    w.chunks.get_mut(&(0, 0)).expect("chunk").dirty = false;
    assert_eq!(w.vox_chest_take(&cfg, [9, 61, 9], &mut inv, 5), 0);
    assert!(!dirty(&mut w), "no chest, nothing changed");
    assert!(w.vox_chest_put(c, ItemStack::new(297, 1, 0)));
    assert!(dirty(&mut w), "the put is saved");
}

/// Finding 3: a village whose pass of the day ran before a save is not passed again after the reload (`last_pass_day` is runtime only).
#[test]
fn the_village_pass_of_a_day_does_not_run_twice_across_a_reload() {
    let run = |last_day: i64| {
        let mut w = world(true);
        village(&mut w, last_day, 3);
        spawn(&mut w, 5.5, 5.5, |m| m.vil.vox = Some(share(VoxVillager::fresh(-1))));
        w.time = 24100;
        w.day_time = 24100;
        w.vox_tick();
        let r = &w.vox.as_ref().expect("VOX").villages[0];
        (r.happiness, r.last_day)
    };
    let (h, d) = run(-1);
    assert!(h != 3 && d == 1, "a fresh day runs the pass: {h} {d}");
    let (h, d) = run(1);
    assert_eq!((h, d), (3, 1), "the day's pass already ran for this village");
}

/// Finding 4: in a world with bands, the POIs above 255 and below 0 are seen.
#[test]
fn a_bell_above_the_core_band_and_a_block_below_it_are_seen() {
    let mut w = World::new(true);
    w.set_bounds(mc_worldgen_config::WorldBounds::TALL);
    w.insert_chunk(Chunk::empty(0, 0));
    install(&mut w);
    // (playtest 1115 V1: the bells hang, from a stone block above)
    assert!(w.set_block_with_metadata(3, 301, 3, 1, 0, 3));
    assert!(w.set_block_with_metadata(4, -49, 4, 1, 0, 3));
    assert!(w.set_block_with_metadata(3, 300, 3, 216, 1, 3));
    assert!(w.set_block_with_metadata(4, -50, 4, 216, 1, 3));
    assert_eq!(w.vox_block(3, 300, 3), 216);
    assert_eq!(w.vox_block(4, -50, 4), 216);
    assert_eq!(w.vox_block(4, 600, 4), 0, "outside the world is air");
    assert_eq!(w.vox_nearest_bell(3, 300, 3, 8), Some([3, 300, 3]));
    assert_eq!(w.vox_nearest_bell(4, -50, 4, 8), Some([4, -50, 4]));
    // a list built again from the chunk (after a reload) still has them
    w.vox_poi_forget_chunk(0, 0);
    assert_eq!(w.vox_nearest_bell(3, 300, 3, 8), Some([3, 300, 3]));
    assert_eq!(w.vox_nearest_bell(4, -50, 4, 8), Some([4, -50, 4]));
}

/// Finding 5: a village whose Ledger block is gone loses its Ledger.
#[test]
fn a_broken_ledger_block_clears_the_ledger_of_the_village() {
    let mut w = world(true);
    let ledger = mc_backports::ids::LEDGER as i32;
    let at = crate::chunk::BlockPos { x: 3, y: 61, z: 3 };
    w.vox.as_mut().expect("VOX").villages.push(VoxVillage { id: 1, ledger: Some(at), ..Default::default() });
    put(&mut w, 3, 61, 3, ledger);
    w.vox_ledgers_check();
    assert!(w.vox.as_ref().expect("VOX").villages[0].ledger.is_some(), "the block is there");
    put(&mut w, 3, 61, 3, 0);
    w.vox_ledgers_check();
    assert!(w.vox.as_ref().expect("VOX").villages[0].ledger.is_none(), "the block is gone");
    // a Ledger in a chunk that is not loaded is kept
    w.vox.as_mut().expect("VOX").villages[0].ledger = Some(crate::chunk::BlockPos { x: 500, y: 61, z: 500 });
    w.vox_ledgers_check();
    assert!(w.vox.as_ref().expect("VOX").villages[0].ledger.is_some());
}

/// Finding 6: a village without a Ledger lists its villagers (the Needs tab and the Ledger numbers).
#[test]
fn a_village_without_a_ledger_still_lists_its_villagers() {
    let mut w = world(true);
    village(&mut w, -1, 50);
    let id = spawn(&mut w, 5.5, 5.5, |m| m.vil.vox = Some(share(VoxVillager::fresh(-1))));
    let (_, villagers) = w.vox_village_stats(0).expect("stats");
    assert_eq!(villagers.iter().map(|v| v.eid).collect::<Vec<_>>(), vec![id]);
}

/// COMPAT audit 1116 (8): a `Vox` record that does not parse (not newer, not an unknown profession: here it has no keys at all) is kept raw and saved back unchanged.
#[test]
fn compat_a_a_vox_record_that_fails_to_parse_is_saved_back_unchanged() {
    let mut on = world(true);
    let id = spawn(&mut on, 5.5, 5.5, |m| m.vil.vox = Some(share(VoxVillager::fresh(-1))));
    let mut saved = crate::entity_nbt::write_entity(&on.entity_map[&id]).expect("saved");
    let mut broken = NbtCompound::new();
    broken.put("Mystery", Nbt::Int(7));
    assert!(crate::world::vox::nbt::vox_from_nbt(&broken).is_none(), "the compound does not parse");
    saved.put("Vox", Nbt::Compound(broken.clone()));
    let mut w = world(true);
    let e = w.read_entity(&saved).expect("loads");
    w.add_loaded_entity(e);
    let id = w.next_entity_id;
    assert!(mob(&w, id).vil.vox.is_none() && mob(&w, id).vil.vox_raw.is_some(), "kept raw");
    let again = crate::entity_nbt::write_entity(&w.entity_map[&id]).expect("saved again");
    let back = again.get_compound("Vox").expect("the record is written back");
    assert_eq!(back.get_int("Mystery"), Some(7));
    assert!(!back.contains("V"));
}
