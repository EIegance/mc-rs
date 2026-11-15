//! MCEdit `.schematic` files (ST-4): the reader, the writer, the rotation / mirror of a schematic with the metadata tables of 1.6.4's
//! directional blocks, and the capture of a box of a world.
//!
//! The file is gzip-compressed NBT: `Width` / `Height` / `Length` (shorts), `Materials` ("Alpha"), `Blocks` (low 8 bits of the ids),
//! `AddBlocks` (optional, the high 4 bits, two per byte, the even index in the low nibble), `Data` (metadata) and the lists `TileEntities`
//! and `Entities`; the block at (x, y, z) is `(y * Length + z) * Width + x`. Block ids are 1.6.4's (0 to 173): a file with another id is read
//! (the ids are listed by [`Schematic::unknown_ids`]) and the caller decides whether to refuse or to turn them into air.
//!
//! Orientation: north is the low z index, east the high x index (the world's own axes). A quarter turn is clockwise seen from above
//! (north becomes east).

use std::collections::BTreeMap;
use std::io::Read;

use crate::nbt::{self, Nbt, NbtCompound, NbtList};
use mc_jvm::JString;

/// The most blocks a schematic may hold (16 M).
pub const MAX_VOLUME: usize = 16 << 20;
/// The most a gzip stream may inflate to.
pub const MAX_INFLATED: u64 = 96 << 20;

/// Why a file is not a usable schematic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SchematicError {
    /// Not gzip / NBT, or damaged.
    NotNbt(String),
    /// A required tag is missing or of the wrong type.
    Missing(&'static str),
    /// A size that cannot be right (zero, or too many blocks).
    Size(String),
    /// An array whose length does not fit the size.
    Inconsistent(String),
}

impl std::fmt::Display for SchematicError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SchematicError::NotNbt(m) => write!(f, "not a schematic file ({m})"),
            SchematicError::Missing(t) => write!(f, "not a schematic file: the tag {t} is missing or of the wrong type"),
            SchematicError::Size(m) => write!(f, "{m}"),
            SchematicError::Inconsistent(m) => write!(f, "damaged schematic: {m}"),
        }
    }
}

impl std::error::Error for SchematicError {}

/// A schematic: blocks and metadata in `(y * length + z) * width + x` order.
#[derive(Clone, Debug, Default)]
pub struct Schematic {
    pub width: usize,
    pub height: usize,
    pub length: usize,
    pub blocks: Vec<u16>,
    pub data: Vec<u8>,
    /// With `x`, `y`, `z` (ints, relative to the schematic) and the block entity's own tags.
    pub tile_entities: Vec<NbtCompound>,
    /// Kept for the writer; not placed (entities of a schematic are not supported yet).
    pub entities: Vec<NbtCompound>,
}

pub(crate) fn short(c: &NbtCompound, key: &'static str) -> Result<usize, SchematicError> {
    match c.get(key) {
        Some(Nbt::Short(v)) => Ok(*v as u16 as usize),
        Some(Nbt::Int(v)) if *v >= 0 => Ok(*v as usize),
        _ => Err(SchematicError::Missing(key)),
    }
}

pub(crate) fn byte_array<'a>(c: &'a NbtCompound, key: &'static str) -> Option<&'a Vec<u8>> {
    match c.get(key) {
        Some(Nbt::ByteArray(v)) => Some(v),
        _ => None,
    }
}

fn compounds(c: &NbtCompound, key: &str) -> Vec<NbtCompound> {
    c.get_list(key).map(|l| l.elements.iter().filter_map(|e| if let Nbt::Compound(t) = e { Some(t.clone()) } else { None }).collect()).unwrap_or_default()
}

impl Schematic {
    pub fn new(width: usize, height: usize, length: usize) -> Self {
        let n = width * height * length;
        Schematic { width, height, length, blocks: vec![0; n], data: vec![0; n], tile_entities: Vec::new(), entities: Vec::new() }
    }

    #[inline]
    pub fn index(&self, x: usize, y: usize, z: usize) -> usize {
        (y * self.length + z) * self.width + x
    }

    pub fn get(&self, x: usize, y: usize, z: usize) -> (u16, u8) {
        let i = self.index(x, y, z);
        (self.blocks[i], self.data[i])
    }

    pub fn set(&mut self, x: usize, y: usize, z: usize, id: u16, meta: u8) {
        let i = self.index(x, y, z);
        self.blocks[i] = id;
        self.data[i] = meta & 15;
    }

