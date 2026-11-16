//! Neighbour updates (`World.updateNeighbors` -> `Block.neighborChanged`), block ticks run immediately
//! (`ServerWorld.scheduleTick` with `doTicksImmediately`), and the liquids: `LiquidBlock` (`onAdded`,
//! `neighborChanged`, `checkBlockCollisions`), `LiquidSourceBlock.neighborChanged` (back to flowing) and
//! `FlowingLiquidBlock` (`onAdded`, `tick` with `getSpread` / `getDistanceToGap`), bug-for-bug.
//!
//! **`World.random`** ([`World::random`]) is drawn as vanilla draws it: `fizz` (the sound's pitch: two
//! `nextFloat`), `dropItems` of blocks washed away (`World::drop_items`), and block ticks (flowing lava's delay,
//! still lava's fire spreading).
//! **Entities are not modelled:** `dropItems` spawns item entities only (masked in the oracle, D25).

// Branches are kept in the original's form (e.g. `canSpreadTo`'s two `false` arms).
#![allow(clippy::if_same_then_else)]

use super::*;

const COBBLESTONE: i32 = 4;
const STONE: i32 = 1;
const OBSIDIAN: i32 = 49;

/// Blocks whose `neighborChanged` is `Block`'s no-op: every class in the chain up to `Block` was checked (the
/// list is generated from the block table's class names and the reference sources).
const NEIGHBOR_NOOP: [i32; 86] = [
    1, 2, 3, 4, 5, 7, 14, 15, 16, 17, 18, 19, 20, 21, 22, 24, 30, 35, 41, 42, 43, 44, 45, 47, 48, 49, 52, 53, 56, 57,
    58, 61, 62, 67, 73, 74, 79, 80, 82, 84, 85, 86, 87, 88, 89, 91, 95, 97, 98, 99, 100, 101, 102, 103, 108, 109, 110,
    112, 113, 114, 116, 117, 118, 119, 120, 121, 125, 126, 128, 129, 130, 133, 134, 135, 136, 138, 139, 144, 152, 153,
    155, 156, 159, 170, 172, 173,
];

/// WG-PERF-1: `ids.contains(&id)` for an id list below 256 as a bitmap (the list scan was up to 86 compares for every
/// liquid or plant neighbour).
const fn id_bits(ids: &[i32]) -> [u64; 4] {
    let mut m = [0u64; 4];
    let mut i = 0;
    while i < ids.len() {
        m[(ids[i] >> 6) as usize] |= 1u64 << (ids[i] & 63);
        i += 1;
    }
    m
}
static NEIGHBOR_NOOP_BITS: [u64; 4] = id_bits(&NEIGHBOR_NOOP);

#[inline(always)]
fn in_bits(m: &[u64; 4], id: i32) -> bool {
    (id as u32) < 256 && m[(id >> 6) as usize] >> (id & 63) & 1 != 0
}

/// `PlantBlock` subclasses whose `canSurvive` is ported (`block_logic::can_survive`): `neighborChanged` ->
/// `canSurviveOrBreak`.
const PLANTS: [i32; 15] = [6, 31, 32, 37, 38, 39, 40, 111, 59, 141, 142, 104, 105, 115, 204];

/// Index of a liquid's shared block object state (water 0, lava 1).
fn liquid_index(material: Material) -> usize {
    if material == Material::Lava { 1 } else { 0 }
}

/// WG-PERF-1: what one `getSpread` computation has read so far. `getDistanceToGap` visits the same cells again and again
/// (up to 120 recursive calls, 3 reads each, in a box of 11 x 11 columns); the world does not change while it runs, so
/// each cell is read once and remembered. A column of the box (offsets -5..=5 from the liquid in x and z) holds three
/// two-bit answers (0 unknown, 1 no, 2 yes): `liquid_blocking` in the layer of the liquid (bits 0-1), the test that the
/// cell can take the liquid (`material != liquid || metadata != 0`, bits 2-3) and `liquid_blocking` one layer below
/// (bits 4-5). Only used when every chunk of the box is loaded (a read of a missing chunk loads it, which is a change).
struct GapCache {
    x: i32,
    y: i32,
    z: i32,
    cells: [u8; 121],
}

impl GapCache {
    fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z, cells: [0; 121] }
    }

    /// The column of the offset (dx, dz), both in -5..=5.
    #[inline(always)]
    fn index(dx: i32, dz: i32) -> usize {
        debug_assert!((-5..=5).contains(&dx) && (-5..=5).contains(&dz));
        ((dz + 5) * 11 + dx + 5) as usize
    }
}

