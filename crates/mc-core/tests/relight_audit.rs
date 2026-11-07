//! RELIGHT-AUDIT: the light engine of `server-relight` over the world's real rows. Random block edits (stone, air, glass, leaves, water,
//! lava, glowstone, torches, shafts dug into the Deep, towers built above 256) in a vanilla-height world and in a deep + tall world
//! (-128..512), the option on; after every few edits every cell of every lit chunk is compared with light computed from scratch
//! (sky 15 at and above the stored height, emission of the blocks, brightest neighbour less the opacity, `findLight`'s rules).
//!
//! `RELIGHT_FUZZ_SEEDS=N` (default 3), `RELIGHT_FUZZ_STEPS=M` (default 90).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::chunk::Chunk;
use mc_core::chunk_bands::Band;
use mc_core::relight::{opacity_of, source, Kind};
use mc_core::world::{ChunkSource, LightType, World};
use mc_worldgen_config::{GenConfig, WorldBounds};
use std::sync::Arc;

struct Lcg(u64);
impl Lcg {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
    fn range(&mut self, lo: i32, hi: i32) -> i32 {
        lo + self.next((hi - lo) as u64) as i32
    }
}

fn env_n(name: &str, default: u64) -> u64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

/// A 64-block stone plain, grass on top (sky light made); bedrock at the bottom.
fn flat_chunk(cx: i32, cz: i32) -> Chunk {
    let mut blocks = [0u8; 256];
    for (y, b) in blocks.iter_mut().enumerate().take(64) {
        *b = if y == 0 { 7 } else if y > 62 { 2 } else { 1 };
    }
    let mut c = Chunk::from_flat_layers(&blocks, &[0u8; 256], cx, cz, true);
    c.populate_height_map(true);
    c.terrain_populated = true;
    c
}

fn new_world(bounds: WorldBounds) -> World {
    new_world_with(bounds, true)
}

fn new_world_with(bounds: WorldBounds, on: bool) -> World {
    let mut w = World::new(true);
    w.source = Some(Box::new(ChunkSource::with_config(9009, WorldGeneratorType::Default, false, Arc::new(GenConfig::default()))));
    w.set_bounds(bounds);
    if !bounds.is_vanilla() {
        w.enable_deep_generation();
    }
    w.do_mob_spawning = false;
    w.seed_unpinned(9009);
    w.server_relight = on;
    w
}

/// 4 x 4 flat chunks -1..=2 are lit (the ring of -2 / 3 makes them ready; the ring itself is never lit).
fn fresh(bounds: WorldBounds) -> World {
    fresh_with(bounds, true)
}

fn fresh_with(bounds: WorldBounds, on: bool) -> World {
    let mut w = new_world_with(bounds, on);
    for cx in -2..=2 {
        for cz in -2..=2 {
            w.insert_chunk(flat_chunk(cx, cz));
        }
    }
    if !bounds.is_vanilla() {
        for cx in -2..=2 {
            for cz in -2..=2 {
                for band in Band::ALL {
                    w.make_band_readable(cx, cz, band);
                }
            }
        }
    }
    if on {
        w.server_relight_queue_loaded();
    }
    w
}

/// The chunks the engine owns (option on: the lit ones) or, with the option off, the ones vanilla keeps right (the inner 2 x 2: it bails
/// out of an update whose 17-block area is not loaded, so the ring round them is not held to it).
fn owned(w: &World) -> Vec<(i32, i32)> {
    if w.server_relight {
        w.chunk_map().iter().filter(|(_, c)| c.light_lit).map(|(&k, _)| k).collect()
    } else {
        vec![(0, 0), (1, 0), (0, 1), (1, 1)]
    }
}

/// Light from scratch over the lit chunks of the world.
struct Reference {
    x0: i32,
    z0: i32,
    w: i32,
    d: i32,
    y0: i32,
    h: i32,
    ids: Vec<i32>,
    light: [Vec<u8>; 2],
}

