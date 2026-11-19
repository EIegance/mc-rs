//! `PortalBlock` (the Nether portal, block 90), bug-for-bug: `create` (the check of an obsidian frame around a 2 x 3
//! opening and its filling with portal blocks, called by fire's `onAdded`), `neighborChanged` (the portal breaks when
//! its frame does) and `tick` (the random tick: in the overworld a zombie pigman appears with chance
//! `difficulty / 2000`; that spawn is not ported).

use super::*;

pub(crate) const NETHER_PORTAL: i32 = 90;
const OBSIDIAN: i32 = 49;
const FIRE: i32 = 51;

/// An entity the `PortalForcer` places (`findNetherPortal(entity, ...)` / `generateNetherPortal(entity)`): a player, a mob or an
/// item - its box and motion, and `setPositionAndAngles`.
pub trait PortalSubject {
    fn base_mut(&mut self) -> &mut crate::entity::EntityBase;
    fn pitch(&self) -> f32;
    /// `Entity.setPositionAndAngles(x, y, z, yaw, pitch)`.
    fn place(&mut self, x: f64, y: f64, z: f64, yaw: f32, pitch: f32);
}

impl PortalSubject for crate::entity::PlayerEntity {
    fn base_mut(&mut self) -> &mut crate::entity::EntityBase {
        &mut self.base
    }
    fn pitch(&self) -> f32 {
        self.living.pitch
    }
    fn place(&mut self, x: f64, y: f64, z: f64, yaw: f32, pitch: f32) {
        World::set_position_and_angles(&mut self.base, &mut self.living, x, y, z, yaw, pitch);
    }
}

impl PortalSubject for crate::entity::PathMob {
    fn base_mut(&mut self) -> &mut crate::entity::EntityBase {
        &mut self.base
    }
    fn pitch(&self) -> f32 {
        self.living.pitch
    }
    fn place(&mut self, x: f64, y: f64, z: f64, yaw: f32, pitch: f32) {
        World::set_position_and_angles(&mut self.base, &mut self.living, x, y, z, yaw, pitch);
    }
}

impl PortalSubject for crate::entity::ItemEntity {
    fn base_mut(&mut self) -> &mut crate::entity::EntityBase {
        &mut self.base
    }
    fn pitch(&self) -> f32 {
        0.0
    }
    fn place(&mut self, x: f64, y: f64, z: f64, yaw: f32, _pitch: f32) {
        let y = y + self.base.eye_height as f64;
        self.base.yaw = yaw;
        self.base.set_position(x, y, z);
    }
}

impl PortalSubject for crate::entity::Entity {
    fn base_mut(&mut self) -> &mut crate::entity::EntityBase {
        crate::entity::Entity::base_mut(self)
    }
    fn pitch(&self) -> f32 {
        crate::entity::Entity::pitch(self)
    }
    fn place(&mut self, x: f64, y: f64, z: f64, yaw: f32, pitch: f32) {
        self.place_at(x, y, z, yaw, pitch);
    }
}

/// `PortalForcer.PortalPos`: a portal found, remembered with the world time it was last used.
#[derive(Clone, Debug)]
pub struct PortalPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub last_use: i64,
}

/// `PortalForcer`'s state: its own Random (seeded with the world seed), the cache of portals found by the column
/// (`ChunkPos.toLong` of the entity's block x, z) and the keys in insertion order.
#[derive(Clone, Debug)]
pub struct PortalForcer {
    pub(crate) random: JavaRandom,
    /// The overworld's forcer is made before its world knows its seed (`PortalForcer(world)` is `new Random(world.getSeed())`): the first use
    /// seeds it from the chunk source's seed.
    pub(crate) seed_pending: bool,
    pub(crate) cache: HashMap<i64, PortalPos>,
    pub(crate) cache_keys: Vec<i64>,
}

impl PortalForcer {
    pub fn new(seed: i64) -> Self {
        Self { random: JavaRandom::new(seed), seed_pending: false, cache: HashMap::new(), cache_keys: Vec::new() }
    }

    /// A forcer whose Random takes the world's seed when it is first needed (see `seed_pending`).
    pub fn with_world_seed() -> Self {
        Self { seed_pending: true, ..Self::new(0) }
    }

