//! Structures (`net.minecraft.world.gen.structure`), bug-for-bug: `StructureBox`, `StructurePiece` helpers,
//! `StructureStart`, `StructureFeature` (the per-type start map, created during `getChunk`, placed during
//! population), and the piece types (`mineshaft`, ...). Piece and start NBT as `StructureManager` writes it.
#![deny(clippy::disallowed_methods)] // worldgen: no platform libm, use mc_jvm::det_math

// Conditions kept in the original's form (`!(nextFloat() > threshold)`, NaN-safe as in Java).
#![allow(clippy::neg_cmp_op_on_partial_ord)]

pub mod custom;
pub mod decay;
pub mod fortress;
pub mod ruins;
pub mod mineshaft;
pub mod stronghold;
pub mod temple;
pub mod village;

use crate::nbt::{Nbt, NbtCompound, NbtList};
use crate::world::World;
use mc_jvm::{JString, JavaHashMap, JavaRandom};

/// `StructureBox`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StructureBox {
    pub min_x: i32,
    pub min_y: i32,
    pub min_z: i32,
    pub max_x: i32,
    pub max_y: i32,
    pub max_z: i32,
}

impl StructureBox {
    pub fn new(min_x: i32, min_y: i32, min_z: i32, max_x: i32, max_y: i32, max_z: i32) -> Self {
        Self { min_x, min_y, min_z, max_x, max_y, max_z }
    }

    /// `StructureBox(minX, minZ, maxX, maxZ)`: y 1..512.
    pub fn columns(min_x: i32, min_z: i32, max_x: i32, max_z: i32) -> Self {
        Self::new(min_x, 1, min_z, max_x, 512, max_z)
    }

    /// `infinite()`: inverted extremes, ready for `union`.
    pub fn infinite() -> Self {
        Self::new(i32::MAX, i32::MAX, i32::MAX, i32::MIN, i32::MIN, i32::MIN)
    }

    /// `orient(x, y, z, offsetX, offsetY, offsetZ, sizeX, sizeY, sizeZ, dir)`.
    #[allow(clippy::too_many_arguments)]
    pub fn orient(x: i32, y: i32, z: i32, ox: i32, oy: i32, oz: i32, sx: i32, sy: i32, sz: i32, dir: i32) -> Self {
        match dir {
            1 => Self::new(x - sz + 1 + oz, y + oy, z + ox, x + oz, y + sy - 1 + oy, z + sx - 1 + ox),
            2 => Self::new(x + ox, y + oy, z - sz + 1 + oz, x + sx - 1 + ox, y + sy - 1 + oy, z + oz),
            3 => Self::new(x + oz, y + oy, z + ox, x + sz - 1 + oz, y + sy - 1 + oy, z + sx - 1 + ox),
            _ => Self::new(x + ox, y + oy, z + oz, x + sx - 1 + ox, y + sy - 1 + oy, z + sz - 1 + oz),
        }
    }

    pub fn intersects(&self, b: &StructureBox) -> bool {
        self.max_x >= b.min_x
            && self.min_x <= b.max_x
            && self.max_z >= b.min_z
            && self.min_z <= b.max_z
            && self.max_y >= b.min_y
            && self.min_y <= b.max_y
    }

    /// `intersects(minX, minZ, maxX, maxZ)` (columns only).
    pub fn intersects_xz(&self, min_x: i32, min_z: i32, max_x: i32, max_z: i32) -> bool {
        self.max_x >= min_x && self.min_x <= max_x && self.max_z >= min_z && self.min_z <= max_z
    }

    pub fn union(&mut self, b: &StructureBox) {
        self.min_x = self.min_x.min(b.min_x);
        self.min_y = self.min_y.min(b.min_y);
        self.min_z = self.min_z.min(b.min_z);
        self.max_x = self.max_x.max(b.max_x);
        self.max_y = self.max_y.max(b.max_y);
        self.max_z = self.max_z.max(b.max_z);
    }

    pub fn shift(&mut self, dx: i32, dy: i32, dz: i32) {
        self.min_x += dx;
        self.min_y += dy;
        self.min_z += dz;
        self.max_x += dx;
        self.max_y += dy;
        self.max_z += dz;
    }

    pub fn contains(&self, x: i32, y: i32, z: i32) -> bool {
        x >= self.min_x && x <= self.max_x && z >= self.min_z && z <= self.max_z && y >= self.min_y && y <= self.max_y
    }

    pub fn span_x(&self) -> i32 {
        self.max_x - self.min_x + 1
    }

    pub fn span_y(&self) -> i32 {
        self.max_y - self.min_y + 1
    }

    pub fn span_z(&self) -> i32 {
        self.max_z - self.min_z + 1
    }

    pub fn center_x(&self) -> i32 {
        self.min_x + (self.max_x - self.min_x + 1) / 2
    }

    pub fn center_y(&self) -> i32 {
        self.min_y + (self.max_y - self.min_y + 1) / 2
    }

    pub fn center_z(&self) -> i32 {
        self.min_z + (self.max_z - self.min_z + 1) / 2
    }

    /// `toNbt(name)`: an int array [minX, minY, minZ, maxX, maxY, maxZ].
    pub fn to_nbt(&self) -> Nbt {
        Nbt::IntArray(vec![self.min_x, self.min_y, self.min_z, self.max_x, self.max_y, self.max_z])
    }

    /// `new StructureBox(int[] coords)`: an array of any other length leaves every field 0.
    pub fn from_int_array(a: &[i32]) -> Self {
        if a.len() == 6 { Self::new(a[0], a[1], a[2], a[3], a[4], a[5]) } else { Self::new(0, 0, 0, 0, 0, 0) }
    }
}

/// `NbtCompound.getBoolean(key)`: `getByte(key) != 0`, 0 when the key is missing; another tag type is a `ClassCastException`
/// (a crash report in the original).
pub(crate) fn nbt_bool(c: &NbtCompound, key: &str) -> bool {
    match c.get(key) {
        None => false,
        Some(Nbt::Byte(v)) => *v != 0,
        Some(other) => panic!("Reading NBT data: {key} is {other:?}, not a byte (ClassCastException)"),
    }
}

/// `NbtCompound.getInt(key)`: 0 when the key is missing.
pub(crate) fn nbt_int(c: &NbtCompound, key: &str) -> i32 {
    match c.get(key) {
        None => 0,
        Some(Nbt::Int(v)) => *v,
        Some(other) => panic!("Reading NBT data: {key} is {other:?}, not an int (ClassCastException)"),
    }
}

/// `NbtCompound.getString(key)`: "" when the key is missing.
pub(crate) fn nbt_string(c: &NbtCompound, key: &str) -> String {
    match c.get(key) {
        None => String::new(),
        Some(Nbt::String(v)) => v.to_string_lossy(),
        Some(other) => panic!("Reading NBT data: {key} is {other:?}, not a string (ClassCastException)"),
    }
}

/// The part every `StructurePiece` has.
#[derive(Clone, Debug)]
pub struct PieceBase {
    pub bounds: StructureBox,
    /// `facing` (orientation; -1 = absolute coordinates).
    pub facing: i32,
    pub depth: i32,
}

impl PieceBase {
    /// `StructurePiece(generationDepth)`: facing -1, bounds set by the subclass.
    pub fn new(depth: i32, bounds: StructureBox) -> Self {
        Self { bounds, facing: -1, depth }
    }

    pub fn transform_x(&self, x: i32, z: i32) -> i32 {
        match self.facing {
            0 | 2 => self.bounds.min_x + x,
            1 => self.bounds.max_x - z,
            3 => self.bounds.min_x + z,
            _ => x,
        }
    }

    pub fn transform_y(&self, y: i32) -> i32 {
        if self.facing == -1 { y } else { y + self.bounds.min_y }
    }

    pub fn transform_z(&self, x: i32, z: i32) -> i32 {
        match self.facing {
            0 => self.bounds.min_z + z,
            1 | 3 => self.bounds.min_z + x,
            2 => self.bounds.max_z - z,
            _ => z,
        }
    }

    /// `setBlockWithMetadata(world, block, metadata, x, y, z, bounds)` (local coordinates, clipped, flags 2).
    #[allow(clippy::too_many_arguments)]
    pub fn set(&self, world: &mut World, block: i32, meta: i32, x: i32, y: i32, z: i32, clip: &StructureBox) {
        let (wx, wy, wz) = (self.transform_x(x, z), self.transform_y(y), self.transform_z(x, z));
        if clip.contains(wx, wy, wz) {
            world.set_block_with_metadata(wx, wy, wz, block, meta, 2);
        }
    }

