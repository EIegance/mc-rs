//! The middle click, `Minecraft.doPick()` (key binding `pickItemKey`): what the crosshair is on becomes the held item.
//!
//! `getPickItem` and `getPickItemMetadata` of every block class that overrides them (read from the decompiled classes: the
//! default is the block's own id and `getDropItemMetadata(metadata)`), the entity cases (creative only), and
//! `PlayerInventory.selectSlot` / `creativePickItem`. In survival 1.6.4 only moves the selection to a hotbar slot that
//! already holds the item (`selectSlot` with `creative` false); in creative a missing item is put into the selected slot (an
//! empty hotbar slot first), swapping a stack that is in the inventory.

use mc_core::entity::{Entity, HangingKind, MobKind};
use mc_core::inventory::PlayerInventory;
use mc_core::item::ItemStack;

/// What `doPick` found: `selectSlot(id, damage, custom, creative)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pick {
    pub id: i32,
    pub damage: i32,
    /// `Item.BY_ID[id].hasCustomData()` (`var4`): the slot is looked up by id and damage.
    pub custom: bool,
}

/// `Item.hasCustomData()` of a registered item; an unregistered one is vanilla's `NullPointerException`.
fn custom_data(id: i32) -> bool {
    mc_core::item::by_id(id).unwrap_or_else(|| panic!("NullPointerException: Item.BY_ID[{id}] in doPick")).has_custom_data
}

/// `FlowerPotBlock.getPlant(metadata)`: the item (id, damage) in the pot, None for an empty pot.
fn pot_plant(meta: i32) -> Option<(i32, i32)> {
    Some(match meta {
        1 => (38, 0),
        2 => (37, 0),
        3 => (6, 0),
        4 => (6, 1),
        5 => (6, 2),
        6 => (6, 3),
        7 => (40, 0),
        8 => (39, 0),
        9 => (81, 0),
        10 => (32, 0),
        11 => (31, 2),
        _ => return None,
    })
}

/// `Block.getPickItem(world, x, y, z)` of block `id` with `meta` at the clicked cell (0: not pickable).
pub fn pick_item(id: i32, meta: i32) -> i32 {
    match id {
        26 => 355,                                // BedBlock: Item.BED
        34 => if meta & 8 != 0 { 29 } else { 33 }, // PistonHeadBlock: sticky or plain piston
        36 | 52 | 90 | 119 | 122 => 0,           // moving piston, spawner, portal, end portal, dragon egg
        43 => 44,                                 // SlabBlock: a double slab is picked as the single one
        44 => 44,
        125 => 126,
        126 => 126,
        55 => 331,                                // redstone wire: Item.REDSTONE
        59 => 295,                                // WheatBlock.getSeedItem
        141 => 391,                               // CarrotsBlock
        142 => 392,                               // PotatoesBlock
        60 => 3,                                  // farmland: dirt
        61 | 62 => 61,                            // furnace: the unlit one
        63 | 68 => 323,                           // signs
        64 => 324,                                // DoorBlock: wooden / iron by material
        71 => 330,
        75 | 76 => 76,                            // redstone torch: the lit one
        83 => 338,                                // sugar cane: Item.REEDS
        92 => 354,                                // cake
        93 | 94 => 356,                           // repeater
        99 => 39,                                 // MushroomBlock: BROWN_MUSHROOM.id + variant
        100 => 40,
        104 => 361,                               // StemBlock: pumpkin / melon seeds
        105 => 362,
        115 => 372,                               // nether wart
        117 => 379,                               // brewing stand
        118 => 380,                               // cauldron
        123 | 124 => 123,                         // redstone lamp: the unlit one
        127 => 351,                               // CocoaBlock: Item.DYE
        132 => 287,                               // tripwire: string
        140 => pot_plant(meta).map_or(390, |p| p.0), // FlowerPotBlock: the plant, else the pot
        144 => 397,                               // SkullBlock: Item.SKULL
        149 | 150 => 404,                         // comparator
        _ => id,
    }
}

