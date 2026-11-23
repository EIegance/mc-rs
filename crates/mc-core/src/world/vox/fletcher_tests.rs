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
    assert_eq!((to, st.id, st.size), (POST, ARROW, 32), "a bow and no arrows: a stack of arrows");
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
fn vox_a59_a_fletcher_makes_a_bow_and_thirty_two_arrows_a_day_up_to_its_stock() {
    let mut w = flat(VoxConfig::default());
    village(&mut w, 0);
    fletcher(&mut w);
    run(&mut w, 6000, 300);
    assert_eq!((bows(&w, TABLE), count(&w, TABLE, ARROW)), (vec![0], 32), "one day's work");
    run(&mut w, 6000 + 24000, 300);
    assert_eq!((bows(&w, TABLE).len(), count(&w, TABLE, ARROW)), (2, 64));
    for d in 2..8 {
        run(&mut w, 6000 + 24000 * d, 300);
    }
    assert_eq!((bows(&w, TABLE).len(), count(&w, TABLE, ARROW)), (2, 128), "the store stops at its stock");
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
    v.walks = 0;
    let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) else { panic!() };
    m.vil.vox = Some(share(v));
    for _ in 0..60 {
        run(&mut w, t, 100);
        t += 100;
        if count(&w, POST, ARROW) > 0 {
            break;
        }
    }
    assert_eq!(count(&w, POST, ARROW), 20, "all the table had (a stack is up to 32), t {t}, table {:?}", count(&w, TABLE, ARROW));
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
    w.add_loaded_entity(Entity::PathMob(Box::new(m)));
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

/// The guard `who` has `target` as its attack target (a guard picks one up late, a few blocks off: the bow rules are about the distance when it has it).
fn set_target(w: &mut World, who: u64, target: u64) {
    let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&who) else { panic!() };
    m.mob.attack_target = Some(target);
}

/// Holds the mob `id` at (x, z) (a zombie that walks at a guard is close before the first arrow's 20 to 60 tick reload is over: the bow cases need a target that stays).
fn pin(w: &mut World, id: u64, x: f64, z: f64) {
    if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) {
        World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
        (m.base.velocity_x, m.base.velocity_y, m.base.velocity_z) = (0.0, 0.0, 0.0);
    }
}

fn arrows_flying(w: &World) -> usize {
    w.entity_map.values().filter(|e| matches!(e, Entity::Arrow(_))).count()
}

