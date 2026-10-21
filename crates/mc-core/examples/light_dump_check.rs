//! SRL-4: checks the light a client holds against the light computed from scratch from the blocks and height maps it holds
//! ([`mc_core::relight::Dense::relight_all`], the rule of vanilla's `findLight`). The input is a dump of the original 1.6.4 client's
//! world (`tools/clientprobe/RelightDump.java`, gzip, big endian):
//!
//!   int magic 0x52454c31, int playerChunkX, int playerChunkZ, int chunks,
//!   per chunk: int cx, int cz, 256 x short height, then y 0..255, z 0..15, x 0..15: short block id, byte sky, byte block.
//!
//! Prints one line per file: `chunks N compared C wrong W (sky S block B) low L high H` over the chunks whose 3 x 3 neighbourhood is
//! in the dump (the dump's outer ring only feeds the light of the inner chunks), and `first ...` for the first few wrong cells.
//!
//!   cargo run --release -p mc-core --example light_dump_check -- DUMP.bin.gz...

use std::collections::BTreeMap;
use std::io::Read;

use mc_core::relight::{Dense, Kind};

struct Chunk {
    heights: Vec<i32>,
    ids: Vec<i16>,
    sky: Vec<u8>,
    block: Vec<u8>,
}

fn read(path: &str) -> BTreeMap<(i32, i32), Chunk> {
    let mut raw = Vec::new();
    flate2::read::GzDecoder::new(std::fs::File::open(path).expect("open")).read_to_end(&mut raw).expect("gunzip");
    let mut p = 0usize;
    let i32_ = |p: &mut usize| {
        let v = i32::from_be_bytes(raw[*p..*p + 4].try_into().unwrap());
        *p += 4;
        v
    };
    assert_eq!(i32_(&mut p), 0x5245_4c31, "magic");
    let (_pcx, _pcz, n) = (i32_(&mut p), i32_(&mut p), i32_(&mut p));
    let mut out = BTreeMap::new();
    for _ in 0..n {
        let (cx, cz) = (i32_(&mut p), i32_(&mut p));
        let mut heights = Vec::with_capacity(256);
        for _ in 0..256 {
            heights.push(i16::from_be_bytes(raw[p..p + 2].try_into().unwrap()) as i32);
            p += 2;
        }
        let (mut ids, mut sky, mut block) = (Vec::with_capacity(65536), Vec::with_capacity(65536), Vec::with_capacity(65536));
        for _ in 0..65536 {
            ids.push(i16::from_be_bytes(raw[p..p + 2].try_into().unwrap()));
            sky.push(raw[p + 2]);
            block.push(raw[p + 3]);
            p += 4;
        }
        out.insert((cx, cz), Chunk { heights, ids, sky, block });
    }
    assert_eq!(p, raw.len(), "trailing bytes");
    out
}

fn main() {
    // (the relight recurses little, but the box is large)
    std::thread::Builder::new().stack_size(64 << 20).spawn(run).unwrap().join().unwrap();
}

fn run() {
    for path in std::env::args().skip(1) {
        let chunks = read(&path);
        let (mut compared, mut sky_w, mut block_w, mut low, mut high) = (0, 0usize, 0usize, 0usize, 0usize);
        let mut first = Vec::new();
        for (&(cx, cz), c) in &chunks {
            if !(-1..=1).all(|dz| (-1..=1).all(|dx| chunks.contains_key(&(cx + dx, cz + dz)))) {
                continue;
            }
            compared += 1;
            let mut d = Dense::new((cx - 1) << 4, (cz - 1) << 4, 48, 48);
            for dz in -1..=1 {
                for dx in -1..=1 {
                    let n = &chunks[&(cx + dx, cz + dz)];
                    for lz in 0..16 {
                        for lx in 0..16 {
                            let (x, z) = (((cx + dx) << 4) + lx, ((cz + dz) << 4) + lz);
                            d.fill_column(x, z, |y| n.ids[((y * 16 + lz) * 16 + lx) as usize] as i32);
                            d.set_height(x, z, n.heights[(lz * 16 + lx) as usize]);
                        }
                    }
                }
            }
            d.relight_all();
            for y in 0..256 {
                for lz in 0..16 {
                    for lx in 0..16 {
                        let (x, z) = ((cx << 4) + lx, (cz << 4) + lz);
                        let i = ((y * 16 + lz) * 16 + lx) as usize;
                        for (kind, have) in [(Kind::Sky, c.sky[i] as i32), (Kind::Block, c.block[i] as i32)] {
                            let want = d.get(kind, x, y, z);
                            if have != want {
                                if kind == Kind::Sky {
                                    sky_w += 1;
                                } else {
                                    block_w += 1;
                                }
                                if have < want {
                                    low += 1;
                                } else {
                                    high += 1;
                                }
                                if first.len() < 4 {
                                    first.push(format!("{kind:?}@{x},{y},{z} have {have} want {want}"));
                                }
                            }
                        }
                    }
                }
            }
        }
        println!("{path}: chunks {} compared {compared} wrong {} (sky {sky_w} block {block_w}) low {low} high {high}", chunks.len(), sky_w + block_w);
        if !first.is_empty() {
            println!("first {first:?}");
        }
    }
}
