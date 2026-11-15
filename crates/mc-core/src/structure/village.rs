//! Villages (`VillageStructure.Start` + `VillagePieces`), bug-for-bug.
//!
//! Vanilla behaviour kept: the start piece (the well) is made with a null start, so it is never a desert variant
//! (desert villages have a cobblestone well); roads get their parent's generation depth, so only the 112-block
//! distance limit ends a village; small houses skip the minimum-height check; the start is valid only with more than
//! two non-road pieces; each building takes its height from the columns of the first chunk box it is post-processed in
//! (`updateHeight`, measured on the box before it moves). Villagers are entities (not ported: recorded in
//! `World::spawned_villagers`).

use super::custom::{self, CustomRef, CustomStructures};
use super::{nbt_bool, nbt_int, nbt_string, Piece, PieceBase, StartKind, StructureBox, StructureStart};
use crate::biome_source::BiomeSource;
use crate::item::{ItemStack, LootEntry};
use crate::loot::{vanilla, SiteLoot};
use crate::nbt::{Nbt, NbtCompound};
use crate::world::World;
use mc_jvm::JavaRandom;

// VOX WP-B: the beds and workstations a village gets under the Balanced Villager Overhaul (nothing while it is off)
mod kit;
// VOX alpha 2 (E5): the hostile village's kit (skulls on the well, the bandits)
mod hostile;

const COBBLESTONE: i32 = 4;
const PLANKS: i32 = 5;
const LOG: i32 = 17;
const DIRT: i32 = 3;
const GRAVEL: i32 = 13;
const SANDSTONE: i32 = 24;
const WOOL: i32 = 35;
const DOUBLE_STONE_SLAB: i32 = 43;
const STONE_SLAB: i32 = 44;
const BOOKSHELF: i32 = 47;
const TORCH: i32 = 50;
const OAK_STAIRS: i32 = 53;
const CRAFTING_TABLE: i32 = 58;
const WHEAT: i32 = 59;
const FARMLAND: i32 = 60;
const FURNACE: i32 = 61;
const WOODEN_DOOR: i32 = 64;
const LADDER: i32 = 65;
const STONE_STAIRS: i32 = 67;
const WOODEN_PRESSURE_PLATE: i32 = 72;
const FENCE: i32 = 85;
const IRON_BARS: i32 = 101;
const GLASS_PANE: i32 = 102;
const SANDSTONE_STAIRS: i32 = 128;
const CARROTS: i32 = 141;
const POTATOES: i32 = 142;
const FLOWING_WATER: i32 = 8;
const FLOWING_LAVA: i32 = 10;

/// Plains and desert (`VillageStructure.VALID_BIOMES`).
const VALID_BIOMES: [i32; 2] = [1, 2];

pub const BLACKSMITH_LOOT: [(i32, i32, i32, i32, i32); 17] = [
    (264, 0, 1, 3, 3),
    (265, 0, 1, 5, 10),
    (266, 0, 1, 3, 5),
    (297, 0, 1, 3, 15),
    (260, 0, 1, 3, 15),
    (257, 0, 1, 1, 5),
    (267, 0, 1, 1, 5),
    (307, 0, 1, 1, 5),
    (306, 0, 1, 1, 5),
    (308, 0, 1, 1, 5),
    (309, 0, 1, 1, 5),
    (49, 0, 3, 7, 5),
    (6, 0, 3, 7, 5),
    (329, 0, 1, 1, 3),
    (417, 0, 1, 1, 1),
    (418, 0, 1, 1, 1),
    (419, 0, 1, 1, 1),
];

/// `MathHelper.nextInt(random, min, max)`.
fn next_int(random: &JavaRandom, min: i32, max: i32) -> i32 {
    if min >= max { min } else { random.next_int_bounded(max - min + 1) + min }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Start,
    Well,
    Road,
    SmallHouse,
    PriestHouse,
    LibrarianHouse,
    FarmerHouse,
    ButcherHouse,
    DoubleFarm,
    Farm,
    BlacksmithHouse,
    LargeHouse,
    LampPost,
    /// ST-4: a house or structure from a content pack's schematic (`custom` of the piece says which).
    Custom,
}

impl Kind {
    fn from_id(id: &str) -> Option<Self> {
        Some(match id {
            "ViBH" => Kind::LibrarianHouse,
            "ViDF" => Kind::DoubleFarm,
            "ViF" => Kind::Farm,
            "ViL" => Kind::LampPost,
            "ViPH" => Kind::ButcherHouse,
            "ViSH" => Kind::SmallHouse,
            "ViSmH" => Kind::FarmerHouse,
            "ViST" => Kind::PriestHouse,
            "ViS" => Kind::BlacksmithHouse,
            "ViStart" => Kind::Start,
            "ViSR" => Kind::Road,
            "ViTRH" => Kind::LargeHouse,
            "ViW" => Kind::Well,
            "McsC" => Kind::Custom,
            _ => return None,
        })
    }

    fn id(self) -> &'static str {
        match self {
            Kind::LibrarianHouse => "ViBH",
            Kind::DoubleFarm => "ViDF",
            Kind::Farm => "ViF",
            Kind::LampPost => "ViL",
            Kind::ButcherHouse => "ViPH",
            Kind::SmallHouse => "ViSH",
            Kind::FarmerHouse => "ViSmH",
            Kind::PriestHouse => "ViST",
            Kind::BlacksmithHouse => "ViS",
            Kind::Start => "ViStart",
            Kind::Road => "ViSR",
            Kind::LargeHouse => "ViTRH",
            Kind::Well => "ViW",
            Kind::Custom => "McsC",
        }
    }
}

/// A `VillagePiece` of any kind with the fields its subclass adds.
#[derive(Clone, Debug)]
pub struct VillagePiece {
    pub kind: Kind,
    pub base: PieceBase,
    pub hpos: i32,
    pub village_count: i32,
    pub desert: bool,
    /// Blacksmith: `hasChest`.
    pub has_chest: bool,
    /// Farms: crop blocks (CA..CD).
    pub crops: [i32; 4],
    /// Farmer house: `lowCeiling` (C) and `tablePosition` (T).
    pub low_ceiling: bool,
    pub table_position: i32,
    /// Small house: `terrace`.
    pub terrace: bool,
    /// Road: `length`.
    pub length: i32,
    /// Kind `Custom`: the structure (ST-4).
    pub custom: Option<CustomRef>,
    /// VOX hostile villages (E5): the chunk its village starts in (in memory only, set by `create_start`), and whether the village was found hostile
    /// (decided at the piece's first post-process; saved as `VoxHostile` only when true, so a vanilla village's NBT is untouched).
    pub start: Option<(i32, i32)>,
    pub hostile: bool,
}

impl VillagePiece {
    fn new(kind: Kind, depth: i32, desert: bool, bounds: StructureBox, facing: i32) -> Self {
        let mut base = PieceBase::new(depth, bounds);
        base.facing = facing;
        Self {
            kind,
            base,
            hpos: -1,
            village_count: 0,
            desert,
            has_chest: false,
            crops: [0; 4],
            low_ceiling: false,
            table_position: 0,
            terrace: false,
            length: 0,
            custom: None,
            start: None,
            hostile: false,
        }
    }

    /// A piece of a custom structure (ST-4).
    pub fn new_custom(custom: CustomRef, depth: i32, desert: bool, bounds: StructureBox, facing: i32) -> Self {
        let mut p = Self::new(Kind::Custom, depth, desert, bounds, facing);
        p.custom = Some(custom);
        p
    }

    /// Give a custom piece its structure again (after a load, or when the world's packs changed); None: the piece places nothing.
    pub fn bind(&mut self, cs: Option<&CustomStructures>) {
        if let Some(c) = self.custom.as_mut() {
            c.def = cs.and_then(|cs| cs.get(&c.key)).cloned();
        }
    }

    pub fn base(&self) -> &PieceBase {
        &self.base
    }

    pub fn base_mut(&mut self) -> &mut PieceBase {
        &mut self.base
    }

