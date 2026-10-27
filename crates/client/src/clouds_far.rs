//! CLOUDS-FAR (not vanilla): clouds past the render distance, with a soft fade-out at their edge.
//!
//! Keys (off by default: the clouds, their extent and their fog are vanilla's, every GL call as it was):
//! - `clouds_far=on|off` (default off).
//! - `clouds_far_distance=8..64` (chunks, default 32): where the clouds end.
//! - `clouds_far_fade=0..100` (per cent of that distance, default 70): where the fade begins. From there to the distance the clouds turn
//!   transparent (and take the fog colour), so they end in no hard edge; 100 is a hard edge.
//! - `cloud_height=128..512` (blocks, default 128 = vanilla; WG-D6, listed here because it is the sky's one number): the height of the cloud layer. In a
//!   tall world the mountains pierce the clouds at 128; raising them puts the layer above the peaks. Independent of `clouds_far`.
//!
//! With the option on the clouds are built by the client for every frame (the grid reaches the distance, its quads inside the fade zone are
//! cut into smaller ones, every vertex carries its own alpha), the terrain's fog end does not hide them, and the projection's far plane is
//! pushed out to the distance. Under water, in lava and under Blindness the clouds are vanilla's (their fog hides them anyway).

use crate::gfx_options::{parse_bool, parse_percent, parse_ranged};

/// The keys in the order of the file.
#[cfg_attr(not(test), allow(dead_code))]
pub const KEYS: [&str; 4] = ["clouds_far", "clouds_far_distance", "clouds_far_fade", "cloud_height"];

/// `cloud_height` in blocks: the range and the default (vanilla's layer).
pub const HEIGHT_RANGE: (u16, u16) = (128, 512);
pub const DEFAULT_HEIGHT: u16 = 128;

/// `clouds_far_distance` in chunks: the range and the default.
pub const DISTANCE_RANGE: (u8, u8) = (8, 64);
pub const DEFAULT_DISTANCE: u8 = 32;
/// `clouds_far_fade` in per cent of the distance: the default.
pub const DEFAULT_FADE: u8 = 70;

/// The options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloudsFar {
    pub on: bool,
    pub distance: u8,
    pub fade: u8,
    /// `cloud_height` (WG-D6): the cloud layer's height in blocks, 128 = vanilla.
    pub height: u16,
}

impl Default for CloudsFar {
    fn default() -> Self {
        Self { on: false, distance: DEFAULT_DISTANCE, fade: DEFAULT_FADE, height: DEFAULT_HEIGHT }
    }
}

impl CloudsFar {
    /// The fade of these options: `None` when the option is off.
    pub fn plan(&self) -> Option<Fade> {
        self.on.then(|| Fade::new(self.distance, self.fade))
    }
}

/// The options from the file / environment values: a bad value warns once and keeps the default.
pub fn resolve(value: &dyn Fn(&str) -> Option<String>, warnings: &mut Vec<String>) -> CloudsFar {
    let mut o = CloudsFar::default();
    if let Some(v) = value("clouds_far") {
        match parse_bool(&v) {
            Some(b) => o.on = b,
            None => warnings.push(format!("clouds_far '{v}' is not on or off, using off")),
        }
    }
    if let Some(v) = value("clouds_far_distance") {
        match parse_ranged(&v, DISTANCE_RANGE.0, DISTANCE_RANGE.1, 'c') {
            Some(n) => o.distance = n,
            None => warnings.push(format!("clouds_far_distance '{v}' is not {} to {}, using {DEFAULT_DISTANCE}", DISTANCE_RANGE.0, DISTANCE_RANGE.1)),
        }
    }
    if let Some(v) = value("clouds_far_fade") {
        match parse_percent(&v) {
            Some(n) => o.fade = n,
            None => warnings.push(format!("clouds_far_fade '{v}' is not 0 to 100, using {DEFAULT_FADE}")),
        }
    }
    if let Some(v) = value("cloud_height") {
        match v.trim().parse::<u16>().ok().filter(|n| (HEIGHT_RANGE.0..=HEIGHT_RANGE.1).contains(n)) {
            Some(n) => o.height = n,
            None => warnings.push(format!("cloud_height '{v}' is not {} to {}, using {DEFAULT_HEIGHT}", HEIGHT_RANGE.0, HEIGHT_RANGE.1)),
        }
    }
    o
}

