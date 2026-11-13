//! Strongholds (`StrongholdStructure.Start`, `StrongholdPieces`), bug-for-bug.
//!
//! Vanilla behaviour kept:
//! - `RightTurn.of` is `LeftTurn.of` (a static method RightTurn inherits), so a picked right turn builds a LeftTurn
//!   (its weight entry is still counted and becomes `previous`); right turns never exist.
//! - The piece weights are static state reset per start; a piece type whose creation fails falls through to the next
//!   weight entries of the same draw (the remainder stays negative).
//! - `createStructure` rebuilds the start with the same Random until it contains a portal room.
//!
//! The `postProcess` bodies are translated by `tools/scripts/j2r.py` (see the end of the file).
#![allow(unused_mut, unused_variables, clippy::needless_return, clippy::collapsible_else_if)]

use super::{nbt_bool, nbt_int, nbt_string, Piece, PieceBase, StartKind, StructureBox, StructureStart};
use crate::block_entity::BlockEntity;
use crate::item::{self, ItemStack, LootEntry};
use crate::loot::{vanilla, SiteLoot};
use crate::nbt::{Nbt, NbtCompound};
use crate::world::World;
use mc_jvm::{JString, JavaRandom};

/// Loot tables: item, damage, min, max, weight.
type Loot = [(i32, i32, i32, i32, i32)];

/// `ChestCorridor.LOOT_ENTRIES`.
pub const CHEST_CORRIDOR_LOOT: [(i32, i32, i32, i32, i32); 18] = [
    (368, 0, 1, 1, 10),
    (264, 0, 1, 3, 3),
    (265, 0, 1, 5, 10),
    (266, 0, 1, 3, 5),
    (331, 0, 4, 9, 5),
    (297, 0, 1, 3, 15),
    (260, 0, 1, 3, 15),
    (257, 0, 1, 1, 5),
    (267, 0, 1, 1, 5),
    (307, 0, 1, 1, 5),
    (306, 0, 1, 1, 5),
    (308, 0, 1, 1, 5),
    (309, 0, 1, 1, 5),
    (322, 0, 1, 1, 1),
    (329, 0, 1, 1, 1),
    (417, 0, 1, 1, 1),
    (418, 0, 1, 1, 1),
    (419, 0, 1, 1, 1),
];

/// `Library.LOOT_ENTRIES`.
pub const LIBRARY_LOOT: [(i32, i32, i32, i32, i32); 4] = [(340, 0, 1, 3, 20), (339, 0, 2, 7, 20), (395, 0, 1, 1, 1), (345, 0, 1, 1, 1)];

/// `RoomCrossing.LOOT_ENTRIES`.
pub const ROOM_CROSSING_LOOT: [(i32, i32, i32, i32, i32); 7] =
    [(265, 0, 1, 5, 10), (266, 0, 1, 3, 5), (331, 0, 4, 9, 5), (263, 0, 3, 8, 10), (297, 0, 1, 3, 15), (260, 0, 1, 3, 15), (257, 0, 1, 1, 1)];

/// `LootEntry.addAll(entries, book)`.
fn with_book(entries: &Loot, book: LootEntry) -> Vec<LootEntry> {
    let mut v: Vec<LootEntry> = entries
        .iter()
        .map(|&(item, damage, min, max, weight)| LootEntry { item: ItemStack::new(item, 1, damage), min, max, weight })
        .collect();
    v.push(book);
    v
}

/// `StrongholdPiece.EntranceType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entrance {
    Opening,
    WoodDoor,
    Gates,
    IronDoor,
}

impl Entrance {
    fn name(self) -> &'static str {
        match self {
            Entrance::Opening => "OPENING",
            Entrance::WoodDoor => "WOOD_DOOR",
            // the original constant name (the mappings call it GATES); written to NBT as EntryDoor
            Entrance::Gates => "GRATES",
            Entrance::IronDoor => "IRON_DOOR",
        }
    }

    /// `EntranceType.valueOf(name)`: an unknown name is an `IllegalArgumentException` (a crash report).
    fn value_of(name: &str) -> Self {
        match name {
            "OPENING" => Entrance::Opening,
            "WOOD_DOOR" => Entrance::WoodDoor,
            "GRATES" => Entrance::Gates,
            "IRON_DOOR" => Entrance::IronDoor,
            _ => panic!("IllegalArgumentException: No enum constant StrongholdPiece.EntranceType.{name}"),
        }
    }

    /// `pickEntranceType(random)`: `nextInt(5)`, 0 and 1 an opening.
    fn pick(random: &JavaRandom) -> Self {
        match random.next_int_bounded(5) {
            2 => Entrance::WoodDoor,
            3 => Entrance::Gates,
            4 => Entrance::IronDoor,
            _ => Entrance::Opening,
        }
    }
}

/// The stronghold piece classes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    StraightCorridor,
    Prison,
    LeftTurn,
    RightTurn,
    RoomCrossing,
    StraightStairs,
    SpiralStaircase,
    FiveWayCrossing,
    ChestCorridor,
    Library,
    EndPortalRoom,
    PlainCorridor,
    Start,
}

/// `PIECE_WEIGHTS`: class, weight, max amount (0 = unlimited).
const WEIGHTS: [(Type, i32, i32); 11] = [
    (Type::StraightCorridor, 40, 0),
    (Type::Prison, 5, 5),
    (Type::LeftTurn, 20, 0),
    (Type::RightTurn, 20, 0),
    (Type::RoomCrossing, 10, 6),
    (Type::StraightStairs, 5, 5),
    (Type::SpiralStaircase, 5, 5),
    (Type::FiveWayCrossing, 5, 4),
    (Type::ChestCorridor, 5, 4),
    (Type::Library, 10, 2),
    (Type::EndPortalRoom, 20, 1),
];

/// A stronghold piece: the class and every class's fields (only its own are used).
#[derive(Clone, Debug)]
pub struct StrongholdPiece {
    pub base: PieceBase,
    pub ty: Type,
    pub entrance: Entrance,
    pub has_chest: bool,
    pub has_spawner: bool,
    pub left_low: bool,
    pub left_high: bool,
    pub right_low: bool,
    pub right_high: bool,
    pub tall: bool,
    pub steps: i32,
    pub room_type: i32,
    pub left: bool,
    pub right: bool,
    pub source: bool,
    /// The start piece's `endPortalRoom` as `getCenterPos()` of the start piece answers: the centre of that room's bounds (the
    /// bounds of a stronghold piece do not move once the start is made).
    pub portal_center: Option<(i32, i32, i32)>,
}

impl StrongholdPiece {
    fn new(ty: Type, depth: i32, bounds: StructureBox, facing: i32) -> Self {
        let mut base = PieceBase::new(depth, bounds);
        base.facing = facing;
        Self {
            base,
            ty,
            entrance: Entrance::Opening,
            has_chest: false,
            has_spawner: false,
            left_low: false,
            left_high: false,
            right_low: false,
            right_high: false,
            tall: false,
            steps: 0,
            room_type: 0,
            left: false,
            right: false,
            source: false,
            portal_center: None,
        }
    }

    pub fn base(&self) -> &PieceBase {
        &self.base
    }