    /// `StructureManager.getPieceFromNbt` for the ids `VillagePieces.register` registered: the class's no-argument constructor,
    /// then `VillagePiece.readNbt` (HPos, VCount, Desert) and the class's own.
    pub fn from_nbt(id: &str, c: &NbtCompound) -> Option<Self> {
        let kind = Kind::from_id(id)?;
        let base = PieceBase::from_nbt(c);
        let mut p = Self::new(kind, base.depth, nbt_bool(c, "Desert"), base.bounds, base.facing);
        p.hpos = nbt_int(c, "HPos");
        p.village_count = nbt_int(c, "VCount");
        p.hostile = nbt_bool(c, "VoxHostile");
        match kind {
            Kind::BlacksmithHouse => p.has_chest = nbt_bool(c, "Chest"),
            Kind::DoubleFarm => p.crops = [nbt_int(c, "CA"), nbt_int(c, "CB"), nbt_int(c, "CC"), nbt_int(c, "CD")],
            Kind::Farm => p.crops = [nbt_int(c, "CA"), nbt_int(c, "CB"), 0, 0],
            Kind::FarmerHouse => {
                p.table_position = nbt_int(c, "T");
                p.low_ceiling = nbt_bool(c, "C");
            }
            Kind::SmallHouse => p.terrace = nbt_bool(c, "Terrace"),
            Kind::Road => p.length = nbt_int(c, "Length"),
            Kind::Custom => p.custom = Some(CustomRef { key: nbt_string(c, "CKey"), rot: (nbt_int(c, "CRot") & 3) as u8, mirror: nbt_bool(c, "CMir"), def: None }),
            _ => {}
        }
        Some(p)
    }

    pub fn to_nbt(&self) -> NbtCompound {
        let mut c = self.base.nbt_header(self.kind.id());
        c.put("HPos", Nbt::Int(self.hpos));
        c.put("VCount", Nbt::Int(self.village_count));
        c.put("Desert", Nbt::Byte(self.desert as i8));
        if self.hostile {
            c.put("VoxHostile", Nbt::Byte(1));
        }
        match self.kind {
            Kind::BlacksmithHouse => c.put("Chest", Nbt::Byte(self.has_chest as i8)),
            Kind::DoubleFarm => {
                c.put("CA", Nbt::Int(self.crops[0]));
                c.put("CB", Nbt::Int(self.crops[1]));
                c.put("CC", Nbt::Int(self.crops[2]));
                c.put("CD", Nbt::Int(self.crops[3]));
            }
            Kind::Farm => {
                c.put("CA", Nbt::Int(self.crops[0]));
                c.put("CB", Nbt::Int(self.crops[1]));
            }
            Kind::FarmerHouse => {
                c.put("T", Nbt::Int(self.table_position));
                c.put("C", Nbt::Byte(self.low_ceiling as i8));
            }
            Kind::SmallHouse => c.put("Terrace", Nbt::Byte(self.terrace as i8)),
            Kind::Road => c.put("Length", Nbt::Int(self.length)),
            Kind::Custom => {
                if let Some(cr) = &self.custom {
                    c.put("CKey", Nbt::String(mc_jvm::JString::from(cr.key.as_str())));
                    c.put("CRot", Nbt::Int(cr.rot as i32));
                    c.put("CMir", Nbt::Byte(cr.mirror as i8));
                }
            }
            _ => {}
        }
        c
    }

    /// `pickCrop(random)`: carrots 1/5, potatoes 1/5, else wheat.
    fn pick_crop(random: &JavaRandom) -> i32 {
        match random.next_int_bounded(5) {
            0 => CARROTS,
            1 => POTATOES,
            _ => WHEAT,
        }
    }
}

// ---- generation (start creation)

/// `VillagePieceWeight`.
#[derive(Clone, Debug)]
struct Weight {
    kind: Kind,
    weight: i32,
    generated: i32,
    max: i32,
    /// ST-4: index into the custom structures of the building this slot places instead of (or, with `kind` Custom, besides) the vanilla one.
    custom: Option<usize>,
}

impl Weight {
    fn is_valid(&self) -> bool {
        self.max == 0 || self.generated < self.max
    }
}

/// The `VillagePieces.Start` fields used while the village is laid out, and the pieces list.
struct Gen<'a> {
    biome_source: &'a mut BiomeSource,
    random: &'a JavaRandom,
    size: i32,
    desert: bool,
    weights: Vec<Weight>,
    previous: Option<(Kind, Option<usize>)>,
    /// ST-4: the world's custom structures.
    customs: Option<&'a CustomStructures>,
    start_min: (i32, i32),
    pieces: Vec<VillagePiece>,
    /// Indexes into `pieces`.
    roads: Vec<usize>,
    buildings: Vec<usize>,
    /// The biomes the village may be built over: plains, desert and (WG-F4) the custom biomes that allow villages.
    valid: Vec<i32>,
}

/// `getPieceWeights(random, size)`: the nine building kinds with their weights and random maxima (zero-maximum
/// kinds removed).
fn piece_weights(random: &JavaRandom, size: i32, customs: Option<&CustomStructures>) -> Vec<Weight> {
    let w = |kind, weight, max| Weight { kind, weight, generated: 0, max, custom: None };
    let mut v = vec![
        w(Kind::SmallHouse, 4, next_int(random, 2 + size, 4 + size * 2)),
        w(Kind::PriestHouse, 20, next_int(random, size, 1 + size)),
        w(Kind::LibrarianHouse, 20, next_int(random, size, 2 + size)),
        w(Kind::FarmerHouse, 3, next_int(random, 2 + size, 5 + size * 3)),
        w(Kind::ButcherHouse, 15, next_int(random, size, 2 + size)),
        w(Kind::DoubleFarm, 3, next_int(random, 1 + size, 4 + size)),
        w(Kind::Farm, 3, next_int(random, 2 + size, 4 + size * 2)),
        w(Kind::BlacksmithHouse, 15, next_int(random, 0, 1 + size)),
        w(Kind::LargeHouse, 8, next_int(random, size, 3 + size * 2)),
    ];
    // ST-4: the custom village pieces, after the vanilla draws (no custom piece: no draw, the vanilla village)
    if let Some(cs) = customs {
        let forced_key = cs.test_bed.as_ref().and_then(|b| b.force_piece.as_deref());
        for (i, ps) in cs.items.iter().enumerate().filter(|(_, p)| p.is_village()) {
            let vd = &ps.def.village;
            let forced = forced_key == Some(ps.key.as_str());
            let slot = custom::replaced_kind(&vd.replaces).and_then(|k| v.iter().position(|s| s.kind == k && s.custom.is_none()));
            match slot {
                Some(at) => {
                    v[at].custom = Some(i);
                    if forced {
                        v[at].weight = 1000;
                        v[at].max = v[at].max.max(3);
                    }
                }
                None => {
                    let max = next_int(random, vd.max_min, vd.max_max);
                    v.push(Weight { kind: Kind::Custom, weight: if forced { 1000 } else { vd.weight }, generated: 0, max: if forced { max.max(3) } else { max }, custom: Some(i) });
                }
            }
        }
    }
    v.retain(|w| w.max != 0);
    v
}