/// `Block.hasPickItemMetadata()`: only the flower pot.
fn has_pick_item_metadata(id: i32) -> bool {
    id == 140
}

/// `Block.getDropItemMetadata(metadata)` of block class `id`.
fn drop_item_metadata(id: i32, meta: i32) -> i32 {
    match id {
        5 | 24 | 35 | 98 | 139 | 144 | 159 | 171 => meta, // planks, sandstone, wool, stone bricks, walls, skulls, stained clay, carpet
        6 | 17 | 18 | 170 => meta & 3,                    // saplings, logs, leaves, hay
        21 => 4,                                          // OreBlock: lapis ore gives lapis damage (the other ores 0)
        43 | 44 | 125 | 126 => meta & 7,                  // slabs
        145 => meta >> 2,                                 // anvil
        155 => if meta != 3 && meta != 4 { meta } else { 2 }, // quartz block
        _ => 0,
    }
}

/// `Block.BY_ID[id].getPickItemMetadata(world, x, y, z)` for the cell whose metadata is `meta`; `skull_type` is the skull block
/// entity's type there (read only for a skull).
fn pick_item_metadata(id: i32, meta: i32, skull_type: impl FnOnce() -> Option<i32>) -> i32 {
    match id {
        127 => 3,
        // FlowerPotBlock: the plant's metadata, `Item.FLOWER_POT.id` (390) for an empty pot
        140 => pot_plant(meta).map_or(390, |p| p.1),
        144 => skull_type().unwrap_or_else(|| drop_item_metadata(id, meta)),
        // SlabBlock: `super.getPickItemMetadata & 7`
        43 | 44 | 125 | 126 => drop_item_metadata(id, meta) & 7,
        // TallPlantBlock, InfestedBlock: the cell's metadata as it is
        31 | 97 => meta,
        _ => drop_item_metadata(id, meta),
    }
}

/// `doPick`'s block case. `block` and `meta` are the cell under the crosshair; None: nothing is picked (air, an unregistered
/// block, a block with no pick item).
pub fn block_pick(block: i32, meta: i32, skull_type: impl FnOnce() -> Option<i32>) -> Option<Pick> {
    mc_core::block::by_id(block)?;
    let item = pick_item(block, meta);
    if item == 0 {
        return None;
    }
    let custom = custom_data(item);
    // `var2 < 256 && !Block.BY_ID[var8.id].hasPickItemMetadata() ? var2 : var8.id`: the class that answers the metadata
    let class = if item < 256 && !has_pick_item_metadata(block) { item } else { block };
    Some(Pick { id: item, damage: pick_item_metadata(class, meta, skull_type), custom })
}

/// The entity id `Entities.getId(entity)` of a mob with a spawn egg (`SPAWN_EGG_DATA`), None for the others.
fn egg_entity_id(e: &Entity) -> Option<i32> {
    Some(match e {
        Entity::Bat(_) => 65,
        Entity::PathMob(m) => match m.kind {
            MobKind::Creeper => 50,
            MobKind::Skeleton => 51,
            MobKind::Spider => 52,
            MobKind::Zombie => 54,
            MobKind::Slime => 55,
            MobKind::Ghast => 56,
            MobKind::ZombiePigman => 57,
            MobKind::Enderman => 58,
            MobKind::CaveSpider => 59,
            MobKind::Silverfish => 60,
            MobKind::Blaze => 61,
            MobKind::MagmaCube => 62,
            MobKind::Witch => 66,
            MobKind::Pig => 90,
            MobKind::Sheep => 91,
            MobKind::Cow => 92,
            MobKind::Chicken => 93,
            MobKind::Squid => 94,
            MobKind::Wolf => 95,
            MobKind::MushroomCow => 96,
            MobKind::Ocelot => 98,
            MobKind::Horse => 100,
            MobKind::Villager => 120,
            // registered without an egg: `SPAWN_EGG_DATA` has no entry
            MobKind::IronGolem | MobKind::SnowGolem | MobKind::EnderDragon | MobKind::Wither => return None,
        },
        _ => return None,
    })
}

