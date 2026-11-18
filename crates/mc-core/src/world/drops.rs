//! `Block.dropItems(world, x, y, z, metadata, 1.0, 0)` and `dropItem`, bug-for-bug in their `World.random` draws:
//! the drop count (`getDropCount`), one `nextFloat` per count against the chance, the item (`getDropItem`), and three
//! `nextFloat` for the item entity's position. Item entities are not ported: drops are recorded in
//! [`World::dropped_items`]. Blocks whose drop rules are not ported panic.

// vanilla's chance tests are kept literally: `!(f > luck)` is not `f <= luck` for NaN
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::*;
use crate::item::ItemStack;

/// How a block drops (with fortune 0).
pub(super) enum Drop {
    /// `getBaseDropCount` = 0 (fire, vines, snow layers, ...): no draws at all.
    Nothing,
    /// One `item:damage` (`getBaseDropCount` = 1, a fixed `getDropItem`).
    Item(i32, i32),
    /// Tall grass: count `1 + nextInt(1)`, seeds if `nextInt(8) == 0`.
    TallGrass,
    /// A fixed count of 1 and no item (dead bush).
    NoItem,
    /// Crops (`WheatBlock`): the ripe item or the seed, then when ripe three `nextInt(15) <= metadata` seed rolls;
    /// potatoes add a `nextInt(50)` poisonous-potato roll.
    Crop { seed: i32, plant: i32, potato: bool },
    /// Flower pot: the pot, then its plant (no extra draws beyond the drops).
    FlowerPot,
    /// A fixed count of one item (snow block: 4 snowballs).
    Count(i32, i32),
    /// Cocoa (`CocoaBlock.dropItems`): no chance roll; one cocoa bean, three when ripe.
    Cocoa,
    /// Leaves (`LeavesBlock.dropItems`): a sapling with 1/20 (jungle 1/40), an apple with 1/200 (oak).
    Leaves,
    /// Stems (`StemBlock.dropItems`): the base drop (count 1, no item), then three `nextInt(15) <= metadata` seed rolls.
    Stem(i32),
    /// Nether wart (`NetherWartBlock.dropItems`): no chance roll; 1 wart, ripe (3) `2 + nextInt(3)`.
    Wart,
    /// Ores (`OreBlock`): the count is 1 (lapis `4 + nextInt(5)`, drawn first), each rolled against the chance; a
    /// drop that is not the block itself then draws the XP amount (`MathHelper.nextInt(random, min, max)`).
    Ore { item: i32, damage: i32, lapis: bool, xp: Option<(i32, i32)> },
    /// Slabs (`SlabBlock`): `count` of the single slab item (2 for a double slab), damage `metadata & 7`.
    Slab(i32, i32),
    /// Mob spawner: no item (count 0), then `15 + nextInt(15) + nextInt(15)` XP.
    Spawner,
    /// Melon: count `min(3 + nextInt(5) + nextInt(1), 9)` melon slices.
    Melon,
    /// Huge mushroom blocks: count `max(nextInt(10) - 7, 0)` of the mushroom item `item`.
    HugeMushroom(i32),
    /// Glowstone: count `2 + nextInt(3) + nextInt(1)` clamped to 1..4, dust.
    Glowstone,
    /// Redstone ore (`RedstoneOreBlock`): count `4 + nextInt(2) + nextInt(1)`, then `1 + nextInt(5)` XP.
    RedstoneOre,
    /// Gravel (`GravelBlock.getDropItem`): after the chance roll, flint with `nextInt(10) == 0`, else gravel.
    Gravel,
}

/// `Block.BY_ID[id].getDropItemMetadata(metadata)`: the damage of the item a block drops as itself (`Block`'s 0; anvils their wear, logs and hay
/// bales and saplings and leaves `& 3`, slabs `& 7`, the coloured blocks, planks, sandstone, stone bricks, walls and skulls the metadata,
/// quartz with the chiselled pillars as 2, lapis ore 4).
pub(super) fn drop_item_metadata(id: i32, meta: i32) -> i32 {
    match id {
        145 => meta >> 2,
        17 | 170 | 18 | 6 => meta & 3,
        43 | 44 | 125 | 126 => meta & 7,
        35 | 159 | 171 | 5 | 24 | 98 | 139 | 144 => meta,
        21 => 4,
        155 => {
            if meta != 3 && meta != 4 {
                meta
            } else {
                2
            }
        }
        _ => 0,
    }
}

