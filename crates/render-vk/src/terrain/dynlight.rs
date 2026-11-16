//! Dynamic lights of the native terrain (GFXFIX-3, **not vanilla**; `docs/research/LOWEND_GFXFIX_SPEC.md`). The client hands over up to [`MAX_LIGHTS`] point
//! lights (a world position and a level in the lightmap's 0..15 units) per frame; the terrain vertex shader raises a vertex's block light to
//! `max(block light, (level - distance) * 16)` for the lights whose sphere (radius = level) touches the vertex's section. No remeshing: the sections' vertices
//! and the meshes are untouched. The level is worked out **per vertex** (the 0.7.8 cost: a frame time flat in the number of lights; a per-pixel version cost
//! 0.06 to 0.3 ms of terrain GPU time for 1 to 4 lights and was dropped, user 2026-11-14). ILLUM-EDGES, the artefact of the per-vertex cone and its fix: the
//! cone's angular edge (11 to 32 degrees) was narrower than two blocks within a few blocks of the wearer, so the two triangles of a 1 x 1 face, which interpolate
//! the four corner levels along one diagonal, showed as triangles in motion. [`cone_level`] is now a function of the distance across the axis against a width
//! that never falls below [`CONE_SOFT`] blocks, so no edge is narrower than about two blocks (what a vertex grid can show).
//!
//! - The uniform block of every pass holds the lights camera-relative (`pack`) and their count; a count of 0 leaves the shader's output as it was.
//! - A per-table-slot mask word (`terrain.wgsl` binding 7, one bit per light) says which lights touch the section in that slot ([`DynLights::touched_sections`]
//!   walks the at most 27 sections each light's sphere touches), so a section without a light pays one load and one branch.
//! - [`shader_level`] is the shader's formula in Rust, for the tests.
//! - **Cones** (LIGHT-HELMET, `illumination_enchant`): a light may carry a [`Cone`], a unit axis and a reach. Its level is then the glow of a point light
//!   (`level - distance`) raised to [`cone_level`] inside the cone: `PEAK * (1 - (d / reach)^2)` times a smooth lateral falloff across the axis (full
//!   within 25 % of the cone's width there, 0 at its edge, the width being `axial * tan 32 deg + CONE_SOFT`) and an axial ramp-in over the first `CONE_RAMP` blocks,
//!   0 behind the light. A cone is one entry of the at most [`MAX_LIGHTS`]; the shader pays a dot product, two roots and a smoothstep per vertex for it. No
//!   occlusion, as for the points.

/// The most lights a frame has (one bit each in a section's mask word).
pub const MAX_LIGHTS: usize = 32;
/// The brightest level (the lightmap's 15).
pub const MAX_LEVEL: f32 = 15.0;

/// The brightest level of a cone (on its axis at the light).
pub const CONE_PEAK: f32 = 15.0;
/// The tangent of the angle off the axis where a cone's light ends far from the light (32 degrees).
pub const CONE_TAN: f32 = 0.624_869_35;
/// The margin in blocks added to a cone's width at every distance, and the length over which it ramps in along the axis: the cone has no edge sharper than
/// about this (a vertex grid of 1 block cannot show a narrower one without the triangles of a face showing).
pub const CONE_SOFT: f32 = 3.0;
/// The length in blocks over which a cone ramps in along its axis (no step across the plane through the light).
pub const CONE_RAMP: f32 = 1.5;
/// The share of the cone's width (across the axis) that is at full strength; the level falls smoothly to 0 from there to the edge.
pub const CONE_CORE: f32 = 0.25;
/// The longest reach of a cone.
pub const MAX_REACH: f32 = 64.0;

/// A light that shines in one direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cone {
    /// The axis (a unit vector).
    pub dir: [f32; 3],
    /// How far the cone reaches along the axis, in blocks.
    pub reach: f32,
}

/// One light: a world position and the level it shines at its centre (it reaches `level` blocks), and optionally a cone out of the same point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DynLight {
    pub pos: [f64; 3],
    pub level: f32,
    pub cone: Option<Cone>,
}

