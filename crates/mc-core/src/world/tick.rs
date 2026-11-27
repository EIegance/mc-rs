//! The server's world tick without players (`ServerWorld.tick`), bug-for-bug: weather (`World.tickWeather`, drawing
//! `World.random`), the ambient darkness, time, `doScheduledTicks` (at most 1000 due ticks, each run with
//! `World.random` if its chunk is loaded, else rescheduled with delay 0), the villages (`SavedVillageData.tick`, see
//! `villagers.rs`) and the village siege's midnight draw.
//!
//! With players (only their positions are modelled), `tickChunks` runs for the 15x15 chunks around each: the light
//! check near a random player, the cave sound, `WorldChunk.tick` (light gaps), lightning (recorded; see D51), snow
//! and ice, and three random block ticks per section with random-ticking blocks, positions from `randomTickLCG`.
//!
//! Not modelled: mob spawning (the oracle turns it off), chunk unloading (nothing is queued), the player chunk map,
//! portal cleanup. Block events (pistons) run at the end of the
//! tick (`world::pistons`). Entities are not ticked here (vanilla ticks them separately).
//!
//! Extending (mod system, planned, item 3): mod tick events run at fixed points of this order, on the tick thread,
//! after the vanilla step they follow; with no mod active they are a skipped branch. A mod must not draw from
//! `World.random` here unless it means to change what vanilla draws next: every later random tick, weather roll and
//! scheduled tick would shift.

use super::*;
use crate::entity::Entity;

/// `ChunkPos` as a hash-set key: `hashCode()` is `x ^ z`, which collides so often that the ticking set's buckets
/// become tree bins, ordered among equal hashes by `System.identityHashCode` - carried here as `identity`.
#[derive(Clone, Copy, Debug)]
pub struct ChunkPos {
    pub x: i32,
    pub z: i32,
    pub identity: i32,
}

impl mc_jvm::JavaKey for ChunkPos {
    fn hash_code(&self) -> i32 {
        self.x ^ self.z
    }
    fn java_equals(&self, other: &Self) -> bool {
        self.x == other.x && self.z == other.z
    }
    fn compare_to(&self, _other: &Self) -> Option<std::cmp::Ordering> {
        None
    }
    fn identity_hash(&self) -> Option<i32> {
        Some(self.identity)
    }
}

/// Identity hashes for new objects: HotSpot's xorshift (`hashCode=5`, its fixed Y, Z, W; X depends on the JVM's
/// history - an arbitrary value here). HotSpot assigns them lazily on first use and shares the generator with every
/// other object on the thread, so vanilla's ticking-chunk order is not reproducible run to run; this hands one to each
/// new key at insertion. Tests supply the original's values instead.
#[derive(Clone, Debug)]
pub struct IdentityHashes {
    state: [u32; 4],
}

impl Default for IdentityHashes {
    fn default() -> Self {
        Self { state: [0x2545_F491, 842502087, 0x8767, 273326509] }
    }
}

impl IdentityHashes {
    pub fn next(&mut self) -> i32 {
        let [x, y, z, w] = self.state;
        let mut t = x;
        t ^= t << 11;
        let v = (w ^ (w >> 19)) ^ (t ^ (t >> 8));
        self.state = [y, z, w, v];
        let h = (v & 0x7FFF_FFFF) as i32;
        if h == 0 { 0xBAD } else { h }
    }
}

/// Which chunks of the players' squares were inserted into a chunk set already: a bitmap over the squares' bounding box.
/// `None` from [`ChunkSeen::new`] when that box is too large for one (players far apart): the caller then uses the plain `insert`.
pub(super) struct ChunkSeen {
    x0: i32,
    z0: i32,
    w: usize,
    bits: Vec<u64>,
}

impl ChunkSeen {
    /// The bitmap for the squares of `radius` chunks around each of `centres` (chunk coordinates); `None` for no centre or a box over
    /// 2^18 chunks.
    pub(super) fn new(centres: impl Iterator<Item = (i32, i32)>, radius: i32) -> Option<Self> {
        let (mut x0, mut z0, mut x1, mut z1) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
        for (cx, cz) in centres {
            x0 = x0.min(cx as i64 - radius as i64);
            z0 = z0.min(cz as i64 - radius as i64);
            x1 = x1.max(cx as i64 + radius as i64);
            z1 = z1.max(cz as i64 + radius as i64);
        }
        if x0 > x1 {
            return None;
        }
        let (w, h) = ((x1 - x0 + 1) as u64, (z1 - z0 + 1) as u64);
        if w * h > 1 << 18 {
            return None;
        }
        Some(Self { x0: x0 as i32, z0: z0 as i32, w: w as usize, bits: vec![0; (w * h).div_ceil(64) as usize] })
    }

    /// Marks the chunk; true when it was marked already.
    pub(super) fn set(&mut self, x: i32, z: i32) -> bool {
        let i = (z - self.z0) as usize * self.w + (x - self.x0) as usize;
        let (word, bit) = (i >> 6, 1u64 << (i & 63));
        let was = self.bits[word] & bit != 0;
        self.bits[word] |= bit;
        was
    }
}

