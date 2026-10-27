//! `net.minecraft.world.gen.chunk.OverworldChunkGenerator` (raw chunk generation) and the cave/ravine carvers,
//! bug-for-bug.
//!
//! Block arrays are 32768 bytes indexed `x << 11 | z << 7 | y`, as in the original. Structure features add nothing
//! to the block array during `getChunk` (they only record structure starts), so the raw blocks are terrain,
//! surface, caves and ravines. Population (`populateChunk`) is a separate, later slice.
//!
//! Float/double promotion follows the Java expressions exactly: `f32` where Java computes in `float`,
//! widening to `f64` at the same point Java does.
//!
//! Extending (mod system, planned, item 3): a mod replaces or wraps the terrain of a dimension through the
//! `core:worldgen.<dim>` slot. `generate` is a pure function of the seed, the generator type and the chunk position,
//! which is what lets the perf layer run it ahead (`perf/terrain.rs`); a replacement that is pure too keeps that. It
//! also has to say what it leaves in the generator `Random`, because population reads that state. Structure scans and
//! population stay on the tick thread in vanilla order.

// `!(x < a)` is kept as written: unlike `x >= a` it is true for NaN, as in the original.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use crate::biome::{block, Biome};
use crate::biome_layer::WorldGeneratorType;
use crate::biome_source::BiomeSource;
use crate::gen_config::{CarverConfig, CaveConfig, GenConfig, RavineConfig};
use crate::math_helper::{cos, floor_d, sin, sqrt_f};
use crate::noise::PerlinNoise;
use mc_jvm::JavaRandom;

/// `(float) Math.PI`.
const PI_F: f32 = std::f64::consts::PI as f32;
/// `(float) (Math.PI / 2)`.
const HALF_PI_F: f32 = (std::f64::consts::PI / 2.0) as f32;

pub const CHUNK_BLOCKS: usize = 32768;

mod blend_gen;
pub use blend_gen::BlendLink;
use blend_gen::CarvePlan;

pub struct OverworldGenerator {
    seed: i64,
    /// Every number the stages read (`GenConfig::default()` is vanilla).
    config: std::sync::Arc<GenConfig>,
    /// The generator's one `Random`, shared with population (`populate`): terrain generation reseeds it.
    pub random: std::rc::Rc<JavaRandom>,
    min_limit: PerlinNoise,
    max_limit: PerlinNoise,
    main: PerlinNoise,
    surface: PerlinNoise,
    #[allow(dead_code)] // computed but unused by the original's height map
    scale: PerlinNoise,
    depth: PerlinNoise,
    #[allow(dead_code)] // used by tree decoration (population)
    forest: PerlinNoise,
    pub biome_source: BiomeSource,
    biome_weights: [f32; 25],
    /// Extension `worldgen` (chunk blending, WG-C2): the context that makes chunks next to older terrain continue it. `None` = vanilla.
    blend: Option<blend_gen::BlendGen>,
}

/// One generated chunk: block ids and the per-column biome ids (`WorldChunk.getBiomes()`, index `x | z << 4`).
#[derive(Clone)]
pub struct RawChunk {
    pub blocks: Vec<u8>,
    pub biomes: [u8; 256],
    /// The generator `Random`'s state after this chunk was made (`JavaRandom::state`). The generator's one `Random` is shared with
    /// population, so a chunk generated in the middle of a population leaves its stream different; a cache of raw chunks
    /// (`ChunkSource::raw_cache`) puts this state back so a cache hit behaves like generating. `None`: leave the stream alone.
    pub random_after: Option<(i64, f64, bool)>,
}

impl OverworldGenerator {
    pub fn new(seed: i64, generator_type: WorldGeneratorType) -> Self {
        Self::with_config(seed, std::sync::Arc::new(GenConfig::vanilla(generator_type)))
    }

    /// The generator of a config (`GenConfig::vanilla(type)` is [`OverworldGenerator::new`]).
    pub fn with_config(seed: i64, config: std::sync::Arc<GenConfig>) -> Self {
        let random = std::rc::Rc::new(JavaRandom::new(seed));
        let o = config.terrain.octaves;
        let min_limit = PerlinNoise::new(&random, o[0]);
        let max_limit = PerlinNoise::new(&random, o[1]);
        let main = PerlinNoise::new(&random, o[2]);
        let surface = PerlinNoise::new(&random, o[3]);
        let scale = PerlinNoise::new(&random, o[4]);
        let depth = PerlinNoise::new(&random, o[5]);
        let forest = PerlinNoise::new(&random, o[6]);
        let mut biome_weights = [0f32; 25];
        for i in -2i32..=2 {
            for j in -2i32..=2 {
                biome_weights[(i + 2 + (j + 2) * 5) as usize] =
                    config.terrain.kernel_base / sqrt_f((i * i + j * j) as f32 + config.terrain.kernel_eps);
            }
        }
        let biome_source = BiomeSource::with_config(seed, &config.layers);
        Self {
            seed,
            config,
            random,
            min_limit,
            max_limit,
            main,
            surface,
            scale,
            depth,
            forest,
            biome_source,
            biome_weights,
            blend: None,
        }
    }

    /// Chunk blending (extension `worldgen`): from now on a chunk close to chunks another config made is blended with them (see
    /// [`blend_gen`]). `None` = the plain generator. Chunks far from every such chunk are made exactly as without.
    pub fn set_blend(&mut self, link: Option<BlendLink>) {
        self.blend = link.map(blend_gen::BlendGen::new);
    }

