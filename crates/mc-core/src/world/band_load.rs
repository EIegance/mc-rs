//! Vertical loading (WG-D4, `docs/extensions/worldgen/PLAN.md` section 3): which extension bands of a loaded column are in memory and awake.
//!
//! A band of a column goes through four states:
//!
//! * **stored** (`BandState::Pending`): only the compressed blob, as read from the region record. Nothing is parsed.
//! * **parsed** (`BandState::Loaded`, light computed, the deep band's pristine sections made): its blocks can be read and written. Reading
//!   or writing a block in the band does this by itself ([`World::band_ready`]); nobody has to ask a ticket for it.
//! * **awake**: the band's entities, block entities and pending ticks are in the world and tick. A band is woken when a ticket wants it: a
//!   player within the load distance (horizontally) and near enough to the band vertically (the deep band: below y 32; the high band: from
//!   y 192), or an explicit ticket ([`World::add_band_ticket`]: a falling block, redstone, a piston... the sources the plan names).
//! * **asleep**: parsed but not awake. Its entities and ticks are *dormant*: saved NBT / stored ticks kept in the band ([`BandMeta`]), written
//!   with the band's blob, not ticked. Nothing in the world holds them.
//!
//! The sweep ([`World::band_sweep`], every `interval` ticks while the world has bands) wakes the wanted bands, puts the unwanted awake bands
//! to sleep after a grace period and takes parsed bands nobody uses out of memory again (they become the blob). It also parks a stray: an
//! entity found in a band that is not awake (it walked or fell there) is made dormant at once, like an entity that walks into an unloaded
//! chunk, instead of being ticked there.
//!
//! A vanilla-bounds world never gets here: its chunks have no bands, `band_tick` is one compare per tick.

use super::*;
use crate::chunk_bands::{Band, BandState, LiveBand};
use crate::entity::Entity;
use crate::math_helper::floor_d;
use std::collections::{HashMap, HashSet};

/// What the deep band holds where nothing was stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DeepFill {
    /// Air (the D2 behaviour, the default of a `World` until the host turns the generator on).
    #[default]
    Air,
    /// Stone in every cell of the bounds (a stub for the mechanism's tests).
    Stone,
    /// The deep generator (WG-D8, `deep_gen.rs`): the world's seed and its `deep` config section, per chunk, a pure function. What the host
    /// uses for a world with a deeper bottom ([`World::enable_deep_generation`]).
    Generated,
}

/// The distances of the vertical loading.
#[derive(Clone, Copy, Debug)]
pub struct BandLoadConfig {
    /// A player wakes the deep band of the columns within this many chunks (each way), while the player is below `deep_sections * 16`.
    pub deep_distance: i32,
    pub deep_sections: i32,
    /// The same for the high band: within `high_distance` chunks, while the player is at or above `256 - high_sections * 16`.
    pub high_distance: i32,
    pub high_sections: i32,
    /// Ticks between two sweeps.
    pub interval: i64,
    /// Ticks a band stays awake / parsed after nobody wants / uses it.
    pub grace: i64,
    /// At most this many bands are woken per sweep (a player stepping into a cave does not stall one tick).
    pub max_wakes: usize,
}

/// A Deep column a worker made: its sections, its ruin tiles and the nanoseconds it took.
type DeepReady = Option<(Vec<(i32, Section)>, Vec<crate::structure::ruins::DeepTile>, u64)>;

impl Default for BandLoadConfig {
    fn default() -> Self {
        Self { deep_distance: 6, deep_sections: 2, high_distance: 8, high_sections: 4, interval: 10, grace: 100, max_wakes: 24 }
    }
}

/// The state of the vertical loading in a [`World`].
#[derive(Default)]
pub struct BandLoad {
    pub cfg: BandLoadConfig,
    pub deep_fill: DeepFill,
    /// The deep generators made so far, one per (deep config, bottom) the columns in memory were made with (usually one).
    deep_gens: Vec<std::sync::Arc<crate::deep_gen::DeepGenerator>>,
    /// Totals of the deep generator: sections made, and the time spent (ns), for the diagnostics and the benches.
    pub deep_made: (u64, u64),
    /// (cx, cz, band index) -> world time the ticket expires.
    tickets: HashMap<(i32, i32, u8), i64>,
    /// Columns that may have a band in memory: the sweep looks at these.
    watch: HashSet<(i32, i32)>,
    counter: i64,
    /// The performance layer's Deep workers (made on the first prefetch): the pristine sections of the columns a player is about to wake.
    #[cfg(feature = "perf-layer")]
    deep_pool: Option<crate::perf::deep::DeepPrefetch>,
    /// Totals, for the tests and the diagnostics.
    pub woken: u64,
    pub slept: u64,
    pub evicted: u64,
    pub parked: u64,
}

/// Where a band of a column is, for tests and diagnostics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BandStatus {
    /// The column is not loaded, or the world has no bands.
    None,
    /// Only the blob, or nothing at all (a pristine band that was never needed).
    Stored,
    /// The blob could not be read.
    Corrupt,
    /// Parsed (readable and writable), not awake.
    Parsed,
    Awake,
}

impl World {
    /// The distances of the vertical loading.
    pub fn band_config(&self) -> BandLoadConfig {
        self.band_load.cfg
    }