impl World {
    /// `World.updateNeighbors(x, y, z, block)`: `neighborChanged` at x-1, x+1, y-1, y+1, z-1, z+1. Note vanilla
    /// passes the *old* block id when called from `setBlockWithMetadata` (flag 1).
    pub fn update_neighbors(&mut self, x: i32, y: i32, z: i32, block: i32) {
        self.neighbor_changed(x - 1, y, z, block);
        self.neighbor_changed(x + 1, y, z, block);
        self.neighbor_changed(x, y - 1, z, block);
        self.neighbor_changed(x, y + 1, z, block);
        self.neighbor_changed(x, y, z - 1, block);
        self.neighbor_changed(x, y, z + 1, block);
    }

    /// `World.neighborChanged(x, y, z, neighborBlock)` -> `Block.BY_ID[getBlock(x, y, z)].neighborChanged`.
    pub fn neighbor_changed(&mut self, x: i32, y: i32, z: i32, _neighbor: i32) {
        // (`World.neighborChanged`: `if (!this.isMultiplayer)` - a client's world never runs a block's neighbour update)
        if self.quiet_neighbors || self.is_multiplayer {
            return;
        }
        let id = self.get_block(x, y, z);
        if block::by_id(id).is_none() {
            return; // air or an unregistered id: BY_ID is null
        }
        // (F6: the simulated older build has no code for the ids of its table; a placeholder does nothing on a neighbour update)
        if id > block::MAX_VANILLA_BLOCK_ID && crate::fallback::lacks_block(id) {
            return;
        }
        // `bp_sponge` (`SpongeBlock.neighborChanged`): water that flows against a sponge is soaked up
        if id == 19 && self.backports.is(mc_backports::Feature::Sponge) {
            self.sponge_try_absorb(x, y, z);
            return;
        }
        // the VOX bell (playtest 1115 V1): a hanging one that lost its support drops
        if id == crate::bp_ext::vox_blocks::BELL {
            self.bell_neighbor_changed(x, y, z);
            return;
        }
        if in_bits(&NEIGHBOR_NOOP_BITS, id) {
            return;
        }
        match id {
            8 | 10 => self.liquid_check_collisions(x, y, z, id),
            9 | 11 => {
                self.liquid_check_collisions(x, y, z, id);
                if self.get_block(x, y, z) == id {
                    // LiquidSourceBlock.convertToFlowing
                    let meta = self.get_block_metadata(x, y, z);
                    self.set_block_with_metadata(x, y, z, id - 1, meta, 2);
                    let rate = self.liquid_tick_rate(id);
                    self.schedule_tick(x, y, z, id - 1, rate, 0);
                }
            }
            // SnowLayerBlock.neighborChanged -> canBePlacedOrBreak: dropItems (entities), removeBlock
            78 => {
                if !crate::block_logic::can_be_placed(self, 78, x, y, z) {
                    self.break_block(x, y, z);
                }
            }
            // VineBlock.neighborChanged: without connections, dropItems (entities) + removeBlock
            106 => {
                if !self.vine_has_connections(x, y, z) {
                    self.break_block(x, y, z);
                }
            }
            50 => self.torch_neighbor_changed(x, y, z),
            75 | 76 => self.rstorch_neighbor_changed(id, x, y, z),
            55 => self.wire_neighbor_changed(x, y, z),
            132 => self.tripwire_neighbor_changed(x, y, z),
            131 => self.hook_neighbor_changed(x, y, z, _neighbor),
            29 | 33 => self.piston_check_extended(x, y, z),
            34 => self.piston_head_neighbor_changed(x, y, z, _neighbor),
            36 => self.moving_block_neighbor_changed(x, y, z),
            93 | 94 => self.repeater_neighbor_changed(x, y, z, id),
            149 | 150 => self.comparator_neighbor_changed(id, x, y, z),
            154 => self.hopper_update_enabled(x, y, z),
            69 => self.lever_neighbor_changed(x, y, z),
            70 | 72 | 147 | 148 => self.plate_neighbor_changed(x, y, z),
            140 => self.flower_pot_neighbor_changed(x, y, z),
            // FenceGateBlock.neighborChanged: with a signal (or a signal source changing next to it) it opens / closes
            107 => {
                let m = self.get_block_metadata(x, y, z);
                let powered = self.has_neighbor_signal(x, y, z);
                if powered || _neighbor > 0 && block::by_id(_neighbor).is_some_and(|b| b.is_signal_source) {
                    if powered && m & 4 == 0 {
                        self.set_block_metadata(x, y, z, m | 4, 2);
                        self.do_event(None, 1003, x, y, z, 0);
                    } else if !powered && m & 4 != 0 {
                        self.set_block_metadata(x, y, z, m & -5, 2);
                        self.do_event(None, 1003, x, y, z, 0);
                    }
                }
            }
            // CakeBlock.neighborChanged: removeBlock (no drops: base count 0) when the block below is not solid
            92 => {
                if !self.get_material(x, y - 1, z).props().solid {
                    self.set_block_with_metadata(x, y, z, 0, 0, 3);
                }
            }
            // RedstoneLampBlock.neighborChanged
            123 | 124 => self.lamp_update(id, x, y, z),
            25 => self.note_neighbor_changed(x, y, z),
            77 | 143 => self.button_neighbor_changed(x, y, z),
            96 => self.trapdoor_neighbor_changed(x, y, z, _neighbor),
            // DaylightDetectorBlock.neighborChanged: nothing
            151 | 205 => {}
            // stained glass and its panes (`bp_ext::blocks`): `Block`'s no-op, like glass; the observer's (203) too (it watches shape changes, not neighbour updates)
            200..=203 => {}
            // CUSTOM-ART's Easel and Disc Lathe: `Block`'s no-op
            crate::custom_art::EASEL | crate::custom_art::DISC_LATHE => {}
            // SPAWN-SONAR: a redstone rising edge pings
            crate::sonar::SONAR => self.sonar_neighbor_changed(x, y, z),
            // CarpetBlock.neighborChanged -> tryBreak: drops and removeBlock over air
            171 => {
                if self.get_block(x, y - 1, z) == 0 {
                    self.break_block(x, y, z);
                }
            }
            64 | 71 => self.door_neighbor_changed(x, y, z, id, _neighbor),
            65 => self.ladder_neighbor_changed(x, y, z),
            60 => self.farmland_neighbor_changed(x, y, z),
            81 => self.cactus_neighbor_changed(x, y, z),
            // CocoaBlock.neighborChanged: drops and setBlock(0, flag 2) without its jungle log
            127 => {
                if !self.cocoa_can_survive(x, y, z) {
                    let m = self.get_block_metadata(x, y, z);
                    self.drop_items(x, y, z, 127, m);
                    self.set_block_with_metadata(x, y, z, 0, 0, 2);
                }
            }
            // SugarCaneBlock.neighborChanged -> checkCanStay: drops + setBlock(0) when it cannot stay
            83 => {
                if !crate::block_logic::can_survive(self, 83, x, y, z) {
                    self.break_block(x, y, z);
                }
            }
            51 => self.fire_neighbor_changed(x, y, z),
            90 => self.portal_neighbor_changed(x, y, z),
            63 | 68 => self.sign_neighbor_changed(x, y, z, id),
            23 | 158 => self.dispenser_neighbor_changed(x, y, z, id),
            46 => self.tnt_check(x, y, z),
            66 | 27 | 28 | 157 => self.rail_neighbor_changed(x, y, z, _neighbor),
            // ChestBlock.neighborChanged: getBlockEntity (creates a missing one) + clearBlockCache
            54 | 146 => {
                self.get_block_entity(x, y, z);
                self.chest_neighbor_changed(x, y, z);
            }
            // FallingBlock.neighborChanged: scheduleTick(getTickRate() = 2)
            12 | 13 | 145 => self.schedule_tick(x, y, z, id, 2, 0),
            // DragonEggBlock.neighborChanged: scheduleTick(getTickRate() = 5)
            122 => self.schedule_tick(x, y, z, id, 5, 0),
            // PlantBlock.neighborChanged -> canSurviveOrBreak: dropItems (entities), setBlock(0, flag 2)
            _ if PLANTS.contains(&id) => {
                if !crate::block_logic::can_survive(self, id, x, y, z) {
                    let meta = self.get_block_metadata(x, y, z);
                    self.drop_items(x, y, z, id, meta);
                    self.set_block_with_metadata(x, y, z, 0, 0, 2);
                }
            }
            26 => self.bed_neighbor_changed(x, y, z),
            137 => self.command_block_neighbor_changed(x, y, z),
            // a block of ours without an arm above: `Block`'s no-op
            other if block::is_extension_block(other) => {}
            other => panic!("neighborChanged of block {other} not ported yet"),
        }
    }