    /// Whether the last [`generate`](Self::generate) made a blended chunk (its terrain is not the pure output of this config).
    pub fn last_blended(&self) -> bool {
        self.blend.as_ref().is_some_and(|b| b.last_blended)
    }

    /// `getChunk(chunkX, chunkZ)` up to the block array and biome ids (lighting/height map are chunk concerns).
    pub fn generate(&mut self, chunk_x: i32, chunk_z: i32) -> RawChunk {
        let mut blocks = vec![0u8; CHUNK_BLOCKS];
        let biomes = self.generate_stages(chunk_x, chunk_z, &mut blocks, &mut |_, _| {});
        let mut ids = [0u8; 256];
        for (o, b) in ids.iter_mut().zip(biomes.iter()) {
            *o = *b as u8;
        }
        RawChunk { blocks, biomes: ids, random_after: Some(self.random.state()) }
    }

    /// `getChunk` with a callback after each stage (0 terrain, 1 surface, 2 caves, 3 ravines), for tests.
    pub fn generate_stages(
        &mut self,
        chunk_x: i32,
        chunk_z: i32,
        blocks: &mut [u8],
        after: &mut dyn FnMut(usize, &[u8]),
    ) -> Vec<i32> {
        let biomes = self.generate_base(chunk_x, chunk_z, blocks, after);
        let cfg = self.config.clone();
        // chunk blending: caves and ravines of the old config continue into this chunk (only with an old chunk in carver reach)
        match self.carve_plan(chunk_x, chunk_z) {
            None => carve_chunk(self.seed, &cfg.carvers, chunk_x, chunk_z, blocks, &biomes, after),
            Some(plan) => carve_chunk_mixed(self.seed, &cfg.carvers, &plan, chunk_x, chunk_z, blocks, &biomes, after),
        }
        biomes
    }

    /// The first two stages of `getChunk` (0 terrain, 1 surface): the chunk before the carvers. The preview of the world
    /// studio keeps these so a cave edit reruns [`carve_chunk`] only.
    pub fn generate_base(
        &mut self,
        chunk_x: i32,
        chunk_z: i32,
        blocks: &mut [u8],
        after: &mut dyn FnMut(usize, &[u8]),
    ) -> Vec<i32> {
        self.random.set_seed((chunk_x as i64).wrapping_mul(341873128712).wrapping_add((chunk_z as i64).wrapping_mul(132897987541)));
        // chunk blending: only a chunk with an old chunk within reach gets a plan (the common answer is `None`, after a few lookups)
        let plan = if self.blend.is_some() { self.plan_blend(chunk_x, chunk_z) } else { None };
        match &plan {
            None => self.build_terrain(chunk_x, chunk_z, blocks),
            Some(p) => {
                let _t = crate::gen_timing::scope(crate::gen_timing::Stage::Terrain);
                self.fill_terrain(&p.grid, &p.sea, blocks)
            }
        }
        after(0, blocks);
        let mut biomes = self.biome_source.get_biomes(chunk_x.wrapping_mul(16), chunk_z.wrapping_mul(16), 16, 16);
        if let Some(p) = &plan {
            p.dither_biomes(self.seed, chunk_x, chunk_z, &mut biomes);
        }
        self.build_surfaces_ext(chunk_x, chunk_z, blocks, &biomes, plan.as_ref().map(|p| p.surface_blend()));
        after(1, blocks);
        biomes
    }

    /// `buildTerrain`: the 5x17x5 density grid, trilinearly interpolated to stone / water (below y 63) / air.
    pub fn build_terrain(&mut self, chunk_x: i32, chunk_z: i32, blocks: &mut [u8]) {
        let _t = crate::gen_timing::scope(crate::gen_timing::Stage::Terrain);
        let h = self.density_grid(chunk_x, chunk_z);
        self.fill_terrain(&h, &[self.config.terrain.sea_level; 256], blocks);
    }

    /// The 5x17x5 density grid of a chunk (index `(i * 5 + j) * 17 + k`: i along x, j along z, k up in steps of 8 blocks; the last
    /// row/column of i and j is the neighbour's first).
    pub(crate) fn density_grid(&mut self, chunk_x: i32, chunk_z: i32) -> Vec<f64> {
        let (cells, sy) = (4i32, 17i32);
        let (sx, sz) = (cells + 1, cells + 1);
        let noise_biomes = self.biome_source.get_noise_biomes(
            chunk_x.wrapping_mul(4).wrapping_sub(2),
            chunk_z.wrapping_mul(4).wrapping_sub(2),
            sx + 5,
            sz + 5,
        );
        self.height_map(&noise_biomes, chunk_x.wrapping_mul(cells), 0, chunk_z.wrapping_mul(cells), sx, sy, sz)
    }

