//! LOD slice L3, the client's drawing side without the GPU (`docs/extensions/lod/PLAN.md` section 5; **not vanilla**, an extension): decides which
//! sections of the distant-terrain cache are drawn, has them meshed on workers and hands the finished meshes to a [`LodTarget`] (the Vulkan pass,
//! `lod_vk`) within a per-frame budget.
//!
//! **The frame thread** ([`LodView::update`], once a tick) only (1) turns the cache's change notes into re-mesh requests, (2) starts a plan when the camera
//! moved, (3) takes finished plans and meshes from the workers, at most [`MAX_UPLOADS`] meshes and [`MAX_UPLOAD_BYTES`] a call, and (4) does hash-map
//! bookkeeping. Choosing the nodes (`mc_lod::select`), asking the store which sections exist, reading and decoding sections and meshing them
//! (`mc_lod::mesh`) all run on the `lod-plan` and `lod-mesh` workers; a test asserts the thread names.
//!
//! **No hole, no flicker.** A node that was wanted before keeps its sections until the new node over the same ground is *ready* (every one of its
//! sections is resident); only then are the other levels over that ground removed. A section out of range, or under the real chunks' square, goes
//! with the next plan.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use mc_core::lod_ingest::StoreHandle;
use mc_lod::mesh::{mesh_section, Neighbors, SectionMesh};
use mc_lod::select::{column_y_range, select, Layers, Node, SelectParams};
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
    nodes: Vec<(Node, Vec<SectionKey>)>,
}

struct MeshResult {
    key: SectionKey,
    version: u32,
    /// None: the section is gone from the store.
    mesh: Option<SectionMesh>,
    thread: String,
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
}

pub struct LodView {
    store: StoreHandle,
    plans: JobPool<PlanResult>,
    meshes: JobPool<MeshResult>,
    layers: Layers,
    /// Mesh jobs submitted and not yet taken.
    queued: HashSet<SectionKey>,
    /// Resident sections whose data changed after their mesh was made.
    stale: HashSet<SectionKey>,
    versions: HashMap<SectionKey, u32>,
    wanted: Vec<(Node, Vec<SectionKey>)>,
    wanted_set: HashSet<Node>,
    /// Index of each wanted node in `wanted`.
    node_index: HashMap<Node, usize>,
    epoch: u64,
    plan_in_flight: bool,
    last_plan: Option<(Instant, f64, f64, PlanKey)>,
    dirty: bool,
    /// Wanted nodes that got a new resident section since they were last checked for readiness, and whether all of them are to be checked.
    touched: HashSet<Node>,
    check_all: bool,
    /// The threads that meshed (tests).
    pub mesh_threads: HashSet<String>,
    stats: ViewStats,
}

impl LodView {
    pub fn new(store: StoreHandle) -> LodView {
        LodView {
            store,
            plans: JobPool::new("lod-plan", 1),
            meshes: JobPool::new("lod-mesh", 2),
            layers: Layers::default(),
            queued: HashSet::new(),
            stale: HashSet::new(),
            versions: HashMap::new(),
            wanted: Vec::new(),
            wanted_set: HashSet::new(),
            node_index: HashMap::new(),
            epoch: 0,
            plan_in_flight: false,
            last_plan: None,
            dirty: true,
            touched: HashSet::new(),
            check_all: false,
            mesh_threads: HashSet::new(),
            stats: ViewStats::default(),
        }
    }

