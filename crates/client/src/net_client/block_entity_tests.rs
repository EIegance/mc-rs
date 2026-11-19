//! Q3 / Q4: the block entities of a server game's client world - removal and replacement by block-change packets (53 / 52), the chests'
//! pairing (`ChestBlockEntity.updateShape`), the lid (block event 54, `ChestBlockEntity.tick`), the packets 130 / 132.

use super::block_entities::{apply_sign, apply_update};
use super::chunks::{apply_block, apply_blocks, apply_chunk, set_block};
use mc_core::block_entity::BlockEntity;
use mc_core::chunk::{BlockPos, Chunk};
use mc_core::world::World;
use mc_net::packets::{BlockEntityUpdate, BlocksUpdate, SignUpdate};
use mc_net::packets_gen::BlockUpdate;

const CHEST: i32 = 54;
const TRAPPED: i32 = 146;
const ENDER: i32 = 130;
const TABLE: i32 = 116;
const PORTAL: i32 = 119;

/// The client world of a login (`ClientWorld`): one empty chunk at 0, 0 (blocks y 64 and up are air).
fn client() -> World {
    let mut w = World::new(true);
    w.empty_for_missing = true;
    w.is_multiplayer = true;
    w.track_dirty = true;
    w.insert_chunk(Chunk::empty(0, 0));
    w.insert_chunk(Chunk::empty(-1, 0));
    w
}

fn entities_at(w: &World, x: i32, y: i32, z: i32) -> bool {
    w.chunk(x >> 4, z >> 4).is_some_and(|c| c.block_entities.contains_key(&BlockPos { x: x & 15, y, z: z & 15 }))
}

fn entity_count(w: &World) -> usize {
    w.chunk_map().values().map(|c| c.block_entities.len()).sum()
}

/// The block entities the renderer goes through.
fn drawn(w: &World) -> Vec<(i32, i32, i32)> {
    crate::block_entity_render::drawn_entities(w.chunk_map(), true)
}

fn chest_of(w: &World, x: i32, y: i32, z: i32) -> mc_core::block_entity::ChestBlockEntity {
    match w.chunk(x >> 4, z >> 4).unwrap().block_entities.get(&BlockPos { x: x & 15, y, z: z & 15 }) {
        Some(BlockEntity::Chest(c)) => c.clone(),
        other => panic!("no chest at {x} {y} {z}: {other:?}"),
    }
}

#[test]
fn a_broken_chest_leaves_no_block_entity_and_none_comes_back_with_the_next_block() {
    for id in [CHEST, TRAPPED] {
        let mut w = client();
        set_block(&mut w, 5, 64, 5, id, 2);
        // (placing it makes its block entity: `getBlockEntityAt` in `setBlockWithMetadataAt`)
        assert!(entities_at(&w, 5, 64, 5), "block {id}");
        assert_eq!(drawn(&w), vec![(5, 64, 5)]);
        set_block(&mut w, 5, 64, 5, 0, 0);
        assert!(!entities_at(&w, 5, 64, 5));
        assert!(drawn(&w).is_empty());
        assert!(w.be_list.is_empty());
        // glass in the cell does not bring it back
        set_block(&mut w, 5, 64, 5, 20, 0);
        assert!(!entities_at(&w, 5, 64, 5));
        assert!(drawn(&w).is_empty());
        w.client_tick_block_entities();
        assert_eq!(entity_count(&w), 0);
    }
}

#[test]
fn the_other_block_entities_go_with_their_blocks_too() {
    for id in [ENDER, TABLE, PORTAL, 63, 144, 138, 52, 25] {
        let mut w = client();
        set_block(&mut w, 3, 70, 9, id, 0);
        assert!(entities_at(&w, 3, 70, 9), "block {id} has a block entity");
        set_block(&mut w, 3, 70, 9, 20, 0);
        assert!(!entities_at(&w, 3, 70, 9), "block {id} removed by glass");
        assert!(drawn(&w).is_empty());
        set_block(&mut w, 3, 70, 9, 0, 0);
        assert_eq!(entity_count(&w), 0);
    }
}

#[test]
fn a_block_change_packet_does_the_same_as_set_block() {
    let mut w = client();
    apply_block(&mut w, &BlockUpdate { x: 1, y: 64, z: 1, block: ENDER, metadata: 3 });
    assert!(entities_at(&w, 1, 64, 1));
    // the multi-block packet (52): position `x << 12 | z << 8 | y`, value `id << 4 | meta`
    let pos: i16 = 1 << 12 | 1 << 8 | 64;
    let p = BlocksUpdate { chunkX: 0, chunkZ: 0, updates: Some([pos.to_be_bytes(), 0i16.to_be_bytes()].concat()), blockChangeCount: 1 };
    apply_blocks(&mut w, &p);
    assert!(!entities_at(&w, 1, 64, 1));
    assert_eq!(w.get_block(1, 64, 1), 0);
}

