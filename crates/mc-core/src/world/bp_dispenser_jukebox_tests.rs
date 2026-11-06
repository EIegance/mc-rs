//! `bp_dispenser_jukebox`: a dispenser facing an empty jukebox puts its disc in (event 1005 with the disc's id, metadata 1, the comparator's signal),
//! a full jukebox or a dispenser facing elsewhere shoots the disc out as in 1.6.4, and with the switch off the disc is always shot out.

use super::*;
use crate::block_entity::BlockEntity;
use crate::custom_art::tag::DiscTag;
use crate::entity::Entity;
use crate::custom_art::CUSTOM_DISC;
use crate::item::ItemStack;
use mc_backports::{Backports, Feature};

const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn on() -> Backports {
    Backports::none().with(Feature::DispenserJukebox, true)
}

/// A dispenser at (2, 64, 1) facing `facing` (4 west, 5 east) holding `disc`; an empty jukebox at (1, 64, 1).
fn rig(b: Backports, facing: i32, disc: ItemStack) -> World {
    let mut w = World::new(true);
    w.empty_for_missing = true;
    w.backports = b;
    w.log_sounds = true;
    w.chunks.insert((0, 0), crate::chunk::Chunk::empty(0, 0));
    w.set_block_with_metadata(1, 64, 1, 84, 0, 0);
    w.set_block_with_metadata(2, 64, 1, 23, facing, 0);
    // (onAdded turned it away from the jukebox: set the facing again)
    w.set_block_metadata(2, 64, 1, facing, 0);
    assert_eq!(w.get_block_metadata(2, 64, 1), facing);
    w.dispenser_set_item(2, 64, 1, 0, disc);
    w.pin_dispenser_random(2, 64, 1, 42);
    w.heard.clear();
    w
}

fn record(w: &mut World) -> Option<ItemStack> {
    match w.get_block_entity(1, 64, 1) {
        Some(BlockEntity::RecordPlayer(r)) => r.clone(),
        other => panic!("no jukebox ({other:?})"),
    }
}

fn slot(w: &mut World) -> Option<ItemStack> {
    match w.get_block_entity(2, 64, 1) {
        Some(BlockEntity::Dispenser(d)) => d.inventory[0].clone().filter(|s| s.size > 0),
        other => panic!("no dispenser ({other:?})"),
    }
}

fn events(w: &World, event: i32) -> Vec<i32> {
    w.heard
        .iter()
        .filter_map(|e| match e {
            EntityEvent::WorldEvent { event: ev, data, .. } if *ev == event => Some(*data),
            _ => None,
        })
        .collect()
}

fn items_in_world(w: &World) -> usize {
    w.entity_map.values().filter(|e| matches!(e, Entity::Item(_))).count()
}

fn custom_disc() -> ItemStack {
    DiscTag { hash: HASH.into(), title: "Song".into(), author: "Alex".into(), seconds: 215, signal: 7, look: Default::default() }.to_stack()
}

#[test]
fn a_record_goes_into_the_empty_jukebox_and_plays() {
    let mut w = rig(on(), 4, ItemStack::new(2257, 1, 0));
    w.dispenser_tick(23, 2, 64, 1);
    assert_eq!(record(&mut w).map(|r| r.id), Some(2257));
    assert_eq!(w.get_block_metadata(1, 64, 1), 1);
    assert_eq!(events(&w, 1005), vec![2257], "the play event carries the disc's id");
    assert_eq!(events(&w, 1000).len(), 1, "the dispenser's click");
    assert_eq!(events(&w, 2000).len(), 1, "and its smoke");
    assert!(slot(&mut w).is_none(), "the disc left the dispenser");
    assert_eq!(items_in_world(&w), 0, "nothing was shot out");
    // the comparator reads 2257 + 1 - 2256
    assert_eq!(crate::custom_art::jukebox_signal(&record(&mut w).unwrap()), 2);
}

#[test]
fn a_stack_of_records_gives_one_disc() {
    let mut d = ItemStack::new(2256, 1, 0);
    d.size = 3;
    let mut w = rig(on(), 4, d);
    w.dispenser_tick(23, 2, 64, 1);
    assert_eq!(slot(&mut w).map(|s| s.size), Some(2));
    assert_eq!(record(&mut w).map(|r| r.size), Some(1));
}

#[test]
fn a_custom_disc_keeps_its_data_and_signal() {
    let mut w = rig(on(), 4, custom_disc());
    w.dispenser_tick(23, 2, 64, 1);
    let r = record(&mut w).expect("inserted");
    assert_eq!(r.id, CUSTOM_DISC);
    assert_eq!(DiscTag::from_stack(&r).map(|t| (t.hash, t.signal, t.title)), Some((HASH.to_string(), 7, "Song".to_string())));
    assert_eq!(events(&w, 1005), vec![CUSTOM_DISC]);
    assert_eq!(crate::custom_art::jukebox_signal(&r), 7);
}

#[test]
fn a_full_jukebox_leaves_the_disc_to_the_normal_dispense() {
    let mut w = rig(on(), 4, ItemStack::new(2258, 1, 0));
    assert!(w.jukebox_insert(1, 64, 1, &ItemStack::new(2259, 1, 0)));
    w.heard.clear();
    w.dispenser_tick(23, 2, 64, 1);
    assert_eq!(record(&mut w).map(|r| r.id), Some(2259), "the old disc stays");
    assert!(events(&w, 1005).is_empty());
    assert_eq!(items_in_world(&w), 1, "shot out as an item");
    assert!(slot(&mut w).is_none());
    assert_eq!(events(&w, 1000).len(), 1);
}

#[test]
fn the_switch_off_shoots_the_record_out() {
    let mut w = rig(Backports::none(), 4, ItemStack::new(2257, 1, 0));
    w.dispenser_tick(23, 2, 64, 1);
    assert!(record(&mut w).is_none());
    assert_eq!(w.get_block_metadata(1, 64, 1), 0);
    assert!(events(&w, 1005).is_empty());
    assert_eq!(items_in_world(&w), 1);
    // also for a Custom Disc
    let mut w = rig(Backports::none(), 4, custom_disc());
    w.dispenser_tick(23, 2, 64, 1);
    assert!(record(&mut w).is_none());
    assert_eq!(items_in_world(&w), 1);
}

#[test]
fn a_dispenser_facing_away_is_vanilla() {
    let mut w = rig(on(), 5, ItemStack::new(2257, 1, 0));
    w.dispenser_tick(23, 2, 64, 1);
    assert!(record(&mut w).is_none());
    assert!(events(&w, 1005).is_empty());
    assert_eq!(items_in_world(&w), 1);
}

#[test]
fn other_items_and_a_client_world_are_untouched() {
    let mut w = rig(on(), 4, ItemStack::new(280, 1, 0));
    w.dispenser_tick(23, 2, 64, 1);
    assert!(record(&mut w).is_none());
    assert_eq!(items_in_world(&w), 1);
    // a client's world changes nothing (the server's answer arrives as a block update)
    let mut c = World::new(true);
    c.is_multiplayer = true;
    c.empty_for_missing = true;
    c.chunks.insert((0, 0), crate::chunk::Chunk::empty(0, 0));
    c.set_block_with_metadata(1, 64, 1, 84, 0, 0);
    assert!(c.jukebox_insert(1, 64, 1, &ItemStack::new(2257, 1, 0)));
    assert_eq!(c.get_block_metadata(1, 64, 1), 0);
    // no jukebox: false
    assert!(!c.jukebox_insert(5, 64, 5, &ItemStack::new(2257, 1, 0)));
}