    /// The cache in insertion order: (key, x, y, z, last use) - a view for the differential tests.
    pub fn cache_snapshot(&self) -> Vec<(i64, i32, i32, i32, i64)> {
        self.cache_keys.iter().map(|k| self.cache.get(k).map_or((*k, 0, 0, 0, -1), |p| (*k, p.x, p.y, p.z, p.last_use))).collect()
    }
}

impl World {
    /// `PortalBlock.create(world, x, y, z)`: true when the portal blocks were placed (flags 2, no neighbour updates).
    pub(super) fn portal_create(&mut self, mut x: i32, y: i32, mut z: i32) -> bool {
        // DEEP-NO-PORTALS: no portal is lit below y 0 (flint and steel, fire on obsidian: both end here)
        if self.deep_rules.no_portals && y < 0 {
            return false;
        }
        let (mut dx, mut dz) = (0, 0);
        if self.get_block(x - 1, y, z) == OBSIDIAN || self.get_block(x + 1, y, z) == OBSIDIAN {
            dx = 1;
        }
        if self.get_block(x, y, z - 1) == OBSIDIAN || self.get_block(x, y, z + 1) == OBSIDIAN {
            dz = 1;
        }
        if dx == dz {
            return false;
        }
        if self.get_block(x - dx, y, z - dz) == 0 {
            x -= dx;
            z -= dz;
        }
        for i in -1..=2 {
            for j in -1..=3 {
                let edge = i == -1 || i == 2 || j == -1 || j == 3;
                if (i != -1 && i != 2) || (j != -1 && j != 3) {
                    let b = self.get_block(x + dx * i, y + j, z + dz * i);
                    if edge {
                        if b != OBSIDIAN {
                            return false;
                        }
                    } else if b != 0 && b != FIRE {
                        return false;
                    }
                }
            }
        }
        for i in 0..2 {
            for j in 0..3 {
                self.set_block_with_metadata(x + dx * i, y + j, z + dz * i, NETHER_PORTAL, 0, 2);
            }
        }
        true
    }

    /// `PortalBlock.neighborChanged`: a portal block with no obsidian under its column, a column that is not three
    /// high under obsidian, or no portal block (and obsidian) along the plane's axis is removed (`removeBlock`).
    pub(super) fn portal_neighbor_changed(&mut self, x: i32, y: i32, z: i32) {
        let (mut a, mut b) = (0, 1);
        if self.get_block(x - 1, y, z) == NETHER_PORTAL || self.get_block(x + 1, y, z) == NETHER_PORTAL {
            a = 1;
            b = 0;
        }
        let mut bottom = y;
        while self.get_block(x, bottom - 1, z) == NETHER_PORTAL {
            bottom -= 1;
        }
        if self.get_block(x, bottom - 1, z) != OBSIDIAN {
            self.set_block_with_metadata(x, y, z, 0, 0, 3);
            return;
        }
        let mut n = 1;
        while n < 4 && self.get_block(x, bottom + n, z) == NETHER_PORTAL {
            n += 1;
        }
        if n == 3 && self.get_block(x, bottom + n, z) == OBSIDIAN {
            let along_x = self.get_block(x - 1, y, z) == NETHER_PORTAL || self.get_block(x + 1, y, z) == NETHER_PORTAL;
            let along_z = self.get_block(x, y, z - 1) == NETHER_PORTAL || self.get_block(x, y, z + 1) == NETHER_PORTAL;
            // (both axes: removed; else removed unless obsidian on one side and a portal block on the other)
            if (along_x && along_z)
                || ((self.get_block(x + a, y, z + b) != OBSIDIAN || self.get_block(x - a, y, z - b) != NETHER_PORTAL)
                    && (self.get_block(x - a, y, z - b) != OBSIDIAN || self.get_block(x + a, y, z + b) != NETHER_PORTAL))
            {
                self.set_block_with_metadata(x, y, z, 0, 0, 3);
            }
        } else {
            self.set_block_with_metadata(x, y, z, 0, 0, 3);
        }
    }