    pub fn stats(&self) -> ViewStats {
        let waiting = self.wanted.iter().filter(|(_, keys)| !keys.iter().all(|k| self.layers.contains(*k))).count();
        ViewStats { resident: self.layers.len(), queued: self.queued.len(), wanted_nodes: self.wanted.len(), waiting_nodes: waiting, ..self.stats }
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
        if !self.queued.insert(key) {
            return;
        }
        self.stats.mesh_jobs += 1;
        let store = self.store.clone();
        self.meshes.submit(Self::priority(key, cam), move || mesh_job(&store, key));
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
                self.request_with_neighbors(k, cam);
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
            let (store, epoch, dim) = (self.store.clone(), self.epoch, p.dim);
            let sp = SelectParams::new(cam.0, cam.1, p.cover, p.max_distance, p.quality_px);
            self.plans.submit(0, move || plan_job(&store, epoch, dim, &sp));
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
            taken += 1;
            self.queued.remove(&r.key);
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
                        target.remove(r.key);
                        self.layers.remove(r.key);
                        self.versions.remove(&r.key);
                    }
                }
            }
            self.touched.insert(Node::of_key(r.key));
        }
        // 5. nodes whose sections are all resident replace the other levels over their ground
        if self.check_all || !self.touched.is_empty() {
            self.replace_ready(target);
        }
    }

    fn request_with_neighbors(&mut self, k: SectionKey, cam: (f64, f64)) {
        self.request(k, cam);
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
        self.wanted_set = r.nodes.iter().map(|(n, _)| *n).collect();
        self.node_index = r.nodes.iter().enumerate().map(|(i, (n, _))| (*n, i)).collect();
        self.wanted = r.nodes;
        // out of range, or under the real chunks: gone (what a wanted node covers stays until that node is ready)
        let nodes: Vec<Node> = self.wanted.iter().map(|(n, _)| *n).collect();
        for k in self.layers.unwanted(&nodes) {
            target.remove(k);
            self.layers.remove(k);
            self.versions.remove(&k);
            self.stale.remove(&k);
            self.stats.removed += 1;
        }
        // what is not resident yet (nearest first through the pool's priority), and what changed under the old meshes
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
        self.check_all = true;
    }

    fn replace_ready(&mut self, target: &mut dyn LodTarget) {
        let touched = std::mem::take(&mut self.touched);
        let all = std::mem::take(&mut self.check_all);
        let candidates: Vec<usize> = if all { (0..self.wanted.len()).collect() } else { touched.iter().filter_map(|n| self.node_index.get(n).copied()).collect() };
        let mut ready: Vec<Node> = Vec::new();
        for i in candidates {
            let (n, keys) = &self.wanted[i];
            if !keys.is_empty() && keys.iter().all(|k| self.layers.contains(*k)) {
                ready.push(*n);
            }
        }
        for n in ready {
            for k in self.layers.overlapping(n) {
                target.remove(k);
                self.layers.remove(k);
                self.versions.remove(&k);
                self.stale.remove(&k);
                self.stats.removed += 1;
            }
        }
    }
}

const NEIGHBORS: [(i32, i32, i32); 6] = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];

fn plan_job(store: &StoreHandle, epoch: u64, dim: i8, sp: &SelectParams) -> PlanResult {
    let mut nodes = Vec::new();
    for n in select(sp) {
        let keys: Vec<SectionKey> = column_y_range(n.level).map(|y| SectionKey::new(dim, n.level, n.x, y, n.z)).filter(|&k| store.contains(k)).collect();
        nodes.push((n, keys));
    }
    PlanResult { epoch, nodes }
}

fn mesh_job(store: &StoreHandle, key: SectionKey) -> MeshResult {
    let thread = std::thread::current().name().unwrap_or("?").to_string();
    let section = match store.get(key) {
        Ok(Some(s)) => s,
        _ => return MeshResult { key, version: 0, mesh: None, thread },
    };
    // (the six neighbours of the same level, by face: down, up, north, south, west, east)
    let mut owned = [None, None, None, None, None, None];
    for (i, d) in NEIGHBORS.iter().enumerate() {
        let y = key.y() + d.1;
        if (-256..256).contains(&y) {
            owned[i] = store.get(SectionKey::new(key.dim(), key.level(), key.x() + d.0, y, key.z() + d.2)).ok().flatten();
        }
    }
    let mut sides = [None; 6];
    for (i, o) in owned.iter().enumerate() {
        sides[i] = o.as_ref();
    }
    let mesh = mesh_section(&section, &Neighbors { sides }, mc_core::lod_vox::class_table(), &|state, face| crate::lod_tables::tinted(state, face));
    MeshResult { key, version: section.version(), mesh: Some(mesh), thread }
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
    fn a_finer_level_replaces_a_coarser_one_only_when_it_is_ready_and_there_is_never_a_hole() {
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
        // now stand on it: L0 is wanted. Until the L0 nodes are ready the L1 sections must stay; check at every step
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
        // finally no level-1 section overlaps the L0 ones over the ground the camera stands on
        let node = Node { level: 0, x: 8, z: 8 };
        assert!(view.is_resident(SectionKey::new(0, 0, 8, 0, 8)));
        assert!(!view.is_resident(SectionKey::new(0, 1, 4, 0, 4)), "{node:?} is ready, the L1 over it is gone");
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
}
