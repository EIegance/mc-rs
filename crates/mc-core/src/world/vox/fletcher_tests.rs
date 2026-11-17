//! VOX alpha 5, A5-9 tests: the fletcher's day, its deliveries to the guard posts (a bow, arrows, a worn bow swapped back for repair) and the guard archer that shoots the
//! skeleton's arrow from its post store and falls back to the sword (ALPHA5 1.9).

use super::fletcher::{choose_bow_delivery, ARROW, BOW};
use super::gear::condition_pct;
use super::walk_tests::{flat, put, run, spawn, vox_of};
use super::*;
use crate::vox_ext::types::{duty, flag};
use crate::vox_ext::work::Store;

const TABLE: [i32; 3] = [3, 61, 3];
const POST: [i32; 3] = [24, 61, 0];
const SWORD: i32 = 272;

fn village(w: &mut World, loss: u8) {
    w.vox.as_mut().unwrap().villages.push(VoxVillage { id: 1, center: (0, 61, 0), radius: 40, prod_loss: loss, ..Default::default() });
}

fn fletcher(w: &mut World) -> u64 {
    put(w, TABLE[0], TABLE[1], TABLE[2], i32::from(Prof::Fletcher.workstation().unwrap()), 0);
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Fletcher;
    v.job = Some(TABLE);
    v.level = 1;
    v.locked = true;
    spawn(w, 4.5, 4.5, v)
}

fn count(w: &World, at: [i32; 3], id: i32) -> i32 {
    w.vox.as_ref().unwrap().store_view(at).map_or(0, |s| s.items.iter().filter(|st| st.id == id).map(|st| st.size).sum())
}

fn bows(w: &World, at: [i32; 3]) -> Vec<i32> {
    let mut v: Vec<i32> = w.vox.as_ref().unwrap().store_view(at).map(|s| s.items.iter().filter(|st| st.id == BOW).map(|st| st.metadata).collect()).unwrap_or_default();
    v.sort_unstable();
    v
}

fn post_store(items: &[ItemStack]) -> Store {
    let mut s = Store::new(Prof::Guard.id());
    for i in items {
        assert_eq!(s.put(9, i), 0);
    }
    s
}

fn bow(damage: i32) -> ItemStack {
    ItemStack::new(BOW, 1, damage)
}

#[test]
fn vox_a59_the_choice_is_a_bow_for_a_bare_post_then_arrows_then_a_sounder_bow() {
    let c = VoxConfig::default();
    let mut own = Store::new(Prof::Fletcher.id());
    let bare = post_store(&[]);
    let armed = post_store(&[bow(0)]);
    assert!(choose_bow_delivery(&c, &own, &[(POST, &bare)]).is_none(), "an empty store has nothing to give");
    own.put(9, &bow(0));
    own.put(9, &ItemStack::new(ARROW, 40, 0));
    let (to, st) = choose_bow_delivery(&c, &own, &[([5, 61, 5], &armed), (POST, &bare)]).unwrap();
    assert_eq!((to, st.id, st.size), (POST, BOW, 1), "the bare post first, though it comes later in order");
    let (to, st) = choose_bow_delivery(&c, &own, &[(POST, &armed)]).unwrap();
    assert_eq!((to, st.id, st.size), (POST, ARROW, 16), "a bow and no arrows: a stack of arrows");
    let full = post_store(&[bow(0), ItemStack::new(ARROW, 40, 0)]);
    assert!(choose_bow_delivery(&c, &own, &[(POST, &full)]).is_none(), "stocked: nothing to bring");
    // a worn bow at the post (10 % left) is swapped for the sound one, a middling one (60 %) is not
    let worn = post_store(&[bow(350), ItemStack::new(ARROW, 40, 0)]);
    let ok = post_store(&[bow(150), ItemStack::new(ARROW, 40, 0)]);
    assert!(condition_pct(&bow(350)) < c.gear_repair_below && condition_pct(&bow(150)) > c.gear_repair_below);
    assert_eq!(choose_bow_delivery(&c, &own, &[(POST, &worn)]).map(|d| d.1.id), Some(BOW));
    assert!(choose_bow_delivery(&c, &own, &[(POST, &ok)]).is_none());
    // a worn bow of its own is never handed out
    let mut tired = Store::new(Prof::Fletcher.id());
    tired.put(9, &bow(350));
    assert!(choose_bow_delivery(&c, &tired, &[(POST, &bare)]).is_none());
}