#[test]
fn replacing_a_chest_by_another_kind_makes_a_new_block_entity() {
    let mut w = client();
    set_block(&mut w, 5, 64, 5, CHEST, 2);
    w.client_tick_block_entities();
    assert_eq!(chest_of(&w, 5, 64, 5).chest_type, 0);
    set_block(&mut w, 5, 64, 5, TRAPPED, 2);
    // (a new `ChestBlockEntity`: its kind is read from the block when it is first asked)
    assert_eq!(chest_of(&w, 5, 64, 5).chest_type, -1);
    w.client_tick_block_entities();
    assert_eq!(chest_of(&w, 5, 64, 5).chest_type, 1);
    // only the metadata changes: the entity stays, the cache is cleared
    set_block(&mut w, 5, 64, 5, TRAPPED, 3);
    assert!(!chest_of(&w, 5, 64, 5).shape_checked);
    assert_eq!(chest_of(&w, 5, 64, 5).chest_type, 1);
}

/// What `updateShape` finds for the chest at (x, y, z) in the world as it is: west, east, north, south, if the block there is a chest of
/// its kind.
fn expected_neighbors(w: &mut World, x: i32, y: i32, z: i32) -> [Option<(i32, i32, i32)>; 4] {
    let me = w.get_block(x, y, z);
    let mut at = |dx: i32, dz: i32| (w.get_block(x + dx, y, z + dz) == me).then_some((x + dx, y, z + dz));
    [at(-1, 0), at(1, 0), at(0, -1), at(0, 1)]
}

#[test]
fn a_grid_of_chests_and_trapped_chests_pairs_by_kind_only() {
    let mut w = client();
    // a 6 x 6 grid across the border of two chunks: rows of normal and trapped chests, with gaps
    for gx in 0..6 {
        for gz in 0..6 {
            let id = match (gx / 2 + gz) % 3 {
                0 => CHEST,
                1 => TRAPPED,
                _ => continue,
            };
            set_block(&mut w, gx - 3, 64, gz + 1, id, 2 + (gx + gz) % 4);
        }
    }
    // (updateShape runs when a chest ticks; a few ticks are enough for every pairing to settle)
    for _ in 0..4 {
        w.client_tick_block_entities();
    }
    let mut chests = 0;
    for gx in 0..6 {
        for gz in 0..6 {
            let (x, z) = (gx - 3, gz + 1);
            let id = w.get_block(x, 64, z);
            if id != CHEST && id != TRAPPED {
                continue;
            }
            chests += 1;
            let c = chest_of(&w, x, 64, z);
            assert!(c.shape_checked, "{x} {z}");
            assert_eq!(c.neighbors, expected_neighbors(&mut w, x, 64, z), "pairing of the chest at {x} {z}");
            for n in c.neighbors.into_iter().flatten() {
                assert_eq!(w.get_block(n.0, n.1, n.2), id, "a trapped chest and a chest never pair");
            }
        }
    }
    assert!(chests >= 18);
}

#[test]
fn breaking_one_of_a_pair_unpairs_the_other() {
    for tick_before in [true, false] {
        let mut w = client();
        set_block(&mut w, 4, 64, 4, CHEST, 3);
        set_block(&mut w, 5, 64, 4, CHEST, 3);
        // (the first ticks pair them)
        if tick_before {
            w.client_tick_block_entities();
            w.client_tick_block_entities();
            assert_eq!(chest_of(&w, 5, 64, 4).neighbors[0], Some((4, 64, 4)));
            assert_eq!(chest_of(&w, 4, 64, 4).neighbors[1], Some((5, 64, 4)));
        } else {
            // only the east one looked (a render of it): the west one has not, and breaks first
            w.chest_update_shape(5, 64, 4);
            assert_eq!(chest_of(&w, 5, 64, 4).neighbors[0], Some((4, 64, 4)));
        }
        set_block(&mut w, 4, 64, 4, 0, 0);
        assert!(!entities_at(&w, 4, 64, 4));
        // (`markRemoved` told it: it looks again on its next tick and finds nothing)
        assert!(!chest_of(&w, 5, 64, 4).shape_checked, "tick_before {tick_before}");
        w.client_tick_block_entities();
        assert_eq!(chest_of(&w, 5, 64, 4).neighbors, [None; 4]);
        // glass where it was: the single chest stays single
        set_block(&mut w, 4, 64, 4, 20, 0);
        w.client_tick_block_entities();
        assert_eq!(chest_of(&w, 5, 64, 4).neighbors, [None; 4]);
    }
}

#[test]
fn placing_a_chest_next_to_a_looked_at_one_makes_the_old_one_look_again() {
    let mut w = client();
    set_block(&mut w, 4, 64, 4, CHEST, 3);
    w.client_tick_block_entities();
    assert_eq!(chest_of(&w, 4, 64, 4).neighbors, [None; 4]);
    assert!(chest_of(&w, 4, 64, 4).shape_checked);
    set_block(&mut w, 4, 64, 5, CHEST, 3);
    // (the new chest ticks first or second: either way the old one is told it is not where it expects and looks again)
    w.client_tick_block_entities();
    w.client_tick_block_entities();
    assert_eq!(chest_of(&w, 4, 64, 4).neighbors[3], Some((4, 64, 5)));
    assert_eq!(chest_of(&w, 4, 64, 5).neighbors[2], Some((4, 64, 4)));
}