impl Reference {
    fn at(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        let (lx, lz, ly) = (x - self.x0, z - self.z0, y - self.y0);
        if lx < 0 || lz < 0 || ly < 0 || lx >= self.w || lz >= self.d || ly >= self.h {
            return None;
        }
        Some(((ly * self.d + lz) * self.w + lx) as usize)
    }

    fn build(w: &World) -> Self {
        let lit: Vec<(i32, i32)> = if w.server_relight { owned(w) } else { w.chunk_map().keys().copied().collect() };
        let (minx, maxx) = (lit.iter().map(|k| k.0).min().unwrap(), lit.iter().map(|k| k.0).max().unwrap());
        let (minz, maxz) = (lit.iter().map(|k| k.1).min().unwrap(), lit.iter().map(|k| k.1).max().unwrap());
        let (y0, y1) = (w.min_y(), w.max_y());
        let (wd, dp, h) = ((maxx - minx + 1) * 16, (maxz - minz + 1) * 16, y1 - y0);
        let n = (wd * dp * h) as usize;
        let mut r = Reference { x0: minx * 16, z0: minz * 16, w: wd, d: dp, y0, h, ids: vec![-1; n], light: [vec![0; n], vec![0; n]] };
        let mut heights = vec![0i32; (wd * dp) as usize];
        for &(cx, cz) in &lit {
            let c = w.chunk(cx, cz).unwrap();
            for lz in 0..16 {
                for lx in 0..16 {
                    let (x, z) = (cx * 16 + lx, cz * 16 + lz);
                    heights[((z - r.z0) * wd + (x - r.x0)) as usize] = c.height_map[(lz << 4 | lx) as usize];
                    for y in y0..y1 {
                        let i = r.at(x, y, z).unwrap();
                        r.ids[i] = c.get_block(lx, y, lz);
                    }
                }
            }
        }
        let dirs = [(-1, 0, 0), (1, 0, 0), (0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1)];
        for (k, kind) in [Kind::Sky, Kind::Block].into_iter().enumerate() {
            if kind == Kind::Sky && !w.has_sky_light {
                continue;
            }
            let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); 16];
            for z in r.z0..r.z0 + dp {
                for x in r.x0..r.x0 + wd {
                    let hh = heights[((z - r.z0) * wd + (x - r.x0)) as usize];
                    for y in y0..y1 {
                        let i = r.at(x, y, z).unwrap();
                        if r.ids[i] < 0 {
                            continue;
                        }
                        let s = source(kind, r.ids[i], y, hh).clamp(0, 15);
                        r.light[k][i] = s as u8;
                        if s > 1 {
                            buckets[s as usize].push(i);
                        }
                    }
                }
            }
            for l in (2..=15usize).rev() {
                while let Some(i) = buckets[l].pop() {
                    if r.light[k][i] as usize != l {
                        continue;
                    }
                    let ly = i as i32 / (r.d * r.w);
                    let lz = i as i32 / r.w % r.d;
                    let lx = i as i32 % r.w;
                    for (dx, dy, dz) in dirs {
                        let Some(j) = r.at(r.x0 + lx + dx, y0 + ly + dy, r.z0 + lz + dz) else { continue };
                        if r.ids[j] < 0 {
                            continue;
                        }
                        let op = opacity_of(r.ids[j]);
                        if op >= 15 {
                            continue;
                        }
                        let nl = l as i32 - op;
                        if nl > r.light[k][j] as i32 {
                            r.light[k][j] = nl as u8;
                            if nl > 1 {
                                buckets[nl as usize].push(j);
                            }
                        }
                    }
                }
            }
        }
        r
    }
}