    /// `getBlock(world, x, y, z, bounds)`: 0 outside the clip box.
    pub fn get(&self, world: &mut World, x: i32, y: i32, z: i32, clip: &StructureBox) -> i32 {
        let (wx, wy, wz) = (self.transform_x(x, z), self.transform_y(y), self.transform_z(x, z));
        if !clip.contains(wx, wy, wz) { 0 } else { world.get_block(wx, wy, wz) }
    }

    /// `fillWithOutline(world, bounds, minX..maxZ, edge, filler, avoidAir)` (metadata 0).
    #[allow(clippy::too_many_arguments)]
    pub fn fill_outline(
        &self,
        world: &mut World,
        clip: &StructureBox,
        x0: i32,
        y0: i32,
        z0: i32,
        x1: i32,
        y1: i32,
        z1: i32,
        edge: i32,
        filler: i32,
        avoid_air: bool,
    ) {
        self.fill_outline_meta(world, clip, x0, y0, z0, x1, y1, z1, edge, 0, filler, 0, avoid_air);
    }

    /// `fillWithOutline` with metadata.
    #[allow(clippy::too_many_arguments)]
    pub fn fill_outline_meta(
        &self,
        world: &mut World,
        clip: &StructureBox,
        x0: i32,
        y0: i32,
        z0: i32,
        x1: i32,
        y1: i32,
        z1: i32,
        edge: i32,
        edge_meta: i32,
        filler: i32,
        filler_meta: i32,
        avoid_air: bool,
    ) {
        for y in y0..=y1 {
            for x in x0..=x1 {
                for z in z0..=z1 {
                    if !avoid_air || self.get(world, x, y, z, clip) != 0 {
                        if y != y0 && y != y1 && x != x0 && x != x1 && z != z0 && z != z1 {
                            self.set(world, filler, filler_meta, x, y, z, clip);
                        } else {
                            self.set(world, edge, edge_meta, x, y, z, clip);
                        }
                    }
                }
            }
        }
    }

    /// `fillRandomlyWithOutline(world, bounds, random, threshold, ...)`: each position only if
    /// `!(nextFloat() > threshold)` (drawn first, for every position).
    #[allow(clippy::too_many_arguments)]
    pub fn fill_random_outline(
        &self,
        world: &mut World,
        clip: &StructureBox,
        random: &JavaRandom,
        threshold: f32,
        x0: i32,
        y0: i32,
        z0: i32,
        x1: i32,
        y1: i32,
        z1: i32,
        edge: i32,
        filler: i32,
        avoid_air: bool,
    ) {
        for y in y0..=y1 {
            for x in x0..=x1 {
                for z in z0..=z1 {
                    if !(random.next_float() > threshold) && (!avoid_air || self.get(world, x, y, z, clip) != 0) {
                        if y != y0 && y != y1 && x != x0 && x != x1 && z != z0 && z != z1 {
                            self.set(world, filler, 0, x, y, z, clip);
                        } else {
                            self.set(world, edge, 0, x, y, z, clip);
                        }
                    }
                }
            }
        }
    }

    /// `setBlockWithThreshold(world, bounds, random, threshold, x, y, z, block, metadata)` (vanilla's parameter
    /// names are scrambled; this is the positional meaning of its calls).
    #[allow(clippy::too_many_arguments)]
    pub fn set_with_threshold(
        &self,
        world: &mut World,
        clip: &StructureBox,
        random: &JavaRandom,
        threshold: f32,
        x: i32,
        y: i32,
        z: i32,
        block: i32,
        meta: i32,
    ) {
        if random.next_float() < threshold {
            self.set(world, block, meta, x, y, z, clip);
        }
    }

    /// `placeUpperHemisphere(world, bounds, minX..maxZ, block, avoidAir)`.
    #[allow(clippy::too_many_arguments)]
    pub fn upper_hemisphere(
        &self,
        world: &mut World,
        clip: &StructureBox,
        x0: i32,
        y0: i32,
        z0: i32,
        x1: i32,
        y1: i32,
        z1: i32,
        block: i32,
        avoid_air: bool,
    ) {
        let sx = (x1 - x0 + 1) as f32;
        let sy = (y1 - y0 + 1) as f32;
        let sz = (z1 - z0 + 1) as f32;
        let cx = x0 as f32 + sx / 2.0;
        let cz = z0 as f32 + sz / 2.0;
        for y in y0..=y1 {
            let fy = (y - y0) as f32 / sy;
            for x in x0..=x1 {
                let fx = (x as f32 - cx) / (sx * 0.5);
                for z in z0..=z1 {
                    let fz = (z as f32 - cz) / (sz * 0.5);
                    if !avoid_air || self.get(world, x, y, z, clip) != 0 {
                        let d = fx * fx + fy * fy + fz * fz;
                        if d <= 1.05 {
                            self.set(world, block, 0, x, y, z, clip);
                        }
                    }
                }
            }
        }
    }

    /// `bordersOnLiquids(world, bounds)`: any liquid on the faces of the piece's box grown by 1, clipped.
    pub fn borders_on_liquids(&self, world: &mut World, clip: &StructureBox) -> bool {
        let b = &self.bounds;
        let x0 = (b.min_x - 1).max(clip.min_x);
        let y0 = (b.min_y - 1).max(clip.min_y);
        let z0 = (b.min_z - 1).max(clip.min_z);
        let x1 = (b.max_x + 1).min(clip.max_x);
        let y1 = (b.max_y + 1).min(clip.max_y);
        let z1 = (b.max_z + 1).min(clip.max_z);
        let liquid = |world: &mut World, x: i32, y: i32, z: i32| {
            let id = world.get_block(x, y, z);
            id > 0 && crate::block::by_id(id).expect("registered").material.props().liquid
        };
        for x in x0..=x1 {
            for z in z0..=z1 {
                if liquid(world, x, y0, z) || liquid(world, x, y1, z) {
                    return true;
                }
            }
        }
        for x in x0..=x1 {
            for y in y0..=y1 {
                if liquid(world, x, y, z0) || liquid(world, x, y, z1) {
                    return true;
                }
            }
        }
        for z in z0..=z1 {
            for y in y0..=y1 {
                if liquid(world, x0, y, z) || liquid(world, x1, y, z) {
                    return true;
                }
            }
        }
        false
    }

    /// `postProcessBlockMetadata(block, metadata)`: a block's metadata turned to the piece's facing (rails, doors,
    /// stairs, ladders, buttons, tripwire hooks and horizontal-facing blocks, pistons / levers / dispensers).
    pub fn post_process_meta(&self, block: i32, meta: i32) -> i32 {
        const DOORS: [i32; 2] = [64, 71];
        const STAIRS: [i32; 5] = [67, 53, 114, 109, 128];
        // HorizontalFacingBlock subclasses: bed, pumpkin, jack o'lantern, repeaters, fence gate, cocoa, comparators
        const HORIZONTAL: [i32; 9] = [26, 86, 91, 93, 94, 107, 127, 149, 150];
        let f = self.facing;
        if block == 66 {
            if f == 1 || f == 3 {
                return if meta == 1 { 0 } else { 1 };
            }
        } else if !DOORS.contains(&block) {
            if !STAIRS.contains(&block) {
                if block == 65 {
                    match (f, meta) {
                        (0, 2) => return 3,
                        (0, 3) => return 2,
                        (1, 2) => return 4,
                        (1, 3) => return 5,
                        (1, 4) => return 2,
                        (1, 5) => return 3,
                        (3, 2) => return 5,
                        (3, 3) => return 4,
                        (3, 4) => return 2,
                        (3, 5) => return 3,
                        _ => {}
                    }
                } else if block == 77 {
                    match (f, meta) {
                        (0, 3) => return 4,
                        (0, 4) => return 3,
                        (1, 3) => return 1,
                        (1, 4) => return 2,
                        (1, 2) => return 3,
                        (1, 1) => return 4,
                        (3, 3) => return 2,
                        (3, 4) => return 1,
                        (3, 2) => return 3,
                        (3, 1) => return 4,
                        _ => {}
                    }
                } else if block != 131 && !HORIZONTAL.contains(&block) {
                    if [33, 29, 69, 23].contains(&block) {
                        match (f, meta) {
                            // Directions.OPPOSITE
                            (0, 2) => return 3,
                            (0, 3) => return 2,
                            (1, 2) => return 4,
                            (1, 3) => return 5,
                            (1, 4) => return 2,
                            (1, 5) => return 3,
                            (3, 2) => return 5,
                            (3, 3) => return 4,
                            (3, 4) => return 2,
                            (3, 5) => return 3,
                            _ => {}
                        }
                    }
                } else {
                    match (f, meta) {
                        // Facings.OPPOSITE
                        (0, 0) => return 2,
                        (0, 2) => return 0,
                        (1, 2) => return 1,
                        (1, 0) => return 3,
                        (1, 1) => return 2,
                        (1, 3) => return 0,
                        (3, 2) => return 3,
                        (3, 0) => return 1,
                        (3, 1) => return 2,
                        (3, 3) => return 0,
                        _ => {}
                    }
                }
            } else {
                match (f, meta) {
                    (0, 2) => return 3,
                    (0, 3) => return 2,
                    (1, 0) => return 2,
                    (1, 1) => return 3,
                    (1, 2) => return 0,
                    (1, 3) => return 1,
                    (3, 0) => return 2,
                    (3, 1) => return 3,
                    (3, 2) => return 1,
                    (3, 3) => return 0,
                    _ => {}
                }
            }
        } else if f == 0 {
            if meta == 0 {
                return 2;
            }
            if meta == 2 {
                return 0;
            }
        } else if f == 1 {
            return (meta + 1) & 3;
        } else if f == 3 {
            return (meta + 3) & 3;
        }
        meta
    }

