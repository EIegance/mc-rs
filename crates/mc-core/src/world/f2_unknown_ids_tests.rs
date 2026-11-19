//! F2 of `docs/extensions/fallbacks/SPEC.md`: ids this build does not know (a newer build's blocks and items in a world) never panic the simulation and
//! are saved back unchanged: block ids in a chunk, a block entity on such a block, items in a chest / a player inventory / on the ground, a pending tick
//! of such a block, a villager's `Vox` record of a newer format.

use crate::block;
use crate::block_entity::{BlockEntity, ChestBlockEntity};
use crate::chunk::{Chunk, Section, TickEntry};
use crate::entity::{Entity, ItemEntity};
use crate::inventory::PlayerInventory;
use crate::item::{self, ItemStack};
use crate::menu::{Menu, MenuKind, PlayerMenu};
use crate::nbt::{self, Nbt, NbtCompound};
use crate::world::storage::RegionStorage;
use crate::world::World;
use mc_jvm::JString;

/// Block ids no build of ours registers (255 is below 256, 3000 above): a newer build's.
const UB: i32 = 255;
const UB2: i32 = 3000;
/// Item ids no build of ours registers (a block-item gap id and a high one).
const UI: i32 = 2350;
const UI2: i32 = 30000;

fn bytes(c: &NbtCompound) -> Vec<u8> {
    nbt::write_ref(&JString::new(), c).expect("encodes")
}

/// A stack of an unknown item with a tag of keys nothing here knows.
fn unknown_stack(id: i32, size: i32, meta: i32) -> ItemStack {
    let mut s = ItemStack::new(id, size, meta);
    let mut tag = NbtCompound::new();
    tag.put("Future", Nbt::String(JString::from("kept")));
    tag.put("Level", Nbt::Int(7));
    tag.name = JString::from("tag");
    s.nbt = Some(tag);
    s
}

fn same_stack(a: &ItemStack, b: &ItemStack) {
    assert_eq!((a.id, a.size, a.metadata), (b.id, b.size, b.metadata));
    assert_eq!(a.nbt.as_ref().map(bytes), b.nbt.as_ref().map(bytes), "the tag is byte-equal");
}

fn put(w: &mut World, x: i32, y: i32, z: i32, id: i32, meta: i32) {
    let c = w.chunks.get_mut(&(x >> 4, z >> 4)).expect("chunk");
    let s = c.sections[(y >> 4) as usize].get_or_insert_with(|| Box::new(Section::new((y >> 4) << 4, true)));
    s.set_block(x & 15, y & 15, z & 15, id);
    if meta != 0 {
        s.set_metadata(x & 15, y & 15, z & 15, meta);
    }
}

fn dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("mc-f2-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn world_at(d: &std::path::Path) -> World {
    let mut w = World::new(true);
    w.storage = Some(RegionStorage::new(d.to_path_buf()));
    w
}

/// Empty chunks -1..=1 (spawning a mob or a player looks at the neighbours).
fn around(w: &mut World) {
    for cx in -1..=1 {
        for cz in -1..=1 {
            w.insert_chunk(Chunk::empty(cx, cz));
        }
    }
}

/// Stone floor at y 60 over chunk (0, 0), the unknown blocks above it.
fn floor(w: &mut World) {
    around(w);
    for x in 0..16 {
        for z in 0..16 {
            put(w, x, 60, z, 1, 0);
        }
    }
    put(w, 1, 61, 1, UB, 3);
    put(w, 2, 61, 1, UB2, 0);
    put(w, 3, 61, 3, UB, 0);
}

/// The two parts of a chunk's NBT a lost id would show in: its sections and its block entities.
fn chunk_part(w: &World) -> Vec<u8> {
    let level = w.chunk(0, 0).expect("loaded").write_nbt(0, true, &[]);
    let mut out = NbtCompound::new();
    for k in ["Sections", "TileEntities"] {
        out.put(k, level.get(k).expect("written").clone());
    }
    bytes(&out)
}

fn items_of(w: &World) -> Vec<&ItemEntity> {
    w.entity_map.values().filter_map(|e| if let Entity::Item(i) = e { Some(i) } else { None }).collect()
}

