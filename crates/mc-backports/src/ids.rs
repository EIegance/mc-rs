//! The fixed ids the backports add (`docs/extensions/backports/PLAN.md` 2.1). 1.6.4's blocks end at 173 and the block table covers ids below
//! 256, so a new block below 256 needs no extra nibble in a chunk and no protocol change. The ids are built-in content: one table, not per world.
//! The mod system's per-world allocator must skip the reserved ranges.

use crate::features::Feature;
use std::ops::RangeInclusive;

/// The highest block id of vanilla 1.6.4 (`block_table::INDEX` covers 0..=255).
pub const VANILLA_MAX_BLOCK: u16 = 173;
/// Block ids reserved for the backports (a block item has the same id).
pub const BLOCK_RANGE: RangeInclusive<u16> = 200..=231;
/// Non-block item ids reserved for the backports (none used yet).
pub const ITEM_RANGE: RangeInclusive<u16> = 2300..=2399;

pub const STONECUTTER: u16 = 200;
pub const STAINED_GLASS: u16 = 201;
pub const STAINED_GLASS_PANE: u16 = 202;
pub const OBSERVER: u16 = 203;
pub const WITHER_ROSE: u16 = 204;
pub const INVERTED_DAYLIGHT_DETECTOR: u16 = 205;

/// VOX (`docs/extensions/villagers/PLAN.md` 2.4, the Balanced Villager Overhaul): the workstation and village blocks 206-218. WP-B registers all of them
/// in [`BLOCKS`] but the unused 213 (the bell, 216, joined with A3-1); the rows, shapes, recipes and the switch (`bp_vox_blocks`) are in
/// `mc_core::bp_ext::vox_blocks`.
pub const COMPOSTER: u16 = 206;
pub const BARREL: u16 = 207;
/// The armorer's workstation (plan 7; replaces the blast furnace): a cauldron model with lava, light 13.
pub const KILN: u16 = 208;
/// The butcher's workstation (plan 7; replaces the smoker): no player function.
pub const BUTCHER_BLOCK: u16 = 209;
pub const CARTOGRAPHY_TABLE: u16 = 210;
pub const FLETCHING_TABLE: u16 = 211;
pub const LOOM: u16 = 212;
// 213 is unused (the lectern of plan 2.4 was dropped by plan 7: the librarian uses the enchanting table)
pub const GRINDSTONE: u16 = 214;
pub const SMITHING_TABLE: u16 = 215;
pub const BELL: u16 = 216;
pub const GUARD_POST: u16 = 217;
/// The Ledger (plan section 6.1; the town hall): the Consul's workstation and where players join a village; player-built, never generated.
pub const LEDGER: u16 = 218;
/// The VOX block ids, in id order.
pub const VOX_BLOCKS: RangeInclusive<u16> = COMPOSTER..=LEDGER;
/// Packed ice (`bp_packed_ice`, modern 1.7): an opaque cube of ice's slipperiness that drops only with Silk Touch.
pub const PACKED_ICE: u16 = 219;

/// Enchantments: 1.7's own ids for Luck of the Sea and Lure.
pub const ENCHANT_LUCK_OF_THE_SEA: u8 = 61;
pub const ENCHANT_LURE: u8 = 62;
/// The window type (packet 100) of the stonecutter menu.
pub const WINDOW_STONECUTTER: u8 = 12;
/// Statistic ids (packet 200) of the new counters: `STAT_BASE + n`, blocks of 4096 per kind (BP-4).
pub const STAT_BASE: u32 = 0x0B00_0000;