    /// `fill(world, bounds, minX..maxZ, avoidAir, random, StrongholdPieces.STONE_BRICK_PICKER)`: the picker draws a
    /// `nextFloat` for every edge position (stone bricks: cracked < 0.2, mossy < 0.5, silverfish < 0.55, plain);
    /// the inside is air.
    #[allow(clippy::too_many_arguments)]
    pub fn fill_stone_bricks(
        &self,
        world: &mut World,
        clip: &StructureBox,
        random: &JavaRandom,
        x0: i32,
        y0: i32,
        z0: i32,
        x1: i32,
        y1: i32,
        z1: i32,
        avoid_air: bool,
    ) {
        for y in y0..=y1 {
            for x in x0..=x1 {
                for z in z0..=z1 {
                    if !avoid_air || self.get(world, x, y, z, clip) != 0 {
                        let edge = y == y0 || y == y1 || x == x0 || x == x1 || z == z0 || z == z1;
                        let (block, meta) = if edge {
                            let f = random.next_float();
                            if f < 0.2 {
                                (98, 2)
                            } else if f < 0.5 {
                                (98, 1)
                            } else if f < 0.55 {
                                (97, 2)
                            } else {
                                (98, 0)
                            }
                        } else {
                            (0, 0)
                        };
                        self.set(world, block, meta, x, y, z, clip);
                    }
                }
            }
        }
    }

    /// `placeChestWithLoot(world, bounds, random, x, y, z, entries, amount)`: a chest (unless one is there) filled
    /// by `LootEntry.addLoot`; true if placed.
    #[allow(clippy::too_many_arguments)]
    pub fn place_chest(
        &self,
        world: &mut World,
        clip: &StructureBox,
        random: &JavaRandom,
        x: i32,
        y: i32,
        z: i32,
        entries: &[crate::item::LootEntry],
        amount: i32,
    ) -> bool {
        let (wx, wy, wz) = (self.transform_x(x, z), self.transform_y(y), self.transform_z(x, z));
        if clip.contains(wx, wy, wz) && world.get_block(wx, wy, wz) != 54 {
            world.set_block_with_metadata(wx, wy, wz, 54, 0, 2);
            if world.get_block_entity(wx, wy, wz).is_some() {
                let size = crate::block_entity::ChestBlockEntity::SIZE;
                let mut stacks = Vec::new();
                crate::item::add_loot(random, entries, size, amount, |slot, s| stacks.push((slot, s)));
                for (slot, s) in stacks {
                    world.chest_set_item(wx, wy, wz, slot, s);
                }
            }
            true
        } else {
            false
        }
    }

    /// [`place_chest`](Self::place_chest) with the loot drawn by [`crate::loot::SiteLoot::draw`] (a content pack may replace the table).
    #[allow(clippy::too_many_arguments)]
    pub fn place_chest_site(&self, world: &mut World, clip: &StructureBox, random: &JavaRandom, x: i32, y: i32, z: i32, loot: crate::loot::SiteLoot) -> bool {
        let (wx, wy, wz) = (self.transform_x(x, z), self.transform_y(y), self.transform_z(x, z));
        if clip.contains(wx, wy, wz) && world.get_block(wx, wy, wz) != 54 {
            world.set_block_with_metadata(wx, wy, wz, 54, 0, 2);
            if world.get_block_entity(wx, wy, wz).is_some() {
                for (slot, s) in loot.fill(random, crate::block_entity::ChestBlockEntity::SIZE) {
                    world.chest_set_item(wx, wy, wz, slot, s);
                }
            }
            true
        } else {
            false
        }
    }

    /// `StructurePiece.readNbt(world, nbt)`: BB (if present; a piece without one has a null box, which crashes later), O and GD.
    pub fn from_nbt(c: &NbtCompound) -> Self {
        let bounds = match c.get("BB") {
            Some(Nbt::IntArray(a)) => StructureBox::from_int_array(a),
            None => StructureBox::from_int_array(&[]),
            Some(other) => panic!("Reading NBT data: BB is {other:?}, not an int array (ClassCastException)"),
        };
        Self { bounds, facing: nbt_int(c, "O"), depth: nbt_int(c, "GD") }
    }

    /// The `StructurePiece.toNbt` fields before the subclass's: id, BB, O, GD.
    pub fn nbt_header(&self, id: &str) -> NbtCompound {
        let mut c = NbtCompound::new();
        c.put("id", Nbt::String(JString::from(id)));
        c.put("BB", self.bounds.to_nbt());
        c.put("O", Nbt::Int(self.facing));
        c.put("GD", Nbt::Int(self.depth));
        c
    }
}

/// `getIntersectingPiece(pieces, box)`: whether any piece's bounds intersect.
pub fn intersects_any(bounds: &[StructureBox], b: &StructureBox) -> bool {
    bounds.iter().any(|p| p.intersects(b))
}

/// A structure piece of any type.
#[derive(Clone, Debug)]
pub enum Piece {
    Mineshaft(mineshaft::MineshaftPiece),
    Stronghold(stronghold::StrongholdPiece),
    Temple(temple::TemplePiece),
    Village(village::VillagePiece),
    Fortress(fortress::FortressPiece),
}

impl Piece {
    pub fn base(&self) -> &PieceBase {
        match self {
            Piece::Mineshaft(p) => p.base(),
            Piece::Stronghold(p) => p.base(),
            Piece::Temple(p) => p.base(),
            Piece::Village(p) => p.base(),
            Piece::Fortress(p) => p.base(),
        }
    }

    pub fn base_mut(&mut self) -> &mut PieceBase {
        match self {
            Piece::Mineshaft(p) => p.base_mut(),
            Piece::Stronghold(p) => p.base_mut(),
            Piece::Temple(p) => p.base_mut(),
            Piece::Village(p) => p.base_mut(),
            Piece::Fortress(p) => p.base_mut(),
        }
    }

    /// `postProcess(world, random, bounds)`: false removes the piece from its start.
    pub fn post_process(&mut self, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        match self {
            Piece::Mineshaft(p) => p.post_process(world, random, clip),
            Piece::Stronghold(p) => p.post_process(world, random, clip),
            Piece::Temple(p) => p.post_process(world, random, clip),
            Piece::Village(p) => p.post_process(world, random, clip),
            Piece::Fortress(p) => p.post_process(world, random, clip),
        }
    }

    /// `getCenterPos()`: the centre of the bounds; the stronghold's start piece answers with its end portal room's
    /// (`StrongholdPieces.Start.getCenterPos`: what an eye of ender flies at).
    pub fn center_pos(&self) -> (i32, i32, i32) {
        if let Piece::Stronghold(p) = self {
            if let Some(c) = p.portal_center {
                return c;
            }
        }
        let b = &self.base().bounds;
        (b.center_x(), b.center_y(), b.center_z())
    }

