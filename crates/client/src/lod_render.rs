//! LOD slice L3, the client's drawing side without the GPU (`docs/extensions/lod/PLAN.md` section 5; **not vanilla**, an extension): decides which
//! sections of the distant-terrain cache are drawn, has them meshed on workers and hands the finished meshes to a [`LodTarget`] (the Vulkan pass,
//! `lod_vk`) within a per-frame budget.
//!
//! **The frame thread** ([`LodView::update`], once a tick) only (1) turns the cache's change notes into re-mesh requests, (2) starts a plan when the camera
//! moved, (3) takes finished plans and meshes from the workers, at most [`MAX_UPLOADS`] meshes and [`MAX_UPLOAD_BYTES`] a call, and (4) does hash-map
//! bookkeeping. Choosing the nodes (`mc_lod::select`), asking the store which sections exist, reading and decoding sections and meshing them
//! (`mc_lod::mesh`) all run on the `lod-plan` and `lod-mesh` workers; a test asserts the thread names.
//!
//! **A pyramid, selected on the GPU (L4).** The plan is the selection's leaves *and their ancestors* up to the top level; all of them are loaded and stay
//! resident. The view tells the target which column nodes are *ready* (every section resident, [`LodTarget::ready`]) and what the plan was
//! ([`LodTarget::plan`]); which level is drawn over a piece of ground is then decided on the GPU, every frame, with the frame's camera (`render_vk::lod::cull`):
//! a node splits when its voxels are too big and its children are ready, else the ancestor stays. No hole while the camera moves or while a finer level
//! loads, no overlap. A section out of range, under the real chunks' square, or below a leaf goes with the next plan.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mc_core::lod_ingest::StoreHandle;
use mc_lod::section::Section;
use mc_lod::mesh::{mesh_section_cut, occupancy, Neighbors, SectionMesh, AO_MAX_LEVEL};
use mc_lod::select::{column_y_range, pyramid, select, Layers, Node, SelectParams};
use mc_lod::hash::{FxMap, FxSet};
use mc_lod::{JobPool, SectionKey};

/// Meshes taken from the workers and handed to the target in one [`LodView::update`].
pub const MAX_UPLOADS: usize = 6;
/// Quad bytes handed over in one update (one mesh may exceed it: at least one goes).
pub const MAX_UPLOAD_BYTES: usize = 1 << 20;
/// The camera moved this far (blocks) since the last plan: plan again.
pub const REPLAN_BLOCKS: f64 = 16.0;
/// New or changed sections are looked for at most this often.
pub const REPLAN_DIRTY: Duration = Duration::from_millis(1000);

/// Where finished meshes go.
pub trait LodTarget {
    /// Makes the section drawable (replaces an older mesh of the key).
    fn upload(&mut self, key: SectionKey, mesh: Arc<SectionMesh>);
    fn remove(&mut self, key: SectionKey);
    /// Sections whose upload the target had to drop (no room); the view forgets them as resident and asks again with the next plan.
    fn take_failed(&mut self) -> Vec<SectionKey> {
        Vec::new()
    }
    /// A plan was applied (the numbers the GPU walk reads).
    fn plan(&mut self, _plan: &PlanInfo) {}
    /// All sections of the column node are resident (or no longer).
    fn ready(&mut self, _node: Node, _ready: bool) {}
}

/// What the GPU walk needs to know about the plan that is now applied.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlanInfo {
    pub quality_px: f64,
    pub focal_px: f64,
    pub top_level: u8,
    pub max_distance: f64,
    /// The cover of the plan (blocks, end exclusive).
    pub cover: Option<(i64, i64, i64, i64)>,
}

/// What the view is asked to show.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewParams {
    pub dim: i8,
    /// Blocks.
    pub max_distance: f64,
    /// Pixels a voxel may be (`lod_quality`).
    pub quality_px: f64,
    /// The square the real chunks cover, blocks `(x0, z0, x1, z1)` end exclusive.
    pub cover: Option<(i64, i64, i64, i64)>,
}

/// What a plan depends on (see [`ViewParams::plan_key`]).
type PlanKey = (i8, u64, u64, Option<(i64, i64)>);

impl ViewParams {
    /// What a plan depends on: the cover's size, not its place (it follows the player a chunk at a time).
    fn plan_key(&self) -> PlanKey {
        (self.dim, self.max_distance.to_bits(), self.quality_px.to_bits(), self.cover.map(|c| (c.2 - c.0, c.3 - c.1)))
    }
}

struct PlanResult {
    epoch: u64,
    /// LOD-SERVER-CACHE: the landing counter when the plan was started (landings after it are not in the plan's key lists), and the column version of
    /// what the cache holds of each node (parallel to `nodes`; 0: nothing).
    seq: u64,
    have: Vec<u32>,
    /// The pyramid: ancestors (coarsest first), then the leaves.
    nodes: Vec<(Node, Vec<SectionKey>)>,
    leaves: Vec<Node>,
    info: PlanInfo,
}

struct MeshResult {
    key: SectionKey,
    version: u32,
    /// None: the section is gone from the store.
    mesh: Option<SectionMesh>,
    thread: String,
    /// Wall nanoseconds the job took (read, neighbours, mesh).
    ns: u64,
}

/// Counters for the debug line and the tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewStats {
    pub plans: u64,
    pub mesh_jobs: u64,
    pub uploads: u64,
    pub removed: u64,
    pub resident: usize,
    pub queued: usize,
    pub wanted_nodes: usize,
    pub waiting_nodes: usize,
    /// Wall nanoseconds the mesh workers ran (the measurements of LOD-SERVER-CACHE).
    pub mesh_ns: u64,
}

/// SESSION-AUDIT 1115: owns a `T` whose drop waits for worker threads (a [`LodView`]'s pools join after their running job, a tint worker after its cycle):
/// the drop runs on a thread of its own, so the game thread that drops it (a dimension change, LOD off) does not hold a frame. Reads through `Deref`.
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
pub struct OffThread<T: Send + 'static>(Option<T>);

#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
impl<T: Send + 'static> OffThread<T> {
    pub fn new(t: T) -> Self {
        OffThread(Some(t))
    }
}

impl<T: Send + 'static> std::ops::Deref for OffThread<T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.0.as_ref().expect("present until drop")
    }
}

impl<T: Send + 'static> std::ops::DerefMut for OffThread<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.0.as_mut().expect("present until drop")
    }
}

impl<T: Send + 'static> Drop for OffThread<T> {
    fn drop(&mut self) {
        if let Some(t) = self.0.take() {
            // (no thread to be had: dropped here, as before)
            let slot = std::sync::Arc::new(std::sync::Mutex::new(Some(t)));
            let s2 = slot.clone();
            if std::thread::Builder::new().name("lod-view-close".into()).spawn(move || drop(s2.lock().unwrap_or_else(|e| e.into_inner()).take())).is_err() {
                drop(slot.lock().unwrap_or_else(|e| e.into_inner()).take());
            }
        }
    }
}

