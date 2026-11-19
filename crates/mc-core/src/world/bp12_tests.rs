//! The backports of BP-12 on a world: wither roses (204): the soil they stand on, the rose a wither's kill leaves, the Wither effect on whoever stands in
//! one, the flower pot. With the switch off none of it is reachable (no kill hook, no touch, no recipe, no creative entry).

use super::mobs::Attacker;
use super::*;
use crate::chunk::Chunk;
use crate::entity::{Entity, MobKind, PlayerEntity};
use crate::item::ItemStack;
use mc_backports::{Backports, Feature};

const ROSE: i32 = 204;
const WITHER: i32 = super::effects::WITHER_EFFECT;

fn on() -> Backports {
    Backports::none().with(Feature::WitherRose, true)
}

/// A stone plateau (y 0..=63) over 3 x 3 chunks with the backports `b`, difficulty normal, and a survival player standing at (8.5, 64, 8.5).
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
    w.difficulty = 2;
    w.spawn_point = (8, 63, 8);
    let mut p = w.new_server_player("t", (8, 64, 8), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, 8.5, 64.0, 8.5, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    (w, p)
}

fn rose_items(w: &World) -> usize {
    w.entity_map.values().filter(|e| matches!(e, Entity::Item(i) if i.stack.id == ROSE)).count()
}

fn zombie_at(w: &mut World, x: f64, z: f64) -> u64 {
    let m = w.new_animal(MobKind::Zombie, x, 64.0, z);
    w.add_entity_id(Entity::PathMob(Box::new(m))).expect("a zombie")
}

fn attacker_of(w: &World, id: u64) -> Attacker {
    let b = w.entity_map[&id].base();
    Attacker { id, x: b.x, y: b.y, z: b.z, player: false, living: true, looting: 0 }
}

fn mob_effect(w: &World, id: u64) -> Option<i32> {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m.living.effect_amplifier(WITHER),
        Entity::Player(p) => p.living.effect_amplifier(WITHER),
        other => panic!("{other:?}"),
    }
}

/// The entity stands in the rose at (12, 64, 12): the block collision it meets on the server.
fn touch(w: &mut World, id: u64) {
    let mut base = w.entity_map[&id].base().clone();
    let mut damage = Vec::new();
    w.block_collision_at(&mut base, 12, 64, 12, &mut damage);
    assert!(damage.is_empty(), "a rose hurts through its effect, not a hazard");
    w.apply_wither_rose_touches();
}

#[test]
fn a_wither_rose_stands_on_grass_dirt_farmland_netherrack_and_soul_sand_not_on_stone_or_sand() {
    let (mut w, _) = plateau(on());
    for (soil, want) in [(2, true), (3, true), (60, true), (87, true), (88, true), (1, false), (12, false), (13, false), (0, false), (110, false)] {
        w.set_block_with_metadata(12, 63, 12, soil, 0, 3);
        assert_eq!(crate::block_logic::can_be_placed(&mut w, ROSE, 12, 64, 12), want, "can be placed on {soil}");
        assert_eq!(crate::block_logic::can_survive(&mut w, ROSE, 12, 64, 12), want, "survives on {soil}");
    }
    // not into an occupied cell
    w.set_block_with_metadata(12, 63, 12, 2, 0, 3);
    w.set_block_with_metadata(12, 64, 12, 1, 0, 3);
    assert!(!crate::block_logic::can_be_placed(&mut w, ROSE, 12, 64, 12));
    // the roses' light rule is not the 1.6.4 flowers': the dark does not matter
    assert!(crate::bp_ext::blocks::wither_rose_soil(87) && !crate::bp_ext::blocks::wither_rose_soil(1));
}

