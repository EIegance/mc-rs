//! `OverworldChunkGenerator.populateChunk` of b1.7.3 (BETA173.md section 8), in the order of the source.

use super::climate::BetaBiome;
use super::features::*;
use super::world::*;
use super::BetaGenerator;
use mc_jvm::JavaRandom;

/// `Biome.pickTree`: the tree of a biome, drawn from the population Random.
fn pick_and_place_tree(w: &mut BWorld, r: &JavaRandom, biome: BetaBiome, x: i32, y: i32, z: i32) {
    match biome {
        BetaBiome::Forest => {
            if r.next_int_bounded(5) == 0 {
                oak_tree(w, r, x, y, z, true);
            } else if r.next_int_bounded(3) == 0 {
                LargeOak::new().place(w, r, x, y, z);
            } else {
                oak_tree(w, r, x, y, z, false);
            }
        }
        BetaBiome::Taiga => {
            if r.next_int_bounded(3) == 0 {
                pine_tree(w, r, x, y, z);
            } else {
                spruce_tree(w, r, x, y, z);
            }
        }
        BetaBiome::Rainforest => {
            if r.next_int_bounded(3) == 0 {
                LargeOak::new().place(w, r, x, y, z);
            } else {
                oak_tree(w, r, x, y, z, false);
            }
        }
        _ => {
            if r.next_int_bounded(10) == 0 {
                LargeOak::new().place(w, r, x, y, z);
            } else {
                oak_tree(w, r, x, y, z, false);
            }
        }
    }
}

