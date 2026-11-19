//! `Explosion.getSource()`: the living entity a blast is credited to. A primed TNT's igniter may be any living entity (a skeleton's
//! burning arrow lit it) and may have left the world (a player who respawned, took a portal or logged out: the object its TNT
//! holds is still that player); a TNT set off by a blast has the blast's source as its igniter. The port used to panic for the
//! first two and to leave the chained TNT without one.

use super::*;
use crate::entity::{BoatEntity, Entity, MinecartEntity, MobKind, PrimedTntEntity};

fn world() -> World {
    let mut w = World::new(true);
    w.empty_for_missing = true;
    w.chunks.insert((0, 0), crate::chunk::Chunk::empty(0, 0));
    w
}

fn mob(w: &mut World, kind: MobKind, x: f64, z: f64) -> u64 {
    let m = w.new_animal(kind, x, 70.0, z);
    w.add_entity_id(Entity::PathMob(Box::new(m))).expect("the mob")
}

fn lit_tnt(w: &mut World, igniter: u64) -> u64 {
    let mut t = PrimedTntEntity::new(8.5, 70.5, 8.5);
    t.igniter = Some(igniter);
    t.fuse = 0;
    w.add_entity_id(Entity::PrimedTnt(t)).expect("the tnt")
}

fn attacker_of(w: &World, id: u64) -> Option<u64> {
    match w.entity_map.get(&id) {
        Some(Entity::PathMob(m)) => m.living.attacker,
        _ => panic!("no mob {id}"),
    }
}

#[test]
fn a_tnt_lit_by_a_skeleton_credits_the_skeleton_and_does_not_panic() {
    let mut w = world();
    let skeleton = mob(&mut w, MobKind::Skeleton, 12.5, 12.5);
    let zombie = mob(&mut w, MobKind::Zombie, 10.5, 8.5);
    let pig = mob(&mut w, MobKind::Pig, 8.5, 6.5);
    let tnt = lit_tnt(&mut w, skeleton);
    w.explode(Some(tnt), 8.5, 70.5, 8.5, 4.0);
    assert_eq!(attacker_of(&w, zombie), Some(skeleton), "the zombie's revenge target is the skeleton");
    assert_eq!(attacker_of(&w, pig), Some(skeleton));
}

#[test]
fn a_tnt_set_off_by_a_blast_has_the_blasts_source_as_its_igniter() {
    let mut w = world();
    let skeleton = mob(&mut w, MobKind::Skeleton, 12.5, 12.5);
    let tnt = lit_tnt(&mut w, skeleton);
    w.set_block_with_metadata(6, 70, 8, 46, 0, 3);
    w.explode(Some(tnt), 8.5, 70.5, 8.5, 4.0);
    let chained: Vec<_> = w.entity_map.values().filter_map(|e| if let Entity::PrimedTnt(t) = e { Some(t.igniter) } else { None }).collect();
    assert!(chained.contains(&Some(skeleton)), "the chained TNT: {chained:?}");
    // a creeper's blast hands itself on (a living source), a TNT with no igniter hands on none
    let creeper = mob(&mut w, MobKind::Creeper, 3.5, 3.5);
    w.set_block_with_metadata(4, 70, 3, 46, 0, 3);
    w.entity_map.retain(|_, e| !matches!(e, Entity::PrimedTnt(_)));
    w.explode(Some(creeper), 3.5, 70.5, 3.5, 3.0);
    let chained: Vec<_> = w.entity_map.values().filter_map(|e| if let Entity::PrimedTnt(t) = e { Some(t.igniter) } else { None }).collect();
    assert_eq!(chained, vec![Some(creeper)]);
    w.entity_map.retain(|_, e| !matches!(e, Entity::PrimedTnt(_)));
    w.set_block_with_metadata(4, 70, 3, 46, 0, 3);
    w.explode(None, 3.5, 70.5, 3.5, 3.0);
    let chained: Vec<_> = w.entity_map.values().filter_map(|e| if let Entity::PrimedTnt(t) = e { Some(t.igniter) } else { None }).collect();
    assert_eq!(chained, vec![None]);
}