/// `World.purgeTickingChunks`' set: for each player (chunk coordinates `centres`) the square of `radius` chunks around it, added in
/// x-major order, `identity(x, z)` called once per cell in that order (also for a cell the set has already). `bitmap`: skip the cells
/// of an earlier square (`HashSet.add` of an equal key changes nothing) and add a first-seen one with `insert_absent`, which spares
/// the map its equality searches; the entries and their order are the same as with the plain `insert` (`bitmap` false).
pub(super) fn fill_ticking_set(set: &mut mc_jvm::JavaHashMap<(), ChunkPos>, centres: &[(i32, i32)], radius: i32, mut identity: impl FnMut(i32, i32) -> i32, bitmap: bool) {
    let mut seen = if bitmap { ChunkSeen::new(centres.iter().copied(), radius) } else { None };
    for &(cx, cz) in centres {
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                let (x, z) = (dx + cx, dz + cz);
                let key = ChunkPos { x, z, identity: identity(x, z) };
                match &mut seen {
                    Some(s) => {
                        if !s.set(x, z) {
                            set.insert_absent(key, ());
                        }
                    }
                    None => {
                        set.insert(key, ());
                    }
                }
            }
        }
    }
}

/// `NaturalSpawner.tick`'s chunk map (`eligibleChunksForSpawning`, value true = edge ring) for the squares of `r` chunks around each
/// player: inner cells `put(pos, false)`, edge cells `put(pos, true)` unless present. `identity` and `bitmap` as in
/// [`fill_ticking_set`]: a cell of an earlier square is only looked up when an inner cell must turn its entry to false.
pub(super) fn fill_spawn_set(set: &mut mc_jvm::JavaHashMap<bool, ChunkPos>, centres: &[(i32, i32)], r: i32, mut identity: impl FnMut(i32, i32) -> i32, bitmap: bool) {
    let mut seen = if bitmap { ChunkSeen::new(centres.iter().copied(), r) } else { None };
    for &(cx, cz) in centres {
        for dx in -r..=r {
            for dz in -r..=r {
                let edge = dx == -r || dx == r || dz == -r || dz == r;
                let (x, z) = (dx + cx, dz + cz);
                let key = ChunkPos { x, z, identity: identity(x, z) };
                match &mut seen {
                    Some(s) => {
                        if !s.set(x, z) {
                            set.insert_absent(key, edge);
                        } else if !edge {
                            // (`put(key, false)`: the entry of an earlier player's edge ring becomes an inner one; the old key stays)
                            *set.get_mut(&key).expect("a chunk of an earlier square is in the map") = false;
                        }
                    }
                    None => {
                        if !edge {
                            set.insert(key, false);
                        } else if !set.contains_key(&key) {
                            set.insert(key, true);
                        }
                    }
                }
            }
        }
    }
}

/// `WorldData` rain / thunder state and `World.rain` / `thunder` (with their previous values).
#[derive(Clone, Copy, Debug, Default)]
pub struct Weather {
    pub rain_time: i32,
    pub thunder_time: i32,
    pub raining: bool,
    pub thundering: bool,
    pub rain: f32,
    pub prev_rain: f32,
    pub thunder: f32,
    pub prev_thunder: f32,
}

impl World {
    /// One tick of a world the single-player sandbox runs itself (the integrated server's `ServerWorld.tick`, then
    /// `tickEntities`): `players` (the feet positions) are the world's players for BOTH halves. The entities need them as
    /// well as the spawner and the random ticks: `MobEntity.checkDespawn` looks for the nearest player and removes a mob
    /// beyond 128 blocks at once (32 after 600 ticks, 1 in 800); with no player in the list nothing ever despawns and the
    /// natural spawner's mobs pile up until its caps (P1: a new world's ocean full of squid, hundreds of entities).
    pub fn tick_sandbox(&mut self, players: Vec<(f64, f64, f64)>) {
        self.players = players;
        self.tick_server();
        self.lightning_strikes.clear();
        self.tick_entities();
    }

    /// `ServerWorld.tick()` with no players online.
    /// `World.getCalendar()`: the calendar is set from the clock again whenever it is read on a tick with `getTime() % 600 == 0` (the
    /// spawner's bat rule and the zombies' / skeletons' Halloween pumpkins read it). Refreshing on every such tick is the same: the reads
    /// of one tick all see the date of that tick, and the ones between two refreshes see the last.
    pub(crate) fn refresh_calendar(&mut self) {
        if self.time % 600 == 0 {
            if let Some(clock) = self.calendar_clock {
                self.calendar = clock();
            }
        }
    }

    pub fn tick_server(&mut self) {
        crate::hang_note::set(crate::hang_note::Note::WorldTick);
        // MinecraftServer.tickWorlds: "pools" first
        self.vec3_pool.tick();
        for &id in &self.player_ids {
            if let Some(Entity::Player(p)) = self.entity_map.get(&id) {
                if self.player_names.get(&id) != Some(&p.name) {
                    self.player_names.insert(id, p.name.clone());
                }
            }
        }
        // (not vanilla state: the logs only tests read, and the names of players long gone)
        self.trim_observation_logs();
        if self.time % 100 == 0 {
            self.prune_player_names();
        }
        self.tick_weather();
        if self.can_skip_night() {
            if self.game_rules.get_bool("doDaylightCycle") {
                let t = self.day_time + 24000;
                let skipped = (t - t % 24000) - self.day_time;
                self.day_time = t - t % 24000;
                // (the F3 day counter: a slept-through night counts as the time it skipped)
                if self.dimension == 0 && self.played_active {
                    self.played_ticks += skipped.max(0);
                }
            }
            self.wake_sleeping_players();
        }
        self.refresh_calendar();
        // the mob spawner (gamerule doMobSpawning; creatures every 400 ticks of the world time)
        if self.do_mob_spawning {
            let (monsters, animals, rare) = (self.spawn_monsters, self.spawn_animals, self.time % 400 == 0);
            self.natural_spawner_tick(monsters, animals, rare);
        }
        // ServerChunkCache.tick: chunks nobody needs are unloaded
        self.chunk_cache_tick();
        if !self.bounds.is_vanilla() {
            // extension `worldgen`: the vertical loading of the bands (WG-D4)
            self.band_tick();
        }
        // the biome cache's cleanup and canSkipNight (players) change nothing observable here
        let dark = self.calculate_ambient_darkness(1.0);
        if dark != self.ambient_darkness {
            self.ambient_darkness = dark;
        }
        // (the Nether and the End read the overworld's time: `DerivedWorldData.setTime` does nothing; the server copies it)
        if self.dimension == 0 {
            self.time += 1;
            if self.played_active {
                self.played_ticks += 1;
            }
            if self.game_rules.get_bool("doDaylightCycle") {
                self.day_time += 1;
            }
        }
        self.jukebox_play_tick();
        self.do_scheduled_ticks(false);
        self.tick_chunks();
        if self.server_relight {
            // the extension `server-relight`: chunks made ready by this tick are lit before the chunk map sends its changes
            self.light_flush();
        }
        // ServerWorld.tick: the chunk map (block changes go out to the players)
        self.with_hooks(|h, w| h.chunk_map_tick(w));
        self.villages_tick();
        if self.vox.is_some() {
            self.vox_tick();
        }
        self.village_siege_tick();
        self.portal_forcer_tick();
        self.do_block_events();
        if self.bedrock_tnt.is_some() {
            // the extension `breakable-bedrock`: resolve the blasts of the last ticks, heal, refresh the cracks
            self.bedrock_tick();
        }
    }