    pub fn volume(&self) -> usize {
        self.width * self.height * self.length
    }

    pub fn non_air(&self) -> usize {
        self.blocks.iter().filter(|&&b| b != 0).count()
    }

    /// Read a `.schematic` (gzip NBT, or plain NBT).
    pub fn read(bytes: &[u8]) -> Result<Schematic, SchematicError> {
        let raw = nbt_bytes(bytes)?;
        let root = nbt::read(&raw).map_err(|e| SchematicError::NotNbt(format!("{e:?}")))?;
        let c = &root.compound;
        let (width, height, length) = (short(c, "Width")?, short(c, "Height")?, short(c, "Length")?);
        let volume = width.checked_mul(height).and_then(|v| v.checked_mul(length)).unwrap_or(usize::MAX);
        if width == 0 || height == 0 || length == 0 {
            return Err(SchematicError::Size("the schematic is empty (a side is 0)".into()));
        }
        if volume > MAX_VOLUME {
            return Err(SchematicError::Size(format!("the schematic is {width} x {height} x {length}: more than {MAX_VOLUME} blocks")));
        }
        let low = byte_array(c, "Blocks").ok_or(SchematicError::Missing("Blocks"))?;
        if low.len() != volume {
            return Err(SchematicError::Inconsistent(format!("Blocks has {} entries, {width} x {height} x {length} = {volume}", low.len())));
        }
        let data = match byte_array(c, "Data") {
            Some(d) if d.len() == volume => d.iter().map(|b| b & 15).collect(),
            Some(d) => return Err(SchematicError::Inconsistent(format!("Data has {} entries, {volume} expected", d.len()))),
            None => vec![0; volume],
        };
        let mut blocks: Vec<u16> = low.iter().map(|&b| b as u16).collect();
        if let Some(add) = byte_array(c, "AddBlocks") {
            if add.len() < volume.div_ceil(2) {
                return Err(SchematicError::Inconsistent(format!("AddBlocks has {} entries, {} expected", add.len(), volume.div_ceil(2))));
            }
            for (i, b) in blocks.iter_mut().enumerate() {
                let nibble = if i & 1 == 0 { add[i >> 1] & 0x0F } else { add[i >> 1] >> 4 };
                *b |= (nibble as u16) << 8;
            }
        }
        Ok(Schematic { width, height, length, blocks, data, tile_entities: compounds(c, "TileEntities"), entities: compounds(c, "Entities") })
    }

    /// The file: gzip NBT as MCEdit writes it.
    pub fn write(&self) -> Vec<u8> {
        let mut c = NbtCompound::new();
        c.put("Width", Nbt::Short(self.width as i16));
        c.put("Height", Nbt::Short(self.height as i16));
        c.put("Length", Nbt::Short(self.length as i16));
        c.put("Materials", Nbt::String(JString::from("Alpha")));
        c.put("Blocks", Nbt::ByteArray(self.blocks.iter().map(|&b| b as u8).collect()));
        c.put("Data", Nbt::ByteArray(self.data.clone()));
        if self.blocks.iter().any(|&b| b > 255) {
            let mut add = vec![0u8; self.blocks.len().div_ceil(2)];
            for (i, &b) in self.blocks.iter().enumerate() {
                let n = ((b >> 8) & 0x0F) as u8;
                add[i >> 1] |= if i & 1 == 0 { n } else { n << 4 };
            }
            c.put("AddBlocks", Nbt::ByteArray(add));
        }
        let list = |items: &[NbtCompound]| {
            let mut l = NbtList::new();
            for t in items {
                l.add(Nbt::Compound(t.clone()));
            }
            Nbt::List(l)
        };
        c.put("Entities", list(&self.entities));
        c.put("TileEntities", list(&self.tile_entities));
        let raw = nbt::write_ref(&JString::from("Schematic"), &c).expect("a schematic's tags are short");
        crate::compression::gzip_compress(&raw)
    }

    /// The block ids this game has no block for (and how often each is used): 174 and up (later versions), or gaps.
    pub fn unknown_ids(&self) -> BTreeMap<u16, usize> {
        let mut m = BTreeMap::new();
        for &b in &self.blocks {
            if b != 0 && (b > 173 || crate::block::by_id(b as i32).is_none()) {
                *m.entry(b).or_insert(0) += 1;
            }
        }
        m
    }

