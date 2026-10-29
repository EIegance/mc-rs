//! What a config asks of the height of the world (WG-TALL-320): how tall the terrain grid must be for a peak, and which peaks a config wants.
//!
//! The density grid fades out over its top `terrain.top_blend` cells (8 blocks each; vanilla 4 = 32 blocks), so ground thins out and ends in the
//! top `fade` blocks of `terrain.max_height`. A biome whose peaks should reach y 320 needs a height limit of at least 352. These helpers are advice for
//! the Studio (the validator accepts any peak up to `terrain.max_height`, as before).

use crate::types::GenConfig;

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

/// A peak that does not fit its grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeightAdvice {
    /// The highest `shaping.peak_height` of the config.
    pub peak: i32,
    /// The config's `terrain.max_height`.
    pub have: i32,
    /// The `terrain.max_height` that lets the peak stand.
    pub need: i32,
}

impl HeightAdvice {
    /// Whether a world can have that height (else the peak itself is too high: [`ground_limit`] of 512 is the most).
    pub fn possible(&self) -> bool {
        self.need <= MAX_TERRAIN_HEIGHT
    }
}

/// The highest `peak_height` any placed biome of the config asks for.
pub fn highest_peak(gen: &GenConfig) -> Option<i32> {
    gen.band_biomes.iter().filter_map(|b| b.shaping.as_ref()?.peak_height).max()
}

/// `Some` when the config's highest peak cannot stand under its `terrain.max_height`.
pub fn height_advice(gen: &GenConfig) -> Option<HeightAdvice> {
    let peak = highest_peak(gen)?;
    let (have, need) = (gen.terrain.max_height, height_for_peak(peak, gen.terrain.top_blend));
    (need > have).then_some(HeightAdvice { peak, have, need })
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

    #[test]
    fn the_advice_names_the_missing_height() {
        let mut g = GenConfig::default();
        assert_eq!(height_advice(&g), None, "no shaped biome, nothing to ask for");
        let mut b = crate::types::BandBiome::frozen_peaks();
        b.shaping = Some(crate::shaping::BiomeShaping { peak_height: Some(320), ..Default::default() });
        g.band_biomes.push(b);
        let a = height_advice(&g).unwrap();
        assert_eq!((a.peak, a.have, a.need, a.possible()), (320, 128, 352, true));
        g.terrain.max_height = 352;
        assert_eq!(height_advice(&g), None);
        g.band_biomes[0].shaping.as_mut().unwrap().peak_height = Some(500);
        assert!(!height_advice(&g).unwrap().possible());
    }
}
