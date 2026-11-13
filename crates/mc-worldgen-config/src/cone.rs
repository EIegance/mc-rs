//! The volcano anchor (WG-VOLC, `docs/extensions/worldgen/PRESETS-2.md` 3.6): the **cone** (a terrain layer kind that lifts the ground into a
//! volcano around the centre of a region) and the **cavity** (an extra carver kind that hollows the cone out, open at the crater).
//!
//! * [`ConeSpec`] is the shape: a radius and a height drawn per region from ranges, a slope curve (`profile`), a crater bowl with its radius and
//!   depth, radial gullies and an irregular footprint (`roughness`). [`ConeGeom`] is a spec with the region's draws applied; it answers the height
//!   of the cone at an offset from the centre ([`ConeGeom::offset`]) and the radius of the outer slope at a height ([`ConeGeom::slope_radius`]).
//!   Both the terrain graph (`NodeKind::Cone`) and the cavity carver use it, so the hollow follows the slope it sits in.
//! * [`Cavity`] is the hollow: a bell under the crater, ledges (annular shelves left solid), a lava pool at the bottom.
//! * The draws of a region (`u`: its size fraction and a height fraction) and the angular noise are pure hashes of the region, never `Random`.

use serde::{Deserialize, Serialize};

/// The most region definitions a cone / cavity may name (the same limit as `layers.regions`).
const MAX_REGION_REF: u32 = crate::regions::MAX_REGIONS as u32;

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}
fn is_zero_f32(v: &f32) -> bool {
    *v == 0.0
}
fn default_profile() -> f32 {
    1.7
}
fn default_ground() -> i32 {
    64
}
fn default_radius_top() -> f32 {
    14.0
}
fn default_radius_max() -> f32 {
    70.0
}
fn default_wall() -> f32 {
    12.0
}
fn yes() -> bool {
    true
}
fn is_true(b: &bool) -> bool {
    *b
}

/// The shape of a volcano cone. All heights are blocks above the ground the cone stands on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConeSpec {
    /// Which region definition (1 = the first of `layers.regions`) the cone stands in; 0 = whichever region the column lies in.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub region: u32,
    /// The radius of the foot (blocks) of the smallest and the largest volcano; a region's size picks the place in between.
    pub radius: [f32; 2],
    /// The height of the crater rim above the ground (blocks), smallest and largest.
    pub height: [f32; 2],
    /// The slope curve: 1 = a straight cone, 1.7 (default) = steep near the top and easing out into the plain, up to 3.
    #[serde(default = "default_profile")]
    pub profile: f32,
    /// The radius of the crater bowl (blocks) and how far its floor lies under the rim.
    pub crater_radius: f32,
    pub crater_depth: f32,
    /// Radial gullies on the flanks: how many and how deep (blocks).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub gullies: u32,
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub gully_depth: f32,
    /// How irregular the foot is (0 = a circle, 0.4 = very lopsided).
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub roughness: f32,
}

impl Default for ConeSpec {
    fn default() -> Self {
        Self { region: 0, radius: [190.0, 280.0], height: [105.0, 150.0], profile: 1.7, crater_radius: 26.0, crater_depth: 34.0, gullies: 14, gully_depth: 5.0, roughness: 0.12 }
    }
}

