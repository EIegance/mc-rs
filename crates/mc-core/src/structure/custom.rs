//! Custom structures from schematics (ST-4, the content pack's `structures` section): village houses placed by the village generator and
//! standalone structures on a grid, in both cases made of 1.6.4 blocks only.
//!
//! Without any custom structure none of this runs: the village generator draws the same Randoms, the features are the four of vanilla and
//! every golden stays identical. The pieces are [`VillagePiece`]s of kind `Custom` (NBT id `McsC`, the key of the structure in `CKey`), so a
//! saved start whose structure was removed from the world's packs keeps its place and simply places nothing any more.
//!
//! Orientation: the schematic is turned so that its entrance (`StructureDef::entrance`) is the north face; a piece of facing `f` is that
//! schematic turned `f` quarter turns clockwise, which is exactly how the vanilla village pieces face (facing 0: door to the north, 1 east,
//! 2 south, 3 west), so the door meets the road.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use mc_content::structures::{Air, Kind as DefKind, Rotation, StructureDef, YMode, VANILLA_PIECES};
use mc_jvm::JavaRandom;

use super::village::{Kind, VillagePiece};
use super::{Piece, StartKind, StructureBox, StructureStart};
use crate::nbt::{Nbt, NbtList};
use crate::schematic::{self, Schematic};
use crate::world::World;

/// A block entity of a schematic, kept as NBT bytes (so a prepared structure can be shared between threads).
#[derive(Debug)]
pub struct Tile {
    pub x: usize,
    pub y: usize,
    pub z: usize,
    pub nbt: Vec<u8>,
}

/// A schematic turned to one facing, in a form that is `Send + Sync`.
#[derive(Debug)]
pub struct Variant {
    pub width: usize,
    pub height: usize,
    pub length: usize,
    blocks: Vec<u16>,
    data: Vec<u8>,
    pub tiles: Vec<Tile>,
    /// Per column (z * width + x): the highest layer with a block (air and the void block do not count), -1 for none.
    tops: Vec<i16>,
}

impl Variant {
    fn from_schematic(s: &Schematic, void_block: u16) -> Variant {
        let tiles = s
            .tile_entities
            .iter()
            .filter_map(|t| {
                let (x, y, z) = schematic::tile_pos(t)?;
                let nbt = crate::nbt::write_ref(&mc_jvm::JString::new(), t).ok()?;
                Some(Tile { x, y, z, nbt })
            })
            .collect();
        let mut tops = vec![-1i16; s.width * s.length];
        for z in 0..s.length {
            for x in 0..s.width {
                tops[z * s.width + x] = (0..s.height).rev().find(|&y| !matches!(s.get(x, y, z).0, id if id == 0 || id == void_block)).map_or(-1, |y| y as i16);
            }
        }
        Variant { width: s.width, height: s.height, length: s.length, blocks: s.blocks.clone(), data: s.data.clone(), tiles, tops }
    }

    /// (block id, metadata) at a cell.
    pub fn get(&self, x: usize, y: usize, z: usize) -> (u16, u8) {
        let i = (y * self.length + z) * self.width + x;
        (self.blocks[i], self.data[i])
    }

    /// The highest layer of column (x, z) that holds a block, -1 for none.
    pub fn top(&self, x: usize, z: usize) -> i32 {
        self.tops[z * self.width + x] as i32
    }
}

/// What a cell of a placed structure puts into the world (STRUCTURES-1: after the void block and the decay).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
    /// Leave the terrain (schematic air with `air: keep`, or a crumbled block of such a structure).
    Keep,
    Air,
    Block(u16, u8),
    /// A vine (block 106) with these face bits, placed only where the world has air.
    Vine(u8),
}

