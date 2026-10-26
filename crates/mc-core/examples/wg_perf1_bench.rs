//! WG-PERF-1 micro bench: the 82 ore veins of one population (placeVeins) on a fabricated stone area, the reference
//! implementation (`VeinFeature::place_reference`) against the current one, interleaved, with a block checksum and the
//! Random's state compared after every repetition.
//!
//!   cargo run --release -p mc-core --example wg_perf1_bench [-- REPS]

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::feature::VeinFeature;
use mc_core::world::{ChunkSource, World};
use mc_jvm::JavaRandom;
use std::time::Instant;

/// A generated, populated area (seed 12345, no structures): realistic stone / air / earlier-ore mix.
fn area() -> World {
    let mut world = World::new(true);
    world.source = Some(Box::new(ChunkSource::new(12345, WorldGeneratorType::Default, false)));
    world.seed_unpinned(12345);
    for cx in -3..=3 {
        for cz in -3..=3 {
            world.load_chunk(cx, cz);
        }
    }
    world
}

/// (count, block, size, min, max) as `FeatureDecorator.placeVeins`.
const VEINS: [(i32, i32, i32, i32, i32); 7] =
    [(20, 3, 32, 0, 128), (10, 13, 32, 0, 128), (20, 16, 16, 0, 128), (20, 15, 8, 0, 64), (2, 14, 8, 0, 32), (8, 73, 7, 0, 16), (1, 56, 7, 0, 16)];

type Place = fn(&mut World, &JavaRandom, i32, i32, i32, i32, i32);

fn run(world: &mut World, rnd: &JavaRandom, x: i32, z: i32, place: Place) {
    for &(count, block, size, min, max) in &VEINS {
        for _ in 0..count {
            let vx = x + rnd.next_int_bounded(16);
            let vy = rnd.next_int_bounded(max - min) + min;
            let vz = z + rnd.next_int_bounded(16);
            place(world, rnd, vx, vy, vz, block, size);
        }
    }
    let (min, max) = (16, 16);
    let vx = x + rnd.next_int_bounded(16);
    let vy = rnd.next_int_bounded(max) + rnd.next_int_bounded(max) + (min - max);
    let vz = z + rnd.next_int_bounded(16);
    place(world, rnd, vx, vy, vz, 21, 6);
}

fn reference(w: &mut World, r: &JavaRandom, x: i32, y: i32, z: i32, block: i32, size: i32) {
    VeinFeature::new(block, size).place_reference(w, r, x, y, z);
}

fn current(w: &mut World, r: &JavaRandom, x: i32, y: i32, z: i32, block: i32, size: i32) {
    VeinFeature::new(block, size).place(w, r, x, y, z);
}

fn checksum(w: &mut World) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for x in -32..48 {
        for z in -32..48 {
            for y in 0..128 {
                h = (h ^ w.get_block(x, y, z) as u64).wrapping_mul(0x100000001b3);
            }
        }
    }
    h
}

fn main() {
    std::thread::Builder::new().stack_size(512 << 20).spawn(real_main).unwrap().join().unwrap();
}

fn real_main() {
    let reps: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(40);
    let variants: [(&str, Place); 2] = [("reference", reference), ("current", current)];
    let mut times: Vec<Vec<f64>> = vec![Vec::new(); variants.len()];
    for rep in 0..reps {
        let mut sums = Vec::new();
        for (i, (name, f)) in variants.iter().enumerate() {
            let mut world = area();
            let rnd = JavaRandom::new(1000 + rep as i64);
            let t = Instant::now();
            for (ox, oz) in [(0, 0), (16, 0), (0, 16), (-16, 0)] {
                run(&mut world, &rnd, ox, oz, *f);
            }
            times[i].push(t.elapsed().as_secs_f64() * 1000.0);
            sums.push((checksum(&mut world), rnd.next_long(), *name));
        }
        for s in &sums[1..] {
            assert_eq!((s.0, s.1), (sums[0].0, sums[0].1), "rep {rep}: {} differs from {}", s.2, sums[0].2);
        }
    }
    for (i, (name, _)) in variants.iter().enumerate() {
        let mut v = times[i].clone();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!("{name:>10}: median {:.4} ms  min {:.4} ms per 4 x placeVeins (328 veins)", v[v.len() / 2], v[0]);
    }
}