#[test]
fn vox_a59_a_fletcher_makes_a_bow_and_sixteen_arrows_a_day_up_to_its_stock() {
    let mut w = flat(VoxConfig::default());
    village(&mut w, 0);
    fletcher(&mut w);
    run(&mut w, 6000, 300);
    assert_eq!((bows(&w, TABLE), count(&w, TABLE, ARROW)), (vec![0], 16), "one day's work");
    run(&mut w, 6000 + 24000, 300);
    assert_eq!((bows(&w, TABLE).len(), count(&w, TABLE, ARROW)), (2, 32));
    for d in 2..8 {
        run(&mut w, 6000 + 24000 * d, 300);
    }
    assert_eq!((bows(&w, TABLE).len(), count(&w, TABLE, ARROW)), (2, 64), "the store stops at its stock");
}

#[test]
fn vox_a59_a_village_that_lost_everything_makes_no_bows() {
    let mut w = flat(VoxConfig::default());
    village(&mut w, 100);
    fletcher(&mut w);
    run(&mut w, 6000, 300);
    assert_eq!((bows(&w, TABLE).len(), count(&w, TABLE, ARROW)), (0, 0));
}

#[test]
fn vox_a59_a_fletcher_walks_the_bow_and_then_the_arrows_to_the_post() {
    let mut w = flat(VoxConfig::default());
    village(&mut w, 0);
    {
        let v = w.vox.as_mut().unwrap();
        v.store_put(POST, Prof::Guard.id(), &ItemStack::new(SWORD, 1, 0));
        v.store_put(TABLE, Prof::Fletcher.id(), &bow(0));
        v.store_put(TABLE, Prof::Fletcher.id(), &ItemStack::new(ARROW, 20, 0));
    }
    let id = fletcher(&mut w);
    let mut t = 6000;
    for _ in 0..40 {
        run(&mut w, t, 100);
        t += 100;
        if count(&w, POST, BOW) == 1 {
            break;
        }
    }
    assert_eq!(count(&w, POST, BOW), 1, "post {:?}", w.vox.as_ref().unwrap().store_view(POST).map(|s| s.items.clone()));
    assert_eq!(bows(&w, TABLE).len(), 0, "the bow left the station");
    assert!(vox_of(&w, id).carry.is_none());
    // the next day's walk (one a day: the dawn evaluation clears the flag, which this village-less test world has none of) brings the arrows
    let mut v = vox_of(&w, id);
    v.flags &= !flag::DELIVERED;
    let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) else { panic!() };
    m.vil.vox = Some(share(v));
    for _ in 0..60 {
        run(&mut w, t, 100);
        t += 100;
        if count(&w, POST, ARROW) > 0 {
            break;
        }
    }
    assert_eq!(count(&w, POST, ARROW), 16, "t {t}, table {:?}", count(&w, TABLE, ARROW));
}

#[test]
fn vox_a59_a_worn_bow_is_swapped_for_a_sound_one_and_goes_back_to_the_fletcher() {
    let mut w = flat(VoxConfig::default());
    village(&mut w, 0);
    {
        let v = w.vox.as_mut().unwrap();
        v.store_put(POST, Prof::Guard.id(), &bow(360));
        v.store_put(POST, Prof::Guard.id(), &ItemStack::new(ARROW, 40, 0));
        v.store_put(TABLE, Prof::Fletcher.id(), &bow(0));
    }
    fletcher(&mut w);
    let mut t = 6000;
    for _ in 0..50 {
        run(&mut w, t, 100);
        t += 100;
        if bows(&w, POST) == vec![0] && bows(&w, TABLE).iter().any(|d| *d >= 300) {
            return;
        }
    }
    panic!("post {:?}, table {:?}", bows(&w, POST), bows(&w, TABLE));
}

#[test]
fn vox_a59_a_porter_carries_what_the_fletcher_left() {
    let mut w = flat(VoxConfig::default());
    village(&mut w, 0);
    {
        let v = w.vox.as_mut().unwrap();
        v.store_put(POST, Prof::Guard.id(), &ItemStack::new(SWORD, 1, 0));
        v.store_put(TABLE, Prof::Fletcher.id(), &bow(0));
    }
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Unemployed;
    v.bell = Some([0, 61, 0]);
    let id = spawn(&mut w, 2.5, 2.5, v);
    let uuid = w.entity_map[&id].base().uuid;
    w.vox.as_mut().unwrap().villages[0].porters = vec![crate::vox_ext::beats::uuid_hash(uuid)];
    let mut t = 6000;
    for _ in 0..40 {
        run(&mut w, t, 100);
        t += 100;
        if count(&w, POST, BOW) == 1 {
            return;
        }
    }
    panic!("post {:?}, table {:?}", bows(&w, POST), bows(&w, TABLE));
}

