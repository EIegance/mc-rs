//! Vertical biomes (world gen project, WG-E1; `docs/extensions/worldgen/PLAN.md` section 4): the 3D biome cells of a chunk and the band rules that
//! make them.
//!
//! The 2D column biome (`Chunk::biomes`) stays what it is. On top of it a chunk may hold **cells**: per 16-block section a 64-entry palette
//! (4x4x4 cells of 4 blocks) that names a *band biome* where the cell differs from the column biome. A section whose cells are all the column's
//! has no entry, a chunk with no entry has no `BiomeCells` at all (every vanilla chunk). `World::biome_at(x, y, z)` reads them and falls back to the
//! column biome.
//!
//! [`evaluate`] is a pure function of the config's rules, the column biomes and the terrain surface heights, so it is the same wherever a chunk is
//! made (the game, the performance layer's workers, the studio's preview).

use std::collections::BTreeMap;

use crate::gen_config::GenConfig;
use crate::nbt::{Nbt, NbtCompound, NbtList};

/// "this cell is the column's biome" in a section's palette.
pub const NO_CELL: u8 = 255;
/// The key of the cells in a chunk record (the format v2 side data; a record without it has no cells).
pub const CELLS_KEY: &str = "MCRS.Biomes3D";
/// The lowest block row the rules are evaluated for (the deepest world bottom, `WorldBounds`).
pub const LOWEST_Y: i32 = -128;

/// The 3D biome cells of one chunk: section index (signed, `y >> 4`) -> 64 cell ids (`NO_CELL` = the column biome).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BiomeCells {
    sections: BTreeMap<i32, Box<[u8; 64]>>,
}

/// The palette index of the cell holding the local block (x, y, z): `(y & 15) / 4 << 4 | (z & 15) / 4 << 2 | (x & 15) / 4`.
#[inline]
pub fn cell_index(lx: i32, y: i32, lz: i32) -> usize {
    ((((y & 15) >> 2) << 4) | (((lz & 15) >> 2) << 2) | ((lx & 15) >> 2)) as usize
}

impl BiomeCells {
    pub fn new() -> Self {
        Self::default()
    }

    /// The band biome id of the cell holding the local block (`lx`, `y`, `lz`), if it has one.
    #[inline]
    pub fn get(&self, lx: i32, y: i32, lz: i32) -> Option<u8> {
        let id = self.sections.get(&(y >> 4))?[cell_index(lx, y, lz)];
        (id != NO_CELL).then_some(id)
    }

    /// Give the cell holding the local block a band biome (`NO_CELL` clears it; a section that becomes all `NO_CELL` is dropped).
    pub fn set(&mut self, lx: i32, y: i32, lz: i32, id: u8) {
        let sy = y >> 4;
        let i = cell_index(lx, y, lz);
        if id == NO_CELL {
            if let Some(s) = self.sections.get_mut(&sy) {
                s[i] = NO_CELL;
                if s.iter().all(|&c| c == NO_CELL) {
                    self.sections.remove(&sy);
                }
            }
            return;
        }
        self.sections.entry(sy).or_insert_with(|| Box::new([NO_CELL; 64]))[i] = id;
    }

    /// Replace the palette of section `sy` (a client takes the server's `MCRS|Biomes` cells); a palette of only `NO_CELL` removes the section.
    pub fn insert_section(&mut self, sy: i32, cells: [u8; 64]) {
        if cells.iter().all(|&c| c == NO_CELL) {
            self.sections.remove(&sy);
        } else {
            self.sections.insert(sy, Box::new(cells));
        }
    }

    /// Whether section `sy` holds any cell.
    #[inline]
    pub fn has_section(&self, sy: i32) -> bool {
        self.sections.contains_key(&sy)
    }

    /// No cell names a band biome.
    pub fn is_empty(&self) -> bool {
        self.sections.is_empty()
    }

    /// The sections that hold cells, with their palettes, lowest first.
    pub fn sections(&self) -> impl Iterator<Item = (i32, &[u8; 64])> {
        self.sections.iter().map(|(&sy, s)| (sy, &**s))
    }