    pub fn set_band_config(&mut self, cfg: BandLoadConfig) {
        self.band_load.cfg = cfg;
    }

    /// What the deep band is where nothing was stored.
    pub fn set_deep_fill(&mut self, f: DeepFill) {
        self.band_load.deep_fill = f;
    }

    /// The host of a world with a deeper bottom calls this: the deep band is made by the deep generator (WG-D8) from the world's seed and the
    /// `deep` section of the config the column was made with. Nothing changes for a vanilla-bounds world (it has no deep band).
    pub fn enable_deep_generation(&mut self) {
        self.band_load.deep_fill = DeepFill::Generated;
    }

    /// The deep generator for column (cx, cz): the config its stamp names when the world's blend context can run it again, else the source's
    /// current config; the seed of the source. `None` without a chunk source.
    fn deep_generator_for(&mut self, cx: i32, cz: i32) -> Option<std::sync::Arc<crate::deep_gen::DeepGenerator>> {
        let (stamp, pinned) = self.chunks.get(&(cx, cz)).map_or((None, None), |c| (c.gen_stamp.clone(), c.deep_cfg.clone()));
        self.deep_generator_for_pin(stamp.as_ref(), pinned.as_deref())
    }

    /// The deep generator for a column with this stamp and pin. An UNSTAMPED column of a world that has stamps is an old one,
    /// made before the first custom config (typically before a content pack was added). Its deep band was never made by any config (the world was
    /// shallow, or upgraded to deep & tall after the column was generated), so it is made, when first needed, from the ACTIVE config's `deep`
    /// section: the pack the world uses is what the player finds underground, not the default deep (pack-deep bug, 2026-11-04). Sections the
    /// player changed are stored and win; the pristine rest follows the active config.
    ///
    /// AUDIT-1115 #5a: a column may carry a pin (`Chunk::deep_cfg`): an unstamped column whose Deep config was pinned (the version active when it was first loaded) keeps making its pristine Deep from that
    /// config, so a pack swap never re-rolls the Deep under an old chunk. The configs come from the stamp's version (the world's stored
    /// versions, also while chunk blending has no frontier); the active config is only the answer for a column nothing pins.
    fn deep_generator_for_pin(&mut self, stamp: Option<&crate::chunk::GenStamp>, pinned: Option<&str>) -> Option<std::sync::Arc<crate::deep_gen::DeepGenerator>> {
        let src = self.source.as_ref()?;
        let named = match (stamp, pinned, &src.gen_stamp) {
            (Some(s), _, cur) if cur.as_ref() != Some(s) => Some(s.clone()),
            (None, Some(h), Some(cur)) if cur.config != h => Some(crate::chunk::GenStamp { config: h.to_string(), engine: cur.engine }),
            _ => None,
        };
        let deep = match named {
            Some(s) => src.config_for_stamp(&s).unwrap_or_else(|| src.config.clone()).deep.clone(),
            None => src.config.deep.clone(),
        };
        let seed = src.seed;
        let bottom = self.bounds.min_y;
        if let Some(g) = self.band_load.deep_gens.iter().find(|g| g.config() == &deep && g.bottom() == bottom && g.seed() == seed) {
            return Some(g.clone());
        }
        let g = std::sync::Arc::new(crate::deep_gen::DeepGenerator::new(seed, &deep, bottom));
        if self.band_load.deep_gens.len() >= 8 {
            self.band_load.deep_gens.remove(0);
        }
        self.band_load.deep_gens.push(g.clone());
        Some(g)
    }

    /// An old chunk (unstamped, in a world whose active config is a custom version) that reaches into a deep world gets the vertical biomes of its
    /// deep band now, from the active config: the band rules (`below 0 -> ...`) and the cells of the deep carvers that name a band biome. A chunk
    /// generated by a config has them from its generation; an old one had no deep band then. Only cells below y 0 are added, and only when the
    /// chunk has none there yet. No-op for a new chunk, a vanilla-bounds world and the other dimensions.
    pub(super) fn backfill_deep_cells(&mut self, chunk: &mut Chunk) {
        if self.dimension != 0 || self.bounds.min_y >= 0 || self.band_load.deep_fill != DeepFill::Generated || chunk.gen_stamp.is_some() {
            return;
        }
        let Some(src) = self.source.as_ref() else { return };
        if src.gen_stamp.is_none() || chunk.biomes.len() != 256 {
            return;
        }
        // AUDIT-1115 #5a: the first load of an unstamped chunk pins its Deep to the version active now (saved with the chunk)
        if chunk.deep_cfg.is_none() {
            chunk.deep_cfg = src.gen_stamp.as_ref().map(|s| s.config.clone());
            chunk.dirty = true;
        }
        if chunk.biome3d.as_ref().is_some_and(|c| c.sections().any(|(sy, _)| sy < 0)) {
            return;
        }
        let cfg = match (&chunk.deep_cfg, &src.gen_stamp) {
            (Some(h), Some(cur)) if *h != cur.config => src.config_for_stamp(&crate::chunk::GenStamp { config: h.clone(), engine: cur.engine }).unwrap_or_else(|| src.config.clone()),
            _ => src.config.clone(),
        };
        let mut columns = [0u8; 256];
        columns.copy_from_slice(&chunk.biomes);
        let mut surface = [0i32; 256];
        for (o, h) in surface.iter_mut().zip(chunk.height_map.iter()) {
            *o = *h;
        }
        let mut cells = crate::band_cells::evaluate(&cfg, &columns, &surface, 16).unwrap_or_default();
        cells.retain_bounds(self.bounds.min_y, 0);
        if let Some(gen) = self.deep_generator_for_pin(None, chunk.deep_cfg.as_deref()) {
            if let Some(tags) = gen.cell_tags(chunk.x, chunk.z) {
                tags.apply(&mut cells);
            }
        }
        if cells.is_empty() {
            return;
        }
        let mine = chunk.biome3d.get_or_insert_with(Default::default);
        for (sy, section) in cells.sections() {
            for (i, &id) in section.iter().enumerate() {
                if id != crate::band_cells::NO_CELL {
                    // (the palette index is `cellY << 4 | cellZ << 2 | cellX`)
                    let i = i as i32;
                    mine.set((i & 3) * 4, sy * 16 + (i >> 4) * 4, ((i >> 2) & 3) * 4, id);
                }
            }
        }
    }

