//! Dimensions: the Nether as a second [`World`], and the statics vanilla's worlds share (counters and Randoms that are
//! fields of classes, not of a world), which move from one world to the other when the server switches between them.

use super::*;
use crate::entity::Entity;
use crate::math_helper::floor_d;

/// What every `ServerWorld` of the JVM shares: `Entity.nextNetworkId`, the entities' Random seed counter, `Math.random()`,
/// the oracle's item / TNT serials, the block objects' own Randoms and mutated bounds, `Item.random`, the `Collections.shuffle`
/// Random. (Entity ids are the port's, and must not repeat between worlds: the server finds players by them.)
#[derive(Clone, Debug)]
pub struct SharedStatics {
    next_entity_id: u64,
    next_network_id: i32,
    entity_randoms: i64,
    math_random: JavaRandom,
    item_serial: i64,
    tnt_serial: i64,
    container_randoms: HashMap<i32, JavaRandom>,
    block_bounds: BlockBounds,
    item_random: Option<JavaRandom>,
    enchant_random: Option<JavaRandom>,
    dispense_flags: (bool, bool),
    shuffle_random: JavaRandom,
    live_seed: Option<i64>,
    scoreboard: crate::scoreboard::Scoreboard,
    /// `LeavesBlock.decayRegion`'s centre cell: the one static array of the one `Block.LEAVES`, whatever world ticks.
    decay_center: i32,
}

impl World {
    /// Makes this world read and write the block bounds `b` holds (see [`BlockBounds`]): an integrated game's client and server worlds, which are
    /// one JVM's and so share the `Block` objects.
    pub fn share_block_bounds(&mut self, b: BlockBounds) {
        self.block_bounds = b;
    }

    /// The shared statics, as this world has them now.
    pub fn take_statics(&self) -> SharedStatics {
        SharedStatics {
            next_entity_id: self.next_entity_id,
            next_network_id: self.next_network_id,
            entity_randoms: self.entity_randoms,
            math_random: self.math_random.clone(),
            item_serial: self.item_serial,
            tnt_serial: self.tnt_serial,
            container_randoms: self.container_randoms.clone(),
            block_bounds: self.block_bounds.clone(),
            item_random: self.item_random.clone(),
            enchant_random: self.enchant_random.clone(),
            dispense_flags: (self.dispense_ignited, self.dispense_dyed),
            shuffle_random: self.shuffle_random.clone(),
            live_seed: self.live_seed,
            scoreboard: self.scoreboard.clone(),
            decay_center: self.decay_center,
        }
    }

    /// Makes this world carry on from the statics another world left.
    pub fn put_statics(&mut self, s: SharedStatics) {
        self.next_entity_id = s.next_entity_id;
        self.next_network_id = s.next_network_id;
        self.entity_randoms = s.entity_randoms;
        self.math_random = s.math_random;
        self.item_serial = s.item_serial;
        self.tnt_serial = s.tnt_serial;
        self.container_randoms = s.container_randoms;
        self.block_bounds = s.block_bounds;
        self.item_random = s.item_random;
        self.enchant_random = s.enchant_random;
        (self.dispense_ignited, self.dispense_dyed) = s.dispense_flags;
        self.shuffle_random = s.shuffle_random;
        self.live_seed = s.live_seed;
        self.scoreboard = s.scoreboard;
        self.decay_center = s.decay_center;
    }

    /// `dimension.getMinSpawnY()`: 50 in the End, else 4 in a superflat world (the level data is shared) and 64.
    pub fn min_spawn_y(&self) -> i32 {
        if self.dimension == 1 {
            50
        } else if self.generator_flat {
            4
        } else {
            64
        }
    }

    /// The Nether of a server whose overworld is `overworld` (`new ServerWorld(.., dimension -1)` with a
    /// `DerivedWorldData`): the overworld's time, spawn point, difficulty and game rules; its own chunk source
    /// (`NetherChunkGenerator`) and `World.random` (unseeded in vanilla: the oracle pins it, a live server seeds it).
    pub fn new_nether_of(overworld: &World, seed: i64, random_seed: i64) -> World {
        let mut w = World::new(false);
        // (the block objects are one set: this world's collision queries leave the bounds the overworld's read)
        w.block_bounds = overworld.block_bounds.clone();
        w.dimension = -1;
        w.generator_flat = overworld.generator_flat;
        w.yeets_water = true;
        let mut source = ChunkSource::new_nether(seed);
        // (`NetherChunkGenerator` ignores `mapFeaturesEnabled`: its fortress places even with "Generate Structures" off. Only a
        // Beta region world, an extension with no nether fortress, switches it off.)
        source.place_structures = overworld.source.as_ref().is_none_or(|s| s.beta.is_none());
        w.source = Some(Box::new(source));
        w.random.set_seed(random_seed);
        w.portal_forcer = super::portal::PortalForcer::new(seed);
        w.log_changes = true;
        w.populate_entities = true;
        w.difficulty = overworld.difficulty;
        w.spawn_animals = overworld.spawn_animals;
        w.spawn_npcs = overworld.spawn_npcs;
        w.nether_allowed = overworld.nether_allowed;
        w.pvp = overworld.pvp;
        w.dedicated = overworld.dedicated;
        w.spawn_monsters = overworld.spawn_monsters;
        w.do_mob_spawning = overworld.do_mob_spawning;
        w.mob_griefing = overworld.mob_griefing;
        w.enderman_griefing = overworld.enderman_griefing;
        w.snow_golem_damage = overworld.snow_golem_damage;
        w.set_mob_perf(overworld.mob_perf);
        w.deep_rules = overworld.deep_rules;
        w.game_rules = overworld.game_rules.clone();
        w.calendar = overworld.calendar;
        w.calendar_clock = overworld.calendar_clock;
        w.spawn_point = overworld.spawn_point;
        w.sync_time_from(overworld);
        w.put_statics(overworld.take_statics());
        // (vanilla makes the Nether at start-up: `World.initWeather` reads the overworld's data, which a `DerivedWorldData` shares)
        w.init_weather_from(overworld);
        w
    }

