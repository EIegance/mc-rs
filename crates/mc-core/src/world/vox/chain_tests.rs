//! VOX alpha 5, A5-3 tests: the workstation stores' producers, the gear chain (smith -> guard post, worn pieces back for repair), porters, the food to the larder, the
//! weight of the essential links and the wear of a blow (ALPHA5 1.3).

use super::gear::{condition_pct, gear_of};
use super::stores::{choose_delivery, guard_gear_needs, post_accepts, thin, village_loss, GearNeed};
use super::walk_tests::{flat, put, run, spawn};
use super::*;
use crate::block_entity::BlockEntity;
use crate::vox_ext::work::{GearSlot, Store};

pub(super) const KILN: [i32; 3] = [3, 61, 3];
pub(super) const POST: [i32; 3] = [24, 61, 0];

pub(super) fn village(w: &mut World, armour_cap: u8, loss: u8) {
    w.vox.as_mut().unwrap().villages.push(VoxVillage { id: 1, center: (0, 61, 0), radius: 40, forge_armour: armour_cap, forge_weapon: 1, prod_loss: loss, ..Default::default() });
}

pub(super) fn stack(id: i32, damage: i32) -> ItemStack {
    ItemStack::new(id, 1, damage)
}

pub(super) fn post_with(w: &mut World, items: &[ItemStack]) {
    let v = w.vox.as_mut().unwrap();
    for s in items {
        assert_eq!(v.store_put(POST, Prof::Guard.id(), s), 0);
    }
}

pub(super) fn smith(w: &mut World, prof: Prof, level: i32) -> u64 {
    put(w, KILN[0], KILN[1], KILN[2], i32::from(prof.workstation().unwrap()), 0);
    let mut v = VoxVillager::fresh(0);
    v.prof = prof;
    v.job = Some(KILN);
    v.level = level;
    v.locked = true;
    spawn(w, 4.5, 4.5, v)
}

pub(super) fn store_ids(w: &World, at: [i32; 3]) -> Vec<(i32, i32)> {
    let mut v: Vec<(i32, i32)> = w.vox.as_ref().unwrap().store_view(at).map(|s| s.items.iter().map(|i| (i.id, i.metadata)).collect()).unwrap_or_default();
    v.sort_unstable();
    v
}

/// The leather set minus the helmet and the boots, and a stone sword.
pub(super) fn half_set() -> Vec<ItemStack> {
    vec![stack(299, 0), stack(300, 0), stack(272, 0)]
}

#[test]
fn vox_a53_the_essential_links_weigh_food_over_guards_over_a_mason() {
    let c = VoxConfig::default();
    let all = (1u32 << Prof::Farmer.id()) | (1 << Prof::Mason.id());
    assert_eq!(village_loss(&c, all, 2, 10, 0), 0, "a fed village with guards and a mason loses nothing");
    let no_mason = village_loss(&c, 1 << Prof::Farmer.id(), 2, 10, 0);
    let no_guards = village_loss(&c, all, 0, 10, 0);
    let unfed = village_loss(&c, all, 2, 10, 6);
    assert_eq!((no_mason, no_guards, unfed), (c.essentials_mason_loss, c.essentials_guard_loss, c.essentials_food_loss));
    assert!(no_mason < no_guards && no_guards < unfed, "{no_mason} {no_guards} {unfed}");
    let nothing = village_loss(&c, 0, 0, 0, 0);
    assert_eq!(nothing, c.essentials_food_loss + c.essentials_guard_loss + c.essentials_mason_loss, "a village missing all three loses the sum");
    assert_eq!(village_loss(&c, all, 2, 1, 1), 0, "one hungry villager is no unfed village");
}

#[test]
fn vox_a53_thinning_is_deterministic_and_total_at_the_extremes() {
    assert_eq!(thin(3, 0, 7, 5), 3);
    assert_eq!(thin(3, 100, 7, 5), 0);
    assert_eq!(thin(0, 50, 7, 5), 0);
    assert_eq!(thin(3, 40, 99, 12), thin(3, 40, 99, 12), "the same on a reload");
    let made: i32 = (0..200).map(|d| thin(3, 40, 11, d)).sum();
    assert!((300..=420).contains(&made), "about 60 % of 600 units: {made}");
}

