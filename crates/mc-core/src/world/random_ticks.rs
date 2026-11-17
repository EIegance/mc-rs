//! Block ticks reached by random ticking (`Block.tick(world, x, y, z, World.random)` - in 1.6.4 the random tick is
//! the same method as the scheduled tick), bug-for-bug: leaves (decay with the block object's persistent
//! `decayRegion`, read even when its area is not loaded), grass and mycelium, plants and crops (survival, growth),
//! farmland, sugar cane, cactus, mushrooms, vines, torches, ice and snow, lit redstone ore; and
//! `World.getRawBrightness` (light with the ambient darkness, neighbour light for slabs, stairs and farmland).

use super::*;

const LOG: i32 = 17;
const LEAVES: i32 = 18;
const DIRT: i32 = 3;
const GRASS: i32 = 2;
const MYCELIUM: i32 = 110;
const FARMLAND: i32 = 60;
const WATER: i32 = 9;
const VINE: i32 = 106;

/// `Facings.X_OFFSET`, `Z_OFFSET`, `FROM_DIR`.
const FX: [i32; 4] = [0, -1, 0, 1];
const FZ: [i32; 4] = [1, 0, -1, 0];
const FROM_DIR: [i32; 6] = [-1, -1, 2, 0, 1, 3];

impl World {
    /// `World.getRawBrightness(x, y, z)` (with neighbour light).
    pub fn get_raw_brightness(&mut self, x: i32, y: i32, z: i32) -> i32 {
        self.raw_brightness(x, y, z, true, false)
    }

    /// `World.getRawBrightness(x, y, z)` with the sky left out: the same lookup (neighbour light for slabs and stairs, the world
    /// border's 15, a missing section) but only the block light counts. For the extension `monster-spawn-max-light`; no vanilla caller.
    pub fn get_raw_block_light(&mut self, x: i32, y: i32, z: i32) -> i32 {
        self.raw_brightness(x, y, z, true, true)
    }

