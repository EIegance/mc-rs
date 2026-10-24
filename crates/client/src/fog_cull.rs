//! Fog culling (LOWEND-FOG; Sodium's fog occlusion): a terrain section whose every vertex lies at or past the end of the linear fog is drawn as pure fog
//! colour, so the native Vulkan terrain leaves it out. `WorldRenderer::render_pass` marks such a section a *ghost* (`SectionDraw::ghost`, SOD-6): it draws
//! nothing but keeps its place in the pass' order, so every other section is drawn exactly as before.
//!
//! `fog_cull = off | exact | on` (default `exact`: the picture is the same byte for byte):
//! - `off` is vanilla's draw: every section is drawn.
//! - `on` (a look option) leaves out every section wholly past the fog end. What the framebuffer then holds there is the clear colour, which is the fog colour
//!   (`GameRenderer.setupClearColor` sets both from the same value), plus whatever the sky drew behind: in the overworld the sky dome, which is blue
//!   above the horizon, so a mountain past the fog end that vanilla shows as fog colour shows as sky.
//! - `exact` leaves out only the sections where the result is the same pixel: nothing is drawn behind them that is not the fog colour already. That is
//!   the whole Nether (no sky is drawn there) and the Short and Tiny render distances (`renderSky` is not called). Where a sky is drawn it leaves out
//!   nothing (see [`Sky::Drawn`]).
//!
//! The fog must be the fixed-function linear fog measured from the eye (`GL_NV_fog_distance` radial, the original's look on NVIDIA): then the factor is exactly
//! 0 wherever the distance is at least the end. Exp fog (liquids) and the curve never saturate, the planar distance is not the box distance.

/// The `fog_cull` choices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Vanilla: every section is drawn.
    Off,
    /// Only where the picture stays the same.
    #[default]
    Exact,
    /// Everywhere past the fog end (the sky shows instead of fog colour where it draws).
    On,
}

impl Mode {
    pub fn parse(v: &str) -> Option<Mode> {
        match v.trim().to_ascii_lowercase().as_str() {
            "off" => Some(Mode::Off),
            "exact" => Some(Mode::Exact),
            "on" => Some(Mode::On),
            _ => None,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Exact => "exact",
            Mode::On => "on",
        }
    }
}

use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};

/// `MC_GFX_DIFF=fog_cull` / `MC_GFX_BENCH`: the mode forced for a test (0 none, 1 off, 2 exact, 3 on).
static FORCE: AtomicU8 = AtomicU8::new(0);
/// Sections the terrain passes tested against the plan, and of them left out (the counts of `MC_GFX_DIFF`).
pub static TESTED: AtomicU64 = AtomicU64::new(0);
pub static CULLED: AtomicU64 = AtomicU64::new(0);

/// Forces the mode for a differential test (None: the option decides).
pub fn force(mode: Option<Mode>) {
    FORCE.store(mode.map_or(0, |m| 1 + m as u8), Ordering::Relaxed);
}

/// The mode in force: the test's, else the option's.
pub fn mode() -> Mode {
    match FORCE.load(Ordering::Relaxed) {
        1 => Mode::Off,
        2 => Mode::Exact,
        3 => Mode::On,
        _ => crate::gfx_options::fog_cull(),
    }
}

/// How far (blocks) a section's vertices can lie outside its 16 x 16 x 16 cell (fluids, plants, fences, the 1.000001 scale) plus how far the fog's eye can
/// be from the camera the sections are sorted by (third person back by up to 4 blocks, view bobbing, the hurt camera): a section is left out only when the
/// nearest point of its cell grown by [`CELL_SLACK`] is [`EYE_SLACK`] past the fog end.
pub const CELL_SLACK: f64 = 4.0;
pub const EYE_SLACK: f64 = 4.0;

/// What the fog the game set up is, for the decision.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogFacts {
    pub linear: bool,
    pub radial: bool,
    pub start: f32,
    pub end: f32,
}

/// What `renderSky` draws behind the terrain, for the exact mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sky {
    /// Nothing: the Nether (`renderSky` returns before its first call), or no sky is drawn at this render distance (Short and Tiny skip `renderSky`).
    None,
    /// A dome, the plane at the horizon, sun, moon, stars, the sunrise glow or a skybox: they show wherever the terrain is left out, so the fog colour does
    /// not stay. (An overworld by day shows only fog colour below the dome's 4 degrees at the farthest render distance, and a section in that sliver is
    /// left out by `on` alone: measured 0.06 % of the sections in the bench world, not worth a rule that has to follow the sun, the moon and the plane at sea
    /// level; see the decision entry.)
    Drawn,
}

