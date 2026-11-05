//! `bp_bed_wood`: a bed is wood in modern Minecraft (`Blocks.BED`: `SoundType.WOOD`, hardness 0.2, `mineable/axe`). 1.6.4 gives the bed the stone
//! sounds of its class. With the switch the bed's step, break, place and dig sounds are the planks' (`Block.planks`, block 5: `wood`, `dig.wood`,
//! `step.wood`, volume 1, pitch 1); the axe's dig speed is in [`super::tools::tool_speed`]. The hardness stays 0.2 (1.6.4's).

use crate::block::Sounds;
use mc_backports::{Backports, Feature};

/// The bed (`Block.bed`).
pub const BED: i32 = 26;
/// The planks, whose sound group a bed takes with `bp_bed_wood`.
pub const WOOD_BLOCK: i32 = 5;

/// The sound group of block `id` in the world with the set `b`: the planks' for a bed with `bp_bed_wood` on, else the block's own. Every
/// sound the game plays for a block (step, fall landing, the place, the dig's hit and the break effect) reads it, on the server and the client.
pub fn sounds_of(b: Backports, id: i32) -> &'static Sounds {
    let of = if id == BED && b.is(Feature::BedWood) { WOOD_BLOCK } else { id };
    &crate::block::by_id(of).expect("registered").sounds
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bed_has_the_wood_sound_group_with_the_switch_and_its_own_without() {
        let on = Backports::none().with(Feature::BedWood, true);
        let off = Backports::none();
        // 1.6.4: the bed's own group (stone)
        let own = &crate::block::by_id(BED).expect("the bed").sounds;
        assert_eq!(own.key, "stone");
        assert_eq!(sounds_of(off, BED), own);
        assert_eq!((own.step_sound, own.break_sound, own.place_sound), ("step.stone", "dig.stone", "dig.stone"));
        // with the switch: the planks' group, step, break and place alike
        let s = sounds_of(on, BED);
        assert_eq!(s.key, "wood");
        assert_eq!((s.step_sound, s.break_sound, s.place_sound), ("step.wood", "dig.wood", "dig.wood"));
        assert_eq!((s.volume, s.pitch), (1.0, 1.0));
        assert_eq!(s, &crate::block::by_id(WOOD_BLOCK).expect("planks").sounds);
        assert_eq!(sounds_of(Backports::all(), BED), s);
        // another switch alone does not change the bed, and no other block changes with it
        assert_eq!(sounds_of(Backports::none().with(Feature::HoeSpeed, true), BED), own);
        for id in [1, 2, 5, 18, 60, 78] {
            assert_eq!(sounds_of(on, id), sounds_of(off, id), "block {id}");
        }
    }

    #[test]
    fn the_hardness_of_a_bed_is_vanilla_with_or_without_the_switch() {
        assert_eq!(crate::block::by_id(BED).expect("the bed").mining_time, 0.2f32);
    }
}