#[test]
fn vox_a53_the_gear_needs_are_the_missing_pieces_of_the_most_under_geared_guard() {
    let c = VoxConfig::default();
    let mut bare = Store::new(Prof::Guard.id());
    let mut half = Store::new(Prof::Guard.id());
    for s in half_set() {
        half.put(9, &s);
    }
    let mut worn_on_duty = Store::new(Prof::Guard.id());
    worn_on_duty.fill = 5;
    let _ = &mut bare;
    let posts = [([1, 61, 0], &half), ([2, 61, 0], &bare), ([3, 61, 0], &worn_on_duty)];
    let n = guard_gear_needs(&c, &posts, true, 1);
    assert_eq!(n.first().map(|x| x.post), Some([2, 61, 0]), "the bare post first");
    assert_eq!(n.iter().filter(|x| x.post == [2, 61, 0]).count(), 4, "all four slots of the bare post");
    assert!(n.iter().all(|x| x.post != [3, 61, 0]), "a guard on duty wearing the set lacks nothing");
    let half_needs: Vec<GearSlot> = n.iter().filter(|x| x.post == [1, 61, 0]).map(|x| x.slot).collect();
    assert_eq!(half_needs, vec![GearSlot::Helmet, GearSlot::Chest, GearSlot::Legs, GearSlot::Boots], "missing helmet and boots, an upgrade for the leather chest and legs");
    // weapons: a stone sword at cap 1 is enough, a wooden one is not
    assert!(guard_gear_needs(&c, &posts[..1], false, 1).is_empty());
    let mut wood = Store::new(Prof::Guard.id());
    wood.put(9, &stack(268, 0));
    wood.put(9, &stack(299, 0));
    assert_eq!(guard_gear_needs(&c, &[(POST, &wood)], false, 1), vec![GearNeed { post: POST, slot: GearSlot::Weapon, tier: 1 }]);
}

#[test]
fn vox_a53_a_post_takes_a_better_piece_and_never_a_worse_one_or_a_second_set() {
    let mut s = Store::new(Prof::Guard.id());
    for p in half_set() {
        s.put(9, &p);
    }
    assert!(post_accepts(&s, &stack(298, 0)), "a missing helmet");
    assert!(post_accepts(&s, &stack(303, 0)), "chain over leather");
    assert!(!post_accepts(&s, &stack(299, 30)), "a worn leather chest over a fresh one");
    s.fill = 1;
    assert!(!post_accepts(&s, &stack(303, 0)), "a guard on duty keeps what it has");
    let mut full = Store::new(Prof::Guard.id());
    full.fill = 5;
    assert!(!post_accepts(&full, &stack(298, 0)), "the guard wears a full set: nothing missing");
    assert!(!post_accepts(&s, &stack(4, 0)), "no gear at all");
}

#[test]
fn vox_a53_a_smith_delivers_the_piece_a_worn_one_or_none_and_a_smith_without_pieces_nothing() {
    let c = VoxConfig::default();
    let mut post = Store::new(Prof::Guard.id());
    for p in half_set() {
        post.put(9, &p);
    }
    let mut own = Store::new(Prof::Armorer.id());
    assert!(choose_delivery(&c, &own, &[(POST, &post)], true, 1).is_none(), "an empty store");
    own.put(9, &stack(302, 0));
    own.put(9, &stack(303, 200));
    let (to, piece) = choose_delivery(&c, &own, &[(POST, &post)], true, 1).unwrap();
    assert_eq!((to, piece.id), (POST, 302), "the helmet: the chain chest is too worn to hand out (condition {})", condition_pct(&stack(303, 200)));
    assert_eq!(gear_of(piece.id).map(|g| g.0), Some(GearSlot::Helmet));
}

#[test]
fn vox_a53_an_armorer_makes_pieces_for_the_lacking_post_and_walks_one_over() {
    let mut w = flat(VoxConfig::default());
    village(&mut w, 1, 0);
    post_with(&mut w, &half_set());
    let id = smith(&mut w, Prof::Armorer, 3);
    w.log_sounds = true;
    let mut t = 6000;
    let mut delivered = false;
    for _ in 0..30 {
        run(&mut w, t, 100);
        t += 100;
        if store_ids(&w, POST).iter().any(|s| s.0 == 302) && store_ids(&w, POST).iter().any(|s| s.0 == 303) {
            delivered = true;
            break;
        }
    }
    assert!(delivered, "post {:?}, smith {:?}", store_ids(&w, POST), store_ids(&w, KILN));
    // two pieces a day at level 3 and (H2) two walks a day: the helmet and the chest both went over, nothing waits in the smith's store
    let sv = super::walk_tests::vox_of(&w, id);
    assert_eq!(store_ids(&w, KILN), Vec::<(i32, i32)>::new(), "post {:?}, flags {:#x}, carry {:?}, to {:?}, t {t}", store_ids(&w, POST), sv.flags, sv.carry, sv.to);
    assert!(vox_of_carry(&w, id).is_none(), "nothing left in the hands");
    assert!(w.heard.iter().any(|e| matches!(e, EntityEvent::Sound { name, .. } if crate::villager_sound::kind_of(name) == Some(crate::villager_sound::Kind::Work) && crate::villager_sound::split(name).1 == "random.pop")), "the drop-off is heard");
}