    /// `VineBlock.canGrowOn(block)`: a cube whose material blocks movement.
    fn vine_can_grow_on(id: i32) -> bool {
        if id == 0 {
            return false;
        }
        let p = block::by_id(id).expect("registered");
        p.is_cube && p.material.props().blocks_movement
    }

    /// `VineBlock.hasConnections`: drops the sides (bits of S, W, N, E) with nothing to cling to and no vine above
    /// carrying that side (`setBlockMetadata`, flag 2); false when no side is left and the block above is no support.
    fn vine_has_connections(&mut self, x: i32, y: i32, z: i32) -> bool {
        const FX: [i32; 4] = [0, -1, 0, 1];
        const FZ: [i32; 4] = [1, 0, -1, 0];
        let meta = self.get_block_metadata(x, y, z);
        let mut left = meta;
        if left > 0 {
            for f in 0..4 {
                let bit = 1 << f;
                if (meta & bit) != 0
                    && !Self::vine_can_grow_on(self.get_block(x + FX[f], y, z + FZ[f]))
                    && (self.get_block(x, y + 1, z) != 106 || (self.get_block_metadata(x, y + 1, z) & bit) == 0)
                {
                    left &= !bit;
                }
            }
        }
        if left == 0 && !Self::vine_can_grow_on(self.get_block(x, y + 1, z)) {
            return false;
        }
        if left != meta {
            self.set_block_metadata(x, y, z, left, 2);
        }
        true
    }