    /// The trilinear interpolation of a density grid into stone / water (below the column's sea level, `sea[x | z << 4]`) / air.
    pub(crate) fn fill_terrain(&self, h: &[f64], sea: &[i32; 256], blocks: &mut [u8]) {
        let (cells, size_y) = (4i32, 16i32);
        let (sy, sz) = (17i32, cells + 1);
        let at = |i: i32, j: i32, k: i32| h[((i * sz + j) * sy + k) as usize];
        for i in 0..cells {
            for j in 0..cells {
                for k in 0..size_y {
                    let step_y = 0.125f64;
                    let mut d00 = at(i, j, k);
                    let mut d01 = at(i, j + 1, k);
                    let mut d10 = at(i + 1, j, k);
                    let mut d11 = at(i + 1, j + 1, k);
                    let s00 = (at(i, j, k + 1) - d00) * step_y;
                    let s01 = (at(i, j + 1, k + 1) - d01) * step_y;
                    let s10 = (at(i + 1, j, k + 1) - d10) * step_y;
                    let s11 = (at(i + 1, j + 1, k + 1) - d11) * step_y;
                    for y8 in 0..8 {
                        let step_x = 0.25f64;
                        let mut a = d00;
                        let mut b = d01;
                        let sa = (d10 - d00) * step_x;
                        let sb = (d11 - d01) * step_x;
                        for x4 in 0..4 {
                            let mut idx = ((x4 + i * 4) << 11 | (j * 4) << 7 | (k * 8 + y8)) - 128;
                            let step_z = 0.25f64;
                            let mut v = a;
                            let sv = (b - a) * step_z;
                            v -= sv;
                            for zz in 0..4 {
                                idx += 128;
                                v += sv;
                                blocks[idx as usize] = if v > 0.0 {
                                    block::STONE
                                } else if k * 8 + y8 < sea[((x4 + i * 4) | (j * 4 + zz) << 4) as usize] {
                                    block::WATER
                                } else {
                                    block::AIR
                                };
                            }
                            a += sa;
                            b += sb;
                        }
                        d00 += s00;
                        d01 += s01;
                        d10 += s10;
                        d11 += s11;
                    }
                }
            }
        }
    }

    /// `generateHeightMap(x, y, z, sizeX, sizeY, sizeZ)` with the 10x10 noise-biome grid around the chunk.
    #[allow(clippy::too_many_arguments)]
    fn height_map(&self, biomes: &[i32], x: i32, y: i32, z: i32, sx: i32, sy: i32, sz: i32) -> Vec<f64> {
        let t = &self.config.terrain;
        let horizontal = t.horizontal_scale;
        let vertical = t.vertical_scale;
        // scaleNoise is sampled by the original too, but its values are never used.
        let depth = self.depth.get_region_2d(None, x, z, sx, sz, t.depth_scale, t.depth_scale, 0.5);
        let main = self.main.get_region(
            None,
            x,
            y,
            z,
            sx,
            sy,
            sz,
            horizontal / t.main_xz_div,
            vertical / t.main_y_div,
            horizontal / t.main_xz_div,
        );
        let min = self.min_limit.get_region(None, x, y, z, sx, sy, sz, horizontal, vertical, horizontal);
        let max = self.max_limit.get_region(None, x, y, z, sx, sy, sz, horizontal, vertical, horizontal);
        let mut out = vec![0f64; (sx * sy * sz) as usize];
        let mut i3 = 0usize;
        let mut i2 = 0usize;
        for i in 0..sx {
            for j in 0..sz {
                let mut variation = 0f32;
                let mut height = 0f32;
                let mut total = 0f32;
                let center = Biome::get(biomes[(i + 2 + (j + 2) * (sx + 5)) as usize]);
                for di in -2..=2 {
                    for dj in -2..=2 {
                        let b = Biome::get(biomes[(i + di + 2 + (j + dj + 2) * (sx + 5)) as usize]);
                        let mut w = self.biome_weights[(di + 2 + (dj + 2) * 5) as usize] / (b.base_height + t.height_weight_offset);
                        if b.base_height > center.base_height {
                            w /= 2.0f32;
                        }
                        variation += b.height_variation * w;
                        height += b.base_height * w;
                        total += w;
                    }
                }
                variation /= total;
                height /= total;
                let variation = variation * t.variation_mul + t.variation_add;
                let height = (height * t.height_mul - t.height_sub) / t.height_div;
                let mut d = depth[i2] / t.depth_div;
                if d < 0.0 {
                    d = -d * 0.3;
                }
                let mut d3 = d * 3.0 - 2.0;
                if d3 < 0.0 {
                    let mut half = d3 / 2.0;
                    if half < -1.0 {
                        half = -1.0;
                    }
                    d = half / 1.4;
                    d /= 2.0;
                } else {
                    if d3 > 1.0 {
                        d3 = 1.0;
                    }
                    d = d3 / 8.0;
                }
                i2 += 1;
                for k in 0..sy {
                    let mut h = height as f64;
                    let v = variation as f64;
                    h += d * t.depth_influence;
                    h = h * sy as f64 / 16.0;
                    let center_y = sy as f64 / 2.0 + h * 4.0;
                    let mut falloff = (k as f64 - center_y) * t.falloff * 128.0 / 128.0 / v;
                    if falloff < 0.0 {
                        falloff *= t.falloff_below_mult;
                    }
                    let lo = min[i3] / t.limit_div;
                    let hi = max[i3] / t.limit_div;
                    let mix = (main[i3] / t.main_div + 1.0) / 2.0;
                    let mixed = if mix < 0.0 {
                        lo
                    } else if mix > 1.0 {
                        hi
                    } else {
                        lo + (hi - lo) * mix
                    };
                    let mut value = mixed - falloff;
                    if k > sy - t.top_blend {
                        let top = ((k - (sy - t.top_blend)) as f32 / (t.top_blend - 1) as f32) as f64;
                        value = value * (1.0 - top) + t.top_value * top;
                    }
                    out[i3] = value;
                    i3 += 1;
                }
            }
        }
        out
    }