pub struct LodView {
    store: StoreHandle,
    plans: JobPool<PlanResult>,
    meshes: JobPool<MeshResult>,
    layers: Layers,
    /// Mesh jobs submitted and not yet taken.
    queued: FxSet<SectionKey>,
    /// The sections the mesh jobs read lately.
    sections: Arc<SectionCache>,
    /// Resident sections whose data changed after their mesh was made.
    stale: FxSet<SectionKey>,
    versions: FxMap<SectionKey, u32>,
    wanted: Vec<(Node, Vec<SectionKey>)>,
    wanted_set: FxSet<Node>,
    /// The leaves of the plan (the nodes the selection draws when everything is there).
    leaves: FxSet<Node>,
    /// The nodes the target was told are ready.
    ready_nodes: FxSet<Node>,
    /// Index of each wanted node in `wanted`.
    node_index: FxMap<Node, usize>,
    epoch: u64,
    plan_in_flight: bool,
    last_plan: Option<(Instant, f64, f64, PlanKey)>,
    dirty: bool,
    /// Wanted nodes that got a new resident section since they were last checked for readiness, and whether all of them are to be checked.
    touched: FxSet<Node>,
    check_all: bool,
    /// Counts every change of the plan's leaves or of the ready nodes (`column_ready` answers differently only after one).
    ready_gen: u64,
    /// The threads that meshed (tests).
    pub mesh_threads: HashSet<String>,
    stats: ViewStats,
    /// LOD-SERVER-CACHE: the cache is filled by a server, node by node. A node counts as ready only after the server answered for it and a plan made after
    /// the answer listed its sections (an unanswered node looks empty, and the GPU walk would draw the empty node instead of its coarser ancestor).
    gated: bool,
    answered: FxSet<Node>,
    /// Answered nodes the server announced as changed: asked again (they stay ready meanwhile).
    stale_nodes: FxSet<Node>,
    landed: FxMap<Node, u64>,
    land_seq: u64,
    have: FxMap<Node, u32>,
}

impl LodView {
    pub fn new(store: StoreHandle) -> LodView {
        LodView {
            store,
            plans: JobPool::new("lod-plan", 1),
            meshes: JobPool::new("lod-mesh", 2),
            layers: Layers::default(),
            queued: FxSet::default(),
            sections: Arc::new(SectionCache::default()),
            stale: FxSet::default(),
            versions: FxMap::default(),
            wanted: Vec::new(),
            wanted_set: FxSet::default(),
            leaves: FxSet::default(),
            ready_nodes: FxSet::default(),
            node_index: FxMap::default(),
            epoch: 0,
            plan_in_flight: false,
            last_plan: None,
            dirty: true,
            touched: FxSet::default(),
            check_all: false,
            ready_gen: 0,
            mesh_threads: HashSet::new(),
            stats: ViewStats::default(),
            gated: false,
            answered: FxSet::default(),
            stale_nodes: FxSet::default(),
            landed: FxMap::default(),
            land_seq: 0,
            have: FxMap::default(),
        }
    }

    /// LOD-SERVER-CACHE: the cache is a server's; a node is ready only once [`LodView::node_landed`] was told for it.
    pub fn set_gated(&mut self, gated: bool) {
        self.gated = gated;
        self.check_all = true;
    }

    /// LOD-SERVER-CACHE: the server's answer for `n` is in the cache (its sections written, or already there). The next plan lists them.
    pub fn node_landed(&mut self, n: Node) {
        self.dirty = true;
        self.stale_nodes.remove(&n);
        if self.answered.insert(n) {
            self.land_seq += 1;
            self.landed.insert(n, self.land_seq);
            self.touched.insert(n);
        }
    }

    /// LOD-SERVER-CACHE: the server says node `n` changed: it is asked for again (what is drawn stays until the new sections arrive).
    pub fn node_stale(&mut self, n: Node) {
        if self.answered.contains(&n) {
            self.stale_nodes.insert(n);
        }
    }

    /// LOD-SERVER-CACHE: up to `max` nodes of the plan the server has not answered for and `skip` does not exclude (asked already), coarsest first as the plan
    /// lists them, each with the column version of what the cache holds.
    pub fn asks(&self, skip: &dyn Fn(Node) -> bool, max: usize) -> Vec<(Node, u32)> {
        let mut out = Vec::new();
        for (n, _) in &self.wanted {
            if out.len() >= max {
                break;
            }
            if (!self.answered.contains(n) || self.stale_nodes.contains(n)) && !skip(*n) {
                out.push((*n, self.have.get(n).copied().unwrap_or(0)));
            }
        }
        out
    }

    /// The plan's nodes (tests).
    #[cfg(test)]
    pub fn plan_nodes(&self) -> Vec<Node> {
        self.wanted.iter().map(|(n, _)| *n).collect()
    }

    /// Whether node `n` may be reported ready to the target.
    fn settled(&self, n: &Node) -> bool {
        !self.gated || (self.answered.contains(n) && !self.landed.contains_key(n))
    }

    pub fn stats(&self) -> ViewStats {
        let waiting = self.wanted.iter().filter(|(_, keys)| !keys.iter().all(|k| self.layers.contains(*k))).count();
        ViewStats { resident: self.layers.len(), queued: self.queued.len(), wanted_nodes: self.wanted.len(), waiting_nodes: waiting, ..self.stats }
    }

    /// The resident sections (what `stats().resident` says, without walking the plan).
    pub fn resident_count(&self) -> usize {
        self.layers.len()
    }

    /// Changes whenever [`LodView::column_ready`] may answer differently.
    pub fn ready_generation(&self) -> u64 {
        self.ready_gen
    }

    /// GP-1 R1: whether the distant terrain certainly draws chunk column (cx, cz): the plan's leaf node over it and every ancestor up to the top level
    /// are ready (resident) and the leaf has data. The GPU walk then draws a ready node over the column whatever the camera does (`lod_cull.wgsl` `keeps_node`: a node that
    /// does not split is drawn, and one splits only into children that are ready or not needed), so the real chunk meshes there may go.
    pub fn column_ready(&self, cx: i32, cz: i32) -> bool {
        let top = mc_lod::DEFAULT_TOP_LEVEL.min(mc_lod::MAX_LEVEL);
        for level in 0..=top {
            let node = Node { level, x: cx >> (1 + level), z: cz >> (1 + level) };
            if self.leaves.contains(&node) {
                // (a leaf with no section at all has no data yet, for instance a chunk that just arrived and is not voxelized: it is "ready" to the GPU walk
                // but draws nothing, so the real mesh stays)
                let has_data = self.node_index.get(&node).is_some_and(|&i| !self.wanted[i].1.is_empty());
                return has_data && (level..=top).all(|l| self.ready_nodes.contains(&Node { level: l, x: cx >> (1 + l), z: cz >> (1 + l) }));
            }
        }
        false
    }

