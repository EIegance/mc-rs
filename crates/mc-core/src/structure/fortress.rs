//! Nether fortresses (`FortressStructure`, `FortressStructure.Start`, `FortressPieces`), bug-for-bug.
//!
//! Vanilla behaviour kept:
//! - The piece weights are static objects shared by every start; a start resets their counts and puts them into two
//!   fresh lists (bridge and castle pieces). A maxed-out weight leaves its list. `previous` compares weight identity.
//! - `getTotalWeight` returns -1 when no weight with a maximum has room left (unlimited connector pieces do not count),
//!   and then only a bridge end is tried.
//! - Beyond 112 blocks from the start a bridge end is made but never added to the pieces (only returned).
//! - `BridgeStairs.of` names its depth parameter `type`; it is the generation depth all the same.
//! - The turn corridors place their chest when `Chest` is true and then clear it (the opposite of strongholds).
#![allow(unused_mut, unused_variables, clippy::needless_return, clippy::collapsible_else_if, clippy::manual_range_contains)]

use super::{nbt_bool, nbt_int, Piece, PieceBase, StartKind, StructureBox, StructureStart};
use crate::block_entity::BlockEntity;
use crate::item::{ItemStack, LootEntry};
use crate::loot::{vanilla, SiteLoot};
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
    fn from_id(id: &str) -> Option<Self> {
        Some(match id {
            "NeBCr" => Type::BridgeCrossing,
            "NeBEF" => Type::BridgeEnd,
            "NeBS" => Type::StraightBridge,
            "NeCCS" => Type::StairsCorridor,
            "NeCTB" => Type::CorridorBalcony,
            "NeCE" => Type::CastleEntrance,
            "NeSCSC" => Type::SmallCorridorCrossing,
            "NeSCLT" => Type::SmallCorridorLeftTurn,
            "NeSC" => Type::SmallCorridor,
            "NeSCRT" => Type::SmallCorridorRightTurn,
            "NeCSR" => Type::NetherwartFarm,
            "NeMT" => Type::BlazeSpawner,
            "NeRC" => Type::LargeCrossing,
            "NeSR" => Type::BridgeStairs,
            "NeStart" => Type::Start,
            _ => return None,
        })
    }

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

    /// `StructureManager.getPieceFromNbt` for the ids `FortressPieces.register` registered: the class's no-argument constructor,
    /// then `readNbt` (the header, then the class's own fields).
    pub fn from_nbt(id: &str, c: &NbtCompound) -> Option<Self> {
        let ty = Type::from_id(id)?;
        let base = PieceBase::from_nbt(c);
        let mut p = Self::new(ty, base.depth, base.bounds, base.facing);
        match ty {
            Type::SmallCorridorLeftTurn | Type::SmallCorridorRightTurn => p.has_chest = nbt_bool(c, "Chest"),
            Type::BlazeSpawner => p.has_spawner = nbt_bool(c, "Mob"),
            Type::BridgeEnd => p.seed = nbt_int(c, "Seed"),
            _ => {}
        }
        Some(p)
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

    pub fn post_process(&mut self, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        let b = self.base.clone();
        match self.ty {
            Type::BlazeSpawner => self.post_process_blaze_spawner(&b, world, random, clip),
            Type::BridgeCrossing | Type::Start => self.post_process_bridge_crossing(&b, world, random, clip),
            Type::BridgeEnd => self.post_process_bridge_end(&b, world, random, clip),
            Type::BridgeStairs => self.post_process_bridge_stairs(&b, world, random, clip),
            Type::CastleEntrance => self.post_process_castle_entrance(&b, world, random, clip),
            Type::CorridorBalcony => self.post_process_corridor_balcony(&b, world, random, clip),
            Type::LargeCrossing => self.post_process_large_crossing(&b, world, random, clip),
            Type::NetherwartFarm => self.post_process_netherwart_farm(&b, world, random, clip),
            Type::SmallCorridor => self.post_process_small_corridor(&b, world, random, clip),
            Type::SmallCorridorCrossing => self.post_process_small_corridor_crossing(&b, world, random, clip),
            Type::SmallCorridorLeftTurn => self.post_process_small_corridor_left_turn(&b, world, random, clip),
            Type::SmallCorridorRightTurn => self.post_process_small_corridor_right_turn(&b, world, random, clip),
            Type::StairsCorridor => self.post_process_stairs_corridor(&b, world, random, clip),
            Type::StraightBridge => self.post_process_straight_bridge(&b, world, random, clip),
        }
    }
}

/// `FortressPiece.LOOT_ENTRIES`: item, damage, min, max, weight.
pub const LOOT_ROWS: [(i32, i32, i32, i32, i32); 11] = [
    (264, 0, 1, 3, 5),
    (265, 0, 1, 5, 5),
    (266, 0, 1, 3, 15),
    (283, 0, 1, 1, 5),
    (315, 0, 1, 1, 5),
    (259, 0, 1, 1, 5),
    (372, 0, 3, 7, 5),
    (329, 0, 1, 1, 10),
    (418, 0, 1, 1, 8),
    (417, 0, 1, 1, 5),
    (419, 0, 1, 1, 3),
];

