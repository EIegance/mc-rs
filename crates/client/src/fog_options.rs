//! The fog options (slice VK-FOG; **not vanilla**, an extension of the options file `gfx_options.rs` reads): fog presets as in OptiFine's
//! "Fog Start", and a custom fog curve. Vanilla's fog stays the default.
//!
//! Keys:
//! - `fog_mode=vanilla|preset|curve` (default `vanilla`).
//! - `fog_start=off|0.8|0.6|0.4|0.2` (default `0.8`; used by `fog_mode=preset`): where the render-distance fog begins as a fraction of its end
//!   (OptiFine: start = fraction x end; 0.2 is the thickest). `off` draws no render-distance fog.
//! - `fog_curve=x:y,x:y,...` (default `0.25:0,1:1`, vanilla's linear fog; used by `fog_mode=curve`, **Vulkan renderer only**): x is the distance from
//!   the player as a share of the fog's end (0 to 1, the end of the render distance), y the fog amount (0 none, 1 full thickness). 2 to 16 points,
//!   x strictly increasing, piecewise linear; before the first point the amount is the first y, after the last point the last y.
//!
//! Only the render-distance fog (`GameRenderer.setupFog` of the overworld, clouds included) changes: the fog in liquids and under Blindness, the
//! sky's fog (mode -1) and the Nether's and the End's thick fog are the game's. The GL renderer keeps its fixed-function fog: it takes `preset`
//! (a linear start and end, exactly) and draws `curve` as `vanilla`.
//!
//! [`FogCurve`] is the parser and evaluator the later in-game curve editor (VK-UI) uses.

use std::fmt;

/// The most points a curve has (the shaders' uniform block holds 16).
pub const MAX_CURVE_POINTS: usize = 16;

/// The `fog_mode` choices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FogMode {
    /// Vanilla's linear fog: from a quarter of the render distance to its end.
    #[default]
    Vanilla,
    /// OptiFine's "Fog Start": linear from `fog_start` x end to the end, or no fog.
    Preset,
    /// The custom curve (Vulkan renderer only; the GL renderer draws vanilla).
    Curve,
}

impl FogMode {
    pub fn parse(v: &str) -> Option<FogMode> {
        match v.trim().to_ascii_lowercase().as_str() {
            "vanilla" => Some(FogMode::Vanilla),
            "preset" => Some(FogMode::Preset),
            "curve" => Some(FogMode::Curve),
            _ => None,
        }
    }

    #[allow(dead_code)] // the options page of VK-UI writes the file
    pub fn key(self) -> &'static str {
        match self {
            FogMode::Vanilla => "vanilla",
            FogMode::Preset => "preset",
            FogMode::Curve => "curve",
        }
    }
}

/// The `fog_start` choices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FogStart {
    /// No render-distance fog.
    Off,
    /// Starts at 0.8 of the end (the thinnest fog).
    #[default]
    P08,
    P06,
    P04,
    /// Starts at 0.2 of the end (the thickest fog).
    P02,
}

impl FogStart {
    #[allow(dead_code)] // the options page of VK-UI lists them
    /// The choices, in the order of the launcher's list.
    pub const ALL: [FogStart; 5] = [FogStart::Off, FogStart::P08, FogStart::P06, FogStart::P04, FogStart::P02];

    pub fn parse(v: &str) -> Option<FogStart> {
        match v.trim().to_ascii_lowercase().as_str() {
            "off" => Some(FogStart::Off),
            "0.8" => Some(FogStart::P08),
            "0.6" => Some(FogStart::P06),
            "0.4" => Some(FogStart::P04),
            "0.2" => Some(FogStart::P02),
            _ => None,
        }
    }