/// A player who lit a TNT and then left (died and respawned, a portal, a disconnect): only its ghost is left.
fn ghost_player(w: &mut World, creative: bool) -> u64 {
    let mut p = w.new_server_player("lighter", (0, 70, 0), 0, 0);
    p.abilities.creative_mode = creative;
    p.base.x = 20.5;
    p.base.z = 20.5;
    let id = 9001;
    p.base.id = id;
    let e = Entity::Player(Box::new(p));
    w.bury(id, &e);
    id
}

#[test]
fn a_tnt_of_a_player_who_left_breaks_the_cart_and_boat_in_its_blast_without_a_panic() {
    for creative in [false, true] {
        let mut w = world();
        let ghost = ghost_player(&mut w, creative);
        let cart = w.add_entity_id(Entity::Minecart(MinecartEntity::new(0, 9.5, 70.0, 8.5, 1))).expect("the cart");
        let mut boat = BoatEntity::bare(2);
        boat.base.set_position(7.5, 70.0, 8.5);
        let boat = w.add_entity_id(Entity::Boat(boat)).expect("the boat");
        let tnt = lit_tnt(&mut w, ghost);
        w.explode(Some(tnt), 8.5, 70.5, 8.5, 4.0);
        assert!(!w.entity_map.contains_key(&ghost), "the player that left did not come back into the world");
        assert!(w.ghosts.contains_key(&ghost), "its object is still the ghost's");
        if creative {
            // a creative player's hit breaks the vehicle at once, with no drop
            assert!(w.entity_map.get(&cart).is_none_or(|e| e.base().removed), "the cart is broken");
            assert!(w.entity_map.get(&boat).is_none_or(|e| e.base().removed), "the boat is broken");
        }
    }
}

fn crystal(w: &mut World) -> u64 {
    let mut c = crate::entity::CrystalEntity::new(3);
    c.base.set_position(8.5, 70.0, 8.5);
    w.add_entity_id(Entity::Crystal(c)).expect("the crystal")
}

/// `Explosion.damageEntities` asks the blast's own source (`getBlastResistance` / `canExplodeBlock`): a crystal that a charged wither
/// skull's blast sets off has no source, so it breaks nothing the skull's 0.8 cap would let go.
#[test]
fn a_crystal_set_off_by_a_charged_skull_blast_keeps_its_own_resistances() {
    let mut w = world();
    crystal(&mut w);
    w.set_block_with_metadata(10, 69, 8, 49, 0, 3);
    w.explode_skull(77_777, 8.5, 71.0, 8.5, 1.0, true, true);
    assert_eq!(w.get_block(10, 69, 8), 49, "the obsidian is still there");
    assert!(!w.explosion_charged_skull, "and the flag is back as it was");
}

/// The same for a primed TNT cart's blast (rails and the blocks under them cost nothing and stay): not for a crystal inside it.
#[test]
fn a_crystal_set_off_by_a_tnt_cart_blast_keeps_its_own_resistances() {
    let mut w = world();
    crystal(&mut w);
    w.set_block_with_metadata(10, 69, 8, 49, 0, 3);
    w.set_block_with_metadata(10, 70, 8, 66, 0, 3);
    w.cart_blast = Some(true);
    w.explode(Some(77_777), 8.5, 71.0, 8.5, 1.0);
    assert_eq!(w.get_block(10, 69, 8), 49, "the obsidian under the rail is still there");
    assert_eq!(w.cart_blast, Some(true), "and the flag is back as it was");
}

#[test]
fn a_tnt_of_a_player_who_left_still_credits_the_player_object() {
    let mut w = world();
    let ghost = ghost_player(&mut w, false);
    let zombie = mob(&mut w, MobKind::Zombie, 10.5, 8.5);
    let tnt = lit_tnt(&mut w, ghost);
    w.explode(Some(tnt), 8.5, 70.5, 8.5, 4.0);
    assert_eq!(attacker_of(&w, zombie), Some(ghost));
}