    pub fn band_load_stats(&self) -> (u64, u64, u64, u64) {
        let b = &self.band_load;
        (b.woken, b.slept, b.evicted, b.parked)
    }

    /// A ticket: the band of column (cx, cz) is wanted for `ticks` more ticks (a falling block that enters it, a redstone line that crosses
    /// it, a piston...). The next sweep wakes it; it sleeps `grace` ticks after the ticket runs out.
    pub fn add_band_ticket(&mut self, cx: i32, cz: i32, band: Band, ticks: i64) {
        let until = self.time.saturating_add(ticks);
        let e = self.band_load.tickets.entry((cx, cz, band.index() as u8)).or_insert(until);
        if *e < until {
            *e = until;
        }
    }

    /// Where the band of this column is.
    pub fn band_status(&self, cx: i32, cz: i32, band: Band) -> BandStatus {
        let Some(e) = self.chunks.get(&(cx, cz)).and_then(|c| c.ext.as_deref()) else { return BandStatus::None };
        match e.state(band) {
            BandState::Pending(_) => BandStatus::Stored,
            BandState::Corrupt(_) => BandStatus::Corrupt,
            BandState::Loaded if e.meta(band).awake => BandStatus::Awake,
            BandState::Loaded if e.has_sections(band) || e.meta(band).has_dormant() => BandStatus::Parsed,
            BandState::Loaded => BandStatus::Stored,
        }
    }

    /// Count of the columns the sweep keeps an eye on (zero in a tall world where nobody leaves the core band).
    pub fn band_watch_len(&self) -> usize {
        self.band_load.watch.len()
    }

    /// A column with bands joined the world: the sweep looks at it until it has nothing in memory to manage.
    pub(super) fn watch_chunk(&mut self, cx: i32, cz: i32) {
        if !self.bounds.is_vanilla() {
            self.band_load.watch.insert((cx, cz));
        }
    }

    /// Makes the band readable and writable: its blob parsed, the deep band's pristine sections made, its light computed. The band's content is
    /// NOT woken. False when the column is not loaded, has no bands, or the band is damaged.
    pub(super) fn band_ready(&mut self, cx: i32, cz: i32, band: Band) -> bool {
        let now = self.time;
        let Some(e) = self.chunks.get_mut(&(cx, cz)).and_then(|c| c.ext.as_deref_mut()) else { return false };
        e.meta_mut(band).touched = now;
        if e.is_ready(band) {
            return true;
        }
        let ready = self.band_make_ready(cx, cz, band);
        // `bp_observer`: an observer in the band that was just parsed is found by the change hook from now on
        self.bp_index_chunk(cx, cz);
        ready
    }

    /// [`World::band_ready`] for callers outside the world (the send window of protocol v2): the band is parsed, its pristine sections made and
    /// its light computed, so its sections can be read; its content is not woken.
    pub fn make_band_readable(&mut self, cx: i32, cz: i32, band: Band) -> bool {
        self.band_ready(cx, cz, band)
    }

