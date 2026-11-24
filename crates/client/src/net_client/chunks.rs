//! The chunks and blocks the server sends: `WorldChunk.update` (the compressed column format of packets 51 / 56), the
//! block changes of packets 52 / 53, written into the client world's chunks. No server logic runs: a block change is
//! stored as it is (vanilla's client calls the same `setBlockWithMetadata`, whose server-only callbacks do nothing
//! there), then the light is checked around it.

use mc_core::block;
use mc_core::chunk::{Chunk, Section};
use mc_core::world::World;
use mc_net::packets::{BlocksUpdate, WorldChunk, WorldChunks};
use mc_net::packets_gen::BlockUpdate;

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
                    let sky = s.sky_light.get_or_insert_with(Default::default);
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
                    let add = s.add.get_or_insert_with(Default::default);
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
                s.recount_blocks_from_server();
            }
        }
    }
    populate_height_map_only(chunk);
    // (LOD-HIGH-PENDING: a core that reaches y 255 expects its high band)
    chunk.refresh_high_pending();
    // `for (BlockEntity be : blockEntities.values()) be.clearBlockCache()`: a chest looks at its neighbours again
    for k in chunk.block_entities.key_list() {
        if let Some(mc_core::block_entity::BlockEntity::Chest(c)) = chunk.block_entities.get_mut(&k) {
            c.shape_checked = false;
        }
    }
    Ok(())
}

/// `WorldChunk.populateHeightMapOnly()`: the height map and the lowest height, without touching the light.
pub fn populate_height_map_only(chunk: &mut Chunk) {
    if chunk.ext.is_some() {
        // (WG-D5: a chunk of a world with bands: the walk starts at the top of the highest band and ends at the bottom of the world)
        chunk.height_map.iter_mut().for_each(|h| *h = 0);
        return chunk.populate_heights_only();
    }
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
    /// A partial update (a packet with `full` false): the sections of the mask (a bit per section) were rewritten.
    Updated(i32, i32, i32),
    Unloaded(i32, i32),
    /// WG-D6: band sections of the column came or went (protocol v2); the mask has bit `sy + 8` for each ([`band_mask`]).
    Bands(i32, i32, u64),
    Ignored,
}

/// The mask of band sections `sy` (bit `sy + 8`: the deep band's lowest section is bit 0, the world's highest is bit 39).
pub fn band_mask(sections: impl IntoIterator<Item = i32>) -> u64 {
    sections.into_iter().filter(|sy| (-8..32).contains(sy)).fold(0, |m, sy| m | 1u64 << (sy + 8))
}

/// `handleWorldChunk` (`ClientWorld.updateChunk` + `WorldChunk.update`).
pub fn apply_chunk(world: &mut World, p: &WorldChunk) -> Result<ChunkEvent, String> {
    let (cx, cz) = (p.chunkX, p.chunkZ);
    if p.full && p.sectionsWithData == 0 {
        return Ok(unload(world, cx, cz));
    }
    let has_sky = world.has_sky_light;
    let dimension = world.dimension;
    if p.full && world.chunk(cx, cz).is_none() {
        world.insert_chunk(Chunk::empty(cx, cz));
    } else if p.full {
        world.client_forget_block_entities(cx, cz);
    }
    let Some(chunk) = world.chunk_mut(cx, cz) else { return Ok(ChunkEvent::Ignored) };
    let data = p.data.as_deref().ok_or("chunk packet without data")?;
    update_chunk(chunk, data, p.sectionsWithData, p.sectionsWithBlockIdsUpper, p.full, has_sky)?;
    // `handleWorldChunk`: a partial update, or any chunk outside the overworld, gets its border-light checks started again
    if !p.full || dimension != 0 {
        chunk.next_border_light_check = 0;
    }
    // (the client relight for drawing: the overlay light of the chunk and what flows between it and its neighbours)
    let logged = world.light_dirty.len();
    crate::client_light::on_chunk_loaded(world, cx, cz);
    if p.full {
        return Ok(ChunkEvent::Loaded(cx, cz));
    }
    // a partial update: the sections whose overlay light changed are marked with the sections round them (the meshes next to a section read its
    // light); the update's own sections are marked by the mask
    if world.light_dirty.len() > logged {
        let centres: Vec<(i32, i32, i32)> = world.light_dirty.drain(logged..).collect();
        for (x, y, z) in centres {
            for (dx, dy, dz) in [(-8, -8, -8), (7, -8, -8), (-8, 7, -8), (7, 7, -8), (-8, -8, 7), (7, -8, 7), (-8, 7, 7), (7, 7, 7)] {
                world.light_dirty.push((x + dx, y + dy, z + dz));
            }
        }
    }
    Ok(ChunkEvent::Updated(cx, cz, p.sectionsWithData & 0xFFFF))
}

/// `handleWorldChunks`: the bulk packet, one block of data per chunk.
pub fn apply_chunks(world: &mut World, p: &WorldChunks) -> Result<Vec<ChunkEvent>, String> {
    let n = bulk_len(p)?;
    let mut out = Vec::new();
    for i in 0..n {
        out.push(apply_column(world, p, i)?);
    }
    Ok(out)
}

/// The number of columns of a bulk packet. `Err`: the packet has no arrays.
pub fn bulk_len(p: &WorldChunks) -> Result<usize, String> {
    match (&p.chunkX, &p.chunkZ, &p.sections, &p.sectionsWithBlockIdsUpper, &p.data) {
        (Some(xs), Some(_), Some(_), Some(_), Some(_)) => Ok(xs.len()),
        _ => Err("bulk chunk packet without its arrays".into()),
    }
}