/// splitmix64.
fn mix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// -1..1 at lattice point `i` of a ring noise.
fn lattice(key: u64, i: i64) -> f64 {
    ((mix64(key ^ (i as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f)) >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0
}

/// Smooth periodic noise (-1..1) around the circle: `k` lattice points on the full turn, smoothstep between them.
pub fn ring_noise(key: u64, theta: f64, k: i64) -> f64 {
    let t = theta.rem_euclid(std::f64::consts::TAU) / std::f64::consts::TAU * k as f64;
    let i = t.floor();
    let f = t - i;
    let f = f * f * (3.0 - 2.0 * f);
    let (a, b) = (lattice(key, i as i64 % k), lattice(key, (i as i64 + 1) % k));
    a + (b - a) * f
}

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The draws of a region the cone and the cavity both read: `u[0]` = the region's size fraction (0..1 between its smallest and largest radius),
/// `u[1]` = a height fraction of its own.
pub type RegionDraws = [f32; 2];

/// A [`ConeSpec`] with one region's draws applied.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConeGeom {
    /// The radius of the foot and the height of the rim.
    pub radius: f64,
    pub height: f64,
    pub profile: f64,
    pub crater_radius: f64,
    pub crater_depth: f64,
    gullies: f64,
    gully_depth: f64,
    roughness: f64,
    /// The region's own hash (footprint noise, gully phase).
    key: u64,
}

impl ConeSpec {
    /// The cone of the region with draws `u` and hash `key`.
    pub fn geom(&self, u: RegionDraws, key: u64) -> ConeGeom {
        let l = |r: [f32; 2], t: f32| f64::from(r[0] + (r[1] - r[0]) * t.clamp(0.0, 1.0));
        let radius = l(self.radius, u[0]).max(8.0);
        let height = l(self.height, u[1]).max(4.0);
        ConeGeom {
            radius,
            height,
            profile: f64::from(self.profile).max(1.0),
            crater_radius: f64::from(self.crater_radius).clamp(1.0, radius * 0.9),
            crater_depth: f64::from(self.crater_depth).clamp(0.0, height),
            gullies: f64::from(self.gullies),
            gully_depth: f64::from(self.gully_depth),
            roughness: f64::from(self.roughness).clamp(0.0, 0.6),
            key,
        }
    }

    /// The problems of the spec as `(path, message)`; `p` is the path of the spec. (A rim over the top of a short world is not an error: the
    /// terrain is cut at the world's top like any peak.)
    pub fn problems(&self, p: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut put = |path: String, m: String| out.push((path, m));
        let fin = |v: f32, lo: f32, hi: f32| v.is_finite() && v >= lo && v <= hi;
        if self.region > MAX_REGION_REF {
            put(format!("{p}.region"), format!("the region must be between 0 and {MAX_REGION_REF}"));
        }
        for (name, r, lo, hi) in [("radius", self.radius, 24.0, 2000.0), ("height", self.height, 8.0, 480.0)] {
            for (j, v) in r.iter().enumerate() {
                if !fin(*v, lo, hi) {
                    put(format!("{p}.{name}[{j}]"), format!("the {name} must be between {lo} and {hi} blocks (got {v})"));
                }
            }
            if r[0] > r[1] {
                put(format!("{p}.{name}"), format!("the smallest {name} ({}) must not be above the largest ({})", r[0], r[1]));
            }
        }
        if !fin(self.profile, 1.0, 3.0) {
            put(format!("{p}.profile"), format!("the slope curve must be between 1 and 3 (got {})", self.profile));
        }
        if !fin(self.crater_radius, 2.0, 400.0) {
            put(format!("{p}.crater_radius"), format!("the crater radius must be between 2 and 400 blocks (got {})", self.crater_radius));
        } else if self.crater_radius > self.radius[0] * 0.6 {
            put(format!("{p}.crater_radius"), format!("the crater ({}) may be at most 0.6 of the smallest radius ({})", self.crater_radius, self.radius[0]));
        }
        if !fin(self.crater_depth, 0.0, 300.0) {
            put(format!("{p}.crater_depth"), format!("the crater depth must be between 0 and 300 blocks (got {})", self.crater_depth));
        } else if self.crater_depth > self.height[0] - 4.0 {
            put(format!("{p}.crater_depth"), format!("the crater ({}) must stay at least 4 blocks above the ground at the lowest height ({})", self.crater_depth, self.height[0]));
        }
        if self.gullies > 40 {
            put(format!("{p}.gullies"), "at most 40 gullies".into());
        }
        if !fin(self.gully_depth, 0.0, 40.0) {
            put(format!("{p}.gully_depth"), format!("the gully depth must be between 0 and 40 blocks (got {})", self.gully_depth));
        }
        if !fin(self.roughness, 0.0, 0.4) {
            put(format!("{p}.roughness"), format!("the roughness must be between 0 and 0.4 (got {})", self.roughness));
        }
        out
    }
}

impl ConeGeom {
    /// The height of the cone (blocks above the ground) at the offset `(dx, dz)` blocks from its centre.
    pub fn offset(&self, dx: f64, dz: f64) -> f64 {
        let theta = mc_jvm::det_math::atan2(dz, dx);
        let r0 = mc_jvm::det_math::hypot(dx, dz);
        let r = if self.roughness > 0.0 { r0 / (1.0 + self.roughness * (0.7 * ring_noise(self.key, theta, 7) + 0.3 * ring_noise(self.key ^ 0x51ed, theta, 19))) } else { r0 };
        if r >= self.radius {
            return 0.0;
        }
        let (rc, big_r) = (self.crater_radius, self.radius);
        if r < rc {
            let t = r / rc;
            return (self.height - self.crater_depth) + self.crater_depth * t * t;
        }
        let f = ((1.0 - r / big_r) / (1.0 - rc / big_r)).clamp(0.0, 1.0);
        let mut off = self.height * mc_jvm::det_math::powf(f, self.profile);
        if self.gullies >= 1.0 && self.gully_depth > 0.0 {
            let span = big_r - rc;
            let env = smooth((r - rc) / (0.15 * span)) * (1.0 - smooth((r - rc) / (0.9 * span)));
            let phase = (self.key >> 7) as f64 / (1u64 << 40) as f64 * std::f64::consts::TAU;
            let g = 0.5 + 0.5 * mc_jvm::det_math::cos(self.gullies * theta + 1.5 * ring_noise(self.key ^ 0x6011, theta, 9) + phase);
            off -= self.gully_depth * g * g * g * env;
        }
        off.max(0.0)
    }

    /// The height of the crater floor at the centre (blocks above the ground).
    pub fn floor(&self) -> f64 {
        self.height - self.crater_depth
    }

    /// The height of the crater bowl at distance `r` from the centre (`r` up to the crater radius).
    pub fn bowl(&self, r: f64) -> f64 {
        let t = (r / self.crater_radius).min(1.0);
        self.floor() + self.crater_depth * t * t
    }

    /// The radius (blocks) at which the outer slope has height `h` above the ground (`radius` for 0, the crater radius at the rim); 0 above the rim.
    /// The slope is the smooth body of the cone: gullies and the footprint noise (`slack`) are not in it.
    pub fn slope_radius(&self, h: f64) -> f64 {
        if h >= self.height {
            return 0.0;
        }
        let f = mc_jvm::det_math::powf(h.max(0.0) / self.height, 1.0 / self.profile);
        self.radius * (1.0 - f * (1.0 - self.crater_radius / self.radius))
    }

    /// The most the footprint noise and the gullies can pull the surface in (blocks), for a safety margin round a hollow.
    pub fn slack(&self) -> f64 {
        self.radius * self.roughness * 0.9 + self.gully_depth
    }
}

/// The ledges of a cavity: annular shelves left solid in the hollow.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ledges {
    /// How many shelves (smallest, largest), 0..=8.
    pub count: [u32; 2],
    /// How far a shelf reaches in from the wall (blocks).
    pub depth: [f32; 2],
    /// How thick a shelf is (blocks).
    pub thickness: [f32; 2],
    /// The share of a shelf's circle that is missing (0..0.8), by angular noise.
    pub gaps: f32,
    /// A shelf is topped with grass over a layer of dirt.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub soil: bool,
}