    #[inline(never)]
    fn band_make_ready(&mut self, cx: i32, cz: i32, band: Band) -> bool {
        let has_sky = self.has_sky_light;
        let fill = self.band_load.deep_fill;
        let Some(c) = self.chunks.get_mut(&(cx, cz)) else { return false };
        let _ = c.ensure_band(band, has_sky);
        let Some(e) = c.ext.as_deref_mut() else { return false };
        if !matches!(e.state(band), BandState::Loaded) {
            return false;
        }
        let mut made = false;
        if band == Band::Deep && !e.meta(Band::Deep).generated {
            e.meta_mut(Band::Deep).generated = true;
            e.meta_mut(Band::Deep).lit = false;
            if fill == DeepFill::Stone {
                for sy in e.band_sections(Band::Deep) {
                    if e.section(sy).is_none() {
                        e.insert_generated(sy, Section::solid(sy << 4, has_sky, 1));
                    }
                }
            } else if fill == DeepFill::Generated {
                made = true;
            }
        }
        if made {
            // (the pristine sections: a pure function of the world, so only the ones nobody stored are put in; a stored (dirty) section wins)
            if let Some(gen) = self.deep_generator_for(cx, cz) {
                // (a worker may have made them already: the same sections, the same tiles, applied below in the same order)
                #[cfg(feature = "perf-layer")]
                let prefetched = self.deep_prefetched(&gen, cx, cz);
                #[cfg(not(feature = "perf-layer"))]
                let prefetched: DeepReady = None;
                let (sections, tiles) = match prefetched {
                    Some((sections, tiles, nanos)) => {
                        self.band_load.deep_made.1 += nanos;
                        (sections, Some(tiles))
                    }
                    None => {
                        let t = std::time::Instant::now();
                        let sections = gen.sections(cx, cz, has_sky);
                        self.band_load.deep_made.1 += t.elapsed().as_nanos() as u64;
                        (sections, None)
                    }
                };
                self.band_load.deep_made.0 += sections.len() as u64;
                let mut inserted = Vec::new();
                if let Some(e) = self.chunks.get_mut(&(cx, cz)).and_then(|c| c.ext.as_deref_mut()) {
                    for (sy, s) in sections {
                        if e.section(sy).is_none() {
                            e.insert_generated(sy, s);
                            inserted.push(sy);
                        }
                    }
                }
                // STRUCTURES-1: the block entities of the deep ruins (a chest filled from its loot table, a spawner) in the sections just made;
                // their section is stored from now on (a chest the player empties must not come back pristine)
                for t in tiles.unwrap_or_else(|| gen.ruin_tiles(cx, cz)) {
                    let sy = t.y >> 4;
                    if !inserted.contains(&sy) {
                        continue;
                    }
                    let Some(be) = crate::structure::custom::tile_entity_at(&t.nbt, t.x, t.y, t.z, !t.loot.is_empty()) else { continue };
                    let placed = self.chunks.get_mut(&(cx, cz)).is_some_and(|c| {
                        let ok = c.add_block_entity(be, t.x, t.y, t.z).is_ok();
                        if ok {
                            if let Some(e) = c.ext.as_deref_mut() {
                                e.section_mut(sy);
                            }
                        }
                        ok
                    });
                    if placed && !t.loot.is_empty() {
                        crate::structure::custom::fill_structure_chest(self, &t.loot, t.x, t.y, t.z);
                    }
                }
            }
        }
        let Some(e) = self.chunks.get_mut(&(cx, cz)).and_then(|c| c.ext.as_deref_mut()) else { return false };
        let lit = e.meta(band).lit;
        self.watch_chunk(cx, cz);
        if !lit {
            self.band_light_load(cx, cz, band);
            if let Some(e) = self.chunks.get_mut(&(cx, cz)).and_then(|c| c.ext.as_deref_mut()) {
                e.meta_mut(band).lit = true;
            }
        }
        true
    }

    /// The Deep of column (cx, cz) from the workers (sections, ruin tiles, worker ns), when one made it with exactly the generator the column
    /// uses now; a job still queued is withdrawn (the caller makes the sections inline), a running one is waited for.
    #[cfg(feature = "perf-layer")]
    fn deep_prefetched(&mut self, gen: &crate::deep_gen::DeepGenerator, cx: i32, cz: i32) -> DeepReady {
        let made = self.band_load.deep_pool.as_mut()?.take(cx, cz)?;
        // (a result of another config or seed than the column's now - a pin, a swap since the submit - is dropped)
        made.is_from(gen).then_some((made.sections, made.tiles, made.nanos))
    }

    /// Queues the Deep of the columns round the players that are getting near it (a player below y `deep_sections * 16 + 32`, the columns within
    /// `deep_distance`) on the Deep workers, nearest first, so that the wake finds the sections made: the 12-20 ms a sweep spent making them on
    /// the tick thread go away. Only columns whose pristine Deep nobody made yet; nothing is observable (the sections are a pure function).
    #[cfg(feature = "perf-layer")]
    fn deep_prefetch_sweep(&mut self) {
        if self.band_load.deep_fill != DeepFill::Generated || self.bounds.min_y >= 0 || !crate::perf::config().enabled {
            return;
        }
        let cfg = self.band_load.cfg;
        let mut cols: Vec<(i64, i32, i32)> = Vec::new();
        for &(px, py, pz) in &self.players {
            if py >= f64::from(cfg.deep_sections * 16 + 32) {
                continue;
            }
            let (pcx, pcz) = (floor_d(px / 16.0), floor_d(pz / 16.0));
            let dist = cfg.deep_distance;
            for dx in -dist..=dist {
                for dz in -dist..=dist {
                    cols.push((i64::from(dx * dx + dz * dz), pcx + dx, pcz + dz));
                }
            }
        }
        if cols.is_empty() {
            return;
        }
        cols.sort_unstable();
        let has_sky = self.has_sky_light;
        for (_, cx, cz) in cols {
            let pending = self.chunks.get(&(cx, cz)).and_then(|c| c.ext.as_deref()).is_some_and(|e| !e.meta(Band::Deep).generated)
                && self.band_has_potential(cx, cz, Band::Deep);
            if !pending {
                continue;
            }
            let Some(gen) = self.deep_generator_for(cx, cz) else { continue };
            let pool = self.band_load.deep_pool.get_or_insert_with(|| crate::perf::deep::DeepPrefetch::new(crate::perf::config()));
            if !pool.request(cx, cz, gen, has_sky) && pool.sizes().0 >= 192 {
                break; // (full: the rest follows in a later sweep)
            }
        }
        if let Some(pool) = self.band_load.deep_pool.as_mut() {
            pool.evict_to(192);
        }
    }