/// Column `i` of a bulk packet, the way `handleWorldChunks` does it.
pub fn apply_column(world: &mut World, p: &WorldChunks, i: usize) -> Result<ChunkEvent, String> {
    let (Some(xs), Some(zs), Some(secs), Some(uppers), Some(datas)) = (&p.chunkX, &p.chunkZ, &p.sections, &p.sectionsWithBlockIdsUpper, &p.data) else {
        return Err("bulk chunk packet without its arrays".into());
    };
    let has_sky = world.has_sky_light;
    let dimension = world.dimension;
    let (cx, cz) = (xs[i], zs[i]);
    if world.chunk(cx, cz).is_none() {
        world.insert_chunk(Chunk::empty(cx, cz));
    } else {
        world.client_forget_block_entities(cx, cz);
    }
    let chunk = world.chunk_mut(cx, cz).expect("just inserted");
    let data = datas[i].as_deref().ok_or("bulk chunk without data")?;
    crate::frame_log::span("chunk_build", || update_chunk(chunk, data, secs[i], uppers[i], true, has_sky))?;
    // `handleWorldChunks`
    if dimension != 0 {
        chunk.next_border_light_check = 0;
    }
    crate::frame_log::count("#chunks_in", 1);
    crate::frame_log::span("chunk_light", || crate::client_light::on_chunk_loaded(world, cx, cz));
    Ok(ChunkEvent::Loaded(cx, cz))
}

/// Column `i` of a bulk packet whose `Chunk` the decoder thread built (`built`, for the world `env` described): when the world does not have the
/// column and still is that world, the finished chunk goes in - the state is the one `apply_column` makes - else the column is done the old way.
#[cfg(test)]
pub fn insert_column(world: &mut World, p: &WorldChunks, i: usize, built: Option<Chunk>, env: super::chunk_decode::Env) -> Result<ChunkEvent, String> {
    insert_column_lit(world, p, i, built, None, env)
}

/// [`insert_column`] with the column's first client light (`lit`), made by the decoder thread for the chunk it built.
pub fn insert_column_lit(
    world: &mut World,
    p: &WorldChunks,
    i: usize,
    built: Option<Chunk>,
    lit: Option<crate::client_light::LightChunk>,
    env: super::chunk_decode::Env,
) -> Result<ChunkEvent, String> {
    let Some(mut chunk) = built else { return apply_column(world, p, i) };
    let (cx, cz) = (chunk.x, chunk.z);
    let now = super::chunk_decode::Env { has_sky: world.has_sky_light, bounds: world.bounds() };
    if now != env || world.chunk(cx, cz).is_some() {
        return apply_column(world, p, i);
    }
    // (`apply_column`: the chunk goes in empty and is written afterwards, and a chunk outside the overworld has its border-light checks started. The
    // chunk map gives the chunk its own revision as it goes in, so a chunk that was in before never shares one with this.)
    if world.dimension != 0 {
        chunk.next_border_light_check = 0;
    }
    world.insert_chunk(chunk);
    crate::frame_log::count("#chunks_in", 1);
    crate::frame_log::span("chunk_light", || crate::client_light::on_chunk_loaded_with(world, cx, cz, lit));
    Ok(ChunkEvent::Loaded(cx, cz))
}

/// LOD data audit L6: the chunks whose distant terrain is still to be made (an edit or a load the LOD client has not voxelized yet) are watched; when one
/// unloads, its snapshot is taken here, before the chunk leaves the world, and the LOD client submits it (`LodClient::chunk_unloaded`).
#[derive(Default)]
struct UnloadTap {
    watch: std::collections::HashSet<(i32, i32)>,
    taken: Vec<mc_core::lod_vox::ChunkSnapshot>,
}

static UNLOAD_TAP: std::sync::LazyLock<std::sync::Mutex<UnloadTap>> = std::sync::LazyLock::new(Default::default);

fn tap() -> std::sync::MutexGuard<'static, UnloadTap> {
    UNLOAD_TAP.lock().unwrap_or_else(|e| e.into_inner())
}

/// The LOD client waits to ingest this chunk: snapshot it if it unloads first.
pub fn tap_watch(cx: i32, cz: i32) {
    tap().watch.insert((cx, cz));
}

/// The LOD client no longer waits for this chunk.
pub fn tap_unwatch(cx: i32, cz: i32) {
    tap().watch.remove(&(cx, cz));
}

/// Drops everything the tap holds (a new LOD client).
pub fn tap_clear() {
    let mut t = tap();
    t.watch.clear();
    t.taken.clear();
}

/// The snapshots taken of watched chunks that unloaded since the last call.
pub fn tap_take() -> Vec<mc_core::lod_vox::ChunkSnapshot> {
    std::mem::take(&mut tap().taken)
}

/// `ClientWorld.updateChunk(x, z, false)`: the chunk goes.
pub fn unload(world: &mut World, cx: i32, cz: i32) -> ChunkEvent {
    {
        let mut t = tap();
        if t.watch.remove(&(cx, cz)) {
            if let Some(c) = world.chunk(cx, cz) {
                t.taken.push(mc_core::lod_vox::ChunkSnapshot::take(c));
            }
        }
    }
    if world.remove_chunk(cx, cz) {
        crate::client_light::on_chunk_unloaded(world, cx, cz);
        ChunkEvent::Unloaded(cx, cz)
    } else {
        ChunkEvent::Ignored
    }
}

/// `setBlockWithMetadataFromPacket(x, y, z, id, meta)` = `World.setBlockWithMetadata(.., 3)` on the client: the chunk stores the
/// block (`WorldChunk.setBlockWithMetadataAt`: the server-only callbacks do nothing there), the height map follows through
/// `updateHeightMap` - which rewrites the sky light of the column (0 from the old height to the new one, then falling off below
/// it) and re-lights the neighbours - and `checkLight` runs whether or not the block changed. The client never runs
/// `WorldChunk.tick` (`lightGaps`; only `ServerWorld` does), so this is all the sky light a placed roof gets. Returns whether
/// the chunk exists.
pub fn set_block(world: &mut World, x: i32, y: i32, z: i32, id: i32, meta: i32) -> bool {
    if !(-30000000..30000000).contains(&x) || !(-30000000..30000000).contains(&z) {
        return false;
    }
    if !(0..256).contains(&y) {
        return set_band_block(world, x, y, z, id, meta);
    }
    let (cx, cz) = (x >> 4, z >> 4);
    if world.chunk(cx, cz).is_none() {
        // (an `EmptyChunk` stores nothing; `checkLight` then finds its area not loaded)
        world.check_light(x, y, z);
        return false;
    }
    let changed = set_block_in_chunk(world, x, y, z, id, meta);
    world.check_light(x, y, z);
    if changed {
        crate::client_light::on_block_changed(world, x, y, z);
    }
    if changed && world.track_dirty {
        world.dirty.push((x, y, z));
    }
    true
}

