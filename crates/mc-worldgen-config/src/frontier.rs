//! The frontier snapshot (world gen project, WG-C1): which chunks of a world existed when a config version was switched on.
//!
//! Taken once per activation from the region file headers (the first 4096 bytes of each `region/r.X.Z.mca`: the location table;
//! no chunk is read or decompressed) and stored in `worldgen/frontier/v<N>.bin`. It is fixed afterwards, so blending does not depend
//! on the order the player explores in; chunks generated later are not in it (new chunks of one version never blend with each other).
//! A chunk "exists" when its location entry is not zero, exactly the region file's own `has_chunk`.
//!
//! File: `"MCFR"`, `u32` format (1), `u32` active-version number, `u32` region count, then per region `i32 rx, i32 rz, [u8; 128]`
//! (bit `x + 32 * z` of the little-endian bitmap), all integers big-endian, regions sorted by (rx, rz).

use std::collections::BTreeMap;
use std::path::Path;

const MAGIC: &[u8; 4] = b"MCFR";
const FORMAT: u32 = 1;

/// A set of chunk positions, kept as one 1024-bit bitmap per region file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Frontier {
    regions: BTreeMap<(i32, i32), Box<[u8; 128]>>,
}

impl Frontier {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.regions.is_empty()
    }

    pub fn region_count(&self) -> usize {
        self.regions.len()
    }

    /// The number of chunks in the set.
    pub fn chunk_count(&self) -> usize {
        self.regions.values().map(|b| b.iter().map(|x| x.count_ones() as usize).sum::<usize>()).sum()
    }

    pub fn contains(&self, cx: i32, cz: i32) -> bool {
        match self.regions.get(&(cx >> 5, cz >> 5)) {
            None => false,
            Some(bits) => {
                let i = ((cx & 31) + 32 * (cz & 31)) as usize;
                bits[i >> 3] & (1 << (i & 7)) != 0
            }
        }
    }

    pub fn insert(&mut self, cx: i32, cz: i32) {
        let bits = self.regions.entry((cx >> 5, cz >> 5)).or_insert_with(|| Box::new([0; 128]));
        let i = ((cx & 31) + 32 * (cz & 31)) as usize;
        bits[i >> 3] |= 1 << (i & 7);
    }

    /// Whether any region file of the set could hold a chunk of the square `cx0..=cx1` x `cz0..=cz1` (a cheap rejection: a few
    /// hash lookups).
    pub fn may_touch(&self, cx0: i32, cz0: i32, cx1: i32, cz1: i32) -> bool {
        if self.regions.is_empty() {
            return false;
        }
        (cz0 >> 5..=cz1 >> 5).any(|rz| (cx0 >> 5..=cx1 >> 5).any(|rx| self.regions.contains_key(&(rx, rz))))
    }

    /// Every chunk, sorted by region then index.
    pub fn chunks(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        self.regions.iter().flat_map(|(&(rx, rz), bits)| {
            (0..1024usize).filter(move |&i| bits[i >> 3] & (1 << (i & 7)) != 0).map(move |i| (rx * 32 + (i & 31) as i32, rz * 32 + (i >> 5) as i32))
        })
    }

    /// The chunks of `<world_dir>/region/*.mca`, read from the location tables only. A missing folder is an empty set; a file whose
    /// name is not `r.X.Z.mca` or that cannot be read is skipped (the frontier is a best-effort snapshot, never a reason to refuse
    /// a world).
    pub fn scan_world(world_dir: &Path) -> Self {
        use std::io::Read;
        let mut out = Self::new();
        let Ok(entries) = std::fs::read_dir(world_dir.join("region")) else { return out };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some((rx, rz)) = parse_region_name(&name) else { continue };
            let Ok(file) = std::fs::File::open(entry.path()) else { continue };
            let mut header = Vec::with_capacity(4096);
            if file.take(4096).read_to_end(&mut header).is_err() {
                continue;
            }
            header.resize(4096, 0);
            let mut bits = Box::new([0u8; 128]);
            let mut any = false;
            for i in 0..1024usize {
                if header[i * 4..i * 4 + 4] != [0, 0, 0, 0] {
                    bits[i >> 3] |= 1 << (i & 7);
                    any = true;
                }
            }
            if any {
                out.regions.insert((rx, rz), bits);
            }
        }
        out
    }

    pub fn encode(&self, version: u32) -> Vec<u8> {
        let mut out = Vec::with_capacity(16 + self.regions.len() * 136);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&FORMAT.to_be_bytes());
        out.extend_from_slice(&version.to_be_bytes());
        out.extend_from_slice(&(self.regions.len() as u32).to_be_bytes());
        for (&(rx, rz), bits) in &self.regions {
            out.extend_from_slice(&rx.to_be_bytes());
            out.extend_from_slice(&rz.to_be_bytes());
            out.extend_from_slice(&bits[..]);
        }
        out
    }

    /// The set and the version number the file was taken for; `None` for anything that is not a well-formed frontier file.
    pub fn decode(bytes: &[u8]) -> Option<(Self, u32)> {
        let be = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
        if bytes.get(..4)? != MAGIC || be(4)? != FORMAT {
            return None;
        }
        let version = be(8)?;
        let count = be(12)? as usize;
        if bytes.len() != 16 + count.checked_mul(136)? {
            return None;
        }
        let mut regions = BTreeMap::new();
        for r in 0..count {
            let at = 16 + r * 136;
            let (rx, rz) = (be(at)? as i32, be(at + 4)? as i32);
            let mut bits = Box::new([0u8; 128]);
            bits.copy_from_slice(&bytes[at + 8..at + 136]);
            regions.insert((rx, rz), bits);
        }
        Some((Self { regions }, version))
    }
}

