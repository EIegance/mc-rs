//! The conditions of a feature rule (world gen project, WG-TREES): height limits with a noise blend, density noise, biome list, slope, ground
//! blocks, cave floors.
//!
//! Everything here is **pure**: a function of the world seed, the column and the blocks already there. None of it draws from the population
//! `Random`, so a rule with conditions draws exactly the numbers the same rule without them would and merely drops some of the attempts; a
//! rule with none of them never reaches this module.

use crate::block;
use crate::world::World;
use mc_worldgen_config::FeatureRule;

const SALT_Y_JITTER: u64 = 0x5E17_0001;
const SALT_Y_BLEND: u64 = 0x5E17_0002;
const SALT_DENSITY: u64 = 0x5E17_0003;
const SALT_DENSITY_PICK: u64 = 0x5E17_0004;

/// SplitMix64's finaliser.
fn mix64(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn hash(seed: i64, salt: u64, x: i64, z: i64) -> u64 {
    mix64(mix64(mix64(seed as u64 ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15)) ^ x as u64) ^ (z as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93))
}

/// 0 <= u < 1.
fn unit(h: u64) -> f64 {
    (h >> 11) as f64 / (1u64 << 53) as f64
}

fn lattice(seed: i64, salt: u64, ix: i64, iz: i64) -> f64 {
    unit(hash(seed, salt, ix, iz)) * 2.0 - 1.0
}

