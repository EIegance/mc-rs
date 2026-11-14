//! ZSTD-WIRE: a region file holds zlib chunks (type 2, vanilla and every older world) and zstd chunks (type 5) side by side; both read back, after a
//! reopen too; a zstd frame never reads as zlib or the other way round; damaged zstd data fails like damaged zlib data (an error, not a panic).
//! These tests pass the codec explicitly: they never touch the process-wide switch the oracle tests rely on.

use mc_core::compression::{self, is_zstd, zlib_compress, zstd_compress, ZSTD_DISK_LEVEL, ZSTD_WIRE_LEVEL};
use mc_core::nbt::{self, Nbt, NbtCompound, NamedCompound};
use mc_core::region::{MemFile, RegionFile, COMPRESSION_ZSTD};
use mc_jvm::JString;

fn chunk(n: i32) -> Vec<u8> {
    let mut level = NbtCompound::new();
    level.put("xPos", Nbt::Int(n));
    level.put("Blocks", Nbt::ByteArray((0..40_000).map(|i| (i * 7 + n) as u8 % 17).collect()));
    let mut root = NbtCompound::new();
    root.put("Level", Nbt::Compound(level));
    nbt::write(&NamedCompound { name: JString::new(), compound: root }).unwrap()
}

fn xpos(c: &NamedCompound) -> i32 {
    c.compound.get_compound("Level").unwrap().get_int("xPos").unwrap()
}

fn open(file: MemFile) -> RegionFile<MemFile> {
    RegionFile::open(file, Box::new(|| 1000)).unwrap()
}

#[test]
fn zlib_and_zstd_chunks_live_in_one_region_and_read_back_after_a_reopen() {
    let mut r = open(MemFile::new(Vec::new()));
    // (a world written before zstd: zlib chunks; the build now writes zstd for the chunks it saves)
    r.write_chunk(0, 0, &zlib_compress(&chunk(10))).unwrap();
    r.write_chunk(1, 0, &zstd_compress(&chunk(11), ZSTD_DISK_LEVEL)).unwrap();
    r.write_chunk(2, 0, &zlib_compress(&chunk(12))).unwrap();
    // a zlib chunk saved again as zstd, and a zstd one back as zlib (the switch flipped between two sessions)
    r.write_chunk(0, 0, &zstd_compress(&chunk(20), ZSTD_DISK_LEVEL)).unwrap();
    r.write_chunk(1, 0, &zlib_compress(&chunk(21))).unwrap();
    let mut r = open(r.into_inner());
    for (x, want, kind) in [(0, 20, COMPRESSION_ZSTD), (1, 21, 2), (2, 12, 2)] {
        let s = r.chunk_stream(x, 0).expect("the chunk is there");
        assert_eq!(s.compression, kind, "chunk {x}: the type byte follows the data");
        assert_eq!(is_zstd(&s.data), kind == COMPRESSION_ZSTD);
        assert_eq!(xpos(&s.read_nbt().unwrap()), want, "chunk {x}");
        assert_eq!(s.read_all().unwrap(), chunk(want), "chunk {x}: the whole stream");
    }
    assert!(r.chunk_stream(3, 0).is_none());
}

#[test]
fn write_chunk_nbt_follows_the_process_switch_and_tells_the_type_from_the_data() {
    // (the switch is off here, as in every oracle test: write_chunk_nbt is the vanilla zlib write)
    assert!(!compression::zstd_store_enabled(), "the library default is zlib");
    let mut r = open(MemFile::new(Vec::new()));
    r.write_chunk_nbt(4, 4, &chunk(4)).unwrap();
    let s = r.chunk_stream(4, 4).unwrap();
    assert_eq!(s.compression, 2);
    assert!(!is_zstd(&s.data));
    assert_eq!(xpos(&s.read_nbt().unwrap()), 4);
}

#[test]
fn zstd_frames_round_trip_at_both_levels_and_are_smaller_than_the_input() {
    let raw = chunk(5);
    for level in [ZSTD_WIRE_LEVEL, ZSTD_DISK_LEVEL, 9] {
        let z = zstd_compress(&raw, level);
        assert!(is_zstd(&z) && z.len() < raw.len() / 4, "level {level}: {} of {}", z.len(), raw.len());
        assert_eq!(compression::zstd_decompress(&z, compression::ZSTD_MAX_OUT).unwrap(), raw);
        // the packet reader's one-call inflate takes a frame as it takes zlib, into a bigger buffer too
        let mut out = vec![0u8; raw.len() + 1000];
        assert_eq!(compression::inflate_once(&z, &mut out).unwrap(), raw.len());
        assert_eq!(&out[..raw.len()], &raw[..]);
    }
    // zlib never looks like zstd
    assert!(!is_zstd(&zlib_compress(&raw)) && !is_zstd(&[]) && !is_zstd(&[0x28, 0xB5, 0x2F]));
    // the empty chunk
    let e = zstd_compress(&[], ZSTD_WIRE_LEVEL);
    assert_eq!(compression::zstd_decompress(&e, 16).unwrap(), Vec::<u8>::new());
}

#[test]
fn damaged_or_oversized_zstd_data_is_an_error_not_a_panic() {
    let raw = chunk(6);
    let z = zstd_compress(&raw, ZSTD_DISK_LEVEL);
    assert!(compression::zstd_decompress(&z, raw.len() - 1).is_err(), "a frame larger than the limit");
    let mut cut = z.clone();
    cut.truncate(z.len() / 2);
    assert!(compression::zstd_decompress(&cut, compression::ZSTD_MAX_OUT).is_err(), "cut");
    let mut bad = z.clone();
    for b in bad.iter_mut().skip(20).take(30) {
        *b ^= 0xA5;
    }
    assert!(compression::zstd_decompress(&bad, compression::ZSTD_MAX_OUT).is_err() || compression::zstd_decompress(&bad, compression::ZSTD_MAX_OUT).unwrap() != raw);
    let mut small = vec![0u8; 10];
    assert!(compression::inflate_once(&z, &mut small).is_err(), "a buffer too small for the frame");
    // as a region chunk
    let mut r = open(MemFile::new(Vec::new()));
    r.write_chunk(0, 0, &cut).unwrap();
    let s = r.chunk_stream(0, 0).unwrap();
    assert_eq!(s.compression, COMPRESSION_ZSTD);
    assert!(s.read_nbt().is_err());
    assert!(s.read_all().is_err());
}
