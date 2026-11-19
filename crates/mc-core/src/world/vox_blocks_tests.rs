//! The VOX workstation blocks on a world (VOX WP-B): placement (the front towards the player, the barrel's opening), the barrel as a container (the block
//! entity, the menu, the open bit and its sounds, the contents scattering on removal), the drops and the tool speeds. With `bp_vox_blocks` off the recipes and the
//! creative entries are gone but a placed block keeps working.

use super::mining::BlockUse;
use super::*;
use crate::block_entity::BlockEntity;
use crate::bp_ext::vox_blocks::{self as vox, barrel_meta};
use crate::chunk::Chunk;
use crate::entity::PlayerEntity;
use crate::item::ItemStack;
use mc_backports::{Backports, Feature};

fn on() -> Backports {
    Backports::none().with(Feature::VoxBlocks, true)
}

/// A stone plateau (y 0..=63) over 3 x 3 chunks with the backports `b` and a survival player standing at (8.5, 64, 8.5).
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

fn place(w: &mut World, p: &mut PlayerEntity, id: i32, yaw: f32, pitch: f32) -> (i32, i32) {
    World::set_position_and_angles(&mut p.base, &mut p.living, 8.5, 64.0, 8.5, yaw, pitch);
    w.set_block_with_metadata(12, 64, 12, 0, 0, 3);
    let mut stack = ItemStack::new(id, 2, 0);
    assert!(w.block_item_use_on(p, &mut stack, 12, 63, 12, 1, 0.5, 0.5, 0.5), "block {id} yaw {yaw}");
    assert_eq!(stack.size, 1);
    (w.get_block(12, 64, 12), w.get_block_metadata(12, 64, 12))
}

#[test]
fn a_block_with_a_front_faces_the_player_and_the_others_have_no_metadata() {
    let (mut w, mut p) = plateau(on());
    // (the stonecutter's rule: the metadata is the way the front looks, the player's look turned round: yaw 0 looks south, so the front looks north)
    let want = |yaw| crate::bp_ext::stonecutter::facing_for_yaw(yaw);
    for id in [vox::BUTCHER_BLOCK, vox::GRINDSTONE, vox::SMITHING_TABLE, vox::FLETCHING_TABLE, vox::LOOM, vox::CARTOGRAPHY_TABLE, vox::LEDGER] {
        for yaw in [0.0, 90.0, 180.0, 270.0] {
            assert_eq!(place(&mut w, &mut p, id, yaw, 0.0), (id, want(yaw)), "block {id} yaw {yaw}");
        }
    }
    for id in [vox::COMPOSTER, vox::KILN, vox::GUARD_POST] {
        assert_eq!(place(&mut w, &mut p, id, 90.0, 0.0), (id, 0), "block {id} keeps no facing");
    }
    // the world stamp learns every block placed (bit n = id 200 + n)
    for key in ["butcher_block", "grindstone", "smithing_table", "fletching_table", "loom", "cartography_table", "ledger", "composter", "kiln", "guard_post"] {
        assert!(crate::bp_ext::blocks::stamp_keys(w.bp_blocks_used).contains(&key), "{key}");
    }
}

#[test]
fn a_barrel_opens_towards_the_player_up_and_down_included_and_is_a_container() {
    let (mut w, mut p) = plateau(on());
    // a barrel is placed like a dispenser: its opening faces the player (the piston numbering: 2 north, 3 south, 4 west, 5 east, 0 down, 1 up)
    let mut seen = std::collections::BTreeSet::new();
    for yaw in [0.0, 90.0, 180.0, 270.0] {
        let (id, meta) = place(&mut w, &mut p, vox::BARREL, yaw, 0.0);
        assert_eq!(id, vox::BARREL);
        assert!(!vox::barrel_open(meta) && (2..=5).contains(&vox::barrel_facing(meta)), "yaw {yaw} gives {meta}");
        seen.insert(meta);
        assert!(matches!(w.get_block_entity(12, 64, 12), Some(BlockEntity::Chest(c)) if c.inventory.len() == 27), "a chest's block entity of 27 slots");
    }
    assert_eq!(seen.len(), 4, "four horizontal facings");
    // placed by a player standing right over the cell (the piston rule: within two blocks sideways, more than two above it) it faces up; below it, down
    for (py, want) in [(67.0, 1), (60.0, 0)] {
        World::set_position_and_angles(&mut p.base, &mut p.living, 12.5, py, 12.5, 0.0, 0.0);
        w.set_block_with_metadata(12, 64, 12, 0, 0, 3);
        let mut stack = ItemStack::new(vox::BARREL, 1, 0);
        assert!(w.block_item_use_on(&mut p, &mut stack, 12, 63, 12, 1, 0.5, 0.5, 0.5), "from y {py}");
        assert_eq!(vox::barrel_facing(w.get_block_metadata(12, 64, 12)), want, "from y {py}");
    }
}

