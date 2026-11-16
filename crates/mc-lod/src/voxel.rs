//! The voxel and the block classification the mip rule needs.

/// "No data here": air under the open sky with the reserved biome 255 that no real voxel has (a chunk's biomes are 0..=254; `ChunkSnapshot::take` maps 255 to
/// plains). What a part of a section that holds no data (an absent child of a mip, a chunk quarter not read yet, the air of a seed section) is filled with:
/// a mip keeps the base's seed block where its children say this, and the seed fills it. The mesher already reads a section that is not there as open sky
/// (`mesh.rs` `OPEN_LIGHT`); a stored section used to hold plain 0 there (air with light 0), so the faces beside it came out black. Light does not make a
/// section non-empty ([`is_air`] looks at the state). Real air over an ocean column (biome 0) is [`KNOWN_AIR`], not this (LOD data audit M3).
pub const OPEN_AIR: Voxel = pack(0, NO_DATA_BIOME, 0xF0);

/// The biome of [`OPEN_AIR`]: no real column has it.
pub const NO_DATA_BIOME: u8 = 255;

/// Air that real chunks reported (a row of a real chunk without a block, a drained ocean): "known empty", distinct from [`OPEN_AIR`] "no data", so a parent mip
/// and the seed fill stop putting distant terrain where the real world has none (LOD data audit H1). Light 15 sky, biome 0.
pub const KNOWN_AIR: Voxel = pack(0, 0, 0xF0);

/// One LOD voxel: bits 0..16 `state` (block id << 4 | meta), 16..24 `biome`, 24..32 `light` (sky << 4 | block).
/// Air is `state == 0`; an air voxel may still carry light and biome.
pub type Voxel = u32;

#[inline]
pub const fn pack(state: u16, biome: u8, light: u8) -> Voxel {
    state as u32 | (biome as u32) << 16 | (light as u32) << 24
}
/// State bits only (block id << 4 | meta).
#[inline]
pub const fn state(v: Voxel) -> u16 {
    v as u16
}
#[inline]
pub const fn block_id(v: Voxel) -> u16 {
    (v as u16) >> 4
}
#[inline]
pub const fn meta(v: Voxel) -> u8 {
    (v & 15) as u8
}
#[inline]
pub const fn biome(v: Voxel) -> u8 {
    (v >> 16) as u8
}
#[inline]
pub const fn light(v: Voxel) -> u8 {
    (v >> 24) as u8
}
#[inline]
pub const fn sky_light(v: Voxel) -> u8 {
    (v >> 28) as u8
}
#[inline]
pub const fn block_light(v: Voxel) -> u8 {
    ((v >> 24) & 15) as u8
}
#[inline]
pub const fn is_air(v: Voxel) -> bool {
    v as u16 == 0
}
#[inline]
pub const fn with_light(v: Voxel, sky: u8, block: u8) -> Voxel {
    (v & 0x00FF_FFFF) | ((sky & 15) as u32) << 28 | ((block & 15) as u32) << 24
}

/// Index of a voxel inside a section: y-major, then z, then x.
#[inline]
pub const fn index(x: usize, y: usize, z: usize) -> usize {
    (y << 10) | (z << 5) | x
}

/// How a block looks from far away. Ordered by mip priority (`Opaque` wins a group).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Class {
    Air = 0,
    /// Tall grass, flowers, saplings: dropped from level 1 up.
    Plant = 1,
    /// Glass, leaves, ice, water.
    Translucent = 2,
    Opaque = 3,
}

/// Per block id (0..4096): its [`Class`] and whether it is water. Filled by the voxelizer (L2) from the block registry; tests fill it by hand.
#[derive(Clone)]
pub struct ClassTable {
    cells: Box<[u8; 4096]>,
}

impl Default for ClassTable {
    fn default() -> Self {
        Self::new()
    }
}

const WATER_BIT: u8 = 4;
/// LK-3: the block is leaves (the mip keeps a fill quartile for them, the mesher a depth).
const LEAVES_BIT: u8 = 8;
/// LK-6: the block is a plant drawn as crossed squares (render types 1 and 6): at level 0 the mesher gives it two cards.
const CARD_BIT: u8 = 16;

