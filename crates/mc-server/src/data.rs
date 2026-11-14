//! The packets built from world data: chunks (`WorldChunkPacket`, `WorldChunksPacket`), block updates, block entity
//! updates.

use mc_core::block_entity::BlockEntity;
use mc_core::chunk::Chunk;
use mc_core::nbt::NamedCompound;
use mc_core::world::World;
use mc_net::packets::*;
use mc_net::packets_gen::BlockUpdate;
use mc_net::{JString, Packet};

/// `WorldChunkPacket.writeChunkData(chunk, full, dirtySections)`: (bytes, sections, sections with an "add" array).
pub fn write_chunk_data(chunk: &Chunk, full: bool, dirty_sections: i32, has_sky: bool) -> (Vec<u8>, i32, i32) {
    let wanted = |i: usize| chunk.sections[i].as_ref().filter(|s| (!full || !s.is_empty()) && dirty_sections & (1 << i) != 0);
    let (mut sections, mut upper, mut add_count) = (0, 0, 0);
    for i in 0..16 {
        if let Some(s) = wanted(i) {
            sections |= 1 << i;
            if s.add.is_some() {
                upper |= 1 << i;
                add_count += 1;
            }
        }
    }
    let mut out = Vec::new();
    for i in 0..16 {
        if let Some(s) = wanted(i) {
            out.extend_from_slice(&s.blocks);
        }
    }
    for i in 0..16 {
        if let Some(s) = wanted(i) {
            out.extend_from_slice(&s.data);
        }
    }
    for i in 0..16 {
        if let Some(s) = wanted(i) {
            out.extend_from_slice(&s.block_light);
        }
    }
    if has_sky {
        for i in 0..16 {
            if let Some(s) = wanted(i) {
                out.extend_from_slice(s.sky_light.as_ref().expect("NullPointerException: sky light storage"));
            }
        }
    }
    if add_count > 0 {
        for i in 0..16 {
            if let Some(s) = wanted(i) {
                if let Some(a) = &s.add {
                    out.extend_from_slice(a);
                }
            }
        }
    }
    if full {
        out.extend_from_slice(&chunk.biomes);
    }
    (out, sections, upper)
}

/// `new Deflater(-1)`, `setInput`, `finish`, one `deflate` into a buffer of the input's length.
pub fn deflate_into_input_sized(bytes: &[u8]) -> Vec<u8> {
    if bytes.is_empty() {
        return Vec::new();
    }
    let mut c = mc_core::compression::zlib_compress(bytes);
    c.truncate(bytes.len());
    c
}

/// ZSTD-WIRE: the compressed data of a chunk packet: a zstd frame (wire level) for a peer that registered `MCRS|Zstd`, else
/// [`deflate_into_input_sized`]. A frame is never cut to the input's length.
pub fn compress_wire(bytes: &[u8], zstd: bool) -> Vec<u8> {
    if bytes.is_empty() {
        return Vec::new();
    }
    if zstd {
        mc_core::compression::zstd_compress(bytes, mc_core::compression::ZSTD_WIRE_LEVEL)
    } else {
        deflate_into_input_sized(bytes)
    }
}

/// HZ-4: the chunk data of a memory connection, uncompressed: a 0 byte (no zlib stream starts with it) and the bytes.
/// `mc_net::packets` reads this form as well as zlib.
pub fn store_uncompressed(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 1);
    out.push(mc_net::packets::RAW_CHUNK_MARKER);
    out.extend_from_slice(bytes);
    out
}

/// `new WorldChunkPacket(chunk, full, sections)`.
pub fn chunk_packet(world: &World, cx: i32, cz: i32, full: bool, sections: i32) -> WorldChunk {
    let (mut p, bytes) = chunk_packet_parts(world, cx, cz, full, sections);
    let compressed = deflate_into_input_sized(&bytes);
    p.compressedSize = compressed.len() as i32;
    p.compressedData = Some(compressed);
    p
}

/// [`chunk_packet`] up to the compression: the packet without its compressed data (size 0), and the bytes to
/// compress (the chunk's data as it is now, also kept in the packet's `data`).
pub fn chunk_packet_parts(world: &World, cx: i32, cz: i32, full: bool, sections: i32) -> (WorldChunk, Vec<u8>) {
    let chunk = world.chunk(cx, cz).expect("a chunk sent to a player is loaded");
    let (bytes, secs, upper) = write_chunk_data(chunk, full, sections, world.has_sky_light);
    let p = WorldChunk {
        chunkX: cx,
        chunkZ: cz,
        sectionsWithData: secs,
        sectionsWithBlockIdsUpper: upper,
        compressedSize: 0,
        compressedData: None,
        data: Some(bytes.clone()),
        full,
    };
    (p, bytes)
}

