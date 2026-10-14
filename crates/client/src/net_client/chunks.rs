//! The chunks and blocks the server sends: `WorldChunk.update` (the compressed column format of packets 51 / 56), the
//! block changes of packets 52 / 53, written into the client world's chunks. No server logic runs: a block change is
//! stored as it is (vanilla's client calls the same `setBlockWithMetadata`, whose server-only callbacks do nothing
//! there), then the light is checked around it.

use mc_core::block;
use mc_core::chunk::{Chunk, Section};
use mc_core::world::World;
use mc_net::packets::{BlocksUpdate, WorldChunk, WorldChunks};
use mc_net::packets_gen::BlockUpdate;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// `WorldChunk.update(data, sections, sectionsWithBlockIdsUpper, full)`. `Err`: the data is shorter than the sections say.
pub fn update_chunk(chunk: &mut Chunk, data: &[u8], sections: i32, upper: i32, full: bool, has_sky: bool) -> Result<(), String> {
    let mut at = 0usize;
    let mut take = |n: usize| -> Result<&[u8], String> {
        let s = data.get(at..at + n).ok_or_else(|| format!("chunk data too short ({} bytes, wanted {})", data.len(), at + n))?;
        at += n;
        Ok(s)
    };
    for i in 0..16 {
        if sections & (1 << i) != 0 {
            let s = chunk.sections[i].get_or_insert_with(|| Box::new(Section::new((i as i32) << 4, has_sky)));
            s.blocks.copy_from_slice(take(4096)?);
        } else if full {
            chunk.sections[i] = None;
        }
    }
    for i in 0..16 {
        if sections & (1 << i) != 0 {
            if let Some(s) = chunk.sections[i].as_mut() {
                s.data.copy_from_slice(take(2048)?);
            }
        }
    }
    for i in 0..16 {
        if sections & (1 << i) != 0 {
            if let Some(s) = chunk.sections[i].as_mut() {
                s.block_light.copy_from_slice(take(2048)?);
            }
        }
    }
    if has_sky {
        for i in 0..16 {
            if sections & (1 << i) != 0 {
                if let Some(s) = chunk.sections[i].as_mut() {
                    let sky = s.sky_light.get_or_insert_with(|| vec![0; 2048]);
                    sky.copy_from_slice(take(2048)?);
                }
            }
        }
    }
    for i in 0..16 {
        if upper & (1 << i) != 0 {
            match chunk.sections[i].as_mut() {
                None => {
                    take(2048)?;
                }
                Some(s) => {
                    let add = s.add.get_or_insert_with(|| vec![0; 2048]);
                    add.copy_from_slice(take(2048)?);
                }
            }
        } else if full {
            if let Some(s) = chunk.sections[i].as_mut() {
                s.add = None;
            }
        }
    }
    if full {
        let b = take(256)?;
        chunk.biomes.clear();
        chunk.biomes.extend_from_slice(b);
    }
    for i in 0..16 {
        if sections & (1 << i) != 0 {
            if let Some(s) = chunk.sections[i].as_mut() {
                s.recount_blocks();
            }
        }
    }
    populate_height_map_only(chunk);
    Ok(())
}

/// `WorldChunk.populateHeightMapOnly()`: the height map and the lowest height, without touching the light.
pub fn populate_height_map_only(chunk: &mut Chunk) {
    let top = chunk.highest_section_offset();
    chunk.lowest_height = i32::MAX;
    for x in 0..16 {
        for z in 0..16 {
            chunk.precipitation_height[(x + (z << 4)) as usize] = -999;
            chunk.height_map[(z << 4 | x) as usize] = 0;
            let mut y = top + 16;
            while y > 0 {
                if block::opacity(chunk.get_block(x, y - 1, z)) != 0 {
                    chunk.height_map[(z << 4 | x) as usize] = y;
                    chunk.lowest_height = chunk.lowest_height.min(y);
                    break;
                }
                y -= 1;
            }
        }
    }
}

/// What a chunk packet did, for the game: the chunk now exists / was dropped / changed.
#[derive(Debug, PartialEq, Eq)]
pub enum ChunkEvent {
    Loaded(i32, i32),
    Unloaded(i32, i32),
    Ignored,
}

/// `handleWorldChunk` (`ClientWorld.updateChunk` + `WorldChunk.update`).
pub fn apply_chunk(world: &mut World, p: &WorldChunk) -> Result<ChunkEvent, String> {
    let (cx, cz) = (p.chunkX, p.chunkZ);
    if p.full && p.sectionsWithData == 0 {
        return Ok(unload(world, cx, cz));
    }
    let has_sky = world.has_sky_light;
    if p.full && world.chunk(cx, cz).is_none() {
        world.insert_chunk(Chunk::empty(cx, cz));
    }
    let Some(chunk) = world.chunk_mut(cx, cz) else { return Ok(ChunkEvent::Ignored) };
    let data = p.data.as_deref().ok_or("chunk packet without data")?;
    update_chunk(chunk, data, p.sectionsWithData, p.sectionsWithBlockIdsUpper, p.full, has_sky)?;
    Ok(ChunkEvent::Loaded(cx, cz))
}