    /// The ticking chunks in `HashSet` iteration order (as last built).
    pub fn ticking_chunk_order(&self) -> Vec<(i32, i32)> {
        self.ticking_chunks.key_list().iter().map(|p| (p.x, p.z)).collect()
    }

    /// `World.isThundering()`: thunder strength (times rain) above 0.9.
    pub fn is_thundering(&self) -> bool {
        (self.get_thunder(1.0) as f64) > 0.9
    }

    pub(super) fn next_lcg(&mut self) -> i32 {
        self.random_tick_lcg = self.random_tick_lcg.wrapping_mul(3).wrapping_add(1013904223);
        self.random_tick_lcg >> 2
    }

    /// `World.purgeTickingChunks` + `ServerWorld.tickChunks`.
    fn tick_chunks(&mut self) {
        self.ticking_chunks.clear();
        // (the literal 7 of `purgeTickingChunks`; the extension `simulation-distance` replaces it, vanilla is 7)
        // (a view distance below the radius: the ring past the held chunks is not ticked, as it would be generated for nothing)
        let radius = self.simulation_distance.min(self.held_view.unwrap_or(i32::MAX));
        let centres: Vec<(i32, i32)> = self.players.iter().map(|&(px, _, pz)| ((px / 16.0).floor() as i32, (pz / 16.0).floor() as i32)).collect();
        let (identity_override, identities) = (&self.identity_override, &mut self.identities);
        fill_ticking_set(
            &mut self.ticking_chunks,
            &centres,
            radius,
            |x, z| match identity_override {
                Some(m) => *m.get(&(x, z)).expect("identity hash of a ticking chunk"),
                None => identities.next(),
            },
            true,
        );
        if self.ambient_sound_cooldown > 0 {
            self.ambient_sound_cooldown -= 1;
        }
        if !self.players.is_empty() {
            let i = self.random.next_int_bounded(self.players.len() as i32) as usize;
            let (px, py, pz) = self.players[i];
            let x = px.floor() as i32 + self.random.next_int_bounded(11) - 5;
            let y = py.floor() as i32 + self.random.next_int_bounded(11) - 5;
            let z = pz.floor() as i32 + self.random.next_int_bounded(11) - 5;
            self.check_light(x, y, z);
        }
        for pos in self.ticking_chunks.key_list() {
            let (x0, z0) = (pos.x * 16, pos.z * 16);
            self.chunk_at(pos.x, pos.z); // getChunkAt: loads or generates
            self.tick_ambience(x0, z0, pos);
            self.check_border_light(pos.x, pos.z);
            self.chunk_light_gaps(pos.x, pos.z);
            if self.random.next_int_bounded(100000) == 0 && self.is_raining() && self.is_thundering() {
                let v = self.next_lcg();
                let (x, z) = (x0 + (v & 15), z0 + (v >> 8 & 15));
                let y = self.get_precipitation_height(x, z);
                if self.is_raining_at(x, y, z) {
                    // addGlobalEntity(new LightningBoltEntity(world, x, y, z)): the bolt ticks with the global entities
                    self.add_lightning_bolt(x as f64, y as f64, z as f64);
                }
            }
            if self.random.next_int_bounded(16) == 0 {
                let v = self.next_lcg();
                let (x, z) = (x0 + (v & 15), z0 + (v >> 8 & 15));
                let y = self.get_precipitation_height(x, z);
                if self.can_freeze(x, y - 1, z, true) {
                    self.set_block_with_metadata(x, y - 1, z, 79, 0, 3);
                }
                if self.is_raining() && self.can_snow_fall(x, y, z) {
                    self.set_block_with_metadata(x, y, z, 78, 0, 3);
                }
                if self.is_raining() && self.biome_at(x, y, z).is_rainy() {
                    let b = self.get_block(x, y - 1, z);
                    // Block.randomPrecipitationTick: only the cauldron does something (fills up)
                    if b == 118 {
                        self.cauldron_rain(x, y - 1, z);
                    }
                }
            }
            self.random_tick_sections(pos.x, pos.z);
            // WG-D3: the extension bands' sections random-tick like the core ones (crops, saplings, grass, leaves, fire above y 255 or
            // below 0); a vanilla-bounds world has none, so the LCG draws above are all there is
            if self.bounds.has_bands() {
                self.tick_band_sections(pos.x, pos.z);
            }
        }
    }