    /// `LiquidBlock.getTickRate`: water 5, lava 30 (10 without sky).
    fn liquid_tick_rate(&self, id: i32) -> i32 {
        match block::by_id(id).expect("registered").material {
            Material::Water => 5,
            Material::Lava => {
                if !self.has_sky_light {
                    10
                } else {
                    30
                }
            }
            _ => 0,
        }
    }

    /// `LiquidBlock.onAdded` (`checkBlockCollisions`), plus `FlowingLiquidBlock.onAdded`'s tick.
    pub(super) fn liquid_on_added(&mut self, x: i32, y: i32, z: i32, id: i32) {
        self.liquid_check_collisions(x, y, z, id);
        if (id == 8 || id == 10) && self.get_block(x, y, z) == id {
            let rate = self.liquid_tick_rate(id);
            self.schedule_tick(x, y, z, id, rate, 0);
        }
    }

    /// `LiquidBlock.checkBlockCollisions`: lava with water at z-1, z+1, x-1, x+1 or y+1 hardens - metadata 0 to
    /// obsidian, 1..4 to cobblestone (both via `setBlock`, flag 3), other metadata unchanged - and fizzes.
    fn liquid_check_collisions(&mut self, x: i32, y: i32, z: i32, id: i32) {
        if self.get_block(x, y, z) != id {
            return;
        }
        if block::by_id(id).expect("registered").material != Material::Lava {
            return;
        }
        let mut water = false;
        if water || self.get_material(x, y, z - 1) == Material::Water {
            water = true;
        }
        if water || self.get_material(x, y, z + 1) == Material::Water {
            water = true;
        }
        if water || self.get_material(x - 1, y, z) == Material::Water {
            water = true;
        }
        if water || self.get_material(x + 1, y, z) == Material::Water {
            water = true;
        }
        if water || self.get_material(x, y + 1, z) == Material::Water {
            water = true;
        }
        if water {
            let meta = self.get_block_metadata(x, y, z);
            if meta == 0 {
                self.set_block_with_metadata(x, y, z, OBSIDIAN, 0, 3);
            } else if meta <= 4 {
                self.set_block_with_metadata(x, y, z, COBBLESTONE, 0, 3);
            }
            self.fizz(x, y, z);
        }
    }

    /// `LiquidBlock.fizz`: the sound's pitch draws `World.random` twice (`random.fizz` at the block's centre, volume 0.5,
    /// to the players in range); the 8 particles' positions draw `Math.random()` twice each (D73).
    pub(super) fn fizz(&mut self, x: i32, y: i32, z: i32) {
        let pitch = 2.6f32 + (self.random.next_float() - self.random.next_float()) * 0.8f32;
        self.entity_notify(EntityEvent::Sound {
            name: "random.fizz",
            x: (x as f32 + 0.5f32) as f64,
            y: (y as f32 + 0.5f32) as f64,
            z: (z as f32 + 0.5f32) as f64,
            volume: 0.5f32,
            pitch,
            except: None,
        });
        for _ in 0..16 {
            self.math_random.next_double();
        }
    }

    /// `Block.BY_ID[id].tick(world, x, y, z, random)`. `random` is the caller's `Random`, or `None` for
    /// `World.random` (immediate ticks).
    ///
    /// The `match` on the id stands for vanilla's virtual call. Mod blocks (planned, item 3) are dispatched in the last
    /// arm, before the "not ported" panic, so the vanilla arms stay as they are; a mod block's default tick is
    /// `Block.tick`, which does nothing.
    pub fn tick_block(&mut self, id: i32, x: i32, y: i32, z: i32, random: Option<&JavaRandom>) {
        match id {
            8 | 10 => self.flowing_liquid_tick(id, x, y, z, random),
            // LiquidSourceBlock.tick: nothing for water
            9 => {}
            12 | 13 | 145 => self.falling_block_try_fall(id, x, y, z),
            122 => self.dragon_egg_try_fall(x, y, z),
            11 => self.lava_source_tick(x, y, z, random),
            131 => self.hook_tick(x, y, z),
            132 => self.tripwire_tick(x, y, z),
            70 | 72 | 147 | 148 => self.plate_tick(id, x, y, z),
            77 | 143 => self.button_tick(id, x, y, z),
            // DaylightDetectorBlock.tick: nothing
            151 | 205 => {}
            // `bp_observer`: the observer's pulse (on after two ticks, off after two more)
            203 => self.observer_tick(x, y, z),
            137 => self.command_block_tick(x, y, z),
            // RedstoneLampBlock.tick: a lit lamp without a signal goes out (flags 2)
            124 => {
                if !self.has_neighbor_signal(x, y, z) {
                    self.set_block_with_metadata(x, y, z, 123, 0, 2);
                }
            }
            51 => {
                assert!(random.is_none(), "fire ticked with a feature's Random");
                self.fire_tick(x, y, z)
            }
            other => {
                if !self.random_tick_block(other, x, y, z) && !block::is_extension_block(other) {
                    panic!("tick of block {other} not ported yet");
                }
            }
        }
    }