    /// Wakes the band: ready, then its dormant entities are made and added to the world, its dormant ticks scheduled and its block entities
    /// join the ticking list. False when it cannot be made ready.
    pub fn wake_band(&mut self, cx: i32, cz: i32, band: Band) -> bool {
        if !self.band_ready(cx, cz, band) {
            return false;
        }
        let Some(e) = self.chunks.get_mut(&(cx, cz)).and_then(|c| c.ext.as_deref_mut()) else { return false };
        let m = e.meta_mut(band);
        if m.awake {
            return true;
        }
        m.awake = true;
        let entities = std::mem::take(&mut m.dormant_entities);
        let ticks = std::mem::take(&mut m.dormant_ticks);
        self.band_load.woken += 1;
        // the block entities of the band tick again (a moving piston joins its list as a loaded chunk's does)
        let mut plain = Vec::new();
        let mut moving = Vec::new();
        if let Some(c) = self.chunks.get(&(cx, cz)) {
            for (p, be) in c.block_entities.iter() {
                if Band::of_y(p.y) != Some(band) {
                    continue;
                }
                match be {
                    crate::block_entity::BlockEntity::Piston(m) => moving.push(m.clone()),
                    _ => plain.push(((cx << 4) + p.x, p.y, (cz << 4) + p.z)),
                }
            }
        }
        if self.ticking_block_entities {
            self.moving_pending.extend(moving);
        } else {
            for m in moving {
                self.moving_list_push(m);
            }
        }
        for (x, y, z) in plain {
            if !self.be_list.contains(&(x, y, z)) {
                self.be_list.push((x, y, z));
            }
        }
        if !entities.is_empty() {
            self.spawn_saved_entities(cx, cz, entities);
        }
        for t in &ticks {
            self.load_scheduled_tick(t);
        }
        true
    }

    /// The entities of the column in the band: (ids that can sleep, something that cannot: a player, a rider or a vehicle).
    fn band_entities(&self, cx: i32, cz: i32, band: Band) -> (Vec<u64>, bool) {
        let mut ids = Vec::new();
        let mut blocked = false;
        let Some(col) = self.entity_sections.get(&(cx, cz)) else { return (ids, blocked) };
        for list in col.iter() {
            for en in list {
                let Some(e) = self.entity_map.get(&en.id) else { continue };
                let b = e.base();
                if b.removed || self.entity_band(e) != Some(band) {
                    continue;
                }
                if en.class & section_class::PLAYER != 0 || matches!(e, Entity::Player(_)) || b.vehicle.is_some() || b.rider.is_some() {
                    blocked = true;
                } else {
                    ids.push(en.id);
                }
            }
        }
        (ids, blocked)
    }

    /// The band an entity stands in (`None`: the core band, or a world without bands).
    pub(super) fn entity_band(&self, e: &Entity) -> Option<Band> {
        if self.bounds.is_vanilla() {
            return None;
        }
        Band::of_y(floor_d(e.base().y))
    }

    /// Puts an awake band to sleep: its entities become dormant NBT (and leave the world at the next entity tick), its pending ticks leave the
    /// world's set with their delay frozen, its block entities stop ticking. A band with a player, a rider or a vehicle in it stays awake
    /// (false). Nothing happens to a band that is not awake.
    pub fn sleep_band(&mut self, cx: i32, cz: i32, band: Band) -> bool {
        let awake = self.chunks.get(&(cx, cz)).and_then(|c| c.ext.as_deref()).is_some_and(|e| e.meta(band).awake);
        if !awake {
            return true;
        }
        let (ids, blocked) = self.band_entities(cx, cz, band);
        if blocked {
            return false;
        }
        let mut saved = Vec::with_capacity(ids.len());
        for id in ids {
            self.park_entity(id, &mut saved);
        }
        let now = self.time;
        let taken = self.ticks.extract_in_chunk((cx, cz), |t| Band::of_y(t.y) == Some(band));
        let ticks: Vec<crate::chunk::StoredTick> = taken
            .iter()
            .map(|t| crate::chunk::StoredTick { block: t.block, x: t.x, y: t.y, z: t.z, delay: t.time.wrapping_sub(now) as i32, priority: t.priority })
            .collect();
        self.be_list.retain(|&(x, y, z)| !(x >> 4 == cx && z >> 4 == cz && Band::of_y(y) == Some(band)));
        if let Some(e) = self.chunks.get_mut(&(cx, cz)).and_then(|c| c.ext.as_deref_mut()) {
            let m = e.meta_mut(band);
            m.awake = false;
            m.dormant_entities.extend(saved);
            m.dormant_ticks.extend(ticks);
        }
        self.band_load.slept += 1;
        true
    }

