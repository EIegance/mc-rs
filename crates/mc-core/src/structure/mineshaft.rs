//! Mineshafts (`MineshaftStructure`, `MineshaftStart`, `MineshaftPieces`), bug-for-bug.
//!
//! Vanilla behaviour kept: a room's entrance boxes are separate boxes that `moveBelowSeaLevel` does not move (the
//! entrance holes are cut at the pre-move height); corridor chests are chest minecarts (real entities when the world
//! populates entities; their loot is drawn from the Random exactly); the spider spawner flag is only ever set while post-processing.

use super::{intersects_any, nbt_bool, nbt_int, PieceBase, Piece, StartKind, StructureBox, StructureStart};
use crate::block_entity::BlockEntity;
use crate::item::{self, ItemStack, LootEntry};
use crate::loot::{vanilla, SiteLoot};
use crate::nbt::{Nbt, NbtCompound, NbtList};
use crate::world::World;
use mc_jvm::JavaRandom;

const PLANKS: i32 = 5;
const DIRT: i32 = 3;
const WEB: i32 = 30;
const TORCH: i32 = 50;
const FENCE: i32 = 85;
const RAIL: i32 = 66;
const MOB_SPAWNER: i32 = 52;

/// `MineshaftPieces.LOOT_ENTRIES`: item, damage, min, max, weight.
pub const LOOT: [(i32, i32, i32, i32, i32); 13] = [
    (265, 0, 1, 5, 10),
    (266, 0, 1, 3, 5),
    (331, 0, 4, 9, 5),
    (351, 4, 4, 9, 5),
    (264, 0, 1, 2, 3),
    (263, 0, 3, 8, 10),
    (297, 0, 1, 3, 15),
    (257, 0, 1, 1, 1),
    (66, 0, 4, 8, 1),
    (362, 0, 2, 4, 10),
    (361, 0, 2, 4, 10),
    (329, 0, 1, 1, 3),
    (417, 0, 1, 1, 1),
];

fn loot_entries(random: &JavaRandom) -> Vec<LootEntry> {
    let mut v: Vec<LootEntry> = LOOT
        .iter()
        .map(|&(item, damage, min, max, weight)| LootEntry { item: ItemStack::new(item, 1, damage), min, max, weight })
        .collect();
    v.push(item::enchanted_book_loot(random));
    v
}

/// `MineshaftStructure.isFeatureChunk`: `nextDouble() < spawnChance && nextInt(80) < max(|x|, |z|)` (chance 0.01).
pub fn is_feature_chunk(random: &JavaRandom, x: i32, z: i32, chance: f64) -> bool {
    random.next_double() < chance && random.next_int_bounded(80) < x.wrapping_abs().max(z.wrapping_abs())
}

/// `new MineshaftStart(world, random, chunkX, chunkZ)`.
pub fn create_start(random: &JavaRandom, cx: i32, cz: i32) -> StructureStart {
    let room = MineshaftPiece::room(0, random, (cx << 4) + 2, (cz << 4) + 2);
    let mut start = StructureStart { kind: StartKind::Mineshaft, chunk_x: cx, chunk_z: cz, pieces: vec![Piece::Mineshaft(room)], bounds: StructureBox::infinite(), valid: None };
    let start_bounds = start.pieces[0].base().bounds;
    add_children(&mut start.pieces, 0, &start_bounds, random);
    start.find_bounds();
    start.move_below_sea_level(random, 10);
    start
}

#[derive(Clone, Debug)]
pub enum Kind {
    Corridor { has_rails: bool, has_cobwebs: bool, has_spider_spawner: bool, sections: i32 },
    Crossing { direction: i32, two_floors: bool },
    Room { entrances: Vec<StructureBox> },
    Stairs,
}

#[derive(Clone, Debug)]
pub struct MineshaftPiece {
    pub base: PieceBase,
    pub kind: Kind,
}

impl MineshaftPiece {
    pub fn base(&self) -> &PieceBase {
        &self.base
    }

    pub fn base_mut(&mut self) -> &mut PieceBase {
        &mut self.base
    }