/// One chunk of the far ring (SRV-RD) as a bulk packet with its data compressed, and the raw bytes before compression. The chunk is a viewer's
/// copy read from the save: nothing about it is in a `World`.
pub fn far_chunk_packet(chunk: &Chunk, cx: i32, cz: i32, has_sky: bool, zstd: bool) -> (WorldChunks, usize) {
    let (bytes, secs, upper) = write_chunk_data(chunk, true, 65535, has_sky);
    let raw = bytes.len();
    let compressed = compress_wire(&bytes, zstd);
    let p = WorldChunks {
        chunkX: Some(vec![cx]),
        chunkZ: Some(vec![cz]),
        sections: Some(vec![secs]),
        sectionsWithBlockIdsUpper: Some(vec![upper]),
        size: compressed.len() as i32,
        compressedData: Some(compressed),
        data: None,
        light: has_sky,
    };
    (p, raw)
}

/// The packet that makes a client drop chunk (cx, cz) (`WorldChunkPacket(chunk, true, 0)`), without needing the chunk.
pub fn unload_packet(cx: i32, cz: i32) -> WorldChunk {
    WorldChunk { chunkX: cx, chunkZ: cz, sectionsWithData: 0, sectionsWithBlockIdsUpper: 0, compressedSize: 0, compressedData: Some(Vec::new()), data: Some(Vec::new()), full: true }
}

/// `new WorldChunksPacket(chunks)`.
pub fn chunks_packet(world: &World, chunks: &[(i32, i32)]) -> WorldChunks {
    let (mut p, all) = chunks_packet_parts(world, chunks);
    finish_chunks_packet(&mut p, deflate_into_input_sized(&all));
    p
}

/// The compressed part of a [`chunks_packet`]: its size and data.
pub fn finish_chunks_packet(p: &mut WorldChunks, compressed: Vec<u8>) {
    p.size = compressed.len() as i32;
    p.compressedData = Some(compressed);
}

/// [`chunks_packet`] up to the compression: the packet without its compressed data, and the bytes to compress (the
/// chunks' data as they are now).
pub fn chunks_packet_parts(world: &World, chunks: &[(i32, i32)]) -> (WorldChunks, Vec<u8>) {
    let n = chunks.len();
    let (mut cx, mut cz, mut secs, mut upper) = (vec![0; n], vec![0; n], vec![0; n], vec![0; n]);
    let mut data = Vec::new();
    let mut all = Vec::new();
    for (i, &(x, z)) in chunks.iter().enumerate() {
        let chunk = world.chunk(x, z).expect("a chunk sent to a player is loaded");
        let (bytes, s, u) = write_chunk_data(chunk, true, 65535, world.has_sky_light);
        all.extend_from_slice(&bytes);
        cx[i] = x;
        cz[i] = z;
        secs[i] = s;
        upper[i] = u;
        data.push(Some(bytes));
    }
    let p = WorldChunks {
        chunkX: Some(cx),
        chunkZ: Some(cz),
        sections: Some(secs),
        sectionsWithBlockIdsUpper: Some(upper),
        size: 0,
        compressedData: None,
        data: Some(data),
        light: n > 0 && world.has_sky_light,
    };
    (p, all)
}

/// `new BlockUpdatePacket(x, y, z, world)`.
pub fn block_update(world: &mut World, x: i32, y: i32, z: i32) -> BlockUpdate {
    BlockUpdate { x, y, z, block: world.get_block(x, y, z), metadata: world.get_block_metadata(x, y, z) }
}

/// `new BlocksUpdatePacket(chunkX, chunkZ, positions, count, world)` (fewer than 64 changes).
pub fn blocks_update(world: &mut World, cx: i32, cz: i32, positions: &[i16]) -> BlocksUpdate {
    let chunk = world.chunk(cx, cz).expect("loaded");
    let mut updates = Vec::with_capacity(positions.len() * 4);
    for &p in positions {
        let (x, z, y) = ((p >> 12) as i32 & 15, (p >> 8) as i32 & 15, p as i32 & 255);
        updates.extend_from_slice(&p.to_be_bytes());
        let v = ((chunk.get_block(x, y, z) & 4095) << 4 | chunk.get_metadata(x, y, z) & 15) as i16;
        updates.extend_from_slice(&v.to_be_bytes());
    }
    BlocksUpdate { chunkX: cx, chunkZ: cz, updates: Some(updates), blockChangeCount: positions.len() as i32 }
}