impl Gen<'_> {
    fn intersects(&self, b: &StructureBox) -> bool {
        self.pieces.iter().any(|p| p.base.bounds.intersects(b))
    }

    /// `updateTotalWeight`: the sum of weights, or -1 when no kind may be generated any more.
    fn total_weight(&self) -> i32 {
        let mut any = false;
        let mut total = 0;
        for w in &self.weights {
            if w.max > 0 && w.generated < w.max {
                any = true;
            }
            total += w.weight;
        }
        if any { total } else { -1 }
    }

    /// `createBuildingPiece`: the kind's `of` (bounds, intersection, the minimum height except for small houses),
    /// then its constructor's draws.
    #[allow(clippy::too_many_arguments)]
    fn create_building(&mut self, kind: Kind, custom: Option<usize>, x: i32, y: i32, z: i32, facing: i32, depth: i32) -> Option<VillagePiece> {
        if let Some(ps) = custom.and_then(|i| self.customs.and_then(|c| c.items.get(i))) {
            let (w, h, l) = ps.canonical_dims();
            let b = StructureBox::orient(x, y, z, 0, 0, 0, w, h, l, facing);
            if b.min_y <= 10 || self.intersects(&b) {
                return None;
            }
            return Some(VillagePiece::new_custom(CustomRef::new(ps, facing as u8, false), depth, self.desert, b, facing));
        }
        let size = match kind {
            Kind::SmallHouse => (5, 6, 5),
            Kind::PriestHouse => (5, 12, 9),
            Kind::LibrarianHouse => (9, 9, 6),
            Kind::FarmerHouse => (4, 6, 5),
            Kind::ButcherHouse => (9, 7, 11),
            Kind::DoubleFarm => (13, 4, 9),
            Kind::Farm => (7, 4, 9),
            Kind::BlacksmithHouse => (10, 6, 7),
            Kind::LargeHouse => (9, 7, 12),
            _ => unreachable!(),
        };
        let b = StructureBox::orient(x, y, z, 0, 0, 0, size.0, size.1, size.2, facing);
        let ok = if kind == Kind::SmallHouse { !self.intersects(&b) } else { b.min_y > 10 && !self.intersects(&b) };
        if !ok {
            return None;
        }
        let r = self.random;
        let mut p = VillagePiece::new(kind, depth, self.desert, b, facing);
        match kind {
            Kind::DoubleFarm => {
                for i in 0..4 {
                    p.crops[i] = VillagePiece::pick_crop(r);
                }
            }
            Kind::Farm => {
                p.crops[0] = VillagePiece::pick_crop(r);
                p.crops[1] = VillagePiece::pick_crop(r);
            }
            Kind::FarmerHouse => {
                p.low_ceiling = r.next_boolean();
                p.table_position = r.next_int_bounded(3);
            }
            Kind::SmallHouse => p.terrace = r.next_boolean(),
            _ => {}
        }
        Some(p)
    }

    /// `generateNextBuildingPiece`: up to five weighted picks, else a lamp post if it fits.
    fn next_building(&mut self, x: i32, y: i32, z: i32, facing: i32, depth: i32) -> Option<VillagePiece> {
        let total = self.total_weight();
        if total <= 0 {
            return None;
        }
        for _ in 0..5 {
            let mut r = self.random.next_int_bounded(total);
            let mut i = 0;
            while i < self.weights.len() {
                r -= self.weights[i].weight;
                if r < 0 {
                    let w = &self.weights[i];
                    if !w.is_valid() || (Some((w.kind, w.custom)) == self.previous && self.weights.len() > 1) {
                        break;
                    }
                    let (kind, custom) = (w.kind, w.custom);
                    if let Some(p) = self.create_building(kind, custom, x, y, z, facing, depth) {
                        self.weights[i].generated += 1;
                        self.previous = Some((kind, custom));
                        if !self.weights[i].is_valid() {
                            self.weights.remove(i);
                        }
                        return Some(p);
                    }
                }
                i += 1;
            }
        }
        let b = StructureBox::orient(x, y, z, 0, 0, 0, 3, 4, 2, facing);
        if self.intersects(&b) {
            None
        } else {
            Some(VillagePiece::new(Kind::LampPost, depth, self.desert, b, facing))
        }
    }

    /// `generateBuildingPiece`: depth at most 50, within 112 blocks of the start, and the biome check.
    fn building(&mut self, x: i32, y: i32, z: i32, facing: i32, depth: i32) -> Option<usize> {
        if depth > 50 {
            return None;
        }
        if (x - self.start_min.0).abs() > 112 || (z - self.start_min.1).abs() > 112 {
            return None;
        }
        let p = self.next_building(x, y, z, facing, depth + 1)?;
        let b = p.base.bounds;
        let (cx, cz) = ((b.min_x + b.max_x) / 2, (b.min_z + b.max_z) / 2);
        let (sx, sz) = (b.max_x - b.min_x, b.max_z - b.min_z);
        let s = if sx > sz { sx } else { sz };
        if self.biome_source.is_biome_within(cx, cz, s / 2 + 4, &self.valid) {
            self.pieces.push(p);
            let i = self.pieces.len() - 1;
            self.buildings.push(i);
            Some(i)
        } else {
            None
        }
    }

    /// `generateRoadPiece`: `Road.findSize` (3..5 times 7 long, shortened by 7 while it intersects), above y 10, and
    /// the biome check. The road gets the given depth (its parent's).
    fn road(&mut self, x: i32, y: i32, z: i32, facing: i32, depth: i32) -> Option<usize> {
        if depth > 3 + self.size {
            return None;
        }
        if (x - self.start_min.0).abs() > 112 || (z - self.start_min.1).abs() > 112 {
            return None;
        }
        let mut found = None;
        let mut len = 7 * next_int(self.random, 3, 5);
        while len >= 7 {
            let b = StructureBox::orient(x, y, z, 0, 0, 0, 3, 3, len, facing);
            if !self.intersects(&b) {
                found = Some(b);
                break;
            }
            len -= 7;
        }
        let b = found?;
        if b.min_y <= 10 {
            return None;
        }
        let mut p = VillagePiece::new(Kind::Road, depth, self.desert, b, facing);
        p.length = b.span_x().max(b.span_z());
        let (cx, cz) = ((b.min_x + b.max_x) / 2, (b.min_z + b.max_z) / 2);
        let (sx, sz) = (b.max_x - b.min_x, b.max_z - b.min_z);
        let s = if sx > sz { sx } else { sz };
        if self.biome_source.is_biome_within(cx, cz, s / 2 + 4, &self.valid) {
            self.pieces.push(p);
            let i = self.pieces.len() - 1;
            self.roads.push(i);
            Some(i)
        } else {
            None
        }
    }

    /// `generatePieceLeft` / `generatePieceRight` of a piece (y offset 0).
    fn side_building(&mut self, of: usize, offset: i32, right: bool) -> Option<usize> {
        let p = &self.pieces[of];
        let (b, f, d) = (p.base.bounds, p.base.facing, p.base.depth);
        match (f, right) {
            (0, false) | (2, false) => self.building(b.min_x - 1, b.min_y, b.min_z + offset, 1, d),
            (1, false) | (3, false) => self.building(b.min_x + offset, b.min_y, b.min_z - 1, 2, d),
            (0, true) | (2, true) => self.building(b.max_x + 1, b.min_y, b.min_z + offset, 3, d),
            (1, true) | (3, true) => self.building(b.min_x + offset, b.min_y, b.max_z + 1, 0, d),
            _ => None,
        }
    }

    /// `Road.addChildren`: buildings along both sides, then up to two branch roads.
    fn road_children(&mut self, i: usize) {
        let r = self.random;
        let length = self.pieces[i].length;
        let mut any = false;
        let mut k = r.next_int_bounded(5);
        while k < length - 8 {
            if let Some(c) = self.side_building(i, k, false) {
                let b = self.pieces[c].base.bounds;
                k += b.span_x().max(b.span_z());
                any = true;
            }
            k += 2 + r.next_int_bounded(5);
        }
        let mut k = r.next_int_bounded(5);
        while k < length - 8 {
            if let Some(c) = self.side_building(i, k, true) {
                let b = self.pieces[c].base.bounds;
                k += b.span_x().max(b.span_z());
                any = true;
            }
            k += 2 + r.next_int_bounded(5);
        }
        let (b, f, d) = (self.pieces[i].base.bounds, self.pieces[i].base.facing, self.pieces[i].base.depth);
        if any && r.next_int_bounded(3) > 0 {
            match f {
                0 => self.road(b.min_x - 1, b.min_y, b.max_z - 2, 1, d),
                1 => self.road(b.min_x, b.min_y, b.min_z - 1, 2, d),
                2 => self.road(b.min_x - 1, b.min_y, b.min_z, 1, d),
                3 => self.road(b.max_x - 2, b.min_y, b.min_z - 1, 2, d),
                _ => None,
            };
        }
        if any && r.next_int_bounded(3) > 0 {
            match f {
                0 => self.road(b.max_x + 1, b.min_y, b.max_z - 2, 3, d),
                1 => self.road(b.min_x, b.min_y, b.max_z + 1, 0, d),
                2 => self.road(b.max_x + 1, b.min_y, b.min_z, 3, d),
                3 => self.road(b.max_x - 2, b.min_y, b.max_z + 1, 0, d),
                _ => None,
            };
        }
    }
}