    pub fn base_mut(&mut self) -> &mut PieceBase {
        &mut self.base
    }

    /// The constructor `(generationDepth, random, bounds, facing)` of each class (the Random draws are theirs).
    fn construct(ty: Type, depth: i32, random: &JavaRandom, bounds: StructureBox, facing: i32) -> Self {
        let mut p = Self::new(ty, depth, bounds, facing);
        match ty {
            Type::EndPortalRoom => {}
            Type::PlainCorridor => p.steps = if facing != 2 && facing != 0 { bounds.span_x() } else { bounds.span_z() },
            _ => p.entrance = Entrance::pick(random),
        }
        match ty {
            Type::FiveWayCrossing => {
                p.left_low = random.next_boolean();
                p.left_high = random.next_boolean();
                p.right_low = random.next_boolean();
                p.right_high = random.next_int_bounded(3) > 0;
            }
            Type::Library => p.tall = bounds.span_y() > 6,
            Type::RoomCrossing => p.room_type = random.next_int_bounded(5),
            Type::StraightCorridor => {
                p.left = random.next_int_bounded(2) == 0;
                p.right = random.next_int_bounded(2) == 0;
            }
            _ => {}
        }
        p
    }

    fn id(&self) -> &'static str {
        match self.ty {
            Type::ChestCorridor => "SHCC",
            Type::PlainCorridor => "SHFC",
            Type::FiveWayCrossing => "SH5C",
            Type::LeftTurn => "SHLT",
            Type::Library => "SHLi",
            Type::EndPortalRoom => "SHPR",
            Type::Prison => "SHPH",
            Type::RightTurn => "SHRT",
            Type::RoomCrossing => "SHRC",
            Type::SpiralStaircase => "SHSD",
            Type::Start => "SHStart",
            Type::StraightCorridor => "SHS",
            Type::StraightStairs => "SHSSD",
        }
    }

    /// `StructureManager.getPieceFromNbt` for the ids `StrongholdPieces.register` registered: the class's no-argument constructor,
    /// then `readNbt` (`StrongholdPiece.readNbt` reads `EntryDoor` with `EntranceType.valueOf`, then the class's own fields).
    pub fn from_nbt(id: &str, c: &NbtCompound) -> Option<Self> {
        let ty = match id {
            "SHCC" => Type::ChestCorridor,
            "SHFC" => Type::PlainCorridor,
            "SH5C" => Type::FiveWayCrossing,
            "SHLT" => Type::LeftTurn,
            "SHLi" => Type::Library,
            "SHPR" => Type::EndPortalRoom,
            "SHPH" => Type::Prison,
            // (the original never writes one - RightTurn.of is LeftTurn.of - but a saved "SHRT" reads back as RightTurn)
            "SHRT" => Type::RightTurn,
            "SHRC" => Type::RoomCrossing,
            "SHSD" => Type::SpiralStaircase,
            "SHStart" => Type::Start,
            "SHS" => Type::StraightCorridor,
            "SHSSD" => Type::StraightStairs,
            _ => return None,
        };
        let base = PieceBase::from_nbt(c);
        let mut p = Self::new(ty, base.depth, base.bounds, base.facing);
        p.entrance = Entrance::value_of(&nbt_string(c, "EntryDoor"));
        match ty {
            Type::ChestCorridor => p.has_chest = nbt_bool(c, "Chest"),
            Type::EndPortalRoom => p.has_spawner = nbt_bool(c, "Mob"),
            Type::FiveWayCrossing => {
                p.left_low = nbt_bool(c, "leftLow");
                p.left_high = nbt_bool(c, "leftHigh");
                p.right_low = nbt_bool(c, "rightLow");
                p.right_high = nbt_bool(c, "rightHigh");
            }
            Type::Library => p.tall = nbt_bool(c, "Tall"),
            Type::PlainCorridor => p.steps = nbt_int(c, "Steps"),
            Type::RoomCrossing => p.room_type = nbt_int(c, "Type"),
            Type::SpiralStaircase | Type::Start => p.source = nbt_bool(c, "Source"),
            Type::StraightCorridor => {
                p.left = nbt_bool(c, "Left");
                p.right = nbt_bool(c, "Right");
            }
            Type::LeftTurn | Type::RightTurn | Type::Prison | Type::StraightStairs => {}
        }
        Some(p)
    }

    /// `toNbt()`: the header, `EntryDoor`, then the class's fields.
    pub fn to_nbt(&self) -> NbtCompound {
        let mut c = self.base.nbt_header(self.id());
        c.put("EntryDoor", Nbt::String(JString::from(self.entrance.name())));
        let flag = |b: bool| Nbt::Byte(b as i8);
        match self.ty {
            Type::ChestCorridor => c.put("Chest", flag(self.has_chest)),
            Type::EndPortalRoom => c.put("Mob", flag(self.has_spawner)),
            Type::FiveWayCrossing => {
                c.put("leftLow", flag(self.left_low));
                c.put("leftHigh", flag(self.left_high));
                c.put("rightLow", flag(self.right_low));
                c.put("rightHigh", flag(self.right_high));
            }
            Type::Library => c.put("Tall", flag(self.tall)),
            Type::PlainCorridor => c.put("Steps", Nbt::Int(self.steps)),
            Type::RoomCrossing => c.put("Type", Nbt::Int(self.room_type)),
            Type::SpiralStaircase | Type::Start => c.put("Source", flag(self.source)),
            Type::StraightCorridor => {
                c.put("Left", flag(self.left));
                c.put("Right", flag(self.right));
            }
            Type::LeftTurn | Type::RightTurn | Type::Prison | Type::StraightStairs => {}
        }
        c
    }

    pub fn post_process(&mut self, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        let b = self.base.clone();
        match self.ty {
            Type::ChestCorridor => self.post_process_chest_corridor(&b, world, random, clip),
            Type::EndPortalRoom => self.post_process_end_portal_room(&b, world, random, clip),
            Type::FiveWayCrossing => self.post_process_five_way_crossing(&b, world, random, clip),
            Type::LeftTurn => self.post_process_left_turn(&b, world, random, clip),
            Type::Library => self.post_process_library(&b, world, random, clip),
            Type::PlainCorridor => self.post_process_plain_corridor(&b, world, random, clip),
            Type::Prison => self.post_process_prison(&b, world, random, clip),
            Type::RoomCrossing => self.post_process_room_crossing(&b, world, random, clip),
            Type::SpiralStaircase | Type::Start => self.post_process_spiral_staircase(&b, world, random, clip),
            Type::StraightCorridor => self.post_process_straight_corridor(&b, world, random, clip),
            Type::StraightStairs => self.post_process_straight_stairs(&b, world, random, clip),
            Type::RightTurn => self.post_process_right_turn(&b, world, random, clip),
        }
    }
}

/// `isValidBounds(box)`: above y 10.
fn valid_bounds(b: &StructureBox) -> bool {
    b.min_y > 10
}

