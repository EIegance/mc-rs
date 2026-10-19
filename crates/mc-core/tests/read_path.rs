//! The read path of `World` (SERVER_PERF SP10): `get_block`, `get_block_metadata`, `get_light` and `find_light` answer
//! what a plain map of chunks read through `Chunk` / `Section` answers, for coordinates in range, on the edges, out of
//! range, in unloaded chunks, and after chunks are loaded and unloaded in between (the slot cache and its absent slots).

use mc_core::chunk::{Chunk, Section};
use mc_core::world::{LightType, World};
use mc_jvm::JavaRandom;
use std::collections::HashMap;

const BLOCKS: [i32; 9] = [0, 1, 18, 20, 9, 50, 89, 3, 79];

fn random_chunk(r: &JavaRandom, cx: i32, cz: i32, has_sky: bool) -> Chunk {
    let mut c = Chunk::empty(cx, cz);
    for sy in 0..16 {
        if r.next_int_bounded(4) == 0 {
            continue; // a missing section
        }
        let mut s = Section::new(sy * 16, has_sky);
        for i in 0..4096 {
            let (x, y, z) = (i & 15, i >> 8, i >> 4 & 15);
            if r.next_int_bounded(3) == 0 {
                s.set_block(x, y, z, BLOCKS[r.next_int_bounded(BLOCKS.len() as i32) as usize]);
            }
            s.set_metadata(x, y, z, r.next_int_bounded(16));
            s.set_block_light(x, y, z, r.next_int_bounded(16));
            if has_sky {
                s.set_sky_light(x, y, z, r.next_int_bounded(16));
            }
        }
        c.sections[sy as usize] = Some(Box::new(s));
    }
    for h in c.height_map.iter_mut() {
        *h = r.next_int_bounded(200);
    }
    c
}

/// The vanilla reads on a plain chunk map (`World.getBlock`, `getBlockMetadata`, `getLight` with their range rules).
struct Model {
    chunks: HashMap<(i32, i32), Chunk>,
    has_sky: bool,
}

impl Model {
    fn in_world(x: i32, z: i32) -> bool {
        (-30000000..30000000).contains(&x) && (-30000000..30000000).contains(&z)
    }
    fn block(&self, x: i32, y: i32, z: i32) -> i32 {
        if !Self::in_world(x, z) || !(0..256).contains(&y) {
            return 0;
        }
        self.chunks.get(&(x >> 4, z >> 4)).map_or(0, |c| c.get_block(x & 15, y, z & 15))
    }
    fn meta(&self, x: i32, y: i32, z: i32) -> i32 {
        if !Self::in_world(x, z) || !(0..256).contains(&y) {
            return 0;
        }
        self.chunks.get(&(x >> 4, z >> 4)).map_or(0, |c| c.get_metadata(x & 15, y, z & 15))
    }
    fn light(&self, t: LightType, x: i32, y: i32, z: i32) -> i32 {
        let y = y.clamp(0, 255);
        if !Self::in_world(x, z) {
            return t.default_value();
        }
        let Some(c) = self.chunks.get(&(x >> 4, z >> 4)) else { return t.default_value() };
        let (lx, lz) = (x & 15, z & 15);
        match &c.sections[(y >> 4) as usize] {
            None => {
                if c.has_sky_access_at(lx, y, lz) {
                    t.default_value()
                } else {
                    0
                }
            }
            Some(s) => match t {
                LightType::Sky => {
                    if self.has_sky {
                        s.get_sky_light(lx, y & 15, lz)
                    } else {
                        0
                    }
                }
                LightType::Block => s.get_block_light(lx, y & 15, lz),
            },
        }
    }
}

fn coord(r: &JavaRandom) -> i32 {
    // mostly the loaded window (-3..3 chunks), its edges, a distant chunk 32 chunks away (a shared cache slot), the world edge
    match r.next_int_bounded(12) {
        0 => 29_999_999 - r.next_int_bounded(40),
        1 => -30_000_000 + r.next_int_bounded(40),
        2 => 30_000_000 + r.next_int_bounded(100),
        3 => -30_000_001 - r.next_int_bounded(100),
        4 => 512 + r.next_int_bounded(48) - 16,
        _ => r.next_int_bounded(112) - 48,
    }
}

/// A chunk key: the window, 32 chunks away (a shared cache slot), or around the world edge (chunks past it exist too).
fn key(r: &JavaRandom) -> (i32, i32) {
    match r.next_int_bounded(6) {
        0 => (1_874_997 + r.next_int_bounded(10), r.next_int_bounded(8) - 3),
        1 => (-1_875_010 + r.next_int_bounded(10), r.next_int_bounded(8) - 3),
        _ => (r.next_int_bounded(8) - 3 + 32 * r.next_int_bounded(2), r.next_int_bounded(8) - 3),
    }
}

fn run(has_sky: bool, seed: i64) {
    let r = JavaRandom::new(seed);
    let mut w = World::new(has_sky);
    w.empty_for_missing = true; // the client's reads of a missing chunk, so `get_block` can be asked anywhere
    let mut m = Model { chunks: HashMap::new(), has_sky };
    for step in 0..40_000 {
        match r.next_int_bounded(40) {
            0 | 1 => {
                let k = key(&r);
                if let std::collections::hash_map::Entry::Vacant(e) = m.chunks.entry(k) {
                    let c = random_chunk(&r, k.0, k.1, has_sky);
                    e.insert(c.clone());
                    w.insert_chunk(c);
                }
            }
            2 => {
                let k = key(&r);
                assert_eq!(w.remove_chunk(k.0, k.1), m.chunks.remove(&k).is_some(), "remove {k:?} at {step}");
            }
            _ => {
                let (x, y, z) = (coord(&r), r.next_int_bounded(300) - 20, coord(&r));
                assert_eq!(w.get_block(x, y, z), m.block(x, y, z), "block {x},{y},{z} at {step}");
                assert_eq!(w.get_block_metadata(x, y, z), m.meta(x, y, z), "meta {x},{y},{z} at {step}");
                assert_eq!(w.has_chunk(x >> 4, z >> 4), m.chunks.contains_key(&(x >> 4, z >> 4)), "has_chunk {x},{z} at {step}");
                for t in [LightType::Sky, LightType::Block] {
                    assert_eq!(w.get_light(t, x, y, z), m.light(t, x, y, z), "light {t:?} {x},{y},{z} at {step}");
                    // findLight: the interior fast path equals the accessor path (only for cells whose chunk is loaded)
                    if m.chunks.contains_key(&(x >> 4, z >> 4)) {
                        let (fast, generic) = w.find_light_both(x, y, z, t);
                        assert_eq!(fast, generic, "find_light {t:?} {x},{y},{z} at {step}");
                    }
                }
            }
        }
    }
}

#[test]
fn reads_equal_the_plain_chunk_map_with_sky() {
    run(true, 11);
}

#[test]
fn reads_equal_the_plain_chunk_map_without_sky() {
    run(false, 12);
}
