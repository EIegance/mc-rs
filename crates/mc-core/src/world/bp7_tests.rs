//! The backports of BP-7 on a world: modern leads (`bp_leads`) - the rope's distances, a led boat that follows its holder, shears, the fence knot, the
//! `Leash` tag of a boat, and which mobs accept a lead. With the set empty (a world's default) every one of them is 1.6.4's.

use super::*;
use crate::chunk::Chunk;
use crate::entity::{BoatEntity, Entity, MobKind, PlayerEntity};
use crate::item::ItemStack;
use mc_backports::{Backports, Feature};

const LEAD: i32 = 420;
const SHEARS: i32 = 359;
const WATER: u8 = 9;

fn modern() -> Backports {
    Backports::none().with(Feature::Leads, true)
}

/// A lake (water up to y = 63) over 7 x 7 chunks, the backports `b`, sounds kept, a survival player at (8.5, 64, 8.5) not yet in the world.
fn lake(b: Backports) -> (World, PlayerEntity) {
    let mut w = World::new(true);
    let mut blocks = vec![0u8; 16 * 16 * 256];
    for bx in 0..16 {
        for bz in 0..16 {
            for y in 0..64 {
                blocks[bx << 11 | bz << 7 | y] = if y < 50 { 1 } else { WATER };
            }
        }
    }
    // (an entity ticks only with the 65 x 65 blocks around it loaded)
    for cx in -3..=3 {
        for cz in -3..=3 {
            w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
        }
    }
    w.backports = b;
    w.log_sounds = true;
    w.spawn_animals = true;
    w.do_mob_spawning = false;
    w.spawn_point = (8, 63, 8);
    let mut p = w.new_server_player("t", (8, 64, 8), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, 8.5, 64.0, 8.5, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    (w, p)
}

fn join(w: &mut World, mut p: PlayerEntity) -> (u64, PlayerEntity) {
    let id = w.add_player_entity(Entity::Player(Box::new(p.clone())));
    p.base.id = id;
    w.player_ids.push(id);
    (id, p)
}

fn hold(p: &mut PlayerEntity, id: i32, size: i32) {
    p.selected_slot = 0;
    p.inventory.items[0] = Some(ItemStack::new(id, size, 0));
}

fn boat_at(w: &mut World, x: f64, z: f64) -> u64 {
    let b = BoatEntity::new(x, 64.0, z, w.entity_randoms);
    w.add_entity_id(Entity::Boat(b)).expect("a boat")
}

fn pig_at(w: &mut World, kind: MobKind, x: f64, z: f64) -> u64 {
    let mut m = w.new_animal(kind, x, 64.0, z);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, 64.0, z, 0.0, 0.0);
    w.add_loaded_entity(Entity::PathMob(m));
    w.next_entity_id
}

fn tick(w: &mut World, id: u64, n: usize) {
    for _ in 0..n {
        w.tick_entity_with_player_tick(id, &mut |_, _| {});
    }
}

fn boat(w: &World, id: u64) -> &BoatEntity {
    match &w.entity_map[&id] {
        Entity::Boat(b) => b,
        _ => panic!("a boat"),
    }
}

fn mob_led(w: &World, id: u64) -> bool {
    match &w.entity_map[&id] {
        Entity::PathMob(m) => m.living.leashed,
        _ => panic!("a mob"),
    }
}

fn dist(w: &World, a: u64, b: u64) -> f64 {
    let (a, b) = (w.entity_map[&a].base(), w.entity_map[&b].base());
    ((a.x - b.x).powi(2) + (a.z - b.z).powi(2)).sqrt()
}

fn leads_on_the_ground(w: &World) -> usize {
    w.entity_map.values().filter(|e| matches!(e, Entity::Item(i) if i.stack.id == LEAD)).count()
}

fn move_to(w: &mut World, id: u64, x: f64, z: f64) {
    let b = w.entity_map.get_mut(&id).unwrap().base_mut();
    let y = b.y;
    b.set_position(x, y, z);
}