    /// The resident sections (tests).
    #[cfg(test)]
    pub fn resident(&self) -> impl Iterator<Item = SectionKey> + '_ {
        self.layers.sections()
    }

    #[cfg(test)]
    pub fn is_resident(&self, k: SectionKey) -> bool {
        self.layers.contains(k)
    }

    /// Everything goes (the world changed): the target is told to drop every section.
    #[cfg(test)]
    pub fn clear(&mut self, target: &mut dyn LodTarget) {
        let all: Vec<SectionKey> = self.layers.sections().collect();
        for k in all {
            target.remove(k);
        }
        for n in std::mem::take(&mut self.ready_nodes) {
            target.ready(n, false);
        }
        self.leaves.clear();
        self.layers = Layers::default();
        self.meshes.cancel_queued();
        self.plans.cancel_queued();
        self.queued.clear();
        self.stale.clear();
        self.versions.clear();
        self.wanted.clear();
        self.wanted_set.clear();
        self.node_index.clear();
        self.touched.clear();
        self.epoch += 1;
        self.plan_in_flight = false;
        self.last_plan = None;
        self.dirty = true;
    }

    fn priority(key: SectionKey, cam: (f64, f64)) -> u64 {
        let s = key.block_size() as f64;
        let o = key.origin();
        let (dx, dz) = (o[0] as f64 + s * 0.5 - cam.0, o[2] as f64 + s * 0.5 - cam.1);
        dx.hypot(dz) as u64
    }

    fn request(&mut self, key: SectionKey, cam: (f64, f64)) {
        // (the ancestors first, coarsest first: they are what the walk falls back to while the finer nodes load; then the leaves, nearest first)
        let node = Node::of_key(key);
        let prio = if self.leaves.contains(&node) || !self.wanted_set.contains(&node) {
            16 + Self::priority(key, cam)
        } else {
            (mc_lod::DEFAULT_TOP_LEVEL - key.level().min(mc_lod::DEFAULT_TOP_LEVEL)) as u64
        };
        if !self.queued.insert(key) {
            return;
        }
        self.stats.mesh_jobs += 1;
        let (store, cache) = (self.store.clone(), self.sections.clone());
        self.meshes.submit(prio, move || mesh_job(&store, &cache, key));
    }

    /// One tick of work. `cam` is the camera's block x and z; `changed` the cache's notes (`LodIngest::take_changed`).
    pub fn update(&mut self, now: Instant, cam: (f64, f64), p: &ViewParams, changed: &[SectionKey], target: &mut dyn LodTarget) {
        // 1. changed sections: a resident one is meshed again (and its resident neighbours, whose boundary faces may differ); new ones wait for a plan
        for &k in changed {
            if k.dim() != p.dim {
                continue;
            }
            self.dirty = true;
            if self.layers.contains(k) {
                self.stale.insert(k);
                self.request_with_neighbors(k, cam, true);
            } else {
                // (a new section: its resident neighbours drew their boundary walls against "open"; they are meshed again with it present)
                self.request_with_neighbors(k, cam, false);
            }
        }
        // 2. a plan when the camera moved, the numbers changed, or new data may be there
        let key = p.plan_key();
        let due = match &self.last_plan {
            None => true,
            Some((at, x, z, k)) => {
                (cam.0 - x).hypot(cam.1 - z) >= REPLAN_BLOCKS || *k != key || (self.dirty && now.duration_since(*at) >= REPLAN_DIRTY)
            }
        };
        if due && !self.plan_in_flight {
            self.plan_in_flight = true;
            self.dirty = false;
            self.last_plan = Some((now, cam.0, cam.1, key));
            self.stats.plans += 1;
            let (store, epoch, dim, seq) = (self.store.clone(), self.epoch, p.dim, self.land_seq);
            let sp = SelectParams::new(cam.0, cam.1, p.cover, p.max_distance, p.quality_px);
            let quality = p.quality_px;
            self.plans.submit(0, move || plan_job(&store, epoch, dim, &sp, quality, seq));
        }
        // 3. a finished plan
        while let Some(r) = self.plans.poll() {
            self.plan_in_flight = false;
            if r.epoch == self.epoch {
                self.apply_plan(r, cam, target);
            }
        }
        // 4. finished meshes, within the budget
        let mut bytes = 0usize;
        let mut taken = 0usize;
        while taken < MAX_UPLOADS && bytes < MAX_UPLOAD_BYTES {
            let Some(r) = self.meshes.poll() else { break };
            self.queued.remove(&r.key);
            self.stats.mesh_ns += r.ns;
            self.mesh_threads.insert(r.thread);
            let relevant = self.wanted_set.contains(&Node::of_key(r.key)) || self.layers.contains(r.key);
            if !relevant {
                continue;
            }
            match r.mesh {
                Some(m) => {
                    bytes += m.quads() * 8;
                    self.stale.remove(&r.key);
                    if self.layers.contains(r.key) && self.versions.get(&r.key) == Some(&r.version) {
                        continue; // (the same content: nothing to send)
                    }
                    self.versions.insert(r.key, r.version);
                    taken += 1; // (only real hand-overs spend the budget, not stale or repeated results)
                    if m.is_empty() {
                        target.remove(r.key);
                    } else {
                        target.upload(r.key, Arc::new(m));
                        self.stats.uploads += 1;
                    }
                    self.layers.add(r.key);
                }
                None => {
                    if self.layers.contains(r.key) {
                        taken += 1;
                        target.remove(r.key);
                        self.layers.remove(r.key);
                        self.versions.remove(&r.key);
                    }
                }
            }
            self.touched.insert(Node::of_key(r.key));
        }
        // 4b. uploads the target had to drop are not resident: the node stays unready (the walk draws the coarser parent) and the next plan asks again
        for k in target.take_failed() {
            if self.layers.contains(k) {
                target.remove(k);
                self.layers.remove(k);
                self.versions.remove(&k);
                self.touched.insert(Node::of_key(k));
                self.dirty = true;
            }
        }
        // 5. nodes whose sections are all resident are ready for the GPU walk
        if self.check_all || !self.touched.is_empty() {
            self.update_ready(target);
        }
    }

    fn request_with_neighbors(&mut self, k: SectionKey, cam: (f64, f64), itself: bool) {
        if itself {
            self.request(k, cam);
        }
        for d in NEIGHBORS {
            let (x, y, z) = (k.x() + d.0, k.y() + d.1, k.z() + d.2);
            if !(-256..256).contains(&y) {
                continue;
            }
            let n = SectionKey::new(k.dim(), k.level(), x, y, z);
            if self.layers.contains(n) {
                self.stale.insert(n);
                self.request(n, cam);
            }
        }
    }

    fn apply_plan(&mut self, r: PlanResult, cam: (f64, f64), target: &mut dyn LodTarget) {
        self.meshes.cancel_queued();
        self.queued.clear();
        // (the nodes answered before this plan started are in its key lists now)
        self.landed.retain(|_, s| *s > r.seq);
        self.have = r.nodes.iter().zip(r.have.iter()).map(|((n, _), v)| (*n, *v)).collect();
        self.wanted_set = r.nodes.iter().map(|(n, _)| *n).collect();
        self.node_index = r.nodes.iter().enumerate().map(|(i, (n, _))| (*n, i)).collect();
        self.leaves = r.leaves.iter().copied().collect();
        self.wanted = r.nodes;
        // (SESSION-AUDIT 1115: an answer is kept only for the nodes of the plan, or that landed after it started; the store's budget may delete the
        // files of a node that left the plan, and a node that comes back must be asked for again, not drawn empty. The server answers `Same` when it is still there)
        let (wanted_set, landed) = (&self.wanted_set, &self.landed);
        self.answered.retain(|n| wanted_set.contains(n) || landed.contains_key(n));
        let answered = &self.answered;
        self.stale_nodes.retain(|n| answered.contains(n));
        target.plan(&r.info);
        // out of range, under the real chunks, or below a leaf: gone
        for k in self.layers.unwanted_pyramid(&r.leaves) {
            target.remove(k);
            self.layers.remove(k);
            self.versions.remove(&k);
            self.stale.remove(&k);
            self.stats.removed += 1;
        }
        // what is not resident yet (the pool's priority puts the ancestors first, then the nearest), and what changed under the old meshes
        let mut todo: Vec<SectionKey> = Vec::new();
        for (_, keys) in &self.wanted {
            for &k in keys {
                if !self.layers.contains(k) || self.stale.contains(&k) {
                    todo.push(k);
                }
            }
        }
        for k in todo {
            self.request(k, cam);
        }
        // nodes that left the plan are not ready any more
        let gone: Vec<Node> = self.ready_nodes.iter().copied().filter(|n| !self.wanted_set.contains(n)).collect();
        for n in gone {
            self.ready_nodes.remove(&n);
            target.ready(n, false);
        }
        self.ready_gen += 1;
        self.check_all = true;
    }

    /// Tells the target about the nodes that became ready or stopped being so.
    fn update_ready(&mut self, target: &mut dyn LodTarget) {
        let touched = std::mem::take(&mut self.touched);
        let all = std::mem::take(&mut self.check_all);
        let candidates: Vec<usize> = if all { (0..self.wanted.len()).collect() } else { touched.iter().filter_map(|n| self.node_index.get(n).copied()).collect() };
        for i in candidates {
            let (n, keys) = &self.wanted[i];
            let ready = keys.iter().all(|k| self.layers.contains(*k)) && self.settled(n);
            if ready && self.ready_nodes.insert(*n) {
                self.ready_gen += 1;
                target.ready(*n, true);
            } else if !ready && self.ready_nodes.remove(n) {
                self.ready_gen += 1;
                target.ready(*n, false);
            }
        }
    }
}