    #[allow(dead_code)] // the options page of VK-UI writes the file
    pub fn key(self) -> &'static str {
        match self {
            FogStart::Off => "off",
            FogStart::P08 => "0.8",
            FogStart::P06 => "0.6",
            FogStart::P04 => "0.4",
            FogStart::P02 => "0.2",
        }
    }

    /// Where the fog starts as a fraction of its end; none for `off`.
    pub fn fraction(self) -> Option<f32> {
        match self {
            FogStart::Off => None,
            FogStart::P08 => Some(0.8),
            FogStart::P06 => Some(0.6),
            FogStart::P04 => Some(0.4),
            FogStart::P02 => Some(0.2),
        }
    }
}

/// A fog curve: fog amount against the distance as a share of the fog's end. Validated: 2 to [`MAX_CURVE_POINTS`] points, x and y in 0 to 1,
/// x strictly increasing.
#[derive(Clone, Debug, PartialEq)]
pub struct FogCurve {
    points: Vec<(f32, f32)>,
}

// (every coordinate is finite: the constructor refuses anything else)
impl Eq for FogCurve {}

impl Default for FogCurve {
    /// Vanilla's linear fog: none up to a quarter of the end, full at the end.
    fn default() -> FogCurve {
        FogCurve { points: vec![(0.25, 0.0), (1.0, 1.0)] }
    }
}

impl fmt::Display for FogCurve {
    /// The `x:y,x:y,...` text of the options file.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, (x, y)) in self.points.iter().enumerate() {
            if i > 0 {
                f.write_str(",")?;
            }
            write!(f, "{x}:{y}")?;
        }
        Ok(())
    }
}

impl FogCurve {
    /// True when the amount is 0 at every distance (every point at 0): the curve draws no fog.
    pub fn is_clear(&self) -> bool {
        self.points.iter().all(|&(_, y)| y == 0.0)
    }

    /// The curve through `points`, or what is wrong with them.
    pub fn new(points: Vec<(f32, f32)>) -> Result<FogCurve, String> {
        if points.len() < 2 {
            return Err(format!("needs at least 2 points, has {}", points.len()));
        }
        if points.len() > MAX_CURVE_POINTS {
            return Err(format!("has {} points, at most {MAX_CURVE_POINTS}", points.len()));
        }
        for (i, &(x, y)) in points.iter().enumerate() {
            if !(0.0..=1.0).contains(&x) {
                return Err(format!("point {}: x {x} is not from 0 to 1", i + 1));
            }
            if !(0.0..=1.0).contains(&y) {
                return Err(format!("point {}: y {y} is not from 0 to 1", i + 1));
            }
            if i > 0 && x <= points[i - 1].0 {
                return Err(format!("point {}: x {x} does not come after the previous x {}", i + 1, points[i - 1].0));
            }
        }
        Ok(FogCurve { points })
    }

    /// Parses `x:y,x:y,...` (spaces around the numbers are fine).
    pub fn parse(text: &str) -> Result<FogCurve, String> {
        let mut points = Vec::new();
        for (i, part) in text.split(',').enumerate() {
            let part = part.trim();
            let (x, y) = part.split_once(':').ok_or_else(|| format!("point {} '{part}' is not x:y", i + 1))?;
            let num = |s: &str| s.trim().parse::<f32>().map_err(|_| format!("point {} '{part}' has a coordinate that is not a number", i + 1));
            points.push((num(x)?, num(y)?));
        }
        FogCurve::new(points)
    }

    #[cfg_attr(not(feature = "vulkan"), allow(dead_code))] // the Vulkan renderer's shaders and the editor of VK-UI read the points
    pub fn points(&self) -> &[(f32, f32)] {
        &self.points
    }