    /// Turn every unknown block into air; the number of blocks changed.
    pub fn clear_unknown(&mut self) -> usize {
        let mut n = 0;
        for (b, d) in self.blocks.iter_mut().zip(self.data.iter_mut()) {
            if *b != 0 && (*b > 173 || crate::block::by_id(*b as i32).is_none()) {
                *b = 0;
                *d = 0;
                n += 1;
            }
        }
        // (a tile entity under air is dropped)
        let (w, l) = (self.width, self.length);
        let blocks = self.blocks.clone();
        self.tile_entities.retain(|t| match tile_pos(t) {
            Some((x, y, z)) => x < w && z < l && y < blocks.len() / (w * l) && blocks[(y * l + z) * w + x] != 0,
            None => false,
        });
        n
    }

    /// The tile entity at a position (relative to the schematic).
    pub fn tile_at(&self, x: usize, y: usize, z: usize) -> Option<&NbtCompound> {
        self.tile_entities.iter().find(|t| tile_pos(t) == Some((x, y, z)))
    }

    /// The schematic turned `q` quarter turns clockwise (seen from above): north becomes east. Entities are dropped; tile entities turn with
    /// their blocks.
    pub fn rotated(&self, q: u8) -> Schematic {
        let q = q & 3;
        if q == 0 {
            return self.clone();
        }
        let (w, l) = (self.width, self.length);
        let (nw, nl) = if q == 2 { (w, l) } else { (l, w) };
        let map = |x: usize, z: usize| -> (usize, usize) {
            match q {
                1 => (l - 1 - z, x),
                2 => (w - 1 - x, l - 1 - z),
                _ => (z, w - 1 - x),
            }
        };
        let mut out = Schematic::new(nw, self.height, nl);
        for y in 0..self.height {
            for z in 0..l {
                for x in 0..w {
                    let (id, meta) = self.get(x, y, z);
                    if id == 0 {
                        continue;
                    }
                    let (nx, nz) = map(x, z);
                    out.set(nx, y, nz, id, rotate_meta(id, meta, q));
                }
            }
        }
        for t in &self.tile_entities {
            if let Some((x, y, z)) = tile_pos(t) {
                if x < w && z < l {
                    let (nx, nz) = map(x, z);
                    let mut t = t.clone();
                    set_tile_pos(&mut t, nx, y, nz);
                    out.tile_entities.push(t);
                }
            }
        }
        out
    }

    /// The schematic mirrored along x (west and east swap places).
    pub fn mirrored_x(&self) -> Schematic {
        let (w, l) = (self.width, self.length);
        let mut out = Schematic::new(w, self.height, l);
        for y in 0..self.height {
            for z in 0..l {
                for x in 0..w {
                    let (id, meta) = self.get(x, y, z);
                    if id != 0 {
                        out.set(w - 1 - x, y, z, id, mirror_x_meta(id, meta));
                    }
                }
            }
        }
        for t in &self.tile_entities {
            if let Some((x, y, z)) = tile_pos(t) {
                if x < w {
                    let mut t = t.clone();
                    set_tile_pos(&mut t, w - 1 - x, y, z);
                    out.tile_entities.push(t);
                }
            }
        }
        out
    }

    /// Capture the box `min ..= max` of a world (the chunks are loaded as needed): blocks, metadata and the block entities.
    pub fn capture(world: &mut crate::world::World, min: (i32, i32, i32), max: (i32, i32, i32)) -> Result<Schematic, String> {
        let (x0, x1) = (min.0.min(max.0), min.0.max(max.0));
        let (y0, y1) = (min.1.min(max.1).max(world.min_y()), min.1.max(max.1).min(world.max_y() - 1));
        let (z0, z1) = (min.2.min(max.2), min.2.max(max.2));
        let (w, h, l) = ((x1 - x0 + 1) as usize, (y1 - y0 + 1) as usize, (z1 - z0 + 1) as usize);
        if y1 < y0 {
            return Err("the box is outside the world's height".into());
        }
        if w > 1024 || l > 1024 || w.saturating_mul(h).saturating_mul(l) > MAX_VOLUME {
            return Err(format!("the box is {w} x {h} x {l} blocks; the limit is {MAX_VOLUME} blocks and 1024 on a side"));
        }
        let mut s = Schematic::new(w, h, l);
        for y in y0..=y1 {
            for z in z0..=z1 {
                for x in x0..=x1 {
                    let id = world.get_block(x, y, z);
                    if id == 0 {
                        continue;
                    }
                    let meta = world.get_block_metadata(x, y, z);
                    s.set((x - x0) as usize, (y - y0) as usize, (z - z0) as usize, id as u16, meta as u8);
                    if crate::block::by_id(id).is_some_and(|b| b.has_block_entity) {
                        if let Some(be) = world.get_block_entity(x, y, z) {
                            let mut t = be.write_nbt(x, y, z);
                            set_tile_pos(&mut t, (x - x0) as usize, (y - y0) as usize, (z - z0) as usize);
                            s.tile_entities.push(t);
                        }
                    }
                }
            }
        }
        Ok(s)
    }
}