const NEIGHBORS: [(i32, i32, i32); 6] = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];

fn plan_job(store: &StoreHandle, epoch: u64, dim: i8, sp: &SelectParams, quality_px: f64, seq: u64) -> PlanResult {
    let leaves = select(sp);
    let mut nodes = Vec::new();
    let mut have = Vec::new();
    for n in pyramid(&leaves, sp.top_level) {
        // (one header lookup, one store lock, per candidate section)
        let mut keys: Vec<SectionKey> = Vec::new();
        let mut parts: Vec<(i32, u32)> = Vec::new();
        for y in column_y_range(n.level) {
            let k = SectionKey::new(dim, n.level, n.x, y, n.z);
            if let Some(m) = store.meta(k) {
                keys.push(k);
                parts.push((y, m.version));
            }
        }
        have.push(mc_lod::column::column_version(&parts));
        nodes.push((n, keys));
    }
    let info = PlanInfo { quality_px, focal_px: sp.focal_px, top_level: sp.top_level.min(mc_lod::MAX_LEVEL), max_distance: sp.max_distance, cover: sp.cover };
    PlanResult { epoch, seq, have, nodes, leaves, info }
}

/// Sections the mesh jobs read lately (the section itself and its neighbours): the jobs run nearest first, so a job's neighbours were mostly read by the one
/// before it. An entry is used only while the store still holds that version (the header lookup is cheap, the file read and the decode are not).
pub struct SectionCache {
    inner: Mutex<CacheInner>,
}

struct CacheInner {
    map: FxMap<SectionKey, (u64, Arc<Section>)>,
    clock: u64,
}

/// Entries kept (a dense section is 128 KiB; a uniform one has no allocation).
const CACHE_ENTRIES: usize = 96;

impl Default for SectionCache {
    fn default() -> Self {
        SectionCache { inner: Mutex::new(CacheInner { map: FxMap::default(), clock: 0 }) }
    }
}

impl SectionCache {
    /// The stored section: from the cache when the store holds the version it has, else read (and kept).
    fn get(&self, store: &StoreHandle, key: SectionKey) -> Option<Arc<Section>> {
        let version = store.meta(key)?.version;
        {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.clock += 1;
            let clock = g.clock;
            if let Some((used, s)) = g.map.get_mut(&key) {
                if s.version() == version {
                    *used = clock;
                    return Some(s.clone());
                }
            }
        }
        let s = Arc::new(store.get(key).ok().flatten()?);
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.clock += 1;
        let clock = g.clock;
        if g.map.len() >= CACHE_ENTRIES && !g.map.contains_key(&key) {
            // (the older half goes)
            let mut ages: Vec<u64> = g.map.values().map(|(u, _)| *u).collect();
            ages.sort_unstable();
            let cut = ages[ages.len() / 2];
            g.map.retain(|_, (u, _)| *u > cut);
        }
        g.map.insert(key, (clock, s.clone()));
        Some(s)
    }
}