    /// `RedstoneLampBlock.onAdded` / `neighborChanged`: a lit lamp without a signal schedules its tick (4); an unlit one
    /// with a signal lights (flags 2).
    pub(super) fn lamp_update(&mut self, id: i32, x: i32, y: i32, z: i32) {
        let powered = self.has_neighbor_signal(x, y, z);
        if id == 124 && !powered {
            self.schedule_tick(x, y, z, id, 4, 0);
        } else if id == 123 && powered {
            self.set_block_with_metadata(x, y, z, 124, 0, 2);
        }
    }

    /// `FallingBlock.tick` -> `tryFall`: with `fallImmediately` (set during population) or the 65x65x65 area not
    /// loaded, the block is removed and re-placed (`setBlock`, flag 3) on the first non-fall-through block below,
    /// unless that is at y 0. Otherwise a falling-block entity is spawned (recorded in
    /// [`World::spawned_falling_blocks`]); the block itself stays.
    fn falling_block_try_fall(&mut self, id: i32, x: i32, mut y: i32, z: i32) {
        if self.falling_can_fall_through(x, y - 1, z) && y >= self.bounds.min_y {
            let r = 32;
            if self.fall_immediately || !self.is_area_loaded_box(x - r, y - r, z - r, x + r, y + r, z + r) {
                self.set_block_with_metadata(x, y, z, 0, 0, 3); // removeBlock
                while self.falling_can_fall_through(x, y - 1, z) && y > self.bounds.min_y {
                    y -= 1;
                }
                if y > self.bounds.min_y {
                    self.set_block_with_metadata(x, y, z, id, 0, 3); // setBlock
                }
            } else {
                // new FallingBlockEntity(world, x + 0.5F, y + 0.5F, z + 0.5F, id, metadata) + addEntity: the block
                // stays until the entity's first tick
                let meta = self.get_block_metadata(x, y, z);
                self.spawned_falling_blocks.push((x, y, z, id, meta));
                let mut e = crate::entity::FallingBlockEntity::new(
                    (x as f32 + 0.5f32) as f64,
                    (y as f32 + 0.5f32) as f64,
                    (z as f32 + 0.5f32) as f64,
                    id,
                    meta,
                );
                e.random = JavaRandom::new(self.entity_randoms);
                // AnvilBlock.beforeStartFalling: setHurtingEntities(true)
                if id == 145 {
                    e.hurting_entities = true;
                }
                self.add_entity(crate::entity::Entity::FallingBlock(e));
            }
        }
    }

    /// `FallingBlock.canFallThrough`: air, fire, water or lava.
    pub(super) fn falling_can_fall_through(&mut self, x: i32, y: i32, z: i32) -> bool {
        let id = self.get_block(x, y, z);
        if id == 0 || id == 51 {
            return true;
        }
        let m = block::by_id(id).expect("registered").material;
        m == Material::Water || m == Material::Lava
    }

    /// `LiquidBlock.getLiquidState`: the metadata if the material is this liquid's, else -1.
    fn liquid_state(&mut self, material: Material, x: i32, y: i32, z: i32) -> i32 {
        if self.get_material(x, y, z) == material {
            self.get_block_metadata(x, y, z)
        } else {
            -1
        }
    }

    /// `FlowingLiquidBlock.getLowestDepth` (counts sources in `adjacentSources`).
    fn liquid_lowest_depth(&mut self, material: Material, x: i32, y: i32, z: i32, depth: i32) -> i32 {
        let mut state = self.liquid_state(material, x, y, z);
        if state < 0 {
            return depth;
        }
        if state == 0 {
            self.liquid_adjacent_sources[liquid_index(material)] += 1;
        }
        if state >= 8 {
            state = 0;
        }
        if depth >= 0 && state >= depth { depth } else { state }
    }

    /// `FlowingLiquidBlock.isLiquidBlocking`: doors, signs, ladders, sugar cane, portals, or a material that blocks
    /// movement.
    fn liquid_blocking(&mut self, x: i32, y: i32, z: i32) -> bool {
        let id = self.get_block(x, y, z);
        if id == 64 || id == 71 || id == 63 || id == 65 || id == 83 {
            return true;
        }
        if id == 0 {
            return false;
        }
        let m = block::by_id(id).expect("registered").material;
        if m == Material::Portal { true } else { m.props().blocks_movement }
    }

