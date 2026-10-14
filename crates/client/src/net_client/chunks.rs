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

#[cfg(test)]
mod tests {
    use super::*;
    use mc_server::data::{chunk_packet, chunks_packet};

    /// A server world of 2 x 2 chunks: stone below 60, a grass line, a metadata pattern and some light.
    fn server_world() -> World {
        let mut w = World::new(true);
        for cx in 0..2 {
            for cz in 0..2 {
                let mut blocks = vec![0u8; 16 * 16 * 128];
                for bx in 0..16 {
                    for bz in 0..16 {
                        for y in 0..60 {
                            blocks[bx << 11 | bz << 7 | y] = 1;
                        }
                        blocks[bx << 11 | bz << 7 | 60] = if (bx + bz) % 2 == 0 { 3 } else { 2 };
                    }
                }
                let mut c = Chunk::from_blocks(&blocks, cx, cz, true);
                for i in 0..16 {
                    if let Some(sec) = c.sections[i].as_mut() {
                        for k in 0..2048 {
                            sec.data[k] = (k * 7 + cx as usize * 3 + cz as usize) as u8;
                            sec.block_light[k] = (k * 5) as u8;
                            if let Some(sky) = sec.sky_light.as_mut() {
                                sky[k] = (k * 3 + i) as u8;
                            }
                        }
                    }
                }
                c.biomes.clear();
                c.biomes.extend((0..256).map(|b| (b % 20) as u8));
                w.insert_chunk(c);
            }
        }
        w
    }

    fn same(a: &Chunk, b: &Chunk) {
        for i in 0..16 {
            match (a.sections[i].as_ref(), b.sections[i].as_ref()) {
                (None, None) => {}
                (Some(x), Some(y)) => {
                    assert_eq!(x.blocks, y.blocks, "blocks of section {i}");
                    assert_eq!(x.data, y.data, "metadata of section {i}");
                    assert_eq!(x.block_light, y.block_light, "block light of section {i}");
                    assert_eq!(x.sky_light, y.sky_light, "sky light of section {i}");
                }
                (x, y) => panic!("section {i}: {} / {}", x.is_some(), y.is_some()),
            }
        }
        assert_eq!(a.biomes, b.biomes);
    }

    #[test]
    fn a_chunk_packet_rebuilds_the_chunk_on_the_client() {
        let server = server_world();
        let mut client = World::new(true);
        let p = chunk_packet(&server, 1, 0, true, 65535);
        assert_eq!(apply_chunk(&mut client, &p), Ok(ChunkEvent::Loaded(1, 0)));
        same(server.chunk(1, 0).unwrap(), client.chunk(1, 0).unwrap());
        // the height map is the top of the opaque blocks
        assert_eq!(client.chunk(1, 0).unwrap().height_map[0], 61);
    }

    #[test]
    fn the_bulk_packet_loads_every_chunk_it_lists() {
        let server = server_world();
        let mut client = World::new(true);
        let p = chunks_packet(&server, &[(0, 0), (0, 1), (1, 1)]);
        let events = apply_chunks(&mut client, &p).unwrap();
        assert_eq!(events, vec![ChunkEvent::Loaded(0, 0), ChunkEvent::Loaded(0, 1), ChunkEvent::Loaded(1, 1)]);
        for (x, z) in [(0, 0), (0, 1), (1, 1)] {
            same(server.chunk(x, z).unwrap(), client.chunk(x, z).unwrap());
        }
        assert!(client.chunk(1, 0).is_none());
    }

    #[test]
    fn an_empty_full_chunk_packet_unloads_the_chunk() {
        let server = server_world();
        let mut client = World::new(true);
        apply_chunk(&mut client, &chunk_packet(&server, 0, 0, true, 65535)).unwrap();
        let mut gone = chunk_packet(&server, 0, 0, true, 0);
        gone.sectionsWithData = 0;
        assert_eq!(apply_chunk(&mut client, &gone), Ok(ChunkEvent::Unloaded(0, 0)));
        assert!(client.chunk(0, 0).is_none());
        // (a second one has nothing to remove)
        assert_eq!(apply_chunk(&mut client, &gone), Ok(ChunkEvent::Ignored));
    }

    #[test]
    fn a_block_change_is_stored_and_marked_for_the_renderer() {
        let server = server_world();
        let mut client = World::new(true);
        client.track_dirty = true;
        apply_chunk(&mut client, &chunk_packet(&server, 0, 0, true, 65535)).unwrap();
        apply_block(&mut client, &BlockUpdate { x: 3, y: 61, z: 4, block: 54, metadata: 2 });
        let c = client.chunk(0, 0).unwrap();
        assert_eq!((c.get_block(3, 61, 4), c.get_metadata(3, 61, 4)), (54, 2));
        assert!(client.dirty.contains(&(3, 61, 4)));
        // a change in a chunk that is not loaded is ignored
        apply_block(&mut client, &BlockUpdate { x: 100, y: 61, z: 4, block: 54, metadata: 0 });
        assert!(client.chunk(6, 0).is_none());
    }

    #[test]
    fn the_multi_block_packet_applies_each_short_pair() {
        let server = server_world();
        let mut client = World::new(true);
        apply_chunk(&mut client, &chunk_packet(&server, 1, 1, true, 65535)).unwrap();
        // position: x << 12 | z << 8 | y; value: id << 4 | metadata
        let pairs: [(i32, i32, i32, i32, i32); 3] = [(1, 2, 70, 5, 3), (15, 15, 255, 20, 0), (0, 0, 0, 7, 15)];
        let mut bytes = Vec::new();
        for (x, z, y, id, meta) in pairs {
            bytes.extend_from_slice(&((x << 12 | z << 8 | y) as i16).to_be_bytes());
            bytes.extend_from_slice(&((id << 4 | meta) as i16).to_be_bytes());
        }
        apply_blocks(&mut client, &BlocksUpdate { chunkX: 1, chunkZ: 1, updates: Some(bytes), blockChangeCount: 3 });
        let c = client.chunk(1, 1).unwrap();
        assert_eq!((c.get_block(1, 70, 2), c.get_metadata(1, 70, 2)), (5, 3));
        assert_eq!((c.get_block(15, 255, 15), c.get_metadata(15, 255, 15)), (20, 0));
        assert_eq!((c.get_block(0, 0, 0), c.get_metadata(0, 0, 0)), (7, 15));
    }

    #[test]
    fn a_short_chunk_packet_is_an_error_not_a_panic() {
        let server = server_world();
        let mut client = World::new(true);
        let mut p = chunk_packet(&server, 0, 0, true, 65535);
        p.data = p.data.map(|d| d[..100].to_vec());
        assert!(apply_chunk(&mut client, &p).is_err());
    }
}