    /// `PortalForcer.tick(time)` (from `ServerWorld.tick`): every 100 ticks the cached portals unused for 600 are forgotten.
    pub(super) fn portal_forcer_tick(&mut self) {
        let time = self.time;
        if time % 100 == 0 {
            let limit = time - 600;
            let f = &mut self.portal_forcer;
            let mut i = 0;
            while i < f.cache_keys.len() {
                let k = f.cache_keys[i];
                let stale = f.cache.get(&k).is_none_or(|p| p.last_use < limit);
                if stale {
                    f.cache_keys.remove(i);
                    f.cache.remove(&k);
                } else {
                    i += 1;
                }
            }
        }
    }

    /// The lowest row the portal forcer looks at and builds in: the world's bottom, or y 0 with DEEP-NO-PORTALS (a portal below y 0 is never found,
    /// picked or made; a portal that stands there keeps working for whoever walks into it).
    fn portal_floor(&self) -> i32 {
        if self.deep_rules.no_portals {
            self.bounds.min_y.max(0)
        } else {
            self.bounds.min_y
        }
    }

    /// `World.getDimensionHeight()`: 128 without sky, else 256.
    fn dimension_height(&self) -> i32 {
        if self.has_sky_light {
            self.bounds.max_y
        } else {
            128
        }
    }

    /// `PortalForcer.onDimensionChanged(entity, x, y, z, yaw)` for a player that arrived in this world (not the End):
    /// the nearest portal within 128 blocks takes it, else one is built (and found) at the nearest fitting place.
    pub fn portal_on_dimension_changed<S: PortalSubject>(&mut self, p: &mut S, x: f64, y: f64, z: f64, yaw: f32) {
        if self.dimension == 1 {
            // PortalForcer.onDimensionChanged in the End: a 5 x 5 platform of obsidian one below the feet, air three high above
            // it, the entity placed on it (motion zero)
            let (bx, by, bz) = {
                let b = p.base_mut();
                (crate::math_helper::floor_d(b.x), crate::math_helper::floor_d(b.y) - 1, crate::math_helper::floor_d(b.z))
            };
            for i in -2..=2 {
                for j in -2..=2 {
                    for k in -1..3 {
                        self.set_block_with_metadata(bx + j, by + k, bz - i, if k < 0 { 49 } else { 0 }, 0, 3);
                    }
                }
            }
            let (yaw, pitch) = (p.base_mut().yaw, 0.0f32);
            p.place(bx as f64, by as f64, bz as f64, yaw, pitch);
            let b = p.base_mut();
            b.velocity_x = 0.0;
            b.velocity_y = 0.0;
            b.velocity_z = 0.0;
            return;
        }
        if !self.portal_find(p, x, y, z, yaw) {
            self.portal_generate(p);
            self.portal_find(p, x, y, z, yaw);
        }
    }

