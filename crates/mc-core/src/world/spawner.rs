//! `NaturalSpawner.tick` (D108), bug-for-bug: the chunks within 8 of each player (the outer ring only marked), kept in
//! a `HashMap<ChunkPos, Boolean>` whose iteration order decides who spawns where (hash `x ^ z`: tree bins ordered by
//! identity hashes, as the ticking set); per category under its cap a random spot per inner chunk, three groups of up
//! to four tries wandering by `nextInt(6) - nextInt(6)`, away from players (24) and the spawn point (24), the biome's
//! entry picked once per group, the mob constructed (its constructor's draws happen even when it cannot spawn),
//! placed with a `World.random` yaw, `canSpawn`, added, then `initialize`.
//!
//! Ported kinds (`natural_spawn_one_vanilla`): every kind a vanilla biome list holds - pigs, cows, mooshrooms, sheep, chickens,
//! wolves, horses, ocelots, bats, squid, zombies, skeletons, creepers, spiders, cave spiders, silverfish, witches, slimes,
//! endermen, and in the Nether ghasts, zombie pigmen, magma cubes and the fortress's blazes (see `monsters.rs`: `canSpawn`,
//! `initialize`). Only a name no vanilla list has panics as not ported. The lists: the overworld's per biome, the witch hut's
//! witch (normal generator only: the flat one has no hut rule), the Nether's and the fortress's, the End's endermen.

use super::*;
use crate::entity::{Entity, MobKind};
use crate::math_helper::floor_d;
use super::monsters::SpawnData;

/// `MobCategory`: entity class, cap, material, peaceful, rare.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Category {
    Monster,
    Creature,
    Ambient,
    WaterCreature,
}

impl Category {
    /// The spawn list of the content packs' rules this category is.
    fn spawn_list(self) -> mc_content::entities::SpawnList {
        use mc_content::entities::SpawnList;
        match self {
            Category::Monster => SpawnList::Monster,
            Category::Creature => SpawnList::Creature,
            Category::Ambient => SpawnList::Ambient,
            Category::WaterCreature => SpawnList::Water,
        }
    }

    const ALL: [Category; 4] = [Category::Monster, Category::Creature, Category::Ambient, Category::WaterCreature];

    /// `MobCategory.getMaxNumberOfCreature()`: vanilla's 70 / 10 / 15 / 5, or the extension's `mob-cap-*` ([`MobCaps`]).
    fn cap(self, caps: &MobCaps) -> i32 {
        match self {
            Category::Monster => caps.monster,
            Category::Creature => caps.creature,
            Category::Ambient => caps.ambient,
            Category::WaterCreature => caps.water,
        }
    }

    /// The Deep's cap of the category (`deep-mob-cap`, [`MobCaps::deep_cap`]).
    fn deep_cap(self, caps: &MobCaps) -> i32 {
        match self {
            Category::Monster => caps.deep_monster,
            Category::Creature => caps.deep_creature,
            Category::Ambient => caps.deep_ambient,
            Category::WaterCreature => caps.deep_water,
        }
    }

    fn water(self) -> bool {
        self == Category::WaterCreature
    }

    fn peaceful(self) -> bool {
        self != Category::Monster
    }

    fn rare(self) -> bool {
        self == Category::Creature
    }

    /// `type.isAssignableFrom(entity.getClass())`.
    fn contains(self, e: &Entity) -> bool {
        match e {
            Entity::PathMob(m) => match self {
                Category::Monster => matches!(m.kind, MobKind::Zombie | MobKind::ZombiePigman | MobKind::Skeleton | MobKind::Creeper | MobKind::Spider | MobKind::CaveSpider | MobKind::Silverfish | MobKind::Witch | MobKind::Slime | MobKind::MagmaCube | MobKind::Enderman | MobKind::Ghast | MobKind::Blaze | MobKind::EnderDragon | MobKind::Wither),
                // (`AnimalEntity`: an ocelot is a `TameableEntity` too)
                Category::Creature => matches!(m.kind, MobKind::Pig | MobKind::Cow | MobKind::Sheep | MobKind::Chicken | MobKind::MushroomCow | MobKind::Wolf | MobKind::Horse | MobKind::Ocelot),
                Category::Ambient => false,
                Category::WaterCreature => m.kind == MobKind::Squid,
            },
            Entity::Bat(_) => self == Category::Ambient,
            _ => false,
        }
    }
}

/// `Biome.getSpawnEntries(category)` for the ported categories: name, weight, min and max group size.
/// A custom biome definition's spawn list for a category (the names are validated against `SPAWNABLE`; the static spelling is the list's).
fn def_spawn_entries(def: &mc_worldgen_config::BandBiome, category: Category) -> Vec<(&'static str, i32, i32, i32)> {
    let list = match category {
        Category::Monster => &def.spawns.monsters,
        Category::Creature => &def.spawns.creatures,
        Category::Ambient => &def.spawns.ambient,
        Category::WaterCreature => &def.spawns.water,
    };
    list.iter().filter_map(|e| mc_worldgen_config::SPAWNABLE.iter().find(|n| **n == e.name).map(|n| (*n, e.weight, e.min, e.max))).collect()
}

fn spawn_entries(category: Category, biome: i32) -> Vec<(&'static str, i32, i32, i32)> {
    match category {
        Category::Monster => super::monsters::monster_entries(biome),
        Category::Creature => crate::populate::creature_entries(biome),
        // (the Nether's biome clears the bats)
        Category::Ambient => {
            if matches!(biome, 8 | 9) {
                Vec::new()
            } else {
                vec![("Bat", 10, 8, 8)]
            }
        }
        // mushroom islands and the Nether clear the water creatures
        Category::WaterCreature => {
            if matches!(biome, 8 | 9 | 14 | 15) {
                Vec::new()
            } else {
                vec![("Squid", 10, 4, 4)]
            }
        }
    }
}

impl World {
    /// `World.setAllowedMobSpawns(spawnMonsters, spawnAnimals)`: what `MinecraftServer.setDifficulty` gives every world (a
    /// dedicated server: `spawn-monsters` and `spawn-animals` of server.properties, true by default; singleplayer: monsters unless
    /// peaceful, animals always). The oracle probes' server.properties switch both off, which is why `World::new` leaves monsters off.
    pub fn set_allowed_mob_spawns(&mut self, spawn_monsters: bool, spawn_animals: bool) {
        self.spawn_monsters = spawn_monsters;
        self.spawn_animals = spawn_animals;
    }

    /// The chunks of `NaturalSpawner.mobSpawningChunks` as last built: (those that can get a spawn spot, those only marked as the
    /// edge ring). For the tests of `simulation_distance`.
    pub fn spawner_chunk_counts(&self) -> (usize, usize) {
        let edge = self.spawn_chunks.iter().filter(|(_, e)| **e).count();
        (self.spawn_chunks.len() - edge, edge)
    }

    /// The extension's underground test (`mob-cap-split-monsters`): a position is underground exactly when its block's sky light
    /// is 0, surface otherwise (sky light spreads sideways and loses 1 per block, so open shelters and tree cover stay surface).
    /// y below 0 is underground, above the world surface. An unloaded chunk keeps the old column test (`hasSkyAccess`).
    pub fn is_underground(&mut self, x: i32, y: i32, z: i32) -> bool {
        if y < 0 {
            return true;
        }
        if y >= self.bounds.max_y {
            return false;
        }
        if self.has_chunk(x >> 4, z >> 4) {
            return self.sky_light_at(x, y, z) == 0;
        }
        !self.has_sky_access(x, y, z)
    }