    /// `Room(depth, random, x, z)`.
    fn room(depth: i32, random: &JavaRandom, x: i32, z: i32) -> Self {
        let max_x = x + 7 + random.next_int_bounded(6);
        let max_y = 54 + random.next_int_bounded(6);
        let max_z = z + 7 + random.next_int_bounded(6);
        Self { base: PieceBase::new(depth, StructureBox::new(x, 50, z, max_x, max_y, max_z)), kind: Kind::Room { entrances: Vec::new() } }
    }

    /// `Corridor(depth, random, bounds, facing)`.
    fn corridor(depth: i32, random: &JavaRandom, bounds: StructureBox, facing: i32) -> Self {
        let mut base = PieceBase::new(depth, bounds);
        base.facing = facing;
        let has_rails = random.next_int_bounded(3) == 0;
        let has_cobwebs = !has_rails && random.next_int_bounded(23) == 0;
        let sections = if facing != 2 && facing != 0 { bounds.span_x() / 5 } else { bounds.span_z() / 5 };
        Self { base, kind: Kind::Corridor { has_rails, has_cobwebs, has_spider_spawner: false, sections } }
    }

    fn id(&self) -> &'static str {
        match self.kind {
            Kind::Corridor { .. } => "MSCorridor",
            Kind::Crossing { .. } => "MSCrossing",
            Kind::Room { .. } => "MSRoom",
            Kind::Stairs => "MSStairs",
        }
    }

    /// `StructureManager.getPieceFromNbt` for the ids `MineshaftPieces.register` registered: the class's no-argument constructor,
    /// then `readNbt` (`StructurePiece.readNbt(world, nbt)` and the class's own).
    pub fn from_nbt(id: &str, c: &NbtCompound) -> Option<Self> {
        let kind = match id {
            "MSCorridor" => Kind::Corridor {
                has_rails: nbt_bool(c, "hr"),
                has_cobwebs: nbt_bool(c, "sc"),
                has_spider_spawner: nbt_bool(c, "hps"),
                sections: nbt_int(c, "Num"),
            },
            "MSCrossing" => Kind::Crossing { two_floors: nbt_bool(c, "tf"), direction: nbt_int(c, "D") },
            "MSRoom" => {
                // `((NbtIntArray)list.get(i)).value`
                let mut entrances = Vec::new();
                if let Some(list) = c.get_list("Entrances") {
                    for e in &list.elements {
                        let Nbt::IntArray(a) = e else { panic!("Reading NBT data: an entrance is not an int array (ClassCastException)") };
                        entrances.push(StructureBox::from_int_array(a));
                    }
                }
                Kind::Room { entrances }
            }
            "MSStairs" => Kind::Stairs,
            _ => return None,
        };
        Some(Self { base: PieceBase::from_nbt(c), kind })
    }

    pub fn to_nbt(&self) -> NbtCompound {
        let mut c = self.base.nbt_header(self.id());
        match &self.kind {
            Kind::Corridor { has_rails, has_cobwebs, has_spider_spawner, sections } => {
                c.put("hr", Nbt::Byte(*has_rails as i8));
                c.put("sc", Nbt::Byte(*has_cobwebs as i8));
                c.put("hps", Nbt::Byte(*has_spider_spawner as i8));
                c.put("Num", Nbt::Int(*sections));
            }
            Kind::Crossing { direction, two_floors } => {
                c.put("tf", Nbt::Byte(*two_floors as i8));
                c.put("D", Nbt::Int(*direction));
            }
            Kind::Room { entrances } => {
                let mut l = NbtList::new();
                for e in entrances {
                    l.add(e.to_nbt());
                }
                c.put("Entrances", Nbt::List(l));
            }
            Kind::Stairs => {}
        }
        c
    }

    pub fn post_process(&mut self, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {
        if self.base.borders_on_liquids(world, clip) {
            return false;
        }
        let b = self.base.clone();
        match &mut self.kind {
            Kind::Corridor { has_rails, has_cobwebs, has_spider_spawner, sections } => {
                let (has_rails, has_cobwebs, sections) = (*has_rails, *has_cobwebs, *sections);
                let len = sections * 5 - 1;
                b.fill_outline(world, clip, 0, 0, 0, 2, 1, len, 0, 0, false);
                b.fill_random_outline(world, clip, random, 0.8, 0, 2, 0, 2, 2, len, 0, 0, false);
                if has_cobwebs {
                    b.fill_random_outline(world, clip, random, 0.6, 0, 0, 0, 2, 1, len, WEB, 0, false);
                }
                for s in 0..sections {
                    let z = 2 + s * 5;
                    b.fill_outline(world, clip, 0, 0, z, 0, 1, z, FENCE, 0, false);
                    b.fill_outline(world, clip, 2, 0, z, 2, 1, z, FENCE, 0, false);
                    if random.next_int_bounded(4) == 0 {
                        b.fill_outline(world, clip, 0, 2, z, 0, 2, z, PLANKS, 0, false);
                        b.fill_outline(world, clip, 2, 2, z, 2, 2, z, PLANKS, 0, false);
                    } else {
                        b.fill_outline(world, clip, 0, 2, z, 2, 2, z, PLANKS, 0, false);
                    }
                    b.set_with_threshold(world, clip, random, 0.1, 0, 2, z - 1, WEB, 0);
                    b.set_with_threshold(world, clip, random, 0.1, 2, 2, z - 1, WEB, 0);
                    b.set_with_threshold(world, clip, random, 0.1, 0, 2, z + 1, WEB, 0);
                    b.set_with_threshold(world, clip, random, 0.1, 2, 2, z + 1, WEB, 0);
                    b.set_with_threshold(world, clip, random, 0.05, 0, 2, z - 2, WEB, 0);
                    b.set_with_threshold(world, clip, random, 0.05, 2, 2, z - 2, WEB, 0);
                    b.set_with_threshold(world, clip, random, 0.05, 0, 2, z + 2, WEB, 0);
                    b.set_with_threshold(world, clip, random, 0.05, 2, 2, z + 2, WEB, 0);
                    b.set_with_threshold(world, clip, random, 0.05, 1, 2, z - 1, TORCH, 0);
                    b.set_with_threshold(world, clip, random, 0.05, 1, 2, z + 1, TORCH, 0);
                    if random.next_int_bounded(100) == 0 {
                        let loot = SiteLoot::draw(world, vanilla::MINESHAFT, random, |r| {
                            let entries = loot_entries(r);
                            (entries, 3 + r.next_int_bounded(4))
                        });
                        corridor_chest(&b, world, clip, random, 2, 0, z - 1, loot);
                    }
                    if random.next_int_bounded(100) == 0 {
                        let loot = SiteLoot::draw(world, vanilla::MINESHAFT, random, |r| {
                            let entries = loot_entries(r);
                            (entries, 3 + r.next_int_bounded(4))
                        });
                        corridor_chest(&b, world, clip, random, 0, 0, z + 1, loot);
                    }
                    if has_cobwebs && !*has_spider_spawner {
                        let y = b.transform_y(0);
                        let lz = z - 1 + random.next_int_bounded(3);
                        let x = b.transform_x(1, lz);
                        let wz = b.transform_z(1, lz);
                        if clip.contains(x, y, wz) {
                            *has_spider_spawner = true;
                            world.set_block_with_metadata(x, y, wz, MOB_SPAWNER, 0, 2);
                            if let Some(BlockEntity::MobSpawner(s)) = world.get_block_entity(x, y, wz) {
                                s.entity_type = "CaveSpider".into();
                            }
                        }
                    }
                }
                for x in 0..=2 {
                    for z in 0..=len {
                        if b.get(world, x, -1, z, clip) == 0 {
                            b.set(world, PLANKS, 0, x, -1, z, clip);
                        }
                    }
                }
                if has_rails {
                    for z in 0..=len {
                        let below = b.get(world, 1, -1, z, clip);
                        if below > 0 && crate::block::is_solid_render(below) {
                            let meta = b.post_process_meta(RAIL, 0);
                            b.set_with_threshold(world, clip, random, 0.7, 1, 0, z, RAIL, meta);
                        }
                    }
                }
            }
            Kind::Crossing { two_floors, .. } => {
                let bb = b.bounds;
                if *two_floors {
                    b.fill_outline(world, clip, bb.min_x + 1, bb.min_y, bb.min_z, bb.max_x - 1, bb.min_y + 3 - 1, bb.max_z, 0, 0, false);
                    b.fill_outline(world, clip, bb.min_x, bb.min_y, bb.min_z + 1, bb.max_x, bb.min_y + 3 - 1, bb.max_z - 1, 0, 0, false);
                    b.fill_outline(world, clip, bb.min_x + 1, bb.max_y - 2, bb.min_z, bb.max_x - 1, bb.max_y, bb.max_z, 0, 0, false);
                    b.fill_outline(world, clip, bb.min_x, bb.max_y - 2, bb.min_z + 1, bb.max_x, bb.max_y, bb.max_z - 1, 0, 0, false);
                    b.fill_outline(world, clip, bb.min_x + 1, bb.min_y + 3, bb.min_z + 1, bb.max_x - 1, bb.min_y + 3, bb.max_z - 1, 0, 0, false);
                } else {
                    b.fill_outline(world, clip, bb.min_x + 1, bb.min_y, bb.min_z, bb.max_x - 1, bb.max_y, bb.max_z, 0, 0, false);
                    b.fill_outline(world, clip, bb.min_x, bb.min_y, bb.min_z + 1, bb.max_x, bb.max_y, bb.max_z - 1, 0, 0, false);
                }
                b.fill_outline(world, clip, bb.min_x + 1, bb.min_y, bb.min_z + 1, bb.min_x + 1, bb.max_y, bb.min_z + 1, PLANKS, 0, false);
                b.fill_outline(world, clip, bb.min_x + 1, bb.min_y, bb.max_z - 1, bb.min_x + 1, bb.max_y, bb.max_z - 1, PLANKS, 0, false);
                b.fill_outline(world, clip, bb.max_x - 1, bb.min_y, bb.min_z + 1, bb.max_x - 1, bb.max_y, bb.min_z + 1, PLANKS, 0, false);
                b.fill_outline(world, clip, bb.max_x - 1, bb.min_y, bb.max_z - 1, bb.max_x - 1, bb.max_y, bb.max_z - 1, PLANKS, 0, false);
                for x in bb.min_x..=bb.max_x {
                    for z in bb.min_z..=bb.max_z {
                        if b.get(world, x, bb.min_y - 1, z, clip) == 0 {
                            b.set(world, PLANKS, 0, x, bb.min_y - 1, z, clip);
                        }
                    }
                }
            }
            Kind::Room { entrances } => {
                let bb = b.bounds;
                b.fill_outline(world, clip, bb.min_x, bb.min_y, bb.min_z, bb.max_x, bb.min_y, bb.max_z, DIRT, 0, true);
                b.fill_outline(world, clip, bb.min_x, bb.min_y + 1, bb.min_z, bb.max_x, (bb.min_y + 3).min(bb.max_y), bb.max_z, 0, 0, false);
                for e in entrances.iter() {
                    b.fill_outline(world, clip, e.min_x, e.max_y - 2, e.min_z, e.max_x, e.max_y, e.max_z, 0, 0, false);
                }
                b.upper_hemisphere(world, clip, bb.min_x, bb.min_y + 4, bb.min_z, bb.max_x, bb.max_y, bb.max_z, 0, false);
            }
            Kind::Stairs => {
                b.fill_outline(world, clip, 0, 5, 0, 2, 7, 1, 0, 0, false);
                b.fill_outline(world, clip, 0, 0, 7, 2, 2, 8, 0, 0, false);
                for i in 0..5 {
                    b.fill_outline(world, clip, 0, 5 - i - if i < 4 { 1 } else { 0 }, 2 + i, 2, 7 - i, 2 + i, 0, 0, false);
                }
            }
        }
        true
    }
}