/// A block change in a row outside the core band (protocol v2, WG-D5): stored in the chunk's band, the column's height follows, the light is
/// made right again (WG-D6, the band engine). False: the row is outside the world's bounds
/// (the client never negotiated them) or the chunk is not there.
pub fn set_band_block(world: &mut World, x: i32, y: i32, z: i32, id: i32, meta: i32) -> bool {
    if !world.bounds().contains_y(y) {
        return false;
    }
    let has_sky = world.has_sky_light;
    let (cx, cz, lx, lz) = (x >> 4, z >> 4, x & 15, z & 15);
    let Some(chunk) = world.chunk_mut(cx, cz) else { return false };
    let (old_id, old_meta) = (chunk.get_block(lx, y, lz), chunk.get_metadata(lx, y, lz));
    let id = id.clamp(0, 4095);
    let meta = meta & 15;
    if old_id == id && old_meta == meta {
        return true;
    }
    if !chunk.set_block(lx, y, lz, id, meta, has_sky) {
        // (an air write into a section the client does not have)
        return true;
    }
    let old_height = chunk.height_map[(lz << 4 | lx) as usize];
    chunk.update_column_height_after_write(lx, y, lz, id);
    let new_height = chunk.height_map[(lz << 4 | lx) as usize];
    world.client_block_entity_removed(x, y, z, old_id, id);
    world.client_block_entity_placed(x, y, z, old_id, id);
    // (WG-D5b: the cells between the old and the new height changed their sky access, as on the server: a roof over the high band shades them)
    if new_height != old_height {
        world.band_height_changed(x, z, old_height, new_height);
    }
    // (WG-D6: the client lights a band row as it lights a core one: a placed torch in the deep band must light its surroundings, the server
    // sends no light changes)
    world.check_light(x, y, z);
    if world.track_dirty {
        world.dirty.push((x, y, z));
    }
    true
}

/// `BandSections` (240): the sections replace the client's copies. A chunk the client does not have yet is made empty (the v1 packet of
/// the core band fills it in when it comes).
pub fn apply_bands(world: &mut World, p: &mc_net::proto2::BandSections) -> Result<ChunkEvent, String> {
    if world.bounds().is_vanilla() {
        return Err("band sections for a world without bands".into());
    }
    // (a packet whose sky flag differs from the world's would give the sections no sky array in a sky world: the next relight there panicked)
    if p.has_sky != world.has_sky_light {
        return Err(format!("band sections {} {}: sky flag {} in a world with{} sky light", p.chunk_x, p.chunk_z, p.has_sky, if world.has_sky_light { "" } else { "out" }));
    }
    let sections = p.sections().map_err(|e| format!("band sections {} {}: {e:?}", p.chunk_x, p.chunk_z))?;
    let (cx, cz) = (p.chunk_x, p.chunk_z);
    if world.chunk(cx, cz).is_none() {
        world.insert_chunk(Chunk::empty(cx, cz));
    }
    let chunk = world.chunk_mut(cx, cz).expect("just inserted");
    let Some(ext) = chunk.ext.as_mut() else { return Err("the chunk has no bands".into()) };
    let mask = band_mask(sections.iter().map(|&(sy, _)| sy));
    for (sy, s) in sections {
        ext.insert_generated(sy, s);
    }
    // (WG-D6: the sections hold the server's light and the client's band engine may write to them: the deep band counts as made)
    ext.meta_mut(mc_core::chunk_bands::Band::Deep).generated = true;
    populate_height_map_only(chunk);
    chunk.refresh_high_pending();
    Ok(ChunkEvent::Bands(cx, cz, mask))
}

/// `BandLight` (249): the light of band sections the client holds is the server's; blocks stay as they are (the client's own placed and broken blocks
/// are not undone by an older copy). A section the client does not hold is skipped (the window pass sends it whole).
pub fn apply_band_light(world: &mut World, p: &mc_net::proto2::BandLight) -> Result<ChunkEvent, String> {
    if world.bounds().is_vanilla() {
        return Err("band light for a world without bands".into());
    }
    let light = p.light().map_err(|e| format!("band light {} {}: {e:?}", p.chunk_x, p.chunk_z))?;
    let Some(ext) = world.chunk_mut(p.chunk_x, p.chunk_z).and_then(|c| c.ext.as_mut()) else { return Ok(ChunkEvent::Ignored) };
    let mut done = Vec::new();
    for (sy, block, sky) in light {
        let Some(s) = ext.section_light_mut(sy) else { continue };
        s.block_light.copy_from_slice(&block);
        if let (Some(dst), Some(src)) = (s.sky_light.as_mut(), sky) {
            dst.copy_from_slice(&src);
        }
        done.push(sy);
    }
    if done.is_empty() {
        return Ok(ChunkEvent::Ignored);
    }
    // (DESYNC-3: the snapshot is as old as the server's tick: the light of the client's own latest changes in the bands is made again)
    world.relight_recent_band_edits();
    Ok(ChunkEvent::Bands(p.chunk_x, p.chunk_z, band_mask(done)))
}

/// `BandUnload` (241): the sections the player's vertical window left.
pub fn apply_band_unload(world: &mut World, p: &mc_net::proto2::BandUnload) -> ChunkEvent {
    let Some(chunk) = world.chunk_mut(p.chunk_x, p.chunk_z) else { return ChunkEvent::Ignored };
    let Some(ext) = chunk.ext.as_mut() else { return ChunkEvent::Ignored };
    for &sy in &p.sections {
        ext.remove_section(sy as i32);
    }
    populate_height_map_only(chunk);
    chunk.refresh_high_pending();
    ChunkEvent::Bands(p.chunk_x, p.chunk_z, band_mask(p.sections.iter().map(|&sy| sy as i32)))
}