    /// The End of a server whose overworld is `overworld` (`new ServerWorld(.., dimension 1)` with a `DerivedWorldData`): the
    /// overworld's time, spawn point, difficulty and game rules; its own chunk source (`TheEndChunkGenerator`, no structures,
    /// no sky) and `World.random` (unseeded in vanilla: the oracle pins it, a live server seeds it).
    pub fn new_end_of(overworld: &World, seed: i64, random_seed: i64) -> World {
        let mut w = World::new(false);
        w.block_bounds = overworld.block_bounds.clone();
        w.dimension = 1;
        w.generator_flat = overworld.generator_flat;
        w.source = Some(Box::new(ChunkSource::new_end(seed)));
        w.random.set_seed(random_seed);
        w.portal_forcer = super::portal::PortalForcer::new(seed);
        w.log_changes = true;
        w.populate_entities = true;
        w.difficulty = overworld.difficulty;
        w.spawn_animals = overworld.spawn_animals;
        w.spawn_npcs = overworld.spawn_npcs;
        w.nether_allowed = overworld.nether_allowed;
        w.pvp = overworld.pvp;
        w.dedicated = overworld.dedicated;
        w.spawn_monsters = overworld.spawn_monsters;
        w.do_mob_spawning = overworld.do_mob_spawning;
        w.mob_griefing = overworld.mob_griefing;
        w.enderman_griefing = overworld.enderman_griefing;
        w.snow_golem_damage = overworld.snow_golem_damage;
        w.set_mob_perf(overworld.mob_perf);
        w.deep_rules = overworld.deep_rules;
        w.game_rules = overworld.game_rules.clone();
        w.calendar = overworld.calendar;
        w.calendar_clock = overworld.calendar_clock;
        w.spawn_point = overworld.spawn_point;
        w.sync_time_from(overworld);
        w.put_statics(overworld.take_statics());
        w.init_weather_from(overworld);
        w
    }

    /// `World.initWeather` of a dimension made at start-up: its `DerivedWorldData` answers `isRaining()` / `isThundering()` with the
    /// overworld's, so a server started while it rains has `rain = 1` (and `thunder = 1`) here for the whole run (`tickWeather` does
    /// nothing without sky: the gradients never change). The data's own flags stay clear (nothing here reads them).
    fn init_weather_from(&mut self, overworld: &World) {
        // (the extension `dry-nether-end`: the clear Nether and End this port had before; off is vanilla)
        if !overworld.dry_nether_end {
            self.weather.raining = overworld.weather.raining;
            self.weather.thundering = overworld.weather.thundering;
        }
        self.init_weather_and_darkness();
        self.weather.raining = false;
        self.weather.thundering = false;
    }

    /// `World.addEntity(player)` for a player that arrives from another dimension (the same entity: its network id and
    /// Random are kept, nothing is constructed): added whether or not its chunk is loaded (`getChunkAt` loads or generates
    /// it). The caller adds it to `players` / `player_ids`. Returns the world's id of the entity.
    pub fn add_player_entity(&mut self, mut e: Entity) -> u64 {
        let (cx, cz) = (floor_d(e.base().x / 16.0), floor_d(e.base().z / 16.0));
        self.chunk_at(cx, cz);
        self.next_entity_id += 1;
        e.base_mut().id = self.next_entity_id;
        let class = section_class::of(&e);
        self.section_add(e.base_mut(), class, cx, cz);
        let id = e.base().id;
        if self.log_changes {
            self.log_entity_added(e.base().network_id, "Player");
        }
        self.entity_order.push(id);
        self.entity_map.insert(id, e);
        self.entity_notify(EntityEvent::Added(id));
        id
    }