/// `VillageStructure.Start(world, random, chunkX, chunkZ, size)` (size 0 in the overworld's own villages).
pub fn create_start(random: &JavaRandom, cx: i32, cz: i32, biome_source: &mut BiomeSource, size: i32, custom: &[(i32, bool)], customs: Option<&CustomStructures>) -> StructureStart {
    let weights = piece_weights(random, size, customs);
    let (x, z) = ((cx << 4) + 2, (cz << 4) + 2);
    // VillagePieces.Start -> Well(null, 0, random, x, z): facing, bounds y 64..78 either way; desert from the null
    // start: false
    let facing = random.next_int_bounded(4);
    let start = VillagePiece::new(Kind::Start, 0, false, StructureBox::new(x, 64, z, x + 6 - 1, 78, z + 6 - 1), facing);
    let id = biome_source.get_biome(x, z).id;
    let desert = id == 2 || id == 17 || custom.iter().any(|&(c, d)| c == id && d);
    let mut valid = VALID_BIOMES.to_vec();
    valid.extend(custom.iter().map(|c| c.0));
    let mut g = Gen {
        biome_source,
        random,
        size,
        desert,
        weights,
        previous: None,
        customs,
        start_min: (start.base.bounds.min_x, start.base.bounds.min_z),
        pieces: vec![start],
        roads: Vec::new(),
        buildings: Vec::new(),
        valid,
    };
    // Well.addChildren: roads to -x, +x, -z, +z
    let b = g.pieces[0].base.bounds;
    g.road(b.min_x - 1, b.max_y - 4, b.min_z + 1, 1, 0);
    g.road(b.max_x + 1, b.max_y - 4, b.min_z + 1, 3, 0);
    g.road(b.min_x + 1, b.max_y - 4, b.min_z - 1, 2, 0);
    g.road(b.min_x + 1, b.max_y - 4, b.max_z + 1, 0, 0);
    while !g.roads.is_empty() || !g.buildings.is_empty() {
        if g.roads.is_empty() {
            let k = random.next_int_bounded(g.buildings.len() as i32) as usize;
            g.buildings.remove(k); // buildings have no children
        } else {
            let k = random.next_int_bounded(g.roads.len() as i32) as usize;
            let i = g.roads.remove(k);
            g.road_children(i);
        }
    }
    let non_roads = g.pieces.iter().filter(|p| p.kind != Kind::Road).count();
    let mut pieces = g.pieces;
    for p in pieces.iter_mut() {
        p.start = Some((cx, cz));
    }
    let mut s = StructureStart {
        kind: StartKind::Village,
        chunk_x: cx,
        chunk_z: cz,
        pieces: pieces.into_iter().map(Piece::Village).collect(),
        bounds: StructureBox::infinite(),
        valid: Some(non_roads > 2),
    };
    s.find_bounds();
    s
}

// ---- post-processing

/// A piece's drawing helpers with the desert substitutions (`getBlockForVariant` / `getBlockMetadataForVariant` in
/// `setBlockWithMetadata`, `fillWithOutline` and `fillColumnDown`).
struct Draw<'a> {
    b: &'a PieceBase,
    desert: bool,
    clip: &'a StructureBox,
}

impl Draw<'_> {
    fn variant(&self, block: i32, meta: i32) -> (i32, i32) {
        if !self.desert {
            return (block, meta);
        }
        match block {
            LOG | COBBLESTONE => (SANDSTONE, 0),
            PLANKS => (SANDSTONE, 2),
            OAK_STAIRS | STONE_STAIRS => (SANDSTONE_STAIRS, meta),
            GRAVEL => (SANDSTONE, meta),
            _ => (block, meta),
        }
    }

    fn set(&self, world: &mut World, block: i32, meta: i32, x: i32, y: i32, z: i32) {
        let (b, m) = self.variant(block, meta);
        self.b.set(world, b, m, x, y, z, self.clip);
    }

    #[allow(clippy::too_many_arguments)]
    fn fill(&self, world: &mut World, x0: i32, y0: i32, z0: i32, x1: i32, y1: i32, z1: i32, edge: i32, filler: i32) {
        let (e, em) = self.variant(edge, 0);
        let (f, fm) = self.variant(filler, 0);
        self.b.fill_outline_meta(world, self.clip, x0, y0, z0, x1, y1, z1, e, em, f, fm, false);
    }

    #[allow(clippy::too_many_arguments)]
    fn air(&self, world: &mut World, x0: i32, y0: i32, z0: i32, x1: i32, y1: i32, z1: i32) {
        self.fill(world, x0, y0, z0, x1, y1, z1, 0, 0);
    }

    fn get(&self, world: &mut World, x: i32, y: i32, z: i32) -> i32 {
        self.b.get(world, x, y, z, self.clip)
    }

    /// `fillColumnDown` (with the variant).
    #[allow(clippy::too_many_arguments)]
    fn column_down(&self, world: &mut World, block: i32, meta: i32, x: i32, y: i32, z: i32) {
        let (block, meta) = self.variant(block, meta);
        let b = self.b;
        let (wx, mut wy, wz) = (b.transform_x(x, z), b.transform_y(y), b.transform_z(x, z));
        if !self.clip.contains(wx, wy, wz) {
            return;
        }
        loop {
            let id = world.get_block(wx, wy, wz);
            let liquid = id != 0 && crate::block::by_id(id).is_some_and(|p| p.material.props().liquid);
            if !((id == 0 || liquid) && wy > 1) {
                break;
            }
            world.set_block_with_metadata(wx, wy, wz, block, meta, 2);
            wy -= 1;
        }
    }

    /// `fillAirColumnUp`: air from the position up while not air, below y 255.
    fn air_up(&self, world: &mut World, x: i32, y: i32, z: i32) {
        let b = self.b;
        let (wx, mut wy, wz) = (b.transform_x(x, z), b.transform_y(y), b.transform_z(x, z));
        if !self.clip.contains(wx, wy, wz) {
            return;
        }
        while !world.is_air(wx, wy, wz) && wy < 255 {
            world.set_block_with_metadata(wx, wy, wz, 0, 0, 2);
            wy += 1;
        }
    }

    /// `placeWoodenDoor(world, bounds, random, x, y, z, metadata)` -> `DoorItem.place` (no variant).
    fn door(&self, world: &mut World, x: i32, y: i32, z: i32, meta: i32) {
        let b = self.b;
        let (wx, wy, wz) = (b.transform_x(x, z), b.transform_y(y), b.transform_z(x, z));
        if self.clip.contains(wx, wy, wz) {
            world.place_door(wx, wy, wz, meta, WOODEN_DOOR);
        }
    }

    /// The front step: stone stairs at (x, 0, -1) when it is air above a non-air block.
    fn front_step(&self, world: &mut World, x: i32) {
        if self.get(world, x, 0, -1) == 0 && self.get(world, x, -1, -1) != 0 {
            let m = self.b.post_process_meta(STONE_STAIRS, 3);
            self.set(world, STONE_STAIRS, m, x, 0, -1);
        }
    }

    /// The usual footing: air columns up from `top` and the foundation down from -1 (cobblestone or `block`).
    fn footing(&self, world: &mut World, xs: std::ops::Range<i32>, zs: std::ops::Range<i32>, top: i32, block: i32) {
        for z in zs {
            for x in xs.clone() {
                self.air_up(world, x, top, z);
                self.column_down(world, block, 0, x, -1, z);
            }
        }
    }
}

impl VillagePiece {
    /// `updateHeight(world, bounds)`: the average surface height (at least 64) over the piece's columns inside the
    /// clip box; -1 if none.
    pub(super) fn update_height(&self, world: &mut World, clip: &StructureBox) -> i32 {
        let (mut sum, mut n) = (0, 0);
        let b = self.base.bounds;
        for z in b.min_z..=b.max_z {
            for x in b.min_x..=b.max_x {
                if clip.contains(x, 64, z) {
                    sum += world.get_surface_height(x, z).max(world.min_spawn_y());
                    n += 1;
                }
            }
        }
        if n == 0 { -1 } else { sum / n }
    }

    /// The common start of a building's `postProcess`: settle once on the ground (`hpos - maxY + height - 1`; the
    /// well: `+ 3`). False: no column in the box yet (the piece stays, `postProcess` returns true).
    fn settle(&mut self, world: &mut World, clip: &StructureBox, height: i32) -> bool {
        if self.hpos < 0 {
            self.hpos = self.update_height(world, clip);
            if self.hpos < 0 {
                return false;
            }
            let dy = self.hpos - self.base.bounds.max_y + height - 1;
            self.base.bounds.shift(0, dy, 0);
        }
        true
    }

    /// `spawnVillagers(world, bounds, x, y, z, max)`.
    #[allow(clippy::too_many_arguments)]
    fn spawn_villagers(&mut self, world: &mut World, clip: &StructureBox, x: i32, y: i32, z: i32, max: i32) {
        if self.village_count < max {
            for i in self.village_count..max {
                let b = &self.base;
                let (wx, wy, wz) = (b.transform_x(x + i, z), b.transform_y(y), b.transform_z(x + i, z));
                if !clip.contains(wx, wy, wz) {
                    break;
                }
                self.village_count += 1;
                let profession = self.profession(i);
                let spawned = world.village_spawn_villager(wx, wy, wz, profession);
                // (VOX hostile village: the villager just spawned is a bandit; nothing without the overhaul)
                if self.vox_is_hostile(world) {
                    world.vox_hostile_spawned(wx, wy, wz, spawned);
                }
            }
        }
    }

