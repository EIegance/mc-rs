//! The volcano hollow (WG-VOLC, `ExtraKind::Cavity`): a bell under the crater of a cone, open at the crater, with ledges (annular shelves left solid,
//! topped with grass over dirt) and a lava pool at the bottom.
//!
//! **Pure and chunk independent.** The hollow is a function of the world position and of the regions near the chunk ([`RegionAnchor`]s, a pure
//! function of the world seed): [`Hollow::cell`] says what a block is, and the carver is a loop of it over the columns of the chunk, so two chunks
//! agree on every block of their shared border whatever order or window they were made in. Nothing here draws from a `Random`.
//!
//! The shape (`h` = a block's height above the cone's ground, `top` = the crater floor at the centre):
//! * the hollow is a bell: a flat-floored chamber at the bottom (60 % of the widest radius at the floor, the widest at 30 % of the way up), then
//!   narrowing smoothly to the opening radius at the crater floor, and a straight shaft of that radius up through the bowl to the sky;
//! * its wall noise is a ring noise round the axis and a 3D value noise, both pure hashes of the region;
//! * the bell never comes nearer than `wall_min` (plus the slack of the gullies and the lopsided foot) to the outside of the cone;
//! * ledges lie at least [`LEDGE_LAVA_GAP`] above the lava, so nothing that burns grows near it (the decoration keeps `lava_gap` as well).

use super::{hash, unit, value3, Rule, Sink};
use crate::biome::block;
use crate::math_helper::floor_d;
use crate::overworld::RegionAnchor;
use mc_worldgen_config::cone::ring_noise;
use mc_worldgen_config::{Cavity, ConeGeom, ExtraCarver, LEDGE_LAVA_GAP};

/// Block 49.
const OBSIDIAN: u8 = 49;
const SALT_CAVITY: u64 = 0x4b7c_9f1d_2a68_35e1;

/// What a block of the hollow's volume is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
    /// Not touched: the block stays what the terrain made it.
    Rock,
    /// Hollow (air, or lava below the lava level).
    Air,
    Lava,
    /// A lava cell on the wall or the floor that turned into obsidian.
    Crust,
    /// A ledge cell left solid (stone).
    Ledge,
    /// The top layer of a ledge (grass) and the layer under it (dirt).
    LedgeGrass,
    LedgeDirt,
}

struct Ledge {
    y: i32,
    thickness: i32,
    depth: f64,
    key: u64,
}

/// One volcano's hollow.
pub struct Hollow {
    geom: ConeGeom,
    key: u64,
    cx: f64,
    cz: f64,
    ground: f64,
    bottom: i32,
    top: i32,
    open_top: i32,
    radius_top: f64,
    radius_max: f64,
    wall: f64,
    slack: f64,
    lava_top: i32,
    crust: f64,
    gaps: f64,
    soil: bool,
    ledges: Vec<Ledge>,
}

