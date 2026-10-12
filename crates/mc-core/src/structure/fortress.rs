//! Nether fortresses (`FortressStructure`, `FortressStructure.Start`, `FortressPieces`), bug-for-bug.
//!
//! Vanilla behaviour kept:
//! - The piece weights are static objects shared by every start; a start resets their counts and puts them into two
//!   fresh lists (bridge and castle pieces). A maxed-out weight leaves its list. `previous` compares weight identity.
//! - `getTotalWeight` returns -1 when no weight with a maximum has room left (unlimited connector pieces do not count),
//!   and then only a bridge end is tried.
//! - Beyond 112 blocks from the start a bridge end is made but never added to the pieces (only returned).
//! - `BridgeStairs.of` names its depth parameter `type`; it is the generation depth all the same.

use super::{Piece, PieceBase, StartKind, StructureBox, StructureStart};
use crate::nbt::{Nbt, NbtCompound};
use crate::world::World;
use mc_jvm::JavaRandom;

/// The fortress piece classes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    BridgeCrossing,
    BridgeEnd,
    StraightBridge,
    StairsCorridor,
    CorridorBalcony,
    CastleEntrance,
    SmallCorridorCrossing,
    SmallCorridorLeftTurn,
    SmallCorridor,
    SmallCorridorRightTurn,
    NetherwartFarm,
    BlazeSpawner,
    LargeCrossing,
    BridgeStairs,
    Start,
}

impl Type {
    /// `StructureManager.registerPiece` ids.
    fn id(self) -> &'static str {
        match self {
            Type::BridgeCrossing => "NeBCr",
            Type::BridgeEnd => "NeBEF",
            Type::StraightBridge => "NeBS",
            Type::StairsCorridor => "NeCCS",
            Type::CorridorBalcony => "NeCTB",
            Type::CastleEntrance => "NeCE",
            Type::SmallCorridorCrossing => "NeSCSC",
            Type::SmallCorridorLeftTurn => "NeSCLT",
            Type::SmallCorridor => "NeSC",
            Type::SmallCorridorRightTurn => "NeSCRT",
            Type::NetherwartFarm => "NeCSR",
            Type::BlazeSpawner => "NeMT",
            Type::LargeCrossing => "NeRC",
            Type::BridgeStairs => "NeSR",
            Type::Start => "NeStart",
        }
    }
}

/// `BRIDGE_PIECE_WEIGHTS` and `CASTLE_PIECE_WEIGHTS`: class, weight, max amount (0 = unlimited), connector.
const WEIGHTS: [(Type, i32, i32, bool); 13] = [
    (Type::StraightBridge, 30, 0, true),
    (Type::BridgeCrossing, 10, 4, false),
    (Type::LargeCrossing, 10, 4, false),
    (Type::BridgeStairs, 10, 3, false),
    (Type::BlazeSpawner, 5, 2, false),
    (Type::CastleEntrance, 5, 1, false),
    (Type::SmallCorridor, 25, 0, true),
    (Type::SmallCorridorCrossing, 15, 5, false),
    (Type::SmallCorridorRightTurn, 5, 10, false),
    (Type::SmallCorridorLeftTurn, 5, 10, false),
    (Type::StairsCorridor, 10, 3, true),
    (Type::CorridorBalcony, 7, 2, false),
    (Type::NetherwartFarm, 5, 2, false),
];
/// The first castle weight in `WEIGHTS`.
const CASTLE: usize = 6;

/// A fortress piece: the class and every class's fields (only its own are used).
#[derive(Clone, Debug)]
pub struct FortressPiece {
    pub base: PieceBase,
    pub ty: Type,
    /// SmallCorridorLeftTurn / SmallCorridorRightTurn: "Chest".
    pub has_chest: bool,
    /// BlazeSpawner: "Mob" (the spawner was placed).
    pub has_spawner: bool,
    /// BridgeEnd: "Seed" (`random.nextInt()`).
    pub seed: i32,
}

impl FortressPiece {
    fn new(ty: Type, depth: i32, bounds: StructureBox, facing: i32) -> Self {
        let mut base = PieceBase::new(depth, bounds);
        base.facing = facing;
        Self { base, ty, has_chest: false, has_spawner: false, seed: 0 }
    }

    pub fn base(&self) -> &PieceBase {
        &self.base
    }

