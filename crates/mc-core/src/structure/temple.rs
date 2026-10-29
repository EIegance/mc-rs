//! Temples (`TempleStructure` + `TemplePieces`): the desert pyramid, the jungle temple and the witch hut, bug-for-bug.
//!
//! Vanilla behaviour kept: the pyramid never adjusts its height (it stays at y 64, filling sandstone columns down);
//! the jungle temple and witch hut take their height from the columns of the *first* chunk box they are
//! post-processed in (`updateHPos`), however small that part is; loot (the enchanted book and the amount) is drawn
//! even when the chest lies outside the current box; the jungle temple's tripwire is placed with metadata 4 and
//! `TripwireBlock.onAdded` immediately overwrites it. The witch is an entity (not ported: recorded in
//! `World::spawned_witches`).

use super::{nbt_bool, nbt_int, Piece, PieceBase, StartKind, StructureBox, StructureStart};
use crate::item::{self, ItemStack, LootEntry};
use crate::loot::{vanilla, SiteLoot};
use crate::nbt::{Nbt, NbtCompound};
use crate::world::World;
use mc_jvm::JavaRandom;

const SANDSTONE: i32 = 24;
const SANDSTONE_STAIRS: i32 = 128;
const WOOL: i32 = 35;
const STONE_SLAB: i32 = 44;
const STONE_PRESSURE_PLATE: i32 = 70;
const TNT: i32 = 46;
const COBBLESTONE: i32 = 4;
const MOSSY_COBBLESTONE: i32 = 48;
const STONE_STAIRS: i32 = 67;
const TRIPWIRE_HOOK: i32 = 131;
const TRIPWIRE: i32 = 132;
const REDSTONE_WIRE: i32 = 55;
const VINE: i32 = 106;
const STONE_BRICKS: i32 = 98;
const LEVER: i32 = 69;
const STICKY_PISTON: i32 = 29;
const REPEATER: i32 = 93;
const DISPENSER: i32 = 23;
const PLANKS: i32 = 5;
const LOG: i32 = 17;
const FENCE: i32 = 85;
const FLOWER_POT: i32 = 140;
const CRAFTING_TABLE: i32 = 58;
const CAULDRON: i32 = 118;
const OAK_STAIRS: i32 = 53;
const SPRUCE_STAIRS: i32 = 134;

/// `Facings.X_OFFSET` / `Z_OFFSET`.
const FACING_X: [i32; 4] = [0, -1, 0, 1];
const FACING_Z: [i32; 4] = [1, 0, -1, 0];

type Loot = [(i32, i32, i32, i32, i32)];

/// The pyramid's and the jungle temple's treasure (item, damage, min, max, weight).
pub const TREASURE_LOOT: [(i32, i32, i32, i32, i32); 10] = [
    (264, 0, 1, 3, 3),
    (265, 0, 1, 5, 10),
    (266, 0, 2, 7, 15),
    (388, 0, 1, 3, 2),
    (352, 0, 4, 6, 20),
    (367, 0, 3, 7, 16),
    (329, 0, 1, 1, 3),
    (417, 0, 1, 1, 1),
    (418, 0, 1, 1, 1),
    (419, 0, 1, 1, 1),
];
/// The jungle temple's dispensers: arrows.
pub const TRAP_LOOT: [(i32, i32, i32, i32, i32); 1] = [(262, 0, 2, 7, 30)];

fn entries(loot: &Loot) -> Vec<LootEntry> {
    loot.iter().map(|&(item, damage, min, max, weight)| LootEntry { item: ItemStack::new(item, 1, damage), min, max, weight }).collect()
}

/// `LootEntry.addAll(entries, Item.ENCHANTED_BOOK.createLoot(random))`.
fn with_book(loot: &Loot, random: &JavaRandom) -> Vec<LootEntry> {
    let mut v = entries(loot);
    v.push(item::enchanted_book_loot(random));
    v
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    DesertPyramid,
    JungleTemple,
    WitchHut,
}

/// `ScatteredStructurePiece` and its three subclasses.
#[derive(Clone, Debug)]
pub struct TemplePiece {
    pub kind: Kind,
    pub base: PieceBase,
    pub width: i32,
    pub height: i32,
    pub depth: i32,
    /// `hPos` (-1 until `updateHPos` ran).
    pub h_pos: i32,
    /// Pyramid: `hasChest[4]`; jungle temple: main chest, hidden chest, trap 1, trap 2; witch hut: [witch].
    pub placed: [bool; 4],
}

