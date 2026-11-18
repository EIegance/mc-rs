//! The statistical forests of the seed LOD (`lod_seed::forest`) against vanilla's real population (the tree decorators, `World::load_chunk`): the canopy a
//! player would see from above, per biome. Both sides read the same chunks of the same seed (the real world's biome map picks them: a 5 x 5 chunk
//! area of one biome, the middle 3 x 3 measured: every real tree that reaches them has grown).
//!
//! The numbers a column gets: the top block (log or leaf = canopy), the ground under it (the highest block that is no tree or plant), the canopy's
//! height over the ground. Per biome: the covered fraction of the columns, the mean canopy height, the tall share (>= 14 over the ground), the leaf
//! and log blocks a chunk. `FOREST_TRUTH=1` prints the table by failing the test (the VM's summary shows the panic text); without it the test asserts
//! the tolerance bands that tuning arrived at.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::biome_source::BiomeSource;
use mc_core::lod_seed::{Sampler, SeedInfo};
use mc_core::world::{ChunkSource, World};
use mc_lod::voxel;

const H: i32 = 256;
const SEED: i64 = 4242;

#[derive(Default, Clone, Debug)]
struct Stats {
    cols: u32,
    covered: u32,
    height_sum: u64,
    tall: u32,
    leaves: u64,
    logs: u64,
    /// canopy height bins: 1-5, 6-10, 11-15, 16-20, 21+
    bins: [u32; 5],
    chunks: u32,
}

impl Stats {
    fn add(&mut self, other: &Stats) {
        self.cols += other.cols;
        self.covered += other.covered;
        self.height_sum += other.height_sum;
        self.tall += other.tall;
        self.leaves += other.leaves;
        self.logs += other.logs;
        for i in 0..5 {
            self.bins[i] += other.bins[i];
        }
        self.chunks += other.chunks;
    }
    fn line(&self, name: &str) -> String {
        let c = self.covered.max(1) as f32;
        let n = self.cols.max(1) as f32;
        format!(
            "{name:<10} cover {:.3}  mean h {:>5.2}  tall {:.3}  leaves/chunk {:>6.0}  logs/chunk {:>5.0}  bins(of cols) {:?}",
            self.covered as f32 / n,
            self.height_sum as f32 / c,
            self.tall as f32 / n,
            self.leaves as f32 / self.chunks.max(1) as f32,
            self.logs as f32 / self.chunks.max(1) as f32,
            self.bins.map(|b| (b as f32 / n * 1000.0).round() / 1000.0)
        )
    }
}

/// The plants and thin things that are neither ground nor canopy.
fn passes(id: u8) -> bool {
    matches!(id, 0 | 6 | 30 | 31 | 32 | 37 | 38 | 39 | 40 | 50 | 59 | 78 | 83 | 106 | 111 | 127 | 175)
}

/// `at(x, y, z)` is the block id; measures the chunk whose corner is `(x0, z0)`.
fn measure(at: &mut dyn FnMut(i32, i32, i32) -> u8, x0: i32, z0: i32) -> Stats {
    let mut s = Stats { chunks: 1, ..Stats::default() };
    for x in x0..x0 + 16 {
        for z in z0..z0 + 16 {
            s.cols += 1;
            let mut top = None;
            let mut ground = 0;
            for y in (0..H).rev() {
                let id = at(x, y, z);
                if id == 17 || id == 18 {
                    s.leaves += (id == 18) as u64;
                    s.logs += (id == 17) as u64;
                    if top.is_none() {
                        top = Some(y);
                    }
                } else if !passes(id) {
                    if top.is_none() {
                        top = Some(y);
                    }
                    ground = y;
                    break;
                }
            }
            if let Some(t) = top {
                if t > ground {
                    let tid = at(x, t, z);
                    if tid == 17 || tid == 18 {
                        let h = t - ground;
                        s.covered += 1;
                        s.height_sum += h as u64;
                        s.tall += (h >= 14) as u32;
                        s.bins[((h - 1) / 5).min(4) as usize] += 1;
                    }
                }
            }
        }
    }
    s
}

fn voxel_at(col: &mc_core::lod_vox::ChunkColumn, x: i32, y: i32, z: i32) -> u8 {
    let sy = y.div_euclid(32) - col.min_sy;
    match col.slabs.get(sy as usize) {
        Some(Some(slab)) => {
            let v = slab[((y & 31) as usize) << 8 | ((z & 15) as usize) << 4 | (x & 15) as usize];
            if voxel::is_air(v) {
                0
            } else {
                voxel::block_id(v) as u8
            }
        }
        _ => 0,
    }
}

