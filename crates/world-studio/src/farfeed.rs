//! The far field's data (ST-VK, the CPU side of the clipmap in `render_vk::studio::far`): heights and top colours of the terrain around the camera, from the
//! game's own generator (the density grid's corner columns: the server's height before caves), laid out as the
//! clipmap levels the GPU draws. The engine fills in chunks nearest-first; the levels are rebuilt as data arrives and when the camera moves a level's snap step.
//! The GPU draws only the ring a finer level does not cover, so the nearest levels matter most and appear first.
//!
//! (ST-REGEN: the heights come from the density grid's corners through `farfield.rs` (`FarEngine`), not from a full terrain pass per chunk; only the chunks a level
//! samples are made, and an edit that leaves the terrain alone (decoration, caves, ores) keeps every tile.)

use std::time::{Duration, Instant};

use mc_worldgen_config::GenConfig;
use render_vk::studio::proj::{self, ClipLevel, CLIP_SIZE};
use render_vk::studio::FarUpload;

use crate::farfield::{FarEngine, Tile};

/// Texel spacing of the finest level in blocks.
pub const BASE_SPACING: u32 = 8;
/// Marks a texel without data.
pub const NO_DATA: f32 = -1000.0;
/// The levels are rebuilt at most this often while data streams in.
const REBUILD_EVERY: Duration = Duration::from_millis(150);

/// Radius in blocks the far field reaches for a setting (`ViewLook::far`: 0 off, 1..=3 levels).
pub fn reach(levels: u8) -> f32 {
    if levels == 0 {
        0.0
    } else {
        (CLIP_SIZE * BASE_SPACING * (1 << (levels.min(3) - 1))) as f32 / 2.0
    }
}

/// What a level texel shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Texel {
    pub height: f32,
    pub color: u32,
}

/// The colour of a column: the biome's map colour lit by its height, or the sea for a column whose top is water.
pub fn texel(biome: [u8; 3], surface: u16, ground: u16) -> Texel {
    let h = surface as f32;
    let rgb = if surface > ground + 1 {
        // water over a floor: deeper is darker
        let depth = ((surface - ground) as f32 / 24.0).min(1.0);
        [(40.0 - 25.0 * depth) as u8, (95.0 - 40.0 * depth) as u8, (170.0 - 50.0 * depth) as u8]
    } else {
        // (higher ground a little lighter, to read the relief at a distance)
        let lift = ((h - 64.0) / 160.0).clamp(-0.15, 0.3);
        let f = |c: u8| ((c as f32) * (1.0 + lift)).clamp(0.0, 255.0) as u8;
        [f(biome[0]), f(biome[1]), f(biome[2])]
    };
    Texel { height: h, color: u32::from(rgb[0]) | u32::from(rgb[1]) << 8 | u32::from(rgb[2]) << 16 | 0xff00_0000 }
}

/// One level's arrays for the clipmap level `l` from `sample(x, z)`: the texel at a world block, or `None` for a column that is not known yet.
pub fn build_level(l: &ClipLevel, bias: f32, sample: impl Fn(i32, i32) -> Option<Texel>) -> (Vec<f32>, Vec<u32>, usize) {
    let n = (l.size * l.size) as usize;
    let mut heights = vec![NO_DATA; n];
    let mut colors = vec![0u32; n];
    let mut known = 0;
    for tz in 0..l.size {
        for tx in 0..l.size {
            let p = l.texel_pos(tx, tz);
            if let Some(t) = sample(p[0], p[1]) {
                let i = (tz * l.size + tx) as usize;
                heights[i] = t.height + bias;
                colors[i] = t.color;
                known += 1;
            }
        }
    }
    (heights, colors, known)
}

struct Built {
    level: ClipLevel,
    revision: u64,
    #[cfg_attr(not(test), allow(dead_code))]
    known: usize,
}

/// What one frame of feeding asks for.
pub struct Want<'a> {
    pub seed: i64,
    pub hash: &'a str,
    pub gen: &'a GenConfig,
    pub levels: u8,
    /// The camera's world position (x, z).
    pub cam: [f32; 2],
    /// The rows below world y 0 of the preview's row indices.
    pub bias: f32,
}

pub struct FarFeed {
    engine: FarEngine,
    /// The document hash and seed the engine was last told about, and the terrain key of them (what the tiles depend on).
    hash: String,
    terrain_key: String,
    built: Vec<Built>,
    last: Instant,
    levels: u8,
}

impl FarFeed {
    pub fn new() -> FarFeed {
        FarFeed { engine: FarEngine::new(FarEngine::default_threads()), hash: String::new(), terrain_key: String::new(), built: Vec::new(), last: Instant::now() - REBUILD_EVERY, levels: 0 }
    }

    /// The generator's panic of the current inputs, if one happened (shown in the view's status line).
    pub fn error(&self) -> Option<&str> {
        self.engine.error()
    }

    /// How many chunks the engine still has to make.
    #[cfg(test)]
    pub fn pending(&self) -> usize {
        self.engine.pending()
    }

    /// Texels with data per level (finest first), for the tests.
    #[cfg(test)]
    pub fn known(&self) -> Vec<usize> {
        self.built.iter().map(|b| b.known).collect()
    }