// ---- the archer -----------------------------------------------------------------------------------------------------------------------------------------------

fn guard(w: &mut World, x: f64, z: f64, store: &[ItemStack]) -> u64 {
    put(w, POST[0], POST[1], POST[2], crate::bp_ext::vox_blocks::GUARD_POST, 0);
    for s in store {
        w.vox.as_mut().unwrap().store_put(POST, Prof::Guard.id(), s);
    }
    let cfg = w.vox.as_ref().unwrap().cfg.clone();
    let mut v = VoxVillager::fresh(0);
    v.prof = Prof::Guard;
    v.job = Some(POST);
    v.locked = true;
    v.duty = duty::ON;
    let mut g = super::guards::new_guard(&cfg, 0);
    g.weapon_tier = 1;
    v.guard = Some(g);
    let id = spawn(w, x, z, v);
    let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) else { panic!() };
    m.living.equipment = [Some(ItemStack::new(SWORD, 1, 0)), Some(ItemStack::new(301, 1, 0)), Some(ItemStack::new(300, 1, 0)), Some(ItemStack::new(299, 1, 0)), Some(ItemStack::new(298, 1, 0))];
    m.living.attack_damage = None;
    id
}

fn zombie_at(w: &mut World, x: f64, z: f64) -> u64 {
    let mut m = w.new_animal(MobKind::Zombie, x, 61.0, z);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
    m.living.equipment[4] = Some(ItemStack::new(298, 1, 0));
    w.add_loaded_entity(Entity::PathMob(m));
    w.next_entity_id
}

fn mob(w: &World, id: u64) -> &crate::entity::PathMob {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m,
        _ => panic!("a mob"),
    }
}

fn village_at_post(w: &mut World) {
    w.vox.as_mut().unwrap().villages.push(VoxVillage { id: 1, center: (0, 61, 0), radius: 40, ..Default::default() });
}

fn arrows_flying(w: &World) -> usize {
    w.entity_map.values().filter(|e| matches!(e, Entity::Arrow(_))).count()
}

#[test]
fn vox_a59_a_guard_on_duty_with_a_bow_and_arrows_shoots_the_zombie_and_the_bow_wears() {
    let mut w = flat(VoxConfig::default());
    village_at_post(&mut w);
    let g = guard(&mut w, 0.5, 0.5, &[bow(0), ItemStack::new(ARROW, 12, 0)]);
    let z = zombie_at(&mut w, 11.5, 0.5);
    let mut shot = 0usize;
    let mut hand_seen = false;
    let mut in_store = count(&w, POST, ARROW);
    for t in 0..300 {
        run(&mut w, 6000 + t, 1);
        // (a shot is an arrow leaving the post store in the tick the arrow entity is made: at point-blank range the zombie is hit before the tick ends, so the entity
        // itself is not always there to be seen at the end of a tick)
        let now = count(&w, POST, ARROW);
        shot += usize::from(now < in_store);
        in_store = now;
        shot = shot.max(arrows_flying(&w));
        hand_seen |= mob(&w, g).living.equipment[0].as_ref().is_some_and(|s| s.id == BOW);
    }
    assert!(hand_seen, "the bow was in the guard's hand");
    assert!(shot > 0, "an arrow was shot");
    let left = count(&w, POST, ARROW);
    assert!(left < 12, "arrows left the post store: {left}");
    assert_eq!(bows(&w, POST).len(), 1, "the bow stays in the store");
    assert!(bows(&w, POST)[0] > 0, "and it wore: {:?}", bows(&w, POST));
    // the shots hurt: the zombie is hurt or dead, the guard stands
    let hurt = match w.entity_map.get(&z) {
        Some(Entity::PathMob(m)) => m.living.health < 20.0 || m.base.removed,
        _ => true,
    };
    assert!(hurt, "the zombie took arrows");
    assert!(mob(&w, g).living.health > 0.0);
}

#[test]
fn vox_a59_out_of_arrows_the_guard_takes_the_sword_back_and_fights_in_melee() {
    let mut w = flat(VoxConfig::default());
    village_at_post(&mut w);
    let g = guard(&mut w, 0.5, 0.5, &[bow(0), ItemStack::new(ARROW, 2, 0)]);
    zombie_at(&mut w, 12.5, 0.5);
    run(&mut w, 6000, 600);
    assert_eq!(count(&w, POST, ARROW), 0, "both arrows were shot");
    let m = mob(&w, g);
    assert_eq!(m.living.equipment[0].as_ref().map(|s| s.id), Some(SWORD), "the sword is back in hand");
    assert!(m.goals.goals.iter().any(|(_, x)| matches!(x, crate::entity::Goal::MeleeAttack { .. })) && !m.goals.goals.iter().any(|(_, x)| matches!(x, crate::entity::Goal::ProjectileAttack { .. })));
    assert_eq!(vox_of(&w, g).flags & flag::ARCHER, 0);
    assert_eq!(bows(&w, POST).len(), 1, "the bow is in the store, the sword is not");
    assert_eq!(count(&w, POST, SWORD), 0);
}