/// The generation state: `StrongholdPieces`' static `currentWeights` / `forcedPiece` / `totalWeight` and the start
/// piece's `previous`, `endPortalRoom` and `children`.
struct Gen<'r> {
    random: &'r JavaRandom,
    /// `currentWeights`: indices into `WEIGHTS`
    weights: Vec<usize>,
    generated: [i32; 11],
    forced: Option<Type>,
    previous: Option<usize>,
    children: Vec<usize>,
    /// `start.endPortalRoom` (set by the end portal room's `addChildren`): its index among the pieces.
    end_portal_room: Option<usize>,
    start_min_x: i32,
    start_min_z: i32,
}

/// `getIntersectingPiece(pieces, box)`: the first piece whose bounds meet the box.
fn intersecting(pieces: &[Piece], b: &StructureBox) -> Option<usize> {
    pieces.iter().position(|p| p.base().bounds.intersects(b))
}

impl Gen<'_> {
    /// `StrongholdPieceWeight.isValid(generationDepth)` (Library and EndPortalRoom override it) and `isValid()`.
    fn valid_at(&self, w: usize, depth: i32) -> bool {
        self.valid(w)
            && match WEIGHTS[w].0 {
                Type::Library => depth > 4,
                Type::EndPortalRoom => depth > 5,
                _ => true,
            }
    }

    fn valid(&self, w: usize) -> bool {
        WEIGHTS[w].2 == 0 || self.generated[w] < WEIGHTS[w].2
    }

    /// `createPiece(type, ...)`: the class's static `of`.
    #[allow(clippy::too_many_arguments)]
    fn create(&self, ty: Type, pieces: &[Piece], x: i32, y: i32, z: i32, facing: i32, depth: i32) -> Option<StrongholdPiece> {
        let r = self.random;
        let fits = |b: &StructureBox| valid_bounds(b) && intersecting(pieces, b).is_none();
        let simple = |ty: Type, ox: i32, oy: i32, sx: i32, sy: i32, sz: i32| {
            let b = StructureBox::orient(x, y, z, ox, oy, 0, sx, sy, sz, facing);
            if fits(&b) { Some(StrongholdPiece::construct(ty, depth, r, b, facing)) } else { None }
        };
        match ty {
            Type::StraightCorridor => simple(ty, -1, -1, 5, 5, 7),
            Type::Prison => simple(ty, -1, -1, 9, 5, 11),
            // RightTurn.of is the inherited LeftTurn.of
            Type::LeftTurn | Type::RightTurn => simple(Type::LeftTurn, -1, -1, 5, 5, 5),
            Type::RoomCrossing => simple(ty, -4, -1, 11, 7, 11),
            Type::StraightStairs => simple(ty, -1, -7, 5, 11, 8),
            Type::SpiralStaircase => simple(ty, -1, -7, 5, 11, 5),
            Type::FiveWayCrossing => simple(ty, -4, -3, 10, 9, 11),
            Type::ChestCorridor => simple(ty, -1, -1, 5, 5, 7),
            Type::Library => {
                let mut b = StructureBox::orient(x, y, z, -4, -1, 0, 14, 11, 15, facing);
                if !fits(&b) {
                    b = StructureBox::orient(x, y, z, -4, -1, 0, 14, 6, 15, facing);
                    if !fits(&b) {
                        return None;
                    }
                }
                Some(StrongholdPiece::construct(ty, depth, r, b, facing))
            }
            Type::EndPortalRoom => simple(ty, -4, -1, 11, 8, 16),
            Type::PlainCorridor | Type::Start => unreachable!(),
        }
    }

    /// `updateTotalWeight()`: the total of the current weights; false when no limited piece is left.
    fn update_total_weight(&self) -> (bool, i32) {
        let mut any = false;
        let mut total = 0i32;
        for &w in &self.weights {
            if WEIGHTS[w].2 > 0 && self.generated[w] < WEIGHTS[w].2 {
                any = true;
            }
            total += WEIGHTS[w].1;
        }
        (any, total)
    }

    /// `generateNextPiece(start, pieces, random, x, y, z, facing, generationDepth)`.
    #[allow(clippy::too_many_arguments)]
    fn next_piece(&mut self, pieces: &[Piece], x: i32, y: i32, z: i32, facing: i32, depth: i32) -> Option<StrongholdPiece> {
        let (any, total) = self.update_total_weight();
        if !any {
            return None;
        }
        if let Some(forced) = self.forced {
            let p = self.create(forced, pieces, x, y, z, facing, depth);
            self.forced = None;
            if p.is_some() {
                return p;
            }
        }
        let mut tries = 0;
        while tries < 5 {
            tries += 1;
            let mut r = self.random.next_int_bounded(total);
            for k in 0..self.weights.len() {
                let w = self.weights[k];
                r -= WEIGHTS[w].1;
                if r < 0 {
                    if !self.valid_at(w, depth) || self.previous == Some(w) {
                        break;
                    }
                    if let Some(p) = self.create(WEIGHTS[w].0, pieces, x, y, z, facing, depth) {
                        self.generated[w] += 1;
                        self.previous = Some(w);
                        if !self.valid(w) {
                            self.weights.remove(k);
                        }
                        return Some(p);
                    }
                }
            }
        }
        // PlainCorridor.findSize: a corridor up to the piece in the way, if that piece is at the same height
        let b = StructureBox::orient(x, y, z, -1, -1, 0, 5, 5, 4, facing);
        let hit = intersecting(pieces, &b)?;
        let hb = pieces[hit].base().bounds;
        if hb.min_y == b.min_y {
            for len in (1..=3).rev() {
                let shorter = StructureBox::orient(x, y, z, -1, -1, 0, 5, 5, len - 1, facing);
                if !hb.intersects(&shorter) {
                    let size = StructureBox::orient(x, y, z, -1, -1, 0, 5, 5, len, facing);
                    return if size.min_y > 1 { Some(StrongholdPiece::construct(Type::PlainCorridor, depth, self.random, size, facing)) } else { None };
                }
            }
        }
        None
    }

    /// `tryGenerateNextPiece(start, pieces, random, x, y, z, facing, generationDepth)`: within 112 blocks of the start
    /// piece; a new piece is appended to the pieces and to the start's children.
    #[allow(clippy::too_many_arguments)]
    fn try_next(&mut self, pieces: &mut Vec<Piece>, x: i32, y: i32, z: i32, facing: i32, depth: i32) {
        if depth > 50 {
            return;
        }
        if (x - self.start_min_x).abs() <= 112 && (z - self.start_min_z).abs() <= 112 {
            if let Some(p) = self.next_piece(pieces, x, y, z, facing, depth + 1) {
                pieces.push(Piece::Stronghold(p));
                self.children.push(pieces.len() - 1);
            }
        }
    }

    /// `generatePieceForward(start, pieces, random, offset, yOffset)`.
    fn forward(&mut self, pieces: &mut Vec<Piece>, b: &PieceBase, offset: i32, y_offset: i32) {
        let bb = &b.bounds;
        match b.facing {
            0 => self.try_next(pieces, bb.min_x + offset, bb.min_y + y_offset, bb.max_z + 1, b.facing, b.depth),
            1 => self.try_next(pieces, bb.min_x - 1, bb.min_y + y_offset, bb.min_z + offset, b.facing, b.depth),
            2 => self.try_next(pieces, bb.min_x + offset, bb.min_y + y_offset, bb.min_z - 1, b.facing, b.depth),
            3 => self.try_next(pieces, bb.max_x + 1, bb.min_y + y_offset, bb.min_z + offset, b.facing, b.depth),
            _ => {}
        }
    }

    /// `generatePieceLeft(start, pieces, random, yOffset, offset)`.
    fn left(&mut self, pieces: &mut Vec<Piece>, b: &PieceBase, y_offset: i32, offset: i32) {
        let bb = &b.bounds;
        match b.facing {
            0 | 2 => self.try_next(pieces, bb.min_x - 1, bb.min_y + y_offset, bb.min_z + offset, 1, b.depth),
            1 | 3 => self.try_next(pieces, bb.min_x + offset, bb.min_y + y_offset, bb.min_z - 1, 2, b.depth),
            _ => {}
        }
    }

    /// `generatePieceRight(start, pieces, random, yOffset, offset)`.
    fn right(&mut self, pieces: &mut Vec<Piece>, b: &PieceBase, y_offset: i32, offset: i32) {
        let bb = &b.bounds;
        match b.facing {
            0 | 2 => self.try_next(pieces, bb.max_x + 1, bb.min_y + y_offset, bb.min_z + offset, 3, b.depth),
            1 | 3 => self.try_next(pieces, bb.min_x + offset, bb.min_y + y_offset, bb.max_z + 1, 0, b.depth),
            _ => {}
        }
    }

    /// `addChildren(start, pieces, random)` of the piece at `index`.
    fn add_children(&mut self, pieces: &mut Vec<Piece>, index: usize) {
        let p = match &pieces[index] {
            Piece::Stronghold(p) => p.clone(),
            _ => unreachable!(),
        };
        let b = &p.base;
        match p.ty {
            Type::ChestCorridor | Type::Prison | Type::StraightStairs => self.forward(pieces, b, 1, 1),
            Type::EndPortalRoom => self.end_portal_room = Some(index),
            Type::FiveWayCrossing => {
                let (mut low, mut high) = (3, 5);
                if b.facing == 1 || b.facing == 2 {
                    low = 8 - low;
                    high = 8 - high;
                }
                self.forward(pieces, b, 5, 1);
                if p.left_low {
                    self.left(pieces, b, low, 1);
                }
                if p.left_high {
                    self.left(pieces, b, high, 7);
                }
                if p.right_low {
                    self.right(pieces, b, low, 1);
                }
                if p.right_high {
                    self.right(pieces, b, high, 7);
                }
            }
            Type::LeftTurn => {
                if b.facing != 2 && b.facing != 3 {
                    self.right(pieces, b, 1, 1);
                } else {
                    self.left(pieces, b, 1, 1);
                }
            }
            Type::Library | Type::PlainCorridor => {}
            Type::RoomCrossing => {
                self.forward(pieces, b, 4, 1);
                self.left(pieces, b, 1, 4);
                self.right(pieces, b, 1, 4);
            }
            Type::SpiralStaircase | Type::Start => {
                if p.source {
                    self.forced = Some(Type::FiveWayCrossing);
                }
                self.forward(pieces, b, 1, 1);
            }
            Type::StraightCorridor => {
                self.forward(pieces, b, 1, 1);
                if p.left {
                    self.left(pieces, b, 1, 2);
                }
                if p.right {
                    self.right(pieces, b, 1, 2);
                }
            }
            Type::RightTurn => {
                if b.facing != 2 && b.facing != 3 {
                    self.left(pieces, b, 1, 1);
                } else {
                    self.right(pieces, b, 1, 1);
                }
            }
        }
    }
}