    /// `getVillagerProfession(index)`.
    fn profession(&self, i: i32) -> i32 {
        match self.kind {
            Kind::BlacksmithHouse => 3,
            Kind::ButcherHouse => {
                if i == 0 { 4 } else { 0 }
            }
            Kind::LibrarianHouse => 1,
            Kind::PriestHouse => 2,
            _ => 0,
        }
    }

    pub fn post_process(&mut self, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        match self.kind {
            Kind::Road => {
                let block = if self.desert { SANDSTONE } else { GRAVEL };
                let b = self.base.bounds;
                for x in b.min_x..=b.max_x {
                    for z in b.min_z..=b.max_z {
                        if clip.contains(x, 64, z) {
                            let y = world.get_surface_height(x, z) - 1;
                            world.set_block_with_metadata(x, y, z, block, 0, 2);
                        }
                    }
                }
                true
            }
            Kind::Custom => custom::post_process(self, world, clip),
            Kind::Start | Kind::Well => {
                if self.hpos < 0 {
                    self.hpos = self.update_height(world, clip);
                    if self.hpos < 0 {
                        return true;
                    }
                    let dy = self.hpos - self.base.bounds.max_y + 3;
                    self.base.bounds.shift(0, dy, 0);
                }
                self.well(world, clip);
                // (VOX hostile village: skulls on the well; no vanilla Random draw; only while the overhaul is on)
                self.vox_hostile_well(world, clip);
                // (VOX A3-1: the village's bell on the roof; no vanilla Random draw; only while the overhaul and `bp_vox_blocks` are on)
                self.vox_well_bell(world, clip);
                true
            }
            _ => {
                let height = match self.kind {
                    Kind::SmallHouse | Kind::FarmerHouse | Kind::BlacksmithHouse => 6,
                    Kind::PriestHouse => 12,
                    Kind::LibrarianHouse => 9,
                    Kind::ButcherHouse | Kind::LargeHouse => 7,
                    Kind::DoubleFarm | Kind::Farm | Kind::LampPost => 4,
                    _ => unreachable!(),
                };
                if !self.settle(world, clip, height) {
                    return true;
                }
                match self.kind {
                    Kind::SmallHouse => self.small_house(world, clip),
                    Kind::PriestHouse => self.priest_house(world, clip),
                    Kind::LibrarianHouse => self.librarian_house(world, clip),
                    Kind::FarmerHouse => self.farmer_house(world, clip),
                    Kind::ButcherHouse => self.butcher_house(world, clip),
                    Kind::DoubleFarm => self.double_farm(world, random, clip),
                    Kind::Farm => self.farm(world, random, clip),
                    Kind::BlacksmithHouse => self.blacksmith(world, random, clip),
                    Kind::LargeHouse => self.large_house(world, clip),
                    Kind::LampPost => self.lamp_post(world, clip),
                    _ => unreachable!(),
                }
                // (VOX: after the vanilla drawing; no vanilla Random draw; only while the overhaul is on)
                self.vox_kit(world, clip);
                true
            }
        }
    }

    fn well(&mut self, world: &mut World, clip: &StructureBox) {
        let base = self.base.clone();
        let d = Draw { b: &base, desert: self.desert, clip };
        d.fill(world, 1, 0, 1, 4, 12, 4, COBBLESTONE, FLOWING_WATER);
        d.set(world, 0, 0, 2, 12, 2);
        d.set(world, 0, 0, 3, 12, 2);
        d.set(world, 0, 0, 2, 12, 3);
        d.set(world, 0, 0, 3, 12, 3);
        for (x, y, z) in [(1, 13, 1), (1, 14, 1), (4, 13, 1), (4, 14, 1), (1, 13, 4), (1, 14, 4), (4, 13, 4), (4, 14, 4)] {
            d.set(world, FENCE, 0, x, y, z);
        }
        d.fill(world, 1, 15, 1, 4, 15, 4, COBBLESTONE, COBBLESTONE);
        for z in 0..=5 {
            for x in 0..=5 {
                if x == 0 || x == 5 || z == 0 || z == 5 {
                    d.set(world, GRAVEL, 0, x, 11, z);
                    d.air_up(world, x, 12, z);
                }
            }
        }
    }

    fn small_house(&mut self, world: &mut World, clip: &StructureBox) {
        let base = self.base.clone();
        let d = Draw { b: &base, desert: self.desert, clip };
        d.fill(world, 0, 0, 0, 4, 0, 4, COBBLESTONE, COBBLESTONE);
        d.fill(world, 0, 4, 0, 4, 4, 4, LOG, LOG);
        d.fill(world, 1, 4, 1, 3, 4, 3, PLANKS, PLANKS);
        for (x, y, z) in [(0, 1, 0), (0, 2, 0), (0, 3, 0), (4, 1, 0), (4, 2, 0), (4, 3, 0), (0, 1, 4), (0, 2, 4), (0, 3, 4), (4, 1, 4), (4, 2, 4), (4, 3, 4)] {
            d.set(world, COBBLESTONE, 0, x, y, z);
        }
        d.fill(world, 0, 1, 1, 0, 3, 3, PLANKS, PLANKS);
        d.fill(world, 4, 1, 1, 4, 3, 3, PLANKS, PLANKS);
        d.fill(world, 1, 1, 4, 3, 3, 4, PLANKS, PLANKS);
        d.set(world, GLASS_PANE, 0, 0, 2, 2);
        d.set(world, GLASS_PANE, 0, 2, 2, 4);
        d.set(world, GLASS_PANE, 0, 4, 2, 2);
        for (x, y) in [(1, 1), (1, 2), (1, 3), (2, 3), (3, 3), (3, 2), (3, 1)] {
            d.set(world, PLANKS, 0, x, y, 0);
        }
        d.front_step(world, 2);
        d.air(world, 1, 1, 1, 3, 3, 3);
        if self.terrace {
            for (x, z) in [(0, 0), (1, 0), (2, 0), (3, 0), (4, 0), (0, 4), (1, 4), (2, 4), (3, 4), (4, 4), (4, 1), (4, 2), (4, 3), (0, 1), (0, 2), (0, 3)] {
                d.set(world, FENCE, 0, x, 5, z);
            }
        }
        if self.terrace {
            let m = base.post_process_meta(LADDER, 3);
            for y in 1..=4 {
                d.set(world, LADDER, m, 3, y, 3);
            }
        }
        d.set(world, TORCH, 0, 2, 3, 1);
        d.footing(world, 0..5, 0..5, 6, COBBLESTONE);
        self.spawn_villagers(world, clip, 1, 1, 2, 1);
    }

    fn priest_house(&mut self, world: &mut World, clip: &StructureBox) {
        let base = self.base.clone();
        let d = Draw { b: &base, desert: self.desert, clip };
        d.air(world, 1, 1, 1, 3, 3, 7);
        d.air(world, 1, 5, 1, 3, 9, 3);
        for (a, b) in [
            ((1, 0, 0), (3, 0, 8)),
            ((1, 1, 0), (3, 10, 0)),
            ((0, 1, 1), (0, 10, 3)),
            ((4, 1, 1), (4, 10, 3)),
            ((0, 0, 4), (0, 4, 7)),
            ((4, 0, 4), (4, 4, 7)),
            ((1, 1, 8), (3, 4, 8)),
            ((1, 5, 4), (3, 10, 4)),
            ((1, 5, 5), (3, 5, 7)),
            ((0, 9, 0), (4, 9, 4)),
            ((0, 4, 0), (4, 4, 4)),
        ] {
            d.fill(world, a.0, a.1, a.2, b.0, b.1, b.2, COBBLESTONE, COBBLESTONE);
        }
        for (x, y, z) in [(0, 11, 2), (4, 11, 2), (2, 11, 0), (2, 11, 4), (1, 1, 6), (1, 1, 7), (2, 1, 7), (3, 1, 6), (3, 1, 7)] {
            d.set(world, COBBLESTONE, 0, x, y, z);
        }
        let s3 = base.post_process_meta(STONE_STAIRS, 3);
        d.set(world, STONE_STAIRS, s3, 1, 1, 5);
        d.set(world, STONE_STAIRS, s3, 2, 1, 6);
        d.set(world, STONE_STAIRS, s3, 3, 1, 5);
        d.set(world, STONE_STAIRS, base.post_process_meta(STONE_STAIRS, 1), 1, 2, 7);
        d.set(world, STONE_STAIRS, base.post_process_meta(STONE_STAIRS, 0), 3, 2, 7);
        for (x, y, z) in [
            (0, 2, 2),
            (0, 3, 2),
            (4, 2, 2),
            (4, 3, 2),
            (0, 6, 2),
            (0, 7, 2),
            (4, 6, 2),
            (4, 7, 2),
            (2, 6, 0),
            (2, 7, 0),
            (2, 6, 4),
            (2, 7, 4),
            (0, 3, 6),
            (4, 3, 6),
            (2, 3, 8),
        ] {
            d.set(world, GLASS_PANE, 0, x, y, z);
        }
        for (x, y, z) in [(2, 4, 7), (1, 4, 6), (3, 4, 6), (2, 4, 5)] {
            d.set(world, TORCH, 0, x, y, z);
        }
        let ladder = base.post_process_meta(LADDER, 4);
        for y in 1..=9 {
            d.set(world, LADDER, ladder, 3, y, 3);
        }
        d.set(world, 0, 0, 2, 1, 0);
        d.set(world, 0, 0, 2, 2, 0);
        d.door(world, 2, 1, 0, base.post_process_meta(WOODEN_DOOR, 1));
        d.front_step(world, 2);
        d.footing(world, 0..5, 0..9, 12, COBBLESTONE);
        self.spawn_villagers(world, clip, 2, 1, 2, 1);
    }