pub(super) fn drop_rule(id: i32, meta: i32) -> Drop {
    match id {
        // BedBlock: the head drops nothing, the foot the bed item
        26 => {
            if meta & 8 != 0 {
                Drop::Nothing
            } else {
                Drop::Item(355, 0)
            }
        }
        // StoneBlock -> cobblestone; GrassBlock -> dirt; plain blocks drop themselves (damage 0)
        1 => Drop::Item(4, 0),
        2 | 3 => Drop::Item(3, 0),
        4 | 12 | 152 | 48 | 49 => Drop::Item(id, 0),
        // SandstoneBlock: damage = metadata
        24 => Drop::Item(24, meta),
        // glass: no drops (base count 0); bookshelf: 3 books; wool: its colour; slabs; crafting table, fences and
        // stairs drop themselves
        20 => Drop::Nothing,
        47 => Drop::Count(3, 340),
        35 => Drop::Item(35, meta),
        44 => Drop::Slab(44, 1),
        43 => Drop::Slab(44, 2),
        126 => Drop::Slab(126, 1),
        125 => Drop::Slab(126, 2),
        58 | 85 | 53 | 67 | 108 | 109 | 128 | 134 | 135 | 136 => Drop::Item(id, 0),
        89 => Drop::Glowstone,
        52 => Drop::Spawner,
        // iron bars, pumpkin, jack o'lantern, hay, sponge, furnace (lit too), dispenser, pistons, chest: themselves
        101 | 86 | 91 | 170 | 19 | 23 | 29 | 33 | 54 => Drop::Item(id, 0),
        61 | 62 => Drop::Item(61, 0),
        // glass panes: PaneBlock without drops (an item of 0 after the chance roll)
        102 => Drop::Item(0, 0),
        103 => Drop::Melon,
        99 => Drop::HugeMushroom(39),
        100 => Drop::HugeMushroom(40),
        // mycelium and farmland drop what dirt drops
        110 | 60 => Drop::Item(3, 0),
        // StonebrickBlock: damage = metadata
        98 => Drop::Item(98, meta),
        14 | 15 => Drop::Ore { item: id, damage: 0, lapis: false, xp: None },
        16 => Drop::Ore { item: 263, damage: 0, lapis: false, xp: Some((0, 2)) },
        21 => Drop::Ore { item: 351, damage: 4, lapis: true, xp: Some((2, 5)) },
        56 => Drop::Ore { item: 264, damage: 0, lapis: false, xp: Some((3, 7)) },
        129 => Drop::Ore { item: 388, damage: 0, lapis: false, xp: Some((3, 7)) },
        73 | 74 => Drop::RedstoneOre,
        13 => Drop::Gravel,
        // LogBlock: its wood type (metadata & 3)
        17 => Drop::Item(17, meta & 3),
        // ComparatorBlock: the comparator item
        149 | 150 => Drop::Item(404, 0),
        // RedstoneTorchBlock: the lit torch
        75 | 76 => Drop::Item(76, 0),
        // InfestedBlock and CakeBlock: base count 0; walls: their metadata; redstone lamps: the unlit one
        92 | 97 => Drop::Nothing,
        139 => Drop::Item(139, meta),
        123 | 124 => Drop::Item(123, 0),
        // ClayBlock: 4 clay balls
        82 => Drop::Count(4, 337),
        // fire, vines, snow layer, ice and the piston head (base drop count 0)
        51 | 106 | 78 | 79 | 34 => Drop::Nothing,
        // PortalBlock.getBaseDropCount: 0
        90 => Drop::Nothing,
        80 => Drop::Count(4, 332),
        81 => Drop::Item(81, 0),
        // SignBlock: the sign item
        63 | 68 => Drop::Item(323, 0),
        83 => Drop::Item(338, 0),
        18 => Drop::Leaves,
        127 => Drop::Cocoa,
        31 => Drop::TallGrass,
        32 => Drop::NoItem,
        6 => Drop::Item(6, meta & 3),
        171 => Drop::Item(171, meta),
        // PlanksBlock: itself, damage = metadata (the wood type)
        5 => Drop::Item(5, meta),
        104 => Drop::Stem(361),
        105 => Drop::Stem(362),
        115 => Drop::Wart,
        // the block's own item: flowers, mushrooms, torch, ladder, rail, lever, plates, buttons, tripwire hook, lily
        37 | 38 | 39 | 40 | 50 | 65 | 66 | 27 | 28 | 157 | 69 | 70 | 72 | 77 | 143 | 131 | 111 | 96 => Drop::Item(id, 0),
        55 => Drop::Item(331, 0),
        132 | 30 => Drop::Item(287, 0),
        93 | 94 => Drop::Item(356, 0),
        // NoteBlock and TntBlock: the block's own item (base count 1)
        25 | 46 => Drop::Item(id, 0),
        // doors: only the lower half drops
        64 => {
            if meta & 8 != 0 {
                Drop::Item(0, 0)
            } else {
                Drop::Item(324, 0)
            }
        }
        71 => {
            if meta & 8 != 0 {
                Drop::Item(0, 0)
            } else {
                Drop::Item(330, 0)
            }
        }
        59 => Drop::Crop { seed: 295, plant: 296, potato: false },
        141 => Drop::Crop { seed: 391, plant: 391, potato: false },
        142 => Drop::Crop { seed: 392, plant: 392, potato: true },
        140 => Drop::FlowerPot,
        // mineral blocks, bricks, netherrack, soul sand, end stone, hardened clay, coal block, nether bricks and fence,
        // nether brick / quartz stairs: themselves
        22 | 41 | 42 | 45 | 57 | 87 | 88 | 112 | 121 | 133 | 172 | 173 | 113 | 114 | 156 => Drop::Item(id, 0),
        // ColoredBlock: its colour; QuartzBlock.getDropItemMetadata: the pillar variants (3, 4) drop 2
        159 => Drop::Item(159, meta),
        155 => Drop::Item(155, if meta == 3 || meta == 4 { 2 } else { meta }),
        // OreBlock: nether quartz
        153 => Drop::Ore { item: 406, damage: 0, lapis: false, xp: Some((2, 5)) },
        // BrewingStandBlock / CauldronBlock.getDropItem: their items
        // AnvilBlock: itself with its wear (getDamageDropped = metadata >> 2)
        145 => Drop::Item(145, meta >> 2),
        // BeaconBlock: itself
        138 => Drop::Item(138, 0),
        // EnderChestBlock: 8 obsidian (getBaseDropCount 8)
        130 => Drop::Count(8, 49),
        117 => Drop::Item(379, 0),
        118 => Drop::Item(380, 0),
        // bedrock, the April Fools chest, the jukebox (`dropItems` with fortune 0), the fence gate, the enchanting table,
        // the dragon egg, the trapped chest, the weighted plates, the daylight detector, the hopper and the dropper: no
        // `getDropItem` / `getBaseDropCount` of their own, so themselves
        7 | 84 | 95 | 107 | 116 | 122 | 146 | 147 | 148 | 151 | 154 | 158 => Drop::Item(id, 0),
        // an inverted daylight detector (`bp_ext::blocks`) gives a normal one
        205 => Drop::Item(151, 0),
        // an observer drops itself (a pickaxe, as any stone block)
        203 => Drop::Item(203, 0),
        // a stonecutter drops itself (a pickaxe, as any stone block)
        200 => Drop::Item(200, 0),
        // CUSTOM-ART's Easel and Disc Lathe drop themselves
        crate::custom_art::EASEL | crate::custom_art::DISC_LATHE | crate::sonar::SONAR => Drop::Item(id, 0),
        // a wither rose (`bp_ext::blocks`) drops itself
        204 => Drop::Item(204, 0),
        // stained glass and its panes (`bp_ext::blocks`): nothing by themselves (glass and panes; silk touch keeps them)
        201 | 202 => Drop::Nothing,
        // packed ice (`bp_ext::blocks`): nothing by itself, only silk touch keeps it
        219 => Drop::Nothing,
        // the end portal frame (`getDropItem` 0: the chance roll, no item)
        120 => Drop::Item(0, 0),
        // the end portal, the command block and the liquids (`getBaseDropCount` 0); the skull (`dropItems` is empty: its
        // item drops from `onRemoved`)
        8..=11 | 119 | 137 | 144 => Drop::Nothing,
        // a placeholder (an id of a newer build): nothing (it cannot be broken by play; audit 1115 #7)
        other if crate::fallback::is_placeholder_block(other) => Drop::Nothing,
        // a block of ours without a row above: itself
        other if crate::block::is_extension_block(other) => Drop::Item(other, 0),
        other => panic!("dropItems of block {other} not ported yet"),
    }
}

