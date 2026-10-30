//! `bp_pick_nbt`: Ctrl + pick block in creative keeps the block entity's data on the item (modern `Inventory`/`ServerboundPickItemFromBlockPacket`
//! with `includeData`; plan item 14). The stack carries a `BlockEntityTag` compound (the block entity's NBT without `id`, `x`, `y`, `z`) and the
//! lore line "(+NBT)"; a creative player who places it gets the data back on the new block entity.
//!
//! The server does both ([`attach`] on the `MCRS|Pick` message, [`apply_placed`] after the placing `useOn`). Command blocks restore their data
//! only for an operator (the plan; modern also holds spawners back, the user asked for the spawner's mob, so a spawner is not held back).

use crate::block_entity::BlockEntity;
use crate::item::ItemStack;
use crate::nbt::{Nbt, NbtCompound, NbtList};
use crate::world::World;
use mc_jvm::JString;

/// The key of the block entity's data on the item (modern's pre-1.20.5 name).
pub const TAG_KEY: &str = "BlockEntityTag";
/// The lore line that marks a stack with block data.
pub const LORE: &str = "(+NBT)";
/// The most bytes of data (uncompressed NBT) a stack may carry: the item packets write the tag with a 16-bit length, gzipped, and a full chest
/// of enchanted items is well under this.
pub const MAX_BYTES: usize = 24_000;

/// The item a pick of block `block` gives (`Block.getPickItem`) for the blocks that have a block entity with data worth keeping.
/// `None`: the block has no block entity or nothing in it that a stack could carry (moving piston, end portal, ender chest, daylight detector).
pub fn item_of_block(block: i32) -> Option<i32> {
    match block {
        36 | 119 | 130 | 151 | 205 => None,
        61 | 62 => Some(61),
        63 | 68 => Some(323),
        117 => Some(379),
        144 => Some(397),
        149 | 150 => Some(404),
        b => BlockEntity::create(b).map(|_| b),
    }
}

/// The block ids an item places, for the items [`item_of_block`] maps to (the placed block must be one of them).
fn blocks_of_item(item: i32) -> &'static [i32] {
    match item {
        61 => &[61, 62],
        323 => &[63, 68],
        379 => &[117],
        397 => &[144],
        404 => &[149, 150],
        _ => &[],
    }
}

/// Whether the item `item` places the block `block` (for a block with a block entity).
fn item_places(item: i32, block: i32) -> bool {
    let list = blocks_of_item(item);
    if list.is_empty() {
        item == block
    } else {
        list.contains(&block)
    }
}

/// `BlockEntity.saveToItem`: the data of the block entity at (x, y, z) without its `id` and position; `None` when the block has none or the
/// data is empty or too big for a stack.
pub fn block_data(world: &mut World, x: i32, y: i32, z: i32) -> Option<NbtCompound> {
    let block = world.get_block(x, y, z);
    item_of_block(block)?;
    let mut data = world.get_block_entity(x, y, z)?.write_nbt(x, y, z);
    for k in ["id", "x", "y", "z"] {
        data.remove(k);
    }
    // (a skull's rotation belongs to the placement, not to the data)
    if matches!(world.get_block_entity(x, y, z), Some(BlockEntity::Skull { .. })) {
        data.remove("Rot");
    }
    if data.is_empty() {
        return None;
    }
    let size = crate::nbt::write_ref(&JString::from(TAG_KEY), &data).ok()?.len();
    (size <= MAX_BYTES).then_some(data)
}

/// Puts the block data of (x, y, z) on `stack` (the plain picked item in the player's hand): `BlockEntityTag` and the lore line. False (the stack
/// is untouched) when the stack is not the item of that block, the block has no data, or the data is too big.
pub fn attach(world: &mut World, x: i32, y: i32, z: i32, stack: &mut ItemStack) -> bool {
    let block = world.get_block(x, y, z);
    if item_of_block(block) != Some(stack.id) || !item_places(stack.id, block) {
        return false;
    }
    let Some(data) = block_data(world, x, y, z) else { return false };
    // (`new NbtCompound("tag")`, the name an item's tag has)
    let mut tag = stack.nbt.take().unwrap_or_else(|| {
        let mut t = NbtCompound::new();
        t.name = JString::from("tag");
        t
    });
    tag.put(TAG_KEY, Nbt::Compound(data));
    // a head keeps its owner where the item reads it
    if let Some(BlockEntity::Skull { extra_type, .. }) = world.get_block_entity(x, y, z) {
        if !extra_type.0.is_empty() {
            tag.put("SkullOwner", Nbt::String(extra_type.clone()));
        }
    }
    add_lore(&mut tag);
    stack.nbt = Some(tag);
    true
}