    fn librarian_house(&mut self, world: &mut World, clip: &StructureBox) {
        let base = self.base.clone();
        let d = Draw { b: &base, desert: self.desert, clip };
        d.air(world, 1, 1, 1, 7, 5, 4);
        d.fill(world, 0, 0, 0, 8, 0, 5, COBBLESTONE, COBBLESTONE);
        d.fill(world, 0, 5, 0, 8, 5, 5, COBBLESTONE, COBBLESTONE);
        d.fill(world, 0, 6, 1, 8, 6, 4, COBBLESTONE, COBBLESTONE);
        d.fill(world, 0, 7, 2, 8, 7, 3, COBBLESTONE, COBBLESTONE);
        let m3 = base.post_process_meta(OAK_STAIRS, 3);
        let m2 = base.post_process_meta(OAK_STAIRS, 2);
        for i in -1..=2 {
            for x in 0..=8 {
                d.set(world, OAK_STAIRS, m3, x, 6 + i, i);
                d.set(world, OAK_STAIRS, m2, x, 6 + i, 5 - i);
            }
        }
        for (a, b) in [
            ((0, 1, 0), (0, 1, 5)),
            ((1, 1, 5), (8, 1, 5)),
            ((8, 1, 0), (8, 1, 4)),
            ((2, 1, 0), (7, 1, 0)),
            ((0, 2, 0), (0, 4, 0)),
            ((0, 2, 5), (0, 4, 5)),
            ((8, 2, 5), (8, 4, 5)),
            ((8, 2, 0), (8, 4, 0)),
        ] {
            d.fill(world, a.0, a.1, a.2, b.0, b.1, b.2, COBBLESTONE, COBBLESTONE);
        }
        d.fill(world, 0, 2, 1, 0, 4, 4, PLANKS, PLANKS);
        d.fill(world, 1, 2, 5, 7, 4, 5, PLANKS, PLANKS);
        d.fill(world, 8, 2, 1, 8, 4, 4, PLANKS, PLANKS);
        d.fill(world, 1, 2, 0, 7, 4, 0, PLANKS, PLANKS);
        for (x, y, z) in [
            (4, 2, 0),
            (5, 2, 0),
            (6, 2, 0),
            (4, 3, 0),
            (5, 3, 0),
            (6, 3, 0),
            (0, 2, 2),
            (0, 2, 3),
            (0, 3, 2),
            (0, 3, 3),
            (8, 2, 2),
            (8, 2, 3),
            (8, 3, 2),
            (8, 3, 3),
            (2, 2, 5),
            (3, 2, 5),
            (5, 2, 5),
            (6, 2, 5),
        ] {
            d.set(world, GLASS_PANE, 0, x, y, z);
        }
        d.fill(world, 1, 4, 1, 7, 4, 1, PLANKS, PLANKS);
        d.fill(world, 1, 4, 4, 7, 4, 4, PLANKS, PLANKS);
        d.fill(world, 1, 3, 4, 7, 3, 4, BOOKSHELF, BOOKSHELF);
        d.set(world, PLANKS, 0, 7, 1, 4);
        d.set(world, OAK_STAIRS, base.post_process_meta(OAK_STAIRS, 0), 7, 1, 3);
        let m3b = base.post_process_meta(OAK_STAIRS, 3);
        for x in [6, 5, 4, 3] {
            d.set(world, OAK_STAIRS, m3b, x, 1, 4);
        }
        d.set(world, FENCE, 0, 6, 1, 3);
        d.set(world, WOODEN_PRESSURE_PLATE, 0, 6, 2, 3);
        d.set(world, FENCE, 0, 4, 1, 3);
        d.set(world, WOODEN_PRESSURE_PLATE, 0, 4, 2, 3);
        d.set(world, CRAFTING_TABLE, 0, 7, 1, 1);
        d.set(world, 0, 0, 1, 1, 0);
        d.set(world, 0, 0, 1, 2, 0);
        d.door(world, 1, 1, 0, base.post_process_meta(WOODEN_DOOR, 1));
        d.front_step(world, 1);
        d.footing(world, 0..9, 0..6, 9, COBBLESTONE);
        self.spawn_villagers(world, clip, 2, 1, 2, 1);
    }

    fn farmer_house(&mut self, world: &mut World, clip: &StructureBox) {
        let base = self.base.clone();
        let d = Draw { b: &base, desert: self.desert, clip };
        d.air(world, 1, 1, 1, 3, 5, 4);
        d.fill(world, 0, 0, 0, 3, 0, 4, COBBLESTONE, COBBLESTONE);
        d.fill(world, 1, 0, 1, 2, 0, 3, DIRT, DIRT);
        if self.low_ceiling {
            d.fill(world, 1, 4, 1, 2, 4, 3, LOG, LOG);
        } else {
            d.fill(world, 1, 5, 1, 2, 5, 3, LOG, LOG);
        }
        for (x, z) in [(1, 0), (2, 0), (1, 4), (2, 4), (0, 1), (0, 2), (0, 3), (3, 1), (3, 2), (3, 3)] {
            d.set(world, LOG, 0, x, 4, z);
        }
        d.fill(world, 0, 1, 0, 0, 3, 0, LOG, LOG);
        d.fill(world, 3, 1, 0, 3, 3, 0, LOG, LOG);
        d.fill(world, 0, 1, 4, 0, 3, 4, LOG, LOG);
        d.fill(world, 3, 1, 4, 3, 3, 4, LOG, LOG);
        d.fill(world, 0, 1, 1, 0, 3, 3, PLANKS, PLANKS);
        d.fill(world, 3, 1, 1, 3, 3, 3, PLANKS, PLANKS);
        d.fill(world, 1, 1, 0, 2, 3, 0, PLANKS, PLANKS);
        d.fill(world, 1, 1, 4, 2, 3, 4, PLANKS, PLANKS);
        d.set(world, GLASS_PANE, 0, 0, 2, 2);
        d.set(world, GLASS_PANE, 0, 3, 2, 2);
        if self.table_position > 0 {
            d.set(world, FENCE, 0, self.table_position, 1, 3);
            d.set(world, WOODEN_PRESSURE_PLATE, 0, self.table_position, 2, 3);
        }
        d.set(world, 0, 0, 1, 1, 0);
        d.set(world, 0, 0, 1, 2, 0);
        d.door(world, 1, 1, 0, base.post_process_meta(WOODEN_DOOR, 1));
        d.front_step(world, 1);
        d.footing(world, 0..4, 0..5, 6, COBBLESTONE);
        self.spawn_villagers(world, clip, 1, 1, 2, 1);
    }

