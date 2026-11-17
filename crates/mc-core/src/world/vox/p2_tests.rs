//! VOX audit 1116, package P2 (walk / pick): the retry wait that doubles, the pruned give-up table, the carrier that ends a given-up delivery, the guard's way out of a
//! sealed bed.

use super::guards::guard_bed;
use super::walk::unreach;
use super::walk_tests::{flat, put, run, spawn, vox_of};
use super::*;
use crate::vox_ext::types::flag;

#[test]
fn p2_the_retry_wait_doubles_with_each_give_up_of_a_kind_and_the_dawn_resets_it() {
    let mut w = flat(VoxConfig::default());
    w.time = 1000;
    w.vox_unreach_set(7, unreach::BED);
    assert_eq!(w.vox.as_ref().unwrap().rt.unreach[&7][unreach::BED as usize], 1000 + 2400);
    w.time = 3500;
    assert_eq!(w.vox_unreach_mask(7), 0, "tried again after the first wait");
    w.vox_unreach_set(7, unreach::BED);
    assert_eq!(w.vox.as_ref().unwrap().rt.unreach[&7][unreach::BED as usize], 3500 + 4800);
    w.time = 9000;
    w.vox_unreach_set(7, unreach::BED);
    assert_eq!(w.vox.as_ref().unwrap().rt.unreach[&7][unreach::BED as usize], 9000 + 24_000, "the third time: until the dawn");
    // another kind starts at the short wait
    w.vox_unreach_set(7, unreach::JOB);
    assert_eq!(w.vox.as_ref().unwrap().rt.unreach[&7][unreach::JOB as usize], 9000 + 2400);
    w.vox_unreach_clear(7);
    assert_eq!(w.vox_unreach_mask(7), 0);
    w.vox_unreach_set(7, unreach::BED);
    assert_eq!(w.vox.as_ref().unwrap().rt.unreach[&7][unreach::BED as usize], 9000 + 2400, "the dawn forgot the count");
}

#[test]
fn p2_the_give_up_table_drops_the_entries_of_villagers_long_gone() {
    let mut w = flat(VoxConfig::default());
    w.time = 100;
    w.vox_unreach_set(1, unreach::BED);
    w.time = 100 + 24_000 + 2400 + 1;
    w.vox_unreach_set(2, unreach::BED);
    let rt = &w.vox.as_ref().unwrap().rt;
    assert!(!rt.unreach.contains_key(&1) && !rt.unreach_n.contains_key(&1), "a day past its wait: gone");
    assert!(rt.unreach.contains_key(&2) && rt.unreach_n.contains_key(&2));
    // an entry that only just expired is kept (its count still doubles the next wait)
    w.time += 3000;
    w.vox_unreach_set(3, unreach::BED);
    assert!(w.vox.as_ref().unwrap().rt.unreach.contains_key(&2));
}

#[test]
fn p2_a_guard_whose_bed_was_given_up_takes_the_other_bed_or_none() {
    let (a, b) = ([1, 61, 1], [2, 61, 2]);
    let bit = unreach::bit(unreach::BED);
    assert_eq!(guard_bed(Some(a), Some(b), 0), Some(a));
    assert_eq!(guard_bed(None, Some(b), 0), Some(b));
    assert_eq!(guard_bed(Some(a), Some(b), bit), Some(b), "billet unreachable: the own bed");
    assert_eq!(guard_bed(Some(a), Some(a), bit), None, "the same bed: nowhere to go");
    assert_eq!(guard_bed(None, Some(b), bit), None);
    assert_eq!(guard_bed(None, None, bit), None);
    assert_eq!(guard_bed(Some(a), None, unreach::bit(unreach::JOB)), Some(a), "another kind does not matter");
}

/// A carrier whose destination is walled in gives the walk up after `walk.giveup` ticks and the delivery ends then (the stack stays with it), not at `deliver.give-up`.
#[test]
fn p2_a_carrier_ends_the_delivery_when_the_walk_was_given_up() {
    let cfg = VoxConfig { schedule_offset: 0, walk_giveup: 100, ..VoxConfig::default() };
    let deliver_give_up = i64::from(cfg.deliver_give_up);
    let mut w = flat(cfg);
    w.vox.as_mut().unwrap().villages.push(VoxVillage { id: 1, center: (0, 61, 0), radius: 60, ..Default::default() });
    let dest = [22, 61, 0];
    for x in 16..=28i32 {
        for z in -6..=6i32 {
            if (x - 22).abs() == 6 || z.abs() == 6 {
                for y in 61..=63 {
                    put(&mut w, x, y, z, 7, 0);
                }
            }
        }
    }
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Armorer;
    v.locked = true;
    v.carry = Some(ItemStack::new(299, 1, 0));
    v.to = Some(dest);
    let id = spawn(&mut w, 0.5, 0.5, v);
    // (day 1, the work window)
    let t0 = 24_000 + 6000;
    let mut ended = None;
    for k in 0..1200 {
        run(&mut w, t0 + k, 1);
        let v = vox_of(&w, id);
        if v.to.is_none() {
            ended = Some(k);
            assert_eq!(v.walks, u8::MAX, "nothing left to carry today");
            break;
        }
    }
    let k = ended.expect("the delivery ended");
    assert!(k < deliver_give_up / 2, "ended at {k}, well before the delivery's own give-up of {deliver_give_up}");
}
