//! The section format of the store (and, later, the wire): a small header, then a palette and bit-packed indices, deflated when that is
//! smaller.
//!
//! ```text
//! byte 0      format version (1)
//! byte 1      flags: bits 0-1 source, bit 2 payload is deflated (zlib), bit 3 payload is a zstd frame (ZSTD-WIRE; bits 2 and 3 never both), bit 4 (V2-4) the
//!             payload ends with the fill plane: 32768 bytes, one per voxel, [`crate::voxel::index`] order (levels >= 1 only, and only a section whose fill is
//!             not the derived one: [`crate::Section::fill`]), bit 5 (format 8, LOD F1) the payload ends with the column plane: [`crate::colplane::ColumnPlane::encode_into`]'s
//!             bytes and their length (u32 LE), after the fill plane when both are there (levels >= 3 whose plane is not the one derived from the voxels)
//! bytes 2-5   stamp (u32 LE)
//! bytes 6-9   version (u32 LE, the content hash)
//! byte 10     edge mask
//! payload     palette length n (u16 LE, 1..=32768), n voxels (u32 LE), then 32768 indices of ceil(log2 n) bits, LSB first
//!             (0 bits when n == 1: a uniform section is 17 bytes in all)
//! ```
//! Readers take every flag combination of format 2: blobs written before zstd (bit 2 or none) stay valid forever, so a store is not rebuilt for it. A
//! build without zstd reads a bit-3 blob as raw bytes and finds it corrupt (the store rebuilds that section); the wire version moved with it.

use std::collections::HashMap;
use std::io::{Read, Write};

use crate::colplane::{ColumnPlane, MAX_ENCODED};
use crate::key::SectionKey;
use crate::section::{Section, SectionMeta, Source, Voxels};
use crate::voxel::Voxel;
use crate::SECTION_VOLUME;

/// (2: LK-1 stores a water voxel's fill height in its meta nibble at levels >= 1: caches and server stores of format 1 are rebuilt;
/// 3: LK-3 stores a leaf voxel's fill quartile in meta bits 2..3 at levels >= 1;
/// 4: LOD data audit 1115: "no data" air has biome 255 and real air a chunk reported is stored as known air, all-air sections of it are stored; import state
/// mtimes are nanoseconds;
/// 5: seam fix: a coarse water voxel takes its sky light from the bottom layer of its water children, so the old mips are rebuilt;
/// 6: V2-4: the fill plane (flag bit 4) and the mean-light mip, so every cache and server store of format 5 is rebuilt;
/// 7: LOD-SNOWGRASS: the plant marks of levels 1 and 2 (a grass block's meta nibble, plant voxels: `mip.rs` rule 12);
/// 8: LOD F1: the column plane (flag bit 5) of the sections of level >= 3, so every cache and server store of format 7 is rebuilt)
pub const FORMAT: u8 = 8;
/// Bytes before the payload.
pub const HEADER_LEN: usize = 11;
const FLAG_DEFLATE: u8 = 4;
const FLAG_ZSTD: u8 = 8;
/// V2-4: the payload ends with the fill plane.
const FLAG_FILL: u8 = 16;
/// LOD F1: the payload ends with the column plane and its length.
const FLAG_COLUMNS: u8 = 32;
/// zstd level of the stored sections (written once, read many times).
const ZSTD_LEVEL: i32 = 3;

static ZSTD_WRITE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether new sections are stored as zstd frames (default off: zlib, the bytes of older builds; the game's binaries switch it on with
/// `mc_core::compression::set_zstd_store`). Reading takes both whatever this says.
pub fn set_zstd_write(on: bool) {
    ZSTD_WRITE.store(on, std::sync::atomic::Ordering::Relaxed);
}
/// Payloads shorter than this are not worth deflating.
const DEFLATE_MIN: usize = 96;
/// The largest payload a valid section can have (full 32768-entry palette + 15-bit indices), plus slack: bounds a corrupt deflate stream.
const MAX_PAYLOAD: usize = 2 + SECTION_VOLUME * 4 + SECTION_VOLUME * 15 / 8 + 16 + SECTION_VOLUME + MAX_ENCODED + 4;

#[derive(Debug)]
pub enum CodecError {
    Truncated,
    BadFormat(u8),
    BadSource(u8),
    BadPalette,
    BadLength,
    BadColumns,
    Inflate(std::io::Error),
}

impl std::fmt::Display for CodecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CodecError::Truncated => write!(f, "lod section: truncated"),
            CodecError::BadFormat(b) => write!(f, "lod section: unknown format {b}"),
            CodecError::BadSource(b) => write!(f, "lod section: unknown source {b}"),
            CodecError::BadPalette => write!(f, "lod section: bad palette"),
            CodecError::BadLength => write!(f, "lod section: bad payload length"),
            CodecError::BadColumns => write!(f, "lod section: bad column plane"),
            CodecError::Inflate(e) => write!(f, "lod section: inflate: {e}"),
        }
    }
}
impl std::error::Error for CodecError {}