    /// How many cells name a band biome.
    pub fn cell_count(&self) -> usize {
        self.sections.values().map(|s| s.iter().filter(|&&c| c != NO_CELL).count()).sum()
    }

    /// Drop the sections outside `min_y..max_y` (a world's bounds): a column evaluated for the deepest world is cut to the world it lives in.
    pub fn retain_bounds(&mut self, min_y: i32, max_y: i32) {
        self.sections.retain(|&sy, _| sy * 16 >= min_y && sy * 16 < max_y);
    }

    /// The saved form: a list of `{Y: section index, Cells: 64 bytes}`, lowest section first.
    pub fn to_nbt(&self) -> NbtList {
        let mut list = NbtList::new();
        for (sy, s) in &self.sections {
            let mut c = NbtCompound::new();
            c.put("Y", Nbt::Int(*sy));
            c.put("Cells", Nbt::ByteArray(s.to_vec()));
            list.add(Nbt::Compound(c));
        }
        list
    }

    /// Read the saved form. A malformed entry is skipped (a chunk must never fail to load over its biome cells; the cell then reads as the
    /// column's biome). `None` when nothing usable is stored.
    pub fn from_nbt(list: &NbtList) -> Option<Self> {
        let mut out = Self::new();
        for e in &list.elements {
            let Nbt::Compound(c) = e else { continue };
            let (Some(sy), Some(Nbt::ByteArray(cells))) = (c.get_int("Y"), c.get("Cells")) else { continue };
            let Ok(cells) = <[u8; 64]>::try_from(cells.as_slice()) else { continue };
            if cells.iter().any(|&c| c != NO_CELL) {
                out.sections.insert(sy, Box::new(cells));
            }
        }
        (!out.is_empty()).then_some(out)
    }
}

/// The terrain surface of every column of a raw chunk (`x | z << 4`): one over the highest non-air block, 0 for an empty column. `blocks` is the
/// raw layout `(x * 16 + z) * height + y`.
pub fn surface_heights(blocks: &[u8]) -> [i32; 256] {
    let height = blocks.len() / 256;
    let mut out = [0i32; 256];
    for x in 0..16 {
        for z in 0..16 {
            let col = &blocks[(x * 16 + z) * height..][..height];
            out[x | z << 4] = crate::chunk::last_nonzero(col).map_or(0, |p| p as i32 + 1);
        }
    }
    out
}

/// Evaluate the config's band rules for a chunk: every 4x4x4 cell from [`LOWEST_Y`] up to `top` gets the band biome of the first rule that matches
/// it, judged by the column biome and the terrain surface of the cell's centre column (the second block of the cell's 4x4, index 2).
/// `columns` are the column biome ids and `surface` the terrain heights, both indexed `x | z << 4`. `None` when no cell is in a band
/// (always, for a config without rules).
pub fn evaluate(cfg: &GenConfig, columns: &[u8; 256], surface: &[i32; 256], top: i32) -> Option<BiomeCells> {
    if cfg.bands.is_empty() {
        return None;
    }
    let rules: Vec<(&mc_worldgen_config::BandRule, u8)> =
        cfg.bands.iter().filter_map(|r| cfg.band_biome_named(&r.biome).map(|b| (r, b.id as u8))).collect();
    if rules.is_empty() {
        return None;
    }
    let mut cells = BiomeCells::new();
    let top = top.max(16);
    for cell_y in (LOWEST_Y / 4)..=((top - 1) >> 2) {
        let bottom = cell_y * 4;
        for cz in 0..4i32 {
            for cx in 0..4i32 {
                let col = ((cz * 4 + 2) << 4 | (cx * 4 + 2)) as usize;
                let (biome, surf) = (columns[col] as i32, surface[col]);
                if let Some(&(_, id)) = rules.iter().find(|(r, _)| r.matches(bottom, biome, surf)) {
                    cells.set(cx * 4, bottom, cz * 4, id);
                }
            }
        }
    }
    (!cells.is_empty()).then_some(cells)
}