fn loot() -> Vec<LootEntry> {
    LOOT_ROWS
    .iter()
    .map(|&(item, damage, min, max, weight)| LootEntry { item: ItemStack::new(item, 1, damage), min, max, weight })
    .collect()
}

// The postProcess bodies, translated by tools/scripts/gen_fortress.py (j2r) and hand-fixed where marked in that
// script's companion (the bridge end's own Random, the blaze spawner, the castle entrance's lava, the loot table).
impl FortressPiece {
    /// `BlazeSpawner.postProcess`.
    fn post_process_blaze_spawner(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        b.fill_outline(world, clip, 0, 2, 0, 6, 7, 7, 0, 0, false);
        b.fill_outline(world, clip, 1, 0, 0, 5, 1, 7, 112, 112, false);
        b.fill_outline(world, clip, 1, 2, 1, 5, 2, 7, 112, 112, false);
        b.fill_outline(world, clip, 1, 3, 2, 5, 3, 7, 112, 112, false);
        b.fill_outline(world, clip, 1, 4, 3, 5, 4, 7, 112, 112, false);
        b.fill_outline(world, clip, 1, 2, 0, 1, 4, 2, 112, 112, false);
        b.fill_outline(world, clip, 5, 2, 0, 5, 4, 2, 112, 112, false);
        b.fill_outline(world, clip, 1, 5, 2, 1, 5, 3, 112, 112, false);
        b.fill_outline(world, clip, 5, 5, 2, 5, 5, 3, 112, 112, false);
        b.fill_outline(world, clip, 0, 5, 3, 0, 5, 8, 112, 112, false);
        b.fill_outline(world, clip, 6, 5, 3, 6, 5, 8, 112, 112, false);
        b.fill_outline(world, clip, 1, 5, 8, 5, 5, 8, 112, 112, false);
        b.set(world, 113, 0, 1, 6, 3, clip);
        b.set(world, 113, 0, 5, 6, 3, clip);
        b.fill_outline(world, clip, 0, 6, 3, 0, 6, 8, 113, 113, false);
        b.fill_outline(world, clip, 6, 6, 3, 6, 6, 8, 113, 113, false);
        b.fill_outline(world, clip, 1, 6, 8, 5, 7, 8, 113, 113, false);
        b.fill_outline(world, clip, 2, 8, 8, 4, 8, 8, 113, 113, false);
        if !self.has_spawner {
            let mut var4: i32 = b.transform_y(5);
            let mut var5: i32 = b.transform_x(3, 5);
            let mut var6: i32 = b.transform_z(3, 5);
            if clip.contains(var5, var4, var6) {
                self.has_spawner = true;
                world.set_block_with_metadata(var5, var4, var6, 52, 0, 2);
                if let Some(BlockEntity::MobSpawner(s)) = world.get_block_entity(var5, var4, var6) {
                    s.entity_type = "Blaze".into();
                }
            }
        }
        for var8 in 0..=6 {
            for var9 in 0..=6 {
                super::temple::fill_column_down(b, world, 112, 0, var8, -1, var9, clip);
            }
        }
        return true;
    }

    /// `BridgeCrossing.postProcess`.
    fn post_process_bridge_crossing(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        b.fill_outline(world, clip, 7, 3, 0, 11, 4, 18, 112, 112, false);
        b.fill_outline(world, clip, 0, 3, 7, 18, 4, 11, 112, 112, false);
        b.fill_outline(world, clip, 8, 5, 0, 10, 7, 18, 0, 0, false);
        b.fill_outline(world, clip, 0, 5, 8, 18, 7, 10, 0, 0, false);
        b.fill_outline(world, clip, 7, 5, 0, 7, 5, 7, 112, 112, false);
        b.fill_outline(world, clip, 7, 5, 11, 7, 5, 18, 112, 112, false);
        b.fill_outline(world, clip, 11, 5, 0, 11, 5, 7, 112, 112, false);
        b.fill_outline(world, clip, 11, 5, 11, 11, 5, 18, 112, 112, false);
        b.fill_outline(world, clip, 0, 5, 7, 7, 5, 7, 112, 112, false);
        b.fill_outline(world, clip, 11, 5, 7, 18, 5, 7, 112, 112, false);
        b.fill_outline(world, clip, 0, 5, 11, 7, 5, 11, 112, 112, false);
        b.fill_outline(world, clip, 11, 5, 11, 18, 5, 11, 112, 112, false);
        b.fill_outline(world, clip, 7, 2, 0, 11, 2, 5, 112, 112, false);
        b.fill_outline(world, clip, 7, 2, 13, 11, 2, 18, 112, 112, false);
        b.fill_outline(world, clip, 7, 0, 0, 11, 1, 3, 112, 112, false);
        b.fill_outline(world, clip, 7, 0, 15, 11, 1, 18, 112, 112, false);
        for var4 in 7..=11 {
            for var5 in 0..=2 {
                super::temple::fill_column_down(b, world, 112, 0, var4, -1, var5, clip);
                super::temple::fill_column_down(b, world, 112, 0, var4, -1, 18 - var5, clip);
            }
        }
        b.fill_outline(world, clip, 0, 2, 7, 5, 2, 11, 112, 112, false);
        b.fill_outline(world, clip, 13, 2, 7, 18, 2, 11, 112, 112, false);
        b.fill_outline(world, clip, 0, 0, 7, 3, 1, 11, 112, 112, false);
        b.fill_outline(world, clip, 15, 0, 7, 18, 1, 11, 112, 112, false);
        for var6 in 0..=2 {
            for var7 in 7..=11 {
                super::temple::fill_column_down(b, world, 112, 0, var6, -1, var7, clip);
                super::temple::fill_column_down(b, world, 112, 0, 18 - var6, -1, var7, clip);
            }
        }
        return true;
    }