/// The lid of a chest after the server's block event 54 (type 1, the viewer count): the angle per tick.
#[test]
fn a_chest_lid_opens_with_event_54_and_closes_with_the_next() {
    let mut w = client();
    w.random = std::rc::Rc::new(mc_jvm::JavaRandom::new(7));
    w.log_sounds = true;
    set_block(&mut w, 5, 64, 5, CHEST, 3);
    w.client_tick_block_entities();
    assert_eq!((chest_of(&w, 5, 64, 5).progress, chest_of(&w, 5, 64, 5).last_progress), (0.0, 0.0));
    // one player opens it
    assert!(w.client_block_event(5, 64, 5, CHEST, 1, 1));
    assert_eq!(chest_of(&w, 5, 64, 5).viewers, 1);
    let mut expected = 0.0f32;
    for tick in 1..=12 {
        w.client_tick_block_entities();
        let c = chest_of(&w, 5, 64, 5);
        let before = expected;
        if expected < 1.0 {
            expected += 0.1f32;
            if expected > 1.0 {
                expected = 1.0;
            }
        }
        assert_eq!((c.last_progress, c.progress), (before, expected), "opening tick {tick}");
    }
    assert_eq!(chest_of(&w, 5, 64, 5).progress, 1.0);
    // and closes again
    assert!(w.client_block_event(5, 64, 5, CHEST, 1, 0));
    for tick in 1..=12 {
        w.client_tick_block_entities();
        let c = chest_of(&w, 5, 64, 5);
        let before = expected;
        if expected > 0.0 {
            expected -= 0.1f32;
            if expected < 0.0 {
                expected = 0.0;
            }
        }
        assert_eq!((c.last_progress, c.progress), (before, expected), "closing tick {tick}");
    }
    assert_eq!(chest_of(&w, 5, 64, 5).progress, 0.0);
    // the sounds of `World.playSound(...)` are not made by a client, but their pitches are drawn: one for the opening, one for the closing
    assert!(w.heard.is_empty());
    let reference = mc_jvm::JavaRandom::new(7);
    reference.next_float();
    reference.next_float();
    assert_eq!(w.random.next_float(), reference.next_float());
}

#[test]
fn a_chest_does_not_recount_its_viewers_on_a_client() {
    let mut w = client();
    set_block(&mut w, 5, 64, 5, CHEST, 3);
    assert!(w.client_block_event(5, 64, 5, CHEST, 1, 3));
    for _ in 0..450 {
        w.client_tick_block_entities();
    }
    // (the server's recount every 200 ticks does not run: `!world.isMultiplayer`)
    assert_eq!(chest_of(&w, 5, 64, 5).viewers, 3);
}