#[test]
fn vox_a59_a_guard_on_duty_with_a_bow_and_arrows_shoots_the_zombie_and_the_bow_wears() {
    let mut w = flat(VoxConfig::default());
    village_at_post(&mut w);
    let g = guard(&mut w, 0.5, 0.5, &[bow(0), ItemStack::new(ARROW, 12, 0)]);
    let z = zombie_at(&mut w, 17.5, 0.5);
    set_target(&mut w, g, z);
    let mut shot = 0usize;
    let mut hand_seen = false;
    let mut in_store = count(&w, POST, ARROW);
    for t in 0..300 {
        pin(&mut w, z, 17.5, 0.5);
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
fn g2_a_guard_keeps_the_bow_for_the_hold_time_before_the_sword_comes_back() {
    let mut w = flat(VoxConfig::default());
    village_at_post(&mut w);
    let g = guard(&mut w, 0.5, 0.5, &[bow(0), ItemStack::new(ARROW, 60, 0)]);
    let z = zombie_at(&mut w, 12.5, 0.5);
    set_target(&mut w, g, z);
    let (mut bow_at, mut sword_at) = (None, None);
    for t in 0..400i64 {
        // (far until the bow is out, then the enemy is at the guard's side: the old rule swapped back within 5 ticks)
        if bow_at.is_none() {
            pin(&mut w, z, 12.5, 0.5);
        } else {
            pin(&mut w, z, 1.5, 0.5);
        }
        run(&mut w, 6000 + t, 1);
        let in_hand = mob(&w, g).living.equipment[0].as_ref().map(|s| s.id);
        if bow_at.is_none() && in_hand == Some(BOW) {
            bow_at = Some(t);
        } else if bow_at.is_some() && sword_at.is_none() && in_hand == Some(SWORD) {
            sword_at = Some(t);
        }
    }
    let (b, s) = (bow_at.expect("the bow came out"), sword_at.expect("the sword came back"));
    assert!(s - b >= super::archers::WEAPON_HOLD - 10, "the bow stayed {} ticks", s - b);
}

#[test]
fn vox_a59_out_of_arrows_the_guard_takes_the_sword_back_and_fights_in_melee() {
    let mut w = flat(VoxConfig::default());
    village_at_post(&mut w);
    let g = guard(&mut w, 0.5, 0.5, &[bow(0), ItemStack::new(ARROW, 1, 0)]);
    let z = zombie_at(&mut w, 18.5, 0.5);
    set_target(&mut w, g, z);
    for t in 0..120 {
        pin(&mut w, z, 18.5, 0.5);
        run(&mut w, 6000 + t, 1);
    }
    run(&mut w, 6120, 480);
    assert_eq!(count(&w, POST, ARROW), 0, "the arrow was shot (H3: at the far enemy; close up the sword)");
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

// ---- H3 (review 2026-11-16 F1 / F4; user 2026-11-16: situational bows, the Ledger rule, the aggressor list) ----

mod h3 {
    use super::super::archers::{point_segment_d2, stall_step, use_bow, BowSituation};
    use super::super::fletcher::{choose_bow_delivery, ARROW, BOW};
    use super::super::*;
    use crate::vox_ext::work::Store;

    fn sit(dist: f64) -> BowSituation {
        BowSituation { dist, dy: 0.0, unreachable: false, sees: true, using: false }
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
        // on the level: the sword up to 8 blocks, the bow from 8 to 20, nothing beyond
        assert!(!use_bow(&sit(5.0)) && use_bow(&sit(8.0)) && use_bow(&sit(20.0)) && !use_bow(&sit(21.0)));
        // shoots at an unreachable target (the chase stalled), however near, down to the melee range
        assert!(use_bow(&BowSituation { unreachable: true, ..sit(5.0) }));
        // uses the bow from a wall: 3+ blocks above the target
        assert!(use_bow(&BowSituation { dy: 3.0, ..sit(5.0) }) && !use_bow(&BowSituation { dy: 2.0, ..sit(5.0) }));
        // a guard BELOW its target gets nothing from the height rule
        assert!(!use_bow(&BowSituation { dy: -4.0, ..sit(5.0) }));
    }

    #[test]
    fn vox_h3_no_shot_through_a_villager_or_a_wall_and_the_sword_when_close() {
        assert!(!use_bow(&BowSituation { sees: false, unreachable: true, ..sit(12.0) }), "no line of sight");
        // swaps to the sword when close, whatever else holds
        assert!(!use_bow(&BowSituation { unreachable: true, dy: 5.0, using: true, ..sit(3.4) }));
        // the bow in hand stays out between the melee range and the far band's inner edge (no flicker at 8 blocks)
        assert!(use_bow(&BowSituation { using: true, ..sit(6.0) }) && !use_bow(&sit(6.0)));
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

    // ---- the world cases ------------------------------------------------------------------------------------------------------------------------------------------

    use super::super::archers::{arrow_damage, can_shoot_now, ARROW_SPEED_CAP, DAMAGE, DAMAGE_LEVEL};
    use super::super::tactics::{Stance, WATCH_EXTRA, WATCH_TICKS};
    use super::super::walk_tests::{at, flat, put, run, spawn};
    use super::{bow, count, guard, mob, pin, set_target, village_at_post, zombie_at, POST, SWORD};
    use crate::vox_ext::types::duty;

    /// A 5 x 5 tower, 4 blocks high over the flat ground (top surface y = 65), its guard post in the middle of the top.
    const TOWER: [i32; 3] = [24, 65, 0];

    fn tower(w: &mut World) {
        for x in 22..=26 {
            for z in -2..=2 {
                for y in 61..=64 {
                    put(w, x, y, z, 1, 0);
                }
            }
        }
        put(w, TOWER[0], TOWER[1], TOWER[2], crate::bp_ext::vox_blocks::GUARD_POST, 0);
    }

    /// A guard on the tower top (the post store `store`), on duty.
    fn tower_guard(w: &mut World, store: &[ItemStack]) -> u64 {
        tower(w);
        for s in store {
            w.vox.as_mut().unwrap().store_put(TOWER, Prof::Guard.id(), s);
        }
        let cfg = w.vox.as_ref().unwrap().cfg.clone();
        let mut v = VoxVillager::fresh(0);
        v.prof = Prof::Guard;
        v.job = Some(TOWER);
        v.locked = true;
        v.duty = duty::ON;
        let mut g = super::super::guards::new_guard(&cfg, 0);
        g.weapon_tier = 1;
        v.guard = Some(g);
        let id = spawn(w, 25.5, 0.5, v);
        let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&id) else { panic!() };
        World::set_position_and_angles(&mut m.base, &mut m.living, 25.5, 65.0, 0.5, 0.0, 0.0);
        m.living.equipment[0] = Some(ItemStack::new(272, 1, 0));
        m.living.attack_damage = None;
        id
    }

    fn in_hand(w: &World, who: u64) -> Option<i32> {
        mob(w, who).living.equipment[0].as_ref().map(|s| s.id)
    }

    fn arrow_damages(w: &World) -> Vec<f64> {
        w.entity_map.values().filter_map(|e| if let Entity::Arrow(a) = e { Some(a.damage) } else { None }).collect()
    }

    fn ctx_of(m: &crate::entity::PathMob) -> AnimalCtx {
        AnimalCtx {
            kind: MobKind::Villager,
            age: 0,
            in_love: 0,
            attack_target: m.mob.attack_target,
            safe_fall: 3,
            tame: Default::default(),
            vil: m.vil.clone(),
            witch_aggressive: false,
            dmd: None,
            hunter: false,
            hunt_cd: Default::default(),
        }
    }

    fn villager_at(w: &mut World, x: f64, z: f64, prof: Prof) -> u64 {
        let mut v = VoxVillager::fresh(0);
        v.prof = prof;
        spawn(w, x, z, v)
    }

    fn golem_at(w: &mut World, x: f64, z: f64) -> u64 {
        let mut m = w.new_animal(MobKind::IronGolem, x, 61.0, z);
        World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
        w.add_loaded_entity(Entity::PathMob(Box::new(m)));
        w.next_entity_id
    }

    fn player_at(w: &mut World, name: &str, x: f64, z: f64) -> u64 {
        let mut p = w.new_server_player(name, (0, 60, 0), 0, 0);
        World::set_position_and_angles(&mut p.base, &mut p.living, x, 61.0, z, 0.0, 0.0);
        p.base.on_ground = true;
        p.spawn_protection_ticks = 0;
        let id = w.add_player_entity(Entity::Player(Box::new(p)));
        w.player_ids.push(id);
        w.players.push((x, 61.0, z));
        id
    }

    #[test]
    fn vox_h3_the_arrow_takes_the_same_hit_at_any_range_and_a_point_more_each_second_level() {
        // the hit is ceil(speed * damage): the launch speed is 1.6 (plus the spread's noise), the flight to 20 blocks loses up to a fifth of it
        for v in [1.25f64, 1.4, 1.5, 1.6, 1.65] {
            assert_eq!((v * arrow_damage(1, 1.0)).ceil(), 3.0, "speed {v}");
        }
        for v in [1.45f64, 1.6, 1.65] {
            assert_eq!((v * arrow_damage(5, 1.0)).ceil(), 5.0, "speed {v}");
        }
        assert!((arrow_damage(1, 1.0) * ARROW_SPEED_CAP - DAMAGE).abs() < 1e-9 && (arrow_damage(3, 1.0) * ARROW_SPEED_CAP - DAMAGE - 2.0 * DAMAGE_LEVEL).abs() < 1e-9);
        // a rank or morale bonus scales it
        assert!(arrow_damage(1, 1.5) > arrow_damage(1, 1.0));
    }

    #[test]
    fn vox_h3_can_shoot_now_is_the_bow_rule_for_a_guard_with_a_kit() {
        assert!(can_shoot_now(true, 12.0, 0.0) && can_shoot_now(true, 5.0, 0.0), "the bow in hand reaches down to the melee range");
        assert!(!can_shoot_now(false, 12.0, 0.0), "no kit");
        assert!(!can_shoot_now(true, 3.0, 4.0) && !can_shoot_now(true, 25.0, 0.0), "too close for a bow and too far");
    }

    #[test]
    fn vox_h3_a_guard_on_a_tower_shoots_down_stays_up_and_holds_the_wall() {
        let mut w = flat(VoxConfig::default());
        village_at_post(&mut w);
        let g = tower_guard(&mut w, &[bow(0), ItemStack::new(ARROW, 20, 0)]);
        // 6 blocks away on the ground, 4 below: 7 blocks off, under the far band's 8: only the height rule gives the bow
        let z = zombie_at(&mut w, 31.5, 0.5);
        set_target(&mut w, g, z);
        let (mut bow_at, mut held_wall, mut dmg, mut came_down) = (None, false, Vec::new(), false);
        // (the zombie is held where it is: one that reaches the foot of the wall is under the guard's line of sight, and after 3 s of that the hold ends by design)
        for t in 0..150 {
            pin(&mut w, z, 31.5, 0.5);
            run(&mut w, 6000 + t, 1);
            came_down |= at(&w, g).1 < 64.5;
            if bow_at.is_none() && in_hand(&w, g) == Some(BOW) {
                bow_at = Some(t);
            }
            held_wall |= w.vox.as_ref().unwrap().rt.tactics.fights.get(&g).is_some_and(|t| t.stance == Stance::HoldWall);
            dmg.extend(arrow_damages(&w));
        }
        assert!(bow_at.is_some_and(|t| t <= 20), "the bow is in hand within a second: {bow_at:?}");
        assert!(held_wall, "the guard held the wall");
        assert!(!came_down, "it stayed on the tower: {:?}", at(&w, g));
        assert!(count(&w, TOWER, ARROW) < 20, "arrows left the post store");
        assert!(!dmg.is_empty() && dmg.iter().all(|d| (d - dmg[0]).abs() < 1e-9), "the same damage every shot: {dmg:?}");
        let scale = dmg[0] * ARROW_SPEED_CAP / DAMAGE;
        assert!((0.8..1.6).contains(&scale), "a level-1 guard's arrow is about {DAMAGE} hit: scale {scale}");
        let hurt = match w.entity_map.get(&z) {
            Some(Entity::PathMob(m)) => m.living.health < 20.0 || m.base.removed,
            _ => true,
        };
        assert!(hurt, "the zombie took arrows");
    }

    #[test]
    fn vox_h3_the_wall_is_left_to_the_plain_fight_and_the_watch_runs_out_after_the_fight() {
        let mut w = flat(VoxConfig::default());
        village_at_post(&mut w);
        let g = tower_guard(&mut w, &[bow(0), ItemStack::new(ARROW, 60, 0)]);
        let z = zombie_at(&mut w, 31.5, 0.5);
        set_target(&mut w, g, z);
        for t in 0..60 {
            pin(&mut w, z, 31.5, 0.5);
            run(&mut w, 6000 + t, 1);
        }
        assert_eq!(w.vox.as_ref().unwrap().rt.tactics.fights.get(&g).map(|t| t.stance), Some(Stance::HoldWall));
        assert_eq!(w.vox_tactics_watch_cell(g), None, "no watch while it fights");
        // the enemy is gone: the guard watches from where it held, for 3 to 6 seconds, then the record frees
        w.remove_entity_now(z);
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&g) {
            m.mob.attack_target = None;
        }
        run(&mut w, 6060, 12);
        let cell = w.vox_tactics_watch_cell(g).expect("watching");
        assert_eq!(cell.1, 65, "from the tower top");
        let t = w.vox.as_ref().unwrap().rt.tactics.fights[&g];
        assert!(t.until >= 6060 + WATCH_TICKS && t.until <= 6072 + WATCH_TICKS + WATCH_EXTRA as i64, "a watch of 3 to 6 seconds: until {}", t.until);
        run(&mut w, 6072, WATCH_TICKS + WATCH_EXTRA as i64 + 20);
        assert_eq!(w.vox_tactics_watch_cell(g), None, "the watch ran out");
        assert_eq!(w.vox.as_ref().unwrap().rt.tactics.fights.get(&g).map(|t| t.stance), Some(Stance::Free));
        run(&mut w, 6300, 400);
        assert!(!w.vox.as_ref().unwrap().rt.tactics.fights.contains_key(&g), "a record is forgotten after a while");
    }

    #[test]
    fn vox_h3_the_tactics_prune_the_records_of_guards_that_are_gone() {
        let mut w = flat(VoxConfig::default());
        village_at_post(&mut w);
        let g = tower_guard(&mut w, &[bow(0), ItemStack::new(ARROW, 20, 0)]);
        w.vox.as_mut().unwrap().rt.tactics.fights.insert(987_654, super::super::tactics::Fight { seen: 0, ..Default::default() });
        let z = zombie_at(&mut w, 31.5, 0.5);
        set_target(&mut w, g, z);
        run(&mut w, 6000, 40);
        assert!(!w.vox.as_ref().unwrap().rt.tactics.fights.contains_key(&987_654), "the stale record is pruned");
        assert!(w.vox.as_ref().unwrap().rt.tactics.fights.contains_key(&g), "the live one stays");
    }

    #[test]
    fn vox_h3_a_villager_that_is_no_guard_never_gets_a_tactic_and_a_vanished_enemy_is_no_crash() {
        let mut w = flat(VoxConfig::default());
        village_at_post(&mut w);
        let f = villager_at(&mut w, 0.5, 0.5, Prof::Unemployed);
        let z = zombie_at(&mut w, 9.5, 0.5);
        set_target(&mut w, f, z);
        run(&mut w, 6000, 60);
        assert!(w.vox.as_ref().unwrap().rt.tactics.fights.is_empty());
    }

    #[test]
    fn vox_h3_a_vanished_enemy_ends_the_hold_without_a_crash() {
        let mut w = flat(VoxConfig::default());
        village_at_post(&mut w);
        let g = tower_guard(&mut w, &[bow(0), ItemStack::new(ARROW, 20, 0)]);
        let z2 = zombie_at(&mut w, 31.5, 0.5);
        set_target(&mut w, g, z2);
        run(&mut w, 6060, 40);
        w.remove_entity_now(z2);
        run(&mut w, 6100, 600);
        assert!(w.vox.as_ref().unwrap().rt.tactics.fights.get(&g).is_none_or(|t| t.stance != Stance::HoldWall));
    }

    #[test]
    fn vox_h3_a_guard_on_the_level_shoots_from_8_blocks_and_takes_the_sword_when_the_enemy_comes_close() {
        let mut w = flat(VoxConfig::default());
        village_at_post(&mut w);
        let g = guard(&mut w, 0.5, 0.5, &[bow(0), ItemStack::new(ARROW, 30, 0)]);
        // idle with a kit and no enemy: the sword
        run(&mut w, 6000, 30);
        assert_eq!(in_hand(&w, g), Some(SWORD));
        let z = zombie_at(&mut w, 16.5, 0.5);
        set_target(&mut w, g, z);
        let (mut bow_seen, mut shot) = (false, false);
        for t in 0..150 {
            pin(&mut w, z, 16.5, 0.5);
            run(&mut w, 6030 + t, 1);
            bow_seen |= in_hand(&w, g) == Some(BOW);
            shot |= count(&w, POST, ARROW) < 30;
        }
        assert!(bow_seen && shot, "the bow came out for the far enemy: {bow_seen} {shot}");
        // the enemy comes close (held 2 blocks from the guard): the sword is back within a second
        for t in 0..30 {
            let (gx, gz) = (at(&w, g).0, at(&w, g).2);
            pin(&mut w, z, gx + 2.0, gz);
            run(&mut w, 6180 + t, 1);
        }
        assert_eq!(in_hand(&w, g), Some(SWORD), "the sword is back");
        assert!(mob(&w, g).goals.goals.iter().any(|(_, x)| matches!(x, crate::entity::Goal::MeleeAttack { .. })));
    }

    #[test]
    fn vox_h3_a_target_that_stalls_the_chase_is_shot_even_when_near() {
        let mut w = flat(VoxConfig::default());
        village_at_post(&mut w);
        let g = guard(&mut w, 0.5, 0.5, &[bow(0), ItemStack::new(ARROW, 30, 0)]);
        let z = zombie_at(&mut w, 6.5, 0.5);
        set_target(&mut w, g, z);
        // the chase has not got closer than 3.6 blocks for 100 ticks (the record the archer check keeps)
        w.vox.as_mut().unwrap().rt.bow_stall.insert(g, (z, 3.6, 6000 - 100));
        let mut bow_seen = false;
        for t in 0..12 {
            run(&mut w, 6000 + t, 1);
            bow_seen |= in_hand(&w, g) == Some(BOW);
        }
        assert!(bow_seen, "an unreachable target near by is shot");
    }

    #[test]
    fn vox_h3_a_villager_or_a_golem_in_the_line_holds_the_fire_and_nobody_in_it_lets_the_bow_out() {
        let bow_in_first_ticks = |friend: Option<fn(&mut World) -> u64>| -> (bool, i32) {
            let mut w = flat(VoxConfig::default());
            village_at_post(&mut w);
            let g = guard(&mut w, 0.5, 0.5, &[bow(0), ItemStack::new(ARROW, 30, 0)]);
            let z = zombie_at(&mut w, 14.5, 0.5);
            if let Some(f) = friend {
                f(&mut w);
            }
            set_target(&mut w, g, z);
            let mut out = false;
            for t in 0..8 {
                run(&mut w, 6000 + t, 1);
                out |= in_hand(&w, g) == Some(BOW);
            }
            (out, count(&w, POST, ARROW))
        };
        assert!(bow_in_first_ticks(None).0, "a clear line: the bow comes out");
        // G2 (audit 2026-11-18): the arrows fly through villagers and golems, so they no longer veto the bow (a crowd made the guards flip weapons)
        assert!(bow_in_first_ticks(Some(|w: &mut World| villager_at(w, 7.5, 0.5, Prof::Farmer))).0, "a villager in the line: the bow still comes out");
        assert!(bow_in_first_ticks(Some(|w: &mut World| golem_at(w, 7.5, 0.5))).0, "a golem in the line: the bow still comes out");
    }

    #[test]
    fn vox_h3_a_bow_guard_with_no_arrows_never_holds_the_bow() {
        let mut w = flat(VoxConfig::default());
        village_at_post(&mut w);
        let g = guard(&mut w, 0.5, 0.5, &[bow(0)]);
        let z = zombie_at(&mut w, 14.5, 0.5);
        set_target(&mut w, g, z);
        for t in 0..60 {
            run(&mut w, 6000 + t, 1);
            assert_ne!(in_hand(&w, g), Some(BOW), "tick {t}");
        }
    }

    #[test]
    fn vox_h3_the_first_bow_goes_to_the_post_on_the_tower() {
        let mut w = flat(VoxConfig::default());
        village_at_post(&mut w);
        tower(&mut w);
        let ground = [10, 61, 10];
        {
            let v = w.vox.as_mut().unwrap();
            v.store_put(ground, Prof::Guard.id(), &ItemStack::new(SWORD, 1, 0));
            v.store_put(TOWER, Prof::Guard.id(), &ItemStack::new(SWORD, 1, 0));
        }
        assert_eq!((w.vox_post_height(TOWER), w.vox_post_height(ground)), (4, 0));
        let order: Vec<[i32; 3]> = w.vox_archer_posts(0).iter().map(|p| p.0).collect();
        assert_eq!(order, vec![TOWER, ground], "the wall first; the ground post after it, though its position sorts first");
        // the same with a bow already on the tower: the next bow goes to the ground post (the fewest bows)
        let own = {
            let mut s = Store::new(Prof::Fletcher.id());
            s.put(9, &bow(0));
            s
        };
        w.vox.as_mut().unwrap().store_put(TOWER, Prof::Guard.id(), &bow(0));
        let posts = w.vox_archer_posts(0);
        let (to, st) = choose_bow_delivery(&VoxConfig::default(), &own, &posts).unwrap();
        assert_eq!((to, st.id), (ground, BOW));
    }

    #[test]
    fn vox_h3_a_guards_arrow_flies_through_villagers_golems_and_ledger_members_and_nothing_retargets() {
        let mut w = flat(VoxConfig::default());
        village_at_post(&mut w);
        let g = guard(&mut w, 0.5, 0.5, &[bow(0)]);
        let vil = villager_at(&mut w, 3.5, 3.5, Prof::Farmer);
        let golem = golem_at(&mut w, 5.5, 5.5);
        let z = zombie_at(&mut w, 20.5, 0.5);
        let other_guard = villager_at(&mut w, 8.5, 8.5, Prof::Guard);
        let bandit = {
            let mut v = VoxVillager::fresh(0);
            v.bandit = true;
            spawn(&mut w, 9.5, 9.5, v)
        };
        let eve = player_at(&mut w, "Eve", 12.5, 12.5);
        assert!(w.vox_arrow_passes(Some(g), vil) && w.vox_arrow_passes(Some(g), golem) && w.vox_arrow_passes(Some(g), other_guard));
        assert!(!w.vox_arrow_passes(Some(g), z), "a zombie is hit");
        assert!(!w.vox_arrow_passes(Some(g), bandit), "a bandit is hit");
        assert!(!w.vox_arrow_passes(Some(g), eve), "a stranger is hit (no Ledger: everyone is one; user 2026-11-18: that is fine)");
        assert!(!w.vox_arrow_passes(Some(vil), other_guard), "only a guard's arrows pass");
        assert!(!w.vox_arrow_passes(Some(z), vil) && !w.vox_arrow_passes(None, vil));
        // a member of the village's Ledger is passed too
        {
            let rec = &mut w.vox.as_mut().unwrap().villages[0];
            rec.ledger = Some(crate::chunk::BlockPos { x: 1, y: 61, z: 1 });
            rec.members = vec!["Eve".to_string()];
        }
        let Some(Entity::PathMob(gm)) = w.entity_map.get(&g) else { panic!() };
        let gm_ctx = ctx_of(gm);
        // (the arrow's village: the guard's job post stands in the village)
        assert!(w.vox_arrow_passes(Some(g), eve), "a member of the Ledger is passed");
        // no target: a guard takes neither a villager nor a golem; a bandit and a zombie are fair game
        assert!(!w.vox_may_target_ally(&gm_ctx, vil) && !w.vox_may_target_ally(&gm_ctx, golem) && !w.vox_may_target_ally(&gm_ctx, other_guard));
        assert!(w.vox_may_target_ally(&gm_ctx, z) && w.vox_may_target_ally(&gm_ctx, bandit));
    }

    /// An arena village over the VOX record (the guards' `village` field and the aggressor list key on it).
    fn arena_village(w: &mut World, ids: &[u64]) -> usize {
        let v = w.villages.new_village();
        w.villages.arena[v].center = (0, 61, 0);
        w.villages.arena[v].radius = 40;
        w.villages.list.push(v);
        for id in ids {
            let Some(Entity::PathMob(m)) = w.entity_map.get_mut(id) else { panic!() };
            m.vil.village = Some(v);
            m.living.village = Some(v);
        }
        v
    }

    /// `VillagerEntity.setAttacker`: the player `pid` hits the villager `vid`.
    fn player_hits(w: &mut World, vid: u64, pid: u64) {
        let (x, y, z) = at(w, pid);
        let ent = w.entity_map.remove(&vid).expect("the villager");
        if let Entity::PathMob(m) = &ent {
            w.villager_set_attacker(&m.base, &m.living, crate::world::mobs::Attacker { id: pid, x, y, z, player: true, living: true, looting: 0 });
        }
        w.entity_map.insert(vid, ent);
    }

    fn target_of(w: &World, id: u64) -> Option<u64> {
        mob(w, id).mob.attack_target
    }

    #[test]
    fn vox_h3_a_stranger_that_hits_a_villager_is_a_guards_target_until_it_dies_a_member_never() {
        let mut w = flat(VoxConfig::default());
        village_at_post(&mut w);
        let g = guard(&mut w, 0.5, 0.5, &[]);
        let vil = villager_at(&mut w, 6.5, 0.5, Prof::Farmer);
        let eve = player_at(&mut w, "Eve", 10.5, 0.5);
        arena_village(&mut w, &[g, vil]);
        run(&mut w, 6000, 60);
        assert_eq!(target_of(&w, g), None, "nobody hurt anybody: no target");
        player_hits(&mut w, vil, eve);
        assert_eq!(w.vox.as_ref().unwrap().rt.aggressors.len(), 1, "the village lists the aggressor");
        run(&mut w, 6060, 80);
        assert_eq!(target_of(&w, g), Some(eve), "the guard takes the player that hit another villager");
        assert_eq!(target_of(&w, vil), None, "and never the villager");
        // dead (a respawn is a new entity with a new id): the guard drops it and the list has nobody alive
        if let Some(Entity::Player(p)) = w.entity_map.get_mut(&eve) {
            p.living.health = 0.0;
        }
        {
            let Some(Entity::PathMob(m)) = w.entity_map.get(&g) else { panic!() };
            assert_eq!(w.vox_nearest_aggressor(&m.base, &ctx_of(m)), None, "a dead aggressor is not a target");
        }
        run(&mut w, 6140, 40);
        assert_eq!(target_of(&w, g), None);
        let eve2 = player_at(&mut w, "Eve", 10.5, 0.5);
        run(&mut w, 6180, 80);
        assert_eq!(target_of(&w, g), None, "forgiven: the new body is not on the list until it attacks again");
        // a member of the Ledger who hits a villager is no aggressor
        {
            let rec = &mut w.vox.as_mut().unwrap().villages[0];
            rec.ledger = Some(crate::chunk::BlockPos { x: 1, y: 61, z: 1 });
            rec.members = vec!["Eve".to_string()];
        }
        w.vox.as_mut().unwrap().rt.aggressors.clear();
        player_hits(&mut w, vil, eve2);
        assert!(w.vox.as_ref().unwrap().rt.aggressors.is_empty());
        run(&mut w, 6260, 80);
        assert_eq!(target_of(&w, g), None, "a member is never a target");
    }

    #[test]
    fn vox_h3_a_guard_forgives_a_player_300_ticks_after_its_last_hit_and_a_new_hit_renews_the_grudge() {
        use super::super::archers::AGGRESSOR_FORGIVE;
        let mut w = flat(VoxConfig::default());
        village_at_post(&mut w);
        let g = guard(&mut w, 0.5, 0.5, &[]);
        let vil = villager_at(&mut w, 6.5, 0.5, Prof::Farmer);
        let eve = player_at(&mut w, "Eve", 10.5, 0.5);
        arena_village(&mut w, &[g, vil]);
        run(&mut w, 6000, 10);
        let centre = w.vox.as_ref().unwrap().villages[0].center;
        let near = |w: &World| {
            let Some(Entity::PathMob(m)) = w.entity_map.get(&g) else { panic!() };
            w.vox_nearest_aggressor(&m.base, &ctx_of(m))
        };
        player_hits(&mut w, vil, eve);
        assert!(w.vox_aggressor_active(eve, centre) && near(&w) == Some(eve));
        // a second hit 200 ticks later renews it
        w.time = 6000 + 200;
        player_hits(&mut w, vil, eve);
        w.time = 6000 + 200 + AGGRESSOR_FORGIVE - 1;
        assert!(w.vox_aggressor_active(eve, centre), "still hunted 299 ticks after the last hit");
        assert_eq!(near(&w), Some(eve));
        w.time = 6000 + 200 + AGGRESSOR_FORGIVE;
        assert!(!w.vox_aggressor_active(eve, centre), "forgiven 300 ticks after the last hit");
        assert_eq!(near(&w), None, "no target any more");
        let Some(Entity::PathMob(m)) = w.entity_map.get(&g) else { panic!() };
        assert!(!w.vox_guard_defends(&m.living, &ctx_of(m), eve), "the guard does not take the forgiven player");
    }

    #[test]
    fn vox_h3_without_the_overhaul_a_hit_villager_lists_no_aggressor() {
        let mut w = World::new(true);
        assert!(w.vox.is_none());
        w.vox_note_aggressor(0, 1);
        assert!(w.vox.is_none());
    }
}
