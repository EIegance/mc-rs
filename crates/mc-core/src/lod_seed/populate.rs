//! LOD v2 V2-7, near part (`docs/extensions/lod/V2-PLAN.md` D5; **not vanilla**, an extension): the seed land of levels 0 and 1 made from the world's own
//! population. The level-0 nodes are made a *region* at a time ([`REGION`] x [`REGION`] chunks, aligned): a scratch [`World`] with the server's chunk source
//! for the seed's config loads the region and a ring of two chunks round it, row by row (`World::load_chunk`, which populates a chunk once its +x, +z and
//! +x+z neighbours are loaded: so every population that writes into a chunk of the region has run, and so have its neighbours' on every side), and the
//! region's chunks are voxelized like real chunks
//! ([`lod_vox::voxelize`]). The trees, flowers, tall grass, lakes, snow and structures are the real ones: the 1.6.4 populate order and Random draws of
//! `populate::populate_chunk`, the same code the server runs.
//!
//! **Deterministic:** a region is always made the same way (a new world, the same load order, the big oaks' kept state cleared, the structure state of a
//! new source: no start or settled village piece of an earlier region), so a node is the same whichever worker makes it and whenever: a level-1 node and
//! its level-0 children agree, and a cache never holds two versions of the same land.
//!
//! **Region borders:** the population of the chunk west of a region's first column writes into both regions (its east half is the west region's, its
//! [8, 24) window reaches the east region's first column), and the trees of the populations either side of it reach over the line. With a ring of two all
//! three run in both regions' worlds, after the same neighbours, so the two see the same ground and draw the same trees: forests and taigas join on the
//! region lines (LOD-POP-FIX; a ring of one cut or doubled trees there every 128 blocks). Jungles still differ there: their populations overlap so densely
//! that the whole region's history shows through any ring (measured, `neighbour_regions_agree_on_their_line`).
//!
//! What can still differ from the world the player meets: a population whose features overlap a neighbour population's (a tree that does not fit because a
//! neighbour's tree came first, and the draws after it) when the server populated the two in another order (it loads chunks round the player); the height of
//! big oaks (`LargeOakTreeFeature` keeps the first height it drew in a session, D31); a cascade (a feature reaching a chunk not loaded yet) the server ran
//! differently.
//!
//! Made regions are kept in one cache shared by every worker of the process ([`CACHE_REGIONS`], least recently used out), and a region one worker is making
//! is waited for by the others instead of being made twice.

use super::{l0_from_columns, SeedInfo, SEED_SHADE_SKY};
use crate::lod_vox::{self, ChunkColumn, ChunkSnapshot, SLAB_HEIGHT};
use crate::world::{ChunkSource, World};
use mc_lod::{voxel, Section};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

/// Chunks a side of a region (4 x 4 level-0 nodes, 2 x 2 level-1 nodes).
pub const REGION: i32 = 8;
/// Level-0 nodes a side of a region.
const NODES: i32 = REGION / 2;
/// Regions the shared cache keeps (about 8 MB each at the vanilla height).
pub const CACHE_REGIONS: usize = 8;
/// Ring chunks a region's world loads on its -x and -z sides: see the module comment, region borders.
pub const RING_LOW: i32 = 2;
/// Ring chunks a region's world loads on its +x and +z sides (the populations of the first one run: their trees reach back over the line).
pub const RING_HIGH: i32 = 2;

/// The level-0 nodes of a region, index `nz * NODES + nx` (node coordinates inside the region).
pub type Region = Arc<Vec<BTreeMap<i32, Section>>>;
/// (world lineage, sampler stamp, region x, region z).
type Key = (u64, u32, i32, i32);

/// A small LRU of made regions, with the keys being made now.
#[derive(Default)]
pub(crate) struct Cache {
    map: HashMap<Key, Region>,
    order: VecDeque<Key>,
    building: HashSet<Key>,
    cap: usize,
}

impl Cache {
    pub(crate) fn new(cap: usize) -> Cache {
        Cache { cap, ..Cache::default() }
    }