/// `ServerWorld.getBlockEntities(minX, minY, minZ, maxX, maxY, maxZ)`: the positions of the block entities in the
/// world's list order inside the box.
pub fn block_entities_in(world: &World, min_x: i32, min_y: i32, min_z: i32, max_x: i32, max_y: i32, max_z: i32) -> Vec<(i32, i32, i32)> {
    world
        .be_list
        .iter()
        .copied()
        .filter(|&(x, y, z)| x >= min_x && y >= min_y && z >= min_z && x < max_x && y < max_y && z < max_z)
        .collect()
}

/// `BlockEntity.createUpdatePacket()` of the block entity at the position (None: none, or a kind without one).
pub fn block_entity_packet(world: &mut World, x: i32, y: i32, z: i32) -> Option<Box<dyn Packet>> {
    let be = world.get_block_entity(x, y, z)?;
    match be {
        BlockEntity::Sign { lines, .. } => {
            Some(Box::new(SignUpdate { x, y, z, lines: Some(lines.to_vec()) }))
        }
        BlockEntity::MobSpawner(_) => {
            let mut nbt = be.write_nbt(x, y, z);
            nbt.remove("SpawnPotentials");
            Some(update(x, y, z, 1, nbt))
        }
        BlockEntity::Command { .. } => {
            let nbt = be.write_nbt(x, y, z);
            Some(update(x, y, z, 2, nbt))
        }
        BlockEntity::Beacon { .. } => {
            let nbt = be.write_nbt(x, y, z);
            Some(update(x, y, z, 3, nbt))
        }
        BlockEntity::Skull { .. } => {
            let nbt = be.write_nbt(x, y, z);
            Some(update(x, y, z, 4, nbt))
        }
        _ => None,
    }
}

fn update(x: i32, y: i32, z: i32, kind: i32, nbt: mc_core::nbt::NbtCompound) -> Box<dyn Packet> {
    Box::new(BlockEntityUpdate { x, y, z, type_: kind, nbt: Some(NamedCompound { name: JString::new(), compound: nbt }) })
}

#[cfg(test)]
mod skull_tests {
    use super::*;

    /// `SkullBlockEntity.getUpdatePacket` (Q27): a type 4 update whose compound is the block entity's `writeNbt`, so the client learns the
    /// skull's type (a wither skeleton, zombie, head or creeper skull), its turn and its owner.
    #[test]
    fn a_skull_sends_its_type_rotation_and_owner_as_a_type_4_update() {
        let mut w = World::new(true);
        w.insert_chunk(Chunk::empty(0, 0));
        w.set_block_with_metadata(3, 64, 4, 144, 1, 2);
        for (ty, rot, owner) in [(0, 0, ""), (1, 5, ""), (2, 9, ""), (3, 15, "Notch"), (4, 1, "")] {
            match w.get_block_entity(3, 64, 4) {
                Some(BlockEntity::Skull { skull_type, rotation, extra_type }) => {
                    *skull_type = ty;
                    *rotation = rot;
                    *extra_type = JString::from(owner);
                }
                other => panic!("{other:?}"),
            }
            let pkt = block_entity_packet(&mut w, 3, 64, 4).expect("a skull has an update packet");
            assert_eq!(pkt.id(), 132);
            let mut buf = mc_net::Out::new();
            pkt.write(&mut buf).unwrap();
            let mut got = BlockEntityUpdate::default();
            got.read(&mut mc_net::In::new(&buf.buf)).unwrap();
            assert_eq!((got.x, got.y, got.z, got.type_), (3, 64, 4, 4));
            let t = &got.nbt.expect("the compound").compound;
            assert_eq!(t.get_string("id").map(|s| s.to_string()).as_deref(), Some("Skull"));
            assert!(matches!(t.get("SkullType"), Some(mc_core::nbt::Nbt::Byte(b)) if *b as i32 == ty), "type {ty}");
            assert!(matches!(t.get("Rot"), Some(mc_core::nbt::Nbt::Byte(b)) if *b as i32 == rot), "rot {rot}");
            assert_eq!(t.get_string("ExtraType").map(|s| s.to_string()).as_deref(), Some(owner));
        }
    }
}