    /// `getLight(SKY, x, y, z)` for any row of the world (WG-D3): see [`World::light_at`].
    pub(super) fn sky_light_at(&self, x: i32, y: i32, z: i32) -> i32 {
        self.light_at(LightType::Sky, x, y, z)
    }

    /// `getLight(BLOCK, x, y, z)` for any row of the world (WG-D3).
    pub(crate) fn block_light_at(&self, x: i32, y: i32, z: i32) -> i32 {
        self.light_at(LightType::Block, x, y, z)
    }

    /// `getLight(t, x, y, z)` for any row of the world (WG-D3): now `get_light` itself (WG-D4's band light covers the rows outside the core band).
    pub(crate) fn light_at(&self, t: LightType, x: i32, y: i32, z: i32) -> i32 {
        // (WG-D4: `get_light` reads the band light, or its approximation for a band that is not in memory)
        self.get_light(t, x, y, z)
    }

    /// The split monster pools as the spawner counts them: (monsters on the surface, monsters underground), each by its
    /// feet block (`floor` of the position) through [`World::is_underground`]. Persistent mobs are not counted (vanilla).
    pub fn split_monster_counts(&mut self) -> (i32, i32) {
        self.split_monster_counts_in(false)
    }

    /// [`World::split_monster_counts`], leaving out the monsters standing in the Deep (y < 0) when `above_deep` (the Deep has its own cap).
    fn split_monster_counts_in(&mut self, above_deep: bool) -> (i32, i32) {
        let mut feet = Vec::new();
        for id in self.entity_order.iter() {
            let e = &self.entity_map[id];
            let persistent = match e {
                Entity::PathMob(m) => m.living.persistent,
                Entity::Bat(b) => b.living.persistent,
                _ => false,
            };
            if !persistent && Category::Monster.contains(e) {
                let b = e.base();
                if above_deep && floor_d(b.y) < 0 {
                    continue;
                }
                feet.push((floor_d(b.x), floor_d(b.y), floor_d(b.z)));
            }
        }
        let (mut surface, mut underground) = (0, 0);
        for (x, y, z) in feet {
            if self.is_underground(x, y, z) {
                underground += 1;
            } else {
                surface += 1;
            }
        }
        (surface, underground)
    }

    /// `NaturalSpawner.tick(world, spawnMonsters, spawnAnimals, spawnRareMobs)` (the return value is unused).
    pub(super) fn natural_spawner_tick(&mut self, spawn_monsters: bool, spawn_animals: bool, rare: bool) {
        if !spawn_monsters && !spawn_animals {
            return;
        }
        self.spawn_chunks.clear();
        // (the literal 8 of `NaturalSpawner.tick`: the ticking radius 7 plus the edge ring; see `World::simulation_distance`)
        let r = (self.simulation_distance + 1).min(self.held_view.map_or(i32::MAX, |v| v + 1));
        let centres: Vec<(i32, i32)> = self.players.iter().map(|&(px, _, pz)| (floor_d(px / 16.0), floor_d(pz / 16.0))).collect();
        let (identity_override, identities) = (&self.spawn_identity_override, &mut self.spawn_identities);
        super::tick::fill_spawn_set(
            &mut self.spawn_chunks,
            &centres,
            r,
            |x, z| match identity_override {
                Some(m) => m.get(&(x, z)).copied().unwrap_or(0),
                None => identities.next(),
            },
            true,
        );
        let (sx, sy, sz) = self.spawn_point;
        // DEEP-CAP: a world with a Deep and the Deep cap on spawns in two regions (see [`World::natural_spawner_deep_pass`]); everything else is vanilla
        if self.deep_cap_active() {
            self.natural_spawner_deep_pass(r, (sx, sy, sz), spawn_monsters, spawn_animals, rare);
            return;
        }
        for category in Category::ALL {
            if !(!category.peaceful() || spawn_animals) || !(category.peaceful() || spawn_monsters) || !(!category.rare() || rare) {
                continue;
            }
            let caps = self.mob_caps;
            let chunks = self.spawn_chunks.len() as i32;
            // (the extension's split: monsters in two pools by the sky light at the mob's feet block; see [`MobCaps`])
            let split = category == Category::Monster && caps.split_monsters;
            let mut count = 0;
            for id in self.entity_order.iter() {
                let e = &self.entity_map[id];
                let persistent = match e {
                    Entity::PathMob(m) => m.living.persistent,
                    Entity::Bat(b) => b.living.persistent,
                    _ => false,
                };
                if !persistent && category.contains(e) {
                    count += 1;
                }
            }
            let (mut over_surface, mut over_underground) = (false, false);
            if split {
                let (surface, underground) = self.split_monster_counts();
                over_surface = MobCaps::exceeded(caps.monster_surface, chunks, surface);
                over_underground = MobCaps::exceeded(caps.monster_underground, chunks, underground);
                if over_surface && over_underground {
                    continue;
                }
            } else if MobCaps::exceeded(category.cap(&caps), chunks, count) {
                continue;
            }
            for (pos, edge) in self.spawn_chunks.iter().map(|(k, v)| ((k.x, k.z), *v)).collect::<Vec<_>>() {
                if edge {
                    continue;
                }
                let (x, y, z) = self.random_pos_in_chunk(pos.0, pos.1);
                self.spawn_attempts(category, (x, y, z), split, over_surface, over_underground, (sx, sy, sz));
                // WG-D3: an extended world adds one attempt per loaded band that has content (the vanilla draws above stay as they are)
                if self.bounds.has_bands() {
                    for (lo, len) in self.band_spawn_ranges(pos.0, pos.1) {
                        let y = lo + self.random.next_int_bounded(len - 1);
                        let x = pos.0 * 16 + self.random.next_int_bounded(16);
                        let z = pos.1 * 16 + self.random.next_int_bounded(16);
                        self.spawn_attempts(category, (x, y, z), split, over_surface, over_underground, (sx, sy, sz));
                    }
                }
            }
        }
    }

    /// The Deep cap is in force: `deep-mob-cap` is on and the world reaches below y 0.
    pub fn deep_cap_active(&self) -> bool {
        self.mob_caps.deep_cap && self.bounds.min_y < 0
    }

    /// DEEP-CAP: whether a player stands in the Deep (feet block below y 0).
    fn in_deep(y: f64) -> bool {
        floor_d(y) < 0
    }

    /// The mobs of `category` as the spawner counts them (persistent ones are not), split by where they stand: (above the Deep, in the Deep).
    fn category_counts_by_region(&self, category: Category) -> (i32, i32) {
        let (mut up, mut deep) = (0, 0);
        for id in self.entity_order.iter() {
            let e = &self.entity_map[id];
            let persistent = match e {
                Entity::PathMob(m) => m.living.persistent,
                Entity::Bat(b) => b.living.persistent,
                _ => false,
            };
            if !persistent && category.contains(e) {
                if Self::in_deep(e.base().y) {
                    deep += 1;
                } else {
                    up += 1;
                }
            }
        }
        (up, deep)
    }