#[test]
fn vox_a59_a_guard_without_a_bow_or_off_duty_never_holds_one() {
    for (store, on) in [(vec![ItemStack::new(ARROW, 8, 0)], true), (vec![bow(0), ItemStack::new(ARROW, 8, 0)], false), (vec![bow(384), ItemStack::new(ARROW, 8, 0)], true)] {
        let mut w = flat(VoxConfig::default());
        village_at_post(&mut w);
        let g = guard(&mut w, 0.5, 0.5, &store);
        if !on {
            let mut v = vox_of(&w, g);
            v.duty = duty::OFF;
            let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&g) else { panic!() };
            m.vil.vox = Some(share(v));
        }
        run(&mut w, 6000, 100);
        let held = mob(&w, g).living.equipment[0].as_ref().map(|s| s.id);
        assert_ne!(held, Some(BOW), "store {store:?} on {on}");
    }
}

#[test]
fn vox_a59_a_guard_without_the_overhaul_parts_is_untouched() {
    // the work switch off: a guard has no duty and the archer check never runs
    let mut cfg = VoxConfig::default();
    cfg.parts.work = false;
    let mut w = flat(cfg);
    village_at_post(&mut w);
    let g = guard(&mut w, 0.5, 0.5, &[bow(0), ItemStack::new(ARROW, 8, 0)]);
    zombie_at(&mut w, 8.5, 0.5);
    run(&mut w, 6000, 200);
    assert_eq!(count(&w, POST, ARROW), 8, "nothing shot");
    assert_ne!(mob(&w, g).living.equipment[0].as_ref().map(|s| s.id), Some(BOW));
}

// ---- H3 (review 2026-11-16 F1 / F4; user 2026-11-16: situational bows, the Ledger rule). Written without a compile. ----
// NOTE(builder): the alpha-5 cases above that expect a guard to take the bow as soon as its post holds one (an idle archer, the 15-block range, the skeleton's
// damage, 16 arrows a day) describe the behaviour H3 replaced: rewrite them to the situations below.

mod h3 {
    use super::super::archers::{point_segment_d2, stall_step, use_bow, BowSituation};
    use super::super::fletcher::{choose_bow_delivery, ARROW, BOW};
    use super::super::*;
    use crate::vox_ext::work::Store;

    fn sit(dist: f64) -> BowSituation {
        BowSituation { dist, dy: 0.0, unreachable: false, sees: true, ally_in_line: false, using: false }
    }

    fn post(bows: i32, arrows: i32) -> Store {
        let mut s = Store::new(Prof::Guard.id());
        for _ in 0..bows {
            s.put(9, &ItemStack::new(BOW, 1, 0));
        }
        if arrows > 0 {
            s.put(9, &ItemStack::new(ARROW, arrows, 0));
        }
        s
    }

    #[test]
    fn vox_h3_the_bow_is_for_the_far_the_high_and_the_unreachable() {
        let c = VoxConfig::default();
        // on the level: the sword up to 8 blocks, the bow from 8 to 20, nothing beyond
        assert!(!use_bow(&c, &sit(5.0)) && use_bow(&c, &sit(8.0)) && use_bow(&c, &sit(20.0)) && !use_bow(&c, &sit(21.0)));
        // shoots at an unreachable target (the chase stalled), however near, down to the melee range
        assert!(use_bow(&c, &BowSituation { unreachable: true, ..sit(5.0) }));
        // uses the bow from a wall: 3+ blocks above the target
        assert!(use_bow(&c, &BowSituation { dy: 3.0, ..sit(5.0) }) && !use_bow(&c, &BowSituation { dy: 2.0, ..sit(5.0) }));
        // a guard BELOW its target gets nothing from the height rule
        assert!(!use_bow(&c, &BowSituation { dy: -4.0, ..sit(5.0) }));
    }

