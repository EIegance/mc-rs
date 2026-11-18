//! LOD L5 (V2-3, `docs/extensions/lod/ZOOM.md`): detail by the real field of view.
//!
//! The level rule ([`crate::select::level_for_distance`]) measures a voxel in pixels with a focal length. Before L5 that number was fixed: a 70 degree
//! vertical field of view on 1080 rows ([`ref_focal_px`], 771 px). Now it is that number times the frame's **zoom factor** `tan(35°) / tan(fov / 2)`,
//! `fov` the frame's real vertical field of view, shaped by [`shape`]: up to [`DEAD_END`] it is exactly 1 (vanilla's FOV option is 70..110, so normal
//! play, sprinting, a drawn bow and the water's 60/70 never change a level: the picture at the normal FOV is the one of before), then it ramps
//! continuously to the raw factor at [`FULL_FROM`] and follows it up to [`MAX_FACTOR`].
//!
//! Two consumers, one rule:
//! - **the GPU walk** (`render-vk` `lod::cull`, the level morph) takes the factor every frame from the projection matrix ([`factor_of_proj`]): the level
//!   switch distances and the morph bands move smoothly with the zoom's glide, and a finer node is drawn only where all four children are ready (the
//!   coarser one stays drawn otherwise), so nothing pops in a hole;
//! - **the CPU plan** ([`select_planned`]) decides what is meshed and resident: the base (the rule at factor 1, everywhere) plus the **view cone**
//!   ([`ZoomSel`]): nodes touching the horizontal footprint of the frustum are selected at the zoomed focal. The plan's factor and footprint come from the
//!   narrower of the current and the target field of view (a zoom press refines at once, a glide out keeps the finer nodes until the frame no longer
//!   wants them), the factor rounded up to a quarter octave; the cone's direction is rounded to [`YAW_STEP`] and widened by it. The extra nodes are
//!   capped ([`EXTRA_NODES`]): over the cap the factor drops by half octaves until it fits.
//!
//! `MC_LOD_ZOOM=0` turns it off ([`enabled`]): factor 1 everywhere, no cone (A/B).

use crate::hash::FxSet;
use crate::select::{select, Node, SelectParams};

/// The reference half field of view (degrees): the one the base rule was tuned for (vanilla's "Normal", 70).
pub const REF_HALF_FOV_DEG: f64 = 35.0;
/// Raw factors up to this are 1 (the narrowest vanilla FOV without a zoom: 70 x 0.85 for a drawn bow is 1.225, the water's 60 is 1.213).
pub const DEAD_END: f64 = 1.25;
/// From here the factor is the raw one; between [`DEAD_END`] and this it ramps linearly from 1 (continuous, monotone).
pub const FULL_FROM: f64 = 1.5;
/// The largest factor (zoom 10 at 70 degrees is 11.4).
pub const MAX_FACTOR: f64 = 12.0;
/// Leaves a zoomed plan may hold beyond the base plan's (column nodes; a surface column is ~3-5 sections: ~6-10 k sections, ~10-25 % of the table).
pub const EXTRA_NODES: usize = 2048;
/// The cone's direction is rounded to this many degrees (a plan every 2 degrees of head turn while zoomed) and widened by it on each side.
pub const YAW_STEP: f64 = 2.0;
/// The cone's half-angle is rounded up to this many degrees.
pub const HALF_STEP: f64 = 1.0;

/// The focal length (pixels) of the base rule: 540 / tan(35°), a 70 degree field of view on a 1080 pixel high screen.
pub fn ref_focal_px() -> f64 {
    540.0 / REF_HALF_FOV_DEG.to_radians().tan()
}

/// `MC_LOD_ZOOM=0` turns the zoom detail off (factor 1, no cone); anything else or unset: on.
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("MC_LOD_ZOOM").ok().as_deref() != Some("0"))
}