    /// `StructureManager.getPieceFromNbt(nbt, world)`: the registered class for `id`, with `readNbt` applied.
    pub fn from_nbt(c: &NbtCompound) -> Piece {
        let id = nbt_string(c, "id");
        None.or_else(|| mineshaft::MineshaftPiece::from_nbt(&id, c).map(Piece::Mineshaft))
            .or_else(|| stronghold::StrongholdPiece::from_nbt(&id, c).map(Piece::Stronghold))
            .or_else(|| temple::TemplePiece::from_nbt(&id, c).map(Piece::Temple))
            .or_else(|| village::VillagePiece::from_nbt(&id, c).map(Piece::Village))
            .or_else(|| fortress::FortressPiece::from_nbt(&id, c).map(Piece::Fortress))
            .unwrap_or_else(|| panic!("Skipping Piece with id {id}: a piece without a class is not ported (vanilla keeps a null in the list)"))
    }

    /// `toNbt()`.
    pub fn to_nbt(&self) -> NbtCompound {
        match self {
            Piece::Mineshaft(p) => p.to_nbt(),
            Piece::Stronghold(p) => p.to_nbt(),
            Piece::Temple(p) => p.to_nbt(),
            Piece::Village(p) => p.to_nbt(),
            Piece::Fortress(p) => p.to_nbt(),
        }
    }
}

/// The kinds of `StructureStart`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartKind {
    Mineshaft,
    Village,
    Stronghold,
    Temple,
    Fortress,
    /// ST-4: the standalone structures of the world's content packs (one feature for all of them).
    Custom,
}

impl StartKind {
    /// `StructureManager.getStartFromNbt`'s ids (also each feature's `getName()` and the name of its `data/<name>.dat`).
    pub fn id(self) -> &'static str {
        match self {
            StartKind::Mineshaft => "Mineshaft",
            StartKind::Village => "Village",
            StartKind::Stronghold => "Stronghold",
            StartKind::Temple => "Temple",
            StartKind::Fortress => "Fortress",
            StartKind::Custom => "McsCustom",
        }
    }

    fn from_id(id: &str) -> Option<Self> {
        Some(match id {
            "Mineshaft" => StartKind::Mineshaft,
            "Village" => StartKind::Village,
            "Stronghold" => StartKind::Stronghold,
            "Temple" => StartKind::Temple,
            "Fortress" => StartKind::Fortress,
            "McsCustom" => StartKind::Custom,
            _ => return None,
        })
    }
}

/// `StructureStart`: its pieces (a `LinkedList` in order of creation) and their bounding union.
#[derive(Clone, Debug)]
pub struct StructureStart {
    pub kind: StartKind,
    pub chunk_x: i32,
    pub chunk_z: i32,
    pub pieces: Vec<Piece>,
    pub bounds: StructureBox,
    /// Villages: `valid` (more than two non-road pieces), written as "Valid"; None for the other kinds.
    pub valid: Option<bool>,
}

impl StructureStart {
    /// `findBounds()`.
    pub fn find_bounds(&mut self) {
        let mut b = StructureBox::infinite();
        for p in &self.pieces {
            b.union(&p.base().bounds);
        }
        self.bounds = b;
    }

    /// `moveBelowSeaLevel(world, random, amount)`: draws `nextInt` only when the structure is lower than the room.
    pub fn move_below_sea_level(&mut self, random: &JavaRandom, amount: i32) {
        let top = 63 - amount;
        let mut y = self.bounds.span_y() + 1;
        if y < top {
            y += random.next_int_bounded(top - y);
        }
        let dy = y - self.bounds.max_y;
        self.bounds.shift(0, dy, 0);
        for p in self.pieces.iter_mut() {
            p.base_mut().bounds.shift(0, dy, 0);
        }
    }

    /// `moveBetweenYCoords(world, random, minY, maxY)`: draws `nextInt` only when there is more than one block of room.
    pub fn move_between_y(&mut self, random: &JavaRandom, min_y: i32, max_y: i32) {
        let room = max_y - min_y + 1 - self.bounds.span_y();
        let y = if room > 1 { min_y + random.next_int_bounded(room) } else { min_y };
        let dy = y - self.bounds.min_y;
        self.bounds.shift(0, dy, 0);
        for p in self.pieces.iter_mut() {
            p.base_mut().bounds.shift(0, dy, 0);
        }
    }

    /// `isValid()` (villages override it).
    pub fn is_valid(&self) -> bool {
        self.valid.unwrap_or(true)
    }

    /// `postProcess(world, random, chunkBounds)`: every intersecting piece in order; failures are removed.
    pub fn post_process(&mut self, world: &mut World, random: &JavaRandom, clip: &StructureBox) {
        let mut i = 0;
        while i < self.pieces.len() {
            if self.pieces[i].base().bounds.intersects(clip) && !self.pieces[i].post_process(world, random, clip) {
                self.pieces.remove(i);
            } else {
                i += 1;
            }
        }
    }

    /// `StructureManager.getStartFromNbt(nbt, world)` (`StructureStart.readNbt`): the start class by `id`, its chunk, bounds and
    /// children, then the village's `Valid` flag. A start whose class is not registered is a null in the original's map (a
    /// crash when it is used): not ported.
    pub fn from_nbt(c: &NbtCompound) -> StructureStart {
        let id = nbt_string(c, "id");
        let kind = StartKind::from_id(&id).unwrap_or_else(|| panic!("Skipping Structure with id {id}: a start without a class is not ported"));
        let bounds = match c.get("BB") {
            Some(Nbt::IntArray(a)) => StructureBox::from_int_array(a),
            None => StructureBox::from_int_array(&[]),
            Some(other) => panic!("Reading NBT data: BB is {other:?}, not an int array (ClassCastException)"),
        };
        let mut pieces = Vec::new();
        if let Some(list) = c.get_list("Children") {
            for e in &list.elements {
                let Nbt::Compound(pc) = e else { panic!("Reading NBT data: a child of {id} is not a compound (ClassCastException)") };
                pieces.push(Piece::from_nbt(pc));
            }
        }
        // (VOX hostile villages: the pieces that have not been post-processed yet know their village's start chunk again, so a hostile village stays
        // hostile across a save: `start` is in memory only and `create_start` sets it)
        if kind == StartKind::Village {
            for p in pieces.iter_mut() {
                if let Piece::Village(v) = p {
                    v.start = Some((nbt_int(c, "ChunkX"), nbt_int(c, "ChunkZ")));
                }
            }
        }
        // readValidityNbt: only the village's start has one
        let valid = if kind == StartKind::Village { Some(nbt_bool(c, "Valid")) } else { None };
        StructureStart { kind, chunk_x: nbt_int(c, "ChunkX"), chunk_z: nbt_int(c, "ChunkZ"), pieces, bounds, valid }
    }

    /// `toNbt(chunkX, chunkZ)`.
    pub fn to_nbt(&self, chunk_x: i32, chunk_z: i32) -> NbtCompound {
        let mut c = NbtCompound::new();
        c.put("id", Nbt::String(JString::from(self.kind.id())));
        c.put("ChunkX", Nbt::Int(chunk_x));
        c.put("ChunkZ", Nbt::Int(chunk_z));
        c.put("BB", self.bounds.to_nbt());
        let mut children = NbtList::new();
        for p in &self.pieces {
            children.add(Nbt::Compound(p.to_nbt()));
        }
        c.put("Children", Nbt::List(children));
        // writeValidityNbt
        if let Some(v) = self.valid {
            c.put("Valid", Nbt::Byte(v as i8));
        }
        c
    }
}

/// `ChunkPos.toLong(x, z)`.
pub fn chunk_key(x: i32, z: i32) -> i64 {
    (x as i64 & 0xFFFF_FFFF) | (z as i64 & 0xFFFF_FFFF) << 32
}