    #[allow(dead_code)] // the curve editor of VK-UI draws it
    /// The fog amount (0 none, 1 full) at `x`, the distance as a share of the fog's end. Flat before the first point and after the last.
    pub fn amount(&self, x: f32) -> f32 {
        let first = self.points[0];
        let mut y = first.1;
        for seg in self.points.windows(2) {
            let (a, b) = (seg[0], seg[1]);
            if x >= a.0 {
                let t = ((x - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
                y = a.1 * (1.0 - t) + b.1 * t;
            }
        }
        y
    }
}

/// The fog options as parsed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FogOptions {
    pub mode: FogMode,
    pub start: FogStart,
    pub curve: FogCurve,
}

/// Whether `key` is one of the fog keys (so the options file does not warn about it).
#[cfg(test)]
pub fn is_fog_key(key: &str) -> bool {
    matches!(key, "fog_mode" | "fog_start" | "fog_curve")
}

/// The fog options from the file / environment values: a bad value warns once and keeps the default.
pub fn resolve(value: &dyn Fn(&str) -> Option<String>, warnings: &mut Vec<String>) -> FogOptions {
    let mut o = FogOptions::default();
    if let Some(v) = value("fog_mode") {
        match FogMode::parse(&v) {
            Some(m) => o.mode = m,
            None => warnings.push(format!("fog_mode '{v}' is not vanilla, preset or curve, using vanilla")),
        }
    }
    if let Some(v) = value("fog_start") {
        match FogStart::parse(&v) {
            Some(s) => o.start = s,
            None => warnings.push(format!("fog_start '{v}' is not off, 0.8, 0.6, 0.4 or 0.2, using 0.8")),
        }
    }
    if let Some(v) = value("fog_curve") {
        match FogCurve::parse(&v) {
            Ok(c) => o.curve = c,
            Err(e) => warnings.push(format!("fog_curve '{v}': {e}, using 0.25:0,1:1")),
        }
    }
    o
}

/// What `GameRenderer.setupFog` does with the render-distance fog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FogPlan {
    /// Vanilla's start (a quarter of `far`) and end (`far`).
    Vanilla,
    /// No fog.
    Off,
    /// Linear from `start` to `end`.
    Linear { start: f32, end: f32 },
    /// The custom curve over `0..far` (Vulkan only).
    Curve,
}

impl FogOptions {
    /// The plan for the render-distance fog of distance `far`. `curve_supported`: the renderer can draw the curve (Vulkan); without it the
    /// curve mode is vanilla.
    pub fn plan(&self, far: f32, curve_supported: bool) -> FogPlan {
        match self.mode {
            FogMode::Vanilla => FogPlan::Vanilla,
            // (PT9-FOGCURVE: a curve with no fog anywhere is "fog off": factor 1 either way, but no per-fragment curve work)
            FogMode::Curve if curve_supported && self.curve.is_clear() => FogPlan::Off,
            FogMode::Curve if curve_supported => FogPlan::Curve,
            FogMode::Curve => FogPlan::Vanilla,
            FogMode::Preset => match self.start.fraction() {
                None => FogPlan::Off,
                Some(f) => FogPlan::Linear { start: far * f, end: far },
            },
        }
    }
}

/// The Vulkan emulator's private `GL_FOG_MODE` value for the curve (`render_vk::fog_curve::MODE_CURVE`; a test pins them equal): the game sets it
/// only while [`crate::vk_backend::fog_curve_active`].
pub const GL_FOG_MODE_CURVE: u32 = 0x7F10;

