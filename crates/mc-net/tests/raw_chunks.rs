//! HZ-4: chunk data stored (a 0 byte, then the bytes) decodes to the same data as the zlib stream of it, in both chunk packets;
//! zlib streams (first byte 0x78 or any other method-8 header) are untouched.

use mc_net::packets::{WorldChunk, WorldChunks, RAW_CHUNK_MARKER};
use mc_net::{In, Out, Packet};

fn stored(bytes: &[u8]) -> Vec<u8> {
    let mut v = vec![RAW_CHUNK_MARKER];
    v.extend_from_slice(bytes);
    v
}

fn pattern(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 7 % 251) as u8).collect()
}

/// One full column with one section (12288 + 256 bytes), as `WorldChunk` wants it.
fn one_chunk(compressed: Vec<u8>) -> Vec<u8> {
    let p = WorldChunk { chunkX: 3, chunkZ: -2, sectionsWithData: 1, sectionsWithBlockIdsUpper: 0, compressedSize: compressed.len() as i32, compressedData: Some(compressed), data: None, full: true };
    let mut o = Out::new();
    p.write(&mut o).unwrap();
    o.buf
}

#[test]
fn a_stored_world_chunk_reads_as_the_zlib_one_does() {
    let data = pattern(12288 + 256);
    let mut z = WorldChunk::default();
    z.read(&mut In::new(&one_chunk(mc_core::compression::zlib_compress(&data)))).unwrap();
    let mut r = WorldChunk::default();
    r.read(&mut In::new(&one_chunk(stored(&data)))).unwrap();
    assert_eq!(z.data.as_deref(), Some(&data[..]));
    assert_eq!(r.data, z.data);
    assert_eq!((r.chunkX, r.chunkZ, r.full), (3, -2, true));
}

#[test]
fn stored_data_longer_than_the_column_is_refused_like_a_bad_stream() {
    let data = pattern(12288 + 256 + 1);
    let mut r = WorldChunk::default();
    assert!(r.read(&mut In::new(&one_chunk(stored(&data)))).is_err());
}

/// `WorldChunks` of two columns with one section each and light, no upper ids.
fn bulk(compressed: Vec<u8>) -> Vec<u8> {
    let p = WorldChunks {
        chunkX: Some(vec![1, 2]),
        chunkZ: Some(vec![5, 6]),
        sections: Some(vec![1, 1]),
        sectionsWithBlockIdsUpper: Some(vec![0, 0]),
        size: compressed.len() as i32,
        compressedData: Some(compressed),
        data: Some(vec![None, None]),
        light: true,
    };
    let mut o = Out::new();
    p.write(&mut o).unwrap();
    o.buf
}

#[test]
fn a_stored_bulk_packet_reads_as_the_zlib_one_does() {
    // one section with light: 2048 * 4 + 256 + 2048 = 10496 bytes a column
    let all = pattern(2 * 10496);
    let mut z = WorldChunks::default();
    z.read(&mut In::new(&bulk(mc_core::compression::zlib_compress(&all)))).unwrap();
    let mut r = WorldChunks::default();
    r.read(&mut In::new(&bulk(stored(&all)))).unwrap();
    let rd = r.data.clone().unwrap();
    assert_eq!(rd.len(), 2);
    assert_eq!(rd[0].as_deref(), Some(&all[..10496]));
    assert_eq!(rd[1].as_deref(), Some(&all[10496..]));
    assert_eq!(r.data, z.data);
    assert_eq!(r.chunkX, z.chunkX);
}