#[test]
fn the_item_places_on_grass_and_netherrack_only_and_the_rose_breaks_when_its_soil_goes() {
    let (mut w, mut p) = plateau(on());
    w.set_block_with_metadata(12, 63, 12, 2, 0, 3);
    w.set_block_with_metadata(14, 63, 12, 87, 0, 3);
    let mut stack = ItemStack::new(ROSE, 3, 0);
    assert!(w.block_item_use_on(&mut p, &mut stack, 12, 63, 12, 1, 0.5, 0.5, 0.5), "on grass");
    assert!(w.block_item_use_on(&mut p, &mut stack, 14, 63, 12, 1, 0.5, 0.5, 0.5), "on netherrack");
    assert_eq!((w.get_block(12, 64, 12), w.get_block(14, 64, 12), stack.size), (ROSE, ROSE, 1));
    assert!(!w.block_item_use_on(&mut p, &mut stack, 10, 63, 12, 1, 0.5, 0.5, 0.5), "not on stone");
    assert_eq!((w.get_block(10, 64, 12), stack.size), (0, 1));
    assert_eq!(w.bp_blocks_used, 1 << 4, "the stamp names the rose");
    assert_eq!(crate::bp_ext::blocks::stamp_keys(w.bp_blocks_used), ["wither_rose"]);
    // a rose has no collision box and drops itself when its soil is dug away
    assert!(w.get_block_collisions(&crate::entity::Aabb::new(12.0, 64.0, 12.0, 13.0, 65.0, 13.0)).is_empty());
    assert_eq!(rose_items(&w), 0);
    w.set_block_with_metadata(12, 63, 12, 0, 0, 3);
    assert_eq!(w.get_block(12, 64, 12), 0, "no soil, no rose");
    assert_eq!(rose_items(&w), 1, "it drops itself");
}

#[test]
fn a_mob_a_wither_kills_leaves_a_rose_where_it_dies_or_drops_one() {
    let (mut w, _) = plateau(on());
    w.set_block_with_metadata(12, 63, 12, 2, 0, 3);
    let wither = w.summon_wither(4.5, 70.0, 4.5, 0.0, None).expect("a wither");
    // on grass: the rose is planted in the mob's cell
    let z = zombie_at(&mut w, 12.5, 12.5);
    let a = attacker_of(&w, wither);
    assert!(w.mob_deal_damage(a, z, 1000.0));
    assert_eq!(w.get_block(12, 64, 12), ROSE, "a rose where the zombie died");
    assert_eq!(rose_items(&w), 0);
    // on stone: nowhere to plant it, so the item drops
    let z2 = zombie_at(&mut w, 14.5, 12.5);
    assert!(w.mob_deal_damage(a, z2, 1000.0));
    assert_eq!(w.get_block(14, 64, 12), 0);
    assert_eq!(rose_items(&w), 1, "dropped as an item");
    // mob griefing off: the item even over grass
    w.set_block_with_metadata(16, 63, 12, 2, 0, 3);
    w.mob_griefing = false;
    let z3 = zombie_at(&mut w, 16.5, 12.5);
    assert!(w.mob_deal_damage(a, z3, 1000.0));
    assert_eq!(w.get_block(16, 64, 12), 0);
    assert_eq!(rose_items(&w), 2);
    w.mob_griefing = true;
    // an occupied cell (the mob stands in a block): the item
    w.set_block_with_metadata(12, 63, 14, 2, 0, 3);
    w.set_block_with_metadata(12, 64, 14, 20, 0, 3);
    let z4 = zombie_at(&mut w, 12.5, 14.5);
    assert!(w.mob_deal_damage(a, z4, 1000.0));
    assert_eq!(w.get_block(12, 64, 14), 20);
    assert_eq!(rose_items(&w), 3);
}

#[test]
fn a_mob_that_something_else_kills_leaves_no_rose_and_with_the_switch_off_none_either() {
    let (mut w, _) = plateau(on());
    w.set_block_with_metadata(12, 63, 12, 2, 0, 3);
    let killer = zombie_at(&mut w, 4.5, 4.5);
    let victim = zombie_at(&mut w, 12.5, 12.5);
    let a = attacker_of(&w, killer);
    assert!(w.mob_deal_damage(a, victim, 1000.0));
    assert_eq!((w.get_block(12, 64, 12), rose_items(&w)), (0, 0), "killed by a zombie");
    // the wither kills with the switch off: 1.6.4's loot only
    let (mut off, _) = plateau(Backports::none());
    off.set_block_with_metadata(12, 63, 12, 2, 0, 3);
    let wither = off.summon_wither(4.5, 70.0, 4.5, 0.0, None).expect("a wither");
    let z = zombie_at(&mut off, 12.5, 12.5);
    let a = attacker_of(&off, wither);
    assert!(off.mob_deal_damage(a, z, 1000.0));
    assert_eq!((off.get_block(12, 64, 12), rose_items(&off)), (0, 0), "off: vanilla");
}

