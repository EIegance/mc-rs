//! Differential tests against the b1.7.3 goldens (`oracle/golden/beta173/`, on the VMs only; a test skips when its golden is missing) and
//! checks of the generator's own behaviour.

use super::climate::BetaBiome;
use super::world::*;
use super::*;
use mc_jvm::JavaRandom;
use std::collections::BTreeMap;

const SEEDS: [i64; 3] = [42, 8675309, -4172144997902289642];

fn golden(seed: i64, kind: &str) -> Option<Vec<u8>> {
    let name = format!("beta173/b173-s{seed}-{kind}.golden");
    let p = mc_golden::path(&name);
    match std::fs::read(&p) {
        Ok(b) => Some(b),
        Err(_) => {
            eprintln!("skipped: golden {} is not here", p.display());
            None
        }
    }
}

struct Rd<'a>(&'a [u8], usize);

impl<'a> Rd<'a> {
    fn i32(&mut self) -> i32 {
        let v = i32::from_be_bytes(self.0[self.1..self.1 + 4].try_into().unwrap());
        self.1 += 4;
        v
    }
    fn i64(&mut self) -> i64 {
        let v = i64::from_be_bytes(self.0[self.1..self.1 + 8].try_into().unwrap());
        self.1 += 8;
        v
    }
    fn bytes(&mut self, n: usize) -> &'a [u8] {
        let v = &self.0[self.1..self.1 + n];
        self.1 += n;
        v
    }
}

fn header(rd: &mut Rd, magic: &str, seed: i64) -> (i32, i32, i32, i32) {
    assert_eq!(rd.bytes(8), magic.as_bytes());
    assert_eq!(rd.i64(), seed);
    (rd.i32(), rd.i32(), rd.i32(), rd.i32())
}

fn first_diff(a: &[u8], b: &[u8]) -> Option<usize> {
    a.iter().zip(b.iter()).position(|(x, y)| x != y)
}

#[test]
fn raw_chunks_match_the_beta_goldens() {
    for seed in SEEDS {
        let Some(data) = golden(seed, "raw") else { return };
        let mut rd = Rd(&data, 0);
        let (x0, z0, nx, nz) = header(&mut rd, "B173RAW1", seed);
        let g = BetaGenerator::new(seed);
        let mut climate_bad = 0;
        for _ in 0..nx * nz {
            let (cx, cz) = (rd.i32(), rd.i32());
            assert!(cx >= x0 && cz >= z0);
            let blocks = rd.bytes(32768);
            let heights = rd.bytes(256);
            let biomes = rd.bytes(256);
            let temps: Vec<u64> = (0..256).map(|_| rd.i64() as u64).collect();
            let downs: Vec<u64> = (0..256).map(|_| rd.i64() as u64).collect();
            let raw = g.generate(cx, cz);
            let ours_biomes: Vec<u8> = raw.biomes.iter().map(|b| *b as u8).collect();
            assert_eq!(ours_biomes, biomes, "seed {seed} chunk {cx},{cz}: biomes");
            let t: Vec<u64> = raw.temperatures.iter().map(|v| v.to_bits()).collect();
            let d: Vec<u64> = raw.downfalls.iter().map(|v| v.to_bits()).collect();
            if t != temps || d != downs {
                climate_bad += 1;
            }
            if let Some(i) = first_diff(&raw.blocks, blocks) {
                panic!("seed {seed} chunk {cx},{cz}: blocks differ first at index {i} (x {} z {} y {}): ours {} golden {}", i >> 11, (i >> 7) & 15, i & 127, raw.blocks[i], blocks[i]);
            }
            let chunk = BChunk::from_blocks(raw.blocks);
            assert_eq!(&chunk.height[..], heights, "seed {seed} chunk {cx},{cz}: height map");
        }
        assert_eq!(climate_bad, 0, "seed {seed}: temperatures / downfalls differ in bits");
    }
}

// ---- the populated goldens ------------------------------------------------------------------------------------------------------