/// `Corridor.placeChestWithLoot`: a rail and a chest minecart (its 27-slot inventory draws the loot from the Random;
/// the cart is added only when the world populates entities).
#[allow(clippy::too_many_arguments)]
fn corridor_chest(b: &PieceBase, world: &mut World, clip: &StructureBox, random: &JavaRandom, x: i32, y: i32, z: i32, loot: SiteLoot) -> bool {
    let (wx, wy, wz) = (b.transform_x(x, z), b.transform_y(y), b.transform_z(x, z));
    if clip.contains(wx, wy, wz) && world.get_block(wx, wy, wz) == 0 {
        let meta = b.post_process_meta(RAIL, if random.next_boolean() { 1 } else { 0 });
        world.set_block_with_metadata(wx, wy, wz, RAIL, meta, 2);
        // new ChestMinecartEntity(world, x + 0.5F, ...) (float sums), its loot, World.addEntity
        let inventory: Vec<(i32, ItemStack)> = loot.fill(random, 27);
        world.spawned_chest_minecarts.push((wx, wy, wz));
        if world.populate_entities {
            let (fx, fy, fz) = ((wx as f32 + 0.5f32) as f64, (wy as f32 + 0.5f32) as f64, (wz as f32 + 0.5f32) as f64);
            let mut m = crate::entity::MinecartEntity::new(1, fx, fy, fz, world.entity_randoms);
            for (slot, s) in inventory {
                m.items[slot as usize] = Some(s);
            }
            world.add_entity(crate::entity::Entity::Minecart(m));
        }
        true
    } else {
        false
    }
}