impl TemplePiece {
    /// `ScatteredStructurePiece(random, x, y, z, width, height, depth)`: facing `nextInt(4)`.
    pub fn new(kind: Kind, random: &JavaRandom, x: i32, z: i32) -> Self {
        let (width, height, depth) = match kind {
            Kind::DesertPyramid => (21, 15, 21),
            Kind::JungleTemple => (12, 10, 15),
            Kind::WitchHut => (7, 5, 9),
        };
        let y = 64;
        let facing = random.next_int_bounded(4);
        let bounds = match facing {
            0 | 2 => StructureBox::new(x, y, z, x + width - 1, y + height - 1, z + depth - 1),
            _ => StructureBox::new(x, y, z, x + depth - 1, y + height - 1, z + width - 1),
        };
        let mut base = PieceBase::new(0, bounds);
        base.facing = facing;
        Self { kind, base, width, height, depth, h_pos: -1, placed: [false; 4] }
    }

    pub fn base(&self) -> &PieceBase {
        &self.base
    }

    pub fn base_mut(&mut self) -> &mut PieceBase {
        &mut self.base
    }

    fn id(&self) -> &'static str {
        match self.kind {
            Kind::DesertPyramid => "TeDP",
            Kind::JungleTemple => "TeJP",
            Kind::WitchHut => "TeSH",
        }
    }

    /// `StructureManager.getPieceFromNbt` for the ids `TemplePieces.register` registered: the class's no-argument constructor
    /// (the `hasChest` flags false), then `ScatteredStructurePiece.readNbt` and the class's own.
    pub fn from_nbt(id: &str, c: &NbtCompound) -> Option<Self> {
        let kind = match id {
            "TeDP" => Kind::DesertPyramid,
            "TeJP" => Kind::JungleTemple,
            "TeSH" => Kind::WitchHut,
            _ => return None,
        };
        let mut p = Self {
            kind,
            base: PieceBase::from_nbt(c),
            width: nbt_int(c, "Width"),
            height: nbt_int(c, "Height"),
            depth: nbt_int(c, "Depth"),
            h_pos: nbt_int(c, "HPos"),
            placed: [false; 4],
        };
        match kind {
            Kind::DesertPyramid => {
                for i in 0..4 {
                    p.placed[i] = nbt_bool(c, &format!("hasPlacedChest{i}"));
                }
            }
            Kind::JungleTemple => {
                p.placed = [nbt_bool(c, "placedMainChest"), nbt_bool(c, "placedHiddenChest"), nbt_bool(c, "placedTrap1"), nbt_bool(c, "placedTrap2")];
            }
            Kind::WitchHut => p.placed[0] = nbt_bool(c, "Witch"),
        }
        Some(p)
    }

    pub fn to_nbt(&self) -> NbtCompound {
        let mut c = self.base.nbt_header(self.id());
        c.put("Width", Nbt::Int(self.width));
        c.put("Height", Nbt::Int(self.height));
        c.put("Depth", Nbt::Int(self.depth));
        c.put("HPos", Nbt::Int(self.h_pos));
        let flag = |b: bool| Nbt::Byte(b as i8);
        match self.kind {
            Kind::DesertPyramid => {
                for i in 0..4 {
                    c.put(format!("hasPlacedChest{i}").as_str(), flag(self.placed[i]));
                }
            }
            Kind::JungleTemple => {
                c.put("placedMainChest", flag(self.placed[0]));
                c.put("placedHiddenChest", flag(self.placed[1]));
                c.put("placedTrap1", flag(self.placed[2]));
                c.put("placedTrap2", flag(self.placed[3]));
            }
            Kind::WitchHut => c.put("Witch", flag(self.placed[0])),
        }
        c
    }

    /// `updateHPos(world, bounds, offset)`: the average surface height (at least `getMinSpawnY()` = 64) over the
    /// piece's columns inside the clip box; false when there are none.
    fn update_h_pos(&mut self, world: &mut World, clip: &StructureBox, offset: i32) -> bool {
        if self.h_pos >= 0 {
            return true;
        }
        let (mut sum, mut n) = (0i32, 0i32);
        let b = self.base.bounds;
        for z in b.min_z..=b.max_z {
            for x in b.min_x..=b.max_x {
                if clip.contains(x, 64, z) {
                    sum += world.get_surface_height(x, z).max(world.min_spawn_y());
                    n += 1;
                }
            }
        }
        if n == 0 {
            return false;
        }
        self.h_pos = sum / n;
        let dy = self.h_pos - self.base.bounds.min_y + offset;
        self.base.bounds.shift(0, dy, 0);
        true
    }

    pub fn post_process(&mut self, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        match self.kind {
            Kind::DesertPyramid => self.desert_pyramid(world, random, clip),
            Kind::JungleTemple => self.jungle_temple(world, random, clip),
            Kind::WitchHut => self.witch_hut(world, clip),
        }
    }

    fn desert_pyramid(&mut self, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        let b = self.base.clone();
        let (w, d) = (self.width, self.depth);
        let sand = |b: &PieceBase, world: &mut World, x0, y0, z0, x1, y1, z1| {
            b.fill_outline(world, clip, x0, y0, z0, x1, y1, z1, SANDSTONE, SANDSTONE, false)
        };
        let air = |b: &PieceBase, world: &mut World, x0, y0, z0, x1, y1, z1| {
            b.fill_outline(world, clip, x0, y0, z0, x1, y1, z1, 0, 0, false)
        };
        let sand_meta = |b: &PieceBase, world: &mut World, x0, y0, z0, x1, y1, z1, m| {
            b.fill_outline_meta(world, clip, x0, y0, z0, x1, y1, z1, SANDSTONE, m, SANDSTONE, m, false)
        };
        sand(&b, world, 0, -4, 0, w - 1, 0, d - 1);
        for i in 1..=9 {
            sand(&b, world, i, i, i, w - 1 - i, i, d - 1 - i);
            air(&b, world, i + 1, i, i + 1, w - 2 - i, i, d - 2 - i);
        }
        for x in 0..w {
            for z in 0..d {
                fill_column_down(&b, world, SANDSTONE, 0, x, -5, z, clip);
            }
        }
        let s3 = b.post_process_meta(SANDSTONE_STAIRS, 3);
        let s2 = b.post_process_meta(SANDSTONE_STAIRS, 2);
        let s0 = b.post_process_meta(SANDSTONE_STAIRS, 0);
        let s1 = b.post_process_meta(SANDSTONE_STAIRS, 1);
        let orange = 1;
        let blue = 11;
        b.fill_outline(world, clip, 0, 0, 0, 4, 9, 4, SANDSTONE, 0, false);
        sand(&b, world, 1, 10, 1, 3, 10, 3);
        b.set(world, SANDSTONE_STAIRS, s3, 2, 10, 0, clip);
        b.set(world, SANDSTONE_STAIRS, s2, 2, 10, 4, clip);
        b.set(world, SANDSTONE_STAIRS, s0, 0, 10, 2, clip);
        b.set(world, SANDSTONE_STAIRS, s1, 4, 10, 2, clip);
        b.fill_outline(world, clip, w - 5, 0, 0, w - 1, 9, 4, SANDSTONE, 0, false);
        sand(&b, world, w - 4, 10, 1, w - 2, 10, 3);
        b.set(world, SANDSTONE_STAIRS, s3, w - 3, 10, 0, clip);
        b.set(world, SANDSTONE_STAIRS, s2, w - 3, 10, 4, clip);
        b.set(world, SANDSTONE_STAIRS, s0, w - 5, 10, 2, clip);
        b.set(world, SANDSTONE_STAIRS, s1, w - 1, 10, 2, clip);
        b.fill_outline(world, clip, 8, 0, 0, 12, 4, 4, SANDSTONE, 0, false);
        air(&b, world, 9, 1, 0, 11, 3, 4);
        for (x, y) in [(9, 1), (9, 2), (9, 3), (10, 3), (11, 3), (11, 2), (11, 1)] {
            b.set(world, SANDSTONE, 2, x, y, 1, clip);
        }
        b.fill_outline(world, clip, 4, 1, 1, 8, 3, 3, SANDSTONE, 0, false);
        air(&b, world, 4, 1, 2, 8, 2, 2);
        b.fill_outline(world, clip, 12, 1, 1, 16, 3, 3, SANDSTONE, 0, false);
        air(&b, world, 12, 1, 2, 16, 2, 2);
        sand(&b, world, 5, 4, 5, w - 6, 4, d - 6);
        air(&b, world, 9, 4, 9, 11, 4, 11);
        sand_meta(&b, world, 8, 1, 8, 8, 3, 8, 2);
        sand_meta(&b, world, 12, 1, 8, 12, 3, 8, 2);
        sand_meta(&b, world, 8, 1, 12, 8, 3, 12, 2);
        sand_meta(&b, world, 12, 1, 12, 12, 3, 12, 2);
        sand(&b, world, 1, 1, 5, 4, 4, 11);
        sand(&b, world, w - 5, 1, 5, w - 2, 4, 11);
        sand(&b, world, 6, 7, 9, 6, 7, 11);
        sand(&b, world, w - 7, 7, 9, w - 7, 7, 11);
        sand_meta(&b, world, 5, 5, 9, 5, 7, 11, 2);
        sand_meta(&b, world, w - 6, 5, 9, w - 6, 7, 11, 2);
        for (x, y) in [(5, 5), (5, 6), (6, 6), (w - 6, 5), (w - 6, 6), (w - 7, 6)] {
            b.set(world, 0, 0, x, y, 10, clip);
        }
        air(&b, world, 2, 4, 4, 2, 6, 4);
        air(&b, world, w - 3, 4, 4, w - 3, 6, 4);
        b.set(world, SANDSTONE_STAIRS, s3, 2, 4, 5, clip);
        b.set(world, SANDSTONE_STAIRS, s3, 2, 3, 4, clip);
        b.set(world, SANDSTONE_STAIRS, s3, w - 3, 4, 5, clip);
        b.set(world, SANDSTONE_STAIRS, s3, w - 3, 3, 4, clip);
        sand(&b, world, 1, 1, 3, 2, 2, 3);
        sand(&b, world, w - 3, 1, 3, w - 2, 2, 3);
        b.set(world, SANDSTONE_STAIRS, 0, 1, 1, 2, clip);
        b.set(world, SANDSTONE_STAIRS, 0, w - 2, 1, 2, clip);
        b.set(world, STONE_SLAB, 1, 1, 2, 2, clip);
        b.set(world, STONE_SLAB, 1, w - 2, 2, 2, clip);
        b.set(world, SANDSTONE_STAIRS, s1, 2, 1, 2, clip);
        b.set(world, SANDSTONE_STAIRS, s0, w - 3, 1, 2, clip);
        sand(&b, world, 4, 3, 5, 4, 3, 18);
        sand(&b, world, w - 5, 3, 5, w - 5, 3, 17);
        air(&b, world, 3, 1, 5, 4, 2, 16);
        air(&b, world, w - 6, 1, 5, w - 5, 2, 16);
        let mut z = 5;
        while z <= 17 {
            b.set(world, SANDSTONE, 2, 4, 1, z, clip);
            b.set(world, SANDSTONE, 1, 4, 2, z, clip);
            b.set(world, SANDSTONE, 2, w - 5, 1, z, clip);
            b.set(world, SANDSTONE, 1, w - 5, 2, z, clip);
            z += 2;
        }
        for (x, z) in [(10, 7), (10, 8), (9, 9), (11, 9), (8, 10), (12, 10), (7, 10), (13, 10), (9, 11), (11, 11), (10, 12), (10, 13)] {
            b.set(world, WOOL, orange, x, 0, z, clip);
        }
        b.set(world, WOOL, blue, 10, 0, 10, clip);
        // the two side walls: x = 0 and x = width - 1
        let mut x = 0;
        while x < w {
            let col: [(i32, i32, i32, i32); 21] = [
                (SANDSTONE, 2, 2, 1),
                (WOOL, orange, 2, 2),
                (SANDSTONE, 2, 2, 3),
                (SANDSTONE, 2, 3, 1),
                (WOOL, orange, 3, 2),
                (SANDSTONE, 2, 3, 3),
                (WOOL, orange, 4, 1),
                (SANDSTONE, 1, 4, 2),
                (WOOL, orange, 4, 3),
                (SANDSTONE, 2, 5, 1),
                (WOOL, orange, 5, 2),
                (SANDSTONE, 2, 5, 3),
                (WOOL, orange, 6, 1),
                (SANDSTONE, 1, 6, 2),
                (WOOL, orange, 6, 3),
                (WOOL, orange, 7, 1),
                (WOOL, orange, 7, 2),
                (WOOL, orange, 7, 3),
                (SANDSTONE, 2, 8, 1),
                (SANDSTONE, 2, 8, 2),
                (SANDSTONE, 2, 8, 3),
            ];
            for (id, m, y, z) in col {
                b.set(world, id, m, x, y, z, clip);
            }
            x += w - 1;
        }
        // the two front towers' faces: x = 2 and x = width - 3, at z = 0
        let mut x = 2;
        while x <= w - 3 {
            let face: [(i32, i32, i32, i32); 21] = [
                (SANDSTONE, 2, -1, 2),
                (WOOL, orange, 0, 2),
                (SANDSTONE, 2, 1, 2),
                (SANDSTONE, 2, -1, 3),
                (WOOL, orange, 0, 3),
                (SANDSTONE, 2, 1, 3),
                (WOOL, orange, -1, 4),
                (SANDSTONE, 1, 0, 4),
                (WOOL, orange, 1, 4),
                (SANDSTONE, 2, -1, 5),
                (WOOL, orange, 0, 5),
                (SANDSTONE, 2, 1, 5),
                (WOOL, orange, -1, 6),
                (SANDSTONE, 1, 0, 6),
                (WOOL, orange, 1, 6),
                (WOOL, orange, -1, 7),
                (WOOL, orange, 0, 7),
                (WOOL, orange, 1, 7),
                (SANDSTONE, 2, -1, 8),
                (SANDSTONE, 2, 0, 8),
                (SANDSTONE, 2, 1, 8),
            ];
            for (id, m, dx, y) in face {
                b.set(world, id, m, x + dx, y, 0, clip);
            }
            x += w - 3 - 2;
        }
        sand_meta(&b, world, 8, 4, 0, 12, 6, 0, 2);
        b.set(world, 0, 0, 8, 6, 0, clip);
        b.set(world, 0, 0, 12, 6, 0, clip);
        b.set(world, WOOL, orange, 9, 5, 0, clip);
        b.set(world, SANDSTONE, 1, 10, 5, 0, clip);
        b.set(world, WOOL, orange, 11, 5, 0, clip);
        sand_meta(&b, world, 8, -14, 8, 12, -11, 12, 2);
        sand_meta(&b, world, 8, -10, 8, 12, -10, 12, 1);
        sand_meta(&b, world, 8, -9, 8, 12, -9, 12, 2);
        sand(&b, world, 8, -8, 8, 12, -1, 12);
        air(&b, world, 9, -11, 9, 11, -1, 11);
        b.set(world, STONE_PRESSURE_PLATE, 0, 10, -11, 10, clip);
        b.fill_outline(world, clip, 9, -13, 9, 11, -13, 11, TNT, 0, false);
        b.set(world, 0, 0, 8, -11, 10, clip);
        b.set(world, 0, 0, 8, -10, 10, clip);
        b.set(world, SANDSTONE, 1, 7, -10, 10, clip);
        b.set(world, SANDSTONE, 2, 7, -11, 10, clip);
        b.set(world, 0, 0, 12, -11, 10, clip);
        b.set(world, 0, 0, 12, -10, 10, clip);
        b.set(world, SANDSTONE, 1, 13, -10, 10, clip);
        b.set(world, SANDSTONE, 2, 13, -11, 10, clip);
        b.set(world, 0, 0, 10, -11, 8, clip);
        b.set(world, 0, 0, 10, -10, 8, clip);
        b.set(world, SANDSTONE, 1, 10, -10, 7, clip);
        b.set(world, SANDSTONE, 2, 10, -11, 7, clip);
        b.set(world, 0, 0, 10, -11, 12, clip);
        b.set(world, 0, 0, 10, -10, 12, clip);
        b.set(world, SANDSTONE, 1, 10, -10, 13, clip);
        b.set(world, SANDSTONE, 2, 10, -11, 13, clip);
        for i in 0..4 {
            if !self.placed[i] {
                let (dx, dz) = (FACING_X[i] * 2, FACING_Z[i] * 2);
                let loot = SiteLoot::draw(world, vanilla::DESERT_TEMPLE, random, |r| {
                    let loot = with_book(&TREASURE_LOOT, r);
                    (loot, 2 + r.next_int_bounded(5))
                });
                self.placed[i] = b.place_chest_site(world, clip, random, 10 + dx, -11, 10 + dz, loot);
            }
        }
        true
    }

    fn jungle_temple(&mut self, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        if !self.update_h_pos(world, clip, 0) {
            return false;
        }
        let b = self.base.clone();
        let s3 = b.post_process_meta(STONE_STAIRS, 3);
        let s2 = b.post_process_meta(STONE_STAIRS, 2);
        let s0 = b.post_process_meta(STONE_STAIRS, 0);
        let s1 = b.post_process_meta(STONE_STAIRS, 1);
        let (w, d) = (self.width, self.depth);
        // fill(..., false, random, COBBLESTONE_PICKER): a nextFloat for every position (cobblestone < 0.4, else
        // mossy; the picker's metadata is never set: 0)
        let cobble = |world: &mut World, x0: i32, y0: i32, z0: i32, x1: i32, y1: i32, z1: i32| {
            for y in y0..=y1 {
                for x in x0..=x1 {
                    for z in z0..=z1 {
                        let id = if random.next_float() < 0.4 { COBBLESTONE } else { MOSSY_COBBLESTONE };
                        b.set(world, id, 0, x, y, z, clip);
                    }
                }
            }
        };
        let air = |world: &mut World, x0, y0, z0, x1, y1, z1| b.fill_outline(world, clip, x0, y0, z0, x1, y1, z1, 0, 0, false);
        cobble(world, 0, -4, 0, w - 1, 0, d - 1);
        cobble(world, 2, 1, 2, 9, 2, 2);
        cobble(world, 2, 1, 12, 9, 2, 12);
        cobble(world, 2, 1, 3, 2, 2, 11);
        cobble(world, 9, 1, 3, 9, 2, 11);
        cobble(world, 1, 3, 1, 10, 6, 1);
        cobble(world, 1, 3, 13, 10, 6, 13);
        cobble(world, 1, 3, 2, 1, 6, 12);
        cobble(world, 10, 3, 2, 10, 6, 12);
        cobble(world, 2, 3, 2, 9, 3, 12);
        cobble(world, 2, 6, 2, 9, 6, 12);
        cobble(world, 3, 7, 3, 8, 7, 11);
        cobble(world, 4, 8, 4, 7, 8, 10);
        air(world, 3, 1, 3, 8, 2, 11);
        air(world, 4, 3, 6, 7, 3, 9);
        air(world, 2, 4, 2, 9, 5, 12);
        air(world, 4, 6, 5, 7, 6, 9);
        air(world, 5, 7, 6, 6, 7, 8);
        air(world, 5, 1, 2, 6, 2, 2);
        air(world, 5, 2, 12, 6, 2, 12);
        air(world, 5, 5, 1, 6, 5, 1);
        air(world, 5, 5, 13, 6, 5, 13);
        b.set(world, 0, 0, 1, 5, 5, clip);
        b.set(world, 0, 0, 10, 5, 5, clip);
        b.set(world, 0, 0, 1, 5, 9, clip);
        b.set(world, 0, 0, 10, 5, 9, clip);
        let mut z = 0;
        while z <= 14 {
            cobble(world, 2, 4, z, 2, 5, z);
            cobble(world, 4, 4, z, 4, 5, z);
            cobble(world, 7, 4, z, 7, 5, z);
            cobble(world, 9, 4, z, 9, 5, z);
            z += 14;
        }
        cobble(world, 5, 6, 0, 6, 6, 0);
        let mut x = 0;
        while x <= 11 {
            let mut z = 2;
            while z <= 12 {
                cobble(world, x, 4, z, x, 5, z);
                z += 2;
            }
            cobble(world, x, 6, 5, x, 6, 5);
            cobble(world, x, 6, 9, x, 6, 9);
            x += 11;
        }
        cobble(world, 2, 7, 2, 2, 9, 2);
        cobble(world, 9, 7, 2, 9, 9, 2);
        cobble(world, 2, 7, 12, 2, 9, 12);
        cobble(world, 9, 7, 12, 9, 9, 12);
        cobble(world, 4, 9, 4, 4, 9, 4);
        cobble(world, 7, 9, 4, 7, 9, 4);
        cobble(world, 4, 9, 10, 4, 9, 10);
        cobble(world, 7, 9, 10, 7, 9, 10);
        cobble(world, 5, 9, 7, 6, 9, 7);
        b.set(world, STONE_STAIRS, s3, 5, 9, 6, clip);
        b.set(world, STONE_STAIRS, s3, 6, 9, 6, clip);
        b.set(world, STONE_STAIRS, s2, 5, 9, 8, clip);
        b.set(world, STONE_STAIRS, s2, 6, 9, 8, clip);
        for (x, y, z) in [(4, 0, 0), (5, 0, 0), (6, 0, 0), (7, 0, 0), (4, 1, 8), (4, 2, 9), (4, 3, 10), (7, 1, 8), (7, 2, 9), (7, 3, 10)] {
            b.set(world, STONE_STAIRS, s3, x, y, z, clip);
        }
        cobble(world, 4, 1, 9, 4, 1, 9);
        cobble(world, 7, 1, 9, 7, 1, 9);
        cobble(world, 4, 1, 10, 7, 2, 10);
        cobble(world, 5, 4, 5, 6, 4, 5);
        b.set(world, STONE_STAIRS, s0, 4, 4, 5, clip);
        b.set(world, STONE_STAIRS, s1, 7, 4, 5, clip);
        for i in 0..4 {
            b.set(world, STONE_STAIRS, s2, 5, -i, 6 + i, clip);
            b.set(world, STONE_STAIRS, s2, 6, -i, 6 + i, clip);
            air(world, 5, -i, 7 + i, 6, -i, 9 + i);
        }
        air(world, 1, -3, 12, 10, -1, 13);
        air(world, 1, -3, 1, 3, -1, 13);
        air(world, 1, -3, 1, 9, -1, 5);
        let mut z = 1;
        while z <= 13 {
            cobble(world, 1, -3, z, 1, -2, z);
            z += 2;
        }
        let mut z = 2;
        while z <= 12 {
            cobble(world, 1, -1, z, 3, -1, z);
            z += 2;
        }
        cobble(world, 2, -2, 1, 5, -2, 1);
        cobble(world, 7, -2, 1, 9, -2, 1);
        cobble(world, 6, -3, 1, 6, -3, 1);
        cobble(world, 6, -1, 1, 6, -1, 1);
        b.set(world, TRIPWIRE_HOOK, b.post_process_meta(TRIPWIRE_HOOK, 3) | 4, 1, -3, 8, clip);
        b.set(world, TRIPWIRE_HOOK, b.post_process_meta(TRIPWIRE_HOOK, 1) | 4, 4, -3, 8, clip);
        b.set(world, TRIPWIRE, 4, 2, -3, 8, clip);
        b.set(world, TRIPWIRE, 4, 3, -3, 8, clip);
        for (x, z) in [(5, 7), (5, 6), (5, 5), (5, 4), (5, 3), (5, 2), (5, 1), (4, 1)] {
            b.set(world, REDSTONE_WIRE, 0, x, -3, z, clip);
        }
        b.set(world, MOSSY_COBBLESTONE, 0, 3, -3, 1, clip);
        if !self.placed[2] {
            self.placed[2] = place_dispenser(&b, world, clip, random, 3, -2, 1, 2);
        }
        b.set(world, VINE, 15, 3, -2, 2, clip);
        b.set(world, TRIPWIRE_HOOK, b.post_process_meta(TRIPWIRE_HOOK, 2) | 4, 7, -3, 1, clip);
        b.set(world, TRIPWIRE_HOOK, b.post_process_meta(TRIPWIRE_HOOK, 0) | 4, 7, -3, 5, clip);
        b.set(world, TRIPWIRE, 4, 7, -3, 2, clip);
        b.set(world, TRIPWIRE, 4, 7, -3, 3, clip);
        b.set(world, TRIPWIRE, 4, 7, -3, 4, clip);
        b.set(world, REDSTONE_WIRE, 0, 8, -3, 6, clip);
        b.set(world, REDSTONE_WIRE, 0, 9, -3, 6, clip);
        b.set(world, REDSTONE_WIRE, 0, 9, -3, 5, clip);
        b.set(world, MOSSY_COBBLESTONE, 0, 9, -3, 4, clip);
        b.set(world, REDSTONE_WIRE, 0, 9, -2, 4, clip);
        if !self.placed[3] {
            self.placed[3] = place_dispenser(&b, world, clip, random, 9, -2, 3, 4);
        }
        b.set(world, VINE, 15, 8, -1, 3, clip);
        b.set(world, VINE, 15, 8, -2, 3, clip);
        if !self.placed[0] {
            let loot = SiteLoot::draw(world, vanilla::JUNGLE_TEMPLE, random, |r| {
                let loot = with_book(&TREASURE_LOOT, r);
                (loot, 2 + r.next_int_bounded(5))
            });
            self.placed[0] = b.place_chest_site(world, clip, random, 8, -3, 3, loot);
        }
        for (x, y, z) in [(9, -3, 2), (8, -3, 1), (4, -3, 5), (5, -2, 5), (5, -1, 5), (6, -3, 5), (7, -2, 5), (7, -1, 5), (8, -3, 5)] {
            b.set(world, MOSSY_COBBLESTONE, 0, x, y, z, clip);
        }
        cobble(world, 9, -1, 1, 9, -1, 5);
        air(world, 8, -3, 8, 10, -1, 10);
        b.set(world, STONE_BRICKS, 3, 8, -2, 11, clip);
        b.set(world, STONE_BRICKS, 3, 9, -2, 11, clip);
        b.set(world, STONE_BRICKS, 3, 10, -2, 11, clip);
        let lever = lever_unpowered(b.post_process_meta(LEVER, 2));
        b.set(world, LEVER, lever, 8, -2, 12, clip);
        b.set(world, LEVER, lever, 9, -2, 12, clip);
        b.set(world, LEVER, lever, 10, -2, 12, clip);
        cobble(world, 8, -3, 8, 8, -3, 10);
        cobble(world, 10, -3, 8, 10, -3, 10);
        b.set(world, MOSSY_COBBLESTONE, 0, 10, -2, 9, clip);
        b.set(world, REDSTONE_WIRE, 0, 8, -2, 9, clip);
        b.set(world, REDSTONE_WIRE, 0, 8, -2, 10, clip);
        b.set(world, REDSTONE_WIRE, 0, 10, -1, 9, clip);
        b.set(world, STICKY_PISTON, 1, 9, -2, 8, clip);
        b.set(world, STICKY_PISTON, b.post_process_meta(STICKY_PISTON, 4), 10, -2, 8, clip);
        b.set(world, STICKY_PISTON, b.post_process_meta(STICKY_PISTON, 4), 10, -1, 8, clip);
        b.set(world, REPEATER, b.post_process_meta(REPEATER, 2), 10, -2, 10, clip);
        if !self.placed[1] {
            let loot = SiteLoot::draw(world, vanilla::JUNGLE_TEMPLE, random, |r| {
                let loot = with_book(&TREASURE_LOOT, r);
                (loot, 2 + r.next_int_bounded(5))
            });
            self.placed[1] = b.place_chest_site(world, clip, random, 9, -3, 10, loot);
        }
        true
    }

    fn witch_hut(&mut self, world: &mut World, clip: &StructureBox) -> bool {
        if !self.update_h_pos(world, clip, 0) {
            return false;
        }
        let b = self.base.clone();
        let planks = |world: &mut World, x0, y0, z0, x1, y1, z1| {
            b.fill_outline_meta(world, clip, x0, y0, z0, x1, y1, z1, PLANKS, 1, PLANKS, 1, false)
        };
        planks(world, 1, 1, 1, 5, 1, 7);
        planks(world, 1, 4, 2, 5, 4, 7);
        planks(world, 2, 1, 0, 4, 1, 0);
        planks(world, 2, 2, 2, 3, 3, 2);
        planks(world, 1, 2, 3, 1, 3, 6);
        planks(world, 5, 2, 3, 5, 3, 6);
        planks(world, 2, 2, 7, 4, 3, 7);
        b.fill_outline(world, clip, 1, 0, 2, 1, 3, 2, LOG, LOG, false);
        b.fill_outline(world, clip, 5, 0, 2, 5, 3, 2, LOG, LOG, false);
        b.fill_outline(world, clip, 1, 0, 7, 1, 3, 7, LOG, LOG, false);
        b.fill_outline(world, clip, 5, 0, 7, 5, 3, 7, LOG, LOG, false);
        b.set(world, FENCE, 0, 2, 3, 2, clip);
        b.set(world, FENCE, 0, 3, 3, 7, clip);
        b.set(world, 0, 0, 1, 3, 4, clip);
        b.set(world, 0, 0, 5, 3, 4, clip);
        b.set(world, 0, 0, 5, 3, 5, clip);
        b.set(world, FLOWER_POT, 7, 1, 3, 5, clip);
        b.set(world, CRAFTING_TABLE, 0, 3, 2, 6, clip);
        b.set(world, CAULDRON, 0, 4, 2, 6, clip);
        b.set(world, FENCE, 0, 1, 2, 1, clip);
        b.set(world, FENCE, 0, 5, 2, 1, clip);
        // the oak-stairs orientation, used for spruce stairs
        let m3 = b.post_process_meta(OAK_STAIRS, 3);
        let m1 = b.post_process_meta(OAK_STAIRS, 1);
        let m0 = b.post_process_meta(OAK_STAIRS, 0);
        let m2 = b.post_process_meta(OAK_STAIRS, 2);
        let stairs = |world: &mut World, x0, z0, x1, z1, m| {
            b.fill_outline_meta(world, clip, x0, 4, z0, x1, 4, z1, SPRUCE_STAIRS, m, SPRUCE_STAIRS, m, false)
        };
        stairs(world, 0, 1, 6, 1, m3);
        stairs(world, 0, 2, 0, 7, m0);
        stairs(world, 6, 2, 6, 7, m1);
        stairs(world, 0, 8, 6, 8, m2);
        let mut z = 2;
        while z <= 7 {
            let mut x = 1;
            while x <= 5 {
                fill_column_down(&b, world, LOG, 0, x, -1, z, clip);
                x += 4;
            }
            z += 5;
        }
        if !self.placed[0] {
            let (x, y, z) = (b.transform_x(2, 5), b.transform_y(2), b.transform_z(2, 5));
            if clip.contains(x, y, z) {
                self.placed[0] = true;
                // a WitchEntity at (x + 0.5, y, z + 0.5), initialised and added
                world.spawned_witches.push((x, y, z));
                world.spawn_hut_witch(x, y, z);
            }
        }
        true
    }
}