    pub fn base_mut(&mut self) -> &mut PieceBase {
        &mut self.base
    }

    /// `toNbt()`: the header, then the class's fields.
    pub fn to_nbt(&self) -> NbtCompound {
        let mut c = self.base.nbt_header(self.ty.id());
        match self.ty {
            Type::SmallCorridorLeftTurn | Type::SmallCorridorRightTurn => c.put("Chest", Nbt::Byte(self.has_chest as i8)),
            Type::BlazeSpawner => c.put("Mob", Nbt::Byte(self.has_spawner as i8)),
            Type::BridgeEnd => c.put("Seed", Nbt::Int(self.seed)),
            _ => {}
        }
        c
    }

    pub fn post_process(&mut self, _world: &mut World, _random: &JavaRandom, _clip: &StructureBox) -> bool {
        panic!("fortress piece {:?} postProcess not ported yet", self.ty)
    }
}

/// `isValidBounds(box)`: above y 10.
fn valid_bounds(b: &StructureBox) -> bool {
    b.min_y > 10
}

/// The generation state: the start's two weight lists (indices into `WEIGHTS`), the shared counts, `previous`
/// (a weight) and `children` (indices into the pieces).
struct Gen<'r> {
    random: &'r JavaRandom,
    bridge: Vec<usize>,
    castle: Vec<usize>,
    generated: [i32; 13],
    previous: Option<usize>,
    children: Vec<usize>,
    start_min_x: i32,
    start_min_z: i32,
}