/// `MineshaftPieces.createPiece`: 20% crossing, 10% stairs, 70% corridor (each only if it fits).
fn create_piece(bounds: &[StructureBox], random: &JavaRandom, x: i32, y: i32, z: i32, facing: i32, depth: i32) -> Option<MineshaftPiece> {
    let r = random.next_int_bounded(100);
    if r >= 80 {
        crossing_size(bounds, random, x, y, z, facing).map(|b| MineshaftPiece {
            base: PieceBase::new(depth, b),
            kind: Kind::Crossing { direction: facing, two_floors: b.span_y() > 3 },
        })
    } else if r >= 70 {
        stairs_size(bounds, x, y, z, facing).map(|b| {
            let mut base = PieceBase::new(depth, b);
            base.facing = facing;
            MineshaftPiece { base, kind: Kind::Stairs }
        })
    } else {
        corridor_size(bounds, random, x, y, z, facing).map(|b| MineshaftPiece::corridor(depth, random, b, facing))
    }
}

/// `MineshaftPieces.generateNextPiece`: depth limit 8, within 80 blocks of the start piece's corner.
#[allow(clippy::too_many_arguments)]
fn next_piece(pieces: &mut Vec<Piece>, start: &StructureBox, random: &JavaRandom, x: i32, y: i32, z: i32, facing: i32, depth: i32) -> Option<StructureBox> {
    if depth > 8 {
        return None;
    }
    if (x - start.min_x).abs() <= 80 && (z - start.min_z).abs() <= 80 {
        let bounds: Vec<StructureBox> = pieces.iter().map(|p| p.base().bounds).collect();
        let piece = create_piece(&bounds, random, x, y, z, facing, depth + 1)?;
        let b = piece.base.bounds;
        pieces.push(Piece::Mineshaft(piece));
        let idx = pieces.len() - 1;
        add_children(pieces, idx, start, random);
        Some(b)
    } else {
        None
    }
}