/// `handleWorldChunks`: the bulk packet, one block of data per chunk.
pub fn apply_chunks(world: &mut World, p: &WorldChunks) -> Result<Vec<ChunkEvent>, String> {
    let (Some(xs), Some(zs), Some(secs), Some(uppers), Some(datas)) = (&p.chunkX, &p.chunkZ, &p.sections, &p.sectionsWithBlockIdsUpper, &p.data) else {
        return Err("bulk chunk packet without its arrays".into());
    };
    let has_sky = world.has_sky_light;
    let mut out = Vec::new();
    for i in 0..xs.len() {
        let (cx, cz) = (xs[i], zs[i]);
        if world.chunk(cx, cz).is_none() {
            world.insert_chunk(Chunk::empty(cx, cz));
        }
        let chunk = world.chunk_mut(cx, cz).expect("just inserted");
        let data = datas[i].as_deref().ok_or("bulk chunk without data")?;
        update_chunk(chunk, data, secs[i], uppers[i], true, has_sky)?;
        out.push(ChunkEvent::Loaded(cx, cz));
    }
    Ok(out)
}

/// `ClientWorld.updateChunk(x, z, false)`: the chunk goes.
pub fn unload(world: &mut World, cx: i32, cz: i32) -> ChunkEvent {
    if world.remove_chunk(cx, cz) {
        ChunkEvent::Unloaded(cx, cz)
    } else {
        ChunkEvent::Ignored
    }
}

/// `setBlockWithMetadataFromPacket(x, y, z, id, meta)`: stored, the height map follows, the light is checked (a chunk
/// edge whose neighbour is missing cannot be lit: the check then stops where the world ends). Returns whether the
/// chunk exists.
pub fn set_block(world: &mut World, x: i32, y: i32, z: i32, id: i32, meta: i32) -> bool {
    if !(0..256).contains(&y) {
        return false;
    }
    let has_sky = world.has_sky_light;
    let Some(chunk) = world.chunk_mut(x >> 4, z >> 4) else { return false };
    let (lx, lz) = (x & 15, z & 15);
    let old = chunk.get_block(lx, y, lz);
    if old == id && chunk.get_metadata(lx, y, lz) == meta {
        return true;
    }
    if chunk.sections[(y >> 4) as usize].is_none() {
        if id == 0 {
            return true;
        }
        chunk.sections[(y >> 4) as usize] = Some(Box::new(Section::new((y >> 4) << 4, has_sky)));
    }
    let s = chunk.sections[(y >> 4) as usize].as_mut().expect("the section exists");
    s.set_block(lx, y & 15, lz, id.clamp(0, 4095));
    s.set_metadata(lx, y & 15, lz, meta & 15);
    // WorldChunk.updateHeightMap
    let col = (lz << 4 | lx) as usize;
    chunk.precipitation_height[col] = -999;
    let h = chunk.height_map[col];
    if block::opacity(id) != 0 {
        if y >= h {
            chunk.height_map[col] = y + 1;
        }
    } else if y == h - 1 {
        let mut yy = y;
        let mut nh = 0;
        while yy > 0 {
            if block::opacity(chunk.get_block(lx, yy - 1, lz)) != 0 {
                nh = yy;
                break;
            }
            yy -= 1;
        }
        chunk.height_map[col] = nh;
    }
    // the light around the change: only where the neighbourhood is loaded (the checks read up to 16 blocks away)
    let loaded = |dx: i32, dz: i32| world.chunk((x + dx) >> 4, (z + dz) >> 4).is_some();
    if loaded(-16, -16) && loaded(16, -16) && loaded(-16, 16) && loaded(16, 16) {
        let _ = catch_unwind(AssertUnwindSafe(|| world.check_light(x, y, z)));
    }
    if world.track_dirty {
        world.dirty.push((x, y, z));
    }
    true
}

/// `handleBlocksUpdate`: up to 63 changes in one chunk, `short position, short (id << 4 | meta)` each.
pub fn apply_blocks(world: &mut World, p: &BlocksUpdate) {
    let Some(u) = p.updates.as_deref() else { return };
    for i in 0..p.blockChangeCount.max(0) as usize {
        let Some(b) = u.get(i * 4..i * 4 + 4) else { break };
        let pos = i16::from_be_bytes([b[0], b[1]]) as i32;
        let v = i16::from_be_bytes([b[2], b[3]]) as i32;
        let (id, meta) = (v >> 4 & 4095, v & 15);
        let (x, z, y) = (pos >> 12 & 15, pos >> 8 & 15, pos & 255);
        set_block(world, x + p.chunkX * 16, y, z + p.chunkZ * 16, id, meta);
    }
}

/// `handleBlockUpdate`.
pub fn apply_block(world: &mut World, p: &BlockUpdate) {
    set_block(world, p.x, p.y, p.z, p.block, p.metadata);
}