impl Default for Ledges {
    fn default() -> Self {
        Self { count: [3, 5], depth: [4.0, 9.0], thickness: [2.0, 3.0], gaps: 0.35, soil: true }
    }
}

/// The lava pool at the bottom of a cavity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CavityLava {
    /// The lava level above the bottom of the hollow (blocks, 0 = none).
    pub level: u32,
    /// The share of the wall cells touching the lava that are obsidian instead (0..1).
    pub crust: f32,
}

impl Default for CavityLava {
    fn default() -> Self {
        Self { level: 6, crust: 0.33 }
    }
}

/// The least a ledge stands above the lava (blocks): nothing flammable grows nearer to the lava than this.
pub const LEDGE_LAVA_GAP: i32 = 10;

/// The hollow of a volcano (the `cavity` of an `ExtraKind::Cavity` carver). The carver's `min_y` is the bottom of the hollow, its `max_y` the
/// highest row it may open.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cavity {
    /// The cone this hollow sits in: copy of the Cone layer's numbers (`region` included). The Studio keeps the two equal.
    pub cone: ConeSpec,
    /// The y of the ground the cone rises from (the volcano biome's usual ground level).
    #[serde(default = "default_ground")]
    pub ground_y: i32,
    /// The radius of the opening at the crater floor and of the widest part of the hollow (blocks).
    #[serde(default = "default_radius_top")]
    pub radius_top: f32,
    #[serde(default = "default_radius_max")]
    pub radius_max: f32,
    /// The thickness of rock the hollow keeps between itself and the outside of the cone (blocks).
    #[serde(default = "default_wall")]
    pub wall_min: f32,
    #[serde(default)]
    pub ledges: Ledges,
    #[serde(default)]
    pub lava: CavityLava,
}