#[test]
fn an_ender_chest_lid_follows_its_event_too() {
    let mut w = client();
    set_block(&mut w, 6, 64, 6, ENDER, 3);
    assert!(w.client_block_event(6, 64, 6, ENDER, 1, 2));
    let ender = |w: &World| match w.chunk(0, 0).unwrap().block_entities.get(&BlockPos { x: 6, y: 64, z: 6 }) {
        Some(BlockEntity::EnderChest(c)) => c.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(ender(&w).viewers, 2);
    for _ in 0..5 {
        w.client_tick_block_entities();
    }
    assert_eq!(ender(&w).progress, 0.5);
    assert!(w.client_block_event(6, 64, 6, ENDER, 1, 0));
    for _ in 0..20 {
        w.client_tick_block_entities();
    }
    assert_eq!((ender(&w).progress, ender(&w).last_progress), (0.0, 0.0));
    // (no event queue grows on a client: the viewer count is set at once)
    assert!(w.block_events.iter().all(|q| q.is_empty()));
}

#[test]
fn a_block_event_goes_to_the_block_entity_at_the_place() {
    let mut w = client();
    set_block(&mut w, 6, 64, 6, ENDER, 3);
    // (the event names a chest; the block entity there is an ender chest: `BlockWithBlockEntity.doEvent`)
    assert!(w.client_block_event(6, 64, 6, CHEST, 1, 4));
    match w.chunk(0, 0).unwrap().block_entities.get(&BlockPos { x: 6, y: 64, z: 6 }) {
        Some(BlockEntity::EnderChest(c)) => assert_eq!(c.viewers, 4),
        other => panic!("{other:?}"),
    }
}

/// A server world with a chunk at 0, 0 (what the chunk packets below are made from).
fn server() -> World {
    let mut s = World::new(true);
    // (stone below y 60: a full packet of an empty chunk is the order to unload it)
    let mut blocks = vec![0u8; 16 * 16 * 128];
    for column in 0..256 {
        for y in 0..60 {
            blocks[column << 7 | y] = 1;
        }
    }
    s.insert_chunk(Chunk::from_blocks(&blocks, 0, 0, true));
    s
}

#[test]
fn a_full_chunk_packet_over_a_loaded_chunk_leaves_no_block_entities() {
    let mut w = client();
    set_block(&mut w, 5, 64, 5, CHEST, 3);
    set_block(&mut w, 7, 64, 5, TABLE, 0);
    assert_eq!(entity_count(&w), 2);
    let p = mc_server::data::chunk_packet(&server(), 0, 0, true, 65535);
    assert!(p.sectionsWithData != 0);
    assert_eq!(apply_chunk(&mut w, &p), Ok(super::chunks::ChunkEvent::Loaded(0, 0)));
    assert_eq!(entity_count(&w), 0);
    assert!(w.be_list.is_empty());
}

#[test]
fn a_partial_chunk_packet_makes_the_chests_look_again() {
    let mut w = client();
    set_block(&mut w, 4, 64, 4, CHEST, 3);
    set_block(&mut w, 5, 64, 4, CHEST, 3);
    w.client_tick_block_entities();
    w.client_tick_block_entities();
    assert!(chest_of(&w, 4, 64, 4).shape_checked);
    // (`WorldChunk.update` ends with `clearBlockCache()` on every block entity of the chunk; the entities stay)
    apply_chunk(&mut w, &mc_server::data::chunk_packet(&server(), 0, 0, false, 0)).unwrap();
    assert_eq!(entity_count(&w), 2);
    assert!(!chest_of(&w, 4, 64, 4).shape_checked);
    assert!(!chest_of(&w, 5, 64, 4).shape_checked);
}

#[test]
fn stale_block_entities_are_not_drawn() {
    let mut w = client();
    set_block(&mut w, 5, 64, 5, CHEST, 3);
    // (a chunk update replaces the blocks without the block change: the entity stays in the chunk, the block is glass)
    w.chunk_mut(0, 0).unwrap().sections[4].as_mut().unwrap().set_block(5, 0, 5, 20);
    assert!(entities_at(&w, 5, 64, 5));
    assert!(drawn(&w).is_empty());
}

#[test]
fn a_sign_packet_sets_the_text_and_a_missing_sign_is_told() {
    let mut w = client();
    set_block(&mut w, 2, 70, 2, 63, 4);
    let lines = ["a", "bb", "", "dddd"].iter().map(|s| mc_jvm::JString::from(*s)).collect();
    assert_eq!(apply_sign(&mut w, &SignUpdate { x: 2, y: 70, z: 2, lines: Some(lines) }), None);
    match w.get_block_entity(2, 70, 2) {
        Some(BlockEntity::Sign { lines, .. }) => assert_eq!(lines.iter().map(|l| l.to_string()).collect::<Vec<_>>(), ["a", "bb", "", "dddd"]),
        other => panic!("{other:?}"),
    }
    let none = SignUpdate { x: 9, y: 70, z: 9, lines: Some(vec![mc_jvm::JString::new(); 4]) };
    assert_eq!(apply_sign(&mut w, &none).as_deref(), Some("Unable to locate sign at 9, 70, 9"));
    // (a chunk that is not loaded)
    let far = SignUpdate { x: 900, y: 70, z: 9, lines: None };
    assert_eq!(apply_sign(&mut w, &far).as_deref(), Some("Unable to locate sign at 900, 70, 9"));
}

#[test]
fn a_skull_beacon_and_spawner_packet_reads_into_the_block_entity() {
    let mut w = client();
    set_block(&mut w, 2, 70, 2, 144, 1);
    let mut nbt = mc_core::nbt::NbtCompound::new();
    nbt.put("SkullType", mc_core::nbt::Nbt::Byte(3));
    nbt.put("Rot", mc_core::nbt::Nbt::Byte(5));
    nbt.put("ExtraType", mc_core::nbt::Nbt::String(mc_jvm::JString::from("Notch")));
    let packet = |x: i32, y: i32, z: i32, type_: i32, nbt: mc_core::nbt::NbtCompound| BlockEntityUpdate { x, y, z, type_, nbt: Some(mc_core::nbt::NamedCompound { name: mc_jvm::JString::new(), compound: nbt }) };
    apply_update(&mut w, &packet(2, 70, 2, 4, nbt.clone()));
    match w.get_block_entity(2, 70, 2) {
        Some(BlockEntity::Skull { skull_type, rotation, extra_type }) => assert_eq!((*skull_type, *rotation, extra_type.to_string()), (3, 5, "Notch".to_string())),
        other => panic!("{other:?}"),
    }
    // the wrong type for the block entity there is ignored
    apply_update(&mut w, &packet(2, 70, 2, 3, nbt));
    set_block(&mut w, 4, 70, 4, 138, 0);
    let mut b = mc_core::nbt::NbtCompound::new();
    b.put("Levels", mc_core::nbt::Nbt::Int(3));
    b.put("Primary", mc_core::nbt::Nbt::Int(1));
    b.put("Secondary", mc_core::nbt::Nbt::Int(8));
    apply_update(&mut w, &packet(4, 70, 4, 3, b));
    match w.get_block_entity(4, 70, 4) {
        Some(BlockEntity::Beacon { levels, primary, secondary, .. }) => assert_eq!((*levels, *primary, *secondary), (3, 1, 8)),
        other => panic!("{other:?}"),
    }
    set_block(&mut w, 6, 70, 6, 52, 0);
    let mut s = mc_core::nbt::NbtCompound::new();
    s.put("EntityId", mc_core::nbt::Nbt::String(mc_jvm::JString::from("Zombie")));
    s.put("Delay", mc_core::nbt::Nbt::Short(33));
    apply_update(&mut w, &packet(6, 70, 6, 1, s));
    match w.get_block_entity(6, 70, 6) {
        Some(BlockEntity::MobSpawner(m)) => assert_eq!((m.entity_type.as_str(), m.delay), ("Zombie", 33)),
        other => panic!("{other:?}"),
    }
}

fn skull_packet(x: i32, y: i32, z: i32, skull_type: i8, rot: i8, owner: Option<&str>) -> BlockEntityUpdate {
    // `SkullBlockEntity.getUpdatePacket`: `writeNbt` (id, x, y, z, SkullType, Rot, ExtraType) as a type 4 update
    let mut nbt = mc_core::nbt::NbtCompound::new();
    nbt.put("id", mc_core::nbt::Nbt::String(mc_jvm::JString::from("Skull")));
    nbt.put("SkullType", mc_core::nbt::Nbt::Byte(skull_type));
    nbt.put("Rot", mc_core::nbt::Nbt::Byte(rot));
    if let Some(o) = owner {
        nbt.put("ExtraType", mc_core::nbt::Nbt::String(mc_jvm::JString::from(o)));
    }
    BlockEntityUpdate { x, y, z, type_: 4, nbt: Some(mc_core::nbt::NamedCompound { name: mc_jvm::JString::new(), compound: nbt }) }
}

fn skull_of(w: &mut World, x: i32, y: i32, z: i32) -> (i32, i32, String) {
    match w.get_block_entity(x, y, z) {
        Some(BlockEntity::Skull { skull_type, rotation, extra_type }) => (*skull_type, *rotation, extra_type.to_string()),
        other => panic!("no skull at {x} {y} {z}: {other:?}"),
    }
}

#[test]
fn every_skull_type_of_a_packet_reaches_the_block_entity_the_renderer_reads() {
    let mut w = client();
    set_block(&mut w, 3, 64, 3, 20, 0);
    // a skull the chunk packet brought (no block entity yet: `getBlockEntity` makes it, as a default skeleton skull)
    w.chunk_mut(0, 0).unwrap().sections[4].as_mut().unwrap().set_block(2, 0, 2, 144);
    assert_eq!(skull_of(&mut w, 2, 64, 2), (0, 0, String::new()));
    for (ty, rot) in [(0i8, 0i8), (1, 3), (2, 7), (3, 11), (4, 15)] {
        apply_update(&mut w, &skull_packet(2, 64, 2, ty, rot, None));
        assert_eq!(skull_of(&mut w, 2, 64, 2), (ty as i32, rot as i32, String::new()), "type {ty}");
    }
    // a named head, then a metadata-only block change keeps the block entity (same block id)
    apply_update(&mut w, &skull_packet(2, 64, 2, 3, 5, Some("Notch")));
    assert_eq!(skull_of(&mut w, 2, 64, 2), (3, 5, "Notch".to_string()));
    set_block(&mut w, 2, 64, 2, 144, 1);
    assert_eq!(skull_of(&mut w, 2, 64, 2), (3, 5, "Notch".to_string()));
    // another block there and a new skull: a fresh block entity again, until its own packet
    set_block(&mut w, 2, 64, 2, 20, 0);
    assert!(!entities_at(&w, 2, 64, 2));
    set_block(&mut w, 2, 64, 2, 144, 1);
    assert_eq!(skull_of(&mut w, 2, 64, 2), (0, 0, String::new()));
    apply_update(&mut w, &skull_packet(2, 64, 2, 4, 9, None));
    assert_eq!(skull_of(&mut w, 2, 64, 2), (4, 9, String::new()));
    // a skull packet for a place without a skull block is ignored
    apply_update(&mut w, &skull_packet(8, 64, 8, 2, 1, None));
    assert!(!entities_at(&w, 8, 64, 8));
}

#[test]
fn a_client_beacon_measures_its_pyramid_every_80_ticks_without_giving_effects() {
    let mut w = client();
    for x in 3..=5 {
        for z in 3..=5 {
            set_block(&mut w, x, 63, z, 41, 0);
        }
    }
    set_block(&mut w, 4, 64, 4, 138, 0);
    w.time = 79;
    w.client_tick_block_entities();
    assert!(matches!(w.get_block_entity(4, 64, 4), Some(BlockEntity::Beacon { active: false, .. })));
    w.time = 80;
    w.client_tick_block_entities();
    assert!(matches!(w.get_block_entity(4, 64, 4), Some(BlockEntity::Beacon { active: true, levels: 1, .. })));
}

/// S2b: a piston's block event on a client (packet 54 of a piston) makes no sound - the 6-argument `World.playSound` only reaches the
/// client's empty listener - and draws its pitch once, as the original's `random.nextFloat() * 0.25F + 0.6F` does.
#[test]
fn a_client_piston_block_event_is_silent_and_draws_its_pitch_once() {
    let mut w = client();
    w.log_sounds = true;
    w.random = std::rc::Rc::new(mc_jvm::JavaRandom::new(7));
    set_block(&mut w, 5, 64, 5, 33, 1);
    set_block(&mut w, 5, 65, 5, 1, 0);
    // a piston (33) facing up (1) and extending (type 0): the stone above it is pushed up, one block
    assert!(w.client_block_event(5, 64, 5, 33, 0, 1));
    assert!(w.heard.is_empty(), "a client piston sound is the server packet 62, not its own");
    // the pitch is the one draw of the event: the next float is the second of the seed's
    let reference = mc_jvm::JavaRandom::new(7);
    reference.next_float();
    assert_eq!(w.random.next_float().to_bits(), reference.next_float().to_bits(), "one pitch draw");
}

// ---- P7-6: the mob spawner on a client (`MobSpawner.tick` with `world.isMultiplayer`, `doEvent(1)`, `readNbt`)

fn spawner_of(w: &mut World, x: i32, y: i32, z: i32) -> mc_core::block_entity::MobSpawner {
    match w.get_block_entity(x, y, z) {
        Some(BlockEntity::MobSpawner(s)) => s.clone(),
        other => panic!("no spawner at {x} {y} {z}: {other:?}"),
    }
}

fn spawner_tag(delay: i16, range: Option<i16>) -> mc_core::nbt::NbtCompound {
    use mc_core::nbt::Nbt;
    let mut s = mc_core::nbt::NbtCompound::new();
    s.put("EntityId", Nbt::String(mc_jvm::JString::from("Zombie")));
    s.put("Delay", Nbt::Short(delay));
    if let Some(r) = range {
        s.put("MaxNearbyEntities", Nbt::Short(6));
        s.put("RequiredPlayerRange", Nbt::Short(r));
    }
    s
}

fn spawner_packet(x: i32, y: i32, z: i32, nbt: mc_core::nbt::NbtCompound) -> BlockEntityUpdate {
    BlockEntityUpdate { x, y, z, type_: 1, nbt: Some(mc_core::nbt::NamedCompound { name: mc_jvm::JString::new(), compound: nbt }) }
}

/// A player within `requiredPlayerRange` makes a smoke and a flame particle per tick at `getX() + nextFloat()` ... (three draws of the
/// world's Random), counts the delay down to 0 and turns the display mob by `1000.0F / (delay + 200.0F)` (mod 360); one outside draws
/// nothing and changes nothing.
#[test]
fn a_spawner_near_a_player_smokes_burns_and_turns_on_a_client() {
    let mut w = client();
    w.random = std::rc::Rc::new(mc_jvm::JavaRandom::new(99));
    set_block(&mut w, 6, 70, 7, 52, 0);
    apply_update(&mut w, &spawner_packet(6, 70, 7, spawner_tag(3, None)));
    assert_eq!(spawner_of(&mut w, 6, 70, 7).required_player_range, 16);
    // far away (17 blocks, the range is 16): nothing
    w.client_players = vec![(6.5, 70.5 + 17.0, 7.5)];
    w.client_tick_block_entities();
    assert!(w.client_particles.is_empty());
    let s = spawner_of(&mut w, 6, 70, 7);
    assert_eq!((s.delay, s.rotation, s.last_rotation), (3, 0.0, 0.0));
    let untouched = mc_jvm::JavaRandom::new(99);
    assert_eq!(w.random.next_float().to_bits(), untouched.next_float().to_bits(), "no draw while nobody is near");
    // the player comes within 16: the Random is replayed from the same seed
    w.random = std::rc::Rc::new(mc_jvm::JavaRandom::new(99));
    let reference = mc_jvm::JavaRandom::new(99);
    w.client_players = vec![(6.5, 70.5 + 15.9, 7.5)];
    let (mut delay, mut rotation) = (3i32, 0.0f64);
    for tick in 1..=6 {
        let last = rotation;
        w.client_tick_block_entities();
        if delay > 0 {
            delay -= 1;
        }
        rotation = (rotation + (1000.0f32 / (delay as f32 + 200.0f32)) as f64) % 360.0;
        let (fx, fy, fz) = ((6.0f32 + reference.next_float()) as f64, (70.0f32 + reference.next_float()) as f64, (7.0f32 + reference.next_float()) as f64);
        let made = std::mem::take(&mut w.client_particles);
        assert_eq!(made.len(), 2, "tick {tick}");
        assert_eq!((made[0].name.as_ref(), made[1].name.as_ref()), ("smoke", "flame"));
        for p in &made {
            assert_eq!((p.pos.0.to_bits(), p.pos.1.to_bits(), p.pos.2.to_bits()), (fx.to_bits(), fy.to_bits(), fz.to_bits()), "tick {tick}");
            assert_eq!(p.vel, (0.0, 0.0, 0.0));
        }
        let s = spawner_of(&mut w, 6, 70, 7);
        assert_eq!((s.delay, s.rotation.to_bits(), s.last_rotation.to_bits()), (delay, rotation.to_bits(), last.to_bits()), "tick {tick}");
    }
    assert_eq!(spawner_of(&mut w, 6, 70, 7).delay, 0, "the delay stops at 0");
    let turned = spawner_of(&mut w, 6, 70, 7).rotation;
    assert!(turned > 6.0 * 4.9 && turned < 6.0 * 5.1, "{turned}");
    assert_eq!(w.random.next_float().to_bits(), reference.next_float().to_bits(), "three draws per tick, no more");
}

/// The server's block event 1 (the spawner picked a new delay) sets the client's delay to `minSpawnDelay` (200 by default); a packet
/// makes the display mob again and drops what the tag does not hold (`SpawnData`, `SpawnPotentials`).
#[test]
fn a_spawner_event_restarts_the_delay_and_a_packet_resets_the_display_mob() {
    let mut w = client();
    set_block(&mut w, 6, 70, 7, 52, 0);
    apply_update(&mut w, &spawner_packet(6, 70, 7, spawner_tag(57, Some(0))));
    let serial = spawner_of(&mut w, 6, 70, 7).display_serial;
    let reads = mc_core::chunk::spawner_read_generation();
    assert!(w.client_block_event(6, 70, 7, 52, 1, 0));
    assert_eq!(spawner_of(&mut w, 6, 70, 7).delay, 200);
    // an event of another type changes nothing (`super.doEvent`)
    w.client_block_event(6, 70, 7, 52, 2, 0);
    assert_eq!(spawner_of(&mut w, 6, 70, 7).delay, 200);
    // a range of 0 never has a player near: the display mob stands at rotation 0
    w.client_players = vec![(6.5, 70.5, 7.5)];
    w.client_tick_block_entities();
    assert!(w.client_particles.is_empty());
    assert_eq!(spawner_of(&mut w, 6, 70, 7).rotation, 0.0);
    // the next packet carries a SpawnData; the one after has none: the next entry is null again
    let mut with_data = spawner_tag(5, Some(16));
    let mut props = mc_core::nbt::NbtCompound::new();
    props.put("Age", mc_core::nbt::Nbt::Int(-24000));
    with_data.put("SpawnData", mc_core::nbt::Nbt::Compound(props));
    apply_update(&mut w, &spawner_packet(6, 70, 7, with_data));
    let s = spawner_of(&mut w, 6, 70, 7);
    assert!(s.next_entry.is_some());
    assert_eq!(s.display_serial, serial.wrapping_add(1));
    apply_update(&mut w, &spawner_packet(6, 70, 7, spawner_tag(5, Some(16))));
    let s = spawner_of(&mut w, 6, 70, 7);
    assert!(s.next_entry.is_none() && s.potentials.is_none());
    assert_eq!(s.display_serial, serial.wrapping_add(2));
    assert!(mc_core::chunk::spawner_read_generation() >= reads + 2, "each spawner tag read moves the generation");
}

fn tall_client() -> World {
    let mut w = World::new(true);
    w.set_bounds(mc_core::worldgen_ext::WorldBounds::TALL);
    w.empty_for_missing = true;
    w.is_multiplayer = true;
    w.track_dirty = true;
    w.insert_chunk(Chunk::empty(0, 0));
    w.insert_chunk(Chunk::empty(-1, 0));
    w
}

/// DEEP-BEACON-2 (chests under the bedrock played no lid animation): the block entities of a client's rows below y 0 were never put on the ticking
/// list (`be_list_add` asked whether the band was "awake", which only the server's sweep sets), so their lids, spawners and beacons never ticked.
/// A chest, an ender chest and a piston at y -60 do what the same blocks at y 64 do on a client: the lid opens and closes with the server's block
/// event 54 (`add_block_event` of the viewers), the piston pushes its block.
#[test]
fn chests_ender_chests_and_pistons_below_zero_animate_on_a_client_as_above() {
    let mut seen = Vec::new();
    for base in [64, -60] {
        let mut w = if base < 0 { tall_client() } else { client() };
        w.random = std::rc::Rc::new(mc_jvm::JavaRandom::new(7));
        set_block(&mut w, 5, base, 5, CHEST, 3);
        set_block(&mut w, 8, base, 8, ENDER, 3);
        set_block(&mut w, 11, base, 11, 33, 1);
        set_block(&mut w, 11, base + 1, 11, 1, 0);
        w.client_tick_block_entities();
        assert!(w.client_block_event(5, base, 5, CHEST, 1, 1));
        assert!(w.client_block_event(8, base, 8, ENDER, 1, 2));
        assert!(w.client_block_event(11, base, 11, 33, 0, 1));
        let mut lids = Vec::new();
        for _ in 0..12 {
            w.client_tick_block_entities();
            let ender = match w.chunk(0, 0).unwrap().block_entities.get(&BlockPos { x: 8, y: base, z: 8 }) {
                Some(BlockEntity::EnderChest(c)) => c.progress,
                other => panic!("base {base}: {other:?}"),
            };
            lids.push((chest_of(&w, 5, base, 5).progress, ender));
        }
        assert_eq!(lids[4], (0.5, 0.5), "base {base}: the lids are half open after five ticks");
        assert_eq!(lids[11].0, 1.0, "base {base}: and the chest's is open");
        // the lid closes again with the next event
        assert!(w.client_block_event(5, base, 5, CHEST, 1, 0));
        for _ in 0..12 {
            w.client_tick_block_entities();
        }
        assert_eq!(chest_of(&w, 5, base, 5).progress, 0.0, "base {base}: closed again");
        // the piston: the head at base + 1, the stone pushed to base + 2
        let column: Vec<i32> = (0..4).map(|dy| w.get_block(11, base + dy, 11)).collect();
        seen.push((lids, column));
    }
    assert_eq!(seen[0], seen[1], "the same lids and the same pistons below zero");
    assert_eq!(seen[1].1[2], 1, "the pushed stone is at base + 2");
}

/// DEEP-BEACON-2: a beacon in the Deep on a client (dedicated server, old world): its block entity packet may come before its block or without
/// its section, the pyramid's rows may be missing or arrive later, and the world time is huge. Nothing panics, and the client measures the same
/// sky the server does (the bedrock ceiling), also over the rows it was never sent.
#[test]
fn a_client_beacon_in_the_deep_with_missing_rows_and_an_old_world_time_ticks_and_sees_the_ceiling() {
    for (by, layers) in [(-2, 0), (-2, 1), (-2, 4), (-73, 4), (-125, 4), (-127, 4)] {
        let mut w = World::new(true);
        w.set_bounds(mc_core::worldgen_ext::WorldBounds::TALL);
        w.empty_for_missing = true;
        w.is_multiplayer = true;
        w.track_dirty = true;
        w.insert_chunk(Chunk::empty(0, 0));
        w.insert_chunk(Chunk::empty(-1, 0));
        let mut nbt = mc_core::nbt::NbtCompound::new();
        nbt.put("Levels", mc_core::nbt::Nbt::Int(2));
        nbt.put("Primary", mc_core::nbt::Nbt::Int(1));
        nbt.put("Secondary", mc_core::nbt::Nbt::Int(0));
        let packet = BlockEntityUpdate { x: 4, y: by, z: 4, type_: 3, nbt: Some(mc_core::nbt::NamedCompound { name: mc_jvm::JString::new(), compound: nbt }) };
        // the block entity packet before the block (and before any row of the Deep): ignored
        apply_update(&mut w, &packet);
        assert!(w.get_block_entity(4, by, 4).is_none());
        // the beacon block comes, the pyramid not yet; the bedrock ceiling is the layer at y 0 (core band, sent with the chunk)
        set_block(&mut w, 4, 0, 4, 7, 0);
        set_block(&mut w, 4, by, 4, 138, 0);
        apply_update(&mut w, &packet);
        for t in [79i64, 80, 5_000_000_000 - 80, 5_000_000_000, 500_000_000 * 80] {
            w.time = t;
            w.client_tick_block_entities();
        }
        assert!(matches!(w.get_block_entity(4, by, 4), Some(BlockEntity::Beacon { active: false, levels: 0, .. })), "y {by}: no pyramid yet");
        // the pyramid's rows arrive (the rows under the world's floor are refused); then it is measured at the next multiple of 80
        for i in 1..=layers {
            for x in 4 - i..=4 + i {
                for z in 4 - i..=4 + i {
                    set_block(&mut w, x, by - i, z, 42, 0);
                }
            }
        }
        w.time = 5_000_000_000 + 80;
        w.client_tick_block_entities();
        let want = if layers == 0 { 0 } else { layers.min(by + 128) };
        match w.get_block_entity(4, by, 4) {
            Some(BlockEntity::Beacon { active, levels, .. }) => assert_eq!((*active, *levels), (want > 0, want), "y {by}, {layers} layers"),
            other => panic!("{other:?}"),
        }
        // a block in the column puts it out, taking it away lights it again
        if by < -2 {
            set_block(&mut w, 4, by + 1, 4, 1, 0);
            w.time += 80;
            w.client_tick_block_entities();
            assert!(matches!(w.get_block_entity(4, by, 4), Some(BlockEntity::Beacon { active: false, .. })), "y {by}: stone over it");
            set_block(&mut w, 4, by + 1, 4, 0, 0);
            w.time += 80;
            w.client_tick_block_entities();
            assert!(matches!(w.get_block_entity(4, by, 4), Some(BlockEntity::Beacon { active: true, .. })), "y {by}: and it is back");
        }
    }
}