    /// `World.tickBlocksAndAmbiance`'s random block ticks of one chunk: each of the 16 sections that holds a randomly ticking block gets 3
    /// positions from the tick LCG, and a block there that ticks randomly gets its `tick`, in section order.
    ///
    /// SRV-RANDOM-TICK: the chunk is looked up once per run of sections up to the next tick that has to be made - a draw that hits a
    /// block that does not tick randomly, most of them, changes nothing, so the next draw reads the same section - and the LCG is kept
    /// in a local until then. A tick can change any block (or draw from the LCG itself), so after one the chunk is looked up again;
    /// the count of the section the draws are in is not asked again after a tick, as `getNeedsRandomTick` is asked once per section.
    pub(super) fn random_tick_sections(&mut self, cx: i32, cz: i32) {
        let (x0, z0) = (cx * 16, cz * 16);
        let (mut sy, mut done) = (0usize, 0);
        while sy < 16 {
            let c = self.chunks.get(&(cx, cz)).unwrap();
            let mut lcg = self.random_tick_lcg;
            let mut due = None;
            'scan: while sy < 16 {
                let s = match c.sections[sy].as_ref() {
                    Some(s) if done > 0 || s.random_ticking_block_count() > 0 => s,
                    _ if done > 0 => panic!("a section vanished between random ticks"),
                    _ => {
                        sy += 1;
                        continue;
                    }
                };
                while done < 3 {
                    lcg = lcg.wrapping_mul(3).wrapping_add(1013904223);
                    let v = lcg >> 2;
                    done += 1;
                    let (lx, lz, ly) = (v & 15, v >> 8 & 15, v >> 16 & 15);
                    let id = s.get_block(lx, ly, lz);
                    if block::ticks_randomly(id) {
                        due = Some((id, lx + x0, ly + s.offset_y(), lz + z0));
                        break 'scan;
                    }
                }
                sy += 1;
                done = 0;
            }
            self.random_tick_lcg = lcg;
            if let Some((id, x, y, z)) = due {
                self.tick_block(id, x, y, z, None);
            }
        }
    }

    /// The random ticks of the loaded band sections of a chunk (3 per section that holds a randomly ticking block).
    fn tick_band_sections(&mut self, cx: i32, cz: i32) {
        let (x0, z0) = (cx * 16, cz * 16);
        // (a fixed list on the stack: 8 deep + 16 high slots at most; this runs for every ticking chunk of a tall world every tick)
        let mut list = [0i32; 24];
        let mut n = 0;
        match self.chunks.get(&(cx, cz)).and_then(|c| c.ext.as_ref()) {
            Some(e) => {
                for (sy, _) in e.sections().filter(|(_, s)| s.random_ticking_block_count() > 0) {
                    if n < list.len() {
                        list[n] = sy;
                        n += 1;
                    }
                }
            }
            None => return,
        }
        for &sy in &list[..n] {
            // (WG-D4: a band that is not awake is dormant, its sections do not tick)
            if !self.band_awake_at(cx, cz, sy << 4) {
                continue;
            }
            for _ in 0..3 {
                let v = self.next_lcg();
                let (lx, lz, ly) = (v & 15, v >> 8 & 15, v >> 16 & 15);
                let id = match self.chunks.get(&(cx, cz)).and_then(|c| c.ext.as_ref()).and_then(|e| e.section(sy)) {
                    Some(s) => s.get_block(lx, ly, lz),
                    None => break,
                };
                if block::by_id(id).is_some_and(|b| b.ticks_randomly) {
                    self.tick_block(id, lx + x0, ly + (sy << 4), lz + z0, None);
                }
            }
        }
    }

    /// `ClientWorld.tickChunks` (a multiplayer client): `World.purgeTickingChunks` - the 15 x 15 chunks around each player
    /// into the ticking set, the ambient cooldown, and one `checkLight` at a random cell within 5 blocks of a random player
    /// (`World.random`) - then `tickAmbienceAndLight` for at most 10 ticking chunks not yet done in this round
    /// (`lastTickingChunks`), whose only work on a client is `WorldChunk.checkBorderLight` (the mood sound needs `!isMultiplayer`).
    /// A chunk that is not loaded is the `ClientChunkCache`'s blank chunk: it takes one of the 10 and does nothing. `players`
    /// are the world's players' (x, y, z) in list order. The set's iteration order follows the simulated identity hashes
    /// (the original's are the JVM's; they only order the chunks of one round, not what a round does).
    pub fn client_tick_chunks(&mut self, players: &[(f64, f64, f64)]) {
        self.ticking_chunks.clear();
        for &(px, _, pz) in players {
            let (cx, cz) = ((px / 16.0).floor() as i32, (pz / 16.0).floor() as i32);
            for dx in -7..=7 {
                for dz in -7..=7 {
                    let (x, z) = (dx + cx, dz + cz);
                    let identity = match &self.identity_override {
                        Some(m) => *m.get(&(x, z)).expect("identity hash of a ticking chunk"),
                        None => self.identities.next(),
                    };
                    self.ticking_chunks.insert(ChunkPos { x, z, identity }, ());
                }
            }
        }
        if self.ambient_sound_cooldown > 0 {
            self.ambient_sound_cooldown -= 1;
        }
        if !players.is_empty() {
            let i = self.random.next_int_bounded(players.len() as i32) as usize;
            let (px, py, pz) = players[i];
            let x = px.floor() as i32 + self.random.next_int_bounded(11) - 5;
            let y = py.floor() as i32 + self.random.next_int_bounded(11) - 5;
            let z = pz.floor() as i32 + self.random.next_int_bounded(11) - 5;
            self.check_light(x, y, z);
        }
        // ClientWorld.tickChunks: lastTickingChunks.retainAll(tickingChunks); a full round starts again
        let order = self.ticking_chunks.key_list();
        let now: std::collections::HashSet<(i32, i32)> = order.iter().map(|p| (p.x, p.z)).collect();
        self.last_ticking_chunks.retain(|k| now.contains(k));
        if self.last_ticking_chunks.len() == now.len() {
            self.last_ticking_chunks.clear();
        }
        let mut done = 0;
        for pos in order {
            if self.last_ticking_chunks.contains(&(pos.x, pos.z)) {
                continue;
            }
            if self.chunks.contains_key(&(pos.x, pos.z)) {
                self.check_border_light(pos.x, pos.z);
            }
            self.last_ticking_chunks.insert((pos.x, pos.z));
            done += 1;
            if done >= 10 {
                return;
            }
        }
    }

    /// `WorldChunk.checkBorderLight`: up to 8 of the chunk's 4096 (section, x, z) columns per tick: in each air block (or,
    /// for a missing section, each block on its edge) a neighbouring light source has its light rechecked, and the block
    /// itself. Only chunks the Nether's generator made are not done at creation (`nextBorderLightCheck` 0).
    pub(super) fn check_border_light(&mut self, cx: i32, cz: i32) {
        if self.server_relight {
            // (the extension's engine owns the light; this pass draws nothing)
            return;
        }
        for _ in 0..8 {
            let n = self.chunk(cx, cz).unwrap().next_border_light_check;
            if n >= 4096 {
                return;
            }
            let (s, lx, lz) = ((n % 16) as usize, n / 16 % 16, n / 256);
            self.loaded_mut(cx, cz).next_border_light_check = n + 1;
            let (wx, wz) = (cx * 16 + lx, cz * 16 + lz);
            for ly in 0..16 {
                let y = ((s as i32) << 4) + ly;
                let air = match self.chunk(cx, cz).unwrap().sections[s].as_ref() {
                    None => ly == 0 || ly == 15 || lx == 0 || lx == 15 || lz == 0 || lz == 15,
                    Some(sec) => sec.get_block(lx, ly, lz) == 0,
                };
                if air {
                    for (dx, dy, dz) in [(0, -1, 0), (0, 1, 0), (-1, 0, 0), (1, 0, 0), (0, 0, -1), (0, 0, 1)] {
                        if block::light(self.get_block(wx + dx, y + dy, wz + dz)) > 0 {
                            self.check_light(wx + dx, y + dy, wz + dz);
                        }
                    }
                    self.check_light(wx, y, wz);
                }
            }
        }
    }

    /// `World.tickAmbienceAndLight`: once the cooldown is over, an LCG position; in a dark, sky-less air block with a
    /// player within 8 (but more than 2) blocks the cave sound plays (the pitch and the next cooldown draw
    /// `World.random`; the sound goes to the players within 16).
    fn tick_ambience(&mut self, x0: i32, z0: i32, pos: ChunkPos) {
        if self.ambient_sound_cooldown != 0 {
            return;
        }
        let v = self.next_lcg();
        let (lx, lz, y) = (v & 15, v >> 8 & 15, v >> 16 & 127);
        let b = self.chunk(pos.x, pos.z).unwrap().get_block(lx, y, lz);
        let (x, z) = (lx + x0, lz + z0);
        self.ambience_at(x, y, z, b);
        // DEEP-AUDIT: the vanilla attempt only looks at the rows 0..127, so the dark caves of a world with a Deep were silent. A world with rows below 0
        // makes a second attempt in the Deep (a band that is awake, so nothing is parsed for it) with the same rule: the row from the unused high bits
        // of the same LCG draw (no draw more, the random ticks keep their positions), and the world's Random is only drawn when a player is near enough
        // to hear it (so a Deep nobody is near keeps every other draw of the world where it was). Vanilla bounds: the one attempt above only.
        if self.bounds.min_y < 0 && self.ambient_sound_cooldown == 0 {
            let y = self.bounds.min_y + (v >> 23 & 127);
            if y < 0 && self.band_awake_at(pos.x, pos.z, y) {
                let near = self.players.iter().any(|&(px, py, pz)| {
                    let d = (px - (x as f64 + 0.5)) * (px - (x as f64 + 0.5)) + (py - (y as f64 + 0.5)) * (py - (y as f64 + 0.5)) + (pz - (z as f64 + 0.5)) * (pz - (z as f64 + 0.5));
                    d < 64.0 && d > 4.0
                });
                if near {
                    let b = self.get_block(x, y, z);
                    self.ambience_at(x, y, z, b);
                }
            }
        }
    }

    /// The rule of `tickAmbienceAndLight` for the cell (x, y, z) holding block `b`.
    fn ambience_at(&mut self, x: i32, y: i32, z: i32, b: i32) {
        if b == 0 && self.get_actual_light(x, y, z) <= self.random.next_int_bounded(8) && self.get_light(LightType::Sky, x, y, z) <= 0 {
            let (cx, cy, cz) = (x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5);
            let mut best: Option<f64> = None;
            for &(px, py, pz) in &self.players {
                let d = (px - cx) * (px - cx) + (py - cy) * (py - cy) + (pz - cz) * (pz - cz);
                if d < 64.0 && best.is_none_or(|b| d < b) {
                    best = Some(d);
                }
            }
            if best.is_some_and(|d| d > 4.0) {
                // playSound(x, y, z, "ambient.cave.cave", 0.7F, 0.8F + nextFloat() * 0.2F): to the players within 16
                let pitch = 0.8f32 + self.random.next_float() * 0.2f32;
                self.entity_notify(EntityEvent::Sound { name: "ambient.cave.cave", x: cx, y: cy, z: cz, volume: 0.7f32, pitch, except: None });
                self.ambient_sound_cooldown = self.random.next_int_bounded(12000) + 6000;
            }
        }
    }

    /// The light-gap pass of the first server tick over the 15 x 15 chunks round (cx, cz) that `tickChunks` ticks
    /// (`WorldChunk.tick` -> `lightGaps`), run on its own. A freshly generated world has all its shadows under overhangs
    /// unlit (`populateHeightMap` lights each column straight down only) until that pass; vanilla's first tick makes
    /// it, and the chunks reach a client afterwards (D211: 30925 cells darker than `findLight` before it, 217 after).
    /// The sandbox runs it before it meshes the world. No `Random` is drawn.
    pub fn relight_ticking_gaps(&mut self, cx: i32, cz: i32) {
        for dx in -7..=7 {
            for dz in -7..=7 {
                if self.chunks.contains_key(&(cx + dx, cz + dz)) {
                    self.chunk_light_gaps(cx + dx, cz + dz);
                }
            }
        }
    }

    /// `WorldChunk.tick` -> `lightGaps`: for every marked column (when the 33x33 area is loaded), the sky light
    /// between the column's height and its neighbours' lowest heights is updated.
    fn chunk_light_gaps(&mut self, cx: i32, cz: i32) {
        if !self.chunk(cx, cz).unwrap().recheck_gaps || !self.has_sky_light || self.server_relight {
            // (with the extension `server-relight` the engine owns the light; this pass draws nothing)
            return;
        }
        let (bx, bz) = (cx * 16 + 8, cz * 16 + 8);
        if !self.is_area_loaded_box(bx - 16, -16, bz - 16, bx + 16, 16, bz + 16) {
            return;
        }
        for x in 0..16 {
            for z in 0..16 {
                let i = (x + z * 16) as usize;
                if !self.chunk(cx, cz).unwrap().recheck_gap[i] {
                    continue;
                }
                self.loaded_mut(cx, cz).recheck_gap[i] = false;
                let h = self.chunk(cx, cz).unwrap().get_height(x, z);
                let (wx, wz) = (cx * 16 + x, cz * 16 + z);
                let mut low = self.lowest_height_at(wx - 1, wz);
                let e = self.lowest_height_at(wx + 1, wz);
                let n = self.lowest_height_at(wx, wz - 1);
                let s = self.lowest_height_at(wx, wz + 1);
                if e < low {
                    low = e;
                }
                if n < low {
                    low = n;
                }
                if s < low {
                    low = s;
                }
                self.light_gap(cx, cz, wx, wz, low);
                self.light_gap(cx, cz, wx - 1, wz, h);
                self.light_gap(cx, cz, wx + 1, wz, h);
                self.light_gap(cx, cz, wx, wz - 1, h);
                self.light_gap(cx, cz, wx, wz + 1, h);
            }
        }
        self.loaded_mut(cx, cz).recheck_gaps = false;
    }

    /// `World.getLowestHeight(x, z)`: the chunk's lowest height-map value (0 when not loaded).
    fn lowest_height_at(&self, x: i32, z: i32) -> i32 {
        if !(-30000000..30000000).contains(&x) || !(-30000000..30000000).contains(&z) {
            return 0;
        }
        self.chunk(x >> 4, z >> 4).map_or(0, |c| c.lowest_height)
    }

    /// `lightGap(x, z, y)` -> `updateSkyLight(x, z, minY, maxY)`: sky-light updates between y and the column's height.
    /// (`updateSkyLight` is the ticking chunk's own method: it sets that chunk's `dirty`, whichever chunk the column is in.)
    fn light_gap(&mut self, cx: i32, cz: i32, x: i32, z: i32, y: i32) {
        let h = self.get_height(x, z);
        let (lo, hi) = if h > y {
            (y, h + 1)
        } else if h < y {
            (h, y + 1)
        } else {
            return;
        };
        if hi > lo && self.is_area_loaded_box(x - 16, -16, z - 16, x + 16, 16, z + 16) {
            self.loaded_mut(cx, cz).dirty = true;
            for yy in lo..hi {
                self.update_light(LightType::Sky, x, yy, z);
            }
        }
    }


    /// The `World` constructor's `initWeather` and `initAmbientDarkness` for loaded level data: rain and thunder
    /// at full strength if it is raining / thundering, then the darkness for the time of day.
    pub fn init_weather_and_darkness(&mut self) {
        if self.weather.raining {
            self.weather.rain = 1.0;
            if self.weather.thundering {
                self.weather.thunder = 1.0;
            }
        }
        self.ambient_darkness = self.calculate_ambient_darkness(1.0);
    }

    /// The `doWeatherCycle` rule (ours, the `modern_commands` extension) is on the books and false: the weather never changes by itself.
    /// A rule that is not listed (the extension off) never freezes anything.
    pub fn weather_frozen(&self) -> bool {
        self.game_rules.contains("doWeatherCycle") && !self.game_rules.get_bool("doWeatherCycle")
    }

    /// `World.tickWeather()` (overworld).
    fn tick_weather(&mut self) {
        // (`World.tickWeather` does nothing in a dimension without sky)
        if !self.has_sky_light {
            return;
        }
        // ServerWorld.tickWeather: the players are told when raining starts or stops (rain strength over 0.2)
        let was_raining = self.is_raining();
        // (`doWeatherCycle` false, ours: the timers stand still and nothing flips by itself; the strength still eases to the state)
        if self.weather_frozen() {
            self.ease_weather_strength();
        } else {
            self.tick_weather_data();
        }
        let now_raining = self.is_raining();
        if was_raining != now_raining {
            self.entity_notify(EntityEvent::RainChanged { begin: !was_raining });
        }
    }

    /// `World.tickWeather`.
    fn tick_weather_data(&mut self) {
        let w = &mut self.weather;
        let t = w.thunder_time;
        if t <= 0 {
            w.thunder_time = if w.thundering {
                self.random.next_int_bounded(12000) + 3600
            } else {
                self.random.next_int_bounded(168000) + 12000
            };
        } else {
            w.thunder_time = t - 1;
            if t - 1 <= 0 {
                w.thundering = !w.thundering;
            }
        }
        let r = w.rain_time;
        if r <= 0 {
            w.rain_time = if w.raining {
                self.random.next_int_bounded(12000) + 12000
            } else {
                self.random.next_int_bounded(168000) + 12000
            };
        } else {
            w.rain_time = r - 1;
            if r - 1 <= 0 {
                w.raining = !w.raining;
            }
        }
        self.ease_weather_strength();
    }

    /// The last part of `World.tickWeather`: rain and thunder strength move 0.01 towards their state.
    fn ease_weather_strength(&mut self) {
        let w = &mut self.weather;
        w.prev_rain = w.rain;
        w.rain = if w.raining { (w.rain as f64 + 0.01) as f32 } else { (w.rain as f64 - 0.01) as f32 };
        w.rain = w.rain.clamp(0.0, 1.0);
        w.prev_thunder = w.thunder;
        w.thunder = if w.thundering { (w.thunder as f64 + 0.01) as f32 } else { (w.thunder as f64 - 0.01) as f32 };
        w.thunder = w.thunder.clamp(0.0, 1.0);
    }

    /// `Dimension.getTimeOfDay(time, tickDelta)` (overworld). `Math.cos` is the JIT's; the port uses fdlibm (D29).
    pub fn time_of_day(&self, tick_delta: f32) -> f32 {
        // NetherDimension.getTimeOfDay: always 0.5F (dark: ambientDarkness 11)
        if self.dimension == -1 {
            return 0.5f32;
        }
        // TheEndDimension.getTimeOfDay: always 0
        if self.dimension == 1 {
            return 0.0f32;
        }
        let t = (self.day_time % 24000) as i32;
        let mut f = (t as f32 + tick_delta) / 24000.0 - 0.25;
        if f < 0.0 {
            f += 1.0;
        }
        if f > 1.0 {
            f -= 1.0;
        }
        let g = f;
        let f = 1.0 - ((mc_jvm::java_math::cos(f as f64 * std::f64::consts::PI) + 1.0) / 2.0) as f32;
        g + (f - g) / 3.0
    }

    /// `World.getRain(tickDelta)`.
    fn get_rain(&self, d: f32) -> f32 {
        self.weather.prev_rain + (self.weather.rain - self.weather.prev_rain) * d
    }

    /// `World.getThunder(tickDelta)`.
    fn get_thunder(&self, d: f32) -> f32 {
        (self.weather.prev_thunder + (self.weather.thunder - self.weather.prev_thunder) * d) * self.get_rain(d)
    }

    /// `World.calculateAmbientDarkness(tickDelta)`.
    pub fn calculate_ambient_darkness(&self, d: f32) -> i32 {
        let t = self.time_of_day(d);
        let mut v = 1.0 - (crate::math_helper::cos(t * std::f32::consts::PI * 2.0) * 2.0 + 0.5);
        v = v.clamp(0.0, 1.0);
        v = 1.0 - v;
        v = (v as f64 * (1.0 - (self.get_rain(d) * 5.0 / 16.0) as f64)) as f32;
        v = (v as f64 * (1.0 - (self.get_thunder(d) * 5.0 / 16.0) as f64)) as f32;
        v = 1.0 - v;
        (v * 11.0) as i32
    }

    /// `ServerWorld.doScheduledTicks(flush)`.
    pub fn do_scheduled_ticks(&mut self, flush: bool) -> bool {
        let n = self.ticks.len().min(1000);
        let mut this_tick = Vec::with_capacity(n);
        for _ in 0..n {
            let first = *self.ticks.first().expect("tick");
            if !flush && first.time > self.time {
                break;
            }
            // (the ordered set and the hash set both lose it)
            this_tick.push(self.ticks.pop_first().expect("tick"));
        }
        // scheduledTicksThisTick (an ArrayList walked by an iterator that removes each element): the ticks still to run
        // are what DiodeBlock.willTickThisTick sees
        self.ticks_this_tick = std::collections::VecDeque::from(this_tick);
        while let Some(t) = self.ticks_this_tick.pop_front() {
            if self.is_area_loaded_box(t.x, t.y, t.z, t.x, t.y, t.z) {
                let id = self.get_block(t.x, t.y, t.z);
                if id > 0 && blocks_equal(id, t.block) {
                    if id > block::MAX_VANILLA_BLOCK_ID && crate::fallback::is_placeholder_block(id) {
                        // F2: a pending tick of a block this build lacks is never fired: it waits (at least one tick) and is saved back with the chunk
                        let mut keep = t;
                        keep.time = keep.time.max(self.time + 1);
                        let tid = self.next_tick_id;
                        self.next_tick_id += 1;
                        self.insert_tick(keep, tid);
                    } else {
                        self.tick_block(id, t.x, t.y, t.z, None);
                    }
                }
            } else {
                self.schedule_tick(t.x, t.y, t.z, t.block, 0, 0);
            }
        }
        !self.ticks.is_empty()
    }

    /// `ServerWorld.willTickThisTick(x, y, z, block)`: a tick for an equal block at the position is still waiting in the
    /// list of ticks being run (false outside `doScheduledTicks`).
    pub fn will_tick_this_tick(&self, x: i32, y: i32, z: i32, block: i32) -> bool {
        self.ticks_this_tick.iter().any(|t| t.x == x && t.y == y && t.z == z && blocks_equal(t.block, block))
    }
}