/// A tiny reader of the uncompressed NBT the harness dumped: only what the tile entities use.
#[derive(Debug, Clone, PartialEq)]
enum N {
    Byte(i8),
    Short(i16),
    Int(i32),
    Str(String),
    List(Vec<N>),
    Comp(BTreeMap<String, N>),
    Other,
}

fn nbt_payload(rd: &mut Rd, t: u8) -> N {
    match t {
        1 => N::Byte(rd.bytes(1)[0] as i8),
        2 => N::Short(i16::from_be_bytes(rd.bytes(2).try_into().unwrap())),
        3 => N::Int(rd.i32()),
        4 => {
            rd.bytes(8);
            N::Other
        }
        5 => {
            rd.bytes(4);
            N::Other
        }
        6 => {
            rd.bytes(8);
            N::Other
        }
        8 => {
            let n = u16::from_be_bytes(rd.bytes(2).try_into().unwrap()) as usize;
            N::Str(String::from_utf8_lossy(rd.bytes(n)).into_owned())
        }
        9 => {
            let et = rd.bytes(1)[0];
            let n = rd.i32();
            N::List((0..n).map(|_| nbt_payload(rd, et)).collect())
        }
        10 => {
            let mut m = BTreeMap::new();
            loop {
                let t = rd.bytes(1)[0];
                if t == 0 {
                    break;
                }
                let n = u16::from_be_bytes(rd.bytes(2).try_into().unwrap()) as usize;
                let name = String::from_utf8_lossy(rd.bytes(n)).into_owned();
                m.insert(name, nbt_payload(rd, t));
            }
            N::Comp(m)
        }
        _ => panic!("nbt tag {t} not expected"),
    }
}

fn tiles_of_golden(bytes: &[u8]) -> Vec<String> {
    let mut rd = Rd(bytes, 0);
    assert_eq!(rd.bytes(1)[0], 10);
    let n = u16::from_be_bytes(rd.bytes(2).try_into().unwrap()) as usize;
    rd.bytes(n);
    let N::Comp(root) = nbt_payload(&mut rd, 10) else { unreachable!() };
    let Some(N::List(list)) = root.get("TileEntities") else { return Vec::new() };
    let mut out: Vec<String> = list
        .iter()
        .map(|t| {
            let N::Comp(m) = t else { panic!("tile is not a compound") };
            let int = |k: &str| match m.get(k) {
                Some(N::Int(v)) => *v,
                other => panic!("{k}: {other:?}"),
            };
            let id = match m.get("id") {
                Some(N::Str(s)) => s.clone(),
                _ => panic!("tile without id"),
            };
            let mut s = format!("{id}@{},{},{}", int("x"), int("y"), int("z"));
            if let Some(N::List(items)) = m.get("Items") {
                let mut v: Vec<String> = items
                    .iter()
                    .map(|i| {
                        let N::Comp(i) = i else { panic!() };
                        let g = |k: &str| match i.get(k) {
                            Some(N::Byte(v)) => *v as i32,
                            Some(N::Short(v)) => *v as i32,
                            other => panic!("{k}: {other:?}"),
                        };
                        format!("{}:{}x{}d{}", g("Slot"), g("id"), g("Count"), g("Damage"))
                    })
                    .collect();
                v.sort();
                s.push_str(&format!(" {v:?}"));
            }
            if let Some(N::Str(e)) = m.get("EntityId") {
                s.push_str(&format!(" {e}"));
            }
            if let Some(N::Short(d)) = m.get("Delay") {
                s.push_str(&format!(" delay {d}"));
            }
            s
        })
        .collect();
    out.sort();
    out
}

fn tiles_of_chunk(c: &BChunk, cx: i32, cz: i32) -> Vec<String> {
    let mut out: Vec<String> = c
        .tiles
        .iter()
        .map(|(&(x, y, z), t)| {
            let (wx, wz) = (cx * 16 + x as i32, cz * 16 + z as i32);
            match t {
                Tile::Chest(items) => {
                    let mut v: Vec<String> = items.iter().enumerate().filter_map(|(slot, s)| s.as_ref().map(|s| format!("{slot}:{}x{}d{}", s.id, s.count, s.damage))).collect();
                    v.sort();
                    format!("Chest@{wx},{y},{wz} {v:?}")
                }
                Tile::Spawner { entity, delay } => format!("MobSpawner@{wx},{y},{wz} {entity} delay {delay}"),
            }
        })
        .collect();
    out.sort();
    out
}