    fn raw_brightness(&mut self, x: i32, mut y: i32, z: i32, neighbor: bool, block_only: bool) -> i32 {
        if !(-30000000..30000000).contains(&x) || !(-30000000..30000000).contains(&z) {
            return 15;
        }
        if neighbor && block::uses_neighbor_light(self.get_block(x, y, z)) {
            let mut v = self.raw_brightness(x, y + 1, z, false, block_only);
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let w = self.raw_brightness(x + dx, y, z + dz, false, block_only);
                if w > v {
                    v = w;
                }
            }
            return v;
        }
        if y < self.bounds.min_y {
            return 0;
        }
        if y >= self.bounds.max_y {
            y = self.bounds.max_y - 1;
        }
        // WorldChunk.getActualLightAt(x, y, z, ambientDarkness)
        let dark = self.ambient_darkness;
        let has_sky = self.has_sky_light;
        if !(0..256).contains(&y) {
            // a band row (WG-D3; the light is WG-D4's band light, `get_light` reads it or its approximation)
            self.band_chunk(x >> 4, z >> 4, y);
            let sky = if has_sky && !block_only { self.get_light(LightType::Sky, x, y, z) } else { 0 };
            return (sky - dark).max(self.get_light(LightType::Block, x, y, z));
        }
        let c = self.chunk_at(x >> 4, z >> 4);
        match &c.sections[(y >> 4) as usize] {
            None => {
                if has_sky && dark < 15 && !block_only {
                    15 - dark
                } else {
                    0
                }
            }
            Some(s) => {
                let sky = if has_sky && !block_only { s.get_sky_light(x & 15, y & 15, z & 15) } else { 0 };
                (sky - dark).max(s.get_block_light(x & 15, y & 15, z & 15))
            }
        }
    }

    /// `World.breakBlock(x, y, z, true)`: the break event (2001, with the block and its metadata), drops, `setBlock(0, 0, 3)`.
    pub(super) fn break_block_with_drops(&mut self, x: i32, y: i32, z: i32) {
        let id = self.get_block(x, y, z);
        if id > 0 {
            let meta = self.get_block_metadata(x, y, z);
            self.do_event(None, 2001, x, y, z, id + (meta << 12));
            self.break_block(x, y, z);
        }
    }

    /// The random-tick part of `tick_block`: true if the block's tick is one of these.
    pub(super) fn random_tick_block(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        match id {
            LEAVES => self.leaves_tick(x, y, z),
            90 => self.portal_tick(x, y, z),
            GRASS | MYCELIUM => self.grass_tick(id, x, y, z),
            // PlantBlock.tick -> canSurviveOrBreak (flowers, tall grass, dead bush, mushrooms have their own)
            31 | 32 | 37 | 38 | 111 => self.plant_survive_or_break(id, x, y, z),
            59 | 141 | 142 => self.crop_tick(id, x, y, z),
            6 => self.sapling_tick(x, y, z),
            104 | 105 => self.stem_tick(id, x, y, z),
            115 => {
                // NetherWartBlock.tick: grows first, then PlantBlock.tick's survival check
                let m = self.get_block_metadata(x, y, z);
                if m < 3 && self.random.next_int_bounded(10) == 0 {
                    self.set_block_metadata(x, y, z, m + 1, 2);
                }
                self.plant_survive_or_break(115, x, y, z);
            }
            FARMLAND => self.farmland_tick(x, y, z),
            83 | 81 => self.cane_or_cactus_tick(id, x, y, z),
            39 | 40 => self.mushroom_tick(id, x, y, z),
            VINE => self.vine_tick(x, y, z),
            127 => {
                // CocoaBlock.tick: breaks off a missing jungle log, else grows with 1/5 (World.random)
                if !self.cocoa_can_survive(x, y, z) {
                    let m = self.get_block_metadata(x, y, z);
                    self.drop_items(x, y, z, 127, m);
                    self.set_block_with_metadata(x, y, z, 0, 0, 2);
                } else if self.random.next_int_bounded(5) == 0 {
                    let m = self.get_block_metadata(x, y, z);
                    let stage = (m & 12) >> 2;
                    if stage < 2 {
                        self.set_block_metadata(x, y, z, (stage + 1) << 2 | (m & 3), 2);
                    }
                }
            }
            50 => {
                // TorchBlock.tick: Block.tick (nothing), then onAdded if the metadata is 0
                if self.get_block_metadata(x, y, z) == 0 {
                    self.torch_on_added(50, x, y, z);
                }
            }
            93 | 94 => self.repeater_tick(id, x, y, z),
            149 | 150 => self.comparator_tick(id, x, y, z),
            23 | 158 => self.dispenser_tick(id, x, y, z),
            // RedstoneTorchBlock.tick (random ticks and scheduled ticks alike)
            75 | 76 => self.rstorch_tick(id, x, y, z),
            79 => {
                // IceBlock.tick: melts in block light above 11 - opacity (3)
                if self.get_light(LightType::Block, x, y, z) > 11 - block::opacity(79) {
                    // the Nether: the ice just goes (World.removeBlock: no drops, no water)
                    if self.yeets_water {
                        self.set_block_with_metadata(x, y, z, 0, 0, 3);
                        return true;
                    }
                    let m = self.get_block_metadata(x, y, z);
                    self.drop_items(x, y, z, 79, m);
                    self.set_block_with_metadata(x, y, z, WATER, 0, 3);
                }
            }
            78 | 80 => {
                if self.get_light(LightType::Block, x, y, z) > 11 {
                    self.break_block(x, y, z);
                }
            }
            74 => {
                self.set_block_with_metadata(x, y, z, 73, 0, 3);
            }
            // DetectorRailBlock.tick: a pressed rail re-checks for minecarts (none exist: released)
            28 => {
                let m = self.get_block_metadata(x, y, z);
                if m & 8 != 0 {
                    self.detector_update_output_state(x, y, z, m);
                }
            }
            // AprilFoolsChestBlock.tick (the locked chest, id 95): World.removeBlock
            95 => {
                self.set_block_with_metadata(x, y, z, 0, 0, 3);
            }
            // no tick of their own (Block.tick): pumpkin, jack o'lantern, cake, carpet
            86 | 91 | 92 | 171 => {}
            // TripwireBlock.tick / AbstractPressurePlateBlock.tick / ButtonBlock.tick: the same `tick` as the scheduled one (these
            // blocks tick randomly; an unpressed one does nothing)
            132 => self.tripwire_tick(x, y, z),
            70 | 72 | 147 | 148 => self.plate_tick(id, x, y, z),
            77 | 143 => self.button_tick(id, x, y, z),
            _ => return false,
        }
        true
    }

    /// `CocoaBlock.canSurvive`: a jungle log (variant 3) on its facing side.
    pub(super) fn cocoa_can_survive(&mut self, x: i32, y: i32, z: i32) -> bool {
        let f = (self.get_block_metadata(x, y, z) & 3) as usize;
        let (tx, tz) = (x + FX[f], z + FZ[f]);
        self.get_block(tx, y, tz) == LOG && self.get_block_metadata(tx, y, tz) & 3 == 3
    }

    /// `PlantBlock.canSurviveOrBreak`: drops and `setBlock(0, flag 2)`.
    fn plant_survive_or_break(&mut self, id: i32, x: i32, y: i32, z: i32) {
        if !crate::block_logic::can_survive(self, id, x, y, z) {
            let m = self.get_block_metadata(x, y, z);
            self.drop_items(x, y, z, id, m);
            self.set_block_with_metadata(x, y, z, 0, 0, 2);
        }
    }

    /// `LeavesBlock.tick`: a leaf flagged for decay (8) and not player-placed (4) looks for a log within 4 blocks
    /// through leaves; the search region is the block object's array, kept between calls.
    ///
    /// SRV-RANDOM-TICK: the vanilla search fills a 9 x 9 x 9 region and spreads the distance from every log, four passes over the
    /// region. Only the centre cell is read afterwards (and, when the 11 x 11 x 11 area is not loaded, the centre cell the last call
    /// left in the array: kept in `decay_center`), and the distance a log reaches the centre by through leaves is symmetric, so the
    /// same answer comes from a search outwards from the centre through leaves that stops at the first log: the same blocks are
    /// read (no side effects), the centre value is the same one (the distance of the nearest log, or -2), the draws are none.
    pub(super) fn leaves_tick(&mut self, x: i32, y: i32, z: i32) {
        let m = self.get_block_metadata(x, y, z);
        if m & 8 == 0 || m & 4 != 0 {
            return;
        }
        if self.is_area_loaded_box(x - 5, y - 5, z - 5, x + 5, y + 5, z + 5) {
            self.decay_center = self.decay_distance(x, y, z);
        }
        if self.decay_center >= 0 {
            self.set_block_metadata(x, y, z, m & -9, 4);
        } else {
            // breakLeaves: dropItems + removeBlock
            self.break_block(x, y, z);
        }
    }

    /// The value the vanilla `decayRegion` holds at the centre after its four passes over the 9 x 9 x 9 blocks round (x, y, z): the
    /// number of steps (1 to 4) from the nearest log through leaves to the centre, 0 for a log, -2 for a leaves block no log reaches,
    /// -1 for any other block. (The vanilla fill gives a log 0, leaves -2, the rest -1; each pass d gives -2 neighbours of a cell of
    /// d - 1 the value d, so the centre, a leaves block, gets the length of the shortest log - leaves - ... - centre path of at most 4.)
    pub(super) fn decay_distance(&mut self, x: i32, y: i32, z: i32) -> i32 {
        match self.get_block(x, y, z) {
            LEAVES => {}
            LOG => return 0,
            _ => return -1,
        }
        // the frontier: the leaves cells at distance d - 1 from the centre ((a, b, c) offsets of -4..=4 packed in a byte each), the
        // ones seen in a 9 x 9 x 9 bit set
        const OFFSETS: [(i32, i32, i32); 6] = [(-1, 0, 0), (1, 0, 0), (0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1)];
        let mut seen = [0u64; 12];
        let cell = |a: i32, b: i32, c: i32| ((a + 4) * 81 + (b + 4) * 9 + c + 4) as usize;
        let mut mark = |i: usize| -> bool {
            let (w, bit) = (i >> 6, 1u64 << (i & 63));
            let was = seen[w] & bit != 0;
            seen[w] |= bit;
            !was
        };
        mark(cell(0, 0, 0));
        let mut frontier = [(0i8, 0i8, 0i8); 40];
        let mut next = [(0i8, 0i8, 0i8); 40];
        let mut n = 1usize;
        for d in 1..=4 {
            let mut nn = 0usize;
            for &(a, b, c) in &frontier[..n] {
                for (da, db, dc) in OFFSETS {
                    let (na, nb, nc) = (a as i32 + da, b as i32 + db, c as i32 + dc);
                    if !mark(cell(na, nb, nc)) {
                        continue;
                    }
                    let id = self.get_block(x + na, y + nb, z + nc);
                    if id == LOG {
                        return d;
                    }
                    if id == LEAVES && d < 4 {
                        next[nn] = (na as i8, nb as i8, nc as i8);
                        nn += 1;
                    }
                }
            }
            frontier = next;
            n = nn;
        }
        -2
    }

    /// `GrassBlock.tick` / `MyceliumBlock.tick`: dies to dirt in the dark under an opaque block, or spreads to
    /// four random dirt blocks nearby in bright light.
    fn grass_tick(&mut self, id: i32, x: i32, y: i32, z: i32) {
        let above = self.get_block(x, y + 1, z);
        if self.get_raw_brightness(x, y + 1, z) < 4 && block::opacity(above) > 2 {
            self.set_block_with_metadata(x, y, z, DIRT, 0, 3);
        } else if self.get_raw_brightness(x, y + 1, z) >= 9 {
            for _ in 0..4 {
                let tx = x + self.random.next_int_bounded(3) - 1;
                let ty = y + self.random.next_int_bounded(5) - 3;
                let tz = z + self.random.next_int_bounded(3) - 1;
                let over = self.get_block(tx, ty + 1, tz);
                // (`bp_coarse_dirt`: grass and mycelium never spread onto coarse dirt, dirt 3:1)
                if self.get_block(tx, ty, tz) == DIRT && !self.is_coarse_dirt(tx, ty, tz) && self.get_raw_brightness(tx, ty + 1, tz) >= 4 && block::opacity(over) <= 2 {
                    self.set_block_with_metadata(tx, ty, tz, id, 0, 3);
                }
            }
        }
    }

    /// `WheatBlock.tick`: `PlantBlock.tick` (survival), then growth by one stage with chance
    /// `1 / (int(25 / growthSpeed) + 1)` in light 9 or more.
    fn crop_tick(&mut self, id: i32, x: i32, y: i32, z: i32) {
        self.plant_survive_or_break(id, x, y, z);
        if self.get_raw_brightness(x, y + 1, z) >= 9 {
            let m = self.get_block_metadata(x, y, z);
            if m < 7 {
                let speed = self.crop_growth_speed(id, x, y, z);
                if self.random.next_int_bounded((25.0f32 / speed) as i32 + 1) == 0 {
                    self.set_block_metadata(x, y, z, m + 1, 2);
                }
            }
        }
    }

    /// `SaplingBlock.tick`: the survival check, then with light >= 9 above, 1/7: `tryGrow` (the first try only sets
    /// the 8 bit, flags 4; the next grows). A sapling that broke goes on as vanilla does: `tryGrow` reads the air's
    /// metadata (0) and writes 8 onto the air with flags 4 (saved in the chunk's metadata), so it never grows.
    fn sapling_tick(&mut self, x: i32, y: i32, z: i32) {
        self.plant_survive_or_break(6, x, y, z);
        if self.get_raw_brightness(x, y + 1, z) >= 9 && self.random.next_int_bounded(7) == 0 {
            let m = self.get_block_metadata(x, y, z);
            if m & 8 == 0 {
                self.set_block_metadata(x, y, z, m | 8, 4);
            } else {
                self.sapling_grow(x, y, z);
            }
        }
    }

    /// `SaplingBlock.grow`: the tree for the sapling type (built with `notifyNeighbors = true`), the sapling (or the
    /// 2x2 of jungle saplings for a giant tree, searched from (0,0) towards -x/-z) removed with flags 4 first and put
    /// back if the tree does not fit.
    pub(crate) fn sapling_grow(&mut self, x: i32, y: i32, z: i32) {
        use crate::tree::{BirchTreeFeature, GiantTreeFeature, LargeOakTreeFeature, SpruceTreeFeature, TreeFeature};
        enum Tree {
            Spruce,
            Birch,
            Giant(GiantTreeFeature),
            Small(TreeFeature),
            BigOak,
        }
        let ty = self.get_block_metadata(x, y, z) & 3;
        let random = self.random.clone();
        let is_jungle = |w: &mut World, a: i32, c: i32| w.get_block(a, y, c) == 6 && w.get_block_metadata(a, y, c) & 3 == 3;
        let (mut dx, mut dz) = (0, 0);
        let mut giant = false;
        let tree = if ty == 1 {
            Tree::Spruce
        } else if ty == 2 {
            Tree::Birch
        } else if ty == 3 {
            let mut found = None;
            'outer: for a in [0, -1] {
                for b in [0, -1] {
                    if is_jungle(self, x + a, z + b)
                        && is_jungle(self, x + a + 1, z + b)
                        && is_jungle(self, x + a, z + b + 1)
                        && is_jungle(self, x + a + 1, z + b + 1)
                    {
                        found = Some((a, b));
                        break 'outer;
                    }
                }
            }
            match found {
                Some((a, b)) => {
                    dx = a;
                    dz = b;
                    giant = true;
                    Tree::Giant(GiantTreeFeature { size: 10 + random.next_int_bounded(20), log_variant: 3, leaves_variant: 3 })
                }
                None => Tree::Small(TreeFeature {
                    base_height: 4 + random.next_int_bounded(7),
                    log_variant: 3,
                    leaves_variant: 3,
                    place_vines: false,
                }),
            }
        } else if random.next_int_bounded(10) == 0 {
            Tree::BigOak
        } else {
            Tree::Small(TreeFeature::oak())
        };
        let (px, pz) = (x + dx, z + dz);
        let cells: &[(i32, i32)] = if giant { &[(0, 0), (1, 0), (0, 1), (1, 1)] } else { &[(0, 0)] };
        for &(a, b) in cells {
            self.set_block_with_metadata(px + a, y, pz + b, 0, 0, 4);
        }
        let was = self.feature_notify;
        self.feature_notify = true;
        let ok = match tree {
            Tree::Spruce => SpruceTreeFeature.place(self, &random, px, y, pz),
            Tree::Birch => BirchTreeFeature.place(self, &random, px, y, pz),
            Tree::Giant(f) => f.place(self, &random, px, y, pz),
            Tree::Small(f) => f.place(self, &random, px, y, pz),
            Tree::BigOak => LargeOakTreeFeature::new().place(self, &random, px, y, pz),
        };
        self.feature_notify = was;
        if !ok {
            for &(a, b) in cells {
                self.set_block_with_metadata(px + a, y, pz + b, 6, ty, 4);
            }
        }
    }

    /// `StemBlock.tick`: the survival check, then with light >= 9 above, `nextInt(25 / growthChance + 1) == 0`: grow,
    /// or when ripe (7) and no fruit beside it, a fruit on a random side over farmland, dirt or grass (flags 3).
    fn stem_tick(&mut self, id: i32, x: i32, y: i32, z: i32) {
        self.plant_survive_or_break(id, x, y, z);
        if self.get_raw_brightness(x, y + 1, z) >= 9 {
            let chance = self.stem_growth_chance(id, x, y, z);
            if self.random.next_int_bounded((25.0f32 / chance) as i32 + 1) == 0 {
                let m = self.get_block_metadata(x, y, z);
                if m < 7 {
                    self.set_block_metadata(x, y, z, m + 1, 2);
                } else {
                    let fruit = if id == 104 { 86 } else { 103 };
                    if self.get_block(x - 1, y, z) == fruit
                        || self.get_block(x + 1, y, z) == fruit
                        || self.get_block(x, y, z - 1) == fruit
                        || self.get_block(x, y, z + 1) == fruit
                    {
                        return;
                    }
                    let side = self.random.next_int_bounded(4);
                    let (mut fx, mut fz) = (x, z);
                    if side == 0 {
                        fx -= 1;
                    }
                    if side == 1 {
                        fx += 1;
                    }
                    if side == 2 {
                        fz -= 1;
                    }
                    if side == 3 {
                        fz += 1;
                    }
                    let below = self.get_block(fx, y - 1, fz);
                    if self.get_block(fx, y, fz) == 0 && (below == FARMLAND || below == 3 || below == GRASS) {
                        self.set_block_with_metadata(fx, y, fz, fruit, 0, 3);
                    }
                }
            }
        }
    }

    /// `StemBlock.getGrowthChance`: 1 plus the farmland around (wet 3, dry 1; a quarter for the 8 neighbours), halved
    /// when stems of this kind are diagonal or in both a row and a column.
    fn stem_growth_chance(&mut self, id: i32, x: i32, y: i32, z: i32) -> f32 {
        let mut chance = 1.0f32;
        let n = self.get_block(x, y, z - 1);
        let s = self.get_block(x, y, z + 1);
        let w = self.get_block(x - 1, y, z);
        let e = self.get_block(x + 1, y, z);
        let nw = self.get_block(x - 1, y, z - 1);
        let ne = self.get_block(x + 1, y, z - 1);
        let se = self.get_block(x + 1, y, z + 1);
        let sw = self.get_block(x - 1, y, z + 1);
        let row = w == id || e == id;
        let col = n == id || s == id;
        let diagonal = nw == id || ne == id || se == id || sw == id;
        for a in x - 1..=x + 1 {
            for b in z - 1..=z + 1 {
                let below = self.get_block(a, y - 1, b);
                let mut f = 0.0f32;
                if below == FARMLAND {
                    f = 1.0;
                    if self.get_block_metadata(a, y - 1, b) > 0 {
                        f = 3.0;
                    }
                }
                if a != x || b != z {
                    f /= 4.0;
                }
                chance += f;
            }
        }
        if diagonal || row && col {
            chance /= 2.0;
        }
        chance
    }

    /// `WheatBlock.getGrowthSpeed`.
    fn crop_growth_speed(&mut self, id: i32, x: i32, y: i32, z: i32) -> f32 {
        let mut speed = 1.0f32;
        let n = self.get_block(x, y, z - 1);
        let s = self.get_block(x, y, z + 1);
        let w = self.get_block(x - 1, y, z);
        let e = self.get_block(x + 1, y, z);
        let nw = self.get_block(x - 1, y, z - 1);
        let ne = self.get_block(x + 1, y, z - 1);
        let se = self.get_block(x + 1, y, z + 1);
        let sw = self.get_block(x - 1, y, z + 1);
        let row = w == id || e == id;
        let col = n == id || s == id;
        let diag = nw == id || ne == id || se == id || sw == id;
        for tx in x - 1..=x + 1 {
            for tz in z - 1..=z + 1 {
                let b = self.get_block(tx, y - 1, tz);
                let mut v = 0.0f32;
                if b == FARMLAND {
                    v = 1.0;
                    if self.get_block_metadata(tx, y - 1, tz) > 0 {
                        v = 3.0;
                    }
                }
                if tx != x || tz != z {
                    v /= 4.0;
                }
                speed += v;
            }
        }
        if diag || row && col {
            speed /= 2.0;
        }
        speed
    }

    /// `FarmlandBlock.tick`: wet (7) near water or in rain, else drying, and dirt again when dry with no crop on it.
    fn farmland_tick(&mut self, x: i32, y: i32, z: i32) {
        let mut near_water = false;
        'w: for tx in x - 4..=x + 4 {
            for ty in y..=y + 1 {
                for tz in z - 4..=z + 4 {
                    if self.get_material(tx, ty, tz) == Material::Water {
                        near_water = true;
                        break 'w;
                    }
                }
            }
        }
        if !near_water && !self.is_raining_at(x, y + 1, z) {
            let m = self.get_block_metadata(x, y, z);
            if m > 0 {
                self.set_block_metadata(x, y, z, m - 1, 2);
            } else {
                let b = self.get_block(x, y + 1, z);
                if !matches!(b, 59 | 105 | 104 | 142 | 141) {
                    self.set_block_with_metadata(x, y, z, DIRT, 0, 3);
                }
            }
        } else {
            self.set_block_metadata(x, y, z, 7, 2);
        }
    }

    /// `SugarCaneBlock.tick` / `CactusBlock.tick`: below three high, the age climbs to 15 and then a new block is
    /// placed on top (the cactus checks the new block at once).
    fn cane_or_cactus_tick(&mut self, id: i32, x: i32, y: i32, z: i32) {
        if !self.is_air(x, y + 1, z) {
            return;
        }
        let mut h = 1;
        while self.get_block(x, y - h, z) == id {
            h += 1;
        }
        if h < 3 {
            let m = self.get_block_metadata(x, y, z);
            if m == 15 {
                self.set_block_with_metadata(x, y + 1, z, id, 0, 3);
                self.set_block_metadata(x, y, z, 0, 4);
                if id == 81 {
                    self.cactus_neighbor_changed(x, y + 1, z);
                }
            } else {
                self.set_block_metadata(x, y, z, m + 1, 4);
            }
        }
    }

    /// `CactusBlock.neighborChanged`: `world.breakBlock(x, y, z, true)` when it cannot stay.
    pub(super) fn cactus_neighbor_changed(&mut self, x: i32, y: i32, z: i32) {
        if !crate::block_logic::can_survive(self, 81, x, y, z) {
            self.break_block_with_drops(x, y, z);
        }
    }

    /// `MushroomPlantBlock.tick`: with 1/25, unless five of its kind are within 4 (y +-1), it hops around up to
    /// four times and spreads where it can survive.
    fn mushroom_tick(&mut self, id: i32, mut x: i32, mut y: i32, mut z: i32) {
        if self.random.next_int_bounded(25) != 0 {
            return;
        }
        let mut left = 5;
        for tx in x - 4..=x + 4 {
            for tz in z - 4..=z + 4 {
                for ty in y - 1..=y + 1 {
                    if self.get_block(tx, ty, tz) == id {
                        left -= 1;
                        if left <= 0 {
                            return;
                        }
                    }
                }
            }
        }
        let mut nx = x + self.random.next_int_bounded(3) - 1;
        let mut ny = y + self.random.next_int_bounded(2) - self.random.next_int_bounded(2);
        let mut nz = z + self.random.next_int_bounded(3) - 1;
        for _ in 0..4 {
            if self.is_air(nx, ny, nz) && crate::block_logic::can_survive(self, id, nx, ny, nz) {
                x = nx;
                y = ny;
                z = nz;
            }
            nx = x + self.random.next_int_bounded(3) - 1;
            ny = y + self.random.next_int_bounded(2) - self.random.next_int_bounded(2);
            nz = z + self.random.next_int_bounded(3) - 1;
        }
        if self.is_air(nx, ny, nz) && crate::block_logic::can_survive(self, id, nx, ny, nz) {
            self.set_block_with_metadata(nx, ny, nz, id, 0, 2);
        }
    }

    fn vine_grows_on(&mut self, x: i32, y: i32, z: i32) -> bool {
        let b = self.get_block(x, y, z);
        if b == 0 {
            return false;
        }
        let p = block::by_id(b).expect("registered");
        p.is_cube && p.material.props().blocks_movement
    }

    /// `VineBlock.tick` (all draws from `World.random`): with 1/4, unless more than four vines are within 4 blocks,
    /// it grows up, sideways (around corners) or down.
    fn vine_tick(&mut self, x: i32, y: i32, z: i32) {
        if self.random.next_int_bounded(4) != 0 {
            return;
        }
        let mut left = 5;
        let mut crowded = false;
        'c: for tx in x - 4..=x + 4 {
            for tz in z - 4..=z + 4 {
                for ty in y - 1..=y + 1 {
                    if self.get_block(tx, ty, tz) == VINE {
                        left -= 1;
                        if left <= 0 {
                            crowded = true;
                            break 'c;
                        }
                    }
                }
            }
        }
        let m = self.get_block_metadata(x, y, z);
        let dir = self.random.next_int_bounded(6);
        let f = FROM_DIR[dir as usize];
        if dir == 1 && y < self.bounds.max_y - 1 && self.is_air(x, y + 1, z) {
            if crowded {
                return;
            }
            let mut bits = self.random.next_int_bounded(16) & m;
            if bits > 0 {
                for i in 0..=3 {
                    if !self.vine_grows_on(x + FX[i], y + 1, z + FZ[i]) {
                        bits &= !(1 << i);
                    }
                }
                if bits > 0 {
                    self.set_block_with_metadata(x, y + 1, z, VINE, bits, 2);
                }
            }
        } else if (2..=5).contains(&dir) && m & (1 << f) == 0 {
            if crowded {
                return;
            }
            let fu = f as usize;
            let b = self.get_block(x + FX[fu], y, z + FZ[fu]);
            if b == 0 || block::by_id(b).is_none() {
                let a = ((f + 1) & 3) as usize;
                let c = ((f + 3) & 3) as usize;
                if m & (1 << a) != 0 && self.vine_grows_on(x + FX[fu] + FX[a], y, z + FZ[fu] + FZ[a]) {
                    self.set_block_with_metadata(x + FX[fu], y, z + FZ[fu], VINE, 1 << a, 2);
                } else if m & (1 << c) != 0 && self.vine_grows_on(x + FX[fu] + FX[c], y, z + FZ[fu] + FZ[c]) {
                    self.set_block_with_metadata(x + FX[fu], y, z + FZ[fu], VINE, 1 << c, 2);
                } else if m & (1 << a) != 0 && self.is_air(x + FX[fu] + FX[a], y, z + FZ[fu] + FZ[a]) && self.vine_grows_on(x + FX[a], y, z + FZ[a]) {
                    self.set_block_with_metadata(x + FX[fu] + FX[a], y, z + FZ[fu] + FZ[a], VINE, 1 << ((f + 2) & 3), 2);
                } else if m & (1 << c) != 0 && self.is_air(x + FX[fu] + FX[c], y, z + FZ[fu] + FZ[c]) && self.vine_grows_on(x + FX[c], y, z + FZ[c]) {
                    self.set_block_with_metadata(x + FX[fu] + FX[c], y, z + FZ[fu] + FZ[c], VINE, 1 << ((f + 2) & 3), 2);
                } else if self.vine_grows_on(x + FX[fu], y + 1, z + FZ[fu]) {
                    self.set_block_with_metadata(x + FX[fu], y, z + FZ[fu], VINE, 0, 2);
                }
            } else {
                let p = block::by_id(b).expect("registered");
                if p.material.props().solid_blocking && p.is_cube {
                    self.set_block_metadata(x, y, z, m | 1 << f, 2);
                }
            }
        } else if y > self.bounds.min_y + 1 {
            let below = self.get_block(x, y - 1, z);
            if below == 0 {
                let bits = self.random.next_int_bounded(16) & m;
                if bits > 0 {
                    self.set_block_with_metadata(x, y - 1, z, VINE, bits, 2);
                }
            } else if below == VINE {
                let bits = self.random.next_int_bounded(16) & m;
                let bm = self.get_block_metadata(x, y - 1, z);
                if bm != (bm | bits) {
                    self.set_block_metadata(x, y - 1, z, bm | bits, 2);
                }
            }
        }
    }
}