/// The NBT bytes of a schematic file: inflated when it is gzip (at most [`MAX_INFLATED`] bytes), as they are otherwise.
pub(crate) fn nbt_bytes(bytes: &[u8]) -> Result<Vec<u8>, SchematicError> {
    if !bytes.starts_with(&[0x1f, 0x8b]) {
        return Ok(bytes.to_vec());
    }
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(bytes).take(MAX_INFLATED + 1).read_to_end(&mut out).map_err(|e| SchematicError::NotNbt(e.to_string()))?;
    if out.len() as u64 > MAX_INFLATED {
        return Err(SchematicError::Size(format!("the schematic inflates past {} MiB", MAX_INFLATED >> 20)));
    }
    Ok(out)
}

/// The position stored in a tile entity tag.
pub fn tile_pos(t: &NbtCompound) -> Option<(usize, usize, usize)> {
    let (x, y, z) = (t.get_int("x")?, t.get_int("y")?, t.get_int("z")?);
    (x >= 0 && y >= 0 && z >= 0).then_some((x as usize, y as usize, z as usize))
}

pub fn set_tile_pos(t: &mut NbtCompound, x: usize, y: usize, z: usize) {
    t.put("x", Nbt::Int(x as i32));
    t.put("y", Nbt::Int(y as i32));
    t.put("z", Nbt::Int(z as i32));
}

// ------------------------------------------------------------------------------------------------------------------------------ metadata

/// How a block's metadata names a direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Facing {
    /// Not directional.
    None,
    /// Stairs: bits 0-1: 0 east, 1 west, 2 south, 3 north (ascending towards); bit 2 upside down.
    Stairs,
    /// Torches, buttons: 1 east, 2 west, 3 south, 4 north (pointing away from the wall); 5 / 0 standing.
    Wall,
    /// Ladders, wall signs, chests, furnaces, dispensers, droppers, hoppers, pistons, skulls: 2 north, 3 south, 4 west, 5 east; the rest is kept.
    Side,
    /// Beds, doors (lower half), gates, pumpkins, repeaters, comparators, cocoa, tripwire hooks, end portal frames, anvils: bits 0-1: 0 south, 1 west, 2 north, 3 east.
    Dir,
    /// Trapdoors: bits 0-1: 0 north, 1 south, 2 west, 3 east (the side it is attached to).
    Trapdoor,
    /// Vines: bit set per side: 1 south, 2 west, 4 north, 8 east.
    Vine,
    /// Rails: 0 north-south, 1 east-west, 2-5 ascending east / west / north / south, 6-9 curves (south-east, south-west, north-west, north-east).
    Rail,
    /// Powered / detector / activator rails: bits 0-2 as `Rail` without curves, bit 3 powered.
    PowerRail,
    /// Logs and hay: bits 2-3: 4 east-west, 8 north-south.
    Axis,
    /// Quartz pillars: 3 / 4 for the two horizontal axes.
    Pillar,
    /// Standing signs: 0 south, 4 west, 8 north, 12 east, in 16 steps.
    Sign,
    /// Levers: bits 0-2: 1-4 wall as `Wall`, 5 / 6 floor, 7 / 0 ceiling; bit 3 powered.
    Lever,
    /// Nether portal: 1 along x, 2 along z.
    Portal,
    /// Doors: the lower half (bit 3 clear) is a direction, the upper half carries the hinge.
    Door,
    /// Observers: as `Side`, but the vertical ones placed looking east or west (6 down, 7 up) swap with 0 / 1 each quarter turn (their arrow faces).
    Observer,
}