/// A `StructureFeature`: its own carver Random and the map of starts (`HashMap<Long, StructureStart>`, in JDK 8
/// iteration order: population visits starts in that order).
pub struct StructureFeature {
    pub kind: StartKind,
    pub random: JavaRandom,
    /// chunk key -> index into `starts`
    map: JavaHashMap<usize, i64>,
    pub starts: Vec<StructureStart>,
    /// Strongholds: `positionsFound`, `positions` (3 chunks), `spread` (changed while finding them).
    stronghold_positions: Option<Vec<(i32, i32)>>,
    stronghold_spread: i32,
    /// Audit 1125 M3 (extension `worldgen`): the positions are kept in the saved data and never found again with another config's biomes.
    pin_positions: bool,
    /// The positions in `stronghold_positions` are the pinned ones (found under `pin_positions`, or read from the saved data).
    positions_pinned: bool,
    /// `SavedFeatureData.features` (the compound "Features" of `data/<name>.dat`: every start as `toNbt` last wrote it, under
    /// "[chunkX,chunkZ]") and whether it is dirty (`markDirty` by `saveStructure`; cleared by `SavedDataStorage.save()`).
    features: NbtCompound,
    dirty: bool,
    /// The options of the generator-settings string (superflat worlds); the defaults for the overworld's own.
    opts: StructOptions,
    /// False: no new starts are made (starts already saved keep placing their pieces). `GenConfig.structures`.
    enabled: bool,
    /// Extension `worldgen` (WG-C3): the blend context of the world. A new start is not made where a foreign (old) chunk is within
    /// reach of its pieces, so the seam never cuts a structure. `None` = vanilla.
    blend: Option<std::sync::Arc<crate::blend::BlendContext>>,
    /// ST-4: the custom structures of the world's content packs (villages and the standalone feature); `None` = vanilla.
    custom_structs: Option<std::sync::Arc<custom::CustomStructures>>,
    /// ST-4: the standalone structure the start being made is for.
    pending_custom: Option<std::sync::Arc<custom::PreparedStructure>>,
    /// STRUCTURES-1: standalone structures (by key) that make no NEW starts (the active config has the built-in ruins off); the starts already
    /// saved keep placing their pieces.
    no_start_keys: Vec<String>,
    /// Studio audit C: the biomes (id, may start) whose own surface ruins switch replaces the built-in surface ruins' biome lists.
    ruin_biomes: Vec<(i32, bool)>,
}

/// The constructor options of the structure features (`VillageStructure(Map)`, `MineshaftStructure(Map)`,
/// `StrongholdStructure(Map)`, `TempleStructure(Map)`) and their defaults.
#[derive(Clone, Debug)]
pub struct StructOptions {
    /// Villages and temples: the size of a region in chunks (`distance`).
    pub distance: i32,
    /// Villages and temples: the gap between a start chunk and its region's edge (8).
    pub min_gap: i32,
    /// Mineshafts: `spawnChance`.
    pub chance: f64,
    /// Villages: `size`.
    pub village_size: i32,
    /// Strongholds: `distance` (the ring's scale) and `count` (the length of `positions`).
    pub stronghold_distance: f64,
    pub stronghold_count: usize,
    /// WG-F4: the custom biomes (ids) that may start each structure. Empty = vanilla: only the vanilla biomes.
    pub custom: CustomStarts,
}

/// WG-F4: which custom biomes allow which structures (`BandBiome::structures`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CustomStarts {
    /// (biome id, desert-style village).
    pub villages: Vec<(i32, bool)>,
    pub desert_temples: Vec<i32>,
    pub jungle_temples: Vec<i32>,
    pub witch_huts: Vec<i32>,
    pub strongholds: Vec<i32>,
}

impl CustomStarts {
    pub fn from_config(cfg: &crate::gen_config::GenConfig) -> Self {
        let mut c = Self::default();
        for b in &cfg.band_biomes {
            let s = &b.structures;
            if s.villages {
                c.villages.push((b.id, b.kind == crate::gen_config::BiomeKind::Desert));
            }
            if s.desert_temple {
                c.desert_temples.push(b.id);
            }
            if s.jungle_temple {
                c.jungle_temples.push(b.id);
            }
            if s.witch_hut {
                c.witch_huts.push(b.id);
            }
            if s.strongholds {
                c.strongholds.push(b.id);
            }
        }
        c
    }

    fn temple_here(&self, id: i32) -> bool {
        self.desert_temples.contains(&id) || self.jungle_temples.contains(&id) || self.witch_huts.contains(&id)
    }

    /// The vanilla biome whose temple a custom biome gets at the start chunk (sx, sz): the kinds the biome allows, taken in turn by a hash of
    /// the chunk (no Random draw, so a biome with one kind is the same every time).
    fn temple_stand_in(&self, id: i32, sx: i32, sz: i32) -> i32 {
        let mut kinds = Vec::with_capacity(3);
        if self.desert_temples.contains(&id) {
            kinds.push(2);
        }
        if self.jungle_temples.contains(&id) {
            kinds.push(21);
        }
        if self.witch_huts.contains(&id) {
            kinds.push(6);
        }
        match kinds.len() {
            0 => id,
            n => kinds[(sx.wrapping_mul(7919) ^ sz.wrapping_mul(104729)).unsigned_abs() as usize % n],
        }
    }
}

impl Default for StructOptions {
    fn default() -> Self {
        StructOptions { distance: 32, min_gap: 8, chance: 0.01, village_size: 0, stronghold_distance: 32.0, stronghold_count: 3, custom: CustomStarts::default() }
    }
}

impl StructureFeature {
    pub fn new(kind: StartKind) -> Self {
        Self {
            kind,
            random: JavaRandom::new(0),
            map: JavaHashMap::new(),
            starts: Vec::new(),
            stronghold_positions: None,
            stronghold_spread: 3,
            pin_positions: false,
            positions_pinned: false,
            features: NbtCompound::new(),
            dirty: false,
            opts: StructOptions::default(),
            enabled: true,
            blend: None,
            custom_structs: None,
            pending_custom: None,
            no_start_keys: Vec::new(),
            ruin_biomes: Vec::new(),
        }
    }

    /// STRUCTURES-1: the standalone structures that make no new starts (see `no_start_keys`).
    pub fn set_no_start_keys(&mut self, keys: Vec<String>) {
        self.no_start_keys = keys;
    }

    /// Studio audit C: the per-biome surface ruins switches of the active config (`crate::structure::ruins::surface_ruin_biomes`).
    pub fn set_ruin_biomes(&mut self, rules: Vec<(i32, bool)>) {
        self.ruin_biomes = rules;
    }

    /// ST-4: the world's custom structures (`None` = vanilla). The pieces of the starts already made are bound to them again.
    pub fn set_custom_structures(&mut self, cs: Option<std::sync::Arc<custom::CustomStructures>>) {
        self.custom_structs = cs;
        self.rebind_custom();
    }

    fn rebind_custom(&mut self) {
        let cs = self.custom_structs.clone();
        for s in &mut self.starts {
            for p in &mut s.pieces {
                if let Piece::Village(v) = p {
                    v.bind(cs.as_deref());
                }
            }
        }
    }

    /// Extension `worldgen` (WG-C3): give the feature the world's blend context (`None`: vanilla).
    pub fn set_blend(&mut self, blend: Option<std::sync::Arc<crate::blend::BlendContext>>) {
        self.blend = blend;
    }

    /// The overworld's feature of `kind` with the numbers of a config (`StructureConfig::default()` is [`StructureFeature::new`]).
    pub fn from_config(kind: StartKind, c: &crate::gen_config::StructureConfig) -> Self {
        let mut f = Self::new(kind);
        f.apply_config(c);
        f
    }

    /// Set the numbers of a config on this feature (its saved starts stay).
    pub fn apply_config(&mut self, c: &crate::gen_config::StructureConfig) {
        let f = self;
        match f.kind {
            StartKind::Mineshaft => {
                f.enabled = c.mineshaft;
                f.opts.chance = c.mineshaft_chance;
            }
            StartKind::Village => {
                f.enabled = c.village;
                f.opts.distance = c.village_distance;
                f.opts.min_gap = c.village_gap;
                f.opts.village_size = c.village_size;
            }
            StartKind::Stronghold => {
                f.enabled = c.stronghold;
                f.opts.stronghold_count = c.stronghold_count;
                f.opts.stronghold_distance = c.stronghold_distance;
                f.stronghold_spread = c.stronghold_spread;
            }
            StartKind::Temple => {
                f.enabled = c.temple;
                f.opts.distance = c.temple_distance;
                f.opts.min_gap = c.temple_gap;
            }
            StartKind::Fortress | StartKind::Custom => {}
        }
    }

    /// WG-F4: the structures the config's custom biomes allow (none for a config without them).
    pub fn apply_custom_biomes(&mut self, cfg: &crate::gen_config::GenConfig) {
        self.opts.custom = CustomStarts::from_config(cfg);
    }