    /// DEEP-CAP: `NaturalSpawner.tick` with a third cap. The chunk map is vanilla's (same identities, same order); each chunk of it is
    /// eligible for the part above the Deep when a player standing above the Deep is within range, and for the Deep when a player in the
    /// Deep is. The part above (the core band's random spot and the high band) is capped by the mobs above the Deep against the chunks of
    /// the players above; the Deep (the deep band's attempt) by the mobs in it against the chunks of the players in it. A chunk near both
    /// kinds of players does both. With every player above the Deep this is vanilla's pass without the Deep attempts.
    fn natural_spawner_deep_pass(&mut self, r: i32, sp: (i32, i32, i32), spawn_monsters: bool, spawn_animals: bool, rare: bool) {
        let (mut up_centres, mut deep_centres) = (Vec::new(), Vec::new());
        for &(px, py, pz) in self.players.iter() {
            let c = (floor_d(px / 16.0), floor_d(pz / 16.0));
            if Self::in_deep(py) {
                deep_centres.push(c);
            } else {
                up_centres.push(c);
            }
        }
        let within = |centres: &[(i32, i32)], x: i32, z: i32, r: i32| centres.iter().any(|&(cx, cz)| (x - cx).abs() <= r && (z - cz).abs() <= r);
        // (the chunk map's size is what scales a cap: a region's own chunks, edge ring included, as for one group of players in vanilla)
        let (mut up_chunks, mut deep_chunks) = (0, 0);
        let mut cells = Vec::new();
        for (k, edge) in self.spawn_chunks.iter() {
            let (x, z) = (k.x, k.z);
            up_chunks += i32::from(within(&up_centres, x, z, r));
            deep_chunks += i32::from(within(&deep_centres, x, z, r));
            if !*edge {
                cells.push((x, z, within(&up_centres, x, z, r - 1), within(&deep_centres, x, z, r - 1)));
            }
        }
        let caps = self.mob_caps;
        for category in Category::ALL {
            if !(!category.peaceful() || spawn_animals) || !(category.peaceful() || spawn_monsters) || !(!category.rare() || rare) {
                continue;
            }
            let split = category == Category::Monster && caps.split_monsters;
            let (up_count, deep_count) = self.category_counts_by_region(category);
            let (mut over_surface, mut over_underground) = (false, false);
            let up_open = if up_centres.is_empty() {
                false
            } else if split {
                let (surface, underground) = self.split_monster_counts_in(true);
                over_surface = MobCaps::exceeded(caps.monster_surface, up_chunks, surface);
                over_underground = MobCaps::exceeded(caps.monster_underground, up_chunks, underground);
                !(over_surface && over_underground)
            } else {
                !MobCaps::exceeded(category.cap(&caps), up_chunks, up_count)
            };
            let deep_open = !deep_centres.is_empty() && !MobCaps::exceeded(category.deep_cap(&caps), deep_chunks, deep_count);
            if !up_open && !deep_open {
                continue;
            }
            for &(cx, cz, up_here, deep_here) in cells.iter() {
                let up_here = up_open && up_here;
                let deep_here = deep_open && deep_here;
                if up_here {
                    let (x, y, z) = self.random_pos_in_chunk(cx, cz);
                    self.spawn_attempts(category, (x, y, z), split, over_surface, over_underground, sp);
                }
                if !up_here && !deep_here {
                    continue;
                }
                for (lo, len) in self.band_spawn_ranges(cx, cz) {
                    // (the deep band starts below y 0, the high band at 256)
                    let is_deep = lo < 0;
                    if (is_deep && !deep_here) || (!is_deep && !up_here) {
                        continue;
                    }
                    let y = lo + self.random.next_int_bounded(len - 1);
                    let x = cx * 16 + self.random.next_int_bounded(16);
                    let z = cz * 16 + self.random.next_int_bounded(16);
                    // (the Deep has no sky split: its own cap is the whole pool)
                    if is_deep {
                        self.spawn_attempts(category, (x, y, z), false, false, false, sp);
                    } else {
                        self.spawn_attempts(category, (x, y, z), split, over_surface, over_underground, sp);
                    }
                }
            }
        }
    }

    /// [`World::spawn_attempt`] as often as the biome's `spawn_weight` says (WG-G2; monsters only): once when the config has no biome mob modifiers.
    fn spawn_attempts(&mut self, category: Category, spot: (i32, i32, i32), split: bool, over_surface: bool, over_underground: bool, sp: (i32, i32, i32)) {
        let times = if category == Category::Monster && self.has_biome_mobs() { self.biome_spawn_attempts(spot.0, spot.1, spot.2) } else { 1 };
        for _ in 0..times {
            self.spawn_attempt(category, spot, split, over_surface, over_underground, sp);
        }
    }