    /// What an entity that crosses over to another world still holds on to in this one (its targets, its mate, the golem it follows, the
    /// player it flees from: the same Java objects, alive, in this world at their own coordinates): every player, and the mobs and bats
    /// within 64 blocks of it.
    pub fn foreign_refs_of(&self, e: &Entity) -> Vec<(u64, Entity)> {
        let b = e.base();
        let area = crate::entity::Aabb::new(b.x - 64.0, b.y - 64.0, b.z - 64.0, b.x + 64.0, b.y + 64.0, b.z + 64.0);
        let mut ids = self.entities_in_box(None, &area);
        ids.extend(self.entity_map.iter().filter(|(_, e)| matches!(e, Entity::Player(_))).map(|(id, _)| *id));
        ids.sort_unstable();
        ids.dedup();
        ids.into_iter()
            .filter_map(|id| self.entity_map.get(&id).filter(|o| matches!(o, Entity::Player(_) | Entity::PathMob(_) | Entity::Bat(_))).map(|o| (id, o.clone())))
            .collect()
    }

    /// The village objects a mob that crosses over holds on to (`VillagerEntity.village`, a goal's `VillageDoor`, ...: arena indices
    /// of this world), with the doors of those villages: the same Java objects in the destination.
    pub fn village_refs_of(&self, e: &Entity) -> Option<VillageRefs> {
        let Entity::PathMob(m) = e else { return None };
        let mut c = m.clone();
        let (mut vs, mut ds): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
        visit_village_refs(&mut c, &mut |v| vs.push(*v), &mut |d| ds.push(*d));
        if vs.is_empty() && ds.is_empty() {
            return None;
        }
        vs.sort_unstable();
        vs.dedup();
        let mut villages = Vec::new();
        for v in vs {
            let village = self.villages.arena.get(v)?.clone();
            ds.extend(village.doors.iter().copied());
            villages.push((v, village));
        }
        ds.sort_unstable();
        ds.dedup();
        let doors = ds.into_iter().map(|d| self.villages.doors.get(d).map(|x| (d, x.clone()))).collect::<Option<Vec<_>>>()?;
        Some(VillageRefs { villages, doors })
    }

    /// [`World::village_refs_of`] arrives: the villages and doors go into this world's arenas, outside its list of live villages (they are
    /// never ticked or saved here, like a village that was annihilated), and the mob's indices point at them.
    pub fn adopt_village_refs(&mut self, e: &mut Entity, refs: Option<VillageRefs>) {
        let (Some(refs), Entity::PathMob(m)) = (refs, e) else { return };
        let mut door_map = HashMap::new();
        for (old, d) in refs.doors {
            self.villages.doors.push(d);
            door_map.insert(old, self.villages.doors.len() - 1);
        }
        let mut village_map = HashMap::new();
        for (old, mut v) in refs.villages {
            for d in v.doors.iter_mut() {
                *d = door_map[d];
            }
            self.villages.arena.push(v);
            village_map.insert(old, self.villages.arena.len() - 1);
        }
        visit_village_refs(m, &mut |v| *v = village_map[v], &mut |d| *d = door_map[d]);
    }

