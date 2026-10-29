//! What a config asks of the height of the world (WG-TALL-320): how tall the terrain grid must be for a peak, and which peaks a config wants.
//!
//! The density grid fades out over its top `terrain.top_blend` cells (8 blocks each; vanilla 4 = 32 blocks), so ground thins out and ends in the
//! top `fade` blocks of `terrain.max_height`. A biome whose peaks should reach y 320 needs a height limit of at least 352. These helpers are advice for
//! the Studio (the validator accepts any peak up to `terrain.max_height`, as before).

/// The tallest terrain (the top of the tallest world, `WorldBounds::TALL`).
pub const MAX_TERRAIN_HEIGHT: i32 = 512;
/// The vanilla column.
const MIN_TERRAIN_HEIGHT: i32 = 128;

/// Blocks under the top of the grid over which the density fades to the top value (`terrain.top_blend` cells of 8 blocks).
pub fn top_fade(top_blend: i32) -> i32 {
    top_blend.clamp(0, 32) * 8
}

/// The smallest `terrain.max_height` (a multiple of 16) under which ground can stand at `y`: `y` plus the fade, rounded up. Can be above
/// [`MAX_TERRAIN_HEIGHT`]: the peak does not fit any world then.
pub fn height_for_peak(y: i32, top_blend: i32) -> i32 {
    ((y.max(0) + top_fade(top_blend) + 15) / 16 * 16).max(MIN_TERRAIN_HEIGHT)
}

/// The y the ground has thinned out at with `max_height` (the grid top less its fade): peaks below it are not cut.
pub fn ground_limit(max_height: i32, top_blend: i32) -> i32 {
    max_height - top_fade(top_blend)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_peak_needs_its_height_plus_the_fade() {
        assert_eq!(height_for_peak(320, 4), 352);
        assert_eq!(height_for_peak(321, 4), 368);
        assert_eq!(height_for_peak(480, 4), 512);
        assert_eq!(height_for_peak(481, 4), 528, "a peak that fits no world");
        assert_eq!(height_for_peak(60, 4), 128, "never below the vanilla column");
        assert_eq!(height_for_peak(320, 0), 320, "no fade, no extra rows");
        assert_eq!(ground_limit(512, 4), 480);
    }
}