/// `new StrongholdStructure.Start(world, random, chunkX, chunkZ)`; the bool is whether it has a portal room.
fn try_start(random: &JavaRandom, cx: i32, cz: i32) -> (StructureStart, bool) {
    // resetWeights()
    let mut g = Gen {
        random,
        weights: (0..WEIGHTS.len()).collect(),
        generated: [0; 11],
        forced: None,
        previous: None,
        children: Vec::new(),
        end_portal_room: None,
        start_min_x: 0,
        start_min_z: 0,
    };
    // StrongholdPieces.Start(0, random, x, z) = SpiralStaircase(0, random, x, z): the source staircase
    let (x, z) = ((cx << 4) + 2, (cz << 4) + 2);
    let facing = random.next_int_bounded(4);
    let mut start = StrongholdPiece::new(Type::Start, 0, StructureBox::new(x, 64, z, x + 5 - 1, 74, z + 5 - 1), facing);
    start.source = true;
    g.start_min_x = start.base.bounds.min_x;
    g.start_min_z = start.base.bounds.min_z;
    let mut pieces = vec![Piece::Stronghold(start)];
    g.add_children(&mut pieces, 0);
    while !g.children.is_empty() {
        let k = random.next_int_bounded(g.children.len() as i32) as usize;
        let index = g.children.remove(k);
        g.add_children(&mut pieces, index);
    }
    let mut s = StructureStart { kind: StartKind::Stronghold, chunk_x: cx, chunk_z: cz, pieces, bounds: StructureBox::infinite(), valid: None };
    s.find_bounds();
    s.move_below_sea_level(random, 10);
    if let Some(room) = g.end_portal_room {
        let b = s.pieces[room].base().bounds;
        let centre = (b.center_x(), b.center_y(), b.center_z());
        if let Piece::Stronghold(p) = &mut s.pieces[0] {
            p.portal_center = Some(centre);
        }
    }
    (s, g.end_portal_room.is_some())
}

/// `StrongholdStructure.createStructure(x, z)`: starts until one has a portal room.
pub fn create_start(random: &JavaRandom, cx: i32, cz: i32) -> StructureStart {
    loop {
        let (s, portal) = try_start(random, cx, cz);
        if portal {
            return s;
        }
    }
}

// ---- generated by j2r from StrongholdPieces.*.postProcess (reviewed; the spawner lines are hand-written)

impl StrongholdPiece {
    /// `ChestCorridor.postProcess`.
    fn post_process_chest_corridor(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        if b.borders_on_liquids(world, clip) {
            return false;
        }
        b.fill_stone_bricks(world, clip, random, 0, 0, 0, 4, 4, 6, true);
        entrance(b, world, clip, self.entrance, 1, 1, 0);
        entrance(b, world, clip, Entrance::Opening, 1, 1, 6);
        b.fill_outline(world, clip, 3, 1, 2, 3, 1, 4, 98, 98, false);
        b.set(world, 44, 5, 3, 1, 1, clip);
        b.set(world, 44, 5, 3, 1, 5, clip);
        b.set(world, 44, 5, 3, 2, 2, clip);
        b.set(world, 44, 5, 3, 2, 4, clip);
        for var4 in 2..=4 {
            b.set(world, 44, 5, 2, 1, var4, clip);
        }
        if !self.has_chest {
            let mut var7: i32 = b.transform_y(2);
            let mut var5: i32 = b.transform_x(3, 3);
            let mut var6: i32 = b.transform_z(3, 3);
            if clip.contains(var5, var7, var6) {
                self.has_chest = true;
                let loot = SiteLoot::draw(world, vanilla::STRONGHOLD_CORRIDOR, random, |r| (with_book(&CHEST_CORRIDOR_LOOT, item::enchanted_book_loot(r)), 2 + r.next_int_bounded(2)));
                b.place_chest_site(world, clip, random, 3, 2, 3, loot);
            }
        }
        true
    }