    /// What this world remembers of the entities that left it (their last positions, names and eye heights), for an entity that crosses
    /// over holding on to Java objects (a villager's mate that was killed, a skeleton's shooter): the same objects in the destination,
    /// with the position they had when they left. Only mobs, bats, throwables and arrows keep such references (an item or an orb does not).
    #[allow(clippy::type_complexity)]
    pub fn foreign_removed_of(&self, e: &Entity) -> Option<(Vec<(u64, (f64, f64, f64))>, Vec<(u64, &'static str)>, Vec<(u64, f32)>)> {
        if !matches!(e, Entity::PathMob(_) | Entity::Bat(_) | Entity::Thrown(_) | Entity::Arrow(_)) {
            return None;
        }
        Some((
            self.removed_order.iter().filter_map(|id| self.removed_positions.get(id).map(|p| (*id, *p))).collect(),
            self.removed_names.iter().map(|(k, v)| (*k, *v)).collect(),
            self.removed_eyes.iter().map(|(k, v)| (*k, *v)).collect(),
        ))
    }

    /// [`World::foreign_removed_of`] arrives: what this world knows for itself stays.
    #[allow(clippy::type_complexity)]
    pub fn adopt_foreign_removed(&mut self, r: Option<(Vec<(u64, (f64, f64, f64))>, Vec<(u64, &'static str)>, Vec<(u64, f32)>)>) {
        let Some((positions, names, eyes)) = r else { return };
        for (id, p) in positions {
            if !self.removed_positions.contains_key(&id) {
                self.remember_removed(id, p);
            }
        }
        for (id, n) in names {
            self.removed_names.entry(id).or_insert(n);
        }
        for (id, h) in eyes {
            self.removed_eyes.entry(id).or_insert(h);
        }
    }

    /// The entities of another world, as the mobs that cross over see them (see [`World::foreign_refs_of`]): ghosts of this world. A player
    /// that is in this world is the one this world has, not the source's copy.
    pub fn adopt_foreign_players(&mut self, refs: Vec<(u64, Entity)>) {
        for (id, e) in refs {
            self.bury(id, &e);
        }
        let mine: Vec<(i32, Entity)> = self.entity_map.values().filter(|e| matches!(e, Entity::Player(_))).map(|e| (e.base().network_id, e.clone())).collect();
        for (nid, e) in mine {
            self.refresh_ghost_player(nid, &e);
        }
    }

    /// A player whose `world` became this one without `World.addEntity` (leaving the End by a nether portal block:
    /// `PlayerManager.changeDimension` skips the placing for a source dimension of 1): it is in this world's map so the handler
    /// finds it, but in no list the world walks (no `entity_order`, no chunk section, no `players`, no event: no tracker
    /// knows it).
    pub fn add_limbo_player_entity(&mut self, mut e: Entity) -> u64 {
        self.next_entity_id += 1;
        e.base_mut().id = self.next_entity_id;
        let id = e.base().id;
        self.entity_map.insert(id, e);
        self.limbo_player_ids.push(id);
        id
    }

    /// `World.tickEntity(entity, false)`: the entity is not ticked; only its chunk bookkeeping runs (it moves to the
    /// chunk section its position is in, if that chunk is loaded).
    pub fn tick_entity_unforced(&mut self, id: u64) {
        let mut e = self.entity_map.remove(&id).expect("the entity");
        let class = section_class::of(&e);
        let b = e.base_mut();
        assert!(!(b.x.is_nan() || b.y.is_nan() || b.z.is_nan()), "an entity position became NaN");
        // (DEEP-ENTITIES: `section_add` stores the row clamped to 0..15, so the row compared with it is the clamped one: an entity below 0 or
        // above 255 of a world with bands was taken out of its list and put at the end of it every tick. With vanilla bounds it is vanilla's compare)
        let bands = !self.bounds.is_vanilla();
        let (cx, cy, cz) = (floor_d(b.x / 16.0), if bands { floor_d(b.y / 16.0).clamp(0, 15) } else { floor_d(b.y / 16.0) }, floor_d(b.z / 16.0));
        if !b.in_chunk || b.chunk_x != cx || b.chunk_y != cy || b.chunk_z != cz {
            if b.in_chunk && self.is_chunk_loaded_at(b.chunk_x, b.chunk_z) {
                let (ox, oy, oz) = (b.chunk_x, b.chunk_y, b.chunk_z);
                self.section_remove(id, ox, oy, oz);
            }
            if self.is_chunk_loaded_at(cx, cz) {
                self.section_add(b, class, cx, cz);
            } else {
                b.in_chunk = false;
            }
        }
        self.entity_map.insert(id, e);
    }

    /// What is left of the tick of a mob or an item that called `Entity.changeDimension` from its base tick: the call returns
    /// (the original has been placed in the destination, a copy made, and is flagged removed) and the tick goes on in THIS
    /// world - the destination: `PlayerManager.changeDimension` ends with `entity.setWorld(toWorld)` - at the position the
    /// `PortalForcer` gave it.
    pub fn resume_after_portal(&mut self, e: &mut Entity) {
        self.portal_resume = true;
        match e {
            Entity::PathMob(m) => self.animal_tick(m),
            Entity::Bat(b) => self.bat_tick(b),
            Entity::Item(i) => self.item_tick(i),
            Entity::Thrown(t) => self.thrown_tick(t),
            Entity::Arrow(a) => self.arrow_tick(a),
            Entity::XpOrb(o) => self.orb_tick(o),
            Entity::Boat(b) => self.boat_tick(b),
            Entity::Minecart(m) => self.minecart_tick(m),
            Entity::Firework(f) => self.firework_tick(f),
            Entity::Bobber(b) => self.bobber_tick(b),
            _ => unreachable!("only mobs, bats, items, throwables, arrows, orbs, vehicles, rockets and bobbers are carried over"),
        }
        self.portal_resume = false;
    }

    /// `Entity.changeDimension` queued for `e`: the entity as it is now goes over. Vanilla makes the copy (`Entities.createSilently`: the
    /// constructor takes the next entity Random seed, the next network id and its `Math.random()` calls) right there, in the middle of
    /// the entity loop, while the server here carries the entity over after the loop: for the kinds whose tick in the destination makes
    /// no entity the statics are taken now and the copy is read with them later ([`World::read_portal_copy`]). A client world only shows what the server tells it: nothing is made.
    pub(super) fn push_transfer(&mut self, e: Entity, to: i32) {
        // (`changeDimension` ticks the old object once in the destination before it makes the copy: an entity whose tick there can make
        // another one - falling sand that lands and drops its item - takes its ids first, so those kinds are left to the transfer, which
        // runs the same steps in that order; items, orbs, mobs and bats make none)
        let copy_first = matches!(e, Entity::Item(_) | Entity::XpOrb(_) | Entity::PathMob(_) | Entity::Bat(_));
        if !self.empty_for_missing && copy_first {
            if let Some(nbt) = crate::entity_nbt::write_entity(&e) {
                let before = (self.entity_randoms, self.next_network_id, self.math_random.clone());
                let (log_changes, log_sounds) = (self.log_changes, self.log_sounds);
                self.log_changes = false;
                self.log_sounds = false;
                let made = self.read_entity(&nbt);
                self.log_changes = log_changes;
                self.log_sounds = log_sounds;
                if made.is_some() {
                    self.portal_copies.insert(e.base().id, before);
                }
            }
        }
        self.pending_transfers.push((e, to));
    }

    /// The copy [`World::push_transfer`] reserved for the entity of world id `old_id` (`reserved`: what `portal_copies` held for it), made
    /// from `nbt`: constructed with the seed, network id and `Math.random()` state taken at the touch; the statics are left as they are
    /// now (the touch took them already).
    pub fn read_portal_copy(&mut self, reserved: Option<(i64, i32, JavaRandom)>, nbt: &crate::nbt::NbtCompound) -> Option<Entity> {
        let Some(at_touch) = reserved else { return self.read_entity(nbt) };
        let now = (self.entity_randoms, self.next_network_id, self.math_random.clone());
        (self.entity_randoms, self.next_network_id, self.math_random) = at_touch;
        let made = self.read_entity(nbt);
        (self.entity_randoms, self.next_network_id, self.math_random) = now;
        made
    }

    /// `Entity.baseTick`'s portal step called `changeDimension` for `e` (a throwable, an arrow, ...): the object as it is now
    /// goes over (its dimension is the destination at once), the caller's flags it removed and ends its tick; the
    /// transfer follows ([`World::pending_transfers`]).
    pub(super) fn queue_dimension_change(&mut self, e: Entity) {
        // (`Entity.changeDimension` does nothing for an entity that is already removed)
        if e.base().removed {
            return;
        }
        let to = if self.dimension == -1 { 0 } else { -1 };
        let mut e = e;
        e.base_mut().dimension = to;
        self.push_transfer(e, to);
    }

    /// `EndPortalBlock.onEntityCollision` called `Entity.changeDimension(1)` for `e` in the middle of its move: the End from the
    /// overworld or the Nether, the overworld from the End. The object as it is now goes over (its dimension is the destination
    /// at once); the caller flags it removed and ends its tick (what is left of the tick in the destination is not run).
    pub(super) fn queue_end_portal_change(&mut self, e: Entity) {
        // (`Entity.changeDimension` does nothing for an entity that is already removed: a second touch in the same tick)
        if e.base().removed {
            return;
        }
        let to = if self.dimension == 1 { 0 } else { 1 };
        let mut e = e;
        if let Some(fire) = self.move_fire_before.take() {
            // (the copy is made in the middle of `Entity.move`, before its fire step)
            e.base_mut().on_fire_timer = fire;
        }
        e.base_mut().move_only_tail = self.piston_moving_entity;
        e.base_mut().dimension = to;
        self.push_transfer(e, to);
    }

    /// What is left of the tick of an entity that touched an end portal block, run in THIS world, the destination: `changeDimension(1)`
    /// returns into the middle of `Entity.checkBlockCollisions` (called from `Entity.move`) with `Entity.world` the destination. The loop
    /// goes on over the cells of the old bounds, now read from the destination (a chunk that is not loaded there is loaded or generated by
    /// the read) and collided with; then the rest of the move (`isInWaterOrRain`, the fire source check) and, for a mob, its
    /// `collideWithNearbyEntities` act on the destination too. The old object (flagged removed, at the position `PlayerManager.changeDimension`
    /// gave it) is thrown away afterwards; the copy is there already.
    ///
    /// An entity a piston was moving (`move_only_tail`) has no tick of its own going on: only the rest of that `Entity.move` runs.
    pub fn end_portal_tail(&mut self, e: &mut Entity) {
        let move_only = e.base().move_only_tail;
        let rest = std::mem::take(&mut e.base_mut().portal_rest);
        let mut damage = Vec::new();
        for (x, y, z) in rest {
            self.block_collision_at(e.base_mut(), x, y, z, &mut damage);
        }
        // (the old object is removed: a second end portal block does nothing)
        damage.retain(|d| *d != crate::entity::HazardOp::EndPortal);
        if self.end_portal_tail_plain(e, &mut damage, move_only) {
            return;
        }
        if let Entity::Bobber(b) = e {
            // FishingBobberEntity.tick after the move: the rest of Entity.move in the destination (what the cells did, the fire step,
            // the fizz), then the angles, the water slices, the bite
            self.end_portal_bobber_move_tail(b, damage);
            if move_only {
                return;
            }
            return self.bobber_after_move(b, None);
        }
        let (base, living) = match e {
            Entity::PathMob(m) => (&mut m.base, &mut m.living),
            Entity::Bat(b) => (&mut b.base, &mut b.living),
            Entity::Minecart(m) => {
                // (`setPositionAndAngles` sets the previous position and angles too: nothing moved since the placing)
                (m.last_x, m.last_y, m.last_z) = (m.base.x, m.base.y, m.base.z);
                (m.last_yaw, m.last_pitch) = (m.base.yaw, m.pitch);
                if move_only {
                    return;
                }
                return self.minecart_tick_rest(m);
            }
            Entity::Boat(b) => {
                (b.last_x, b.last_y, b.last_z) = (b.base.x, b.base.y, b.base.z);
                (b.last_yaw, b.last_pitch) = (b.base.yaw, b.pitch);
                if move_only {
                    return;
                }
                let speed = b.pre_move_speed;
                return self.boat_tick_rest(b, speed);
            }
            _ => return,
        };
        self.end_portal_mob_tail(base, living, damage);
        if living.pushes && !move_only {
            self.push_away_colliding(base, living);
        }
    }

    /// The tail of the kinds with nothing alive about them (an item, an orb, a rocket, a falling block, a primed TNT, an arrow): the rest of the
    /// move (the fire step, the fizz) with what the cells did (`damage`), then the rest of the tick, all in this world, the destination; true
    /// when `e` is one of them. What the old object does to itself is lost with it; what it does to the world (a sound, an explosion, a block
    /// set or removed, a chunk read) is the destination's.
    fn end_portal_tail_plain(&mut self, e: &mut Entity, damage: &mut Vec<crate::entity::HazardOp>, move_only: bool) -> bool {
        match e {
            Entity::Item(_) | Entity::XpOrb(_) | Entity::FallingBlock(_) | Entity::PrimedTnt(_) | Entity::Firework(_) => {}
            // a piston's move of the others: the rest of the move is all there is (they have no tick going on here)
            Entity::Arrow(_) | Entity::Thrown(_) | Entity::Fireball(_) | Entity::EnderEye(_) if move_only => {
                self.piston_rest_of_move(e, std::mem::take(damage));
                return true;
            }
            // (an arrow's `checkBlockCollisions` is the last thing it does, and damage does nothing to it; one that stuck in the end portal
            // block - `in_ground`, which a flying arrow is not - still has its flight step and its block collisions to do, in the End)
            Entity::Arrow(a) => {
                if a.in_ground {
                    let (lx, lz) = (a.base.x, a.base.z);
                    self.arrow_tick_rest(a, lx, lz);
                }
                return true;
            }
            _ => return false,
        }
        let fizz = self.end_portal_move_fire(e.base_mut(), damage);
        let damage = std::mem::take(damage);

        let (x, y, z) = (e.base().x, e.base().y, e.base().z);
        match e {
            Entity::Item(it) => {
                // (`setPositionAndAngles` set `lastX` too: the item has not moved from the block it was in)
                if !self.item_move_after(it, damage, fizz, x, z) && !move_only {
                    self.item_tick_rest(it, x, y, z);
                }
            }
            Entity::XpOrb(o) => {
                if !self.orb_move_after(o, damage, fizz, x, z) && !move_only {
                    self.orb_tick_rest(o);
                }
            }
            Entity::FallingBlock(f) if move_only => drop(self.falling_move_after(f, damage, fizz, x, z)),
            Entity::PrimedTnt(t) if move_only => drop(self.tnt_move_after(t, damage, fizz, x, z)),
            Entity::Firework(f) if move_only => drop(self.firework_move_ops(f, damage, fizz, x, z)),
            Entity::FallingBlock(f) => self.falling_tick_rest(f, damage, fizz, x, z),
            Entity::PrimedTnt(t) => self.tnt_tick_rest(t, damage, fizz, x, z),
            Entity::Firework(f) => self.firework_move_after(f, damage, fizz, x, z),
            _ => unreachable!(),
        }
        true
    }

    /// The rest of the `Entity.move` a piston gave an arrow, a thrown item, a fireball or an eye of ender that touched an end portal block, run in
    /// the destination (`damage`: what the cells after the portal block did): the nether portal block marks it, a cactus or fire is
    /// `Entity.takeDamage` (a small fireball and a wither skull take none), the fire source check and the fizz of a burning one put out.
    fn piston_rest_of_move(&mut self, e: &mut Entity, mut damage: Vec<crate::entity::HazardOp>) {
        let (base, random, hurts) = match e {
            Entity::Arrow(a) => (&mut a.base, &mut a.random, true),
            Entity::Thrown(a) => (&mut a.base, &mut a.random, true),
            Entity::Fireball(a) => (&mut a.base, &mut a.random, !(a.small || a.wither)),
            Entity::EnderEye(a) => (&mut a.base, &mut a.random, true),
            _ => unreachable!("a piston-moved kind"),
        };
        let fizz = self.end_portal_move_fire(base, &mut damage);
        // (`setPositionAndAngles` set `lastX` too: the entity has not moved from the block it was in)
        let (x, z) = (base.x, base.z);
        for op in damage {
            match op {
                crate::entity::HazardOp::Portal => base.on_portal_block_collision(x, z),
                crate::entity::HazardOp::EndPortal => {}
                _ => base.damaged |= hurts && !base.invulnerable,
            }
        }
        if fizz {
            let pitch = 1.6f32 + (random.next_float() - random.next_float()) * 0.4f32;
            let (sx, sy, sz) = (base.x, base.y - base.eye_height as f64, base.z);
            self.entity_notify(EntityEvent::Sound { name: "random.fizz", x: sx, y: sy, z: sz, volume: 0.7f32, pitch, except: None });
        }
    }

    /// The fire step of `Entity.move`, run in the destination of an end portal for an entity that has no fire resistance logic of its own:
    /// touching a fire source costs 1 (a `Fire` op for the caller), a burning entity in water or rain is put out (the fizz: true).
    fn end_portal_move_fire(&mut self, base: &mut crate::entity::EntityBase, damage: &mut Vec<crate::entity::HazardOp>) -> bool {
        let wet = base.in_water
            || self.is_raining_at(floor_d(base.x), floor_d(base.y), floor_d(base.z))
            || self.is_raining_at(floor_d(base.x), floor_d(base.y + base.height as f64), floor_d(base.z));
        let contact = self.contains_fire_source(&base.shape.contract(0.001, 0.001, 0.001));
        if contact && !base.immune_to_fire {
            damage.push(crate::entity::HazardOp::Fire);
        }
        Self::move_tail_fire(base, contact, wet, 0)
    }

    /// The end of `Entity.move` of a fishing bobber after `checkBlockCollisions`, run in the destination of an end portal: what the rest of
    /// the cells did (`damage`: a cactus or a fire is `Entity.takeDamage`, which only marks the bobber damaged; a nether portal block
    /// marks it in a portal, with `lastX` / `lastZ` its own position: `changeDimension` set them with `setPositionAndAngles`), then
    /// `isInWaterOrRain` (which loads the chunk the bobber stands in when it rains there), the fire source check (`takeFireDamage(1)`, the
    /// fire timer) and the fizz of a burning bobber put out (its own Random).
    fn end_portal_bobber_move_tail(&mut self, t: &mut crate::entity::BobberEntity, mut damage: Vec<crate::entity::HazardOp>) {
        let e = &mut t.base;
        let wet = t.in_water || self.is_raining_at(floor_d(e.x), floor_d(e.y), floor_d(e.z)) || self.is_raining_at(floor_d(e.x), floor_d(e.y + e.height as f64), floor_d(e.z));
        let contact = self.contains_fire_source(&e.shape.contract(0.001, 0.001, 0.001));
        if contact && !e.immune_to_fire {
            damage.push(crate::entity::HazardOp::Fire);
        }
        let fizz = Self::move_tail_fire(e, contact, wet, 0);
        for op in damage {
            match op {
                crate::entity::HazardOp::Portal => {
                    let (lx, lz) = (e.x, e.z);
                    e.on_portal_block_collision(lx, lz);
                }
                crate::entity::HazardOp::EndPortal => {}
                _ => e.damaged |= !e.invulnerable,
            }
        }
        if fizz {
            let pitch = 1.6f32 + (t.random.next_float() - t.random.next_float()) * 0.4f32;
            self.living_sound(&t.base, "random.fizz", 0.7f32, pitch);
        }
    }

    /// What the rest of `Entity.move` does to a mob (or a bat) in the destination of an end portal, as `living_move_by` does it after the block
    /// collisions: what the rest of the cells did (`damage`: a cactus pricks it, a nether portal block marks it), the fire source check
    /// (`takeFireDamage(1)`) and the fire timer, the fizz of a burning mob in water. The old object takes it all (a hurt, its sound and
    /// status are the destination's: it was added to the End), then it is thrown away.
    fn end_portal_mob_tail(&mut self, base: &mut crate::entity::EntityBase, living: &mut crate::entity::LivingBase, mut damage: Vec<crate::entity::HazardOp>) {
        let fire_protection = super::protection::highest_level(&living.equipment, 1);
        let wet = living.in_water
            || self.is_raining_at(floor_d(base.x), floor_d(base.y), floor_d(base.z))
            || self.is_raining_at(floor_d(base.x), floor_d(base.y + base.height as f64), floor_d(base.z));
        let contact = self.contains_fire_source(&base.shape.contract(0.001, 0.001, 0.001));
        if contact && !base.immune_to_fire {
            damage.push(crate::entity::HazardOp::Fire);
        }
        for op in damage {
            match op {
                crate::entity::HazardOp::Portal => base.on_portal_block_collision(living.last_x, living.last_z),
                crate::entity::HazardOp::EndPortal => {}
                other => {
                    if other == crate::entity::HazardOp::Fire {
                        living.damage_flags = crate::entity::DamageFlags::FIRE;
                    }
                    Self::living_take_damage(self, base, living, 1.0, false, false, None);
                }
            }
        }
        if Self::move_tail_fire(base, contact, wet, fire_protection) {
            let pitch = 1.6f32 + (living.random.next_float() - living.random.next_float()) * 0.4f32;
            if living.sends_sounds {
                self.living_sound(base, "random.fizz", 0.7f32, pitch);
            }
        }
    }

    /// How many chunks are loaded (statistics for the tests).
    pub fn loaded_chunk_count(&self) -> usize {
        self.chunks.len()
    }

    /// The positions of the loaded chunks, sorted (ART-MANAGE M5: the Custom Art scan reads these from memory, a few a tick, instead of the stale region files).
    pub fn loaded_chunk_keys(&self) -> Vec<(i32, i32)> {
        let mut keys: Vec<(i32, i32)> = self.chunks.keys().copied().collect();
        keys.sort_unstable();
        keys
    }

    /// `ReadOnlyServerWorld`: the time comes from the overworld's data.
    pub fn sync_time_from(&mut self, overworld: &World) {
        self.time = overworld.time;
        self.day_time = overworld.day_time;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::ItemEntity;
    use crate::item::ItemStack;

    fn item() -> Entity {
        Entity::Item(ItemEntity::new(0.5, 64.0, 0.5, ItemStack::new(1, 1, 0)))
    }

    /// A server started while it rains: the Nether and the End made at start-up take the overworld's rain and thunder (vanilla, extension
    /// `dry-nether-end` off) or stay dry (extension on); a clear overworld leaves both clear either way.
    #[test]
    fn the_nether_and_end_take_the_start_up_rain_unless_the_extension_keeps_them_dry() {
        for (dry, raining, thundering) in [(false, true, true), (false, true, false), (true, true, true), (false, false, false), (true, false, false)] {
            let mut w = World::new(false);
            w.weather.raining = raining;
            w.weather.thundering = thundering;
            w.init_weather_and_darkness();
            w.dry_nether_end = dry;
            let nether = World::new_nether_of(&w, 3, 5);
            let end = World::new_end_of(&w, 3, 5);
            for (name, d) in [("nether", &nether), ("end", &end)] {
                assert_eq!(d.is_raining(), raining && !dry, "{name}: dry {dry}, raining {raining}");
                assert_eq!(d.weather.rain, if raining && !dry { 1.0 } else { 0.0 }, "{name} rain gradient");
                assert_eq!(d.weather.thunder, if raining && thundering && !dry { 1.0 } else { 0.0 }, "{name} thunder gradient");
            }
        }
    }

    /// `Entity.changeDimension(1)` of an end portal block: the End from the overworld and the Nether, the overworld from the End;
    /// the entity's `dimension` is the destination at once (D228 mutants: transfer direction, the dimension assignment).
    #[test]
    fn end_portal_change_direction_and_dimension() {
        for (from, to) in [(0, 1), (-1, 1), (1, 0)] {
            let mut w = World::new(false);
            w.dimension = from;
            w.queue_end_portal_change(item());
            assert_eq!(w.pending_transfers.len(), 1, "from {from}");
            let (e, dest) = &w.pending_transfers[0];
            assert_eq!(*dest, to, "from {from}");
            assert_eq!(e.base().dimension, to, "from {from}");
        }
    }

    /// An entity that is already removed does not change dimension.
    #[test]
    fn portal_change_ignores_removed() {
        let mut w = World::new(false);
        let mut e = item();
        e.base_mut().removed = true;
        w.queue_end_portal_change(e.clone());
        w.queue_dimension_change(e);
        assert!(w.pending_transfers.is_empty());
    }

    /// The Nether portal: overworld -> Nether, Nether -> overworld.
    #[test]
    fn nether_portal_change_direction_and_dimension() {
        for (from, to) in [(0, -1), (-1, 0)] {
            let mut w = World::new(false);
            w.dimension = from;
            w.queue_dimension_change(item());
            let (e, dest) = &w.pending_transfers[0];
            assert_eq!((*dest, e.base().dimension), (to, to), "from {from}");
        }
    }
}

/// The village objects of a world a mob holds on to: [`World::village_refs_of`].
#[derive(Clone, Debug)]
pub struct VillageRefs {
    villages: Vec<(usize, crate::village::Village)>,
    doors: Vec<(usize, crate::village::VillageDoor)>,
}

/// Every arena index of a village (`villages`) or of a village door (`doors`) the mob holds: its own village fields and the goals' doors.
fn visit_village_refs(m: &mut crate::entity::PathMob, villages: &mut dyn FnMut(&mut usize), doors: &mut dyn FnMut(&mut usize)) {
    use crate::entity::Goal;
    if let Some(v) = m.living.village.as_mut() {
        villages(v);
    }
    if let Some(v) = m.vil.village.as_mut() {
        villages(v);
    }
    for (_, g) in m.goals.goals.iter_mut() {
        match g {
            Goal::WanderThroughVillageAtNight { next_door, visited, .. } => {
                if let Some(d) = next_door.as_mut() {
                    doors(d);
                }
                visited.iter_mut().for_each(&mut *doors);
            }
            Goal::StayIndoors { door: Some(d), .. } | Goal::RestrictOpenDoor { door: Some(d) } => doors(d),
            Goal::VillagerMating { village: Some(v), .. } => villages(v),
            _ => {}
        }
    }
}