    #[test]
    fn vox_h3_no_shot_through_a_villager_or_a_wall_and_the_sword_when_close() {
        let c = VoxConfig::default();
        assert!(!use_bow(&c, &BowSituation { ally_in_line: true, ..sit(12.0) }), "a villager in the line");
        assert!(!use_bow(&c, &BowSituation { sees: false, unreachable: true, ..sit(12.0) }), "no line of sight");
        // swaps to the sword when close, whatever else holds
        assert!(!use_bow(&c, &BowSituation { unreachable: true, dy: 5.0, using: true, ..sit(3.4) }));
        // the bow in hand stays out between the melee range and the far band's inner edge (no flicker at 8 blocks)
        assert!(use_bow(&c, &BowSituation { using: true, ..sit(6.0) }) && !use_bow(&c, &sit(6.0)));
    }

    #[test]
    fn vox_h3_a_chase_that_stalls_is_a_target_out_of_reach() {
        let (r, s) = stall_step(None, 7, 10.0, 100, 60);
        assert!(!s && r == (7, 10.0, 100));
        let (r, s) = stall_step(Some(r), 7, 9.8, 140, 60);
        assert!(!s && r == (7, 10.0, 100), "not half a block closer: the clock runs on");
        assert!(stall_step(Some(r), 7, 9.8, 160, 60).1, "60 ticks without progress");
        let (r2, s) = stall_step(Some(r), 7, 9.0, 150, 60);
        assert!(!s && r2 == (7, 9.0, 150), "progress restarts the clock");
        assert!(!stall_step(Some(r), 8, 9.8, 400, 60).1, "a new target starts a new clock");
    }

    #[test]
    fn vox_h3_the_line_check_measures_the_distance_to_the_segment() {
        let (a, b) = ((0.0, 1.6, 0.0), (10.0, 0.9, 0.0));
        assert!(point_segment_d2(a, b, (5.0, 0.9, 0.3)) < 0.64, "a villager between them");
        assert!(point_segment_d2(a, b, (5.0, 0.9, 2.0)) > 0.64, "one beside the line");
        assert!(point_segment_d2(a, b, (-3.0, 0.9, 0.0)) > 0.64, "one behind the guard");
    }

    #[test]
    fn vox_h3_bows_go_out_in_the_list_order_and_arrows_to_the_emptiest_quiver() {
        let c = VoxConfig::default();
        let own = post(2, 64);
        let (bare_a, bare_b, low, full) = (post(0, 0), post(0, 0), post(1, 4), post(1, 20));
        // the first post with no bow gets one (the caller orders the list: high posts first, `vox_archer_posts`)
        let (to, st) = choose_bow_delivery(&c, &own, &[([9, 70, 9], &bare_b), ([1, 61, 1], &bare_a)]).unwrap();
        assert_eq!((to, st.id), ([9, 70, 9], BOW));
        // every post has a bow: the arrows go to the one with the fewest, 32 at a time
        let (to, st) = choose_bow_delivery(&c, &own, &[([1, 61, 1], &full), ([5, 61, 5], &low)]).unwrap();
        assert_eq!((to, st.id, st.size), ([5, 61, 5], ARROW, 32));
    }

    // TODO(builder): the world cases (rigs: `guard_at_post` style helpers above, `walk_tests::{flat, put, spawn, run}`):
    // - shoots at an unreachable target: a zombie behind a 3-high fence 5 blocks away; after `archer.stall-ticks` the guard holds the bow and an arrow entity
    //   exists; the zombie takes `archer.damage` 3 at level 1 (assert the same 3 at 4 and at 14 blocks: F1).
    // - uses the bow from a wall: the guard on a 4-high wall, the zombie at its foot: bow in hand within 10 ticks, the guard does not walk off the wall.
    // - does not shoot through a villager: a villager between guard and zombie at 12 blocks: no arrow leaves the store while it stands there.
    // - swaps to the sword when close: the zombie walks in; inside 3.5 blocks `equipment[0]` is a sword again and the goal is `MeleeAttack` (also checks the
    //   mid-fight swap, the UNSURE `g.active.retain` in `vox_archer_tick`).
    // - does not shoot with no arrows: a post with a bow and no arrow: the guard never holds the bow; the last arrow spent mid-fight puts the sword back.
    // - friends (F4): an arrow whose line crosses a guard and a villager hurts neither (`vox_arrow_passes`) and nobody retargets (`vox_may_target_ally`).
    // - the Ledger rule: a member that hits a guard is not targeted; a stranger is, and is not again after it died and respawned (until it attacks again).
    // - supply: two posts, one on a 4-high tower: the first bow goes to the tower (`vox_post_height`, `vox_archer_posts`).
    // - off: with `vox-guards` or `vox-village-work` off none of this runs (the alpha-2 guard, the vanilla villager).
}