impl DynLight {
    /// A point light.
    pub fn point(pos: [f64; 3], level: f32) -> DynLight {
        DynLight { pos, level, cone: None }
    }

    /// The radius of the sphere that holds everything the light reaches.
    pub fn radius(&self) -> f32 {
        self.cone.map_or(self.level, |c| c.reach.max(self.level))
    }
}

/// `smoothstep(e0, e1, x)` as WGSL has it (`e0 > e1` works: the curve runs down).
pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The level of a cone at `v`, the vector from the light to the point: 0 past the reach or behind the light, else
/// `CONE_PEAK * (1 - (d / reach)^2) * (1 - smoothstep(CONE_CORE, 1, u)) * smoothstep(0, CONE_RAMP, a)` with `a` the distance along the axis and
/// `u = (distance across the axis) / (a * CONE_TAN + CONE_SOFT)`. This is the shader's cone branch.
pub fn cone_level(v: [f32; 3], axis: [f32; 3], reach: f32) -> f32 {
    let d2 = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
    if reach <= 0.0 || d2 >= reach * reach {
        return 0.0;
    }
    let a = v[0] * axis[0] + v[1] * axis[1] + v[2] * axis[2];
    if a <= 0.0 {
        return 0.0;
    }
    let u = (d2 - a * a).max(0.0).sqrt() / (a * CONE_TAN + CONE_SOFT);
    if u >= 1.0 {
        return 0.0;
    }
    let t = d2.sqrt() / reach;
    CONE_PEAK * (1.0 - t * t) * (1.0 - smoothstep(CONE_CORE, 1.0, u)) * smoothstep(0.0, CONE_RAMP, a)
}

/// The strength curve's word (`dyn_count.w` of the pass block; 0 = none: every light is `level - distance`): the share-of-centre bonus in 1/256 levels (low 16
/// bits) and the exponent `k` in 1/4096 (high 16 bits). A point light (no cone) then shines `(level + bonus) * (e^(-k x) - e^(-k)) / (1 - e^(-k))` at the
/// distance `x * level`: brighter than `level` at its centre, the same reach, an exponential fall in between (`k` 0 is the line `level - distance`).
pub fn unpack_curve(word: u32) -> (f32, f32) {
    ((word & 0xFFFF) as f32 * (1.0 / 256.0), (word >> 16) as f32 * (1.0 / 4096.0))
}

/// The curve word of a bonus and an exponent (the inverse of [`unpack_curve`], rounded; the largest values saturate).
pub fn pack_curve(bonus: f32, k: f32) -> u32 {
    let b = (bonus.max(0.0) * 256.0).round().min(65535.0) as u32;
    let k = (k.max(0.0) * 4096.0).round().min(65535.0) as u32;
    b | (k << 16)
}

/// The level of a point light of reach `level` at `dist` blocks under the curve word `curve` (the shader's branch; 0 past the reach).
pub fn curve_level(level: f32, dist: f32, curve: u32) -> f32 {
    let (bonus, k) = unpack_curve(curve);
    if k <= 0.0 {
        return (level - dist).max(0.0);
    }
    if dist >= level {
        return 0.0;
    }
    let ek = (-k).exp();
    (level + bonus) * ((-k * dist / level).exp() - ek) * (1.0 / (1.0 - ek))
}

/// The lights of a frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DynLights {
    lights: Vec<DynLight>,
    /// The strength curve word ([`unpack_curve`]); 0 = the lines `level - distance`.
    curve: u32,
}

impl DynLights {
    /// The first [`MAX_LIGHTS`] lights that shine (a level above 0, at most [`MAX_LEVEL`], a finite position).
    pub fn new(lights: &[DynLight]) -> DynLights {
        let lights = lights
            .iter()
            .filter(|l| l.level > 0.0 && l.level.is_finite() && l.pos.iter().all(|v| v.is_finite()))
            .take(MAX_LIGHTS)
            .map(|l| DynLight { pos: l.pos, level: l.level.min(MAX_LEVEL), cone: l.cone.and_then(clean_cone) })
            .collect();
        DynLights { lights, curve: 0 }
    }