/// Sub-ids of existing blocks: sponge 19:1 is the wet sponge; the huge mushroom items 99 (brown) and 100 (red) get damage 14 for the cap and
/// (99 only) 15 for the stem.
pub const SPONGE: u16 = 19;
pub const WET_SPONGE_DAMAGE: u8 = 1;
pub const HUGE_MUSHROOM_BROWN: u16 = 99;
pub const HUGE_MUSHROOM_RED: u16 = 100;
pub const MUSHROOM_CAP_DAMAGE: u8 = 14;
pub const MUSHROOM_STEM_DAMAGE: u8 = 15;
/// Coarse dirt (`bp_coarse_dirt`, modern 1.8) is the sub-id 3:1 of dirt.
pub const DIRT: u16 = 3;
pub const COARSE_DIRT_DAMAGE: u8 = 1;

/// One new block.
#[derive(Clone, Copy, Debug)]
pub struct BlockDef {
    /// The name in the world stamp (`stonecutter`): never renamed.
    pub key: &'static str,
    pub id: u16,
    /// The English name (the creative tab and the item tooltip).
    pub name: &'static str,
    /// The switch that gives players the block; the placed blocks keep working with it off.
    pub feature: Feature,
}

/// The blocks, in id order. The VOX workstations (206..) are behind `bp_vox_blocks` ([`Feature::VoxBlocks`]).
pub const BLOCKS: [BlockDef; 19] = [
    BlockDef { key: "stonecutter", id: STONECUTTER, name: "Stonecutter", feature: Feature::Stonecutter },
    BlockDef { key: "stained_glass", id: STAINED_GLASS, name: "Stained Glass", feature: Feature::StainedGlass },
    BlockDef { key: "stained_glass_pane", id: STAINED_GLASS_PANE, name: "Stained Glass Pane", feature: Feature::StainedGlass },
    BlockDef { key: "observer", id: OBSERVER, name: "Observer", feature: Feature::Observer },
    BlockDef { key: "wither_rose", id: WITHER_ROSE, name: "Wither Rose", feature: Feature::WitherRose },
    BlockDef { key: "inverted_daylight_detector", id: INVERTED_DAYLIGHT_DETECTOR, name: "Inverted Daylight Sensor", feature: Feature::InvertedDetector },
    BlockDef { key: "composter", id: COMPOSTER, name: "Composter", feature: Feature::VoxBlocks },
    BlockDef { key: "barrel", id: BARREL, name: "Barrel", feature: Feature::VoxBlocks },
    BlockDef { key: "kiln", id: KILN, name: "Kiln", feature: Feature::VoxBlocks },
    BlockDef { key: "butcher_block", id: BUTCHER_BLOCK, name: "Butcher Block", feature: Feature::VoxBlocks },
    BlockDef { key: "cartography_table", id: CARTOGRAPHY_TABLE, name: "Cartography Table", feature: Feature::VoxBlocks },
    BlockDef { key: "fletching_table", id: FLETCHING_TABLE, name: "Fletching Table", feature: Feature::VoxBlocks },
    BlockDef { key: "loom", id: LOOM, name: "Loom", feature: Feature::VoxBlocks },
    BlockDef { key: "grindstone", id: GRINDSTONE, name: "Grindstone", feature: Feature::VoxBlocks },
    BlockDef { key: "smithing_table", id: SMITHING_TABLE, name: "Smithing Table", feature: Feature::VoxBlocks },
    BlockDef { key: "bell", id: BELL, name: "Bell", feature: Feature::VoxBlocks },
    BlockDef { key: "guard_post", id: GUARD_POST, name: "Guard Post", feature: Feature::VoxBlocks },
    BlockDef { key: "ledger", id: LEDGER, name: "Ledger", feature: Feature::VoxBlocks },
    BlockDef { key: "packed_ice", id: PACKED_ICE, name: "Packed Ice", feature: Feature::PackedIce },
];

/// The backport enchantments: `(world stamp key, id)`.
pub const ENCHANTMENTS: [(&str, u8); 2] = [("luck_of_the_sea", ENCHANT_LUCK_OF_THE_SEA), ("lure", ENCHANT_LURE)];

/// Whether `id` is a block the backports add.
pub fn is_backport_block(id: u16) -> bool {
    BLOCKS.iter().any(|b| b.id == id)
}

