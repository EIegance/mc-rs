//! Dynamic lights of the native terrain (GFXFIX-3, **not vanilla**; `docs/research/LOWEND_GFXFIX_SPEC.md`). The client hands over up to [`MAX_LIGHTS`] point
//! lights (a world position and a level in the lightmap's 0..15 units) per frame; the terrain vertex shader raises a vertex's block light to
//! `max(block light, (level - distance) * 16)` for the lights whose sphere (radius = level) touches the vertex's section. No remeshing: the sections' vertices
//! and the meshes are untouched.
//!
//! - The uniform block of every pass holds the lights camera-relative (`pack`) and their count; a count of 0 leaves the shader's output as it was.
//! - A per-table-slot mask word (`terrain.wgsl` binding 7, one bit per light) says which lights touch the section in that slot ([`DynLights::touched_sections`]
//!   walks the at most 27 sections each light's sphere touches), so a section without a light pays one load and one branch.
//! - [`shader_level`] is the shader's formula in Rust, for the tests.

/// The most lights a frame has (one bit each in a section's mask word).
pub const MAX_LIGHTS: usize = 32;
/// The brightest level (the lightmap's 15).
pub const MAX_LEVEL: f32 = 15.0;

/// One light: a world position and the level it shines at its centre (it reaches `level` blocks).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DynLight {
    pub pos: [f64; 3],
    pub level: f32,
}

/// The lights of a frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DynLights {
    lights: Vec<DynLight>,
}

impl DynLights {
    /// The first [`MAX_LIGHTS`] lights that shine (a level above 0, at most [`MAX_LEVEL`], a finite position).
    pub fn new(lights: &[DynLight]) -> DynLights {
        let lights = lights
            .iter()
            .filter(|l| l.level > 0.0 && l.level.is_finite() && l.pos.iter().all(|v| v.is_finite()))
            .take(MAX_LIGHTS)
            .map(|l| DynLight { pos: l.pos, level: l.level.min(MAX_LEVEL) })
            .collect();
        DynLights { lights }
    }

    pub fn is_empty(&self) -> bool {
        self.lights.is_empty()
    }

    pub fn len(&self) -> usize {
        self.lights.len()
    }

    pub fn lights(&self) -> &[DynLight] {
        &self.lights
    }

    /// The uniform block's lights: x, y, z relative to the camera (`position - camera` in `f64`, then `f32`), w the level; unused entries 0.
    pub fn pack(&self, cam: (f64, f64, f64)) -> [[f32; 4]; MAX_LIGHTS] {
        let mut out = [[0f32; 4]; MAX_LIGHTS];
        for (o, l) in out.iter_mut().zip(&self.lights) {
            *o = [(l.pos[0] - cam.0) as f32, (l.pos[1] - cam.1) as f32, (l.pos[2] - cam.2) as f32, l.level];
        }
        out
    }

    /// The sections (chunk coordinates) whose box the sphere of light `i` touches, at most 27.
    pub fn touched_sections(&self, i: usize) -> Vec<(i32, i32, i32)> {
        let l = &self.lights[i];
        let r = f64::from(l.level);
        let range = |c: f64| (((c - r).floor() as i32) >> 4, ((c + r).floor() as i32) >> 4);
        let (x0, x1) = range(l.pos[0]);
        let (y0, y1) = range(l.pos[1]);
        let (z0, z1) = range(l.pos[2]);
        let mut out = Vec::new();
        for x in x0..=x1 {
            for y in y0..=y1 {
                for z in z0..=z1 {
                    if sphere_touches_box(l.pos, r, [x * 16, y * 16, z * 16]) {
                        out.push((x, y, z));
                    }
                }
            }
        }
        out
    }

    /// The mask word of the section with chunk coordinates `key`: bit `i` when the sphere of light `i` touches its box (brute force; the renderer
    /// builds the words from [`DynLights::touched_sections`] instead).
    pub fn section_mask(&self, key: (i32, i32, i32)) -> u32 {
        let origin = [key.0.wrapping_mul(16), key.1.wrapping_mul(16), key.2.wrapping_mul(16)];
        let mut m = 0;
        for (i, l) in self.lights.iter().enumerate() {
            if sphere_touches_box(l.pos, f64::from(l.level), origin) {
                m |= 1 << i;
            }
        }
        m
    }
}

/// Whether the closed ball of radius `r` about `c` meets the 16-block box at `origin` (the distance from the centre to the box is at most `r`; a light
/// exactly `r` away lights nothing, so a box at exactly `r` is a harmless extra).
pub fn sphere_touches_box(c: [f64; 3], r: f64, origin: [i32; 3]) -> bool {
    let mut d2 = 0.0;
    for k in 0..3 {
        let lo = f64::from(origin[k]);
        let hi = lo + 16.0;
        let d = if c[k] < lo {
            lo - c[k]
        } else if c[k] > hi {
            c[k] - hi
        } else {
            0.0
        };
        d2 += d * d;
    }
    d2 <= r * r
}