    /// An entity leaves the world to be saved with its band: its NBT goes to `out`, its section entry is dropped now, the entity itself at
    /// the next entity tick (as an unloading chunk's are).
    fn park_entity(&mut self, id: u64, out: &mut Vec<NbtCompound>) {
        let Some(e) = self.entity_map.get(&id) else { return };
        let b = e.base();
        let (in_chunk, cx, cy, cz) = (b.in_chunk, b.chunk_x, b.chunk_y, b.chunk_z);
        if let Some(n) = crate::entity_nbt::save_entity(self, id, true) {
            out.push(n);
        }
        if in_chunk && self.is_chunk_loaded_at(cx, cz) {
            self.section_remove(id, cx, cy, cz);
        }
        if let Some(b) = self.entity_map.get_mut(&id).map(|e| e.base_mut()) {
            b.in_chunk = false;
        }
        self.entities_to_remove.push(id);
    }

    /// Takes a parsed band that nobody wants out of memory: asleep first, then its sections, block entities and dormant content become the
    /// blob again. False when it cannot sleep or is not parsed.
    pub fn evict_band(&mut self, cx: i32, cz: i32, band: Band) -> bool {
        if !self.sleep_band(cx, cz, band) {
            return false;
        }
        let has_sky = self.has_sky_light;
        let Some(c) = self.chunks.get_mut(&(cx, cz)) else { return false };
        if !c.evict_band(band, has_sky) {
            return false;
        }
        self.band_load.evicted += 1;
        true
    }

    /// The band holding row y of column (cx, cz) is awake (always true in a world without bands and for the core band).
    pub(super) fn band_awake_at(&self, cx: i32, cz: i32, y: i32) -> bool {
        let Some(band) = Band::of_y(y) else { return true };
        if self.bounds.is_vanilla() {
            return true;
        }
        self.chunks.get(&(cx, cz)).and_then(|c| c.ext.as_deref()).is_none_or(|e| e.meta(band).awake)
    }

    /// Whether the band has anything a wake would do.
    fn band_has_potential(&self, cx: i32, cz: i32, band: Band) -> bool {
        let Some(e) = self.chunks.get(&(cx, cz)).and_then(|c| c.ext.as_deref()) else { return false };
        if matches!(e.state(band), BandState::Corrupt(_)) {
            return false;
        }
        e.band_has_content(band) || e.has_sections(band) || (band == Band::Deep && self.band_load.deep_fill != DeepFill::Air && !e.meta(Band::Deep).generated)
    }

    /// Once per tick of a world with bands: the sweep every `interval` ticks.
    pub(super) fn band_tick(&mut self) {
        self.band_load.counter += 1;
        if self.band_load.counter % self.band_load.cfg.interval.max(1) == 0 {
            self.band_sweep();
        }
    }

    /// One sweep of the vertical loading (see the module docs).
    pub fn band_sweep(&mut self) {
        if self.bounds.is_vanilla() {
            return;
        }
        let now = self.time;
        let cfg = self.band_load.cfg;
        self.band_load.tickets.retain(|_, until| *until > now);
        // 1. the bands somebody wants: the columns around the players that are near a band, and the ticketed ones
        let mut want: Vec<(i64, i32, i32, Band)> = Vec::new();
        let deep_ok = self.bounds.min_y < 0;
        let high_ok = self.bounds.max_y > 256;
        for &(px, py, pz) in &self.players {
            let (pcx, pcz) = (floor_d(px / 16.0), floor_d(pz / 16.0));
            for (band, dist, near, ok) in [
                (Band::Deep, cfg.deep_distance, py < f64::from(cfg.deep_sections * 16), deep_ok),
                (Band::High, cfg.high_distance, py >= f64::from(256 - cfg.high_sections * 16), high_ok),
            ] {
                if !(near && ok) {
                    continue;
                }
                for dx in -dist..=dist {
                    for dz in -dist..=dist {
                        want.push((i64::from(dx * dx + dz * dz), pcx + dx, pcz + dz, band));
                    }
                }
            }
        }
        for &(cx, cz, b) in self.band_load.tickets.keys() {
            want.push((0, cx, cz, if b == 0 { Band::Deep } else { Band::High }));
        }
        want.sort_by_key(|&(d, cx, cz, b)| (d, cx, cz, b.index()));
        want.dedup();
        #[cfg(feature = "perf-layer")]
        self.deep_prefetch_sweep();
        let mut wakes = 0;
        for (_, cx, cz, band) in want {
            let Some(e) = self.chunks.get_mut(&(cx, cz)).and_then(|c| c.ext.as_deref_mut()) else { continue };
            e.meta_mut(band).wanted_at = now;
            if e.meta(band).awake {
                continue;
            }
            if wakes >= cfg.max_wakes || !self.band_has_potential(cx, cz, band) {
                continue;
            }
            if self.wake_band(cx, cz, band) {
                wakes += 1;
            }
        }
        // 2. the bands nobody wants any more: asleep after the grace period, out of memory after another
        let keys: Vec<(i32, i32)> = self.band_load.watch.iter().copied().collect();
        for (cx, cz) in keys {
            if !self.chunks.contains_key(&(cx, cz)) {
                self.band_load.watch.remove(&(cx, cz));
                continue;
            }
            let mut managed = false;
            for band in Band::ALL {
                let Some(e) = self.chunks.get(&(cx, cz)).and_then(|c| c.ext.as_deref()) else { break };
                let m = e.meta(band);
                let (awake, idle) = (m.awake, now - m.wanted_at.max(m.touched));
                let wanted_idle = now - m.wanted_at;
                if awake {
                    if wanted_idle > cfg.grace {
                        self.sleep_band(cx, cz, band);
                    }
                    managed = true;
                    continue;
                }
                if matches!(e.state(band), BandState::Loaded) && (e.has_sections(band) || m.has_dormant()) {
                    if idle > cfg.grace && self.evict_band(cx, cz, band) {
                        continue;
                    }
                    managed = true;
                }
            }
            if !managed {
                self.band_load.watch.remove(&(cx, cz));
            }
        }
        // 3. strays
        self.band_park_strays();
    }

