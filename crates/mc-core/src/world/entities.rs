//! Entity ticking on the world (`World.tickEntities` / `tickEntity`, `ServerWorld`'s idle timeout), `Entity.move`
//! with block collisions (`World.getCollisions`, each block's `addCollisions` / `getCollisionShape`), and the ticking
//! entities ported so far (`FallingBlockEntity`), bug-for-bug.
//!
//! Not ported (panics): collision shapes whose bounds come from `updateShape` state (beds, chests, anvils, daylight
//! sensors) or other overrides not met yet (stairs, fences, doors, ...), entity collision boxes (boats, minecarts:
//! the oracle removes every generated entity before ticking), and blocks that react to entities in a way that can
//! change the world (pressure plates, tripwire, wooden buttons, detector rails, portals).

use crate::block_entity::BlockEntity;
use crate::chunk::BlockPos;
use crate::entity::PlayerEntity;
use super::*;
use crate::entity::{Aabb, Entity, EntityBase, FallingBlockEntity, ItemEntity};
use crate::item::ItemStack;
use crate::math_helper::{floor_d, sqrt_d};
use mc_jvm::JavaRandom;

/// One entry of a chunk section's entity list (`WorldChunk.entities[y]`): the entity's id and its class group.
///
/// The class never changes during an entity's life (the `Entity` variant is fixed), so a group is the subsequence of the
/// section list with that class, in the same order: a query that only wants one kind of entity (`section_class::PLAYER`
/// for a target selector, `BOAT` for the vehicle collisions) skips the other entries without looking them up (Lithium's
/// `chunk.entity_class_groups`).
#[derive(Clone, Copy, Debug)]
pub struct SectionEntry {
    pub id: u64,
    pub class: u8,
}

/// A chunk column's 16 section entity lists (`WorldChunk.entities`) with, per list, the union of the class groups in it
/// (`present`) and the union over the column (`any`): a box query skips a list (or the whole column) that holds no entry of
/// its mask without walking it (PERF-5, Lithium's `entity_class_groups` count check).
///
/// The lists are only changed through [`EntityColumn::push`] / [`EntityColumn::remove`], which keep the unions exact; the
/// type derefs to the plain lists for the readers.
#[derive(Clone, Debug)]
pub struct EntityColumn {
    lists: Vec<Vec<SectionEntry>>,
    present: [u8; 16],
    any: u8,
}

impl EntityColumn {
    pub fn new() -> Self {
        EntityColumn { lists: vec![Vec::new(); 16], present: [0; 16], any: 0 }
    }

    /// `List.add`: at the end of section `cy`'s list.
    pub fn push(&mut self, cy: usize, en: SectionEntry) {
        self.lists[cy].push(en);
        self.present[cy] |= en.class;
        self.any |= en.class;
    }

    /// `List.remove(Object)`: the first entry with this id in section `cy`'s list.
    pub fn remove(&mut self, cy: usize, id: u64) -> Option<SectionEntry> {
        let list = &mut self.lists[cy];
        let p = list.iter().position(|e| e.id == id)?;
        let en = list.remove(p);
        self.present[cy] = list.iter().fold(0, |m, e| m | e.class);
        self.any = self.present.iter().fold(0, |m, &c| m | c);
        Some(en)
    }

    /// Whether any list of the column holds an entry of the groups in `mask`.
    #[inline]
    pub fn has_any(&self, mask: u8) -> bool {
        self.any & mask != 0
    }

    /// Whether section `cy`'s list holds an entry of the groups in `mask`.
    #[inline]
    pub fn has(&self, cy: usize, mask: u8) -> bool {
        self.present[cy] & mask != 0
    }

    /// The unions recomputed from the lists (a consistency check).
    pub fn unions_are_exact(&self) -> bool {
        let p: Vec<u8> = self.lists.iter().map(|l| l.iter().fold(0, |m, e| m | e.class)).collect();
        p == self.present && self.any == p.iter().fold(0, |m, &c| m | c)
    }
}

impl Default for EntityColumn {
    fn default() -> Self {
        Self::new()
    }
}

impl std::ops::Deref for EntityColumn {
    type Target = Vec<Vec<SectionEntry>>;
    fn deref(&self) -> &Self::Target {
        &self.lists
    }
}

/// The class groups of [`SectionEntry`] (bits, so a query takes a union).
pub mod section_class {
    use crate::entity::Entity;
    pub const PLAYER: u8 = 1;
    /// `PathMob` and `Bat`.
    pub const MOB: u8 = 2;
    pub const BOAT: u8 = 4;
    pub const MINECART: u8 = 8;
    pub const ITEM: u8 = 16;
    pub const OTHER: u8 = 32;
    /// A second bit of the mobs a villager (or a creeper) flees from: zombies, zombie pigmen and ocelots (their kind never changes). Such an entry is `MOB | FLEE`, so every
    /// `MOB` query sees it as before; the flee goals scan with this bit alone and skip the sections that hold none (a village without a zombie: no scan).
    pub const FLEE: u8 = 64;
    /// A third bit of the hostile mobs (`targets::is_monster_kind`; their kind never changes either; SRV-PERF-4): such an entry is `MOB | MONSTER` (a zombie `MOB | FLEE | MONSTER`), so every
    /// `MOB` query sees it as before; the guards' and the village's monster scans use this bit alone and skip the lists of villagers and animals (a village without a monster: no walk).
    pub const MONSTER: u8 = 128;
    pub const ALL: u8 = 0xFF;

    /// The group of an entity.
    pub fn of(e: &Entity) -> u8 {
        match e {
            Entity::Player(_) => PLAYER,
            // (VOX-CLERIC-SUMMON: a spectral minion is a plain mob: not a monster, nothing flees from it)
            Entity::PathMob(m) if m.living.minion => MOB,
            Entity::PathMob(m) if matches!(m.kind, crate::entity::MobKind::Zombie | crate::entity::MobKind::ZombiePigman) => MOB | FLEE | MONSTER,
            Entity::PathMob(m) if matches!(m.kind, crate::entity::MobKind::Ocelot) => MOB | FLEE,
            Entity::PathMob(m) if crate::world::targets::is_monster_kind(m.kind) => MOB | MONSTER,
            Entity::PathMob(_) | Entity::Bat(_) => MOB,
            Entity::Boat(_) => BOAT,
            Entity::Minecart(_) => MINECART,
            Entity::Item(_) => ITEM,
            _ => OTHER,
        }
    }
}

/// How many left-the-world objects [`World::ghosts`] keeps.
const GHOST_LIMIT: usize = 2048;
/// How many entities [`World::removed_positions`] (with the names and eye heights) remembers: a goal, an arrow's shooter or a
/// tamed animal's owner holds the Java object for as long as it lives, which is not for ever (slice M1: the three tables grew by
/// every entity that left the world, ~50 bytes each, for as long as the server ran).
const REMOVED_LIMIT: usize = 16384;

/// What `Entity.move` wanted (`dx0` ..) and got after the collisions.
#[derive(Clone, Copy, Debug)]
pub(super) struct MoveResult {
    pub dx0: f64,
    pub dy0: f64,
    pub dz0: f64,
    pub dx: f64,
    pub dy: f64,
    pub dz: f64,
    /// `var20` of `Entity.move`: on the ground, sneaking, a player (the edge clamp; no walk distance or step sound this move).
    pub sneak_edge: bool,
}

/// How many entries [`World::entity_add_log`] keeps.
const ENTITY_ADD_LOG_CAP: usize = 1 << 16;

impl World {
    /// Appends to [`World::entity_add_log`] (a debugging aid for the tests). A server runs with `log_changes` on for its
    /// whole life and nothing there drains the log, so it keeps the newest entries: when [`ENTITY_ADD_LOG_CAP`] are
    /// held, the oldest half goes.
    pub(super) fn log_entity_added(&mut self, network_id: i32, kind: &'static str) {
        if self.entity_add_log.len() >= ENTITY_ADD_LOG_CAP {
            self.entity_add_log.drain(..ENTITY_ADD_LOG_CAP / 2);
        }
        self.entity_add_log.push((network_id, kind));
    }

    /// The entities in `World.entities` order.
    pub fn entities(&self) -> impl Iterator<Item = &Entity> {
        self.entity_order.iter().map(|id| &self.entity_map[id])
    }

    /// `notifyEntityAdded` / `notifyEntityRemoved`: the server's entity tracker handles it now, unless the server's
    /// state is busy (inside one of its hooks: [`World::flush_entity_events`] runs after).
    pub fn entity_notify(&mut self, ev: EntityEvent) {
        if self.log_changes {
            self.entity_events.push(ev);
            self.flush_entity_events();
        } else if self.log_sounds && matches!(ev, EntityEvent::Sound { .. } | EntityEvent::WorldEvent { .. } | EntityEvent::GlobalEvent { .. } | EntityEvent::Particle { .. }) {
            self.heard.push(ev);
        }
    }

    /// After the server handled an entity event: a pin that waited for it is applied.
    pub fn after_entity_event(&mut self, ev: EntityEvent) {
        if let EntityEvent::Added(id) = ev {
            if let Some(i) = self.pending_rocket_items.iter().position(|p| p.0 == id) {
                let (_, stack) = self.pending_rocket_items.remove(i);
                self.firework_share_item(Some(id), &stack);
            }
            if let Some(i) = self.pending_ambient.iter().position(|&p| p == id) {
                self.pending_ambient.remove(i);
                self.entity_ambient_sound(id);
            }
            if let Some(i) = self.pending_pins.iter().position(|p| p.0 == id) {
                let (_, unpinned, serial) = self.pending_pins.remove(i);
                self.apply_pin(id, unpinned, serial);
            }
        }
    }

    /// Records the entity `id` (just pushed to `entity_order`) under its network id.
    pub(super) fn index_entity(&mut self, id: u64) {
        if let Some(e) = self.entity_map.get(&id) {
            // (the first of two with one network id is the one the old scan found)
            self.network_index.entry(e.base().network_id).or_insert(id);
        }
    }

    /// Drops the entity `id` (just taken out of `entity_order`) from the index; with a twin of the same network id the next one in the order takes its place.
    pub(super) fn unindex_entity(&mut self, id: u64) {
        let Some(nid) = self.entity_map.get(&id).map(|e| e.base().network_id) else { return };
        if self.network_index.get(&nid) == Some(&id) {
            self.network_index.remove(&nid);
            if let Some(twin) = self.entity_order.iter().copied().find(|t| self.entity_map.get(t).is_some_and(|e| e.base().network_id == nid)) {
                self.network_index.insert(nid, twin);
            }
        }
    }

    /// The entity of a network id among the world's ticking entities (the first of `entity_order` with it): what a scan of the order finds, in O(1).
    pub fn entity_by_network_id(&self, nid: i32) -> Option<u64> {
        let id = *self.network_index.get(&nid)?;
        self.entity_map.get(&id).is_some_and(|e| e.base().network_id == nid).then_some(id)
    }

    /// Before the server handles an event: a mob added while a packet handler ran and initialized at once is shown to the
    /// tracker as it was when it was added (vanilla's tracker handles the addition inside `addEntity`).
    pub fn begin_entity_event(&mut self, ev: EntityEvent) -> Option<(u64, Entity)> {
        match ev {
            EntityEvent::Added(id) => self.add_snapshots.remove(&id).and_then(|snap| self.entity_map.get_mut(&id).map(|live| (id, std::mem::replace(live, snap)))),
            _ => None,
        }
    }

    /// After the server handled the event: the mob as it is now.
    pub fn end_entity_event(&mut self, swapped: Option<(u64, Entity)>) {
        if let Some((id, live)) = swapped {
            self.entity_map.insert(id, live);
        }
    }

    /// Hands the queued entity events to the server, in order.
    pub fn flush_entity_events(&mut self) {
        if self.entity_events.is_empty() {
            return;
        }
        self.with_hooks(|h, w| {
            while !w.entity_events.is_empty() {
                let ev = w.entity_events.remove(0);
                let swapped = w.begin_entity_event(ev);
                h.entity_event(w, ev);
                w.end_entity_event(swapped);
                w.after_entity_event(ev);
            }
        });
    }