/// `FlowerPotBlock.getPlant(metadata)` as (item, damage).
fn flower_pot_plant(meta: i32) -> Option<(i32, i32)> {
    match meta {
        1 => Some((38, 0)),
        2 => Some((37, 0)),
        3..=6 => Some((6, meta - 3)),
        7 => Some((40, 0)),
        8 => Some((39, 0)),
        9 => Some((81, 0)),
        10 => Some((32, 0)),
        11 => Some((31, 2)),
        // a wither rose (`bp_wither_rose`)
        12 => Some((204, 0)),
        _ => None,
    }
}

impl World {
    /// `Block.dropItem(world, x, y, z, stack)`: a position 0.15..0.85 into the block from three `nextFloat` (float
    /// products widened to double), an item entity there with a pickup delay of 10 (doTileDrops is on).
    pub(super) fn drop_item(&mut self, x: i32, y: i32, z: i32, item: i32, damage: i32) {
        self.drop_item_n(x, y, z, item, 1, damage);
    }

    /// `Block.dropItem(world, x, y, z, new ItemStack(item, count, damage))`: one item entity holding `count`.
    pub(super) fn drop_item_n(&mut self, x: i32, y: i32, z: i32, item: i32, count: i32, damage: i32) {
        self.drop_item_stack(x, y, z, ItemStack::new(item, count, damage));
    }

