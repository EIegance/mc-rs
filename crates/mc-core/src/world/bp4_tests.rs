//! The backport of BP-4 (`bp_more_stats`) on a world: the counters of `bp_ext::stats` count on their events, and with the switch off (a world's
//! default) not one of them is counted, sent or written - the events are 1.6.4's.

use super::*;
use crate::bp_ext::stats as bs;
use crate::chunk::Chunk;
use crate::entity::{Entity, MobKind, PlayerEntity};
use crate::item::ItemStack;
use crate::stats;
use mc_backports::{Backports, Feature};

fn on() -> Backports {
    Backports::none().with(Feature::MoreStats, true)
}

/// A stone plateau (y 0..=63) over 3 x 3 chunks, the backports `b`, the entity events logged, and a survival player standing at (8.5, 64, 8.5).
fn plateau(b: Backports) -> (World, PlayerEntity) {
    let mut w = World::new(true);
    let mut blocks = vec![0u8; 16 * 16 * 256];
    for bx in 0..16 {
        for bz in 0..16 {
            for y in 0..64 {
                blocks[bx << 11 | bz << 7 | y] = 1;
            }
        }
    }
    for cx in -1..=1 {
        for cz in -1..=1 {
            w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
        }
    }
    w.backports = b;
    w.log_changes = true;
    w.difficulty = 2;
    w.spawn_point = (8, 63, 8);
    let mut p = w.new_server_player("t", (8, 64, 8), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, 8.5, 64.0, 8.5, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    (w, p)
}

/// The statistics of the new range the world reported, (id, amount), in order.
fn counted(w: &World) -> Vec<(i32, i32)> {
    w.entity_events
        .iter()
        .filter_map(|e| match e {
            EntityEvent::Stat { stat, amount, .. } if (bs::BASE..bs::END).contains(stat) => Some((*stat, *amount)),
            _ => None,
        })
        .collect()
}

/// Every statistic of the world's events, vanilla's included.
fn all_stats(w: &World) -> Vec<(i32, i32)> {
    w.entity_events
        .iter()
        .filter_map(|e| match e {
            EntityEvent::Stat { stat, amount, .. } => Some((*stat, *amount)),
            _ => None,
        })
        .collect()
}

#[test]
fn items_picked_up_and_dropped_are_counted_by_item_and_amount() {
    for (b, want_pick, want_drop) in [(on(), vec![(bs::PICKED_UP + 264, 3)], vec![(bs::DROPPED + 264, 2)]), (Backports::none(), vec![], vec![])] {
        let (mut w, mut p) = plateau(b);
        // three diamonds lying at the player's feet, ready to be taken
        let mut it = crate::entity::ItemEntity::new(8.5, 64.0, 8.5, ItemStack::new(264, 3, 0));
        it.pickup_delay = 0;
        w.add_entity(Entity::Item(it));
        w.player_collide_entities(&mut p);
        assert_eq!(counted(&w), want_pick, "{b:?}");
        assert_eq!(p.inventory.items.iter().flatten().map(|s| s.size).sum::<i32>(), 3, "the pickup itself is 1.6.4's");
        // a drop of two (Q, or a click outside a menu)
        w.entity_events.clear();
        w.player_drop_item(&mut p, ItemStack::new(264, 2, 0));
        assert_eq!(counted(&w), want_drop, "{b:?}");
    }
}

#[test]
fn a_full_inventory_counts_only_what_went_in() {
    let (mut w, mut p) = plateau(on());
    // the inventory takes 4 of 5 (every other slot is full of stone; one slot holds 60 diamonds)
    for s in p.inventory.items.iter_mut() {
        *s = Some(ItemStack::new(1, 64, 0));
    }
    p.inventory.items[0] = Some(ItemStack::new(264, 60, 0));
    let mut it = crate::entity::ItemEntity::new(8.5, 64.0, 8.5, ItemStack::new(264, 5, 0));
    it.pickup_delay = 0;
    let id = w.add_entity_id(Entity::Item(it)).expect("the item");
    w.player_collide_entities(&mut p);
    assert_eq!(counted(&w), vec![(bs::PICKED_UP + 264, 4)]);
    match w.entity_map.get(&id) {
        Some(Entity::Item(left)) => assert_eq!(left.stack.size, 1, "the rest stays on the ground"),
        _ => panic!("the item entity"),
    }
}

fn pig(w: &mut World, id: u64, kind: MobKind) -> crate::entity::PathMob {
    let mut m = w.new_animal(kind, 9.5, 64.0, 9.5);
    m.base.id = id;
    // (a baby drops nothing: the test world has no loot state)
    m.living.baby = true;
    m.living.health = 1.0;
    m
}

#[test]
fn a_mob_killed_by_the_player_counts_per_type() {
    for (b, want) in [(on(), true), (Backports::none(), false)] {
        let (mut w, p) = plateau(b);
        let mut m = pig(&mut w, 7001, MobKind::Pig);
        assert_eq!(m.living.mob_type, 90);
        let atk = mobs::Attacker { id: p.base.id, x: 8.5, y: 64.0, z: 8.5, player: true, living: true, looting: 0 };
        World::living_take_damage_from(&mut w, &mut m.base, &mut m.living, 50.0, false, false, None, Some(atk));
        assert!(all_stats(&w).contains(&(stats::MOBS_KILLED, 1)), "1.6.4's counter: {:?}", all_stats(&w));
        assert_eq!(counted(&w), if want { vec![(bs::KILLED + 90, 1)] } else { vec![] });
    }
    // a creeper counts as a creeper (50), a bat as a bat (65)
    let (mut w, p) = plateau(on());
    let mut c = pig(&mut w, 7002, MobKind::Creeper);
    let atk = mobs::Attacker { id: p.base.id, x: 8.5, y: 64.0, z: 8.5, player: true, living: true, looting: 0 };
    World::living_take_damage_from(&mut w, &mut c.base, &mut c.living, 50.0, false, false, None, Some(atk));
    assert_eq!(counted(&w), vec![(bs::KILLED + 50, 1)]);
}

#[test]
fn a_mob_that_kills_a_player_is_counted_and_the_time_since_death_restarts() {
    for (b, want) in [(on(), true), (Backports::none(), false)] {
        let (mut w, mut p) = plateau(b);
        let zombie = pig(&mut w, 9000, MobKind::Zombie);
        w.entity_map.insert(9000, Entity::PathMob(Box::new(zombie)));
        let died = w.player_take_damage(&mut p, crate::world::mining::PlayerDamage::Mob { id: 9000, x: 9.5, z: 9.5 }, 100.0);
        assert!(died && p.living.health <= 0.0, "the blow kills");
        assert!(all_stats(&w).contains(&(stats::DEATHS, 1)), "1.6.4's deaths counter");
        let want_stats = if want { vec![(bs::KILLED_BY + 54, 1), (bs::TIME_SINCE_DEATH, bs::RESET)] } else { vec![] };
        assert_eq!(counted(&w), want_stats, "{b:?}");
    }
}

#[test]
fn a_death_by_the_void_or_a_fall_is_killed_by_nothing() {
    let (mut w, mut p) = plateau(on());
    w.player_take_damage(&mut p, crate::world::mining::PlayerDamage::OutOfWorld, 1000.0);
    assert_eq!(counted(&w), vec![(bs::TIME_SINCE_DEATH, bs::RESET)], "no mob type, but the death restarts the timer");
}

#[test]
fn the_interactions_count_once_each() {
    let (mut w, mut p) = plateau(on());
    p.food_level = 10;
    // a cake slice
    w.set_block_with_metadata(10, 64, 8, 92, 0, 3);
    w.cake_use(10, 64, 8, &mut p);
    // a plant in an empty flower pot
    w.set_block_with_metadata(10, 64, 10, 140, 0, 3);
    p.inventory.items[0] = Some(ItemStack::new(38, 1, 0));
    p.selected_slot = 0;
    assert!(w.flower_pot_use(10, 64, 10, &mut p));
    // a water bucket into a cauldron, a bottle out of it
    w.set_block_with_metadata(12, 64, 8, 118, 0, 3);
    p.inventory.items[0] = Some(ItemStack::new(326, 1, 0));
    w.cauldron_use(12, 64, 8, &mut p);
    p.inventory.items[0] = Some(ItemStack::new(374, 1, 0));
    w.cauldron_use(12, 64, 8, &mut p);
    assert_eq!(counted(&w), vec![(bs::EAT_CAKE_SLICE, 1), (bs::POT_FLOWER, 1), (bs::FILL_CAULDRON, 1), (bs::USE_CAULDRON, 1)]);
}

#[test]
fn an_interaction_that_does_nothing_counts_nothing() {
    let (mut w, mut p) = plateau(on());
    // a full player eats no cake; an occupied pot, a full cauldron and an empty one take nothing
    p.food_level = 20;
    w.set_block_with_metadata(10, 64, 8, 92, 0, 3);
    w.cake_use(10, 64, 8, &mut p);
    w.set_block_with_metadata(10, 64, 10, 140, 3, 3);
    p.inventory.items[0] = Some(ItemStack::new(38, 1, 0));
    p.selected_slot = 0;
    assert!(!w.flower_pot_use(10, 64, 10, &mut p));
    w.set_block_with_metadata(12, 64, 8, 118, 3, 3);
    p.inventory.items[0] = Some(ItemStack::new(326, 1, 0));
    w.cauldron_use(12, 64, 8, &mut p);
    w.set_block_with_metadata(14, 64, 8, 118, 0, 3);
    p.inventory.items[0] = Some(ItemStack::new(374, 1, 0));
    w.cauldron_use(14, 64, 8, &mut p);
    assert!(counted(&w).is_empty(), "{:?}", counted(&w));
}

#[test]
fn the_interactions_are_not_counted_with_the_switch_off() {
    let (mut w, mut p) = plateau(Backports::none());
    p.food_level = 10;
    w.set_block_with_metadata(10, 64, 8, 92, 0, 3);
    w.cake_use(10, 64, 8, &mut p);
    w.set_block_with_metadata(10, 64, 10, 140, 0, 3);
    p.inventory.items[0] = Some(ItemStack::new(38, 1, 0));
    p.selected_slot = 0;
    assert!(w.flower_pot_use(10, 64, 10, &mut p));
    assert!(all_stats(&w).is_empty(), "no statistic at all: {:?}", all_stats(&w));
}

#[test]
fn a_punched_note_block_is_played() {
    let (mut w, mut p) = plateau(on());
    w.set_block_with_metadata(10, 64, 8, 25, 0, 3);
    w.player_start_mining(&mut p, 10, 64, 8);
    assert_eq!(counted(&w), vec![(bs::PLAY_NOTEBLOCK, 1)]);
}

#[test]
fn sleeping_in_a_bed_counts_and_restarts_the_time_since_rest() {
    for (b, want) in [(on(), true), (Backports::none(), false)] {
        let (mut w, mut p) = plateau(b);
        w.ambient_darkness = 5;
        // a bed whose head is at (9, 64, 8) (metadata 8: head, facing 0) and whose foot is next to it
        w.set_block_with_metadata(9, 64, 8, 26, 8, 3);
        w.set_block_with_metadata(9, 64, 7, 26, 0, 3);
        w.bed_use(9, 64, 8, &mut p);
        assert!(p.living.sleeping, "the player lies down");
        assert_eq!(counted(&w), if want { vec![(bs::SLEEP_IN_BED, 1), (bs::TIME_SINCE_REST, bs::RESET)] } else { vec![] });
    }
}

#[test]
fn damage_blocked_resisted_and_absorbed_are_counted_in_tenths() {
    // a blow of 10 at difficulty 2 (not scaled): the player's sword blocks 4.5
    let (mut w, mut p) = plateau(on());
    let zombie = pig(&mut w, 9000, MobKind::Zombie);
    w.entity_map.insert(9000, Entity::PathMob(Box::new(zombie)));
    let hit = crate::world::mining::PlayerDamage::Mob { id: 9000, x: 9.5, z: 9.5 };
    p.inventory.items[0] = Some(ItemStack::new(267, 1, 0));
    p.selected_slot = 0;
    p.item_in_use = Some(0);
    assert!(w.player_take_damage(&mut p, hit, 10.0));
    let c = counted(&w);
    assert!(c.contains(&(bs::DAMAGE_BLOCKED, 45)), "{c:?}");
    // diamond chestplate (protection 8): 5.5 of the blocked blow becomes 3.74 (resisted 1.76)
    // the same blow with only an armour: 10 * 17 / 25 = 6.8 (resisted 3.2)
    let (mut w, mut p) = plateau(on());
    let zombie = pig(&mut w, 9000, MobKind::Zombie);
    w.entity_map.insert(9000, Entity::PathMob(Box::new(zombie)));
    p.inventory.armor[2] = Some(ItemStack::new(311, 1, 0));
    assert!(w.player_take_damage(&mut p, hit, 10.0));
    let c = counted(&w);
    assert!(c.contains(&(bs::DAMAGE_RESISTED, 32)), "{c:?}");
    assert!(!c.iter().any(|(s, _)| *s == bs::DAMAGE_BLOCKED || *s == bs::DAMAGE_ABSORBED), "{c:?}");
    // an absorption of 2 hearts' worth takes the first 2
    let (mut w, mut p) = plateau(on());
    let zombie = pig(&mut w, 9000, MobKind::Zombie);
    w.entity_map.insert(9000, Entity::PathMob(Box::new(zombie)));
    p.living.absorption = 2.0;
    assert!(w.player_take_damage(&mut p, hit, 10.0));
    let c = counted(&w);
    assert!(c.contains(&(bs::DAMAGE_ABSORBED, 20)), "{c:?}");
    assert!(!c.iter().any(|(s, _)| *s == bs::DAMAGE_RESISTED), "no armour: nothing resisted: {c:?}");
    // off: the damage statistic of 1.6.4 only
    let (mut w, mut p) = plateau(Backports::none());
    let zombie = pig(&mut w, 9000, MobKind::Zombie);
    w.entity_map.insert(9000, Entity::PathMob(Box::new(zombie)));
    p.living.absorption = 2.0;
    assert!(w.player_take_damage(&mut p, hit, 10.0));
    assert!(counted(&w).is_empty());
    assert!(all_stats(&w).contains(&(stats::DAMAGE_TAKEN, 100)), "1.6.4's damage taken is as before");
}

#[test]
fn sprinting_and_crouching_have_distances_of_their_own() {
    // 0.5 and 0.5 on the ground: 71 cm
    for (sprint, sneak, b, want) in [
        (false, false, on(), stats::CM_WALKED),
        (true, false, on(), bs::CM_SPRINT),
        (false, true, on(), bs::CM_CROUCH),
        (true, false, Backports::none(), stats::CM_WALKED),
        (false, true, Backports::none(), stats::CM_WALKED),
    ] {
        let (mut w, mut p) = plateau(b);
        p.local_stats = Some(Vec::new());
        p.base.sprinting = sprint;
        p.base.sneaking = sneak;
        w.player_movement_stats(&mut p, 0.5, 0.0, 0.5);
        assert_eq!(p.local_stats.as_ref().unwrap(), &vec![(want, 71)], "sprint {sprint} sneak {sneak} {b:?}");
    }
}

#[test]
fn the_body_counts_the_timers_per_tick_and_a_server_player_counts_nothing() {
    let (_w, mut p) = plateau(on());
    p.local_stats = Some(Vec::new());
    p.base.sneaking = true;
    p.local_tick_stats_bp();
    p.base.sneaking = false;
    p.local_tick_stats_bp();
    assert_eq!(p.local_stats.as_ref().unwrap(), &vec![(bs::TIME_SINCE_DEATH, 1), (bs::TIME_SINCE_REST, 1), (bs::SNEAK_TIME, 1), (bs::TIME_SINCE_DEATH, 1), (bs::TIME_SINCE_REST, 1)]);
    // the server's players have no list to count into
    let (_w, mut q) = plateau(on());
    q.local_tick_stats_bp();
    assert!(q.local_stats.is_none());
}

#[test]
fn a_client_world_counts_no_server_statistic() {
    let (mut w, mut p) = plateau(on());
    w.is_multiplayer = true;
    w.player_drop_item(&mut p, ItemStack::new(264, 2, 0));
    p.food_level = 10;
    w.set_block_with_metadata(10, 64, 8, 92, 0, 3);
    w.cake_use(10, 64, 8, &mut p);
    assert!(counted(&w).is_empty(), "the server counts; the client's body only the local ones");
}