    fn butcher_house(&mut self, world: &mut World, clip: &StructureBox) {
        let base = self.base.clone();
        let d = Draw { b: &base, desert: self.desert, clip };
        d.air(world, 1, 1, 1, 7, 4, 4);
        d.air(world, 2, 1, 6, 8, 4, 10);
        d.fill(world, 2, 0, 6, 8, 0, 10, DIRT, DIRT);
        d.set(world, COBBLESTONE, 0, 6, 0, 6);
        d.fill(world, 2, 1, 6, 2, 1, 10, FENCE, FENCE);
        d.fill(world, 8, 1, 6, 8, 1, 10, FENCE, FENCE);
        d.fill(world, 3, 1, 10, 7, 1, 10, FENCE, FENCE);
        d.fill(world, 1, 0, 1, 7, 0, 4, PLANKS, PLANKS);
        d.fill(world, 0, 0, 0, 0, 3, 5, COBBLESTONE, COBBLESTONE);
        d.fill(world, 8, 0, 0, 8, 3, 5, COBBLESTONE, COBBLESTONE);
        d.fill(world, 1, 0, 0, 7, 1, 0, COBBLESTONE, COBBLESTONE);
        d.fill(world, 1, 0, 5, 7, 1, 5, COBBLESTONE, COBBLESTONE);
        d.fill(world, 1, 2, 0, 7, 3, 0, PLANKS, PLANKS);
        d.fill(world, 1, 2, 5, 7, 3, 5, PLANKS, PLANKS);
        d.fill(world, 0, 4, 1, 8, 4, 1, PLANKS, PLANKS);
        d.fill(world, 0, 4, 4, 8, 4, 4, PLANKS, PLANKS);
        d.fill(world, 0, 5, 2, 8, 5, 3, PLANKS, PLANKS);
        for (x, z) in [(0, 2), (0, 3), (8, 2), (8, 3)] {
            d.set(world, PLANKS, 0, x, 4, z);
        }
        let m3 = base.post_process_meta(OAK_STAIRS, 3);
        let m2 = base.post_process_meta(OAK_STAIRS, 2);
        for i in -1..=2 {
            for x in 0..=8 {
                d.set(world, OAK_STAIRS, m3, x, 4 + i, i);
                d.set(world, OAK_STAIRS, m2, x, 4 + i, 5 - i);
            }
        }
        for (x, y, z) in [(0, 2, 1), (0, 2, 4), (8, 2, 1), (8, 2, 4)] {
            d.set(world, LOG, 0, x, y, z);
        }
        for (x, y, z) in [(0, 2, 2), (0, 2, 3), (8, 2, 2), (8, 2, 3), (2, 2, 5), (3, 2, 5), (5, 2, 0), (6, 2, 5)] {
            d.set(world, GLASS_PANE, 0, x, y, z);
        }
        d.set(world, FENCE, 0, 2, 1, 3);
        d.set(world, WOODEN_PRESSURE_PLATE, 0, 2, 2, 3);
        d.set(world, PLANKS, 0, 1, 1, 4);
        d.set(world, OAK_STAIRS, base.post_process_meta(OAK_STAIRS, 3), 2, 1, 4);
        d.set(world, OAK_STAIRS, base.post_process_meta(OAK_STAIRS, 1), 1, 1, 3);
        d.fill(world, 5, 0, 1, 7, 0, 3, DOUBLE_STONE_SLAB, DOUBLE_STONE_SLAB);
        d.set(world, DOUBLE_STONE_SLAB, 0, 6, 1, 1);
        d.set(world, DOUBLE_STONE_SLAB, 0, 6, 1, 2);
        d.set(world, 0, 0, 2, 1, 0);
        d.set(world, 0, 0, 2, 2, 0);
        d.set(world, TORCH, 0, 2, 3, 1);
        d.door(world, 2, 1, 0, base.post_process_meta(WOODEN_DOOR, 1));
        d.front_step(world, 2);
        d.set(world, 0, 0, 6, 1, 5);
        d.set(world, 0, 0, 6, 2, 5);
        d.set(world, TORCH, 0, 6, 3, 4);
        d.door(world, 6, 1, 5, base.post_process_meta(WOODEN_DOOR, 1));
        d.footing(world, 0..9, 0..5, 7, COBBLESTONE);
        self.spawn_villagers(world, clip, 4, 1, 2, 2);
    }

    fn crops(&self, d: &Draw, world: &mut World, random: &JavaRandom, columns: &[(usize, i32)]) {
        for z in 1..=7 {
            for &(c, x) in columns {
                let m = next_int(random, 2, 7);
                d.set(world, self.crops[c], m, x, 1, z);
            }
        }
    }

    fn double_farm(&mut self, world: &mut World, random: &JavaRandom, clip: &StructureBox) {
        let base = self.base.clone();
        let d = Draw { b: &base, desert: self.desert, clip };
        d.air(world, 0, 1, 0, 12, 4, 8);
        for x in [1, 4, 7, 10] {
            d.fill(world, x, 0, 1, x + 1, 0, 7, FARMLAND, FARMLAND);
        }
        d.fill(world, 0, 0, 0, 0, 0, 8, LOG, LOG);
        d.fill(world, 6, 0, 0, 6, 0, 8, LOG, LOG);
        d.fill(world, 12, 0, 0, 12, 0, 8, LOG, LOG);
        d.fill(world, 1, 0, 0, 11, 0, 0, LOG, LOG);
        d.fill(world, 1, 0, 8, 11, 0, 8, LOG, LOG);
        d.fill(world, 3, 0, 1, 3, 0, 7, FLOWING_WATER, FLOWING_WATER);
        d.fill(world, 9, 0, 1, 9, 0, 7, FLOWING_WATER, FLOWING_WATER);
        self.crops(&d, world, random, &[(0, 1), (0, 2), (1, 4), (1, 5), (2, 7), (2, 8), (3, 10), (3, 11)]);
        d.footing(world, 0..13, 0..9, 4, DIRT);
    }

    fn farm(&mut self, world: &mut World, random: &JavaRandom, clip: &StructureBox) {
        let base = self.base.clone();
        let d = Draw { b: &base, desert: self.desert, clip };
        d.air(world, 0, 1, 0, 6, 4, 8);
        d.fill(world, 1, 0, 1, 2, 0, 7, FARMLAND, FARMLAND);
        d.fill(world, 4, 0, 1, 5, 0, 7, FARMLAND, FARMLAND);
        d.fill(world, 0, 0, 0, 0, 0, 8, LOG, LOG);
        d.fill(world, 6, 0, 0, 6, 0, 8, LOG, LOG);
        d.fill(world, 1, 0, 0, 5, 0, 0, LOG, LOG);
        d.fill(world, 1, 0, 8, 5, 0, 8, LOG, LOG);
        d.fill(world, 3, 0, 1, 3, 0, 7, FLOWING_WATER, FLOWING_WATER);
        self.crops(&d, world, random, &[(0, 1), (0, 2), (1, 4), (1, 5)]);
        d.footing(world, 0..7, 0..9, 4, DIRT);
    }