/// `display.Lore` gets the marker line (kept when the item already has lore).
fn add_lore(tag: &mut NbtCompound) {
    if !tag.contains("display") {
        tag.put("display", Nbt::Compound(NbtCompound::new()));
    }
    let display = tag.get_compound_mut("display").expect("display");
    if display.get_list("Lore").is_some_and(|l| !l.elements.is_empty()) {
        return;
    }
    let mut lore = NbtList::new();
    lore.add(Nbt::String(JString::from(LORE)));
    display.put("Lore", Nbt::List(lore));
}

/// The `BlockEntityTag` of a stack.
pub fn tag_of(stack: &ItemStack) -> Option<&NbtCompound> {
    stack.nbt.as_ref()?.get_compound(TAG_KEY)
}

/// Where a block item used on (x, y, z) at `face` puts its block: the clicked cell for the replaceable ones (tall grass, a dead bush, vines, a
/// bare snow layer), else the neighbour.
pub fn placed_at(world: &mut World, x: i32, y: i32, z: i32, face: i32) -> (i32, i32, i32) {
    let clicked = world.get_block(x, y, z);
    if clicked == 106 || clicked == 31 || clicked == 32 || (clicked == 78 && world.get_block_metadata(x, y, z) & 7 < 1) {
        return (x, y, z);
    }
    match face {
        0 => (x, y - 1, z),
        1 => (x, y + 1, z),
        2 => (x, y, z - 1),
        3 => (x, y, z + 1),
        4 => (x - 1, y, z),
        5 => (x + 1, y, z),
        _ => (x, y, z),
    }
}