    /// Runs `f` with the server's hooks taken out of the world (`None` when the world has none). The hooks go back even when `f`
    /// panics (the panic goes on): a server that contains a panic (`catch_unwind`) still has its state afterwards.
    pub fn with_hooks<R>(&mut self, f: impl FnOnce(&mut dyn ServerHooks, &mut World) -> R) -> Option<R> {
        let mut h = self.hooks.take()?;
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&mut *h, self)));
        self.hooks = Some(h);
        match r {
            Ok(r) => Some(r),
            Err(e) => std::panic::resume_unwind(e),
        }
    }

    /// What is remembered of an entity that left the world (a living one may still be some arrow's shooter or attacker): its last
    /// position and, for a mob or a player, its display name.
    pub(super) fn note_removed(&mut self, id: u64, gone: &Entity) {
        self.remember_removed(id, (gone.base().x, gone.base().y, gone.base().z));
        let name = match gone {
            Entity::PathMob(c) => Some(super::hazards::path_mob_name(c)),
            Entity::Bat(b) => Some(super::hazards::bat_name(b)),
            Entity::Player(p) => Some(super::hazards::intern_name(&p.name)),
            _ => None,
        };
        if let Some(n) = name {
            self.removed_names.insert(id, n);
        }
        let eye = match gone {
            Entity::PathMob(c) => c.living.eye_height(&c.base),
            Entity::Bat(b) => b.living.eye_height(&b.base),
            Entity::Player(_) => 1.62f32,
            _ => 0.0f32,
        };
        self.removed_eyes.insert(id, eye);
        if matches!(gone, Entity::PathMob(c) if super::targets::is_monster_kind(c.kind) && !c.living.minion) {
            self.removed_monster.insert(id);
        }
    }

    /// Stores where the entity `id` was when it left, and forgets the oldest quarter of what is remembered when
    /// [`REMOVED_LIMIT`] is passed.
    pub(super) fn remember_removed(&mut self, id: u64, pos: (f64, f64, f64)) {
        self.mob_visibility.remove(&id);
        if self.removed_positions.insert(id, pos).is_none() {
            self.removed_order.push_back(id);
        }
        if self.removed_order.len() > REMOVED_LIMIT {
            for _ in 0..REMOVED_LIMIT / 4 {
                if let Some(old) = self.removed_order.pop_front() {
                    self.removed_positions.remove(&old);
                    self.removed_names.remove(&old);
                    self.removed_eyes.remove(&old);
                    self.removed_monster.remove(&old);
                }
            }
        }
    }

    /// Where the object of the removed entity `id` stands now (a respawned player's old object is moved by the new one's teleport).
    pub fn set_ghost_position(&mut self, id: u64, pos: (f64, f64, f64)) {
        self.remember_removed(id, pos);
        if let Some(g) = self.ghosts.get_mut(&id) {
            let b = g.base_mut();
            b.x = pos.0;
            b.y = pos.1;
            b.z = pos.2;
        }
    }

    /// [`World::set_ghost_position`] with the angles (`updatePositionAndAngles` on the object).
    pub fn set_ghost_pose(&mut self, id: u64, pos: (f64, f64, f64), yaw: f32, pitch: f32) {
        self.set_ghost_position(id, pos);
        if let Some(Entity::Player(g)) = self.ghosts.get_mut(&id) {
            g.base.yaw = yaw;
            g.living.pitch = pitch;
        }
    }

    /// A player that changed dimension is the same Java object, alive, now at its coordinates in the other world: that is what
    /// the mobs of this world that still hold it see (its later moves in the other world are not followed).
    pub fn ghost_changed_dimension(&mut self, id: u64, pos: (f64, f64, f64)) {
        self.set_ghost_position(id, pos);
        if let Some(g) = self.ghosts.get_mut(&id) {
            g.base_mut().removed = false;
        }
    }

    /// Whether the ghost of entity `id` is an object that went on alive through a portal (`setWorld`: its `world` is another one
    /// now), not one removed from this world (dead and respawned, or gone).
    pub fn ghost_went_through_portal(&self, id: u64) -> bool {
        self.ghosts.get(&id).is_some_and(|g| !g.base().removed)
    }

    /// An entity as a goal holding a Java reference to it sees it: the one in the world, else the object that left (see
    /// [`World::ghosts`]).
    pub(super) fn entity_or_ghost(&self, id: u64) -> Option<&Entity> {
        self.entity_map.get(&id).or_else(|| self.ghosts.get(&id))
    }

    /// [`World::entity_or_ghost`], mutable (a change to the object a goal holds, which nothing else sees).
    pub(super) fn entity_or_ghost_mut(&mut self, id: u64) -> Option<&mut Entity> {
        match self.entity_map.get_mut(&id) {
            Some(e) => Some(e),
            None => self.ghosts.get_mut(&id),
        }
    }

    /// Whether no entity has left the map (see [`World::ghosts`]).
    pub fn ghosts_is_empty(&self) -> bool {
        self.ghosts.is_empty()
    }

    /// The ghosts of the player with network id `nid` that are alive in another world become `e`: the object a goal holds is a player that went on in another world
    /// (its entity id there is not the one it has here).
    pub fn refresh_ghost_player(&mut self, nid: i32, e: &Entity) {
        for g in self.ghosts.values_mut() {
            // (a body removed from this world - dead and respawned: the new player keeps its network id - is another object)
            if matches!(g, Entity::Player(p) if p.base.network_id == nid && !p.base.removed) {
                *g = e.clone();
            }
        }
    }

    /// [`World::refresh_ghost_player`] for several players at once, `(network id, entity)` each in the order they are given (a network id
    /// given twice ends with the later entity, as the calls one after the other would): one walk of the ghosts instead of one per player.
    pub fn refresh_ghost_players(&mut self, players: &[(i32, &Entity)]) {
        for g in self.ghosts.values_mut() {
            let (nid, removed) = match g {
                Entity::Player(p) => (p.base.network_id, p.base.removed),
                _ => continue,
            };
            if removed {
                continue;
            }
            if let Some((_, e)) = players.iter().rev().find(|(n, _)| *n == nid) {
                *g = Entity::clone(e);
            }
        }
    }

    /// Remember the last state of a player or mob that is leaving the map.
    pub(super) fn bury(&mut self, id: u64, e: &Entity) {
        if !matches!(e, Entity::Player(_) | Entity::PathMob(_) | Entity::Bat(_)) {
            return;
        }
        if self.ghosts.insert(id, e.clone()).is_none() {
            self.ghost_order.push_back(id);
        }
        if self.ghost_order.len() > GHOST_LIMIT {
            for _ in 0..GHOST_LIMIT / 4 {
                if let Some(old) = self.ghost_order.pop_front() {
                    // (a villager that a player still trades with lives on in the open window: its object is kept)
                    if matches!(self.ghosts.get(&old), Some(Entity::PathMob(v)) if v.vil.customer.is_some()) {
                        self.ghost_order.push_back(old);
                    } else {
                        self.ghosts.remove(&old);
                    }
                }
            }
        }
    }

    /// `World.addEntity`: dropped where its chunk is not loaded; else added to its chunk's section list, then the
    /// entity list. An item entity then gets what vanilla leaves to `Math.random` and its unseeded `Random` pinned as
    /// the oracle does (ServerProbe.ItemPinner): the k-th item's yaw and x / z velocity from `new Random(9000 + k)`,
    /// its own Random seeded with k; the spawn is listed in [`World::item_spawns`].
    pub fn add_entity(&mut self, e: Entity) -> bool {
        self.add_entity_id(e).is_some()
    }

    /// [`World::add_entity`], returning the entity's world id (the `entity_map` key) when it was added.
    pub fn add_entity_id(&mut self, mut e: Entity) -> Option<u64> {
        // the spider of a jockey initialized before it (see `monster_initialize`): its constructor's id and seed were taken
        // already, so this add takes them back instead of new ones
        let jockey = match (&e, self.jockey_pending) {
            (Entity::PathMob(m), Some((rider, nid))) if m.base.rider == Some(rider) => Some((rider, nid)),
            _ => None,
        };
        if let Some((_, nid)) = jockey {
            self.jockey_pending = None;
            self.entity_randoms -= 1;
            self.next_network_id -= 1;
            self.preset_network_id = Some(nid);
        }
        // the same for an ocelot that made its kittens before it was added (`OcelotEntity.initialize` of a spawn egg's and a spawner's)
        if matches!(&e, Entity::PathMob(m) if m.kind == crate::entity::MobKind::Ocelot) {
            if let Some(nid) = self.ocelot_pending.take() {
                self.entity_randoms -= 1;
                self.next_network_id -= 1;
                self.preset_network_id = Some(nid);
            }
        }
        // the entity was constructed (its own Random took the next seed) whether or not adding succeeds
        self.entity_randoms += 1;
        // (an ender dragon's seven parts are entities too: seven more Randoms and network ids, after its own)
        let dragon_parts = matches!(&e, Entity::PathMob(m) if m.kind == crate::entity::MobKind::EnderDragon);
        if dragon_parts {
            self.entity_randoms += 7;
        }
        // (`Entity.<init>`: `dimension = world.dimension.id`; a player keeps what its file said)
        if !matches!(e, Entity::Player(_)) {
            e.base_mut().dimension = self.dimension;
        }
        e.base_mut().network_id = self.next_network_id;
        self.next_network_id += 1;
        if dragon_parts {
            self.next_network_id += 7;
        }
        // (a respawned player keeps its old id: the constructor still took the next one)
        if let Some(id) = self.preset_network_id.take() {
            e.base_mut().network_id = id;
        }
        // and its constructor's Math.random() calls were made (D73): they set the values the entity has when it is
        // added (an item's yaw and, unless the creator gave it a velocity, x / z velocity; a TNT's)
        let id = self.add_entity_constructed(e, true);
        // startRiding(spider), now that the spider has its key
        if let (Some(id), Some((rider, _))) = (id, jockey) {
            if let Some(Entity::PathMob(s)) = self.entity_map.get_mut(&rider) {
                s.base.vehicle = Some(id);
            }
        }
        id
    }

    /// `World.addEntity` of an entity that already exists (one carried over from another world, or just read from NBT with
    /// its constructor's effects made): the chunk check, the lists, the listeners; nothing is constructed.
    pub fn add_existing_entity(&mut self, e: Entity) -> Option<u64> {
        self.add_entity_constructed(e, false)
    }

    fn add_entity_constructed(&mut self, mut e: Entity, construct: bool) -> Option<u64> {
        self.assign_uuid(e.base_mut());
        match &mut e {
            _ if !construct => {}
            Entity::Item(it) => {
                let _bob = self.math_random.next_double();
                it.base.yaw = (self.math_random.next_double() * 360.0) as f32;
                let vx = (self.math_random.next_double() * 0.2f32 as f64 - 0.1f32 as f64) as f32 as f64;
                let vz = (self.math_random.next_double() * 0.2f32 as f64 - 0.1f32 as f64) as f32 as f64;
                if it.base.velocity_y == 0.2f32 as f64 && !it.velocity_set {
                    it.base.velocity_x = vx;
                    it.base.velocity_z = vz;
                }
            }
            Entity::FallingBlock(f) => {
                // (the constructor's `new Random()` took the seed `add_entity_id` has counted already: the fizz of a burning block put out and
                // an anvil's wear draw from it)
                f.random = mc_jvm::JavaRandom::new(self.entity_randoms - 1);
            }
            Entity::XpOrb(o) => {
                o.base.yaw = (self.math_random.next_double() * 360.0) as f32;
                o.base.velocity_x = ((self.math_random.next_double() * 0.2f32 as f64 - 0.1f32 as f64) as f32 * 2.0f32) as f64;
                o.base.velocity_y = ((self.math_random.next_double() * 0.2) as f32 * 2.0f32) as f64;
                o.base.velocity_z = ((self.math_random.next_double() * 0.2f32 as f64 - 0.1f32 as f64) as f32 * 2.0f32) as f64;
            }
            Entity::PrimedTnt(t) => {
                // (the constructor's `new Random()` took the seed `add_entity_id` has counted already)
                t.random = mc_jvm::JavaRandom::new(self.entity_randoms - 1);
                let a = (self.math_random.next_double() * std::f32::consts::PI as f64 * 2.0) as f32;
                t.base.velocity_x = (-(mc_jvm::java_math::sin(a as f64) as f32) * 0.02f32) as f64;
                t.base.velocity_z = (-(mc_jvm::java_math::cos(a as f64) as f32) * 0.02f32) as f64;
            }
            _ => {}
        }
        let unpinned_item_velocity = matches!(&e, Entity::Item(it) if it.base.velocity_y == 0.2f32 as f64);
        let (cx, cz) = (floor_d(e.base().x / 16.0), floor_d(e.base().z / 16.0));
        // (a player is added whether or not its chunk is loaded: `getChunkAt` loads or generates it)
        // (`World.addEntity`: `teleporting` also adds it whether or not its chunk is loaded)
        if (matches!(e, Entity::Player(_)) || e.base().teleporting) && self.source.is_some() {
            self.chunk_at(cx, cz);
        }
        if !self.is_chunk_loaded_at(cx, cz) {
            return None;
        }
        e.base_mut().id = match self.preset_entity_key.take() {
            Some(k) => k,
            None => {
                self.next_entity_id += 1;
                self.next_entity_id
            }
        };
        let class = section_class::of(&e);
        self.section_add(e.base_mut(), class, cx, cz);
        let id = e.base().id;
        if matches!(e, Entity::Minecart(_) | Entity::Boat(_)) {
            self.has_vehicles = true;
        }
        if self.log_changes {
            let kind = match &e {
                Entity::FallingBlock(_) => "FallingBlock",
                Entity::Item(_) => "Item",
                Entity::PrimedTnt(_) => "PrimedTnt",
                Entity::Firework(_) => "Firework",
                Entity::Thrown(_) => "Thrown",
                Entity::Bobber(_) => "Bobber",
                Entity::Arrow(_) => "Arrow",
                Entity::Fireball(_) => "Fireball",
                Entity::XpOrb(_) => "XpOrb",
                Entity::Bat(_) => "Bat",
                Entity::PathMob(_) => "PathMob",
                Entity::Player(_) => "Player",
                Entity::EnderEye(_) => "EnderEye",
                Entity::Crystal(_) => "Crystal",
                Entity::Minecart(_) => "Minecart",
                Entity::Boat(_) => "Boat",
                Entity::Hanging(_) => "Hanging",
            };
            self.log_entity_added(e.base().network_id, kind);
        }
        self.entity_order.push(id);
        self.entity_map.insert(id, e);
        self.index_entity(id);
        // the listeners run in order: the server's (entity tracker) sees the constructor's values; the oracle's
        // ItemPinner (registered after it) then pins the unseeded randomness
        self.entity_notify(EntityEvent::Added(id));
        // (the pinner's serial is taken now, in the order of the adds, as `notifyEntityAdded` runs the listeners inside `addEntity`; only its
        // effect waits for the server's listener when that one is still queued)
        let serial = self.reserve_pin(id);
        if self.entity_events.contains(&EntityEvent::Added(id)) {
            self.pending_pins.push((id, unpinned_item_velocity, serial));
        } else {
            self.apply_pin(id, unpinned_item_velocity, serial);
        }
        Some(id)
    }

    /// The oracle's ItemPinner counts the items (and the primed TNT) it pins in the order they are added: that serial, taken when the entity is
    /// added (`None`: not pinned).
    fn reserve_pin(&mut self, id: u64) -> Option<i64> {
        match self.entity_map.get(&id) {
            // (live play keeps the constructor's own `Math.random` angle: only the oracle pins it)
            Some(Entity::PrimedTnt(_)) if self.live_seed.is_some() => None,
            Some(Entity::PrimedTnt(_)) => {
                self.tnt_serial += 1;
                Some(self.tnt_serial - 1)
            }
            Some(Entity::Item(_)) => {
                self.item_serial += 1;
                Some(self.item_serial - 1)
            }
            _ => None,
        }
    }

    /// What the oracle's ItemPinner does after the server's listener saw an entity added (see `add_entity`), with the serial it took.
    fn apply_pin(&mut self, id: u64, unpinned_item_velocity: bool, serial: Option<i64>) {
        match self.entity_map.get_mut(&id) {
            Some(Entity::PrimedTnt(t)) if serial.is_some() => {
                // the constructor's Math.random angle, pinned: new Random(7000 + k), sin / cos as StrictMath
                let r = JavaRandom::new(7000 + serial.expect("a primed TNT's serial"));
                let a = (r.next_float() as f64 * std::f32::consts::PI as f64 * 2.0) as f32;
                t.base.velocity_x = (-(mc_jvm::java_math::sin(a as f64) as f32) * 0.02f32) as f64;
                t.base.velocity_z = (-(mc_jvm::java_math::cos(a as f64) as f32) * 0.02f32) as f64;
            }
            Some(Entity::Item(it)) => {
                // the k-th item's yaw and x / z velocity from new Random(9000 + k), its own Random seeded with k; the
                // velocity only if nothing set it before adding (a dispenser does: then velocity y is no longer 0.2F)
                let k = serial.expect("an item's serial");
                let r = JavaRandom::new(9000 + k);
                it.base.yaw = r.next_float() * 360.0f32;
                let vx = (r.next_double() * 0.2f32 as f64 - 0.1f32 as f64) as f32 as f64;
                let vz = (r.next_double() * 0.2f32 as f64 - 0.1f32 as f64) as f32 as f64;
                if unpinned_item_velocity {
                    it.base.velocity_x = vx;
                    it.base.velocity_z = vz;
                }
                it.random.set_seed(k);
                self.item_spawns.push((it.stack.id, it.stack.metadata, it.stack.size));
            }
            _ => {}
        }
        // what the creator added to the item's velocity after `addEntity` (a sheared sheep's wool) lands after the pin
        if let Some(i) = self.pending_item_deltas.iter().position(|d| d.0 == id) {
            let (_, dx, dy, dz) = self.pending_item_deltas.remove(i);
            if let Some(Entity::Item(it)) = self.entity_map.get_mut(&id) {
                it.base.velocity_x += dx;
                it.base.velocity_y += dy;
                it.base.velocity_z += dz;
            }
        }
    }

    /// `item.velocityX += dx` ... for an item entity the creator just added: at once when the oracle's pin already
    /// ran, else after it (see [`World::pending_pins`]).
    pub(super) fn add_item_velocity(&mut self, id: u64, dx: f64, dy: f64, dz: f64) {
        if self.pending_pins.iter().any(|p| p.0 == id) {
            self.pending_item_deltas.push((id, dx, dy, dz));
        } else if let Some(Entity::Item(it)) = self.entity_map.get_mut(&id) {
            it.base.velocity_x += dx;
            it.base.velocity_y += dy;
            it.base.velocity_z += dz;
        }
    }

    /// `World.addEntity` for an entity that was made from NBT (`read_entity`: its network id and Random seed were taken by its
    /// constructor already): the id when it was added (`teleporting` adds it whatever its chunk).
    pub fn add_read_entity(&mut self, e: Entity) -> Option<u64> {
        self.add_entity_constructed(e, false)
    }

    /// `World.loadEntities` for one entity read from a chunk's NBT: it is already in its chunk's lists (`WorldChunk.addEntity`
    /// ran when it was read); joins the world's list and is announced to the listeners.
    pub fn add_loaded_entity(&mut self, e: Entity) {
        self.add_loaded_entity_in(e, None);
    }

    /// [`World::add_loaded_entity`] into the chunk it was read from (`WorldChunk.addEntity` puts an entity in the chunk that
    /// loads it, whatever its position says: the original only logs "Wrong location!"); `None`: the chunk of its position.
    pub fn add_loaded_entity_in(&mut self, mut e: Entity, chunk: Option<(i32, i32)>) {
        self.assign_uuid(e.base_mut());
        self.next_entity_id += 1;
        e.base_mut().id = self.next_entity_id;
        let (cx, cz) = chunk.unwrap_or_else(|| (floor_d(e.base().x / 16.0), floor_d(e.base().z / 16.0)));
        let class = section_class::of(&e);
        self.section_add(e.base_mut(), class, cx, cz);
        let id = e.base().id;
        let unpinned = matches!(&e, Entity::Item(it) if it.base.velocity_y == 0.2f32 as f64);
        if self.log_changes {
            self.log_entity_added(e.base().network_id, "loaded");
        }
        self.entity_order.push(id);
        self.entity_map.insert(id, e);
        self.index_entity(id);
        self.entity_notify(EntityEvent::Added(id));
        let serial = self.reserve_pin(id);
        self.apply_pin(id, unpinned, serial);
    }

    /// `WorldChunk.addEntity`: the section from y (clamped to 0..15).
    pub(super) fn section_add(&mut self, b: &mut EntityBase, class: u8, cx: i32, cz: i32) {
        let cy = floor_d(b.y / 16.0).clamp(0, 15);
        b.in_chunk = true;
        b.chunk_x = cx;
        b.chunk_y = cy;
        b.chunk_z = cz;
        self.entity_sections.entry((cx, cz)).or_default().push(cy as usize, SectionEntry { id: b.id, class });
        // (`WorldChunk.addEntity`: `lastSaveHadEntities = true`)
        if let Some(c) = self.chunks.get_mut(&(cx, cz)) {
            c.last_save_had_entities = true;
        }
        if class == section_class::PLAYER {
            self.player_slots.push((b.id, cx, cy, cz));
        }
        if class == section_class::MINECART {
            self.minecart_listed = true;
        }
        // (every way a boat or a minecart enters a chunk list - `World.addEntity`, `loadEntities` of a saved chunk, the band loads - passes
        // here: the entity part of `getCollisions` must not be skipped for it)
        if class == section_class::MINECART || class == section_class::BOAT {
            self.has_vehicles = true;
        }
    }

    /// `WorldChunk.removeEntity(entity, chunkY)` (`List.remove(Object)`: the first occurrence).
    /// `World.removeEntityNow(entity)`: removed, out of its chunk section and the list at once. (Its
    /// `notifyEntityRemoved` comes after the caller's own `EntityMap.onEntityRemoved` - the respawn - and changes
    /// nothing: not sent.)
    pub fn remove_entity_now(&mut self, id: u64) -> Option<Entity> {
        let b = self.entity_map.get_mut(&id)?.base_mut();
        b.removed = true;
        let (in_chunk, cx, cy, cz) = (b.in_chunk, b.chunk_x, b.chunk_y, b.chunk_z);
        if in_chunk && self.is_chunk_loaded_at(cx, cz) {
            self.section_remove(id, cx, cy, cz);
        }
        if let Some(p) = self.entity_order.iter().position(|&e| e == id) {
            self.entity_order.remove(p);
            self.unindex_entity(id);
        }
        let gone = self.entity_map.remove(&id);
        if let Some(g) = &gone {
            self.note_removed(id, g);
            self.bury(id, g);
        }
        gone
    }

    pub(super) fn section_remove(&mut self, id: u64, cx: i32, cy: i32, cz: i32) {
        if let Some(s) = self.entity_sections.get_mut(&(cx, cz)) {
            if let Some(en) = s.remove(cy.clamp(0, 15) as usize, id) {
                if en.class == section_class::PLAYER {
                    let cy = cy.clamp(0, 15);
                    if let Some(q) = self.player_slots.iter().position(|s| *s == (id, cx, cy, cz)) {
                        self.player_slots.remove(q);
                    }
                }
            }
        }
    }

    /// `World.getEntitiesOfType(ItemEntity.class, box)`: the item entities whose box meets it, chunk by chunk (x outer)
    /// over the loaded chunks within 2 blocks, section by section, in list order.
    pub(super) fn items_in_box(&self, b: &Aabb) -> Vec<u64> {
        let (x0, x1) = (floor_d((b.min_x - 2.0) / 16.0), floor_d((b.max_x + 2.0) / 16.0));
        let (z0, z1) = (floor_d((b.min_z - 2.0) / 16.0), floor_d((b.max_z + 2.0) / 16.0));
        let y0 = floor_d((b.min_y - 2.0) / 16.0).clamp(0, 15);
        let y1 = floor_d((b.max_y + 2.0) / 16.0).clamp(0, 15);
        let mut out = Vec::new();
        for cx in x0..=x1 {
            for cz in z0..=z1 {
                let Some(s) = self.entity_sections.get(&(cx, cz)) else { continue };
                if !s.has_any(section_class::ITEM) || !self.is_chunk_loaded_at(cx, cz) {
                    continue;
                }
                for cy in y0 as usize..=y1 as usize {
                    if !s.has(cy, section_class::ITEM) {
                        continue;
                    }
                    for en in &s[cy] {
                        if en.class & section_class::ITEM == 0 {
                            continue;
                        }
                        if let Some(Entity::Item(it)) = self.entity_map.get(&en.id) {
                            if it.base.shape.intersects(b) {
                                out.push(en.id);
                            }
                        }
                    }
                }
            }
        }
        out
    }

    /// `ServerWorld.tickEntities`: with no players, entities stop ticking after 1200 idle calls; else
    /// `World.tickEntities` - the entities in list order (one removed is taken out where the loop reaches it), then
    /// the block entities' ticks (checked to change nothing, see [`World::check_block_entity_ticks`]).
    pub fn tick_entities(&mut self) {
        self.entities_ticked = true;
        self.path_memo.epoch += 1;
        self.removed_network_ids.clear();
        self.lightning_strikes.clear();
        if !self.pet_deaths.is_empty() {
            self.tell_pet_owners();
        }
        if !self.wither_rose_touches.is_empty() {
            self.apply_wither_rose_touches();
        }
        if self.players.is_empty() {
            let idle = self.idle_timeout;
            self.idle_timeout += 1;
            if idle >= 1200 {
                return;
            }
        } else {
            self.idle_timeout = 0;
        }
        // the global entities tick first: a lightning bolt strikes the entities around it
        self.tick_global_entities();
        // the entities of chunks unloaded since the last tick leave (World.entitiesToRemove)
        for id in std::mem::take(&mut self.entities_to_remove) {
            if let Some(p) = self.entity_order.iter().position(|&e| e == id) {
                self.entity_order.remove(p);
                self.unindex_entity(id);
            }
            // A player in a chunk that unloaded (`World.tickEntities`: `entities.removeAll(entitiesToRemove)`, then
            // `notifyEntityRemoved`) leaves the world's entity list and the tracker, but is still in the world's player list and
            // on the server: the handler goes on with the object (a creative player that `handlePlayerMove` left at the packet's
            // overworld coordinates in the End, its platform chunk unloaded under it). Like a dead player's removed body (below)
            // its entity stays in the map, no longer ticked; it is not flagged removed (`isDead` stays false).
            if matches!(self.entity_map.get(&id), Some(Entity::Player(_))) {
                if self.log_changes {
                    self.entity_notify(EntityEvent::Removed(id));
                }
                continue;
            }
            if let Some(gone) = self.entity_map.remove(&id) {
                // a fishing bobber of an unloaded chunk is not ticked again, but its thrower still holds it (`fishingBobber`): kept for the reel
                if let Entity::Bobber(b) = &gone {
                    self.strand_bobber(id, b);
                }
                self.removed_network_ids.insert(id, gone.base().network_id);
                self.note_removed(id, &gone);
                self.bury(id, &gone);
                if self.log_changes {
                    self.removed_entities.insert(id, gone);
                    self.entity_notify(EntityEvent::Removed(id));
                    self.removed_entities.remove(&id);
                }
            }
        }
        // Dynamic Mob Difficulty: the largest detection bonus among the players, for this tick's target searches
        self.dmd_update_detect();
        let mut i = 0;
        while i < self.entity_order.len() {
            let id = self.entity_order[i];
            // a rider is ticked by its vehicle; one whose vehicle is gone (or no longer carries it) is let go
            if let Some(v) = self.entity_map[&id].base().vehicle {
                if self.entity_map.get(&v).is_some_and(|ve| !ve.base().removed && ve.base().rider == Some(id)) {
                    i += 1;
                    continue;
                }
                if let Some(ve) = self.entity_map.get_mut(&v) {
                    ve.base_mut().rider = None;
                }
                self.entity_map.get_mut(&id).expect("the entity").base_mut().vehicle = None;
            }
            if !self.entity_map[&id].base().removed {
                self.tick_entity(id);
            }
            let b = self.entity_map[&id].base();
            if b.removed {
                let (in_chunk, cx, cy, cz) = (b.in_chunk, b.chunk_x, b.chunk_y, b.chunk_z);
                if in_chunk && self.is_chunk_loaded_at(cx, cz) {
                    self.section_remove(id, cx, cy, cz);
                }
                self.entity_order.remove(i);
                self.unindex_entity(id);
                // a player whose body is removed (`LivingEntity.tickPostDeath`: `remove()`, 20 ticks after its death) leaves the
                // world's entity list and the tracker, but stays in the world's player list and on the server's: its client is
                // still connected (move packets, a later respawn request, the tracker's `updatePlayer` reads its position). Its
                // entity stays in the map, no longer ticked, until it respawns or quits (D193).
                if matches!(self.entity_map[&id], Entity::Player(_)) {
                    if self.log_changes {
                        self.entity_notify(EntityEvent::Removed(id));
                    }
                    continue;
                }
                let gone = self.entity_map.remove(&id).unwrap();
                self.removed_network_ids.insert(id, gone.base().network_id);
                self.note_removed(id, &gone);
                self.bury(id, &gone);
                if self.log_changes {
                    // (the tracker looks the removed entity up while it handles the event)
                    self.removed_entities.insert(id, gone);
                    self.entity_notify(EntityEvent::Removed(id));
                    self.removed_entities.remove(&id);
                }
            } else {
                i += 1;
            }
        }
        self.check_block_entity_ticks();
        self.tick_be_list();
        self.tick_block_entities(true);
    }

    /// The block entities' ticks in `World.tickEntities`, for the kinds that exist so far, with no players: a chest's
    /// first tick (`updateShape`) reads its four neighbours - harmless where their chunks are loaded (else vanilla
    /// would generate them: refused); spawners do nothing without a player in range; a furnace without fuel or input
    /// does nothing; dispensers do not tick.
    fn check_block_entity_ticks(&self) {
        for (&(cx, cz), c) in self.chunks.iter() {
            for (pos, be) in c.block_entities.iter() {
                let _ = (cx, cz, pos);
                match be {
                    // chests tick for real (tick_be_list: the first tick reads the neighbours)
                    crate::block_entity::BlockEntity::Chest(_) => {}
                    // hoppers tick for real (tick_be_list)
                    crate::block_entity::BlockEntity::Hopper(_) => {}
                    // beacons tick for real (tick_be_list)
                    crate::block_entity::BlockEntity::Beacon { .. } => {}
                    // brewing stands tick for real (tick_be_list)
                    crate::block_entity::BlockEntity::BrewingStand(_) => {}
                    // furnaces tick for real (tick_be_list)
                    crate::block_entity::BlockEntity::Furnace(_) => {}
                    // sonars tick for real (tick_be_list)
                    crate::block_entity::BlockEntity::Sonar(_) => {}
                    // nothing happens when these tick (the ones with animation need a player nearby)
                    _ => {}
                }
            }
        }
    }

    /// `World.tickEntity(entity, true)`: only where the 65x65 columns around it are loaded; ticked if in a chunk;
    /// then moved to the chunk section it is now in (vanilla compares the stored, clamped section with the unclamped
    /// one, so below y 0 or above 255 it is re-added - to the end of its list - every tick).
    fn tick_entity(&mut self, id: u64) {
        self.tick_entity_with(id, None);
    }

    /// `World.tickEntity(entity)` called from the network handler (`handlePlayerMove`): the server's state is taken out of
    /// the world there, so the player's `ServerPlayerEntity.tick()` is `player_tick`.
    pub fn tick_entity_with_player_tick(&mut self, id: u64, player_tick: &mut dyn FnMut(&mut World, &mut PlayerEntity)) {
        self.tick_entity_with(id, Some(player_tick));
    }

    #[allow(clippy::type_complexity)]
    fn tick_entity_with(&mut self, id: u64, mut player_tick: Option<&mut dyn FnMut(&mut World, &mut PlayerEntity)>) {
        // ServerWorld.tickEntity: without spawn-animals, animals and water mobs are removed (and still tick this once)
        if !self.spawn_animals {
            use crate::entity::MobKind as K;
            if let Entity::PathMob(c) = &self.entity_map[&id] {
                // (every AnimalEntity - tameable ones and horses too - and water mob)
                if matches!(c.kind, K::Chicken | K::Pig | K::Cow | K::MushroomCow | K::Sheep | K::Wolf | K::Horse | K::Ocelot | K::Squid) {
                    self.entity_map.get_mut(&id).unwrap().base_mut().removed = true;
                }
            }
        }
        // (and without spawn-npcs, a villager: `Npc`)
        if !self.spawn_npcs {
            if let Entity::PathMob(c) = &self.entity_map[&id] {
                if c.kind == crate::entity::MobKind::Villager {
                    self.entity_map.get_mut(&id).unwrap().base_mut().removed = true;
                }
            }
        }
        let b = self.entity_map[&id].base();
        let (x, z) = (floor_d(b.x), floor_d(b.z));
        if !self.is_area_loaded_box(x - 32, 0, z - 32, x + 32, 0, z + 32) {
            return;
        }
        let mut e = self.entity_working_copy(id);
        {
            // `World.tickEntity`: the position before the tick is what the renderers interpolate from
            let b = e.base_mut();
            (b.prev_x, b.prev_y, b.prev_z) = (b.x, b.y, b.z);
        }
        if e.base().in_chunk {
            e.base_mut().ticks += 1;
            let ticked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match &mut *e {
                Entity::Player(p) if p.base.vehicle.is_some() => {
                    // Entity.rideTick: the vehicle moves the rider
                    let mut tick = |w: &mut World, pl: &mut PlayerEntity| w.player_server_tick(pl, &mut player_tick);
                    self.player_ride_tick(p, &mut tick);
                }
                Entity::Player(p) => self.player_server_tick(p, &mut player_tick),
                Entity::Minecart(m) => self.minecart_tick(m),
                Entity::Boat(b) => self.boat_tick(b),
                Entity::Hanging(h) => self.hanging_tick(h),
                Entity::FallingBlock(f) => self.falling_block_tick(f),
                Entity::Item(it) => self.item_tick(it),
                Entity::PrimedTnt(t) => self.tnt_tick(t),
                Entity::Firework(f) => self.firework_tick(f),
                Entity::Thrown(t) => self.thrown_tick(t),
                Entity::Bobber(b) => self.bobber_tick(b),
                Entity::Arrow(a) => self.arrow_tick(a),
                Entity::Fireball(f) => self.fireball_tick(f),
                Entity::XpOrb(o) => self.orb_tick(o),
                Entity::Bat(b) => self.bat_tick(b),
                Entity::PathMob(c) if c.base.vehicle.is_some() => self.mob_ride_tick(c),
                Entity::PathMob(c) => self.animal_tick(c),
                Entity::EnderEye(e) => self.ender_eye_tick(e),
                Entity::Crystal(c) => self.crystal_tick(c),
            }));
            if let Err(p) = ticked {
                // the map keeps the husks of the heavy fields otherwise (the crash save reads this entity): they go back
                self.entity_tick_unwound(id, &mut e);
                std::panic::resume_unwind(p);
            }
        }
        // World.tickEntity: a position that became NaN or infinite goes back to where the tick began, an angle to the last one
        {
            let bad = |v: f64| v.is_nan() || v.is_infinite();
            let b = e.base_mut();
            if bad(b.x) {
                b.x = b.prev_x;
            }
            if bad(b.y) {
                b.y = b.prev_y;
            }
            if bad(b.z) {
                b.z = b.prev_z;
            }
            match &mut *e {
                Entity::Arrow(a) => {
                    if bad(a.pitch as f64) {
                        a.pitch = a.last_pitch;
                    }
                    if bad(a.base.yaw as f64) {
                        a.base.yaw = a.last_yaw;
                    }
                }
                Entity::Thrown(t) => {
                    if bad(t.pitch as f64) {
                        t.pitch = t.last_pitch;
                    }
                    if bad(t.base.yaw as f64) {
                        t.base.yaw = t.last_yaw;
                    }
                }
                Entity::Bobber(t) => {
                    if bad(t.pitch as f64) {
                        t.pitch = t.last_pitch;
                    }
                    if bad(t.base.yaw as f64) {
                        t.base.yaw = t.last_yaw;
                    }
                }
                // (a living entity's `prevRotationPitch` / `prevRotationYaw`: a dragon that flies from its own target, 0 / 0, has a NaN
                // velocity and then a NaN yaw)
                Entity::PathMob(m) => {
                    if bad(m.living.pitch as f64) {
                        m.living.pitch = m.living.last_pitch;
                    }
                    if bad(m.base.yaw as f64) {
                        m.base.yaw = m.living.last_yaw;
                    }
                }
                Entity::Bat(m) => {
                    if bad(m.living.pitch as f64) {
                        m.living.pitch = m.living.last_pitch;
                    }
                    if bad(m.base.yaw as f64) {
                        m.base.yaw = m.living.last_yaw;
                    }
                }
                _ => {}
            }
        }
        let class = section_class::of(&e);
        let b = e.base_mut();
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
        let in_chunk = e.base().in_chunk;
        // (the working copy and the map's entity change places: `insert` would copy the copy into the table and the old state out of it,
        // twice each time an `Entity` is moved by value - a few KB per entity per tick; the swap moves each once. The old state is the next
        // tick's scratch copy as before; an entity that left the map during its tick is put back)
        match self.entity_map.get_mut(&id) {
            Some(slot) => {
                // (a mob is a `Box<PathMob>`: the swap is two pointers, not 3.7 KB)
                match (&mut *slot, &mut *e) {
                    (Entity::PathMob(a), Entity::PathMob(b)) => std::mem::swap(a, b),
                    (a, b) => std::mem::swap(a, b),
                }
                if self.entity_scratch.len() < 32 {
                    self.entity_scratch.push(e);
                }
            }
            None => {
                self.entity_map.insert(id, *e);
            }
        }
        // the vehicle ticks its rider (`World.tickEntity(entity.rider)`), or lets it go
        let rider = self.entity_map[&id].base().rider;
        if let (true, Some(r)) = (in_chunk, rider) {
            let ok = self.entity_map.get(&r).is_some_and(|re| !re.base().removed && re.base().vehicle == Some(id));
            if ok {
                self.tick_entity_with(r, None);
            } else {
                if let Some(re) = self.entity_map.get_mut(&r) {
                    re.base_mut().vehicle = None;
                }
                self.entity_map.get_mut(&id).expect("the vehicle").base_mut().rider = None;
            }
        }
    }

    /// A copy of the entity `id` to tick (the map keeps the old state, which others read meanwhile): the state of an entity of the
    /// same kind that an earlier tick replaced is overwritten (`Clone::clone_from` reuses its buffers), else a fresh clone. A mob's heavy
    /// fields (goals, navigation, attribute modifiers: [`Held`](crate::entity::Held)) are not copied but handed over: the working copy
    /// owns the real ones and the map's entity keeps hollow husks until the tick puts the working copy back.
    fn entity_working_copy(&mut self, id: u64) -> Box<Entity> {
        let src = self.entity_map.get_mut(&id).expect("the entity to tick");
        let d = std::mem::discriminant(&*src);
        let mut w = match self.entity_scratch.iter().rposition(|s| std::mem::discriminant(&**s) == d) {
            Some(i) => {
                let mut e = self.entity_scratch.swap_remove(i);
                if let (Entity::PathMob(a), Entity::PathMob(b)) = (&mut *e, &mut *src) {
                    a.clone_light(b);
                } else {
                    (*e).clone_from(src);
                }
                e
            }
            None => Box::new(src.clone()),
        };
        if let (Entity::PathMob(a), Entity::PathMob(b)) = (&mut *w, src) {
            a.exchange_heavy(b);
        }
        w
    }

    /// The tick of the working copy `e` of entity `id` panicked: its heavy fields (see [`Held`](crate::entity::Held)) go back to the entity in
    /// the map, which the panic's crash save reads next.
    fn entity_tick_unwound(&mut self, id: u64, e: &mut Entity) {
        if let (Some(Entity::PathMob(husk)), Entity::PathMob(w)) = (self.entity_map.get_mut(&id), e) {
            husk.exchange_heavy(w);
        }
    }

    /// `ServerPlayerEntity.tick()` of the player `p` (the network handler's, or the server's hook).
    #[allow(clippy::type_complexity)]
    fn player_server_tick(&mut self, p: &mut PlayerEntity, player_tick: &mut Option<&mut dyn FnMut(&mut World, &mut PlayerEntity)>) {
        if let Some(f) = player_tick {
            f(self, p);
        } else {
            self.with_hooks(|h, w| h.player_tick(w, p));
            self.flush_entity_events();
        }
    }

    /// `FallingBlockEntity.tick`: falls (gravity 0.04, drag 0.98); on its first tick the block it came from is removed
    /// (or the entity is, if that block changed); on landing it places the block (flags 3) where `canPlace` allows and
    /// it cannot fall further, else drops it as an item; after 100 ticks outside y 1..256, or 600 ticks, it drops.
    fn falling_block_tick(&mut self, f: &mut FallingBlockEntity) {
        if f.block == 0 {
            f.base.removed = true;
            return;
        }
        (f.last_x, f.last_y, f.last_z) = (f.base.x, f.base.y, f.base.z);
        let (lx, lz) = (f.base.x, f.base.z);
        f.falling_ticks += 1;
        f.base.velocity_y -= 0.04f32 as f64;
        let (vx, vy, vz) = (f.base.velocity_x, f.base.velocity_y, f.base.velocity_z);
        // (damage does nothing to a falling block but Entity.takeDamage's markDamaged)
        // (takeFallDamage runs inside the move, before the block collisions)
        let (damage, fizz) = self.move_falling_block(f, vx, vy, vz);
        self.falling_tick_rest(f, damage, fizz, lx, lz);
    }

    /// `FallingBlockEntity.tick` after its `move`'s fall damage: the fizz of a burning block put out, what the block collisions did, the drag, the
    /// first tick's `removeBlock`, the landing. It also runs on the removed old block in the destination of an end portal
    /// ([`World::end_portal_tail`]), where the block it removes and places is the destination's.
    pub(super) fn falling_tick_rest(&mut self, f: &mut FallingBlockEntity, damage: Vec<crate::entity::HazardOp>, fizz: bool, lx: f64, lz: f64) {
        if self.falling_move_after(f, damage, fizz, lx, lz) {
            return;
        }
        self.falling_tick_after_move(f);
    }

    /// What `Entity.move` did to a falling block on the way (the same when a piston moves it): the blocks it touched, the fizz of a burning block
    /// put out. True when it touched an end portal block (the transfer is queued, the block is removed and goes no further).
    pub(super) fn falling_move_after(&mut self, f: &mut FallingBlockEntity, damage: Vec<crate::entity::HazardOp>, fizz: bool, lx: f64, lz: f64) -> bool {
        // (a falling block has no base tick: touching a nether portal sets `inPortal` and nothing follows)
        let mut hurt = false;
        let mut crossed = false;
        for op in damage {
            match op {
                crate::entity::HazardOp::Portal => f.base.on_portal_block_collision(lx, lz),
                crate::entity::HazardOp::EndPortal => {
                    // EndPortalBlock.onEntityCollision -> Entity.changeDimension(1); the rest of the move (the fire step, so the fizz) and of the
                    // tick run in the destination
                    crossed = true;
                    break;
                }
                _ => hurt = true,
            }
        }
        if hurt {
            f.base.damaged = true;
        }
        if crossed {
            self.queue_end_portal_change(Entity::FallingBlock(f.clone()));
            f.base.removed = true;
            return true;
        }
        if fizz {
            // Entity.move: an entity on fire put out by water or rain plays `random.fizz` (0.7, 1.6 + (r - r) * 0.4) from
            // its own Random, at its position less yOffset (as `orb_sound`); D203 follow-up, not yet oracle-checked
            let pitch = 1.6f32 + (f.random.next_float() - f.random.next_float()) * 0.4f32;
            let (sx, sy, sz) = (f.base.x, f.base.y - f.base.eye_height as f64, f.base.z);
            self.entity_notify(EntityEvent::Sound { name: "random.fizz", x: sx, y: sy, z: sz, volume: 0.7f32, pitch, except: None });
        }
        false
    }

    /// `FallingBlockEntity.tick` after its `move`: the drag, the first tick's `removeBlock`, the landing.
    pub(super) fn falling_tick_after_move(&mut self, f: &mut FallingBlockEntity) {
        f.base.velocity_x *= 0.98f32 as f64;
        f.base.velocity_y *= 0.98f32 as f64;
        f.base.velocity_z *= 0.98f32 as f64;
        let x = floor_d(f.base.x);
        let y = floor_d(f.base.y);
        let z = floor_d(f.base.z);
        if f.falling_ticks == 1 {
            if self.get_block(x, y, z) != f.block {
                f.base.removed = true;
                return;
            }
            self.set_block_with_metadata(x, y, z, 0, 0, 3); // removeBlock
        }
        if f.base.on_ground {
            f.base.velocity_x *= 0.7f32 as f64;
            f.base.velocity_z *= 0.7f32 as f64;
            f.base.velocity_y *= -0.5;
            // (a piston's moving block under it: the block neither lands nor drops, the entity keeps falling on)
            if self.get_block(x, y, z) != 36 {
                f.base.removed = true;
                // (vanilla's `Block.BY_ID[block]` is null or out of range for a TileID that is no block: a NullPointerException /
                // ArrayIndexOutOfBoundsException that crashes the server. Here the entity just goes.)
                if !(1..4096).contains(&f.block) || block::by_id(f.block).is_none() {
                    return;
                }
                if !f.broke_anvil
                    && self.falling_can_place(f.block, x, y, z)
                    && !self.falling_can_fall_through(x, y - 1, z)
                    && self.set_block_with_metadata(x, y, z, f.block, f.metadata, 3)
                {
                    // FallingBlock.onTickFallingBlockEntity: nothing for sand and gravel; the anvil's landing sound
                    if f.block == 145 {
                        self.do_event(None, 1022, x, y, z, 0);
                    }
                    // `nbt != null && BY_ID[block] instanceof BlockEntityProvider`: TileEntityData merged over the block entity's own tag
                    if let Some(data) = f.nbt.as_ref().filter(|_| block::has_block_entity(f.block)) {
                        self.falling_merge_block_entity(x, y, z, data);
                    }
                } else if f.dropping && !f.broke_anvil {
                    // dropItem(new ItemStack(block, 1, getDropItemMetadata(metadata)), 0)
                    let damage = super::drops::drop_item_metadata(f.block, f.metadata);
                    self.entity_drop_stack(&f.base, ItemStack::new(f.block, 1, damage), 0.0);
                }
            }
        } else if f.falling_ticks > 100 && !(self.bounds.min_y + 1..=self.bounds.max_y).contains(&y) || f.falling_ticks > 600 {
            // (a TileID that is no block: vanilla's `Block.BY_ID[block]` fails here too; nothing drops)
            if f.dropping && (1..4096).contains(&f.block) && block::by_id(f.block).is_some() {
                let damage = super::drops::drop_item_metadata(f.block, f.metadata);
                self.entity_drop_stack(&f.base, ItemStack::new(f.block, 1, damage), 0.0);
            }
            f.base.removed = true;
        }
    }

    /// `Entity.dropItem(stack, offsetY)`: an item entity at the entity's position (y + offset), pickup delay 10.
    pub(super) fn entity_drop_stack(&mut self, b: &EntityBase, stack: ItemStack, offset_y: f32) {
        self.entity_drop_stack_id(b, stack, offset_y);
    }

    /// [`World::entity_drop_stack`], returning the new item's world id (None when nothing was dropped or the entity
    /// could not be added).
    pub(super) fn entity_drop_stack_id(&mut self, b: &EntityBase, stack: ItemStack, offset_y: f32) -> Option<u64> {
        if stack.size == 0 {
            return None;
        }
        let mut e = ItemEntity::new(b.x, b.y + offset_y as f64, b.z, stack);
        e.pickup_delay = 10;
        self.add_entity_id(Entity::Item(e))
    }

    /// `World.canPlace(block, x, y, z, true, 1, null, null)` (collision checks skipped): the position holds nothing, a liquid, fire or a
    /// replaceable block, and the block's own `canBePlaced(world, x, y, z, 1)` (torches, cactus, rails ... need their support).
    fn falling_can_place(&mut self, block: i32, x: i32, y: i32, z: i32) -> bool {
        let old = self.get_block(x, y, z);
        let old_props = if old == 0 { None } else { block::by_id(old) };
        let empty = old_props.is_none_or(|p| [8, 9, 10, 11, 51].contains(&old) || p.material.props().replaceable);
        // an anvil settles over a block of material DECORATION (torches, ..) too
        if block == 145 && !empty && old_props.is_some_and(|p| p.material == Material::Decoration) {
            return true;
        }
        block > 0 && empty && self.can_be_placed(block, x, y, z, 1)
    }

    /// `FallingBlockEntity.tick`'s landing, `nbt != null` part: the placed block's block entity writes its tag, every `TileEntityData` entry but
    /// x, y, z is put over it, and the block entity reads the result back (`readNbt`, `markDirty`). The port rebuilds the block entity from the
    /// merged tag (a fresh one: nothing but the saved fields to lose) and keeps the old one when the tag does not read.
    fn falling_merge_block_entity(&mut self, x: i32, y: i32, z: i32, data: &crate::nbt::NbtCompound) {
        let Some(be) = self.get_block_entity(x, y, z) else { return };
        let mut tag = be.write_nbt(x, y, z);
        for (name, value) in data.iter() {
            // (`id` is no part of `readNbt`: the tag keeps the block entity's own)
            if !matches!(name.to_string().as_str(), "x" | "y" | "z" | "id") {
                tag.put(name.clone(), value.clone());
            }
        }
        if let Some((new_be, ..)) = crate::chunk::block_entity_from_nbt(&tag) {
            if std::mem::discriminant(&new_be) == std::mem::discriminant(&*be) {
                *be = new_be;
            }
        }
        self.block_entity_mark_dirty(x, y, z);
    }

    /// `Entity.move(dx, dy, dz)` (no sneaking: not a player): clipped against the collision boxes along y, x, z;
    /// stepping (`stepHeight` > 0) is not reachable yet; then position, collision flags, fall distance, the velocity
    /// components that collided, block collisions, and fire.
    /// Returns the damage the entity took on the way, in order (cactus 1, fire 1) - `takeDamage` is the caller's - and
    /// whether a burning entity was put out by water / rain (its fizz sound draws two `nextFloat` from its own Random).
    ///
    /// With `portal_ok` a touch of a nether portal is returned (the caller calls `onPortalCollision`); without, it is refused.
    pub(super) fn move_entity_ex(&mut self, e: &mut EntityBase, dx: f64, dy: f64, dz: f64, makes_steps: bool, portal_ok: bool) -> (Vec<crate::entity::HazardOp>, bool) {
        assert!(!makes_steps, "step sounds / onSteppedOn not ported");
        let clipped = self.move_entity_begin(e, dx, dy, dz);
        self.move_entity_finish(e, portal_ok, clipped)
    }

    /// `Entity.move` of a boat: the rider takes the fall (`checkFallDamage` -> `takeFallDamage`) before the block collisions.
    pub(super) fn move_boat(&mut self, b: &mut crate::entity::BoatEntity, dx: f64, dy: f64, dz: f64) -> (Vec<crate::entity::HazardOp>, bool) {
        let clipped = self.move_entity_begin(&mut b.base, dx, dy, dz);
        if b.base.landed_fall > 0.0 {
            if let Some(r) = b.base.rider {
                self.rider_take_fall_damage(r, b.base.landed_fall);
            }
        }
        self.move_entity_finish(&mut b.base, true, clipped)
    }

    /// `Entity.move` of a minecart: a TNT cart goes off in its fall damage and the rider takes it, before the block collisions.
    pub(super) fn move_minecart(&mut self, m: &mut crate::entity::MinecartEntity, dx: f64, dy: f64, dz: f64) -> (Vec<crate::entity::HazardOp>, bool) {
        let clipped = self.move_entity_begin(&mut m.base, dx, dy, dz);
        if m.base.landed_fall > 0.0 {
            // TntMinecartEntity.takeFallDamage: from 3 blocks, it goes off with the distance squared over 100
            if m.variant == 3 && m.base.landed_fall >= 3.0f32 {
                let v = m.base.landed_fall / 10.0f32;
                self.tnt_cart_explode(m, (v * v) as f64, None);
            }
            if let Some(r) = m.base.rider {
                self.rider_take_fall_damage(r, m.base.landed_fall);
            }
        }
        self.move_entity_finish(&mut m.base, true, clipped)
    }

    /// `Entity.move` of a falling block: an anvil hurts what it lands on (`takeFallDamage`) before the block collisions.
    pub(super) fn move_falling_block(&mut self, f: &mut crate::entity::FallingBlockEntity, dx: f64, dy: f64, dz: f64) -> (Vec<crate::entity::HazardOp>, bool) {
        let clipped = self.move_entity_begin(&mut f.base, dx, dy, dz);
        if f.base.landed_fall > 0.0 {
            let d = f.base.landed_fall;
            self.falling_block_fall(f, d);
        }
        self.move_entity_finish(&mut f.base, true, clipped)
    }

    /// The first half of `Entity.move`: the collision-clipped move, `checkFallDamage` (`landed_fall`: the caller's `takeFallDamage` runs
    /// right after, before the block collisions of [`World::move_entity_finish`]) and the velocity zeroing. False for a no-clip entity.
    pub(super) fn move_entity_begin(&mut self, e: &mut EntityBase, dx: f64, dy: f64, dz: f64) -> bool {
        if e.no_clip {
            Self::move_no_clip(e, dx, dy, dz);
            return false;
        }
        let m = self.move_collide(e, dx, dy, dz);
        Self::entity_check_fall(e, m.dy);
        Self::move_zero_velocity(e, &m);
        true
    }

    /// The second half of `Entity.move` ([`World::move_tail`]: block collisions, fire).
    pub(super) fn move_entity_finish(&mut self, e: &mut EntityBase, portal_ok: bool, clipped: bool) -> (Vec<crate::entity::HazardOp>, bool) {
        if !clipped {
            return (Vec::new(), false);
        }
        let r = self.move_tail(e, e.in_water, 0);
        assert!(portal_ok || !r.0.contains(&crate::entity::HazardOp::Portal), "a piston-moved entity of a kind with no portal path (falling block, arrow, ...) touching a nether portal is not ported");
        r
    }

    /// `Entity.move(dx, dy, dz)` of an entity with `makesSteps()` true that has no move of its own to call (a thrown item, an eye of ender, a
    /// fireball: a piston's moving block moves it): the walk steps (see [`World::entity_steps`]) between the clipping and the block collisions.
    /// `in_water` is the kind's own flag (the swim sound, the fire step), `random` its own Random.
    pub(super) fn move_entity_with_steps(&mut self, e: &mut EntityBase, in_water: bool, random: &mut JavaRandom, dx: f64, dy: f64, dz: f64) -> (Vec<crate::entity::HazardOp>, bool) {
        if e.no_clip {
            Self::move_no_clip(e, dx, dy, dz);
            return (Vec::new(), false);
        }
        let (x0, y0, z0) = (e.x, e.y, e.z);
        let m = self.move_collide(e, dx, dy, dz);
        Self::entity_check_fall(e, m.dy);
        Self::move_zero_velocity(e, &m);
        self.entity_steps(e, in_water, random, x0, y0, z0);
        let r = self.move_tail(e, in_water, 0);
        assert!(!r.0.contains(&crate::entity::HazardOp::Fizz), "unreachable: only a mob's move makes a Fizz op");
        r
    }

    /// The walk part of `Entity.move` for an entity that is not sneaking (`(x0, y0, z0)`: where it was before the move): `walkDistance` and
    /// `distanceMoved` grow, and once `distanceMoved` passes `blocksWalkedOn` over a block (not air) the swim sound in water, the block's step
    /// sound (`playStepSound`: snow on top, none for a liquid) and `onSteppedOn` (redstone ore lights up). Nothing for an entity in a vehicle.
    pub(super) fn entity_steps(&mut self, e: &mut EntityBase, in_water: bool, random: &mut JavaRandom, x0: f64, y0: f64, z0: f64) {
        if e.vehicle.is_some() {
            return;
        }
        let (ddx, mut ddy, ddz) = (e.x - x0, e.y - y0, e.z - z0);
        let id = self.block_under_feet(e);
        if id != 65 {
            ddy = 0.0;
        }
        e.walk_distance = (e.walk_distance as f64 + sqrt_d(ddx * ddx + ddz * ddz) as f64 * 0.6) as f32;
        e.distance_moved = (e.distance_moved as f64 + sqrt_d(ddx * ddx + ddy * ddy + ddz * ddz) as f64 * 0.6) as f32;
        if e.distance_moved > e.blocks_walked_on as f32 && id > 0 {
            e.blocks_walked_on = e.distance_moved as i32 + 1;
            if in_water {
                let mut v = sqrt_d(e.velocity_x * e.velocity_x * 0.2f32 as f64 + e.velocity_y * e.velocity_y + e.velocity_z * e.velocity_z * 0.2f32 as f64) * 0.35f32;
                if v > 1.0f32 {
                    v = 1.0f32;
                }
                let pitch = 1.0f32 + (random.next_float() - random.next_float()) * 0.4f32;
                self.living_sound(e, "liquid.swim", v, pitch);
            }
            // playStepSound: the block's step sound (snow on top; not for liquids); onSteppedOn
            let (x, y, z) = (floor_d(e.x), floor_d(e.y - 0.2f32 as f64 - e.eye_height as f64), floor_d(e.z));
            let b = crate::block::by_id(id).expect("registered");
            let snow = self.get_block(x, y + 1, z) == 78;
            let s = if snow { crate::bp_ext::bed::sounds_of(self.backports, 78) } else { crate::bp_ext::bed::sounds_of(self.backports, id) };
            if snow || !b.material.props().liquid {
                self.living_sound(e, s.step_sound, s.volume * 0.15f32, s.pitch);
            }
            // RedstoneOreBlock.onSteppedOn: interact; the other blocks' is a no-op
            if id == 73 || id == 74 {
                self.redstone_ore_interact(x, y, z);
            }
        }
    }

    /// `Entity.move` with `noClip`: the box moved, the position from it.
    pub(super) fn move_no_clip(e: &mut EntityBase, dx: f64, dy: f64, dz: f64) {
        e.shape.move_by(dx, dy, dz);
        e.x = (e.shape.min_x + e.shape.max_x) / 2.0;
        e.y = e.shape.min_y + e.eye_height as f64 - e.eye_height_sneak_offset as f64;
        e.z = (e.shape.min_z + e.shape.max_z) / 2.0;
    }

    /// The first part of `Entity.move`: cobweb, the box clipped along y, x, z (stepping up when blocked), the position
    /// and the collision flags. Returns the wanted and the clipped movement.
    pub(super) fn move_collide(&mut self, e: &mut EntityBase, mut dx: f64, mut dy: f64, mut dz: f64) -> MoveResult {
        e.eye_height_sneak_offset *= 0.4f32;
        if e.in_cobweb {
            e.in_cobweb = false;
            dx *= 0.25;
            dy *= 0.05f32 as f64;
            dz *= 0.25;
            e.velocity_x = 0.0;
            e.velocity_y = 0.0;
            e.velocity_z = 0.0;
        }
        // `this.onGround && this.isSneaking() && this instanceof PlayerEntity` (`portal_player`: players only); a sneaking
        // ocelot does walk off an edge
        let sneak_edge = e.on_ground && e.sneaking && e.portal_player;
        if sneak_edge {
            // a sneaking player does not walk off an edge: each component shrinks by 0.05 while nothing is a block below
            let step = 0.05;
            let shrink = |v: f64| if v < step && v >= -step { 0.0 } else if v > 0.0 { v - step } else { v + step };
            while dx != 0.0 && self.get_collisions_for(Some(e.id), &e.shape.moved(dx, -1.0, 0.0)).is_empty() {
                dx = shrink(dx);
            }
            while dz != 0.0 && self.get_collisions_for(Some(e.id), &e.shape.moved(0.0, -1.0, dz)).is_empty() {
                dz = shrink(dz);
            }
            while dx != 0.0 && dz != 0.0 && self.get_collisions_for(Some(e.id), &e.shape.moved(dx, -1.0, dz)).is_empty() {
                dx = shrink(dx);
                dz = shrink(dz);
            }
        }
        let (dx0, dy0, dz0) = (dx, dy, dz);
        let shape0 = e.shape;
        let mut boxes = std::mem::take(&mut self.collide_buf);
        boxes.clear();
        self.get_collisions_into(Some(e.id), &e.shape.expanded(dx, dy, dz), &mut boxes);
        for b in &boxes {
            dy = b.intersect_y(&e.shape, dy);
        }
        e.shape.move_by(0.0, dy, 0.0);
        if !e.immovable && dy0 != dy {
            dx = 0.0;
            dy = 0.0;
            dz = 0.0;
        }
        let was_on_ground = e.on_ground || dy0 != dy && dy0 < 0.0;
        for b in &boxes {
            dx = b.intersect_x(&e.shape, dx);
        }
        e.shape.move_by(dx, 0.0, 0.0);
        if !e.immovable && dx0 != dx {
            dx = 0.0;
            dy = 0.0;
            dz = 0.0;
        }
        for b in &boxes {
            dz = b.intersect_z(&e.shape, dz);
        }
        e.shape.move_by(0.0, 0.0, dz);
        if !e.immovable && dz0 != dz {
            dx = 0.0;
            dy = 0.0;
            dz = 0.0;
        }
        // (`stepHeight > 0.0F && flag1 && (flag || this.ySize < 0.05F) && ...`: a sneaking player on the ground steps up whatever its ySize)
        if e.step_height > 0.0 && was_on_ground && (sneak_edge || e.eye_height_sneak_offset < 0.05f32) && (dx0 != dx || dz0 != dz) {
            // step up: the move again from the old box, first up by stepHeight, then back down
            let (sx, sy, sz) = (dx, dy, dz);
            dx = dx0;
            let mut up = e.step_height as f64;
            dz = dz0;
            let stepped_from = e.shape;
            e.shape = shape0;
            boxes.clear();
            self.get_collisions_into(Some(e.id), &e.shape.expanded(dx, up, dz), &mut boxes);
            for b in &boxes {
                up = b.intersect_y(&e.shape, up);
            }
            e.shape.move_by(0.0, up, 0.0);
            if !e.immovable && dy0 != up {
                dz = 0.0;
                up = 0.0;
                dx = 0.0;
            }
            for b in &boxes {
                dx = b.intersect_x(&e.shape, dx);
            }
            e.shape.move_by(dx, 0.0, 0.0);
            if !e.immovable && dx0 != dx {
                dz = 0.0;
                up = 0.0;
                dx = 0.0;
            }
            for b in &boxes {
                dz = b.intersect_z(&e.shape, dz);
            }
            e.shape.move_by(0.0, 0.0, dz);
            if !e.immovable && dz0 != dz {
                dz = 0.0;
                up = 0.0;
                dx = 0.0;
            }
            if !e.immovable && dy0 != up {
                dz = 0.0;
                dy = 0.0;
                dx = 0.0;
            } else {
                dy = -(e.step_height as f64);
                for b in &boxes {
                    dy = b.intersect_y(&e.shape, dy);
                }
                e.shape.move_by(0.0, dy, 0.0);
            }
            if sx * sx + sz * sz >= dx * dx + dz * dz {
                dx = sx;
                dy = sy;
                dz = sz;
                e.shape = stepped_from;
            }
        }
        self.collide_buf = boxes;
        e.x = (e.shape.min_x + e.shape.max_x) / 2.0;
        e.y = e.shape.min_y + e.eye_height as f64 - e.eye_height_sneak_offset as f64;
        e.z = (e.shape.min_z + e.shape.max_z) / 2.0;
        e.colliding_horizontally = dx0 != dx || dz0 != dz;
        e.colliding_vertically = dy0 != dy;
        e.on_ground = dy0 != dy && dy0 < 0.0;
        e.colliding = e.colliding_horizontally || e.colliding_vertically;
        MoveResult { dx0, dy0, dz0, dx, dy, dz, sneak_edge }
    }

    /// `Entity.checkFallDamage` (`takeFallDamage` only passes it to a rider: none).
    pub(super) fn entity_check_fall(e: &mut EntityBase, dy: f64) {
        e.landed_fall = 0.0;
        if e.on_ground {
            if e.fall_distance > 0.0 {
                e.landed_fall = e.fall_distance;
                e.fall_distance = 0.0;
            }
        } else if dy < 0.0 {
            e.fall_distance = (e.fall_distance as f64 - dy) as f32;
        }
    }

    /// `Entity.move`: the velocity components that collided are zeroed.
    pub(super) fn move_zero_velocity(e: &mut EntityBase, m: &MoveResult) {
        if m.dx0 != m.dx {
            e.velocity_x = 0.0;
        }
        if m.dy0 != m.dy {
            e.velocity_y = 0.0;
        }
        if m.dz0 != m.dz {
            e.velocity_z = 0.0;
        }
    }

    /// The end of `Entity.move`: block collisions, then fire. Returns the damage taken (cactus 1, fire 1; `takeDamage`
    /// is the caller's) and whether a burning entity was put out by water (`in_water`: the flag `baseTick` keeps) or
    /// rain (its fizz draws two floats).
    pub(super) fn move_tail(&mut self, e: &mut EntityBase, in_water: bool, fire_protection: i32) -> (Vec<crate::entity::HazardOp>, bool) {
        let (damage, contact, wet) = self.move_tail_collide(e, in_water);
        let fire_before = e.on_fire_timer;
        let fizz = Self::move_tail_fire(e, contact, wet, fire_protection);
        self.move_fire_before = damage.contains(&crate::entity::HazardOp::EndPortal).then_some(fire_before);
        (damage, fizz)
    }

    /// The first half of [`World::move_tail`]: the block collisions and the damage of touching fire (`takeFireDamage(1)`: cactus 1, fire 1
    /// for the caller to take), then whether the entity touches a fire source and whether it is in water or rain. The caller takes the
    /// damage - a mob that dies of it drops what its fire timer says *now*, before [`World::move_tail_fire`] runs - and then calls that.
    pub(super) fn move_tail_collide(&mut self, e: &mut EntityBase, in_water: bool) -> (Vec<crate::entity::HazardOp>, bool, bool) {
        let mut damage = Vec::new();
        self.check_block_collisions(e, &mut damage);
        // fire: isInWaterOrRain (inWater is only updated by baseTick), takeFireDamage changes nothing on these
        let wet = in_water
            || self.is_raining_at(floor_d(e.x), floor_d(e.y), floor_d(e.z))
            || self.is_raining_at(floor_d(e.x), floor_d(e.y + e.height as f64), floor_d(e.z));
        let contact = self.contains_fire_source(&e.shape.contract(0.001, 0.001, 0.001));
        if contact && !e.immune_to_fire {
            // takeFireDamage(1)
            damage.push(crate::entity::HazardOp::Fire);
        }
        (damage, contact, wet)
    }

    /// The second half of [`World::move_tail`]: the fire timer (`contact`: a fire source is touched) and the fizz of a burning entity in
    /// water or rain.
    pub(super) fn move_tail_fire(e: &mut EntityBase, contact: bool, wet: bool, fire_protection: i32) -> bool {
        if contact {
            if !wet {
                e.on_fire_timer += 1;
                if e.on_fire_timer == 0 {
                    // setOnFireFor(8) (ProtectionEnchantment.modifyOnFireTimer: a living entity's fire protection)
                    let ticks = super::protection::on_fire_ticks(fire_protection, 160);
                    if e.on_fire_timer < ticks {
                        e.on_fire_timer = ticks;
                    }
                }
            }
        } else if e.on_fire_timer <= 0 {
            e.on_fire_timer = -e.safe_on_fire_time;
        }
        let mut fizz = false;
        if wet && e.on_fire_timer > 0 {
            e.on_fire_timer = -e.safe_on_fire_time;
            fizz = true;
        }
        fizz
    }

    /// `World.getBlockCollisions(box)`: as `getCollisions` without entities (a boat's box is not in it).
    pub fn get_block_collisions(&mut self, b: &Aabb) -> Vec<Aabb> {
        self.block_collisions_list(b)
    }

    /// `World.getCollisions(entity, box)`: the collision boxes of the blocks in the columns the box covers (loaded
    /// chunks, from one below), x outer, z, y; then other entities' boxes (none here: no boats or minecarts).
    pub(super) fn get_collisions(&mut self, b: &Aabb) -> Vec<Aabb> {
        self.get_collisions_for(None, b)
    }

    /// `World.getCollisions(entity, box)` for the entity with world id `mover` (None: the collisions of a mover that is not a
    /// vehicle): the blocks' boxes, then, once a boat or a minecart exists, the entities' (`getCollisionShape` of a boat,
    /// `getCollisionAgainstShape` of a boat or a minecart as the mover).
    pub(super) fn get_collisions_for(&mut self, mover: Option<u64>, b: &Aabb) -> Vec<Aabb> {
        let mut out = Vec::with_capacity(8);
        self.get_collisions_into(mover, b, &mut out);
        out
    }

    /// [`World::get_collisions_for`] appending to `out` (SRV-MOB-MOVE: a move reuses one list).
    pub(super) fn get_collisions_into(&mut self, mover: Option<u64>, b: &Aabb, out: &mut Vec<Aabb>) {
        let kind = mover.and_then(|id| self.entity_map.get(&id)).map(|e| match e {
            Entity::Minecart(_) => 1,
            Entity::Boat(_) => 2,
            _ => 0,
        });
        self.get_collisions_into_as(mover, kind, b, out)
    }

    /// [`World::get_collisions_for`] for a mover of a known kind (0 other, 1 minecart, 2 boat): a boat that is not in the
    /// world yet (`BoatItem`'s placement test).
    pub(super) fn get_collisions_as(&mut self, mover: Option<u64>, mover_kind: Option<i32>, b: &Aabb) -> Vec<Aabb> {
        let mut out = Vec::with_capacity(8);
        self.get_collisions_into_as(mover, mover_kind, b, &mut out);
        out
    }

    fn get_collisions_into_as(&mut self, mover: Option<u64>, mover_kind: Option<i32>, b: &Aabb, out: &mut Vec<Aabb>) {
        // (`LilyPadBlock.addCollisions`: a boat mover is left out of the lily pad's box: `BoatEntity.tick` breaks the pad itself)
        self.block_collisions_into(b, out, mover_kind == Some(2));
        // (a boat or minecart mover is not in the world yet when it is placed: `BoatItem.startUsing` tests the new boat's box
        // before adding it, and `BoatEntity.getCollisionAgainstShape` returns every entity's shape, so the entities count even
        // with no vehicle in the world)
        if self.has_vehicles || matches!(mover_kind, Some(1) | Some(2)) {
            let g = 0.25;
            // (a plain mover only collides with boats; a minecart with the pushable kinds; a boat with everything)
            let mask = match mover_kind {
                Some(2) => section_class::ALL,
                Some(1) => section_class::PLAYER | section_class::MOB | section_class::BOAT | section_class::MINECART,
                _ => section_class::BOAT,
            };
            for id in self.entities_in_box_of(mover, &b.grown(g, g, g), mask) {
                // (an entity that is out of the map while its own tick runs is not an obstacle: crowds made by `/summon` met this)
                let Some(other) = self.entity_map.get(&id) else { continue };
                if let Entity::Boat(bo) = other {
                    if bo.base.shape.intersects(b) {
                        out.push(bo.base.shape);
                    }
                }
                let against = match mover_kind {
                    Some(2) => true,
                    Some(1) => other.is_pushable(),
                    _ => false,
                };
                if against && other.base().shape.intersects(b) {
                    out.push(other.base().shape);
                }
            }
        }
    }

    fn block_collisions_list(&mut self, b: &Aabb) -> Vec<Aabb> {
        // (room for the usual few boxes: the list grew by doubling from nothing, every call)
        let mut out = Vec::with_capacity(8);
        self.block_collisions_into(b, &mut out, false);
        out
    }

    /// The next block that is not air in the column (`x`, `z`) from `y` up to (not including) `end`, as `(y, id)`: what `getBlock` reads cell
    /// by cell. `end` is no further than the end of the section of `y` (SRV-MOB-MOVE: a core-band section is scanned without a chunk and
    /// bounds test per cell).
    #[inline]
    fn next_block_in_column(&mut self, x: i32, z: i32, y: i32, end: i32) -> Option<(i32, i32)> {
        if super::in_world(x, z) && (0..256).contains(&y) {
            if let Some(c) = self.chunks.get(&(x >> 4, z >> 4)) {
                let base = y & !15;
                return c.section_at(y).and_then(|s| s.first_block_in_column(x & 15, z & 15, y & 15, end - base)).map(|(ly, id)| (base + ly, id));
            }
        }
        for yy in y..end {
            let id = self.get_block(x, yy, z);
            if id != 0 {
                return Some((yy, id));
            }
        }
        None
    }

    /// [`World::block_collisions_list`] appending to `out`.
    pub(super) fn block_collisions_into(&mut self, b: &Aabb, out: &mut Vec<Aabb>, boat_mover: bool) {
        let (x0, x1) = (floor_d(b.min_x), floor_d(b.max_x + 1.0));
        let (y0, y1) = (floor_d(b.min_y), floor_d(b.max_y + 1.0));
        let (z0, z1) = (floor_d(b.min_z), floor_d(b.max_z + 1.0));
        for x in x0..x1 {
            for z in z0..z1 {
                if self.is_chunk_loaded_at(x >> 4, z >> 4) {
                    // PERF-6: whole sections that read as air are skipped (the section of a cell is looked up afresh at
                    // each section, because the helpers below may load a neighbour chunk and so populate this one)
                    let mut y = y0 - 1;
                    while y < y1 {
                        let ye = y1.min((y | 15).saturating_add(1));
                        // (WG-D5: a band row is looked up through the chunk's bands; the core band keeps its array)
                        if !(0..256).contains(&y) && self.bounds.contains_y(y) {
                            // (WG-D4: parsed, the deep stub made, lit; not woken)
                            if let Some(band) = crate::chunk_bands::Band::of_y(y) {
                                self.band_ready(x >> 4, z >> 4, band);
                            }
                        }
                        if !self.bounds.contains_y(y)
                            || self.chunks.get(&(x >> 4, z >> 4)).is_some_and(|c| {
                                c.section_at(y).is_none_or(|s| s.non_air_block_count() == 0)
                            })
                        {
                            y = ye;
                            continue;
                        }
                        let seg = y..ye;
                        y = ye;
                        // (the cells in turn; after a block that is not air the column is looked up afresh: the helpers may load a chunk)
                        let mut yy = seg.start;
                        while let Some((y, id)) = self.next_block_in_column(x, z, yy, seg.end) {
                            yy = y + 1;
                            if id == 111 && boat_mover {
                                // (LilyPadBlock.addCollisions: no box for a boat)
                            } else if id == 85 || id == 113 {
                                self.fence_collisions(id, x, y, z, b, out);
                            } else if block::is_stairs(id) {
                                self.stairs_collisions(x, y, z, b, out);
                            } else if id == 101 || id == 102 || id == 202 {
                                self.pane_collisions(id, x, y, z, b, out);
                            } else if id == 34 {
                                self.head_collisions(x, y, z, b, out);
                            } else if id == 154 {
                                self.hopper_collisions(x, y, z, b, out);
                            } else if id == 117 {
                                self.brewing_collisions(x, y, z, b, out);
                            } else if id == 118 {
                                self.cauldron_collisions(x, y, z, b, out);
                            } else if id == 120 {
                                self.end_frame_collisions(x, y, z, b, out);
                            } else if is_default_collision(id) {
                                // (the plain full blocks: stone, dirt, planks ..: what `collision_box` ends in, without its table of arms)
                                let c = default_collision_box(id, x, y, z);
                                if b.intersects(&c) {
                                    out.push(c);
                                }
                            } else if id > 0 {
                                // (an id this build does not know is a solid cube: `collision_box`)
                                if let Some(c) = self.collision_box(id, x, y, z) {
                                    if b.intersects(&c) {
                                        out.push(c);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// `Block.addCollisions` / `getCollisionShape` of the block at a position, for the classes ported so far.
    fn collision_box(&mut self, id: i32, x: i32, y: i32, z: i32) -> Option<Aabb> {
        // an id this build does not know (a newer server's block): a solid full cube, never a panic
        let Some(props) = block::by_id(id) else { return Some(Aabb::new(x as f64, y as f64, z as f64, x as f64 + 1.0, y as f64 + 1.0, z as f64 + 1.0)) };
        let table = |s: &[f64; 6]| {
            Aabb::new(x as f64 + s[0], y as f64 + s[1], z as f64 + s[2], x as f64 + s[3], y as f64 + s[4], z as f64 + s[5])
        };
        match id {
            // null: liquids, plants, rails, torches, fire, vines, cobweb, sugar cane, wire, levers, buttons, plates,
            // tripwire and hooks, signs, portals
            8 | 9 | 10 | 11 | 6 | 31 | 32 | 37 | 38 | 204 | 39 | 40 | 59 | 104 | 105 | 115 | 141 | 142 | 27 | 28 | 66 | 157 | 50
            | 75 | 76 | 51 | 106 | 30 | 83 | 55 | 69 | 77 | 143 | 70 | 72 | 147 | 148 | 131 | 132 | 63 | 68 | 90 | 119 => None,
            // PistonBaseBlock.getCollisionShape: updateShape first (the base is shortened by a quarter on the side of
            // its head when extended; the bounds stay as set), then the default
            29 | 33 => {
                let m = self.get_block_metadata(x, y, z);
                let s: [f64; 6] = if m & 8 != 0 {
                    match m & 7 {
                        0 => [0.0, 0.25, 0.0, 1.0, 1.0, 1.0],
                        1 => [0.0, 0.0, 0.0, 1.0, 0.75, 1.0],
                        2 => [0.0, 0.0, 0.25, 1.0, 1.0, 1.0],
                        3 => [0.0, 0.0, 0.0, 1.0, 1.0, 0.75],
                        4 => [0.25, 0.0, 0.0, 1.0, 1.0, 1.0],
                        5 => [0.0, 0.0, 0.0, 0.75, 1.0, 1.0],
                        _ => self.block_bounds.get(&id).unwrap_or(props.shape),
                    }
                } else {
                    [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]
                };
                self.block_bounds.insert(id, s);
                Some(table(&s))
            }
            // PistonHeadBlock: the bounds as last set (addCollisions leaves a full cube)
            34 => {
                let s = self.block_bounds.get(&id).unwrap_or(props.shape);
                Some(table(&s))
            }
            // MovingBlock: by its block entity
            36 => self.moving_collision_box(x, y, z),
            // SnowLayerBlock: (metadata & 7) * 0.125 high (float); a layer of metadata 0 is a flat plane
            78 => {
                let m = self.get_block_metadata(x, y, z) & 7;
                let s = props.shape;
                let top = (y as f32 + m as f32 * 0.125f32) as f64;
                Some(Aabb::new(x as f64 + s[0], y as f64 + s[1], z as f64 + s[2], x as f64 + s[3], top, z as f64 + s[5]))
            }
            // SlabBlock.addCollisions: updateShape (double: full; top half if metadata & 8; kept on the block), then
            // the default
            43 | 125 => {
                self.block_bounds.insert(id, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
                Some(Aabb::new(x as f64, y as f64, z as f64, x as f64 + 1.0, y as f64 + 1.0, z as f64 + 1.0))
            }
            44 | 126 => {
                let top = self.get_block_metadata(x, y, z) & 8 != 0;
                let (a, b) = if top { (0.5, 1.0) } else { (0.0, 0.5) };
                self.block_bounds.insert(id, [0.0, a, 0.0, 1.0, b, 1.0]);
                Some(Aabb::new(x as f64, y as f64 + a, z as f64, x as f64 + 1.0, y as f64 + b, z as f64 + 1.0))
            }
            // LadderBlock.getCollisionShape: updateShape(metadata) - a 1/8 slab against the wall it hangs on (2: south,
            // 3: north, 4: east, 5: west); any other metadata leaves the bounds as they were
            65 => {
                let m = self.get_block_metadata(x, y, z);
                let t = 0.125f32;
                let s: [f64; 6] = match m {
                    2 => [0.0, 0.0, (1.0f32 - t) as f64, 1.0, 1.0, 1.0],
                    3 => [0.0, 0.0, 0.0, 1.0, 1.0, t as f64],
                    4 => [(1.0f32 - t) as f64, 0.0, 0.0, 1.0, 1.0, 1.0],
                    5 => [0.0, 0.0, 0.0, t as f64, 1.0, 1.0],
                    _ => self.block_bounds.get(&id).unwrap_or(props.shape),
                };
                self.block_bounds.insert(id, s);
                Some(table(&s))
            }
            // CactusBlock: inset 1/16 (float arithmetic)
            81 => {
                let i = 0.0625f32;
                Some(Aabb::new(
                    (x as f32 + i) as f64,
                    y as f64,
                    (z as f32 + i) as f64,
                    ((x + 1) as f32 - i) as f64,
                    ((y + 1) as f32 - i) as f64,
                    ((z + 1) as f32 - i) as f64,
                ))
            }
            // SoulSandBlock: 1/8 lower
            88 => Some(Aabb::new(x as f64, y as f64, z as f64, (x + 1) as f64, ((y + 1) as f32 - 0.125f32) as f64, (z + 1) as f64)),
            // FarmlandBlock: a full cube
            60 => Some(Aabb::new(x as f64, y as f64, z as f64, (x + 1) as f64, (y + 1) as f64, (z + 1) as f64)),
            // CarpetBlock: y + 0 * 0.0625 - a flat plane
            171 => {
                let s = props.shape;
                Some(Aabb::new(x as f64 + s[0], y as f64 + s[1], z as f64 + s[2], x as f64 + s[3], (y as f32 + 0.0f32) as f64, z as f64 + s[5]))
            }
            // CakeBlock.getCollisionShape: the part left after the bites, 1/16 in from the sides and top (floats)
            92 => {
                let m = self.get_block_metadata(x, y, z);
                let i = 0.0625f32;
                let w = (1 + m * 2) as f32 / 16.0f32;
                Some(Aabb::new(
                    (x as f32 + w) as f64,
                    y as f64,
                    (z as f32 + i) as f64,
                    ((x + 1) as f32 - i) as f64,
                    ((y as f32 + 0.5f32) - i) as f64,
                    ((z + 1) as f32 - i) as f64,
                ))
            }
            // DoorBlock.getCollisionShape: updateShape(getCombinedMetadata), then the box it set
            64 | 71 => {
                let m = self.door_combined_metadata(x, y, z);
                Some(table(&door_shape(m)))
            }
            // SkullBlock.getCollisionShape: updateShape(metadata & 7) sets the box (the floor skull by default), then the box
            144 => {
                let m = self.get_block_metadata(x, y, z) & 7;
                Some(table(&skull_shape(m)))
            }
            // WallBlock.getCollisionShape: updateShape, then maxY 1.5 (left on the block)
            139 => {
                let mut s = self.wall_shape(x, y, z);
                s[4] = 1.5;
                self.block_bounds.insert(id, s);
                Some(table(&s))
            }
            // FenceGateBlock: none when open (metadata & 4), else a 1.5 high bar across its facing (float arithmetic)
            107 => {
                let m = self.get_block_metadata(x, y, z);
                if m & 4 != 0 {
                    None
                } else if m != 2 && m != 0 {
                    Some(Aabb::new(
                        (x as f32 + 0.375f32) as f64,
                        y as f64,
                        z as f64,
                        (x as f32 + 0.625f32) as f64,
                        (y as f32 + 1.5f32) as f64,
                        (z + 1) as f64,
                    ))
                } else {
                    Some(Aabb::new(
                        x as f64,
                        y as f64,
                        (z as f32 + 0.375f32) as f64,
                        (x + 1) as f64,
                        (y as f32 + 1.5f32) as f64,
                        (z as f32 + 0.625f32) as f64,
                    ))
                }
            }
            // LilyPadBlock: its bounds (it skips boats only)
            111 => Some(table(&props.shape)),
            // ChestBlock: the bounds as last set (the constructor's, or ChestBlock.updateShape from a ray trace)
            54 | 146 | 120 => Some(table(&self.block_bounds.get(&id).unwrap_or(props.shape))),
            // bounds from updateShape state (beds, anvils, daylight sensors)
            // BedBlock: updateShape always sets the default bounds (the constructor's)
            26 => Some(table(&props.shape)),
            // AnvilBlock: the bounds as last set (the constructor's full cube, or updateShape from a ray trace)
            145 => Some(table(&self.block_bounds.get(&id).unwrap_or(props.shape))),
            // TrapdoorBlock / CocoaBlock.getCollisionShape: updateShape(metadata), then the box it set (`ray_shapes.rs`)
            96 | 127 => {
                let s = self.ray_extra_bounds(id, x, y, z).expect("a ray shape for the class");
                Some(table(&s))
            }
            // DaylightDetectorBlock: the constructor's bounds, which its updateShape sets again every time
            // stained glass (`bp_ext::blocks`): a full cube like glass; the observer (203) too
            151 | 205 | 200 | 201 | 203 => Some(table(&props.shape)),
            // CUSTOM-ART's Easel and Disc Lathe: full cubes
            // (and the VOX kiln: its row is not a cube - it draws as a cauldron - but it is a solid full block, the hollow is lava; the VOX bell: its own small box)
            crate::custom_art::EASEL | crate::custom_art::DISC_LATHE | crate::sonar::SONAR | crate::bp_ext::vox_blocks::KILN => Some(table(&props.shape)),
            // (the bell's box follows how it hangs, `vox_blocks::bell_shape`)
            crate::bp_ext::vox_blocks::BELL => Some(table(&crate::bp_ext::vox_blocks::bell_shape(self.get_block_metadata(x, y, z)))),
            _ if DEFAULT_COLLISION.contains(&id) => Some(table(&props.shape)),
            // a block of ours without an arm above: its bounds when it is a cube, else nothing to collide with
            other if block::is_extension_block(other) => if props.is_cube { Some(table(&props.shape)) } else { None },
            other => panic!("collision box of block {other} ({}) not ported", props.class),
        }
    }

    /// `WallBlock.updateShape`: posts 1/4 in from the sides, extended to connected sides; a straight run is narrower
    /// and 13/16 high (float arithmetic).
    /// `DoorBlock.getCombinedMetadata`: the lower half's facing and open bit, the upper half bit 8 (the hinge bit 16 from
    /// the upper half's metadata bit 0).
    pub(super) fn door_combined_metadata(&mut self, x: i32, y: i32, z: i32) -> i32 {
        let here = self.get_block_metadata(x, y, z);
        let upper = here & 8 != 0;
        let (lower, top) = if upper {
            (self.get_block_metadata(x, y - 1, z), here)
        } else {
            (here, self.get_block_metadata(x, y + 1, z))
        };
        (lower & 7) | if upper { 8 } else { 0 } | if top & 1 != 0 { 16 } else { 0 }
    }

    pub(super) fn wall_shape(&mut self, x: i32, y: i32, z: i32) -> [f64; 6] {
        let n = self.fence_connects(139, x, y, z - 1);
        let s = self.fence_connects(139, x, y, z + 1);
        let w = self.fence_connects(139, x - 1, y, z);
        let e = self.fence_connects(139, x + 1, y, z);
        let (mut x0, mut x1, mut z0, mut z1, mut h) = (0.25f32, 0.75f32, 0.25f32, 0.75f32, 1.0f32);
        if n {
            z0 = 0.0;
        }
        if s {
            z1 = 1.0;
        }
        if w {
            x0 = 0.0;
        }
        if e {
            x1 = 1.0;
        }
        if n && s && !w && !e {
            h = 0.8125;
            x0 = 0.3125;
            x1 = 0.6875;
        } else if !n && !s && w && e {
            h = 0.8125;
            z0 = 0.3125;
            z1 = 0.6875;
        }
        [x0 as f64, 0.0, z0 as f64, x1 as f64, h as f64, z1 as f64]
    }

    /// `StairsBlock.isStair(block)` at a position.
    fn is_stair_at(&mut self, x: i32, y: i32, z: i32) -> bool {
        let id = self.get_block(x, y, z);
        id > 0 && block::is_stairs(id)
    }

    /// `isStairSameHalfSameFacing(x, y, z, metadata)`.
    fn stair_same(&mut self, x: i32, y: i32, z: i32, meta: i32) -> bool {
        self.is_stair_at(x, y, z) && self.get_block_metadata(x, y, z) == meta
    }

    /// `StairsBlock.addCollisions`: the base half slab, then the "inner stair" shape, then (for an inner stair beside a
    /// stair that makes a corner) the step shape; each box added if it meets `b`. All shape values are floats.
    fn stairs_collisions(&mut self, x: i32, y: i32, z: i32, b: &Aabb, out: &mut Vec<Aabb>) {
        let (base, inner, step) = self.stair_parts(x, y, z);
        let mut add = |s: [f32; 6]| {
            let c = Aabb::new(
                x as f64 + s[0] as f64,
                y as f64 + s[1] as f64,
                z as f64 + s[2] as f64,
                x as f64 + s[3] as f64,
                y as f64 + s[4] as f64,
                z as f64 + s[5] as f64,
            );
            if b.intersects(&c) {
                out.push(c);
            }
        };
        add(base);
        add(inner);
        if let Some(s) = step {
            add(s);
        }
        // setShape(0, 0, 0, 1, 1, 1): the block's bounds are left a full cube
        let id = self.get_block(x, y, z);
        self.block_bounds.insert(id, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    }

    /// The shapes `StairsBlock.setBaseShapeForCollisions`, `isInnerStair` and (when that says inner and `setStepShapeForCollisions` finds a
    /// stair beside) `setStepShapeForCollisions` set, in that order (floats). `addCollisions` tests each; `BlockRenderer.tesselateStairs` leaves the
    /// last as the block's bounds.
    pub(super) fn stair_parts(&mut self, x: i32, y: i32, z: i32) -> ([f32; 6], [f32; 6], Option<[f32; 6]>) {
        let meta = self.get_block_metadata(x, y, z);
        // setBaseShapeForCollisions
        let base = if meta & 4 != 0 { [0.0, 0.5, 0.0, 1.0, 1.0, 1.0] } else { [0.0, 0.0, 0.0, 1.0, 0.5, 1.0] };
        // isInnerStair
        let dir = meta & 3;
        let (mut y0, mut y1) = (0.5f32, 1.0f32);
        if meta & 4 != 0 {
            y0 = 0.0;
            y1 = 0.5;
        }
        let (mut x0, mut x1, mut z0, mut z1) = (0.0f32, 1.0f32, 0.0f32, 0.5f32);
        let mut inner = true;
        // (neighbour offset, the facings that matter) per facing, as in the original's four branches
        match dir {
            0 | 1 => {
                if dir == 0 {
                    x0 = 0.5;
                } else {
                    x1 = 0.5;
                }
                z1 = 1.0;
                let nx = if dir == 0 { x + 1 } else { x - 1 };
                let nm = self.get_block_metadata(nx, y, z);
                if self.is_stair_at(nx, y, z) && (meta & 4) == (nm & 4) {
                    let f = nm & 3;
                    if f == 3 && !self.stair_same(x, y, z + 1, meta) {
                        z1 = 0.5;
                        inner = false;
                    } else if f == 2 && !self.stair_same(x, y, z - 1, meta) {
                        z0 = 0.5;
                        inner = false;
                    }
                }
            }
            _ => {
                if dir == 2 {
                    z0 = 0.5;
                    z1 = 1.0;
                }
                let nz = if dir == 2 { z + 1 } else { z - 1 };
                let nm = self.get_block_metadata(x, y, nz);
                if self.is_stair_at(x, y, nz) && (meta & 4) == (nm & 4) {
                    let f = nm & 3;
                    if f == 1 && !self.stair_same(x + 1, y, z, meta) {
                        x1 = 0.5;
                        inner = false;
                    } else if f == 0 && !self.stair_same(x - 1, y, z, meta) {
                        x0 = 0.5;
                        inner = false;
                    }
                }
            }
        }
        let inner_shape = [x0, y0, z0, x1, y1, z1];
        // setStepShapeForCollisions
        let mut step_shape = None;
        if inner {
            let (mut sx0, mut sx1, mut sz0, mut sz1) = (0.0f32, 0.5f32, 0.5f32, 1.0f32);
            let mut step = false;
            match dir {
                0 | 1 => {
                    let nx = if dir == 0 { x - 1 } else { x + 1 };
                    let nm = self.get_block_metadata(nx, y, z);
                    if self.is_stair_at(nx, y, z) && (meta & 4) == (nm & 4) {
                        if dir == 1 {
                            sx0 = 0.5;
                            sx1 = 1.0;
                        }
                        let f = nm & 3;
                        if f == 3 && !self.stair_same(x, y, z - 1, meta) {
                            sz0 = 0.0;
                            sz1 = 0.5;
                            step = true;
                        } else if f == 2 && !self.stair_same(x, y, z + 1, meta) {
                            sz0 = 0.5;
                            sz1 = 1.0;
                            step = true;
                        }
                    }
                }
                _ => {
                    let nz = if dir == 2 { z - 1 } else { z + 1 };
                    let nm = self.get_block_metadata(x, y, nz);
                    if self.is_stair_at(x, y, nz) && (meta & 4) == (nm & 4) {
                        if dir == 2 {
                            sz0 = 0.0;
                            sz1 = 0.5;
                        }
                        let f = nm & 3;
                        if f == 1 && !self.stair_same(x - 1, y, z, meta) {
                            step = true;
                        } else if f == 0 && !self.stair_same(x + 1, y, z, meta) {
                            sx0 = 0.5;
                            sx1 = 1.0;
                            step = true;
                        }
                    }
                }
            }
            if step {
                step_shape = Some([sx0, y0, sz0, sx1, y1, sz1]);
            }
        }
        (base, inner_shape, step_shape)
    }

    /// What `BlockRenderer.tesselateInWorld` leaves in the shared bounds of the blocks it renders (all of `RenderChunk.compile`'s section, y then z
    /// then x, layer 0): a stair ends on its last step shape (`tesselateStairs` sets the base, the inner and perhaps the step shape), a fence on
    /// `updateShape` (the post with the connected arms, 1 high), a slab on `updateShape` (its half). The blocks rendered later overwrite the
    /// earlier ones' bounds, class by class, so the last one in the loop decides what `getCollisionShape` reads afterwards.
    pub fn render_section_bounds(&mut self, ox: i32, oy: i32, oz: i32) {
        for y in oy..oy + 16 {
            for z in oz..oz + 16 {
                for x in ox..ox + 16 {
                    let id = self.get_block(x, y, z);
                    if id <= 0 {
                        continue;
                    }
                    match id {
                        85 | 113 | 44 | 126 => self.update_shape_at(id, x, y, z),
                        _ if block::is_stairs(id) => {
                            let (_, inner, step) = self.stair_parts(x, y, z);
                            let s = step.unwrap_or(inner);
                            self.block_bounds.insert(id, s.map(|v| v as f64));
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    /// INTEG-SCAN: [`World::render_section_bounds`] without the 4096 `get_block` calls. One pass over the section's raw arrays with a static class table
    /// finds the cells of the three shape classes (fence, slab, stairs; ids 85 / 113 / 44 / 126 and the stairs) and the same `update_shape_at` /
    /// `stair_parts` calls then run on them, in the same (y, z, x) order (the raw index `y << 8 | z << 4 | x` ascending IS that order). The calls
    /// change only `block_bounds`, never a block, so the cells found first are the cells the one-by-one scan would have found. A section the fast
    /// path does not cover (no chunk, bands, malformed arrays) takes the old scan.
    pub fn render_section_bounds_fast(&mut self, ox: i32, oy: i32, oz: i32) {
        let Some(cells) = self.section_cells(ox, oy, oz, SHAPE_CLASS) else { return self.render_section_bounds(ox, oy, oz) };
        for i in cells {
            let (x, y, z) = (ox + (i & 15) as i32, oy + (i >> 8) as i32, oz + (i >> 4 & 15) as i32);
            let id = self.get_block(x, y, z);
            if id <= 0 {
                continue;
            }
            match id {
                85 | 113 | 44 | 126 => self.update_shape_at(id, x, y, z),
                _ if block::is_stairs(id) => {
                    let (_, inner, step) = self.stair_parts(x, y, z);
                    let s = step.unwrap_or(inner);
                    self.block_bounds.insert(id, s.map(|v| v as f64));
                }
                _ => {}
            }
        }
    }

    /// INTEG-SCAN: `RenderChunk.compile`'s `world.getBlockEntity(x, y, z)` for every block of the section that has a block entity (y, z, x order),
    /// found by the class table. A block entity that is stored already and is not a moving block is not asked for (`getBlockEntity` finds it and
    /// changes nothing, but its `get_mut` of the chunk bumps `Chunk::rev`, which makes the client's mesh-ahead compare whole columns again); a missing
    /// one is made and a piston one goes through the old call (a removed moving block leaves the map there).
    pub fn touch_section_block_entities(&mut self, ox: i32, oy: i32, oz: i32) {
        let Some(cells) = self.section_cells(ox, oy, oz, ENTITY_CLASS) else {
            for y in oy..oy + 16 {
                for z in oz..oz + 16 {
                    for x in ox..ox + 16 {
                        let id = self.get_block(x, y, z);
                        if id != 0 && block::by_id(id).is_some_and(|b| b.has_block_entity) {
                            let _ = self.get_block_entity(x, y, z);
                        }
                    }
                }
            }
            return;
        };
        for i in cells {
            let (x, y, z) = (ox + (i & 15) as i32, oy + (i >> 8) as i32, oz + (i >> 4 & 15) as i32);
            let key = BlockPos { x: x & 15, y, z: z & 15 };
            let stored = self.chunks.get(&(x >> 4, z >> 4)).is_some_and(|c| c.block_entities.get(&key).is_some_and(|be| !matches!(be, BlockEntity::Piston(_))));
            if !stored {
                let _ = self.get_block_entity(x, y, z);
            }
        }
    }

    /// The raw indices (`y << 8 | z << 4 | x`, ascending) of the cells of the section at block origin `(ox, oy, oz)` whose block is in one of the
    /// classes of `mask` (see [`class_table`]); None when the one-by-one scan must be used (the chunk or its band is not there, the section is
    /// outside the core band or the world's bounds, an array has an unexpected length: the reads then do what they always did).
    fn section_cells(&self, ox: i32, oy: i32, oz: i32, mask: u8) -> Option<Vec<u16>> {
        if !(0..256).contains(&oy) || !in_world(ox, oz) || !self.bounds.contains_y(oy) || !self.bounds.contains_y(oy + 15) {
            return None;
        }
        let chunk = self.chunks.get(&(ox >> 4, oz >> 4))?;
        let Some(section) = chunk.sections[(oy >> 4) as usize].as_ref() else { return Some(Vec::new()) };
        if section.blocks.len() != 4096 || section.add.as_ref().is_some_and(|a| a.len() != 2048) {
            return None;
        }
        let table = class_table();
        let mut out = Vec::new();
        match &section.add {
            None => {
                for (i, &b) in section.blocks.iter().enumerate() {
                    if table[b as usize] & mask != 0 {
                        out.push(i as u16);
                    }
                }
            }
            Some(add) => {
                for (i, &b) in section.blocks.iter().enumerate() {
                    let n = add[i >> 1];
                    let hi = (if i & 1 == 0 { n & 15 } else { n >> 4 & 15 }) as usize;
                    if table[hi << 8 | b as usize] & mask != 0 {
                        out.push(i as u16);
                    }
                }
            }
        }
        Some(out)
    }

    /// `PaneBlock.addCollisions` (iron bars, glass panes): up to two bars along x and two along z, thin (0.4375 ..
    /// 0.5625), full height, extended towards connected sides; each added if it meets the box.
    fn pane_collisions(&mut self, id: i32, x: i32, y: i32, z: i32, b: &Aabb, out: &mut Vec<Aabb>) {
        // PaneBlock.shouldConnectTo: an opaque cube, the same pane, or glass
        let connects = |w: &mut World, bx: i32, bz: i32| {
            let o = w.get_block(bx, y, bz);
            block::is_solid_render(o) || o == id || o == 20 || crate::bp_ext::blocks::pane_joins(id, o)
        };
        let n = connects(self, x, z - 1);
        let s = connects(self, x, z + 1);
        let w = connects(self, x - 1, z);
        let e = connects(self, x + 1, z);
        let mut last: Option<[f64; 6]> = None;
        // (`bp_pane_post`: a pane or bar with nothing beside it is a 2 x 2 pixel post, as in the modern game)
        let post = !n && !s && !w && !e && self.backports.is(mc_backports::Feature::PanePost);
        let mut add = |x0: f32, z0: f32, x1: f32, z1: f32| {
            last = Some([x0 as f64, 0.0, z0 as f64, x1 as f64, 1.0, z1 as f64]);
            let c = Aabb::new(x as f64 + x0 as f64, y as f64, z as f64 + z0 as f64, x as f64 + x1 as f64, y as f64 + 1.0, z as f64 + z1 as f64);
            if b.intersects(&c) {
                out.push(c);
            }
        };
        if post {
            add(0.4375, 0.4375, 0.5625, 0.5625);
        } else if (!w || !e) && (w || e || n || s) {
            if w && !e {
                add(0.0, 0.4375, 0.5, 0.5625);
            } else if !w && e {
                add(0.5, 0.4375, 1.0, 0.5625);
            }
        } else {
            add(0.0, 0.4375, 1.0, 0.5625);
        }
        if post {
        } else if (!n || !s) && (w || e || n || s) {
            if n && !s {
                add(0.4375, 0.0, 0.5625, 0.5);
            } else if !n && s {
                add(0.4375, 0.5, 0.5625, 1.0);
            }
        } else {
            add(0.4375, 0.0, 0.5625, 1.0);
        }
        // the shared block object keeps the last setShape
        if let Some(s) = last {
            self.block_bounds.insert(id, s);
        }
    }

    /// `FenceBlock.addCollisions`: a post, 1.5 high, extended towards connected sides - a z bar if north or south
    /// connects, an x bar if east or west does (or neither z side), each added if it meets the box. (Vanilla leaves
    /// the fence's bounds set to the last shape; nothing ported reads them.)
    fn fence_collisions(&mut self, id: i32, x: i32, y: i32, z: i32, b: &Aabb, out: &mut Vec<Aabb>) {
        let north = self.fence_connects(id, x, y, z - 1);
        let south = self.fence_connects(id, x, y, z + 1);
        let west = self.fence_connects(id, x - 1, y, z);
        let east = self.fence_connects(id, x + 1, y, z);
        let mut add = |x0: f32, z0: f32, x1: f32, z1: f32| {
            let c = Aabb::new(x as f64 + x0 as f64, y as f64, z as f64 + z0 as f64, x as f64 + x1 as f64, y as f64 + 1.5, z as f64 + z1 as f64);
            if b.intersects(&c) {
                out.push(c);
            }
        };
        let (mut x0, mut x1, mut z0, mut z1) = (0.375f32, 0.625f32, 0.375f32, 0.625f32);
        if north {
            z0 = 0.0;
        }
        if south {
            z1 = 1.0;
        }
        if north || south {
            add(x0, z0, x1, z1);
        }
        let (zz0, zz1) = (0.375f32, 0.625f32);
        if west {
            x0 = 0.0;
        }
        if east {
            x1 = 1.0;
        }
        if west || east || !north && !south {
            add(x0, zz0, x1, zz1);
        }
        // the fence's bounds are left at the last setShape
        let (fz0, fz1) = (if north { 0.0f32 } else { zz0 }, if south { 1.0f32 } else { zz1 });
        self.block_bounds.insert(id, [x0 as f64, 0.0, fz0 as f64, x1 as f64, 1.0, fz1 as f64]);
    }

    /// `Block.getCollisionShape` (not `addCollisions`): fences and slabs use their current, mutated bounds; the rest
    /// as in [`World::collision_box`].
    pub fn collision_shape(&mut self, id: i32, x: i32, y: i32, z: i32) -> Option<Aabb> {
        match id {
            // (the end portal block has no `getCollisionShape` of its own: the default's box from its bounds, which `updateShape` -
            // reached by a ray trace - makes a plate 1/16 high; until then a full cube, so a world's `isFullCube` says yes)
            85 | 113 | 43 | 44 | 125 | 126 | 34 | 101 | 102 | 202 | 154 | 117 | 118 | 119 => {
                let s = self.block_bounds.get(&id).unwrap_or(block::by_id(id).expect("registered").shape);
                Some(Aabb::new(x as f64 + s[0], y as f64 + s[1], z as f64 + s[2], x as f64 + s[3], y as f64 + s[4], z as f64 + s[5]))
            }
            // stairs: their bounds as last set (addCollisions resets them to a full cube, rayTrace leaves a corner)
            _ if block::is_stairs(id) => {
                let s = self.block_bounds.get(&id).unwrap_or(block::by_id(id).expect("registered").shape);
                Some(Aabb::new(x as f64 + s[0], y as f64 + s[1], z as f64 + s[2], x as f64 + s[3], y as f64 + s[4], z as f64 + s[5]))
            }
            // walls and cake compute theirs
            _ => self.collision_box(id, x, y, z),
        }
    }

    /// `FenceBlock.shouldConnectTo`: the same fence or a fence gate, else an opaque full cube that is not a pumpkin
    /// or melon (material PUMPKIN).
    pub(super) fn fence_connects(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let other = self.get_block(x, y, z);
        if other == id || other == 107 {
            return true;
        }
        match block::by_id(other) {
            Some(b) => b.material.props().solid_blocking && b.is_cube && b.material != Material::Pumpkin,
            None => false,
        }
    }

    /// `Entity.checkBlockCollisions`: `onEntityCollision` of every block the box (shrunk by 0.001) touches.
    pub(super) fn check_block_collisions(&mut self, e: &mut EntityBase, damage: &mut Vec<crate::entity::HazardOp>) {
        // the entity is ticked on a copy (tick_entity): the blocks it touches (plates, tripwire, buttons) look the
        // entities up in the map, so its live state goes there first - vanilla's block sees the moved entity
        if let Some(live) = self.entity_map.get_mut(&e.id) {
            live.base_mut().clone_from(e);
        }
        let x0 = floor_d(e.shape.min_x + 0.001);
        let y0 = floor_d(e.shape.min_y + 0.001);
        let z0 = floor_d(e.shape.min_z + 0.001);
        let x1 = floor_d(e.shape.max_x - 0.001);
        let y1 = floor_d(e.shape.max_y - 0.001);
        let z1 = floor_d(e.shape.max_z - 0.001);
        if !self.is_area_loaded_box(x0, y0, z0, x1, y1, z1) {
            return;
        }
        for x in x0..=x1 {
            for y in y0..=y1 {
                for z in z0..=z1 {
                    let ops = damage.len();
                    self.block_collision_at(e, x, y, z, damage);
                    if damage.len() > ops && damage.last() == Some(&crate::entity::HazardOp::EndPortal) {
                        // `Entity.changeDimension(1)` switched the entity's world: the cells after this one are read, and collided with,
                        // in the destination (the loop's bounds are the old ones)
                        for rx in x..=x1 {
                            for ry in (if rx == x { y } else { y0 })..=y1 {
                                for rz in (if rx == x && ry == y { z + 1 } else { z0 })..=z1 {
                                    e.portal_rest.push((rx, ry, rz));
                                }
                            }
                        }
                        return;
                    }
                }
            }
        }
    }

    /// `block.onEntityCollision(world, x, y, z, entity)` of the block at (x, y, z) (`Entity.checkBlockCollisions`' loop body).
    pub(super) fn block_collision_at(&mut self, e: &mut EntityBase, x: i32, y: i32, z: i32, damage: &mut Vec<crate::entity::HazardOp>) {
        match self.get_block(x, y, z) {
            // onCobwebCollision
            30 => {
                if !e.ignores_cobweb {
                    e.in_cobweb = true;
                    e.fall_distance = 0.0;
                }
            }
            88 => {
                e.velocity_x *= 0.4;
                e.velocity_z *= 0.4;
            }
            // (plates, tripwire, wooden buttons and detector rails: `!world.isMultiplayer` - a client's copy of a mob presses nothing)
            // (the client's own body too: `isMultiplayer` is what the original tests)
            id @ (70 | 72 | 147 | 148) if !self.remote_mob_move && !self.is_multiplayer => self.plate_entity_collision(id, x, y, z),
            132 if !self.remote_mob_move && !self.is_multiplayer => self.tripwire_entity_collision(x, y, z),
            143 if !self.remote_mob_move && !self.is_multiplayer => self.button_entity_collision(143, x, y, z),
            // PortalBlock.onEntityCollision: onPortalCollision (nothing rides it, it rides nothing)
            90 => damage.push(crate::entity::HazardOp::Portal),
            // DetectorRailBlock.onEntityCollision
            28 if !self.remote_mob_move && !self.is_multiplayer => {
                let m = self.get_block_metadata(x, y, z);
                if m & 8 == 0 {
                    self.detector_update_output_state(x, y, z, m);
                }
            }
            // EndPortalBlock.onEntityCollision: changeDimension(1) for an entity with no vehicle or rider, `!world.isMultiplayer`
            119 if !self.is_multiplayer => {
                if e.vehicle.is_none() && e.rider.is_none() {
                    if e.portal_player {
                        self.end_portal_hit = true;
                    } else {
                        damage.push(crate::entity::HazardOp::EndPortal);
                    }
                }
            }
            // a wither rose (`bp_wither_rose`, `WitherRoseBlock.entityInside`): the entity gets Wither at the next entity tick (server only)
            204 if !self.is_multiplayer && !self.remote_mob_move && self.backports.is(mc_backports::Feature::WitherRose) => self.wither_rose_touches.push(e.id),
            77 => {} // stone button: only wooden ones (143) react
            81 => damage.push(crate::entity::HazardOp::Cactus), // CactusBlock: takeDamage(CACTUS, 1)
            _ => {}  // Block.onEntityCollision (TNT reacts to burning arrows only)
        }
    }

    /// `World.containsFireSource(box)`: fire or lava in the blocks the box covers, if loaded.
    pub(super) fn contains_fire_source(&mut self, b: &Aabb) -> bool {
        let (x0, x1) = (floor_d(b.min_x), floor_d(b.max_x + 1.0));
        let (y0, y1) = (floor_d(b.min_y), floor_d(b.max_y + 1.0));
        let (z0, z1) = (floor_d(b.min_z), floor_d(b.max_z + 1.0));
        if self.is_area_loaded_box(x0, y0, z0, x1, y1, z1) {
            for x in x0..x1 {
                for y in y0..y1 {
                    for z in z0..z1 {
                        let id = self.get_block(x, y, z);
                        if id == 51 || id == 10 || id == 11 {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
}

/// `SkullBlock.updateShape` (metadata & 7): the floor skull (1 and the default), or the wall skull of its facing (2..5).
/// The float bounds are exact in f64.
pub(super) fn skull_shape(metadata: i32) -> [f64; 6] {
    match metadata {
        2 => [0.25, 0.25, 0.5, 0.75, 0.75, 1.0],
        3 => [0.25, 0.25, 0.0, 0.75, 0.75, 0.5],
        4 => [0.5, 0.25, 0.25, 1.0, 0.75, 0.75],
        5 => [0.0, 0.25, 0.25, 0.5, 0.75, 0.75],
        _ => [0.25, 0.0, 0.25, 0.75, 0.5, 0.75],
    }
}

/// Blocks whose collision box is their bounds (`Block.getCollisionShape` not overridden by their class or its
/// superclasses, and bounds not changed by `updateShape` on the server).
/// `DoorBlock.updateShape(metadata)` (the box set for the combined metadata: facing 0-3, open bit 4, hinge bit 16);
/// the constructor's 1 x 2 x 1 box is replaced in every branch.
pub(super) fn door_shape(metadata: i32) -> [f64; 6] {
    let t = 0.1875f64;
    let open = metadata & 4 != 0;
    let hinge = metadata & 16 != 0;
    match metadata & 3 {
        0 if open && !hinge => [0.0, 0.0, 0.0, 1.0, 1.0, t],
        0 if open => [0.0, 0.0, 1.0 - t, 1.0, 1.0, 1.0],
        0 => [0.0, 0.0, 0.0, t, 1.0, 1.0],
        1 if open && !hinge => [1.0 - t, 0.0, 0.0, 1.0, 1.0, 1.0],
        1 if open => [0.0, 0.0, 0.0, t, 1.0, 1.0],
        1 => [0.0, 0.0, 0.0, 1.0, 1.0, t],
        2 if open && !hinge => [0.0, 0.0, 1.0 - t, 1.0, 1.0, 1.0],
        2 if open => [0.0, 0.0, 0.0, 1.0, 1.0, t],
        2 => [1.0 - t, 0.0, 0.0, 1.0, 1.0, 1.0],
        _ if open && !hinge => [0.0, 0.0, 0.0, t, 1.0, 1.0],
        _ if open => [1.0 - t, 0.0, 0.0, 1.0, 1.0, 1.0],
        _ => [0.0, 0.0, 1.0 - t, 1.0, 1.0, 1.0],
    }
}

/// The ids of [`DEFAULT_COLLISION`] as a bit set (all below 256).
const DEFAULT_COLLISION_BITS: [u64; 4] = {
    let mut bits = [0u64; 4];
    let mut i = 0;
    while i < DEFAULT_COLLISION.len() {
        let id = DEFAULT_COLLISION[i] as usize;
        bits[id >> 6] |= 1u64 << (id & 63);
        i += 1;
    }
    bits
};

/// `id` is one of the blocks whose collision box is their bounds (`DEFAULT_COLLISION`: the last arm of [`World::collision_box`], which no
/// other arm of it shares an id with).
#[inline]
fn is_default_collision(id: i32) -> bool {
    (id as u32) < 256 && DEFAULT_COLLISION_BITS[(id >> 6) as usize] >> (id & 63) & 1 != 0
}

/// The collision box of a block of [`is_default_collision`]: its table bounds at the position.
#[inline]
fn default_collision_box(id: i32, x: i32, y: i32, z: i32) -> Aabb {
    let s = &block::by_id(id).expect("registered").shape;
    Aabb::new(x as f64 + s[0], y as f64 + s[1], z as f64 + s[2], x as f64 + s[3], y as f64 + s[4], z as f64 + s[5])
}

const DEFAULT_COLLISION: [i32; 75] = [
    1, 2, 3, 4, 5, 7, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 35, 41, 42, 45, 46, 47, 48, 49, 52, 56, 57,
    58, 61, 62, 73, 74, 79, 80, 82, 84, 86, 87, 89, 91, 93, 94, 95, 97, 98, 99, 100, 103, 110, 112, 116, 121, 122, 123,
    124, 129, 130, 133, 137, 138, 140, 149, 150, 152, 153, 155, 158, 159, 170, 172, 173,
];

/// SRV-MOB-MOVE: the fast path of the collision scan for the plain full blocks gives what `collision_box` gives.
#[cfg(test)]
mod default_collision_tests {
    use super::*;

    #[test]
    fn the_default_collision_box_is_what_collision_box_returns() {
        let mut w = World::new(true);
        let mut n = 0;
        for id in 0..4096 {
            if !is_default_collision(id) {
                continue;
            }
            n += 1;
            for (x, y, z) in [(0, 64, 0), (-7, 3, 12), (100, 200, -33)] {
                let want = w.collision_box(id, x, y, z).expect("a box");
                let got = default_collision_box(id, x, y, z);
                assert_eq!(format!("{want:?}"), format!("{got:?}"), "block {id}");
            }
        }
        assert_eq!(n, DEFAULT_COLLISION.len());
    }
}

#[cfg(test)]
mod add_log_tests {
    use super::*;

    #[test]
    fn the_entity_add_log_is_bounded_and_keeps_the_newest() {
        let mut w = World::new(true);
        for i in 0..(3 * ENTITY_ADD_LOG_CAP as i32) {
            w.log_entity_added(i, "Item");
            assert!(w.entity_add_log.len() <= ENTITY_ADD_LOG_CAP);
        }
        assert_eq!(w.entity_add_log.last().map(|e| e.0), Some(3 * ENTITY_ADD_LOG_CAP as i32 - 1));
        // in order, without gaps
        assert!(w.entity_add_log.windows(2).all(|p| p[1].0 == p[0].0 + 1));
        // a short run keeps everything
        let mut w = World::new(true);
        for i in 0..100 {
            w.log_entity_added(i, "Item");
        }
        assert_eq!(w.entity_add_log.len(), 100);
    }

    #[test]
    fn what_is_remembered_of_removed_entities_is_bounded_and_forgets_the_oldest() {
        // slice M1: the three tables grew by every entity that left the world, for as long as the server ran
        let mut w = World::new(true);
        for id in 0..(4 * REMOVED_LIMIT as u64) {
            w.remember_removed(id, (id as f64, 64.0, 0.0));
            w.removed_names.insert(id, "Zombie");
            w.removed_eyes.insert(id, 1.62);
            assert!(w.removed_order.len() <= REMOVED_LIMIT + 1);
            // (only the oldest quarter goes at an overflow: once full it never holds less than three quarters)
            assert!(id < REMOVED_LIMIT as u64 || w.removed_order.len() >= REMOVED_LIMIT * 3 / 4, "{id}");
        }
        for t in [w.removed_positions.len(), w.removed_names.len(), w.removed_eyes.len()] {
            assert!((REMOVED_LIMIT * 3 / 4..=REMOVED_LIMIT + 1).contains(&t), "{t}");
        }
        let newest = 4 * REMOVED_LIMIT as u64 - 1;
        assert_eq!(w.removed_positions.get(&newest), Some(&(newest as f64, 64.0, 0.0)));
        assert!(!w.removed_positions.contains_key(&0), "the oldest are gone");
        // the same entity noted again is not queued twice
        let n = w.removed_order.len();
        w.remember_removed(newest, (1.0, 2.0, 3.0));
        assert_eq!(w.removed_order.len(), n);
        assert_eq!(w.removed_positions.get(&newest), Some(&(1.0, 2.0, 3.0)));
    }
}

#[cfg(test)]
#[path = "perf6_collision_tests.rs"]
mod perf6_collision_tests;

/// INTEG-SCAN: the classes of [`class_table`]: bit 0 a block with a block entity, bit 1 a block `render_section_bounds` rebuilds the shared shape of.
pub const ENTITY_CLASS: u8 = 1;
pub const SHAPE_CLASS: u8 = 2;

/// INTEG-SCAN: per block id (0..4096) the classes it is in, derived from the block registry once (a test checks it against `block::by_id` for every id).
pub fn class_table() -> &'static [u8; 4096] {
    static TABLE: std::sync::OnceLock<Box<[u8; 4096]>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = Box::new([0u8; 4096]);
        for id in 1..4096i32 {
            if block::by_id(id).is_some_and(|b| b.has_block_entity) {
                t[id as usize] |= ENTITY_CLASS;
            }
            if matches!(id, 85 | 113 | 44 | 126) || block::is_stairs(id) {
                t[id as usize] |= SHAPE_CLASS;
            }
        }
        t
    })
}

#[cfg(test)]
mod unknown_block_tests {
    use super::*;

    /// A block id this build lacks (a newer server's) is a solid cube for the collision, never a panic.
    #[test]
    fn an_unknown_block_id_is_a_solid_cube() {
        let mut w = World::new(true);
        assert!(block::registered(3000).is_none());
        let c = w.collision_box(3000, 4, 5, 6).expect("a solid cube");
        assert_eq!((c.min_x, c.min_y, c.min_z, c.max_x, c.max_y, c.max_z), (4.0, 5.0, 6.0, 5.0, 6.0, 7.0));
    }
}