/// The file's text of every key, in the order of [`KEYS`].
pub fn entries(o: &CloudsFar) -> Vec<(String, String)> {
    vec![
        ("clouds_far".into(), if o.on { "on" } else { "off" }.into()),
        ("clouds_far_distance".into(), o.distance.to_string()),
        ("clouds_far_fade".into(), o.fade.to_string()),
        ("cloud_height".into(), o.height.to_string()),
    ]
}

/// How the clouds fade: the distances in blocks, measured on the ground from the camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fade {
    /// Where the fade begins.
    pub start: f32,
    /// Where the clouds end (alpha 0).
    pub end: f32,
}

/// The pieces a quad inside the fade zone is cut into along each side (the fade is per vertex).
pub const FANCY_PIECES: i32 = 4;
/// The same for the fast clouds' 32-block squares (16 blocks to a piece: the fast clouds have no cells to hide a coarser fade in, but are many).
pub const FAST_PIECES: i32 = 2;

impl Fade {
    pub fn new(distance_chunks: u8, fade_percent: u8) -> Fade {
        let end = f32::from(distance_chunks) * 16.0;
        Fade { start: end * f32::from(fade_percent) / 100.0, end }
    }

    /// The share of the clouds' alpha left at `d` blocks: 1 up to the start, 0 from the end, a smooth step between.
    pub fn factor(&self, d: f32) -> f32 {
        if d >= self.end {
            0.0
        } else if d <= self.start {
            1.0
        } else {
            let t = (self.end - d) / (self.end - self.start);
            t * t * (3.0 - 2.0 * t)
        }
    }

    /// The factor at the point (`x`, `z`) in blocks from the camera.
    pub fn at(&self, x: f32, z: f32) -> f32 {
        self.factor(x.hypot(z))
    }

    /// The smallest and the largest distance of the rectangle `[x0, x1] x [z0, z1]` (blocks from the camera).
    pub fn span(x0: f32, x1: f32, z0: f32, z1: f32) -> (f32, f32) {
        let near = |a: f32, b: f32| if a <= 0.0 && b >= 0.0 { 0.0 } else { a.abs().min(b.abs()) };
        let far = |a: f32, b: f32| a.abs().max(b.abs());
        (near(x0, x1).hypot(near(z0, z1)), far(x0, x1).hypot(far(z0, z1)))
    }

    /// What a rectangle needs: `None` when it lies wholly past the end (nothing to draw), else the number of pieces per side (1 when the
    /// whole of it is before the start).
    pub fn pieces(&self, x0: f32, x1: f32, z0: f32, z1: f32, cut: i32) -> Option<i32> {
        let (near, far) = Fade::span(x0, x1, z0, z1);
        if near >= self.end {
            None
        } else if far > self.start {
            Some(cut)
        } else {
            Some(1)
        }
    }

    /// The far plane the projection needs for the clouds to reach the end: they are drawn up to `end` blocks away on the ground.
    pub fn far_plane(&self) -> f32 {
        self.end * 1.05 + 64.0
    }
}

/// The fast clouds' grid: `renderClouds` steps `var3` = 32 blocks over `[-256, 256)`; here over `[-half, half)`, `half` a whole number of 32s
/// that holds the end.
pub fn fast_half(end: f32) -> i32 {
    ((end / 32.0).ceil() as i32).max(1) * 32
}