/// The linear fog range that draws no fog (`fog_start=off`): a start and end so far away that GL's `(end - c) / (end - start)` is 1 clamped
/// everywhere in the world.
pub const OFF_RANGE: (f32, f32) = (1.0e8, 2.0e8);

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-6
    }

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let m: Vec<(String, String)> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        move |k| m.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone())
    }

    #[test]
    fn the_defaults_are_vanilla() {
        let mut w = Vec::new();
        let o = resolve(&env(&[]), &mut w);
        assert_eq!(o, FogOptions::default());
        assert_eq!((o.mode, o.start), (FogMode::Vanilla, FogStart::P08));
        assert!(w.is_empty());
        assert_eq!(o.plan(256.0, true), FogPlan::Vanilla);
        // the default curve is vanilla's linear fog: none to a quarter, full at the end
        let c = FogCurve::default();
        assert_eq!((c.amount(0.0), c.amount(0.25), c.amount(1.0)), (0.0, 0.0, 1.0));
        assert!(close(c.amount(0.625), 0.5));
    }

    #[test]
    fn the_modes_and_starts_parse_in_any_case() {
        for (t, m) in [("vanilla", FogMode::Vanilla), (" Preset ", FogMode::Preset), ("CURVE", FogMode::Curve)] {
            assert_eq!(FogMode::parse(t), Some(m), "{t}");
            assert_eq!(FogMode::parse(m.key()), Some(m));
        }
        assert_eq!(FogMode::parse("thick"), None);
        for s in FogStart::ALL {
            assert_eq!(FogStart::parse(s.key()), Some(s));
        }
        assert_eq!(FogStart::parse(" OFF "), Some(FogStart::Off));
        for bad in ["0.5", "1", "", "0.20", "on"] {
            assert_eq!(FogStart::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_bad_value_warns_once_and_keeps_the_default() {
        for (key, val) in [("fog_mode", "thick"), ("fog_start", "0.5"), ("fog_curve", "0:0")] {
            let mut w = Vec::new();
            let o = resolve(&env(&[(key, val)]), &mut w);
            assert_eq!(o, FogOptions::default(), "{key}");
            assert_eq!(w.len(), 1, "{key}: {w:?}");
            assert!(w[0].contains(key), "{w:?}");
        }
    }

    #[test]
    fn the_keys_are_known_to_the_file() {
        assert!(is_fog_key("fog_mode") && is_fog_key("fog_start") && is_fog_key("fog_curve"));
        assert!(!is_fog_key("fog_scale") && !is_fog_key("fog"));
    }

    #[test]
    fn the_presets_map_to_a_linear_start_of_the_fraction_of_the_end() {
        let at = |start| FogOptions { mode: FogMode::Preset, start, curve: FogCurve::default() }.plan(256.0, false);
        assert_eq!(at(FogStart::Off), FogPlan::Off);
        for (s, f) in [(FogStart::P08, 0.8f32), (FogStart::P06, 0.6), (FogStart::P04, 0.4), (FogStart::P02, 0.2)] {
            assert_eq!(at(s), FogPlan::Linear { start: 256.0 * f, end: 256.0 }, "{s:?}");
        }
        // the thickest preset starts the fog the earliest
        let FogPlan::Linear { start: thick, .. } = at(FogStart::P02) else { panic!() };
        let FogPlan::Linear { start: thin, .. } = at(FogStart::P08) else { panic!() };
        assert!(thick < thin);
        // the fraction follows the (shortened) end the game passes
        assert_eq!(FogOptions { mode: FogMode::Preset, start: FogStart::P04, ..Default::default() }.plan(50.0, true), FogPlan::Linear { start: 20.0, end: 50.0 });
        // the off range is far beyond any world
        assert!(OFF_RANGE.0 > 1.0e6 && OFF_RANGE.1 > OFF_RANGE.0);
    }

    #[test]
    fn the_curve_mode_needs_a_renderer_that_draws_it() {
        let o = FogOptions { mode: FogMode::Curve, ..Default::default() };
        assert_eq!(o.plan(128.0, true), FogPlan::Curve);
        assert_eq!(o.plan(128.0, false), FogPlan::Vanilla);
    }

    #[test]
    fn a_curve_without_fog_plans_as_fog_off() {
        let clear = FogCurve::parse("0:0,0.5:0,1:0").unwrap();
        assert!(clear.is_clear());
        let o = FogOptions { mode: FogMode::Curve, curve: clear, ..Default::default() };
        assert_eq!(o.plan(128.0, true), FogPlan::Off);
        // GL does not draw the curve: vanilla, as before
        assert_eq!(o.plan(128.0, false), FogPlan::Vanilla);
        // any fog anywhere keeps the curve
        let faint = FogCurve::parse("0:0,1:0.01").unwrap();
        assert!(!faint.is_clear());
        assert_eq!(FogOptions { mode: FogMode::Curve, curve: faint, ..Default::default() }.plan(128.0, true), FogPlan::Curve);
    }

    #[test]
    fn a_curve_parses_from_points_with_spaces() {
        let c = FogCurve::parse("0:0, 0.5 : 0.25 ,1:1").unwrap();
        assert_eq!(c.points(), &[(0.0, 0.0), (0.5, 0.25), (1.0, 1.0)]);
        assert_eq!(c.to_string(), "0:0,0.5:0.25,1:1");
        // the text round-trips
        assert_eq!(FogCurve::parse(&c.to_string()).unwrap(), c);
        let d = FogCurve::parse("0.1:0.3,0.33333334:0.7").unwrap();
        assert_eq!(FogCurve::parse(&d.to_string()).unwrap(), d);
    }

    #[test]
    fn a_curve_is_refused_for_each_fault() {
        for (text, why) in [
            ("", "x:y"),
            ("0:0", "at least 2"),
            ("0:0,", "x:y"),
            ("0:0,,1:1", "x:y"),
            ("0:0,1", "x:y"),
            ("0:0,a:1", "not a number"),
            ("0:0,1:", "not a number"),
            ("0:0,1.5:1", "x 1.5"),
            ("-0.1:0,1:1", "x -0.1"),
            ("0:0,1:1.2", "y 1.2"),
            ("0:-1,1:1", "y -1"),
            ("0.5:0,0.5:1", "does not come after"),
            ("0.6:0,0.5:1", "does not come after"),
            ("nan:0,1:1", "not from 0 to 1"),
            ("0:0,1:inf", "not from 0 to 1"),
        ] {
            let e = FogCurve::parse(text).unwrap_err();
            assert!(e.contains(why), "'{text}': {e}");
        }
        let many: Vec<String> = (0..=MAX_CURVE_POINTS).map(|i| format!("{}:0.5", i as f32 / 16.0)).collect();
        assert!(FogCurve::parse(&many.join(",")).unwrap_err().contains("at most 16"));
        assert!(FogCurve::parse(&many[..MAX_CURVE_POINTS].join(",")).is_ok());
    }

    #[test]
    fn the_curve_is_piecewise_linear_and_flat_outside() {
        let c = FogCurve::parse("0.2:0,0.6:0.5,1:1").unwrap();
        assert_eq!((c.amount(0.0), c.amount(0.2)), (0.0, 0.0));
        assert!(close(c.amount(0.4), 0.25));
        assert!(close(c.amount(0.6), 0.5));
        assert!(close(c.amount(0.8), 0.75));
        assert_eq!((c.amount(1.0), c.amount(3.0)), (1.0, 1.0));
        // a first point above zero holds its value from the player outwards; a last point below 1 holds to the end
        let d = FogCurve::parse("0.2:0.3,0.8:0.6").unwrap();
        assert_eq!((d.amount(0.0), d.amount(0.2)), (0.3, 0.3));
        assert!(close(d.amount(0.5), 0.45));
        assert_eq!((d.amount(0.8), d.amount(1.0)), (0.6, 0.6));
    }

    #[test]
    fn the_client_curve_equals_the_renderers() {
        // (the same loop in two crates: the client's is for the editor, the renderer's feeds the shaders)
        #[cfg(feature = "vulkan")]
        {
            let c = FogCurve::parse("0:0.1,0.3:0.1,0.7:0.9,0.9:1").unwrap();
            assert_eq!(GL_FOG_MODE_CURVE, render_vk::fog_curve::MODE_CURVE);
            let r = render_vk::fog_curve::Curve::new(c.points()).unwrap();
            for i in 0..=120 {
                let x = i as f32 / 100.0;
                assert_eq!(c.amount(x), r.amount(x), "{x}");
            }
        }
    }
}