    /// `Block.dropItem(world, x, y, z, stack)`: one item entity holding the stack.
    pub(super) fn drop_item_stack(&mut self, x: i32, y: i32, z: i32, stack: ItemStack) {
        // (the gamerule doTileDrops)
        if !self.game_rules.get_bool("doTileDrops") {
            return;
        }
        let f = 0.7f32;
        let off = (1.0f32 - f) as f64 * 0.5;
        let dx = (self.random.next_float() * f) as f64 + off;
        let dy = (self.random.next_float() * f) as f64 + off;
        let dz = (self.random.next_float() * f) as f64 + off;
        self.dropped_items.push((x, y, z, stack.clone()));
        let mut e = crate::entity::ItemEntity::new(x as f64 + dx, y as f64 + dy, z as f64 + dz, stack);
        e.pickup_delay = 10;
        self.add_entity(crate::entity::Entity::Item(e));
    }

    /// `Block.dropXp`: the amount is split by `ExperienceOrbEntity.roundSize`, an orb for each part at the block's
    /// centre.
    fn drop_xp(&mut self, x: i32, y: i32, z: i32, mut size: i32) {
        self.xp_dropped += size as i64;
        while size > 0 {
            let r = crate::entity::XpOrbEntity::round_size(size);
            size -= r;
            let o = crate::entity::XpOrbEntity::new(x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5, r, self.entity_randoms);
            self.add_entity(crate::entity::Entity::XpOrb(o));
        }
    }

    /// `dropItems(world, x, y, z, getBlockMetadata(x, y, z), 0)` then `removeBlock(x, y, z)` (flags 3).
    pub(crate) fn break_block(&mut self, x: i32, y: i32, z: i32) {
        let id = self.get_block(x, y, z);
        let meta = self.get_block_metadata(x, y, z);
        self.drop_items(x, y, z, id, meta);
        self.set_block_with_metadata(x, y, z, 0, 0, 3);
    }