/// `doPick`'s entity case (creative only; the caller checks): painting, lead knot, item frame (the item inside it, else the
/// frame), minecarts, boat, and a mob with a spawn egg.
pub fn entity_pick(e: &Entity) -> Option<Pick> {
    let plain = |id: i32| Some(Pick { id, damage: 0, custom: custom_data(id) });
    match e {
        Entity::Hanging(h) => match &h.kind {
            HangingKind::Painting { .. } => plain(321),
            HangingKind::LeashKnot => plain(420),
            HangingKind::ItemFrame { item: None, .. } => plain(389),
            // the displayed stack: `var4 = true` whatever the item says
            HangingKind::ItemFrame { item: Some(s), .. } => Some(Pick { id: s.id, damage: s.metadata, custom: true }),
        },
        Entity::Minecart(m) => plain(match m.variant {
            2 => 343,
            1 => 342,
            3 => 407,
            5 => 408,
            _ => 328,
        }),
        Entity::Boat(_) => plain(333),
        other => egg_entity_id(other).map(|id| Pick { id: 383, damage: id, custom: true }),
    }
}

impl Pick {
    /// `PlayerInventory.selectSlot(id, damage, custom, creative)`: moves the selection (`selected`) to the first slot that holds
    /// the item if that is a hotbar slot; otherwise, in creative, makes the item (see [`creative_pick_item`]). `prev` is the stack
    /// the hand held (`prevSelectedItem`).
    pub fn select_slot(&self, inv: &mut PlayerInventory, selected: &mut usize, creative: bool) {
        let prev = inv.items[*selected].clone();
        let found = if self.custom { slot_with(inv, self.id, Some(self.damage)) } else { slot_with(inv, self.id, None) };
        if let Some(s) = found.filter(|s| *s < 9) {
            *selected = s;
        } else if creative && self.id > 0 {
            let empty = inv.empty_slot();
            if (0..9).contains(&empty) {
                *selected = empty as usize;
            }
            creative_pick_item(inv, *selected, prev, self.id, self.damage);
        }
    }
}

/// `getSlot(item)` / `getSlot(item, metadata)`: the first of the 36 slots holding the item (and the damage).
fn slot_with(inv: &PlayerInventory, id: i32, damage: Option<i32>) -> Option<usize> {
    inv.items.iter().position(|s| s.as_ref().is_some_and(|s| s.id == id && damage.is_none_or(|d| s.metadata == d)))
}