/// The cell (x, y, z) of `v` placed with its corner at world `origin`: the void block clears, a crumbled column top goes, the rest weathers.
pub fn cell(ps: &PreparedStructure, v: &Variant, seed: i64, origin: (i32, i32, i32), (x, y, z): (usize, usize, usize)) -> Cell {
    let c = block_cell(ps, v, seed, origin, (x, y, z));
    if c != Cell::Keep && c != Cell::Air || ps.def.decay.vines <= 0.0 {
        return c;
    }
    let (wx, wy, wz) = (origin.0 + x as i32, origin.1 + y as i32, origin.2 + z as i32);
    let mut bits = 0u8;
    for (dx, dz) in [(0i32, 1i32), (-1, 0), (0, -1), (1, 0)] {
        let (nx, nz) = (x as i32 + dx, z as i32 + dz);
        if nx < 0 || nz < 0 || nx >= v.width as i32 || nz >= v.length as i32 {
            continue;
        }
        if let Cell::Block(id, _) = block_cell(ps, v, seed, origin, (nx as usize, y, nz as usize)) {
            if super::decay::is_ruin_block(id) {
                bits |= super::decay::vine_bit(dx, dz);
            }
        }
    }
    if bits != 0 && super::decay::vine_here(&ps.def.decay, seed, ps.salt, (wx, wy, wz)) {
        Cell::Vine(bits)
    } else {
        c
    }
}

fn block_cell(ps: &PreparedStructure, v: &Variant, seed: i64, origin: (i32, i32, i32), (x, y, z): (usize, usize, usize)) -> Cell {
    let (id, meta) = v.get(x, y, z);
    let empty = if ps.def.air == Air::Clear { Cell::Air } else { Cell::Keep };
    if id == 0 {
        return empty;
    }
    if ps.def.void_block > 0 && id == ps.def.void_block as u16 {
        return Cell::Air;
    }
    let d = &ps.def.decay;
    if d.is_none() {
        return Cell::Block(id, meta);
    }
    let (wx, wy, wz) = (origin.0 + x as i32, origin.1 + y as i32, origin.2 + z as i32);
    if super::decay::is_ruin_block(id) {
        let depth = super::decay::crumble_depth(d, seed, ps.salt, wx, wz);
        if depth > 0 && y as i32 > v.top(x, z) - depth {
            return empty;
        }
    }
    let (id, meta) = super::decay::weathered(d, seed, ps.salt, (wx, wy, wz), id, meta);
    Cell::Block(id, meta)
}

/// A structure ready to place: the definition and the schematic turned to every facing.
#[derive(Debug)]
pub struct PreparedStructure {
    /// `pack_id:name`.
    pub key: String,
    pub def: StructureDef,
    /// A number made from the key: seeds the grid of standalone structures.
    pub salt: i32,
    /// Indexed by quarter turns clockwise from the canonical orientation (entrance to the north).
    variants: Vec<Variant>,
    /// The same mirrored along x (only when the definition allows mirroring).
    mirrored: Vec<Variant>,
    pub fingerprint: u64,
}

fn fnv(s: &str) -> i32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in s.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    (h & 0x7fff_ffff) as i32
}

impl PreparedStructure {
    pub fn new(key: &str, def: &StructureDef, schem: &Schematic) -> Result<PreparedStructure, String> {
        def.validate(Some((schem.width, schem.height, schem.length)))?;
        let unknown = schem.unknown_ids();
        if !unknown.is_empty() {
            return Err(format!("the schematic uses blocks this game does not have (ids {})", unknown.keys().map(|k| k.to_string()).collect::<Vec<_>>().join(", ")));
        }
        let canonical = schem.rotated(def.entrance.turns_to_north());
        let void = def.void_block.max(0) as u16;
        let variants: Vec<Variant> = (0..4).map(|q| Variant::from_schematic(&canonical.rotated(q), void)).collect();
        let mirrored = if def.kind == DefKind::Standalone && def.standalone.mirror {
            let m = canonical.mirrored_x();
            (0..4).map(|q| Variant::from_schematic(&m.rotated(q), void)).collect()
        } else {
            Vec::new()
        };
        let mut h = DefaultHasher::new();
        key.hash(&mut h);
        def.to_json().hash(&mut h);
        schem.blocks.hash(&mut h);
        schem.data.hash(&mut h);
        Ok(PreparedStructure { key: key.to_string(), def: def.clone(), salt: fnv(key), variants, mirrored, fingerprint: h.finish() })
    }

    /// The schematic at a facing (and mirrored or not).
    pub fn variant(&self, rot: u8, mirror: bool) -> &Variant {
        if mirror && !self.mirrored.is_empty() {
            &self.mirrored[(rot & 3) as usize]
        } else {
            &self.variants[(rot & 3) as usize]
        }
    }

    /// (width = x, height, length = z) at a facing.
    pub fn dims(&self, rot: u8) -> (i32, i32, i32) {
        let v = self.variant(rot, false);
        (v.width as i32, v.height as i32, v.length as i32)
    }