/// After a creative player placed `stack`'s block at (x, y, z): the stack's `BlockEntityTag` goes onto the new block entity (its own `id` and
/// position kept). False when nothing was applied: no tag, no block entity there, a block the item does not place, a command block for a player
/// who is no operator (`op`), or data the block entity does not read.
pub fn apply_placed(world: &mut World, x: i32, y: i32, z: i32, stack: &ItemStack, op: bool) -> bool {
    let Some(tag) = tag_of(stack) else { return false };
    let block = world.get_block(x, y, z);
    if item_of_block(block).is_none() || !item_places(stack.id, block) || (block == 137 && !op) {
        return false;
    }
    let Some(be) = world.get_block_entity(x, y, z) else { return false };
    let mut merged = be.write_nbt(x, y, z);
    for (k, v) in tag.iter() {
        let key = k.to_string();
        if !matches!(key.as_str(), "id" | "x" | "y" | "z") {
            merged.put(k.clone(), v.clone());
        }
    }
    // (a tag a creative client wrote itself may hold anything: a read that fails or panics leaves the new block entity as it was)
    let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::chunk::block_entity_from_nbt(&merged)));
    let Ok(Some((mut new, ..))) = read else { return false };
    // (a skull keeps the rotation the placement gave it)
    if let (BlockEntity::Skull { rotation, .. }, Some(BlockEntity::Skull { rotation: old, .. })) = (&mut new, world.get_block_entity(x, y, z)) {
        *rotation = *old;
    }
    world.set_block_entity(x, y, z, new);
    world.notify_block_changed(x, y, z);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world() -> World {
        let mut w = crate::server::start_flat(42, "", false).world;
        for cx in -1..=1 {
            for cz in -1..=1 {
                w.load_chunk(cx, cz);
            }
        }
        w.backports = mc_backports::Backports::all();
        w
    }

    fn place(w: &mut World, x: i32, y: i32, z: i32, block: i32) {
        w.set_block_with_metadata(x, y, z, block, 0, 3);
    }

    #[test]
    fn a_chest_with_items_keeps_them_through_the_item_and_a_placement() {
        let mut w = world();
        place(&mut w, 0, 100, 0, 54);
        w.chest_set_item(0, 100, 0, 3, ItemStack::new(264, 12, 0));
        w.chest_set_item(0, 100, 0, 26, ItemStack::new(1, 64, 0));
        let mut s = ItemStack::new(54, 1, 0);
        assert!(attach(&mut w, 0, 100, 0, &mut s));
        let tag = tag_of(&s).expect("the data");
        assert!(!tag.contains("id") && !tag.contains("x") && !tag.contains("y") && !tag.contains("z"));
        assert!(tag.get_list("Items").is_some_and(|l| l.elements.len() == 2));
        let lore = s.nbt.as_ref().unwrap().get_compound("display").and_then(|d| d.get_list("Lore")).expect("lore");
        assert_eq!(lore.elements.len(), 1);
        // placed somewhere else: the same stacks
        place(&mut w, 5, 100, 5, 54);
        assert!(apply_placed(&mut w, 5, 100, 5, &s, false));
        match w.get_block_entity(5, 100, 5) {
            Some(BlockEntity::Chest(c)) => {
                assert_eq!(c.inventory[3].as_ref().map(|i| (i.id, i.size)), Some((264, 12)));
                assert_eq!(c.inventory[26].as_ref().map(|i| (i.id, i.size)), Some((1, 64)));
                assert_eq!(c.inventory.iter().flatten().count(), 2);
            }
            other => panic!("a chest: {other:?}"),
        }
    }

    #[test]
    fn signs_spawners_notes_and_skulls_round_trip() {
        let mut w = world();
        place(&mut w, 0, 100, 0, 63);
        if let Some(BlockEntity::Sign { lines, .. }) = w.get_block_entity(0, 100, 0) {
            lines[1] = JString::from("hello");
        }
        let mut s = ItemStack::new(323, 1, 0);
        assert!(attach(&mut w, 0, 100, 0, &mut s));
        place(&mut w, 2, 100, 0, 68);
        assert!(apply_placed(&mut w, 2, 100, 0, &s, false));
        assert!(matches!(w.get_block_entity(2, 100, 0), Some(BlockEntity::Sign { lines, .. }) if lines[1].to_string() == "hello"));

        place(&mut w, 0, 100, 4, 52);
        if let Some(BlockEntity::MobSpawner(sp)) = w.get_block_entity(0, 100, 4) {
            sp.entity_type = "Creeper".into();
        }
        let mut s = ItemStack::new(52, 1, 0);
        assert!(attach(&mut w, 0, 100, 4, &mut s));
        place(&mut w, 6, 100, 4, 52);
        assert!(apply_placed(&mut w, 6, 100, 4, &s, false), "a spawner is not held back");
        assert!(matches!(w.get_block_entity(6, 100, 4), Some(BlockEntity::MobSpawner(sp)) if sp.entity_type == "Creeper"));

        place(&mut w, 0, 100, 8, 25);
        if let Some(BlockEntity::Note { note, .. }) = w.get_block_entity(0, 100, 8) {
            *note = 17;
        }
        let mut s = ItemStack::new(25, 1, 0);
        assert!(attach(&mut w, 0, 100, 8, &mut s));
        place(&mut w, 3, 100, 8, 25);
        assert!(apply_placed(&mut w, 3, 100, 8, &s, false));
        assert!(matches!(w.get_block_entity(3, 100, 8), Some(BlockEntity::Note { note: 17, .. })));

        place(&mut w, 0, 100, 12, 144);
        if let Some(BlockEntity::Skull { skull_type, rotation, extra_type }) = w.get_block_entity(0, 100, 12) {
            *skull_type = 3;
            *rotation = 5;
            *extra_type = JString::from("Notch");
        }
        let mut s = ItemStack::new(397, 1, 3);
        assert!(attach(&mut w, 0, 100, 12, &mut s));
        assert_eq!(s.nbt.as_ref().unwrap().get_string("SkullOwner").map(|j| j.to_string()), Some("Notch".to_string()));
        place(&mut w, 3, 100, 12, 144);
        if let Some(BlockEntity::Skull { rotation, .. }) = w.get_block_entity(3, 100, 12) {
            *rotation = 9;
        }
        assert!(apply_placed(&mut w, 3, 100, 12, &s, false));
        assert!(matches!(w.get_block_entity(3, 100, 12), Some(BlockEntity::Skull { skull_type: 3, rotation: 9, .. })), "the owner and type travel, the rotation is the placement's");
    }

    #[test]
    fn a_command_block_needs_an_operator_and_other_refusals() {
        let mut w = world();
        place(&mut w, 0, 100, 0, 137);
        if let Some(BlockEntity::Command { command, .. }) = w.get_block_entity(0, 100, 0) {
            *command = JString::from("say hi");
        }
        let mut s = ItemStack::new(137, 1, 0);
        assert!(attach(&mut w, 0, 100, 0, &mut s));
        place(&mut w, 3, 100, 0, 137);
        assert!(!apply_placed(&mut w, 3, 100, 0, &s, false), "no operator: the placed command block stays empty");
        assert!(matches!(w.get_block_entity(3, 100, 0), Some(BlockEntity::Command { command, .. }) if command.0.is_empty()));
        assert!(apply_placed(&mut w, 3, 100, 0, &s, true));
        assert!(matches!(w.get_block_entity(3, 100, 0), Some(BlockEntity::Command { command, .. }) if command.to_string() == "say hi"));
        // a stack that is not the block's item, a block with no entity, an unloaded cell, an ender chest
        let mut other = ItemStack::new(4, 1, 0);
        assert!(!attach(&mut w, 0, 100, 0, &mut other));
        assert!(other.nbt.is_none());
        place(&mut w, 0, 100, 6, 1);
        let mut plain = ItemStack::new(1, 1, 0);
        assert!(!attach(&mut w, 0, 100, 6, &mut plain));
        place(&mut w, 0, 100, 9, 130);
        let mut ender = ItemStack::new(130, 1, 0);
        assert!(!attach(&mut w, 0, 100, 9, &mut ender), "an ender chest holds nothing a stack could carry");
        // data on a stack that does not match the block placed: refused
        let mut chest = ItemStack::new(54, 1, 0);
        place(&mut w, 8, 100, 8, 54);
        w.chest_set_item(8, 100, 8, 0, ItemStack::new(1, 1, 0));
        assert!(attach(&mut w, 8, 100, 8, &mut chest));
        place(&mut w, 10, 100, 8, 63);
        assert!(!apply_placed(&mut w, 10, 100, 8, &chest, true), "a chest's data does not go onto a sign");
        // an empty chest keeps its (empty) item list and the marker
        place(&mut w, 12, 100, 12, 54);
        let mut empty = ItemStack::new(54, 1, 0);
        assert!(attach(&mut w, 12, 100, 12, &mut empty));
        assert!(tag_of(&empty).is_some());
    }

    #[test]
    fn data_over_the_limit_is_not_attached_and_broken_data_is_survived() {
        let mut w = world();
        place(&mut w, 0, 100, 0, 54);
        // 27 stacks each with a long custom name: far beyond what a stack should carry
        for slot in 0..27 {
            let mut st = ItemStack::new(276, 1, 0);
            let mut tag = NbtCompound::new();
            let mut display = NbtCompound::new();
            display.put("Name", Nbt::String(JString::from("x".repeat(2000).as_str())));
            tag.put("display", Nbt::Compound(display));
            st.nbt = Some(tag);
            w.chest_set_item(0, 100, 0, slot, st);
        }
        let mut s = ItemStack::new(54, 1, 0);
        assert!(!attach(&mut w, 0, 100, 0, &mut s), "{} bytes are too many", MAX_BYTES);
        assert!(s.nbt.is_none());
        // a hand-made tag with the wrong types does not panic
        place(&mut w, 4, 100, 0, 54);
        let mut bad = ItemStack::new(54, 1, 0);
        let mut tag = NbtCompound::new();
        let mut inner = NbtCompound::new();
        inner.put("Items", Nbt::String(JString::from("not a list")));
        tag.put(TAG_KEY, Nbt::Compound(inner));
        bad.nbt = Some(tag);
        assert!(!apply_placed(&mut w, 4, 100, 0, &bad, true));
        assert!(matches!(w.get_block_entity(4, 100, 0), Some(BlockEntity::Chest(_))));
    }

    #[test]
    fn the_placed_cell_follows_the_click() {
        let mut w = world();
        place(&mut w, 0, 100, 0, 1);
        assert_eq!(placed_at(&mut w, 0, 100, 0, 1), (0, 101, 0));
        assert_eq!(placed_at(&mut w, 0, 100, 0, 4), (-1, 100, 0));
        place(&mut w, 2, 100, 0, 31);
        assert_eq!(placed_at(&mut w, 2, 100, 0, 1), (2, 100, 0), "tall grass is replaced");
    }
}