    /// `BridgeEnd.postProcess`.
    fn post_process_bridge_end(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        let var4 = JavaRandom::new(self.seed as i64);
        for var5 in 0..=4 {
            for var6 in 3..=4 {
                let var7 = var4.next_int_bounded(8);
                b.fill_outline(world, clip, var5, var6, 0, var5, var6, var7, 112, 112, false);
            }
        }
        let mut var8 = var4.next_int_bounded(8);
        b.fill_outline(world, clip, 0, 5, 0, 0, 5, var8, 112, 112, false);
        var8 = var4.next_int_bounded(8);
        b.fill_outline(world, clip, 4, 5, 0, 4, 5, var8, 112, 112, false);
        for var10 in 0..=4 {
            let var12 = var4.next_int_bounded(5);
            b.fill_outline(world, clip, var10, 2, 0, var10, 2, var12, 112, 112, false);
        }
        for var11 in 0..=4 {
            for var13 in 0..=1 {
                let var14 = var4.next_int_bounded(3);
                b.fill_outline(world, clip, var11, var13, 0, var11, var13, var14, 112, 112, false);
            }
        }
        return true;
    }

    /// `BridgeStairs.postProcess`.
    fn post_process_bridge_stairs(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        b.fill_outline(world, clip, 0, 0, 0, 6, 1, 6, 112, 112, false);
        b.fill_outline(world, clip, 0, 2, 0, 6, 10, 6, 0, 0, false);
        b.fill_outline(world, clip, 0, 2, 0, 1, 8, 0, 112, 112, false);
        b.fill_outline(world, clip, 5, 2, 0, 6, 8, 0, 112, 112, false);
        b.fill_outline(world, clip, 0, 2, 1, 0, 8, 6, 112, 112, false);
        b.fill_outline(world, clip, 6, 2, 1, 6, 8, 6, 112, 112, false);
        b.fill_outline(world, clip, 1, 2, 6, 5, 8, 6, 112, 112, false);
        b.fill_outline(world, clip, 0, 3, 2, 0, 5, 4, 113, 113, false);
        b.fill_outline(world, clip, 6, 3, 2, 6, 5, 2, 113, 113, false);
        b.fill_outline(world, clip, 6, 3, 4, 6, 5, 4, 113, 113, false);
        b.set(world, 112, 0, 5, 2, 5, clip);
        b.fill_outline(world, clip, 4, 2, 5, 4, 3, 5, 112, 112, false);
        b.fill_outline(world, clip, 3, 2, 5, 3, 4, 5, 112, 112, false);
        b.fill_outline(world, clip, 2, 2, 5, 2, 5, 5, 112, 112, false);
        b.fill_outline(world, clip, 1, 2, 5, 1, 6, 5, 112, 112, false);
        b.fill_outline(world, clip, 1, 7, 1, 5, 7, 4, 112, 112, false);
        b.fill_outline(world, clip, 6, 8, 2, 6, 8, 4, 0, 0, false);
        b.fill_outline(world, clip, 2, 6, 0, 4, 8, 0, 112, 112, false);
        b.fill_outline(world, clip, 2, 5, 0, 4, 5, 0, 113, 113, false);
        for var4 in 0..=6 {
            for var5 in 0..=6 {
                super::temple::fill_column_down(b, world, 112, 0, var4, -1, var5, clip);
            }
        }
        return true;
    }