/// The zoom factor a raw factor gives (see the module doc): 1 up to [`DEAD_END`], a linear ramp to [`FULL_FROM`], then the raw factor up to [`MAX_FACTOR`].
/// NaN and anything at or below [`DEAD_END`] give exactly 1.
pub fn shape(raw: f64) -> f64 {
    if raw.is_nan() || raw <= DEAD_END {
        1.0
    } else if raw < FULL_FROM {
        1.0 + (raw - DEAD_END) * (FULL_FROM - 1.0) / (FULL_FROM - DEAD_END)
    } else {
        raw.min(MAX_FACTOR)
    }
}

/// The raw factor of a vertical field of view (degrees): `tan(35°) / tan(fov / 2)`; 1 for a field of view outside (0, 180).
pub fn raw_factor_of_fov(fov_y_deg: f64) -> f64 {
    if !(fov_y_deg > 0.0 && fov_y_deg < 180.0) {
        return 1.0;
    }
    REF_HALF_FOV_DEG.to_radians().tan() / (fov_y_deg * 0.5).to_radians().tan()
}

/// The shaped factor of a vertical field of view (degrees).
pub fn factor_of_fov(fov_y_deg: f64) -> f64 {
    shape(raw_factor_of_fov(fov_y_deg))
}

/// The shaped factor of a perspective projection, from its y scale (`m[5]` of a column-major `gluPerspective` matrix = `1 / tan(fov / 2)`); 1 for a
/// y scale that is not positive (an orthographic or broken matrix).
pub fn factor_of_proj(m5: f64) -> f64 {
    if m5.is_nan() || m5 <= 0.0 {
        return 1.0;
    }
    shape(m5 * REF_HALF_FOV_DEG.to_radians().tan())
}

/// The plan's factor: `f` rounded up to a quarter octave (the plan follows a zoom glide in a few steps, never below what the frame wants); 1 for 1.
pub fn plan_factor(f: f64) -> f64 {
    if f.is_nan() || f <= 1.0 {
        return 1.0;
    }
    ((f.log2() * 4.0).ceil() / 4.0).exp2().min(MAX_FACTOR)
}

/// The half-angle (radians) of the horizontal footprint of a view frustum: the largest angle between the look direction's azimuth and the azimuth of a
/// ray through the screen, for a vertical field of view `fov_y_deg`, an aspect `aspect` (width / height) and the look direction's pitch (degrees, either
/// sign). `tan = tan(hh) cos(v) / cos(|pitch| + v)` with `v` the half vertical and `hh` the half horizontal field of view; pi when the frustum holds the
/// vertical (every azimuth is seen).
pub fn footprint_half(fov_y_deg: f64, aspect: f64, pitch_deg: f64) -> f64 {
    let v = (fov_y_deg.clamp(0.1, 179.0) * 0.5).to_radians();
    let tan_hh = aspect.max(0.01) * v.tan();
    let tilt = pitch_deg.abs().to_radians() + v;
    if tilt >= 89.5f64.to_radians() {
        return std::f64::consts::PI;
    }
    (tan_hh * v.cos() / tilt.cos()).atan()
}

/// The view cone of a zoomed plan: the selection uses `focal x factor` for the nodes that touch the wedge of half-angle `half` (radians, pi = all
/// around) round the azimuth `yaw_deg` (vanilla's yaw: 0 looks along +z, 90 along -x).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZoomSel {
    pub factor: f64,
    pub yaw_deg: f64,
    pub half: f64,
}