#[test]
fn a_lead_ties_a_boat_and_the_holders_click_lets_it_go() {
    let (mut w, p) = lake(modern());
    let (_, mut p) = join(&mut w, p);
    let b = boat_at(&mut w, 8.5, 12.5);
    hold(&mut p, LEAD, 2);
    w.player_interact_entity(&mut p, b);
    assert!(boat(&w, b).leashed && boat(&w, b).leash_holder == Some(p.base.id), "tied to the player");
    assert_eq!(p.inventory.items[0].as_ref().map(|s| s.size), Some(1), "one lead used up");
    assert_eq!(boat(&w, b).base.rider, None, "and nobody boarded");
    let tied: Vec<_> = w.heard.iter().filter_map(|e| if let EntityEvent::Sound { name, .. } = e { Some(*name) } else { None }).collect();
    assert_eq!(tied, ["bp.lead.tied"]);
    // a second lead does nothing on a boat that is led (the click boards it)
    w.player_interact_entity(&mut p, b);
    assert_eq!(p.inventory.items[0].as_ref().map(|s| s.size), Some(1));
    // the holder's click (any hand) frees it and the lead drops
    p.inventory.items[0] = None;
    w.player_interact_entity(&mut p, b);
    assert!(!boat(&w, b).leashed && boat(&w, b).leash_holder.is_none());
    assert_eq!(boat(&w, b).base.rider, None, "the click freed it, it did not board");
    assert_eq!(leads_on_the_ground(&w), 1);
}

#[test]
fn creative_keeps_the_lead_and_drops_none() {
    let (mut w, mut p) = lake(modern());
    p.abilities.creative_mode = true;
    let (_, mut p) = join(&mut w, p);
    let b = boat_at(&mut w, 8.5, 12.5);
    hold(&mut p, LEAD, 1);
    w.player_interact_entity(&mut p, b);
    assert!(boat(&w, b).leashed);
    assert_eq!(p.inventory.items[0].as_ref().map(|s| s.size), Some(1), "still one");
    w.player_interact_entity(&mut p, b);
    assert!(!boat(&w, b).leashed);
    assert_eq!(leads_on_the_ground(&w), 0);
}

#[test]
fn off_the_click_boards_the_boat_as_in_1_6_4() {
    let (mut w, p) = lake(Backports::none());
    let (pid, mut p) = join(&mut w, p);
    let b = boat_at(&mut w, 8.5, 9.5);
    hold(&mut p, LEAD, 2);
    w.player_interact_entity(&mut p, b);
    assert!(!boat(&w, b).leashed, "no lead on a boat");
    assert_eq!(p.inventory.items[0].as_ref().map(|s| s.size), Some(2), "nothing used up");
    assert_eq!(w.entity_map[&b].base().rider, Some(pid), "it boards");
    assert!(w.heard.iter().all(|e| !matches!(e, EntityEvent::Sound { name, .. } if name.starts_with("bp.lead"))));
}

#[test]
fn a_led_boat_follows_its_holder_without_breaking() {
    let (mut w, p) = lake(modern());
    let (pid, mut p) = join(&mut w, p);
    let b = boat_at(&mut w, 8.5, 18.5);
    hold(&mut p, LEAD, 1);
    w.player_interact_entity(&mut p, b);
    let start = dist(&w, pid, b);
    assert!((start - 10.0).abs() < 0.01);
    let mut nearest = start;
    for _ in 0..60 {
        tick(&mut w, b, 1);
        nearest = nearest.min(dist(&w, pid, b));
        assert!(boat(&w, b).leashed, "10 blocks is within the modern 12");
    }
    assert!(nearest < 6.0, "the boat came in to the slack range: {nearest}");
    // the holder walks off: the boat is towed after, and the rope holds while it keeps up
    for step in 1..=40 {
        move_to(&mut w, pid, 8.5, 8.5 - step as f64 * 0.25);
        tick(&mut w, b, 1);
    }
    assert!(boat(&w, b).leashed, "it kept up with a walker");
    let before = w.entity_map[&b].base().z;
    assert!(before < 18.5 - 6.0, "it was towed, not left behind: z {before}");
}

#[test]
fn the_rope_slackens_inside_six_blocks_and_breaks_beyond_twelve() {
    let (mut w, p) = lake(modern());
    let (pid, mut p) = join(&mut w, p);
    let b = boat_at(&mut w, 8.5, 12.5);
    hold(&mut p, LEAD, 1);
    w.player_interact_entity(&mut p, b);
    // 4 blocks away: no pull, the boat stays put
    let z0 = w.entity_map[&b].base().z;
    tick(&mut w, b, 20);
    assert!((w.entity_map[&b].base().z - z0).abs() < 0.3, "slack");
    // 12.5 blocks (centre to centre): the rope breaks, the lead drops, the break is heard at the holder
    move_to(&mut w, pid, 8.5, -0.5);
    w.heard.clear();
    tick(&mut w, b, 1);
    assert!(!boat(&w, b).leashed);
    assert_eq!(leads_on_the_ground(&w), 1);
    let heard: Vec<_> = w.heard.iter().filter_map(|e| if let EntityEvent::Sound { name, x, z, .. } = e { Some((*name, *x, *z)) } else { None }).collect();
    assert_eq!(heard, [("bp.lead.break", 8.5, -0.5)]);
}