fn vox_of_carry(w: &World, id: u64) -> Option<ItemStack> {
    super::walk_tests::vox_of(w, id).carry
}

#[test]
fn vox_a53_a_worn_piece_is_swapped_for_a_fresh_one_and_goes_back_to_the_smith() {
    let mut w = flat(VoxConfig::default());
    village(&mut w, 0, 0);
    // a leather helmet at 9 % condition, everything else at the cap
    let mut set = vec![stack(299, 0), stack(300, 0), stack(301, 0), stack(272, 0)];
    set.push(stack(298, 50));
    post_with(&mut w, &set);
    smith(&mut w, Prof::Armorer, 1);
    let mut t = 6000;
    for _ in 0..40 {
        run(&mut w, t, 100);
        t += 100;
        let post = store_ids(&w, POST);
        if post.contains(&(298, 0)) && store_ids(&w, KILN).contains(&(298, 50)) {
            return;
        }
    }
    panic!("post {:?}, smith {:?}", store_ids(&w, POST), store_ids(&w, KILN));
}

#[test]
fn vox_a53_a_smith_repairs_what_waits_in_its_store_a_little_each_work_day() {
    let mut w = flat(VoxConfig::default());
    village(&mut w, 0, 0);
    w.vox.as_mut().unwrap().store_put(KILN, Prof::Armorer.id(), &stack(298, 50));
    smith(&mut w, Prof::Armorer, 1);
    run(&mut w, 6000, 300);
    let after = store_ids(&w, KILN);
    // gear.repair-per-day 40 of 100 on a 55-point helmet: 22 points a day
    assert_eq!(after, vec![(298, 28)], "{after:?}");
}

#[test]
fn vox_a53_a_village_that_lost_everything_makes_nothing_and_one_that_lost_nothing_does() {
    for (loss, expect) in [(100u8, 0usize), (0, 1)] {
        let mut w = flat(VoxConfig::default());
        village(&mut w, 1, loss);
        post_with(&mut w, &half_set());
        let id = smith(&mut w, Prof::Armorer, 1);
        // (one piece a day at level 1; it may already be on its way)
        run(&mut w, 6000, 110);
        let made = store_ids(&w, KILN).len() + store_ids(&w, POST).iter().filter(|s| s.0 == 302).count() + usize::from(vox_of_carry(&w, id).is_some());
        assert_eq!(made, expect, "loss {loss}");
    }
}

#[test]
fn vox_a53_a_porter_carries_what_a_smith_left_and_a_nitwit_never_does() {
    for (prof, expect) in [(Prof::Unemployed, true), (Prof::Nitwit, false)] {
        let mut w = flat(VoxConfig::default());
        village(&mut w, 1, 0);
        post_with(&mut w, &half_set());
        w.vox.as_mut().unwrap().store_put(KILN, Prof::Armorer.id(), &stack(302, 0));
        let mut v = VoxVillager::fresh(0);
        v.prof = prof;
        v.bell = Some([0, 61, 0]);
        let id = spawn(&mut w, 2.5, 2.5, v);
        let uuid = w.entity_map[&id].base().uuid;
        w.vox.as_mut().unwrap().villages[0].porters = vec![crate::vox_ext::beats::uuid_hash(uuid)];
        let mut t = 6000;
        let mut got = false;
        for _ in 0..30 {
            run(&mut w, t, 100);
            t += 100;
            got |= store_ids(&w, POST).contains(&(302, 0));
            if got {
                break;
            }
        }
        assert_eq!(got, expect, "{prof:?}: post {:?}, smith {:?}", store_ids(&w, POST), store_ids(&w, KILN));
        if expect {
            assert!(store_ids(&w, KILN).is_empty(), "the piece left the station");
        }
    }
}