fn facing_of(id: u16) -> Facing {
    match id {
        53 | 67 | 108 | 109 | 114 | 128 | 134 | 135 | 136 | 156 => Facing::Stairs,
        50 | 75 | 76 | 77 | 143 => Facing::Wall,
        65 | 68 | 54 | 146 | 130 | 61 | 62 | 23 | 158 | 154 | 33 | 29 | 34 | 144 | 207 => Facing::Side,
        26 | 86 | 91 | 93 | 94 | 107 | 127 | 131 | 120 | 145 | 149 | 150 => Facing::Dir,
        // stonecutter, butcher block, cartography table, fletching table, loom, grindstone, smithing table, ledger (a front 0..3)
        200 | 209 | 210 | 211 | 212 | 214 | 215 | 218 => Facing::Dir,
        203 => Facing::Observer,
        64 | 71 => Facing::Door,
        96 => Facing::Trapdoor,
        106 => Facing::Vine,
        66 => Facing::Rail,
        27 | 28 | 157 => Facing::PowerRail,
        17 | 170 => Facing::Axis,
        155 => Facing::Pillar,
        63 => Facing::Sign,
        69 => Facing::Lever,
        90 => Facing::Portal,
        _ => Facing::None,
    }
}

/// One quarter turn clockwise.
fn turn(f: Facing, m: u8) -> u8 {
    let keep = |mask: u8, new: u8| (m & !mask) | new;
    match f {
        Facing::None => m,
        Facing::Stairs => keep(3, [2, 3, 1, 0][(m & 3) as usize]),
        Facing::Wall => match m & 7 {
            1 => keep(7, 3),
            2 => keep(7, 4),
            3 => keep(7, 2),
            4 => keep(7, 1),
            _ => m,
        },
        Facing::Side => match m & 7 {
            2 => keep(7, 5),
            5 => keep(7, 3),
            3 => keep(7, 4),
            4 => keep(7, 2),
            _ => m,
        },
        Facing::Dir => keep(3, ((m & 3) + 1) & 3),
        Facing::Door => {
            if m & 8 != 0 {
                m
            } else {
                keep(3, ((m & 3) + 1) & 3)
            }
        }
        Facing::Trapdoor => keep(3, [3, 2, 0, 1][(m & 3) as usize]),
        Facing::Observer => match m & 7 {
            0 => keep(7, 6),
            6 => keep(7, 0),
            1 => keep(7, 7),
            7 => keep(7, 1),
            _ => turn(Facing::Side, m),
        },
        Facing::Vine => ((m << 1) | (m >> 3)) & 15,
        Facing::Rail => match m {
            0 => 1,
            1 => 0,
            2 => 5,
            5 => 3,
            3 => 4,
            4 => 2,
            6 => 7,
            7 => 8,
            8 => 9,
            9 => 6,
            _ => m,
        },
        Facing::PowerRail => {
            let n = match m & 7 {
                0 => 1,
                1 => 0,
                2 => 5,
                5 => 3,
                3 => 4,
                4 => 2,
                o => o,
            };
            keep(7, n)
        }
        Facing::Axis => match m & 12 {
            4 => keep(12, 8),
            8 => keep(12, 4),
            _ => m,
        },
        Facing::Pillar => match m {
            3 => 4,
            4 => 3,
            _ => m,
        },
        Facing::Sign => (m + 4) & 15,
        Facing::Lever => match m & 7 {
            1 => keep(7, 3),
            2 => keep(7, 4),
            3 => keep(7, 2),
            4 => keep(7, 1),
            5 => keep(7, 6),
            6 => keep(7, 5),
            7 => keep(7, 0),
            0 => keep(7, 7),
            _ => m,
        },
        Facing::Portal => match m {
            1 => 2,
            2 => 1,
            _ => m,
        },
    }
}

/// The metadata of block `id` after `q` quarter turns clockwise.
pub fn rotate_meta(id: u16, meta: u8, q: u8) -> u8 {
    let f = facing_of(id);
    let mut m = meta & 15;
    for _ in 0..(q & 3) {
        m = turn(f, m);
    }
    m
}