#[test]
fn a_chest_beside_a_barrel_stays_a_single_chest() {
    let (mut w, mut p) = plateau(on());
    place(&mut w, &mut p, vox::BARREL, 0.0, 0.0);
    w.set_block_with_metadata(13, 64, 12, 54, 0, 3);
    match w.block_use(13, 64, 12, 1, 0.0, Some(&mut p)) {
        BlockUse::OpenChest(inv) => assert_eq!((inv.parts.clone(), inv.size), (vec![(13, 64, 12)], 27), "the barrel is not a chest to join"),
        other => panic!("{other:?}"),
    }
    match w.block_use(12, 64, 12, 1, 0.0, Some(&mut p)) {
        BlockUse::OpenChest(inv) => assert_eq!((inv.parts.clone(), inv.size), (vec![(12, 64, 12)], 27)),
        other => panic!("{other:?}"),
    }
}

#[test]
fn right_clicking_a_barrel_opens_one_block_of_27_slots_under_any_block() {
    let (mut w, mut p) = plateau(on());
    place(&mut w, &mut p, vox::BARREL, 0.0, 0.0);
    // a solid block right above does not stop it (a chest would be refused)
    w.set_block_with_metadata(12, 65, 12, 1, 0, 3);
    match w.block_use(12, 64, 12, 1, 0.0, Some(&mut p)) {
        BlockUse::OpenChest(inv) => assert_eq!((inv.parts.clone(), inv.name, inv.size), (vec![(12, 64, 12)], "container.barrel", 27)),
        other => panic!("{other:?}"),
    }
    // two barrels side by side stay two (no double barrel)
    w.set_block_with_metadata(13, 64, 12, vox::BARREL, 0, 3);
    match w.block_use(12, 64, 12, 1, 0.0, Some(&mut p)) {
        BlockUse::OpenChest(inv) => assert_eq!(inv.parts, vec![(12, 64, 12)]),
        other => panic!("{other:?}"),
    }
    // a placed barrel works with the switch off
    w.backports = Backports::none();
    assert!(matches!(w.block_use(12, 64, 12, 1, 0.0, Some(&mut p)), BlockUse::OpenChest(_)));
}

fn sounds(w: &mut World) -> Vec<&'static str> {
    std::mem::take(&mut w.heard)
        .into_iter()
        .filter_map(|e| match e {
            EntityEvent::Sound { name, .. } => Some(name),
            _ => None,
        })
        .collect()
}

#[test]
fn the_barrel_is_open_while_a_menu_is_open_and_plays_the_users_sounds() {
    let (mut w, mut p) = plateau(on());
    w.log_sounds = true;
    place(&mut w, &mut p, vox::BARREL, 180.0, 0.0);
    let closed = w.get_block_metadata(12, 64, 12);
    sounds(&mut w);
    let parts = [(12, 64, 12)];
    // the first viewer opens it: the bit, the sound
    w.chest_viewer(&parts, true);
    assert_eq!(w.get_block_metadata(12, 64, 12), closed | 8);
    assert_eq!(sounds(&mut w), ["bp.barrel.open"]);
    // a second viewer changes nothing; the first leaving keeps it open
    w.chest_viewer(&parts, true);
    assert_eq!(sounds(&mut w), Vec::<&str>::new());
    w.chest_viewer(&parts, false);
    assert_eq!(w.get_block_metadata(12, 64, 12), closed | 8, "one viewer is left");
    assert_eq!(sounds(&mut w), Vec::<&str>::new());
    // the last one leaving closes it
    w.chest_viewer(&parts, false);
    assert_eq!(w.get_block_metadata(12, 64, 12), closed);
    assert_eq!(sounds(&mut w), ["bp.barrel.close"]);
    // facing is kept through opening and closing
    assert_eq!(vox::barrel_facing(w.get_block_metadata(12, 64, 12)), vox::barrel_facing(closed));
    // without the switch the chest's own sounds play
    w.backports = Backports::none();
    w.chest_viewer(&parts, true);
    w.chest_viewer(&parts, false);
    assert_eq!(sounds(&mut w), ["random.chestopen", "random.chestclosed"]);
}