#[cfg(test)]
mod set_fill_tests {
    use super::*;

    /// (x, z, identity) of a set's entries in iteration order.
    fn ticking_dump(s: &mc_jvm::JavaHashMap<(), ChunkPos>) -> Vec<(i32, i32, i32)> {
        s.iter().map(|(k, _)| (k.x, k.z, k.identity)).collect()
    }
    fn spawn_dump(s: &mc_jvm::JavaHashMap<bool, ChunkPos>) -> Vec<(i32, i32, i32, bool)> {
        s.iter().map(|(k, v)| (k.x, k.z, k.identity, *v)).collect()
    }

    /// Random player sets (overlapping squares, the same chunk twice, far apart, negative coordinates): the bitmap path builds the very
    /// same set (keys with their identities, values, iteration order) as the plain `insert`s, over several rounds (the sets are
    /// cleared and refilled as the server does, so the table outlives `clear`), and draws the identities in the same number.
    #[test]
    fn bitmap_fill_equals_plain_fill() {
        let rng = mc_jvm::JavaRandom::new(7);
        let (mut fast_t, mut plain_t) = (mc_jvm::JavaHashMap::new(), mc_jvm::JavaHashMap::new());
        let (mut fast_s, mut plain_s) = (mc_jvm::JavaHashMap::new(), mc_jvm::JavaHashMap::new());
        let (mut ids_a, mut ids_b) = (IdentityHashes::default(), IdentityHashes::default());
        for round in 0..300 {
            let n = rng.next_int_bounded(7) as usize;
            let spread = [2, 6, 20, 400][rng.next_int_bounded(4) as usize];
            let mut centres: Vec<(i32, i32)> = (0..n).map(|_| (rng.next_int_bounded(spread) - spread / 2, rng.next_int_bounded(spread) - spread / 2)).collect();
            if n > 1 && rng.next_int_bounded(4) == 0 {
                centres[1] = centres[0];
            }
            let radius = [1, 3, 7][rng.next_int_bounded(3) as usize];
            fast_t.clear();
            plain_t.clear();
            fill_ticking_set(&mut fast_t, &centres, radius, |_, _| ids_a.next(), true);
            fill_ticking_set(&mut plain_t, &centres, radius, |_, _| ids_b.next(), false);
            assert_eq!(ticking_dump(&fast_t), ticking_dump(&plain_t), "ticking set, round {round}");
            fast_s.clear();
            plain_s.clear();
            fill_spawn_set(&mut fast_s, &centres, radius + 1, |_, _| ids_a.next(), true);
            fill_spawn_set(&mut plain_s, &centres, radius + 1, |_, _| ids_b.next(), false);
            assert_eq!(spawn_dump(&fast_s), spawn_dump(&plain_s), "spawn set, round {round}");
            assert_eq!(ids_a.next(), ids_b.next(), "the identity stream is drawn the same number of times");
        }
        assert!(fast_t.has_tree_bins() && fast_s.has_tree_bins(), "the sets form tree bins like the server's");
    }