/// The backport block with this id.
pub fn block_by_id(id: u16) -> Option<&'static BlockDef> {
    BLOCKS.iter().find(|b| b.id == id)
}

/// The backport block with this stamp key.
pub fn block_by_key(key: &str) -> Option<&'static BlockDef> {
    BLOCKS.iter().find(|b| b.key == key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn the_block_ids_are_unique_in_the_reserved_range_above_vanilla() {
        let mut ids = HashSet::new();
        let mut keys = HashSet::new();
        for b in BLOCKS {
            assert!(ids.insert(b.id) && keys.insert(b.key), "{}", b.key);
            assert!(BLOCK_RANGE.contains(&b.id), "{} = {}", b.key, b.id);
            assert!(b.id > VANILLA_MAX_BLOCK && b.id < 256, "below 256, so a chunk needs no extra nibble");
            assert!(!b.name.is_empty() && b.name.is_ascii());
        }
        assert!(BLOCKS.windows(2).all(|w| w[0].id < w[1].id), "id order");
        assert!(*BLOCK_RANGE.start() > VANILLA_MAX_BLOCK && *BLOCK_RANGE.end() < 256);
        assert!(*ITEM_RANGE.start() > 2267 && ITEM_RANGE.start() < ITEM_RANGE.end(), "items above 1.6.4's last (2267 is the last record)");
    }

    #[test]
    fn the_ids_are_frozen() {
        // worlds store these numbers; changing one is a world format change
        let want = [
            ("stonecutter", 200),
            ("stained_glass", 201),
            ("stained_glass_pane", 202),
            ("observer", 203),
            ("wither_rose", 204),
            ("inverted_daylight_detector", 205),
            ("composter", 206),
            ("barrel", 207),
            ("kiln", 208),
            ("butcher_block", 209),
            ("cartography_table", 210),
            ("fletching_table", 211),
            ("loom", 212),
            ("grindstone", 214),
            ("smithing_table", 215),
            ("bell", 216),
            ("guard_post", 217),
            ("ledger", 218),
            ("packed_ice", 219),
        ];
        let got: Vec<(&str, u16)> = BLOCKS.iter().map(|b| (b.key, b.id)).collect();
        assert_eq!(got, want);
        assert_eq!((ENCHANT_LUCK_OF_THE_SEA, ENCHANT_LURE, WINDOW_STONECUTTER), (61, 62, 12));
        assert_eq!((SPONGE, WET_SPONGE_DAMAGE, HUGE_MUSHROOM_BROWN, HUGE_MUSHROOM_RED, MUSHROOM_CAP_DAMAGE, MUSHROOM_STEM_DAMAGE), (19, 1, 99, 100, 14, 15));
        assert_eq!((DIRT, COARSE_DIRT_DAMAGE), (3, 1));
        assert_eq!(STAT_BASE, 0x0B00_0000);
    }

    #[test]
    fn lookups_find_each_block_and_nothing_else() {
        for b in BLOCKS {
            assert_eq!(block_by_id(b.id).unwrap().key, b.key);
            assert_eq!(block_by_key(b.key).unwrap().id, b.id);
            assert!(is_backport_block(b.id));
        }
        assert!(!is_backport_block(1) && !is_backport_block(173) && !is_backport_block(213), "the lectern has no block");
        assert!(is_backport_block(216), "the bell does (A3-1)");
        assert!(block_by_key("stone").is_none() && block_by_id(0).is_none());
    }

    #[test]
    fn the_enchantments_are_1_7s_numbers_and_apart_from_the_vanilla_ones() {
        // 1.6.4's enchantments end at 51 (infinity)
        assert!(ENCHANTMENTS.iter().all(|(_, id)| *id > 51));
        assert_ne!(ENCHANTMENTS[0].1, ENCHANTMENTS[1].1);
    }
}
