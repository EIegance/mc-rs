//! A section: 32^3 voxels of one level, plus what the store, the client cache and the mesher need to know about it.

use crate::key::SectionKey;
use crate::voxel::{self, ClassTable, Voxel};
use crate::SECTION_VOLUME;

/// Where a section's data came from (PLAN section 3).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Source {
    /// Voxelized from real chunks (the save, or chunks the client holds).
    Real = 0,
    /// Computed from the seed (never from a chunk).
    Seed = 1,
    /// A mip over children of both sources.
    Mixed = 2,
}

impl Source {
    pub fn from_bits(b: u8) -> Option<Source> {
        match b {
            0 => Some(Source::Real),
            1 => Some(Source::Seed),
            2 => Some(Source::Mixed),
            _ => None,
        }
    }
    /// The source of a mip over children of these sources (`None` children are empty and do not count).
    pub fn combine(a: Option<Source>, b: Option<Source>) -> Option<Source> {
        match (a, b) {
            (None, x) | (x, None) => x,
            (Some(x), Some(y)) if x == y => Some(x),
            _ => Some(Source::Mixed),
        }
    }
}

/// The edge faces, bit order of [`Section::edges`].
pub const FACE_NEG_X: u8 = 1;
pub const FACE_POS_X: u8 = 2;
pub const FACE_NEG_Y: u8 = 4;
pub const FACE_POS_Y: u8 = 8;
pub const FACE_NEG_Z: u8 = 16;
pub const FACE_POS_Z: u8 = 32;

/// What the store's index (and the client's "have version" list) knows about a section without its voxels.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SectionMeta {
    pub source: Source,
    /// Seed: the generator config + LOD engine version; Real: the save time (seconds).
    pub stamp: u32,
    /// Hash of the content ([`content_hash`]); changes when any voxel changes.
    pub version: u32,
    pub edges: u8,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Voxels {
    /// Every voxel the same (all air, all stone, ...): no allocation.
    Uniform(Voxel),
    Dense(Box<[Voxel]>),
}

#[derive(Clone, Debug)]
pub struct Section {
    pub key: SectionKey,
    pub source: Source,
    pub stamp: u32,
    version: u32,
    edges: u8,
    voxels: Voxels,
}

/// Stable 32-bit hash of the voxels (FNV-1a over the words, folded). The same content gives the same value on every platform and build.
pub fn content_hash(v: &Voxels) -> u32 {
    const PRIME: u64 = 0x0000_0100_0000_01B3;
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    match v {
        Voxels::Uniform(x) => {
            for _ in 0..SECTION_VOLUME {
                h = (h ^ *x as u64).wrapping_mul(PRIME);
            }
        }
        Voxels::Dense(d) => {
            for &x in d.iter() {
                h = (h ^ x as u64).wrapping_mul(PRIME);
            }
        }
    }
    (h ^ (h >> 32)) as u32
}

impl Section {
    /// An all-air section that holds no data ([`Section::is_no_data`]).
    pub fn empty(key: SectionKey, source: Source, stamp: u32) -> Section {
        let v = Voxels::Uniform(0);
        Section { key, source, stamp, version: content_hash(&v), edges: 0, voxels: v }
    }

    /// From a full voxel array (`SECTION_VOLUME` entries, [`voxel::index`] order). Normalises to uniform when possible and computes the
    /// version and edge mask.
    pub fn from_voxels(key: SectionKey, source: Source, stamp: u32, voxels: Vec<Voxel>, table: &ClassTable) -> Section {
        assert_eq!(voxels.len(), SECTION_VOLUME, "a section has {SECTION_VOLUME} voxels");
        let mut s = Section { key, source, stamp, version: 0, edges: 0, voxels: Voxels::Dense(voxels.into_boxed_slice()) };
        s.refresh(table);
        s
    }

    /// The same content under another key (a mip that keeps what its base held).
    pub(crate) fn from_parts_copy(key: SectionKey, from: &Section) -> Section {
        Section { key, source: from.source, stamp: from.stamp, version: from.version, edges: from.edges, voxels: from.voxels.clone() }
    }

    /// Rebuilds from decoded parts without recomputing (codec only).
    pub(crate) fn from_parts(key: SectionKey, meta: SectionMeta, voxels: Voxels) -> Section {
        Section { key, source: meta.source, stamp: meta.stamp, version: meta.version, edges: meta.edges, voxels }
    }