#[test]
fn a_gone_holder_frees_the_boat() {
    let (mut w, p) = lake(modern());
    let (pid, mut p) = join(&mut w, p);
    let b = boat_at(&mut w, 8.5, 12.5);
    hold(&mut p, LEAD, 1);
    w.player_interact_entity(&mut p, b);
    w.entity_map.get_mut(&pid).unwrap().base_mut().removed = true;
    tick(&mut w, b, 1);
    assert!(!boat(&w, b).leashed);
    assert_eq!(leads_on_the_ground(&w), 1);
}

#[test]
fn a_led_boat_that_is_destroyed_drops_its_lead() {
    let (mut w, p) = lake(modern());
    let (_, mut p) = join(&mut w, p);
    let b = boat_at(&mut w, 8.5, 12.5);
    hold(&mut p, LEAD, 1);
    w.player_interact_entity(&mut p, b);
    let mut e = w.entity_map.remove(&b).unwrap();
    if let Entity::Boat(bt) = &mut e {
        assert!(w.boat_take_damage(bt, 50.0, None));
        assert!(bt.base.removed && !bt.leashed);
    }
    w.entity_map.insert(b, e);
    assert_eq!(leads_on_the_ground(&w), 1);
}

#[test]
fn a_boat_led_when_the_switch_is_off_lets_go() {
    let (mut w, p) = lake(Backports::none());
    let (pid, _) = join(&mut w, p);
    let b = boat_at(&mut w, 8.5, 12.5);
    if let Some(Entity::Boat(bt)) = w.entity_map.get_mut(&b) {
        bt.leashed = true;
        bt.leash_holder = Some(pid);
    }
    tick(&mut w, b, 1);
    assert!(!boat(&w, b).leashed, "a vanilla boat carries no lead");
    assert_eq!(leads_on_the_ground(&w), 1);
}

#[test]
fn the_fence_knot_takes_a_led_boat_and_the_tag_survives_saving() {
    let (mut w, p) = lake(modern());
    let (pid, mut p) = join(&mut w, p);
    let b = boat_at(&mut w, 12.5, 12.5);
    hold(&mut p, LEAD, 1);
    w.player_interact_entity(&mut p, b);
    assert!(w.lead_attach(&p, 10, 64, 10), "the boat within 7 blocks is tied to the fence");
    let knot = boat(&w, b).leash_holder.expect("held by the knot");
    assert_ne!(knot, pid);
    assert!(matches!(w.entity_map[&knot], Entity::Hanging(_)));
    assert_eq!(boat(&w, b).leash_tag, Some(crate::entity::LeashTag::Knot(10, 64, 10)));
    // saved: the tag is the mob's (X / Y / Z of the knot)...
    let nbt = crate::entity_nbt::write_entity(&w.entity_map[&b]).expect("saved");
    let leash = nbt.get_compound("Leash").expect("a Leash tag");
    assert_eq!((leash.get_int("X"), leash.get_int("Y"), leash.get_int("Z")), (Some(10), Some(64), Some(10)));
    // ...and a boat read back is led again once it ticks (the knot is found or made)
    let Some(Entity::Boat(read)) = w.read_entity(&nbt) else { panic!("a boat") };
    assert!(read.leashed && read.leash_holder.is_none() && read.leash_nbt.is_some(), "waiting for its first tick");
    let rid = w.add_entity_id(Entity::Boat(read)).expect("added");
    tick(&mut w, rid, 1);
    assert!(boat(&w, rid).leashed && boat(&w, rid).leash_holder == Some(knot));
    // an unled boat saves no tag, a vanilla world's boat is unchanged
    let plain = boat_at(&mut w, 3.5, 3.5);
    assert!(!crate::entity_nbt::write_entity(&w.entity_map[&plain]).unwrap().contains("Leash"));
}

