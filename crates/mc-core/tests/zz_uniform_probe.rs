//! TEMPORARY probe (SECTION-UNIFORM measurement): resident section bytes of a generated area, dense vs uniform-aware.
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::chunk::Section;
use mc_core::nibbles::Nibbles;
use mc_core::world::{ChunkSource, World};

#[derive(Default)]
struct T {
    sections: u64,
    dense_bytes: u64,
    now_bytes: u64,
    compact_bytes: u64,
    uni: [u64; 3],
    dense_but_uniform: [u64; 3],
}

fn add(t: &mut T, s: &Section) {
    t.sections += 1;
    let fixed = s.blocks.len() + s.add.as_ref().map_or(0, |a| a.len());
    let arrays: Vec<Option<&Nibbles>> = vec![Some(&s.data), Some(&s.block_light), s.sky_light.as_ref()];
    let mut dense = fixed;
    let mut now = fixed;
    let mut compact = fixed;
    for (k, a) in arrays.iter().enumerate() {
        if let Some(a) = a {
            dense += a.len();
            now += a.heap_bytes();
            let c = Nibbles::from_vec(a.to_vec());
            compact += c.heap_bytes();
            if !a.is_dense() {
                t.uni[k] += 1;
            } else if !c.is_dense() {
                t.dense_but_uniform[k] += 1;
            }
        }
    }
    t.dense_bytes += dense as u64;
    t.now_bytes += now as u64;
    t.compact_bytes += compact as u64;
}

fn probe(bounds: Option<(i32, i32)>, radius: i32) -> String {
    let mut world = World::new(true);
    world.source = Some(Box::new(ChunkSource::new(12345, WorldGeneratorType::Default, true)));
    if let Some((lo, hi)) = bounds {
        world.set_bounds(mc_worldgen_config::WorldBounds::new(lo, hi).expect("bounds"));
    }
    world.seed_unpinned(12345);
    for cx in -radius..=radius {
        for cz in -radius..=radius {
            world.load_chunk(cx, cz);
        }
    }
    let mut t = T::default();
    let mut chunks = 0;
    for cx in -radius..=radius {
        for cz in -radius..=radius {
            let c = world.chunk(cx, cz).expect("loaded");
            if !c.terrain_populated {
                continue;
            }
            chunks += 1;
            for s in c.sections.iter().flatten() {
                add(&mut t, s);
            }
            if let Some(e) = c.ext.as_deref() {
                for (_, s) in e.sections() {
                    add(&mut t, s);
                }
            }
        }
    }
    let n = chunks.max(1) as f64;
    format!(
        "bounds {bounds:?} r{radius}: {chunks} chunks, {} sections ({:.1}/chunk); per chunk dense {:.1} KB, now {:.1} KB, if compacted {:.1} KB; uniform now (meta,blk,sky) {:?}, dense-but-uniform {:?}",
        t.sections,
        t.sections as f64 / n,
        t.dense_bytes as f64 / n / 1024.0,
        t.now_bytes as f64 / n / 1024.0,
        t.compact_bytes as f64 / n / 1024.0,
        t.uni,
        t.dense_but_uniform
    )
}

#[test]
fn zz_uniform_probe() {
    let a = probe(None, 5);
    let b = probe(Some((-128, 512)), 4);
    panic!("PROBE\n{a}\n{b}");
}