#[test]
fn whoever_stands_in_a_rose_gets_wither_but_not_the_wither_creative_players_or_peaceful() {
    let (mut w, p) = plateau(on());
    w.set_block_with_metadata(12, 63, 12, 2, 0, 3);
    w.set_block_with_metadata(12, 64, 12, ROSE, 0, 3);
    let z = zombie_at(&mut w, 12.5, 12.5);
    assert_eq!(mob_effect(&w, z), None);
    touch(&mut w, z);
    assert_eq!(mob_effect(&w, z), Some(crate::bp_ext::blocks::ROSE_EFFECT.0), "Wither II for a mob");
    // a survival player
    let id = p.base.id;
    w.entity_map.insert(id, Entity::Player(Box::new(p.clone())));
    touch(&mut w, id);
    assert_eq!(mob_effect(&w, id), Some(1));
    // a creative player: nothing
    let mut c = p.clone();
    c.abilities.creative_mode = true;
    c.base.id = id + 1000;
    let cid = c.base.id;
    w.entity_map.insert(cid, Entity::Player(Box::new(c)));
    touch(&mut w, cid);
    assert_eq!(mob_effect(&w, cid), None, "not in creative");
    // the wither itself refuses every effect
    let wither = w.summon_wither(12.5, 64.0, 12.5, 0.0, None).expect("a wither");
    touch(&mut w, wither);
    assert_eq!(mob_effect(&w, wither), None);
    // peaceful: nobody
    w.difficulty = 0;
    let z2 = zombie_at(&mut w, 12.5, 12.5);
    touch(&mut w, z2);
    assert_eq!(mob_effect(&w, z2), None, "peaceful");
    assert!(w.wither_rose_touches.is_empty(), "the list is drained");
}

#[test]
fn with_the_switch_off_a_rose_in_the_world_hurts_nobody() {
    let (mut w, _) = plateau(Backports::none());
    w.set_block_with_metadata(12, 63, 12, 2, 0, 3);
    w.set_block_with_metadata(12, 64, 12, ROSE, 0, 3);
    let z = zombie_at(&mut w, 12.5, 12.5);
    touch(&mut w, z);
    assert_eq!(mob_effect(&w, z), None);
}

#[test]
fn a_flower_pot_holds_a_wither_rose_and_gives_it_back() {
    assert_eq!(World::flower_pot_metadata(&ItemStack::new(ROSE, 1, 0)), 12);
    assert_eq!(World::flower_pot_metadata(&ItemStack::new(38, 1, 0)), 1, "the rose is unchanged");
    let (mut w, mut p) = plateau(on());
    w.set_block_with_metadata(12, 64, 12, 140, 0, 3);
    let h = p.held_idx();
    p.inventory.items[h] = Some(ItemStack::new(ROSE, 2, 0));
    assert!(w.flower_pot_use(12, 64, 12, &mut p), "the pot takes it");
    assert_eq!(w.get_block_metadata(12, 64, 12), 12);
    assert_eq!(p.inventory.items[p.held_idx()].as_ref().map(|s| s.size), Some(1));
    w.drop_items(12, 64, 12, 140, 12);
    assert_eq!(rose_items(&w), 1, "breaking the pot returns the rose");
    // off: the pot refuses it
    let (mut off, mut q) = plateau(Backports::none());
    off.set_block_with_metadata(12, 64, 12, 140, 0, 3);
    let h = q.held_idx();
    q.inventory.items[h] = Some(ItemStack::new(ROSE, 2, 0));
    assert!(!off.flower_pot_use(12, 64, 12, &mut q));
    assert_eq!(off.get_block_metadata(12, 64, 12), 0);
}