impl ClassTable {
    /// Every id is air until set.
    pub fn new() -> Self {
        ClassTable { cells: Box::new([0; 4096]) }
    }
    pub fn from_fn(mut f: impl FnMut(u16) -> (Class, bool)) -> Self {
        let mut t = Self::new();
        for id in 0..4096u16 {
            let (c, w) = f(id);
            t.set(id, c, w);
        }
        t
    }
    pub fn set(&mut self, id: u16, class: Class, water: bool) {
        self.cells[(id & 4095) as usize] = class as u8 | if water { WATER_BIT } else { 0 };
    }
    /// LK-3: marks (or unmarks) a block id as leaves; call after [`ClassTable::set`] (which clears it).
    pub fn set_leaves(&mut self, id: u16, leaves: bool) {
        let c = &mut self.cells[(id & 4095) as usize];
        *c = (*c & !LEAVES_BIT) | if leaves { LEAVES_BIT } else { 0 };
    }
    /// LK-6: marks (or unmarks) a block id as a crossed-squares plant; call after [`ClassTable::set`] (which clears it).
    pub fn set_card(&mut self, id: u16, card: bool) {
        let c = &mut self.cells[(id & 4095) as usize];
        *c = (*c & !CARD_BIT) | if card { CARD_BIT } else { 0 };
    }
    /// LK-6: whether the voxel is a plant the mesher draws as two crossed cards (level 0).
    #[inline]
    pub fn is_card(&self, v: Voxel) -> bool {
        self.cell(v) & CARD_BIT != 0
    }
    #[inline]
    fn cell(&self, v: Voxel) -> u8 {
        if is_air(v) {
            0
        } else {
            self.cells[(block_id(v) & 4095) as usize]
        }
    }
    #[inline]
    pub fn class(&self, v: Voxel) -> Class {
        match self.cell(v) & 3 {
            0 => Class::Air,
            1 => Class::Plant,
            2 => Class::Translucent,
            _ => Class::Opaque,
        }
    }
    #[inline]
    pub fn is_water(&self, v: Voxel) -> bool {
        self.cell(v) & WATER_BIT != 0
    }
    /// LK-3: whether the voxel is a leaf block.
    #[inline]
    pub fn is_leaves(&self, v: Voxel) -> bool {
        self.cell(v) & LEAVES_BIT != 0
    }
    #[inline]
    pub fn is_opaque(&self, v: Voxel) -> bool {
        self.cell(v) & 3 == Class::Opaque as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_round_trip() {
        let v = pack(0x1234, 0xAB, 0xCD);
        assert_eq!(state(v), 0x1234);
        assert_eq!(block_id(v), 0x123);
        assert_eq!(meta(v), 4);
        assert_eq!(biome(v), 0xAB);
        assert_eq!(light(v), 0xCD);
        assert_eq!(sky_light(v), 0xC);
        assert_eq!(block_light(v), 0xD);
        assert_eq!(with_light(v, 3, 9), pack(0x1234, 0xAB, 0x39));
        assert!(is_air(pack(0, 7, 0xFF)));
        assert!(!is_air(pack(16, 0, 0)));
    }

    #[test]
    fn index_covers_the_section_once() {
        assert_eq!(index(0, 0, 0), 0);
        assert_eq!(index(31, 31, 31), crate::SECTION_VOLUME - 1);
        assert_eq!(index(1, 0, 0), 1);
        assert_eq!(index(0, 0, 1), 32);
        assert_eq!(index(0, 1, 0), 1024);
    }

    #[test]
    fn class_table_lookup() {
        let mut t = ClassTable::new();
        t.set(1, Class::Opaque, false);
        t.set(9, Class::Translucent, true);
        t.set(31, Class::Plant, false);
        assert_eq!(t.class(pack(1 << 4, 0, 0)), Class::Opaque);
        assert_eq!(t.class(pack((9 << 4) | 3, 0, 0)), Class::Translucent);
        assert!(t.is_water(pack(9 << 4, 0, 0)));
        assert!(!t.is_water(pack(1 << 4, 0, 0)));
        assert_eq!(t.class(0), Class::Air);
        assert_eq!(t.class(pack(31 << 4, 0, 0)), Class::Plant);
        assert!(t.is_opaque(pack(1 << 4, 5, 5)));
        t.set_card(31, true);
        assert!(t.is_card(pack(31 << 4, 0, 0)) && !t.is_card(pack(1 << 4, 0, 0)) && !t.is_card(0));
        t.set(31, Class::Plant, false);
        assert!(!t.is_card(pack(31 << 4, 0, 0)), "set clears the card bit");
    }
}