    /// `isLiquidBlocking` of the column at offset (dx, dz) from the liquid, in its layer (`below` 0) or one below (1), through
    /// the cache.
    #[inline(always)]
    fn gap_blocking(&mut self, c: &mut GapCache, dx: i32, dz: i32, below: i32) -> bool {
        let i = GapCache::index(dx, dz);
        let shift = below * 4;
        let v = c.cells[i] >> shift & 3;
        if v != 0 {
            return v == 2;
        }
        let r = self.liquid_blocking(c.x + dx, c.y - below, c.z + dz);
        c.cells[i] |= (1 + r as u8) << shift;
        r
    }

    /// `getMaterial(x, y, z) != material || getBlockMetadata(x, y, z) != 0` in the liquid's layer, through the cache.
    #[inline(always)]
    fn gap_open(&mut self, c: &mut GapCache, material: Material, dx: i32, dz: i32) -> bool {
        let i = GapCache::index(dx, dz);
        let v = c.cells[i] >> 2 & 3;
        if v != 0 {
            return v == 2;
        }
        let (x, y, z) = (c.x + dx, c.y, c.z + dz);
        let r = self.get_material(x, y, z) != material || self.get_block_metadata(x, y, z) != 0;
        c.cells[i] |= (1 + r as u8) << 2;
        r
    }

    /// [`World::liquid_distance_to_gap`] over the cache, in offsets from the liquid (the box was loaded when the cache was
    /// made, so every read is a pure read).
    fn liquid_gap_cached(&mut self, c: &mut GapCache, material: Material, dx: i32, dz: i32, distance: i32, from: i32) -> i32 {
        let mut best = 1000;
        for d in 0..4 {
            if (d != 0 || from != 1) && (d != 1 || from != 0) && (d != 2 || from != 3) && (d != 3 || from != 2) {
                let (mut nx, mut nz) = (dx, dz);
                if d == 0 {
                    nx -= 1;
                }
                if d == 1 {
                    nx += 1;
                }
                if d == 2 {
                    nz -= 1;
                }
                if d == 3 {
                    nz += 1;
                }
                if !self.gap_blocking(c, nx, nz, 0) && self.gap_open(c, material, nx, nz) {
                    if !self.gap_blocking(c, nx, nz, 1) {
                        return distance;
                    }
                    if distance < 4 {
                        let r = self.liquid_gap_cached(c, material, nx, nz, distance + 1, d);
                        if r < best {
                            best = r;
                        }
                    }
                }
            }
        }
        best
    }

    /// Whether every chunk of the 11 x 11 columns around a liquid is in memory (the cache's condition).
    fn gap_area_loaded(&self, x: i32, z: i32) -> bool {
        for cx in (x - 5) >> 4..=(x + 5) >> 4 {
            for cz in (z - 5) >> 4..=(z + 5) >> 4 {
                if !self.chunks.contains_key(&(cx, cz)) {
                    return false;
                }
            }
        }
        true
    }

    /// `FlowingLiquidBlock.canSpreadTo`.
    fn liquid_can_spread_to(&mut self, material: Material, x: i32, y: i32, z: i32) -> bool {
        let m = self.get_material(x, y, z);
        if m == material {
            false
        } else if m == Material::Lava {
            false
        } else {
            !self.liquid_blocking(x, y, z)
        }
    }

    /// `FlowingLiquidBlock.spreadTo`: a replaced block drops its items (water) or fizzes (lava); then
    /// `setBlockWithMetadata(id, depth, 3)`.
    fn liquid_spread_to(&mut self, id: i32, x: i32, y: i32, z: i32, depth: i32) {
        let material = block::by_id(id).expect("registered").material;
        if self.liquid_can_spread_to(material, x, y, z) {
            let old = self.get_block(x, y, z);
            if old > 0 {
                if material == Material::Lava {
                    self.fizz(x, y, z);
                } else {
                    let meta = self.get_block_metadata(x, y, z);
                    self.drop_items(x, y, z, old, meta);
                }
            }
            self.set_block_with_metadata(x, y, z, id, depth, 3);
        }
    }

