//! Beta 1.7.3 population inside the 1.6.4 world (WG-BETA-1). The b1.7.3 features run on a model of the b1.7.3 world (`crate::beta::world::BWorld`,
//! parity-tested against the original's goldens): the chunks `cx..=cx+1`, `cz..=cz+1` are copied in, `populate` runs, and every block that
//! changed is written back with the flags 2 of the vanilla population (client update, no neighbour notification). The chests and spawners of
//! dungeons get their contents here. Entities are not created (b1.7.3 spawns none when a chunk is populated).

use super::*;
use crate::beta::world::{BChunk, BWorld, Tile};
use crate::item::ItemStack;

/// The blocks and metadata of the chunks of a window, by chunk.
type Window = Vec<((i32, i32), Vec<u8>, Vec<u8>)>;

/// What the model made of the window: per chunk its blocks, its metadata and its tile entities (local x, y, local z).
type Populated = Vec<((i32, i32), Vec<u8>, Vec<u8>, Vec<((u8, u8, u8), Tile)>)>;

/// Runs the population of (cx, cz) on a model of the window. A spring can start a long chain of liquid ticks (the original recurses too), so it runs
/// on a thread of its own with a big stack.
fn run_model(gen: &crate::beta::BetaGenerator, world_random: i64, cx: i32, cz: i32, window: &Window) -> Populated {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn_scoped(scope, || {
                let mut model = BWorld::new(world_random);
                for (key, blocks, meta) in window {
                    let mut c = BChunk::from_blocks(blocks.clone());
                    c.meta = meta.clone();
                    model.add_chunk(key.0, key.1, c);
                }
                crate::beta::populate(&mut model, gen, &mc_jvm::JavaRandom::new(0), cx, cz);
                window
                    .iter()
                    .map(|(key, _, _)| {
                        let c = &model.chunks[key];
                        (*key, c.blocks.clone(), c.meta.clone(), c.tiles.iter().map(|(k, t)| (*k, t.clone())).collect())
                    })
                    .collect()
            })
            .expect("the populate thread starts")
            .join()
            .expect("the populate thread")
    })
}

impl World {
    /// `OverworldChunkGenerator.populateChunk` of b1.7.3 for chunk (cx, cz), whose three +x / +z neighbours are loaded.
    pub(crate) fn populate_beta(&mut self, cx: i32, cz: i32) {
        let Some(gen) = self.source.as_ref().and_then(|s| s.beta.clone()) else { return };
        self.populate_beta_shifted(&gen, cx, cz, 0);
    }

    /// [`populate_beta`](Self::populate_beta) with the Beta ground `shift` blocks away from where b1.7.3 put it (a Beta region of the 1.6.4 generator,
    /// WG-BETA-2): the model's row `y` is the world's row `y + shift`, so every height, ore level and sea level of the original moves together.
    pub(crate) fn populate_beta_shifted(&mut self, gen: &std::sync::Arc<crate::beta::BetaGenerator>, cx: i32, cz: i32, shift: i32) {
        // `World.random` of b1.7.3 is unseeded; here it is seeded from the world seed and the chunk, so a world generates the same everywhere
        let world_random = gen.seed ^ (cx as i64).wrapping_mul(341873128712) ^ (cz as i64).wrapping_mul(132897987541);
        let mut before: Window = Vec::with_capacity(4);
        for dx in 0..=1 {
            for dz in 0..=1 {
                let key = (cx + dx, cz + dz);
                let Some(chunk) = self.chunks.get(&key) else { continue };
                let mut blocks = vec![0u8; 32768];
                let mut meta = vec![0u8; 32768];
                for x in 0..16usize {
                    for z in 0..16usize {
                        for y in 0..128usize {
                            let wy = y as i32 + shift;
                            let i = x << 11 | z << 7 | y;
                            if wy < 0 {
                                // (below the world: bedrock)
                                blocks[i] = 7;
                                continue;
                            }
                            let id = chunk.get_block(x as i32, wy, z as i32);
                            // (a block the b1.7.3 world has no idea of reads as stone and is never written back, as it does not change)
                            blocks[i] = if (0..256).contains(&id) { id as u8 } else { 1 };
                            meta[i] = chunk.get_metadata(x as i32, wy, z as i32) as u8;
                        }
                    }
                }
                before.push((key, blocks, meta));
            }
        }
        let after = run_model(gen, world_random, cx, cz, &before);
        for ((key, blocks0, meta0), (_, blocks1, meta1, _)) in before.iter().zip(after.iter()) {
            for i in 0..32768usize {
                if blocks1[i] != blocks0[i] || meta1[i] != meta0[i] {
                    let (x, z, y) = (key.0 * 16 + (i >> 11) as i32, key.1 * 16 + ((i >> 7) & 15) as i32, (i & 127) as i32 + shift);
                    if y < 0 {
                        continue;
                    }
                    self.set_block_with_metadata(x, y, z, blocks1[i] as i32, meta1[i] as i32, 2);
                }
            }
        }
        for (key, _, _, tiles) in after {
            for ((lx, y, lz), tile) in tiles {
                let (x, y, z) = (key.0 * 16 + lx as i32, y as i32 + shift, key.1 * 16 + lz as i32);
                match tile {
                    Tile::Chest(items) => {
                        if self.get_block(x, y, z) != 54 {
                            continue;
                        }
                        for (slot, stack) in items.iter().enumerate() {
                            if let Some(s) = stack {
                                self.chest_set_item(x, y, z, slot as i32, ItemStack::new(s.id as i32, s.count as i32, s.damage as i32));
                            }
                        }
                    }
                    Tile::Spawner { entity, .. } => {
                        if let Some(crate::block_entity::BlockEntity::MobSpawner(s)) = self.get_block_entity(x, y, z) {
                            s.entity_type = entity;
                        }
                    }
                }
            }
        }
    }
}
