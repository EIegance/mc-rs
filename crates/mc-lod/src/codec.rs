//! The section format of the store (and, later, the wire): a small header, then a palette and bit-packed indices, deflated when that is
//! smaller.
//!
//! ```text
//! byte 0      format version (1)
//! byte 1      flags: bits 0-1 source, bit 2 payload is deflated
//! bytes 2-5   stamp (u32 LE)
//! bytes 6-9   version (u32 LE, the content hash)
//! byte 10     edge mask
//! payload     palette length n (u16 LE, 1..=32768), n voxels (u32 LE), then 32768 indices of ceil(log2 n) bits, LSB first
//!             (0 bits when n == 1: a uniform section is 17 bytes in all)
//! ```
//! The plan names zstd; the flags byte leaves room (bits 3-4) for a codec id when it is added.

use std::collections::HashMap;
use std::io::{Read, Write};

use crate::key::SectionKey;
use crate::section::{Section, SectionMeta, Source, Voxels};
use crate::voxel::Voxel;
use crate::SECTION_VOLUME;

/// (2: LK-1 stores a water voxel's fill height in its meta nibble at levels >= 1: caches and server stores of format 1 are rebuilt;
/// 3: LK-3 stores a leaf voxel's fill quartile in meta bits 2..3 at levels >= 1)
pub const FORMAT: u8 = 3;
/// Bytes before the payload.
pub const HEADER_LEN: usize = 11;
const FLAG_DEFLATE: u8 = 4;
/// Payloads shorter than this are not worth deflating.
const DEFLATE_MIN: usize = 96;
/// The largest payload a valid section can have (full 32768-entry palette + 15-bit indices), plus slack: bounds a corrupt deflate stream.
const MAX_PAYLOAD: usize = 2 + SECTION_VOLUME * 4 + SECTION_VOLUME * 15 / 8 + 16;

#[derive(Debug)]
pub enum CodecError {
    Truncated,
    BadFormat(u8),
    BadSource(u8),
    BadPalette,
    BadLength,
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
    if payload.len() >= DEFLATE_MIN {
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
    let payload: &[u8] = if bytes[1] & FLAG_DEFLATE != 0 {
        let mut out = Vec::with_capacity(SECTION_VOLUME * 2);
        flate2::read::ZlibDecoder::new(&bytes[HEADER_LEN..]).take(MAX_PAYLOAD as u64).read_to_end(&mut out).map_err(CodecError::Inflate)?;
        raw = out;
        &raw
    } else {
        &bytes[HEADER_LEN..]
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
        return Ok(Section::from_parts(key, meta, Voxels::Uniform(palette[0])));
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
    Ok(Section::from_parts(key, meta, Voxels::Dense(out.into_boxed_slice())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{table, v, STONE};
    use crate::voxel::pack;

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
}