/// `LeverBlock.getMetadataUnpowered(facing)`.
fn lever_unpowered(facing: i32) -> i32 {
    match facing {
        0 => 0,
        1 => 5,
        2 => 4,
        3 => 3,
        4 => 2,
        5 => 1,
        _ => -1,
    }
}

/// `fillColumnDown(world, block, metadata, x, y, z, bounds)`: from the position down while air or liquid, above y 1.
#[allow(clippy::too_many_arguments)]
pub(super) fn fill_column_down(b: &PieceBase, world: &mut World, block: i32, meta: i32, x: i32, y: i32, z: i32, clip: &StructureBox) {
    let (wx, mut wy, wz) = (b.transform_x(x, z), b.transform_y(y), b.transform_z(x, z));
    if !clip.contains(wx, wy, wz) {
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

/// `placeDispenserWithLoot(world, bounds, random, x, y, z, facing, entries, amount)`.
#[allow(clippy::too_many_arguments)]
fn place_dispenser(
    b: &PieceBase,
    world: &mut World,
    clip: &StructureBox,
    random: &JavaRandom,
    x: i32,
    y: i32,
    z: i32,
    facing: i32,
) -> bool {
    let (wx, wy, wz) = (b.transform_x(x, z), b.transform_y(y), b.transform_z(x, z));
    if clip.contains(wx, wy, wz) && world.get_block(wx, wy, wz) != DISPENSER {
        world.set_block_with_metadata(wx, wy, wz, DISPENSER, b.post_process_meta(DISPENSER, facing), 2);
        if world.get_block_entity(wx, wy, wz).is_some() {
            // (the jungle temple's dispensers: two arrow picks)
            let loot = SiteLoot::draw(world, vanilla::JUNGLE_DISPENSER, random, |_| (entries(&TRAP_LOOT), 2));
            for (slot, s) in loot.fill(random, 9) {
                world.dispenser_set_item(wx, wy, wz, slot, s);
            }
        }
        true
    } else {
        false
    }
}

/// `TempleStructure.Start(world, random, chunkX, chunkZ)`: by the biome at the chunk's (8, 8): a jungle temple in
/// jungle / jungle hills, a witch hut in swampland, else a desert pyramid.
pub fn create_start(random: &JavaRandom, cx: i32, cz: i32, biome: i32) -> StructureStart {
    let kind = match biome {
        21 | 22 => Kind::JungleTemple,
        6 => Kind::WitchHut,
        _ => Kind::DesertPyramid,
    };
    let piece = TemplePiece::new(kind, random, cx * 16, cz * 16);
    let mut s = StructureStart {
        kind: StartKind::Temple,
        chunk_x: cx,
        chunk_z: cz,
        pieces: vec![Piece::Temple(piece)],
        bounds: StructureBox::infinite(),
        valid: None,
    };
    s.find_bounds();
    s
}