impl Cavity {
    pub fn new(cone: ConeSpec) -> Self {
        Self { cone, ground_y: 64, radius_top: 14.0, radius_max: 70.0, wall_min: 12.0, ledges: Ledges::default(), lava: CavityLava::default() }
    }

    /// The problems of the cavity as `(path, message)`; `p` is the path of the cavity, `min_y` / `max_y` the carver's rows.
    pub fn problems(&self, p: &str, min_y: i32, max_y: i32, max_height: i32) -> Vec<(String, String)> {
        let mut out = self.cone.problems(&format!("{p}.cone"));
        let mut put = |path: String, m: String| out.push((path, m));
        let fin = |v: f32, lo: f32, hi: f32| v.is_finite() && v >= lo && v <= hi;
        if !(20..=max_height - 8).contains(&self.ground_y) {
            put(format!("{p}.ground_y"), format!("the ground level must be between 20 and {}", max_height - 8));
        }
        if !fin(self.radius_top, 3.0, 60.0) {
            put(format!("{p}.radius_top"), format!("the opening radius must be between 3 and 60 blocks (got {})", self.radius_top));
        } else if self.radius_top >= self.cone.crater_radius {
            put(format!("{p}.radius_top"), format!("the opening ({}) must be narrower than the crater ({})", self.radius_top, self.cone.crater_radius));
        }
        if !fin(self.radius_max, 6.0, 160.0) {
            put(format!("{p}.radius_max"), format!("the hollow's radius must be between 6 and 160 blocks (got {})", self.radius_max));
        } else if self.radius_max < self.radius_top {
            put(format!("{p}.radius_max"), format!("the hollow ({}) must be at least as wide as the opening ({})", self.radius_max, self.radius_top));
        }
        if !fin(self.wall_min, 4.0, 80.0) {
            put(format!("{p}.wall_min"), format!("the wall must be between 4 and 80 blocks thick (got {})", self.wall_min));
        }
        let l = &self.ledges;
        if l.count[0] > l.count[1] || l.count[1] > 8 {
            put(format!("{p}.ledges.count"), "the number of ledges must be 0 to 8, smallest first".into());
        }
        for (name, r, lo, hi) in [("depth", l.depth, 1.0, 24.0), ("thickness", l.thickness, 1.0, 6.0)] {
            if !(fin(r[0], lo, hi) && fin(r[1], lo, hi)) || r[0] > r[1] {
                put(format!("{p}.ledges.{name}"), format!("the ledge {name} must be between {lo} and {hi} blocks, smallest first"));
            }
        }
        if !fin(l.gaps, 0.0, 0.8) {
            put(format!("{p}.ledges.gaps"), "the gap share must be between 0 and 0.8".into());
        }
        if self.lava.level > 40 {
            put(format!("{p}.lava.level"), "the lava level must be at most 40 blocks above the bottom".into());
        }
        if !fin(self.lava.crust, 0.0, 1.0) {
            put(format!("{p}.lava.crust"), "the crust share must be between 0 and 1".into());
        }
        // the hollow must fit between the bottom and the crater floor of the lowest cone, with room for ledges above the lava
        let floor_y = self.ground_y as f32 + self.cone.height[0] - self.cone.crater_depth;
        if (min_y as f32) + self.lava.level as f32 + (LEDGE_LAVA_GAP as f32) + 6.0 > floor_y && l.count[1] > 0 {
            put(format!("{p}.ledges"), format!("the ledges need at least {} blocks between the bottom ({min_y}) and the crater floor (y {floor_y}); lower the bottom or raise the cone", self.lava.level as i32 + LEDGE_LAVA_GAP + 6));
        }
        if max_y < self.ground_y + self.cone.height[1] as i32 {
            put(format!("{p}.max_y"), format!("the carver's top row ({max_y}) is below the highest crater rim (y {}); the opening would be cut off", self.ground_y + self.cone.height[1] as i32));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cone_rises_gradually_and_the_crater_is_a_bowl() {
        let g = ConeSpec::default().geom([0.5, 0.5], 99);
        // far away nothing; the foot eases in (no spike); the rim is the highest ring; the floor is the lowest point inside
        assert_eq!(g.offset(g.radius * 1.5, 0.0), 0.0);
        let rim = (0..360).map(|d| g.offset(g.crater_radius * 1.02 * mc_jvm::det_math::cos(f64::from(d).to_radians()), g.crater_radius * 1.02 * mc_jvm::det_math::sin(f64::from(d).to_radians()))).fold(0.0, f64::max);
        assert!(rim > g.height * 0.85 && rim < g.height * 1.01, "rim {rim} of {}", g.height);
        assert!((g.offset(0.0, 0.0) - g.floor()).abs() < 1e-9);
        assert!(g.offset(0.0, 0.0) < rim - g.crater_depth * 0.9);
        // the slope never steps by more than a few blocks between neighbours (a gradual rise)
        let mut worst: f64 = 0.0;
        let mut prev = g.offset(-g.radius, 3.0);
        for i in 1..=(2.0 * g.radius) as i32 {
            let v = g.offset(-g.radius + f64::from(i), 3.0);
            worst = worst.max((v - prev).abs());
            prev = v;
        }
        assert!(worst < 4.5, "steepest one-block step {worst}");
    }

    #[test]
    fn the_slope_radius_inverts_the_body() {
        let s = ConeSpec { gullies: 0, roughness: 0.0, ..ConeSpec::default() };
        let g = s.geom([0.3, 0.7], 5);
        for h in [5.0, 30.0, 60.0, 100.0] {
            let r = g.slope_radius(h);
            assert!((g.offset(r, 0.0) - h).abs() < 0.5, "h {h}: r {r} gives {}", g.offset(r, 0.0));
        }
        assert_eq!(g.slope_radius(g.height + 1.0), 0.0);
    }

    #[test]
    fn the_draws_pick_the_size() {
        let s = ConeSpec::default();
        let (a, b) = (s.geom([0.0, 0.0], 1), s.geom([1.0, 1.0], 1));
        assert!((a.radius - 190.0).abs() < 1e-6 && (b.radius - 280.0).abs() < 1e-6);
        assert!((a.height - 105.0).abs() < 1e-6 && (b.height - 150.0).abs() < 1e-6);
    }

    #[test]
    fn the_default_cavity_is_valid_and_its_pieces_are_checked() {
        let c = Cavity::new(ConeSpec::default());
        assert!(c.problems("c", 18, 254, 256).is_empty(), "{:?}", c.problems("c", 18, 254, 256));
        // the bottom too high for the ledges, the opening wider than the crater, the carver cut off under the rim
        assert!(!c.problems("c", 120, 254, 256).is_empty());
        assert!(!Cavity { radius_top: 40.0, ..c.clone() }.problems("c", 18, 254, 256).is_empty());
        assert!(!c.problems("c", 18, 150, 256).is_empty());
    }
}