impl ZoomSel {
    /// The plan's cone for a frame: `forward` the camera's look direction in world space (any length), `fov_now` / `fov_target` the vertical field of
    /// view on screen and the one the zoom glides to (degrees), `aspect` width / height. None when neither asks for more detail than the base.
    /// Both the factor (rounded up, [`plan_factor`]) and the footprint (widened by [`YAW_STEP`], rounded up to [`HALF_STEP`]) come from the narrower of
    /// the two: a zoom press plans the arrived view at once (and the glide in plans nothing more), a glide out keeps the screen's finer nodes until it no
    /// longer wants them. The direction is rounded to [`YAW_STEP`].
    pub fn plan(forward: [f64; 3], fov_now: f64, fov_target: f64, aspect: f64) -> Option<ZoomSel> {
        let fov = if fov_now.is_finite() && fov_now < fov_target { fov_now } else { fov_target };
        let factor = plan_factor(factor_of_fov(fov));
        if factor <= 1.0 {
            return None;
        }
        let [fx, fy, fz] = forward;
        let flat = fx.hypot(fz);
        if !(flat.is_finite() && fy.is_finite()) {
            return None;
        }
        let pitch = fy.atan2(flat).to_degrees();
        let raw = footprint_half(fov, aspect, pitch);
        let step = HALF_STEP.to_radians();
        let half = if raw >= std::f64::consts::PI || flat < 1e-6 {
            std::f64::consts::PI
        } else {
            (((raw + YAW_STEP.to_radians()) / step).ceil() * step).min(std::f64::consts::PI)
        };
        // (vanilla: x = -sin(yaw), z = cos(yaw))
        let yaw = if flat < 1e-6 { 0.0 } else { (-fx).atan2(fz).to_degrees() };
        let yaw_q = ((yaw / YAW_STEP).round() * YAW_STEP).rem_euclid(360.0);
        Some(ZoomSel { factor, yaw_deg: yaw_q, half })
    }

    /// The look direction on the ground, (x, z), unit length.
    pub fn dir(&self) -> (f64, f64) {
        let r = self.yaw_deg.to_radians();
        (-r.sin(), r.cos())
    }

    /// Whether node `n` may touch the cone seen from (cx, cz): conservative (the node's circumscribed circle against the wedge), true for the node the
    /// camera stands in or next to.
    pub fn touches(&self, n: Node, cx: f64, cz: f64) -> bool {
        if self.half >= std::f64::consts::PI {
            return true;
        }
        let (x0, z0, x1, z1) = n.rect();
        let r = (x1 - x0) as f64 * std::f64::consts::FRAC_1_SQRT_2;
        let (dx, dz) = ((x0 + x1) as f64 * 0.5 - cx, (z0 + z1) as f64 * 0.5 - cz);
        let d = dx.hypot(dz);
        if d <= r {
            return true;
        }
        let (ux, uz) = self.dir();
        let off = ((dx * ux + dz * uz) / d).clamp(-1.0, 1.0).acos();
        off <= self.half + (r / d).asin()
    }
}

/// What a plan selects: the leaves (nearest first), the ones beyond the base selection (`zoomed`, finer than the base rule: the view cone's extra
/// nodes, nearest first) and the factor the cone was selected with (1: no cone).
#[derive(Clone, Debug, PartialEq)]
pub struct Planned {
    pub leaves: Vec<Node>,
    pub zoomed: Vec<Node>,
    pub factor: f64,
}

