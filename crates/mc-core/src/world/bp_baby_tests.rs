//! `bp_baby_zombies`: a baby zombie-type mob dies with the drops, the equipment (its own and what it picked up) and the experience of an adult, with the
//! switch on; with it off (or the master switch off) it drops nothing and gives no experience, as in 1.6.4. Other babies and adults are unchanged.

use super::*;
use crate::entity::{Entity, Loot, MobKind};
use crate::item::ItemStack;
use mc_backports::{Backports, Feature};

const MOB: u64 = 7100;
const PLAYER: u64 = 9100;

fn world(b: Backports) -> World {
    let mut w = World::new(true);
    w.empty_for_missing = true;
    w.backports = b;
    // (drops and experience are added only where their chunk is loaded: the mobs stand in chunk (0, 0))
    w.chunks.insert((0, 0), crate::chunk::Chunk::empty(0, 0));
    w
}

/// A mob of `kind` with `loot`, a baby or not, a seeded Random; `sword` gives it the state a picked-up sword leaves (the item in the hand and a drop
/// chance of 2, a sure drop).
fn mob(w: &mut World, kind: MobKind, loot: Loot, baby: bool, sword: bool) {
    let mut m = w.new_animal(kind, 1.5, 70.0, 1.5);
    m.base.id = MOB;
    m.living.loot = loot;
    m.living.baby = baby;
    m.living.health = 5.0;
    m.living.random = mc_jvm::JavaRandom::new(12345);
    if sword {
        m.living.equipment[0] = Some(ItemStack::new(267, 1, 0));
        m.living.drop_chances[0] = 2.0;
    }
    w.entity_map.insert(MOB, Entity::PathMob(Box::new(m)));
}

/// A killing blow from a player that hit the mob (`player_hit_timer`), then the 20 ticks of `tickPostDeath` (the experience).
fn kill_by_player(w: &mut World) {
    let Some(Entity::PathMob(mut m)) = w.entity_map.remove(&MOB) else { panic!("no mob") };
    m.living.player_hit_timer = 100;
    let attacker = Some(mobs::Attacker { id: PLAYER, x: 2.5, y: 70.0, z: 0.5, player: true, living: false, looting: 0 });
    World::living_take_damage_from(w, &mut m.base, &mut m.living, 50.0, false, false, None, attacker);
    for _ in 0..20 {
        w.living_tick_post_death(&mut m.base, &mut m.living);
    }
    w.entity_map.insert(MOB, Entity::PathMob(m));
}

/// The items on the ground: (id, count).
fn items(w: &World) -> Vec<(i32, i32)> {
    let mut v: Vec<(i32, i32)> = w
        .entity_map
        .values()
        .filter_map(|e| match e {
            Entity::Item(i) => Some((i.stack.id, i.stack.size)),
            _ => None,
        })
        .collect();
    v.sort();
    v
}

/// The experience on the ground, the sum of the orbs.
fn xp(w: &World) -> i32 {
    w.entity_map
        .values()
        .map(|e| match e {
            Entity::XpOrb(o) => o.xp,
            _ => 0,
        })
        .sum()
}

#[test]
fn a_baby_zombie_that_picked_up_a_sword_drops_it_with_its_xp() {
    let mut w = world(Backports::all());
    mob(&mut w, MobKind::Zombie, Loot::Zombie, true, true);
    kill_by_player(&mut w);
    let got = items(&w);
    assert!(got.contains(&(267, 1)), "the picked-up sword drops, as an adult's would: {got:?}");
    // a sure drop adds no equipment experience: the child's 12 (modern; 5 in 1.6.4)
    assert_eq!(xp(&w), 12, "the baby zombie's experience");
}

#[test]
fn a_baby_zombie_drops_its_loot_with_the_switch_on_and_nothing_off() {
    // the rotten flesh count is a draw: over a few seeds the loot shows up on, never off
    let mut on_any = false;
    for seed in 1..=20 {
        let mut on = world(Backports::all());
        mob(&mut on, MobKind::Zombie, Loot::Zombie, true, false);
        if let Some(Entity::PathMob(m)) = on.entity_map.get_mut(&MOB) {
            m.living.random = mc_jvm::JavaRandom::new(seed);
        }
        kill_by_player(&mut on);
        on_any |= items(&on).iter().any(|i| i.0 == 367);
        assert_eq!(xp(&on), 12, "seed {seed}: the experience does not depend on the loot");

        let mut off = world(Backports::all().with(Feature::BabyZombies, false));
        mob(&mut off, MobKind::Zombie, Loot::Zombie, true, true);
        kill_by_player(&mut off);
        assert!(items(&off).is_empty(), "seed {seed}: the switch off drops nothing, the sword too");
        assert_eq!(xp(&off), 0, "seed {seed}: and gives no experience");
    }
    assert!(on_any, "the rotten flesh of the zombie's loot drops for some seed");
}

#[test]
fn the_switch_off_or_the_master_off_is_vanilla_for_a_baby() {
    for b in [Backports::none(), Backports::none().with(Feature::HoeSpeed, true), Backports::all().with(Feature::BabyZombies, false)] {
        let mut w = world(b);
        mob(&mut w, MobKind::Zombie, Loot::Zombie, true, true);
        kill_by_player(&mut w);
        assert!(items(&w).is_empty(), "{b:?}");
        assert_eq!(xp(&w), 0, "{b:?}");
    }
}

#[test]
fn a_baby_zombie_pigman_and_a_villager_zombie_drop_as_adults_do() {
    let mut w = world(Backports::all());
    mob(&mut w, MobKind::ZombiePigman, Loot::Pigman, true, true);
    kill_by_player(&mut w);
    assert!(items(&w).contains(&(267, 1)), "the pigman's picked-up sword");
    assert_eq!(xp(&w), 12);
    // a zombie villager is a zombie (the `zombie_villager` flag on the Zombie loot)
    let mut v = world(Backports::all());
    mob(&mut v, MobKind::Zombie, Loot::Zombie, true, true);
    if let Some(Entity::PathMob(m)) = v.entity_map.get_mut(&MOB) {
        m.zombie_villager = true;
    }
    kill_by_player(&mut v);
    assert!(items(&v).contains(&(267, 1)));
    assert_eq!(xp(&v), 12);
}

#[test]
fn other_babies_drop_nothing_and_give_no_experience() {
    // a baby pig keeps 1.6.4's: nothing, not even the experience, with the switch on
    let mut w = world(Backports::all());
    mob(&mut w, MobKind::Pig, Loot::Pig { saddled: false }, true, false);
    kill_by_player(&mut w);
    assert!(items(&w).is_empty());
    assert_eq!(xp(&w), 0);
}

#[test]
fn an_adult_zombie_is_unchanged_by_the_switch() {
    let mut on = world(Backports::all());
    mob(&mut on, MobKind::Zombie, Loot::Zombie, false, true);
    kill_by_player(&mut on);
    let mut off = world(Backports::none());
    mob(&mut off, MobKind::Zombie, Loot::Zombie, false, true);
    kill_by_player(&mut off);
    assert_eq!(items(&on), items(&off), "the same drops");
    assert!(items(&on).contains(&(267, 1)));
    assert_eq!(xp(&on), 5, "the adult's 5, no child factor");
    assert_eq!(xp(&on), xp(&off));
}
