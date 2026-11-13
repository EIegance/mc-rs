//! More cave types (WG-CAVES2, `docs/decisions/pending/wg-caves2.md`): the parts of the extra carvers of [`crate::caves`] that the new kinds
//! (cheese caverns, noodle tunnels, layered sheets, tube networks, rifts, geodes, recipes, fluid zones) and their options are made of.
//!
//! * [`NoiseLayer`] / [`Combine`] / [`YFade`]: one layer of a **recipe**, a stack of noise fields that is combined into one field; the cells where
//!   the combined field is above zero are carved. Cheese, noodle, sheet and fluid zone carvers are recipes written for you
//!   ([`ExtraCarver::compiled_layers`]); the "recipe" kind is a recipe you write yourself.
//! * [`CaveRule`] / [`CaveFace`]: blocks placed on the floors, ceilings and walls of what a carver made (gravel floors, glowstone ceilings,
//!   mossy walls, cobwebs).
//! * [`RiftShape`]: the three kinds of rift (wide and shallow, deep and narrow, branching).
//!
//! Heights count rows of the carver's block array, like every height of the extra carvers (world y on the surface, `y + 128` in the deep band).

use crate::caves::{ExtraCarver, ExtraKind};
use serde::{Deserialize, Serialize};

/// The most layers one recipe has.
pub const MAX_CAVE_LAYERS: usize = 6;
/// The most surface rules one carver has.
pub const MAX_CAVE_RULES: usize = 8;

/// How a layer joins the layers before it (the first layer starts the stack, its operation is not used).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Combine {
    /// The fields are added: a cell is carved where the sum is above zero.
    #[default]
    Add,
    /// The smaller of the two: carved only where both are above zero (limits a field to a region).
    Min,
    /// The larger of the two: carved where either is above zero.
    Max,
    /// The layer is taken away where it is above zero (its negative part does nothing): pillars and walls inside a cave.
    Subtract,
}

impl Combine {
    pub const ALL: [Combine; 4] = [Combine::Add, Combine::Min, Combine::Max, Combine::Subtract];

    pub fn title(self) -> &'static str {
        match self {
            Combine::Add => "Add",
            Combine::Min => "Min (both)",
            Combine::Max => "Max (either)",
            Combine::Subtract => "Subtract",
        }
    }
}

/// A ramp over the rows: strength 0 at `from`, 1 at `to` (and `from < to`). As a layer's `fade_in` the layer is weak below `from` and full from
/// `to` up; as its `fade_out` it is full below `from` and gone from `to` up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct YFade {
    pub from: i32,
    pub to: i32,
}

impl YFade {
    /// The ramp's value at a row (0 to 1, rising).
    #[inline]
    pub fn at(&self, row: f64) -> f64 {
        ((row - self.from as f64) / (self.to - self.from).max(1) as f64).clamp(0.0, 1.0)
    }
}

/// One layer of a recipe. Its field is `(n * fade - threshold) * gain`, where `n` is the layer's noise (0 to 1: smooth value noise of `octaves`
/// octaves, features `scale` blocks wide on each axis, its position pushed around by `warp` blocks; with `ridge` the thin surface where the
/// noise is 0.5 is the high part: `1 - |2n - 1|`) and `fade` the product of the two height ramps. A cell is carved where the stack's combined field
/// is above zero.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoiseLayer {
    /// Blocks per noise feature along x, y, z (4 to 512). A tall y scale makes columns, a short one layers.
    pub scale: [f64; 3],
    /// Octaves of detail (1 to 4); each has half the scale and half the weight of the one before.
    pub octaves: i32,
    /// The noise must be above this to count (-1 to 2).
    pub threshold: f64,
    /// The field's strength when it is combined (0.01 to 64).
    #[serde(default = "one")]
    pub gain: f64,
    /// Use the ridge of the noise (thin sheets and winding tunnels instead of blobs).
    #[serde(default)]
    pub ridge: bool,
    /// Domain warp: the sampling position moves up to this many blocks along each axis (0 to 64).
    #[serde(default)]
    pub warp: f64,
    /// How this layer joins the stack.
    #[serde(default)]
    pub op: Combine,
    /// The layer is weak low down and grows to full strength (rows).
    #[serde(default)]
    pub fade_in: Option<YFade>,
    /// The layer is full strength low down and dies out higher up (rows).
    #[serde(default)]
    pub fade_out: Option<YFade>,
}

fn one() -> f64 {
    1.0
}

