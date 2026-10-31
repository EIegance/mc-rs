//! The stonecutter's recipes (`bp_stonecutter`, BP-14; modern 1.14+ behaviour restricted to what 1.6.4 has): one input item makes one output item (or two for a
//! slab) per cut, picked in the menu's list. The menu itself is `crate::menu` (`MenuKind::Stonecutter`); the block is `bp_ext::blocks::STONECUTTER`.
//!
//! The table is code, not data (nothing to load, nothing to version): [`CUTS`] in the order the menu lists them for an input. The yields are modern's
//! (a slab is 2 per cut, everything else 1).

use crate::item::ItemStack;

/// One cut: the input `(item id, damage)` (an item with no damage variants has damage 0) and the output `(item id, count, damage)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cut {
    pub input: (i32, i32),
    pub result: (i32, i32, i32),
}

const STONE: i32 = 1;
const COBBLE: i32 = 4;
const SANDSTONE: i32 = 24;
const MOSSY_COBBLE: i32 = 48;
const STONE_SLAB: i32 = 44;
const BRICKS: i32 = 45;
const STONE_BRICKS: i32 = 98;
const NETHER_BRICKS: i32 = 112;
const COBBLE_WALL: i32 = 139;
const QUARTZ_BLOCK: i32 = 155;
const COBBLE_STAIRS: i32 = 67;
const BRICK_STAIRS: i32 = 108;
const STONE_BRICK_STAIRS: i32 = 109;
const NETHER_BRICK_STAIRS: i32 = 114;
const SANDSTONE_STAIRS: i32 = 128;
const QUARTZ_STAIRS: i32 = 156;

const fn cut(input: (i32, i32), id: i32, count: i32, damage: i32) -> Cut {
    Cut { input, result: (id, count, damage) }
}

/// Every cut, grouped by input. Slab damages of the stone slab block (44): 0 stone, 1 sandstone, 3 cobblestone, 4 bricks, 5 stone bricks, 6 nether bricks,
/// 7 quartz. Stone brick damages: 0 plain, 3 chiseled. Sandstone: 1 chiseled, 2 smooth. Quartz: 1 chiseled, 2 pillar. Wall: 0 cobblestone, 1 mossy.
/// Smooth / chiseled / cracked / mossy variants are outputs or nothing: only the plain block of each family is an input, as in modern.
/// (1.6.4 has no stone stairs, no mossy stairs or slabs and no sandstone wall: those cuts of the modern game do not exist here.)
pub static CUTS: [Cut; 24] = [
    // stone
    cut((STONE, 0), STONE_SLAB, 2, 0),
    cut((STONE, 0), STONE_BRICKS, 1, 0),
    cut((STONE, 0), STONE_SLAB, 2, 5),
    cut((STONE, 0), STONE_BRICK_STAIRS, 1, 0),
    cut((STONE, 0), STONE_BRICKS, 1, 3),
    // cobblestone
    cut((COBBLE, 0), STONE_SLAB, 2, 3),
    cut((COBBLE, 0), COBBLE_STAIRS, 1, 0),
    cut((COBBLE, 0), COBBLE_WALL, 1, 0),
    // mossy cobblestone
    cut((MOSSY_COBBLE, 0), COBBLE_WALL, 1, 1),
    // stone bricks
    cut((STONE_BRICKS, 0), STONE_SLAB, 2, 5),
    cut((STONE_BRICKS, 0), STONE_BRICK_STAIRS, 1, 0),
    cut((STONE_BRICKS, 0), STONE_BRICKS, 1, 3),
    // sandstone
    cut((SANDSTONE, 0), STONE_SLAB, 2, 1),
    cut((SANDSTONE, 0), SANDSTONE_STAIRS, 1, 0),
    cut((SANDSTONE, 0), SANDSTONE, 1, 1),
    cut((SANDSTONE, 0), SANDSTONE, 1, 2),
    // bricks
    cut((BRICKS, 0), STONE_SLAB, 2, 4),
    cut((BRICKS, 0), BRICK_STAIRS, 1, 0),
    // nether bricks
    cut((NETHER_BRICKS, 0), STONE_SLAB, 2, 6),
    cut((NETHER_BRICKS, 0), NETHER_BRICK_STAIRS, 1, 0),
    // quartz block
    cut((QUARTZ_BLOCK, 0), STONE_SLAB, 2, 7),
    cut((QUARTZ_BLOCK, 0), QUARTZ_STAIRS, 1, 0),
    cut((QUARTZ_BLOCK, 0), QUARTZ_BLOCK, 1, 1),
    cut((QUARTZ_BLOCK, 0), QUARTZ_BLOCK, 1, 2),
];

/// The metadata a stonecutter placed by a player looking along `yaw` gets: the horizontal direction its front faces, 0 south, 1 west, 2 north, 3 east
/// (the order of the yaw quarters; modern `getHorizontalDirection().getOpposite()`: the block faces the player). Bit 0 is the axis: 0 along z, 1 along x.
pub fn facing_for_yaw(yaw: f32) -> i32 {
    (crate::math_helper::floor_d((yaw * 4.0f32 / 360.0f32) as f64 + 0.5) + 2) & 3
}

