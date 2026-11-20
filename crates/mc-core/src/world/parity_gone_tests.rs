//! A window that stays open after its horse or villager left the world keeps working on the Java object (`HorseMenu` holds its
//! inventory, `TraderMenu` the merchant): the port used to panic on the next click.

use super::*;
use crate::entity::{Entity, MobKind};
use crate::item::ItemStack;

const HORSE: u64 = 7200;
const VILLAGER: u64 = 7201;

fn world() -> World {
    let mut w = World::new(true);
    w.empty_for_missing = true;
    w.chunks.insert((0, 0), crate::chunk::Chunk::empty(0, 0));
    w
}

fn spawn(w: &mut World, kind: MobKind, id: u64) {
    let mut m = w.new_animal(kind, 1.5, 70.0, 1.5);
    m.base.id = id;
    w.entity_map.insert(id, Entity::PathMob(Box::new(m)));
}

/// Mobs that left the world after the one under test: enough to push the oldest ghosts out.
fn bury_many(w: &mut World) {
    for i in 0..3000u64 {
        let mut m = w.new_animal(MobKind::Pig, 1.5, 70.0, 1.5);
        m.base.id = 100_000 + i;
        let e = Entity::PathMob(Box::new(m));
        w.bury(100_000 + i, &e);
    }
}

fn saddle_of(w: &World, id: u64) -> bool {
    w.horse_inventory(id).is_some_and(|inv| inv[0].is_some())
}

#[test]
fn a_horse_menu_click_after_the_horse_left_changes_the_object_that_left() {
    let mut w = world();
    spawn(&mut w, MobKind::Horse, HORSE);
    w.remove_entity_now(HORSE);
    assert!(!w.entity_map.contains_key(&HORSE));
    assert!(!saddle_of(&w, HORSE));
    w.horse_store_inventory(HORSE, &[Some(ItemStack::new(329, 1, 0)), None]);
    assert!(saddle_of(&w, HORSE), "the orphan's inventory took the saddle");
    assert!(!w.entity_map.contains_key(&HORSE), "it did not come back into the world");
    w.horse_set_slot(HORSE, 0, None);
    assert!(!saddle_of(&w, HORSE));
}

#[test]
fn a_horse_menu_click_after_even_the_ghost_is_gone_does_not_crash() {
    let mut w = world();
    spawn(&mut w, MobKind::Horse, HORSE);
    w.remove_entity_now(HORSE);
    bury_many(&mut w);
    assert!(w.horse_inventory(HORSE).is_none());
    w.horse_store_inventory(HORSE, &[Some(ItemStack::new(329, 1, 0)), None]);
    w.horse_set_slot(HORSE, 0, None);
}

#[test]
fn a_trade_after_the_villager_left_works_on_the_object_that_left() {
    let mut w = world();
    spawn(&mut w, MobKind::Villager, VILLAGER);
    let offers = w.villager_get_offers(VILLAGER);
    assert!(!offers.is_empty());
    w.villager_set_customer(VILLAGER, Some(1));
    w.remove_entity_now(VILLAGER);
    bury_many(&mut w);
    // the customer keeps the object alive in the window: it is not evicted with the others
    assert_eq!(w.villager_customer(VILLAGER), Some(1));
    w.villager_trade(VILLAGER, 0);
    w.villager_update_offer(VILLAGER, true);
    let after = w.villager_get_offers(VILLAGER);
    assert_eq!(after[0].uses, offers[0].uses + 1);
    w.villager_set_customer(VILLAGER, None);
    assert_eq!(w.villager_customer(VILLAGER), None);
}

#[test]
fn a_trade_event_of_a_villager_that_is_not_kept_at_all_is_ignored() {
    let mut w = world();
    w.villager_trade(VILLAGER, 0);
    w.villager_update_offer(VILLAGER, false);
    assert_eq!(w.villager_customer(VILLAGER), None);
}

// ---- a witch whose target left the world (`ProjectileAttackGoal` keeps its own reference)