/// The shader's dynamic level at a camera-relative point for the lights in `packed` that the `mask` has: `max over i of (level_i - distance_i)`, clamped at 0
/// (the vertex shader multiplies it by 16 and raises the block light to it). The distance is euclidean, with no occlusion.
pub fn shader_level(rel: [f32; 3], packed: &[[f32; 4]; MAX_LIGHTS], mask: u32) -> f32 {
    let mut d = 0f32;
    for (i, l) in packed.iter().enumerate() {
        if mask >> i & 1 != 0 {
            let (dx, dy, dz) = (rel[0] - l[0], rel[1] - l[1], rel[2] - l[2]);
            d = d.max(l[3] - (dx * dx + dy * dy + dz * dz).sqrt());
        }
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    fn light(x: f64, y: f64, z: f64, level: f32) -> DynLight {
        DynLight { pos: [x, y, z], level }
    }

    #[test]
    fn only_shining_finite_lights_are_kept_up_to_the_cap() {
        let mut v = vec![light(0.0, 0.0, 0.0, 0.0), light(f64::NAN, 0.0, 0.0, 5.0), light(1.0, 2.0, 3.0, 40.0), light(0.0, 0.0, 0.0, f32::INFINITY)];
        v.extend((0..40).map(|i| light(f64::from(i), 0.0, 0.0, 7.0)));
        let l = DynLights::new(&v);
        assert_eq!(l.len(), MAX_LIGHTS);
        assert_eq!(l.lights()[0].level, MAX_LEVEL, "capped at 15");
        assert_eq!(l.lights()[1].level, 7.0);
        assert!(DynLights::new(&[light(0.0, 0.0, 0.0, 0.0)]).is_empty());
    }

    #[test]
    fn the_packed_lights_are_relative_to_the_camera_in_f64() {
        let l = DynLights::new(&[light(1.0e8 + 0.25, 64.5, -3.0, 14.0)]);
        let p = l.pack((1.0e8, 64.0, -2.0));
        assert_eq!(p[0], [0.25, 0.5, -1.0, 14.0]);
        assert_eq!(p[1], [0.0; 4]);
    }

    #[test]
    fn the_falloff_is_level_minus_distance_clamped_and_the_brightest_light_wins() {
        let l = DynLights::new(&[light(0.0, 0.0, 0.0, 14.0), light(10.0, 0.0, 0.0, 15.0)]);
        let p = l.pack((0.0, 0.0, 0.0));
        assert_eq!(shader_level([0.0, 0.0, 0.0], &p, 0b11), 14.0f32.max(15.0 - 10.0));
        assert_eq!(shader_level([3.0, 4.0, 0.0], &p, 0b01), 14.0 - 5.0);
        // beyond the radius: nothing (never negative)
        assert_eq!(shader_level([20.0, 0.0, 0.0], &p, 0b01), 0.0);
        // the second light wins near itself
        assert_eq!(shader_level([10.0, 0.0, 0.0], &p, 0b11), 15.0);
        // a light that is not in the mask does not shine
        assert_eq!(shader_level([10.0, 0.0, 0.0], &p, 0b01), 4.0);
    }

    /// The walk over the box of cells around a light finds exactly the sections the brute force finds, for lights everywhere (negative coordinates too).
    #[test]
    fn the_touched_sections_are_the_brute_force_ones() {
        let spots = [(0.0, 0.0, 0.0), (8.0, 8.0, 8.0), (15.99, 64.5, 15.99), (-0.5, 70.25, -16.0), (-100.3, 5.0, 33.7), (16.0, 16.0, 16.0), (7.5, 255.0, -7.5)];
        for &(x, y, z) in &spots {
            for level in [1.0f32, 7.0, 14.0, 15.0] {
                let l = DynLights::new(&[light(x, y, z, level)]);
                let mut walked = l.touched_sections(0);
                walked.sort_unstable();
                assert!(walked.len() <= 27);
                let mut brute = Vec::new();
                for cx in -12..=12 {
                    for cy in -3..=18 {
                        for cz in -12..=12 {
                            if l.section_mask((cx, cy, cz)) != 0 {
                                brute.push((cx, cy, cz));
                            }
                        }
                    }
                }
                brute.sort_unstable();
                assert_eq!(walked, brute, "light at {x} {y} {z} level {level}");
            }
        }
    }

    #[test]
    fn a_light_touches_one_section_in_the_middle_of_it_and_eight_at_a_corner() {
        let mid = DynLights::new(&[light(8.0, 8.0, 8.0, 7.0)]);
        assert_eq!(mid.touched_sections(0), vec![(0, 0, 0)]);
        let corner = DynLights::new(&[light(16.0, 16.0, 16.0, 7.0)]);
        assert_eq!(corner.touched_sections(0).len(), 8);
    }

    #[test]
    fn the_mask_word_has_a_bit_per_light() {
        let l = DynLights::new(&[light(8.0, 8.0, 8.0, 3.0), light(40.0, 8.0, 8.0, 3.0), light(10.0, 9.0, 9.0, 3.0)]);
        assert_eq!(l.section_mask((0, 0, 0)), 0b101);
        assert_eq!(l.section_mask((2, 0, 0)), 0b010);
        assert_eq!(l.section_mask((5, 0, 0)), 0);
    }
}