impl Hollow {
    /// The hollow of the cone at `anchor`; `bottom` / `max_y` are the carver's rows.
    pub fn new(cav: &Cavity, bottom: i32, max_y: i32, anchor: &RegionAnchor) -> Self {
        let geom = cav.cone.geom(anchor.u, anchor.key);
        let ground = f64::from(cav.ground_y);
        let top = floor_d(ground + geom.floor());
        // the shaft goes on through the bowl: its floor at the opening's edge, and some blocks to spare for the ground's own noise
        let open_top = (floor_d(ground + geom.bowl(f64::from(cav.radius_top))) + 14).min(max_y);
        let lava_top = if cav.lava.level > 0 { bottom + cav.lava.level as i32 - 1 } else { bottom - 1 };
        let h = |a: i32, b: i32| hash(anchor.key, SALT_CAVITY, a, b, 0x1ed6);
        let mut ledges = Vec::new();
        let (lo, hi) = (lava_top.max(bottom) + LEDGE_LAVA_GAP + 1, top - 9);
        let (c0, c1) = (cav.ledges.count[0], cav.ledges.count[1].max(cav.ledges.count[0]));
        let n = c0 + (h(1, 0) % u64::from(c1 - c0 + 1)) as u32;
        if hi >= lo {
            let lerp = |r: [f32; 2], t: f64| f64::from(r[0]) + f64::from(r[1] - r[0]) * t;
            for i in 0..n as i32 {
                let t = (f64::from(i) + 0.15 + 0.7 * unit(h(2, i))) / f64::from(n.max(1));
                let thickness = lerp(cav.ledges.thickness, unit(h(3, i))).round().max(1.0) as i32;
                let y = lo + floor_d(f64::from(hi - lo - thickness).max(0.0) * t);
                ledges.push(Ledge { y, thickness, depth: lerp(cav.ledges.depth, unit(h(4, i))), key: h(5, i) });
            }
        }
        Self {
            geom,
            key: anchor.key,
            cx: anchor.cx,
            cz: anchor.cz,
            ground,
            bottom,
            top,
            open_top,
            radius_top: f64::from(cav.radius_top),
            radius_max: f64::from(cav.radius_max),
            wall: f64::from(cav.wall_min),
            slack: geom.slack(),
            lava_top,
            crust: f64::from(cav.lava.crust),
            gaps: f64::from(cav.ledges.gaps),
            soil: cav.ledges.soil,
            ledges,
        }
    }

    /// The farthest a block of the hollow can lie from the axis (blocks).
    pub fn reach(&self) -> f64 {
        self.radius_max * 1.3 + 2.0
    }

    /// The highest row the hollow touches.
    pub fn open_top(&self) -> i32 {
        self.open_top
    }

    /// The y of the lava's top block (below the bottom row when there is no lava).
    pub fn lava_top(&self) -> i32 {
        self.lava_top
    }

    /// The y of the crater floor at the centre.
    pub fn top(&self) -> i32 {
        self.top
    }

    /// The ledges as `(y of the bottom layer, thickness)`.
    pub fn ledge_layers(&self) -> Vec<(i32, i32)> {
        self.ledges.iter().map(|l| (l.y, l.thickness)).collect()
    }

    /// The radius of the bell at row `y` before the wall noise.
    fn bell(&self, y: f64) -> f64 {
        let span = f64::from(self.top - self.bottom).max(1.0);
        let t = ((y - f64::from(self.bottom)) / span).clamp(0.0, 1.0);
        if t < 0.3 {
            self.radius_max * (0.6 + 0.4 * mc_jvm::det_math::sin(t / 0.3 * std::f64::consts::FRAC_PI_2))
        } else {
            let s = ((t - 0.3) / 0.7).clamp(0.0, 1.0);
            let s = s * s * (3.0 - 2.0 * s);
            self.radius_max + (self.radius_top - self.radius_max) * s
        }
    }

    /// The radius of the hollow at the block `(x, y, z)` in direction `theta` (blocks from the axis).
    fn radius(&self, x: i32, y: i32, z: i32, theta: f64) -> f64 {
        let yf = f64::from(y);
        if y >= self.top {
            return self.radius_top;
        }
        let wobble = 1.0 + 0.13 * ring_noise(self.key ^ 0x7ab1, theta, 6) + 0.10 * (value3(self.key, f64::from(x), yf, f64::from(z), 10.0) - 0.5) * 2.0;
        // the outside of the cone at this height (the foot is full radius below the ground)
        let outer = self.geom.slope_radius((yf - self.ground).max(0.0)) - self.wall - self.slack;
        (self.bell(yf) * wobble).min(outer).max(self.radius_top)
    }