    /// `CastleEntrance.postProcess`.
    fn post_process_castle_entrance(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        b.fill_outline(world, clip, 0, 3, 0, 12, 4, 12, 112, 112, false);
        b.fill_outline(world, clip, 0, 5, 0, 12, 13, 12, 0, 0, false);
        b.fill_outline(world, clip, 0, 5, 0, 1, 12, 12, 112, 112, false);
        b.fill_outline(world, clip, 11, 5, 0, 12, 12, 12, 112, 112, false);
        b.fill_outline(world, clip, 2, 5, 11, 4, 12, 12, 112, 112, false);
        b.fill_outline(world, clip, 8, 5, 11, 10, 12, 12, 112, 112, false);
        b.fill_outline(world, clip, 5, 9, 11, 7, 12, 12, 112, 112, false);
        b.fill_outline(world, clip, 2, 5, 0, 4, 12, 1, 112, 112, false);
        b.fill_outline(world, clip, 8, 5, 0, 10, 12, 1, 112, 112, false);
        b.fill_outline(world, clip, 5, 9, 0, 7, 12, 1, 112, 112, false);
        b.fill_outline(world, clip, 2, 11, 2, 10, 12, 10, 112, 112, false);
        b.fill_outline(world, clip, 5, 8, 0, 7, 8, 0, 113, 113, false);
        for var4 in (1..=11).step_by(2) {
            b.fill_outline(world, clip, var4, 10, 0, var4, 11, 0, 113, 113, false);
            b.fill_outline(world, clip, var4, 10, 12, var4, 11, 12, 113, 113, false);
            b.fill_outline(world, clip, 0, 10, var4, 0, 11, var4, 113, 113, false);
            b.fill_outline(world, clip, 12, 10, var4, 12, 11, var4, 113, 113, false);
            b.set(world, 112, 0, var4, 13, 0, clip);
            b.set(world, 112, 0, var4, 13, 12, clip);
            b.set(world, 112, 0, 0, 13, var4, clip);
            b.set(world, 112, 0, 12, 13, var4, clip);
            b.set(world, 113, 0, var4 + 1, 13, 0, clip);
            b.set(world, 113, 0, var4 + 1, 13, 12, clip);
            b.set(world, 113, 0, 0, 13, var4 + 1, clip);
            b.set(world, 113, 0, 12, 13, var4 + 1, clip);
        }
        b.set(world, 113, 0, 0, 13, 0, clip);
        b.set(world, 113, 0, 0, 13, 12, clip);
        b.set(world, 113, 0, 0, 13, 0, clip);
        b.set(world, 113, 0, 12, 13, 0, clip);
        for var7 in (3..=9).step_by(2) {
            b.fill_outline(world, clip, 1, 7, var7, 1, 8, var7, 113, 113, false);
            b.fill_outline(world, clip, 11, 7, var7, 11, 8, var7, 113, 113, false);
        }
        b.fill_outline(world, clip, 4, 2, 0, 8, 2, 12, 112, 112, false);
        b.fill_outline(world, clip, 0, 2, 4, 12, 2, 8, 112, 112, false);
        b.fill_outline(world, clip, 4, 0, 0, 8, 1, 3, 112, 112, false);
        b.fill_outline(world, clip, 4, 0, 9, 8, 1, 12, 112, 112, false);
        b.fill_outline(world, clip, 0, 0, 4, 3, 1, 8, 112, 112, false);
        b.fill_outline(world, clip, 9, 0, 4, 12, 1, 8, 112, 112, false);
        for var8 in 4..=8 {
            for var5 in 0..=2 {
                super::temple::fill_column_down(b, world, 112, 0, var8, -1, var5, clip);
                super::temple::fill_column_down(b, world, 112, 0, var8, -1, 12 - var5, clip);
            }
        }
        for var9 in 0..=2 {
            for var11 in 4..=8 {
                super::temple::fill_column_down(b, world, 112, 0, var9, -1, var11, clip);
                super::temple::fill_column_down(b, world, 112, 0, 12 - var9, -1, var11, clip);
            }
        }
        b.fill_outline(world, clip, 5, 5, 5, 7, 5, 7, 112, 112, false);
        b.fill_outline(world, clip, 6, 1, 6, 6, 4, 6, 0, 0, false);
        b.set(world, 112, 0, 6, 0, 6, clip);
        b.set(world, 10, 0, 6, 5, 6, clip);
        let mut var10: i32 = b.transform_x(6, 6);
        let mut var12: i32 = b.transform_y(5);
        let mut var6: i32 = b.transform_z(6, 6);
        if clip.contains(var10, var12, var6) {
            world.do_ticks_immediately = true;
            world.tick_block(10, var10, var12, var6, Some(random));
            world.do_ticks_immediately = false;
        }
        return true;
    }

