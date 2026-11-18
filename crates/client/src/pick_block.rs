//! The middle click, `Minecraft.doPick()` (key binding `pickItemKey`): what the crosshair is on becomes the held item.
//!
//! `getPickItem` and `getPickItemMetadata` of every block class that overrides them (read from the decompiled classes: the
//! default is the block's own id and `getDropItemMetadata(metadata)`), the entity cases (creative only), and
//! `PlayerInventory.selectSlot` / `creativePickItem`. In survival 1.6.4 only moves the selection to a hotbar slot that
//! already holds the item (`selectSlot` with `creative` false); in creative a missing item is put into the selected slot (an
//! empty hotbar slot first), swapping a stack that is in the inventory.

//!
//! `survival_pick_block` (QoL, not vanilla, ON by default): in survival and adventure a block whose item is in the main inventory
//! (slots 9-35) and in no hotbar slot is brought to the hotbar with one hotbar-swap click ([`Pick::survival_bring`], [`Pick::apply`]).
//! Client side only: the swap is `InventoryMenuClickSlot` mode 2 on window 0, so it works on vanilla servers.

use mc_core::entity::{Entity, HangingKind, MobKind};
use mc_core::inventory::PlayerInventory;
use mc_core::item::ItemStack;

use crate::player::SandboxPlayer;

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
        12 => (204, 0), // a wither rose (`bp_wither_rose`)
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
        205 => 151,                               // `bp_inverted_detector`: one block with a state in modern, so the pick is the normal detector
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
        201 | 202 => meta & 15,                           // `bp_stained_glass` and its pane: the colour is the item's damage
        6 | 17 | 18 | 170 => meta & 3,                    // saplings, logs, leaves, hay
        21 => 4,                                          // OreBlock: lapis ore gives lapis damage (the other ores 0)
        3 if meta == 1 && mc_core::bp_ext::render::is(mc_backports::Feature::CoarseDirt) => 1, // `bp_coarse_dirt`: coarse dirt is picked as itself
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
    mc_core::block::registered(block)?;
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
            // (CUSTOM-ART: the pick carries no tag, so a bare Custom Painting would be an empty canvas: nothing is picked)
            HangingKind::CustomPainting { .. } => None,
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

impl Pick {
    /// `survival_pick_block` (not vanilla): the stack comes from the main inventory when no hotbar slot holds it. The plan is the one
    /// hotbar-swap click `(from, to)`: the main slot `from` (9-35) swaps with hotbar slot `to`, and `to` is the one selected. `to` is the
    /// selected slot when it is empty, else the first empty hotbar slot, else the selected slot (its stack goes where `from` was).
    /// None when a hotbar slot holds the item (the selection does that) or no main slot does.
    pub fn survival_bring(&self, inv: &PlayerInventory, selected: usize) -> Option<(usize, usize)> {
        let damage = self.custom.then_some(self.damage);
        // (the first match of the 36 is a hotbar slot exactly when a hotbar slot holds the item: the hotbar comes first)
        if slot_with(inv, self.id, damage).is_some_and(|s| s < 9) {
            return None;
        }
        let from = best_main_slot(inv, self)?;
        let to = if inv.items[selected].is_none() {
            selected
        } else {
            (0..9).find(|&s| inv.items[s].is_none()).unwrap_or(selected)
        };
        Some((from, to))
    }

    /// `Minecraft.doPick`'s effect on the player after the pick: the survival bring when `survival_bring` is on (survival and adventure
    /// only; creative keeps vanilla's pick), else `select_slot`. The bring is one click through the menu (tracked, and sent in a server game);
    /// the selection then moves to the hotbar slot it went to. Creative also sends the stack it now holds (`addItemToCreativeMenu`).
    pub fn apply(&self, p: &mut SandboxPlayer, creative: bool, survival_bring: bool) {
        let mut selected = p.selected;
        let bring = if !creative && survival_bring { self.survival_bring(&p.inv, selected) } else { None };
        match bring {
            Some((from, to)) => {
                p.click_player_menu(from as i32, to as i32, 2);
                selected = to;
            }
            None => self.select_slot(&mut p.inv, &mut selected, creative),
        }
        p.select(selected);
        if creative {
            // `addItemToCreativeMenu(inventory.getItem(selectedSlot), slots.size() - 9 + selectedSlot)`: the packet in a server game
            let item = p.inv.items[selected].clone();
            p.creative_send(36 + selected as i32, item);
        }
    }
}

