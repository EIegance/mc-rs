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
    w.entity_map.insert(id, Entity::PathMob(m));
}

/// Mobs that left the world after the one under test: enough to push the oldest ghosts out.
fn bury_many(w: &mut World) {
    for i in 0..3000u64 {
        let mut m = w.new_animal(MobKind::Pig, 1.5, 70.0, 1.5);
        m.base.id = 100_000 + i;
        let e = Entity::PathMob(m);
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
