//! DEEP-BEACON-2: the sky of a beacon below y 0.
//!
//! Vanilla's `BeaconBlockEntity.updateLevels` asks `World.hasSkyAccess(x, y + 1, z)`: nothing opaque above the beacon, all the way up. In a world
//! with a Deep (rows below the core band, under the bedrock layer at y 0..4 and its irregular underside) that can never hold: the bedrock is over
//! every column of the Deep, so no beacon there worked. The Deep is a cave world, so (user 2026-11-08) a beacon at y < 0 counts as seeing the sky
//! when its column is clear **up to the Deep's bedrock ceiling**: the first bedrock block above it, which is where the layer's underside is (or
//! the vanilla layer itself at y 0..4). The beam is drawn up to that ceiling. Any other opaque block in between puts the beacon out, as it does in
//! vanilla. A beacon at y >= 0 is vanilla's, and so is a column that is open through the bedrock layer (a hole): the real sky is then asked.
//! The server (activation, effects) and the client (the beam's length) both ask this function, so they agree.

use crate::biome::block;

/// The top of the bedrock layer of the core band (rows 0..4).
const LAYER_TOP: i32 = 4;

/// What the column over a beacon says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeepSky {
    /// The rule does not apply (the beacon is at y >= 0) or the column goes on open past the bedrock layer: vanilla's sky test decides.
    Vanilla,
    /// Clear up to a bedrock block at row `ceiling`: the beacon is active, and its beam ends there.
    Open { ceiling: i32 },
    /// An opaque block that is not bedrock stands in the column: no beam.
    Blocked,
}

/// The sky of a beacon block at row `y`, reading the column's block ids with `block_at(row)` (rows above `y`, up to 4).
pub fn deep_sky(y: i32, mut block_at: impl FnMut(i32) -> i32) -> DeepSky {
    if y >= 0 {
        return DeepSky::Vanilla;
    }
    for row in y + 1..=LAYER_TOP {
        let id = block_at(row);
        if id == 7 {
            return DeepSky::Open { ceiling: row };
        }
        if block::opacity(id) != 0 {
            return DeepSky::Blocked;
        }
    }
    DeepSky::Vanilla
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(blocks: &'static [(i32, i32)]) -> impl FnMut(i32) -> i32 {
        move |y| blocks.iter().find(|b| b.0 == y).map_or(0, |b| b.1)
    }

    #[test]
    fn a_column_clear_to_the_bedrock_is_open_up_to_it_whatever_the_depth() {
        for y in [-2, -73, -125] {
            assert_eq!(deep_sky(y, col(&[(-1, 7), (0, 7)])), DeepSky::Open { ceiling: -1 }, "y {y}");
        }
        assert_eq!(deep_sky(-73, col(&[(0, 7)])), DeepSky::Open { ceiling: 0 });
        // the bedrock may be right over the beacon
        assert_eq!(deep_sky(-2, col(&[(-1, 7)])), DeepSky::Open { ceiling: -1 });
        // glass and the like do not stop it; the beacon's own row is not read
        assert_eq!(deep_sky(-73, col(&[(-73, 1), (-70, 20), (-60, 138), (0, 7)])), DeepSky::Open { ceiling: 0 });
    }

    #[test]
    fn a_block_that_is_not_bedrock_puts_it_out() {
        assert_eq!(deep_sky(-73, col(&[(-40, 1), (0, 7)])), DeepSky::Blocked);
        assert_eq!(deep_sky(-2, col(&[(-1, 3), (0, 7)])), DeepSky::Blocked);
        // (water has an opacity: the vanilla height map counts it)
        assert_eq!(deep_sky(-10, col(&[(-5, 9), (0, 7)])), DeepSky::Blocked);
    }

    #[test]
    fn a_hole_through_the_layer_and_the_core_band_are_vanillas() {
        assert_eq!(deep_sky(-73, col(&[])), DeepSky::Vanilla);
        assert_eq!(deep_sky(-73, col(&[(5, 7)])), DeepSky::Vanilla, "a bedrock block over the layer is not the Deep's ceiling");
        assert_eq!(deep_sky(0, col(&[(1, 7)])), DeepSky::Vanilla);
        assert_eq!(deep_sky(64, col(&[(65, 1)])), DeepSky::Vanilla);
    }
}