impl NoiseLayer {
    /// A plain layer: blobs of `scale` blocks, carved where the noise is above `threshold`.
    pub fn blobs(scale: f64, threshold: f64) -> Self {
        Self { scale: [scale, scale * 0.7, scale], octaves: 2, threshold, gain: 1.0, ridge: false, warp: 0.0, op: Combine::Add, fade_in: None, fade_out: None }
    }

    /// The strength the height ramps give the layer at a row.
    #[inline]
    pub fn fade_at(&self, row: f64) -> f64 {
        let a = self.fade_in.map_or(1.0, |f| f.at(row));
        let b = self.fade_out.map_or(1.0, |f| 1.0 - f.at(row));
        a * b
    }
}

/// Which face of the cave a surface rule is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaveFace {
    /// The block under a carved cell.
    #[default]
    Floor,
    /// The block over a carved cell.
    Ceiling,
    /// The blocks beside a carved cell (not across a chunk border).
    Wall,
    /// Any of the three.
    Any,
}

impl CaveFace {
    pub const ALL: [CaveFace; 4] = [CaveFace::Floor, CaveFace::Ceiling, CaveFace::Wall, CaveFace::Any];

    pub fn title(self) -> &'static str {
        match self {
            CaveFace::Floor => "Floor",
            CaveFace::Ceiling => "Ceiling",
            CaveFace::Wall => "Walls",
            CaveFace::Any => "Any surface",
        }
    }
}

/// A rule that puts a block on the surfaces of what a carver made. Rules run in list order; for every surface block the first rule whose
/// surface, height, patch noise and chance all say yes places its block.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaveRule {
    /// The block placed (a block the generator can place: 1.6.4 ids).
    pub block: i32,
    pub surface: CaveFace,
    /// The chance per surface block (0 to 1).
    pub chance: f64,
    /// Only surface blocks in these rows (like the carver's heights).
    pub min_y: i32,
    pub max_y: i32,
    /// Patches: the rule only applies where a smooth noise of `scale` blocks is at least this (0 = everywhere, 1 = nowhere).
    #[serde(default)]
    pub threshold: f64,
    /// The width of the patches (2 to 64).
    #[serde(default = "eight")]
    pub scale: f64,
    /// Place the block in the cave air next to the surface instead of replacing the surface block (cobwebs, mushrooms).
    #[serde(default)]
    pub inside: bool,
}

fn eight() -> f64 {
    8.0
}

impl CaveRule {
    pub fn new(block: i32, surface: CaveFace, chance: f64, min_y: i32, max_y: i32) -> Self {
        Self { block, surface, chance, min_y, max_y, threshold: 0.0, scale: 8.0, inside: false }
    }
}

/// The three kinds of rift (`ExtraKind::Rifts`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiftShape {
    /// Wide and shallow: a broad winding trough, flat floored, a few blocks high.
    Wide,
    /// Deep and narrow: a slot across the whole height range.
    #[default]
    Narrow,
    /// A narrow rift with side branches.
    Branching,
}

impl RiftShape {
    pub const ALL: [RiftShape; 3] = [RiftShape::Wide, RiftShape::Narrow, RiftShape::Branching];

    pub fn title(self) -> &'static str {
        match self {
            RiftShape::Wide => "Wide and shallow",
            RiftShape::Narrow => "Deep and narrow",
            RiftShape::Branching => "Branching",
        }
    }
}

/// The noise value above which a share `share` (0 to 1) of the cells of a smooth value noise of `octaves` octaves lie: a logistic fit to the
/// bell curve those noises make around 0.5.
pub fn share_threshold(share: f64, octaves: i32) -> f64 {
    let s = if octaves <= 1 { 0.078 } else { 0.062 };
    let f = share.clamp(0.001, 0.999);
    0.5 - s * mc_jvm::det_math::ln(f / (1.0 - f))
}