    /// `buildSurfaces`: bedrock, top/filler blocks per biome, ice/water at sea level, sandstone under sand.
    pub fn build_surfaces(&mut self, chunk_x: i32, chunk_z: i32, blocks: &mut [u8], biomes: &[i32]) {
        self.build_surfaces_ext(chunk_x, chunk_z, blocks, biomes, None);
    }

    /// [`build_surfaces`](Self::build_surfaces) with, for a blended chunk, the surface blend of its columns (WG-C2b): the sea level, the
    /// beach columns, the surface rules of the old config and the old chunk's top block (see [`blend_gen::SurfaceBlend`]).
    pub(crate) fn build_surfaces_ext(
        &mut self,
        chunk_x: i32,
        chunk_z: i32,
        blocks: &mut [u8],
        biomes: &[i32],
        blended: Option<blend_gen::SurfaceBlend<'_>>,
    ) {
        let _t = crate::gen_timing::scope(crate::gen_timing::Stage::Surface);
        let sf = &self.config.surface;
        let config_sea = self.config.terrain.sea_level;
        let scale = sf.noise_scale;
        let depth_buffer = self.surface.get_region(
            None,
            chunk_x.wrapping_mul(16),
            chunk_z.wrapping_mul(16),
            0,
            16,
            16,
            1,
            scale * 2.0,
            scale * 2.0,
            scale * 2.0,
        );
        for a in 0..16i32 {
            for b in 0..16i32 {
                let column = (b + a * 16) as usize;
                let sea = blended.as_ref().map_or(config_sea, |bl| bl.sea[column]);
                let beach = blended.as_ref().is_some_and(|bl| bl.beach[column]);
                // (blend zone) a column the old config wins uses the old config's surface rules and, when the old chunk cannot be
                // re-run, its top block
                let (sf, hint) = match &blended {
                    Some(bl) => (bl.rules(column).unwrap_or(sf), bl.top_hint[column]),
                    None => (sf, 0),
                };
                let biome = Biome::get(biomes[column]);
                let temperature = biome.temperature;
                let depth =
                    (depth_buffer[(a + b * 16) as usize] / sf.depth_div + sf.depth_base + self.random.next_double() * sf.depth_rand)
                        as i32;
                let mut run = -1i32;
                let mut top = biome.surface_block;
                let mut filler = biome.subsurface_block;
                for y in (0..=127i32).rev() {
                    let idx = ((b * 16 + a) * 128 + y) as usize;
                    if y <= self.random.next_int_bounded(sf.bedrock_thickness) {
                        blocks[idx] = block::BEDROCK;
                        continue;
                    }
                    let current = blocks[idx];
                    if current == block::AIR {
                        run = -1;
                    } else if current == block::STONE {
                        if run == -1 {
                            if depth <= 0 {
                                top = block::AIR;
                                filler = block::STONE;
                            } else if y >= sea - sf.shore_below && y <= sea + sf.shore_above {
                                top = biome.surface_block;
                                filler = biome.subsurface_block;
                            }
                            if hint != 0 && depth > 0 {
                                (top, filler) = blend_gen::hint_blocks(hint, biome.subsurface_block);
                            }
                            // (blend zone) the coast between land and sea made of two configs is sand, not a cliff of grass
                            if beach && depth > 0 && (y - sea).abs() <= 2 {
                                top = block::SAND;
                                filler = block::SAND;
                            }
                            if y < sea && top == block::AIR {
                                top = if temperature < sf.ice_temperature { block::ICE } else { block::WATER };
                            }
                            run = depth;
                            blocks[idx] = if y >= sea - 1 { top } else { filler };
                        } else if run > 0 {
                            run -= 1;
                            blocks[idx] = filler;
                            if run == 0 && filler == block::SAND {
                                run = self.random.next_int_bounded(4);
                                filler = block::SANDSTONE;
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The last two stages of `getChunk` (2 caves, 3 ravines) on a chunk that went through [`OverworldGenerator::generate_base`].
/// `biomes` are the ids of that call (index `x | z << 4`).
pub fn carve_chunk(
    seed: i64,
    carvers: &CarverConfig,
    chunk_x: i32,
    chunk_z: i32,
    blocks: &mut [u8],
    biomes: &[i32],
    after: &mut dyn FnMut(usize, &[u8]),
) {
    // World.getBiome(x, z) inside the chunk being generated: never loaded yet, so the biome source - the same
    // ids as `biomes` (index x | z << 4).
    let surface_at = |x: i32, z: i32| Biome::get(biomes[((x & 15) | (z & 15) << 4) as usize]).surface_block;
    let mut caves = Carver::new(seed, carvers);
    if carvers.caves.enabled {
        let _t = crate::gen_timing::scope(crate::gen_timing::Stage::Caves);
        caves.place(chunk_x, chunk_z, blocks, &surface_at, Carver::cave_start);
    }
    after(2, blocks);
    let mut ravines = Carver::new(seed, carvers);
    if carvers.ravines.enabled {
        let _t = crate::gen_timing::scope(crate::gen_timing::Stage::Ravines);
        ravines.place(chunk_x, chunk_z, blocks, &surface_at, Carver::ravine_start);
    }
    after(3, blocks);
}

/// [`carve_chunk`] for a chunk near chunks another config made (extension `worldgen`, WG-C3). Every carver start (a chunk within the
/// carvers' range) belongs to one config for its whole life: the old one when an old chunk lies within the old config's range of it
/// (that chunk was carved by this very start, so the tunnel is the same in both), the new one otherwise (such a start cannot reach an
/// old chunk). Starts are decided by their own position, so two new chunks next to each other agree and no tunnel ends in a wall.
#[allow(clippy::too_many_arguments)]
fn carve_chunk_mixed(
    seed: i64,
    carvers: &CarverConfig,
    plan: &CarvePlan,
    chunk_x: i32,
    chunk_z: i32,
    blocks: &mut [u8],
    biomes: &[i32],
    after: &mut dyn FnMut(usize, &[u8]),
) {
    type StartFn = fn(&mut Carver, i32, i32, i32, i32, &mut [u8], SurfaceAt);
    let surface_at = |x: i32, z: i32| Biome::get(biomes[((x & 15) | (z & 15) << 4) as usize]).surface_block;
    let band = |old: &CarverConfig| old.range.max(carvers.range).min(plan.max_band);
    // one carver per config: the new one, and the old ones by stamp
    let mut new_c = Carver::new(seed, carvers);
    let mut old_c: Vec<Option<Carver>> = plan.olds.iter().map(|c| c.as_ref().map(|c| Carver::new(seed, &c.carvers))).collect();
    let reach = plan.olds.iter().flatten().map(|c| c.carvers.range).fold(carvers.range, i32::max).min(plan.max_band);
    for (stage, start) in [(2usize, Carver::cave_start as StartFn), (3, Carver::ravine_start as StartFn)] {
        let _t = crate::gen_timing::scope(if stage == 2 { crate::gen_timing::Stage::Caves } else { crate::gen_timing::Stage::Ravines });
        let enabled = |c: &CarverConfig| if stage == 2 { c.caves.enabled } else { c.ravines.enabled };
        for sx in chunk_x.wrapping_sub(reach)..=chunk_x.wrapping_add(reach) {
            for sz in chunk_z.wrapping_sub(reach)..=chunk_z.wrapping_add(reach) {
                let old = plan.map.start(sx, sz).and_then(|(d, i)| {
                    let cfg = plan.olds[i].as_ref()?;
                    (d <= band(&cfg.carvers)).then_some(i)
                });
                let (carver, used) = match old {
                    Some(i) => (old_c[i].as_mut().expect("config present"), &plan.olds[i].as_ref().expect("config present").carvers),
                    None => (&mut new_c, carvers),
                };
                // (a carver only runs for the chunks within its own range of the start, as in `place`)
                if enabled(used) && (sx - chunk_x).abs() <= used.range && (sz - chunk_z).abs() <= used.range {
                    carver.place_one(sx, sz, chunk_x, chunk_z, blocks, &surface_at, start);
                }
            }
        }
        after(stage, blocks);
    }
}

/// The two `Generator` subclasses used by `getChunk`: `CaveWorldCarver` and `RavineWorldCarver`.
struct Carver {
    world_seed: i64,
    range: i32,
    caves: CaveConfig,
    ravines: RavineConfig,
    /// Carved cells below this y are lava; carving stops at `max_y`.
    lava_level: i32,
    max_y: i32,
    random: JavaRandom,
    /// `RavineWorldCarver.buffer` (instance field, refilled per ravine).
    ravine_widths: [f32; 1024],
}

type SurfaceAt<'a> = &'a dyn Fn(i32, i32) -> u8;

impl Carver {
    fn new(world_seed: i64, cfg: &CarverConfig) -> Self {
        Self {
            world_seed,
            range: cfg.range,
            caves: cfg.caves,
            ravines: cfg.ravines,
            lava_level: cfg.lava_level,
            max_y: cfg.max_y,
            random: JavaRandom::new(0),
            ravine_widths: [0.0; 1024],
        }
    }

    /// One start of [`place`](Self::place): the start chunk (sx, sz) seeded as the loop does (extension `worldgen`: starts of two
    /// configs are interleaved).
    #[allow(clippy::too_many_arguments)]
    fn place_one(
        &mut self,
        sx: i32,
        sz: i32,
        chunk_x: i32,
        chunk_z: i32,
        blocks: &mut [u8],
        surface_at: SurfaceAt,
        start: fn(&mut Carver, i32, i32, i32, i32, &mut [u8], SurfaceAt),
    ) {
        self.random.set_seed(self.world_seed);
        let mx = self.random.next_long();
        let mz = self.random.next_long();
        let a = (sx as i64).wrapping_mul(mx);
        let b = (sz as i64).wrapping_mul(mz);
        self.random.set_seed(a ^ b ^ self.world_seed);
        start(self, sx, sz, chunk_x, chunk_z, blocks, surface_at);
    }

    /// `Generator.place(source, world, chunkX, chunkZ, blocks)`.
    fn place(
        &mut self,
        chunk_x: i32,
        chunk_z: i32,
        blocks: &mut [u8],
        surface_at: SurfaceAt,
        start: fn(&mut Carver, i32, i32, i32, i32, &mut [u8], SurfaceAt),
    ) {
        let r = self.range;
        self.random.set_seed(self.world_seed);
        let mx = self.random.next_long();
        let mz = self.random.next_long();
        for sx in chunk_x.wrapping_sub(r)..=chunk_x.wrapping_add(r) {
            for sz in chunk_z.wrapping_sub(r)..=chunk_z.wrapping_add(r) {
                let a = (sx as i64).wrapping_mul(mx);
                let b = (sz as i64).wrapping_mul(mz);
                self.random.set_seed(a ^ b ^ self.world_seed);
                start(self, sx, sz, chunk_x, chunk_z, blocks, surface_at);
            }
        }
    }

    /// `CaveWorldCarver.place(world, startChunkX, startChunkZ, chunkX, chunkZ, blocks)`.
    fn cave_start(&mut self, start_x: i32, start_z: i32, chunk_x: i32, chunk_z: i32, blocks: &mut [u8], s: SurfaceAt) {
        let c = self.caves;
        let r = &mut self.random;
        let a = r.next_int_bounded(c.count_max) + 1;
        let b = r.next_int_bounded(a) + 1;
        let mut count = r.next_int_bounded(b);
        if r.next_int_bounded(c.rarity) != 0 {
            count = 0;
        }
        for _ in 0..count {
            let x = start_x.wrapping_mul(16).wrapping_add(self.random.next_int_bounded(16)) as f64;
            let inner = self.random.next_int_bounded(c.y_span) + c.y_off;
            let y = self.random.next_int_bounded(inner) as f64;
            let z = start_z.wrapping_mul(16).wrapping_add(self.random.next_int_bounded(16)) as f64;
            let mut tunnels = 1;
            if self.random.next_int_bounded(c.room_chance) == 0 {
                // carveRoom(random.nextLong(), ...): the seed is drawn before the room's width.
                let seed = self.random.next_long();
                let width = 1.0f32 + self.random.next_float() * 6.0f32;
                self.carve_tunnel(seed, chunk_x, chunk_z, blocks, s, x, y, z, width, 0.0, 0.0, -1, -1, 0.5);
                tunnels += self.random.next_int_bounded(c.extra_tunnels);
            }
            for _ in 0..tunnels {
                let yaw = self.random.next_float() * PI_F * 2.0f32;
                let pitch = (self.random.next_float() - 0.5f32) * 2.0f32 / 8.0f32;
                let mut width = self.random.next_float() * 2.0f32 + self.random.next_float();
                if self.random.next_int_bounded(10) == 0 {
                    width *= self.random.next_float() * self.random.next_float() * 3.0f32 + 1.0f32;
                }
                let seed = self.random.next_long();
                self.carve_tunnel(seed, chunk_x, chunk_z, blocks, s, x, y, z, width, yaw, pitch, 0, 0, 1.0);
            }
        }
    }

    /// `CaveWorldCarver.carveTunnel`.
    #[allow(clippy::too_many_arguments)]
    fn carve_tunnel(
        &mut self,
        seed: i64,
        chunk_x: i32,
        chunk_z: i32,
        blocks: &mut [u8],
        surface_at: SurfaceAt,
        mut x: f64,
        mut y: f64,
        mut z: f64,
        base_width: f32,
        mut yaw: f32,
        mut pitch: f32,
        mut tunnel: i32,
        mut tunnel_count: i32,
        width_height_ratio: f64,
    ) {
        let center_x = chunk_x.wrapping_mul(16).wrapping_add(8) as f64;
        let center_z = chunk_z.wrapping_mul(16).wrapping_add(8) as f64;
        let mut yaw_change = 0f32;
        let mut pitch_change = 0f32;
        let rnd = JavaRandom::new(seed);
        if tunnel_count <= 0 {
            let max = self.range * 16 - 16;
            tunnel_count = max - rnd.next_int_bounded(max / 4);
        }
        let mut room = false;
        if tunnel == -1 {
            tunnel = tunnel_count / 2;
            room = true;
        }
        let branch_at = rnd.next_int_bounded(tunnel_count / 2) + tunnel_count / 4;
        let steep = rnd.next_int_bounded(6) == 0;
        while tunnel < tunnel_count {
            let width = 1.5 + (sin(tunnel as f32 * PI_F / tunnel_count as f32) * base_width * 1.0f32) as f64;
            let height = width * width_height_ratio;
            let pc = cos(pitch);
            let ps = sin(pitch);
            x += (cos(yaw) * pc) as f64;
            y += ps as f64;
            z += (sin(yaw) * pc) as f64;
            if steep {
                pitch *= 0.92f32;
            } else {
                pitch *= 0.7f32;
            }
            pitch += pitch_change * 0.1f32;
            yaw += yaw_change * 0.1f32;
            pitch_change *= 0.9f32;
            yaw_change *= 0.75f32;
            pitch_change += (rnd.next_float() - rnd.next_float()) * rnd.next_float() * 2.0f32;
            yaw_change += (rnd.next_float() - rnd.next_float()) * rnd.next_float() * 4.0f32;
            if !room && tunnel == branch_at && base_width > 1.0f32 && tunnel_count > 0 {
                let s1 = rnd.next_long();
                let w1 = rnd.next_float() * 0.5f32 + 0.5f32;
                self.carve_tunnel(
                    s1,
                    chunk_x,
                    chunk_z,
                    blocks,
                    surface_at,
                    x,
                    y,
                    z,
                    w1,
                    yaw - HALF_PI_F,
                    pitch / 3.0f32,
                    tunnel,
                    tunnel_count,
                    1.0,
                );
                let s2 = rnd.next_long();
                let w2 = rnd.next_float() * 0.5f32 + 0.5f32;
                self.carve_tunnel(
                    s2,
                    chunk_x,
                    chunk_z,
                    blocks,
                    surface_at,
                    x,
                    y,
                    z,
                    w2,
                    yaw + HALF_PI_F,
                    pitch / 3.0f32,
                    tunnel,
                    tunnel_count,
                    1.0,
                );
                return;
            }
            if room || rnd.next_int_bounded(4) != 0 {
                let dx = x - center_x;
                let dz = z - center_z;
                let remaining = (tunnel_count - tunnel) as f64;
                let reach = (base_width + 2.0f32 + 16.0f32) as f64;
                if dx * dx + dz * dz - remaining * remaining > reach * reach {
                    return;
                }
                if !(x < center_x - 16.0 - width * 2.0)
                    && !(z < center_z - 16.0 - width * 2.0)
                    && !(x > center_x + 16.0 + width * 2.0)
                    && !(z > center_z + 16.0 + width * 2.0)
                {
                    let carved = carve_ellipsoid(
                        chunk_x,
                        chunk_z,
                        blocks,
                        surface_at,
                        (self.lava_level, self.max_y),
                        x,
                        y,
                        z,
                        width,
                        height,
                        // Java: var51 > -0.7 && rx*rx + ry*ry + rz*rz < 1.0 (left to right)
                        |_, rx, rz, ry| ry > -0.7 && rx * rx + ry * ry + rz * rz < 1.0,
                    );
                    if carved && room {
                        break;
                    }
                }
            }
            tunnel += 1;
        }
    }

    /// `RavineWorldCarver.place(world, startChunkX, startChunkZ, chunkX, chunkZ, blocks)`.
    fn ravine_start(&mut self, start_x: i32, start_z: i32, chunk_x: i32, chunk_z: i32, blocks: &mut [u8], s: SurfaceAt) {
        let rv = self.ravines;
        if self.random.next_int_bounded(rv.rarity) == 0 {
            let x = start_x.wrapping_mul(16).wrapping_add(self.random.next_int_bounded(16)) as f64;
            let inner = self.random.next_int_bounded(rv.y_span) + rv.y_off;
            let y = (self.random.next_int_bounded(inner) + rv.y_min) as f64;
            let z = start_z.wrapping_mul(16).wrapping_add(self.random.next_int_bounded(16)) as f64;
            let yaw = self.random.next_float() * PI_F * 2.0f32;
            let pitch = (self.random.next_float() - 0.5f32) * 2.0f32 / 8.0f32;
            let width = (self.random.next_float() * 2.0f32 + self.random.next_float()) * 2.0f32;
            let seed = self.random.next_long();
            self.carve_ravine(seed, chunk_x, chunk_z, blocks, s, x, y, z, width, yaw, pitch, 0, 0, rv.height_ratio);
        }
    }

    /// `RavineWorldCarver.carveRavine`.
    #[allow(clippy::too_many_arguments)]
    fn carve_ravine(
        &mut self,
        seed: i64,
        chunk_x: i32,
        chunk_z: i32,
        blocks: &mut [u8],
        surface_at: SurfaceAt,
        mut x: f64,
        mut y: f64,
        mut z: f64,
        base_width: f32,
        mut yaw: f32,
        mut pitch: f32,
        mut tunnel: i32,
        mut tunnel_count: i32,
        width_height_ratio: f64,
    ) {
        let rnd = JavaRandom::new(seed);
        let center_x = chunk_x.wrapping_mul(16).wrapping_add(8) as f64;
        let center_z = chunk_z.wrapping_mul(16).wrapping_add(8) as f64;
        let mut yaw_change = 0f32;
        let mut pitch_change = 0f32;
        if tunnel_count <= 0 {
            let max = self.range * 16 - 16;
            tunnel_count = max - rnd.next_int_bounded(max / 4);
        }
        let mut room = false;
        if tunnel == -1 {
            tunnel = tunnel_count / 2;
            room = true;
        }
        let mut f = 1.0f32;
        for k in 0..128 {
            if k == 0 || rnd.next_int_bounded(3) == 0 {
                f = 1.0f32 + rnd.next_float() * rnd.next_float() * 1.0f32;
            }
            self.ravine_widths[k] = f * f;
        }
        while tunnel < tunnel_count {
            let w0 = 1.5 + (sin(tunnel as f32 * PI_F / tunnel_count as f32) * base_width * 1.0f32) as f64;
            let h0 = w0 * width_height_ratio;
            let width = w0 * (rnd.next_float() as f64 * 0.25 + 0.75);
            let height = h0 * (rnd.next_float() as f64 * 0.25 + 0.75);
            let pc = cos(pitch);
            let ps = sin(pitch);
            x += (cos(yaw) * pc) as f64;
            y += ps as f64;
            z += (sin(yaw) * pc) as f64;
            pitch *= 0.7f32;
            pitch += pitch_change * 0.05f32;
            yaw += yaw_change * 0.05f32;
            pitch_change *= 0.8f32;
            yaw_change *= 0.5f32;
            pitch_change += (rnd.next_float() - rnd.next_float()) * rnd.next_float() * 2.0f32;
            yaw_change += (rnd.next_float() - rnd.next_float()) * rnd.next_float() * 4.0f32;
            if room || rnd.next_int_bounded(4) != 0 {
                let dx = x - center_x;
                let dz = z - center_z;
                let remaining = (tunnel_count - tunnel) as f64;
                let reach = (base_width + 2.0f32 + 16.0f32) as f64;
                if dx * dx + dz * dz - remaining * remaining > reach * reach {
                    return;
                }
                if !(x < center_x - 16.0 - width * 2.0)
                    && !(z < center_z - 16.0 - width * 2.0)
                    && !(x > center_x + 16.0 + width * 2.0)
                    && !(z > center_z + 16.0 + width * 2.0)
                {
                    let widths = self.ravine_widths;
                    let carved = carve_ellipsoid(
                        chunk_x,
                        chunk_z,
                        blocks,
                        surface_at,
                        (self.lava_level, self.max_y),
                        x,
                        y,
                        z,
                        width,
                        height,
                        |yy, rx, rz, ry| (rx * rx + rz * rz) * widths[yy as usize] as f64 + ry * ry / 6.0 < 1.0,
                    );
                    if carved && room {
                        break;
                    }
                }
            }
            tunnel += 1;
        }
    }
}

/// The shared carving step of `carveTunnel` / `carveRavine`: bail out if any water is in the box (checking only the
/// box's shell plus the bottom layer below it, as the original's `var44 = var59` skip does), else clear stone, dirt
/// and grass inside the shape (flowing lava below y 10) and, where grass was removed above, turn the dirt below it
/// into the biome's surface block. Returns whether it carved (no water found).
///
/// `inside(y, rx, rz, ry)` decides membership (each carver keeps its own expression order).
#[allow(clippy::too_many_arguments)]
fn carve_ellipsoid(
    chunk_x: i32,
    chunk_z: i32,
    blocks: &mut [u8],
    surface_at: SurfaceAt,
    (lava_level, max_y): (i32, i32),
    x: f64,
    y: f64,
    z: f64,
    width: f64,
    height: f64,
    inside: impl Fn(i32, f64, f64, f64) -> bool,
) -> bool {
    let base_x = chunk_x.wrapping_mul(16);
    let base_z = chunk_z.wrapping_mul(16);
    let mut x0 = floor_d(x - width).wrapping_sub(base_x).wrapping_sub(1);
    let mut x1 = floor_d(x + width).wrapping_sub(base_x).wrapping_add(1);
    let mut y0 = floor_d(y - height).wrapping_sub(1);
    let mut y1 = floor_d(y + height).wrapping_add(1);
    // (the chunk arrays are 128 high: a `max_y` above that carves up to the top, as one of 127 does)
    let max_y = max_y.min(127);
    let mut z0 = floor_d(z - width).wrapping_sub(base_z).wrapping_sub(1);
    let mut z1 = floor_d(z + width).wrapping_sub(base_z).wrapping_add(1);
    if x0 < 0 {
        x0 = 0;
    }
    if x1 > 16 {
        x1 = 16;
    }
    if y0 < 1 {
        y0 = 1;
    }
    if y1 > max_y {
        y1 = max_y;
    }
    if z0 < 0 {
        z0 = 0;
    }
    if z1 > 16 {
        z1 = 16;
    }
    let mut water = false;
    let mut bx = x0;
    while !water && bx < x1 {
        let mut bz = z0;
        while !water && bz < z1 {
            let mut by = y1 + 1;
            while !water && by >= y0 - 1 {
                let idx = (bx * 16 + bz) * 128 + by;
                if (0..128).contains(&by) {
                    let b = blocks[idx as usize];
                    if b == block::FLOWING_WATER || b == block::WATER {
                        water = true;
                    }
                    if by != y0 - 1 && bx != x0 && bx != x1 - 1 && bz != z0 && bz != z1 - 1 {
                        by = y0;
                    }
                }
                by -= 1;
            }
            bz += 1;
        }
        bx += 1;
    }
    if water {
        return false;
    }
    for bx in x0..x1 {
        let rx = (bx.wrapping_add(base_x) as f64 + 0.5 - x) / width;
        for bz in z0..z1 {
            let rz = (bz.wrapping_add(base_z) as f64 + 0.5 - z) / width;
            let mut idx = (bx * 16 + bz) * 128 + y1;
            let mut grass = false;
            if rx * rx + rz * rz < 1.0 {
                let mut by = y1 - 1;
                while by >= y0 {
                    let ry = (by as f64 + 0.5 - y) / height;
                    if inside(by, rx, rz, ry) {
                        let b = blocks[idx as usize];
                        if b == block::GRASS {
                            grass = true;
                        }
                        if b == block::STONE || b == block::DIRT || b == block::GRASS {
                            if by < lava_level {
                                blocks[idx as usize] = block::FLOWING_LAVA;
                            } else {
                                blocks[idx as usize] = block::AIR;
                                if grass && blocks[(idx - 1) as usize] == block::DIRT {
                                    blocks[(idx - 1) as usize] = surface_at(bx.wrapping_add(base_x), bz.wrapping_add(base_z));
                                }
                            }
                        }
                    }
                    idx -= 1;
                    by -= 1;
                }
            }
        }
    }
    true
}