    /// `CorridorBalcony.postProcess`.
    fn post_process_corridor_balcony(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        b.fill_outline(world, clip, 0, 0, 0, 8, 1, 8, 112, 112, false);
        b.fill_outline(world, clip, 0, 2, 0, 8, 5, 8, 0, 0, false);
        b.fill_outline(world, clip, 0, 6, 0, 8, 6, 5, 112, 112, false);
        b.fill_outline(world, clip, 0, 2, 0, 2, 5, 0, 112, 112, false);
        b.fill_outline(world, clip, 6, 2, 0, 8, 5, 0, 112, 112, false);
        b.fill_outline(world, clip, 1, 3, 0, 1, 4, 0, 113, 113, false);
        b.fill_outline(world, clip, 7, 3, 0, 7, 4, 0, 113, 113, false);
        b.fill_outline(world, clip, 0, 2, 4, 8, 2, 8, 112, 112, false);
        b.fill_outline(world, clip, 1, 1, 4, 2, 2, 4, 0, 0, false);
        b.fill_outline(world, clip, 6, 1, 4, 7, 2, 4, 0, 0, false);
        b.fill_outline(world, clip, 0, 3, 8, 8, 3, 8, 113, 113, false);
        b.fill_outline(world, clip, 0, 3, 6, 0, 3, 7, 113, 113, false);
        b.fill_outline(world, clip, 8, 3, 6, 8, 3, 7, 113, 113, false);
        b.fill_outline(world, clip, 0, 3, 4, 0, 5, 5, 112, 112, false);
        b.fill_outline(world, clip, 8, 3, 4, 8, 5, 5, 112, 112, false);
        b.fill_outline(world, clip, 1, 3, 5, 2, 5, 5, 112, 112, false);
        b.fill_outline(world, clip, 6, 3, 5, 7, 5, 5, 112, 112, false);
        b.fill_outline(world, clip, 1, 4, 5, 1, 5, 5, 113, 113, false);
        b.fill_outline(world, clip, 7, 4, 5, 7, 5, 5, 113, 113, false);
        for var4 in 0..=5 {
            for var5 in 0..=8 {
                super::temple::fill_column_down(b, world, 112, 0, var5, -1, var4, clip);
            }
        }
        return true;
    }

    /// `LargeCrossing.postProcess`.
    fn post_process_large_crossing(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        b.fill_outline(world, clip, 0, 0, 0, 6, 1, 6, 112, 112, false);
        b.fill_outline(world, clip, 0, 2, 0, 6, 7, 6, 0, 0, false);
        b.fill_outline(world, clip, 0, 2, 0, 1, 6, 0, 112, 112, false);
        b.fill_outline(world, clip, 0, 2, 6, 1, 6, 6, 112, 112, false);
        b.fill_outline(world, clip, 5, 2, 0, 6, 6, 0, 112, 112, false);
        b.fill_outline(world, clip, 5, 2, 6, 6, 6, 6, 112, 112, false);
        b.fill_outline(world, clip, 0, 2, 0, 0, 6, 1, 112, 112, false);
        b.fill_outline(world, clip, 0, 2, 5, 0, 6, 6, 112, 112, false);
        b.fill_outline(world, clip, 6, 2, 0, 6, 6, 1, 112, 112, false);
        b.fill_outline(world, clip, 6, 2, 5, 6, 6, 6, 112, 112, false);
        b.fill_outline(world, clip, 2, 6, 0, 4, 6, 0, 112, 112, false);
        b.fill_outline(world, clip, 2, 5, 0, 4, 5, 0, 113, 113, false);
        b.fill_outline(world, clip, 2, 6, 6, 4, 6, 6, 112, 112, false);
        b.fill_outline(world, clip, 2, 5, 6, 4, 5, 6, 113, 113, false);
        b.fill_outline(world, clip, 0, 6, 2, 0, 6, 4, 112, 112, false);
        b.fill_outline(world, clip, 0, 5, 2, 0, 5, 4, 113, 113, false);
        b.fill_outline(world, clip, 6, 6, 2, 6, 6, 4, 112, 112, false);
        b.fill_outline(world, clip, 6, 5, 2, 6, 5, 4, 113, 113, false);
        for var4 in 0..=6 {
            for var5 in 0..=6 {
                super::temple::fill_column_down(b, world, 112, 0, var4, -1, var5, clip);
            }
        }
        return true;
    }

