//! Section keys and the store's region ids.
//!
//! Key layout (a `u64`): bits 0..24 x, 24..48 z, 48..57 y (all signed), 57..60 level, 60..64 dimension (signed, -8..=7).
//! A section at level L covers `32 << L` blocks a side; x / y / z are section coordinates at that level.

use crate::MAX_LEVEL;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SectionKey(u64);

impl std::fmt::Debug for SectionKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "L{}[d{} {},{},{}]", self.level(), self.dim(), self.x(), self.y(), self.z())
    }
}

#[inline]
fn sext(v: u64, bits: u32) -> i32 {
    ((v << (64 - bits)) as i64 >> (64 - bits)) as i32
}

impl SectionKey {
    /// Coordinates outside the packed ranges (x, z: +-8.3M; y: -256..255; level 0..=7; dim -8..=7) wrap; callers stay in the world bounds.
    pub fn new(dim: i8, level: u8, x: i32, y: i32, z: i32) -> Self {
        debug_assert!(level <= MAX_LEVEL && (-8..=7).contains(&dim));
        debug_assert!((-(1 << 23)..(1 << 23)).contains(&x) && (-(1 << 23)..(1 << 23)).contains(&z) && (-256..256).contains(&y));
        SectionKey(
            (x as u64 & 0xFF_FFFF)
                | (z as u64 & 0xFF_FFFF) << 24
                | (y as u64 & 0x1FF) << 48
                | (level as u64 & 7) << 57
                | (dim as u64 & 15) << 60,
        )
    }
    #[inline]
    pub const fn raw(self) -> u64 {
        self.0
    }
    #[inline]
    pub const fn from_raw(raw: u64) -> Self {
        SectionKey(raw)
    }
    #[inline]
    pub fn x(self) -> i32 {
        sext(self.0, 24)
    }
    #[inline]
    pub fn z(self) -> i32 {
        sext(self.0 >> 24, 24)
    }
    #[inline]
    pub fn y(self) -> i32 {
        sext(self.0 >> 48, 9)
    }
    #[inline]
    pub fn level(self) -> u8 {
        ((self.0 >> 57) & 7) as u8
    }
    #[inline]
    pub fn dim(self) -> i8 {
        sext(self.0 >> 60, 4) as i8
    }

    /// Blocks along one edge of this section.
    #[inline]
    pub fn block_size(self) -> i64 {
        32i64 << self.level()
    }
    /// World block coordinates of the section's minimum corner.
    pub fn origin(self) -> [i64; 3] {
        let s = self.block_size();
        [self.x() as i64 * s, self.y() as i64 * s, self.z() as i64 * s]
    }
    /// The section at `level` holding the world block (bx, by, bz).
    pub fn from_block(dim: i8, level: u8, bx: i64, by: i64, bz: i64) -> Self {
        let sh = 5 + level as u32;
        Self::new(dim, level, (bx >> sh) as i32, (by >> sh) as i32, (bz >> sh) as i32)
    }

    /// The section one level up that contains this one (`None` at the top level a key can carry).
    pub fn parent(self) -> Option<Self> {
        if self.level() >= MAX_LEVEL {
            return None;
        }
        Some(Self::new(self.dim(), self.level() + 1, self.x() >> 1, self.y() >> 1, self.z() >> 1))
    }
    /// Which of the parent's eight children this is: bit 0 x, bit 1 z, bit 2 y.
    pub fn child_index(self) -> usize {
        ((self.x() & 1) | (self.z() & 1) << 1 | (self.y() & 1) << 2) as usize
    }
    /// Child `i` (see [`Self::child_index`]) one level down. Panics at level 0.
    pub fn child(self, i: usize) -> Self {
        assert!(self.level() > 0, "level 0 has no children");
        let (dx, dz, dy) = ((i & 1) as i32, ((i >> 1) & 1) as i32, ((i >> 2) & 1) as i32);
        Self::new(self.dim(), self.level() - 1, self.x() * 2 + dx, self.y() * 2 + dy, self.z() * 2 + dz)
    }

    /// The region file this section lives in. A region is 512 x 512 blocks (32x32 chunks); levels above 4 cover several, the section
    /// belongs to the region of its minimum corner.
    pub fn region(self) -> RegionId {
        let l = self.level() as u32;
        let (rx, rz) = if l <= 4 { (self.x() >> (4 - l), self.z() >> (4 - l)) } else { (self.x() << (l - 4), self.z() << (l - 4)) };
        RegionId { dim: self.dim(), x: rx, z: rz }
    }
}

/// One store file: `d<dim>/r.<x>.<z>.lod`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct RegionId {
    pub dim: i8,
    pub x: i32,
    pub z: i32,
}