#[test]
fn shears_cut_a_lead_someone_else_holds() {
    let (mut w, p) = lake(modern());
    let (_, mut p) = join(&mut w, p);
    let b = boat_at(&mut w, 12.5, 12.5);
    let pig = pig_at(&mut w, MobKind::Pig, 11.5, 10.5);
    hold(&mut p, LEAD, 2);
    w.player_interact_entity(&mut p, b);
    w.player_interact_entity(&mut p, pig);
    assert!(boat(&w, b).leashed && mob_led(&w, pig));
    assert!(w.lead_attach(&p, 10, 64, 10), "both go to the fence");
    let knot = boat(&w, b).leash_holder.unwrap();
    assert!(!w.mob_led_by(b, p.base.id) && w.mob_led_by(b, knot) && w.mob_led_by(pig, knot));
    hold(&mut p, SHEARS, 1);
    w.player_interact_entity(&mut p, b);
    assert!(!boat(&w, b).leashed, "cut");
    w.player_interact_entity(&mut p, pig);
    assert!(!mob_led(&w, pig), "cut");
    assert_eq!(leads_on_the_ground(&w), 2);
    assert_eq!(p.inventory.items[0].as_ref().map(|s| s.metadata), Some(2), "each cut wears the shears by 1");
}

#[test]
fn shears_do_not_cut_when_off() {
    let (mut w, p) = lake(Backports::none());
    let (_, mut p) = join(&mut w, p);
    let pig = pig_at(&mut w, MobKind::Pig, 11.5, 10.5);
    hold(&mut p, LEAD, 1);
    w.player_interact_entity(&mut p, pig);
    assert!(mob_led(&w, pig));
    assert!(w.lead_attach(&p, 10, 64, 10));
    hold(&mut p, SHEARS, 1);
    w.player_interact_entity(&mut p, pig);
    assert!(mob_led(&w, pig), "1.6.4: nothing happens");
}

#[test]
fn a_mob_is_pulled_past_the_elastic_range_and_the_rope_breaks_beyond_twelve() {
    let (mut w, p) = lake(modern());
    let (pid, mut p) = join(&mut w, p);
    // dry land for the mob: the plateau of the lake is water, so a cow here swims; it is pulled all the same
    let cow = pig_at(&mut w, MobKind::Cow, 8.5, 17.5);
    hold(&mut p, LEAD, 1);
    w.player_interact_entity(&mut p, cow);
    assert!(mob_led(&w, cow));
    let start = dist(&w, pid, cow);
    tick(&mut w, cow, 8);
    assert!(dist(&w, pid, cow) < start - 0.5, "tugged in: {} from {start}", dist(&w, pid, cow));
    assert!(mob_led(&w, cow), "9 blocks does not break it");
    // 1.6.4 broke at 10; modern at 12
    move_to(&mut w, cow, 8.5, 8.5 + 11.0);
    tick(&mut w, cow, 1);
    assert!(mob_led(&w, cow), "11 blocks holds");
    move_to(&mut w, cow, 8.5, 8.5 + 13.0);
    w.heard.clear();
    tick(&mut w, cow, 1);
    assert!(!mob_led(&w, cow), "13 blocks breaks it");
    assert_eq!(leads_on_the_ground(&w), 1);
    assert!(w.heard.iter().any(|e| matches!(e, EntityEvent::Sound { name: "bp.lead.break", .. })));
}

#[test]
fn off_a_mob_breaks_at_ten_as_in_1_6_4() {
    let (mut w, p) = lake(Backports::none());
    let (_, mut p) = join(&mut w, p);
    let cow = pig_at(&mut w, MobKind::Cow, 8.5, 17.5);
    hold(&mut p, LEAD, 1);
    w.player_interact_entity(&mut p, cow);
    assert!(mob_led(&w, cow));
    move_to(&mut w, cow, 8.5, 8.5 + 11.0);
    tick(&mut w, cow, 1);
    assert!(!mob_led(&w, cow), "11 blocks breaks the 1.6.4 lead");
    assert!(w.heard.iter().all(|e| !matches!(e, EntityEvent::Sound { name, .. } if name.starts_with("bp.lead"))));
}

#[test]
fn which_mobs_accept_a_lead_in_the_world() {
    let (mut w, p) = lake(modern());
    let (_, mut p) = join(&mut w, p);
    for kind in [MobKind::Chicken, MobKind::Pig, MobKind::Cow, MobKind::Sheep, MobKind::MushroomCow, MobKind::Squid, MobKind::IronGolem, MobKind::SnowGolem, MobKind::Horse, MobKind::Villager, MobKind::Zombie, MobKind::Creeper, MobKind::Skeleton] {
        let id = pig_at(&mut w, kind, 9.5, 9.5);
        hold(&mut p, LEAD, 1);
        let took = w.mob_interact_leash(&mut p, id);
        let want = crate::bp_ext::leads::accepts_lead(kind);
        assert_eq!(took, want, "{kind:?}");
        assert_eq!(mob_led(&w, id), want, "{kind:?}");
        assert_eq!(p.inventory.items[0].as_ref().map(|s| s.size), if want { None } else { Some(1) }, "{kind:?}: the lead is used up only when it ties");
    }
}