/// The metadata of block `id` mirrored along x (east and west swap).
pub fn mirror_x_meta(id: u16, meta: u8) -> u8 {
    let m = meta & 15;
    let f = facing_of(id);
    let keep = |mask: u8, new: u8| (m & !mask) | new;
    match f {
        Facing::None | Facing::Axis | Facing::Pillar | Facing::Portal => m,
        Facing::Stairs => match m & 3 {
            0 => keep(3, 1),
            1 => keep(3, 0),
            _ => m,
        },
        Facing::Wall => match m & 7 {
            1 => keep(7, 2),
            2 => keep(7, 1),
            _ => m,
        },
        Facing::Side => match m & 7 {
            4 => keep(7, 5),
            5 => keep(7, 4),
            _ => m,
        },
        Facing::Observer => match m & 7 {
            4 => keep(7, 5),
            5 => keep(7, 4),
            _ => m,
        },
        Facing::Dir => match m & 3 {
            1 => keep(3, 3),
            3 => keep(3, 1),
            _ => m,
        },
        Facing::Door => {
            if m & 8 != 0 {
                m ^ 1
            } else {
                match m & 3 {
                    1 => keep(3, 3),
                    3 => keep(3, 1),
                    _ => m,
                }
            }
        }
        Facing::Trapdoor => match m & 3 {
            2 => keep(3, 3),
            3 => keep(3, 2),
            _ => m,
        },
        Facing::Vine => (m & 5) | ((m & 2) << 2) | ((m & 8) >> 2),
        Facing::Rail => match m {
            2 => 3,
            3 => 2,
            6 => 7,
            7 => 6,
            8 => 9,
            9 => 8,
            _ => m,
        },
        Facing::PowerRail => match m & 7 {
            2 => keep(7, 3),
            3 => keep(7, 2),
            _ => m,
        },
        Facing::Sign => (16 - m as i32).rem_euclid(16) as u8,
        Facing::Lever => match m & 7 {
            1 => keep(7, 2),
            2 => keep(7, 1),
            _ => m,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny() -> Schematic {
        // 3 wide (x), 2 high, 4 long (z): a floor of stone, a door in the middle of the north wall (z = 0), a stair at the south end, a chest
        let mut s = Schematic::new(3, 2, 4);
        for z in 0..4 {
            for x in 0..3 {
                s.set(x, 0, z, 1, 0);
            }
        }
        s.set(1, 1, 0, 64, 1); // a door (lower half), direction 1 (west)
        s.set(2, 1, 3, 53, 0); // an oak stair ascending east
        s.set(0, 1, 2, 54, 2); // a chest facing north
        let mut t = NbtCompound::new();
        t.put("id", Nbt::String(JString::from("Chest")));
        set_tile_pos(&mut t, 0, 1, 2);
        s.tile_entities.push(t);
        s
    }

    #[test]
    fn a_schematic_round_trips_through_the_file() {
        let mut s = tiny();
        s.set(1, 1, 1, 300, 5); // an id above 255 uses AddBlocks (it is not a block of this game, but the file format carries it)
        let back = Schematic::read(&s.write()).unwrap();
        assert_eq!((back.width, back.height, back.length), (3, 2, 4));
        assert_eq!(back.blocks, s.blocks);
        assert_eq!(back.data, s.data);
        assert_eq!(back.tile_entities.len(), 1);
        assert_eq!(tile_pos(&back.tile_entities[0]), Some((0, 1, 2)));
        assert_eq!(back.unknown_ids().into_iter().collect::<Vec<_>>(), vec![(300, 1)]);
        // and writing the read file gives the same bytes
        assert_eq!(back.write(), s.write());
    }

    #[test]
    fn bad_files_are_refused_in_words() {
        assert!(matches!(Schematic::read(b"hello"), Err(SchematicError::NotNbt(_))));
        let mut c = NbtCompound::new();
        c.put("Width", Nbt::Short(2));
        c.put("Height", Nbt::Short(2));
        c.put("Length", Nbt::Short(2));
        c.put("Blocks", Nbt::ByteArray(vec![1; 7]));
        let raw = nbt::write_ref(&JString::from("Schematic"), &c).unwrap();
        let e = Schematic::read(&raw).unwrap_err();
        assert!(e.to_string().contains("Blocks has 7"), "{e}");
        c.put("Width", Nbt::Short(0));
        let raw = nbt::write_ref(&JString::from("Schematic"), &c).unwrap();
        assert!(Schematic::read(&raw).unwrap_err().to_string().contains("empty"));
        let mut c = NbtCompound::new();
        c.put("Width", Nbt::Short(2));
        assert_eq!(Schematic::read(&nbt::write_ref(&JString::from("x"), &c).unwrap()).unwrap_err(), SchematicError::Missing("Height"));
    }

    #[test]
    fn unknown_blocks_are_listed_and_can_be_cleared() {
        let mut s = tiny();
        s.set(0, 0, 0, 200, 0);
        s.set(2, 0, 0, 200, 3);
        s.set(2, 0, 1, 255, 0);
        let u = s.unknown_ids();
        assert_eq!(u.get(&200), Some(&2));
        assert_eq!(u.get(&255), Some(&1));
        assert_eq!(s.clear_unknown(), 3);
        assert!(s.unknown_ids().is_empty());
        assert_eq!(s.get(0, 0, 0), (0, 0));
    }

    #[test]
    fn a_quarter_turn_moves_blocks_and_turns_the_directions() {
        let s = tiny();
        let r = s.rotated(1);
        // 3 x 4 becomes 4 x 3; north (z = 0) becomes east (x = 3): the door at (1, 1, 0) -> (l-1-0, 1, 1) = (3, 1, 1)
        assert_eq!((r.width, r.length), (4, 3));
        // door direction 1 (west) turns to 2 (north); a stair ascending east (0) faces south (2); a chest facing north (2) faces east (5)
        assert_eq!(r.get(3, 1, 1), (64, 2));
        assert_eq!(r.get(0, 1, 2), (53, 2));
        assert_eq!(r.get(1, 1, 0), (54, 5));
        // the tile entity went with its chest
        assert_eq!(tile_pos(&r.tile_entities[0]), Some((1, 1, 0)));
        // four turns are the identity
        let r4 = s.rotated(1).rotated(1).rotated(1).rotated(1);
        assert_eq!((r4.blocks, r4.data), (s.blocks.clone(), s.data.clone()));
        // q turns at once equal q single turns
        for q in 0..4u8 {
            let mut step = s.clone();
            for _ in 0..q {
                step = step.rotated(1);
            }
            let once = s.rotated(q);
            assert_eq!((once.width, once.length, once.blocks, once.data), (step.width, step.length, step.blocks, step.data), "q = {q}");
        }
    }

    #[test]
    fn stairs_torches_ladders_and_doors_turn_like_the_game() {
        // stairs: east -> south -> west -> north; the upside-down bit stays
        assert_eq!([0, 2, 1, 3].map(|m| rotate_meta(53, m, 1)), [2, 1, 3, 0]);
        assert_eq!(rotate_meta(67, 4, 1), 4 | 2);
        // torches: east -> south -> west -> north; standing stays
        assert_eq!([1, 3, 2, 4].map(|m| rotate_meta(50, m, 1)), [3, 2, 4, 1]);
        assert_eq!(rotate_meta(50, 5, 3), 5);
        // ladders and chests: north -> east -> south -> west
        assert_eq!([2, 5, 3, 4].map(|m| rotate_meta(65, m, 1)), [5, 3, 4, 2]);
        assert_eq!(rotate_meta(54, 2, 2), 3);
        // doors: the lower half turns (the open bit stays), the upper half (hinge) does not
        assert_eq!(rotate_meta(64, 0b0100 | 3, 1), 0b0100);
        assert_eq!(rotate_meta(64, 8 | 1, 1), 8 | 1);
        // logs: the two horizontal axes swap
        assert_eq!(rotate_meta(17, 4 | 2, 1), 8 | 2);
        assert_eq!(rotate_meta(17, 0, 1), 0);
        // observers: north -> east -> south -> west; the vertical ones (6 down, 7 up) swap with 0 / 1 each quarter turn
        assert_eq!([2, 5, 3, 4].map(|m| rotate_meta(203, m, 1)), [5, 3, 4, 2]);
        assert_eq!([0, 6, 1, 7].map(|m| rotate_meta(203, m, 1)), [6, 0, 7, 1]);
        assert_eq!(rotate_meta(203, 2 | 8, 1), 5 | 8, "the powered bit stays");
        // barrels: the side turns like a chest, the up and down ones and the open bit stay
        assert_eq!([2, 5, 3, 4].map(|m| rotate_meta(207, m, 1)), [5, 3, 4, 2]);
        assert_eq!([0, 1, 8 | 1].map(|m| rotate_meta(207, m, 1)), [0, 1, 8 | 1]);
        // stonecutter and the workstations: a front 0..3 turns like a pumpkin's
        assert_eq!([0, 1, 2, 3].map(|m| rotate_meta(200, m, 1)), [1, 2, 3, 0]);
        assert_eq!(rotate_meta(209, 3, 1), 0);
        // four quarter turns are the identity for every new id, whatever its metadata
        for id in [200, 203, 207, 209, 210, 211, 212, 214, 215, 218] {
            for m in 0..16u8 {
                assert_eq!((0..4).fold(m, |m, _| rotate_meta(id, m, 1)), m, "id {id} meta {m}");
            }
        }
        // vines: south -> west -> north -> east
        assert_eq!([1, 2, 4, 8].map(|m| rotate_meta(106, m, 1)), [2, 4, 8, 1]);
        // signs: 4 of 16 steps; rails: north-south <-> east-west
        assert_eq!(rotate_meta(63, 14, 1), 2);
        assert_eq!(rotate_meta(66, 0, 1), 1);
        // a block with no direction keeps its data (wool colour)
        assert_eq!(rotate_meta(35, 11, 1), 11);
    }

    #[test]
    fn mirroring_swaps_east_and_west_and_is_its_own_inverse() {
        let s = tiny();
        let m = s.mirrored_x();
        assert_eq!(m.get(0, 1, 3), (53, 1), "the east stair is a west stair at the other end");
        assert_eq!(m.get(1, 1, 0), (64, 3), "the west door faces east");
        assert_eq!(tile_pos(&m.tile_entities[0]), Some((2, 1, 2)));
        let back = m.mirrored_x();
        assert_eq!((back.blocks, back.data), (s.blocks, s.data));
        for id in [53u16, 50, 65, 106, 66, 63, 69, 96, 64, 26] {
            for meta in 0..16u8 {
                let once = mirror_x_meta(id, meta);
                assert_eq!(mirror_x_meta(id, once), meta & 15, "block {id} meta {meta}");
            }
        }
    }

    #[test]
    fn every_directional_block_comes_back_after_four_turns() {
        for id in 0..=173u16 {
            for meta in 0..16u8 {
                let mut m = meta;
                for _ in 0..4 {
                    m = rotate_meta(id, m, 1);
                }
                assert_eq!(m, meta, "block {id} meta {meta}");
                assert_eq!(rotate_meta(id, meta, 2), rotate_meta(id, rotate_meta(id, meta, 1), 1));
            }
        }
    }

    /// DEEP-AUDIT-2: the capture takes the world's own rows (below 0 and above 255 in a tall world); a vanilla world still cuts at 0..255.
    #[test]
    fn capture_takes_the_worlds_own_rows() {
        let mut w = crate::world::World::new(false);
        w.set_bounds(mc_worldgen_config::WorldBounds::TALL);
        w.insert_chunk(crate::chunk::Chunk::empty(0, 0));
        w.set_block_with_metadata(1, -40, 1, 1, 0, 2);
        w.set_block_with_metadata(1, 300, 1, 4, 0, 2);
        w.set_block_with_metadata(0, -1, 0, 3, 0, 2);
        w.set_block_with_metadata(0, 0, 0, 2, 0, 2);
        // a box entirely in the Deep
        let s = Schematic::capture(&mut w, (0, -45, 0), (2, -35, 2)).unwrap();
        assert_eq!((s.width, s.height, s.length), (3, 11, 3));
        assert_eq!(s.get(1, 5, 1).0, 1);
        // a box across 0 keeps both sides
        let s = Schematic::capture(&mut w, (0, -2, 0), (0, 1, 0)).unwrap();
        assert_eq!(s.height, 4);
        assert_eq!((s.get(0, 1, 0).0, s.get(0, 2, 0).0), (3, 2));
        // a box in the high band, and one cut at the world's top and bottom
        let s = Schematic::capture(&mut w, (0, 296, 0), (2, 305, 2)).unwrap();
        assert_eq!(s.get(1, 4, 1).0, 4);
        let s = Schematic::capture(&mut w, (0, -200, 0), (0, 600, 0)).unwrap();
        assert_eq!(s.height, 640);
        // a vanilla world: 0..255 as before
        let mut v = crate::world::World::new(false);
        v.insert_chunk(crate::chunk::Chunk::empty(0, 0));
        assert_eq!(Schematic::capture(&mut v, (0, -10, 0), (0, 400, 0)).unwrap().height, 256);
        assert!(Schematic::capture(&mut v, (0, -10, 0), (0, -5, 0)).is_err());
    }
}