/// `r.-1.2.mca` -> (-1, 2).
fn parse_region_name(name: &str) -> Option<(i32, i32)> {
    let rest = name.strip_prefix("r.")?.strip_suffix(".mca")?;
    let (x, z) = rest.split_once('.')?;
    Some((x.parse().ok()?, z.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_contains_roundtrip_and_negative_coordinates() {
        let mut f = Frontier::new();
        assert!(f.is_empty() && !f.contains(0, 0));
        for &(x, z) in &[(0, 0), (31, 31), (-1, -1), (-32, 5), (100, -77)] {
            f.insert(x, z);
        }
        assert_eq!(f.chunk_count(), 5);
        assert!(f.contains(-1, -1) && f.contains(-32, 5) && f.contains(100, -77));
        assert!(!f.contains(-2, -1) && !f.contains(32, 0));
        let mut listed: Vec<_> = f.chunks().collect();
        listed.sort();
        assert_eq!(listed, vec![(-32, 5), (-1, -1), (0, 0), (31, 31), (100, -77)]);
        let (back, v) = Frontier::decode(&f.encode(7)).unwrap();
        assert_eq!((back, v), (f, 7));
    }

    #[test]
    fn decode_rejects_damage() {
        let mut f = Frontier::new();
        f.insert(3, 4);
        let good = f.encode(1);
        assert!(Frontier::decode(&good).is_some());
        assert!(Frontier::decode(&good[..good.len() - 1]).is_none());
        assert!(Frontier::decode(b"nope").is_none());
        let mut bad = good.clone();
        bad[0] = b'X';
        assert!(Frontier::decode(&bad).is_none());
        assert!(Frontier::decode(&[]).is_none());
    }

    #[test]
    fn may_touch_is_a_region_level_test() {
        let mut f = Frontier::new();
        assert!(!f.may_touch(0, 0, 10, 10));
        f.insert(40, 40);
        assert!(!f.may_touch(0, 0, 31, 31));
        assert!(f.may_touch(30, 30, 33, 33));
    }

    #[test]
    fn region_names_parse() {
        assert_eq!(parse_region_name("r.-1.2.mca"), Some((-1, 2)));
        assert_eq!(parse_region_name("r.0.0.mca.tmp"), None);
        assert_eq!(parse_region_name("level.dat"), None);
    }
}