    /// The canonical size (width, height, length) the village generator orients with `StructureBox::orient`.
    pub fn canonical_dims(&self) -> (i32, i32, i32) {
        self.dims(0)
    }

    pub fn is_village(&self) -> bool {
        self.def.kind == DefKind::Village
    }
}

/// [`CustomStructures::build`] from `(key, definition, schematic file bytes)`: the files are read here; one that does not read is left out and reported.
pub fn build_from_files<'a>(entries: impl IntoIterator<Item = (&'a str, &'a StructureDef, &'a [u8])>) -> (CustomStructures, Vec<String>) {
    let mut read = Vec::new();
    let mut problems = Vec::new();
    for (key, def, bytes) in entries {
        match Schematic::read(bytes) {
            Ok(s) => read.push((key, def, s)),
            Err(e) => problems.push(format!("{key}: {e}")),
        }
    }
    let (cs, more) = CustomStructures::build(read.iter().map(|(k, d, s)| (*k, *d, s)));
    problems.extend(more);
    (cs, problems)
}

/// The preview's test bed (the World Studio): force a village at one chunk with a given piece, or one standalone structure at one chunk, and
/// nothing else of the custom kind.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TestBed {
    /// The only village start (the vanilla grid is ignored).
    pub village_chunk: Option<(i32, i32)>,
    /// The village piece that is forced in (a big weight and a maximum of at least 3).
    pub force_piece: Option<String>,
    /// The only standalone start: the structure and its chunk.
    pub standalone_at: Option<(String, (i32, i32))>,
}

/// The custom structures of a world, in pack order (a later pack's structure of the same key replaced the earlier one).
#[derive(Clone, Debug, Default)]
pub struct CustomStructures {
    pub items: Vec<Arc<PreparedStructure>>,
    pub test_bed: Option<TestBed>,
}

impl CustomStructures {
    /// Build from `(key, definition, schematic)` in pack order. A structure that cannot be used is left out and reported.
    pub fn build<'a>(entries: impl IntoIterator<Item = (&'a str, &'a StructureDef, &'a Schematic)>) -> (CustomStructures, Vec<String>) {
        let mut items: Vec<Arc<PreparedStructure>> = Vec::new();
        let mut problems = Vec::new();
        for (key, def, schem) in entries {
            match PreparedStructure::new(key, def, schem) {
                Ok(p) => {
                    if let Some(old) = items.iter_mut().find(|i| i.key == key) {
                        *old = Arc::new(p);
                    } else {
                        items.push(Arc::new(p));
                    }
                }
                Err(e) => problems.push(format!("{key}: {e}")),
            }
        }
        (CustomStructures { items, test_bed: None }, problems)
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn get(&self, key: &str) -> Option<&Arc<PreparedStructure>> {
        self.items.iter().find(|i| i.key == key)
    }

    pub fn has_standalone(&self) -> bool {
        self.items.iter().any(|i| !i.is_village())
    }

    pub fn has_village_pieces(&self) -> bool {
        self.items.iter().any(|i| i.is_village())
    }

    /// The same set with a test bed.
    pub fn with_test_bed(&self, bed: TestBed) -> CustomStructures {
        CustomStructures { items: self.items.clone(), test_bed: Some(bed) }
    }

    /// The set plus more prepared structures (the game's built-in ruins, STRUCTURES-1), after the packs' (a pack structure of the same key wins).
    pub fn with_more(cs: Option<&CustomStructures>, more: &[Arc<PreparedStructure>]) -> CustomStructures {
        let mut out = cs.cloned().unwrap_or_default();
        for p in more {
            if !out.items.iter().any(|i| i.key == p.key) {
                out.items.push(p.clone());
            }
        }
        out
    }

    /// A string that differs when anything the structures place differs.
    pub fn fingerprint(&self) -> String {
        let mut s: String = self.items.iter().map(|i| format!("{}:{:x};", i.key, i.fingerprint)).collect();
        if let Some(b) = &self.test_bed {
            s.push_str(&format!("{b:?}"));
        }
        s
    }
}

/// The vanilla piece a `replaces` name stands for.
pub fn replaced_kind(name: &str) -> Option<Kind> {
    if !VANILLA_PIECES.iter().any(|p| p.0 == name) {
        return None;
    }
    Some(match name {
        "small_house" => Kind::SmallHouse,
        "church" => Kind::PriestHouse,
        "library" => Kind::LibrarianHouse,
        "farmer_house" => Kind::FarmerHouse,
        "butcher_shop" => Kind::ButcherHouse,
        "double_farm" => Kind::DoubleFarm,
        "farm" => Kind::Farm,
        "smithy" => Kind::BlacksmithHouse,
        "large_house" => Kind::LargeHouse,
        _ => return None,
    })
}