/// The fancy clouds' `var25`: the cells (96 blocks each) run `-n + 1 ..= n`, so the cells on the side the grid is short on still reach the end.
pub fn fancy_cells(end: f32) -> i32 {
    (end / 96.0).ceil() as i32 + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(file: &str, env: &[(&str, &str)]) -> (CloudsFar, Vec<String>) {
        let map: std::collections::HashMap<String, String> =
            file.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).collect();
        let mut w = Vec::new();
        let env: std::collections::HashMap<String, String> = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let o = resolve(&|k| env.get(k).or_else(|| map.get(k)).cloned(), &mut w);
        (o, w)
    }

    #[test]
    fn off_by_default_with_the_documented_defaults() {
        let (o, w) = opts("", &[]);
        assert_eq!((o.on, o.distance, o.fade, w.len()), (false, 32, 70, 0));
        assert!(o.plan().is_none());
        assert!(CloudsFar { on: true, ..o }.plan().is_some());
    }

    /// WG-D6: the cloud layer's height is vanilla's 128 by default and takes 128 to 512; the draw reads it through `gfx_options::cloud_height`.
    #[test]
    fn the_cloud_height_is_vanillas_unless_set_between_128_and_512() {
        assert_eq!(opts("", &[]).0.height, 128);
        assert_eq!(f32::from(DEFAULT_HEIGHT), 128.0f32, "the draw's `height - camera y + 0.33` starts from vanilla's constant bit for bit");
        assert_eq!(opts("cloud_height=300", &[]).0.height, 300);
        assert_eq!(opts("", &[("cloud_height", "512")]).0.height, 512);
        for bad in ["127", "513", "high", "-4", "12.5"] {
            let (o, w) = opts(&format!("cloud_height={bad}"), &[]);
            assert_eq!((o.height, w.len()), (128, 1), "{bad}");
            assert!(w[0].contains("cloud_height"));
        }
        // the far clouds' plan is not touched by it
        assert!(opts("cloud_height=400", &[]).0.plan().is_none());
    }

    #[test]
    fn the_keys_parse_and_a_bad_value_warns_and_keeps_the_default() {
        let (o, w) = opts("clouds_far=on\nclouds_far_distance=48\nclouds_far_fade=0", &[]);
        assert_eq!((o.on, o.distance, o.fade, w.len()), (true, 48, 0, 0));
        assert_eq!(opts("", &[("clouds_far_distance", "9")]).0.distance, 9);
        for (line, key) in [("clouds_far=maybe", "clouds_far"), ("clouds_far_distance=7", "clouds_far_distance"), ("clouds_far_distance=65", "clouds_far_distance"), ("clouds_far_fade=101", "clouds_far_fade")] {
            let (o, w) = opts(line, &[]);
            assert_eq!(w.len(), 1, "{line}: {w:?}");
            assert!(w[0].contains(key));
            assert_eq!(o, CloudsFar::default(), "{line}");
        }
        let e = entries(&CloudsFar { on: true, distance: 20, fade: 5, height: 128 });
        assert_eq!(e.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), KEYS);
        assert_eq!(e[1].1, "20");
    }

    #[test]
    fn the_fade_is_one_before_the_start_zero_at_the_end_and_smooth_between() {
        let f = Fade::new(32, 70);
        assert_eq!((f.start, f.end), (358.4, 512.0));
        assert_eq!((f.factor(0.0), f.factor(358.4), f.factor(512.0), f.factor(9999.0)), (1.0, 1.0, 0.0, 0.0));
        let mid = f.factor((f.start + f.end) / 2.0);
        assert!((mid - 0.5).abs() < 1e-6, "{mid}");
        let mut last = 1.0;
        for i in 0..=100 {
            let v = f.factor(f.start + (f.end - f.start) * i as f32 / 100.0);
            assert!(v <= last + 1e-6 && (0.0..=1.0).contains(&v));
            last = v;
        }
        // a fade of 100 is a hard edge, one of 0 starts at the camera
        let hard = Fade::new(8, 100);
        assert_eq!((hard.factor(127.9), hard.factor(128.0)), (1.0, 0.0));
        let all = Fade::new(8, 0);
        assert_eq!((all.factor(0.0), all.factor(128.0)), (1.0, 0.0));
        assert!(all.factor(64.0) < 1.0 && all.factor(64.0) > 0.0);
        assert!((f.at(300.0, 400.0) - f.factor(500.0)).abs() < 1e-6);
    }

    #[test]
    fn a_rectangle_is_dropped_cut_or_kept_by_its_distances() {
        let f = Fade::new(8, 50);
        // wholly inside the start, across the fade zone, wholly past the end
        assert_eq!(f.pieces(-10.0, 10.0, -10.0, 10.0, 4), Some(1));
        assert_eq!(f.pieces(40.0, 100.0, 0.0, 50.0, 4), Some(4));
        assert_eq!(f.pieces(-200.0, -130.0, -20.0, 20.0, 4), None);
        // the camera inside the rectangle: the near distance is zero
        assert_eq!(Fade::span(-5.0, 5.0, -5.0, 5.0).0, 0.0);
        assert_eq!(Fade::span(30.0, 40.0, 40.0, 50.0), (50.0, (40.0f32).hypot(50.0)));
    }

    #[test]
    fn the_grids_reach_the_end_and_the_far_plane_passes_it() {
        assert_eq!(fast_half(512.0), 512);
        assert_eq!(fast_half(513.0), 544);
        assert_eq!(fast_half(128.0), 128);
        // vanilla's fast grid is 256, its fancy var25 is 4
        assert!(fancy_cells(128.0) >= 3);
        // the short side (cells -n+1 ..) reaches the end
        for end in [128.0f32, 512.0, 1024.0] {
            let n = fancy_cells(end);
            assert!(((n - 1) * 96) as f32 >= end, "{end} {n}");
        }
        let f = Fade::new(64, 70);
        assert!(f.far_plane() > f.end);
    }
}