/// The harness: a fresh world, `World.random.setSeed(seed)`, chunks loaded x outer, z inner over [lo, lo + n); each load populates what became ready
/// (`ChunkCache.loadChunk`).
fn load_window(seed: i64, lo: i32, n: i32) -> BWorld {
    load_window_skip(seed, lo, n, 0)
}

fn load_window_skip(seed: i64, lo: i32, n: i32, skip: u8) -> BWorld {
    let g = BetaGenerator::new(seed);
    let rnd = JavaRandom::new(0);
    let mut w = BWorld::new(seed);
    w.debug_skip = skip;
    let pop = |w: &mut BWorld, cx: i32, cz: i32| {
        if let Some(c) = w.chunks.get_mut(&(cx, cz)) {
            if c.populated {
                return;
            }
            c.populated = true;
            populate(w, &g, &rnd, cx, cz);
        }
    };
    for cx in lo..lo + n {
        for cz in lo..lo + n {
            let raw = g.generate(cx, cz);
            w.add_chunk(cx, cz, BChunk::from_blocks(raw.blocks));
            let has = |w: &BWorld, x, z| w.has_chunk(x, z);
            if has(&w, cx + 1, cz + 1) && has(&w, cx, cz + 1) && has(&w, cx + 1, cz) {
                pop(&mut w, cx, cz);
            }
            if has(&w, cx - 1, cz) && has(&w, cx - 1, cz + 1) && has(&w, cx, cz + 1) {
                pop(&mut w, cx - 1, cz);
            }
            if has(&w, cx, cz - 1) && has(&w, cx + 1, cz - 1) && has(&w, cx + 1, cz) {
                pop(&mut w, cx, cz - 1);
            }
            if has(&w, cx - 1, cz - 1) && has(&w, cx, cz - 1) && has(&w, cx - 1, cz) {
                pop(&mut w, cx - 1, cz - 1);
            }
        }
    }
    w
}