    /// One spawn attempt of `NaturalSpawner.tick` at a picked spot: the spot must be free (or water for the water category), then up to
    /// three groups of four wandering tries.
    fn spawn_attempt(&mut self, category: Category, (x, y, z): (i32, i32, i32), split: bool, over_surface: bool, over_underground: bool, (sx, sy, sz): (i32, i32, i32)) {
        #[cfg(test)]
        self.spawn_trace.push((Category::ALL.iter().position(|c| *c == category).unwrap(), x, y, z));
        let material = if category.water() { Material::Water } else { Material::Air };
        if self.is_solid_block(x, y, z) || self.get_material(x, y, z) != material {
            return;
        }
        // VOX (alpha 2, E1): the inner band of a patrolled sector refuses half of the hostile attempts (a hash, never the world Random)
        if category == Category::Monster && self.vox.as_ref().is_some_and(|v| !v.rt.covered_chunks.is_empty()) && self.vox_patrols_spawn_refused(x, y, z) {
            return;
        }
        let mut spawned = 0;
        for _ in 0..3 {
            let (mut x1, mut y1, mut z1) = (x, y, z);
            let mut entry: Option<(&'static str, i32, i32, i32)> = None;
            let mut data: Option<SpawnData> = None;
            self.horse_group = None;
            for _ in 0..4 {
                x1 += self.random.next_int_bounded(6) - self.random.next_int_bounded(6);
                y1 += self.random.next_int_bounded(1) - self.random.next_int_bounded(1);
                z1 += self.random.next_int_bounded(6) - self.random.next_int_bounded(6);
                if !self.is_valid_spawn_pos(category, x1, y1, z1) {
                    continue;
                }
                // the split's full pool stops only its own spots (no draw is made here)
                if split && (over_surface || over_underground) {
                    let underground = self.is_underground(x1, y1, z1);
                    if (!underground && over_surface) || (underground && over_underground) {
                        continue;
                    }
                }
                let (fx, fy, fz) = (x1 as f32 + 0.5f32, y1 as f32, z1 as f32 + 0.5f32);
                if self.nearest_player(fx as f64, fy as f64, fz as f64, 24.0).is_some() {
                    continue;
                }
                let (dx, dy, dz) = (fx - sx as f32, fy - sy as f32, fz - sz as f32);
                if dx * dx + dy * dy + dz * dz < 576.0f32 {
                    continue;
                }
                if entry.is_none() {
                    entry = self.pick_spawn_entry(category, x1, y1, z1);
                    if entry.is_none() {
                        break;
                    }
                }
                let name = entry.expect("picked").0;
                if self.natural_spawn_one(name, fx as f64, fy as f64, fz as f64, &mut data) {
                    spawned += 1;
                    // getLimitPerChunk: 4, a wolf's 8, a horse's 6 (ST-5: a variant's rule says its own group size)
                    let limit = match name {
                        n if n.contains(':') => entry.expect("picked").3,
                        "Wolf" => 8,
                        "EntityHorse" => 6,
                        // GhastEntity.getLimitPerChunk
                        "Ghast" => 1,
                        _ => 4,
                    };
                    if spawned >= limit {
                        return;
                    }
                }
            }
        }
    }

    /// WG-D3: the extension bands of a chunk that get their own spawn attempt: `(first row, rows)` from the lowest to the highest non-empty deep section in memory (caves:
    /// the spot rules are the same, darkness decides who spawns) and of the high band up to its highest non-empty section (like the surface;
    /// a random spot in that tall, mostly empty volume rarely has ground and room, so the high band spawns rarely). Bands with no section in
    /// memory (not loaded, nothing written) give nothing; a band that is only a stored blob is not parsed here (the loading is WG-D4's).
    fn band_spawn_ranges(&mut self, cx: i32, cz: i32) -> Vec<(i32, i32)> {
        let mut out = Vec::new();
        let Some(c) = self.chunks.get(&(cx, cz)) else { return out };
        let Some(e) = c.ext.as_ref() else { return out };
        // (WG-D4: a band that is not awake is dormant, nothing spawns in it)
        let deep: Vec<i32> = if e.meta(crate::chunk_bands::Band::Deep).awake {
            e.sections().filter(|(sy, s)| *sy < 0 && !s.is_empty()).map(|(sy, _)| sy << 4).collect()
        } else {
            Vec::new()
        };
        if let (Some(&lo), Some(&hi)) = (deep.iter().min(), deep.iter().max()) {
            out.push((lo, hi + 16 - lo));
        }
        if let Some(top) = e.highest_high_offset().filter(|_| e.meta(crate::chunk_bands::Band::High).awake) {
            out.push((256, top + 16 - 256));
        }
        out
    }

    /// `NaturalSpawner.getRandomPosInChunk`: x and z in the chunk, y below the top of its highest section.
    fn random_pos_in_chunk(&mut self, cx: i32, cz: i32) -> (i32, i32, i32) {
        // (`World.getChunkAt` loads the chunk of a position the spawner picked, wherever the player is)
        let top = self.chunk_at(cx, cz).highest_section_offset();
        let x = cx * 16 + self.random.next_int_bounded(16);
        let z = cz * 16 + self.random.next_int_bounded(16);
        let y = self.random.next_int_bounded(top + 16 - 1);
        (x, y, z)
    }

    /// `NaturalSpawner.isValidSpawnPos(MobCategory.MONSTER, world, x, y, z)` (the village siege's).
    pub(super) fn is_valid_monster_spawn_pos(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.is_valid_spawn_pos(Category::Monster, x, y, z)
    }

    /// `NaturalSpawner.isValidSpawnPos(category, world, x, y, z)`.
    fn is_valid_spawn_pos(&mut self, category: Category, x: i32, y: i32, z: i32) -> bool {
        if category.water() {
            return self.get_material(x, y, z).props().liquid && self.get_material(x, y - 1, z).props().liquid && !self.is_solid_block(x, y + 1, z);
        }
        crate::populate::creature_can_spawn(self, x, y, z)
    }

    /// The spawn list of the band biome at (x, y, z) for a category (WG-E1); `None` when the cell is the column's biome.
    fn band_spawn_entries(&self, category: Category, x: i32, y: i32, z: i32) -> Option<Vec<(&'static str, i32, i32, i32)>> {
        let id = self.band_id_at(x, y, z)?;
        let def = self.source.as_ref()?.config.band_biome(i32::from(id))?;
        Some(def_spawn_entries(def, category))
    }

    /// The spawn list of a custom surface biome (WG-F1) for a column biome id the vanilla tables do not know; `None` for a vanilla id.
    fn surface_spawn_entries(&self, category: Category, biome: i32) -> Option<Vec<(&'static str, i32, i32, i32)>> {
        if (0..=22).contains(&biome) {
            return None;
        }
        let def = self.source.as_ref()?.config.band_biome(biome)?;
        Some(def_spawn_entries(def, category))
    }

    /// `ServerWorld.pickSpawnEntry(category, x, y, z)`: the biome's entries, one picked with `World.random`
    /// (`WeightedPicker`); none for an empty list.
    fn pick_spawn_entry(&mut self, category: Category, x: i32, y: i32, z: i32) -> Option<(&'static str, i32, i32, i32)> {
        let biome = self.get_biome(x, z).id;
        // NetherChunkGenerator.getSpawnEntries: inside a fortress (a piece holds the position) or, over its nether bricks, in the
        // box of the first valid start, the monsters are the fortress's own
        let in_fortress = self.dimension == -1
            && category == Category::Monster
            && (self.is_in_fortress(x, y, z) || (self.is_inside_fortress_bounds(x, y, z) && self.get_block(x, y - 1, z) == 112));
        // OverworldChunkGenerator.getSpawnEntries: inside a witch hut the monsters are its one witch
        let entries = if in_fortress {
            // FortressStructure.monsterSpawnEntries
            vec![("Blaze", 10, 2, 3), ("PigZombie", 5, 4, 4), ("Skeleton", 10, 4, 4), ("LavaSlime", 3, 4, 4)]
        } else if category == Category::Monster && !self.generator_flat && self.is_witch_hut(x, y, z) {
            // (`FlatChunkGenerator.getSpawnEntries` is the biome's list only: no hut rule)
            vec![("Witch", 1, 1, 1)]
        } else if let Some(band) = self.band_spawn_entries(category, x, y, z) {
            // (WG-E1) the cell here is a band biome: its own lists
            band
        } else if let Some(surface) = self.surface_spawn_entries(category, biome) {
            // (WG-F1) the column biome is a custom surface biome: its own lists
            surface
        } else {
            let mut entries = spawn_entries(category, biome);
            // `bp_witch_spawn`: an uncommon witch in the overworld's monster list
            if category == Category::Monster && self.dimension == 0 && self.backports.is(mc_backports::Feature::WitchSpawn) {
                crate::bp_ext::witch_spawn::add_witch(&mut entries, biome);
            }
            entries
        };
        // (ST-5) the content packs' variants join the list; a world without variants never gets here
        let mut entries = entries;
        if self.variants.is_some() {
            let more = self.variant_spawn_entries(category.spawn_list(), x, y, z, biome);
            entries.extend(more);
        }
        if entries.is_empty() {
            return None;
        }
        let total: i32 = entries.iter().map(|e| e.1).sum();
        let mut r = self.random.next_int_bounded(total);
        entries.into_iter().find(|e| {
            r -= e.1;
            r < 0
        })
    }

    /// One mob of the natural spawner: constructed, `setPositionAndAngles` with a `World.random` yaw, `canSpawn`; if
    /// it can, added, then `initialize` (the follow-range bonus from its own Random; a sheep's colour from
    /// `World.random`). A mob that cannot spawn is dropped, its constructor's id and Random seed spent.
    pub(super) fn natural_spawn_one(&mut self, name: &str, x: f64, y: f64, z: f64, data: &mut Option<SpawnData>) -> bool {
        // (ST-5) a variant of a content pack: the base mob with the variant on it
        if name.contains(':') {
            return self.natural_spawn_variant(name, x, y, z, data);
        }
        // (WG-G2) with no biome mob modifiers in the config this is the plain call
        if !self.has_biome_mobs() {
            return self.natural_spawn_one_vanilla(name, x, y, z, data, None);
        }
        let first = self.entity_order.len();
        let spawned = self.natural_spawn_one_vanilla(name, x, y, z, data, None);
        if spawned {
            // (the mob and what it brought along, a spider's skeleton rider)
            let ids: Vec<u64> = self.entity_order.iter().skip(first).copied().collect();
            for id in ids {
                self.apply_biome_mobs(id);
            }
        }
        spawned
    }

    pub(super) fn natural_spawn_one_vanilla(&mut self, name: &str, x: f64, y: f64, z: f64, data: &mut Option<SpawnData>, variant: Option<&crate::variants::Variant>) -> bool {
        let kind = match name {
            "Pig" => Some(MobKind::Pig),
            "Cow" => Some(MobKind::Cow),
            "MushroomCow" => Some(MobKind::MushroomCow),
            "Wolf" => Some(MobKind::Wolf),
            "EntityHorse" => Some(MobKind::Horse),
            "Sheep" => Some(MobKind::Sheep),
            "Chicken" => Some(MobKind::Chicken),
            "Squid" => Some(MobKind::Squid),
            "Bat" => None,
            "Zombie" => Some(MobKind::Zombie),
            "PigZombie" => Some(MobKind::ZombiePigman),
            "Skeleton" => Some(MobKind::Skeleton),
            "Creeper" => Some(MobKind::Creeper),
            "Spider" => Some(MobKind::Spider),
            "CaveSpider" => Some(MobKind::CaveSpider),
            "Silverfish" => Some(MobKind::Silverfish),
            "Witch" => Some(MobKind::Witch),
            "Ocelot" => Some(MobKind::Ocelot),
            "Slime" => Some(MobKind::Slime),
            "LavaSlime" => Some(MobKind::MagmaCube),
            "Ghast" => Some(MobKind::Ghast),
            "Blaze" => Some(MobKind::Blaze),
            "Enderman" => Some(MobKind::Enderman),
            other => panic!("natural spawning of {other} entities is not ported"),
        };
        let mut e = match kind {
            Some(MobKind::Slime) => Entity::PathMob(Box::new(self.new_slime(x, y, z))),
            Some(MobKind::Enderman) => Entity::PathMob(Box::new(self.new_enderman(x, y, z))),
            Some(k) => Entity::PathMob(Box::new(self.new_animal(k, x, y, z))),
            None => Entity::Bat(self.new_bat(x, y, z)),
        };
        let yaw = self.random.next_float() * 360.0f32;
        match &mut e {
            Entity::PathMob(m) => Self::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0),
            Entity::Bat(b) => Self::set_position_and_angles(&mut b.base, &mut b.living, x, y, z, yaw, 0.0),
            _ => unreachable!(),
        }
        // (ST-5) the variant's size and sounds are on before the spot is checked: a big one needs room
        if let Some(v) = variant {
            super::variants::prepare_entity(&mut e, v);
        }
        if !self.mob_can_spawn(&mut e) {
            // the constructor took a network id and an entity Random seed
            self.next_network_id += 1;
            self.entity_randoms += 1;
            return false;
        }
        self.add_entity(e);
        let id = *self.entity_order.last().expect("the mob was added");
        if matches!(kind, Some(MobKind::Zombie | MobKind::ZombiePigman | MobKind::Skeleton | MobKind::Creeper | MobKind::Spider | MobKind::CaveSpider | MobKind::Silverfish | MobKind::Witch | MobKind::Slime | MobKind::MagmaCube | MobKind::Enderman | MobKind::Ghast | MobKind::Blaze)) {
            let Some(Entity::PathMob(mut m)) = self.entity_map.remove(&id) else { unreachable!() };
            self.monster_initialize(&mut m, data);
            self.entity_map.insert(id, Entity::PathMob(m));
            return true;
        }
        if kind == Some(MobKind::Horse) {
            self.initialize_horse(id);
            return true;
        }
        if kind == Some(MobKind::Ocelot) {
            let Some(Entity::PathMob(mut m)) = self.entity_map.remove(&id) else { unreachable!() };
            self.ocelot_initialize(&mut m);
            self.entity_map.insert(id, Entity::PathMob(m));
            return true;
        }
        // initialize(): followRange.addModifier("Random spawn bonus", nextGaussian * 0.05, operation 1)
        let sheep = matches!(&self.entity_map[&id], Entity::PathMob(m) if m.kind == MobKind::Sheep);
        let color = if sheep { Some(crate::populate::sheep_color(self)) } else { None };
        match self.entity_map.get_mut(&id) {
            Some(Entity::PathMob(m)) => {
                let g = m.living.random.next_gaussian();
                let amount = g * 0.05;
                m.living.follow_mods.push(crate::entity::AttrMod { name: mc_jvm::JString::from("Random spawn bonus"), amount, operation: 1, id: (0, 0) });
                if let Some(c) = color {
                    m.living.loot = crate::entity::Loot::Sheep { sheared: false, color: c };
                }
            }
            Some(Entity::Bat(b)) => {
                let g = b.living.random.next_gaussian();
                b.living.follow_mods.push(crate::entity::AttrMod { name: mc_jvm::JString::from("Random spawn bonus"), amount: g * 0.05, operation: 1, id: (0, 0) });
            }
            _ => unreachable!(),
        }
        true
    }