/// Bits per index for a palette of `n` entries.
pub fn index_bits(n: usize) -> u32 {
    if n <= 1 {
        0
    } else {
        usize::BITS - (n - 1).leading_zeros()
    }
}

pub fn encode(s: &Section) -> Vec<u8> {
    encode_with(s, ZSTD_WRITE.load(std::sync::atomic::Ordering::Relaxed))
}

/// [`encode`] with the codec given: zstd frames (flag bit 3) or zlib (bit 2) for a payload that does not stay raw.
pub fn encode_with(s: &Section, zstd: bool) -> Vec<u8> {
    let mut payload: Vec<u8>;
    match s.voxels() {
        Voxels::Uniform(v) => {
            payload = Vec::with_capacity(6);
            payload.extend_from_slice(&1u16.to_le_bytes());
            payload.extend_from_slice(&v.to_le_bytes());
        }
        Voxels::Dense(d) => {
            // palette in order of first appearance (deterministic)
            let mut map: HashMap<Voxel, u16> = HashMap::new();
            let mut palette: Vec<Voxel> = Vec::new();
            let mut idx: Vec<u16> = Vec::with_capacity(SECTION_VOLUME);
            for &v in d.iter() {
                let i = *map.entry(v).or_insert_with(|| {
                    palette.push(v);
                    (palette.len() - 1) as u16
                });
                idx.push(i);
            }
            let bits = index_bits(palette.len());
            payload = Vec::with_capacity(2 + palette.len() * 4 + SECTION_VOLUME * bits as usize / 8);
            payload.extend_from_slice(&(palette.len() as u16).to_le_bytes());
            for p in &palette {
                payload.extend_from_slice(&p.to_le_bytes());
            }
            if bits > 0 {
                let mut acc: u64 = 0;
                let mut n: u32 = 0;
                for &i in &idx {
                    acc |= (i as u64) << n;
                    n += bits;
                    while n >= 8 {
                        payload.push(acc as u8);
                        acc >>= 8;
                        n -= 8;
                    }
                }
                if n > 0 {
                    payload.push(acc as u8);
                }
            }
        }
    }
    let mut flags = s.source as u8;
    if let Some(f) = s.fill() {
        payload.extend_from_slice(f);
        flags |= FLAG_FILL;
    }
    if let Some(c) = s.columns() {
        let at = payload.len();
        c.encode_into(&mut payload);
        let len = (payload.len() - at) as u32;
        payload.extend_from_slice(&len.to_le_bytes());
        flags |= FLAG_COLUMNS;
    }
    if payload.len() >= DEFLATE_MIN {
        if zstd {
            if let Ok(z) = zstd::bulk::compress(&payload, ZSTD_LEVEL) {
                if z.len() < payload.len() {
                    payload = z;
                    flags |= FLAG_ZSTD;
                }
            }
        } else {
            let mut enc = flate2::write::ZlibEncoder::new(Vec::with_capacity(payload.len() / 2), flate2::Compression::new(3));
            if enc.write_all(&payload).is_ok() {
                if let Ok(z) = enc.finish() {
                    if z.len() < payload.len() {
                        payload = z;
                        flags |= FLAG_DEFLATE;
                    }
                }
            }
        }
    }
    let mut out = Vec::with_capacity(HEADER_LEN + payload.len());
    out.push(FORMAT);
    out.push(flags);
    out.extend_from_slice(&s.stamp.to_le_bytes());
    out.extend_from_slice(&s.version().to_le_bytes());
    out.push(s.edges());
    out.extend_from_slice(&payload);
    out
}

