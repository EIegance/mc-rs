//! `blend_demo` (world gen project, WG-C2): old vanilla terrain next to new terrain of an extreme config, with and without chunk
//! blending, as two isometric PNGs, plus what blending costs.
//!
//!   cargo run --release -p mc-core --example blend_demo -- [out_dir] [--preset more-mountains] [--sea 83] [--raise 2.0] [--seed 12345]
//!        [--no-carvers] [--river-zoom 3]
//!
//! A world of 8 x 8 saved vanilla chunks is made, the extreme config is activated (its frontier is those chunks), and every chunk of
//! a 20 x 12 chunk area is shown: the saved ones as the old generator made them, the rest as the new generator makes them. Writes
//! `seam_before.png` (no blending) and `seam_after.png`, prints the largest height step between neighbouring columns of the area
//! and the time per chunk for chunks inside the blend zone, blended vs plain. WG-C3 adds `xray_before.png` / `xray_after.png`: a map
//! of the same area from above with the caves and ravines under the ground in red and the rivers in blue (the dark line is the
//! border of the saved chunks); `--no-carvers` gives the new config no caves at all, so every red tunnel in the new chunks is an
//! old one that continues.

use std::collections::BTreeMap;
use std::io::Write;
use std::sync::Arc;
use std::time::Instant;

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::gen_config::{BaseKind, GenConfig};
use mc_core::overworld::{BlendLink, OverworldGenerator, RawChunk};
use mc_core::world::storage::RegionStorage;
use mc_core::world::{ChunkSource, World};
use mc_core::worldgen_ext::{WorldGenSetup, WorldgenConfig};


fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut out = std::path::PathBuf::from(".");
    let (mut preset, mut sea, mut raise) = ("more-mountains".to_string(), 83, 2.0f32);
    let (mut seed, mut no_carvers, mut river_zoom) = (12345i64, false, None::<i32>);
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--preset" => {
                i += 1;
                preset = args[i].clone();
            }
            "--sea" => {
                i += 1;
                sea = args[i].parse().unwrap();
            }
            "--raise" => {
                i += 1;
                raise = args[i].parse().unwrap();
            }
            "--seed" => {
                i += 1;
                seed = args[i].parse().unwrap();
            }
            "--no-carvers" => no_carvers = true,
            "--river-zoom" => {
                i += 1;
                river_zoom = Some(args[i].parse().unwrap());
            }
            other => out = other.into(),
        }
        i += 1;
    }
    std::thread::Builder::new().stack_size(256 << 20).spawn(move || run(&out, &preset, sea, raise, seed, no_carvers, river_zoom)).unwrap().join().unwrap();
}