    /// `EndPortalRoom.postProcess`.
    fn post_process_end_portal_room(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        b.fill_stone_bricks(world, clip, random, 0, 0, 0, 10, 7, 15, false);
        entrance(b, world, clip, Entrance::Gates, 4, 1, 0);
        let mut var4: i32 = 6;
        b.fill_stone_bricks(world, clip, random, 1, var4, 1, 1, var4, 14, false);
        b.fill_stone_bricks(world, clip, random, 9, var4, 1, 9, var4, 14, false);
        b.fill_stone_bricks(world, clip, random, 2, var4, 1, 8, var4, 2, false);
        b.fill_stone_bricks(world, clip, random, 2, var4, 14, 8, var4, 14, false);
        b.fill_stone_bricks(world, clip, random, 1, 1, 1, 2, 1, 4, false);
        b.fill_stone_bricks(world, clip, random, 8, 1, 1, 9, 1, 4, false);
        b.fill_outline(world, clip, 1, 1, 1, 1, 1, 3, 10, 10, false);
        b.fill_outline(world, clip, 9, 1, 1, 9, 1, 3, 10, 10, false);
        b.fill_stone_bricks(world, clip, random, 3, 1, 8, 7, 1, 12, false);
        b.fill_outline(world, clip, 4, 1, 9, 6, 1, 11, 10, 10, false);
        for var5 in (3..14).step_by(2) {
            b.fill_outline(world, clip, 0, 3, var5, 0, 4, var5, 101, 101, false);
            b.fill_outline(world, clip, 10, 3, var5, 10, 4, var5, 101, 101, false);
        }
        for var14 in (2..9).step_by(2) {
            b.fill_outline(world, clip, var14, 3, 15, var14, 4, 15, 101, 101, false);
        }
        let mut var15: i32 = b.post_process_meta(109, 3);
        b.fill_stone_bricks(world, clip, random, 4, 1, 5, 6, 1, 7, false);
        b.fill_stone_bricks(world, clip, random, 4, 2, 6, 6, 2, 7, false);
        b.fill_stone_bricks(world, clip, random, 4, 3, 7, 6, 3, 7, false);
        for var6 in 4..=6 {
            b.set(world, 109, var15, var6, 1, 4, clip);
            b.set(world, 109, var15, var6, 2, 5, clip);
            b.set(world, 109, var15, var6, 3, 6, clip);
        }
        let mut var16: i32 = 2;
        let mut var7: i32 = 0;
        let mut var8: i32 = 3;
        let mut var9: i32 = 1;
        match b.facing {
            0 => {
                var16 = 0;
                var7 = 2;
            }
            1 => {
                var16 = 1;
                var7 = 3;
                var8 = 0;
                var9 = 2;
            }
            3 => {
                var16 = 3;
                var7 = 1;
                var8 = 0;
                var9 = 2;
            }
            _ => {
            }
        }
        b.set(world, 120, var16 + (if random.next_float() > 0.9f32 { 4 } else { 0 }), 4, 3, 8, clip);
        b.set(world, 120, var16 + (if random.next_float() > 0.9f32 { 4 } else { 0 }), 5, 3, 8, clip);
        b.set(world, 120, var16 + (if random.next_float() > 0.9f32 { 4 } else { 0 }), 6, 3, 8, clip);
        b.set(world, 120, var7 + (if random.next_float() > 0.9f32 { 4 } else { 0 }), 4, 3, 12, clip);
        b.set(world, 120, var7 + (if random.next_float() > 0.9f32 { 4 } else { 0 }), 5, 3, 12, clip);
        b.set(world, 120, var7 + (if random.next_float() > 0.9f32 { 4 } else { 0 }), 6, 3, 12, clip);
        b.set(world, 120, var8 + (if random.next_float() > 0.9f32 { 4 } else { 0 }), 3, 3, 9, clip);
        b.set(world, 120, var8 + (if random.next_float() > 0.9f32 { 4 } else { 0 }), 3, 3, 10, clip);
        b.set(world, 120, var8 + (if random.next_float() > 0.9f32 { 4 } else { 0 }), 3, 3, 11, clip);
        b.set(world, 120, var9 + (if random.next_float() > 0.9f32 { 4 } else { 0 }), 7, 3, 9, clip);
        b.set(world, 120, var9 + (if random.next_float() > 0.9f32 { 4 } else { 0 }), 7, 3, 10, clip);
        b.set(world, 120, var9 + (if random.next_float() > 0.9f32 { 4 } else { 0 }), 7, 3, 11, clip);
        if !self.has_spawner {
            var4 = b.transform_y(3);
            let mut var10: i32 = b.transform_x(5, 6);
            let mut var11: i32 = b.transform_z(5, 6);
            if clip.contains(var10, var4, var11) {
                self.has_spawner = true;
                world.set_block_with_metadata(var10, var4, var11, 52, 0, 2);
                if let Some(BlockEntity::MobSpawner(s)) = world.get_block_entity(var10, var4, var11) {
                    s.entity_type = "Silverfish".into();
                }
            }
        }
        true
    }

    /// `FiveWayCrossing.postProcess`.
    fn post_process_five_way_crossing(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        if b.borders_on_liquids(world, clip) {
            return false;
        }
        b.fill_stone_bricks(world, clip, random, 0, 0, 0, 9, 8, 10, true);
        entrance(b, world, clip, self.entrance, 4, 3, 0);
        if self.left_low {
            b.fill_outline(world, clip, 0, 3, 1, 0, 5, 3, 0, 0, false);
        }
        if self.right_low {
            b.fill_outline(world, clip, 9, 3, 1, 9, 5, 3, 0, 0, false);
        }
        if self.left_high {
            b.fill_outline(world, clip, 0, 5, 7, 0, 7, 9, 0, 0, false);
        }
        if self.right_high {
            b.fill_outline(world, clip, 9, 5, 7, 9, 7, 9, 0, 0, false);
        }
        b.fill_outline(world, clip, 5, 1, 10, 7, 3, 10, 0, 0, false);
        b.fill_stone_bricks(world, clip, random, 1, 2, 1, 8, 2, 6, false);
        b.fill_stone_bricks(world, clip, random, 4, 1, 5, 4, 4, 9, false);
        b.fill_stone_bricks(world, clip, random, 8, 1, 5, 8, 4, 9, false);
        b.fill_stone_bricks(world, clip, random, 1, 4, 7, 3, 4, 9, false);
        b.fill_stone_bricks(world, clip, random, 1, 3, 5, 3, 3, 6, false);
        b.fill_outline(world, clip, 1, 3, 4, 3, 3, 4, 44, 44, false);
        b.fill_outline(world, clip, 1, 4, 6, 3, 4, 6, 44, 44, false);
        b.fill_stone_bricks(world, clip, random, 5, 1, 7, 7, 1, 8, false);
        b.fill_outline(world, clip, 5, 1, 9, 7, 1, 9, 44, 44, false);
        b.fill_outline(world, clip, 5, 2, 7, 7, 2, 7, 44, 44, false);
        b.fill_outline(world, clip, 4, 5, 7, 4, 5, 9, 44, 44, false);
        b.fill_outline(world, clip, 8, 5, 7, 8, 5, 9, 44, 44, false);
        b.fill_outline(world, clip, 5, 5, 7, 7, 5, 9, 43, 43, false);
        b.set(world, 50, 0, 6, 5, 6, clip);
        true
    }