    fn blacksmith(&mut self, world: &mut World, random: &JavaRandom, clip: &StructureBox) {
        let base = self.base.clone();
        let d = Draw { b: &base, desert: self.desert, clip };
        d.air(world, 0, 1, 0, 9, 4, 6);
        d.fill(world, 0, 0, 0, 9, 0, 6, COBBLESTONE, COBBLESTONE);
        d.fill(world, 0, 4, 0, 9, 4, 6, COBBLESTONE, COBBLESTONE);
        d.fill(world, 0, 5, 0, 9, 5, 6, STONE_SLAB, STONE_SLAB);
        d.air(world, 1, 5, 1, 8, 5, 5);
        d.fill(world, 1, 1, 0, 2, 3, 0, PLANKS, PLANKS);
        d.fill(world, 0, 1, 0, 0, 4, 0, LOG, LOG);
        d.fill(world, 3, 1, 0, 3, 4, 0, LOG, LOG);
        d.fill(world, 0, 1, 6, 0, 4, 6, LOG, LOG);
        d.set(world, PLANKS, 0, 3, 3, 1);
        d.fill(world, 3, 1, 2, 3, 3, 2, PLANKS, PLANKS);
        d.fill(world, 4, 1, 3, 5, 3, 3, PLANKS, PLANKS);
        d.fill(world, 0, 1, 1, 0, 3, 5, PLANKS, PLANKS);
        d.fill(world, 1, 1, 6, 5, 3, 6, PLANKS, PLANKS);
        d.fill(world, 5, 1, 0, 5, 3, 0, FENCE, FENCE);
        d.fill(world, 9, 1, 0, 9, 3, 0, FENCE, FENCE);
        d.fill(world, 6, 1, 4, 9, 4, 6, COBBLESTONE, COBBLESTONE);
        d.set(world, FLOWING_LAVA, 0, 7, 1, 5);
        d.set(world, FLOWING_LAVA, 0, 8, 1, 5);
        d.set(world, IRON_BARS, 0, 9, 2, 5);
        d.set(world, IRON_BARS, 0, 9, 2, 4);
        d.air(world, 7, 2, 4, 8, 2, 5);
        d.set(world, COBBLESTONE, 0, 6, 1, 3);
        d.set(world, FURNACE, 0, 6, 2, 3);
        d.set(world, FURNACE, 0, 6, 3, 3);
        d.set(world, DOUBLE_STONE_SLAB, 0, 8, 1, 1);
        d.set(world, GLASS_PANE, 0, 0, 2, 2);
        d.set(world, GLASS_PANE, 0, 0, 2, 4);
        d.set(world, GLASS_PANE, 0, 2, 2, 6);
        d.set(world, GLASS_PANE, 0, 4, 2, 6);
        d.set(world, FENCE, 0, 2, 1, 4);
        d.set(world, WOODEN_PRESSURE_PLATE, 0, 2, 2, 4);
        d.set(world, PLANKS, 0, 1, 1, 5);
        d.set(world, OAK_STAIRS, base.post_process_meta(OAK_STAIRS, 3), 2, 1, 5);
        d.set(world, OAK_STAIRS, base.post_process_meta(OAK_STAIRS, 1), 1, 1, 4);
        if !self.has_chest {
            let (y, x, z) = (base.transform_y(1), base.transform_x(5, 5), base.transform_z(5, 5));
            if clip.contains(x, y, z) {
                self.has_chest = true;
                let loot = SiteLoot::draw(world, vanilla::BLACKSMITH, random, |r| {
                    let loot: Vec<LootEntry> = BLACKSMITH_LOOT
                        .iter()
                        .map(|&(item, damage, min, max, weight)| LootEntry { item: ItemStack::new(item, 1, damage), min, max, weight })
                        .collect();
                    (loot, 3 + r.next_int_bounded(6))
                });
                base.place_chest_site(world, clip, random, 5, 1, 5, loot);
            }
        }
        for x in 6..=8 {
            if d.get(world, x, 0, -1) == 0 && d.get(world, x, -1, -1) != 0 {
                d.set(world, STONE_STAIRS, base.post_process_meta(STONE_STAIRS, 3), x, 0, -1);
            }
        }
        d.footing(world, 0..10, 0..7, 6, COBBLESTONE);
        self.spawn_villagers(world, clip, 7, 1, 1, 1);
    }

    fn large_house(&mut self, world: &mut World, clip: &StructureBox) {
        let base = self.base.clone();
        let d = Draw { b: &base, desert: self.desert, clip };
        d.air(world, 1, 1, 1, 7, 4, 4);
        d.air(world, 2, 1, 6, 8, 4, 10);
        d.fill(world, 2, 0, 5, 8, 0, 10, PLANKS, PLANKS);
        d.fill(world, 1, 0, 1, 7, 0, 4, PLANKS, PLANKS);
        d.fill(world, 0, 0, 0, 0, 3, 5, COBBLESTONE, COBBLESTONE);
        d.fill(world, 8, 0, 0, 8, 3, 10, COBBLESTONE, COBBLESTONE);
        d.fill(world, 1, 0, 0, 7, 2, 0, COBBLESTONE, COBBLESTONE);
        d.fill(world, 1, 0, 5, 2, 1, 5, COBBLESTONE, COBBLESTONE);
        d.fill(world, 2, 0, 6, 2, 3, 10, COBBLESTONE, COBBLESTONE);
        d.fill(world, 3, 0, 10, 7, 3, 10, COBBLESTONE, COBBLESTONE);
        d.fill(world, 1, 2, 0, 7, 3, 0, PLANKS, PLANKS);
        d.fill(world, 1, 2, 5, 2, 3, 5, PLANKS, PLANKS);
        d.fill(world, 0, 4, 1, 8, 4, 1, PLANKS, PLANKS);
        d.fill(world, 0, 4, 4, 3, 4, 4, PLANKS, PLANKS);
        d.fill(world, 0, 5, 2, 8, 5, 3, PLANKS, PLANKS);
        for (x, z) in [(0, 2), (0, 3), (8, 2), (8, 3), (8, 4)] {
            d.set(world, PLANKS, 0, x, 4, z);
        }
        let m3 = base.post_process_meta(OAK_STAIRS, 3);
        let m2 = base.post_process_meta(OAK_STAIRS, 2);
        for i in -1..=2 {
            for x in 0..=8 {
                d.set(world, OAK_STAIRS, m3, x, 4 + i, i);
                if (i > -1 || x <= 1) && (i > 0 || x <= 3) && (i > 1 || x <= 4 || x >= 6) {
                    d.set(world, OAK_STAIRS, m2, x, 4 + i, 5 - i);
                }
            }
        }
        d.fill(world, 3, 4, 5, 3, 4, 10, PLANKS, PLANKS);
        d.fill(world, 7, 4, 2, 7, 4, 10, PLANKS, PLANKS);
        d.fill(world, 4, 5, 4, 4, 5, 10, PLANKS, PLANKS);
        d.fill(world, 6, 5, 4, 6, 5, 10, PLANKS, PLANKS);
        d.fill(world, 5, 6, 3, 5, 6, 10, PLANKS, PLANKS);
        let m0 = base.post_process_meta(OAK_STAIRS, 0);
        for i in (1..=4).rev() {
            d.set(world, PLANKS, 0, i, 2 + i, 7 - i);
            for z in 8 - i..=10 {
                d.set(world, OAK_STAIRS, m0, i, 2 + i, z);
            }
        }
        let m1 = base.post_process_meta(OAK_STAIRS, 1);
        d.set(world, PLANKS, 0, 6, 6, 3);
        d.set(world, PLANKS, 0, 7, 5, 4);
        d.set(world, OAK_STAIRS, m1, 6, 6, 4);
        for x in 6..=8 {
            for z in 5..=10 {
                d.set(world, OAK_STAIRS, m1, x, 12 - x, z);
            }
        }
        let parts: [(i32, i32, i32, i32); 26] = [
            (LOG, 0, 2, 1),
            (LOG, 0, 2, 4),
            (GLASS_PANE, 0, 2, 2),
            (GLASS_PANE, 0, 2, 3),
            (LOG, 4, 2, 0),
            (GLASS_PANE, 5, 2, 0),
            (LOG, 6, 2, 0),
            (LOG, 8, 2, 1),
            (GLASS_PANE, 8, 2, 2),
            (GLASS_PANE, 8, 2, 3),
            (LOG, 8, 2, 4),
            (PLANKS, 8, 2, 5),
            (LOG, 8, 2, 6),
            (GLASS_PANE, 8, 2, 7),
            (GLASS_PANE, 8, 2, 8),
            (LOG, 8, 2, 9),
            (LOG, 2, 2, 6),
            (GLASS_PANE, 2, 2, 7),
            (GLASS_PANE, 2, 2, 8),
            (LOG, 2, 2, 9),
            (LOG, 4, 4, 10),
            (GLASS_PANE, 5, 4, 10),
            (LOG, 6, 4, 10),
            (PLANKS, 5, 5, 10),
            (0, 2, 1, 0),
            (0, 2, 2, 0),
        ];
        for (id, x, y, z) in parts {
            d.set(world, id, 0, x, y, z);
        }
        d.set(world, TORCH, 0, 2, 3, 1);
        d.door(world, 2, 1, 0, base.post_process_meta(WOODEN_DOOR, 1));
        d.air(world, 1, 0, -1, 3, 2, -1);
        d.front_step(world, 2);
        d.footing(world, 0..9, 0..5, 7, COBBLESTONE);
        d.footing(world, 2..9, 5..11, 7, COBBLESTONE);
        self.spawn_villagers(world, clip, 4, 1, 2, 2);
    }

    fn lamp_post(&mut self, world: &mut World, clip: &StructureBox) {
        let base = self.base.clone();
        let d = Draw { b: &base, desert: self.desert, clip };
        d.air(world, 0, 0, 0, 2, 3, 1);
        d.set(world, FENCE, 0, 1, 0, 0);
        d.set(world, FENCE, 0, 1, 1, 0);
        d.set(world, FENCE, 0, 1, 2, 0);
        d.set(world, WOOL, 15, 1, 3, 0);
        d.set(world, TORCH, 0, 0, 3, 0);
        d.set(world, TORCH, 0, 1, 3, 1);
        d.set(world, TORCH, 0, 2, 3, 0);
        d.set(world, TORCH, 0, 1, 3, -1);
    }
}