/// `populateChunk(chunkX, chunkZ)` on a world whose chunks `cx..=cx+1`, `cz..=cz+1` are loaded. `r` is the generator's Random (reseeded here).
pub fn populate(w: &mut BWorld, g: &BetaGenerator, r: &JavaRandom, cx: i32, cz: i32) {
    w.fall_immediately = true;
    let bx = cx * 16;
    let bz = cz * 16;
    let biome = g.climate.get_biome(bx + 16, bz + 16);
    r.set_seed(g.seed);
    let a = (r.next_long() / 2).wrapping_mul(2).wrapping_add(1);
    let b = (r.next_long() / 2).wrapping_mul(2).wrapping_add(1);
    r.set_seed((cx as i64).wrapping_mul(a).wrapping_add((cz as i64).wrapping_mul(b)) ^ g.seed);

    if r.next_int_bounded(4) == 0 {
        let x = bx + r.next_int_bounded(16) + 8;
        let y = r.next_int_bounded(128);
        let z = bz + r.next_int_bounded(16) + 8;
        lake(w, r, x, y, z, WATER);
    }
    if r.next_int_bounded(8) == 0 {
        let x = bx + r.next_int_bounded(16) + 8;
        let inner = r.next_int_bounded(120) + 8;
        let y = r.next_int_bounded(inner);
        let z = bz + r.next_int_bounded(16) + 8;
        if y < 64 || r.next_int_bounded(10) == 0 {
            lake(w, r, x, y, z, LAVA);
        }
    }
    for _ in 0..8 {
        let x = bx + r.next_int_bounded(16) + 8;
        let y = r.next_int_bounded(128);
        let z = bz + r.next_int_bounded(16) + 8;
        dungeon(w, r, x, y, z);
    }
    for _ in 0..10 {
        let x = bx + r.next_int_bounded(16);
        let y = r.next_int_bounded(128);
        let z = bz + r.next_int_bounded(16);
        vein(w, r, x, y, z, CLAY, 32, true);
    }
    // dirt, gravel, coal, iron, gold, redstone, diamond, lapis: (block, size, count, y range)
    let ore = |w: &mut BWorld, block: u8, size: i32, count: i32, y_max: i32| {
        for _ in 0..count {
            let x = bx + r.next_int_bounded(16);
            let y = r.next_int_bounded(y_max);
            let z = bz + r.next_int_bounded(16);
            vein(w, r, x, y, z, block, size, false);
        }
    };
    ore(w, DIRT, 32, 20, 128);
    ore(w, GRAVEL, 32, 10, 128);
    ore(w, 16, 16, 20, 128);
    ore(w, 15, 8, 20, 64);
    ore(w, 14, 8, 2, 32);
    ore(w, 73, 7, 8, 16);
    ore(w, 56, 7, 1, 16);
    {
        let x = bx + r.next_int_bounded(16);
        let y = r.next_int_bounded(16) + r.next_int_bounded(16);
        let z = bz + r.next_int_bounded(16);
        vein(w, r, x, y, z, 21, 6, false);
    }

    let forest_noise = g.terrain.forest.get_value(bx as f64 * 0.5, bz as f64 * 0.5);
    let k = ((forest_noise / 8.0 + r.next_double() * 4.0 + 4.0) / 3.0) as i32;
    let mut trees = 0;
    if r.next_int_bounded(10) == 0 {
        trees += 1;
    }
    match biome {
        BetaBiome::Forest | BetaBiome::Rainforest | BetaBiome::Taiga => trees += k + 5,
        BetaBiome::SeasonalForest => trees += k + 2,
        BetaBiome::Desert | BetaBiome::Tundra | BetaBiome::Plains => trees -= 20,
        _ => {}
    }
    for _ in 0..trees {
        let x = bx + r.next_int_bounded(16) + 8;
        let z = bz + r.next_int_bounded(16) + 8;
        let tree_at = w.get_height(x, z);
        pick_and_place_tree(w, r, biome, x, tree_at, z);
    }

    let flowers = match biome {
        BetaBiome::Forest | BetaBiome::Taiga => 2,
        BetaBiome::SeasonalForest => 4,
        BetaBiome::Plains => 3,
        _ => 0,
    };
    for _ in 0..flowers {
        let x = bx + r.next_int_bounded(16) + 8;
        let y = r.next_int_bounded(128);
        let z = bz + r.next_int_bounded(16) + 8;
        plant(w, r, x, y, z, YELLOW_FLOWER);
    }
    let grass = match biome {
        BetaBiome::Forest | BetaBiome::SeasonalForest => 2,
        BetaBiome::Rainforest | BetaBiome::Plains => 10,
        BetaBiome::Taiga => 1,
        _ => 0,
    };
    for _ in 0..grass {
        let mut variant = 1;
        if biome == BetaBiome::Rainforest && r.next_int_bounded(3) != 0 {
            variant = 2;
        }
        let x = bx + r.next_int_bounded(16) + 8;
        let y = r.next_int_bounded(128);
        let z = bz + r.next_int_bounded(16) + 8;
        tall_plant(w, r, x, y, z, variant);
    }
    if biome == BetaBiome::Desert {
        for _ in 0..2 {
            let x = bx + r.next_int_bounded(16) + 8;
            let y = r.next_int_bounded(128);
            let z = bz + r.next_int_bounded(16) + 8;
            dead_bush(w, r, x, y, z);
        }
    }
    if r.next_int_bounded(2) == 0 {
        let x = bx + r.next_int_bounded(16) + 8;
        let y = r.next_int_bounded(128);
        let z = bz + r.next_int_bounded(16) + 8;
        plant(w, r, x, y, z, RED_FLOWER);
    }
    if r.next_int_bounded(4) == 0 {
        let x = bx + r.next_int_bounded(16) + 8;
        let y = r.next_int_bounded(128);
        let z = bz + r.next_int_bounded(16) + 8;
        plant(w, r, x, y, z, BROWN_MUSHROOM);
    }
    if r.next_int_bounded(8) == 0 {
        let x = bx + r.next_int_bounded(16) + 8;
        let y = r.next_int_bounded(128);
        let z = bz + r.next_int_bounded(16) + 8;
        plant(w, r, x, y, z, RED_MUSHROOM);
    }
    for _ in 0..10 {
        let x = bx + r.next_int_bounded(16) + 8;
        let y = r.next_int_bounded(128);
        let z = bz + r.next_int_bounded(16) + 8;
        sugarcane(w, r, x, y, z);
    }
    if r.next_int_bounded(32) == 0 {
        let x = bx + r.next_int_bounded(16) + 8;
        let y = r.next_int_bounded(128);
        let z = bz + r.next_int_bounded(16) + 8;
        pumpkin_patch(w, r, x, y, z);
    }
    if biome == BetaBiome::Desert {
        for _ in 0..10 {
            let x = bx + r.next_int_bounded(16) + 8;
            let y = r.next_int_bounded(128);
            let z = bz + r.next_int_bounded(16) + 8;
            cactus(w, r, x, y, z);
        }
    }
    for _ in 0..50 {
        let x = bx + r.next_int_bounded(16) + 8;
        let inner = r.next_int_bounded(120) + 8;
        let y = r.next_int_bounded(inner);
        let z = bz + r.next_int_bounded(16) + 8;
        liquid_fall(w, r, x, y, z, FLOWING_WATER);
    }
    for _ in 0..20 {
        let x = bx + r.next_int_bounded(16) + 8;
        let i1 = r.next_int_bounded(112) + 8;
        let i2 = r.next_int_bounded(i1) + 8;
        let y = r.next_int_bounded(i2);
        let z = bz + r.next_int_bounded(16) + 8;
        liquid_fall(w, r, x, y, z, FLOWING_LAVA);
    }

    let temps = g.climate.get_temperatures(bx + 8, bz + 8, 16, 16);
    for x in bx + 8..bx + 8 + 16 {
        for z in bz + 8..bz + 8 + 16 {
            let (dx, dz) = (x - (bx + 8), z - (bz + 8));
            let y = w.get_precipitation_height(x, z);
            let t = temps[(dx * 16 + dz) as usize] - (y - 64) as f64 / 64.0 * 0.3;
            if t < 0.5 && y > 0 && y < 128 && w.is_air(x, y, z) && w.get_material(x, y - 1, z).blocks_movement() && w.get_material(x, y - 1, z) != Mat::Ice {
                w.set_block(x, y, z, SNOW_LAYER);
            }
        }
    }
    w.fall_immediately = false;
}