    /// `LeftTurn.postProcess`.
    fn post_process_left_turn(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        if b.borders_on_liquids(world, clip) {
            return false;
        }
        b.fill_stone_bricks(world, clip, random, 0, 0, 0, 4, 4, 4, true);
        entrance(b, world, clip, self.entrance, 1, 1, 0);
        if b.facing != 2 && b.facing != 3 {
            b.fill_outline(world, clip, 4, 1, 1, 4, 3, 3, 0, 0, false);
        } else {
            b.fill_outline(world, clip, 0, 1, 1, 0, 3, 3, 0, 0, false);
        }
        true
    }

    /// `RightTurn.postProcess` (a piece read from a saved structure only: the original never creates one).
    fn post_process_right_turn(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        if b.borders_on_liquids(world, clip) {
            return false;
        }
        b.fill_stone_bricks(world, clip, random, 0, 0, 0, 4, 4, 4, true);
        entrance(b, world, clip, self.entrance, 1, 1, 0);
        if b.facing != 2 && b.facing != 3 {
            b.fill_outline(world, clip, 0, 1, 1, 0, 3, 3, 0, 0, false);
        } else {
            b.fill_outline(world, clip, 4, 1, 1, 4, 3, 3, 0, 0, false);
        }
        true
    }

    /// `Library.postProcess`.
    fn post_process_library(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        if b.borders_on_liquids(world, clip) {
            return false;
        }
        let mut var4: i32 = 11;
        if !self.tall {
            var4 = 6;
        }
        b.fill_stone_bricks(world, clip, random, 0, 0, 0, 13, var4 - 1, 14, true);
        entrance(b, world, clip, self.entrance, 4, 1, 0);
        b.fill_random_outline(world, clip, random, 0.07f32, 2, 1, 1, 11, 4, 13, 30, 30, false);
        let mut var5: bool = true;
        let mut var6: i32 = 12;
        for var7 in 1..=13 {
            if (var7 - 1) % 4 == 0 {
                b.fill_outline(world, clip, 1, 1, var7, 1, 4, var7, 5, 5, false);
                b.fill_outline(world, clip, 12, 1, var7, 12, 4, var7, 5, 5, false);
                b.set(world, 50, 0, 2, 3, var7, clip);
                b.set(world, 50, 0, 11, 3, var7, clip);
                if self.tall {
                    b.fill_outline(world, clip, 1, 6, var7, 1, 9, var7, 5, 5, false);
                    b.fill_outline(world, clip, 12, 6, var7, 12, 9, var7, 5, 5, false);
                }
            } else {
                b.fill_outline(world, clip, 1, 1, var7, 1, 4, var7, 47, 47, false);
                b.fill_outline(world, clip, 12, 1, var7, 12, 4, var7, 47, 47, false);
                if self.tall {
                    b.fill_outline(world, clip, 1, 6, var7, 1, 9, var7, 47, 47, false);
                    b.fill_outline(world, clip, 12, 6, var7, 12, 9, var7, 47, 47, false);
                }
            }
        }
        for var10 in (3..12).step_by(2) {
            b.fill_outline(world, clip, 3, 1, var10, 4, 3, var10, 47, 47, false);
            b.fill_outline(world, clip, 6, 1, var10, 7, 3, var10, 47, 47, false);
            b.fill_outline(world, clip, 9, 1, var10, 10, 3, var10, 47, 47, false);
        }
        if self.tall {
            b.fill_outline(world, clip, 1, 5, 1, 3, 5, 13, 5, 5, false);
            b.fill_outline(world, clip, 10, 5, 1, 12, 5, 13, 5, 5, false);
            b.fill_outline(world, clip, 4, 5, 1, 9, 5, 2, 5, 5, false);
            b.fill_outline(world, clip, 4, 5, 12, 9, 5, 13, 5, 5, false);
            b.set(world, 5, 0, 9, 5, 11, clip);
            b.set(world, 5, 0, 8, 5, 11, clip);
            b.set(world, 5, 0, 9, 5, 10, clip);
            b.fill_outline(world, clip, 3, 6, 2, 3, 6, 12, 85, 85, false);
            b.fill_outline(world, clip, 10, 6, 2, 10, 6, 10, 85, 85, false);
            b.fill_outline(world, clip, 4, 6, 2, 9, 6, 2, 85, 85, false);
            b.fill_outline(world, clip, 4, 6, 12, 8, 6, 12, 85, 85, false);
            b.set(world, 85, 0, 9, 6, 11, clip);
            b.set(world, 85, 0, 8, 6, 11, clip);
            b.set(world, 85, 0, 9, 6, 10, clip);
            let mut var11: i32 = b.post_process_meta(65, 3);
            b.set(world, 65, var11, 10, 1, 13, clip);
            b.set(world, 65, var11, 10, 2, 13, clip);
            b.set(world, 65, var11, 10, 3, 13, clip);
            b.set(world, 65, var11, 10, 4, 13, clip);
            b.set(world, 65, var11, 10, 5, 13, clip);
            b.set(world, 65, var11, 10, 6, 13, clip);
            b.set(world, 65, var11, 10, 7, 13, clip);
            let mut var8: i32 = 7;
            let mut var9: i32 = 7;
            b.set(world, 85, 0, var8 - 1, 9, var9, clip);
            b.set(world, 85, 0, var8, 9, var9, clip);
            b.set(world, 85, 0, var8 - 1, 8, var9, clip);
            b.set(world, 85, 0, var8, 8, var9, clip);
            b.set(world, 85, 0, var8 - 1, 7, var9, clip);
            b.set(world, 85, 0, var8, 7, var9, clip);
            b.set(world, 85, 0, var8 - 2, 7, var9, clip);
            b.set(world, 85, 0, var8 + 1, 7, var9, clip);
            b.set(world, 85, 0, var8 - 1, 7, var9 - 1, clip);
            b.set(world, 85, 0, var8 - 1, 7, var9 + 1, clip);
            b.set(world, 85, 0, var8, 7, var9 - 1, clip);
            b.set(world, 85, 0, var8, 7, var9 + 1, clip);
            b.set(world, 50, 0, var8 - 2, 8, var9, clip);
            b.set(world, 50, 0, var8 + 1, 8, var9, clip);
            b.set(world, 50, 0, var8 - 1, 8, var9 - 1, clip);
            b.set(world, 50, 0, var8 - 1, 8, var9 + 1, clip);
            b.set(world, 50, 0, var8, 8, var9 - 1, clip);
            b.set(world, 50, 0, var8, 8, var9 + 1, clip);
        }
        let loot = SiteLoot::draw(world, vanilla::STRONGHOLD_LIBRARY, random, |r| (with_book(&LIBRARY_LOOT, item::enchanted_book_loot_with(r, 1, 5, 2)), 1 + r.next_int_bounded(4)));
        b.place_chest_site(world, clip, random, 3, 3, 5, loot);
        if self.tall {
            b.set(world, 0, 0, 12, 9, 1, clip);
            let loot = SiteLoot::draw(world, vanilla::STRONGHOLD_LIBRARY, random, |r| (with_book(&LIBRARY_LOOT, item::enchanted_book_loot_with(r, 1, 5, 2)), 1 + r.next_int_bounded(4)));
            b.place_chest_site(world, clip, random, 12, 8, 1, loot);
        }
        true
    }