    /// `NetherwartFarm.postProcess`.
    fn post_process_netherwart_farm(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        b.fill_outline(world, clip, 0, 3, 0, 12, 4, 12, 112, 112, false);
        b.fill_outline(world, clip, 0, 5, 0, 12, 13, 12, 0, 0, false);
        b.fill_outline(world, clip, 0, 5, 0, 1, 12, 12, 112, 112, false);
        b.fill_outline(world, clip, 11, 5, 0, 12, 12, 12, 112, 112, false);
        b.fill_outline(world, clip, 2, 5, 11, 4, 12, 12, 112, 112, false);
        b.fill_outline(world, clip, 8, 5, 11, 10, 12, 12, 112, 112, false);
        b.fill_outline(world, clip, 5, 9, 11, 7, 12, 12, 112, 112, false);
        b.fill_outline(world, clip, 2, 5, 0, 4, 12, 1, 112, 112, false);
        b.fill_outline(world, clip, 8, 5, 0, 10, 12, 1, 112, 112, false);
        b.fill_outline(world, clip, 5, 9, 0, 7, 12, 1, 112, 112, false);
        b.fill_outline(world, clip, 2, 11, 2, 10, 12, 10, 112, 112, false);
        for var4 in (1..=11).step_by(2) {
            b.fill_outline(world, clip, var4, 10, 0, var4, 11, 0, 113, 113, false);
            b.fill_outline(world, clip, var4, 10, 12, var4, 11, 12, 113, 113, false);
            b.fill_outline(world, clip, 0, 10, var4, 0, 11, var4, 113, 113, false);
            b.fill_outline(world, clip, 12, 10, var4, 12, 11, var4, 113, 113, false);
            b.set(world, 112, 0, var4, 13, 0, clip);
            b.set(world, 112, 0, var4, 13, 12, clip);
            b.set(world, 112, 0, 0, 13, var4, clip);
            b.set(world, 112, 0, 12, 13, var4, clip);
            b.set(world, 113, 0, var4 + 1, 13, 0, clip);
            b.set(world, 113, 0, var4 + 1, 13, 12, clip);
            b.set(world, 113, 0, 0, 13, var4 + 1, clip);
            b.set(world, 113, 0, 12, 13, var4 + 1, clip);
        }
        b.set(world, 113, 0, 0, 13, 0, clip);
        b.set(world, 113, 0, 0, 13, 12, clip);
        b.set(world, 113, 0, 0, 13, 0, clip);
        b.set(world, 113, 0, 12, 13, 0, clip);
        for var9 in (3..=9).step_by(2) {
            b.fill_outline(world, clip, 1, 7, var9, 1, 8, var9, 113, 113, false);
            b.fill_outline(world, clip, 11, 7, var9, 11, 8, var9, 113, 113, false);
        }
        let mut var10: i32 = b.post_process_meta(114, 3);
        for var5 in 0..=6 {
            let mut var6: i32 = var5 + 4;
            for var7 in 5..=7 {
                b.set(world, 114, var10, var7, 5 + var5, var6, clip);
            }
            if var6 >= 5 && var6 <= 8 {
                b.fill_outline(world, clip, 5, 5, var6, 7, var5 + 4, var6, 112, 112, false);
            } else if var6 >= 9 && var6 <= 10 {
                b.fill_outline(world, clip, 5, 8, var6, 7, var5 + 4, var6, 112, 112, false);
            }
            if var5 >= 1 {
                b.fill_outline(world, clip, 5, 6 + var5, var6, 7, 9 + var5, var6, 0, 0, false);
            }
        }
        for var11 in 5..=7 {
            b.set(world, 114, var10, var11, 12, 11, clip);
        }
        b.fill_outline(world, clip, 5, 6, 7, 5, 7, 7, 113, 113, false);
        b.fill_outline(world, clip, 7, 6, 7, 7, 7, 7, 113, 113, false);
        b.fill_outline(world, clip, 5, 13, 12, 7, 13, 12, 0, 0, false);
        b.fill_outline(world, clip, 2, 5, 2, 3, 5, 3, 112, 112, false);
        b.fill_outline(world, clip, 2, 5, 9, 3, 5, 10, 112, 112, false);
        b.fill_outline(world, clip, 2, 5, 4, 2, 5, 8, 112, 112, false);
        b.fill_outline(world, clip, 9, 5, 2, 10, 5, 3, 112, 112, false);
        b.fill_outline(world, clip, 9, 5, 9, 10, 5, 10, 112, 112, false);
        b.fill_outline(world, clip, 10, 5, 4, 10, 5, 8, 112, 112, false);
        let mut var12: i32 = b.post_process_meta(114, 0);
        let mut var13: i32 = b.post_process_meta(114, 1);
        b.set(world, 114, var13, 4, 5, 2, clip);
        b.set(world, 114, var13, 4, 5, 3, clip);
        b.set(world, 114, var13, 4, 5, 9, clip);
        b.set(world, 114, var13, 4, 5, 10, clip);
        b.set(world, 114, var12, 8, 5, 2, clip);
        b.set(world, 114, var12, 8, 5, 3, clip);
        b.set(world, 114, var12, 8, 5, 9, clip);
        b.set(world, 114, var12, 8, 5, 10, clip);
        b.fill_outline(world, clip, 3, 4, 4, 4, 4, 8, 88, 88, false);
        b.fill_outline(world, clip, 8, 4, 4, 9, 4, 8, 88, 88, false);
        b.fill_outline(world, clip, 3, 5, 4, 4, 5, 8, 115, 115, false);
        b.fill_outline(world, clip, 8, 5, 4, 9, 5, 8, 115, 115, false);
        b.fill_outline(world, clip, 4, 2, 0, 8, 2, 12, 112, 112, false);
        b.fill_outline(world, clip, 0, 2, 4, 12, 2, 8, 112, 112, false);
        b.fill_outline(world, clip, 4, 0, 0, 8, 1, 3, 112, 112, false);
        b.fill_outline(world, clip, 4, 0, 9, 8, 1, 12, 112, 112, false);
        b.fill_outline(world, clip, 0, 0, 4, 3, 1, 8, 112, 112, false);
        b.fill_outline(world, clip, 9, 0, 4, 12, 1, 8, 112, 112, false);
        for var14 in 4..=8 {
            for var8 in 0..=2 {
                super::temple::fill_column_down(b, world, 112, 0, var14, -1, var8, clip);
                super::temple::fill_column_down(b, world, 112, 0, var14, -1, 12 - var8, clip);
            }
        }
        for var15 in 0..=2 {
            for var16 in 4..=8 {
                super::temple::fill_column_down(b, world, 112, 0, var15, -1, var16, clip);
                super::temple::fill_column_down(b, world, 112, 0, 12 - var15, -1, var16, clip);
            }
        }
        return true;
    }