    /// `getName()`: the name of the feature's saved data (`data/<name>.dat`).
    pub fn data_name(&self) -> &'static str {
        self.kind.id()
    }

    /// `SavedData.isDirty()` of the feature's `SavedFeatureData`.
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// `SavedFeatureData.writeNbt`: the `{Features: ...}` compound that goes under "data" in the file.
    pub fn saved_data_nbt(&self) -> NbtCompound {
        let mut c = NbtCompound::new();
        c.put("Features", Nbt::Compound(self.features.clone()));
        // (not vanilla: the stronghold positions of a world with a version store, see `set_pin_positions`)
        if let Some(p) = self.stronghold_positions.as_ref().filter(|_| self.positions_pinned) {
            c.put("Positions", Nbt::IntArray(p.iter().flat_map(|&(x, z)| [x, z]).collect()));
        }
        c
    }

    /// Audit 1125 M3 (extension `worldgen`, for a world with a version store): the stronghold positions are found once, saved with the
    /// feature's data and read back, so a pack switch (other biomes, other `stronghold_*` numbers) never moves them: a position that
    /// moved would be a start whose chunks are all old (populated), a stronghold that is never built, with an eye of ender leading to it.
    pub fn set_pin_positions(&mut self, on: bool) {
        self.pin_positions = on;
    }

    /// `SavedDataStorage.save()` wrote the data: `setDirty(false)` (whether or not the file was written).
    pub fn clear_dirty(&mut self) {
        self.dirty = false;
    }

    /// `loadSavedData(world)` when the file exists: `SavedFeatureData.readNbt(data)` (`features = data.getCompound("Features")`),
    /// then every compound child with `ChunkX` and `ChunkZ` becomes a start in `structures`, in the compound's iteration order.
    pub fn load_saved_data(&mut self, data: &NbtCompound) {
        self.features = data.get_compound("Features").cloned().unwrap_or_default();
        // (read whether or not `set_pin_positions` came first: only a pinned world ever wrote it)
        if self.kind == StartKind::Stronghold {
            if let Some(Nbt::IntArray(p)) = data.get("Positions") {
                self.stronghold_positions = Some((0..p.len() / 2).map(|i| (p[2 * i], p[2 * i + 1])).collect());
                self.positions_pinned = true;
            }
        }
        let compounds: Vec<&NbtCompound> = self.features.iter().filter_map(|(_, v)| if let Nbt::Compound(c) = v { Some(c) } else { None }).collect();
        let mut loaded = Vec::new();
        for c in compounds {
            if c.contains("ChunkX") && c.contains("ChunkZ") {
                loaded.push(StructureStart::from_nbt(c));
            }
        }
        for start in loaded {
            self.push_start(start);
        }
        self.rebind_custom();
    }

    /// A start in `structures` (the map entry of its chunk).
    pub(crate) fn push_start(&mut self, start: StructureStart) {
        let key = chunk_key(start.chunk_x, start.chunk_z);
        self.starts.push(start);
        self.map.insert(key, self.starts.len() - 1);
    }

    /// Forgets the loaded starts and the saved data, as if the file had never been read (the `structures` map is cleared, not
    /// replaced: its table keeps its size). The stronghold positions found so far stay.
    pub fn unload_saved_data(&mut self) {
        self.map.clear();
        self.starts.clear();
        self.features = NbtCompound::new();
        self.dirty = false;
    }

    /// `saveStructure(chunkX, chunkZ, structure)`: `savedData.put(structure.toNbt(chunkX, chunkZ), chunkX, chunkZ)` and `markDirty()`.
    fn save_structure(&mut self, index: usize) {
        let s = &self.starts[index];
        let (cx, cz) = (s.chunk_x, s.chunk_z);
        let nbt = s.to_nbt(cx, cz);
        self.features.put(format!("[{cx},{cz}]").as_str(), Nbt::Compound(nbt));
        self.dirty = true;
    }

    /// The feature made with the options map of a generator-settings string (the `Map` constructors of the structure classes).
    /// `Fortress` has none.
    pub fn with_options(kind: StartKind, options: &std::collections::BTreeMap<String, String>) -> Self {
        use crate::flat::{parse_double_min, parse_double_or, parse_int_min};
        let mut f = Self::new(kind);
        for (k, v) in options {
            match (kind, k.as_str()) {
                (StartKind::Village, "size") => f.opts.village_size = parse_int_min(v, f.opts.village_size, 0),
                (StartKind::Village, "distance") | (StartKind::Temple, "distance") => f.opts.distance = parse_int_min(v, f.opts.distance, 8 + 1),
                (StartKind::Mineshaft, "chance") => f.opts.chance = parse_double_or(v, f.opts.chance),
                (StartKind::Stronghold, "distance") => f.opts.stronghold_distance = parse_double_min(v, f.opts.stronghold_distance, 1.0),
                (StartKind::Stronghold, "count") => f.opts.stronghold_count = parse_int_min(v, f.opts.stronghold_count as i32, 1) as usize,
                (StartKind::Stronghold, "spread") => f.stronghold_spread = parse_int_min(v, f.stronghold_spread, 1),
                _ => {}
            }
        }
        f
    }

    /// The start chunks in the map's iteration order.
    pub fn start_chunks(&self) -> Vec<(i32, i32)> {
        self.in_map_order().iter().map(|&i| (self.starts[i].chunk_x, self.starts[i].chunk_z)).collect()
    }

    /// The starts in the map's iteration order.
    pub fn in_map_order(&self) -> Vec<usize> {
        self.map.values().copied().collect()
    }

    /// `Generator.place(source, world, chunkX, chunkZ, blocks)`: the 17x17 chunks around, each with the carver
    /// Random seeded from the world seed, then `StructureFeature.place` per start chunk.
    pub fn generate(&mut self, seed: i64, chunk_x: i32, chunk_z: i32, ctx: &mut StartContext) {
        let range = 8;
        self.random.set_seed(seed);
        let a = self.random.next_long();
        let b = self.random.next_long();
        for sx in chunk_x - range..=chunk_x + range {
            for sz in chunk_z - range..=chunk_z + range {
                let ka = (sx as i64).wrapping_mul(a);
                let kb = (sz as i64).wrapping_mul(b);
                self.random.set_seed(ka ^ kb ^ seed);
                self.place_start(sx, sz, ctx);
            }
        }
    }

    /// `StructureFeature.findNearestPosition(world, x, y, z)`: the carver Random is seeded as `place` does for the chunk the
    /// position is in, that chunk's start is made if it has one, then the nearest valid start's first piece's centre (squared
    /// distance in `int` arithmetic, the first of equals); failing that the nearest potential position (strongholds: the
    /// centres of their chunks at y 64).
    pub fn find_nearest_position(&mut self, ctx: &mut StartContext, x: i32, y: i32, z: i32) -> Option<(i32, i32, i32)> {
        let seed = ctx.seed;
        self.random.set_seed(seed);
        let a = self.random.next_long();
        let b = self.random.next_long();
        let ka = ((x >> 4) as i64).wrapping_mul(a);
        let kb = ((z >> 4) as i64).wrapping_mul(b);
        self.random.set_seed(ka ^ kb ^ seed);
        self.place_start(x >> 4, z >> 4, ctx);
        let dist2 = |px: i32, py: i32, pz: i32| {
            let (dx, dy, dz) = (px.wrapping_sub(x), py.wrapping_sub(y), pz.wrapping_sub(z));
            dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy)).wrapping_add(dz.wrapping_mul(dz)) as f64
        };
        let mut best = f64::MAX;
        let mut found = None;
        for i in self.in_map_order() {
            let s = &self.starts[i];
            // (a stronghold start in a chunk that is never built, saved before the rule existed, is not a place an eye can lead to)
            if s.is_valid() && !(self.kind == StartKind::Stronghold && ctx.biome_source.beta_skips_structures(s.chunk_x, s.chunk_z)) {
                let (cx, cy, cz) = s.pieces[0].center_pos();
                let d = dist2(cx, cy, cz);
                if d < best {
                    best = d;
                    found = Some((cx, cy, cz));
                }
            }
        }
        if found.is_some() {
            return found;
        }
        if self.kind == StartKind::Stronghold {
            let mut near = None;
            // (`getPotentialPositions`: the chunks found so far; none when every chunk asked about was a loaded start)
            for &(px, pz) in self.stronghold_positions.iter().flatten() {
                if ctx.biome_source.beta_skips_structures(px, pz) {
                    continue;
                }
                let (cx, cy, cz) = ((px << 4) + 8, 64, (pz << 4) + 8);
                let d = dist2(cx, cy, cz);
                if d < best {
                    best = d;
                    near = Some((cx, cy, cz));
                }
            }
            return near;
        }
        None
    }

    /// `/locate` (COMMANDS, the `modern_commands` extension; not vanilla): the start chunk of this feature nearest to the chunk (`cx`, `cz`), within `radius`
    /// chunks, that `accept` takes (the temple generator's chunks are told apart by their biome). The chunks are asked in square rings outward, each as
    /// `generate` asks it (the carver Random seeded for it, the first draw, then `is_feature_chunk`); the ring after the first hit is looked at too, as a
    /// corner of a ring is farther than the middle of the next. Strongholds are the caller's (`find_nearest_position`).
    pub fn locate_start_chunk(
        &mut self,
        ctx: &mut StartContext,
        cx: i32,
        cz: i32,
        radius: i32,
        accept: &mut dyn FnMut(&mut StartContext, i32, i32) -> bool,
    ) -> Option<(i32, i32)> {
        if !self.enabled || self.kind == StartKind::Stronghold || self.kind == StartKind::Custom {
            return None;
        }
        let seed = ctx.seed;
        let mut best: Option<(i64, (i32, i32))> = None;
        let mut first_ring = None;
        for r in 0..=radius {
            if first_ring.is_some_and(|f| r > f + 1) {
                break;
            }
            let mut ring = Vec::new();
            if r == 0 {
                ring.push((cx, cz));
            } else {
                for d in -r..=r {
                    ring.push((cx + d, cz - r));
                    ring.push((cx + d, cz + r));
                }
                for d in -r + 1..r {
                    ring.push((cx - r, cz + d));
                    ring.push((cx + r, cz + d));
                }
            }
            for (sx, sz) in ring {
                self.random.set_seed(seed);
                let a = self.random.next_long();
                let b = self.random.next_long();
                self.random.set_seed((sx as i64).wrapping_mul(a) ^ (sz as i64).wrapping_mul(b) ^ seed);
                self.random.next_int();
                if self.is_feature_chunk(sx, sz, ctx) && accept(ctx, sx, sz) {
                    let (dx, dz) = ((sx - cx) as i64, (sz - cz) as i64);
                    let d2 = dx * dx + dz * dz;
                    if best.is_none_or(|(bd, _)| d2 < bd) {
                        best = Some((d2, (sx, sz)));
                    }
                    first_ring.get_or_insert(r);
                }
            }
        }
        best.map(|b| b.1)
    }

    /// `StructureFeature.place(world, startChunkX, startChunkZ, chunkX, chunkZ, blocks)`.
    fn place_start(&mut self, sx: i32, sz: i32, ctx: &mut StartContext) {
        let key = chunk_key(sx, sz);
        if self.map.get(&key).is_some() || !self.enabled {
            return;
        }
        self.random.next_int();
        if self.is_feature_chunk(sx, sz, ctx) {
            // a chunk the Beta populator of a structure-less region fills never places a piece: a start there would never be built (and for a
            // stronghold, an eye of ender would lead to it)
            if ctx.biome_source.beta_skips_structures(sx, sz) {
                return;
            }
            // chunk blending: no new start within reach of a chunk the previous config made (its pieces would be cut at the seam).
            // Strongholds are exempt: their three positions are fixed and a lost one cannot come back (the End must stay reachable).
            if self.kind != StartKind::Stronghold && self.blend.as_ref().is_some_and(|b| b.blocks_new_start(sx, sz)) {
                return;
            }
            let start = self.create_start(sx, sz, ctx);
            self.starts.push(start);
            self.map.insert(key, self.starts.len() - 1);
            self.save_structure(self.starts.len() - 1);
        }
    }

    fn is_feature_chunk(&mut self, sx: i32, sz: i32, ctx: &mut StartContext) -> bool {
        match self.kind {
            StartKind::Mineshaft => mineshaft::is_feature_chunk(&self.random, sx, sz, self.opts.chance),
            // VillageStructure: one per 32x32-chunk region at a chunk chosen with the world's Random, if the 1x1
            // area there is plains or desert
            StartKind::Village => {
                // ST-4: the Studio's test bed forces one village at one chunk
                if let Some(at) = self.custom_structs.as_ref().and_then(|c| c.test_bed.as_ref()).and_then(|b| b.village_chunk) {
                    return sx == at.0 && sz == at.1 && ctx.biome_source.is_biome_within(sx * 16 + 8, sz * 16 + 8, 0, &village_biomes(&self.opts.custom));
                }
                let (a, b) = grid_chunk(ctx, sx, sz, self.opts.distance, self.opts.min_gap, 10387312);
                sx == a && sz == b && ctx.biome_source.is_biome_within(sx * 16 + 8, sz * 16 + 8, 0, &village_biomes(&self.opts.custom))
            }
            // TempleStructure: the same grid (other salt), in desert, desert hills, jungle, jungle hills, swampland
            StartKind::Temple => {
                let (a, b) = grid_chunk(ctx, sx, sz, self.opts.distance, self.opts.min_gap, 14357617);
                if sx == a && sz == b {
                    let id = ctx.biome_source.get_biome(sx * 16 + 8, sz * 16 + 8).id;
                    [2, 17, 21, 22, 6].contains(&id) || self.opts.custom.temple_here(id)
                } else {
                    false
                }
            }
            StartKind::Stronghold => {
                if self.stronghold_positions.is_none() {
                    self.stronghold_positions = Some(stronghold_positions(
                        ctx,
                        &mut self.stronghold_spread,
                        self.opts.stronghold_count,
                        self.opts.stronghold_distance,
                        &self.opts.custom.strongholds,
                    ));
                    if self.pin_positions {
                        self.positions_pinned = true;
                        self.dirty = true;
                    }
                }
                self.stronghold_positions.as_ref().unwrap().iter().any(|&(x, z)| x == sx && z == sz)
            }
            StartKind::Fortress => fortress::is_feature_chunk(&self.random, ctx.seed, sx, sz),
            StartKind::Custom => {
                self.pending_custom = self.standalone_here(sx, sz, ctx);
                self.pending_custom.is_some()
            }
        }
    }

    /// ST-4: the standalone structure that has its start at chunk (sx, sz), if any (the first in pack order).
    fn standalone_here(&self, sx: i32, sz: i32, ctx: &mut StartContext) -> Option<std::sync::Arc<custom::PreparedStructure>> {
        let cs = self.custom_structs.clone()?;
        if let Some(bed) = &cs.test_bed {
            let (key, at) = bed.standalone_at.as_ref()?;
            return if (sx, sz) == *at { cs.get(key).cloned() } else { None };
        }
        cs.items
            .iter()
            .find(|p| {
                // (the per-biome switches apply to the built-in surface ruins only; a pack's structure keeps its own list)
                let rules: &[(i32, bool)] = if !self.ruin_biomes.is_empty() && ruins::is_surface_key(&p.key) { &self.ruin_biomes } else { &[] };
                !p.is_village() && !self.no_start_keys.contains(&p.key) && custom::is_start_chunk_with(p, sx, sz, ctx, rules)
            })
            .cloned()
    }

    fn create_start(&mut self, sx: i32, sz: i32, ctx: &mut StartContext) -> StructureStart {
        match self.kind {
            StartKind::Mineshaft => mineshaft::create_start(&self.random, sx, sz),
            StartKind::Stronghold => stronghold::create_start(&self.random, sx, sz),
            // world.getBiome(x, z) of the chunk being generated: the biome source's
            StartKind::Temple => {
                let biome = ctx.biome_source.get_biome(sx * 16 + 8, sz * 16 + 8).id;
                let biome = self.opts.custom.temple_stand_in(biome, sx, sz);
                temple::create_start(&self.random, sx, sz, biome)
            }
            StartKind::Village => village::create_start(&self.random, sx, sz, ctx.biome_source, self.opts.village_size, &self.opts.custom.villages, self.custom_structs.as_deref()),
            StartKind::Fortress => fortress::create_start(&self.random, sx, sz),
            StartKind::Custom => {
                let ps = self.pending_custom.take().expect("a custom start is made for a structure that was found");
                custom::create_start(&self.random, sx, sz, &ps)
            }
        }
    }

    /// `StructureFeature.place(world, random, chunkX, chunkZ)` (population): every valid start whose bounds meet
    /// the 16x16 columns from (chunkX * 16 + 8, chunkZ * 16 + 8) post-processes them; true if any did.
    ///
    /// The feature stays in the world while its starts place (vanilla's `for (var9 : structures.values())`): a chunk the placing reads
    /// or fills generates, and its `getChunk` scan reaches this feature again. As in Java, such a scan that makes a NEW start modifies
    /// the map under the running iterator: the next `next()` throws `ConcurrentModificationException` (a crash in the original too),
    /// unless the iteration was at its last start.
    pub fn place_in_chunk(world: &mut World, feature: usize, random: &JavaRandom, chunk_x: i32, chunk_z: i32) -> bool {
        fn this(world: &mut World, feature: usize) -> &mut StructureFeature {
            world.source.as_mut().expect("the chunk source").structures[feature].as_mut().expect("the structure feature")
        }
        let x = (chunk_x << 4) + 8;
        let z = (chunk_z << 4) + 8;
        let mut any = false;
        let order = this(world, feature).in_map_order();
        // (`modCount` as the iterator saw it: only a put changes it here, and a start is never put twice)
        let expected = this(world, feature).starts.len();
        for (k, i) in order.into_iter().enumerate() {
            let f = this(world, feature);
            if k > 0 && f.starts.len() != expected {
                panic!("ConcurrentModificationException: a structure start was made while the feature placed its starts (the original crashes here too)");
            }
            let s = &f.starts[i];
            if s.is_valid() && s.bounds.intersects_xz(x, z, x + 15, z + 15) {
                // `StructureStart.postProcess`: the pieces stay in the start while they place (the iterator over `components`), so a nested
                // population that reaches this start again finds them and places them too. A piece is cloned for its own placing (the
                // world is borrowed mutably meanwhile) and put back; a nested placing of that very piece is lost (the original shares one object).
                let clip = StructureBox::columns(x, z, x + 15, z + 15);
                let mut j = 0;
                let mut size = this(world, feature).starts[i].pieces.len();
                while j < this(world, feature).starts[i].pieces.len() {
                    if this(world, feature).starts[i].pieces.len() != size {
                        panic!("ConcurrentModificationException: a structure piece was removed while its start placed them (the original crashes here too)");
                    }
                    let st = &this(world, feature).starts[i];
                    if !st.pieces[j].base().bounds.intersects(&clip) {
                        j += 1;
                        continue;
                    }
                    let mut piece = st.pieces[j].clone();
                    #[cfg(test)]
                    nested_tests::PLACING.with(|c| c.set(c.get() + 1));
                    #[cfg(test)]
                    if nested_tests::PLACING.with(|c| c.get()) > 1 {
                        nested_tests::REENTERED.with(|c| c.set(c.get() + 1));
                    }
                    #[cfg(test)]
                    if let Some((nx, nz)) = nested_tests::NESTED.with(|c| c.take()) {
                        let span = nested_tests::SPAN.with(|c| c.get());
                        for dx in 0..span {
                            for dz in 0..span {
                                world.load_chunk(nx + dx, nz + dz);
                            }
                        }
                    }
                    let keep = piece.post_process(world, random, &clip);
                    #[cfg(test)]
                    nested_tests::PLACING.with(|c| c.set(c.get() - 1));
                    let st = &mut this(world, feature).starts[i];
                    if st.pieces.len() != size {
                        panic!("ConcurrentModificationException: a structure piece was removed while its start placed them (the original crashes here too)");
                    }
                    if keep {
                        st.pieces[j] = piece;
                        j += 1;
                    } else {
                        st.pieces.remove(j);
                        size -= 1;
                    }
                }
                any = true;
                this(world, feature).save_structure(i);
            }
        }
        any
    }
}