/// `BlockChangeV2` (242).
pub fn apply_block_v2(world: &mut World, p: &mc_net::proto2::BlockChangeV2) {
    set_block(world, p.x, p.y, p.z, p.block, p.metadata);
}

/// `BlocksChangeV2` (243).
pub fn apply_blocks_v2(world: &mut World, p: &mc_net::proto2::BlocksChangeV2) {
    for c in &p.changes {
        set_block(world, p.chunk_x * 16 + c.x as i32, c.y as i32, p.chunk_z * 16 + c.z as i32, c.block as i32, c.metadata as i32);
    }
}

/// `WorldChunk.setBlockWithMetadataAt` as the client runs it (`isMultiplayer`: no `beforeRemoved` / `onRemoved` / `onAdded`).
fn set_block_in_chunk(world: &mut World, x: i32, y: i32, z: i32, id: i32, meta: i32) -> bool {
    let has_sky = world.has_sky_light;
    let (cx, cz) = (x >> 4, z >> 4);
    let (lx, lz) = (x & 15, z & 15);
    let chunk = world.chunk_mut(cx, cz).expect("the chunk exists");
    let col = (lz << 4 | lx) as usize;
    if y >= chunk.precipitation_height[col] - 1 {
        chunk.precipitation_height[col] = -999;
    }
    let old_height = chunk.height_map[col];
    if chunk.get_block(lx, y, lz) == id && chunk.get_metadata(lx, y, lz) == meta {
        return false;
    }
    let old_id = chunk.get_block(lx, y, lz);
    let mut created = false;
    if chunk.sections[(y >> 4) as usize].is_none() {
        if id == 0 {
            return false;
        }
        chunk.sections[(y >> 4) as usize] = Some(Box::new(Section::new((y >> 4) << 4, has_sky)));
        created = y >= old_height;
    }
    let s = chunk.sections[(y >> 4) as usize].as_mut().expect("the section exists");
    s.set_block(lx, y & 15, lz, id.clamp(0, 4095));
    // (`isMultiplayer`: no `onRemoved`; an old block that has a block entity and is not the new block loses it)
    world.client_block_entity_removed(x, y, z, old_id, id);
    let chunk = world.chunk_mut(cx, cz).expect("the chunk exists");
    let s = chunk.sections[(y >> 4) as usize].as_mut().expect("the section exists");
    s.set_metadata(lx, y & 15, lz, meta & 15);
    if created {
        chunk.populate_height_map(has_sky);
    } else {
        if block::opacity(id & 4095) > 0 {
            if y >= old_height {
                world.update_height_map(cx, cz, lx, y + 1, lz);
            }
        } else if y == old_height - 1 {
            world.update_height_map(cx, cz, lx, y, lz);
        }
        // recheckGap(localX, localZ)
        let chunk = world.chunk_mut(cx, cz).expect("the chunk exists");
        chunk.recheck_gap[col] = true;
        chunk.recheck_gaps = true;
    }
    // (no `onAdded`) a block with a block entity gets one if it has none, and the entity's cached block is forgotten
    world.client_block_entity_placed(x, y, z, old_id, id);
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

    /// Crash audit 1115 #4: a band packet 240 with the sky flag 0 in an overworld made sections without sky light, and the next block change
    /// there relit them and panicked. The packet is refused; a matching one is applied and a block change in its section works.
    #[test]
    fn a_band_packet_with_the_wrong_sky_flag_is_refused() {
        let mut w = World::new(true);
        w.set_bounds(mc_core::worldgen_ext::WorldBounds::TALL);
        w.insert_chunk(Chunk::empty(0, 0));
        let sec = |sky: bool| mc_core::chunk::Section::new(-16, sky);
        let bad = mc_net::proto2::BandSections::build(0, 0, &[(-1, &sec(false))], false);
        assert!(apply_bands(&mut w, &bad).is_err());
        let ext = w.chunk_mut(0, 0).and_then(|c| c.ext.as_mut()).expect("bands");
        assert!(ext.section_light_mut(-1).is_none(), "nothing was inserted");
        assert!(set_block(&mut w, 3, -5, 3, 1, 0), "a block change there does not panic");
        let good = mc_net::proto2::BandSections::build(0, 0, &[(-1, &sec(true))], true);
        assert!(apply_bands(&mut w, &good).is_ok());
        assert!(set_block(&mut w, 3, -5, 3, 1, 0));
        // the same packet in a world without sky light
        let mut nether = World::new(false);
        nether.set_bounds(mc_core::worldgen_ext::WorldBounds::TALL);
        nether.insert_chunk(Chunk::empty(0, 0));
        assert!(apply_bands(&mut nether, &good).is_err());
    }

    /// LOD-HIGH-PENDING: a core packet whose top layer holds terrain leaves the column waiting for its high band; the band packet (even a light-only
    /// section) clears it; dropping the band sets it again.
    #[test]
    fn a_core_reaching_the_ceiling_waits_for_its_high_band_until_it_arrives() {
        let mut w = World::new(true);
        w.set_bounds(mc_core::worldgen_ext::WorldBounds::TALL);
        w.insert_chunk(Chunk::empty(0, 0));
        w.chunk_mut(0, 0).unwrap().set_block(3, 255, 3, 1, 0, true);
        let mut sec = mc_core::chunk::Section::new(288, true);
        sec.sky_light.as_mut().unwrap().fill(0x77);
        let pkt = mc_net::proto2::BandSections::build(0, 0, &[(18, &sec)], true);
        // a band packet for another section of the column (the deep one) does not satisfy the wait
        let deep = mc_net::proto2::BandSections::build(0, 0, &[(-1, &mc_core::chunk::Section::new(-16, true))], true);
        assert!(apply_bands(&mut w, &deep).is_ok());
        assert!(w.chunk(0, 0).unwrap().high_pending, "no high section yet");
        assert!(apply_bands(&mut w, &pkt).is_ok());
        assert!(!w.chunk(0, 0).unwrap().high_pending, "the high band arrived");
        let un = mc_net::proto2::BandUnload { chunk_x: 0, chunk_z: 0, sections: vec![18] };
        apply_band_unload(&mut w, &un);
        assert!(w.chunk(0, 0).unwrap().high_pending, "the band went with the player's window: expected again");
        // an empty column and an unloaded one never wait
        w.insert_chunk(Chunk::empty(1, 0));
        let pkt1 = mc_net::proto2::BandSections::build(1, 0, &[(-1, &mc_core::chunk::Section::new(-16, true))], true);
        assert!(apply_bands(&mut w, &pkt1).is_ok());
        assert!(!w.chunk(1, 0).unwrap().high_pending);
    }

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

    /// DEEP-HOLE-VIEW found it: a column open from the sky down into the Deep (a hole dug through the bedrock) has a height under 0, and a block placed in
    /// its core band (a leaf over the hole, a torch's neighbour) ran `updateHeightMap`'s sky light loop from that negative height and indexed the
    /// core band's 16 sections with it: a panic of the client.
    #[test]
    fn a_block_placed_in_a_column_open_down_to_the_deep_does_not_index_below_the_core_band() {
        use mc_core::world::LightType;
        let mut w = World::new(true);
        w.set_bounds(mc_core::worldgen_ext::WorldBounds::TALL);
        w.insert_chunk(Chunk::empty(0, 0));
        {
            let c = w.chunk_mut(0, 0).unwrap();
            for x in 0..16 {
                for z in 0..16 {
                    for y in -64..-32 {
                        c.set_block(x, y, z, 1, 0, true);
                    }
                }
            }
            // a torch in the column: the core band has a section there, the sky still reaches the Deep's stone
            c.set_block(3, 70, 3, 50, 0, true);
            c.populate_height_map(true);
            c.ext.as_mut().unwrap().meta_mut(mc_core::chunk_bands::Band::Deep).generated = true;
            assert!(c.height_map[(3 << 4 | 3) as usize] < 0, "the column is open down to the Deep: {}", c.height_map[(3 << 4 | 3) as usize]);
        }
        assert!(set_block(&mut w, 3, 72, 3, 1, 0));
        let c = w.chunk(0, 0).unwrap();
        assert_eq!(c.height_map[(3 << 4 | 3) as usize], 73, "the roof is the new height");
        assert_eq!(w.get_light(LightType::Sky, 3, 71, 3), 0, "under the roof: no sky");
        // and taking it away again (the height falls back under 0)
        assert!(set_block(&mut w, 3, 72, 3, 0, 0));
    }

    /// WG-D6: a block change in a band row is lit by the client as one in the core band is (the server sends no light changes): a torch placed in the
    /// deep band lights the air round it, a torch taken away darkens it again, and a block placed over the high band's sky shades what is under it.
    #[test]
    fn a_block_change_in_a_band_relights_the_cells_around_it() {
        use mc_core::world::LightType;
        let mut w = World::new(true);
        w.set_bounds(mc_core::worldgen_ext::WorldBounds::TALL);
        w.insert_chunk(Chunk::empty(0, 0));
        {
            // a slab of stone from -64 to -33 with a cave in it, as the server's band sections hold it; and a stone floor in the high band
            let c = w.chunk_mut(0, 0).unwrap();
            for x in 0..16 {
                for z in 0..16 {
                    for y in -64..-32 {
                        let cave = (4..12).contains(&x) && (4..12).contains(&z) && (-48..-40).contains(&y);
                        if !cave {
                            c.set_block(x, y, z, 1, 0, true);
                        }
                    }
                    c.set_block(x, 300, z, 1, 0, true);
                }
            }
            c.populate_height_map(true);
            c.ext.as_mut().unwrap().meta_mut(mc_core::chunk_bands::Band::Deep).generated = true;
        }
        assert!(set_band_block(&mut w, 8, -45, 8, 50, 5));
        let around: Vec<i32> = (4..12).map(|x| w.get_light(LightType::Block, x, -45, 8)).collect();
        assert_eq!(around, vec![10, 11, 12, 13, 14, 13, 12, 11], "the light along the torch's row");
        assert_eq!(w.get_light(LightType::Block, 8, -45, 8), 14, "the torch's own cell");
        assert_eq!(w.get_light(LightType::Block, 9, -45, 8), 13);
        assert_eq!(w.get_light(LightType::Block, 8, -44, 8), 13);
        assert_eq!(w.get_light(LightType::Block, 8, -44, 9), 12);
        assert_eq!(w.get_light(LightType::Block, 11, -45, 8), 11, "it spreads one less per cell");
        assert_eq!(w.get_light(LightType::Block, 3, -45, 8), 0, "and stops in the stone");
        assert!(set_band_block(&mut w, 8, -45, 8, 0, 0));
        assert_eq!(w.get_light(LightType::Block, 9, -45, 8), 0, "the torch is gone, its light with it");
        // the high band: open sky above the floor at 300, shade under it
        assert_eq!(w.get_light(LightType::Sky, 8, 305, 8), 15);
        assert!(set_band_block(&mut w, 8, 305, 8, 1, 0));
        assert_eq!(w.get_light(LightType::Sky, 8, 306, 8), 15, "above the block");
    }

    /// DESYNC-3: a torch the client placed in the Deep keeps its light when the server's `BandLight` snapshot (made before the torch was there, so with
    /// no light in it) arrives a round trip later.
    #[test]
    fn a_band_light_snapshot_does_not_put_out_a_torch_placed_after_it_was_made() {
        use mc_core::world::LightType;
        let mut w = World::new(true);
        w.is_multiplayer = true;
        w.set_bounds(mc_core::worldgen_ext::WorldBounds::TALL);
        w.insert_chunk(Chunk::empty(0, 0));
        {
            let c = w.chunk_mut(0, 0).unwrap();
            for x in 0..16 {
                for z in 0..16 {
                    for y in -64..-32 {
                        let cave = (4..12).contains(&x) && (4..12).contains(&z) && (-48..-40).contains(&y);
                        if !cave {
                            c.set_block(x, y, z, 1, 0, true);
                        }
                    }
                }
            }
            c.populate_height_map(true);
            c.ext.as_mut().unwrap().meta_mut(mc_core::chunk_bands::Band::Deep).generated = true;
        }
        // the server's snapshot of section -3 (y -48..-33): dark, as it was before the torch
        let dark = {
            let mut s = w.chunk(0, 0).unwrap().ext.as_ref().unwrap().section(-3).expect("section -3").clone();
            s.block_light.fill(0);
            s
        };
        let snapshot = mc_net::proto2::BandLight::build(0, 0, &[(-3, &dark)], w.has_sky_light);
        assert!(set_band_block(&mut w, 8, -45, 8, 50, 5));
        assert_eq!(w.get_light(LightType::Block, 9, -45, 8), 13);
        apply_band_light(&mut w, &snapshot).expect("applied");
        assert_eq!(w.get_light(LightType::Block, 8, -45, 8), 14, "the torch's own cell");
        assert_eq!(w.get_light(LightType::Block, 9, -45, 8), 13, "and the air round it");
        assert_eq!(w.get_light(LightType::Block, 11, -45, 8), 11);
    }

    #[test]
    fn a_roof_placed_over_the_high_band_shades_the_cells_under_it() {
        use mc_core::world::LightType;
        let mut w = World::new(true);
        w.set_bounds(mc_core::worldgen_ext::WorldBounds::TALL);
        w.insert_chunk(Chunk::empty(0, 0));
        {
            let c = w.chunk_mut(0, 0).unwrap();
            for x in 0..16 {
                for z in 0..16 {
                    c.set_block(x, 299, z, 1, 0, true);
                }
            }
            c.populate_height_map(true);
        }
        assert_eq!(w.get_light(LightType::Sky, 8, 301, 8), 15);
        for x in 6..11 {
            for z in 6..11 {
                assert!(set_band_block(&mut w, x, 310, z, 1, 0));
            }
        }
        // (the cells between the old height 300 and the new one 311 lost their sky access: light comes in from the sides, 1 less per cell)
        let col: Vec<i32> = (300..310).map(|y| w.get_light(LightType::Sky, 8, y, 8)).collect();
        assert_eq!(col, vec![14, 13, 12, 12, 12, 12, 12, 12, 12, 12]);
        assert_eq!(w.get_light(LightType::Sky, 8, 311, 8), 15, "above the roof");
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

    /// STONECUTTER-INVISIBLE (user 2026-11-06): the first chunks of a join arrive before the server's `MCRS|Ext` announcement (which sets the process-wide
    /// keep switch of the stonecutter), and the client must not erase the stonecutters in them: they stayed invisible (and not solid) until a block
    /// update. Nothing in this test binary sets the switch.
    #[test]
    fn a_chunk_packet_keeps_the_backport_blocks_before_the_server_announced_its_backports() {
        let mut server = server_world();
        {
            let sec = server.chunk_mut(0, 0).unwrap().sections[3].as_mut().expect("section 3 of the stone column");
            sec.set_block(3, 13, 4, 200);
            sec.set_block(4, 13, 4, 201);
            sec.set_block(5, 13, 4, 203);
        }
        let mut client = World::new(true);
        apply_chunk(&mut client, &chunk_packet(&server, 0, 0, true, 65535)).unwrap();
        let c = client.chunk(0, 0).unwrap();
        assert_eq!([3, 4, 5].map(|x| c.get_block(x, 61, 4)), [200, 201, 203]);
        assert!(!mc_core::bp_ext::blocks::survives_load(200), "(the switch is off here)");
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

    // ---- P27: the floor under an overhang (a roof placed while connected) ----

    /// 5 x 5 chunks of flat ground: stone below y = 60, a height map and the straight-down sky light (no `lightGaps`).
    fn flat() -> World {
        let mut w = World::new(true);
        for cx in -2..=2 {
            for cz in -2..=2 {
                let mut blocks = vec![0u8; 16 * 16 * 128];
                for bx in 0..16 {
                    for bz in 0..16 {
                        for y in 0..60 {
                            blocks[bx << 11 | bz << 7 | y] = 1;
                        }
                    }
                }
                let mut c = Chunk::from_blocks(&blocks, cx, cz, true);
                c.populate_height_map(true);
                w.insert_chunk(c);
            }
        }
        w
    }

    /// The client world a login makes, filled by the chunk packets of `flat()`.
    fn client_flat() -> World {
        let server = flat();
        let mut client = World::new(true);
        client.empty_for_missing = true;
        client.is_multiplayer = true;
        let all: Vec<(i32, i32)> = (-2..=2).flat_map(|x| (-2..=2).map(move |z| (x, z))).collect();
        apply_chunks(&mut client, &chunks_packet(&server, &all)).unwrap();
        client
    }

    /// A player's box: a 5 x 4 roof at `roof_y`, then the back and side walls, then a roof block and a wall block broken.
    fn box_edits(roof_y: i32) -> Vec<(i32, i32, i32, i32)> {
        let mut v = Vec::new();
        for x in 6..=10 {
            for z in 6..=9 {
                v.push((x, roof_y, z, 1));
            }
        }
        for y in 60..roof_y {
            for x in 6..=10 {
                v.push((x, y, 9, 1));
            }
            for z in 6..=8 {
                v.push((6, y, z, 1));
                v.push((10, y, z, 1));
            }
        }
        v.push((8, roof_y, 7, 0));
        v.push((8, 61, 9, 0));
        v
    }

    fn same_world(server: &World, client: &World) {
        for cx in -2..=2 {
            for cz in -2..=2 {
                let (a, b) = (server.chunk(cx, cz).unwrap(), client.chunk(cx, cz).unwrap());
                same(a, b);
                assert_eq!(a.height_map, b.height_map, "height map of chunk {cx} {cz}");
            }
        }
    }

    /// The roof alone: the client's sky light under it is the server's `setBlockWithMetadata` light - 15 minus the distance to the
    /// open sky - not the 15 the packet left there (the original client never runs `lightGaps`).
    #[test]
    fn a_roof_placed_on_the_client_darkens_the_floor_under_it_like_the_server() {
        let mut server = flat();
        let mut client = client_flat();
        for (x, y, z, id) in box_edits(63).into_iter().take(20) {
            server.set_block_with_metadata(x, y, z, id, 0, 3);
            set_block(&mut client, x, y, z, id, 0);
        }
        same_world(&server, &client);
        for (x, y, z, want) in [(8, 61, 7, 13), (8, 60, 8, 13), (8, 62, 8, 13), (8, 61, 6, 14), (6, 61, 6, 14), (8, 61, 5, 15), (8, 63, 7, 0), (8, 64, 7, 15)] {
            assert_eq!(client.get_light(mc_core::world::LightType::Sky, x, y, z), want, "client sky light at {x} {y} {z}");
            assert_eq!(server.get_light(mc_core::world::LightType::Sky, x, y, z), want, "server sky light at {x} {y} {z}");
        }
    }

    /// The whole build in a loaded section (roof at 63) and in a section the roof creates (roof at 70, `populateHeightMap`): the same
    /// light, blocks and height map as the server's, after every edit.
    #[test]
    fn a_built_box_has_the_servers_light_on_the_client() {
        for roof_y in [63, 70] {
            let mut server = flat();
            let mut client = client_flat();
            for (x, y, z, id) in box_edits(roof_y) {
                server.set_block_with_metadata(x, y, z, id, 0, 3);
                set_block(&mut client, x, y, z, id, 0);
                same_world(&server, &client);
            }
        }
    }

    /// `World.setBlockWithMetadata` checks the light also when the block did not change.
    #[test]
    fn an_unchanged_block_still_checks_the_light() {
        let mut client = client_flat();
        for (x, y, z, id) in box_edits(63).into_iter().take(20) {
            set_block(&mut client, x, y, z, id, 0);
        }
        client.set_light(mc_core::world::LightType::Sky, 8, 61, 7, 15);
        assert!(set_block(&mut client, 8, 61, 7, 0, 0));
        assert_eq!(client.get_light(mc_core::world::LightType::Sky, 8, 61, 7), 13);
    }

    /// One edit on both worlds (the server's `setBlockWithMetadata`, the client's packet), then the same blocks, light and height map.
    fn edit(server: &mut World, client: &mut World, (x, y, z, id, meta): (i32, i32, i32, i32, i32)) {
        server.set_block_with_metadata(x, y, z, id, meta, 3);
        set_block(client, x, y, z, id, meta);
        same_world(server, client);
    }

    fn block_light(w: &World, x: i32, y: i32, z: i32) -> i32 {
        w.get_light(mc_core::world::LightType::Block, x, y, z)
    }

    /// Light sources placed and broken (a torch in the box, glowstone in the open, under the roof and in a shaft) leave the client
    /// with the server's block light after every edit.
    #[test]
    fn light_sources_placed_and_broken_light_the_client_like_the_server() {
        let (mut server, mut client) = (flat(), client_flat());
        for (x, y, z, id) in box_edits(63).into_iter().take(20) {
            edit(&mut server, &mut client, (x, y, z, id, 0));
        }
        edit(&mut server, &mut client, (8, 60, 7, 50, 5));
        assert_eq!(block_light(&client, 8, 60, 7), 14);
        assert_eq!(block_light(&client, 8, 60, 8), 13);
        assert_eq!(block_light(&client, 8, 60, 9), 12);
        edit(&mut server, &mut client, (20, 60, 20, 89, 0));
        assert_eq!(block_light(&client, 20, 60, 20), 15);
        assert_eq!(block_light(&client, 20, 61, 22), 12);
        edit(&mut server, &mut client, (8, 61, 8, 89, 0));
        edit(&mut server, &mut client, (8, 60, 7, 0, 0));
        assert_eq!(block_light(&client, 8, 60, 7), 13);
        edit(&mut server, &mut client, (8, 61, 8, 0, 0));
        assert_eq!(block_light(&client, 8, 61, 8), 0);
        edit(&mut server, &mut client, (20, 60, 20, 0, 0));
        assert_eq!(block_light(&client, 20, 61, 22), 0);
        // a lamp in a shaft: stone dug out, the glowstone put in, the roof of the shaft left
        for y in [59, 58, 57] {
            edit(&mut server, &mut client, (30, y, 30, 0, 0));
        }
        edit(&mut server, &mut client, (30, 57, 30, 89, 0));
        edit(&mut server, &mut client, (30, 57, 30, 0, 0));
    }

    /// Opening a roof, digging down, closing a shaft: the sky light follows the server's after every edit, and the floor is lit again
    /// when the roof is gone.
    #[test]
    fn opening_a_roof_and_digging_light_the_client_like_the_server() {
        let (mut server, mut client) = (flat(), client_flat());
        let edits = box_edits(63);
        for &(x, y, z, id) in &edits {
            edit(&mut server, &mut client, (x, y, z, id, 0));
        }
        // the roof goes, block by block
        for x in 6..=10 {
            for z in 6..=9 {
                edit(&mut server, &mut client, (x, 63, z, 0, 0));
            }
        }
        assert_eq!(client.get_light(mc_core::world::LightType::Sky, 8, 61, 7), 15);
        // a shaft down to y = 52, a cave to the side of it, the shaft closed at the top again
        for y in (52..=59).rev() {
            edit(&mut server, &mut client, (20, y, 20, 0, 0));
        }
        for x in 21..=24 {
            edit(&mut server, &mut client, (x, 53, 20, 0, 0));
            edit(&mut server, &mut client, (x, 52, 20, 0, 0));
        }
        edit(&mut server, &mut client, (20, 59, 20, 1, 0));
        edit(&mut server, &mut client, (20, 58, 20, 1, 0));
        edit(&mut server, &mut client, (20, 59, 20, 0, 0));
        // an overhang built over the open shaft, placed from the top down and then from the side
        for (x, z) in [(19, 20), (21, 20), (20, 19), (20, 21)] {
            edit(&mut server, &mut client, (x, 61, z, 1, 0));
        }
        edit(&mut server, &mut client, (20, 61, 20, 1, 0));
    }

    /// `handleWorldChunk` / `handleWorldChunks`: a chunk outside the overworld, or a partial update, starts its border-light checks
    /// again; a full overworld chunk does not.
    #[test]
    fn border_light_checks_restart_for_the_nether_and_partial_updates() {
        let server = server_world();
        let mut overworld = World::new(true);
        apply_chunk(&mut overworld, &chunk_packet(&server, 0, 0, true, 65535)).unwrap();
        assert_eq!(overworld.chunk(0, 0).unwrap().next_border_light_check, 4096);
        apply_chunk(&mut overworld, &chunk_packet(&server, 0, 0, false, 65535)).unwrap();
        assert_eq!(overworld.chunk(0, 0).unwrap().next_border_light_check, 0);
        apply_chunks(&mut overworld, &chunks_packet(&server, &[(1, 1)])).unwrap();
        assert_eq!(overworld.chunk(1, 1).unwrap().next_border_light_check, 4096);
        let mut nether = World::new(true);
        nether.dimension = -1;
        apply_chunks(&mut nether, &chunks_packet(&server, &[(1, 1)])).unwrap();
        assert_eq!(nether.chunk(1, 1).unwrap().next_border_light_check, 0);
        apply_chunk(&mut nether, &chunk_packet(&server, 0, 0, true, 65535)).unwrap();
        assert_eq!(nether.chunk(0, 0).unwrap().next_border_light_check, 0);
    }

    /// `ClientWorld.tickChunks` -> `checkBorderLight`: in the Nether a light source whose light was never propagated (a chunk packet
    /// that carries no light for it) is found by the per-tick border checks - 8 of a chunk's 4096 columns per visit, at most 10
    /// chunks a tick - and lit.
    #[test]
    fn the_border_light_checks_light_a_source_the_packet_left_dark() {
        let mut client = World::new(false);
        client.dimension = -1;
        client.empty_for_missing = true;
        client.is_multiplayer = true;
        let mut c = Chunk::empty(0, 0);
        for x in 0..16 {
            for z in 0..16 {
                for y in 0..60 {
                    let s = c.sections[y >> 4].get_or_insert_with(|| Box::new(Section::new((y as i32 >> 4) << 4, false)));
                    s.set_block(x, y as i32 & 15, z, 87);
                }
            }
        }
        // a glowstone at (2, 61, 14): light 0 around it, as a packet without light data leaves it
        let s = c.sections[3].get_or_insert_with(|| Box::new(Section::new(48, false)));
        s.set_block(2, 13, 14, 89);
        c.next_border_light_check = 0;
        client.insert_chunk(c);
        for (cx, cz) in [(-1, -1), (-1, 0), (-1, 1), (0, -1), (0, 1), (1, -1), (1, 0), (1, 1)] {
            client.insert_chunk(Chunk::empty(cx, cz));
        }
        assert_eq!(block_light(&client, 3, 61, 14), 0);
        let players = [(8.0, 62.0, 8.0)];
        let mut ticks = 0;
        while block_light(&client, 3, 61, 14) == 0 && ticks < 20000 {
            client.client_tick_chunks(&players);
            ticks += 1;
        }
        assert_eq!(block_light(&client, 3, 61, 14), 14, "after {ticks} ticks");
        // (column 3 + 2 * 16 + 14 * 256 = 3619 is the 453rd visit; the player's own chunk comes round once in 225 chunks / 10 = 23 ticks)
        assert!((9500..11000).contains(&ticks), "{ticks} ticks");
    }

    /// `World.purgeTickingChunks`: every tick one `checkLight` at a random cell within 5 blocks of a random player, which in time
    /// puts right a cell of the client's world that is wrong.
    #[test]
    fn the_random_light_check_near_the_player_corrects_a_wrong_cell() {
        let mut client = client_flat();
        client.set_light(mc_core::world::LightType::Sky, 8, 62, 8, 3);
        let players = [(8.5, 62.0, 8.5)];
        let mut ticks = 0;
        while client.get_light(mc_core::world::LightType::Sky, 8, 62, 8) != 15 && ticks < 50000 {
            client.client_tick_chunks(&players);
            ticks += 1;
        }
        assert_eq!(client.get_light(mc_core::world::LightType::Sky, 8, 62, 8), 15, "after {ticks} ticks");
    }

    /// `WorldChunk.setBlockWithMetadataAt`: the precipitation height of the column is forgotten for a block at or above it - 1.
    #[test]
    fn a_block_forgets_the_precipitation_height_at_or_above_it() {
        let mut client = client_flat();
        let col = 4 << 4 | 3;
        client.chunk_mut(0, 0).unwrap().precipitation_height[col] = 64;
        set_block(&mut client, 3, 62, 4, 1, 0);
        assert_eq!(client.chunk(0, 0).unwrap().precipitation_height[col], 64);
        set_block(&mut client, 3, 63, 4, 1, 0);
        assert_eq!(client.chunk(0, 0).unwrap().precipitation_height[col], -999);
    }

    /// An unchanged block marks nothing for the renderer (the light check still ran: see above).
    #[test]
    fn an_unchanged_block_marks_nothing_dirty() {
        let mut client = client_flat();
        client.track_dirty = true;
        assert!(set_block(&mut client, 8, 61, 7, 0, 0));
        assert!(client.dirty.is_empty());
        assert!(set_block(&mut client, 8, 61, 7, 1, 0));
        assert_eq!(client.dirty, vec![(8, 61, 7)]);
    }

    /// The random light check picks any of the world's players, not only the first.
    #[test]
    fn the_random_light_check_also_serves_the_second_player() {
        let mut client = client_flat();
        client.set_light(mc_core::world::LightType::Sky, 8, 62, 8, 3);
        let players = [(200.0, 62.0, 200.0), (8.5, 62.0, 8.5)];
        let mut ticks = 0;
        while client.get_light(mc_core::world::LightType::Sky, 8, 62, 8) != 15 && ticks < 80000 {
            client.client_tick_chunks(&players);
            ticks += 1;
        }
        assert_eq!(client.get_light(mc_core::world::LightType::Sky, 8, 62, 8), 15, "after {ticks} ticks");
    }
}