    #[test]
    fn no_players_and_far_apart_players() {
        let mut ids = IdentityHashes::default();
        let mut t = mc_jvm::JavaHashMap::new();
        fill_ticking_set(&mut t, &[], 7, |_, _| ids.next(), true);
        assert!(t.is_empty());
        // a bounding box over 2^18 chunks: no bitmap, the plain path
        assert!(ChunkSeen::new([(0, 0), (100_000, -100_000)].into_iter(), 7).is_none());
        fill_ticking_set(&mut t, &[(0, 0), (100_000, -100_000)], 7, |_, _| ids.next(), true);
        assert_eq!(t.len(), 450);
    }
}

#[cfg(test)]
mod calendar_tests {
    //! `World.getCalendar()` rereads the clock on a tick with `getTime() % 600 == 0`.
    use super::*;
    use std::sync::atomic::{AtomicI32, Ordering};

    static DAY: AtomicI32 = AtomicI32::new(19);
    fn clock() -> (i32, i32) {
        (10, DAY.load(Ordering::SeqCst))
    }

    #[test]
    fn the_calendar_follows_the_clock_every_600_ticks() {
        let mut w = World::new(true);
        w.calendar = (10, 19);
        w.calendar_clock = Some(clock);
        DAY.store(20, Ordering::SeqCst);
        // between two refreshes it keeps its date, whatever the clock says
        for t in [1, 2, 300, 599, 601, 1199] {
            w.time = t;
            w.refresh_calendar();
            assert_eq!(w.calendar, (10, 19), "tick {t}");
        }
        w.time = 600;
        w.refresh_calendar();
        assert_eq!(w.calendar, (10, 20), "the 600th tick reads the clock");
        // the bat rule of `canSpawn` then switches to the 4/7 bound window (month 10, day >= 20): that is what reads `calendar`
        DAY.store(31, Ordering::SeqCst);
        w.time = 1200;
        w.refresh_calendar();
        assert_eq!(w.calendar, (10, 31));
        // a world without a clock (an oracle run, a test) keeps what it was given
        let mut w = World::new(true);
        w.calendar = (3, 3);
        w.time = 600;
        w.refresh_calendar();
        assert_eq!(w.calendar, (3, 3));
    }

    #[test]
    fn the_dimensions_made_from_the_overworld_share_the_clock() {
        let mut w = World::new(true);
        w.calendar_clock = Some(clock);
        let nether = World::new_nether_of(&w, 1, 2);
        assert_eq!(nether.calendar_clock.map(|f| f()), Some(clock()));
        let end = World::new_end_of(&w, 1, 2);
        assert_eq!(end.calendar_clock.map(|f| f()), Some(clock()));
    }
}