/// What start creation reads from the world: the seed, the biome source (temples, villages, strongholds) and the
/// world's shared Random (`World.setRandomSeed` reseeds it; it is otherwise unseeded and not modelled - this stands
/// in for it while it is reseeded).
pub struct StartContext<'a> {
    pub seed: i64,
    pub biome_source: &'a mut crate::biome_source::BiomeSource,
    pub world_random: &'a JavaRandom,
}

/// `World.setRandomSeed(x, z, salt)` then the grid choice of villages and temples: the chunk of the
/// `distance`-sized region (negative coordinates shifted first) plus `nextInt(distance - minDistance)` twice.
fn grid_chunk(ctx: &mut StartContext, x: i32, z: i32, distance: i32, min_distance: i32, salt: i32) -> (i32, i32) {
    let (mut cx, mut cz) = (x, z);
    if cx < 0 {
        cx -= distance - 1;
    }
    if cz < 0 {
        cz -= distance - 1;
    }
    let mut a = cx / distance;
    let mut b = cz / distance;
    let seed = (a as i64)
        .wrapping_mul(341873128712)
        .wrapping_add((b as i64).wrapping_mul(132897987541))
        .wrapping_add(ctx.seed)
        .wrapping_add(salt as i64);
    ctx.world_random.set_seed(seed);
    a *= distance;
    b *= distance;
    a += ctx.world_random.next_int_bounded(distance - min_distance);
    b += ctx.world_random.next_int_bounded(distance - min_distance);
    (a, b)
}