    /// `canSpawn()` of the ported kinds: animals on grass in light above 8 where they favour the spot; bats below 63,
    /// dark enough (their own Random: a coin and the light, or only the light around Halloween); squid between 45 and
    /// 63 with nothing in the way; then `MobEntity.canSpawn` (no blocking entity, no collision, no liquid).
    pub(super) fn mob_can_spawn(&mut self, e: &mut Entity) -> bool {
        let b = e.base().clone();
        let (x, y, z) = (floor_d(b.x), floor_d(b.shape.min_y), floor_d(b.z));
        match e {
            Entity::PathMob(m) if m.kind == MobKind::Squid => b.y > 45.0 && b.y < 63.0 && self.is_unobstructed_pub(&b.shape),
            // OcelotEntity.canSpawn
            Entity::PathMob(m) if m.kind == MobKind::Ocelot => {
                let _ = m;
                self.ocelot_can_spawn(&b)
            }
            // SilverfishEntity.canSpawn: MonsterEntity.canSpawn (its light check always passes), and no player within 5
            Entity::PathMob(m) if m.kind == MobKind::Silverfish => {
                self.difficulty > 0
                    && self.mob_entity_can_spawn(&b)
                    && self.monster_pathfinding_favor_for(MobKind::Silverfish, x, y, z) >= 0.0
                    && self.nearest_player(b.x, b.y, b.z, 5.0).is_none()
            }
            // (WitherEntity: a MonsterEntity with no canSpawn of its own, the same chain)
            Entity::PathMob(m) if matches!(m.kind, MobKind::Zombie | MobKind::Skeleton | MobKind::Creeper | MobKind::Spider | MobKind::CaveSpider | MobKind::Witch | MobKind::Enderman | MobKind::Wither) => {
                // MonsterEntity.canSpawn: not peaceful, dark enough, then PathFinderMobEntity.canSpawn
                self.difficulty > 0
                    && self.monster_light_ok(&b, &m.living)
                    && self.mob_entity_can_spawn(&b)
                    && self.monster_pathfinding_favor(x, y, z) >= 0.0
            }
            // ZombiePigmanEntity.canSpawn: not peaceful, nothing in the way, no liquid
            Entity::PathMob(m) if m.kind == MobKind::ZombiePigman => {
                self.difficulty > 0 && self.is_unobstructed_pub(&b.shape) && self.get_collisions(&b.shape).is_empty() && !self.contains_liquid(&b.shape)
            }
            Entity::PathMob(m) if m.kind == MobKind::Slime => self.slime_can_spawn(m),
            // VillagerEntity / the golems (PathFinderMobEntity.canSpawn: favour 0.0 >= 0) and EnderDragonEntity (a MobEntity): MobEntity.canSpawn only
            Entity::PathMob(m) if matches!(m.kind, MobKind::Villager | MobKind::IronGolem | MobKind::SnowGolem | MobKind::EnderDragon) => self.mob_entity_can_spawn(&b),
            // GhastEntity.canSpawn: the entity's Random first (nextInt(20) == 0), then MobEntity.canSpawn, not peaceful
            Entity::PathMob(m) if m.kind == MobKind::Ghast => {
                m.living.random.next_int_bounded(20) == 0 && self.mob_entity_can_spawn(&b) && self.difficulty > 0
            }
            // BlazeEntity: MonsterEntity.canSpawn with canSpawnAtLightLevel() true
            Entity::PathMob(m) if m.kind == MobKind::Blaze => {
                let _ = m;
                self.difficulty > 0 && self.mob_entity_can_spawn(&b) && self.monster_pathfinding_favor(x, y, z) >= 0.0
            }
            // MagmaCubeEntity.canSpawn: not peaceful, nothing in the way, no liquid
            Entity::PathMob(m) if m.kind == MobKind::MagmaCube => {
                self.difficulty > 0 && self.is_unobstructed_pub(&b.shape) && self.get_collisions(&b.shape).is_empty() && !self.contains_liquid(&b.shape)
            }
            Entity::PathMob(_) => {
                self.get_block(x, y - 1, z) == 2 && self.get_actual_light(x, y, z) > 8 && self.mob_entity_can_spawn(&b) && self.animal_pathfinding_favor(x, y, z) >= 0.0
            }
            Entity::Bat(bat) => {
                if y >= 63 {
                    return false;
                }
                let light = self.get_raw_brightness(x, y, z);
                let (month, day) = self.calendar;
                let mut bound = 4;
                if (month != 10 || day < 20) && (month != 11 || day > 3) {
                    if bat.living.random.next_boolean() {
                        return false;
                    }
                } else {
                    bound = 7;
                }
                if light > bat.living.random.next_int_bounded(bound) {
                    return false;
                }
                self.mob_entity_can_spawn(&b)
            }
            _ => unreachable!(),
        }
    }