    /// `PortalForcer.findNetherPortal(entity, x, y, z, yaw)`.
    pub fn portal_find<S: PortalSubject>(&mut self, p: &mut S, _x: f64, _y: f64, _z: f64, yaw: f32) -> bool {
        const X_OFFSET: [i32; 4] = [0, -1, 0, 1];
        const Z_OFFSET: [i32; 4] = [1, 0, -1, 0];
        const OPPOSITE: [usize; 4] = [2, 3, 0, 1];
        const CLOCKWISE: [usize; 4] = [1, 2, 3, 0];
        const ANTICLOCKWISE: [usize; 4] = [3, 0, 1, 2];
        let range = 128;
        let mut best = -1.0f64;
        let (mut bx, mut by, mut bz) = (0, 0, 0);
        let (ex, ey, ez) = {
            let b = p.base_mut();
            (b.x, b.y, b.z)
        };
        let cx = crate::math_helper::floor_d(ex);
        let cz = crate::math_helper::floor_d(ez);
        let key = chunk_pos_to_long(cx, cz);
        let floor = self.portal_floor();
        if floor > self.bounds.min_y && self.portal_forcer.cache.get(&key).is_some_and(|p| p.y < floor) {
            // (a cached Deep portal is never taken)
            self.portal_forcer.cache.remove(&key);
            self.portal_forcer.cache_keys.retain(|k| *k != key);
        }
        let mut uncached = true;
        if let Some(pos) = self.portal_forcer.cache.get(&key).cloned() {
            self.portal_log.push("cached");
            best = 0.0;
            bx = pos.x;
            by = pos.y;
            bz = pos.z;
            let now = self.time;
            self.portal_forcer.cache.get_mut(&key).unwrap().last_use = now;
            uncached = false;
        } else {
            let height = self.dimension_height();
            for x in cx - range..=cx + range {
                let dx = x as f64 + 0.5 - ex;
                for z in cz - range..=cz + range {
                    let dz = z as f64 + 0.5 - ez;
                    let mut y = height - 1;
                    while y >= floor {
                        if self.get_block(x, y, z) == NETHER_PORTAL {
                            while self.get_block(x, y - 1, z) == NETHER_PORTAL {
                                y -= 1;
                            }
                            let dy = y as f64 + 0.5 - ey;
                            let d = dx * dx + dy * dy + dz * dz;
                            if best < 0.0 || d < best {
                                best = d;
                                bx = x;
                                by = y;
                                bz = z;
                            }
                        }
                        y -= 1;
                    }
                }
            }
        }
        if best < 0.0 {
            return false;
        }
        if uncached {
            self.portal_log.push("found");
        }
        let (mut ix, iy, mut iz) = (bx, by, bz);
        if uncached {
            let now = self.time;
            self.portal_forcer.cache.insert(key, PortalPos { x: ix, y: iy, z: iz, last_use: now });
            self.portal_forcer.cache_keys.push(key);
        }
        let mut fx = ix as f64 + 0.5;
        let fy = iy as f64 + 0.5;
        let mut fz = iz as f64 + 0.5;
        let mut dir: i32 = -1;
        if self.get_block(ix - 1, iy, iz) == NETHER_PORTAL {
            dir = 2;
        }
        if self.get_block(ix + 1, iy, iz) == NETHER_PORTAL {
            dir = 0;
        }
        if self.get_block(ix, iy, iz - 1) == NETHER_PORTAL {
            dir = 3;
        }
        if self.get_block(ix, iy, iz + 1) == NETHER_PORTAL {
            dir = 1;
        }
        let last = p.base_mut().facing as usize;
        if dir > -1 {
            let mut d = dir as usize;
            let mut a = ANTICLOCKWISE[d];
            let mut ox = X_OFFSET[d];
            let mut oz = Z_OFFSET[d];
            let mut ax = X_OFFSET[a];
            let mut az = Z_OFFSET[a];
            let mut b1 = !self.is_air(ix + ox + ax, iy, iz + oz + az) || !self.is_air(ix + ox + ax, iy + 1, iz + oz + az);
            let mut b2 = !self.is_air(ix + ox, iy, iz + oz) || !self.is_air(ix + ox, iy + 1, iz + oz);
            if b1 && b2 {
                d = OPPOSITE[d];
                a = OPPOSITE[a];
                ox = X_OFFSET[d];
                oz = Z_OFFSET[d];
                ax = X_OFFSET[a];
                az = Z_OFFSET[a];
                ix -= ax;
                fx -= ax as f64;
                iz -= az;
                fz -= az as f64;
                b1 = !self.is_air(ix + ox + ax, iy, iz + oz + az) || !self.is_air(ix + ox + ax, iy + 1, iz + oz + az);
                b2 = !self.is_air(ix + ox, iy, iz + oz) || !self.is_air(ix + ox, iy + 1, iz + oz);
            }
            let mut f1 = 0.5f32;
            let mut f2 = 0.5f32;
            if !b1 && b2 {
                f1 = 1.0;
            } else if b1 && !b2 {
                f1 = 0.0;
            } else if b1 && b2 {
                f2 = 0.0;
            }
            // (double + float * int ...: the float products widen to double when added)
            fx += (ax as f32 * f1 + f2 * ox as f32) as f64;
            fz += (az as f32 * f1 + f2 * oz as f32) as f64;
            let (mut m0, mut m1, mut m2, mut m3) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            if d == last {
                m0 = 1.0;
                m1 = 1.0;
            } else if d == OPPOSITE[last] {
                m0 = -1.0;
                m1 = -1.0;
            } else if d == CLOCKWISE[last] {
                m2 = 1.0;
                m3 = -1.0;
            } else {
                m2 = -1.0;
                m3 = 1.0;
            }
            let b = p.base_mut();
            let vx = b.velocity_x;
            let vz = b.velocity_z;
            b.velocity_x = vx * m0 as f64 + vz * m3 as f64;
            b.velocity_z = vx * m2 as f64 + vz * m1 as f64;
            b.yaw = yaw - (last as i32 * 90) as f32 + (d as i32 * 90) as f32;
        } else {
            let b = p.base_mut();
            b.velocity_x = 0.0;
            b.velocity_y = 0.0;
            b.velocity_z = 0.0;
        }
        let (yaw, pitch) = (p.base_mut().yaw, p.pitch());
        p.place(fx, fy, fz, yaw, pitch);
        true
    }

