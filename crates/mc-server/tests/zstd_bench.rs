//! ZSTD-WIRE bench: zlib 6 against zstd 1 / 3 on real chunks (forest, ocean, plains, the underground of the same columns, superflat): the bytes of a
//! bulk chunk packet (5 columns), the compress and inflate time per column, and the region chunk NBT at zlib 6 / zstd 3 / zstd 9. Silent unless
//! `MC_ZSTD_BENCH` is set; then the table is the panic message of the test (a passing test's output is not kept by the test runner).
//!
//! `python -I tools/scripts/remote.py test --vm oracle --summary -- --profile release -p mc-server -k zstd_bench --env MC_ZSTD_BENCH=1`

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::compression::{self, zstd_compress, zstd_decompress_into};
use mc_core::nbt::{self, Nbt, NamedCompound, NbtCompound};
use mc_core::world::World;
use mc_jvm::JString;
use std::fmt::Write as _;
use std::time::Instant;

const SEED: i64 = 3;
const PER_GROUP: usize = 40;

/// Seconds of the fastest of `rounds` runs of `f`.
fn best(rounds: usize, mut f: impl FnMut()) -> f64 {
    (0..rounds)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed().as_secs_f64()
        })
        .fold(f64::MAX, f64::min)
}

fn columns_in(world: &World, keys: &[(i32, i32)], sections: i32) -> Vec<Vec<u8>> {
    // bulk packets of five columns, as the server sends them
    keys.chunks(5)
        .map(|g| {
            let mut all = Vec::new();
            for &(x, z) in g {
                let chunk = world.chunk(x, z).expect("loaded");
                let (bytes, _, _) = mc_server::data::write_chunk_data(chunk, true, sections, world.has_sky_light);
                all.extend_from_slice(&bytes);
            }
            all
        })
        .collect()
}

fn nbt_of(world: &World, keys: &[(i32, i32)]) -> Vec<Vec<u8>> {
    keys.iter()
        .map(|&(x, z)| {
            let level = world.chunk(x, z).expect("loaded").write_nbt_first_session(world.time, world.has_sky_light, &[]);
            let mut root = NbtCompound::new();
            root.put("Level", Nbt::Compound(level));
            nbt::write(&NamedCompound { name: JString::new(), compound: root }).unwrap()
        })
        .collect()
}

fn table(out: &mut String, name: &str, cols: usize, packets: &[Vec<u8>]) {
    let raw: usize = packets.iter().map(Vec::len).sum();
    let zl: Vec<Vec<u8>> = packets.iter().map(|p| mc_server::data::deflate_into_input_sized(p)).collect();
    let z1: Vec<Vec<u8>> = packets.iter().map(|p| zstd_compress(p, 1)).collect();
    let z3: Vec<Vec<u8>> = packets.iter().map(|p| zstd_compress(p, 3)).collect();
    let sz = |v: &Vec<Vec<u8>>| v.iter().map(Vec::len).sum::<usize>();
    let per = |s: f64| s * 1000.0 / cols as f64;
    let t_zl = best(5, || {
        for p in packets {
            std::hint::black_box(mc_server::data::deflate_into_input_sized(p));
        }
    });
    let t_z1 = best(5, || {
        for p in packets {
            std::hint::black_box(zstd_compress(p, 1));
        }
    });
    let t_z3 = best(5, || {
        for p in packets {
            std::hint::black_box(zstd_compress(p, 3));
        }
    });
    let mut buf = vec![0u8; 5 * 200_000];
    let i_zl = best(5, || {
        for (z, p) in zl.iter().zip(packets) {
            compression::inflate_once(z, &mut buf[..p.len()]).unwrap();
        }
    });
    let i_z1 = best(5, || {
        for z in &z1 {
            zstd_decompress_into(z, &mut buf).unwrap();
        }
    });
    writeln!(
        out,
        "{name:<12} {cols:>3} cols raw {:>7.1} KB/col | bytes/col zlib6 {:>7.0} zstd1 {:>7.0} zstd3 {:>7.0} | compress ms/col zlib6 {:>6.3} zstd1 {:>6.3} zstd3 {:>6.3} | inflate ms/col zlib {:>6.3} zstd {:>6.3}",
        raw as f64 / cols as f64 / 1000.0,
        sz(&zl) as f64 / cols as f64,
        sz(&z1) as f64 / cols as f64,
        sz(&z3) as f64 / cols as f64,
        per(t_zl),
        per(t_z1),
        per(t_z3),
        per(i_zl),
        per(i_z1),
    )
    .unwrap();
}