#[test]
fn a_barrel_nobody_closed_is_counted_again_and_closes() {
    let (mut w, mut p) = plateau(on());
    place(&mut w, &mut p, vox::BARREL, 0.0, 0.0);
    w.chest_viewer(&[(12, 64, 12)], true);
    assert!(vox::barrel_open(w.get_block_metadata(12, 64, 12)));
    // no player has the menu open (he left without closing it): the recount, every 200 ticks (offset by the position), finds nobody
    for _ in 0..400 {
        w.chest_tick(12, 64, 12);
    }
    assert!(!vox::barrel_open(w.get_block_metadata(12, 64, 12)), "closed again");
    assert!(matches!(w.get_block_entity(12, 64, 12), Some(BlockEntity::Chest(c)) if c.viewers == 0));
}

#[test]
fn a_comparator_reads_a_barrel_by_its_stacks_like_a_chest() {
    let (mut w, mut p) = plateau(on());
    place(&mut w, &mut p, vox::BARREL, 0.0, 0.0);
    // 27 slots: the vanilla InventoryMenu.getAnalogSignal (0 empty, 1 with one stack, 3 with five, 15 full)
    assert_eq!(w.analog_signal(vox::BARREL, 12, 64, 12), Some(0), "empty");
    if let Some(BlockEntity::Chest(c)) = w.get_block_entity(12, 64, 12) {
        c.inventory[0] = Some(ItemStack::new(1, 64, 0));
    }
    assert_eq!(w.analog_signal(vox::BARREL, 12, 64, 12), Some(1), "one stack");
    if let Some(BlockEntity::Chest(c)) = w.get_block_entity(12, 64, 12) {
        for slot in c.inventory.iter_mut().take(5) {
            *slot = Some(ItemStack::new(1, 64, 0));
        }
    }
    assert_eq!(w.analog_signal(vox::BARREL, 12, 64, 12), Some(3), "five stacks");
    if let Some(BlockEntity::Chest(c)) = w.get_block_entity(12, 64, 12) {
        for slot in c.inventory.iter_mut() {
            *slot = Some(ItemStack::new(1, 64, 0));
        }
    }
    assert_eq!(w.analog_signal(vox::BARREL, 12, 64, 12), Some(15), "full");
}

#[test]
fn breaking_a_barrel_scatters_its_contents_and_drops_the_barrel() {
    let (mut w, mut p) = plateau(on());
    place(&mut w, &mut p, vox::BARREL, 0.0, 0.0);
    if let Some(BlockEntity::Chest(c)) = w.get_block_entity(12, 64, 12) {
        c.inventory[0] = Some(ItemStack::new(264, 3, 0));
        c.inventory[26] = Some(ItemStack::new(1, 10, 0));
    }
    w.set_block_with_metadata(12, 64, 12, 0, 0, 3);
    let kinds: Vec<(i32, i32)> = w.dropped_items.iter().map(|d| (d.3.id, d.3.size)).collect();
    assert_eq!(kinds.iter().filter(|k| k.0 == 264).map(|k| k.1).sum::<i32>(), 3, "{kinds:?}");
    assert_eq!(kinds.iter().filter(|k| k.0 == 1).map(|k| k.1).sum::<i32>(), 10);
    assert!(w.get_block_entity(12, 64, 12).is_none(), "the block entity went with the block");
}

#[test]
fn a_barrel_with_no_block_entity_yet_gets_one_and_an_air_cell_does_not_panic() {
    let (mut w, _) = plateau(on());
    // a barrel set into the world by a chunk load or a command: the entity is made when it is first asked for
    w.set_block_with_metadata(5, 64, 5, vox::BARREL, 3, 3);
    assert!(w.has_block_entity_at(5, 64, 5) || w.get_block_entity(5, 64, 5).is_some());
    // the chest tick of a cell that is not a barrel any more
    w.set_block_with_metadata(5, 64, 5, 0, 0, 3);
    w.chest_tick(5, 64, 5);
}

