//! Entity UUIDs (`Entity.<init>`'s `UUID.randomUUID()`): a live-seeded world gives every entity its own, the oracle's world (no live
//! seed) keeps zero, our older saves' zeros are healed on load, and a lead held by a player survives a save and a reload.

use super::*;
use crate::chunk::Chunk;
use crate::entity::{AttrMod, Entity, LeashTag, MobKind, PlayerEntity};
use crate::item::ItemStack;

const LEAD: i32 = 420;

fn field(live: bool) -> (World, PlayerEntity) {
    let mut w = World::new(true);
    let blocks = {
        let mut b = vec![0u8; 16 * 16 * 256];
        for bx in 0..16 {
            for bz in 0..16 {
                for y in 0..50 {
                    b[bx << 11 | bz << 7 | y] = 1;
                }
            }
        }
        b
    };
    for cx in -3..=3 {
        for cz in -3..=3 {
            w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
        }
    }
    if live {
        w.seed_unpinned(1234567);
    }
    w.do_mob_spawning = false;
    w.spawn_animals = true;
    w.spawn_point = (8, 50, 8);
    let mut p = w.new_server_player("t", (8, 50, 8), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, 8.5, 50.0, 8.5, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    (w, p)
}

fn pig(w: &mut World, x: f64, z: f64) -> u64 {
    let mut m = w.new_animal(MobKind::Pig, x, 50.0, z);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, 50.0, z, 0.0, 0.0);
    w.add_entity_id(Entity::PathMob(Box::new(m))).expect("a pig")
}

fn uuid_of(w: &World, id: u64) -> (i64, i64) {
    w.entity_map[&id].base().uuid
}

#[test]
fn spawned_entities_get_distinct_version_4_uuids() {
    let (mut w, p) = field(true);
    let pid = w.add_player_entity(Entity::Player(Box::new(p)));
    let (a, b) = (pig(&mut w, 4.5, 4.5), pig(&mut w, 6.5, 4.5));
    let ids = [uuid_of(&w, a), uuid_of(&w, b), uuid_of(&w, pid)];
    for (i, u) in ids.iter().enumerate() {
        assert_ne!(*u, (0, 0), "entity {i} has a UUID");
        assert_eq!((u.0 >> 12) & 0xF, 4, "version 4");
        assert_eq!((u.1 as u64) >> 62, 2, "RFC 4122 variant");
        for v in &ids[..i] {
            assert_ne!(u, v);
        }
    }
}

#[test]
fn a_world_without_a_live_seed_keeps_zero_uuids() {
    let (mut w, _) = field(false);
    let a = pig(&mut w, 4.5, 4.5);
    assert_eq!(uuid_of(&w, a), (0, 0));
}

#[test]
fn a_zero_uuid_of_an_older_save_is_healed_and_a_stored_one_kept() {
    let (mut w, _) = field(true);
    let a = pig(&mut w, 4.5, 4.5);
    let mut tag = crate::entity_nbt::write_entity(&w.entity_map[&a]).expect("saved");
    assert_ne!(tag.get_long("UUIDMost").unwrap(), 0, "a new pig saves its UUID");
    let (most, least) = (tag.get_long("UUIDMost").unwrap(), tag.get_long("UUIDLeast").unwrap());
    let e = w.read_entity(&tag).expect("read");
    w.add_loaded_entity(e);
    assert_eq!(uuid_of(&w, w.next_entity_id), (most, least), "kept");
    tag.put("UUIDMost", crate::nbt::Nbt::Long(0));
    tag.put("UUIDLeast", crate::nbt::Nbt::Long(0));
    let e = w.read_entity(&tag).expect("read");
    w.add_loaded_entity(e);
    let healed = uuid_of(&w, w.next_entity_id);
    assert_ne!(healed, (0, 0));
    assert_ne!(healed, (most, least));
}

#[test]
fn a_lead_held_by_a_player_survives_a_save_and_a_reload() {
    let (mut w, p) = field(true);
    let pid = w.add_player_entity(Entity::Player(Box::new(p)));
    let Some(Entity::Player(p)) = w.entity_map.get(&pid) else { panic!("player") };
    let mut p = (**p).clone();
    let uuid = p.base.uuid;
    assert_ne!(uuid, (0, 0));
    let cow = pig(&mut w, 8.5, 12.5);
    p.selected_slot = 0;
    p.inventory.items[0] = Some(ItemStack::new(LEAD, 2, 0));
    w.player_interact_entity(&mut p, cow);
    let Some(Entity::PathMob(m)) = w.entity_map.get(&cow) else { panic!("mob") };
    assert!(m.living.leashed);
    assert_eq!(m.living.leash_tag, Some(LeashTag::Living(uuid.0, uuid.1)));
    let tag = crate::entity_nbt::write_entity(&w.entity_map[&cow]).expect("saved");
    let leash = tag.get_compound("Leash").expect("a Leash tag");
    assert_eq!((leash.get_long("UUIDMost").unwrap(), leash.get_long("UUIDLeast").unwrap()), uuid);
    // the reload: the mob is read and ticks beside its holder (no panic), and is tied to her again
    let e = w.read_entity(&tag).expect("read");
    w.add_loaded_entity(e);
    let id = w.next_entity_id;
    for _ in 0..3 {
        w.tick_entity_with_player_tick(id, &mut |_, _| {});
    }
    let Some(Entity::PathMob(m)) = w.entity_map.get(&id) else { panic!("mob") };
    assert!(m.living.leashed && m.living.leash_holder == Some(pid), "tied to the player again");
}

#[test]
fn a_zero_uuid_leash_tag_does_not_panic() {
    let (mut w, p) = field(true);
    w.add_player_entity(Entity::Player(Box::new(p)));
    let cow = pig(&mut w, 8.5, 12.5);
    let mut tag = crate::entity_nbt::write_entity(&w.entity_map[&cow]).expect("saved");
    let mut leash = crate::nbt::NbtCompound::new();
    leash.put("UUIDMost", crate::nbt::Nbt::Long(0));
    leash.put("UUIDLeast", crate::nbt::Nbt::Long(0));
    tag.put("Leash", crate::nbt::Nbt::Compound(leash));
    tag.put("Leashed", crate::nbt::Nbt::Byte(1));
    let e = w.read_entity(&tag).expect("read");
    w.add_loaded_entity(e);
    let id = w.next_entity_id;
    for _ in 0..3 {
        w.tick_entity_with_player_tick(id, &mut |_, _| {});
    }
}

#[test]
fn modifiers_with_a_zero_id_do_not_replace_each_other_on_reload() {
    let (mut w, _) = field(true);
    let a = pig(&mut w, 4.5, 4.5);
    let mut e = w.entity_map.remove(&a).unwrap();
    if let Entity::PathMob(m) = &mut e {
        let mut mods = (*m.living.health_mods).clone();
        for (amount, operation) in [(0.5, 1), (0.25, 1), (0.1, 2)] {
            mods.push(AttrMod { name: "Random spawn bonus".into(), amount, operation, id: (0, 0) });
        }
        m.living.health_mods = mods.into();
    }
    let tag = crate::entity_nbt::write_entity(&e).expect("saved");
    let Some(Entity::PathMob(r)) = w.read_entity(&tag) else { panic!("read") };
    assert_eq!(r.living.health_mods.iter().count(), 3);
}