    /// `LiquidSourceBlock.tick` (still lava): up to two steps up and around looking for air next to something
    /// flammable to set on fire; with no step, three tries at a flammable block's top.
    fn lava_source_tick(&mut self, mut x: i32, mut y: i32, mut z: i32, random: Option<&JavaRandom>) {
        assert!(random.is_none(), "still lava ticked with a feature's Random");
        let flammable = |w: &mut World, x: i32, y: i32, z: i32| w.get_material(x, y, z).props().flammable;
        let n = self.random.next_int_bounded(3);
        for _ in 0..n {
            x += self.random.next_int_bounded(3) - 1;
            y += 1;
            z += self.random.next_int_bounded(3) - 1;
            let b = self.get_block(x, y, z);
            if b == 0 {
                if flammable(self, x - 1, y, z)
                    || flammable(self, x + 1, y, z)
                    || flammable(self, x, y, z - 1)
                    || flammable(self, x, y, z + 1)
                    || flammable(self, x, y - 1, z)
                    || flammable(self, x, y + 1, z)
                {
                    self.set_block_with_metadata(x, y, z, 51, 0, 3); // setBlock(FIRE)
                    return;
                }
            } else if block::by_id(b).expect("registered").material.props().blocks_movement {
                return;
            }
        }
        if n == 0 {
            let (x0, z0) = (x, z);
            for _ in 0..3 {
                x = x0 + self.random.next_int_bounded(3) - 1;
                z = z0 + self.random.next_int_bounded(3) - 1;
                if self.is_air(x, y + 1, z) && flammable(self, x, y, z) {
                    self.set_block_with_metadata(x, y + 1, z, 51, 0, 3);
                }
            }
        }
    }

    /// `FlowingLiquidBlock.getDistanceToGap`.
    fn liquid_distance_to_gap(&mut self, material: Material, x: i32, y: i32, z: i32, distance: i32, from: i32) -> i32 {
        let mut best = 1000;
        for d in 0..4 {
            if (d != 0 || from != 1) && (d != 1 || from != 0) && (d != 2 || from != 3) && (d != 3 || from != 2) {
                let (mut nx, ny, mut nz) = (x, y, z);
                if d == 0 {
                    nx -= 1;
                }
                if d == 1 {
                    nx += 1;
                }
                if d == 2 {
                    nz -= 1;
                }
                if d == 3 {
                    nz += 1;
                }
                if !self.liquid_blocking(nx, ny, nz)
                    && (self.get_material(nx, ny, nz) != material || self.get_block_metadata(nx, ny, nz) != 0)
                {
                    if !self.liquid_blocking(nx, ny - 1, nz) {
                        return distance;
                    }
                    if distance < 4 {
                        let r = self.liquid_distance_to_gap(material, nx, ny, nz, distance + 1, d);
                        if r < best {
                            best = r;
                        }
                    }
                }
            }
        }
        best
    }

    /// `FlowingLiquidBlock.getSpread`: fills the block object's shared `distanceToGap` / `spread` arrays (vanilla
    /// returns the `spread` field itself, so a recursive tick of the same liquid overwrites what the caller reads).
    fn liquid_get_spread(&mut self, material: Material, x: i32, y: i32, z: i32) {
        self.liquid_get_spread_with(material, x, y, z, true);
    }

    /// WG-PERF-1: `getSpread` of water or lava at a cell, read through the cell cache or not (the test compares both);
    /// returns the shared `distanceToGap` and `spread` arrays it filled.
    #[doc(hidden)]
    pub fn liquid_spread_probe(&mut self, lava: bool, x: i32, y: i32, z: i32, allow_cache: bool) -> ([i32; 4], [bool; 4]) {
        let material = if lava { Material::Lava } else { Material::Water };
        self.liquid_get_spread_with(material, x, y, z, allow_cache);
        let k = liquid_index(material);
        (self.liquid_distance[k], self.liquid_spread[k])
    }

    fn liquid_get_spread_with(&mut self, material: Material, x: i32, y: i32, z: i32, allow_cache: bool) {
        let k = liquid_index(material);
        let cached = allow_cache && self.gap_area_loaded(x, z);
        let mut cache = GapCache::new(x, y, z);
        for d in 0..4 {
            self.liquid_distance[k][d] = 1000;
            let (mut nx, ny, mut nz) = (x, y, z);
            if d == 0 {
                nx -= 1;
            }
            if d == 1 {
                nx += 1;
            }
            if d == 2 {
                nz -= 1;
            }
            if d == 3 {
                nz += 1;
            }
            if cached {
                let (dx, dz) = (nx - x, nz - z);
                if !self.gap_blocking(&mut cache, dx, dz, 0) && self.gap_open(&mut cache, material, dx, dz) {
                    if self.gap_blocking(&mut cache, dx, dz, 1) {
                        self.liquid_distance[k][d] = self.liquid_gap_cached(&mut cache, material, dx, dz, 1, d as i32);
                    } else {
                        self.liquid_distance[k][d] = 0;
                    }
                }
            } else if !self.liquid_blocking(nx, ny, nz)
                && (self.get_material(nx, ny, nz) != material || self.get_block_metadata(nx, ny, nz) != 0)
            {
                if self.liquid_blocking(nx, ny - 1, nz) {
                    self.liquid_distance[k][d] = self.liquid_distance_to_gap(material, nx, ny, nz, 1, d as i32);
                } else {
                    self.liquid_distance[k][d] = 0;
                }
            }
        }
        let mut min = self.liquid_distance[k][0];
        for d in 1..4 {
            if self.liquid_distance[k][d] < min {
                min = self.liquid_distance[k][d];
            }
        }
        for d in 0..4 {
            self.liquid_spread[k][d] = self.liquid_distance[k][d] == min;
        }
    }