/// What a village piece of kind `Custom` knows of its structure.
#[derive(Clone, Debug)]
pub struct CustomRef {
    pub key: String,
    /// Quarter turns clockwise from the canonical orientation.
    pub rot: u8,
    pub mirror: bool,
    /// None: the structure is not in the world's packs (any more).
    pub def: Option<Arc<PreparedStructure>>,
}

impl CustomRef {
    pub fn new(ps: &Arc<PreparedStructure>, rot: u8, mirror: bool) -> Self {
        CustomRef { key: ps.key.clone(), rot, mirror, def: Some(ps.clone()) }
    }
}

// ------------------------------------------------------------------------------------------------------------------------------ the start

/// A standalone structure's start at chunk (cx, cz): one piece centred on the chunk.
pub fn create_start(random: &JavaRandom, cx: i32, cz: i32, ps: &Arc<PreparedStructure>) -> StructureStart {
    let s = &ps.def.standalone;
    let rot = if s.rotation == Rotation::Random { random.next_int_bounded(4) as u8 } else { 0 };
    let mirror = s.mirror && random.next_boolean();
    let v = ps.variant(rot, mirror);
    let (w, h, l) = (v.width as i32, v.height as i32, v.length as i32);
    let min_x = cx * 16 + 8 - w / 2;
    let min_z = cz * 16 + 8 - l / 2;
    let (min_y, hpos) = match s.y_mode {
        YMode::Surface => (64, -1),
        YMode::SeaLevel => (63 - ps.def.fit.sink, 0),
        YMode::Underground => {
            let room = s.y_max - s.y_min + 1 - h;
            (if room > 1 { s.y_min + random.next_int_bounded(room) } else { s.y_min }, 0)
        }
    };
    let bounds = StructureBox::new(min_x, min_y, min_z, min_x + w - 1, min_y + h - 1, min_z + l - 1);
    let mut piece = VillagePiece::new_custom(CustomRef::new(ps, rot, mirror), 0, false, bounds, rot as i32);
    piece.hpos = hpos;
    let mut start = StructureStart { kind: StartKind::Custom, chunk_x: cx, chunk_z: cz, pieces: vec![Piece::Village(piece)], bounds, valid: None };
    start.find_bounds();
    start
}

/// Whether the structure has its start at chunk (sx, sz) (the grid or the chance, then the biome).
pub fn is_start_chunk(ps: &PreparedStructure, sx: i32, sz: i32, ctx: &mut super::StartContext) -> bool {
    is_start_chunk_with(ps, sx, sz, ctx, &[])
}

/// [`is_start_chunk`] where `biome_rules` (biome id, may start) replace the definition's biome list for the biomes they name (Studio audit C:
/// the per-biome surface ruins switch). Empty = the definition's list alone, with the same biome lookups.
pub fn is_start_chunk_with(ps: &PreparedStructure, sx: i32, sz: i32, ctx: &mut super::StartContext, biome_rules: &[(i32, bool)]) -> bool {
    use mc_content::structures::RarityMode;
    let s = &ps.def.standalone;
    let here = match s.rarity {
        RarityMode::Grid => {
            let (a, b) = super::grid_chunk(ctx, sx, sz, s.spacing, s.separation, ps.salt);
            (a, b) == (sx, sz) && (s.chance >= 1.0 || chance_roll(ctx.seed, sx, sz, ps.salt, s.chance))
        }
        RarityMode::Chance => chance_roll(ctx.seed, sx, sz, ps.salt, s.chance),
    };
    if biome_rules.is_empty() {
        return here && (s.biomes.is_empty() || s.biomes.contains(&ctx.biome_source.get_biome(sx * 16 + 8, sz * 16 + 8).id));
    }
    here && {
        let id = ctx.biome_source.get_biome(sx * 16 + 8, sz * 16 + 8).id;
        match biome_rules.iter().find(|(b, _)| *b == id) {
            Some(&(_, may)) => may,
            None => s.biomes.is_empty() || s.biomes.contains(&id),
        }
    }
}