fn corridor_size(pieces: &[StructureBox], random: &JavaRandom, x: i32, y: i32, z: i32, facing: i32) -> Option<StructureBox> {
    let mut b = StructureBox::new(x, y, z, x, y + 2, z);
    let mut n = random.next_int_bounded(3) + 2;
    while n > 0 {
        let len = n * 5;
        match facing {
            0 => {
                b.max_x = x + 2;
                b.max_z = z + (len - 1);
            }
            1 => {
                b.min_x = x - (len - 1);
                b.max_z = z + 2;
            }
            2 => {
                b.max_x = x + 2;
                b.min_z = z - (len - 1);
            }
            3 => {
                b.max_x = x + (len - 1);
                b.max_z = z + 2;
            }
            _ => {}
        }
        if !intersects_any(pieces, &b) {
            break;
        }
        n -= 1;
    }
    if n > 0 { Some(b) } else { None }
}

fn crossing_size(pieces: &[StructureBox], random: &JavaRandom, x: i32, y: i32, z: i32, facing: i32) -> Option<StructureBox> {
    let mut b = StructureBox::new(x, y, z, x, y + 2, z);
    if random.next_int_bounded(4) == 0 {
        b.max_y += 4;
    }
    match facing {
        0 => {
            b.min_x = x - 1;
            b.max_x = x + 3;
            b.max_z = z + 4;
        }
        1 => {
            b.min_x = x - 4;
            b.min_z = z - 1;
            b.max_z = z + 3;
        }
        2 => {
            b.min_x = x - 1;
            b.max_x = x + 3;
            b.min_z = z - 4;
        }
        3 => {
            b.max_x = x + 4;
            b.min_z = z - 1;
            b.max_z = z + 3;
        }
        _ => {}
    }
    if intersects_any(pieces, &b) { None } else { Some(b) }
}