fn run(out: &std::path::Path, preset: &str, sea: i32, raise: f32, seed: i64, no_carvers: bool, river_zoom: Option<i32>) {
    std::fs::create_dir_all(out).unwrap();
    let dir = std::env::temp_dir().join(format!("blend_demo_{}", std::process::id()));
    let world_dir = dir.join("w");
    let mut setup = WorldGenSetup::create(&world_dir, "vanilla", WorldGeneratorType::Default).unwrap();
    let mut w = World::new(true);
    let mut s = ChunkSource::with_config(seed, WorldGeneratorType::Default, false, setup.config.clone());
    s.gen_stamp = Some(setup.stamp.clone());
    w.source = Some(Box::new(s));
    w.storage = Some(RegionStorage::new(&world_dir));
    w.seed_unpinned(seed);
    for cx in 0..8 {
        for cz in 0..8 {
            w.load_chunk(cx, cz);
        }
    }
    let old: Vec<(i32, i32)> = (-4..12).flat_map(|x| (-4..12).map(move |z| (x, z))).filter(|&(x, z)| w.chunk(x, z).is_some()).collect();
    w.save_all_chunks().unwrap();
    let mut cfg: WorldgenConfig = mc_worldgen_config::preset(preset).expect("preset");
    cfg.gen.terrain.sea_level = sea;
    cfg.gen.terrain.height_sub -= raise;
    cfg.name = "demo".into();
    if let Some(z) = river_zoom {
        cfg.gen.layers.river_zoom_extra = z;
    }
    if no_carvers {
        cfg.gen.carvers.caves.enabled = false;
        cfg.gen.carvers.ravines.enabled = false;
    }
    setup.publish(&cfg).unwrap();
    let ctx = setup.blend.clone().expect("a frontier");
    eprintln!("{} saved chunks; new config {} (sea {sea}, base raised by {raise})", old.len(), preset);

    let vanilla = Arc::new(GenConfig::vanilla(BaseKind::VanillaDefault));
    let mut old_gen = OverworldGenerator::with_config(seed, vanilla.clone());
    let mut plain = OverworldGenerator::with_config(seed, setup.config.clone());
    let mut blend = OverworldGenerator::with_config(seed, setup.config.clone());
    blend.set_blend(Some(BlendLink { ctx, unstamped: vanilla }));

    // the area shown: x -4..16, z -2..10 (chunks)
    let area: Vec<(i32, i32)> = (-4..16).flat_map(|x| (-2..10).map(move |z| (x, z))).collect();
    let is_old = |c: &(i32, i32)| old.contains(c);
    let mut before: BTreeMap<(i32, i32), RawChunk> = BTreeMap::new();
    let mut after: BTreeMap<(i32, i32), RawChunk> = BTreeMap::new();
    let mut zone: Vec<(i32, i32)> = Vec::new();
    for c in &area {
        if is_old(c) {
            let r = old_gen.generate(c.0, c.1);
            before.insert(*c, r.clone());
            after.insert(*c, r);
        } else {
            before.insert(*c, plain.generate(c.0, c.1));
            after.insert(*c, blend.generate(c.0, c.1));
            if blend.last_blended() {
                zone.push(*c);
            }
        }
    }
    for (name, map) in [("seam_before.png", &before), ("seam_after.png", &after)] {
        let (w, h, px) = render(map, -4, -2, 20, 12);
        std::fs::write(out.join(name), png(w, h, &px)).unwrap();
        println!("{}: largest step between neighbouring columns {} blocks", out.join(name).display(), max_step(map));
    }

    for (name, map) in [("xray_before.png", &before), ("xray_after.png", &after)] {
        let (w, h, px) = xray(map, -4, -2, 20, 12, &old);
        std::fs::write(out.join(name), png(w, h, &px)).unwrap();
        println!("{}", out.join(name).display());
    }

    // cost: chunks of the zone, blended vs plain (median of 5 passes)
    let time = |g: &mut OverworldGenerator| {
        let mut runs: Vec<f64> = (0..5)
            .map(|_| {
                let t = Instant::now();
                for c in &zone {
                    std::hint::black_box(g.generate(c.0, c.1));
                }
                t.elapsed().as_secs_f64() * 1000.0 / zone.len() as f64
            })
            .collect();
        runs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        runs[2]
    };
    let (p, b) = (time(&mut plain), time(&mut blend));
    println!("{} zone chunks: plain {p:.3} ms/chunk, blended {b:.3} ms/chunk ({:.2}x)", zone.len(), b / p);
    // chunks beyond the reach cost nothing extra (a lookup)
    let far: Vec<(i32, i32)> = (40..48).flat_map(|x| (0..8).map(move |z| (x, z))).collect();
    let timef = |g: &mut OverworldGenerator| {
        let mut runs: Vec<f64> = (0..5)
            .map(|_| {
                let t = Instant::now();
                for c in &far {
                    std::hint::black_box(g.generate(c.0, c.1));
                }
                t.elapsed().as_secs_f64() * 1000.0 / far.len() as f64
            })
            .collect();
        runs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        runs[2]
    };
    let (p, b) = (timef(&mut plain), timef(&mut blend));
    println!("{} far chunks: plain {p:.3} ms/chunk, with a context {b:.3} ms/chunk ({:.2}x)", far.len(), b / p);
    let _ = std::fs::remove_dir_all(&dir);
}

