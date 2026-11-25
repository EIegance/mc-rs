//! DEEP-BEACON-HANG: `getPrecipitationHeight` below y 0. A block that blocks movement or is liquid at y -2 is one above -1, the value the walk starts
//! from ("none"): the walk read that as "not found yet" and went round for ever - the server's weather tick of the column, the client's rain, with a
//! beacon (or a floor, a stone) at y -2 as the highest block of a column open to the sky. Every test runs the call on a thread with a timeout, so a
//! hang is a failure and not a stuck test run.
use super::*;
use crate::chunk::Chunk;

/// The precipitation height of column (3, 3) of a world with one block `id` at row `y` (and nothing else), in a world with the given bounds; `None`: no
/// answer in 20 s.
fn height_with(bounds: Option<mc_worldgen_config::WorldBounds>, y: i32, id: i32) -> Option<i32> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(move || {
            let mut w = World::new(true);
            if let Some(b) = bounds {
                w.set_bounds(b);
            }
            w.insert_chunk(Chunk::empty(0, 0));
            if id != 0 {
                assert!(w.set_block_with_metadata(3, y, 3, id, 0, 2), "the block at y {y} was placed");
            }
            let first = w.get_precipitation_height(3, 3);
            // (the second call reads the cache)
            let second = w.get_precipitation_height(3, 3);
            assert_eq!(first, second, "the cached answer is the first one");
            let _ = tx.send(first);
        })
        .unwrap();
    rx.recv_timeout(std::time::Duration::from_secs(20)).ok()
}

fn tall(y: i32, id: i32) -> Option<i32> {
    height_with(Some(mc_worldgen_config::WorldBounds::TALL), y, id)
}

#[test]
fn a_block_at_y_minus_2_does_not_hang_the_walk() {
    // stone, a beacon, glass (a block that blocks movement or is not a full cube), still water and bedrock: all stop the rain
    for id in [1, 138, 20, 9, 7] {
        assert_eq!(tall(-2, id), Some(-1), "block {id} at y -2: the rain lands one above it, at -1 (not a hang)");
    }
}

#[test]
fn the_rows_round_y_minus_2_and_down_the_deep_give_one_above_the_block() {
    for y in [-1, -3, -4, -17, -64, -127] {
        assert_eq!(tall(y, 1), Some(y + 1), "stone at y {y}");
    }
    // a beacon in each of the rows that were reported and compared
    for y in [-1, -2, -3, -14, -15, -16, -17] {
        assert_eq!(tall(y, 138), Some(y + 1), "beacon at y {y}");
    }
}

#[test]
fn the_rows_from_0_up_and_a_column_with_nothing_are_what_they_were() {
    for y in [0, 1, 5, 63, 64, 200, 255] {
        assert_eq!(tall(y, 1), Some(y + 1), "tall world, stone at y {y}");
    }
    // (the high band: the walk starts at the top of the highest band section)
    assert_eq!(tall(300, 1), Some(301));
    assert_eq!(tall(-2, 0), Some(-1), "nothing at all: -1");
    // a vanilla world: the walk ends at y 1 (the cell at y 0 is never looked at)
    for (y, want) in [(0, -1), (1, 2), (2, 3), (64, 65), (255, 256)] {
        assert_eq!(height_with(None, y, 1), Some(want), "vanilla bounds, stone at y {y}");
    }
    assert_eq!(height_with(None, 63, 0), Some(-1), "vanilla, nothing at all");
}

/// Two blocks in the column: the higher one counts, whichever rows they are in; a block at -2 under a higher one does not matter, and a higher block at
/// -2 over a lower one is the answer (the walk stops at the first).
#[test]
fn the_highest_block_of_the_column_counts() {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(move || {
            let mut out = Vec::new();
            for (rows, want) in [([-2, -9], -1), ([-2, 40], 41), ([-40, -2], -1), ([-1, -2], 0), ([-3, -2], -1)] {
                let mut w = World::new(true);
                w.set_bounds(mc_worldgen_config::WorldBounds::TALL);
                w.insert_chunk(Chunk::empty(0, 0));
                for y in rows {
                    w.set_block_with_metadata(5, y, 5, 138, 0, 2);
                }
                out.push((rows, want, w.get_precipitation_height(5, 5)));
            }
            let _ = tx.send(out);
        })
        .unwrap();
    let out = rx.recv_timeout(std::time::Duration::from_secs(20)).expect("no hang");
    for (rows, want, got) in out {
        assert_eq!(got, want, "blocks at {rows:?}");
    }
}

/// RAIN-AT: `is_raining_at` with its one-chunk fast path answers what the vanilla order of reads (sky access, precipitation height, biome) answers, for
/// cold and warm columns, columns with no stored biome, rows above and below the height, unloaded chunks and a sky-less dimension, rain and none.
#[test]
fn is_raining_at_matches_the_vanilla_reads() {
    fn vanilla(w: &mut World, x: i32, y: i32, z: i32) -> bool {
        if !w.is_raining() {
            return false;
        }
        if !w.has_sky_access(x, y, z) {
            return false;
        }
        if w.get_precipitation_height(x, z) > y {
            return false;
        }
        let b = w.biome_at(x, y, z);
        if b.is_snowy() { false } else { b.is_rainy() }
    }
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n) as i32
    };
    for rain in [true, false] {
        let mut w = World::new(true);
        for (cx, cz) in [(0, 0), (1, 0), (0, 1), (-1, -1)] {
            w.insert_chunk(Chunk::empty(cx, cz));
        }
        for _ in 0..1500 {
            let (x, z, y) = (next(48) - 16, next(48) - 16, next(80));
            let id = [1, 9, 20, 18, 31, 5][next(6) as usize];
            if w.is_chunk_loaded_at(x >> 4, z >> 4) {
                w.set_block_with_metadata(x, y, z, id, 0, 2);
            }
        }
        // (stored biomes: some columns keep 255, which asks the source; a snowy and a desert biome among the rest)
        for (cx, cz) in [(0, 0), (1, 0), (0, 1), (-1, -1)] {
            let ids = [255u8, 1, 2, 5, 4, 12];
            let c = w.chunk_mut(cx, cz).unwrap();
            for i in 0..256 {
                c.biomes[i] = ids[(i * 7 + (cx + cz + 2) as usize) % ids.len()];
            }
        }
        w.weather.raining = rain;
        w.weather.rain = if rain { 1.0 } else { 0.0 };
        w.weather.prev_rain = w.weather.rain;
        let mut asked = 0;
        for _ in 0..12000 {
            // (x and z also beyond the loaded square: the unloaded columns take the vanilla path in both)
            let (x, z, y) = (next(80) - 32, next(80) - 32, next(90) - 5);
            if !w.is_chunk_loaded_at(x >> 4, z >> 4) {
                continue;
            }
            asked += 1;
            let first = w.is_raining_at(x, y, z);
            let want = vanilla(&mut w, x, y, z);
            assert_eq!(first, want, "cold: ({x}, {y}, {z}) rain {rain}");
            assert_eq!(w.is_raining_at(x, y, z), want, "warm: ({x}, {y}, {z}) rain {rain}");
        }
        assert!(asked > 1000);
    }
}