    /// `Block.BY_ID[id].dropItems(world, x, y, z, metadata, 0)` (chance 1, fortune 0).
    pub(super) fn drop_items(&mut self, x: i32, y: i32, z: i32, id: i32, meta: i32) {
        self.drop_items_luck(x, y, z, id, meta, 1.0);
    }

    /// `Block.dropItems(world, x, y, z, metadata, luck, 0)`: each base drop only if `!(nextFloat() > luck)` (an
    /// explosion passes 1 / power); some classes ignore the chance (leaves, cocoa, nether wart).
    pub(super) fn drop_items_luck(&mut self, x: i32, y: i32, z: i32, id: i32, meta: i32, luck: f32) {
        self.drop_items_f(x, y, z, id, meta, luck, 0);
    }

    /// `Block.dropItems(world, x, y, z, metadata, luck, fortuneLevel)`: the fortune level changes the drop count of
    /// the ores (`OreBlock.getDropCount`), glowstone, melons, redstone ore and tall grass, the flint chance of gravel,
    /// the chances of leaves, nether wart and the seeds of ripe crops; the jukebox and the other classes ignore it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn drop_items_f(&mut self, x: i32, y: i32, z: i32, id: i32, meta: i32, luck: f32, fortune: i32) {
        if id == 36 {
            // MovingBlock.dropItems: the moved block drops its items (chance 1, whatever the luck)
            self.moving_block_drop_items(x, y, z);
            return;
        }
        // (`bp_sponge`: a wet sponge drops itself as a wet sponge)
        let rule = if id == 19 && self.backports.is(mc_backports::Feature::Sponge) {
            Drop::Item(19, meta & 1)
        } else if id == 3 && meta == 1 && self.backports.is(mc_backports::Feature::CoarseDirt) {
            // (`bp_coarse_dirt`: coarse dirt drops itself)
            Drop::Item(3, 1)
        } else {
            drop_rule(id, meta)
        };
        match rule {
            Drop::Nothing => {}
            Drop::Item(item, damage) => {
                if !(self.random.next_float() > luck) && item > 0 {
                    self.drop_item(x, y, z, item, damage);
                }
            }
            Drop::Ore { item, damage, lapis, xp } => {
                // OreBlock.getDropCount: with fortune and a drop that is not the block itself, nextInt(fortune + 2) - 1
                // (at least 0) multiplies the base count (lapis draws its own nextInt(5) after that one)
                let n = if fortune > 0 && item != id {
                    let m = (self.random.next_int_bounded(fortune + 2) - 1).max(0);
                    let base = if lapis { 4 + self.random.next_int_bounded(5) } else { 1 };
                    base.wrapping_mul(m + 1)
                } else if lapis {
                    4 + self.random.next_int_bounded(5)
                } else {
                    1
                };
                for _ in 0..n {
                    if !(self.random.next_float() > luck) {
                        self.drop_item(x, y, z, item, damage);
                    }
                }
                if let Some((lo, hi)) = xp {
                    let amount = if lo >= hi { lo } else { self.random.next_int_bounded(hi - lo + 1) + lo };
                    self.drop_xp(x, y, z, amount);
                }
            }
            Drop::Slab(item, n) => {
                for _ in 0..n {
                    if !(self.random.next_float() > luck) {
                        self.drop_item(x, y, z, item, meta & 7);
                    }
                }
            }
            Drop::Spawner => {
                let amount = 15 + self.random.next_int_bounded(15) + self.random.next_int_bounded(15);
                self.drop_xp(x, y, z, amount);
            }
            Drop::Melon => {
                let n = (3 + self.random.next_int_bounded(5) + self.random.next_int_bounded(1 + fortune)).min(9);
                for _ in 0..n {
                    if !(self.random.next_float() > luck) {
                        self.drop_item(x, y, z, 360, 0);
                    }
                }
            }
            Drop::HugeMushroom(item) => {
                let n = (self.random.next_int_bounded(10) - 7).max(0);
                for _ in 0..n {
                    if !(self.random.next_float() > luck) {
                        self.drop_item(x, y, z, item, 0);
                    }
                }
            }
            Drop::Glowstone => {
                let n = (2 + self.random.next_int_bounded(3) + self.random.next_int_bounded(fortune + 1)).clamp(1, 4);
                for _ in 0..n {
                    if !(self.random.next_float() > luck) {
                        self.drop_item(x, y, z, 348, 0);
                    }
                }
            }
            Drop::RedstoneOre => {
                let n = 4 + self.random.next_int_bounded(2) + self.random.next_int_bounded(fortune + 1);
                for _ in 0..n {
                    if !(self.random.next_float() > luck) {
                        self.drop_item(x, y, z, 331, 0);
                    }
                }
                let amount = 1 + self.random.next_int_bounded(5);
                self.drop_xp(x, y, z, amount);
            }
            Drop::Gravel => {
                if !(self.random.next_float() > luck) {
                    // (GravelBlock.getDropItem: fortune is capped at 3)
                    let item = if self.random.next_int_bounded(10 - fortune.min(3) * 3) == 0 { 318 } else { 13 };
                    self.drop_item(x, y, z, item, 0);
                }
            }
            Drop::TallGrass => {
                let count = 1 + self.random.next_int_bounded(fortune * 2 + 1);
                for _ in 0..count {
                    if !(self.random.next_float() > luck) && self.random.next_int_bounded(8) == 0 {
                        self.drop_item(x, y, z, 295, 0);
                    }
                }
            }
            Drop::NoItem => {
                self.random.next_float();
            }
            Drop::Crop { seed, plant, potato } => {
                if !(self.random.next_float() > luck) {
                    let item = if meta == 7 { plant } else { seed };
                    self.drop_item(x, y, z, item, 0);
                }
                if meta >= 7 {
                    // (WheatBlock.dropItems: the base drop takes fortune 0, the seed rolls 3 + fortune)
                    for _ in 0..3 + fortune {
                        if self.random.next_int_bounded(15) <= meta {
                            self.drop_item(x, y, z, seed, 0);
                        }
                    }
                }
                if potato && meta >= 7 && self.random.next_int_bounded(50) == 0 {
                    self.drop_item(x, y, z, 394, 0);
                }
            }
            Drop::Count(n, item) => {
                for _ in 0..n {
                    if !(self.random.next_float() > luck) {
                        self.drop_item(x, y, z, item, 0);
                    }
                }
            }
            Drop::Cocoa => {
                let n = if (meta & 12) >> 2 >= 2 { 3 } else { 1 };
                for _ in 0..n {
                    self.drop_item(x, y, z, 351, 3);
                }
            }
            Drop::Leaves => {
                let mut chance = if meta & 3 == 3 { 40 } else { 20 };
                let mut apple = 200;
                if fortune > 0 {
                    chance = (chance - (2 << fortune)).max(10);
                }
                if self.random.next_int_bounded(chance) == 0 {
                    self.drop_item(x, y, z, 6, meta & 3);
                }
                if fortune > 0 {
                    apple = (apple - (10 << fortune)).max(40);
                }
                if meta & 3 == 0 && self.random.next_int_bounded(apple) == 0 {
                    self.drop_item(x, y, z, 260, 0);
                }
            }
            Drop::Stem(seed) => {
                self.random.next_float(); // the base drop (no item either way)
                for _ in 0..3 {
                    if self.random.next_int_bounded(15) <= meta {
                        self.drop_item(x, y, z, seed, 0);
                    }
                }
            }
            Drop::Wart => {
                let mut n = 1;
                if meta >= 3 {
                    n = 2 + self.random.next_int_bounded(3);
                    if fortune > 0 {
                        n += self.random.next_int_bounded(fortune + 1);
                    }
                }
                for _ in 0..n {
                    self.drop_item(x, y, z, 372, 0);
                }
            }
            Drop::FlowerPot => {
                if !(self.random.next_float() > luck) {
                    self.drop_item(x, y, z, 390, 0);
                }
                if meta > 0 {
                    if let Some((p, d)) = flower_pot_plant(meta) {
                        self.drop_item(x, y, z, p, d);
                    }
                }
            }
        }
    }
}