    /// The same lights with the strength curve word `curve` (`pack_curve`); 0 is none.
    pub fn with_curve(mut self, curve: u32) -> DynLights {
        self.curve = curve;
        self
    }

    /// The strength curve word.
    pub fn curve(&self) -> u32 {
        self.curve
    }

    pub fn is_empty(&self) -> bool {
        self.lights.is_empty()
    }

    /// The uniform block's cones: the axis in x, y, z and the reach in w; a point light's entry is 0 (the shader's "no cone").
    pub fn pack_cones(&self) -> [[f32; 4]; MAX_LIGHTS] {
        let mut out = [[0f32; 4]; MAX_LIGHTS];
        for (o, l) in out.iter_mut().zip(&self.lights) {
            if let Some(c) = l.cone {
                *o = [c.dir[0], c.dir[1], c.dir[2], c.reach];
            }
        }
        out
    }

    /// Whether any light is a cone.
    pub fn has_cones(&self) -> bool {
        self.lights.iter().any(|l| l.cone.is_some())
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

    /// The sections (chunk coordinates) light `i` can light: the sections its glow sphere (radius = level) touches and, for a cone, those the cone meets
    /// ([`cone_meets_box`], a sphere round the section against the cone). A point light touches at most 27; a cone far fewer than its reach sphere's.
    pub fn touched_sections(&self, i: usize) -> Vec<(i32, i32, i32)> {
        let l = &self.lights[i];
        let r = f64::from(l.radius());
        let range = |c: f64| (((c - r).floor() as i32) >> 4, ((c + r).floor() as i32) >> 4);
        let (x0, x1) = range(l.pos[0]);
        let (y0, y1) = range(l.pos[1]);
        let (z0, z1) = range(l.pos[2]);
        let mut out = Vec::new();
        for x in x0..=x1 {
            for y in y0..=y1 {
                for z in z0..=z1 {
                    if light_touches_box(l, [x * 16, y * 16, z * 16]) {
                        out.push((x, y, z));
                    }
                }
            }
        }
        out
    }

    /// The mask word of the section with chunk coordinates `key`: bit `i` when light `i` can light it (brute force; the renderer
    /// builds the words from [`DynLights::touched_sections`] instead).
    pub fn section_mask(&self, key: (i32, i32, i32)) -> u32 {
        let origin = [key.0.wrapping_mul(16), key.1.wrapping_mul(16), key.2.wrapping_mul(16)];
        let mut m = 0;
        for (i, l) in self.lights.iter().enumerate() {
            if light_touches_box(l, origin) {
                m |= 1 << i;
            }
        }
        m
    }
}

/// Whether the open ball of radius `r` about `c` meets the 16-block box at `origin` (the distance from the centre to the box is below `r`: a point exactly
/// `r` away gets `level - r = 0`, which is no light).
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
    d2 < r * r
}

/// Whether light `l` can light anything in the 16-block box at `origin`: its glow sphere (radius = level) touches it, or its cone meets it.
pub fn light_touches_box(l: &DynLight, origin: [i32; 3]) -> bool {
    sphere_touches_box(l.pos, f64::from(l.level), origin) || l.cone.is_some_and(|c| cone_meets_box(l.pos, c, origin))
}