    /// `FlowingLiquidBlock.tick`.
    fn flowing_liquid_tick(&mut self, id: i32, x: i32, y: i32, z: i32, random: Option<&JavaRandom>) {
        let material = block::by_id(id).expect("registered").material;
        let k = liquid_index(material);
        let mut state = self.liquid_state(material, x, y, z);
        let mut step = 1;
        if material == Material::Lava && !self.yeets_water {
            step = 2;
        }
        let convert = true;
        let mut rate = self.liquid_tick_rate(id);
        if state > 0 {
            let mut lowest = -100;
            self.liquid_adjacent_sources[k] = 0;
            lowest = self.liquid_lowest_depth(material, x - 1, y, z, lowest);
            lowest = self.liquid_lowest_depth(material, x + 1, y, z, lowest);
            lowest = self.liquid_lowest_depth(material, x, y, z - 1, lowest);
            lowest = self.liquid_lowest_depth(material, x, y, z + 1, lowest);
            let mut new = lowest + step;
            if new >= 8 || lowest < 0 {
                new = -1;
            }
            if self.liquid_state(material, x, y + 1, z) >= 0 {
                let above = self.liquid_state(material, x, y + 1, z);
                if above >= 8 {
                    new = above;
                } else {
                    new = above + 8;
                }
            }
            if self.liquid_adjacent_sources[k] >= 2 && material == Material::Water {
                if self.get_material(x, y - 1, z).props().solid {
                    new = 0;
                } else if self.get_material(x, y - 1, z) == material && self.get_block_metadata(x, y - 1, z) == 0 {
                    new = 0;
                }
            }
            if material == Material::Lava && state < 8 && new < 8 && new > state {
                let draw = match random {
                    Some(r) => r.next_int_bounded(4),
                    None => self.random.next_int_bounded(4),
                };
                if draw != 0 {
                    rate *= 4;
                }
            }
            if new == state {
                if convert {
                    self.liquid_convert_to_source(id, x, y, z);
                }
            } else {
                state = new;
                if state < 0 {
                    self.set_block_with_metadata(x, y, z, 0, 0, 3); // removeBlock
                } else {
                    self.set_block_metadata(x, y, z, state, 2);
                    self.schedule_tick(x, y, z, id, rate, 0);
                    self.update_neighbors(x, y, z, id);
                }
            }
        } else {
            self.liquid_convert_to_source(id, x, y, z);
        }
        if self.liquid_can_spread_to(material, x, y - 1, z) {
            if material == Material::Lava && self.get_material(x, y - 1, z) == Material::Water {
                self.set_block_with_metadata(x, y - 1, z, STONE, 0, 3);
                self.fizz(x, y - 1, z);
                return;
            }
            if state >= 8 {
                self.liquid_spread_to(id, x, y - 1, z, state);
            } else {
                self.liquid_spread_to(id, x, y - 1, z, state + 8);
            }
        } else if state >= 0 && (state == 0 || self.liquid_blocking(x, y - 1, z)) {
            self.liquid_get_spread(material, x, y, z);
            let mut depth = state + step;
            if state >= 8 {
                depth = 1;
            }
            if depth >= 8 {
                return;
            }
            // each read sees the shared array as left by any recursive tick of the same liquid (vanilla)
            if self.liquid_spread[k][0] {
                self.liquid_spread_to(id, x - 1, y, z, depth);
            }
            if self.liquid_spread[k][1] {
                self.liquid_spread_to(id, x + 1, y, z, depth);
            }
            if self.liquid_spread[k][2] {
                self.liquid_spread_to(id, x, y, z - 1, depth);
            }
            if self.liquid_spread[k][3] {
                self.liquid_spread_to(id, x, y, z + 1, depth);
            }
        }
    }

    /// `FlowingLiquidBlock.convertToSource`: the still block (id + 1) with the same metadata, flag 2.
    fn liquid_convert_to_source(&mut self, id: i32, x: i32, y: i32, z: i32) {
        let meta = self.get_block_metadata(x, y, z);
        self.set_block_with_metadata(x, y, z, id + 1, meta, 2);
    }
}

#[cfg(test)]
mod wg_perf1_tests {
    use super::*;

    /// The bitmap answers like `contains` on the no-op list, for every id.
    #[test]
    fn neighbor_noop_bitmap_equals_the_list() {
        for id in 0..4096 {
            assert_eq!(in_bits(&NEIGHBOR_NOOP_BITS, id), NEIGHBOR_NOOP.contains(&id), "neighbour no-op {id}");
        }
    }
}
