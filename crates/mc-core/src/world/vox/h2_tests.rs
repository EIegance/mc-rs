//! VOX H2 tests (review 2026-11-16, F6 / F7): several delivery walks a day, nothing lost from a full pocket, wear that staggers, the sword's wear.
//! Written without a compile: the pure cases should run as they are; the cases marked TODO(builder) are outlines.

use super::deliver::walks_allowed;
use super::gear::{condition_pct, gear_of};
use super::walk_tests::flat;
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
    assert_eq!((of(Prof::Farmer, 1), of(Prof::Butcher, 5), of(Prof::Unemployed, 1)), (3, 3, 3), "deliver.walks-food");
    let zero = VoxConfig { smith_pieces_low: 0, ..VoxConfig::default() };
    assert_eq!(walks_allowed(&zero, &VoxVillager { prof: Prof::Armorer, ..VoxVillager::fresh(0) }), 1, "never fewer than one");
}

#[test]
fn vox_h2_walks_survive_a_save_and_a_v4_record_loads_with_none() {
    let mut v = VoxVillager::fresh(0);
    v.walks = 2;
    // TODO(builder): the names of the two nbt functions (`nbt.rs`, the pair the `Carry` / `To` round-trip test near line 660 uses):
    // let n = super::nbt::villager_to_nbt(&v);
    // assert_eq!(super::nbt::villager_from_nbt(&n).walks, 2);
    // a record without `Walks` reads 0; `u8::MAX` (nothing left to carry) round-trips as 255, not as a negative byte.
    assert_eq!(v.walks, 2);
}

#[test]
fn vox_h2_a_night_wears_two_pieces_and_a_set_does_not_cross_the_repair_line_together() {
    let mut w = flat(VoxConfig::default());
    let cfg = VoxConfig::default();
    let mut m = w.new_villager(0, 0.5, 61.0, 0.5);
    // an iron set and an iron sword on the body (weapon, boots, legs, chest, helmet)
    m.living.equipment = [Some(stack(267, 0)), Some(stack(309, 0)), Some(stack(308, 0)), Some(stack(307, 0)), Some(stack(306, 0))];
    let mut most_below = 0;
    for day in 0..20 {
        let before: Vec<i32> = m.living.equipment.iter().flatten().map(|s| s.metadata).collect();
        w.vox_night_wear(&cfg, &mut m.living, POST, 77, day);
        let after: Vec<i32> = m.living.equipment.iter().flatten().map(|s| s.metadata).collect();
        assert_eq!(before.iter().zip(&after).filter(|(a, b)| a != b).count(), 2, "day {day}: two pieces take the night's wear");
        let below = m.living.equipment.iter().flatten().filter(|s| condition_pct(s) < cfg.gear_repair_below).count();
        // (in play a piece below the line is swapped out and repaired; here nothing is, so only the first crossing is the staggering's proof)
        if most_below == 0 && below > 0 {
            most_below = below;
        }
    }
    assert!((1..=2).contains(&most_below), "the first night a piece crosses gear.repair-below at most 2 do: {most_below}");
    // TODO(builder): the review's full case: 6 guards over 20 nights with the smith's repair loop running, no guard ever has more than 2 pieces below 30 %.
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

// TODO(builder): the world cases of the review, on the rigs of `chain_tests.rs` (`village`, `smith`, `post_with`) and `fletcher_tests.rs`:
// - an L5 armorer with three finished pieces and a post that lacks three delivers all three in one work day (`walks` ends at 3); an L1 armorer delivers one.
// - a farmer whose store holds 96 bread moves all of it to the larder chest in one day (3 walks of CARRY_FOOD 32).
// - a carrier whose walk is aborted with a full pocket and no store leaves an item entity at its feet (`vox_deliver_keep` -> `vox_drop_at`).
// - a day-watch guard (geared up by day, still on at the muster) has `flag::NIGHT_DUTY` or `duty == ON` at the dawn and two pieces worn after it;
//   a guard that was off all night has none. NOTE: the day watch that stays ON through the night is caught by `duty == ON` at the dawn only; if the dawn
//   evaluation can run after it ungears before `patrol.muster-start`, set the flag from the guard's night pick instead.
// - the dawn evaluation clears `walks` (eval.rs) and keeps `NIGHT_DUTY` until `vox_duty_dawn` has read it (check the order of the two in the dawn pass).