    /// `PlainCorridor.postProcess`.
    fn post_process_plain_corridor(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        if b.borders_on_liquids(world, clip) {
            return false;
        }
        for var4 in 0..self.steps {
            b.set(world, 98, 0, 0, 0, var4, clip);
            b.set(world, 98, 0, 1, 0, var4, clip);
            b.set(world, 98, 0, 2, 0, var4, clip);
            b.set(world, 98, 0, 3, 0, var4, clip);
            b.set(world, 98, 0, 4, 0, var4, clip);
            for var5 in 1..=3 {
                b.set(world, 98, 0, 0, var5, var4, clip);
                b.set(world, 0, 0, 1, var5, var4, clip);
                b.set(world, 0, 0, 2, var5, var4, clip);
                b.set(world, 0, 0, 3, var5, var4, clip);
                b.set(world, 98, 0, 4, var5, var4, clip);
            }
            b.set(world, 98, 0, 0, 4, var4, clip);
            b.set(world, 98, 0, 1, 4, var4, clip);
            b.set(world, 98, 0, 2, 4, var4, clip);
            b.set(world, 98, 0, 3, 4, var4, clip);
            b.set(world, 98, 0, 4, 4, var4, clip);
        }
        true
    }

    /// `Prison.postProcess`.
    fn post_process_prison(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        if b.borders_on_liquids(world, clip) {
            return false;
        }
        b.fill_stone_bricks(world, clip, random, 0, 0, 0, 8, 4, 10, true);
        entrance(b, world, clip, self.entrance, 1, 1, 0);
        b.fill_outline(world, clip, 1, 1, 10, 3, 3, 10, 0, 0, false);
        b.fill_stone_bricks(world, clip, random, 4, 1, 1, 4, 3, 1, false);
        b.fill_stone_bricks(world, clip, random, 4, 1, 3, 4, 3, 3, false);
        b.fill_stone_bricks(world, clip, random, 4, 1, 7, 4, 3, 7, false);
        b.fill_stone_bricks(world, clip, random, 4, 1, 9, 4, 3, 9, false);
        b.fill_outline(world, clip, 4, 1, 4, 4, 3, 6, 101, 101, false);
        b.fill_outline(world, clip, 5, 1, 5, 7, 3, 5, 101, 101, false);
        b.set(world, 101, 0, 4, 3, 2, clip);
        b.set(world, 101, 0, 4, 3, 8, clip);
        b.set(world, 71, b.post_process_meta(71, 3), 4, 1, 2, clip);
        b.set(world, 71, b.post_process_meta(71, 3) + 8, 4, 2, 2, clip);
        b.set(world, 71, b.post_process_meta(71, 3), 4, 1, 8, clip);
        b.set(world, 71, b.post_process_meta(71, 3) + 8, 4, 2, 8, clip);
        true
    }

    /// `RoomCrossing.postProcess`.
    fn post_process_room_crossing(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        if b.borders_on_liquids(world, clip) {
            return false;
        }
        b.fill_stone_bricks(world, clip, random, 0, 0, 0, 10, 6, 10, true);
        entrance(b, world, clip, self.entrance, 4, 1, 0);
        b.fill_outline(world, clip, 4, 1, 10, 6, 3, 10, 0, 0, false);
        b.fill_outline(world, clip, 0, 1, 4, 0, 3, 6, 0, 0, false);
        b.fill_outline(world, clip, 10, 1, 4, 10, 3, 6, 0, 0, false);
        match self.room_type {
            0 => {
                b.set(world, 98, 0, 5, 1, 5, clip);
                b.set(world, 98, 0, 5, 2, 5, clip);
                b.set(world, 98, 0, 5, 3, 5, clip);
                b.set(world, 50, 0, 4, 3, 5, clip);
                b.set(world, 50, 0, 6, 3, 5, clip);
                b.set(world, 50, 0, 5, 3, 4, clip);
                b.set(world, 50, 0, 5, 3, 6, clip);
                b.set(world, 44, 0, 4, 1, 4, clip);
                b.set(world, 44, 0, 4, 1, 5, clip);
                b.set(world, 44, 0, 4, 1, 6, clip);
                b.set(world, 44, 0, 6, 1, 4, clip);
                b.set(world, 44, 0, 6, 1, 5, clip);
                b.set(world, 44, 0, 6, 1, 6, clip);
                b.set(world, 44, 0, 5, 1, 4, clip);
                b.set(world, 44, 0, 5, 1, 6, clip);
            }
            1 => {
                for var8 in 0..5 {
                    b.set(world, 98, 0, 3, 1, 3 + var8, clip);
                    b.set(world, 98, 0, 7, 1, 3 + var8, clip);
                    b.set(world, 98, 0, 3 + var8, 1, 3, clip);
                    b.set(world, 98, 0, 3 + var8, 1, 7, clip);
                }
                b.set(world, 98, 0, 5, 1, 5, clip);
                b.set(world, 98, 0, 5, 2, 5, clip);
                b.set(world, 98, 0, 5, 3, 5, clip);
                b.set(world, 8, 0, 5, 4, 5, clip);
            }
            2 => {
                for var4 in 1..=9 {
                    b.set(world, 4, 0, 1, 3, var4, clip);
                    b.set(world, 4, 0, 9, 3, var4, clip);
                }
                for var5 in 1..=9 {
                    b.set(world, 4, 0, var5, 3, 1, clip);
                    b.set(world, 4, 0, var5, 3, 9, clip);
                }
                b.set(world, 4, 0, 5, 1, 4, clip);
                b.set(world, 4, 0, 5, 1, 6, clip);
                b.set(world, 4, 0, 5, 3, 4, clip);
                b.set(world, 4, 0, 5, 3, 6, clip);
                b.set(world, 4, 0, 4, 1, 5, clip);
                b.set(world, 4, 0, 6, 1, 5, clip);
                b.set(world, 4, 0, 4, 3, 5, clip);
                b.set(world, 4, 0, 6, 3, 5, clip);
                for var6 in 1..=3 {
                    b.set(world, 4, 0, 4, var6, 4, clip);
                    b.set(world, 4, 0, 6, var6, 4, clip);
                    b.set(world, 4, 0, 4, var6, 6, clip);
                    b.set(world, 4, 0, 6, var6, 6, clip);
                }
                b.set(world, 50, 0, 5, 3, 5, clip);
                for var7 in 2..=8 {
                    b.set(world, 5, 0, 2, 3, var7, clip);
                    b.set(world, 5, 0, 3, 3, var7, clip);
                    if var7 <= 3 || var7 >= 7 {
                        b.set(world, 5, 0, 4, 3, var7, clip);
                        b.set(world, 5, 0, 5, 3, var7, clip);
                        b.set(world, 5, 0, 6, 3, var7, clip);
                    }
                    b.set(world, 5, 0, 7, 3, var7, clip);
                    b.set(world, 5, 0, 8, 3, var7, clip);
                }
                b.set(world, 65, b.post_process_meta(65, 4), 9, 1, 3, clip);
                b.set(world, 65, b.post_process_meta(65, 4), 9, 2, 3, clip);
                b.set(world, 65, b.post_process_meta(65, 4), 9, 3, 3, clip);
                let loot = SiteLoot::draw(world, vanilla::STRONGHOLD_CROSSING, random, |r| (with_book(&ROOM_CROSSING_LOOT, item::enchanted_book_loot(r)), 1 + r.next_int_bounded(4)));
                b.place_chest_site(world, clip, random, 3, 4, 8, loot);
            }
            _ => {
            }
        }
        true
    }

