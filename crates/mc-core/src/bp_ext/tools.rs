//! `bp_hoe_speed` and `bp_axe_ladder`: tool speeds the modern game has and 1.6.4 does not.
//!
//! 1.6.4 (`tool_table::tool_for`): a hoe is not a tool (speed 1 on every block, no wear from mining) and a ladder (`Material.circuits`) is not in the
//! axe's list. Modern (`mineable/hoe`, `mineable/axe`): leaves, hay, sponges (wet sponge is the sponge's metadata 1) for the hoe, ladders for the axe,
//! at the tier's speed: wood 2, stone 4, iron 6, diamond 8, gold 12 (`EnumToolMaterial.efficiency`), Efficiency on top as for any tool; a hoe loses one
//! durability per block of hardness above 0. The blocks 1.6.4 lacks of the modern tag (nether wart block, shroomlight ...) are not here.
//!
//! `bp_bed_wood` adds the bed (26, `mineable/axe`, hardness 0.2 in both): an axe digs it at its tier speed, by hand it is as in 1.6.4.

use mc_backports::{Backports, Feature};

/// The blocks of `mineable/hoe` that 1.6.4 has: leaves, sponge, hay.
pub const HOE_BLOCKS: [i32; 3] = [18, 19, 170];
/// The ladder.
pub const LADDER: i32 = 65;
/// The bed (`bp_bed_wood`), dug by an axe.
pub const BED: i32 = super::bed::BED;

/// A hoe's tier speed (wood, stone, iron, diamond, gold); `None` for any other item.
pub fn hoe_speed(item: i32) -> Option<f32> {
    match item {
        290 => Some(2.0),
        291 => Some(4.0),
        292 => Some(6.0),
        293 => Some(8.0),
        294 => Some(12.0),
        _ => None,
    }
}

/// An axe's tier speed (wood, stone, iron, diamond, gold); `None` for any other item.
pub fn axe_speed(item: i32) -> Option<f32> {
    match item {
        271 => Some(2.0),
        275 => Some(4.0),
        258 => Some(6.0),
        279 => Some(8.0),
        286 => Some(12.0),
        _ => None,
    }
}

/// The 1.6.4 block whose tool rules a backport block follows: the stonecutter (200) and the observer (203) are stone (`Material.rock`: any pickaxe
/// mines them at its tier speed and harvests them, by hand they are slow and drop nothing), the inverted daylight detector (205) is the daylight
/// detector (151). Any other id is its own. Not behind a switch: these ids hold a block only where a backport put one.
pub const fn tool_rules_block(block: i32) -> i32 {
    match block {
        200 | 203 => 1,
        205 => 151,
        // packed ice (`bp_packed_ice`) is dug as ice: any pickaxe at its tier speed
        219 => 79,
        // the VOX workstations (planks, stone or a cauldron) and CUSTOM-ART's Easel and Disc Lathe (planks: an axe digs them at its tier speed)
        crate::custom_art::EASEL | crate::custom_art::DISC_LATHE => 5,
        other => match super::vox_blocks::tool_rules_block(other) {
            Some(rules) => rules,
            None => other,
        },
    }
}

/// The speed the backports give `item` on `block`, or `None` when 1.6.4's table stands.
pub fn tool_speed(b: Backports, item: i32, block: i32) -> Option<f32> {
    if b.is(Feature::HoeSpeed) && HOE_BLOCKS.contains(&block) {
        return hoe_speed(item);
    }
    if b.is(Feature::AxeLadder) && block == LADDER {
        return axe_speed(item);
    }
    if b.is(Feature::BedWood) && block == BED {
        return axe_speed(item);
    }
    None
}

/// Whether a hoe mining a block is a use of the hoe (one durability unless the block breaks at once).
pub fn hoe_wears(b: Backports, item: i32) -> bool {
    b.is(Feature::HoeSpeed) && hoe_speed(item).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tool_table::tool_for;

    #[test]
    fn hoes_and_axes_get_their_tier_speed_on_the_new_blocks_only() {
        let on = Backports::all();
        for (hoe, axe, speed) in [(290, 271, 2.0f32), (291, 275, 4.0), (292, 258, 6.0), (293, 279, 8.0), (294, 286, 12.0)] {
            for block in HOE_BLOCKS {
                assert_eq!(tool_speed(on, hoe, block), Some(speed), "hoe {hoe} on {block}");
                assert_eq!(tool_speed(on, axe, block), None, "an axe is not a hoe");
            }
            assert_eq!(tool_speed(on, axe, LADDER), Some(speed), "axe {axe} on the ladder");
            assert_eq!(tool_speed(on, hoe, LADDER), None);
            // the axe's tier speed is the one 1.6.4 gives it on a log
            assert_eq!(tool_for(axe, 17).0, speed);
            assert_eq!(tool_for(hoe, 18), (1.0, false), "1.6.4: a hoe is no tool");
        }
        assert_eq!(tool_speed(on, 290, 1), None, "stone is not hoe work");
        assert_eq!(tool_speed(on, 258, BED), Some(6.0), "an iron axe on a bed");
        assert_eq!(tool_speed(on, 290, BED), None, "a hoe does not dig a bed");
        assert_eq!(tool_speed(on, 257, 18), None, "a pickaxe on leaves is untouched");
    }

    #[test]
    fn each_switch_turns_only_its_own_tool_on() {
        let hoe = Backports::none().with(Feature::HoeSpeed, true);
        let axe = Backports::none().with(Feature::AxeLadder, true);
        assert_eq!(tool_speed(hoe, 292, 18), Some(6.0));
        assert_eq!(tool_speed(hoe, 258, LADDER), None);
        assert_eq!(tool_speed(axe, 258, LADDER), Some(6.0));
        assert_eq!(tool_speed(axe, 292, 18), None);
        assert_eq!(tool_speed(Backports::none(), 292, 18), None);
        assert!(hoe_wears(hoe, 293) && !hoe_wears(axe, 293) && !hoe_wears(hoe, 258) && !hoe_wears(Backports::none(), 293));
        let bed = Backports::none().with(Feature::BedWood, true);
        assert_eq!(tool_speed(bed, 271, BED), Some(2.0));
        assert_eq!(tool_speed(bed, 258, 18), None, "the bed switch does not touch leaves");
        assert_eq!(tool_speed(axe, 271, BED), None, "the ladder switch does not touch the bed");
        assert_eq!(tool_speed(Backports::none(), 271, BED), None, "1.6.4: an axe is no tool on a bed");
    }
}