#[test]
fn the_blocks_drop_themselves_by_the_tools_their_rules_name() {
    let (w, _) = plateau(on());
    // by hand a wooden workstation drops itself; the grindstone and the kiln need a pickaxe (stone and iron)
    for id in [vox::COMPOSTER, vox::BUTCHER_BLOCK, vox::CARTOGRAPHY_TABLE, vox::FLETCHING_TABLE, vox::LOOM, vox::SMITHING_TABLE, vox::GUARD_POST, vox::LEDGER] {
        assert!(World::player_can_mine_with(None, id), "block {id} by hand");
    }
    for id in [vox::GRINDSTONE, vox::KILN] {
        assert!(!World::player_can_mine_with(None, id), "block {id} needs a tool");
        assert!(World::player_can_mine_with(Some(&ItemStack::new(257, 1, 0)), id), "an iron pickaxe harvests {id}");
    }
    // an axe digs the wooden ones (and CUSTOM-ART's easel and lathe) at its tier speed, the world's table agreeing
    for id in [vox::BARREL, vox::BUTCHER_BLOCK, vox::LOOM, crate::custom_art::EASEL, crate::custom_art::DISC_LATHE] {
        assert_eq!(w.tool_for(271, id).0, 2.0, "a wooden axe on {id}");
        assert_eq!(w.tool_for(279, id).0, 8.0, "a diamond axe on {id}");
        assert_eq!(w.tool_for(257, id).0, 1.0, "a pickaxe is no faster than a hand on {id}");
    }
    assert!(w.tool_for(257, vox::GRINDSTONE).0 > 1.0 && w.tool_for(257, vox::KILN).0 > 1.0);
}

#[test]
fn a_barrel_metadata_round_trips_through_the_helpers() {
    for facing in 0..6 {
        for open in [false, true] {
            let m = barrel_meta(facing, open);
            assert_eq!((vox::barrel_facing(m), vox::barrel_open(m)), (facing, open));
        }
    }
}

