//! The slice of the b1.7.3 `World` that population depends on (BETA173.md section 9): chunks with block ids, metadata, a height map and the
//! sky light the way `WorldChunk` keeps it (light updates are queued by the real game and never run during generation, so they are not
//! modelled), `setBlock` with neighbour notifications, `onAdded` / `onRemoved` of the few blocks that matter, falling sand, flowing
//! liquids with their immediate ticks, and the chest / spawner tile entities of dungeons. Pure data, no link to the 1.6.4 `World`.

use mc_jvm::JavaRandom;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

pub const AIR: u8 = 0;
pub const STONE: u8 = 1;
pub const GRASS: u8 = 2;
pub const DIRT: u8 = 3;
pub const COBBLE: u8 = 4;
pub const FLOWING_WATER: u8 = 8;
pub const WATER: u8 = 9;
pub const FLOWING_LAVA: u8 = 10;
pub const LAVA: u8 = 11;
pub const SAND: u8 = 12;
pub const GRAVEL: u8 = 13;
pub const LOG: u8 = 17;
pub const LEAVES: u8 = 18;
pub const TALLGRASS: u8 = 31;
pub const DEADBUSH: u8 = 32;
pub const YELLOW_FLOWER: u8 = 37;
pub const RED_FLOWER: u8 = 38;
pub const BROWN_MUSHROOM: u8 = 39;
pub const RED_MUSHROOM: u8 = 40;
pub const MOSSY_COBBLE: u8 = 48;
pub const OBSIDIAN: u8 = 49;
pub const FIRE: u8 = 51;
pub const SPAWNER: u8 = 52;
pub const CHEST: u8 = 54;
pub const SNOW_LAYER: u8 = 78;
pub const ICE: u8 = 79;
pub const CACTUS: u8 = 81;
pub const CLAY: u8 = 82;
pub const REEDS: u8 = 83;
pub const PUMPKIN: u8 = 86;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mat {
    Air,
    Grass,
    Dirt,
    Wood,
    Stone,
    Water,
    Lava,
    Leaves,
    Plant,
    Sand,
    Ice,
    SnowLayer,
    Cactus,
    Clay,
    Pumpkin,
}

impl Mat {
    pub fn is_solid(self) -> bool {
        !matches!(self, Mat::Air | Mat::Water | Mat::Lava | Mat::Plant | Mat::SnowLayer)
    }
    pub fn blocks_movement(self) -> bool {
        self.is_solid()
    }
    pub fn is_liquid(self) -> bool {
        matches!(self, Mat::Water | Mat::Lava)
    }
    pub fn is_replaceable(self) -> bool {
        matches!(self, Mat::Air | Mat::Water | Mat::Lava | Mat::SnowLayer)
    }
}

/// The material of a block id (`Block.BY_ID[id].material`; 0 is air).
pub fn material(id: u8) -> Mat {
    match id {
        0 | FIRE => Mat::Air,
        GRASS => Mat::Grass,
        DIRT => Mat::Dirt,
        5 | LOG | CHEST => Mat::Wood,
        FLOWING_WATER | WATER => Mat::Water,
        FLOWING_LAVA | LAVA => Mat::Lava,
        LEAVES => Mat::Leaves,
        TALLGRASS | DEADBUSH | YELLOW_FLOWER | RED_FLOWER | BROWN_MUSHROOM | RED_MUSHROOM | REEDS => Mat::Plant,
        SAND | GRAVEL => Mat::Sand,
        ICE => Mat::Ice,
        SNOW_LAYER => Mat::SnowLayer,
        CACTUS => Mat::Cactus,
        CLAY => Mat::Clay,
        PUMPKIN => Mat::Pumpkin,
        _ => Mat::Stone,
    }
}

/// `Block.IS_SOLID_RENDER[id]`
pub fn is_solid_render(id: u8) -> bool {
    !matches!(
        id,
        0 | FLOWING_WATER | WATER | FLOWING_LAVA | LAVA | LEAVES | TALLGRASS | DEADBUSH | YELLOW_FLOWER | RED_FLOWER | BROWN_MUSHROOM | RED_MUSHROOM | SPAWNER | SNOW_LAYER | ICE | CACTUS | REEDS | FIRE
    )
}

/// `Block.OPACITIES[id]`
pub fn opacity(id: u8) -> i32 {
    match id {
        FLOWING_WATER | WATER | ICE => 3,
        FLOWING_LAVA | LAVA => 255,
        LEAVES | 30 => 1,
        _ => {
            if is_solid_render(id) {
                255
            } else {
                0
            }
        }
    }
}