    /// `PortalForcer.generateNetherPortal(entity)`: looks within 16 blocks for the nearest floor with room for a portal
    /// (two orientations, the three cells deep), else for room for one facing a single way, else makes a platform at
    /// the entity's column (y 70 to 118); then builds the frame with its portal blocks and updates the neighbours.
    pub fn portal_generate<S: PortalSubject>(&mut self, p: &mut S) -> bool {
        let range = 16;
        let mut best = -1.0f64;
        let (ex, ey, ez) = {
            let b = p.base_mut();
            (b.x, b.y, b.z)
        };
        let ix = crate::math_helper::floor_d(ex);
        let iy = crate::math_helper::floor_d(ey);
        let iz = crate::math_helper::floor_d(ez);
        let (mut bx, mut by, mut bz) = (ix, iy, iz);
        let mut bdir = 0;
        if self.portal_forcer.seed_pending {
            self.portal_forcer.seed_pending = false;
            let seed = self.source.as_ref().map_or(0, |src| src.seed);
            self.portal_forcer.random = JavaRandom::new(seed);
        }
        let start = self.portal_forcer.random.next_int_bounded(4);
        let height = self.dimension_height();
        let floor = self.portal_floor();
        for x in ix - range..=ix + range {
            let dx = x as f64 + 0.5 - ex;
            for z in iz - range..=iz + range {
                let dz = z as f64 + 0.5 - ez;
                let mut y = height - 1;
                'column: while y >= floor {
                    if self.is_air(x, y, z) {
                        while y > floor && self.is_air(x, y - 1, z) {
                            y -= 1;
                        }
                        for o in start..start + 4 {
                            let mut a = o % 2;
                            let mut b = 1 - a;
                            if o % 4 >= 2 {
                                a = -a;
                                b = -b;
                            }
                            for i in 0..3 {
                                for j in 0..4 {
                                    for k in -1..4 {
                                        let px = x + (j - 1) * a + i * b;
                                        let py = y + k;
                                        let pz = z + (j - 1) * b - i * a;
                                        if k < 0 && !self.get_material(px, py, pz).props().solid || k >= 0 && !self.is_air(px, py, pz) {
                                            y -= 1;
                                            continue 'column;
                                        }
                                    }
                                }
                            }
                            let dy = y as f64 + 0.5 - ey;
                            let d = dx * dx + dy * dy + dz * dz;
                            if best < 0.0 || d < best {
                                best = d;
                                bx = x;
                                by = y;
                                bz = z;
                                bdir = o % 4;
                            }
                        }
                    }
                    y -= 1;
                }
            }
        }
        let mut narrow = false;
        if best < 0.0 {
            narrow = true;
            for x in ix - range..=ix + range {
                let dx = x as f64 + 0.5 - ex;
                for z in iz - range..=iz + range {
                    let dz = z as f64 + 0.5 - ez;
                    let mut y = height - 1;
                    'column2: while y >= floor {
                        if self.is_air(x, y, z) {
                            while y > floor && self.is_air(x, y - 1, z) {
                                y -= 1;
                            }
                            for o in start..start + 2 {
                                let a = o % 2;
                                let b = 1 - a;
                                for j in 0..4 {
                                    for k in -1..4 {
                                        let px = x + (j - 1) * a;
                                        let py = y + k;
                                        let pz = z + (j - 1) * b;
                                        if k < 0 && !self.get_material(px, py, pz).props().solid || k >= 0 && !self.is_air(px, py, pz) {
                                            y -= 1;
                                            continue 'column2;
                                        }
                                    }
                                }
                                let dy = y as f64 + 0.5 - ey;
                                let d = dx * dx + dy * dy + dz * dz;
                                if best < 0.0 || d < best {
                                    best = d;
                                    bx = x;
                                    by = y;
                                    bz = z;
                                    bdir = o % 2;
                                }
                            }
                        }
                        y -= 1;
                    }
                }
            }
        }
        self.portal_log.push(if best >= 0.0 && bdir >= 0 && !narrow { "built" } else if best >= 0.0 { "built-narrow" } else { "built-platform" });
        let dir = bdir;
        let (fx, mut fy, fz) = (bx, by, bz);
        let mut a = dir % 2;
        let mut b = 1 - a;
        if dir % 4 >= 2 {
            a = -a;
            b = -b;
        }
        if best < 0.0 {
            if by < 70 {
                by = 70;
            }
            if by > height - 10 {
                by = height - 10;
            }
            fy = by;
            for i in -1..=1 {
                for j in 1..3 {
                    for k in -1..3 {
                        let px = fx + (j - 1) * a + i * b;
                        let py = fy + k;
                        let pz = fz + (j - 1) * b - i * a;
                        let id = if k < 0 { OBSIDIAN } else { 0 };
                        self.set_block_with_metadata(px, py, pz, id, 0, 3);
                    }
                }
            }
        }
        for _ in 0..4 {
            for j in 0..4 {
                for k in -1..4 {
                    let px = fx + (j - 1) * a;
                    let py = fy + k;
                    let pz = fz + (j - 1) * b;
                    let frame = j == 0 || j == 3 || k == -1 || k == 3;
                    self.set_block_with_metadata(px, py, pz, if frame { OBSIDIAN } else { NETHER_PORTAL }, 0, 2);
                }
            }
            for j in 0..4 {
                for k in -1..4 {
                    let px = fx + (j - 1) * a;
                    let py = fy + k;
                    let pz = fz + (j - 1) * b;
                    let id = self.get_block(px, py, pz);
                    self.update_neighbors(px, py, pz, id);
                }
            }
        }
        true
    }

    /// `SpawnEggItem.spawnEntity(world, 57, x, y, z)` then `portalCooldown = getPortalCooldown()` (a portal's pigman): the mob
    /// is constructed, placed with a `World.random` yaw (`wrapDegrees(nextFloat() * 360)`; head and body follow it),
    /// initialized, added, and says something.
    fn portal_spawn_pigman(&mut self, x: f64, y: f64, z: f64) {
        let mut m = self.new_animal(crate::entity::MobKind::ZombiePigman, x, y, z);
        let yaw = crate::math_helper::wrap_degrees_f(self.random.next_float() * 360.0f32);
        Self::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
        m.living.head_yaw = m.base.yaw;
        m.living.body_yaw = m.base.yaw;
        self.initialize_mob(&mut m);
        m.base.portal_cooldown = m.base.portal_cooldown_len();
        // playAmbientSound: its pitch from the mob's own Random
        let pitch = Self::living_sound_pitch(&mut m.living);
        let base = m.base.clone();
        self.add_entity(crate::entity::Entity::PathMob(Box::new(m)));
        self.living_sound(&base, "mob.zombiepig.zpig", 1.0f32, pitch);
    }

    /// `PortalBlock.tick(world, x, y, z, random)` (`World.random`): in a natural dimension (the overworld) a random
    /// draw below the difficulty spawns a zombie pigman on the surface below (not ported).
    pub(super) fn portal_tick(&mut self, x: i32, y: i32, z: i32) {
        let natural = self.dimension == 0;
        if natural && self.random.next_int_bounded(2000) < self.difficulty {
            let mut yy = y;
            while !self.has_solid_top(x, yy, z) && yy > self.bounds.min_y {
                yy -= 1;
            }
            if yy > self.bounds.min_y && !self.is_solid_block(x, yy + 1, z) {
                self.portal_spawn_pigman(x as f64 + 0.5, yy as f64 + 1.1, z as f64 + 0.5);
            }
        }
    }
}