/// The key an input stack is matched by: its id and damage.
#[inline]
pub fn key_of(s: &ItemStack) -> (i32, i32) {
    (s.id, s.metadata)
}

/// The cuts of an input `(id, damage)`, in the menu's order.
pub fn cuts_for(input: (i32, i32)) -> impl Iterator<Item = &'static Cut> {
    CUTS.iter().filter(move |c| c.input == input)
}

/// How many cuts an input has.
pub fn count_for(input: (i32, i32)) -> usize {
    cuts_for(input).count()
}

/// Whether the stonecutter can cut this stack at all (it is shift-clicked into the input slot only then).
pub fn is_input(s: &ItemStack) -> bool {
    CUTS.iter().any(|c| c.input == key_of(s))
}

/// The output stack of cut number `index` of an input (`None` for an index outside the list, or an input without cuts).
pub fn result_of(input: (i32, i32), index: i32) -> Option<ItemStack> {
    let i = usize::try_from(index).ok()?;
    cuts_for(input).nth(i).map(|c| ItemStack::new(c.result.0, c.result.1, c.result.2))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outs(input: (i32, i32)) -> Vec<(i32, i32, i32)> {
        cuts_for(input).map(|c| c.result).collect()
    }

    #[test]
    fn stone_gives_slabs_two_at_a_time_bricks_stairs_and_chiseled() {
        assert_eq!(outs((1, 0)), [(44, 2, 0), (98, 1, 0), (44, 2, 5), (109, 1, 0), (98, 1, 3)]);
    }

    #[test]
    fn cobblestone_and_mossy_cobblestone() {
        assert_eq!(outs((4, 0)), [(44, 2, 3), (67, 1, 0), (139, 1, 0)]);
        assert_eq!(outs((48, 0)), [(139, 1, 1)], "mossy cobblestone: the mossy wall only");
    }

    #[test]
    fn sandstone_bricks_nether_bricks_quartz_and_stone_bricks() {
        assert_eq!(outs((24, 0)), [(44, 2, 1), (128, 1, 0), (24, 1, 1), (24, 1, 2)]);
        assert_eq!(outs((45, 0)), [(44, 2, 4), (108, 1, 0)]);
        assert_eq!(outs((112, 0)), [(44, 2, 6), (114, 1, 0)], "no nether brick fence");
        assert_eq!(outs((155, 0)), [(44, 2, 7), (156, 1, 0), (155, 1, 1), (155, 1, 2)]);
        assert_eq!(outs((98, 0)), [(44, 2, 5), (109, 1, 0), (98, 1, 3)]);
    }

    #[test]
    fn only_the_stone_family_is_an_input_and_every_output_is_a_1_6_4_item() {
        for (id, meta) in [(5, 0), (20, 0), (98, 3), (98, 1), (24, 1), (155, 1), (44, 0), (67, 0), (3, 0)] {
            let s = ItemStack::new(id, 1, meta);
            assert!(!is_input(&s), "{id}:{meta}");
        }
        assert!(is_input(&ItemStack::new(1, 1, 0)) && is_input(&ItemStack::new(48, 1, 0)));
        for c in &CUTS {
            let p = crate::item::by_id(c.result.0).expect("an item of 1.6.4");
            assert!(c.result.1 >= 1 && c.result.1 <= p.max_stack_size);
            assert_ne!(c.input, (c.result.0, c.result.2), "a cut changes the block");
        }
    }

    #[test]
    fn result_of_follows_the_lists_order_and_rejects_bad_indexes() {
        assert_eq!(result_of((1, 0), 0).map(|s| (s.id, s.size, s.metadata)), Some((44, 2, 0)));
        assert_eq!(result_of((1, 0), 4).map(|s| (s.id, s.size, s.metadata)), Some((98, 1, 3)));
        assert!(result_of((1, 0), 5).is_none());
        assert!(result_of((1, 0), -1).is_none());
        assert!(result_of((5, 0), 0).is_none(), "planks have no cuts");
        assert_eq!(count_for((1, 0)), 5);
    }

    #[test]
    fn a_placed_stonecutter_faces_the_player_in_four_directions() {
        // yaw 0 looks south: the front faces north (2); 90 looks west: east (3); 180 north: south (0); 270 / -90 east: west (1)
        assert_eq!([0.0, 90.0, 180.0, 270.0].map(facing_for_yaw), [2, 3, 0, 1]);
        assert_eq!(facing_for_yaw(-90.0), 1);
        assert_eq!(facing_for_yaw(44.0), 2);
        assert_eq!(facing_for_yaw(46.0), 3);
        assert_eq!(facing_for_yaw(-400.0), facing_for_yaw(-40.0));
        assert!((0..360).all(|y| (0..4).contains(&facing_for_yaw(y as f32))));
    }
}