    /// What the block at `(x, y, z)` is. A pure function of the position.
    pub fn cell(&self, x: i32, y: i32, z: i32) -> Cell {
        if y < self.bottom || y > self.open_top {
            return Cell::Rock;
        }
        let (dx, dz) = (f64::from(x) + 0.5 - self.cx, f64::from(z) + 0.5 - self.cz);
        let r = mc_jvm::det_math::hypot(dx, dz);
        if r > self.reach() {
            return Cell::Rock;
        }
        let theta = mc_jvm::det_math::atan2(dz, dx);
        let rad = self.radius(x, y, z, theta);
        if r >= rad {
            return Cell::Rock;
        }
        // the shelves
        for l in &self.ledges {
            if y >= l.y && y < l.y + l.thickness && r > rad - l.depth && self.shelf_at(l, theta) {
                return if !self.soil {
                    Cell::Ledge
                } else if y == l.y + l.thickness - 1 {
                    Cell::LedgeGrass
                } else if y == l.y + l.thickness - 2 && l.thickness > 1 {
                    Cell::LedgeDirt
                } else {
                    Cell::Ledge
                };
            }
        }
        if y <= self.lava_top {
            // a crust where the lava meets the wall or the floor
            let on_wall = r > rad - 1.5 || y == self.bottom;
            if on_wall && self.crust > 0.0 && unit(hash(self.key, SALT_CAVITY, x, y, z)) < self.crust {
                return Cell::Crust;
            }
            return Cell::Lava;
        }
        Cell::Air
    }

    /// Whether the shelf has a piece in direction `theta` (gaps by a ring noise).
    fn shelf_at(&self, l: &Ledge, theta: f64) -> bool {
        let n = 0.7 * ring_noise(l.key, theta, 7) + 0.3 * ring_noise(l.key ^ 0x99, theta, 17);
        n > (2.0 * self.gaps - 1.0) * 0.8
    }
}

/// Carves the hollows of the anchors that belong to the carver into the sink's chunk.
pub(super) fn carve(idx: usize, e: &ExtraCarver, sink: &mut Sink) {
    let Some(cav) = e.cavity.as_ref() else { return };
    // (lava below the level is lava, the rest air; the carver's rows clip it)
    let mut rule = Rule::of(e, idx);
    rule.fill = block::FLOWING_LAVA;
    rule.fill_level = if cav.lava.level > 0 { e.min_y + cav.lava.level as i32 } else { i32::MIN };
    let anchors: Vec<RegionAnchor> = sink.anchors.iter().copied().filter(|a| cav.cone.region == 0 || a.def == cav.cone.region).collect();
    for a in &anchors {
        let hollow = Hollow::new(cav, e.min_y, e.max_y, a);
        let reach = hollow.reach();
        let (x0, x1) = ((floor_d(a.cx - reach).wrapping_sub(sink.base_x)).max(0), (floor_d(a.cx + reach).wrapping_sub(sink.base_x)).min(15));
        let (z0, z1) = ((floor_d(a.cz - reach).wrapping_sub(sink.base_z)).max(0), (floor_d(a.cz + reach).wrapping_sub(sink.base_z)).min(15));
        if x0 > x1 || z0 > z1 {
            continue;
        }
        let (y0, y1) = (hollow.bottom.max(1), hollow.open_top.min(sink.col_h - 2));
        for x in x0..=x1 {
            for z in z0..=z1 {
                let (wx, wz) = (x.wrapping_add(sink.base_x), z.wrapping_add(sink.base_z));
                let (dx, dz) = (f64::from(wx) + 0.5 - a.cx, f64::from(wz) + 0.5 - a.cz);
                if mc_jvm::det_math::hypot(dx, dz) > reach {
                    continue;
                }
                for y in y0..=y1 {
                    match hollow.cell(wx, y, wz) {
                        Cell::Rock => {}
                        Cell::Ledge => sink.put(&rule, x, z, y, block::STONE),
                        Cell::Air | Cell::Lava => sink.clear(&rule, x, z, y),
                        Cell::Crust => sink.put(&rule, x, z, y, OBSIDIAN),
                        Cell::LedgeGrass => sink.put(&rule, x, z, y, block::GRASS),
                        Cell::LedgeDirt => sink.put(&rule, x, z, y, block::DIRT),
                    }
                }
            }
        }
    }
}
