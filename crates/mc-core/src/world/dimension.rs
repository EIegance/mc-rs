//! Dimensions: the Nether as a second [`World`], and the statics vanilla's worlds share (counters and Randoms that are
//! fields of classes, not of a world), which move from one world to the other when the server switches between them.

use super::*;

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
    block_bounds: HashMap<i32, [f64; 6]>,
    item_random: Option<JavaRandom>,
    shuffle_random: JavaRandom,
    live_seed: Option<i64>,
}

impl World {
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
            shuffle_random: self.shuffle_random.clone(),
            live_seed: self.live_seed,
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
        self.shuffle_random = s.shuffle_random;
        self.live_seed = s.live_seed;
    }

    /// The Nether of a server whose overworld is `overworld` (`new ServerWorld(.., dimension -1)` with a
    /// `DerivedWorldData`): the overworld's time, spawn point, difficulty and game rules; its own chunk source
    /// (`NetherChunkGenerator`) and `World.random` (unseeded in vanilla: the oracle pins it, a live server seeds it).
    pub fn new_nether_of(overworld: &World, seed: i64, random_seed: i64) -> World {
        let mut w = World::new(false);
        w.dimension = -1;
        w.yeets_water = true;
        let structures = overworld.source.as_ref().is_none_or(|s| s.place_structures);
        let mut source = ChunkSource::new_nether(seed);
        source.place_structures = structures;
        w.source = Some(Box::new(source));
        w.random.set_seed(random_seed);
        w.log_changes = true;
        w.populate_entities = true;
        w.difficulty = overworld.difficulty;
        w.spawn_animals = overworld.spawn_animals;
        w.spawn_monsters = overworld.spawn_monsters;
        w.do_mob_spawning = overworld.do_mob_spawning;
        w.mob_griefing = overworld.mob_griefing;
        w.calendar = overworld.calendar;
        w.spawn_point = overworld.spawn_point;
        w.sync_time_from(overworld);
        w.put_statics(overworld.take_statics());
        // (the weather stays clear: vanilla makes the Nether at start-up, taking the overworld's rain at that moment)
        w.init_weather_and_darkness();
        w
    }

    /// `ReadOnlyServerWorld`: the time comes from the overworld's data.
    pub fn sync_time_from(&mut self, overworld: &World) {
        self.time = overworld.time;
        self.day_time = overworld.day_time;
    }
}