/// Size and compress time of one group's bulk packets at several zstd levels (the level choice).
fn levels(out: &mut String, name: &str, cols: usize, packets: &[Vec<u8>]) {
    let zl: usize = packets.iter().map(|p| mc_server::data::deflate_into_input_sized(p).len()).sum();
    write!(out, "{name:<8} per col: zlib6 {:>5.0} B |", zl as f64 / cols as f64).unwrap();
    for level in [1, 2, 3, 5, 7, 9, 12, 15] {
        let sz: usize = packets.iter().map(|p| zstd_compress(p, level).len()).sum();
        let t = best(3, || {
            for p in packets {
                std::hint::black_box(zstd_compress(p, level));
            }
        });
        write!(out, " z{level} {:>5.0} B {:>5.3} ms |", sz as f64 / cols as f64, t * 1000.0 / cols as f64).unwrap();
    }
    writeln!(out).unwrap();
}

fn region_table(out: &mut String, name: &str, chunks: &[Vec<u8>]) {
    let n = chunks.len();
    let raw: usize = chunks.iter().map(Vec::len).sum();
    let sizes = |f: &dyn Fn(&[u8]) -> Vec<u8>| chunks.iter().map(|c| f(c).len()).sum::<usize>();
    let time = |f: &dyn Fn(&[u8]) -> Vec<u8>| {
        best(3, || {
            for c in chunks {
                std::hint::black_box(f(c));
            }
        }) * 1000.0
            / n as f64
    };
    let zl = |c: &[u8]| compression::zlib_compress(c);
    let z3 = |c: &[u8]| zstd_compress(c, 3);
    let z9 = |c: &[u8]| zstd_compress(c, 9);
    writeln!(
        out,
        "{name:<12} {n:>3} chunk NBT {:>7.1} KB | bytes/chunk zlib6 {:>7.0} zstd3 {:>7.0} zstd9 {:>7.0} | compress ms/chunk zlib6 {:>6.3} zstd3 {:>6.3} zstd9 {:>6.3}",
        raw as f64 / n as f64 / 1000.0,
        sizes(&zl) as f64 / n as f64,
        sizes(&z3) as f64 / n as f64,
        sizes(&z9) as f64 / n as f64,
        time(&zl),
        time(&z3),
        time(&z9),
    )
    .unwrap();
}

#[test]
fn zstd_bench() {
    if std::env::var("MC_ZSTD_BENCH").is_err() {
        return;
    }
    let mut out = String::new();
    // a generated world: every chunk of a square loaded (the inner ones are populated: trees, caves, ore), grouped by the biome of the middle
    let started = mc_core::server::start_with(SEED, WorldGeneratorType::Default, true);
    let mut world = started.world;
    let r = 13;
    for x in -r..=r {
        for z in -r..=r {
            world.load_chunk(x, z);
        }
    }
    let (mut forest, mut ocean, mut plains, mut other) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for x in -r + 1..r {
        for z in -r + 1..r {
            let Some(c) = world.chunk(x, z) else { continue };
            match c.biomes[8 * 16 + 8] {
                4 | 18 => forest.push((x, z)),
                0 | 24 => ocean.push((x, z)),
                1 => plains.push((x, z)),
                _ => other.push((x, z)),
            }
        }
    }
    writeln!(out, "seed {SEED}: {} forest, {} ocean, {} plains, {} other columns found (up to {PER_GROUP} each are measured)", forest.len(), ocean.len(), plains.len(), other.len()).unwrap();
    let mut groups: Vec<(&str, Vec<(i32, i32)>)> = vec![("forest", forest), ("ocean", ocean), ("plains", plains)];
    groups.push(("mixed", other));
    for (name, keys) in &mut groups {
        keys.truncate(PER_GROUP);
        if keys.len() >= 5 {
            let keys: Vec<(i32, i32)> = keys.iter().copied().take(keys.len() / 5 * 5).collect();
            table(&mut out, name, keys.len(), &columns_in(&world, &keys, 65535));
            levels(&mut out, name, keys.len(), &columns_in(&world, &keys, 65535));
        }
    }
    // the underground of the same columns: the four lowest sections (caves, ore, stone)
    let all: Vec<(i32, i32)> = groups.iter().flat_map(|(_, k)| k.iter().copied()).take(40).collect();
    let all: Vec<(i32, i32)> = all.iter().copied().take(all.len() / 5 * 5).collect();
    table(&mut out, "cave (y<64)", all.len(), &columns_in(&world, &all, 0x000F));
    // superflat
    let flat = {
        let mut w = World::new(true);
        w.generator_flat = true;
        w.source = Some(Box::new(mc_core::world::ChunkSource::new_flat(SEED, "", false)));
        w
    };
    let mut flat = flat;
    let fk: Vec<(i32, i32)> = (0..8).flat_map(|x| (0..5).map(move |z| (x, z))).collect();
    for &(x, z) in &fk {
        flat.load_chunk(x, z);
    }
    table(&mut out, "superflat", fk.len(), &columns_in(&flat, &fk, 65535));
    writeln!(out).unwrap();
    // region chunk NBT
    for (name, keys) in &groups {
        if keys.len() >= 5 {
            region_table(&mut out, name, &nbt_of(&world, keys));
        }
    }
    region_table(&mut out, "superflat", &nbt_of(&flat, &fk));
    panic!("ZSTD BENCH RESULT\n{out}");
}