    /// `MobEntity.canSpawn`.
    pub(super) fn mob_entity_can_spawn_pub(&mut self, b: &crate::entity::EntityBase) -> bool {
        self.mob_entity_can_spawn(b)
    }

    fn mob_entity_can_spawn(&mut self, b: &crate::entity::EntityBase) -> bool {
        self.is_unobstructed_pub(&b.shape) && self.get_collisions(&b.shape).is_empty() && !self.contains_liquid_pub(&b.shape)
    }
}

#[cfg(test)]
mod band_tests {
    //! WG-E1: the natural spawner picks from the band biome's lists in the cells of a band, and from the column biome's elsewhere.
    use super::*;
    use crate::biome_layer::WorldGeneratorType;

    fn world() -> World {
        let cfg = std::sync::Arc::new(mc_worldgen_config::preset("tall-mountains").unwrap().gen);
        let mut w = World::new(true);
        w.source = Some(Box::new(ChunkSource::with_config(7, WorldGeneratorType::Default, false, cfg)));
        w.seed_unpinned(7);
        let mut c = Chunk::empty(0, 0);
        let cells = c.biome3d.get_or_insert_with(Default::default);
        cells.set(1, -20, 1, 40);
        cells.set(1, 230, 1, 41);
        w.chunks.insert((0, 0), c);
        w
    }

    #[test]
    fn deep_cells_spawn_cave_mobs_and_no_animals() {
        let mut w = world();
        let monsters = w.band_spawn_entries(Category::Monster, 1, -20, 1).expect("a deep cell");
        assert!(monsters.iter().any(|e| e.0 == "CaveSpider") && !monsters.iter().any(|e| e.0 == "Slime"));
        assert!(w.band_spawn_entries(Category::Creature, 1, -20, 1).unwrap().is_empty());
        assert_eq!(w.band_spawn_entries(Category::Ambient, 1, -20, 1).unwrap(), [("Bat", 10, 8, 8)]);
        assert!(w.band_spawn_entries(Category::WaterCreature, 1, -20, 1).unwrap().is_empty());
        // the full pick: only the band's names, and a cave spider among them; no creature at all
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..300 {
            let e = w.pick_spawn_entry(Category::Monster, 1, -20, 1).expect("an entry");
            assert!(monsters.contains(&e));
            seen.insert(e.0);
        }
        assert!(seen.contains("CaveSpider") && seen.contains("Zombie"), "{seen:?}");
        assert!(w.pick_spawn_entry(Category::Creature, 1, -20, 1).is_none());
        // the peaks have their own monster list (no slimes) and the same column elsewhere is not a band
        let peaks = w.band_spawn_entries(Category::Monster, 1, 230, 1).unwrap();
        assert!(!peaks.iter().any(|e| e.0 == "CaveSpider" || e.0 == "Slime"));
        assert!(w.band_spawn_entries(Category::Monster, 1, 60, 1).is_none());
        assert!(w.band_spawn_entries(Category::Monster, 20, -20, 1).is_none(), "another chunk (not loaded)");
    }

    /// WG-F1: a custom surface biome as the column biome spawns from its own lists.
    #[test]
    fn a_custom_column_biome_spawns_from_its_own_lists() {
        let mut cfg = mc_worldgen_config::GenConfig::default();
        let mut b = mc_worldgen_config::BandBiome::frozen_peaks();
        b.name = "crystal_forest".into();
        b.id = 44;
        b.decorator.biome = 44;
        b.spawns.creatures = vec![mc_worldgen_config::SpawnEntry::new("Pig", 10, 1, 2)];
        b.spawns.monsters = vec![mc_worldgen_config::SpawnEntry::new("Creeper", 10, 1, 1)];
        cfg.band_biomes.push(b);
        let mut w = World::new(true);
        w.source = Some(Box::new(ChunkSource::with_config(7, WorldGeneratorType::Default, false, std::sync::Arc::new(cfg))));
        w.seed_unpinned(7);
        let mut c = Chunk::empty(0, 0);
        c.biomes[1 << 4 | 1] = 44;
        w.chunks.insert((0, 0), c);
        assert_eq!(w.get_biome(1, 1).id, 44);
        for _ in 0..50 {
            assert_eq!(w.pick_spawn_entry(Category::Creature, 1, 70, 1), Some(("Pig", 10, 1, 2)));
            assert_eq!(w.pick_spawn_entry(Category::Monster, 1, 70, 1), Some(("Creeper", 10, 1, 1)));
        }
        // a vanilla column of the same world keeps the vanilla lists (plains: the default four and a horse)
        w.chunks.get_mut(&(0, 0)).unwrap().biomes[2 << 4 | 2] = 1;
        let names: std::collections::BTreeSet<_> = (0..300).filter_map(|_| w.pick_spawn_entry(Category::Creature, 2, 70, 2)).map(|e| e.0).collect();
        assert!(names.contains("Sheep") && names.contains("EntityHorse"), "{names:?}");
    }

    #[test]
    fn a_world_without_bands_never_asks() {
        let mut w = World::new(true);
        w.source = Some(Box::new(ChunkSource::new(7, WorldGeneratorType::Default, false)));
        w.chunks.insert((0, 0), Chunk::empty(0, 0));
        assert!(w.band_spawn_entries(Category::Monster, 1, -20, 1).is_none());
    }
}