fn top(r: &RawChunk, x: usize, z: usize) -> (usize, u8) {
    for y in (0..128).rev() {
        let b = r.blocks[x << 11 | z << 7 | y];
        if b != 0 {
            return (y, b);
        }
    }
    (0, 0)
}

/// The ground (not water) height of a column.
fn ground(r: &RawChunk, x: usize, z: usize) -> i32 {
    (0..128).rev().find(|&y| !matches!(r.blocks[x << 11 | z << 7 | y], 0 | 8 | 9)).map_or(0, |y| y as i32)
}

fn max_step(map: &BTreeMap<(i32, i32), RawChunk>) -> i32 {
    let at = |wx: i32, wz: i32| map.get(&(wx.div_euclid(16), wz.div_euclid(16))).map(|r| ground(r, wx.rem_euclid(16) as usize, wz.rem_euclid(16) as usize));
    let mut worst = 0;
    for &(cx, cz) in map.keys() {
        for x in 0..16 {
            for z in 0..16 {
                let (wx, wz) = (cx * 16 + x, cz * 16 + z);
                let h = at(wx, wz).unwrap();
                for (nx, nz) in [(wx + 1, wz), (wx, wz + 1)] {
                    if let Some(n) = at(nx, nz) {
                        worst = worst.max((h - n).abs());
                    }
                }
            }
        }
    }
    worst
}

fn colour(block: u8) -> [u8; 3] {
    match block {
        2 => [96, 160, 56],
        3 => [134, 96, 67],
        12 => [219, 207, 142],
        13 => [136, 126, 126],
        24 => [216, 203, 155],
        8 | 9 => [50, 90, 200],
        79 => [160, 190, 250],
        78 | 80 => [250, 250, 250],
        7 => [60, 60, 60],
        _ => [125, 125, 125],
    }
}

/// An isometric height field: column (x, z) at screen (4 (x - z), 2 (x + z) - 2 y), drawn far to near.
fn render(map: &BTreeMap<(i32, i32), RawChunk>, cx0: i32, cz0: i32, nx: i32, nz: i32) -> (usize, usize, Vec<u8>) {
    let (wx, wz) = (nx * 16, nz * 16);
    let width = ((wx + wz) * 4 + 16) as usize;
    let height = ((wx + wz) * 2 + 128 * 2 + 40) as usize;
    let mut px = vec![0u8; width * height * 3];
    for p in px.chunks_mut(3) {
        p.copy_from_slice(&[170, 200, 235]);
    }
    let col = |x: i32, z: i32| {
        let (c, lx, lz) = ((cx0 + x.div_euclid(16), cz0 + z.div_euclid(16)), x.rem_euclid(16) as usize, z.rem_euclid(16) as usize);
        map.get(&c).map(|r| top(r, lx, lz))
    };
    for d in 0..(wx + wz) {
        for x in 0..wx {
            let z = d - x;
            if z < 0 || z >= wz {
                continue;
            }
            let (y, b) = col(x, z).unwrap();
            let ahead = [col(x + 1, z), col(x, z + 1)].into_iter().flatten().map(|(h, _)| h as i32).min().unwrap_or(y as i32);
            let sx = (4 * (x - z) + 4 * wz) as usize;
            let sy = (2 * (x + z) - 2 * y as i32 + 128 * 2) as usize;
            let base = colour(b);
            // the shade of the top follows the slope toward the light (west/north)
            let slope = col(x - 1, z).map_or(0, |(h, _)| y as i32 - h as i32) + col(x, z - 1).map_or(0, |(h, _)| y as i32 - h as i32);
            let k = (1.0 + 0.05 * slope as f32).clamp(0.7, 1.25);
            let top_c = [(base[0] as f32 * k) as u8, (base[1] as f32 * k) as u8, (base[2] as f32 * k) as u8];
            let side_c = [base[0] * 3 / 5, base[1] * 3 / 5, base[2] * 3 / 5];
            let cliff = ((y as i32 - ahead).max(0) * 2) as usize;
            for dy in 0..(3 + cliff) {
                for dx in 0..4 {
                    let (xx, yy) = (sx + dx, sy + dy);
                    if xx < width && yy < height {
                        let c = if dy < 3 { top_c } else { side_c };
                        px[(yy * width + xx) * 3..][..3].copy_from_slice(&c);
                    }
                }
            }
        }
    }
    (width, height, px)
}