/// Reads only the header: what the store's index keeps without decoding the voxels.
pub fn decode_meta(bytes: &[u8]) -> Result<SectionMeta, CodecError> {
    if bytes.len() < HEADER_LEN {
        return Err(CodecError::Truncated);
    }
    if bytes[0] != FORMAT {
        return Err(CodecError::BadFormat(bytes[0]));
    }
    let src_bits = bytes[1] & 3;
    let source = Source::from_bits(src_bits).ok_or(CodecError::BadSource(src_bits))?;
    Ok(SectionMeta {
        source,
        stamp: u32::from_le_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]),
        version: u32::from_le_bytes([bytes[6], bytes[7], bytes[8], bytes[9]]),
        edges: bytes[10],
    })
}

pub fn decode(key: SectionKey, bytes: &[u8]) -> Result<Section, CodecError> {
    let meta = decode_meta(bytes)?;
    let raw: Vec<u8>;
    let payload: &[u8] = if bytes[1] & FLAG_ZSTD != 0 {
        let src = &bytes[HEADER_LEN..];
        let cap = zstd::zstd_safe::get_frame_content_size(src).ok().flatten().map_or(MAX_PAYLOAD, |n| (n as usize).min(MAX_PAYLOAD));
        let mut out = vec![0u8; cap];
        let n = zstd::bulk::Decompressor::new()
            .and_then(|mut d| d.decompress_to_buffer(src, &mut out[..]))
            .map_err(CodecError::Inflate)?;
        out.truncate(n);
        raw = out;
        &raw
    } else if bytes[1] & FLAG_DEFLATE != 0 {
        let mut out = Vec::with_capacity(SECTION_VOLUME * 2);
        flate2::read::ZlibDecoder::new(&bytes[HEADER_LEN..]).take(MAX_PAYLOAD as u64).read_to_end(&mut out).map_err(CodecError::Inflate)?;
        raw = out;
        &raw
    } else {
        &bytes[HEADER_LEN..]
    };
    // (LOD F1: the column plane, last)
    let (payload, columns) = if bytes[1] & FLAG_COLUMNS != 0 {
        if payload.len() < 4 {
            return Err(CodecError::Truncated);
        }
        let (rest, l) = payload.split_at(payload.len() - 4);
        let len = u32::from_le_bytes([l[0], l[1], l[2], l[3]]) as usize;
        if rest.len() < len {
            return Err(CodecError::Truncated);
        }
        let (a, c) = rest.split_at(rest.len() - len);
        let plane = ColumnPlane::decode(c).ok_or(CodecError::BadColumns)?;
        // a top above the section's height would spill into the face bits when meshed (AUDIT-0723 F6)
        if plane.max_top() as u32 > 32u32 << key.level() {
            return Err(CodecError::BadColumns);
        }
        (a, Some(Box::new(plane)))
    } else {
        (payload, None)
    };
    // (V2-4: the fill plane at the end)
    let (payload, fill) = if bytes[1] & FLAG_FILL != 0 {
        if payload.len() < 2 + SECTION_VOLUME {
            return Err(CodecError::Truncated);
        }
        let (a, f) = payload.split_at(payload.len() - SECTION_VOLUME);
        (a, Some(f.to_vec().into_boxed_slice()))
    } else {
        (payload, None)
    };
    if payload.len() < 2 {
        return Err(CodecError::Truncated);
    }
    let n = u16::from_le_bytes([payload[0], payload[1]]) as usize;
    if n == 0 || n > SECTION_VOLUME {
        return Err(CodecError::BadPalette);
    }
    let pal_end = 2 + n * 4;
    if payload.len() < pal_end {
        return Err(CodecError::Truncated);
    }
    let palette: Vec<Voxel> = (0..n).map(|i| u32::from_le_bytes([payload[2 + 4 * i], payload[3 + 4 * i], payload[4 + 4 * i], payload[5 + 4 * i]])).collect();
    let bits = index_bits(n);
    if bits == 0 {
        if payload.len() != pal_end {
            return Err(CodecError::BadLength);
        }
        return Ok(Section::from_parts(key, meta, Voxels::Uniform(palette[0]), fill, columns));
    }
    let data = &payload[pal_end..];
    if data.len() != (SECTION_VOLUME * bits as usize).div_ceil(8) {
        return Err(CodecError::BadLength);
    }
    let mask = (1u64 << bits) - 1;
    let mut out: Vec<Voxel> = Vec::with_capacity(SECTION_VOLUME);
    let (mut acc, mut have, mut pos) = (0u64, 0u32, 0usize);
    for _ in 0..SECTION_VOLUME {
        while have < bits {
            acc |= (data[pos] as u64) << have;
            pos += 1;
            have += 8;
        }
        let i = (acc & mask) as usize;
        acc >>= bits;
        have -= bits;
        out.push(*palette.get(i).ok_or(CodecError::BadPalette)?);
    }
    Ok(Section::from_parts(key, meta, Voxels::Dense(out.into_boxed_slice()), fill, columns))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{table, v, GRASS, LEAVES, STONE};
    use crate::voxel::{pack, Voxel};

    fn key() -> SectionKey {
        SectionKey::new(0, 1, 2, -1, 3)
    }

    fn rng(seed: &mut u64) -> u32 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (*seed >> 33) as u32
    }

    #[test]
    fn bits_for_palette_sizes() {
        assert_eq!(index_bits(1), 0);
        assert_eq!(index_bits(2), 1);
        assert_eq!(index_bits(3), 2);
        assert_eq!(index_bits(4), 2);
        assert_eq!(index_bits(5), 3);
        assert_eq!(index_bits(256), 8);
        assert_eq!(index_bits(257), 9);
        assert_eq!(index_bits(4096), 12);
        assert_eq!(index_bits(32768), 15);
    }

    #[test]
    fn uniform_round_trip_is_tiny() {
        let t = table();
        let s = Section::from_voxels(key(), Source::Seed, 77, vec![v(STONE); SECTION_VOLUME], &t);
        let b = encode(&s);
        assert_eq!(b.len(), HEADER_LEN + 6);
        let d = decode(key(), &b).unwrap();
        assert!(d.same_content(&s));
        assert_eq!((d.version(), d.edges(), d.stamp, d.source), (s.version(), s.edges(), 77, Source::Seed));
    }

    #[test]
    fn round_trip_every_palette_width() {
        let t = table();
        let mut seed = 12345u64;
        // palette sizes straddling every bit width up to 12 (and 15 for the pathological case)
        for &n in &[2usize, 3, 4, 5, 8, 9, 16, 17, 100, 255, 256, 257, 1000, 4096, 5000, 32768] {
            let mut voxels = Vec::with_capacity(SECTION_VOLUME);
            for i in 0..SECTION_VOLUME {
                // the first n voxels walk the palette so all n values occur, then random picks among them
                let k = if i < n { i } else { rng(&mut seed) as usize % n };
                voxels.push(pack(((k as u32 % 4000) as u16 + 1) << 4, (k / 4000) as u8, (k % 251) as u8) ^ ((k as u32) << 20 & 0x0F00_0000));
            }
            let s = Section::from_voxels(key(), Source::Real, n as u32, voxels, &t);
            let b = encode(&s);
            let d = decode(key(), &b).unwrap_or_else(|e| panic!("n={n}: {e}"));
            assert!(d.same_content(&s), "n={n}");
            assert_eq!(d.version(), s.version());
        }
    }

    #[test]
    fn terrain_like_section_is_small() {
        let t = table();
        let mut s = Section::empty(key(), Source::Real, 1);
        for x in 0..32 {
            for z in 0..32 {
                let h = 12 + ((x * 3 + z * 5) % 4);
                for y in 0..h {
                    s.set(x, y, z, v(if y + 1 == h { 2 } else { STONE }));
                }
            }
        }
        s.refresh(&t);
        let b = encode(&s);
        assert!(b.len() < 2000, "a terrain section encodes to {} bytes", b.len());
        assert!(decode(key(), &b).unwrap().same_content(&s));
    }

    #[test]
    fn encoding_is_deterministic() {
        let t = table();
        let mut s = Section::empty(key(), Source::Mixed, 9);
        s.set(1, 2, 3, v(STONE));
        s.set(4, 5, 6, v(2));
        s.refresh(&t);
        assert_eq!(encode(&s), encode(&s.clone()));
        let meta = decode_meta(&encode(&s)).unwrap();
        assert_eq!(meta, s.meta());
    }

    fn noisy_section() -> Section {
        let t = table();
        let mut s = Section::empty(key(), Source::Real, 5);
        let mut seed = 7u64;
        for x in 0..32 {
            for z in 0..32 {
                let h = 8 + (rng(&mut seed) % 6) as usize;
                for y in 0..h {
                    s.set(x, y, z, v(if y + 1 == h { 2 } else { STONE }));
                }
            }
        }
        s.refresh(&t);
        s
    }

    /// ZSTD-WIRE: a store holds blobs of both codecs (format 2 either way): the flag bit says which, every one decodes, the header stays readable.
    #[test]
    fn zstd_and_zlib_blobs_both_decode_and_the_header_says_which() {
        let s = noisy_section();
        let z = encode_with(&s, false);
        let zs = encode_with(&s, true);
        assert_eq!(z[0], FORMAT);
        assert_eq!(zs[0], FORMAT, "the format number is the same for both codecs");
        assert_eq!(z[1] & (FLAG_DEFLATE | FLAG_ZSTD), FLAG_DEFLATE);
        assert_eq!(zs[1] & (FLAG_DEFLATE | FLAG_ZSTD), FLAG_ZSTD);
        assert_eq!(decode_meta(&z).unwrap(), decode_meta(&zs).unwrap());
        assert!(decode(key(), &z).unwrap().same_content(&s), "an older blob");
        assert!(decode(key(), &zs).unwrap().same_content(&s), "a zstd blob");
        assert!(zs.len() <= z.len(), "zstd 3 is not bigger than zlib 3 ({} vs {})", zs.len(), z.len());
        // small and uniform sections stay raw in both
        let u = Section::from_voxels(key(), Source::Seed, 77, vec![v(STONE); SECTION_VOLUME], &table());
        assert_eq!(encode_with(&u, true), encode_with(&u, false));
        assert_eq!(encode_with(&u, true)[1] & (FLAG_DEFLATE | FLAG_ZSTD), 0);
    }

    #[test]
    fn damaged_zstd_blobs_are_errors_not_panics() {
        let zs = encode_with(&noisy_section(), true);
        assert!(decode(key(), &zs[..zs.len() - 5]).is_err());
        assert!(decode(key(), &zs[..HEADER_LEN + 3]).is_err());
        let mut bad = zs.clone();
        for b in bad.iter_mut().skip(HEADER_LEN + 8).take(24) {
            *b ^= 0x5a;
        }
        let _ = decode(key(), &bad);
        // a zstd flag over bytes that are not a frame
        let mut junk = zs[..HEADER_LEN].to_vec();
        junk.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        assert!(decode(key(), &junk).is_err());
        let mut seed = 5u64;
        for _ in 0..100 {
            let mut g: Vec<u8> = (0..(rng(&mut seed) as usize % 200)).map(|_| rng(&mut seed) as u8).collect();
            if g.len() > 2 {
                g[0] = FORMAT;
                g[1] = FLAG_ZSTD;
            }
            let _ = decode(key(), &g);
        }
    }

    #[test]
    fn corrupt_input_is_an_error_not_a_panic() {
        let t = table();
        let mut s = Section::empty(key(), Source::Real, 1);
        s.set(1, 2, 3, v(STONE));
        s.set(1, 2, 4, v(2));
        s.refresh(&t);
        let b = encode(&s);
        assert!(decode(key(), &b[..5]).is_err());
        assert!(decode(key(), &b[..b.len() - 3]).is_err() || b.len() < HEADER_LEN + 8);
        let mut bad = b.clone();
        bad[0] = 99;
        assert!(matches!(decode(key(), &bad), Err(CodecError::BadFormat(99))));
        let mut bad = b.clone();
        bad[1] = 3;
        assert!(matches!(decode(key(), &bad), Err(CodecError::BadSource(3))));
        // random garbage never panics
        let mut seed = 99u64;
        for _ in 0..200 {
            let len = rng(&mut seed) as usize % 300;
            let mut g: Vec<u8> = (0..len).map(|_| rng(&mut seed) as u8).collect();
            if !g.is_empty() {
                g[0] = FORMAT;
            }
            if g.len() > 1 {
                g[1] &= !3;
            }
            let _ = decode(key(), &g);
        }
    }

    /// A level-1 surface section: hills of stone whose top voxel is partly full (V2-4).
    fn surface_section() -> Section {
        let t = table();
        let mut s = Section::empty(key(), Source::Real, 5);
        let mut fill = vec![0u8; SECTION_VOLUME];
        for x in 0..32usize {
            for z in 0..32usize {
                let h = 8 + (x * 3 + z * 5) % 6;
                for y in 0..h {
                    s.set(x, y, z, v(STONE));
                    fill[crate::voxel::index(x, y, z)] = if y + 1 == h { ((x * 7 + z * 13) % 255) as u8 } else { 255 };
                }
            }
        }
        s.refresh(&t);
        s.with_fill(fill, &t)
    }

    #[test]
    fn a_fill_plane_round_trips_in_both_codecs_and_changes_the_version() {
        let s = surface_section();
        assert!(s.fill().is_some());
        let plain = {
            let mut p = s.clone();
            // the same voxels without the plane: another content version
            p = Section::from_voxels(p.key, p.source, p.stamp, p.to_dense(), &table());
            p
        };
        assert_ne!(plain.version(), s.version(), "the plane is part of the version");
        for z in [false, true] {
            let b = encode_with(&s, z);
            assert_eq!(b[0], FORMAT);
            assert_ne!(b[1] & FLAG_FILL, 0);
            let d = decode(key(), &b).unwrap();
            assert!(d.same_content(&s));
            assert_eq!(d.fill(), s.fill());
            assert_eq!((d.version(), d.edges()), (s.version(), s.edges()));
        }
        assert!(encode_with(&s, true).len() < 6000, "a surface section with a plane stays small");
        // no plane: no flag, and a plane equal to the derived one is dropped
        let u = Section::from_voxels(key(), Source::Seed, 77, vec![v(STONE); SECTION_VOLUME], &table());
        assert_eq!(encode_with(&u, true)[1] & FLAG_FILL, 0);
        let same = u.clone().with_fill(vec![255; SECTION_VOLUME], &table());
        assert!(same.fill().is_none());
        // level 0 holds no plane
        let l0 = Section::from_voxels(SectionKey::new(0, 0, 0, 0, 0), Source::Real, 1, vec![v(STONE); SECTION_VOLUME], &table());
        assert!(l0.with_fill(vec![7; SECTION_VOLUME], &table()).fill().is_none());
    }

    #[test]
    fn a_truncated_or_forged_fill_plane_is_an_error_not_a_panic() {
        let s = surface_section();
        let b = encode_with(&s, false);
        assert!(decode(key(), &b[..b.len() - 7]).is_err());
        // the flag over a payload too short to hold the plane
        let mut f = vec![FORMAT, FLAG_FILL, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        f.extend_from_slice(&[1, 0, 0, 0, 0, 0]);
        assert!(matches!(decode(key(), &f), Err(CodecError::Truncated)));
    }

    /// LOD F1: a level-3 section with a column plane (and one with a fill plane too).
    fn column_section(with_fill: bool) -> Section {
        use crate::colplane::{ColumnPlane, Segment};
        let t = table();
        let k = SectionKey::new(0, 3, 1, 0, -2);
        let s = if with_fill {
            let mut fill = vec![255u8; SECTION_VOLUME];
            fill[0] = 100;
            let mut vox = vec![0 as Voxel; SECTION_VOLUME];
            vox[0] = v(STONE);
            Section::from_voxels_fill(k, Source::Mixed, 9, vox, fill, &t)
        } else {
            Section::from_voxels(k, Source::Seed, 9, vec![v(STONE); SECTION_VOLUME], &t)
        };
        let mut p = ColumnPlane::empty();
        for z in 0..32 {
            for x in 0..32 {
                p.set_column(x, z, &[Segment { top: 100 + (x * 3 + z) as u16, bottom: 0, state: GRASS << 4, sky: 15 }]);
            }
        }
        p.set_column(5, 5, &[Segment { top: 200, bottom: 190, state: LEAVES << 4, sky: 12 }, Segment { top: 150, bottom: 7, state: STONE << 4, sky: 15 }]);
        let s = s.with_columns(p, &t);
        assert!(s.columns().is_some());
        s
    }

    #[test]
    fn a_column_plane_round_trips_in_both_codecs_and_is_part_of_the_version() {
        for with_fill in [false, true] {
            let s = column_section(with_fill);
            let t = table();
            let plain = Section::from_voxels_fill(s.key, s.source, s.stamp, s.to_dense(), s.fill_dense(&t), &t);
            assert_ne!(plain.version(), s.version(), "the plane is part of the version");
            for z in [false, true] {
                let b = encode_with(&s, z);
                assert_eq!(b[0], FORMAT);
                assert_ne!(b[1] & FLAG_COLUMNS, 0);
                assert_eq!(b[1] & FLAG_FILL != 0, with_fill);
                let d = decode(s.key, &b).unwrap();
                assert!(d.same_content(&s), "fill {with_fill}, zstd {z}");
                assert_eq!(d.columns(), s.columns());
                assert_eq!(d.fill(), s.fill());
                assert_eq!((d.version(), d.edges()), (s.version(), s.edges()));
            }
            // a section without a plane carries no flag
            assert_eq!(encode_with(&plain, false)[1] & FLAG_COLUMNS, 0);
        }
    }

    #[test]
    fn a_column_top_past_the_sections_height_is_refused() {
        use crate::colplane::{ColumnPlane, Segment};
        let key = SectionKey::new(0, 3, 1, 0, -2);
        let with_top = |top: u16| {
            let mut p = ColumnPlane::empty();
            p.set_column(0, 0, &[Segment { top, bottom: 0, state: 1, sky: 15 }]);
            let mut cols = Vec::new();
            p.encode_into(&mut cols);
            let mut raw = vec![FORMAT, FLAG_COLUMNS, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0];
            raw.extend_from_slice(&cols);
            raw.extend_from_slice(&(cols.len() as u32).to_le_bytes());
            raw
        };
        // level 3: 32 << 3 = 256 blocks
        assert!(matches!(decode(key, &with_top(257)), Err(CodecError::BadColumns)));
        assert!(decode(key, &with_top(256)).is_ok());
    }

    #[test]
    fn a_truncated_or_forged_column_plane_is_an_error_not_a_panic() {
        let s = column_section(false);
        // (raw: the section is uniform, so the payload is the palette and then the plane; no deflate)
        let mut raw = vec![FORMAT, FLAG_COLUMNS, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0];
        let mut cols = Vec::new();
        s.columns().unwrap().encode_into(&mut cols);
        let good_len = cols.len();
        raw.extend_from_slice(&cols);
        raw.extend_from_slice(&(good_len as u32).to_le_bytes());
        assert!(decode(s.key, &raw).is_ok());
        // a length that points past the payload, one that cuts the plane, a payload too short for the length field
        let n = raw.len();
        let mut a = raw.clone();
        a[n - 4..].copy_from_slice(&(good_len as u32 + 1000).to_le_bytes());
        assert!(matches!(decode(s.key, &a), Err(CodecError::Truncated)));
        let mut b = raw.clone();
        b[n - 4..].copy_from_slice(&(good_len as u32 - 1).to_le_bytes());
        assert!(decode(s.key, &b).is_err());
        assert!(decode(s.key, &raw[..n - 1]).is_err());
        let mut c = raw.clone();
        c[HEADER_LEN + 6] = 9; // the first count: 9 segments
        assert!(matches!(decode(s.key, &c), Err(CodecError::BadColumns)));
        assert!(matches!(decode(s.key, &[FORMAT, FLAG_COLUMNS, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0]), Err(CodecError::Truncated)));
    }

    /// V2-4: the sections of every older format are refused (the store rebuilds them: mips of the old rule hold no fill plane and take the old light).
    #[test]
    fn blobs_of_the_old_formats_are_refused_so_the_caches_rebuild() {
        let s = surface_section();
        let mut b = encode(&s);
        for old in 1..FORMAT {
            b[0] = old;
            assert!(matches!(decode(key(), &b), Err(CodecError::BadFormat(f)) if f == old));
            assert!(matches!(decode_meta(&b), Err(CodecError::BadFormat(_))));
        }
    }
}