impl ExtraCarver {
    /// The layers this carver's field is made of. The cheese, noodle, sheet and fluid zone kinds write theirs from `frequency`, `size`, `scale`,
    /// `spacing` and `pillars`; the recipe kind has its own list; the other kinds have none.
    pub fn compiled_layers(&self) -> Vec<NoiseLayer> {
        let share = self.frequency;
        match self.kind {
            ExtraKind::Recipe => self.recipe.clone(),
            ExtraKind::Cheese => {
                let r = self.size.max(2.0);
                let mut blob = NoiseLayer::blobs(2.0 * r, share_threshold(share.clamp(0.02, 0.6), 2));
                blob.scale = [2.0 * r, 1.3 * r, 2.0 * r];
                let span = (self.max_y - self.min_y).max(1);
                let ramp = (span / 6).clamp(2, 10);
                blob.fade_in = Some(YFade { from: self.min_y - 2, to: self.min_y + ramp });
                blob.fade_out = Some(YFade { from: self.max_y - ramp, to: self.max_y + 2 });
                let mut layers = vec![blob];
                if self.pillars > 0.0 {
                    // columns of 1.2 radii across and 8 tall; `pillars` is the share of the area they stand on (up to 40 %)
                    let mut p = NoiseLayer::blobs(1.2 * r, share_threshold(0.4 * self.pillars.clamp(0.0, 1.0), 1));
                    p.scale = [1.2 * r, 8.0 * r, 1.2 * r];
                    p.octaves = 1;
                    p.gain = 6.0;
                    p.op = Combine::Subtract;
                    layers.push(p);
                }
                layers
            }
            ExtraKind::Noodles => {
                let sp = (30.0 / self.frequency.max(0.25)).clamp(10.0, 120.0);
                let t = (1.2 * self.size / sp).min(0.45);
                let a = NoiseLayer { scale: [sp, sp * 0.8, sp], octaves: 1, threshold: 1.0 - t, gain: 1.0, ridge: true, warp: sp * 0.25, op: Combine::Add, fade_in: None, fade_out: None };
                let b = NoiseLayer { op: Combine::Min, ..a.clone() };
                vec![a, b]
            }
            ExtraKind::Sheets => {
                let wide = if self.scale > 0.0 { self.scale } else { 56.0 };
                let gap = if self.spacing > 0.0 { self.spacing } else { 14.0 };
                let t = (0.9 * self.size / gap).min(0.45);
                let sheet = NoiseLayer { scale: [wide * 2.0, gap, wide * 2.0], octaves: 1, threshold: 1.0 - t, gain: 1.0, ridge: true, warp: 0.0, op: Combine::Add, fade_in: None, fade_out: None };
                // (a very tall, wide noise limits the sheets to patches that cover about `frequency` of the area)
                let mask = NoiseLayer { scale: [wide * 1.2, 600.0, wide * 1.2], octaves: 1, threshold: share_threshold(share.clamp(0.02, 0.98), 1), gain: 8.0, ridge: false, warp: 0.0, op: Combine::Min, fade_in: None, fade_out: None };
                vec![sheet, mask]
            }
            ExtraKind::FluidZone => {
                let wide = if self.scale > 0.0 { self.scale } else { 56.0 };
                let mut z = NoiseLayer::blobs(wide, share_threshold(share.clamp(0.02, 0.98), 2));
                z.scale = [wide, wide * 0.6, wide];
                vec![z]
            }
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_share_threshold_falls_as_the_share_grows() {
        let a = share_threshold(0.1, 2);
        let b = share_threshold(0.5, 2);
        let c = share_threshold(0.9, 2);
        assert!(a > b && b > c);
        assert!((b - 0.5).abs() < 1e-9);
    }

    #[test]
    fn fades_ramp_between_their_rows() {
        let f = YFade { from: 10, to: 20 };
        assert_eq!(f.at(5.0), 0.0);
        assert_eq!(f.at(15.0), 0.5);
        assert_eq!(f.at(30.0), 1.0);
        let mut l = NoiseLayer::blobs(8.0, 0.5);
        l.fade_in = Some(f);
        l.fade_out = Some(YFade { from: 40, to: 50 });
        assert_eq!(l.fade_at(5.0), 0.0);
        assert_eq!(l.fade_at(25.0), 1.0);
        assert_eq!(l.fade_at(45.0), 0.5);
    }

    #[test]
    fn the_built_in_kinds_compile_to_layers() {
        for kind in ExtraKind::ALL {
            let e = ExtraCarver::new(kind, false);
            let n = e.compiled_layers().len();
            match kind {
                ExtraKind::Caverns | ExtraKind::NoiseCaves | ExtraKind::Shafts | ExtraKind::Rifts | ExtraKind::Geode | ExtraKind::Tubes | ExtraKind::Stamps | ExtraKind::Cavity => assert_eq!(n, 0, "{kind:?}"),
                _ => assert!((1..=MAX_CAVE_LAYERS).contains(&n), "{kind:?}: {n}"),
            }
        }
    }
}