/// The area from above, 3 pixels per block: the ground shaded by height, rivers blue, the cells of caves and ravines (air under the
/// ground) red by how many there are in the column; the border of the saved chunks is a dark line, chunk borders a faint one.
fn xray(map: &BTreeMap<(i32, i32), RawChunk>, cx0: i32, cz0: i32, nx: i32, nz: i32, old: &[(i32, i32)]) -> (usize, usize, Vec<u8>) {
    const S: usize = 3;
    let (wx, wz) = ((nx * 16) as usize, (nz * 16) as usize);
    let (width, height) = (wx * S, wz * S);
    let mut px = vec![0u8; width * height * 3];
    for bz in 0..wz {
        for bx in 0..wx {
            let (c, lx, lz) = ((cx0 + (bx / 16) as i32, cz0 + (bz / 16) as i32), bx % 16, bz % 16);
            let r = &map[&c];
            let g = ground(r, lx, lz);
            let under = (11..(g - 3).max(11)).filter(|&y| r.blocks[lx << 11 | lz << 7 | y as usize] == 0).count();
            let river = matches!(r.biomes[lx | lz << 4], 7 | 11);
            let shade = 70.0 + g as f32 * 1.1;
            let mut col = [shade, shade * 1.05, shade * 0.9];
            if river {
                col = [40.0, 80.0, 220.0];
            }
            if under > 0 {
                let k = (under as f32 / 6.0).min(1.0);
                col = [col[0] * (1.0 - k) + 255.0 * k, col[1] * (1.0 - k) + 30.0 * k, col[2] * (1.0 - k) + 30.0 * k];
            }
            let edge = |dx: i32, dz: i32| old.contains(&c) != old.contains(&(c.0 + dx, c.1 + dz));
            let on_border = (lx == 0 && edge(-1, 0)) || (lx == 15 && edge(1, 0)) || (lz == 0 && edge(0, -1)) || (lz == 15 && edge(0, 1));
            let faint = lx == 0 || lz == 0;
            if on_border {
                col = [0.0, 0.0, 0.0];
            } else if faint {
                col = [col[0] * 0.85, col[1] * 0.85, col[2] * 0.85];
            }
            for dy in 0..S {
                for dx in 0..S {
                    let o = ((bz * S + dy) * width + bx * S + dx) * 3;
                    px[o..o + 3].copy_from_slice(&[col[0].clamp(0.0, 255.0) as u8, col[1].clamp(0.0, 255.0) as u8, col[2].clamp(0.0, 255.0) as u8]);
                }
            }
        }
    }
    (width, height, px)
}

// --- a PNG writer (the crate has no png dependency): stored deflate blocks through flate2's zlib ---------------------------

fn png(w: usize, h: usize, rgb: &[u8]) -> Vec<u8> {
    fn crc(data: &[u8]) -> u32 {
        let mut c = 0xFFFF_FFFFu32;
        for &b in data {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc(&body).to_be_bytes());
    }
    let mut raw = Vec::with_capacity((w * 3 + 1) * h);
    for row in rgb.chunks(w * 3) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(&raw).unwrap();
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z.finish().unwrap());
    chunk(&mut out, b"IEND", &[]);
    out
}