/// The barrel's 27 slots are a plain block entity of its own on disk (`Chest`, which is what the first barrels of the playtest worlds saved too): what was
/// in a barrel comes back after a chunk save and load, with its facing, and an old save's barrel (a chest tile entity under block 207) is the same thing.
#[test]
fn the_27_slots_of_a_barrel_survive_a_chunk_save_and_load_and_an_old_barrel_loads() {
    let (mut w, mut p) = plateau(on());
    place(&mut w, &mut p, vox::BARREL, 0.0, 0.0);
    let meta = w.get_block_metadata(12, 64, 12);
    if let Some(BlockEntity::Chest(c)) = w.get_block_entity(12, 64, 12) {
        c.inventory[0] = Some(ItemStack::new(264, 3, 0));
        c.inventory[13] = Some(ItemStack::new(5, 64, 2));
        c.inventory[26] = Some(ItemStack::new(1, 10, 0));
    }
    let chunk = w.chunk(0, 0).expect("the chunk of (12, 64, 12)");
    let level = chunk.write_nbt(0, true, &[]);
    let mut root = crate::nbt::NbtCompound::new();
    root.put("Level", crate::nbt::Nbt::Compound(level));
    let back = Chunk::load_nbt(&root, 0, 0, true, &mut Vec::new()).expect("loads").expect("a chunk");
    assert_eq!((back.get_block(12, 64, 12), back.get_metadata(12, 64, 12)), (vox::BARREL, meta));
    let Some(BlockEntity::Chest(c)) = back.block_entities.get(&crate::chunk::BlockPos { x: 12, y: 64, z: 12 }) else { panic!("the barrel's storage came back") };
    assert_eq!(c.inventory.len(), 27);
    let kinds: Vec<(usize, i32, i32, i32)> = c.inventory.iter().enumerate().filter_map(|(i, s)| s.as_ref().map(|s| (i, s.id, s.size, s.metadata))).collect();
    assert_eq!(kinds, [(0, 264, 3, 0), (13, 5, 64, 2), (26, 1, 10, 0)]);

    // an old world's barrel: a `Chest` tile entity written by the chest-based barrel (slots 0..=26, the old tag layout) loads as the barrel's storage
    let mut old = BlockEntity::Chest(Default::default());
    if let BlockEntity::Chest(c) = &mut old {
        c.inventory[5] = Some(ItemStack::new(266, 7, 0));
    }
    let nbt = old.write_nbt(3, 70, 4);
    let (be, x, y, z) = crate::chunk::block_entity_from_nbt(&nbt).expect("a chest entity reads back");
    assert_eq!((x, y, z), (3, 70, 4));
    let BlockEntity::Chest(c) = be else { panic!("a chest entity") };
    assert_eq!(c.inventory[5].as_ref().map(|s| (s.id, s.size)), Some((266, 7)));
    w.set_block_with_metadata(3, 70, 4, vox::BARREL, 2, 3);
    match w.block_use(3, 70, 4, 1, 0.0, Some(&mut p)) {
        BlockUse::OpenChest(inv) => assert_eq!((inv.parts.clone(), inv.size), (vec![(3, 70, 4)], 27)),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_hopper_fills_a_barrel_below_it_and_one_below_the_barrel_empties_it() {
    let (mut w, mut p) = plateau(on());
    place(&mut w, &mut p, vox::BARREL, 0.0, 0.0);
    // a hopper above the barrel, facing down (0) and holding two stones
    w.set_block_with_metadata(12, 65, 12, 154, 0, 3);
    w.get_block_entity(12, 65, 12);
    w.simple_container_store(12, 65, 12, &[Some(ItemStack::new(1, 2, 0)), None, None, None, None]);
    for _ in 0..30 {
        w.hopper_tick(12, 65, 12);
    }
    let stones = |w: &mut World| match w.get_block_entity(12, 64, 12) {
        Some(BlockEntity::Chest(c)) => c.inventory.iter().flatten().filter(|s| s.id == 1).map(|s| s.size).sum::<i32>(),
        other => panic!("{other:?}"),
    };
    assert_eq!(stones(&mut w), 2, "the hopper pushed both stones into the barrel");
    // a hopper under the barrel (facing down) pulls them out
    w.set_block_with_metadata(12, 65, 12, 0, 0, 3);
    w.set_block_with_metadata(12, 63, 12, 154, 0, 3);
    w.get_block_entity(12, 63, 12);
    for _ in 0..30 {
        w.hopper_tick(12, 63, 12);
    }
    assert_eq!(stones(&mut w), 0, "the hopper below pulled the stones out");
}

/// WS-RENDER-1113: the placed kiln (a cauldron to look at, but the cauldron's row is not a cube) had no collision box at all: it is a solid full block, like
/// every other VOX block.
#[test]
fn every_vox_block_collides_as_a_full_cube_the_kiln_included() {
    let (mut w, _p) = plateau(on());
    let cell = crate::entity::Aabb::new(12.0, 64.0, 12.0, 13.0, 65.0, 13.0);
    for id in [vox::COMPOSTER, vox::BARREL, vox::KILN, vox::BUTCHER_BLOCK, vox::CARTOGRAPHY_TABLE, vox::FLETCHING_TABLE, vox::LOOM, vox::GRINDSTONE, vox::SMITHING_TABLE, vox::GUARD_POST, vox::LEDGER] {
        w.set_block_with_metadata(12, 64, 12, id, 0, 3);
        let boxes = w.get_block_collisions(&cell);
        assert_eq!(boxes.len(), 1, "block {id}");
        let b = &boxes[0];
        assert_eq!((b.min_x, b.min_y, b.min_z, b.max_x, b.max_y, b.max_z), (12.0, 64.0, 12.0, 13.0, 65.0, 13.0), "block {id}");
        assert_eq!(w.collision_shape(id, 12, 64, 12).map(|b| b.max_y - b.min_y), Some(1.0), "block {id}");
    }
    // air beside it, an unloaded chunk and the void stay empty (no panic)
    assert!(w.get_block_collisions(&crate::entity::Aabb::new(10.0, 64.0, 10.0, 11.0, 65.0, 11.0)).is_empty());
    assert!(w.get_block_collisions(&crate::entity::Aabb::new(900.0, 64.0, 900.0, 901.0, 65.0, 901.0)).is_empty());
}

/// A3-1: the bell places and breaks, collides and is selected as its own small box, rings on a right-click and on a hit, and drops itself without a tool.
#[test]
fn the_bell_places_breaks_has_a_small_box_and_rings_on_a_click_and_on_a_hit() {
    let (mut w, mut p) = plateau(on());
    assert_eq!(place(&mut w, &mut p, vox::BELL, 0.0, 0.0), (vox::BELL, vox::BELL_FREE));
    // the box: the bell's, not a cube (the collision and the shape a ray trace reads)
    let boxes = w.get_block_collisions(&crate::entity::Aabb::new(12.0, 64.0, 12.0, 13.0, 65.0, 13.0));
    assert_eq!(boxes.len(), 1);
    let b = &boxes[0];
    assert_eq!((b.min_x, b.min_y, b.min_z, b.max_x, b.max_y, b.max_z), (12.25, 64.0, 12.25, 12.75, 64.5625, 12.75));
    assert!(w.get_block_collisions(&crate::entity::Aabb::new(12.0, 64.6, 12.0, 13.0, 65.0, 13.0)).is_empty(), "above the bell it is open");
    // hanging: lifted, up to the block above
    w.set_block_with_metadata(12, 64, 12, vox::BELL, vox::BELL_CEILING, 3);
    let boxes = w.get_block_collisions(&crate::entity::Aabb::new(12.0, 64.0, 12.0, 13.0, 65.0, 13.0));
    assert_eq!((boxes.len(), boxes[0].min_y, boxes[0].max_y), (1, 64.0 + 5.0 / 16.0, 65.0));
    assert!(w.get_block_collisions(&crate::entity::Aabb::new(12.0, 64.0, 12.0, 13.0, 64.25, 13.0)).is_empty(), "under a hanging bell it is open");
    // (0.7.16: the dropped wall form's metadata has the hanging box until the bell is converted)
    for meta in vox::BELL_LEGACY_WALL {
        assert_eq!(vox::bell_shape(meta), vox::bell_shape(vox::BELL_CEILING));
    }
    assert_eq!(vox::bell_shape(vox::BELL_FREE), vox::BELL_SHAPE);
    assert_eq!(vox::bell_shape(vox::BELL_GROUND), vox::BELL_SHAPE);
    w.set_block_with_metadata(12, 64, 12, vox::BELL, 0, 3);
    // a right-click rings it, and so does the start of a dig; nothing else is heard
    w.log_sounds = true;
    w.heard.clear();
    // (playtest 1115 V1: the one placed on the ground is inert: no ring; hung under a block it rings)
    assert_eq!(w.block_use(12, 64, 12, 1, 0.0, Some(&mut p)), BlockUse::Used);
    assert!(sounds(&mut w).is_empty(), "a ground bell does not ring");
    w.set_block_with_metadata(12, 65, 12, 1, 0, 3);
    w.set_block_with_metadata(12, 64, 12, vox::BELL, vox::BELL_CEILING, 3);
    assert_eq!(w.block_use(12, 64, 12, 1, 0.0, Some(&mut p)), BlockUse::Used);
    assert_eq!(sounds(&mut w), [vox::BELL_RING_SOUND]);
    w.player_start_mining(&mut p, 12, 64, 12);
    assert_eq!(sounds(&mut w), [vox::BELL_RING_SOUND]);
    // no tool is needed to harvest it; it breaks like any block
    assert!(World::player_can_mine_with(None, vox::BELL));
    w.set_block_with_metadata(12, 64, 12, 0, 0, 3);
    assert_eq!(w.get_block(12, 64, 12), 0);
    // ringing a cell that is no bell (it was just broken) does nothing and does not panic
    w.bell_ring(12, 64, 12, None);
    assert!(sounds(&mut w).is_empty());
}

/// Playtest 1115 V1: the bell is placed hanging under a block or a fence (0.7.16: no wall form any more); on the floor (or beside a plain block) it stands and is inert; a
/// hanging bell whose support goes drops, and only an attached bell is a bell for the village.
#[test]
fn a_bell_hangs_under_a_block_or_a_fence_or_on_a_fence_and_the_ground_one_is_inert() {
    let (mut w, mut p) = plateau(on());
    World::set_position_and_angles(&mut p.base, &mut p.living, 8.5, 64.0, 8.5, 0.0, 0.0);
    let click = |w: &mut World, p: &mut PlayerEntity, at: (i32, i32, i32), face: i32| {
        w.set_block_with_metadata(12, 64, 12, 0, 0, 3);
        let mut stack = ItemStack::new(vox::BELL, 2, 0);
        assert!(w.block_item_use_on(p, &mut stack, at.0, at.1, at.2, face, 0.5, 0.5, 0.5));
        (w.get_block(12, 64, 12), w.get_block_metadata(12, 64, 12))
    };
    // under a stone block, under a fence (the underside clicked)
    w.set_block_with_metadata(12, 65, 12, 1, 0, 3);
    assert_eq!(click(&mut w, &mut p, (12, 65, 12), 0), (vox::BELL, vox::BELL_CEILING));
    assert!(w.bell_functions(12, 64, 12));
    w.set_block_with_metadata(12, 65, 12, 85, 0, 3);
    assert_eq!(click(&mut w, &mut p, (12, 65, 12), 0), (vox::BELL, vox::BELL_CEILING), "under a fence");
    assert!(w.bell_functions(12, 64, 12));
    // on the side of a fence (the dropped wall form, 0.7.16): no wall bell; with nothing above it stands on the floor, inert
    w.set_block_with_metadata(12, 65, 12, 0, 0, 3);
    for (face, fence) in [(2, (12, 64, 13)), (3, (12, 64, 11)), (4, (13, 64, 12)), (5, (11, 64, 12))] {
        w.set_block_with_metadata(fence.0, fence.1, fence.2, 85, 0, 3);
        assert_eq!(click(&mut w, &mut p, fence, face), (vox::BELL, vox::BELL_FREE), "face {face}");
        assert!(!w.bell_functions(12, 64, 12), "face {face}");
        w.set_block_with_metadata(fence.0, fence.1, fence.2, 0, 0, 3);
    }
    // ... and with a block above it hangs under that
    w.set_block_with_metadata(12, 65, 12, 1, 0, 3);
    w.set_block_with_metadata(13, 64, 12, 85, 0, 3);
    assert_eq!(click(&mut w, &mut p, (13, 64, 12), 4), (vox::BELL, vox::BELL_CEILING));
    w.set_block_with_metadata(13, 64, 12, 0, 0, 3);
    w.set_block_with_metadata(12, 65, 12, 0, 0, 3);
    // the side of a plain block, with nothing above: stands, inert
    w.set_block_with_metadata(13, 64, 12, 1, 0, 3);
    assert_eq!(click(&mut w, &mut p, (13, 64, 12), 4), (vox::BELL, vox::BELL_FREE));
    assert!(!w.bell_functions(12, 64, 12));
    // on the ground: stands, inert, and stays when the neighbours change
    assert_eq!(click(&mut w, &mut p, (12, 63, 12), 1), (vox::BELL, vox::BELL_FREE));
    w.neighbor_changed(12, 64, 12, 0);
    assert_eq!(w.get_block(12, 64, 12), vox::BELL);
    assert!(!w.bell_functions(12, 64, 12));
    // a hanging bell loses its block: it drops; a cell that is no bell never works
    w.set_block_with_metadata(12, 65, 12, 1, 0, 3);
    w.set_block_with_metadata(12, 64, 12, vox::BELL, vox::BELL_CEILING, 3);
    w.set_block_with_metadata(12, 65, 12, 0, 0, 3);
    w.neighbor_changed(12, 64, 12, 0);
    assert_eq!(w.get_block(12, 64, 12), 0);
    assert!(!w.bell_functions(12, 64, 12), "a cell that is no bell never works");
}

/// A3-1: item 216 is a valid item (a name, a stack of 64, a recipe) and the switch gates only the recipe and the creative entry.
#[test]
fn the_bell_item_is_valid_so_the_smiths_trade_it() {
    assert!(crate::item::by_id(vox::BELL).is_some_and(|i| i.max_stack_size == 64));
    assert_eq!(crate::bp_ext::blocks::display_name(vox::BELL), Some("Bell"));
    assert!(crate::bp_ext::blocks::crafts(Backports::all(), vox::BELL) && !crate::bp_ext::blocks::crafts(Backports::none(), vox::BELL));
    assert!(crate::bp_ext::blocks::in_creative(Backports::all(), vox::BELL));
    // the stand-in a client without the block is sent: a vanilla block of gold
    assert_eq!(vox::BELL_STAND_IN, 41);
    assert!(!crate::block::is_extension_block(vox::BELL_STAND_IN) && crate::block::by_id(vox::BELL_STAND_IN).is_some());
}