/// Whether the cone (apex `apex`, the axis and reach of `c`) may light the box at `origin`. Conservative: it tests the sphere round the box (radius
/// 8 * sqrt 3) against the cone: the sphere's centre is within the reach plus the radius, and the angle of the centre off the axis is within the cone's half
/// angle plus the angle the sphere covers as seen from the apex (or the apex is inside the sphere). The lit region is the cone of half angle
/// `atan(CONE_TAN)` whose apex is moved back along the axis by `CONE_SOFT / CONE_TAN` (the width is `a * CONE_TAN + CONE_SOFT`): the angle is measured from there.
pub fn cone_meets_box(apex: [f64; 3], c: Cone, origin: [i32; 3]) -> bool {
    const RADIUS: f64 = 13.856_406_460_551_018; // 8 * sqrt(3)
    let centre = [f64::from(origin[0]) + 8.0, f64::from(origin[1]) + 8.0, f64::from(origin[2]) + 8.0];
    let v0 = [centre[0] - apex[0], centre[1] - apex[1], centre[2] - apex[2]];
    let d0 = (v0[0] * v0[0] + v0[1] * v0[1] + v0[2] * v0[2]).sqrt();
    if d0 <= RADIUS {
        return true;
    }
    if d0 - RADIUS >= f64::from(c.reach) {
        return false;
    }
    let back = f64::from(CONE_SOFT) / f64::from(CONE_TAN);
    let v = [v0[0] + f64::from(c.dir[0]) * back, v0[1] + f64::from(c.dir[1]) * back, v0[2] + f64::from(c.dir[2]) * back];
    let d = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if d <= RADIUS {
        return true;
    }
    let cos = ((v[0] * f64::from(c.dir[0]) + v[1] * f64::from(c.dir[1]) + v[2] * f64::from(c.dir[2])) / d).clamp(-1.0, 1.0);
    let half = f64::from(CONE_TAN).atan();
    let covered = (RADIUS / d).asin();
    cos.acos() < half + covered
}

/// The shader's dynamic level at a camera-relative point for the lights in `packed` that the `mask` has: `max over i of (level_i - distance_i)`, clamped at 0
/// (the fragment shader multiplies it by 16 and raises the block light to it). The distance is euclidean, with no occlusion. (At exactly the light's own place
/// the shader's cone test, which avoids a division there, gives the glow where this has the cone's peak: one point.)
pub fn shader_level(rel: [f32; 3], packed: &[[f32; 4]; MAX_LIGHTS], mask: u32) -> f32 {
    shader_level_cones(rel, packed, &[[0f32; 4]; MAX_LIGHTS], mask)
}

/// [`shader_level`] with the cones of [`DynLights::pack_cones`]: a light whose cone entry has a reach is also the brighter of its glow and its cone.
pub fn shader_level_cones(rel: [f32; 3], packed: &[[f32; 4]; MAX_LIGHTS], cones: &[[f32; 4]; MAX_LIGHTS], mask: u32) -> f32 {
    shader_level_curve(rel, packed, cones, mask, 0)
}

/// [`shader_level_cones`] under the strength curve word `curve`: a light without a cone follows [`curve_level`], the others are the line.
pub fn shader_level_curve(rel: [f32; 3], packed: &[[f32; 4]; MAX_LIGHTS], cones: &[[f32; 4]; MAX_LIGHTS], mask: u32, curve: u32) -> f32 {
    let mut d = 0f32;
    for (i, l) in packed.iter().enumerate() {
        if mask >> i & 1 != 0 {
            let v = [rel[0] - l[0], rel[1] - l[1], rel[2] - l[2]];
            let c = cones[i];
            let dist = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            d = d.max(if c[3] > 0.0 { l[3] - dist } else { curve_level(l[3], dist, curve) });
            if c[3] > 0.0 {
                d = d.max(cone_level(v, [c[0], c[1], c[2]], c[3]));
            }
        }
    }
    d
}