/// The selection of a plan with its view cone (`p.zoom`): exactly [`select`] without one; with one, the base leaves where the cone is not and finer
/// leaves where it is, the zoomed leaves at most `budget` (the factor drops by half octaves until they fit; down to 1, the base alone).
pub fn select_planned(p: &SelectParams, budget: usize) -> Planned {
    let base_params = SelectParams { zoom: None, ..*p };
    let Some(z) = p.zoom.filter(|z| z.factor > 1.0) else {
        return Planned { leaves: select(&base_params), zoomed: Vec::new(), factor: 1.0 };
    };
    let base = select(&base_params);
    let base_set: FxSet<Node> = base.iter().copied().collect();
    let mut f = z.factor.min(MAX_FACTOR);
    while f > 1.0 + 1e-9 {
        let q = SelectParams { zoom: Some(ZoomSel { factor: f, ..z }), ..*p };
        let leaves = select(&q);
        let zoomed: Vec<Node> = leaves.iter().copied().filter(|n| !base_set.contains(n)).collect();
        if zoomed.len() <= budget {
            return Planned { leaves, zoomed, factor: f };
        }
        f *= std::f64::consts::FRAC_1_SQRT_2;
    }
    Planned { leaves: base, zoomed: Vec::new(), factor: 1.0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::select::level_for_distance;

    const ASPECT: f64 = 16.0 / 9.0;

    fn params(max: f64, zoom: Option<ZoomSel>) -> SelectParams {
        SelectParams { zoom, ..SelectParams::new(0.5, 0.5, None, max, 2.0) }
    }

    /// The finest drawn level over the block (x, z) in a selection.
    fn level_at(leaves: &[Node], x: f64, z: f64) -> u8 {
        leaves.iter().find(|n| n.distance(x, z) == 0.0).map(|n| n.level).expect("a leaf over the block")
    }

    #[test]
    fn the_factor_is_exactly_one_at_every_normal_field_of_view() {
        // vanilla's FOV option 70..110, sprinting (x1.15), a drawn bow (x0.85), the water (60/70), and the projection of 70 degrees
        for fov in [70.0, 80.0, 90.0, 110.0, 70.0 * 1.15, 110.0 * 1.15, 70.0 * 0.85, 60.0, 179.0] {
            assert_eq!(factor_of_fov(fov), 1.0, "fov {fov}");
            assert_eq!(factor_of_proj(1.0 / (fov * 0.5f64).to_radians().tan()), 1.0, "fov {fov}");
        }
        for bad in [0.0, -5.0, f64::NAN, 180.0, 400.0] {
            assert_eq!(factor_of_fov(bad), 1.0);
        }
        assert_eq!(factor_of_proj(0.0), 1.0);
        assert_eq!(factor_of_proj(f64::NAN), 1.0);
        assert_eq!(plan_factor(1.0), 1.0);
        assert!((ref_focal_px() - 771.2).abs() < 0.1, "{}", ref_focal_px());
    }

    #[test]
    fn the_factor_follows_the_zoom_continuously_and_monotonically() {
        // zoom 2 / 4 / 10 at 70 degrees: the raw factor
        for (div, want) in [(2.0, 2.2208), (4.0, 4.5494), (10.0, 11.448)] {
            let f = factor_of_fov(70.0 / div);
            assert!((f - want).abs() < 1e-2, "zoom {div}: {f}");
        }
        assert_eq!(factor_of_fov(1.0), MAX_FACTOR);
        // continuous across the ramp ends, monotone over a fine sweep of the field of view (narrower: never less detail)
        assert!((shape(DEAD_END + 1e-9) - 1.0).abs() < 1e-6);
        assert!((shape(FULL_FROM - 1e-9) - FULL_FROM).abs() < 1e-6);
        let mut last = 1.0;
        let mut fov = 120.0;
        while fov > 2.0 {
            let f = factor_of_fov(fov);
            assert!(f >= last - 1e-12, "fov {fov}: {f} < {last}");
            last = f;
            fov -= 0.05;
        }
        // the projection and the field of view agree
        for fov in [40.0, 30.0, 17.5, 7.0] {
            let m5 = 1.0 / (fov * 0.5f64).to_radians().tan();
            assert!((factor_of_proj(m5) - factor_of_fov(fov)).abs() < 1e-9);
        }
        // the plan rounds up to a quarter octave, never below
        for f in [1.01, 1.5, 2.2208, 4.5494, 11.0] {
            let q = plan_factor(f);
            assert!(q >= f && q < f * 2f64.powf(0.25) + 1e-9, "{f} -> {q}");
            assert_eq!(((q.log2() * 4.0).round() / 4.0).exp2(), q);
        }
    }

    /// The level rule at several fields of view: the switch distances scale with the factor (level 0 to 771 blocks at 70 degrees, 4.55 x that at 4x).
    #[test]
    fn the_level_distance_scales_with_the_field_of_view() {
        let base = ref_focal_px();
        for (fov, l0_end) in [(70.0, 771.2), (90.0, 771.2), (70.0 / 2.0, 1712.7), (70.0 / 4.0, 3508.5), (70.0 / 10.0, 8828.7)] {
            let focal = base * factor_of_fov(fov);
            assert_eq!(level_for_distance(l0_end * 0.99, focal, 2.0), 0, "fov {fov}");
            assert_eq!(level_for_distance(l0_end * 1.01, focal, 2.0), 1, "fov {fov}");
            assert_eq!(level_for_distance(l0_end * 2.02, focal, 2.0), 2, "fov {fov}");
        }
    }

    #[test]
    fn the_footprint_is_the_horizontal_half_field_of_view_level_and_widens_with_the_pitch() {
        let flat = footprint_half(70.0, ASPECT, 0.0);
        assert!((flat - (ASPECT * 35f64.to_radians().tan()).atan()).abs() < 1e-12);
        let zoomed = footprint_half(17.5, ASPECT, 0.0);
        assert!((zoomed.to_degrees() - 15.3).abs() < 0.1, "{}", zoomed.to_degrees());
        // looking up or down widens it (the screen's top corners reach round), the same for either sign; the vertical in the frustum: all around
        assert!(footprint_half(17.5, ASPECT, 40.0) > zoomed);
        assert_eq!(footprint_half(17.5, ASPECT, 40.0), footprint_half(17.5, ASPECT, -40.0));
        assert_eq!(footprint_half(17.5, ASPECT, 85.0), std::f64::consts::PI);
        assert_eq!(footprint_half(70.0, ASPECT, 60.0), std::f64::consts::PI);
    }

    #[test]
    fn the_plan_cone_rounds_the_direction_and_covers_the_screen_while_the_head_turns_a_step() {
        // no zoom, or a zoom inside the dead band: no cone
        assert_eq!(ZoomSel::plan([0.0, 0.0, 1.0], 70.0, 70.0, ASPECT), None);
        assert_eq!(ZoomSel::plan([0.0, 0.0, 1.0], 60.0, 60.0, ASPECT), None);
        // a zoom press: the target asks for it at once, while the screen is still at 70
        let z = ZoomSel::plan([0.0, 0.0, 1.0], 70.0, 17.5, ASPECT).expect("a cone");
        assert_eq!(z.factor, plan_factor(factor_of_fov(17.5)));
        assert_eq!(z.yaw_deg, 0.0);
        assert_eq!(Some(z), ZoomSel::plan([0.0, 0.0, 1.0], 17.5, 17.5, ASPECT), "the arrived view's cone, all through the glide in");
        assert_eq!(Some(z), ZoomSel::plan([0.0, 0.0, 1.0], 40.0, 17.5, ASPECT));
        // gliding out: the screen's factor holds the cone until it is back
        let out = ZoomSel::plan([0.0, 0.0, 1.0], 25.0, 70.0, ASPECT).expect("still zoomed on screen");
        assert_eq!(out.factor, plan_factor(factor_of_fov(25.0)));
        // the direction (vanilla's yaw: 90 looks along -x) rounded to the step; every view within a step's half keeps the same key
        let w = ZoomSel::plan([-1.0, 0.0, 0.0], 17.5, 17.5, ASPECT).expect("a cone");
        assert_eq!(w.yaw_deg, 90.0);
        for turn in [-0.99f64, -0.4, 0.0, 0.7, 0.99] {
            let r = (90.0 + turn).to_radians();
            let t = ZoomSel::plan([-r.sin(), 0.0, r.cos()], 17.5, 17.5, ASPECT).expect("a cone");
            assert_eq!(t, w, "turn {turn}");
            // and the screen's footprint at that direction lies inside the cone
            assert!(turn.abs().to_radians() + footprint_half(17.5, ASPECT, 0.0) <= w.half);
        }
        // straight down: all around
        assert_eq!(ZoomSel::plan([0.0, -1.0, 0.0], 17.5, 17.5, ASPECT).expect("a cone").half, std::f64::consts::PI);
    }

    #[test]
    fn touches_is_the_wedge_with_the_node_size_as_slack() {
        let z = ZoomSel { factor: 4.0, yaw_deg: 0.0, half: 10f64.to_radians() };
        let at = |l: u8, x: f64, z: f64| Node { level: l, x: (x / (32 << l) as f64).floor() as i32, z: (z / (32 << l) as f64).floor() as i32 };
        assert!(z.touches(at(0, 0.0, 1000.0), 0.5, 0.5), "straight ahead");
        assert!(z.touches(at(0, 0.0, 0.0), 0.5, 0.5), "the camera's own node");
        assert!(!z.touches(at(0, 0.0, -1000.0), 0.5, 0.5), "behind");
        assert!(!z.touches(at(0, 1000.0, 0.0), 0.5, 0.5), "to the side");
        // the edge of the wedge at 1000 blocks is ~176 blocks to the side: a level-0 node at 150 touches, one at 250 does not
        assert!(z.touches(at(0, 150.0, 1000.0), 0.5, 0.5));
        assert!(!z.touches(at(0, 250.0, 1000.0), 0.5, 0.5));
        // a big node reaching into the wedge touches though its centre is outside
        assert!(z.touches(Node { level: 4, x: 0, z: 1 }, 0.5, 0.5));
        assert!(ZoomSel { half: std::f64::consts::PI, ..z }.touches(at(0, 0.0, -1000.0), 0.5, 0.5));
    }

    /// Without a cone the planned selection is the selection, bit for bit (the picture at the normal FOV does not change).
    #[test]
    fn no_cone_is_the_base_selection() {
        for max in [640.0, 1280.0, 2048.0] {
            let p = params(max, None);
            let planned = select_planned(&p, EXTRA_NODES);
            assert_eq!(planned.leaves, select(&p));
            assert!(planned.zoomed.is_empty());
            assert_eq!(planned.factor, 1.0);
            // a factor of 1 is no cone either
            let one = params(max, Some(ZoomSel { factor: 1.0, yaw_deg: 0.0, half: 0.3 }));
            assert_eq!(select_planned(&one, EXTRA_NODES).leaves, select(&p));
        }
    }

    /// The selection at several fields of view: in the cone the level is the rule's at the zoomed focal; outside it the base's; the tiling stays whole.
    #[test]
    fn the_cone_is_refined_at_the_zoomed_focal_and_the_rest_keeps_the_base() {
        let max = 1280.0;
        let base = select(&params(max, None));
        for fov in [35.0, 17.5, 7.0] {
            let z = ZoomSel::plan([0.0, 0.0, 1.0], fov, fov, ASPECT).expect("a cone");
            let p = params(max, Some(z));
            let planned = select_planned(&p, EXTRA_NODES);
            assert_eq!(planned.factor, z.factor, "fov {fov}: within the budget");
            assert!(!planned.zoomed.is_empty());
            let focal = p.focal_px * z.factor;
            // straight ahead at 1200 blocks: the zoomed rule; at 70 degrees that is level 1 (771 < 1200 < 1542)
            assert_eq!(level_at(&base, 0.5, 1200.0), 1);
            assert_eq!(level_at(&planned.leaves, 0.5, 1200.0), level_for_distance(1199.5, focal, 2.0).min(level_at(&base, 0.5, 1200.0)), "fov {fov}");
            assert_eq!(level_at(&planned.leaves, 0.5, 1200.0), 0, "fov {fov}");
            // behind and to the side: unchanged
            for (x, zz) in [(0.5, -1200.0), (-1200.0, 0.5), (1200.0, 0.5), (900.0, -900.0)] {
                assert_eq!(level_at(&planned.leaves, x, zz), level_at(&base, x, zz), "fov {fov} at ({x}, {zz})");
            }
            // every zoomed leaf is finer than the base over its ground and touches the cone or is a child of a node that did
            for n in &planned.zoomed {
                let (x0, z0, ..) = n.rect();
                assert!(n.level < level_at(&base, x0 as f64 + 0.5, z0 as f64 + 0.5), "{n:?}");
                assert!(z.touches(n.ancestor(1), p.cx, p.cz), "{n:?}");
            }
            // no hole, no overlap: every block of the disc (short of the range's edge, where split nodes may fall outside it) is under exactly one leaf
            let mut x = -1200.0;
            while x <= 1200.0 {
                let mut zz = -1200.0;
                while zz <= 1200.0 {
                    if (x - p.cx).hypot(zz - p.cz) <= max - 96.0 {
                        let n = planned.leaves.iter().filter(|n| n.distance(x, zz) == 0.0 && {
                            let (x0, z0, x1, z1) = n.rect();
                            x >= x0 as f64 && x < x1 as f64 && zz >= z0 as f64 && zz < z1 as f64
                        }).count();
                        assert_eq!(n, 1, "fov {fov}: ({x}, {zz}) under {n} leaves");
                    }
                    zz += 53.0;
                }
                x += 53.0;
            }
        }
    }

    /// The narrower the field of view, the farther level 0 reaches in the cone, never past the range.
    #[test]
    fn narrower_fields_of_view_reach_level_zero_farther() {
        let max = 4096.0;
        let mut last = 0.0;
        for fov in [70.0, 35.0, 17.5, 10.0] {
            let p = params(max, ZoomSel::plan([0.0, 0.0, 1.0], fov, fov, ASPECT));
            let planned = select_planned(&p, usize::MAX);
            let far = planned.leaves.iter().filter(|n| n.level == 0).map(|n| n.distance(p.cx, p.cz)).fold(0.0, f64::max);
            assert!(far >= last, "fov {fov}: {far} < {last}");
            assert!(far <= max);
            let expect = ref_focal_px() * plan_factor(factor_of_fov(fov));
            // (a split level-1 node just inside the line has level-0 children up to its diagonal beyond it)
            assert!(far <= expect.min(max) + 96.0 && far >= expect.min(max) * 0.9, "fov {fov}: level 0 to {far}, the rule says {expect}");
            last = far;
        }
    }

    /// Over the budget the factor drops by half octaves; a whole-disc cone is cut down, never past the base.
    #[test]
    fn the_extra_nodes_stay_within_the_budget() {
        let all_round = ZoomSel { factor: 8.0, yaw_deg: 0.0, half: std::f64::consts::PI };
        let p = params(1280.0, Some(all_round));
        let free = select_planned(&p, usize::MAX);
        assert_eq!(free.factor, 8.0);
        assert!(free.zoomed.len() > EXTRA_NODES, "the test needs a cone over the budget: {}", free.zoomed.len());
        let capped = select_planned(&p, EXTRA_NODES);
        assert!(capped.zoomed.len() <= EXTRA_NODES, "{}", capped.zoomed.len());
        assert!(capped.factor < 8.0, "{}", capped.factor);
        // one node short of the free count: a smaller factor that still refines (the whole disc at 8x is level 0 already at 2x; at 1.41x it is not)
        let budget = free.zoomed.len() - 1;
        let less = select_planned(&p, budget);
        assert!(less.zoomed.len() <= budget && !less.zoomed.is_empty());
        assert!(less.factor > 1.0 && less.factor < 8.0, "{}", less.factor);
        // a budget of nothing: the base
        let none = select_planned(&p, 0);
        assert_eq!(none.leaves, select(&params(1280.0, None)));
        assert_eq!(none.factor, 1.0);
        // a 4x cone ahead at 80 chunks fits with room to spare
        let ahead = params(1280.0, ZoomSel::plan([0.0, 0.0, 1.0], 17.5, 17.5, ASPECT));
        let n = select_planned(&ahead, EXTRA_NODES).zoomed.len();
        assert!(n > 100 && n < EXTRA_NODES / 2, "{n}");
    }
}