impl RegionId {
    pub fn rel_path(self) -> String {
        format!("d{}/r.{}.{}.lod", self.dim, self.x, self.z)
    }
    pub fn parse(dim_dir: &str, file: &str) -> Option<Self> {
        let dim: i8 = dim_dir.strip_prefix('d')?.parse().ok()?;
        let mut it = file.split('.');
        if it.next()? != "r" {
            return None;
        }
        let x: i32 = it.next()?.parse().ok()?;
        let z: i32 = it.next()?.parse().ok()?;
        if it.next()? != "lod" || it.next().is_some() {
            return None;
        }
        Some(RegionId { dim, x, z })
    }
}

/// `<game dir>/lodcache/<server uid>/<world uid>`: the client cache root of one world of one server (PLAN section 3).
pub fn client_cache_dir(game_dir: &std::path::Path, server_uid: &str, world_uid: &str) -> std::path::PathBuf {
    let clean = |s: &str| -> String { s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' { c } else { '_' }).collect() };
    game_dir.join("lodcache").join(clean(server_uid)).join(clean(world_uid))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_round_trip_incl_negatives() {
        for &(d, l, x, y, z) in &[(0i8, 0u8, 0, 0, 0), (-1, 3, -5, -4, 7), (1, 7, 8_000_000, 255, -8_000_000), (-8, 5, -1, -256, -1), (7, 0, 123, 17, -999)] {
            let k = SectionKey::new(d, l, x, y, z);
            assert_eq!((k.dim(), k.level(), k.x(), k.y(), k.z()), (d, l, x, y, z));
            assert_eq!(SectionKey::from_raw(k.raw()), k);
        }
    }

    #[test]
    fn keys_are_distinct() {
        let a = SectionKey::new(0, 0, 1, 2, 3);
        assert_ne!(a, SectionKey::new(0, 1, 1, 2, 3));
        assert_ne!(a, SectionKey::new(-1, 0, 1, 2, 3));
        assert_ne!(a, SectionKey::new(0, 0, 3, 2, 1));
    }

    #[test]
    fn parent_child_inverse() {
        for &(x, y, z) in &[(0, 0, 0), (-1, -1, -1), (5, 3, -7), (-6, 2, 9)] {
            let k = SectionKey::new(0, 2, x, y, z);
            let p = k.parent().unwrap();
            assert_eq!(p.level(), 3);
            assert_eq!(p.child(k.child_index()), k);
            // all eight children map back to the parent
            for i in 0..8 {
                assert_eq!(p.child(i).parent(), Some(p));
                assert_eq!(p.child(i).child_index(), i);
            }
        }
        assert_eq!(SectionKey::new(0, 7, 0, 0, 0).parent(), None);
    }

    #[test]
    fn origin_and_from_block() {
        let k = SectionKey::new(0, 2, -1, 0, 3);
        assert_eq!(k.block_size(), 128);
        assert_eq!(k.origin(), [-128, 0, 384]);
        assert_eq!(SectionKey::from_block(0, 2, -1, 5, 400), SectionKey::new(0, 2, -1, 0, 3));
        assert_eq!(SectionKey::from_block(0, 0, -1, -128, 0), SectionKey::new(0, 0, -1, -4, 0));
    }

    #[test]
    fn regions_by_level() {
        // L0: 16 sections a region side
        assert_eq!(SectionKey::new(0, 0, 15, 0, 0).region(), RegionId { dim: 0, x: 0, z: 0 });
        assert_eq!(SectionKey::new(0, 0, 16, 0, -1).region(), RegionId { dim: 0, x: 1, z: -1 });
        assert_eq!(SectionKey::new(0, 0, -1, 0, -16).region(), RegionId { dim: 0, x: -1, z: -1 });
        // L4: one section a region
        assert_eq!(SectionKey::new(0, 4, -2, 0, 3).region(), RegionId { dim: 0, x: -2, z: 3 });
        // L5: minimum corner
        assert_eq!(SectionKey::new(-1, 5, -1, 0, 2).region(), RegionId { dim: -1, x: -2, z: 4 });
        // a parent's region holds its children's corner: consistent with the world position
        let k = SectionKey::new(0, 1, 9, 0, -9);
        let (o, r) = (k.origin(), k.region());
        assert_eq!((o[0].div_euclid(512) as i32, o[2].div_euclid(512) as i32), (r.x, r.z));
    }

    #[test]
    fn region_path_round_trip() {
        for r in [RegionId { dim: 0, x: 3, z: -4 }, RegionId { dim: -1, x: -1, z: 0 }] {
            let p = r.rel_path();
            let (d, f) = p.split_once('/').unwrap();
            assert_eq!(RegionId::parse(d, f), Some(r));
        }
        assert_eq!(RegionId::parse("d0", "r.1.2.tmp"), None);
        assert_eq!(RegionId::parse("x0", "r.1.2.lod"), None);
        assert_eq!(RegionId::parse("d0", "r.1.lod"), None);
    }

    #[test]
    fn cache_dir_is_sanitised() {
        let p = client_cache_dir(std::path::Path::new("g"), "my server:25565", "w/../1");
        assert!(p.ends_with("my_server_25565/w_.._1") || p.to_string_lossy().replace('\\', "/").ends_with("lodcache/my_server_25565/w_.._1"));
    }
}