    pub fn meta(&self) -> SectionMeta {
        SectionMeta { source: self.source, stamp: self.stamp, version: self.version, edges: self.edges }
    }
    pub fn version(&self) -> u32 {
        self.version
    }
    /// Bit mask of the faces whose whole 32x32 layer is opaque ([`FACE_NEG_X`] ...): a neighbour need not draw towards them.
    pub fn edges(&self) -> u8 {
        self.edges
    }
    pub fn voxels(&self) -> &Voxels {
        &self.voxels
    }

    #[inline]
    pub fn get(&self, x: usize, y: usize, z: usize) -> Voxel {
        self.get_index(voxel::index(x, y, z))
    }
    #[inline]
    pub fn get_index(&self, i: usize) -> Voxel {
        match &self.voxels {
            Voxels::Uniform(v) => *v,
            Voxels::Dense(d) => d[i],
        }
    }
    /// Writes one voxel. The version and edges are stale until [`Self::refresh`].
    pub fn set(&mut self, x: usize, y: usize, z: usize, v: Voxel) {
        let i = voxel::index(x, y, z);
        if let Voxels::Uniform(u) = self.voxels {
            if u == v {
                return;
            }
            self.voxels = Voxels::Dense(vec![u; SECTION_VOLUME].into_boxed_slice());
        }
        if let Voxels::Dense(d) = &mut self.voxels {
            d[i] = v;
        }
    }

    /// True when no voxel has a block (light and biome of air do not count): such a section is not stored.
    pub fn is_all_air(&self) -> bool {
        match &self.voxels {
            Voxels::Uniform(v) => voxel::is_air(*v),
            Voxels::Dense(d) => d.iter().all(|&v| voxel::is_air(v)),
        }
    }

    /// True when the section tells nothing: no block and no voxel that real data wrote (a voxel other than [`voxel::OPEN_AIR`] "no data" and the plain 0 of
    /// [`Section::empty`]). Such a section is not stored (empty sections do not exist); an all-air section that holds known air ([`voxel::KNOWN_AIR`] from a
    /// chunk row without a block) IS stored, so the mips above and the seed fill know the real world is empty there (LOD data audit H1).
    pub fn is_no_data(&self) -> bool {
        let unknown = |v: Voxel| v == voxel::OPEN_AIR || v == 0;
        match &self.voxels {
            Voxels::Uniform(v) => unknown(*v),
            Voxels::Dense(d) => d.iter().all(|&v| unknown(v)),
        }
    }

    /// Normalises to `Uniform` when every voxel is equal, then recomputes the version and the edge mask. Call after [`Self::set`].
    pub fn refresh(&mut self, table: &ClassTable) {
        if let Voxels::Dense(d) = &self.voxels {
            let first = d[0];
            if d.iter().all(|&v| v == first) {
                self.voxels = Voxels::Uniform(first);
            }
        }
        self.version = content_hash(&self.voxels);
        self.edges = self.compute_edges(table);
    }

    fn compute_edges(&self, table: &ClassTable) -> u8 {
        if let Voxels::Uniform(v) = &self.voxels {
            return if table.is_opaque(*v) { 0x3F } else { 0 };
        }
        let mut m = 0u8;
        let all = |f: &dyn Fn(usize, usize) -> (usize, usize, usize)| (0..32).all(|a| (0..32).all(|b| {
            let (x, y, z) = f(a, b);
            table.is_opaque(self.get(x, y, z))
        }));
        if all(&|a, b| (0, a, b)) {
            m |= FACE_NEG_X;
        }
        if all(&|a, b| (31, a, b)) {
            m |= FACE_POS_X;
        }
        if all(&|a, b| (a, 0, b)) {
            m |= FACE_NEG_Y;
        }
        if all(&|a, b| (a, 31, b)) {
            m |= FACE_POS_Y;
        }
        if all(&|a, b| (a, b, 0)) {
            m |= FACE_NEG_Z;
        }
        if all(&|a, b| (a, b, 31)) {
            m |= FACE_POS_Z;
        }
        m
    }

    /// Same key, voxels, source and stamp (the version is a function of the voxels).
    pub fn same_content(&self, o: &Section) -> bool {
        self.key == o.key && self.source == o.source && self.stamp == o.stamp && self.to_dense() == o.to_dense()
    }