fn spawn_at(w: &mut World, kind: MobKind, id: u64, x: f64) {
    let mut m = w.new_animal(kind, x, 70.0, 1.5);
    m.base.id = id;
    w.entity_map.insert(id, Entity::PathMob(Box::new(m)));
}

/// A witch at (1.5, 70, 1.5) throws at `target`: the potion it threw.
fn witch_throws_at(w: &mut World, target: u64) -> i32 {
    let m = w.new_animal(MobKind::Witch, 1.5, 70.0, 1.5);
    let (e, mut l) = (m.base.clone(), m.living.clone());
    let before = w.entity_map.len();
    w.witch_ranged_attack(&e, &mut l, false, target);
    assert_eq!(w.entity_map.len(), before + 1, "one potion was thrown");
    w.entity_map
        .values()
        .find_map(|t| match t {
            Entity::Thrown(t) => Some(t.potion),
            _ => None,
        })
        .expect("the potion")
}

#[test]
fn a_witch_throws_at_a_target_that_left_the_world_by_what_the_object_had() {
    // alive when it left, 5 blocks away: poison (health 10 >= 8, not poisoned)
    let mut w = world();
    spawn_at(&mut w, MobKind::Cow, 7300, 6.5);
    w.remove_entity_now(7300);
    assert!(!w.entity_map.contains_key(&7300));
    assert_eq!(witch_throws_at(&mut w, 7300), 32660);
    // 13 blocks away and not slowed: slowness
    let mut w = world();
    spawn_at(&mut w, MobKind::Cow, 7301, 14.5);
    w.remove_entity_now(7301);
    assert_eq!(witch_throws_at(&mut w, 7301), 32698);
    // dead (health 0) when it left, 5 blocks away: the poison branch is skipped, harming stays
    let mut w = world();
    spawn_at(&mut w, MobKind::Cow, 7302, 6.5);
    let Some(Entity::PathMob(c)) = w.entity_map.get_mut(&7302) else { panic!() };
    c.living.health = 0.0;
    w.remove_entity_now(7302);
    assert_eq!(witch_throws_at(&mut w, 7302), 32732);
}

// ---- the references of the village goals after the object was evicted (more than 1536 buried since)

use super::mobs::AnimalCtx;
use super::mobs::Attacker;
use crate::entity::PathMob;

fn village_of(w: &mut World) -> usize {
    let v = w.villages.new_village();
    w.villages.arena[v].ticks = 100;
    v
}

fn attacker(id: u64) -> Attacker {
    Attacker { id, x: 0.0, y: 0.0, z: 0.0, player: false, living: true, looting: 0 }
}

#[test]
fn a_village_attacker_that_left_and_was_evicted_is_measured_at_its_last_position() {
    let mut w = world();
    let v = village_of(&mut w);
    spawn_at(&mut w, MobKind::Skeleton, 7310, 11.5);
    spawn_at(&mut w, MobKind::Skeleton, 7311, 4.5);
    w.remove_entity_now(7310);
    w.remove_entity_now(7311);
    bury_many(&mut w);
    assert!(w.entity_or_ghost(7310).is_none() && w.entity_or_ghost(7311).is_none());
    // 7399 was never anywhere: it cannot be measured and is skipped
    w.villages.arena[v].attackers = vec![(7310, 0), (7399, 0), (7311, 0)];
    let golem = w.new_animal(MobKind::IronGolem, 1.5, 70.0, 1.5);
    assert_eq!(w.village_nearest_attacker(v, &golem.base), Some(7311));
}

#[test]
fn a_villager_killed_by_an_evicted_monster_stops_the_mating_a_cow_does_not() {
    let mut w = world();
    let v = village_of(&mut w);
    spawn_at(&mut w, MobKind::Skeleton, 7320, 4.5);
    spawn_at(&mut w, MobKind::Cow, 7321, 4.5);
    w.remove_entity_now(7320);
    w.remove_entity_now(7321);
    bury_many(&mut w);
    assert!(w.removed_monster.contains(&7320) && !w.removed_monster.contains(&7321));
    let mut vil = w.new_villager(0, 1.5, 70.0, 1.5);
    vil.living.village = Some(v);
    w.villager_die_hook(&vil.base, &vil.living, Some(attacker(7321)));
    w.villager_die_hook(&vil.base, &vil.living, Some(attacker(7399)));
    assert_eq!(w.villages.arena[v].last_mating_ticks, 0);
    w.villager_die_hook(&vil.base, &vil.living, Some(attacker(7320)));
    assert_eq!(w.villages.arena[v].last_mating_ticks, 100);
}