/// A cone as the block keeps it: a finite unit axis (normalised here) and a reach in `(0, MAX_REACH]`; None for a cone that cannot shine.
fn clean_cone(c: Cone) -> Option<Cone> {
    let len = (c.dir[0] * c.dir[0] + c.dir[1] * c.dir[1] + c.dir[2] * c.dir[2]).sqrt();
    if !c.reach.is_finite() || c.reach <= 0.0 || !len.is_finite() || len < 1.0e-6 {
        return None;
    }
    Some(Cone { dir: [c.dir[0] / len, c.dir[1] / len, c.dir[2] / len], reach: c.reach.min(MAX_REACH) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curve_word_round_trips_and_no_word_is_the_line() {
        let w = pack_curve(2.33, 1.25);
        let (b, k) = unpack_curve(w);
        assert!((b - 2.33).abs() < 0.003 && (k - 1.25).abs() < 0.0003, "{b} {k}");
        assert_eq!(pack_curve(0.0, 0.0), 0);
        for d in [0.0, 1.0, 7.5, 14.0, 15.0] {
            assert_eq!(curve_level(14.0, d, 0), (14.0f32 - d).max(0.0), "{d}");
        }
        // a curve: brighter than the line at the centre, 0 at the reach, never negative, falling
        assert!(curve_level(10.9, 0.0, w) > 10.9 + 2.0 && curve_level(10.9, 10.9, w) == 0.0 && curve_level(10.9, 12.0, w) == 0.0);
        let mut last = f32::MAX;
        for i in 0..=109 {
            let l = curve_level(10.9, i as f32 * 0.1, w);
            assert!(l <= last && l >= 0.0);
            last = l;
        }
        // a cone's light is the line whatever the word is
        let mut packed = [[0f32; 4]; MAX_LIGHTS];
        packed[0] = [0.0, 0.0, 0.0, 8.0];
        let mut cones = [[0f32; 4]; MAX_LIGHTS];
        cones[0] = [1.0, 0.0, 0.0, 28.0];
        assert_eq!(shader_level_curve([0.0, 3.0, 0.0], &packed, &cones, 1, w), shader_level_cones([0.0, 3.0, 0.0], &packed, &cones, 1));
        assert_eq!(DynLights::new(&[light(0.0, 0.0, 0.0, 8.0)]).with_curve(w).curve(), w);
    }

    fn light(x: f64, y: f64, z: f64, level: f32) -> DynLight {
        DynLight::point([x, y, z], level)
    }

    fn cone_light(x: f64, y: f64, z: f64, glow: f32, dir: [f32; 3], reach: f32) -> DynLight {
        DynLight { pos: [x, y, z], level: glow, cone: Some(Cone { dir, reach }) }
    }

    #[test]
    fn a_cone_is_bright_on_the_axis_soft_at_the_edge_and_dark_behind_and_past_its_reach() {
        let axis = [0.0, 0.0, 1.0];
        // on the axis past the ramp-in the falloff is 1 - (d / reach)^2; at the light itself the ramp-in makes it 0 (no kink at the apex)
        assert_eq!(cone_level([0.0, 0.0, 0.0], axis, 20.0), 0.0);
        assert!(cone_level([0.0, 0.0, 0.1], axis, 20.0) < 0.25);
        assert!((cone_level([0.0, 0.0, CONE_RAMP], axis, 20.0) - CONE_PEAK * (1.0 - (CONE_RAMP / 20.0).powi(2))).abs() < 1e-3);
        assert!((cone_level([0.0, 0.0, 10.0], axis, 20.0) - 15.0 * 0.75).abs() < 1e-4);
        assert!((cone_level([0.0, 0.0, 19.0], axis, 20.0) - 15.0 * (1.0 - 0.9025)).abs() < 1e-4);
        assert_eq!(cone_level([0.0, 0.0, 20.0], axis, 20.0), 0.0, "the reach is where it ends");
        assert_eq!(cone_level([0.0, 0.0, 25.0], axis, 20.0), 0.0);
        // behind the light and at right angles: nothing
        assert_eq!(cone_level([0.0, 0.0, -3.0], axis, 20.0), 0.0);
        assert_eq!(cone_level([5.0, 0.0, 0.0], axis, 20.0), 0.0);
        assert_eq!(cone_level([5.0, 0.0, 0.01], axis, 20.0), 0.0, "a point beside the light, level with it, is dark");
        // the soft edge, 10 blocks out: full strength in the core, nothing at the edge (the width there is 10 * cos * tan + CONE_SOFT), falling monotonically
        let at = |deg: f32| cone_level([deg.to_radians().sin() * 10.0, 0.0, deg.to_radians().cos() * 10.0], axis, 20.0);
        let full = 15.0 * 0.75;
        assert!((at(0.0) - full).abs() < 1e-3 && (at(5.0) - full).abs() < 0.3, "{} {}", at(0.0), at(5.0));
        assert_eq!(at(60.0), 0.0);
        let mut last = at(5.0);
        let mut first_dark = None;
        for deg in 6..=60 {
            let l = at(deg as f32);
            assert!(l <= last + 1e-4, "{deg}: {l} > {last}");
            if l == 0.0 && first_dark.is_none() {
                first_dark = Some(deg);
            }
            last = l;
        }
        assert!(first_dark.is_some_and(|d| (40..=55).contains(&d)), "the edge is a bit wider than 32 degrees near the light: {first_dark:?}");
        assert!(at(30.0) > 0.0 && at(35.0) > 0.2 * full && at(35.0) < 0.9 * full, "mid-edge: {}", at(35.0));
        // ILLUM-EDGES: sampled at the corners of 1 x 1 faces (a vertex grid), a neighbour never differs by more than 40 % of the peak, at any distance (the old
        // 11-to-32 degree edge was a step of most of the peak across one block 3 blocks from the light)
        for dist in [3.0f32, 4.0, 5.0, 8.0, 12.0] {
            let mut worst = 0.0f32;
            for iz in 0..24 {
                for ix in -14..14 {
                    let p = |x: i32, z: i32| cone_level([x as f32, 0.0, dist + z as f32], axis, 28.0);
                    worst = worst.max((p(ix, iz) - p(ix + 1, iz)).abs()).max((p(ix, iz) - p(ix, iz + 1)).abs());
                }
            }
            assert!(worst < CONE_PEAK * 0.4, "a step of {worst} between two vertices {dist} blocks out");
        }
        // a degenerate reach shines nowhere
        assert_eq!(cone_level([0.0, 0.0, 1.0], axis, 0.0), 0.0);
    }

    #[test]
    fn the_reach_of_the_three_helmet_levels_is_where_the_light_ends() {
        for reach in [12.0f32, 20.0, 28.0] {
            let on_axis = |d: f32| cone_level([0.0, 0.0, d], [0.0, 0.0, 1.0], reach);
            assert!(on_axis(reach * 0.5) > 10.0, "{reach}: still bright at half");
            assert!(on_axis(reach * 0.95) < 2.0 && on_axis(reach * 0.95) > 0.0);
            assert_eq!(on_axis(reach), 0.0);
        }
    }

    #[test]
    fn a_cone_light_keeps_its_glow_all_round_and_a_point_light_has_no_cone_entry() {
        let l = DynLights::new(&[cone_light(0.0, 0.0, 0.0, 6.0, [0.0, 0.0, 2.0], 20.0), light(50.0, 0.0, 0.0, 14.0)]);
        // (the axis is normalised)
        assert_eq!(l.lights()[0].cone.unwrap().dir, [0.0, 0.0, 1.0]);
        let p = l.pack((0.0, 0.0, 0.0));
        let c = l.pack_cones();
        assert_eq!(c[0], [0.0, 0.0, 1.0, 20.0]);
        assert_eq!(c[1], [0.0; 4]);
        assert!(l.has_cones() && !DynLights::new(&[light(0.0, 0.0, 0.0, 3.0)]).has_cones());
        // behind it the glow remains: 6 - 2 = 4; in front the cone wins: 15 * (1 - 0.09) at 6 blocks (past the ramp-in)
        assert_eq!(shader_level_cones([0.0, 0.0, -2.0], &p, &c, 0b01), 4.0);
        assert!((shader_level_cones([0.0, 0.0, 6.0], &p, &c, 0b01) - 15.0 * 0.91).abs() < 1e-4);
        // a point light beside it still lights by distance, and the cone's bit decides whether the cone counts
        assert_eq!(shader_level_cones([50.0, 0.0, 0.0], &p, &c, 0b11), 14.0);
        assert_eq!(shader_level_cones([0.0, 0.0, 10.0], &p, &c, 0b10), 0.0);
        assert!(shader_level_cones([0.0, 0.0, 10.0], &p, &c, 0b01) > 7.0);
        // without the cone block the point formula is what it was
        assert_eq!(shader_level([0.0, 0.0, 2.0], &p, 0b01), 4.0);
    }

    #[test]
    fn a_broken_cone_is_dropped_and_a_long_one_is_capped_and_its_sphere_is_its_reach() {
        let bad = [
            cone_light(0.0, 0.0, 0.0, 5.0, [0.0, 0.0, 0.0], 10.0),
            cone_light(0.0, 0.0, 0.0, 5.0, [f32::NAN, 0.0, 1.0], 10.0),
            cone_light(0.0, 0.0, 0.0, 5.0, [0.0, 0.0, 1.0], 0.0),
            cone_light(0.0, 0.0, 0.0, 5.0, [0.0, 0.0, 1.0], f32::INFINITY),
        ];
        let l = DynLights::new(&bad);
        assert_eq!(l.len(), 4, "the glow still shines");
        assert!(l.lights().iter().all(|l| l.cone.is_none() && l.radius() == 5.0));
        let long = DynLights::new(&[cone_light(8.0, 8.0, 8.0, 5.0, [1.0, 0.0, 0.0], 500.0)]);
        assert_eq!(long.lights()[0].cone.unwrap().reach, MAX_REACH);
        // a level 28 cone touches more than the 27 sections of a point light, and the walk is still the brute force
        let c = DynLights::new(&[cone_light(8.0, 70.0, 8.0, 7.0, [0.0, 0.0, 1.0], 28.0)]);
        assert_eq!(c.lights()[0].radius(), 28.0);
        let mut walked = c.touched_sections(0);
        walked.sort_unstable();
        let mut brute = Vec::new();
        for cx in -6..=6 {
            for cy in -2..=9 {
                for cz in -6..=6 {
                    if c.section_mask((cx, cy, cz)) != 0 {
                        brute.push((cx, cy, cz));
                    }
                }
            }
        }
        brute.sort_unstable();
        assert_eq!(walked, brute);
        // (a cone meets fewer sections than its reach sphere does: this one points along +z and covers 32 degrees)
        let sphere = sections_of_sphere(c.lights()[0].pos, 28.0);
        assert!(walked.len() < sphere, "{} cone sections against {sphere} in the reach sphere", walked.len());
    }

    /// How many sections the sphere of radius `r` about `c` touches.
    fn sections_of_sphere(c: [f64; 3], r: f64) -> usize {
        let mut n = 0;
        for x in -12..=12 {
            for y in -6..=12 {
                for z in -12..=12 {
                    n += usize::from(sphere_touches_box(c, r, [x * 16, y * 16, z * 16]));
                }
            }
        }
        n
    }

    /// A cone's section mask holds every place the shader lights (the cone's own level above 0), and far fewer sections than the sphere of its reach.
    #[test]
    fn a_cones_mask_holds_every_section_it_lights() {
        let dirs = [[0.0f32, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.6, 0.3, -0.74], [-0.5, 0.7, 0.5]];
        for dir in dirs {
            for (x, y, z) in [(8.0, 70.0, 8.0), (-3.7, 12.2, 40.1), (15.99, 64.0, 0.01)] {
                let l = DynLights::new(&[cone_light(x, y, z, 6.0, dir, 28.0)]);
                let (packed, cones) = (l.pack((0.0, 0.0, 0.0)), l.pack_cones());
                let mut lit_sections = std::collections::HashSet::new();
                let mut n = 0;
                for ix in -30..=30 {
                    for iy in -30..=30 {
                        for iz in -30..=30 {
                            let p = [x + f64::from(ix) * 1.0 + 0.37, y + f64::from(iy) * 1.0 + 0.11, z + f64::from(iz) * 1.0 + 0.53];
                            let rel = [p[0] as f32, p[1] as f32, p[2] as f32];
                            if shader_level_cones(rel, &packed, &cones, 1) > 0.0 {
                                n += 1;
                                let key = ((p[0].floor() as i32) >> 4, (p[1].floor() as i32) >> 4, (p[2].floor() as i32) >> 4);
                                assert_eq!(l.section_mask(key) & 1, 1, "a lit point {p:?} in section {key:?} is outside the mask (cone {dir:?} at {x} {y} {z})");
                                lit_sections.insert(key);
                            }
                        }
                    }
                }
                assert!(n > 1000, "the sampling lights something");
                let sphere_sections = sections_of_sphere([x, y, z], 28.0);
                assert!(l.touched_sections(0).len() < sphere_sections, "{} against {sphere_sections}", l.touched_sections(0).len());
            }
        }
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