    /// An entity in a band that is not awake (it walked or fell in) becomes dormant at once.
    fn band_park_strays(&mut self) {
        let mut strays: Vec<(u64, i32, i32, Band)> = Vec::new();
        for (&id, e) in self.entity_map.iter() {
            let b = e.base();
            if b.removed || !b.in_chunk || matches!(e, Entity::Player(_)) || b.vehicle.is_some() || b.rider.is_some() {
                continue;
            }
            let y = floor_d(b.y);
            if (0..256).contains(&y) {
                continue;
            }
            let Some(band) = Band::of_y(y) else { continue };
            strays.push((id, b.chunk_x, b.chunk_z, band));
        }
        for (id, cx, cz, band) in strays {
            let awake = self.chunks.get(&(cx, cz)).and_then(|c| c.ext.as_deref()).map(|e| e.meta(band).awake);
            if awake != Some(false) || !self.band_ready(cx, cz, band) {
                continue;
            }
            let mut saved = Vec::new();
            self.park_entity(id, &mut saved);
            if let Some(e) = self.chunks.get_mut(&(cx, cz)).and_then(|c| c.ext.as_deref_mut()) {
                e.meta_mut(band).dormant_entities.extend(saved);
            }
            self.band_load.parked += 1;
        }
    }

    /// The entities and ticks the world holds for the awake bands of a loaded column, for its save: `(core entities, per band entities)`
    /// are split by the caller; this gives the pending ticks of the column (exact chunk) per band.
    pub(super) fn band_live_ticks(&self, cx: i32, cz: i32) -> [Vec<crate::chunk::StoredTick>; 2] {
        let mut out: [Vec<crate::chunk::StoredTick>; 2] = Default::default();
        for t in self.ticks.chunk_list((cx, cz)) {
            let t = t.0;
            if let Some(b) = Band::of_y(t.y) {
                out[b.index()].push(crate::chunk::StoredTick { block: t.block, x: t.x, y: t.y, z: t.z, delay: t.time.wrapping_sub(self.time) as i32, priority: t.priority });
            }
        }
        out
    }

    /// The live band content of a column for its save.
    pub(super) fn live_bands(&self, cx: i32, cz: i32, band_entities: [Vec<NbtCompound>; 2]) -> [LiveBand; 2] {
        let [de, he] = band_entities;
        let [dt, ht] = self.band_live_ticks(cx, cz);
        [LiveBand { entities: de, ticks: dt }, LiveBand { entities: he, ticks: ht }]
    }

    /// A tick for a block row of a band that is not awake is kept dormant instead of scheduled. True when it was.
    pub(super) fn dormant_tick_for(&mut self, t: &TickEntry) -> bool {
        if self.bounds.is_vanilla() {
            return false;
        }
        let Some(band) = Band::of_y(t.y) else { return false };
        if !self.bounds.contains_y(t.y) {
            return false;
        }
        let (cx, cz) = (t.x >> 4, t.z >> 4);
        let awake = self.chunks.get(&(cx, cz)).and_then(|c| c.ext.as_deref()).map(|e| e.meta(band).awake);
        if awake != Some(false) || !self.band_ready(cx, cz, band) {
            return false;
        }
        let now = self.time;
        let st = crate::chunk::StoredTick { block: t.block, x: t.x, y: t.y, z: t.z, delay: t.time.wrapping_sub(now) as i32, priority: t.priority };
        if let Some(e) = self.chunks.get_mut(&(cx, cz)).and_then(|c| c.ext.as_deref_mut()) {
            let d = &mut e.meta_mut(band).dormant_ticks;
            if !d.iter().any(|o| (o.x, o.y, o.z, o.block) == (st.x, st.y, st.z, st.block)) {
                d.push(st);
            }
        }
        true
    }