    /// `SmallCorridor.postProcess`.
    fn post_process_small_corridor(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        b.fill_outline(world, clip, 0, 0, 0, 4, 1, 4, 112, 112, false);
        b.fill_outline(world, clip, 0, 2, 0, 4, 5, 4, 0, 0, false);
        b.fill_outline(world, clip, 0, 2, 0, 0, 5, 4, 112, 112, false);
        b.fill_outline(world, clip, 4, 2, 0, 4, 5, 4, 112, 112, false);
        b.fill_outline(world, clip, 0, 3, 1, 0, 4, 1, 113, 113, false);
        b.fill_outline(world, clip, 0, 3, 3, 0, 4, 3, 113, 113, false);
        b.fill_outline(world, clip, 4, 3, 1, 4, 4, 1, 113, 113, false);
        b.fill_outline(world, clip, 4, 3, 3, 4, 4, 3, 113, 113, false);
        b.fill_outline(world, clip, 0, 6, 0, 4, 6, 4, 112, 112, false);
        for var4 in 0..=4 {
            for var5 in 0..=4 {
                super::temple::fill_column_down(b, world, 112, 0, var4, -1, var5, clip);
            }
        }
        return true;
    }

    /// `SmallCorridorCrossing.postProcess`.
    fn post_process_small_corridor_crossing(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        b.fill_outline(world, clip, 0, 0, 0, 4, 1, 4, 112, 112, false);
        b.fill_outline(world, clip, 0, 2, 0, 4, 5, 4, 0, 0, false);
        b.fill_outline(world, clip, 0, 2, 0, 0, 5, 0, 112, 112, false);
        b.fill_outline(world, clip, 4, 2, 0, 4, 5, 0, 112, 112, false);
        b.fill_outline(world, clip, 0, 2, 4, 0, 5, 4, 112, 112, false);
        b.fill_outline(world, clip, 4, 2, 4, 4, 5, 4, 112, 112, false);
        b.fill_outline(world, clip, 0, 6, 0, 4, 6, 4, 112, 112, false);
        for var4 in 0..=4 {
            for var5 in 0..=4 {
                super::temple::fill_column_down(b, world, 112, 0, var4, -1, var5, clip);
            }
        }
        return true;
    }

    /// `SmallCorridorLeftTurn.postProcess`.
    fn post_process_small_corridor_left_turn(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        b.fill_outline(world, clip, 0, 0, 0, 4, 1, 4, 112, 112, false);
        b.fill_outline(world, clip, 0, 2, 0, 4, 5, 4, 0, 0, false);
        b.fill_outline(world, clip, 4, 2, 0, 4, 5, 4, 112, 112, false);
        b.fill_outline(world, clip, 4, 3, 1, 4, 4, 1, 113, 113, false);
        b.fill_outline(world, clip, 4, 3, 3, 4, 4, 3, 113, 113, false);
        b.fill_outline(world, clip, 0, 2, 0, 0, 5, 0, 112, 112, false);
        b.fill_outline(world, clip, 0, 2, 4, 3, 5, 4, 112, 112, false);
        b.fill_outline(world, clip, 1, 3, 4, 1, 4, 4, 113, 112, false);
        b.fill_outline(world, clip, 3, 3, 4, 3, 4, 4, 113, 112, false);
        if self.has_chest {
            let mut var4: i32 = b.transform_y(2);
            let mut var5: i32 = b.transform_x(3, 3);
            let mut var6: i32 = b.transform_z(3, 3);
            if clip.contains(var5, var4, var6) {
                self.has_chest = false;
                let loot = SiteLoot::draw(world, vanilla::NETHER_FORTRESS, random, |r| (loot(), 2 + r.next_int_bounded(4)));
                b.place_chest_site(world, clip, random, 3, 2, 3, loot);
            }
        }
        b.fill_outline(world, clip, 0, 6, 0, 4, 6, 4, 112, 112, false);
        for var7 in 0..=4 {
            for var8 in 0..=4 {
                super::temple::fill_column_down(b, world, 112, 0, var7, -1, var8, clip);
            }
        }
        return true;
    }