#[test]
fn populated_chunks_match_the_beta_goldens() {
    let mut report = Vec::new();
    let mut total_bad = 0;
    for seed in SEEDS {
        let Some(data) = golden(seed, "pop") else { return };
        let mut rd = Rd(&data, 0);
        let (_x0, _z0, nx, nz) = header(&mut rd, "B173POP1", seed);
        let (lo, n) = (rd.i32(), rd.i32());
        let w = load_window(seed, lo, n);
        let mut bad_blocks = 0;
        let mut bad_meta = 0;
        let mut bad_height = 0;
        let mut bad_tiles = 0;
        for _ in 0..nx * nz {
            let (cx, cz) = (rd.i32(), rd.i32());
            let blocks = rd.bytes(32768);
            let meta = rd.bytes(16384);
            let heights = rd.bytes(256);
            let len = rd.i32() as usize;
            let tiles = tiles_of_golden(rd.bytes(len));
            let c = &w.chunks[&(cx, cz)];
            assert!(c.populated, "seed {seed} chunk {cx},{cz} not populated");
            if c.blocks != blocks {
                bad_blocks += 1;
                let i = first_diff(&c.blocks, blocks).unwrap();
                report.push(format!("seed {seed} chunk {cx},{cz}: block differs at x {} z {} y {}: ours {} golden {}", i >> 11, (i >> 7) & 15, i & 127, c.blocks[i], blocks[i]));
            }
            let unpacked: Vec<u8> = (0..32768).map(|i| if i & 1 == 0 { meta[i / 2] & 15 } else { meta[i / 2] >> 4 }).collect();
            if c.meta != unpacked {
                bad_meta += 1;
                let i = first_diff(&c.meta, &unpacked).unwrap();
                report.push(format!("seed {seed} chunk {cx},{cz}: meta differs at x {} z {} y {}: ours {} golden {} (block {})", i >> 11, (i >> 7) & 15, i & 127, c.meta[i], unpacked[i], c.blocks[i]));
            }
            if &c.height[..] != heights {
                bad_height += 1;
            }
            let ours = tiles_of_chunk(c, cx, cz);
            if ours != tiles {
                bad_tiles += 1;
                report.push(format!("seed {seed} chunk {cx},{cz}: tiles differ\n ours   {ours:?}\n golden {tiles:?}"));
            }
        }
        total_bad += bad_blocks + bad_meta + bad_height + bad_tiles;
        report.push(format!("seed {seed}: chunks with block diffs {bad_blocks}, meta diffs {bad_meta}, height diffs {bad_height}, tile diffs {bad_tiles}"));
    }
    let summary = report.join("\n");
    eprintln!("{summary}");
    assert_eq!(total_bad, 0, "populated chunks differ from the goldens:
{summary}");
}

#[test]
fn sky_light_matches_the_beta_goldens() {
    for seed in SEEDS {
        let Some(pop) = golden(seed, "pop") else { return };
        let Some(light) = golden(seed, "light") else { return };
        let mut p = Rd(&pop, 0);
        let (_, _, _, _) = header(&mut p, "B173POP1", seed);
        let (lo, n) = (p.i32(), p.i32());
        let w = load_window(seed, lo, n);
        let mut rd = Rd(&light, 0);
        let (_x0, _z0, nx, nz) = header(&mut rd, "B173LIT1", seed);
        let mut bad = 0;
        for _ in 0..nx * nz {
            let (cx, cz) = (rd.i32(), rd.i32());
            let sky = rd.bytes(16384);
            let block = rd.bytes(16384);
            assert!(block.iter().all(|&b| b == 0), "block light is zero in the goldens");
            let c = &w.chunks[&(cx, cz)];
            let unpacked: Vec<u8> = (0..32768).map(|i| if i & 1 == 0 { sky[i / 2] & 15 } else { sky[i / 2] >> 4 }).collect();
            if c.sky != unpacked {
                bad += 1;
            }
        }
        eprintln!("seed {seed}: chunks with sky light differences {bad}");
        assert_eq!(bad, 0, "seed {seed}: sky light");
    }
}

// ---- behaviour of the pieces ----------------------------------------------------------------------------------------------------

#[test]
fn the_biome_table_has_the_documented_corners() {
    use super::climate::compute;
    assert_eq!(compute(0.0, 0.0), BetaBiome::Tundra);
    assert_eq!(compute(1.0, 0.0), BetaBiome::Desert);
    assert_eq!(compute(0.6, 0.1), BetaBiome::Savanna);
    assert_eq!(compute(0.6, 1.0), BetaBiome::Swampland);
    assert_eq!(compute(0.3, 0.9), BetaBiome::Taiga);
    assert_eq!(compute(1.0, 1.0), BetaBiome::Rainforest);
    assert_eq!(compute(1.0, 0.5), BetaBiome::SeasonalForest);
    assert_eq!(compute(1.0, 0.3), BetaBiome::Plains);
    assert_eq!(compute(0.8, 0.6), BetaBiome::Forest);
    assert_eq!(compute(0.8, 0.3), BetaBiome::Shrubland);
}

#[test]
fn generation_is_a_pure_function_of_seed_and_chunk() {
    let g = BetaGenerator::new(1234);
    let a = g.generate(3, -7);
    let b = BetaGenerator::new(1234).generate(3, -7);
    assert_eq!(a.blocks, b.blocks);
    // another chunk in between does not matter
    let _ = g.generate(0, 0);
    assert_eq!(g.generate(3, -7).blocks, a.blocks);
    assert_eq!(a.blocks.len(), 32768);
    assert!(a.blocks.iter().any(|&b| b == 7), "bedrock");
}

#[test]
fn populate_leaves_unloaded_neighbours_alone() {
    // a window of one chunk: nothing outside it exists, the features read air there and write nothing, no panic
    let g = BetaGenerator::new(5);
    let mut w = BWorld::new(5);
    w.add_chunk(0, 0, BChunk::from_blocks(g.generate(0, 0).blocks));
    populate(&mut w, &g, &JavaRandom::new(0), 0, 0);
    assert_eq!(w.chunks.len(), 1);
}

#[test]
fn zz_diagnose_leaf_flags() {
    let seed = 42;
    let Some(data) = golden(seed, "pop") else { return };
    let mut rd = Rd(&data, 0);
    let (_x0, _z0, nx, nz) = header(&mut rd, "B173POP1", seed);
    let (lo, n) = (rd.i32(), rd.i32());
    let mut golden_chunks = Vec::new();
    for _ in 0..nx * nz {
        let (cx, cz) = (rd.i32(), rd.i32());
        let blocks = rd.bytes(32768).to_vec();
        let meta = rd.bytes(16384);
        let unpacked: Vec<u8> = (0..32768).map(|i| if i & 1 == 0 { meta[i / 2] & 15 } else { meta[i / 2] >> 4 }).collect();
        rd.bytes(256);
        let len = rd.i32() as usize;
        rd.bytes(len);
        golden_chunks.push((cx, cz, blocks, unpacked));
    }
    let mut out = String::new();
    for skip in [0u8, 4u8] {
        let w = load_window_skip(seed, lo, n, skip);
        let mut leaf_meta_diffs = 0;
        let mut ours_extra = 0;
        let mut golden_extra = 0;
        for (cx, cz, blocks, meta) in &golden_chunks {
            let c = &w.chunks[&(*cx, *cz)];
            for i in 0..32768 {
                if blocks[i] == 18 && c.blocks[i] == 18 && c.meta[i] != meta[i] {
                    leaf_meta_diffs += 1;
                    if c.meta[i] & 8 != 0 && meta[i] & 8 == 0 {
                        ours_extra += 1;
                        if skip == 0 {
                            let (lx, lz, y) = (i >> 11, (i >> 7) & 15, i & 127);
                            out.push_str(&format!("ours-only flag: chunk {cx},{cz} local {lx},{y},{lz} world {},{y},{} meta ours {} golden {}
", cx * 16 + lx as i32, cz * 16 + lz as i32, c.meta[i], meta[i]));
                        }
                    }
                    if c.meta[i] & 8 == 0 && meta[i] & 8 != 0 {
                        golden_extra += 1;
                    }
                }
            }
        }
        out.push_str(&format!("skip {skip}: leaf meta diffs {leaf_meta_diffs}, flag only ours {ours_extra}, flag only golden {golden_extra}
"));
    }
    // a neighbourhood
    let w = load_window_skip(seed, lo, n, 0);
    let at_g = |x: i32, y: i32, z: i32| -> (u8, u8) {
        let (cx, cz) = (x >> 4, z >> 4);
        let g = golden_chunks.iter().find(|c| c.0 == cx && c.1 == cz).unwrap();
        let i = (((x & 15) as usize) << 11) | (((z & 15) as usize) << 7) | y as usize;
        (g.2[i], g.3[i])
    };
    let at_o = |x: i32, y: i32, z: i32| -> (u8, u8) { (w.get_block(x, y, z), w.get_meta(x, y, z)) };
    for y in (88..=95).rev() {
        out.push_str(&format!("y {y}  (ours | golden), x 46..=52, z 48..=54
"));
        for z in 48..=54 {
            let mut a = String::new();
            let mut b = String::new();
            for x in 46..=52 {
                let (ob, om) = at_o(x, y, z);
                let (gb, gm) = at_g(x, y, z);
                a.push_str(&format!("{ob:2}:{om:<2} "));
                b.push_str(&format!("{gb:2}:{gm:<2} "));
            }
            out.push_str(&format!("{a}| {b}
"));
        }
    }
    panic!("{out}");
}
