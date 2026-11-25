//! `FireBlock`, bug-for-bug: `onAdded` (the tick delay draws `World.random`), `neighborChanged`, and `tick`
//! (ageing, burning neighbours by their burn chance, spreading into air next to flammable blocks with the age-scaled
//! chance; rain, humidity and difficulty included). Vanilla's typo is kept: one rain check of the spread uses the
//! fire's z instead of the target's. TNT reached by fire is primed (D52). A fire on obsidian completing a nether
//! portal frame makes the portal (portal.rs). The `doFireTick` gamerule and the difficulty are the defaults (on, 1).

use super::*;

pub(crate) const FIRE: i32 = 51;
const NETHERRACK: i32 = 87;
const TNT: i32 = 46;
const OBSIDIAN: i32 = 49;

/// `FireBlock.init()`: (block, flammability, burn chance).
const FLAMMABLE: [(i32, i32, i32); 17] = [
    (5, 5, 20),
    (125, 5, 20),
    (126, 5, 20),
    (85, 5, 20),
    (53, 5, 20),
    (135, 5, 20),
    (134, 5, 20),
    (136, 5, 20),
    (17, 5, 5),
    (18, 30, 60),
    (47, 30, 20),
    (46, 15, 100),
    (31, 60, 100),
    (35, 30, 60),
    (106, 15, 100),
    (173, 5, 5),
    (170, 60, 20),
];

/// `flammability[id]` (0..255; vanilla's arrays have 256 entries).
fn flammability(id: i32) -> i32 {
    FLAMMABLE.iter().find(|e| e.0 == id).map_or(0, |e| e.1)
}

/// `burnChance[id]`.
fn burn_chance(id: i32) -> i32 {
    FLAMMABLE.iter().find(|e| e.0 == id).map_or(0, |e| e.2)
}

impl World {
    fn fire_is_flammable(&mut self, x: i32, y: i32, z: i32) -> bool {
        flammability(self.get_block(x, y, z)) > 0
    }

    /// `hasFlammableNeighbor`: x+1, x-1, y-1, y+1, z-1, z+1.
    pub(super) fn fire_has_flammable_neighbor(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.fire_is_flammable(x + 1, y, z)
            || self.fire_is_flammable(x - 1, y, z)
            || self.fire_is_flammable(x, y - 1, z)
            || self.fire_is_flammable(x, y + 1, z)
            || self.fire_is_flammable(x, y, z - 1)
            || self.fire_is_flammable(x, y, z + 1)
    }

    /// `FireBlock.onAdded`: on obsidian (outside the End) a complete frame becomes a nether portal (`PortalBlock.create`);
    /// else the fire is gone without support, else it ticks in `30 + World.random.nextInt(10)`.
    pub(super) fn fire_on_added(&mut self, x: i32, y: i32, z: i32) {
        if self.dimension > 0 || self.get_block(x, y - 1, z) != OBSIDIAN || !self.portal_create(x, y, z) {
            if !self.has_solid_top(x, y - 1, z) && !self.fire_has_flammable_neighbor(x, y, z) {
                self.set_block_with_metadata(x, y, z, 0, 0, 3);
            } else {
                let d = 30 + self.random.next_int_bounded(10);
                self.schedule_tick(x, y, z, FIRE, d, 0);
            }
        }
    }

    /// `FireBlock.neighborChanged`.
    pub(super) fn fire_neighbor_changed(&mut self, x: i32, y: i32, z: i32) {
        if !self.has_solid_top(x, y - 1, z) && !self.fire_has_flammable_neighbor(x, y, z) {
            self.set_block_with_metadata(x, y, z, 0, 0, 3);
        }
    }

    /// `World.isRaining()`: the rain strength above 0.2.
    pub fn is_raining(&self) -> bool {
        // getRain(1.0F) > 0.2 (a double comparison)
        ((self.weather.prev_rain + (self.weather.rain - self.weather.prev_rain) * 1.0) as f64) > 0.2
    }

    /// `World.isRaining(x, y, z)`: raining, open to the sky, at or above the precipitation height, in a rainy,
    /// non-snowy biome.
    pub fn is_raining_at(&mut self, x: i32, y: i32, z: i32) -> bool {
        if !self.is_raining() {
            return false;
        }
        // (RAIN-AT: the common case, a chunk in the slot cache with a computed precipitation height, a stored column biome and no band cells,
        // is the three reads below on one chunk reference instead of five lookups; anything else takes the vanilla path)
        if in_world(x, z) {
            if let Some(c) = self.chunks.get_cached(&(x >> 4, z >> 4)) {
                let col = ((z & 15) << 4 | (x & 15)) as usize;
                let (h, biome) = (c.precipitation_height[col], c.biomes[col]);
                if h != -999 && biome != 255 && (self.dimension != 0 || c.biome3d.is_none()) {
                    if y < c.height_map[col] || h > y {
                        return false;
                    }
                    let b = self.biome_for_id(i32::from(biome));
                    return if b.is_snowy() { false } else { b.is_rainy() };
                }
            }
        }
        if !self.has_sky_access(x, y, z) {
            return false;
        }
        if self.get_precipitation_height(x, z) > y {
            return false;
        }
        let b = self.biome_at(x, y, z);
        if b.is_snowy() { false } else { b.is_rainy() }
    }