/// `Block.isCube()` (false for the plants, liquids, cactus, reeds, snow layer).
fn is_cube(id: u8) -> bool {
    !matches!(id, FLOWING_WATER | WATER | FLOWING_LAVA | LAVA | TALLGRASS | DEADBUSH | YELLOW_FLOWER | RED_FLOWER | BROWN_MUSHROOM | RED_MUSHROOM | CACTUS | REEDS | SNOW_LAYER)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stack {
    pub id: i16,
    pub count: u8,
    pub damage: i16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tile {
    Chest(Vec<Option<Stack>>),
    Spawner { entity: String, delay: i16 },
}

#[derive(Clone)]
pub struct BChunk {
    pub blocks: Vec<u8>,
    pub meta: Vec<u8>,
    pub sky: Vec<u8>,
    /// `z << 4 | x`
    pub height: [u8; 256],
    pub populated: bool,
    /// Keyed by the chunk-local (x, y, z).
    pub tiles: BTreeMap<(u8, u8, u8), Tile>,
}

#[inline]
fn ix(x: usize, y: usize, z: usize) -> usize {
    (x << 11) | (z << 7) | y
}

impl BChunk {
    /// A fresh chunk from a raw block array: `WorldChunk.populateHeightMap` (height map and the sky light column fill).
    pub fn from_blocks(blocks: Vec<u8>) -> BChunk {
        let mut c = BChunk { blocks, meta: vec![0; 32768], sky: vec![0; 32768], height: [0; 256], populated: false, tiles: BTreeMap::new() };
        for x in 0..16usize {
            for z in 0..16usize {
                let base = x << 11 | z << 7;
                let mut h = 127usize;
                while h > 0 && opacity(c.blocks[base + h - 1]) == 0 {
                    h -= 1;
                }
                c.height[z << 4 | x] = h as u8;
                let mut l = 15i32;
                let mut y = 127usize;
                loop {
                    l -= opacity(c.blocks[base + y]);
                    if l > 0 {
                        c.sky[base + y] = l as u8;
                    }
                    y -= 1;
                    if y == 0 || l <= 0 {
                        break;
                    }
                }
            }
        }
        c
    }

    /// `WorldChunk.updateHeightMap(localX, y, localZ)` without the queued light updates.
    fn update_height_map(&mut self, lx: usize, y: i32, lz: usize) {
        let old = self.height[lz << 4 | lx] as i32;
        let mut h = old;
        if y > old {
            h = y;
        }
        let base = lx << 11 | lz << 7;
        while h > 0 && opacity(self.blocks[base + (h - 1) as usize]) == 0 {
            h -= 1;
        }
        if h != old {
            self.height[lz << 4 | lx] = h as u8;
            if h < old {
                for v in h..old {
                    self.sky[base + v as usize] = 15;
                }
            } else {
                for v in old..h {
                    self.sky[base + v as usize] = 0;
                }
            }
            let mut l = 15i32;
            let top = h;
            let mut yy = h;
            while yy > 0 && l > 0 {
                yy -= 1;
                let mut o = opacity(self.blocks[base + yy as usize]);
                if o == 0 {
                    o = 1;
                }
                l -= o;
                if l < 0 {
                    l = 0;
                }
                self.sky[base + yy as usize] = l as u8;
            }
            while yy > 0 && opacity(self.blocks[base + (yy - 1) as usize]) == 0 {
                yy -= 1;
            }
            let _ = top;
        }
    }
}

pub struct BWorld {
    pub chunks: HashMap<(i32, i32), BChunk>,
    /// `World.random`
    pub random: Rc<JavaRandom>,
    pub do_ticks_immediately: bool,
    pub suppress_neighbor_updates: bool,
    /// `FallingBlock.fallImmediately`
    pub fall_immediately: bool,
    /// diagnostics: skip the `onRemoved` of logs (1) / leaves (2)
    pub debug_skip: u8,
    pub events: Vec<(i32, i32, i32, u8, u8, u8, u8, i32, i32)>,
    pub ctx: (i32, i32),
    /// `FlowingLiquidBlock.spread` / `adjacentSources` are fields of the two block instances (water, lava): shared across recursion.
    spread: [[bool; 4]; 2],
    adjacent_sources: [i32; 2],
}

impl BWorld {
    pub fn new(random_seed: i64) -> BWorld {
        BWorld {
            chunks: HashMap::new(),
            random: Rc::new(JavaRandom::new(random_seed)),
            do_ticks_immediately: false,
            suppress_neighbor_updates: false,
            fall_immediately: false,
            debug_skip: 0,
            events: Vec::new(),
            ctx: (0, 0),
            spread: [[false; 4]; 2],
            adjacent_sources: [0; 2],
        }
    }

    pub fn add_chunk(&mut self, cx: i32, cz: i32, chunk: BChunk) {
        self.chunks.insert((cx, cz), chunk);
    }

    pub fn has_chunk(&self, cx: i32, cz: i32) -> bool {
        self.chunks.contains_key(&(cx, cz))
    }

    #[inline]
    fn chunk_at(&self, x: i32, z: i32) -> Option<&BChunk> {
        self.chunks.get(&(x >> 4, z >> 4))
    }

    #[inline]
    fn chunk_at_mut(&mut self, x: i32, z: i32) -> Option<&mut BChunk> {
        self.chunks.get_mut(&(x >> 4, z >> 4))
    }

    // ---- reads ----------------------------------------------------------------------------------------------------------------

    pub fn get_block(&self, x: i32, y: i32, z: i32) -> u8 {
        if !(0..128).contains(&y) {
            return 0;
        }
        match self.chunk_at(x, z) {
            Some(c) => c.blocks[ix((x & 15) as usize, y as usize, (z & 15) as usize)],
            None => 0,
        }
    }

    pub fn is_air(&self, x: i32, y: i32, z: i32) -> bool {
        self.get_block(x, y, z) == 0
    }

    pub fn get_material(&self, x: i32, y: i32, z: i32) -> Mat {
        material(self.get_block(x, y, z))
    }

    pub fn get_meta(&self, x: i32, y: i32, z: i32) -> u8 {
        if !(0..128).contains(&y) {
            return 0;
        }
        match self.chunk_at(x, z) {
            Some(c) => c.meta[ix((x & 15) as usize, y as usize, (z & 15) as usize)],
            None => 0,
        }
    }

    /// `World.getHeight(x, z)`: 0 when the chunk is not loaded.
    pub fn get_height(&self, x: i32, z: i32) -> i32 {
        match self.chunk_at(x, z) {
            Some(c) => c.height[((z & 15) << 4 | (x & 15)) as usize] as i32,
            None => 0,
        }
    }

    pub fn get_sky_light(&self, x: i32, y: i32, z: i32) -> i32 {
        let y = y.clamp(0, 127);
        match self.chunk_at(x, z) {
            Some(c) => c.sky[ix((x & 15) as usize, y as usize, (z & 15) as usize)] as i32,
            None => 0,
        }
    }

    pub fn has_sky_access(&self, x: i32, y: i32, z: i32) -> bool {
        match self.chunk_at(x, z) {
            Some(c) => y >= c.height[((z & 15) << 4 | (x & 15)) as usize] as i32,
            None => false,
        }
    }

    /// `World.getActualLight(x, y, z)` (ambient darkness 0, block light always 0 during generation).
    pub fn get_actual_light(&self, x: i32, y: i32, z: i32) -> i32 {
        if y < 0 {
            return 0;
        }
        self.get_sky_light(x, y.min(127), z)
    }

    pub fn is_area_loaded(&self, min_x: i32, min_y: i32, min_z: i32, max_x: i32, max_y: i32, max_z: i32) -> bool {
        if max_y >= 0 && min_y < 128 {
            for cx in (min_x >> 4)..=(max_x >> 4) {
                for cz in (min_z >> 4)..=(max_z >> 4) {
                    if !self.has_chunk(cx, cz) {
                        return false;
                    }
                }
            }
            true
        } else {
            false
        }
    }

    /// `World.isSolidBlock`
    pub fn is_solid_block(&self, x: i32, y: i32, z: i32) -> bool {
        let id = self.get_block(x, y, z);
        if id == 0 {
            return false;
        }
        let m = material(id);
        let translucent = matches!(m, Mat::Leaves | Mat::Ice | Mat::SnowLayer | Mat::Cactus);
        !translucent && m.blocks_movement() && is_cube(id)
    }

    /// `World.getPrecipitationHeight(x, z)`
    pub fn get_precipitation_height(&self, x: i32, z: i32) -> i32 {
        let mut y = 127;
        while y > 0 {
            let m = material(self.get_block(x, y, z));
            if m.blocks_movement() || m.is_liquid() {
                return y + 1;
            }
            y -= 1;
        }
        -1
    }

    pub fn tile(&self, x: i32, y: i32, z: i32) -> Option<&Tile> {
        self.chunk_at(x, z)?.tiles.get(&((x & 15) as u8, y as u8, (z & 15) as u8))
    }

    pub fn tile_mut(&mut self, x: i32, y: i32, z: i32) -> Option<&mut Tile> {
        self.chunk_at_mut(x, z)?.tiles.get_mut(&((x & 15) as u8, y as u8, (z & 15) as u8))
    }

    // ---- writes ---------------------------------------------------------------------------------------------------------------

    /// `World.setBlockQuietly` (= `WorldChunk.setBlockAt`).
    pub fn set_block_quietly(&mut self, x: i32, y: i32, z: i32, id: u8) -> bool {
        if !(0..128).contains(&y) {
            return false;
        }
        let (lx, lz) = ((x & 15) as usize, (z & 15) as usize);
        let Some(c) = self.chunk_at_mut(x, z) else { return false };
        let h = c.height[lz << 4 | lx] as i32;
        let i = ix(lx, y as usize, lz);
        let old = c.blocks[i];
        if old == id {
            return false;
        }
        c.blocks[i] = id;
        {
            let ctx = self.ctx;
            self.events.push((x, y, z, old, id, 0, 0, ctx.0, ctx.1));
        }
        if old != 0 {
            self.on_removed(old, x, y, z);
        }
        let c = self.chunk_at_mut(x, z).unwrap();
        c.meta[i] = 0;
        if opacity(id) != 0 {
            if y >= h {
                c.update_height_map(lx, y + 1, lz);
            }
        } else if y == h - 1 {
            c.update_height_map(lx, y, lz);
        }
        if id != 0 {
            self.on_added(id, x, y, z);
        }
        true
    }

    /// `World.setBlockWithMetadataQuietly` (= `WorldChunk.setBlockWithMetadataAt`).
    pub fn set_block_meta_quietly(&mut self, x: i32, y: i32, z: i32, id: u8, meta: u8) -> bool {
        if !(0..128).contains(&y) {
            return false;
        }
        let (lx, lz) = ((x & 15) as usize, (z & 15) as usize);
        let dbg8 = self.debug_skip & 8 != 0;
        let Some(c) = self.chunk_at_mut(x, z) else { return false };
        let h = c.height[lz << 4 | lx] as i32;
        let i = ix(lx, y as usize, lz);
        let old = c.blocks[i];
        if old == id && (c.meta[i] == meta || dbg8) {
            return false;
        }
        let old_meta = c.meta[i];
        c.blocks[i] = id;
        {
            let ctx = self.ctx;
            self.events.push((x, y, z, old, id, old_meta, meta, ctx.0, ctx.1));
        }
        let c = self.chunk_at_mut(x, z).unwrap();
        let _ = c;
        if old != 0 && !(self.debug_skip & 4 != 0 && old == id) {
            self.on_removed(old, x, y, z);
        }
        let c = self.chunk_at_mut(x, z).unwrap();
        c.meta[i] = meta & 15;
        if opacity(id) != 0 {
            if y >= h {
                c.update_height_map(lx, y + 1, lz);
            }
        } else if y == h - 1 {
            c.update_height_map(lx, y, lz);
        }
        c.meta[i] = meta & 15;
        if id != 0 {
            self.on_added(id, x, y, z);
        }
        true
    }

    /// `World.setBlockMetadataQuietly`
    pub fn set_meta_quietly(&mut self, x: i32, y: i32, z: i32, meta: u8) -> bool {
        if !(0..128).contains(&y) {
            return false;
        }
        match self.chunk_at_mut(x, z) {
            Some(c) => {
                c.meta[ix((x & 15) as usize, y as usize, (z & 15) as usize)] = meta & 15;
                true
            }
            None => false,
        }
    }

    pub fn set_block(&mut self, x: i32, y: i32, z: i32, id: u8) -> bool {
        if self.set_block_quietly(x, y, z, id) {
            self.update_neighbors(x, y, z, id);
            true
        } else {
            false
        }
    }

    pub fn set_block_meta(&mut self, x: i32, y: i32, z: i32, id: u8, meta: u8) -> bool {
        if self.set_block_meta_quietly(x, y, z, id, meta) {
            self.update_neighbors(x, y, z, id);
            true
        } else {
            false
        }
    }

    /// `World.setBlockMetadata`
    pub fn set_meta(&mut self, x: i32, y: i32, z: i32, meta: u8) {
        if self.set_meta_quietly(x, y, z, meta) {
            let id = self.get_block(x, y, z);
            self.update_neighbors(x, y, z, id);
        }
    }

    pub fn update_neighbors(&mut self, x: i32, y: i32, z: i32, block: u8) {
        self.neighbor_changed(x - 1, y, z, block);
        self.neighbor_changed(x + 1, y, z, block);
        self.neighbor_changed(x, y - 1, z, block);
        self.neighbor_changed(x, y + 1, z, block);
        self.neighbor_changed(x, y, z - 1, block);
        self.neighbor_changed(x, y, z + 1, block);
    }

    // ---- block behaviour ------------------------------------------------------------------------------------------------------

    fn neighbor_changed(&mut self, x: i32, y: i32, z: i32, _neighbor: u8) {
        if self.suppress_neighbor_updates {
            return;
        }
        let id = self.get_block(x, y, z);
        match id {
            FLOWING_WATER | FLOWING_LAVA => self.check_collisions(id, x, y, z),
            WATER | LAVA => {
                self.check_collisions(id, x, y, z);
                if self.get_block(x, y, z) == id {
                    self.convert_to_flowing(id, x, y, z);
                }
            }
            SAND | GRAVEL => self.schedule_tick(x, y, z, id, 3),
            TALLGRASS | DEADBUSH | YELLOW_FLOWER | RED_FLOWER | BROWN_MUSHROOM | RED_MUSHROOM => {
                if !self.plant_can_survive(id, x, y, z) {
                    self.drop_items(id);
                    self.set_block(x, y, z, 0);
                }
            }
            CACTUS => {
                if !self.cactus_can_survive(x, y, z) {
                    self.drop_items(id);
                    self.set_block(x, y, z, 0);
                }
            }
            REEDS => {
                if !self.reeds_can_survive(x, y, z) {
                    self.drop_items(id);
                    self.set_block(x, y, z, 0);
                }
            }
            SNOW_LAYER => {
                if !self.snow_can_be_placed(x, y, z) {
                    self.drop_items(id);
                    self.set_block(x, y, z, 0);
                }
            }
            _ => {}
        }
    }

    fn on_added(&mut self, id: u8, x: i32, y: i32, z: i32) {
        match id {
            FLOWING_WATER | FLOWING_LAVA => {
                self.check_collisions(id, x, y, z);
                if self.get_block(x, y, z) == id {
                    self.schedule_tick(x, y, z, id, if id == FLOWING_WATER { 5 } else { 30 });
                }
            }
            WATER | LAVA => self.check_collisions(id, x, y, z),
            SAND | GRAVEL => self.schedule_tick(x, y, z, id, 3),
            SPAWNER => {
                if let Some(c) = self.chunk_at_mut(x, z) {
                    c.tiles.insert(((x & 15) as u8, y as u8, (z & 15) as u8), Tile::Spawner { entity: "Pig".to_string(), delay: 20 });
                }
            }
            CHEST => {
                if let Some(c) = self.chunk_at_mut(x, z) {
                    c.tiles.insert(((x & 15) as u8, y as u8, (z & 15) as u8), Tile::Chest(vec![None; 27]));
                }
            }
            _ => {}
        }
    }

    fn on_removed(&mut self, old: u8, x: i32, y: i32, z: i32) {
        match old {
            LOG if self.debug_skip & 1 == 0 => {
                if self.is_area_loaded(x - 5, y - 5, z - 5, x + 5, y + 5, z + 5) {
                    for dx in -4..=4 {
                        for dy in -4..=4 {
                            for dz in -4..=4 {
                                if self.get_block(x + dx, y + dy, z + dz) == LEAVES {
                                    let m = self.get_meta(x + dx, y + dy, z + dz);
                                    if m & 8 == 0 {
                                        self.set_meta_quietly(x + dx, y + dy, z + dz, m | 8);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            LEAVES if self.debug_skip & 2 == 0 => {
                if self.is_area_loaded(x - 2, y - 2, z - 2, x + 2, y + 2, z + 2) {
                    for dx in -1..=1 {
                        for dy in -1..=1 {
                            for dz in -1..=1 {
                                if self.get_block(x + dx, y + dy, z + dz) == LEAVES {
                                    let m = self.get_meta(x + dx, y + dy, z + dz);
                                    self.set_meta_quietly(x + dx, y + dy, z + dz, m | 8);
                                }
                            }
                        }
                    }
                }
            }
            SPAWNER | CHEST => {
                if let Some(c) = self.chunk_at_mut(x, z) {
                    c.tiles.remove(&((x & 15) as u8, y as u8, (z & 15) as u8));
                }
            }
            _ => {}
        }
    }

    /// `Block.dropItems` draws from `World.random`: the base count (1; 0 for the snow layer), one float per count, the item pick, the position floats.
    fn drop_items(&mut self, id: u8) {
        let r = self.random.clone();
        let count = if id == SNOW_LAYER || material(id).is_liquid() { 0 } else { 1 };
        for _ in 0..count {
            r.next_float();
            let drops = match id {
                TALLGRASS => r.next_int_bounded(8) == 0,
                DEADBUSH => false,
                _ => true,
            };
            if drops {
                r.next_float();
                r.next_float();
                r.next_float();
            }
        }
    }

    /// `LiquidBlock.fizz`: two floats of `World.random` (sound pitch).
    fn fizz(&mut self) {
        let r = self.random.clone();
        r.next_float();
        r.next_float();
    }

    /// `LiquidBlock.checkBlockCollisions`: lava next to water turns to obsidian / cobblestone.
    fn check_collisions(&mut self, id: u8, x: i32, y: i32, z: i32) {
        if self.get_block(x, y, z) != id || material(id) != Mat::Lava {
            return;
        }
        let water = |w: &BWorld, x: i32, y: i32, z: i32| w.get_material(x, y, z) == Mat::Water;
        if water(self, x, y, z - 1) || water(self, x, y, z + 1) || water(self, x - 1, y, z) || water(self, x + 1, y, z) || water(self, x, y + 1, z) {
            let m = self.get_meta(x, y, z);
            if m == 0 {
                self.set_block(x, y, z, OBSIDIAN);
            } else if m <= 4 {
                self.set_block(x, y, z, COBBLE);
            }
            self.fizz();
        }
    }

    fn convert_to_flowing(&mut self, id: u8, x: i32, y: i32, z: i32) {
        let m = self.get_meta(x, y, z);
        self.suppress_neighbor_updates = true;
        self.set_block_meta_quietly(x, y, z, id - 1, m);
        self.schedule_tick(x, y, z, id - 1, if id == WATER { 5 } else { 30 });
        self.suppress_neighbor_updates = false;
    }

    // ---- plants ---------------------------------------------------------------------------------------------------------------

    /// `PlantBlock.canSurvive` and its overrides (tall grass: grass / dirt / farmland, dead bush: sand, mushrooms: any opaque block and dim light).
    pub fn plant_can_survive(&self, id: u8, x: i32, y: i32, z: i32) -> bool {
        let below = self.get_block(x, y - 1, z);
        match id {
            BROWN_MUSHROOM | RED_MUSHROOM => (0..128).contains(&y) && self.get_actual_light(x, y, z) < 13 && is_solid_render(below),
            DEADBUSH => (self.get_actual_light(x, y, z) >= 8 || self.has_sky_access(x, y, z)) && below == SAND,
            _ => (self.get_actual_light(x, y, z) >= 8 || self.has_sky_access(x, y, z)) && matches!(below, GRASS | DIRT | 60),
        }
    }

    pub fn cactus_can_survive(&self, x: i32, y: i32, z: i32) -> bool {
        if self.get_material(x - 1, y, z).is_solid() || self.get_material(x + 1, y, z).is_solid() || self.get_material(x, y, z - 1).is_solid() || self.get_material(x, y, z + 1).is_solid() {
            return false;
        }
        let b = self.get_block(x, y - 1, z);
        b == CACTUS || b == SAND
    }

    /// `SugarCaneBlock.canBePlaced` (= `canSurvive`)
    pub fn reeds_can_survive(&self, x: i32, y: i32, z: i32) -> bool {
        let b = self.get_block(x, y - 1, z);
        if b == REEDS {
            return true;
        }
        if b != GRASS && b != DIRT {
            return false;
        }
        self.get_material(x - 1, y - 1, z) == Mat::Water
            || self.get_material(x + 1, y - 1, z) == Mat::Water
            || self.get_material(x, y - 1, z - 1) == Mat::Water
            || self.get_material(x, y - 1, z + 1) == Mat::Water
    }

    /// `SnowLayerBlock.canBePlaced`
    pub fn snow_can_be_placed(&self, x: i32, y: i32, z: i32) -> bool {
        let b = self.get_block(x, y - 1, z);
        b != 0 && is_solid_render(b) && material(b).blocks_movement()
    }

    // ---- ticks ----------------------------------------------------------------------------------------------------------------

    /// `World.scheduleTick`: queued ticks are never run during generation, only the immediate mode of the spring feature does anything.
    pub fn schedule_tick(&mut self, x: i32, y: i32, z: i32, block: u8, _delay: i32) {
        if self.do_ticks_immediately && self.is_area_loaded(x - 8, y - 8, z - 8, x + 8, y + 8, z + 8) {
            let id = self.get_block(x, y, z);
            if id == block && id > 0 {
                let r = self.random.clone();
                self.tick(id, x, y, z, &r);
            }
        }
    }

    pub fn tick(&mut self, id: u8, x: i32, y: i32, z: i32, random: &JavaRandom) {
        match id {
            FLOWING_WATER | FLOWING_LAVA => self.flowing_tick(id, x, y, z, random),
            SAND | GRAVEL => self.try_fall(id, x, y, z),
            _ => {}
        }
    }

    fn can_fall_through(&self, x: i32, y: i32, z: i32) -> bool {
        let id = self.get_block(x, y, z);
        id == 0 || id == FIRE || material(id).is_liquid()
    }

    fn try_fall(&mut self, id: u8, x: i32, mut y: i32, z: i32) {
        if self.can_fall_through(x, y - 1, z) && y >= 0 {
            // (`fallImmediately` is always on while a chunk is populated; the falling-entity branch needs a running world)
            self.set_block(x, y, z, 0);
            while self.can_fall_through(x, y - 1, z) && y > 0 {
                y -= 1;
            }
            if y > 0 {
                self.set_block(x, y, z, id);
            }
        }
    }

    // ---- flowing liquids (`FlowingLiquidBlock`) -------------------------------------------------------------------------------

    fn liquid_state(&self, mat: Mat, x: i32, y: i32, z: i32) -> i32 {
        if self.get_material(x, y, z) != mat {
            -1
        } else {
            self.get_meta(x, y, z) as i32
        }
    }

    fn liquid_blocking(&self, x: i32, y: i32, z: i32) -> bool {
        let id = self.get_block(x, y, z);
        if matches!(id, 64 | 71 | 63 | 65 | REEDS) {
            return true;
        }
        if id == 0 {
            return false;
        }
        material(id).blocks_movement()
    }

    fn can_spread_to(&self, mat: Mat, x: i32, y: i32, z: i32) -> bool {
        let m = self.get_material(x, y, z);
        if m == mat {
            false
        } else if m == Mat::Lava {
            false
        } else {
            !self.liquid_blocking(x, y, z)
        }
    }

    fn lowest_depth(&mut self, k: usize, mat: Mat, x: i32, y: i32, z: i32, depth: i32) -> i32 {
        let mut s = self.liquid_state(mat, x, y, z);
        if s < 0 {
            return depth;
        }
        if s == 0 {
            self.adjacent_sources[k] += 1;
        }
        if s >= 8 {
            s = 0;
        }
        if depth >= 0 && s >= depth {
            depth
        } else {
            s
        }
    }

    fn convert_to_source(&mut self, id: u8, x: i32, y: i32, z: i32) {
        let m = self.get_meta(x, y, z);
        self.set_block_meta_quietly(x, y, z, id + 1, m);
    }

    fn flowing_tick(&mut self, id: u8, x: i32, y: i32, z: i32, random: &JavaRandom) {
        let lava = id == FLOWING_LAVA;
        let mat = if lava { Mat::Lava } else { Mat::Water };
        let k = lava as usize;
        let rate = if lava { 30 } else { 5 };
        let mut state = self.liquid_state(mat, x, y, z);
        // (the overworld dimension does not evaporate water: lava thins by 2 per block)
        let step = if lava { 2 } else { 1 };
        let mut to_source = true;
        if state > 0 {
            let mut depth = -100;
            self.adjacent_sources[k] = 0;
            depth = self.lowest_depth(k, mat, x - 1, y, z, depth);
            depth = self.lowest_depth(k, mat, x + 1, y, z, depth);
            depth = self.lowest_depth(k, mat, x, y, z - 1, depth);
            depth = self.lowest_depth(k, mat, x, y, z + 1, depth);
            let mut new_state = depth + step;
            if new_state >= 8 || depth < 0 {
                new_state = -1;
            }
            if self.liquid_state(mat, x, y + 1, z) >= 0 {
                let above = self.liquid_state(mat, x, y + 1, z);
                new_state = if above >= 8 { above } else { above + 8 };
            }
            if self.adjacent_sources[k] >= 2 && mat == Mat::Water {
                if self.get_material(x, y - 1, z).is_solid() {
                    new_state = 0;
                } else if self.get_material(x, y - 1, z) == mat && self.get_meta(x, y, z) == 0 {
                    new_state = 0;
                }
            }
            if lava && state < 8 && new_state < 8 && new_state > state && random.next_int_bounded(4) != 0 {
                new_state = state;
                to_source = false;
            }
            if new_state != state {
                state = new_state;
                if state < 0 {
                    self.set_block(x, y, z, 0);
                } else {
                    self.set_meta(x, y, z, state as u8);
                    self.schedule_tick(x, y, z, id, rate);
                    self.update_neighbors(x, y, z, id);
                }
            } else if to_source {
                self.convert_to_source(id, x, y, z);
            }
        } else {
            self.convert_to_source(id, x, y, z);
        }
        if self.can_spread_to(mat, x, y - 1, z) {
            if state >= 8 {
                self.set_block_meta(x, y - 1, z, id, state as u8);
            } else {
                self.set_block_meta(x, y - 1, z, id, (state + 8) as u8);
            }
        } else if state >= 0 && (state == 0 || self.liquid_blocking(x, y - 1, z)) {
            self.compute_spread(k, mat, x, y, z);
            let mut next = state + step;
            if state >= 8 {
                next = 1;
            }
            if next >= 8 {
                return;
            }
            if self.spread[k][0] {
                self.spread_to(id, mat, x - 1, y, z, next);
            }
            if self.spread[k][1] {
                self.spread_to(id, mat, x + 1, y, z, next);
            }
            if self.spread[k][2] {
                self.spread_to(id, mat, x, y, z - 1, next);
            }
            if self.spread[k][3] {
                self.spread_to(id, mat, x, y, z + 1, next);
            }
        }
    }

    fn spread_to(&mut self, id: u8, mat: Mat, x: i32, y: i32, z: i32, depth: i32) {
        if self.can_spread_to(mat, x, y, z) {
            let there = self.get_block(x, y, z);
            if there > 0 {
                if mat == Mat::Lava {
                    self.fizz();
                } else {
                    self.drop_items(there);
                }
            }
            self.set_block_meta(x, y, z, id, depth as u8);
        }
    }

    fn distance_to_gap(&self, mat: Mat, x: i32, y: i32, z: i32, distance: i32, from_dir: i32) -> i32 {
        let mut best = 1000;
        for dir in 0..4 {
            if (dir == 0 && from_dir == 1) || (dir == 1 && from_dir == 0) || (dir == 2 && from_dir == 3) || (dir == 3 && from_dir == 2) {
                continue;
            }
            let (mut nx, ny, mut nz) = (x, y, z);
            match dir {
                0 => nx -= 1,
                1 => nx += 1,
                2 => nz -= 1,
                _ => nz += 1,
            }
            if !self.liquid_blocking(nx, ny, nz) && (self.get_material(nx, ny, nz) != mat || self.get_meta(nx, ny, nz) != 0) {
                if !self.liquid_blocking(nx, ny - 1, nz) {
                    return distance;
                }
                if distance < 4 {
                    let d = self.distance_to_gap(mat, nx, ny, nz, distance + 1, dir);
                    if d < best {
                        best = d;
                    }
                }
            }
        }
        best
    }

    fn compute_spread(&mut self, k: usize, mat: Mat, x: i32, y: i32, z: i32) {
        let mut dist = [1000; 4];
        for (dir, d) in dist.iter_mut().enumerate() {
            let (mut nx, ny, mut nz) = (x, y, z);
            match dir {
                0 => nx -= 1,
                1 => nx += 1,
                2 => nz -= 1,
                _ => nz += 1,
            }
            if !self.liquid_blocking(nx, ny, nz) && (self.get_material(nx, ny, nz) != mat || self.get_meta(nx, ny, nz) != 0) {
                if !self.liquid_blocking(nx, ny - 1, nz) {
                    *d = 0;
                } else {
                    *d = self.distance_to_gap(mat, nx, ny, nz, 1, dir as i32);
                }
            }
        }
        let mut min = dist[0];
        for &d in &dist[1..] {
            if d < min {
                min = d;
            }
        }
        for (i, &d) in dist.iter().enumerate() {
            self.spread[k][i] = d == min;
        }
    }
}