impl Gen<'_> {
    fn valid(&self, w: usize) -> bool {
        WEIGHTS[w].2 == 0 || self.generated[w] < WEIGHTS[w].2
    }

    /// `getTotalWeight(weights)`.
    fn total_weight(&self, list: &[usize]) -> i32 {
        let mut any = false;
        let mut total = 0;
        for &w in list {
            if WEIGHTS[w].2 > 0 && self.generated[w] < WEIGHTS[w].2 {
                any = true;
            }
            total += WEIGHTS[w].1;
        }
        if any { total } else { -1 }
    }

    /// `FortressPieces.createPiece(weight, ...)`: the class's `of`.
    #[allow(clippy::too_many_arguments)]
    fn create(&self, ty: Type, pieces: &[Piece], x: i32, y: i32, z: i32, facing: i32, depth: i32) -> Option<FortressPiece> {
        let (ox, oy, oz, sx, sy, sz) = match ty {
            Type::StraightBridge => (-1, -3, 0, 5, 10, 19),
            Type::BridgeCrossing => (-8, -3, 0, 19, 10, 19),
            Type::LargeCrossing => (-2, 0, 0, 7, 9, 7),
            Type::BridgeStairs => (-2, 0, 0, 7, 11, 7),
            Type::BlazeSpawner => (-2, 0, 0, 7, 8, 9),
            Type::CastleEntrance => (-5, -3, 0, 13, 14, 13),
            Type::SmallCorridor | Type::SmallCorridorCrossing | Type::SmallCorridorRightTurn | Type::SmallCorridorLeftTurn => {
                (-1, 0, 0, 5, 7, 5)
            }
            Type::StairsCorridor => (-1, -7, 0, 5, 14, 10),
            Type::CorridorBalcony => (-3, 0, 0, 9, 7, 9),
            Type::NetherwartFarm => (-5, -3, 0, 13, 14, 13),
            Type::BridgeEnd => (-1, -3, 0, 5, 10, 8),
            Type::Start => unreachable!("the start is not made by createPiece"),
        };
        let b = StructureBox::orient(x, y, z, ox, oy, oz, sx, sy, sz, facing);
        if !valid_bounds(&b) || pieces.iter().any(|p| p.base().bounds.intersects(&b)) {
            return None;
        }
        let mut p = FortressPiece::new(ty, depth, b, facing);
        match ty {
            Type::SmallCorridorLeftTurn | Type::SmallCorridorRightTurn => p.has_chest = self.random.next_int_bounded(3) == 0,
            Type::BridgeEnd => p.seed = self.random.next_int(),
            _ => {}
        }
        Some(p)
    }

    /// The weighted `generateNextPiece(start, weights, pieces, random, x, y, z, facing, depth)`.
    #[allow(clippy::too_many_arguments)]
    fn next_weighted(&mut self, castle: bool, pieces: &[Piece], x: i32, y: i32, z: i32, facing: i32, depth: i32) -> Option<FortressPiece> {
        let list = if castle { self.castle.clone() } else { self.bridge.clone() };
        let total = self.total_weight(&list);
        let ok = total > 0 && depth <= 30;
        let mut tries = 0;
        while tries < 5 && ok {
            tries += 1;
            let mut r = self.random.next_int_bounded(total);
            for &w in &list {
                r -= WEIGHTS[w].1;
                if r < 0 {
                    if !self.valid(w) || (Some(w) == self.previous && !WEIGHTS[w].3) {
                        break;
                    }
                    if let Some(p) = self.create(WEIGHTS[w].0, pieces, x, y, z, facing, depth) {
                        self.generated[w] += 1;
                        self.previous = Some(w);
                        if !self.valid(w) {
                            let l = if castle { &mut self.castle } else { &mut self.bridge };
                            if let Some(i) = l.iter().position(|&v| v == w) {
                                l.remove(i);
                            }
                        }
                        return Some(p);
                    }
                }
            }
        }
        self.create(Type::BridgeEnd, pieces, x, y, z, facing, depth)
    }

    /// The outer `generateNextPiece(start, pieces, random, x, y, z, facing, depth, castle)`.
    #[allow(clippy::too_many_arguments)]
    fn next(&mut self, pieces: &mut Vec<Piece>, x: i32, y: i32, z: i32, facing: i32, depth: i32, castle: bool) {
        if (x - self.start_min_x).abs() <= 112 && (z - self.start_min_z).abs() <= 112 {
            if let Some(p) = self.next_weighted(castle, pieces, x, y, z, facing, depth + 1) {
                pieces.push(Piece::Fortress(p));
                self.children.push(pieces.len() - 1);
            }
        } else {
            // made (its constructor draws the seed) but returned only, never added
            let _ = self.create(Type::BridgeEnd, pieces, x, y, z, facing, depth);
        }
    }

    /// `generatePieceForward(start, pieces, random, offset, yOffset, castle)`.
    fn forward(&mut self, pieces: &mut Vec<Piece>, at: usize, offset: i32, y_offset: i32, castle: bool) {
        let b = pieces[at].base().clone();
        let (bb, f, d) = (b.bounds, b.facing, b.depth);
        match f {
            0 => self.next(pieces, bb.min_x + offset, bb.min_y + y_offset, bb.max_z + 1, f, d, castle),
            1 => self.next(pieces, bb.min_x - 1, bb.min_y + y_offset, bb.min_z + offset, f, d, castle),
            2 => self.next(pieces, bb.min_x + offset, bb.min_y + y_offset, bb.min_z - 1, f, d, castle),
            3 => self.next(pieces, bb.max_x + 1, bb.min_y + y_offset, bb.min_z + offset, f, d, castle),
            _ => {}
        }
    }

    /// `generatePieceLeft(start, pieces, random, yOffset, offset, castle)`.
    fn left(&mut self, pieces: &mut Vec<Piece>, at: usize, y_offset: i32, offset: i32, castle: bool) {
        let b = pieces[at].base().clone();
        let (bb, f, d) = (b.bounds, b.facing, b.depth);
        match f {
            0 | 2 => self.next(pieces, bb.min_x - 1, bb.min_y + y_offset, bb.min_z + offset, 1, d, castle),
            1 | 3 => self.next(pieces, bb.min_x + offset, bb.min_y + y_offset, bb.min_z - 1, 2, d, castle),
            _ => {}
        }
    }

    /// `generatePieceRight(start, pieces, random, yOffset, offset, castle)`.
    fn right(&mut self, pieces: &mut Vec<Piece>, at: usize, y_offset: i32, offset: i32, castle: bool) {
        let b = pieces[at].base().clone();
        let (bb, f, d) = (b.bounds, b.facing, b.depth);
        match f {
            0 | 2 => self.next(pieces, bb.max_x + 1, bb.min_y + y_offset, bb.min_z + offset, 3, d, castle),
            1 | 3 => self.next(pieces, bb.min_x + offset, bb.min_y + y_offset, bb.max_z + 1, 0, d, castle),
            _ => {}
        }
    }

    /// `addChildren(start, pieces, random)` of the piece at `at`.
    fn add_children(&mut self, pieces: &mut Vec<Piece>, at: usize) {
        let (ty, facing) = match &pieces[at] {
            Piece::Fortress(p) => (p.ty, p.base.facing),
            _ => unreachable!(),
        };
        match ty {
            Type::BridgeCrossing | Type::Start => {
                self.forward(pieces, at, 8, 3, false);
                self.left(pieces, at, 3, 8, false);
                self.right(pieces, at, 3, 8, false);
            }
            Type::StraightBridge => self.forward(pieces, at, 1, 3, false),
            Type::LargeCrossing => {
                self.forward(pieces, at, 2, 0, false);
                self.left(pieces, at, 0, 2, false);
                self.right(pieces, at, 0, 2, false);
            }
            Type::BridgeStairs => self.right(pieces, at, 6, 2, false),
            Type::CastleEntrance => self.forward(pieces, at, 5, 3, true),
            Type::CorridorBalcony => {
                let off = if facing == 1 || facing == 2 { 5 } else { 1 };
                let c1 = self.random.next_int_bounded(8) > 0;
                self.left(pieces, at, 0, off, c1);
                let c2 = self.random.next_int_bounded(8) > 0;
                self.right(pieces, at, 0, off, c2);
            }
            Type::NetherwartFarm => {
                self.forward(pieces, at, 5, 3, true);
                self.forward(pieces, at, 5, 11, true);
            }
            Type::SmallCorridor | Type::StairsCorridor => self.forward(pieces, at, 1, 0, true),
            Type::SmallCorridorCrossing => {
                self.forward(pieces, at, 1, 0, true);
                self.left(pieces, at, 0, 1, true);
                self.right(pieces, at, 0, 1, true);
            }
            Type::SmallCorridorLeftTurn => self.left(pieces, at, 0, 1, true),
            Type::SmallCorridorRightTurn => self.right(pieces, at, 0, 1, true),
            Type::BridgeEnd | Type::BlazeSpawner => {}
        }
    }
}