/// `PlayerInventory.creativePickItem(item, metadata)`: unless the hand holds an unenchanted tool that is still where it was, the
/// item comes from where it is in the inventory (the slot it was in gets the old selected stack) or is made with a count of 1.
fn creative_pick_item(inv: &mut PlayerInventory, selected: usize, prev: Option<ItemStack>, id: i32, damage: i32) {
    if mc_core::item::by_id(id).is_none() {
        // (`Item.BY_ID[item]` null: vanilla returns at `if (item != null)`)
        return;
    }
    if let Some(p) = prev.as_ref() {
        if mc_core::enchant::is_enchantable(p) && slot_with(inv, p.id, Some(p.metadata)) == Some(selected) {
            return;
        }
    }
    match slot_with(inv, id, Some(damage)) {
        Some(from) => {
            let size = inv.items[from].as_ref().map_or(1, |s| s.size);
            let old = inv.items[selected].take();
            inv.items[from] = old;
            inv.items[selected] = Some(ItemStack::new(id, size, damage));
        }
        None => inv.items[selected] = Some(ItemStack::new(id, 1, damage)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(block: i32, meta: i32) -> Option<(i32, i32, bool)> {
        block_pick(block, meta, || None).map(|p| (p.id, p.damage, p.custom))
    }

    #[test]
    fn plain_blocks_pick_themselves() {
        assert_eq!(pick(1, 0), Some((1, 0, false)));
        assert_eq!(pick(4, 0), Some((4, 0, false)));
        assert_eq!(pick(0, 0), None, "air");
    }

    #[test]
    fn variants_keep_their_damage() {
        assert_eq!(pick(35, 5), Some((35, 5, true)), "wool");
        assert_eq!(pick(5, 2), Some((5, 2, true)), "planks");
        assert_eq!(pick(17, 0b0110), Some((17, 2, true)), "a log facing along z: the wood type only");
        assert_eq!(pick(18, 0b1101), Some((18, 1, true)), "leaves without the decay bits");
        assert_eq!(pick(145, 9), Some((145, 2, true)), "an anvil: the damage level");
        assert_eq!(pick(155, 4), Some((155, 2, true)), "a rotated pillar is the pillar item");
        assert_eq!(pick(31, 2), Some((31, 2, true)), "tall grass: the cell's metadata");
        assert_eq!(pick(97, 1), Some((97, 1, true)), "a silverfish block");
    }

    #[test]
    fn lapis_ore_gives_the_lapis_damage() {
        // OreBlock.getDropItemMetadata is 4 for lapis ore: vanilla picks an ore block with damage 4
        assert_eq!(pick(21, 0), Some((21, 4, false)));
        assert_eq!(pick(14, 0), Some((14, 0, false)));
    }

    #[test]
    fn blocks_that_are_another_item() {
        assert_eq!(pick(26, 3).map(|p| p.0), Some(355), "bed");
        assert_eq!(pick(59, 7).map(|p| p.0), Some(295), "wheat -> seeds");
        assert_eq!(pick(71, 0).map(|p| p.0), Some(330), "iron door");
        assert_eq!(pick(64, 0).map(|p| p.0), Some(324), "wooden door");
        assert_eq!(pick(62, 2), Some((61, 0, false)), "a lit furnace is a furnace");
        assert_eq!(pick(75, 0).map(|p| p.0), Some(76), "an unlit redstone torch is the lit item");
        assert_eq!(pick(60, 7), Some((3, 0, false)), "farmland -> dirt");
        assert_eq!(pick(99, 14).map(|p| p.0), Some(39), "a huge brown mushroom block");
        assert_eq!(pick(100, 14).map(|p| p.0), Some(40));
        assert_eq!(pick(34, 8).map(|p| p.0), Some(29), "a sticky piston's head");
        assert_eq!(pick(34, 0).map(|p| p.0), Some(33));
        assert_eq!(pick(127, 5), Some((351, 3, true)), "cocoa -> brown dye");
        assert_eq!(pick(104, 3).map(|p| p.0), Some(361));
        assert_eq!(pick(105, 3).map(|p| p.0), Some(362));
    }

    /// Every registered block answers for every metadata (the pick item is a registered item, as vanilla's `Item.BY_ID[...]` read needs).
    #[test]
    fn every_block_has_a_pick_answer() {
        for b in mc_core::block::all() {
            for meta in 0..16 {
                if let Some(p) = block_pick(b.id, meta, || Some(0)) {
                    assert!(mc_core::item::by_id(p.id).is_some(), "block {} meta {meta} -> item {}", b.id, p.id);
                }
            }
        }
    }

    #[test]
    fn slabs() {
        assert_eq!(pick(43, 2), Some((44, 2, true)), "a double stone slab -> the single slab");
        assert_eq!(pick(44, 11), Some((44, 3, true)), "the upper-half bit is dropped");
        assert_eq!(pick(125, 1), Some((126, 1, true)));
    }

    #[test]
    fn unpickable_blocks() {
        for id in [36, 52, 90, 119, 122] {
            assert_eq!(pick(id, 0), None, "block {id}");
        }
    }

    #[test]
    fn the_flower_pot_is_its_plant() {
        assert_eq!(pick(140, 0), Some((390, 390, false)), "an empty pot: the pot item with the pot id as its damage (vanilla)");
        assert_eq!(pick(140, 1).map(|p| (p.0, p.1)), Some((38, 0)));
        assert_eq!(pick(140, 5).map(|p| (p.0, p.1)), Some((6, 2)));
        assert_eq!(pick(140, 11).map(|p| (p.0, p.1)), Some((31, 2)));
    }

    #[test]
    fn the_skull_reads_its_block_entity() {
        assert_eq!(block_pick(144, 1, || Some(3)).map(|p| (p.id, p.damage)), Some((397, 3)));
        assert_eq!(block_pick(144, 1, || None).map(|p| (p.id, p.damage)), Some((397, 1)));
    }

    fn inv_with(items: &[(usize, i32, i32, i32)]) -> PlayerInventory {
        let mut inv = PlayerInventory::default();
        for &(slot, id, size, damage) in items {
            inv.items[slot] = Some(ItemStack::new(id, size, damage));
        }
        inv
    }

    #[test]
    fn survival_only_moves_to_a_hotbar_slot_that_has_it() {
        let mut inv = inv_with(&[(3, 4, 10, 0), (20, 1, 5, 0)]);
        let mut sel = 0;
        Pick { id: 4, damage: 0, custom: false }.select_slot(&mut inv, &mut sel, false);
        assert_eq!(sel, 3);
        let mut sel = 0;
        Pick { id: 1, damage: 0, custom: false }.select_slot(&mut inv, &mut sel, false);
        assert_eq!(sel, 0, "in the main inventory: nothing happens");
        Pick { id: 2, damage: 0, custom: false }.select_slot(&mut inv, &mut sel, false);
        assert_eq!(sel, 0);
        assert!(inv.items[0].is_none(), "survival makes nothing");
    }

    #[test]
    fn creative_makes_the_item_in_the_first_empty_hotbar_slot() {
        let mut inv = inv_with(&[(0, 4, 10, 0), (1, 5, 3, 0)]);
        let mut sel = 0;
        Pick { id: 2, damage: 0, custom: false }.select_slot(&mut inv, &mut sel, true);
        assert_eq!(sel, 2);
        assert_eq!(inv.items[2].as_ref().map(|s| (s.id, s.size, s.metadata)), Some((2, 1, 0)));
    }

    #[test]
    fn creative_with_a_full_hotbar_replaces_the_selected_slot() {
        let mut inv = inv_with(&(0..9).map(|i| (i, 4, 1, 0)).collect::<Vec<_>>());
        let mut sel = 4;
        Pick { id: 2, damage: 0, custom: false }.select_slot(&mut inv, &mut sel, true);
        assert_eq!(sel, 4);
        assert_eq!(inv.items[4].as_ref().map(|s| s.id), Some(2));
    }

    #[test]
    fn creative_swaps_a_stack_from_the_main_inventory() {
        let mut inv = inv_with(&(0..9).map(|i| (i, 4, 1, 0)).collect::<Vec<_>>());
        inv.items[20] = Some(ItemStack::new(2, 33, 0));
        let mut sel = 4;
        Pick { id: 2, damage: 0, custom: false }.select_slot(&mut inv, &mut sel, true);
        assert_eq!(inv.items[4].as_ref().map(|s| (s.id, s.size)), Some((2, 33)));
        assert_eq!(inv.items[20].as_ref().map(|s| (s.id, s.size)), Some((4, 1)), "the old selected stack takes its place");
    }

    #[test]
    fn creative_keeps_a_tool_in_hand() {
        // prevSelectedItem is an unenchanted tool still in the selected slot: nothing is made
        let mut inv = inv_with(&(0..9).map(|i| (i, 4, 1, 0)).collect::<Vec<_>>());
        inv.items[4] = Some(ItemStack::new(257, 1, 0));
        let mut sel = 4;
        Pick { id: 2, damage: 0, custom: false }.select_slot(&mut inv, &mut sel, true);
        assert_eq!(inv.items[4].as_ref().map(|s| s.id), Some(257));
    }

    #[test]
    fn variants_are_looked_up_by_damage() {
        let mut inv = inv_with(&[(0, 35, 4, 1)]);
        let mut sel = 5;
        Pick { id: 35, damage: 1, custom: true }.select_slot(&mut inv, &mut sel, false);
        assert_eq!(sel, 0);
        let mut sel = 5;
        Pick { id: 35, damage: 2, custom: true }.select_slot(&mut inv, &mut sel, false);
        assert_eq!(sel, 5, "another colour is another item");
    }
}