#[test]
fn the_removed_monster_record_is_trimmed_with_the_positions() {
    let mut w = world();
    spawn_at(&mut w, MobKind::Zombie, 7330, 4.5);
    w.remove_entity_now(7330);
    assert!(w.removed_monster.contains(&7330));
    for i in 0..20_000u64 {
        w.remember_removed(1_000_000 + i, (0.0, 0.0, 0.0));
    }
    assert!(!w.removed_positions.contains_key(&7330));
    assert!(!w.removed_monster.contains(&7330));
}

fn villager_ctx(m: &PathMob) -> AnimalCtx {
    AnimalCtx { kind: MobKind::Villager, age: 0, in_love: 0, attack_target: None, safe_fall: 3, tame: m.tame.clone(), vil: m.vil.clone(), witch_aggressive: false, dmd: None, hunter: false, hunt_cd: std::cell::Cell::new(0) }
}

#[test]
fn a_followed_golem_that_was_evicted_ends_the_goal() {
    let mut w = world();
    spawn_at(&mut w, MobKind::IronGolem, 7340, 4.5);
    w.remove_entity_now(7340);
    bury_many(&mut w);
    let vil = w.new_villager(0, 1.5, 70.0, 1.5);
    let nav = (*vil.nav).clone();
    let mut goal = crate::entity::Goal::FollowGolem { golem: Some(7340), golem_looking_ticks: 0, following: true };
    assert!(!w.golem_goal_should_continue(&vil.base, &nav, &mut goal));
}

#[test]
fn a_mate_and_a_fled_zombie_that_were_evicted_keep_their_last_position_or_are_out_of_reach() {
    let mut w = world();
    spawn_at(&mut w, MobKind::Villager, 7350, 3.5);
    w.remove_entity_now(7350);
    bury_many(&mut w);
    let mut m = w.new_villager(0, 1.5, 70.0, 1.5);
    let mut ax = villager_ctx(&m);
    // the mate left and was evicted: the goal still walks to where it stood (no panic); a mate nothing is known of is not looked at
    for mate in [7350u64, 7399] {
        let mut goal = crate::entity::Goal::VillagerMating { mate: Some(mate), village: None, breed_timer: 100 };
        w.vil_goal_tick(&mut m.base, &mut m.living, &mut m.nav, &mut m.look, &mut goal, &mut ax);
        assert!(matches!(goal, crate::entity::Goal::VillagerMating { breed_timer: 99, .. }));
    }
    // a zombie that left and was evicted: the villager runs at the slow speed when its position is not known at all
    let mut goal = crate::entity::Goal::FleeZombie { class: crate::entity::FleeClass::Zombie, range: 8.0, slow: 0.6, fast: 0.65, target: Some(7399), path: None };
    w.vil_goal_tick(&mut m.base, &mut m.living, &mut m.nav, &mut m.look, &mut goal, &mut ax);
    assert_eq!(m.nav.speed, 0.6);
}

#[test]
fn breeding_with_a_mate_that_was_evicted_makes_the_child_anyway() {
    let mut w = world();
    spawn_at(&mut w, MobKind::Villager, 7360, 1.5);
    w.remove_entity_now(7360);
    bury_many(&mut w);
    let mut m = w.new_villager(0, 1.5, 70.0, 1.5);
    let mut ax = villager_ctx(&m);
    let before = w.entity_map.len();
    w.villager_breed(&mut m.base, &mut m.living, &mut ax, 7360);
    assert_eq!(w.entity_map.len(), before + 1);
}