#[cfg(test)]
mod deep_cap_tests {
    //! DEEP-CAP: the third mob cap. A tall world (-128..512) of empty chunks; the spawn attempts are read from `spawn_trace`.
    use super::*;
    use crate::chunk_bands::Band;
    use mc_worldgen_config::WorldBounds;

    const RADIUS: i32 = 2;

    /// Chunks -8..=8 loaded with one stone block in each deep section (so the deep band has content) and one at y 300 in chunk (0, 0).
    fn world(deep_cap: bool) -> World {
        let mut w = World::new(true);
        w.set_bounds(WorldBounds::TALL);
        w.simulation_distance = RADIUS;
        w.mob_caps.deep_cap = deep_cap;
        for cx in -8..=8 {
            for cz in -8..=8 {
                let mut c = Chunk::empty(cx, cz);
                c.biomes = vec![1; 256];
                w.insert_chunk(c);
                w.add_band_ticket(cx, cz, Band::Deep, 1_000_000);
                w.add_band_ticket(cx, cz, Band::High, 1_000_000);
                assert!(w.set_block_with_metadata(cx * 16 + 1, -60, cz * 16 + 1, 1, 0, 2));
                assert!(w.set_block_with_metadata(cx * 16 + 1, 300, cz * 16 + 1, 1, 0, 2));
                // (the spawner skips a band that is asleep; the sweep of a ticking world would wake these)
                assert!(w.wake_band(cx, cz, Band::Deep) && w.wake_band(cx, cz, Band::High));
            }
        }
        w
    }

    const ABOVE: (f64, f64, f64) = (0.5, 64.0, 0.5);
    const BELOW: (f64, f64, f64) = (0.5, -60.0, 0.5);

    /// One monster pass; returns (attempts above y 0 in the core band, in the high band, in the Deep).
    fn pass(w: &mut World, players: Vec<(f64, f64, f64)>) -> (usize, usize, usize) {
        w.players = players;
        w.spawn_trace.clear();
        w.natural_spawner_tick(true, false, false);
        let t = &w.spawn_trace;
        (t.iter().filter(|a| (0..256).contains(&a.2)).count(), t.iter().filter(|a| a.2 >= 256).count(), t.iter().filter(|a| a.2 < 0).count())
    }

    #[test]
    fn only_a_player_above_means_no_attempts_in_the_deep() {
        let mut w = world(true);
        let (core, high, deep) = pass(&mut w, vec![ABOVE]);
        assert!(core > 0 && high > 0, "the surface and the high band spawn: {core} {high}");
        assert_eq!(deep, 0);
    }

    #[test]
    fn only_a_player_in_the_deep_means_no_attempts_above() {
        let mut w = world(true);
        let (core, high, deep) = pass(&mut w, vec![BELOW]);
        assert_eq!((core, high), (0, 0));
        assert!(deep > 0);
    }

    #[test]
    fn both_kinds_of_players_spawn_in_both_and_a_chunk_near_one_kind_only_does_that_part() {
        let mut w = world(true);
        let (core, high, deep) = pass(&mut w, vec![ABOVE, BELOW]);
        assert!(core > 0 && high > 0 && deep > 0, "{core} {high} {deep}");
        // two players on the same chunk: the same inner chunks as one player, each part once per inner chunk
        let inner = (2 * (RADIUS + 1) - 1).pow(2) as usize;
        assert_eq!(core, inner);
        assert_eq!(deep, inner);
        // far apart: the Deep player's chunks get Deep attempts only, the surface player's the surface ones
        let mut w = world(true);
        w.players = vec![(-64.0 + 0.5, 64.0, 0.5), (64.0 + 0.5, -60.0, 0.5)];
        w.spawn_trace.clear();
        w.natural_spawner_tick(true, false, false);
        for &(_, x, y, _) in w.spawn_trace.iter() {
            if y < 0 {
                assert!(x >= 32, "a Deep attempt next to the Deep player: x {x}");
            } else {
                assert!(x < 0, "a surface attempt next to the surface player: x {x}");
            }
        }
        assert!(w.spawn_trace.iter().any(|a| a.2 < 0) && w.spawn_trace.iter().any(|a| a.2 >= 0));
    }

    #[test]
    fn each_part_is_capped_by_its_own_cap_and_its_own_mobs() {
        let zombie = |w: &mut World, x: f64, y: f64| {
            let m = w.new_animal(MobKind::Zombie, x, y, 0.5);
            assert!(w.add_entity(Entity::PathMob(Box::new(m))));
        };
        // the Deep's cap 0: only the surface spawns, though both kinds of players are there
        let mut w = world(true);
        w.mob_caps.deep_monster = 0;
        let (core, _, deep) = pass(&mut w, vec![ABOVE, BELOW]);
        assert!(core > 0 && deep == 0);
        // the surface cap 0: only the Deep
        let mut w = world(true);
        w.mob_caps.monster = 0;
        let (core, high, deep) = pass(&mut w, vec![ABOVE, BELOW]);
        assert!(core == 0 && high == 0 && deep > 0);
        // counted apart: zombies in the Deep fill the Deep's cap (1 * 25 / 256 = 0: any count above 0), not the surface's
        let mut w = world(true);
        w.mob_caps.deep_monster = 1;
        zombie(&mut w, 100.5, -60.0);
        assert_eq!(w.category_counts_by_region(Category::Monster), (0, 1));
        let (core, _, deep) = pass(&mut w, vec![ABOVE, BELOW]);
        assert!(core > 0 && deep == 0, "{core} {deep}");
        // and the other way: a zombie above fills the surface's cap and leaves the Deep's alone
        let mut w = world(true);
        w.mob_caps.monster = 1;
        zombie(&mut w, 100.5, 70.0);
        assert_eq!(w.category_counts_by_region(Category::Monster), (1, 0));
        let (core, high, deep) = pass(&mut w, vec![ABOVE, BELOW]);
        assert!(core == 0 && high == 0 && deep > 0);
    }

    #[test]
    fn the_cap_scales_with_the_chunks_of_its_own_players() {
        // one player above, one in the Deep, far apart: 7 x 7 chunks each (r = 3), so a cap of 70 allows 70 * 49 / 256 = 13
        let mut w = world(true);
        w.mob_caps.deep_monster = 70;
        for i in 0..14 {
            let m = w.new_animal(MobKind::Zombie, 100.5, -60.0, i as f64 + 0.5);
            assert!(w.add_entity(Entity::PathMob(Box::new(m))));
        }
        let (_, _, deep) = pass(&mut w, vec![ABOVE, (48.5, -60.0, 0.5)]);
        assert_eq!(deep, 0, "14 > 13 in the Deep");
        let mut w = world(true);
        for i in 0..13 {
            let m = w.new_animal(MobKind::Zombie, 100.5, -60.0, i as f64 + 0.5);
            assert!(w.add_entity(Entity::PathMob(Box::new(m))));
        }
        let (_, _, deep) = pass(&mut w, vec![ABOVE, (48.5, -60.0, 0.5)]);
        assert!(deep > 0, "13 is not above 13");
    }

    #[test]
    fn switched_off_every_player_gets_both_parts_as_before() {
        let mut w = world(false);
        let (core, high, deep) = pass(&mut w, vec![ABOVE]);
        assert!(core > 0 && high > 0 && deep > 0);
        let mut w = world(false);
        let (core, _, deep) = pass(&mut w, vec![BELOW]);
        assert!(core > 0 && deep > 0, "the player's depth does not matter");
    }