impl Pick {
    /// `bp_pick_nbt`, the creative Ctrl + pick of a block: a new stack of one goes to the selected hotbar slot when it is empty, else to the first
    /// empty hotbar slot, else over the selected one (a plain stack of the same item is not reused: the new one will carry the block's data). The
    /// slot is selected and the stack sent as a creative slot packet; the hotbar slot is returned for the `MCRS|Pick` message that follows.
    pub fn apply_with_data(&self, p: &mut SandboxPlayer) -> usize {
        let slot = if p.inv.items[p.selected].is_none() { p.selected } else { (0..9).find(|&s| p.inv.items[s].is_none()).unwrap_or(p.selected) };
        p.inv.items[slot] = Some(ItemStack::new(self.id, 1, self.damage));
        p.select(slot);
        let item = p.inv.items[slot].clone();
        p.creative_send(36 + slot as i32, item);
        slot
    }
}

/// The pick of a block that has data worth keeping even when `doPick` has no item for it (the spawner): the block's own item.
pub fn data_block_pick(block: i32) -> Option<Pick> {
    let item = mc_core::bp_ext::pick_nbt::item_of_block(block)?;
    Some(Pick { id: item, damage: 0, custom: custom_data(item) })
}

/// The main slot (9-35) of the stack `pick` asks for that is best to bring: a stack of the same damage first, then for a tool the most
/// durable (what it has left), else the largest stack. A tie keeps the first slot.
fn best_main_slot(inv: &PlayerInventory, pick: &Pick) -> Option<usize> {
    let mut best: Option<(usize, (bool, i32))> = None;
    for s in 9..36 {
        let Some(st) = inv.items[s].as_ref() else { continue };
        if st.id != pick.id || (pick.custom && st.metadata != pick.damage) {
            continue;
        }
        let durability = st.max_damage();
        let left = if durability > 0 { durability - st.metadata } else { st.size };
        let key = (st.metadata == pick.damage, left);
        if best.is_none_or(|(_, k)| key > k) {
            best = Some((s, key));
        }
    }
    best.map(|(s, _)| s)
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
    fn stained_glass_and_panes_pick_their_colour() {
        for id in [201, 202] {
            for colour in 0..16 {
                assert_eq!(pick(id, colour), Some((id, colour, true)), "block {id} colour {colour}");
            }
        }
        // the other backport blocks have no variant in their metadata: the plain item
        for id in [200, 203, 204] {
            assert_eq!(pick(id, 3), Some((id, 0, mc_core::item::by_id(id).unwrap().has_custom_data)), "{id}");
        }
        assert_eq!(pick(205, 0).map(|p| p.0), Some(151));
        // survival: a main-inventory stack of the right colour is the one brought, not the white one
        let mut inv = PlayerInventory::default();
        inv.items[10] = Some(ItemStack::new(201, 5, 0));
        inv.items[20] = Some(ItemStack::new(201, 5, 11));
        let p = block_pick(201, 11, || None).unwrap();
        assert_eq!(p.survival_bring(&inv, 0), Some((20, 0)));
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

    #[test]
    fn a_ctrl_pick_makes_a_fresh_stack_in_an_empty_hotbar_slot() {
        let mut p = SandboxPlayer::new();
        p.inv = PlayerInventory::default();
        p.net = true;
        p.creative = true;
        p.inv.items[0] = Some(ItemStack::new(54, 5, 0));
        p.inv.items[1] = Some(ItemStack::new(4, 64, 0));
        p.select(0);
        let slot = Pick { id: 54, damage: 0, custom: false }.apply_with_data(&mut p);
        assert_eq!(slot, 2, "the first empty slot, the plain chests stay");
        assert_eq!(p.selected, 2);
        assert_eq!(p.inv.items[0].as_ref().map(|s| s.size), Some(5));
        assert_eq!(p.inv.items[2].as_ref().map(|s| (s.id, s.size)), Some((54, 1)));
        assert!(matches!(p.net_out.last(), Some(crate::player::NetOut::Creative { slot: 38, .. })));
        // a full hotbar: over the selected slot
        for s in 0..9 {
            p.inv.items[s] = Some(ItemStack::new(4, 1, 0));
        }
        p.select(6);
        assert_eq!(Pick { id: 52, damage: 0, custom: false }.apply_with_data(&mut p), 6);
        assert_eq!(p.inv.items[6].as_ref().map(|s| s.id), Some(52));
    }

    #[test]
    fn data_blocks_name_their_item() {
        assert_eq!(data_block_pick(52).map(|p| p.id), Some(52), "the spawner has no doPick item, but a data pick");
        assert_eq!(data_block_pick(62).map(|p| p.id), Some(61));
        assert_eq!(data_block_pick(63).map(|p| p.id), Some(323));
        assert_eq!(data_block_pick(1), None);
        assert_eq!(data_block_pick(130), None, "an ender chest keeps nothing");
        // what doPick gives for a block is what the server accepts for its data
        for b in mc_core::block::all() {
            if let (Some(d), Some(p)) = (data_block_pick(b.id), block_pick(b.id, 0, || Some(0))) {
                assert_eq!(d.id, p.id, "block {}", b.id);
            }
        }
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

    fn stone() -> Pick {
        Pick { id: 1, damage: 0, custom: false }
    }

    #[test]
    fn a_hotbar_stack_is_left_to_the_selection() {
        let inv = inv_with(&[(3, 1, 4, 0), (20, 1, 64, 0)]);
        assert_eq!(stone().survival_bring(&inv, 0), None);
    }

    #[test]
    fn nothing_comes_when_no_main_slot_holds_the_item() {
        let inv = inv_with(&[(20, 4, 64, 0)]);
        assert_eq!(stone().survival_bring(&inv, 0), None);
    }

    #[test]
    fn the_main_stack_goes_into_the_empty_selected_slot() {
        let inv = inv_with(&[(20, 1, 64, 0)]);
        assert_eq!(stone().survival_bring(&inv, 6), Some((20, 6)));
    }

    #[test]
    fn with_the_selected_slot_taken_the_first_empty_hotbar_slot_gets_it() {
        let inv = inv_with(&[(20, 1, 64, 0), (0, 4, 1, 0), (1, 4, 1, 0), (3, 4, 1, 0)]);
        assert_eq!(stone().survival_bring(&inv, 1), Some((20, 2)), "slot 2 is the first empty one");
    }

    #[test]
    fn a_full_hotbar_swaps_with_the_selected_slot() {
        let mut inv = inv_with(&(0..9).map(|i| (i, 4, 1, 0)).collect::<Vec<_>>());
        inv.items[30] = Some(ItemStack::new(1, 64, 0));
        assert_eq!(stone().survival_bring(&inv, 4), Some((30, 4)));
    }

    #[test]
    fn among_plain_stacks_the_largest_comes() {
        let inv = inv_with(&[(10, 1, 5, 0), (25, 1, 40, 0), (30, 1, 12, 0)]);
        assert_eq!(stone().survival_bring(&inv, 0), Some((25, 0)));
    }

    #[test]
    fn a_stack_of_the_same_damage_beats_a_bigger_one() {
        let inv = inv_with(&[(10, 35, 60, 2), (25, 35, 3, 1)]);
        assert_eq!(Pick { id: 35, damage: 1, custom: true }.survival_bring(&inv, 0), Some((25, 0)));
    }

    #[test]
    fn another_colour_is_not_brought() {
        let inv = inv_with(&[(10, 35, 60, 2)]);
        assert_eq!(Pick { id: 35, damage: 1, custom: true }.survival_bring(&inv, 0), None);
    }

    #[test]
    fn a_tool_brings_the_most_durable_one() {
        // 257 is an iron pickaxe: the one used less (damage 20) has more left than the one used 200 times
        assert!(ItemStack::new(257, 1, 0).max_damage() > 200);
        let inv = inv_with(&[(10, 257, 1, 200), (25, 257, 1, 20)]);
        assert_eq!(Pick { id: 257, damage: 0, custom: false }.survival_bring(&inv, 0), Some((25, 0)));
    }

    fn sandbox(net: bool) -> SandboxPlayer {
        let mut p = SandboxPlayer::new();
        p.inv = PlayerInventory::default();
        p.creative = false;
        p.net = net;
        p.net_out.clear();
        p.selected = 0;
        p
    }

    /// The clicks the player sent: (window, slot, click data, action).
    fn clicks(p: &SandboxPlayer) -> Vec<(i32, i32, i32, i32)> {
        p.net_out
            .iter()
            .filter_map(|o| match o {
                crate::player::NetOut::Click { window, slot, click_data, action, .. } => Some((*window, *slot, *click_data, *action)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_bring_is_one_hotbar_swap_click_and_selects_the_slot() {
        let mut p = sandbox(true);
        p.inv.items[20] = Some(ItemStack::new(1, 64, 0));
        p.selected = 4;
        stone().apply(&mut p, false, true);
        assert_eq!(p.selected, 4);
        assert_eq!(p.inv.items[4].as_ref().map(|s| (s.id, s.size)), Some((1, 64)));
        assert!(p.inv.items[20].is_none());
        assert_eq!(clicks(&p), [(0, 20, 4, 2)], "window 0, the main slot, the hotbar index, mode 2");
    }

    #[test]
    fn with_the_setting_off_survival_is_vanilla() {
        let mut p = sandbox(true);
        p.inv.items[20] = Some(ItemStack::new(1, 64, 0));
        stone().apply(&mut p, false, false);
        assert_eq!(p.selected, 0);
        assert!(p.inv.items[20].is_some(), "nothing moves");
        assert!(p.net_out.is_empty());
    }

    #[test]
    fn creative_keeps_its_own_pick() {
        let mut p = sandbox(true);
        p.creative = true;
        p.inv.items[20] = Some(ItemStack::new(1, 64, 0));
        stone().apply(&mut p, true, true);
        assert_eq!(p.inv.items[0].as_ref().map(|s| (s.id, s.size)), Some((1, 64)), "creative takes the stack into the empty slot");
        assert!(clicks(&p).is_empty(), "no survival click in creative");
    }

    /// The same packets the client sends, received by a `mc_server::Server` (the integrated server's game logic) with the player in
    /// survival and stone in main slot 20. `on` is the setting; the held slot 4 is selected first, as the client's tick sends it.
    fn live_pick(on: bool) -> (mc_server::Server, usize, u64) {
        use mc_core::biome_layer::WorldGeneratorType;
        use mc_core::entity::Entity;
        use mc_net::packets_gen::{InventoryMenuClickSlot, SelectSlot};
        let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
        let mut world = started.world;
        world.spawn_animals = false;
        world.do_mob_spawning = false;
        let mut server = mc_server::Server::new(world, 3, 20, 16);
        let idx = server.login("picker");
        let eid = server.net().players[idx].eid;
        match server.world.entity_map.get_mut(&eid) {
            Some(Entity::Player(p)) => p.inventory.items[20] = Some(ItemStack::new(1, 64, 0)),
            _ => panic!("the player"),
        }
        let wire = |p: &dyn mc_net::Packet| {
            let mut o = mc_net::Out::new();
            p.write(&mut o).expect("a packet");
            let mut v = vec![p.id()];
            v.extend_from_slice(&o.buf);
            v
        };
        let mut client = sandbox(true);
        client.inv.items[20] = Some(ItemStack::new(1, 64, 0));
        client.selected = 4;
        let t = server.net().ticks + 1;
        server.queue_incoming(idx, t, wire(&SelectSlot { slot: 4 }));
        stone().apply(&mut client, false, on);
        for o in std::mem::take(&mut client.net_out) {
            if let crate::player::NetOut::Click { window, slot, click_data, action, item, id } = o {
                let packet = InventoryMenuClickSlot {
                    menuId: window,
                    slot,
                    clickData: click_data,
                    interactionId: id,
                    item: item.as_ref().map(crate::net_client::entities::net_item),
                    action,
                };
                server.queue_incoming(idx, t, wire(&packet));
            }
        }
        // (the client's tick sends the selection it has after the pick: `update_slot`)
        server.queue_incoming(idx, t, wire(&SelectSlot { slot: client.selected as i32 }));
        server.tick();
        (server, idx, eid)
    }

    /// Live: a survival middle click on stone with stone in slot 20 puts the stone into the selected hotbar slot on the server, and the
    /// server has it selected. With the setting off nothing reaches the server but the selection.
    #[test]
    fn live_middle_click_on_stone_brings_it_to_the_selected_hotbar_slot() {
        use mc_core::entity::Entity;
        let (server, _, eid) = live_pick(true);
        let Some(Entity::Player(p)) = server.world.entity_map.get(&eid) else { panic!("the player") };
        assert_eq!(p.inventory.items[4].as_ref().map(|s| (s.id, s.size)), Some((1, 64)), "the stone is in the hotbar");
        assert!(p.inventory.items[20].is_none(), "and gone from slot 20");
        assert_eq!(p.selected_slot, 4, "and selected");
    }

    #[test]
    fn live_toggle_off_is_vanilla_and_the_stone_stays() {
        use mc_core::entity::Entity;
        let (server, _, eid) = live_pick(false);
        let Some(Entity::Player(p)) = server.world.entity_map.get(&eid) else { panic!("the player") };
        assert_eq!(p.inventory.items[20].as_ref().map(|s| (s.id, s.size)), Some((1, 64)), "the stone stays in slot 20");
        assert!(p.inventory.items[4].is_none());
        assert_eq!(p.selected_slot, 4);
    }
}