/// Cells of the lit chunks whose stored light differs from the reference: (kind, x, y, z, have, want).
fn wrong(w: &World) -> Vec<(char, i32, i32, i32, i32, i32)> {
    let r = Reference::build(w);
    let mut out = Vec::new();
    let mut keys = owned(w);
    keys.sort_unstable();
    for (cx, cz) in keys {
        for lz in 0..16 {
            for lx in 0..16 {
                let (x, z) = (cx * 16 + lx, cz * 16 + lz);
                for y in w.min_y()..w.max_y() {
                    let i = r.at(x, y, z).unwrap();
                    for (k, t, name) in [(0, LightType::Sky, 's'), (1, LightType::Block, 'b')] {
                        if t == LightType::Sky && !w.has_sky_light {
                            continue;
                        }
                        let have = w.get_light(t, x, y, z);
                        if have != r.light[k][i] as i32 {
                            out.push((name, x, y, z, have, r.light[k][i] as i32));
                        }
                    }
                }
            }
        }
    }
    out
}

/// Heights in the lit chunks that are not the blocks' (the highest opaque block + 1; 0 for none).
fn stale_heights(w: &World) -> Vec<(i32, i32, i32, i32)> {
    let mut out = Vec::new();
    for (cx, cz) in owned(w) {
        let c = w.chunk(cx, cz).unwrap();
        for lz in 0..16 {
            for lx in 0..16 {
                let want = (w.min_y()..w.max_y()).rev().find(|&y| mc_core::block::opacity(c.get_block(lx, y, lz)) != 0).map_or(0, |y| y + 1);
                let have = c.height_map[(lz << 4 | lx) as usize];
                if have != want {
                    out.push((cx * 16 + lx, cz * 16 + lz, have, want));
                }
            }
        }
    }
    out
}

const STONE: i32 = 1;
const GLASS: i32 = 20;
const LEAVES: i32 = 18;
const WATER: i32 = 9;
const LAVA: i32 = 11;
const GLOWSTONE: i32 = 89;
const TORCH: i32 = 50;

fn pick_block(rng: &mut Lcg) -> i32 {
    [0, 0, 0, STONE, STONE, GLASS, LEAVES, WATER, LAVA, GLOWSTONE, TORCH][rng.next(11) as usize]
}

/// A row: random, or one next to a band edge.
fn pick_y(rng: &mut Lcg, lo: i32, hi: i32) -> i32 {
    const EDGES: [i32; 18] = [-128, -127, -113, -112, -17, -16, -2, -1, 0, 1, 15, 16, 254, 255, 256, 257, 271, 511];
    if rng.next(3) == 0 {
        let y = EDGES[rng.next(EDGES.len() as u64) as usize];
        if (lo..hi).contains(&y) {
            return y;
        }
    }
    if rng.next(2) == 0 {
        rng.range(lo.max(40), hi.min(80))
    } else {
        rng.range(lo, hi)
    }
}

struct Fuzz {
    w: World,
    rng: Lcg,
    log: Vec<String>,
    lo: i32,
    hi: i32,
}

impl Fuzz {
    fn set(&mut self, x: i32, y: i32, z: i32, id: i32) {
        self.log.push(format!("set ({x},{y},{z}) = {id}"));
        self.w.set_block_with_metadata(x, y, z, id, 0, 2);
    }