    #[test]
    fn a_world_without_a_deep_is_vanilla_whatever_the_setting_says() {
        for deep_cap in [true, false] {
            let mut a = World::new(true);
            a.simulation_distance = RADIUS;
            a.mob_caps.deep_cap = deep_cap;
            assert!(!a.deep_cap_active(), "vanilla bounds: no Deep");
            let mut b = World::new(true);
            b.simulation_distance = RADIUS;
            b.mob_caps.deep_cap = !deep_cap;
            for w in [&mut a, &mut b] {
                for cx in -3..=3 {
                    for cz in -3..=3 {
                        w.insert_chunk(Chunk::empty(cx, cz));
                    }
                }
                w.players = vec![ABOVE];
                w.natural_spawner_tick(true, false, false);
            }
            // (the same draws in the same order: the same trace, and the same Random state afterwards)
            assert_eq!(a.spawn_trace, b.spawn_trace);
            assert_eq!(a.random.next_int_bounded(1 << 30), b.random.next_int_bounded(1 << 30));
        }
    }

    #[test]
    fn nobody_in_the_world_or_unloaded_chunks_do_not_crash() {
        let mut w = world(true);
        assert_eq!(pass(&mut w, vec![]), (0, 0, 0));
        // a Deep player over chunks nobody loaded: the attempts find no band and spawn nothing
        let mut w = World::new(true);
        w.set_bounds(WorldBounds::TALL);
        w.simulation_distance = 1;
        let (core, high, deep) = pass(&mut w, vec![(1000.5, -60.0, 1000.5)]);
        assert_eq!((core, high, deep), (0, 0, 0));
    }
}

#[cfg(test)]
mod witch_spawn_tests {
    //! `bp_witch_spawn`: the overworld's monster list has the witch at weight 1 with the switch on, and is the vanilla list with it off.
    use super::*;
    use mc_backports::{Backports, Feature};

    fn world(on: bool, dimension: i32) -> World {
        let mut w = World::new(true);
        w.dimension = dimension;
        w.backports = if on { Backports::none().with(Feature::WitchSpawn, true) } else { Backports::none() };
        w.seed_unpinned(11);
        let mut c = Chunk::empty(0, 0);
        c.biomes.iter_mut().for_each(|b| *b = 1);
        w.chunks.insert((0, 0), c);
        w
    }

    /// The names (with weights) one position can pick: found by many picks.
    fn picks(w: &mut World, n: usize) -> std::collections::BTreeMap<&'static str, usize> {
        let mut m = std::collections::BTreeMap::new();
        for _ in 0..n {
            *m.entry(w.pick_spawn_entry(Category::Monster, 1, 70, 1).expect("an entry").0).or_insert(0) += 1;
        }
        m
    }

    #[test]
    fn the_list_has_the_witch_at_weight_one_with_the_switch_and_is_vanilla_without() {
        // the pick (`WeightedPicker`) draws one `World.random` int below the total: 52 with the witch, 51 without
        let vanilla = super::spawn_entries(Category::Monster, 1);
        assert!(!vanilla.iter().any(|e| e.0 == "Witch"));
        let mut off = world(false, 0);
        assert!(!picks(&mut off, 3000).contains_key("Witch"));
        // a seeded run with it off is the vanilla run: the same picks as another world with no backports at all
        let (mut a, mut b) = (world(false, 0), world(false, 0));
        for _ in 0..200 {
            assert_eq!(a.pick_spawn_entry(Category::Monster, 1, 70, 1), b.pick_spawn_entry(Category::Monster, 1, 70, 1));
        }
        let mut on = world(true, 0);
        let mut total = 0;
        for e in vanilla.iter().chain(std::iter::once(&("Witch", 1, 1, 1))) {
            total += e.1;
        }
        assert_eq!(total, vanilla.iter().map(|e| e.1).sum::<i32>() + 1);
        let n = 20_000;
        let counts = picks(&mut on, n);
        let witches = counts["Witch"] as f64;
        let expect = n as f64 / total as f64;
        assert!((witches - expect).abs() < expect * 0.25, "witches {witches}, expected about {expect}");
        // the common mobs keep their share (10 of 52)
        for name in ["Zombie", "Skeleton", "Creeper", "Spider"] {
            let c = counts[name] as f64;
            let want = n as f64 * 10.0 / total as f64;
            assert!((c - want).abs() < want * 0.1, "{name}: {c} vs {want}");
        }
    }

    #[test]
    fn no_witch_in_the_nether_the_end_or_on_a_mushroom_island() {
        // the Nether and the End are other dimensions (their biomes 8 and 9)
        for (dim, biome) in [(-1, 8), (1, 9), (0, 14), (0, 15)] {
            let mut w = world(true, dim);
            w.chunks.get_mut(&(0, 0)).unwrap().biomes.iter_mut().for_each(|b| *b = biome);
            for _ in 0..2000 {
                if let Some(e) = w.pick_spawn_entry(Category::Monster, 1, 70, 1) {
                    assert_ne!(e.0, "Witch", "dimension {dim} biome {biome}");
                }
            }
        }
    }

    #[test]
    fn the_creature_list_never_gets_a_witch() {
        let mut w = world(true, 0);
        for _ in 0..500 {
            if let Some(e) = w.pick_spawn_entry(Category::Creature, 1, 70, 1) {
                assert_ne!(e.0, "Witch");
            }
        }
    }
}

#[cfg(test)]
mod hut_tests {
    //! `OverworldChunkGenerator.getSpawnEntries` has the witch hut rule; `FlatChunkGenerator.getSpawnEntries` has none.
    use super::*;
    use crate::biome_layer::WorldGeneratorType;
    use crate::structure::{temple, Piece, StartKind, StructureStart};

    /// A world whose column (1, 1) is a swamp, with a witch hut start over (0..9, 64..69, 0..9).
    fn world_with_hut(flat: bool) -> World {
        let mut w = World::new(true);
        let mut source = ChunkSource::new(7, WorldGeneratorType::Default, true);
        let feature = source.structures.iter_mut().flatten().find(|f| f.kind == StartKind::Temple).expect("the temple feature");
        let piece = crate::structure::temple::TemplePiece::new(temple::Kind::WitchHut, &mc_jvm::JavaRandom::new(1), 0, 0);
        let mut start = StructureStart { kind: StartKind::Temple, chunk_x: 0, chunk_z: 0, pieces: vec![Piece::Temple(piece)], bounds: crate::structure::StructureBox::infinite(), valid: None };
        start.find_bounds();
        feature.push_start(start);
        w.source = Some(Box::new(source));
        w.seed_unpinned(7);
        let mut c = Chunk::empty(0, 0);
        c.biomes[1 << 4 | 1] = 6;
        w.chunks.insert((0, 0), c);
        w.generator_flat = flat;
        w
    }

    #[test]
    fn a_witch_hut_has_the_witch_list_only_in_the_normal_generator() {
        let mut w = world_with_hut(false);
        assert!(w.is_witch_hut(1, 65, 1), "the hut holds the cell");
        for _ in 0..30 {
            assert_eq!(w.pick_spawn_entry(Category::Monster, 1, 65, 1), Some(("Witch", 1, 1, 1)));
        }
        // the flat generator: the swamp's own list (zombies, spiders, ... and slimes)
        let mut w = world_with_hut(true);
        let names: std::collections::BTreeSet<_> = (0..300).filter_map(|_| w.pick_spawn_entry(Category::Monster, 1, 65, 1)).map(|e| e.0).collect();
        assert!(names.contains("Zombie") && names.contains("Spider") && names.contains("Slime"), "{names:?}");
    }
}