/// Chunk areas of 5 x 5 chunks (corner chunk) whose middle columns all have `biomes`; at most `want`, none closer than 8 chunks to another.
fn sites(biomes: &[u8], want: usize) -> Vec<(i32, i32)> {
    let mut bs = BiomeSource::new(SEED, WorldGeneratorType::Default);
    let span = 100i32; // chunks each way
    let n = 2 * span;
    let ids = bs.get_biomes(-span * 16, -span * 16, n * 16, n * 16);
    let at = |cx: i32, cz: i32| ids[(((cz + span) * 16 + 8) * n * 16 + (cx + span) * 16 + 8) as usize] as u8;
    let mut out: Vec<(i32, i32)> = Vec::new();
    for r in 0..2 * span - 5 {
        for q in 0..2 * span - 5 {
            let (cx, cz) = (q - span, r - span);
            if out.iter().any(|&(a, b)| (a - cx).abs().max((b - cz).abs()) < 8) {
                continue;
            }
            if (0..5).all(|i| (0..5).all(|j| biomes.contains(&at(cx + i, cz + j)))) {
                out.push((cx, cz));
                if out.len() >= want {
                    return out;
                }
            }
        }
    }
    out
}

fn real_world() -> World {
    let mut w = World::new(true);
    w.source = Some(Box::new(ChunkSource::new(SEED, WorldGeneratorType::Default, false)));
    w.seed_unpinned(SEED);
    w
}

fn table(want: usize) -> (Vec<String>, Vec<(&'static str, Stats, Stats)>) {
    let mut out = Vec::new();
    let mut pairs = Vec::new();
    let mut sampler = Sampler::new(&SeedInfo::vanilla(SEED)).unwrap();
    sampler.forests = true;
    let mut w = real_world();
    for (name, ids) in [("jungle", &[21u8, 22][..]), ("forest", &[4, 18]), ("taiga", &[5, 19]), ("swamp", &[6])] {
        let (mut real, mut list) = (Stats::default(), Stats::default());
        let found = sites(ids, want);
        for &(ax, az) in &found {
            for cx in ax - 1..=ax + 5 {
                for cz in az - 1..=az + 5 {
                    w.load_chunk(cx, cz);
                }
            }
            for cx in ax + 1..=ax + 3 {
                for cz in az + 1..=az + 3 {
                    real.add(&measure(&mut |x, y, z| w.get_block(x, y, z) as u8, cx * 16, cz * 16));
                    let col = sampler.column(cx, cz);
                    list.add(&measure(&mut |x, y, z| voxel_at(&col, x, y, z), cx * 16, cz * 16));
                }
            }
        }
        // the list on flat ground: the covered fraction of the chunks, the trees a chunk and what a chunk's tries leave
        let (mut cov, mut ntrees, mut chunks) = (0u32, 0u32, 0u32);
        for &(ax, az) in &found {
            for cx in ax + 1..=ax + 3 {
                for cz in az + 1..=az + 3 {
                    let mut seen = [false; 256];
                    let trees = mc_core::lod_seed::forest::trees_near(SEED, cx, cz, |_, _| ids[0]);
                    ntrees += mc_core::lod_seed::forest::trees_of_chunk(SEED, cx, cz, ids[0]).len() as u32;
                    for (x, z, t) in &trees {
                        t.for_each_leaf(|dx, _, dz| {
                            let (lx, lz) = (x + dx, z + dz);
                            if (0..16).contains(&lx) && (0..16).contains(&lz) {
                                seen[(lz * 16 + lx) as usize] = true;
                            }
                        });
                    }
                    cov += seen.iter().filter(|&&b| b).count() as u32;
                    chunks += 1;
                }
            }
        }
        out.push(format!("{name} ({} sites) ideal: cover {:.3}, trees/chunk {:.1}", found.len(), cov as f32 / (chunks.max(1) * 256) as f32, ntrees as f32 / chunks.max(1) as f32));
        out.push(real.line("  real"));
        out.push(list.line("  list"));
        pairs.push((name, real, list));
    }
    (out, pairs)
}

#[test]
fn the_statistical_forests_match_the_population() {
    std::thread::Builder::new()
        .stack_size(512 << 20)
        .spawn(|| {
            let want: usize = std::env::var("FOREST_SITES").ok().and_then(|s| s.parse().ok()).unwrap_or(4);
            let (t, pairs) = table(want);
            if std::env::var("FOREST_TRUTH").is_ok() {
                panic!("FOREST TRUTH TABLE\n{}", t.join("\n"));
            }
            // (the tuning's bands: the list's canopy cover within 25 % of vanilla's, its trunk blocks within a factor of 1.5)
            for (name, real, list) in &pairs {
                assert!(real.cols > 0, "{name}: no site found");
                let cover = |s: &Stats| s.covered as f32 / s.cols as f32;
                assert!((0.8..=1.25).contains(&(cover(list) / cover(real))), "{name}: cover {} against {}", cover(list), cover(real));
                assert!((0.67..=1.5).contains(&(list.logs as f32 / real.logs.max(1) as f32)), "{name}: logs {} against {}", list.logs, real.logs);
            }
        })
        .unwrap()
        .join()
        .unwrap();
}