    fn step(&mut self) {
        let (x, z) = (self.rng.range(-14, 46), self.rng.range(-14, 46));
        match self.rng.next(10) {
            // a shaft from the surface down (into the Deep when there is one), then maybe a lamp at the bottom
            0 => {
                let bottom = self.lo + self.rng.range(0, 40);
                for y in (bottom..64).rev() {
                    self.set(x, y, z, 0);
                }
                if self.rng.next(2) == 0 {
                    let id = [GLOWSTONE, LAVA, TORCH][self.rng.next(3) as usize];
                    self.set(x, bottom, z, id);
                }
            }
            // a tower above the plain (past 256 when the world has a high band)
            1 => {
                let top = (self.hi - 1).min(64 + self.rng.range(20, 400));
                let id = [STONE, GLASS, LEAVES][self.rng.next(3) as usize];
                for y in 64..top {
                    self.set(x, y, z, id);
                }
                if self.rng.next(2) == 0 {
                    self.set(x, top, z, GLOWSTONE);
                }
            }
            // a roof high up that shades the column, removed again later by another roll
            2 => {
                let y = self.hi - 1 - self.rng.range(0, 3);
                for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    self.set(x + dx, y, z + dz, STONE);
                }
            }
            _ => {
                let y = pick_y(&mut self.rng, self.lo, self.hi);
                let id = pick_block(&mut self.rng);
                self.set(x, y, z, id);
                if self.rng.next(3) == 0 {
                    let (dx, dz) = [(1, 0), (-1, 0), (0, 1), (0, -1)][self.rng.next(4) as usize];
                    self.set(x + dx, y, z + dz, 0);
                }
            }
        }
    }

    fn check(&self, what: &str) {
        let bad = wrong(&self.w);
        if !bad.is_empty() {
            let tail: Vec<&String> = self.log.iter().rev().take(14).collect();
            panic!("{what}: {} wrong cells, first {:?}\nlast edits (newest first): {tail:#?}", bad.len(), &bad[..bad.len().min(8)]);
        }
        let hs = stale_heights(&self.w);
        assert!(hs.is_empty(), "{what}: {} stale heights, first {:?}", hs.len(), &hs[..hs.len().min(5)]);
    }
}

fn run(bounds: WorldBounds, seed: u64, steps: u64) {
    run_with(bounds, seed, steps, true)
}

fn run_with(bounds: WorldBounds, seed: u64, steps: u64, on: bool) {
    let w = fresh_with(bounds, on);
    let (lo, hi) = (w.min_y(), w.max_y());
    let mut f = Fuzz { w, rng: Lcg(seed * 7919 + 13), log: Vec::new(), lo, hi };
    f.check("initial lighting");
    for i in 0..steps {
        f.step();
        if i % 6 == 5 {
            f.check(&format!("seed {seed} after step {i}"));
        }
    }
    f.check(&format!("seed {seed} at the end"));
}

#[test]
fn vanilla_height_world_with_the_option_on_matches_a_recompute() {
    let (seeds, steps) = (env_n("RELIGHT_FUZZ_SEEDS", 3), env_n("RELIGHT_FUZZ_STEPS", 90));
    big(move || {
        for seed in 0..seeds {
            run(WorldBounds::VANILLA, seed, steps);
        }
    });
}

#[test]
fn deep_and_tall_world_with_the_option_on_matches_a_recompute() {
    let (seeds, steps) = (env_n("RELIGHT_FUZZ_SEEDS", 3), env_n("RELIGHT_FUZZ_STEPS", 90));
    big(move || {
        for seed in 0..seeds {
            run(WorldBounds::TALL, seed, steps);
        }
    });
}

/// A light write of the engine in a band section is told to the band channel (WG-D5b), the one the v2 clients get whole sections through.
#[test]
fn engine_writes_in_the_bands_reach_the_band_channel() {
    big(|| {
        let mut w = fresh(WorldBounds::TALL);
        w.band_light_track = true;
        w.clear_band_light_dirty();
        // a lamp in the high band, a lamp in the Deep, a lamp in the core band that spills across y 0
        w.set_block_with_metadata(8, 300, 8, GLOWSTONE, 0, 2);
        w.set_block_with_metadata(24, -60, 8, GLOWSTONE, 0, 2);
        for y in -4..6 {
            w.set_block_with_metadata(40, y, 8, 0, 0, 2);
        }
        w.set_block_with_metadata(40, 3, 8, GLOWSTONE, 0, 2);
        let marks = w.take_band_light_dirty(1000);
        for want in [(0, 0, 18), (1, 0, -4), (2, 0, -1)] {
            assert!(marks.contains(&want), "{want:?} missing from {marks:?}");
        }
        assert!(wrong(&w).is_empty());
    });
}