/// A smooth value noise over the ground plane, about -1..1: `scale` is the wavelength of the largest octave, each further octave halves it
/// and its weight.
pub fn value_noise(seed: i64, salt: u64, x: f64, z: f64, scale: f32, octaves: i32) -> f64 {
    let mut sum = 0.0;
    let mut weight = 0.0;
    let mut amp = 1.0;
    let mut freq = 1.0 / f64::from(scale.max(1.0));
    for o in 0..octaves.clamp(1, 6) {
        let (fx, fz) = (x * freq, z * freq);
        let (ix, iz) = (fx.floor(), fz.floor());
        let (tx, tz) = (fx - ix, fz - iz);
        let (sx, sz) = (tx * tx * (3.0 - 2.0 * tx), tz * tz * (3.0 - 2.0 * tz));
        let s = salt.wrapping_add(o as u64 * 0x1_0000);
        let (ix, iz) = (ix as i64, iz as i64);
        let a = lattice(seed, s, ix, iz);
        let b = lattice(seed, s, ix + 1, iz);
        let c = lattice(seed, s, ix, iz + 1);
        let d = lattice(seed, s, ix + 1, iz + 1);
        let top = a + (b - a) * sx;
        let bottom = c + (d - c) * sx;
        sum += (top + (bottom - top) * sz) * amp;
        weight += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    (sum / weight).clamp(-1.0, 1.0)
}

/// The chance (0..=1) for a value `inside` blocks inside a limit: 0 at the limit and beyond, 1 from `blend` blocks in; with no blend 1 up to
/// and including the limit.
fn fade(inside: f64, blend: f64) -> f64 {
    if blend <= 0.0 {
        return if inside >= 0.0 { 1.0 } else { 0.0 };
    }
    (inside / blend).clamp(0.0, 1.0)
}

/// Whether the rule's `min_y` / `max_y` (with `y_blend` and `y_jitter`) accept a placement at height `y` in column (x, z).
pub fn y_pass(rule: &FeatureRule, seed: i64, x: i32, y: i32, z: i32) -> bool {
    if rule.min_y.is_none() && rule.max_y.is_none() {
        return true;
    }
    let shift = rule.y_jitter.map_or(0.0, |j| value_noise(seed, SALT_Y_JITTER, f64::from(x), f64::from(z), j.scale, j.octaves) * f64::from(j.amplitude));
    let blend = f64::from(rule.y_blend);
    let y = f64::from(y);
    let mut p: f64 = 1.0;
    if let Some(hi) = rule.max_y {
        p = p.min(fade(f64::from(hi) + shift - y, blend));
    }
    if let Some(lo) = rule.min_y {
        p = p.min(fade(y - (f64::from(lo) + shift), blend));
    }
    chance(p, seed, SALT_Y_BLEND, x, z)
}

/// Whether the rule's `density` noise accepts column (x, z).
pub fn density_pass(rule: &FeatureRule, seed: i64, x: i32, z: i32) -> bool {
    let Some(d) = rule.density else { return true };
    let n = value_noise(seed, SALT_DENSITY, f64::from(x), f64::from(z), d.scale, d.octaves);
    let p = if d.soft <= 0.0 { f64::from(n > f64::from(d.cutoff)) } else { ((n - f64::from(d.cutoff)) / f64::from(d.soft)).clamp(0.0, 1.0) };
    chance(p, seed, SALT_DENSITY_PICK, x, z)
}

/// A pure coin with chance `p` for column (x, z).
fn chance(p: f64, seed: i64, salt: u64, x: i32, z: i32) -> bool {
    if p >= 1.0 {
        true
    } else if p <= 0.0 {
        false
    } else {
        unit(hash(seed, salt, i64::from(x), i64::from(z))) < p
    }
}

/// The ground of column (x, z) does not differ by more than `max` blocks from the ground two blocks away to each side.
pub fn slope_ok(world: &World, x: i32, z: i32, max: i32) -> bool {
    let h = world.get_height(x, z);
    [(2, 0), (-2, 0), (0, 2), (0, -2)].into_iter().all(|(dx, dz)| (world.get_height(x + dx, z + dz) - h).abs() <= max)
}

/// All the conditions of a rule that need only the column: `gy` is the height of the placement (the ground a tree or patch grows on, the
/// attempt's height or the cave floor), so the block under it is `gy - 1`.
pub fn gates_ok(world: &mut World, rule: &FeatureRule, seed: i64, x: i32, gy: i32, z: i32) -> bool {
    if !y_pass(rule, seed, x, gy, z) || !density_pass(rule, seed, x, z) {
        return false;
    }
    if !rule.biomes.is_empty() && !rule.biomes.contains(&world.get_biome(x, z).id) {
        return false;
    }
    if let Some(max) = rule.slope_max {
        if !slope_ok(world, x, z, max) {
            return false;
        }
    }
    if !rule.on.is_empty() && !rule.on.contains(&world.get_block(x, gy - 1, z)) {
        return false;
    }
    true
}

/// The most blocks a cave floor scan goes down from the drawn height.
pub const CAVE_SCAN: i32 = 24;

/// A cave floor (WG-TREES `Placement::CaveFloor`): from `y` down at most [`CAVE_SCAN`] blocks, the first air block over a solid one, with rock
/// above it somewhere in the column (the ground surface at least 3 blocks over the floor) and no lava within `lava_gap` blocks below in the
/// 3 x 3 columns around. Returns the height of the air block (the placement point).
pub fn cave_floor(world: &mut World, x: i32, y: i32, z: i32, lava_gap: i32) -> Option<i32> {
    let ground = world.get_height(x, z);
    let mut yy = y.min(ground - 3);
    let end = (yy - CAVE_SCAN).max(1);
    while yy >= end {
        if world.is_air(x, yy, z) {
            let below = world.get_block(x, yy - 1, z);
            if block::is_solid_render(below) && below != 18 && below != 17 {
                if lava_gap > 0 {
                    for dx in -1..=1 {
                        for dz in -1..=1 {
                            for d in 1..=lava_gap {
                                if matches!(world.get_block(x + dx, yy - d, z + dz), 10 | 11) {
                                    return None;
                                }
                            }
                        }
                    }
                }
                return Some(yy);
            }
        }
        yy -= 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_worldgen_config::{DensityNoise, FeatureKind, NoiseTerm};

    fn rule() -> FeatureRule {
        FeatureRule::new(FeatureKind::Tree, 1.0)
    }

    #[test]
    fn the_noise_is_a_pure_function_of_seed_and_column() {
        for i in 0..200 {
            let (x, z) = (f64::from(i) * 7.3 - 400.0, f64::from(i) * -3.1 + 90.0);
            let a = value_noise(42, 9, x, z, 128.0, 3);
            assert_eq!(a, value_noise(42, 9, x, z, 128.0, 3));
            assert!((-1.0..=1.0).contains(&a));
        }
        assert_ne!(value_noise(1, 9, 10.5, 20.5, 64.0, 2), value_noise(2, 9, 10.5, 20.5, 64.0, 2));
    }

    #[test]
    fn a_hard_limit_cuts_and_a_blend_thins_toward_it() {
        let mut r = rule();
        r.max_y = Some(100);
        assert!(y_pass(&r, 7, 3, 100, 3) && !y_pass(&r, 7, 3, 101, 3));
        r.y_blend = 20.0;
        fn share(r: &FeatureRule, y: i32) -> usize {
            (0..2000).filter(|&i| y_pass(r, 7, i, y, i * 3 + 1)).count()
        }
        assert_eq!(share(&r, 70), 2000, "20 blocks under the limit: untouched");
        assert_eq!(share(&r, 100), 0, "at the limit: none");
        let (a, b, c) = (share(&r, 82), share(&r, 90), share(&r, 98));
        assert!(a > b && b > c && c > 0, "{a} {b} {c}");
        r.min_y = Some(40);
        assert_eq!(share(&r, 30), 0);
        assert!(share(&r, 45) < share(&r, 55) && share(&r, 55) < share(&r, 70));
    }

    #[test]
    fn the_jitter_moves_the_limit_by_up_to_its_amplitude() {
        let mut r = rule();
        r.max_y = Some(100);
        r.y_jitter = Some(NoiseTerm::new(64.0, 10.0, 2));
        let (mut over, mut under) = (false, false);
        for i in 0..400 {
            let x = i * 5;
            over |= y_pass(&r, 3, x, 104, 0);
            under |= !y_pass(&r, 3, x, 96, 0);
            assert!(!y_pass(&r, 3, x, 111, 0) && y_pass(&r, 3, x, 89, 0));
        }
        assert!(over && under, "the limit wobbles both ways");
    }

    #[test]
    fn density_thins_by_the_noise() {
        let mut r = rule();
        r.density = Some(DensityNoise { scale: 64.0, octaves: 2, cutoff: 0.0, soft: 0.0 });
        let n = (0..4000).filter(|&i| density_pass(&r, 5, i * 3, i * 7)).count();
        assert!(n > 800 && n < 3200, "{n}");
        r.density = Some(DensityNoise { scale: 64.0, octaves: 2, cutoff: -1.5, soft: 0.0 });
        assert!((0..500).all(|i| density_pass(&r, 5, i, i)));
        r.density = Some(DensityNoise { scale: 64.0, octaves: 2, cutoff: 1.5, soft: 0.5 });
        assert!(!(0..500).any(|i| density_pass(&r, 5, i, i)));
    }
}