/// A draw that depends only on the seed, the chunk and the structure.
fn chance_roll(seed: i64, sx: i32, sz: i32, salt: i32, p: f64) -> bool {
    if p <= 0.0 {
        return false;
    }
    let r = JavaRandom::new(seed ^ (sx as i64).wrapping_mul(341873128712) ^ (sz as i64).wrapping_mul(132897987541) ^ (salt as i64).wrapping_mul(0x9E37_79B9));
    r.next_int();
    r.next_int();
    r.next_double() < p
}

// ------------------------------------------------------------------------------------------------------------------------------ placing

/// The desert village's substitutions (`getBlockForVariant`): logs and cobblestone to sandstone, planks to smooth sandstone, stairs to sandstone
/// stairs, gravel to sandstone.
pub fn desert_variant(block: u16, meta: u8) -> (u16, u8) {
    match block {
        17 | 4 => (24, 0),
        5 => (24, 2),
        53 | 67 => (128, meta),
        13 => (24, meta),
        _ => (block, meta),
    }
}

/// Place the part of a structure inside `clip`. `bounds` is where the structure stands now (its box, y settled).
#[allow(clippy::too_many_arguments)]
pub fn place(world: &mut World, ps: &PreparedStructure, rot: u8, mirror: bool, bounds: &StructureBox, desert: bool, clip: &StructureBox) {
    let v = ps.variant(rot, mirror);
    let (w, h, l) = (v.width as i32, v.height as i32, v.length as i32);
    let (ox, oy, oz) = (bounds.min_x, bounds.min_y, bounds.min_z);
    let swap = |id: u16, meta: u8| if desert { desert_variant(id, meta) } else { (id, meta) };
    // the part of the box inside the clip box
    let (x0, x1) = ((clip.min_x - ox).max(0), (clip.max_x - ox).min(w - 1));
    let (z0, z1) = ((clip.min_z - oz).max(0), (clip.max_z - oz).min(l - 1));
    if x0 > x1 || z0 > z1 {
        return;
    }
    let seed = world.source.as_ref().map_or(0, |s| s.seed);
    let void = ps.def.void_block.max(0) as u16;
    for y in 0..h {
        let wy = oy + y;
        if wy < clip.min_y || wy > clip.max_y {
            continue;
        }
        for z in z0..=z1 {
            for x in x0..=x1 {
                let (wx, wz) = (ox + x, oz + z);
                match cell(ps, v, seed, (ox, oy, oz), (x as usize, y as usize, z as usize)) {
                    Cell::Keep => {}
                    Cell::Air => {
                        world.set_block_with_metadata(wx, wy, wz, 0, 0, 2);
                    }
                    Cell::Block(id, meta) => {
                        let (id, meta) = swap(id, meta);
                        world.set_block_with_metadata(wx, wy, wz, id as i32, meta as i32, 2);
                    }
                    Cell::Vine(bits) => {
                        if world.is_air(wx, wy, wz) {
                            world.set_block_with_metadata(wx, wy, wz, 106, bits as i32, 2);
                        }
                    }
                }
            }
        }
    }
    // the block entities (chests and so on) of the cells in the clip box
    for t in &v.tiles {
        let (wx, wy, wz) = (ox + t.x as i32, oy + t.y as i32, oz + t.z as i32);
        if clip.contains(wx, wy, wz) {
            place_tile(world, &t.nbt, wx, wy, wz, &ps.def.loot_table);
        }
    }
    let fit = &ps.def.fit;
    // the footing: air columns up from the top, the foundation down from under the first layer
    for z in z0..=z1 {
        for x in x0..=x1 {
            let (wx, wz) = (ox + x, oz + z);
            if fit.clear_above {
                let mut wy = oy + h;
                while wy < world.max_y() - 1 && !world.is_air(wx, wy, wz) {
                    if wy >= clip.min_y && wy <= clip.max_y {
                        world.set_block_with_metadata(wx, wy, wz, 0, 0, 2);
                    }
                    wy += 1;
                }
            }
            if fit.foundation && !matches!(v.get(x as usize, 0, z as usize).0, id if id == 0 || id == void) {
                // (a definition the pack validator refused cannot get here; a block the world cannot place would panic the population, so stone stands in)
                let fb = if mc_content::structures::valid_foundation_block(fit.foundation_block) { fit.foundation_block as u16 } else { 1 };
                let (found, fmeta) = swap(fb, 0);
                let mut wy = oy - 1;
                while wy > world.min_y() + 1 {
                    let id = world.get_block(wx, wy, wz);
                    let liquid = id != 0 && crate::block::by_id(id).is_some_and(|p| p.material.props().liquid);
                    if !(id == 0 || liquid) {
                        break;
                    }
                    world.set_block_with_metadata(wx, wy, wz, found as i32, fmeta as i32, 2);
                    wy -= 1;
                }
            }
        }
    }
}