/// A band that is not in memory is left alone by the engine (nothing is made in it, nothing panics) and is right once it is read.
#[test]
fn a_sleeping_band_is_frozen_then_lit_when_it_wakes() {
    big(|| {
        let mut w = fresh(WorldBounds::TALL);
        for band in Band::ALL {
            w.evict_band(0, 0, band);
        }
        // (a lamp in an air pocket next to the Deep, one at the top of the core band)
        for y in 1..6 {
            w.set_block_with_metadata(8, y, 8, 0, 0, 2);
        }
        w.set_block_with_metadata(8, 3, 8, GLOWSTONE, 0, 2);
        w.set_block_with_metadata(9, 255, 9, GLOWSTONE, 0, 2);
        w.set_block_with_metadata(8, 40, 8, STONE, 0, 2);
        for band in Band::ALL {
            w.make_band_readable(0, 0, band);
        }
        let bad = wrong(&w);
        assert!(bad.is_empty(), "{} wrong, first {:?}", bad.len(), &bad[..bad.len().min(6)]);
    });
}

/// Light-only sections high above the highest block still count for a neighbour that is lit later (the border scan's bound).
#[test]
fn a_chunk_lit_later_gets_the_light_of_a_tall_neighbour() {
    big(|| {
        let mut w = new_world(WorldBounds::TALL);
        for cx in -2..=3 {
            for cz in -2..=2 {
                w.insert_chunk(flat_chunk(cx, cz));
            }
        }
        for cx in -2..=3 {
            for cz in -2..=2 {
                for band in Band::ALL {
                    w.make_band_readable(cx, cz, band);
                }
            }
        }
        // chunk 1 holds a lamp in the high band at the edge of chunk 2, and a lamp in the Deep
        assert!(w.set_block_with_metadata(31, 400, 8, GLOWSTONE, 0, 2));
        w.set_block_with_metadata(32, -90, 8, 0, 0, 2);
        assert!(w.set_block_with_metadata(31, -90, 8, GLOWSTONE, 0, 2));
        assert_eq!((w.get_block(31, 400, 8), w.get_block(31, -90, 8)), (GLOWSTONE, GLOWSTONE));
        w.server_relight_queue_loaded();
        let bad = wrong(&w);
        assert!(bad.is_empty(), "{} wrong, first {:?}", bad.len(), &bad[..bad.len().min(6)]);
        let lit = |cx, cz| w.chunk(cx, cz).is_some_and(|c| c.light_lit);
        assert!(lit(1, 0) && lit(2, 0), "chunks 1 and 2 are lit");
        assert_eq!(w.get_light(LightType::Block, 31, 400, 8), 15, "the lamp");
        assert_eq!(w.get_light(LightType::Block, 32, 400, 8), 14);
        assert_eq!(w.get_light(LightType::Block, 32, -90, 8), 14);
    });
}

/// Exploration, not a gate: vanilla's own engine (the option off) in the deep + tall world after the same edits, counted by band. Its
/// quirks at the vanilla heights are parity; the rows below 0 and above 255 are ours. `RELIGHT_EXPLORE=1` fails the test to show the numbers.
#[test]
fn vanilla_engine_in_the_deep_and_tall_world() {
    let msg = big(|| {
        let mut out = String::new();
        for seed in 0..3u64 {
            let w = fresh_with(WorldBounds::TALL, false);
            let (lo, hi) = (w.min_y(), w.max_y());
            let mut f = Fuzz { w, rng: Lcg(seed * 7919 + 13), log: Vec::new(), lo, hi };
            for _ in 0..60 {
                f.step();
            }
            let bad = wrong(&f.w);
            let (mut deep, mut core, mut high) = (0, 0, 0);
            for &(_, _, y, _, _, _) in &bad {
                if y < 0 {
                    deep += 1
                } else if y >= 256 {
                    high += 1
                } else {
                    core += 1
                }
            }
            out += &format!("seed {seed}: wrong cells deep {deep} core {core} high {high}, stale heights {}; first {:?}
", stale_heights(&f.w).len(), &bad[..bad.len().min(3)]);
        }
        out
    });
    assert!(std::env::var("RELIGHT_EXPLORE").is_err(), "{msg}");
}