#[test]
fn vox_a53_a_farmer_stores_its_surplus_and_takes_a_load_to_the_larder_chest() {
    let mut w = flat(VoxConfig::default());
    village(&mut w, 0, 0);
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
    v.inventory = vec![ItemStack::new(297, 64, 0)];
    let id = spawn(&mut w, -3.5, -3.5, v);
    let mut t = 6000;
    let bread = |w: &mut World| match w.get_block_entity(chest[0], chest[1], chest[2]) {
        Some(BlockEntity::Chest(ch)) => ch.inventory.iter().flatten().filter(|s| s.id == 297).map(|s| s.size).sum::<i32>(),
        _ => 0,
    };
    let mut carried = 0;
    let mut trace = Vec::new();
    for _ in 0..300 {
        run(&mut w, t, 10);
        t += 10;
        carried = bread(&mut w);
        if trace.last().map_or(0, |x: &(i64, i32)| x.1) != carried {
            trace.push((t, carried));
        }
        if carried > 0 {
            break;
        }
    }
    assert_eq!(carried, 32, "one load of 32 reached the chest: {trace:?}");
    let stored = w.vox.as_ref().unwrap().store_count(station, 297, 0);
    let kept: i32 = super::walk_tests::vox_of(&w, id).inventory.iter().filter(|s| s.id == 297).map(|s| s.size).sum();
    assert_eq!(stored + kept + carried, 64, "nothing lost: store {stored}, pocket {kept}, chest {carried}");
    assert!(stored > 0, "the surplus waits in the composter's store");
}

#[test]
fn vox_a53_a_hungry_producer_eats_from_its_own_store() {
    let mut w = flat(VoxConfig::default());
    village(&mut w, 0, 0);
    let station = [-4, 61, -4];
    w.vox.as_mut().unwrap().store_put(station, Prof::Farmer.id(), &ItemStack::new(297, 5, 0));
    let cfg = VoxConfig::default();
    let got = w.vox_store_meal(&cfg, Some(station), 6);
    assert!(got >= 6, "ate {got}");
    assert!(w.vox.as_ref().unwrap().store_count(station, 297, 0) < 5);
    assert_eq!(w.vox_store_meal(&cfg, None, 6), 0, "no station, no store");
    let mut off = VoxConfig::default();
    off.parts.work = false;
    assert_eq!(w.vox_store_meal(&off, Some(station), 6), 0, "off: the alpha-2 meal");
}

#[test]
fn vox_a53_a_blow_wears_the_armour_a_guard_has_on_and_nothing_without_the_overhaul() {
    let mut w = flat(VoxConfig::default());
    let mut m = w.new_villager(0, 0.5, 61.0, 0.5);
    m.living.equipment = [Some(stack(272, 0)), Some(stack(313, 0)), Some(stack(312, 0)), Some(stack(311, 0)), Some(stack(310, 0))];
    w.vox_guard_hit_wear(&mut m.living);
    assert_eq!(m.living.equipment[4].as_ref().unwrap().metadata, 3, "1 point of 100 on a 363-point piece: 3");
    assert_eq!(m.living.equipment[0].as_ref().unwrap().metadata, 0, "the sword wears when it strikes, not when it is struck");
    // off: the vanilla world has no overhaul
    let mut plain = World::new(true);
    let mut p = plain.new_villager(0, 0.5, 61.0, 0.5);
    p.living.equipment[4] = Some(stack(310, 0));
    plain.vox_guard_hit_wear(&mut p.living);
    assert_eq!(p.living.equipment[4].as_ref().unwrap().metadata, 0);
    // the work switch off: no wear
    let mut cfg = VoxConfig::default();
    cfg.parts.work = false;
    let mut w2 = flat(cfg);
    let mut q = w2.new_villager(0, 0.5, 61.0, 0.5);
    q.living.equipment[4] = Some(stack(310, 0));
    w2.vox_guard_hit_wear(&mut q.living);
    assert_eq!(q.living.equipment[4].as_ref().unwrap().metadata, 0);
}

#[test]
fn vox_a53_the_post_store_knows_how_many_pieces_its_guard_wears() {
    let mut w = flat(VoxConfig::default());
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    let mut m = w.new_villager(0, 0.5, 61.0, 0.5);
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Guard;
    v.job = Some(POST);
    v.guard = Some(super::guards::new_guard(&cfg, 0));
    w.vox_gear_up(&cfg, &mut m.living, &mut v, POST, None, false);
    assert_eq!(w.vox.as_ref().unwrap().store_view(POST).map(|s| s.fill), Some(5), "the whole starter kit is on the guard");
    w.vox_gear_down(&cfg, &mut m.living, &mut v, POST);
    let s = w.vox.as_ref().unwrap().store_view(POST).unwrap();
    assert_eq!((s.fill, s.items.len()), (0, 5), "and back in the store");
}