    /// `SpiralStaircase.postProcess`.
    fn post_process_spiral_staircase(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        if b.borders_on_liquids(world, clip) {
            return false;
        }
        b.fill_stone_bricks(world, clip, random, 0, 0, 0, 4, 10, 4, true);
        entrance(b, world, clip, self.entrance, 1, 7, 0);
        entrance(b, world, clip, Entrance::Opening, 1, 1, 4);
        b.set(world, 98, 0, 2, 6, 1, clip);
        b.set(world, 98, 0, 1, 5, 1, clip);
        b.set(world, 44, 0, 1, 6, 1, clip);
        b.set(world, 98, 0, 1, 5, 2, clip);
        b.set(world, 98, 0, 1, 4, 3, clip);
        b.set(world, 44, 0, 1, 5, 3, clip);
        b.set(world, 98, 0, 2, 4, 3, clip);
        b.set(world, 98, 0, 3, 3, 3, clip);
        b.set(world, 44, 0, 3, 4, 3, clip);
        b.set(world, 98, 0, 3, 3, 2, clip);
        b.set(world, 98, 0, 3, 2, 1, clip);
        b.set(world, 44, 0, 3, 3, 1, clip);
        b.set(world, 98, 0, 2, 2, 1, clip);
        b.set(world, 98, 0, 1, 1, 1, clip);
        b.set(world, 44, 0, 1, 2, 1, clip);
        b.set(world, 98, 0, 1, 1, 2, clip);
        b.set(world, 44, 0, 1, 1, 3, clip);
        true
    }

    /// `StraightCorridor.postProcess`.
    fn post_process_straight_corridor(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        if b.borders_on_liquids(world, clip) {
            return false;
        }
        b.fill_stone_bricks(world, clip, random, 0, 0, 0, 4, 4, 6, true);
        entrance(b, world, clip, self.entrance, 1, 1, 0);
        entrance(b, world, clip, Entrance::Opening, 1, 1, 6);
        b.set_with_threshold(world, clip, random, 0.1f32, 1, 2, 1, 50, 0);
        b.set_with_threshold(world, clip, random, 0.1f32, 3, 2, 1, 50, 0);
        b.set_with_threshold(world, clip, random, 0.1f32, 1, 2, 5, 50, 0);
        b.set_with_threshold(world, clip, random, 0.1f32, 3, 2, 5, 50, 0);
        if self.left {
            b.fill_outline(world, clip, 0, 1, 2, 0, 3, 4, 0, 0, false);
        }
        if self.right {
            b.fill_outline(world, clip, 4, 1, 2, 4, 3, 4, 0, 0, false);
        }
        true
    }

    /// `StraightStairs.postProcess`.
    fn post_process_straight_stairs(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        if b.borders_on_liquids(world, clip) {
            return false;
        }
        b.fill_stone_bricks(world, clip, random, 0, 0, 0, 4, 10, 7, true);
        entrance(b, world, clip, self.entrance, 1, 7, 0);
        entrance(b, world, clip, Entrance::Opening, 1, 1, 7);
        let mut var4: i32 = b.post_process_meta(67, 2);
        for var5 in 0..6 {
            b.set(world, 67, var4, 1, 6 - var5, 1 + var5, clip);
            b.set(world, 67, var4, 2, 6 - var5, 1 + var5, clip);
            b.set(world, 67, var4, 3, 6 - var5, 1 + var5, clip);
            if var5 < 5 {
                b.set(world, 98, 0, 1, 5 - var5, 1 + var5, clip);
                b.set(world, 98, 0, 2, 5 - var5, 1 + var5, clip);
                b.set(world, 98, 0, 3, 5 - var5, 1 + var5, clip);
            }
        }
        true
    }
}

/// `StrongholdPiece.generateEntrance(world, random, bounds, type, x, y, z)` (the Random is unused).
#[allow(clippy::too_many_arguments)]
fn entrance(b: &PieceBase, world: &mut World, clip: &StructureBox, ty: Entrance, x: i32, y: i32, z: i32) {
    match ty {
        Entrance::WoodDoor => {
            b.set(world, 98, 0, x, y, z, clip);
            b.set(world, 98, 0, x, y + 1, z, clip);
            b.set(world, 98, 0, x, y + 2, z, clip);
            b.set(world, 98, 0, x + 1, y + 2, z, clip);
            b.set(world, 98, 0, x + 2, y + 2, z, clip);
            b.set(world, 98, 0, x + 2, y + 1, z, clip);
            b.set(world, 98, 0, x + 2, y, z, clip);
            b.set(world, 64, 0, x + 1, y, z, clip);
            b.set(world, 64, 8, x + 1, y + 1, z, clip);
        }
        Entrance::Gates => {
            b.set(world, 0, 0, x + 1, y, z, clip);
            b.set(world, 0, 0, x + 1, y + 1, z, clip);
            b.set(world, 101, 0, x, y, z, clip);
            b.set(world, 101, 0, x, y + 1, z, clip);
            b.set(world, 101, 0, x, y + 2, z, clip);
            b.set(world, 101, 0, x + 1, y + 2, z, clip);
            b.set(world, 101, 0, x + 2, y + 2, z, clip);
            b.set(world, 101, 0, x + 2, y + 1, z, clip);
            b.set(world, 101, 0, x + 2, y, z, clip);
        }
        Entrance::IronDoor => {
            b.set(world, 98, 0, x, y, z, clip);
            b.set(world, 98, 0, x, y + 1, z, clip);
            b.set(world, 98, 0, x, y + 2, z, clip);
            b.set(world, 98, 0, x + 1, y + 2, z, clip);
            b.set(world, 98, 0, x + 2, y + 2, z, clip);
            b.set(world, 98, 0, x + 2, y + 1, z, clip);
            b.set(world, 98, 0, x + 2, y, z, clip);
            b.set(world, 71, 0, x + 1, y, z, clip);
            b.set(world, 71, 8, x + 1, y + 1, z, clip);
            b.set(world, 77, b.post_process_meta(77, 4), x + 2, y + 1, z + 1, clip);
            b.set(world, 77, b.post_process_meta(77, 3), x + 2, y + 1, z - 1, clip);
        }
        _ => {
            b.fill_outline(world, clip, x, y, z, x + 3 - 1, y + 3 - 1, z, 0, 0, false);
        }
    }
}