fn stairs_size(pieces: &[StructureBox], x: i32, y: i32, z: i32, facing: i32) -> Option<StructureBox> {
    let mut b = StructureBox::new(x, y - 5, z, x, y + 2, z);
    match facing {
        0 => {
            b.max_x = x + 2;
            b.max_z = z + 8;
        }
        1 => {
            b.min_x = x - 8;
            b.max_z = z + 2;
        }
        2 => {
            b.max_x = x + 2;
            b.min_z = z - 8;
        }
        3 => {
            b.max_x = x + 8;
            b.max_z = z + 2;
        }
        _ => {}
    }
    if intersects_any(pieces, &b) { None } else { Some(b) }
}

fn mine(pieces: &[Piece], i: usize) -> &MineshaftPiece {
    match &pieces[i] {
        Piece::Mineshaft(p) => p,
        #[allow(unreachable_patterns)]
        _ => unreachable!(),
    }
}

/// `addChildren(start, pieces, random)` of the piece at `idx`.
fn add_children(pieces: &mut Vec<Piece>, idx: usize, start: &StructureBox, random: &JavaRandom) {
    let p = mine(pieces, idx).clone();
    let bb = p.base.bounds;
    let depth = p.base.depth;
    match p.kind {
        Kind::Corridor { .. } => {
            let facing = p.base.facing;
            let r = random.next_int_bounded(4);
            match facing {
                0 => {
                    if r <= 1 {
                        let y = bb.min_y - 1 + random.next_int_bounded(3);
                        next_piece(pieces, start, random, bb.min_x, y, bb.max_z + 1, facing, depth);
                    } else if r == 2 {
                        let y = bb.min_y - 1 + random.next_int_bounded(3);
                        next_piece(pieces, start, random, bb.min_x - 1, y, bb.max_z - 3, 1, depth);
                    } else {
                        let y = bb.min_y - 1 + random.next_int_bounded(3);
                        next_piece(pieces, start, random, bb.max_x + 1, y, bb.max_z - 3, 3, depth);
                    }
                }
                1 => {
                    if r <= 1 {
                        let y = bb.min_y - 1 + random.next_int_bounded(3);
                        next_piece(pieces, start, random, bb.min_x - 1, y, bb.min_z, facing, depth);
                    } else if r == 2 {
                        let y = bb.min_y - 1 + random.next_int_bounded(3);
                        next_piece(pieces, start, random, bb.min_x, y, bb.min_z - 1, 2, depth);
                    } else {
                        let y = bb.min_y - 1 + random.next_int_bounded(3);
                        next_piece(pieces, start, random, bb.min_x, y, bb.max_z + 1, 0, depth);
                    }
                }
                2 => {
                    if r <= 1 {
                        let y = bb.min_y - 1 + random.next_int_bounded(3);
                        next_piece(pieces, start, random, bb.min_x, y, bb.min_z - 1, facing, depth);
                    } else if r == 2 {
                        let y = bb.min_y - 1 + random.next_int_bounded(3);
                        next_piece(pieces, start, random, bb.min_x - 1, y, bb.min_z, 1, depth);
                    } else {
                        let y = bb.min_y - 1 + random.next_int_bounded(3);
                        next_piece(pieces, start, random, bb.max_x + 1, y, bb.min_z, 3, depth);
                    }
                }
                3 => {
                    if r <= 1 {
                        let y = bb.min_y - 1 + random.next_int_bounded(3);
                        next_piece(pieces, start, random, bb.max_x + 1, y, bb.min_z, facing, depth);
                    } else if r == 2 {
                        let y = bb.min_y - 1 + random.next_int_bounded(3);
                        next_piece(pieces, start, random, bb.max_x - 3, y, bb.min_z - 1, 2, depth);
                    } else {
                        let y = bb.min_y - 1 + random.next_int_bounded(3);
                        next_piece(pieces, start, random, bb.max_x - 3, y, bb.max_z + 1, 0, depth);
                    }
                }
                _ => {}
            }
            if depth < 8 {
                if facing != 2 && facing != 0 {
                    let mut x = bb.min_x + 3;
                    while x + 3 <= bb.max_x {
                        let k = random.next_int_bounded(5);
                        if k == 0 {
                            next_piece(pieces, start, random, x, bb.min_y, bb.min_z - 1, 2, depth + 1);
                        } else if k == 1 {
                            next_piece(pieces, start, random, x, bb.min_y, bb.max_z + 1, 0, depth + 1);
                        }
                        x += 5;
                    }
                } else {
                    let mut z = bb.min_z + 3;
                    while z + 3 <= bb.max_z {
                        let k = random.next_int_bounded(5);
                        if k == 0 {
                            next_piece(pieces, start, random, bb.min_x - 1, bb.min_y, z, 1, depth + 1);
                        } else if k == 1 {
                            next_piece(pieces, start, random, bb.max_x + 1, bb.min_y, z, 3, depth + 1);
                        }
                        z += 5;
                    }
                }
            }
        }
        Kind::Crossing { direction, two_floors } => {
            match direction {
                0 => {
                    next_piece(pieces, start, random, bb.min_x + 1, bb.min_y, bb.max_z + 1, 0, depth);
                    next_piece(pieces, start, random, bb.min_x - 1, bb.min_y, bb.min_z + 1, 1, depth);
                    next_piece(pieces, start, random, bb.max_x + 1, bb.min_y, bb.min_z + 1, 3, depth);
                }
                1 => {
                    next_piece(pieces, start, random, bb.min_x + 1, bb.min_y, bb.min_z - 1, 2, depth);
                    next_piece(pieces, start, random, bb.min_x + 1, bb.min_y, bb.max_z + 1, 0, depth);
                    next_piece(pieces, start, random, bb.min_x - 1, bb.min_y, bb.min_z + 1, 1, depth);
                }
                2 => {
                    next_piece(pieces, start, random, bb.min_x + 1, bb.min_y, bb.min_z - 1, 2, depth);
                    next_piece(pieces, start, random, bb.min_x - 1, bb.min_y, bb.min_z + 1, 1, depth);
                    next_piece(pieces, start, random, bb.max_x + 1, bb.min_y, bb.min_z + 1, 3, depth);
                }
                3 => {
                    next_piece(pieces, start, random, bb.min_x + 1, bb.min_y, bb.min_z - 1, 2, depth);
                    next_piece(pieces, start, random, bb.min_x + 1, bb.min_y, bb.max_z + 1, 0, depth);
                    next_piece(pieces, start, random, bb.max_x + 1, bb.min_y, bb.min_z + 1, 3, depth);
                }
                _ => {}
            }
            if two_floors {
                if random.next_boolean() {
                    next_piece(pieces, start, random, bb.min_x + 1, bb.min_y + 3 + 1, bb.min_z - 1, 2, depth);
                }
                if random.next_boolean() {
                    next_piece(pieces, start, random, bb.min_x - 1, bb.min_y + 3 + 1, bb.min_z + 1, 1, depth);
                }
                if random.next_boolean() {
                    next_piece(pieces, start, random, bb.max_x + 1, bb.min_y + 3 + 1, bb.min_z + 1, 3, depth);
                }
                if random.next_boolean() {
                    next_piece(pieces, start, random, bb.min_x + 1, bb.min_y + 3 + 1, bb.max_z + 1, 0, depth);
                }
            }
        }
        Kind::Room { .. } => {
            let mut height = bb.span_y() - 3 - 1;
            if height <= 0 {
                height = 1;
            }
            let mut entrances = Vec::new();
            let mut i = 0;
            while i < bb.span_x() {
                let k = i + random.next_int_bounded(bb.span_x());
                if k + 3 > bb.span_x() {
                    break;
                }
                let y = bb.min_y + random.next_int_bounded(height) + 1;
                if let Some(c) = next_piece(pieces, start, random, bb.min_x + k, y, bb.min_z - 1, 2, depth) {
                    entrances.push(StructureBox::new(c.min_x, c.min_y, bb.min_z, c.max_x, c.max_y, bb.min_z + 1));
                }
                i = k + 4;
            }
            let mut i = 0;
            while i < bb.span_x() {
                let k = i + random.next_int_bounded(bb.span_x());
                if k + 3 > bb.span_x() {
                    break;
                }
                let y = bb.min_y + random.next_int_bounded(height) + 1;
                if let Some(c) = next_piece(pieces, start, random, bb.min_x + k, y, bb.max_z + 1, 0, depth) {
                    entrances.push(StructureBox::new(c.min_x, c.min_y, bb.max_z - 1, c.max_x, c.max_y, bb.max_z));
                }
                i = k + 4;
            }
            let mut i = 0;
            while i < bb.span_z() {
                let k = i + random.next_int_bounded(bb.span_z());
                if k + 3 > bb.span_z() {
                    break;
                }
                let y = bb.min_y + random.next_int_bounded(height) + 1;
                if let Some(c) = next_piece(pieces, start, random, bb.min_x - 1, y, bb.min_z + k, 1, depth) {
                    entrances.push(StructureBox::new(bb.min_x, c.min_y, c.min_z, bb.min_x + 1, c.max_y, c.max_z));
                }
                i = k + 4;
            }
            let mut i = 0;
            while i < bb.span_z() {
                let k = i + random.next_int_bounded(bb.span_z());
                if k + 3 > bb.span_z() {
                    break;
                }
                let y = bb.min_y + random.next_int_bounded(height) + 1;
                if let Some(c) = next_piece(pieces, start, random, bb.max_x + 1, y, bb.min_z + k, 3, depth) {
                    entrances.push(StructureBox::new(bb.max_x - 1, c.min_y, c.min_z, bb.max_x, c.max_y, c.max_z));
                }
                i = k + 4;
            }
            if let Piece::Mineshaft(MineshaftPiece { kind: Kind::Room { entrances: e }, .. }) = &mut pieces[idx] {
                *e = entrances;
            }
        }
        Kind::Stairs => {
            let facing = p.base.facing;
            match facing {
                0 => {
                    next_piece(pieces, start, random, bb.min_x, bb.min_y, bb.max_z + 1, 0, depth);
                }
                1 => {
                    next_piece(pieces, start, random, bb.min_x - 1, bb.min_y, bb.min_z, 1, depth);
                }
                2 => {
                    next_piece(pieces, start, random, bb.min_x, bb.min_y, bb.min_z - 1, 2, depth);
                }
                3 => {
                    next_piece(pieces, start, random, bb.max_x + 1, bb.min_y, bb.min_z, 3, depth);
                }
                _ => {}
            }
        }
    }
}