    /// `SmallCorridorRightTurn.postProcess`.
    fn post_process_small_corridor_right_turn(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        b.fill_outline(world, clip, 0, 0, 0, 4, 1, 4, 112, 112, false);
        b.fill_outline(world, clip, 0, 2, 0, 4, 5, 4, 0, 0, false);
        b.fill_outline(world, clip, 0, 2, 0, 0, 5, 4, 112, 112, false);
        b.fill_outline(world, clip, 0, 3, 1, 0, 4, 1, 113, 113, false);
        b.fill_outline(world, clip, 0, 3, 3, 0, 4, 3, 113, 113, false);
        b.fill_outline(world, clip, 4, 2, 0, 4, 5, 0, 112, 112, false);
        b.fill_outline(world, clip, 1, 2, 4, 4, 5, 4, 112, 112, false);
        b.fill_outline(world, clip, 1, 3, 4, 1, 4, 4, 113, 112, false);
        b.fill_outline(world, clip, 3, 3, 4, 3, 4, 4, 113, 112, false);
        if self.has_chest {
            let mut var4: i32 = b.transform_y(2);
            let mut var5: i32 = b.transform_x(1, 3);
            let mut var6: i32 = b.transform_z(1, 3);
            if clip.contains(var5, var4, var6) {
                self.has_chest = false;
                let loot = SiteLoot::draw(world, vanilla::NETHER_FORTRESS, random, |r| (loot(), 2 + r.next_int_bounded(4)));
                b.place_chest_site(world, clip, random, 1, 2, 3, loot);
            }
        }
        b.fill_outline(world, clip, 0, 6, 0, 4, 6, 4, 112, 112, false);
        for var7 in 0..=4 {
            for var8 in 0..=4 {
                super::temple::fill_column_down(b, world, 112, 0, var7, -1, var8, clip);
            }
        }
        return true;
    }

    /// `StairsCorridor.postProcess`.
    fn post_process_stairs_corridor(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        let mut var4: i32 = b.post_process_meta(114, 2);
        for var5 in 0..=9 {
            let mut var6: i32 = (1).max(7 - var5);
            let mut var7: i32 = ((var6 + 5).max(14 - var5)).min(13);
            let mut var8: i32 = var5;
            b.fill_outline(world, clip, 0, 0, var8, 4, var6, var8, 112, 112, false);
            b.fill_outline(world, clip, 1, var6 + 1, var8, 3, var7 - 1, var8, 0, 0, false);
            if var5 <= 6 {
                b.set(world, 114, var4, 1, var6 + 1, var8, clip);
                b.set(world, 114, var4, 2, var6 + 1, var8, clip);
                b.set(world, 114, var4, 3, var6 + 1, var8, clip);
            }
            b.fill_outline(world, clip, 0, var7, var8, 4, var7, var8, 112, 112, false);
            b.fill_outline(world, clip, 0, var6 + 1, var8, 0, var7 - 1, var8, 112, 112, false);
            b.fill_outline(world, clip, 4, var6 + 1, var8, 4, var7 - 1, var8, 112, 112, false);
            if (var5 & 1) == 0 {
                b.fill_outline(world, clip, 0, var6 + 2, var8, 0, var6 + 3, var8, 113, 113, false);
                b.fill_outline(world, clip, 4, var6 + 2, var8, 4, var6 + 3, var8, 113, 113, false);
            }
            for var9 in 0..=4 {
                super::temple::fill_column_down(b, world, 112, 0, var9, -1, var8, clip);
            }
        }
        return true;
    }

    /// `StraightBridge.postProcess`.
    fn post_process_straight_bridge(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        b.fill_outline(world, clip, 0, 3, 0, 4, 4, 18, 112, 112, false);
        b.fill_outline(world, clip, 1, 5, 0, 3, 7, 18, 0, 0, false);
        b.fill_outline(world, clip, 0, 5, 0, 0, 5, 18, 112, 112, false);
        b.fill_outline(world, clip, 4, 5, 0, 4, 5, 18, 112, 112, false);
        b.fill_outline(world, clip, 0, 2, 0, 4, 2, 5, 112, 112, false);
        b.fill_outline(world, clip, 0, 2, 13, 4, 2, 18, 112, 112, false);
        b.fill_outline(world, clip, 0, 0, 0, 4, 1, 3, 112, 112, false);
        b.fill_outline(world, clip, 0, 0, 15, 4, 1, 18, 112, 112, false);
        for var4 in 0..=4 {
            for var5 in 0..=2 {
                super::temple::fill_column_down(b, world, 112, 0, var4, -1, var5, clip);
                super::temple::fill_column_down(b, world, 112, 0, var4, -1, 18 - var5, clip);
            }
        }
        b.fill_outline(world, clip, 0, 1, 1, 0, 4, 1, 113, 113, false);
        b.fill_outline(world, clip, 0, 3, 4, 0, 4, 4, 113, 113, false);
        b.fill_outline(world, clip, 0, 3, 14, 0, 4, 14, 113, 113, false);
        b.fill_outline(world, clip, 0, 1, 17, 0, 4, 17, 113, 113, false);
        b.fill_outline(world, clip, 4, 1, 1, 4, 4, 1, 113, 113, false);
        b.fill_outline(world, clip, 4, 3, 4, 4, 4, 4, 113, 113, false);
        b.fill_outline(world, clip, 4, 3, 14, 4, 4, 14, 113, 113, false);
        b.fill_outline(world, clip, 4, 1, 17, 4, 4, 17, 113, 113, false);
        return true;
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