/// The sky for the dimension: `sky_fog_end` is None when `renderSky` is not called at all (the Short and Tiny render distances).
pub fn sky_of(dimension: i32, sky_fog_end: Option<f32>) -> Sky {
    if dimension == -1 || sky_fog_end.is_none() {
        Sky::None
    } else {
        Sky::Drawn
    }
}

/// The sections left out this frame: those whose nearest point to the camera is past `reach`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    reach: f64,
}

impl Plan {
    /// The plan for the frame, or None when no section can be left out: mode off, a fog that does not saturate (see the module text), or the exact mode
    /// where the sky draws.
    pub fn new(mode: Mode, fog: FogFacts, sky: Sky) -> Option<Plan> {
        match mode {
            Mode::Off => return None,
            Mode::Exact if sky == Sky::Drawn => return None,
            _ => {}
        }
        let range = fog.end.is_finite() && fog.end > 0.0 && fog.end > fog.start;
        if !(fog.linear && fog.radial && range) {
            return None;
        }
        Some(Plan { reach: f64::from(fog.end) + EYE_SLACK })
    }

    /// Whether the section with origin `origin` (its 16-block cell's minimum corner) is wholly past the fog end, seen from `cam`.
    pub fn culls(&self, cam: (f64, f64, f64), origin: (i32, i32, i32)) -> bool {
        let axis = |c: f64, o: i32| {
            let lo = f64::from(o) - CELL_SLACK;
            let hi = f64::from(o) + 16.0 + CELL_SLACK;
            if c < lo {
                lo - c
            } else if c > hi {
                c - hi
            } else {
                0.0
            }
        };
        let (dx, dy, dz) = (axis(cam.0, origin.0), axis(cam.1, origin.1), axis(cam.2, origin.2));
        dx * dx + dy * dy + dz * dz >= self.reach * self.reach
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOG: FogFacts = FogFacts { linear: true, radial: true, start: 64.0, end: 256.0 };

    #[test]
    fn off_and_fogs_that_do_not_saturate_give_no_plan() {
        assert_eq!(Plan::new(Mode::Off, FOG, Sky::None), None);
        assert_eq!(Plan::new(Mode::On, FogFacts { linear: false, ..FOG }, Sky::None), None, "exp fog and the curve never reach zero");
        assert_eq!(Plan::new(Mode::On, FogFacts { radial: false, ..FOG }, Sky::None), None, "planar fog measures along the view axis");
        assert_eq!(Plan::new(Mode::On, FogFacts { end: 0.0, start: 0.0, ..FOG }, Sky::None), None);
        assert_eq!(Plan::new(Mode::On, FogFacts { start: 300.0, ..FOG }, Sky::None), None, "a range that is not one");
        assert_eq!(Plan::new(Mode::On, FogFacts { end: f32::NAN, ..FOG }, Sky::None), None);
        assert_eq!(Plan::new(Mode::On, FogFacts { end: f32::INFINITY, ..FOG }, Sky::None), None);
    }

    #[test]
    fn exact_needs_a_dimension_without_sky() {
        assert!(Plan::new(Mode::Exact, FOG, Sky::None).is_some());
        assert_eq!(Plan::new(Mode::Exact, FOG, Sky::Drawn), None);
        assert!(Plan::new(Mode::On, FOG, Sky::Drawn).is_some());
    }

    #[test]
    fn a_section_goes_only_when_all_of_it_is_past_the_end_plus_the_slack() {
        let p = Plan::new(Mode::On, FOG, Sky::None).unwrap();
        let cam = (8.0, 70.0, 8.0);
        // straight along +x: the cell's near face (grown by 4) must be 260 away
        let at = |x: i32| p.culls(cam, (x, 64, 0));
        assert!(!at(0));
        assert!(!at(8 + 260 + 4 - 1), "the grown cell still within reach");
        assert!(at(8 + 260 + 4), "the grown cell's near face is exactly 260 away");
        assert!(p.culls(cam, (-8 - 260 - 4 - 16, 64, 0)));
        // the corner of a square view is further than its sides: the diagonal section is out where the axis one is in
        let side = 240;
        assert!(!p.culls(cam, (side, 64, 0)));
        assert!(p.culls(cam, (side, 64, side)));
        // high above counts too
        assert!(p.culls((8.0, 64.0 + 300.0, 8.0), (0, 0, 0)));
    }

    #[test]
    fn only_the_nether_and_a_render_distance_without_a_sky_have_nothing_behind_the_terrain() {
        assert_eq!(sky_of(-1, Some(204.8)), Sky::None);
        assert_eq!(sky_of(0, None), Sky::None, "Short and Tiny skip renderSky");
        assert_eq!(sky_of(0, Some(204.8)), Sky::Drawn);
        assert_eq!(sky_of(1, Some(204.8)), Sky::Drawn, "the End's skybox");
    }
}