    /// `FireBlock.tick(world, x, y, z, random)` (doFireTick on; `random` is `World.random`).
    pub(super) fn fire_tick(&mut self, x: i32, y: i32, z: i32) {
        // (the gamerule doFireTick: the whole tick, the next one included, is skipped)
        if !self.game_rules.get_bool("doFireTick") {
            return;
        }
        let mut on_netherrack = self.get_block(x, y - 1, z) == NETHERRACK;
        // (the End: fire on bedrock burns forever, as on netherrack)
        if self.dimension == 1 && self.get_block(x, y - 1, z) == 7 {
            on_netherrack = true;
        }
        if !self.has_solid_top(x, y - 1, z) && !self.fire_has_flammable_neighbor(x, y, z) {
            self.set_block_with_metadata(x, y, z, 0, 0, 3);
        }
        let rained_out = !on_netherrack
            && self.is_raining()
            && (self.is_raining_at(x, y, z)
                || self.is_raining_at(x - 1, y, z)
                || self.is_raining_at(x + 1, y, z)
                || self.is_raining_at(x, y, z - 1)
                || self.is_raining_at(x, y, z + 1));
        if rained_out {
            self.set_block_with_metadata(x, y, z, 0, 0, 3);
            return;
        }
        let age = self.get_block_metadata(x, y, z);
        if age < 15 {
            let add = self.random.next_int_bounded(3) / 2;
            self.set_block_metadata(x, y, z, age + add, 4);
        }
        let d = 30 + self.random.next_int_bounded(10);
        self.schedule_tick(x, y, z, FIRE, d, 0);
        if !on_netherrack && !self.fire_has_flammable_neighbor(x, y, z) {
            if !self.has_solid_top(x, y - 1, z) || age > 3 {
                self.set_block_with_metadata(x, y, z, 0, 0, 3);
            }
        } else if !on_netherrack && !self.fire_is_flammable(x, y - 1, z) && age == 15 && self.random.next_int_bounded(4) == 0 {
            self.set_block_with_metadata(x, y, z, 0, 0, 3);
        } else {
            let humid = self.get_biome(x, z).is_humid();
            let h = if humid { -50 } else { 0 };
            self.fire_burn(x + 1, y, z, 300 + h, age);
            self.fire_burn(x - 1, y, z, 300 + h, age);
            self.fire_burn(x, y - 1, z, 250 + h, age);
            self.fire_burn(x, y + 1, z, 250 + h, age);
            self.fire_burn(x, y, z - 1, 300 + h, age);
            self.fire_burn(x, y, z + 1, 300 + h, age);
            for tx in x - 1..=x + 1 {
                for tz in z - 1..=z + 1 {
                    for ty in y - 1..=y + 4 {
                        if tx == x && ty == y && tz == z {
                            continue;
                        }
                        let mut range = 100;
                        if ty > y + 1 {
                            range += (ty - (y + 1)) * 100;
                        }
                        let spread = self.fire_spread_chance(tx, ty, tz);
                        if spread > 0 {
                            let mut c = (spread + 40 + self.difficulty * 7) / (age + 30);
                            if humid {
                                c /= 2;
                            }
                            if c > 0
                                && self.random.next_int_bounded(range) <= c
                                && (!self.is_raining() || !self.is_raining_at(tx, ty, tz))
                                && !self.is_raining_at(tx - 1, ty, z)
                                && !self.is_raining_at(tx + 1, ty, tz)
                                && !self.is_raining_at(tx, ty, tz - 1)
                                && !self.is_raining_at(tx, ty, tz + 1)
                            {
                                let new_age = (age + self.random.next_int_bounded(5) / 4).min(15);
                                self.set_block_with_metadata(tx, ty, tz, FIRE, new_age, 3);
                            }
                        }
                    }
                }
            }
        }
    }

    /// `burnNeighbor(world, x, y, z, chance, random, age)`.
    fn fire_burn(&mut self, x: i32, y: i32, z: i32, chance: i32, age: i32) {
        let id = self.get_block(x, y, z);
        if self.random.next_int_bounded(chance) < burn_chance(id) {
            let tnt = id == TNT;
            if self.random.next_int_bounded(age + 10) < 5 && !self.is_raining_at(x, y, z) {
                let new_age = (age + self.random.next_int_bounded(5) / 4).min(15);
                self.set_block_with_metadata(x, y, z, FIRE, new_age, 3);
            } else {
                self.set_block_with_metadata(x, y, z, 0, 0, 3);
            }
            // TntBlock.onBroken(world, x, y, z, 1) -> ignite: a primed TNT entity (fuse 80) at the block centre
            if tnt {
                self.tnt_ignite(x, y, z);
            }
        }
    }

    /// `getSpreadChance`: for air, the highest flammability among the six neighbours.
    fn fire_spread_chance(&mut self, x: i32, y: i32, z: i32) -> i32 {
        if !self.is_air(x, y, z) {
            return 0;
        }
        let mut m = 0;
        for (dx, dy, dz) in [(1, 0, 0), (-1, 0, 0), (0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1)] {
            let f = flammability(self.get_block(x + dx, y + dy, z + dz));
            if f > m {
                m = f;
            }
        }
        m
    }
}