    fn get(&mut self, k: &Key) -> Option<Region> {
        let r = self.map.get(k)?.clone();
        if let Some(i) = self.order.iter().position(|o| o == k) {
            self.order.remove(i);
        }
        self.order.push_back(*k);
        Some(r)
    }

    fn put(&mut self, k: Key, r: Region) {
        if self.map.insert(k, r).is_none() {
            self.order.push_back(k);
        }
        while self.order.len() > self.cap {
            if let Some(old) = self.order.pop_front() {
                self.map.remove(&old);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.map.len()
    }
}

fn shared() -> &'static (Mutex<Cache>, Condvar) {
    static CACHE: OnceLock<(Mutex<Cache>, Condvar)> = OnceLock::new();
    CACHE.get_or_init(|| (Mutex::new(Cache::new(CACHE_REGIONS)), Condvar::new()))
}

fn lock(m: &Mutex<Cache>) -> std::sync::MutexGuard<'_, Cache> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Takes a key out of the building set when the maker is done, also when it panics (the waiters then make it themselves).
struct Building(Key);

impl Drop for Building {
    fn drop(&mut self) {
        let (m, cv) = shared();
        lock(m).building.remove(&self.0);
        cv.notify_all();
    }
}

/// The region maker of one sampler (one seed worker): it owns the chunk source (the generator) between regions; the structure state is made anew for each.
pub struct PopWindow {
    source: Option<Box<ChunkSource>>,
    info: SeedInfo,
    lineage: u64,
    /// Regions this maker made (the others came from the cache).
    pub built: u64,
    /// The regions made since [`PopWindow::take_fresh`] (the last few).
    fresh: Vec<(i32, i32, Region)>,
}

impl PopWindow {
    pub fn new(info: &SeedInfo) -> PopWindow {
        PopWindow { source: Some(Self::source(info)), info: info.clone(), lineage: info.lineage64(), built: 0, fresh: Vec::new() }
    }

    /// A chunk source of the world `info` (the server's: its config, its `generate-structures` flag, its top).
    pub(crate) fn source(info: &SeedInfo) -> Box<ChunkSource> {
        let mut s = ChunkSource::with_config(info.seed, crate::biome_layer::WorldGeneratorType::Default, info.map_features, info.config.clone());
        s.set_top(info.bounds.max_y);
        Box::new(s)
    }

    /// The scratch world of a region: the server's world settings, the given source.
    pub(crate) fn world(info: &SeedInfo, mut source: Box<ChunkSource>) -> World {
        // (a region is made the same way whatever came before: the per-biome big oak state (D31) starts again, the structure features are new ones (no start,
        // no settled piece, an empty start map: LOD-POP-FIX), the diagnostics lists are emptied)
        source.big_oaks.clear();
        source.reset_structures();
        source.load_order.clear();
        source.cascades.clear();
        let mut w = World::new(true);
        w.seed_unpinned(info.seed);
        w.source = Some(source);
        // (the Deep is not made: the seed land has no rows below 0, as before)
        w.set_bounds(info.bounds);
        w
    }

    /// The chunks a region's world loads, in their order: the region and a ring round it ([`RING_LOW`] chunks on the -x and -z sides, [`RING_HIGH`] on the others), row by row.
    pub fn load_order(rx: i32, rz: i32) -> impl Iterator<Item = (i32, i32)> {
        Self::load_order_ring(rx, rz, RING_LOW, RING_HIGH)
    }

    /// [`PopWindow::load_order`] with `low` ring chunks on the -x and -z sides and `high` on the others (1, 1: the order before LOD-POP-FIX; the tests
    /// measure the border with several).
    pub(crate) fn load_order_ring(rx: i32, rz: i32, low: i32, high: i32) -> impl Iterator<Item = (i32, i32)> {
        let (x0, z0) = (rx * REGION, rz * REGION);
        (z0 - low..z0 + REGION + high).flat_map(move |cz| (x0 - low..x0 + REGION + high).map(move |cx| (cx, cz)))
    }