    /// Entities read back from a chunk's saved list (or a band's): made in list order, the vehicle chains mounted, the kinds the port cannot
    /// make kept as they are. The entities are added to chunk (cx, cz).
    pub(super) fn spawn_saved_entities(&mut self, cx: i32, cz: i32, list: Vec<NbtCompound>) {
        // (`AnvilChunkStorage.createChunkFromNbt`: `lastSaveHadEntities = true` for every entity element read, made or not)
        if !list.is_empty() {
            if let Some(c) = self.chunks.get_mut(&(cx, cz)) {
                c.last_save_had_entities = true;
            }
        }
        let mut loaded = Vec::new();
        let mut foreign = Vec::new();
        // (rider, vehicle) as indices of `loaded`
        let mut mounts: Vec<(usize, usize)> = Vec::new();
        for n in list {
            match self.read_entity(&n) {
                Some(mut e) => {
                    let id = {
                        self.next_entity_id += 1;
                        self.next_entity_id
                    };
                    e.base_mut().id = id;
                    let first = loaded.len();
                    let mut rider = first;
                    let first_mounts = mounts.len();
                    loaded.push(e);
                    // the vehicles it sits on (`Riding`, down the chain): made and added to the chunk after it, the rider mounted on each
                    let mut tag = n.clone();
                    let mut broken = false;
                    while let Some(crate::nbt::Nbt::Compound(r)) = tag.get("Riding").cloned() {
                        let Some(mut v) = self.read_entity(&r) else {
                            // SAVE-AUDIT 1115 (8): a link that cannot be made (a vehicle of a newer build, a damaged tag) keeps the whole
                            // chain as stored, instead of loading the rider alone and losing the vehicle with what it holds
                            broken = true;
                            break;
                        };
                        self.next_entity_id += 1;
                        v.base_mut().id = self.next_entity_id;
                        mounts.push((rider, loaded.len()));
                        rider = loaded.len();
                        loaded.push(v);
                        tag = r;
                    }
                    if broken {
                        loaded.truncate(first);
                        mounts.truncate(first_mounts);
                        foreign.push(n);
                    }
                }
                // an id the port cannot make (`read_entity` returns before it draws anything for those) or a damaged
                // tag: kept as stored
                None => foreign.push(n),
            }
        }
        if !foreign.is_empty() {
            self.foreign_entities.entry((cx, cz)).or_default().extend(foreign);
        }
        let mut ids = Vec::with_capacity(loaded.len());
        for e in loaded {
            self.add_loaded_entity_in(e, Some((cx, cz)));
            ids.push(self.next_entity_id);
        }
        // Entity.startRiding(vehicle), for each link of each chain
        for (r, v) in mounts {
            let (rid, vid) = (ids[r], ids[v]);
            let rb = self.entity_map.get_mut(&rid).expect("the loaded rider").base_mut();
            rb.riding_pitch_delta = 0.0;
            rb.riding_yaw_delta = 0.0;
            rb.vehicle = Some(vid);
            self.entity_map.get_mut(&vid).expect("the loaded vehicle").base_mut().rider = Some(rid);
        }
    }

    /// Ticks of this column in a band, from a saved list that predates the bands' own: kept dormant in their band.
    pub(super) fn divert_band_ticks(&mut self, cx: i32, cz: i32, ticks: Vec<crate::chunk::StoredTick>) {
        let has_sky = self.has_sky_light;
        for t in ticks {
            let Some(band) = Band::of_y(t.y) else { continue };
            let Some(c) = self.chunks.get_mut(&(cx, cz)) else { continue };
            let _ = c.ensure_band(band, has_sky);
            match c.ext.as_deref_mut() {
                Some(e) if matches!(e.state(band), BandState::Loaded) && !e.meta(band).awake => {
                    e.meta_mut(band).dormant_ticks.push(t);
                    self.band_load.watch.insert((cx, cz));
                }
                _ => self.load_scheduled_tick(&t),
            }
        }
        self.bp_index_chunk(cx, cz);
    }

    /// Entities of a saved list that stand in a band of a world with bands are not made: they become dormant in their band (a band's blob is
    /// where they are saved, so this only matters for lists written by an older save or the in-memory unload). Returns the rest.
    pub(super) fn divert_band_entities(&mut self, cx: i32, cz: i32, list: Vec<NbtCompound>) -> Vec<NbtCompound> {
        if self.bounds.is_vanilla() || !self.chunks.get(&(cx, cz)).is_some_and(|c| c.ext.is_some()) {
            return list;
        }
        let has_sky = self.has_sky_light;
        let mut rest = Vec::with_capacity(list.len());
        for n in list {
            let at = nbt_entity_y(&n).map(floor_d);
            let band = at.filter(|&y| self.bounds.contains_y(y)).and_then(Band::of_y);
            let Some(band) = band else {
                rest.push(n);
                continue;
            };
            let c = self.chunks.get_mut(&(cx, cz)).expect("the chunk");
            let _ = c.ensure_band(band, has_sky);
            let e = c.ext.as_deref_mut().expect("bands");
            if matches!(e.state(band), BandState::Loaded) && !e.meta(band).awake {
                e.meta_mut(band).dormant_entities.push(n);
                self.band_load.watch.insert((cx, cz));
            } else {
                rest.push(n);
            }
        }
        self.bp_index_chunk(cx, cz);
        rest
    }
}

/// The y of a saved entity (`Pos` list of three doubles).
fn nbt_entity_y(n: &NbtCompound) -> Option<f64> {
    match n.get_list("Pos")?.elements.get(1)? {
        crate::nbt::Nbt::Double(v) => Some(*v),
        _ => None,
    }
}