/// Plains, desert and the custom biomes that allow villages (WG-F4).
fn village_biomes(custom: &CustomStarts) -> Vec<i32> {
    let mut v = vec![1, 2];
    v.extend(custom.villages.iter().map(|c| c.0));
    v
}

/// `Math.round(double)` (JDK 8: `floor(a + 0.5)`, with 0.49999999999999994 rounding to 0).
fn java_round(a: f64) -> i64 {
    if a == 0.49999999999999994 { 0 } else { (a + 0.5).floor() as i64 }
}

/// Whether chunk (x, z) or one 8 chunks away (the reach of a stronghold's pieces) is populated by Beta with structures off.
fn beta_zone_near(ctx: &mut StartContext, x: i32, z: i32) -> bool {
    const REACH: i32 = 8;
    [(0, 0), (-REACH, -REACH), (0, -REACH), (REACH, -REACH), (-REACH, 0), (REACH, 0), (-REACH, REACH), (0, REACH), (REACH, REACH)].iter().any(|&(dx, dz)| ctx.biome_source.beta_skips_structures(x + dx, z + dz))
}

/// `StrongholdStructure.isFeatureChunk`'s position search: 3 strongholds on a ring at 32 chunks (scaled by 1.25 plus
/// a random part), moved to a valid biome within 112 blocks by `findBiome`. Vanilla quirk kept: the ring grows when
/// the stronghold index equals `spread` (never, with 3 strongholds and spread 3).
fn stronghold_positions(ctx: &mut StartContext, spread: &mut i32, count: usize, distance: f64, custom: &[i32]) -> Vec<(i32, i32)> {
    let mut valid = vec![2, 4, 3, 6, 5, 12, 13, 17, 18, 20, 21, 22];
    valid.extend_from_slice(custom);
    let random = JavaRandom::new(ctx.seed);
    let mut angle = random.next_double() * std::f64::consts::PI * 2.0;
    let mut ring = 1;
    let mut out = Vec::new();
    for i in 0..count as i32 {
        let d = (1.25 * ring as f64 + random.next_double()) * (distance * ring as f64);
        let mut x = java_round(mc_jvm::java_math::cos(angle) * d) as i32;
        let mut z = java_round(mc_jvm::java_math::sin(angle) * d) as i32;
        if let Some((bx, bz)) = ctx.biome_source.find_biome((x << 4) + 8, (z << 4) + 8, 112, &valid, &random) {
            x = bx >> 4;
            z = bz >> 4;
        }
        // Audit 1125 M2: a position in (or within reach of) the core of a Beta region without structures would be a start that is never built:
        // it moves outward along its direction to the first spot clear of the core (none within 1024 chunks: the stronghold is skipped)
        let mut keep = true;
        if beta_zone_near(ctx, x, z) {
            let len = (f64::from(x) * f64::from(x) + f64::from(z) * f64::from(z)).sqrt().max(1.0);
            let (ux, uz) = (f64::from(x) / len, f64::from(z) / len);
            let step = |k: i32| (x + java_round(ux * f64::from(k) * 4.0) as i32, z + java_round(uz * f64::from(k) * 4.0) as i32);
            match (1..=256).map(step).find(|&(mx, mz)| !beta_zone_near(ctx, mx, mz)) {
                Some((mut mx, mut mz)) => {
                    if let Some((bx, bz)) = ctx.biome_source.find_biome((mx << 4) + 8, (mz << 4) + 8, 112, &valid, &random) {
                        if !beta_zone_near(ctx, bx >> 4, bz >> 4) {
                            (mx, mz) = (bx >> 4, bz >> 4);
                        }
                    }
                    (x, z) = (mx, mz);
                }
                None => keep = false,
            }
        }
        if keep {
            out.push((x, z));
        }
        angle += std::f64::consts::PI * 2.0 * ring as f64 / *spread as f64;
        if i == *spread {
            ring += 2 + random.next_int_bounded(5);
            *spread = *spread + 1 + random.next_int_bounded(2);
        }
    }
    out
}

#[cfg(test)]
mod f4_tests;
#[cfg(test)]
mod nested_tests;
#[cfg(test)]
mod audit_1125_tests;