/// `new FortressStructure.Start(world, random, chunkX, chunkZ)`: the start bridge crossing (facing drawn; its box
/// the same for every facing), its children, then random children until none are left; bounds; moved to y 48..70.
pub fn create_start(random: &JavaRandom, chunk_x: i32, chunk_z: i32) -> StructureStart {
    let (x, z) = ((chunk_x << 4) + 2, (chunk_z << 4) + 2);
    let facing = random.next_int_bounded(4);
    let b = StructureBox::new(x, 64, z, x + 19 - 1, 73, z + 19 - 1);
    let start = FortressPiece::new(Type::Start, 0, b, facing);
    let mut pieces = vec![Piece::Fortress(start)];
    let mut g = Gen {
        random,
        bridge: (0..CASTLE).collect(),
        castle: (CASTLE..WEIGHTS.len()).collect(),
        generated: [0; 13],
        previous: None,
        children: Vec::new(),
        start_min_x: b.min_x,
        start_min_z: b.min_z,
    };
    g.add_children(&mut pieces, 0);
    while !g.children.is_empty() {
        let i = random.next_int_bounded(g.children.len() as i32) as usize;
        let at = g.children.remove(i);
        g.add_children(&mut pieces, at);
    }
    let mut s = StructureStart { kind: StartKind::Fortress, chunk_x, chunk_z, pieces, bounds: StructureBox::infinite(), valid: None };
    s.find_bounds();
    s.move_between_y(random, 48, 70);
    s
}

/// `FortressStructure.isFeatureChunk(chunkX, chunkZ)`: one per 16x16 chunk region (a third of them), at a random chunk
/// 4..11 into it.
pub fn is_feature_chunk(random: &JavaRandom, world_seed: i64, chunk_x: i32, chunk_z: i32) -> bool {
    let (rx, rz) = (chunk_x >> 4, chunk_z >> 4);
    random.set_seed((rx ^ (rz << 4)) as i64 ^ world_seed);
    random.next_int();
    if random.next_int_bounded(3) != 0 {
        return false;
    }
    if chunk_x != (rx << 4) + 4 + random.next_int_bounded(8) {
        return false;
    }
    chunk_z == (rz << 4) + 4 + random.next_int_bounded(8)
}