fn mesh_job(store: &StoreHandle, cache: &SectionCache, key: SectionKey) -> MeshResult {
    let t0 = Instant::now();
    let thread = std::thread::current().name().unwrap_or("?").to_string();
    let Some(section) = cache.get(store, key) else {
        return MeshResult { key, version: 0, mesh: None, thread, ns: t0.elapsed().as_nanos() as u64 };
    };
    // (the six neighbours of the same level, by face: down, up, north, south, west, east)
    let mut owned = [None, None, None, None, None, None];
    for (i, d) in NEIGHBORS.iter().enumerate() {
        let y = key.y() + d.1;
        if (-256..256).contains(&y) {
            owned[i] = cache.get(store, SectionKey::new(key.dim(), key.level(), key.x() + d.0, y, key.z() + d.2));
        }
    }
    let mut sides = [None; 6];
    for (i, o) in owned.iter().enumerate() {
        sides[i] = o.as_deref();
    }
    let nb = Neighbors { sides };
    let mut mesh = mesh_section_cut(&section, &nb, mc_core::lod_vox::class_table(), &|state, face| crate::lod_tables::tinted(state, face));
    // (LK-5: the occupancy of the section and its apron for the renderer's ambient occlusion: the finest levels only, and only a section with solid faces)
    if key.level() <= AO_MAX_LEVEL && !mesh.solid.is_empty() {
        mesh.occupancy = occupancy(&section, &nb, mc_core::lod_vox::class_table());
    }
    // (the mesh depends on the neighbours' faces too: its version is the section's and the six neighbours' together, 0 for an absent one)
    let mut version = section.version();
    for o in &owned {
        version = (version ^ o.as_ref().map_or(0, |n| n.version())).wrapping_mul(0x0100_0193).rotate_left(7);
    }
    MeshResult { key, version, mesh: Some(mesh), thread, ns: t0.elapsed().as_nanos() as u64 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::lod_ingest::LodIngest;
    use mc_lod::section::{Section, Source};
    use mc_lod::voxel;

    #[derive(Default)]
    struct Rec {
        uploads: Vec<SectionKey>,
        removes: Vec<SectionKey>,
        live: HashSet<SectionKey>,
        per_call: usize,
        to_fail: Vec<SectionKey>,
        ready: HashSet<Node>,
        plans: Vec<PlanInfo>,
    }

    impl LodTarget for Rec {
        fn upload(&mut self, key: SectionKey, _mesh: Arc<SectionMesh>) {
            self.uploads.push(key);
            self.live.insert(key);
            self.per_call += 1;
        }
        fn remove(&mut self, key: SectionKey) {
            self.removes.push(key);
            self.live.remove(&key);
        }
        fn plan(&mut self, plan: &PlanInfo) {
            self.plans.push(*plan);
        }
        fn take_failed(&mut self) -> Vec<SectionKey> {
            let f = std::mem::take(&mut self.to_fail);
            for k in &f {
                self.live.remove(k);
            }
            f
        }
        fn ready(&mut self, node: Node, ready: bool) {
            if ready {
                self.ready.insert(node);
            } else {
                self.ready.remove(&node);
            }
        }
    }

    const STONE: u16 = 1;

    /// A ground section: stone below `top` voxels, air above.
    fn ground(key: SectionKey, top: usize) -> Section {
        let table = mc_core::lod_vox::class_table();
        let mut v = vec![0u32; mc_lod::SECTION_VOLUME];
        for y in 0..top {
            for z in 0..32 {
                for x in 0..32 {
                    v[voxel::index(x, y, z)] = voxel::pack(STONE << 4, 1, 0xF0);
                }
            }
        }
        Section::from_voxels(key, Source::Real, 1, v, table)
    }

    fn put_ground(ing: &LodIngest, level: u8, x0: i32, x1: i32, z0: i32, z1: i32, top: usize) {
        for z in z0..=z1 {
            for x in x0..=x1 {
                // (sky is y >= 0 in section row 0; the ground fills row 0 up to `top` voxels)
                ing.store().put(&ground(SectionKey::new(0, level, x, 0, z), top)).unwrap();
            }
        }
    }

    #[test]
    fn only_the_finest_levels_get_occupancy_data_for_the_ambient_occlusion() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        for level in [0u8, AO_MAX_LEVEL, AO_MAX_LEVEL + 1] {
            ing.store().put(&ground(SectionKey::new(0, level, 0, 0, 0), 8)).unwrap();
        }
        let h = ing.store_handle();
        for (level, want) in [(0u8, true), (AO_MAX_LEVEL, true), (AO_MAX_LEVEL + 1, false)] {
            let m = mesh_job(&h, &SectionCache::default(), SectionKey::new(0, level, 0, 0, 0)).mesh.expect("a mesh");
            assert!(!m.solid.is_empty(), "level {level}");
            assert_eq!(m.occupancy.is_some(), want, "level {level}");
        }
        // a section that is not stored: no mesh, no occupancy, no crash
        assert!(mesh_job(&h, &SectionCache::default(), SectionKey::new(0, 0, 40, 0, 40)).mesh.is_none());
    }

    fn params(max: f64, cover: Option<(i64, i64, i64, i64)>) -> ViewParams {
        ViewParams { dim: 0, max_distance: max, quality_px: 2.0, cover }
    }

    /// Updates until `done` holds (the workers are asynchronous); panics after 20 s.
    fn drive(view: &mut LodView, rec: &mut Rec, cam: (f64, f64), p: &ViewParams, changed: &[SectionKey], mut done: impl FnMut(&LodView, &Rec) -> bool) {
        let start = Instant::now();
        let mut first = true;
        loop {
            let ch: &[SectionKey] = if first { changed } else { &[] };
            first = false;
            rec.per_call = 0;
            view.update(Instant::now(), cam, p, ch, rec);
            assert!(rec.per_call <= MAX_UPLOADS, "{} uploads in one update", rec.per_call);
            if done(view, rec) {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "stats {:?}", view.stats());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_wanted_sections_are_meshed_on_workers_and_uploaded_within_the_budget() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        // L0 ground round the origin, 9 x 9 sections
        put_ground(&ing, 0, -4, 4, -4, 4, 8);
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = params(300.0, None);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |v, _| {
            let s = v.stats();
            s.wanted_nodes > 0 && s.waiting_nodes == 0 && s.queued == 0
        });
        assert!(rec.uploads.len() >= 9, "{} uploads", rec.uploads.len());
        assert!(view.mesh_threads.iter().all(|t| t.starts_with("lod-mesh-")), "meshing ran on {:?}, not on the frame thread", view.mesh_threads);
        assert!(!view.mesh_threads.is_empty());
    }

    #[test]
    fn a_section_that_hides_inside_its_neighbours_has_no_quads_and_is_still_resident() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        // a stone column three high: the middle one is enclosed above and below, but the sides are open air, so give it neighbours
        for y in 0..3 {
            for x in -1..=1 {
                for z in -1..=1 {
                    let k = SectionKey::new(0, 0, x, y, z);
                    let table = mc_core::lod_vox::class_table();
                    ing.store().put(&Section::from_voxels(k, Source::Real, 1, vec![voxel::pack(STONE << 4, 1, 0xF0); mc_lod::SECTION_VOLUME], table)).unwrap();
                }
            }
        }
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = params(100.0, None);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |v, _| {
            let s = v.stats();
            s.wanted_nodes > 0 && s.waiting_nodes == 0 && s.queued == 0
        });
        let centre = SectionKey::new(0, 0, 0, 1, 0);
        assert!(view.is_resident(centre));
        assert!(!rec.uploads.contains(&centre), "an enclosed section draws nothing");
    }

    #[test]
    fn finer_levels_load_over_the_coarser_ones_which_stay_as_the_fallback_and_nodes_are_announced_ready() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        // the same ground at L0 (16 x 16 sections = 512 blocks) and its L1 mip (8 x 8)
        put_ground(&ing, 0, 0, 15, 0, 15, 8);
        put_ground(&ing, 1, 0, 7, 0, 7, 4);
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        // far away at the east: the L1 mip is wanted over the ground (quality fast: coarser sooner)
        let far = ViewParams { quality_px: 4.0, ..params(1500.0, None) };
        drive(&mut view, &mut rec, (1100.0, 256.0), &far, &[], |v, _| {
            let s = v.stats();
            s.wanted_nodes > 0 && s.waiting_nodes == 0 && s.queued == 0
        });
        let l1: Vec<_> = view.resident().filter(|k| k.level() == 1).collect();
        assert!(!l1.is_empty(), "the L1 mip is drawn from far away");
        assert!(rec.ready.contains(&Node { level: 1, x: 4, z: 4 }), "the L1 node is announced ready");
        assert_eq!(rec.plans.last().map(|p| (p.quality_px, p.top_level)), Some((4.0, 5)), "the plan's numbers reach the target");
        // now stand on it: L0 is wanted. The L1 sections are the walk's fallback and stay; the L0 ones load and are announced
        let near = ViewParams { quality_px: 2.0, ..params(1500.0, None) };
        let mut holes = 0;
        drive(&mut view, &mut rec, (256.0, 256.0), &near, &[], |v, r| {
            if r.live.is_empty() {
                holes += 1;
            }
            let s = v.stats();
            s.waiting_nodes == 0 && s.queued == 0 && s.wanted_nodes > 0 && v.resident().any(|k| k.level() == 0)
        });
        assert_eq!(holes, 0, "something was always drawn");
        assert!(view.is_resident(SectionKey::new(0, 0, 8, 0, 8)));
        assert!(view.is_resident(SectionKey::new(0, 1, 4, 0, 4)), "the ancestor stays: the walk draws it until the children are ready, and again when they go");
        assert!(rec.ready.contains(&Node { level: 0, x: 8, z: 8 }) && rec.ready.contains(&Node { level: 1, x: 4, z: 4 }));
        // a node that left the plan is announced not ready: walk to the other end of the world
        drive(&mut view, &mut rec, (50_000.0, 0.0), &near, &[], |_, r| !r.ready.contains(&Node { level: 0, x: 8, z: 8 }));
    }

    #[test]
    fn a_view_filled_by_a_server_asks_for_unanswered_nodes_and_counts_a_node_ready_only_after_its_answer_landed() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        let mut view = LodView::new(ing.store_handle());
        view.set_gated(true);
        let mut rec = Rec::default();
        let p = params(150.0, None);
        // an empty cache: the plan is there, every node is empty, none is ready (an unanswered empty node would hide its coarser ancestor)
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |v, _| v.stats().wanted_nodes > 0);
        std::thread::sleep(Duration::from_millis(50));
        view.update(Instant::now(), (0.0, 0.0), &p, &[], &mut rec);
        assert!(rec.ready.is_empty(), "nothing answered: nothing ready ({:?})", rec.ready);
        let nodes = view.plan_nodes();
        let asks = view.asks(&|_| false, 10_000);
        assert_eq!(asks.len(), nodes.len(), "every node of the plan is asked for");
        assert!(asks.iter().all(|a| a.1 == 0), "nothing held: version 0");
        assert!(asks[0].0.level >= asks[asks.len() - 1].0.level, "the plan lists the coarse ancestors first");
        let first = view.asks(&|_| false, 3);
        assert_eq!(first.len(), 3, "at most what was asked for");
        assert_eq!(view.asks(&|n| first.iter().any(|f| f.0 == n), 10_000).len(), nodes.len() - 3, "nodes already asked are skipped");
        // the server's answer: the ground of the origin node is in the cache, and every node of the plan is answered
        put_ground(&ing, 0, 0, 0, 0, 0, 8);
        for n in &nodes {
            view.node_landed(*n);
        }
        view.update(Instant::now(), (0.0, 0.0), &p, &[], &mut rec);
        assert!(rec.ready.is_empty(), "the plan that listed no sections is older than the answer: still not ready");
        assert!(view.asks(&|_| false, 10_000).is_empty(), "answered nodes are not asked again");
        // a plan made after the answer lists the section: it is meshed and the nodes are ready
        let origin = Node { level: 0, x: 0, z: 0 };
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |_, r| r.ready.contains(&origin) && r.uploads.contains(&SectionKey::new(0, 0, 0, 0, 0)));
        // the server announces a change: the node is asked for again with the version the cache holds, and stays ready meanwhile
        view.node_stale(origin);
        let again = view.asks(&|_| false, 10);
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].0, origin);
        assert_ne!(again[0].1, 0, "the cache holds a section of it");
        assert!(rec.ready.contains(&origin));
        view.node_landed(origin);
        assert!(view.asks(&|_| false, 10).is_empty());
    }

    #[test]
    fn an_off_thread_value_is_dropped_on_another_thread_without_holding_the_caller() {
        struct Slow(std::sync::mpsc::Sender<std::thread::ThreadId>);
        impl Drop for Slow {
            fn drop(&mut self) {
                std::thread::sleep(Duration::from_millis(300));
                let _ = self.0.send(std::thread::current().id());
            }
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let v = OffThread::new(Slow(tx));
        let t = Instant::now();
        drop(v);
        assert!(t.elapsed() < Duration::from_millis(200), "{:?}", t.elapsed());
        assert_ne!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), std::thread::current().id());
    }

    #[test]
    fn a_node_that_left_the_plan_is_asked_for_again_when_it_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        let mut view = LodView::new(ing.store_handle());
        view.set_gated(true);
        let mut rec = Rec::default();
        let p = params(150.0, None);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |v, _| v.stats().wanted_nodes > 0);
        let nodes = view.plan_nodes();
        for n in &nodes {
            view.node_landed(*n);
        }
        let plans = view.stats().plans;
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |v, _| v.stats().plans > plans);
        assert!(view.asks(&|_| false, 10_000).is_empty(), "answered");
        // far away: the old nodes leave the plan and their answers go with them (the set does not grow with the explored area)
        drive(&mut view, &mut rec, (50_000.0, 0.0), &p, &[], |v, _| !v.plan_nodes().iter().any(|n| nodes.contains(n)));
        // back: the nodes are asked for again (the store may have evicted their files meanwhile)
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |v, _| v.plan_nodes().iter().any(|n| nodes.contains(n)));
        let asks = view.asks(&|_| false, 10_000);
        assert!(asks.iter().any(|(n, _)| nodes.contains(n)), "a node that came back is not still 'answered'");
    }

    #[test]
    fn a_view_not_filled_by_a_server_is_ready_without_answers() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, -1, 1, -1, 1, 8);
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = params(150.0, None);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |_, r| r.ready.contains(&Node { level: 0, x: 0, z: 0 }));
    }

    #[test]
    fn a_column_is_ready_for_the_ring_only_when_the_distant_terrain_certainly_draws_it() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        // ground at L0 under 9 x 9 nodes (+-4: chunks -8..9)
        put_ground(&ing, 0, -4, 4, -4, 4, 8);
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        assert!(!view.column_ready(0, 0), "before any plan nothing is ready");
        let g0 = view.ready_generation();
        let p = params(300.0, None);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |v, _| {
            let s = v.stats();
            s.wanted_nodes > 0 && s.waiting_nodes == 0 && s.queued == 0
        });
        assert!(view.ready_generation() > g0, "the answers may differ after a plan and its ready nodes");
        assert!(view.column_ready(0, 0) && view.column_ready(-8, 9), "over ground that is resident");
        assert!(!view.column_ready(40, 0), "over a node with no data in the cache: nothing would be drawn, the real mesh stays");
        // a column of a node the plan does not want
        assert!(!view.column_ready(5000, 5000));
    }

    #[test]
    fn what_leaves_the_range_or_lies_under_the_real_chunks_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, -6, 6, -6, 6, 8);
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        drive(&mut view, &mut rec, (0.0, 0.0), &params(400.0, None), &[], |v, _| {
            let s = v.stats();
            s.wanted_nodes > 0 && s.waiting_nodes == 0 && s.queued == 0
        });
        let at_origin = SectionKey::new(0, 0, 0, 0, 0);
        assert!(view.is_resident(at_origin));
        // the real chunks now cover (-100, -100)..(100, 100): the sections wholly inside go
        let cover = Some((-96i64, -96, 96, 96));
        drive(&mut view, &mut rec, (0.0, 0.0), &params(400.0, cover), &[], |_, r| !r.live.contains(&at_origin));
        assert!(!view.is_resident(at_origin));
        assert!(view.is_resident(SectionKey::new(0, 0, 5, 0, 5)), "outside the cover it stays");
        // walking far away drops what is out of range
        let far = (5000.0, 0.0);
        drive(&mut view, &mut rec, far, &params(400.0, None), &[], |v, _| v.resident().count() == 0 || v.resident().all(|k| k.x() > 100));
        assert!(!view.is_resident(SectionKey::new(0, 0, 5, 0, 5)));
    }

    #[test]
    fn a_changed_section_is_meshed_again_and_the_same_content_is_not_sent_twice() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, -2, 2, -2, 2, 8);
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = params(300.0, None);
        let ready = |v: &LodView, _: &Rec| {
            let s = v.stats();
            s.wanted_nodes > 0 && s.waiting_nodes == 0 && s.queued == 0
        };
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], ready);
        let k = SectionKey::new(0, 0, 0, 0, 0);
        let before = rec.uploads.iter().filter(|u| **u == k).count();
        assert!(before >= 1);
        // the same content written again: a note, no new upload
        ing.store().put(&ground(k, 8)).unwrap();
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[k], ready);
        std::thread::sleep(Duration::from_millis(100));
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], ready);
        assert_eq!(rec.uploads.iter().filter(|u| **u == k).count(), before, "the version did not change");
        // new content: sent again
        ing.store().put(&ground(k, 12)).unwrap();
        let target = before + 1;
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[k], |_, r| r.uploads.iter().filter(|u| **u == k).count() >= target);
    }

    #[test]
    fn clearing_removes_everything_and_a_new_plan_starts_over() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, -2, 2, -2, 2, 8);
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = params(300.0, None);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |v, _| {
            let s = v.stats();
            s.wanted_nodes > 0 && s.waiting_nodes == 0 && s.queued == 0
        });
        assert!(!rec.live.is_empty());
        view.clear(&mut rec);
        assert!(rec.live.is_empty());
        assert_eq!(view.resident().count(), 0);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |v, _| v.stats().waiting_nodes == 0 && v.stats().wanted_nodes > 0 && v.stats().queued == 0 && !v.layers.is_empty());
    }

    #[test]
    fn an_empty_cache_draws_nothing_and_does_not_fail() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        drive(&mut view, &mut rec, (0.0, 0.0), &params(500.0, None), &[], |v, _| v.stats().plans >= 1 && v.stats().wanted_nodes > 0);
        assert!(rec.uploads.is_empty() && view.resident().count() == 0);
    }

    /// Updates until the plan is answered and every wanted section is resident.
    fn settled(v: &LodView, _: &Rec) -> bool {
        let s = v.stats();
        s.wanted_nodes > 0 && s.waiting_nodes == 0 && s.queued == 0
    }

    #[test]
    fn a_neighbour_is_meshed_again_when_a_section_next_to_it_changes() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, -2, 2, -2, 2, 8);
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = params(300.0, None);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], settled);
        let (a, b) = (SectionKey::new(0, 0, 0, 0, 0), SectionKey::new(0, 0, 1, 0, 0));
        let before = rec.uploads.iter().filter(|u| **u == a).count();
        assert!(before >= 1);
        // b gets lower: a's wall towards it (hidden before) must now be drawn, though a itself did not change
        ing.store().put(&ground(b, 4)).unwrap();
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[b], |_, r| r.uploads.iter().filter(|u| **u == a).count() > before);
    }

    #[test]
    fn a_new_section_meshes_its_resident_neighbours_again() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        // no section at x = 1: a draws its wall towards it (an absent neighbour counts as open)
        put_ground(&ing, 0, -2, 0, -2, 2, 8);
        put_ground(&ing, 0, 2, 2, -2, 2, 8);
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = params(300.0, None);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], settled);
        let (a, b) = (SectionKey::new(0, 0, 0, 0, 0), SectionKey::new(0, 0, 1, 0, 0));
        let before = rec.uploads.iter().filter(|u| **u == a).count();
        assert!(before >= 1 && !view.is_resident(b));
        ing.store().put(&ground(b, 8)).unwrap();
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[b], |_, r| r.uploads.iter().filter(|u| **u == a).count() > before);
    }

    #[test]
    fn an_upload_the_target_dropped_is_not_resident_nor_ready_and_is_retried() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, -2, 2, -2, 2, 8);
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = params(300.0, None);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], settled);
        let k = SectionKey::new(0, 0, 0, 0, 0);
        let node = Node::of_key(k);
        assert!(view.is_resident(k) && rec.ready.contains(&node));
        let uploads = rec.uploads.iter().filter(|u| **u == k).count();
        // the renderer reports that it had no room for k
        rec.to_fail.push(k);
        view.update(Instant::now(), (0.0, 0.0), &p, &[], &mut rec);
        assert!(!view.is_resident(k), "a dropped section is not resident");
        assert!(!rec.ready.contains(&node), "the node is not announced ready: the walk draws the coarser parent");
        assert!(!view.column_ready(0, 0));
        // the next plan asks for it again, and it comes back
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |v, r| v.is_resident(k) && r.ready.contains(&node) && r.uploads.iter().filter(|u| **u == k).count() > uploads);
    }

    /// LOD quick-wins bench (`MC_LOD_BENCH=1`, release on the VM): `python -I tools/scripts/remote.py test --vm gcp -- --profile release --env MC_LOD_BENCH=1 -k lod_view_bench`.
    /// Prints the best of several rounds: the frame thread's ns per update tick (idle), per plan (camera flight), `plan_job` and `mesh_job` ns.
    #[test]
    fn lod_view_bench() {
        if std::env::var("MC_LOD_BENCH").ok().as_deref() != Some("1") {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        for level in 0..=4u8 {
            put_ground(&ing, level, -16, 15, -16, 15, 8);
        }
        let h = ing.store_handle();
        let mut view = LodView::new(h.clone());
        let mut rec = Rec::default();
        let p = params(1800.0, None);
        let t = Instant::now();
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |v, _| {
            let s = v.stats();
            s.wanted_nodes > 0 && s.waiting_nodes == 0 && s.queued == 0
        });
        let s = view.stats();
        eprintln!("[lodbench] fill {} ms: {} resident, {} wanted nodes, {} mesh jobs", t.elapsed().as_millis(), s.resident, s.wanted_nodes, s.mesh_jobs);
        // idle ticks (nothing due): update + what lod_draw's tick reads
        let mut best = u128::MAX;
        for _ in 0..5 {
            let t = Instant::now();
            for _ in 0..2000 {
                view.update(Instant::now(), (0.0, 0.0), &p, &[], &mut rec);
                std::hint::black_box(view.resident_count());
            }
            best = best.min(t.elapsed().as_nanos() / 2000);
        }
        eprintln!("[lodbench] idle tick (update + resident_count()): {best} ns");
        let mut best = u128::MAX;
        for _ in 0..5 {
            let t = Instant::now();
            for _ in 0..2000 {
                std::hint::black_box(view.stats().resident);
            }
            best = best.min(t.elapsed().as_nanos() / 2000);
        }
        eprintln!("[lodbench] stats().resident (the old per-tick read): {best} ns");
        // a camera flight: 1 block a tick east, a plan every 16 blocks
        let mut best_per_plan = u128::MAX;
        for round in 0..3 {
            let plans0 = view.stats().plans;
            let mut spent = 0u128;
            for i in 0..640 {
                let cam = ((round * 640 + i) as f64 + 1.0, 0.0);
                let t = Instant::now();
                view.update(Instant::now(), cam, &p, &[], &mut rec);
                spent += t.elapsed().as_nanos();
                if i % 4 == 3 {
                    std::thread::sleep(Duration::from_millis(3));
                }
            }
            let plans = (view.stats().plans - plans0).max(1) as u128;
            best_per_plan = best_per_plan.min(spent / plans);
        }
        eprintln!("[lodbench] flight: frame thread ns per plan (all ticks of the flight): {best_per_plan}");
        // the plan job
        let sp = SelectParams::new(0.0, 0.0, None, 1800.0, 2.0);
        let mut best = u128::MAX;
        let mut nodes = 0;
        for _ in 0..10 {
            let t = Instant::now();
            let r = plan_job(&h, 0, 0, &sp, 2.0, 0);
            best = best.min(t.elapsed().as_nanos());
            nodes = r.nodes.len();
        }
        eprintln!("[lodbench] plan_job: {best} ns ({nodes} nodes)");
        // mesh jobs of the level-0 sections, in order
        let keys: Vec<SectionKey> = (-12..12).flat_map(|z| (-12..12).map(move |x| SectionKey::new(0, 0, x, 0, z))).collect();
        let mut best = u128::MAX;
        for _ in 0..3 {
            let cache = SectionCache::default();
            let t = Instant::now();
            for &k in &keys {
                std::hint::black_box(mesh_job(&h, &cache, k));
            }
            best = best.min(t.elapsed().as_nanos() / keys.len() as u128);
        }
        eprintln!("[lodbench] mesh_job: {best} ns a job");
        // a fill while the camera flies (plans churn while meshes are queued and running): jobs submitted for the sections that end up resident
        let mut view = LodView::new(h.clone());
        let mut rec = Rec::default();
        let t = Instant::now();
        let mut i = 0u32;
        loop {
            let cam = (f64::from(i.min(400)) * 0.5, 0.0);
            rec.per_call = 0;
            view.update(Instant::now(), cam, &p, &[], &mut rec);
            i += 1;
            let s = view.stats();
            if i > 400 && s.wanted_nodes > 0 && s.waiting_nodes == 0 && s.queued == 0 {
                break;
            }
            assert!(t.elapsed() < Duration::from_secs(60), "stats {s:?}");
            std::thread::sleep(Duration::from_millis(2));
        }
        let s = view.stats();
        eprintln!("[lodbench] flying fill: {} ms, {} plans, {} mesh jobs for {} resident sections ({} meshed again), mesh_ns {}", t.elapsed().as_millis(), s.plans, s.mesh_jobs, s.resident, s.mesh_jobs as i64 - s.resident as i64, s.mesh_ns);
    }

    #[test]
    fn the_section_cache_follows_the_store_and_stays_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        let k = SectionKey::new(0, 0, 0, 0, 0);
        ing.store().put(&ground(k, 8)).unwrap();
        let h = ing.store_handle();
        let cache = SectionCache::default();
        let a = cache.get(&h, k).expect("stored");
        assert!(Arc::ptr_eq(&a, &cache.get(&h, k).unwrap()), "the same version comes from the cache");
        // the content changes: the cache serves the new section
        ing.store().put(&ground(k, 12)).unwrap();
        let b = cache.get(&h, k).unwrap();
        assert_ne!(a.version(), b.version());
        assert_eq!(b.version(), h.meta(k).unwrap().version);
        // removed from the store: gone for the cache too
        ing.store().remove(k).unwrap();
        assert!(cache.get(&h, k).is_none());
        // many sections: the cache never grows past its cap
        for x in 0..(CACHE_ENTRIES as i32 * 3) {
            let key = SectionKey::new(0, 0, x, 0, 5);
            ing.store().put(&ground(key, 1 + (x as usize % 30))).unwrap();
            assert!(cache.get(&h, key).is_some());
            assert!(cache.inner.lock().unwrap().map.len() <= CACHE_ENTRIES);
        }
    }
}