/// The block entity a schematic tile (its NBT bytes) makes at a world position: the tag with its position moved; with `empty_chest` its items
/// are dropped (a loot table fills them).
pub fn tile_entity_at(bytes: &[u8], wx: i32, wy: i32, wz: i32, empty_chest: bool) -> Option<crate::block_entity::BlockEntity> {
    let root = crate::nbt::read(bytes).ok()?;
    let mut t = root.compound;
    t.put("x", Nbt::Int(wx));
    t.put("y", Nbt::Int(wy));
    t.put("z", Nbt::Int(wz));
    if empty_chest && t.contains("Items") {
        t.put("Items", Nbt::List(NbtList::new()));
    }
    crate::chunk::block_entity_from_nbt(&t).map(|(be, _, _, _)| be)
}

/// (ST-6) Fill the chest at a world position from a loot table, with a Random of the world's seed and the chest's place, so the same world
/// gives the same chest at the same spot.
pub fn fill_structure_chest(world: &mut World, loot_table: &str, wx: i32, wy: i32, wz: i32) {
    if let Some(h) = world.loot_lookup(loot_table) {
        let seed = world.source.as_ref().map_or(0, |s| s.seed);
        let random = mc_jvm::JavaRandom::new(seed ^ (wx as i64).wrapping_mul(341_873_128_712) ^ (wy as i64).wrapping_mul(132_897_987_541) ^ (wz as i64).wrapping_mul(42_317_861));
        world.fill_chest_from_table(&h, &random, wx, wy, wz);
    }
}

/// A block entity of the schematic at a world position: the tag with its position moved; a chest of a structure with a loot table starts empty.
fn place_tile(world: &mut World, bytes: &[u8], wx: i32, wy: i32, wz: i32, loot_table: &str) {
    let empty_chests = !loot_table.is_empty();
    let id = world.get_block(wx, wy, wz);
    if !crate::block::by_id(id).is_some_and(|b| b.has_block_entity) {
        return;
    }
    let Some(be) = tile_entity_at(bytes, wx, wy, wz, empty_chests) else { return };
    if let Some(chunk) = world.chunk_mut(wx >> 4, wz >> 4) {
        let _ = chunk.add_block_entity(be, wx, wy, wz);
    }
    if empty_chests && matches!(id, 54 | 146) {
        fill_structure_chest(world, loot_table, wx, wy, wz);
    }
}

/// `postProcess` of a custom piece (village or standalone): settle on the ground once, place the part in the clip box, spawn the villagers.
pub fn post_process(p: &mut VillagePiece, world: &mut World, clip: &StructureBox) -> bool {
    let Some(c) = p.custom.clone() else { return true };
    let Some(ps) = c.def.clone() else { return true };
    if p.hpos < 0 {
        p.hpos = p.update_height(world, clip);
        if p.hpos < 0 {
            return true;
        }
        let dy = p.hpos - ps.def.fit.sink - p.base.bounds.min_y;
        p.base.bounds.shift(0, dy, 0);
    }
    let bounds = p.base.bounds;
    let desert = p.desert && ps.def.village.desert_swap && ps.is_village();
    place(world, &ps, c.rot, c.mirror, &bounds, desert, clip);
    if ps.is_village() {
        let v = &ps.def.village;
        let var = ps.variant(c.rot, c.mirror);
        let (w, l) = (var.width as i32, var.length as i32);
        let y = bounds.min_y + ps.def.fit.sink + 1;
        while p.village_count < v.villagers {
            let i = p.village_count;
            let (wx, wz) = (bounds.min_x + ((w - 1) / 2 + i) % w, bounds.min_z + (l - 1) / 2);
            if !clip.contains(wx, y, wz) {
                break;
            }
            p.village_count += 1;
            world.village_spawn_villager(wx, y, wz, v.profession);
        }
    }
    true
}

#[cfg(test)]
mod custom_tests;