#[test]
fn the_tables_answer_for_unknown_ids() {
    let b = block::by_id(UB).expect("a placeholder");
    assert_eq!(b.id, UB);
    assert!(block::registered(UB).is_none() && block::registered(UB2).is_none());
    assert!(block::is_solid(UB) && !block::ticks_randomly(UB) && !block::has_block_entity(UB));
    assert!(block::by_id(0).is_none(), "air stays null");
    let i = item::by_id(UI).expect("a placeholder item");
    assert_eq!((i.id, i.max_stack_size, i.max_damage), (UI, 64, 0));
    assert!(item::registered(UI).is_none() && item::by_id(UI2).is_some());
    assert!(item::by_id(500).is_none() && item::by_id(2280).is_none(), "the vanilla gaps stay null");
    // known ids are untouched
    assert_eq!(block::by_id(1).map(|b| b.class), block::registered(1).map(|b| b.class));
    assert_eq!(item::by_id(276).map(|p| p.max_damage), item::registered(276).map(|p| p.max_damage));
}

#[test]
fn a_chunk_with_unknown_ids_survives_load_tick_save_and_reload() {
    let d = dir("chunk");
    let mut w = world_at(&d);
    floor(&mut w);
    // a barrel of a newer build: its block is unknown here, its tile entity is a `Chest` with unknown items inside
    let mut chest = ChestBlockEntity::default();
    chest.inventory[0] = Some(unknown_stack(UI, 5, 9));
    chest.inventory[3] = Some(unknown_stack(UI2, 1, 0));
    chest.inventory[4] = Some(ItemStack::new(1, 3, 0));
    w.chunks.get_mut(&(0, 0)).unwrap().add_block_entity(BlockEntity::Chest(chest), 3, 61, 3).expect("stored");
    assert_eq!(w.chunk(0, 0).unwrap().kept_block_entities.len(), 1, "the chest is kept, not dropped");
    // an item on the ground and a pending tick of an unknown block
    w.add_loaded_entity(Entity::Item(ItemEntity::new(8.5, 61.0, 8.5, unknown_stack(UI, 2, 4))));
    let at = w.time + 10;
    w.add_scheduled_tick(TickEntry { block: UB, x: 1, y: 61, z: 1, time: at, priority: 0 });
    for t in 1..=40 {
        w.time = t;
        w.do_scheduled_ticks(false);
        w.tick_entities();
    }
    assert!(w.scheduled_ticks().any(|t| t.block == UB && (t.x, t.y, t.z) == (1, 61, 1)), "the tick of an unknown block is never fired, it waits");
    let before = chunk_part(&w);
    let item_before = items_of(&w).first().map(|i| i.stack.clone()).expect("the item is still there");
    w.save_all_chunks().expect("saves");

    let mut r = world_at(&d);
    r.load_chunk(0, 0);
    assert_eq!((r.get_block(1, 61, 1), r.get_block_metadata(1, 61, 1), r.get_block(2, 61, 1), r.get_block(3, 61, 3)), (UB, 3, UB2, UB), "the ids were not erased by the load");
    assert_eq!(chunk_part(&r), before, "sections and tile entities are byte-equal after the reload");
    let kept = &r.chunk(0, 0).unwrap().kept_block_entities;
    assert_eq!(kept.len(), 1);
    assert_eq!((kept[0].x, kept[0].y, kept[0].z), (3, 61, 3));
    let items = items_of(&r);
    assert_eq!(items.len(), 1, "the dropped item of an unknown id is not removed");
    same_stack(&items[0].stack, &item_before);
    assert!(r.scheduled_ticks().any(|t| t.block == UB && (t.x, t.y, t.z) == (1, 61, 1)), "the pending tick is saved back");
    // and a second round changes nothing
    for t in 41..=60 {
        r.time = t;
        r.do_scheduled_ticks(false);
        r.tick_entities();
    }
    r.save_all_chunks().expect("saves again");
    let mut r2 = world_at(&d);
    r2.load_chunk(0, 0);
    assert_eq!(chunk_part(&r2), before);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn unknown_blocks_do_not_panic_water_explosions_or_walking_mobs() {
    let d = dir("sim");
    let mut w = world_at(&d);
    floor(&mut w);
    // water flowing against and over them, a blast beside them
    put(&mut w, 2, 62, 1, 8, 0);
    w.schedule_tick(2, 62, 1, 8, 1, 0);
    w.explode(None, 4.5, 62.0, 2.5, 4.0);
    // a villager walking into one
    let mut m = w.new_villager(0, 0.5, 61.0, 1.5);
    World::set_position_and_angles(&mut m.base, &mut m.living, 0.5, 61.0, 1.5, 0.0, 0.0);
    w.add_loaded_entity(Entity::PathMob(Box::new(m)));
    for t in 1..=80 {
        w.time = t;
        w.do_scheduled_ticks(false);
        w.tick_entities();
    }
    assert_eq!((w.get_block(1, 61, 1), w.get_block(2, 61, 1), w.get_block(3, 61, 3)), (UB, UB2, UB), "unbreakable, unmoved");
    assert!(block::is_solid(UB) && block::is_solid(UB2), "solid");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn unknown_item_stacks_merge_and_click_without_panicking() {
    let mut inv = PlayerInventory::default();
    let mut menu = PlayerMenu::new(MenuKind::Player);
    inv.items[9] = Some(unknown_stack(UI, 5, 2));
    inv.items[10] = Some(unknown_stack(UI, 7, 2));
    {
        let mut m = Menu { inv: &mut inv, menu: &mut menu, creative: false, events: Vec::new(), world: None };
        m.click(9, 0, 0); // pick the first stack up
        m.click(10, 0, 0); // put it onto the second: they merge
    }
    assert!(inv.cursor.is_none(), "the cursor stack merged");
    assert_eq!(inv.items[10].as_ref().map(|s| (s.id, s.size, s.metadata)), Some((UI, 12, 2)));
    same_stack(&unknown_stack(UI, 1, 2), &{
        let mut s = inv.items[10].clone().unwrap();
        s.size = 1;
        s
    });
    // a shift-click and add_item
    {
        let mut m = Menu { inv: &mut inv, menu: &mut menu, creative: false, events: Vec::new(), world: None };
        m.click(10, 0, 1);
    }
    let total: i32 = inv.items.iter().flatten().filter(|s| s.id == UI).map(|s| s.size).sum();
    assert_eq!(total, 12, "nothing lost or made");
    let mut more = unknown_stack(UI, 3, 2);
    assert!(inv.add_item(&mut more, false));
    let total: i32 = inv.items.iter().flatten().filter(|s| s.id == UI).map(|s| s.size).sum();
    assert_eq!(total, 15);
}

#[test]
fn unknown_items_in_a_player_inventory_are_saved_back() {
    let mut w = World::new(true);
    around(&mut w);
    let mut p = w.new_server_player("keeper", (8, 64, 8), 16, 0);
    p.inventory.items[9] = Some(unknown_stack(UI, 5, 2));
    p.inventory.items[0] = Some(unknown_stack(UI2, 64, 0));
    let saved = crate::entity_nbt::write_player(&p);
    let mut q = w.new_server_player("keeper", (8, 64, 8), 16, 0);
    crate::entity_nbt::read_player(&mut q, &saved).expect("reads");
    same_stack(q.inventory.items[9].as_ref().expect("kept"), p.inventory.items[9].as_ref().unwrap());
    same_stack(q.inventory.items[0].as_ref().expect("kept"), p.inventory.items[0].as_ref().unwrap());
    assert_eq!(bytes(&crate::entity_nbt::write_player(&q)), bytes(&saved), "written back unchanged");
}

#[test]
fn a_vox_record_of_a_newer_format_is_kept_raw_and_never_rewritten() {
    use crate::vox_ext::{VoxConfig, VoxWorld};
    let d = dir("vox");
    let mut w = world_at(&d);
    floor(&mut w);
    w.vox = Some(Box::new(VoxWorld::new(std::sync::Arc::new(VoxConfig::default()))));
    let mut m = w.new_villager(0, 5.5, 61.0, 5.5);
    World::set_position_and_angles(&mut m.base, &mut m.living, 5.5, 61.0, 5.5, 0.0, 0.0);
    let mut saved = crate::entity_nbt::write_entity(&Entity::PathMob(Box::new(m))).expect("saved");
    let mut vox = NbtCompound::new();
    vox.put("V", Nbt::Byte(99));
    vox.put("Fam", Nbt::Int(-1));
    vox.put("Prof", Nbt::Byte(77));
    vox.put("Future", Nbt::String(JString::from("a newer field")));
    saved.put("Vox", Nbt::Compound(vox.clone()));
    let e = w.read_entity(&saved).expect("loads");
    let Entity::PathMob(m) = &e else { panic!("a mob") };
    assert!(m.vil.vox.is_none() && m.vil.vox_raw.is_some());
    let id = {
        w.add_loaded_entity(e);
        w.next_entity_id
    };
    for t in 1..=400 {
        w.time = t;
        w.day_time = t;
        w.vox_tick();
        w.tick_entities();
    }
    let Some(Entity::PathMob(m)) = w.entity_map.get(&id) else { panic!("still there") };
    assert!(m.vil.vox.is_none(), "VOX made no record for it");
    let again = crate::entity_nbt::write_entity(&w.entity_map[&id]).expect("saved");
    assert_eq!(bytes(again.get_compound("Vox").expect("written back")), bytes(&vox), "the record is byte-equal");
    let _ = std::fs::remove_dir_all(&d);
}

/// Audit 1115 #6: a placeholder is the opaque unknown block for the light tables and the tree growth, not an unregistered (non-opaque) id.
#[test]
fn a_placeholder_is_opaque_for_light_and_solid_render() {
    for id in [UB, UB2] {
        assert!(block::opacity(id) > 0, "{id} stops sky light");
        assert!(block::is_solid_render(id) && !block::is_translucent(id), "{id} is a solid render cube");
    }
    // vanilla ids answer as before
    assert_eq!((block::opacity(1), block::is_solid_render(1)), (255, true));
    assert_eq!(block::opacity(0), 0);
    assert!(!block::is_solid_render(0) && block::is_translucent(0));
}

/// Audit 1115 #7: a placeholder drops nothing (no panic, no item of the same number), and a charged wither skull's blast does not remove it.
#[test]
fn a_placeholder_drops_nothing_and_survives_a_charged_skull() {
    use super::drops::{drop_rule, Drop};
    for id in [UB, UB2] {
        assert!(matches!(drop_rule(id, 0), Drop::Nothing), "{id}");
    }
    let d = dir("skull");
    let mut w = world_at(&d);
    floor(&mut w);
    put(&mut w, 4, 62, 2, UB, 0);
    put(&mut w, 5, 62, 2, UB2, 0);
    w.explosion_charged_skull = true;
    w.explode(None, 4.5, 62.5, 2.5, 4.0);
    w.explosion_charged_skull = false;
    assert_eq!((w.get_block(4, 62, 2), w.get_block(5, 62, 2)), (UB, UB2), "the raw ids survive");
    let _ = std::fs::remove_dir_all(&d);
}

/// Audit 1115 #8 (SPEC 5): a `Vox` record of the current format with a profession this build lacks is kept verbatim, like one of a newer format.
#[test]
fn a_vox_record_with_an_unknown_profession_is_kept_raw() {
    use crate::vox_ext::{VoxConfig, VoxWorld};
    let d = dir("voxprof");
    let mut w = world_at(&d);
    floor(&mut w);
    w.vox = Some(Box::new(VoxWorld::new(std::sync::Arc::new(VoxConfig::default()))));
    let mut m = w.new_villager(0, 5.5, 61.0, 5.5);
    World::set_position_and_angles(&mut m.base, &mut m.living, 5.5, 61.0, 5.5, 0.0, 0.0);
    let mut saved = crate::entity_nbt::write_entity(&Entity::PathMob(Box::new(m))).expect("saved");
    let mut vox = NbtCompound::new();
    vox.put("V", Nbt::Byte(crate::world::vox::nbt::VERSION as i8));
    vox.put("Fam", Nbt::Int(-1));
    vox.put("Prof", Nbt::Byte(77));
    vox.put("Lvl", Nbt::Int(2));
    vox.put("Future", Nbt::String(JString::from("a profession of a newer build")));
    saved.put("Vox", Nbt::Compound(vox.clone()));
    let e = w.read_entity(&saved).expect("loads");
    let Entity::PathMob(m) = &e else { panic!("a mob") };
    assert!(m.vil.vox.is_none() && m.vil.vox_raw.is_some(), "kept, not regenerated");
    let again = crate::entity_nbt::write_entity(&e).expect("saved");
    assert_eq!(bytes(again.get_compound("Vox").expect("written back")), bytes(&vox), "the record is byte-equal");
    let _ = std::fs::remove_dir_all(&d);
}

/// Audit 1115 #2: an item id of a newer build is never a "not ported" use: right-clicking the air with it does nothing (no panic).
#[test]
fn a_placeholder_item_is_not_a_not_ported_use() {
    for id in [241, UI, UI2] {
        assert!(!super::mining::use_not_ported(id), "{id}");
    }
}

/// Audit 1115 #1: a block item of a newer build (id 174..=255) used on a block places nothing and panics nowhere (the stack is the caller's to put back).
#[test]
fn using_a_placeholder_block_item_on_a_block_does_nothing() {
    let d = dir("useon");
    let mut w = world_at(&d);
    floor(&mut w);
    let mut p = w.new_server_player("placer", (8, 64, 8), 16, 0);
    for id in [UB, 241, UI, UI2] {
        let mut st = ItemStack::new(id, 2, 0);
        assert!(!w.block_item_use_on(&mut p, &mut st, 5, 60, 5, 1, 0.5, 0.5, 0.5), "{id}");
        assert_eq!((st.id, st.size), (id, 2), "the stack is untouched");
        assert_eq!(w.get_block(5, 61, 5), 0, "nothing was placed");
    }
    let _ = std::fs::remove_dir_all(&d);
}