    /// Level-0 node `(x, z)` of the populated land (its sections by row), with `stamp`.
    pub fn l0_node(&mut self, x: i32, z: i32, stamp: u32) -> BTreeMap<i32, Section> {
        let (rx, rz) = (x.div_euclid(NODES), z.div_euclid(NODES));
        let key = (self.lineage, stamp, rx, rz);
        let (m, cv) = shared();
        let found = {
            let mut c = lock(m);
            loop {
                if let Some(r) = c.get(&key) {
                    break Some(r);
                }
                if !c.building.contains(&key) {
                    c.building.insert(key);
                    break None;
                }
                c = cv.wait(c).unwrap_or_else(|e| e.into_inner());
            }
        };
        let region = match found {
            Some(r) => r,
            None => {
                let guard = Building(key);
                let r: Region = Arc::new(self.build(rx, rz, stamp));
                lock(m).put(key, r.clone());
                drop(guard);
                if self.fresh.len() >= 4 {
                    self.fresh.remove(0);
                }
                self.fresh.push((rx, rz, r.clone()));
                r
            }
        };
        region[((z - rz * NODES) * NODES + (x - rx * NODES)) as usize].clone()
    }

    /// The regions this maker made since the last call, `(rx, rz, nodes)`.
    pub fn take_fresh(&mut self) -> Vec<(i32, i32, Region)> {
        std::mem::take(&mut self.fresh)
    }

    /// Makes region `(rx, rz)`: its world loaded in [`PopWindow::load_order`], its 16 level-0 nodes.
    fn build(&mut self, rx: i32, rz: i32, stamp: u32) -> Vec<BTreeMap<i32, Section>> {
        let source = self.source.take().unwrap_or_else(|| Self::source(&self.info));
        let mut w = Self::world(&self.info, source);
        for (cx, cz) in Self::load_order(rx, rz) {
            w.load_chunk(cx, cz);
        }
        let nodes = region_nodes(&w, rx, rz, stamp);
        self.source = w.source.take();
        if let Some(s) = self.source.as_mut() {
            // (the starts of this region are not kept between regions: memory stays bounded however far the workers go)
            s.reset_structures();
        }
        self.built += 1;
        nodes
    }
}

/// The 16 level-0 nodes of region `(rx, rz)` of a world that loaded it (index `nz * NODES + nx`).
pub(crate) fn region_nodes(w: &World, rx: i32, rz: i32, stamp: u32) -> Vec<BTreeMap<i32, Section>> {
    (0..NODES * NODES)
        .map(|i| {
            let (nx, nz) = (rx * NODES + i % NODES, rz * NODES + i / NODES);
            let cols: Vec<ChunkColumn> = [(0, 0), (1, 0), (0, 1), (1, 1)].iter().map(|&(qx, qz)| column(w, nx * 2 + qx, nz * 2 + qz, stamp)).collect();
            l0_from_columns(nx, nz, stamp, &cols)
        })
        .collect()
}

/// Chunk `(cx, cz)` of a region's world voxelized as a real chunk (with `stamp`). The air keeps the seed land's shade floor ([`SEED_SHADE_SKY`]): the
/// world's light is the generator's straight-down light and the populations' own updates, not the light the server spreads later.
pub(crate) fn column(w: &World, cx: i32, cz: i32, stamp: u32) -> ChunkColumn {
    let chunk = w.chunk(cx, cz).expect("a chunk of the region");
    let mut col = lod_vox::voxelize(&ChunkSnapshot::take(chunk), 0, true, stamp);
    for (si, slab) in col.slabs.iter_mut().enumerate() {
        let Some(slab) = slab else { continue };
        let y0 = (col.min_sy + si as i32) * SLAB_HEIGHT;
        for (i, v) in slab.iter_mut().enumerate() {
            // (row 0 is never lit, as the straight-down rule has it)
            if voxel::is_air(*v) && y0 + (i >> 8) as i32 != 0 && voxel::sky_light(*v) < SEED_SHADE_SKY {
                *v = voxel::with_light(*v, SEED_SHADE_SKY, voxel::block_light(*v));
            }
        }
    }
    col
}

#[cfg(test)]
mod tests;