    /// One frame of feeding: asks the engine for the chunks the levels need, and uploads the levels that changed. `cam` is the camera's world position,
    /// `bias` the rows below world y 0 of the preview's row indices. Returns whether another frame is wanted (data still streams in).
    pub fn update(&mut self, push: &mut dyn FnMut(FarUpload), w: &Want) -> bool {
        let (seed, hash, gen, cam, bias) = (w.seed, w.hash, w.gen, w.cam, w.bias);
        let levels = w.levels.min(3);
        if levels == 0 {
            return false;
        }
        let hash_key = format!("{seed}|{hash}");
        if hash_key != self.hash {
            // (an edit that leaves the terrain alone keeps the tiles: the key is what the terrain stage reads)
            let terrain_key = crate::gen3d::Keys::of(seed, gen).base;
            if terrain_key != self.terrain_key {
                self.engine.set_inputs(seed, gen);
                self.terrain_key = terrain_key;
                self.built.clear();
            }
            self.hash = hash_key;
        }
        let want = proj::clip_levels(cam[0], cam[1], BASE_SPACING, CLIP_SIZE, levels as usize);
        if want.is_empty() {
            return false;
        }
        self.engine.want(&want, cam);
        self.engine.poll();
        let revision = self.engine.revision;
        let changed = self.levels != levels || want.len() != self.built.len() || want.iter().zip(&self.built).any(|(w, b)| w.origin != b.level.origin || b.revision != revision);
        if !changed || self.last.elapsed() < REBUILD_EVERY {
            return self.engine.pending() > 0 || changed;
        }
        self.last = Instant::now();
        self.levels = levels;
        self.built.clear();
        let engine = &self.engine;
        for l in &want {
            let sample = |x: i32, z: i32| {
                let t = engine.tile(x.div_euclid(16), z.div_euclid(16))?;
                let i = Tile::index(x, z);
                Some(texel(engine.color(t.biome[i]), t.surface[i], t.ground[i]))
            };
            let (heights, colors, known) = build_level(l, bias, sample);
            push(FarUpload { level: l.level, spacing: l.spacing, size: l.size, origin: l.origin, heights, colors });
            self.built.push(Built { level: *l, revision, known });
        }
        true
    }
}

impl Default for FarFeed {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reach_doubles_with_every_level() {
        assert_eq!(reach(0), 0.0);
        assert_eq!(reach(1), 512.0);
        assert_eq!(reach(2), 1024.0);
        assert_eq!(reach(3), 2048.0);
        assert_eq!(reach(9), 2048.0);
    }

    #[test]
    fn a_water_column_is_blue_and_land_is_the_biome_colour_lit_by_height() {
        let sea = texel([100, 200, 100], 62, 40);
        assert_eq!(sea.height, 62.0);
        let (r, g, b) = (sea.color & 255, sea.color >> 8 & 255, sea.color >> 16 & 255);
        assert!(b > r && b > g, "{r} {g} {b}");
        assert_eq!(sea.color >> 24, 255);
        let low = texel([100, 100, 100], 64, 64);
        let high = texel([100, 100, 100], 200, 200);
        assert!((high.color & 255) > (low.color & 255), "higher ground is lighter");
    }

    #[test]
    fn a_level_is_filled_from_the_samples_and_the_gaps_stay_empty() {
        let l = ClipLevel { level: 0, spacing: 8, size: CLIP_SIZE, origin: [0, 0] };
        // only the half with x < 64 is known
        let (h, c, known) = build_level(&l, 10.0, |x, _| (x < 64).then_some(Texel { height: 70.0, color: 0xff0000ff }));
        assert_eq!(h.len(), (CLIP_SIZE * CLIP_SIZE) as usize);
        assert_eq!(known, 8 * CLIP_SIZE as usize);
        assert_eq!(h[0], 80.0, "the bias is added");
        assert_eq!(c[0], 0xff0000ff);
        assert_eq!(h[9], NO_DATA);
        assert_eq!(c[9], 0);
    }

    #[test]
    fn the_engine_makes_the_chunks_under_the_nearest_level_first() {
        let mut feed = FarFeed::new();
        let gen = mc_worldgen_config::WorldgenConfig::vanilla().gen;
        let mut got: Vec<FarUpload> = Vec::new();
        let start = Instant::now();
        let mut again = true;
        while again && start.elapsed() < Duration::from_secs(20) {
            again = feed.update(&mut |u| got.push(u), &Want { seed: 4242, hash: "t", gen: &gen, levels: 1, cam: [0.0, 0.0], bias: 0.0 });
            if feed.pending() == 0 && !again {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let last = got.last().expect("a level was uploaded");
        assert_eq!((last.level, last.spacing, last.size), (0, BASE_SPACING, CLIP_SIZE));
        // by the end the finest level is complete
        assert_eq!(feed.known(), vec![(CLIP_SIZE * CLIP_SIZE) as usize]);
        assert!(last.heights.iter().all(|h| *h > 0.0 && *h < 256.0), "heights are terrain rows");
        // a level of zero is nothing
        assert!(!feed.update(&mut |_| panic!("no upload"), &Want { seed: 4242, hash: "t", gen: &gen, levels: 0, cam: [0.0, 0.0], bias: 0.0 }));
    }
}