    /// All voxels as a vector (test and mesher convenience; allocates).
    pub fn to_dense(&self) -> Vec<Voxel> {
        match &self.voxels {
            Voxels::Uniform(v) => vec![*v; SECTION_VOLUME],
            Voxels::Dense(d) => d.to_vec(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel::pack;

    use crate::testutil::table;
    fn stone() -> Voxel {
        pack(1 << 4, 1, 0)
    }

    #[test]
    fn uniform_sections_stay_uniform_and_hash_alike() {
        let t = table();
        let k = SectionKey::new(0, 0, 0, 0, 0);
        let a = Section::from_voxels(k, Source::Real, 5, vec![stone(); SECTION_VOLUME], &t);
        assert!(matches!(a.voxels(), Voxels::Uniform(_)));
        assert_eq!(a.edges(), 0x3F);
        let mut b = Section::empty(k, Source::Real, 5);
        for x in 0..32 {
            for y in 0..32 {
                for z in 0..32 {
                    b.set(x, y, z, stone());
                }
            }
        }
        b.refresh(&t);
        assert!(matches!(b.voxels(), Voxels::Uniform(_)), "refresh normalises a dense section of one value");
        assert_eq!(a.version(), b.version());
        assert!(a.same_content(&b));
    }

    #[test]
    fn version_changes_with_any_voxel() {
        let t = table();
        let mut s = Section::empty(SectionKey::new(0, 0, 0, 0, 0), Source::Real, 0);
        let v0 = s.version();
        assert!(s.is_all_air());
        s.set(3, 4, 5, stone());
        s.refresh(&t);
        let v1 = s.version();
        assert_ne!(v0, v1);
        assert!(!s.is_all_air());
        s.set(3, 4, 5, 0);
        s.refresh(&t);
        assert_eq!(s.version(), v0, "back to the same content, the same version");
        // light alone changes the version
        s.set(0, 0, 0, pack(0, 0, 0xF0));
        s.refresh(&t);
        assert_ne!(s.version(), v0);
        assert!(s.is_all_air(), "light of air does not make a section non-empty");
    }

    #[test]
    fn version_hash_is_stable() {
        // pins the hash function: a change would invalidate every client cache
        let mut z: u64 = 0xCBF2_9CE4_8422_2325;
        for _ in 0..SECTION_VOLUME {
            z = z.wrapping_mul(0x0000_0100_0000_01B3);
        }
        assert_eq!(content_hash(&Voxels::Uniform(0)), (z ^ (z >> 32)) as u32);
        assert_eq!(content_hash(&Voxels::Uniform(7)), content_hash(&Voxels::Dense(vec![7u32; SECTION_VOLUME].into_boxed_slice())));
        let mut d = vec![0u32; SECTION_VOLUME];
        d[0] = 1;
        let a = content_hash(&Voxels::Dense(d.clone().into_boxed_slice()));
        let b = content_hash(&Voxels::Dense(d.into_boxed_slice()));
        assert_eq!(a, b);
        // reference computation written out
        let mut h: u64 = 0xCBF2_9CE4_8422_2325;
        for i in 0..SECTION_VOLUME {
            h = (h ^ (i == 0) as u64).wrapping_mul(0x0000_0100_0000_01B3);
        }
        assert_eq!(a, (h ^ (h >> 32)) as u32);
    }

    #[test]
    fn edges_follow_the_boundary_layers() {
        let t = table();
        let mut s = Section::empty(SectionKey::new(0, 0, 0, 0, 0), Source::Real, 0);
        // fill the bottom layer (y = 0) with stone
        for x in 0..32 {
            for z in 0..32 {
                s.set(x, 0, z, stone());
            }
        }
        s.refresh(&t);
        assert_eq!(s.edges(), FACE_NEG_Y);
        // a hole in it clears the bit
        s.set(7, 0, 7, 0);
        s.refresh(&t);
        assert_eq!(s.edges(), 0);
        // the -x wall
        let mut w = Section::empty(SectionKey::new(0, 0, 0, 0, 0), Source::Real, 0);
        for y in 0..32 {
            for z in 0..32 {
                w.set(0, y, z, stone());
            }
        }
        w.refresh(&t);
        assert_eq!(w.edges(), FACE_NEG_X);
    }

    #[test]
    fn source_combine() {
        use Source::*;
        assert_eq!(Source::combine(None, None), None);
        assert_eq!(Source::combine(Some(Real), None), Some(Real));
        assert_eq!(Source::combine(Some(Real), Some(Real)), Some(Real));
        assert_eq!(Source::combine(Some(Real), Some(Seed)), Some(Mixed));
        assert_eq!(Source::combine(Some(Mixed), Some(Seed)), Some(Mixed));
        assert_eq!(Source::from_bits(1), Some(Seed));
        assert_eq!(Source::from_bits(3), None);
    }
}
