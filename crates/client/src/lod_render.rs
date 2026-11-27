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
use mc_lod::section::{Section, Source};
use mc_lod::mesh::{light_plane, mesh_section_cut, mesh_section_cut_plane, mesh_section_morph, occupancy, Neighbors, SectionMesh, AO_MAX_LEVEL, SMOOTH_LIGHT_MAX_LEVEL};
use mc_lod::select::{column_y_range, pyramid, Layers, Node, SelectParams};
use mc_lod::zoom::{select_planned, ZoomSel};
use crate::lod_horizon::{HorizonCtl, HorizonStats};
use crate::lod_mesh_cache::MeshCache;
use crate::lod_order::{Rings, POPULATE_LAG};
use mc_lod::horizon::Vis;
use mc_lod::hash::{FxMap, FxSet};
use mc_lod::{JobPool, RegionId, SectionKey};

/// Meshes taken from the workers and handed to the target in one [`LodView::update`] (V2-2; [`LEGACY_MAX_UPLOADS`] with `MC_LOD_V22=0`). LOD load-in: 128 (was 32):
/// on a warm cache the count was the cap of the whole load-in (32 a tick = 640 sections a second with the mesh workers idle: 34 s to fill the view); the time
/// ([`UPLOAD_TIME`]) and bytes ([`MAX_UPLOAD_BYTES`]) a tick are what protects the frame now.
pub const MAX_UPLOADS: usize = 128;
/// Quad bytes handed over in one update (one mesh may exceed it: at least one goes).
pub const MAX_UPLOAD_BYTES: usize = 3 << 20;
/// The frame thread spends at most this long in the hand-over of one update (at least one mesh goes): the target's `upload` copies the quads, and a
/// slow machine must not stall a tick for a burst of big meshes.
pub const UPLOAD_TIME: Duration = Duration::from_micros(2500);
/// The budgets of before V2-2 (6 meshes and 1 MiB a tick: 120 sections a second, the reason a fill took over a minute).
pub const LEGACY_MAX_UPLOADS: usize = 6;
pub const LEGACY_MAX_UPLOAD_BYTES: usize = 1 << 20;
/// The camera moved this far (blocks) since the last plan: plan again.
pub const REPLAN_BLOCKS: f64 = 16.0;
/// New or changed sections are looked for at most this often.
pub const REPLAN_DIRTY: Duration = Duration::from_millis(500);
/// The legacy value (one plan a second while data lands).
pub const LEGACY_REPLAN_DIRTY: Duration = Duration::from_millis(1000);

/// L5 (zoom detail): the mesh priority of the view cone's extra nodes, before every other leaf (`16 + distance`) and after the ancestors (0..5); 8 bins
/// of 256 blocks keep them nearest first.
const CONE_PRIO: u64 = 8;

/// L5: what the frame shows, published by the game's camera set-up every frame (`publish_view`) and read by the LOD tick for the plan's view cone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewLook {
    /// The vertical field of view on screen and the one the zoom glides to (degrees).
    pub fov_now: f32,
    pub fov_target: f32,
    /// Width / height.
    pub aspect: f32,
    /// The camera's look direction in world space (the model-view's -z row: third person and the orbit view included).
    pub forward: [f32; 3],
}

static VIEW_LOOK: Mutex<Option<ViewLook>> = Mutex::new(None);

/// L5: the frame's field of view and look direction (the world camera's set-up calls it once a frame).
pub fn publish_view(look: ViewLook) {
    *VIEW_LOOK.lock().unwrap_or_else(|e| e.into_inner()) = Some(look);
}

/// L5: the view cone the next plan refines (None: no zoom, no published frame yet, or `MC_LOD_ZOOM=0`).
pub fn zoom_for_plan() -> Option<ZoomSel> {
    if !mc_lod::zoom::enabled() {
        return None;
    }
    let v = (*VIEW_LOOK.lock().unwrap_or_else(|e| e.into_inner()))?;
    let f = v.forward.map(f64::from);
    ZoomSel::plan(f, f64::from(v.fov_now), f64::from(v.fov_target), f64::from(v.aspect))
}

/// LOD v2 slice V2-2 (fast refine + the horizon field) is on unless `MC_LOD_V22=0` (A/B measurements and a way back; no settings row: it changes no picture).
pub fn v22() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("MC_LOD_V22").ok().as_deref() != Some("0"))
}

/// LOD-KEEP-DETAIL (S1): a ready node stays ready while new sections of it load, and the mesh queue is put in order again (not thrown away) when the camera moves.
/// On unless `MC_LOD_KEEP=0` (A/B measurements and a way back; no settings row: it changes no picture once everything is loaded).
/// PT22 diag: `MC_LOD_FLIPS=1` logs every ready node that flips back to unready (`[lod-flip]`) and every strict mark with its cause (`[lod-strict]`).
pub fn flips_log() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("MC_LOD_FLIPS").ok().as_deref() == Some("1"))
}

pub fn keep_detail() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("MC_LOD_KEEP").ok().as_deref() != Some("0"))
}

/// LOD load-in: the mesh queue orders the ancestors with the leaves by distance (the renderer's half, no stand-in two levels too coarse, is `render-vk`
/// `CullPass::too_coarse` and has no switch). On unless `MC_LOD_LOADIN=0` (A/B measurements of the queue order).
pub fn loadin_order() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("MC_LOD_LOADIN").ok().as_deref() != Some("0"))
}

/// PT22 L4: a section is not meshed before the data of the nodes next to it landed (see [`LodView::neighbours_pending`]); `MC_LOD_DEFER=0` for A/B.
pub fn defer_on() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("MC_LOD_DEFER").ok().as_deref() != Some("0"))
}

/// The horizon field (T7) is on with `MC_LOD_HORIZON=1`; V2-2's budgets and orders do not need it (see the decision note).
pub fn horizon_on() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("MC_LOD_HORIZON").ok().as_deref() == Some("1"))
}

/// V2-3 (D1): the budget of the retained sections (resident on the GPU, out of the plan): (bytes of quads, sections). `MC_LOD_RETAIN_MB` sets the bytes (default 64,
/// 0 = off: a section that leaves the plan is removed at once, the rules of before); the sections are at most 12288 of the renderer's 32768 table slots.
pub fn retain_limits() -> (usize, usize) {
    use std::sync::OnceLock;
    static MB: OnceLock<Option<usize>> = OnceLock::new();
    let env = *MB.get_or_init(|| std::env::var("MC_LOD_RETAIN_MB").ok().and_then(|v| v.parse::<usize>().ok()));
    let mb = env.unwrap_or_else(|| retain_tier_mb(RETAIN_TIER.load(std::sync::atomic::Ordering::Relaxed)));
    if mb == 0 || !keep_detail() {
        (0, 0)
    } else {
        (mb << 20, RETAIN_MAX_SECTIONS)
    }
}
const RETAIN_MAX_SECTIONS: usize = 12288;

/// PT22 L4: the retain budget by GPU tier (MB): an integrated GPU (shares its memory with the CPU) 64 as before, a discrete GPU 256, one with a resizable BAR (a big
/// device-local window, the Ultra tier) 512. The renderer drops what it has no room for (`take_failed`: the held sections go first), so a bigger share costs nothing
/// where memory is short. `MC_LOD_RETAIN_MB` overrides.
pub const fn retain_tier_mb(tier: u8) -> usize {
    match tier {
        1 => 256,
        2 => 512,
        _ => 64,
    }
}
static RETAIN_TIER: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// The GPU tier the retain budget follows: 0 integrated or unknown, 1 discrete, 2 discrete with a large device-local window (`lod_draw` sets it when the pass starts).
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
pub fn set_retain_tier(tier: u8) {
    RETAIN_TIER.store(tier.min(2), std::sync::atomic::Ordering::Relaxed);
}

/// A section the plan let go of but the renderer still holds (V2-3): its quads, and its rank (newest plan first; inside a plan the nearest first).
#[derive(Clone, Copy, Debug)]
struct Held {
    rank: u64,
    bytes: u32,
}

/// Mesh workers for a machine with `logical` cores: 2 before V2-2; now a quarter of the cores (2 to 6, the discrete-GPU desktops the standard LOD is for).
/// `MC_LOD_MESH_THREADS` overrides.
pub fn mesh_workers(logical: usize) -> usize {
    if let Some(n) = std::env::var("MC_LOD_MESH_THREADS").ok().and_then(|v| v.parse::<usize>().ok()) {
        return n.clamp(1, 16);
    }
    if v22() { (logical / 4).clamp(2, 6) } else { 2 }
}

/// LOD-ATOMIC: the sections of a batch with their meshes (`None` removes the section).
pub type MeshBatch = Vec<(SectionKey, Option<Arc<SectionMesh>>)>;

/// Where finished meshes go.
pub trait LodTarget {
    /// Makes the section drawable (replaces an older mesh of the key).
    fn upload(&mut self, key: SectionKey, mesh: Arc<SectionMesh>);
    fn remove(&mut self, key: SectionKey);
    /// LOD-ATOMIC: several sections at once (`None` removes): the new and changed sections of one node and their re-meshed neighbours, which the target must make
    /// drawable in one step (no frame with half of them). The default is one by one.
    fn upload_batch(&mut self, items: MeshBatch) {
        for (k, m) in items {
            match m {
                Some(m) => self.upload(k, m),
                None => self.remove(k),
            }
        }
    }
    /// Sections whose upload the target had to drop (no room); the view forgets them as resident and asks again with the next plan.
    fn take_failed(&mut self) -> Vec<SectionKey> {
        Vec::new()
    }
    /// LOD-SIDEBUF: sections whose mesh came with a light plane (merged by the plane's light) and found no plane slot; the target kept what it drew of them before. The view
    /// meshes them again with the light in the merge key and no plane.
    fn take_no_plane(&mut self) -> Vec<SectionKey> {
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
    /// L5: the zoom factor the plan's view cone was selected with (1: no cone; the budget may have cut it below the frame's).
    pub zoom_factor: f64,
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

/// The zoom cone without its direction: the factor and the width (the bits, so the comparison is exact and `Eq`).
fn zoom_class(z: Option<ZoomSel>) -> Option<(u64, u64)> {
    z.map(|z| (z.factor.to_bits(), z.half.to_bits()))
}

/// Whether the plan key changed enough to plan at once: any change of the numbers, of the zoom factor or the cone's width, or the cone appearing or going. A turn of the
/// head that only changes the cone's direction (2 degree steps) plans at most every [`REPLAN_DIRTY`] (the cone is widened by one step, so the screen's edge stays covered):
/// holding the zoom key and panning replanned and rebuilt the mesh queue every 2 degrees (lod-fix3 M5).
fn key_changed(old: &FullKey, new: &FullKey, since: Duration) -> bool {
    if old == new {
        return false;
    }
    old.0 != new.0 || zoom_class(old.1) != zoom_class(new.1) || since >= REPLAN_DIRTY
}

/// What a plan depends on (see [`ViewParams::plan_key`]).
type PlanKey = (i8, u64, u64, Option<(i64, i64)>);
/// The plan key and the view cone (L5) a plan was made for.
type FullKey = (PlanKey, Option<ZoomSel>);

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
    /// L5: the view cone asked for, and the leaves it added beyond the base selection.
    zoom: Option<ZoomSel>,
    zoomed: Vec<Node>,
}

struct MeshResult {
    key: SectionKey,
    /// PT22 KEEP: the checksum of the mesh itself (`lod_mesh_cache::mesh_sum`): the same mesh is not sent to the renderer twice, whatever made it again.
    version: u32,
    /// None: the section is gone from the store.
    mesh: Option<SectionMesh>,
    thread: String,
    /// Wall nanoseconds the job took (read, neighbours, mesh).
    ns: u64,
    /// The request sequence number of the job that made it (`LodView::request`; 0 from `mesh_job` itself): a result older than the latest request of its
    /// section is dropped, so a late result of an earlier job can never replace a newer one (the versions are content hashes, they have no order).
    seq: u64,
    /// PT22 KEEP: the version of everything the mesh was made from (the section's and its six neighbours' content, the options): see [`made_version`].
    made_from: u32,
    /// PT22 KEEP: the job found that the mesh resident for the section was made from exactly this input: no mesh was made, nothing is to be sent (`mesh` is None).
    unchanged: bool,
}

/// Counters for the debug line and the tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewStats {
    /// LOD-ATOMIC: batches handed to the target (a node's new / changed sections and their re-meshed neighbours); LOD-SIDEBUF: meshes asked again because the renderer had no plane slot.
    pub batches: u64,
    pub no_plane: u64,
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
    /// V2-2: wanted nodes that wait and are not `Hidden` (what the eye can see or is about to see: the "sharp in view" measure).
    pub waiting_view: usize,
    pub horizon: HorizonStats,
    /// Frame-thread nanoseconds spent in: applying plans, the horizon tick, the upload hand-over, the readiness check (the V2-2 measurements).
    pub prof: [u64; 4],
    /// L5: the leaves the applied plan's view cone added beyond the base selection (0 when not zoomed).
    pub zoomed_nodes: usize,
    /// LOD-KEEP-DETAIL: nodes that went from ready to not ready while still in the plan (each one pulls its parent square back to a coarser ancestor in the walk).
    pub ready_flips: u64,
    /// Mesh jobs dropped from the queue by a camera move / horizon sweep (the old throw-away; 0 with the queue kept) and jobs put in order again instead.
    pub queue_cancelled: u64,
    pub queue_reprio: u64,
    /// Gauges: the plan's leaves that are not ready (the walk draws a coarser ancestor there), and those the horizon does not call hidden.
    pub fallback_leaves: usize,
    pub fallback_view: usize,
    /// P19-6 (d): resident sections the renderer dropped again (an upload the arena could not take: the node stays unready and the walk draws its parent), and resident
    /// sections a mesh job answered with no mesh for (the section is gone from the store). Each one can open a hole under the hide rule (`too_coarse`: levels 1 and 2 never stand in).
    pub upload_failed: u64,
    pub mesh_gone: u64,
    /// V2-3: sections held resident out of the plan (gauge), the ones a plan took back without a new mesh, and the ones given up (budget, changed data, a full arena).
    pub retained: usize,
    pub revived: u64,
    pub retain_dropped: u64,
    /// PT22 KEEP: meshes read from the disk cache / made (a miss or another version), and the sections held back a moment until the data next to them landed (gauge and total).
    pub disk_hits: u64,
    pub disk_misses: u64,
    /// (of the misses: a record of the section was there for another version or option set)
    pub disk_stale: u64,
    pub deferred: usize,
    pub deferred_total: u64,
    /// Finished mesh jobs that changed nothing, by why: the content equals the resident mesh's, the section left the plan meanwhile, a later request / result of the
    /// section replaced it (PT22 KEEP: where the jobs without an upload go).
    pub res_same: u64,
    pub res_dropped: u64,
    pub res_replaced: u64,
    /// PT22 KEEP: jobs that found the resident mesh made from the very same input (the section's and its neighbours' versions and options): no read, no mesh, no send.
    pub res_unchanged: u64,
    /// PT22 KEEP: of the disk cache's stale lookups: the section's own content differed from the newest record / only a neighbour's did.
    pub disk_stale_own: u64,
    pub disk_stale_nb: u64,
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
    /// LOD keep-cache: sections whose data changed while a mesh job of them was queued or running (it may have read the old version): meshed again when that job's
    /// result arrives.
    redo: FxSet<SectionKey>,
    /// The sections the mesh jobs read lately.
    sections: Arc<SectionCache>,
    /// Resident sections whose data changed after their mesh was made.
    stale: FxSet<SectionKey>,
    versions: FxMap<SectionKey, u32>,
    /// PT22 KEEP: what the resident mesh of each section was made from (`MeshResult::made_from`); goes with `versions`.
    made: FxMap<SectionKey, u32>,
    /// The neighbours (bit per face) each changed key of the coming [`LodView::update`] can reach ([`LodView::note_reach`]); a key without an entry reaches all.
    reach: FxMap<SectionKey, u8>,
    wanted: Vec<(Node, Vec<SectionKey>)>,
    wanted_set: FxSet<Node>,
    /// The leaves of the plan (the nodes the selection draws when everything is there).
    leaves: FxSet<Node>,
    /// The leaves of the applied plan in the plan's order (LOD memory audit M10: the next plan is compared with it before anything is rebuilt).
    plan_leaves: Vec<Node>,
    /// LOD memory audit M9: finished meshes taken from the workers and not handed to the target yet (the latest result of a section wins); they go nearest
    /// first within the upload budget. A section stays in `queued` until its result leaves this map.
    pending_meshes: FxMap<SectionKey, MeshResult>,
    /// Whether the mesh workers are held back because `pending_meshes` is more than two updates' worth.
    meshes_paused: bool,
    /// The sequence number of the latest mesh request of each section (see `MeshResult::seq`); pruned to the queued and resident sections.
    mesh_seq: FxMap<SectionKey, u64>,
    seq_clock: u64,
    /// LOD memory audit M2: nodes of the plan whose region file the store's budget deleted and whose plan lists no section yet: they are not "ready and
    /// empty" (the coarser ancestor stays drawn) until a plan lists sections for them again.
    evicted_nodes: FxSet<Node>,
    /// The nodes the target was told are ready.
    ready_nodes: FxSet<Node>,
    /// LOD keep-cache: the nodes of the plan with every section resident and none stale (`ready_nodes` also holds sticky nodes: ready with some sections missing).
    full_nodes: FxSet<Node>,
    /// Nodes that lost a resident section for good: they are ready again only when all their sections are resident (no keeping of the old picture).
    ready_strict: FxSet<Node>,
    /// Index of each wanted node in `wanted`.
    node_index: FxMap<Node, usize>,
    epoch: u64,
    plan_in_flight: bool,
    last_plan: Option<(Instant, f64, f64, FullKey)>,
    /// The plan's numbers (distance, quality, cover size) changed since the last plan: the queued jobs are put in order again for the next one.
    requeue_pending: bool,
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
    /// V2-2: the horizon field's worker and classes, the eye and look direction (blocks, (dx, dz)) the queues are ordered by, the mesh workers allowed.
    horizon: HorizonCtl,
    eye: (f64, f64, f64),
    look: Option<(f64, f64)>,
    max_distance: f64,
    mesh_limit: usize,
    horizon_seed_gen: Option<u64>,
    prof: [u64; 4],
    /// Where the camera was when the mesh queue was last built from scratch, and the epoch it was built in.
    queue_cam: Option<(f64, f64)>,
    /// LOD-ORDER: the rings of the applied plan's nodes (the key of the seed asks, the mesh jobs and the uploads).
    rings: Rings,
    /// L5: the view cone the next plan refines ([`LodView::set_zoom`]), the one of the applied plan, and the applied plan's extra leaves.
    zoom: Option<ZoomSel>,
    plan_zoom: Option<ZoomSel>,
    cone: FxSet<Node>,
    /// V2-3 (D1): resident sections that left the plan under a leaf (a zoom ended, the camera moved): still on the renderer, not in `layers`, not drawn (their nodes
    /// are not ready); a plan that wants them again takes them back with no mesh job. Evicted oldest plan first, farthest first within one, over the budget.
    retained: FxMap<SectionKey, Held>,
    retained_bytes: usize,
    /// The quads of each resident section (what a retained one weighs).
    sizes: FxMap<SectionKey, u32>,
    /// Nodes whose data the server said changed since the last update: their retained sections are given up.
    retain_drop_nodes: FxSet<Node>,
    retain_drop_regions: Vec<RegionId>,
    /// Tests: the budget in place of [`retain_limits`].
    retain_override: Option<(usize, usize)>,
    /// LOD-ATOMIC: the mesh jobs of a node's new / changed sections and their neighbours (see [`LodView::form_group`]); their results are handed over together.
    groups: FxMap<u64, BatchGroup>,
    group_of: FxMap<SectionKey, u64>,
    group_clock: u64,
    /// PT22 KEEP: the mesh disk cache (`MC_LOD_MESH_CACHE=0`: none).
    mesh_disk: Option<Arc<MeshCache>>,
    /// The store budget the mesh cache's share was last made from, and when it was last compared (a live `lod_cache_mb` change moves the share within a second).
    mesh_total: u64,
    mesh_total_check: Option<Instant>,
    /// PT22 KEEP: wanted sections whose mesh waits until the nodes next to them have landed their data (when they were first held back); see [`LodView::neighbours_pending`].
    deferred: FxMap<SectionKey, Instant>,
    defer_check: Option<Instant>,
}

/// PT22 KEEP: a section waits at most this long for the neighbouring nodes' data (a node the server never answers must not hold it for good).
const DEFER_MAX: Duration = Duration::from_millis(2500);
/// How often the held-back sections are looked at again.
const DEFER_EVERY: Duration = Duration::from_millis(200);

/// LOD-ATOMIC: sections that are meshed because of one change and must reach the renderer in one step.
struct BatchGroup {
    members: Vec<SectionKey>,
    since: Instant,
}

/// LOD-ATOMIC: a group's finished meshes wait this long for the others (a mesh queue that long behind: the group is handed over as it is).
const GROUP_MAX_HOLD: Duration = Duration::from_secs(10);

impl LodView {
    pub fn new(store: StoreHandle) -> LodView {
        let store_for_disk = store.clone();
        LodView {
            store,
            plans: JobPool::new("lod-plan", 1),
            meshes: JobPool::new("lod-mesh", mesh_workers(std::thread::available_parallelism().map_or(2, |n| n.get()))),
            layers: Layers::default(),
            queued: FxSet::default(),
            redo: FxSet::default(),
            sections: Arc::new(SectionCache::default()),
            stale: FxSet::default(),
            versions: FxMap::default(),
            made: FxMap::default(),
            reach: FxMap::default(),
            wanted: Vec::new(),
            wanted_set: FxSet::default(),
            leaves: FxSet::default(),
            plan_leaves: Vec::new(),
            pending_meshes: FxMap::default(),
            mesh_seq: FxMap::default(),
            seq_clock: 0,
            meshes_paused: false,
            evicted_nodes: FxSet::default(),
            ready_nodes: FxSet::default(),
            full_nodes: FxSet::default(),
            ready_strict: FxSet::default(),
            node_index: FxMap::default(),
            epoch: 0,
            plan_in_flight: false,
            last_plan: None,
            requeue_pending: false,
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
            horizon: HorizonCtl::new(),
            eye: (0.0, 0.0, 0.0),
            look: None,
            max_distance: 0.0,
            mesh_limit: usize::MAX,
            horizon_seed_gen: None,
            prof: [0; 4],
            queue_cam: None,
            rings: Rings::default(),
            zoom: None,
            plan_zoom: None,
            cone: FxSet::default(),
            retained: FxMap::default(),
            retained_bytes: 0,
            sizes: FxMap::default(),
            retain_drop_nodes: FxSet::default(),
            retain_drop_regions: Vec::new(),
            retain_override: None,
            groups: FxMap::default(),
            group_of: FxMap::default(),
            group_clock: 0,
            mesh_disk: open_mesh_disk(&store_for_disk),
            mesh_total: store_for_disk.budget(),
            mesh_total_check: None,
            deferred: FxMap::default(),
            defer_check: None,
        }
    }

    /// V2-2 (T7): the seed whose heights give the horizon field (`gen` names it: the same one is not set twice); without it (a server-fed cache, a world the
    /// sampler cannot make) every node counts as seen.
    pub fn sync_horizon_seed(&mut self, gen: Option<u64>, seed: &Option<mc_core::lod_seed::SeedInfo>) {
        if self.horizon_seed_gen == gen {
            return;
        }
        self.horizon_seed_gen = gen;
        self.horizon.set_seed(if gen.is_some() && v22() && horizon_on() { seed.clone() } else { None });
    }

    /// V2-2: the eye (blocks, the height of the eye) and the yaw (degrees, vanilla's) the queues are ordered by.
    pub fn set_look(&mut self, eye: (f64, f64, f64), yaw_deg: f32) {
        self.eye = eye;
        let r = f64::from(yaw_deg).to_radians();
        self.look = Some((-r.sin(), r.cos()));
    }

    /// L5: the view cone the next plan refines (`zoom_for_plan`); a change plans again at once.
    pub fn set_zoom(&mut self, zoom: Option<ZoomSel>) {
        self.zoom = zoom;
    }

    /// V2-2: the player is under the ground (the refine goes on as if standing on the surface, with fewer workers: the game comes first).
    pub fn underground(&self) -> bool {
        self.horizon.underground()
    }

    /// V2-2 / LOD-ORDER: the seed source's queue order: `(ring, in view first, ancestors before leaves, the finest leaf first, distance)`. The ring is the plan's
    /// ([`Rings`]: the coarse base, then rings outward from the camera); inside a ring the horizon class (seen, about to be seen, hidden), the zoom cone and "behind the eye"
    /// reorder, then the chain ancestors the walk needs (coarsest first: they stand in while the leaves load), then the leaves finest level first, then the nearest.
    /// `center`: the player's chunk.
    pub fn order_seed_asks(&self, nodes: &mut [(u8, i32, i32)], center: (i32, i32)) {
        nodes.sort_by_cached_key(|&n| self.seed_key(n, false, center));
    }

    /// The sort key of a seed ask (see [`LodView::order_seed_asks`]); `populated`: the populated pass of a near node that was made as the quick land first, which
    /// sorts [`POPULATE_LAG`] rings further out (no ring waits for it).
    fn seed_key(&self, (level, x, z): (u8, i32, i32), populated: bool, c: (i32, i32)) -> (u16, Vis, bool, bool, (u8, i16), i64) {
        let node = Node { level, x, z };
        let (cx, cz) = ((((x as i64) * 32 + 16) << level) >> 4, (((z as i64) * 32 + 16) << level) >> 4);
        let (dx, dz) = (cx - i64::from(c.0), cz - i64::from(c.1));
        let on = v22();
        let class = if on { self.horizon.class(node) } else { Vis::Seen };
        let behind = on && self.behind(((cx << 4) as f64, (cz << 4) as f64));
        // (L5: the zoomed view cone's nodes first within a class; no cone, no change)
        let off_cone = !self.cone.contains(&node);
        let ring = if on { self.rings.ring_of(node) + if populated { POPULATE_LAG } else { 0 } } else { 0 };
        let lvl = if !on {
            (0, -i16::from(level))
        } else if self.leaves.contains(&node) {
            (1, i16::from(level))
        } else {
            (0, -i16::from(level))
        };
        (ring, class, off_cone, behind, lvl, dx * dx + dz * dz)
    }

    /// LOD-ORDER: what the seed source is told to make, in order: the unanswered nodes of the plan (and the ones the server said changed), ordered
    /// ([`LodView::order_seed_asks`]), without the rings that are not released yet (a ring starts when the one before is 95 % seeded; when that leaves nothing the next ring
    /// is released: nothing stalls on a node that cannot be made), at most `max`. `quick_done`: the near nodes (level 0 and 1) that were made as the quick land already
    /// (`None`: the source makes one version of them): each ask carries `true` when the quick land is what is to be made. The populated pass of a quick-done node
    /// sorts [`POPULATE_LAG`] rings out.
    pub fn seed_asks(&self, center: (i32, i32), max: usize, quick_done: Option<&HashSet<(u8, i32, i32)>>) -> Vec<((u8, i32, i32), bool)> {
        let mut keyed: Vec<_> = self
            .asks(&|_| false, usize::MAX)
            .into_iter()
            .map(|(n, _)| {
                let t = (n.level, n.x, n.z);
                let quick = quick_done.is_some_and(|q| n.level <= 1 && !q.contains(&t));
                let populated = quick_done.is_some() && n.level <= 1 && !quick;
                (self.seed_key(t, populated, center), t, quick)
            })
            .collect();
        keyed.sort_by_key(|k| k.0);
        if v22() && !keyed.is_empty() {
            let released = self.rings.released(|n| self.ready_nodes.contains(&n) || (self.answered.contains(&n) && !self.stale_nodes.contains(&n)));
            let ring_of = |t: (u8, i32, i32)| self.rings.ring_of(Node { level: t.0, x: t.1, z: t.2 });
            let nearest = keyed.iter().map(|k| ring_of(k.1)).min().unwrap_or(0);
            let limit = released.max(nearest);
            keyed.retain(|k| ring_of(k.1) <= limit);
        }
        keyed.truncate(max);
        keyed.into_iter().map(|k| (k.1, k.2)).collect()
    }

    /// LOD-ORDER: per ring (the base first), the nodes seeded (ready, or answered and not stale) and the nodes of the ring (the bench's fill times, the tests).
    pub fn ring_fill(&self) -> Vec<(usize, usize)> {
        let mut out = vec![(0usize, 0usize); self.rings.count()];
        for (n, _) in &self.wanted {
            let k = self.rings.ring_of(*n) as usize;
            out[k].1 += 1;
            if self.ready_nodes.contains(n) || (self.answered.contains(n) && !self.stale_nodes.contains(n)) {
                out[k].0 += 1;
            }
        }
        out
    }

    /// Whether a block position is clearly behind the look direction (over 100 degrees away from it).
    fn behind(&self, at: (f64, f64)) -> bool {
        let Some(l) = self.look else { return false };
        let (dx, dz) = (at.0 - self.eye.0, at.1 - self.eye.2);
        let len = dx.hypot(dz);
        len > 96.0 && (dx * l.0 + dz * l.1) / len < -0.17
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
            // (M2: the server answered the re-ask of an evicted node: its sections, if it has any, are in the cache and the next plan lists them; a node it
            // has nothing for is empty for good and must not stay "not ready" for ever, as a hole in the coarse fallback)
            self.evicted_nodes.remove(&n);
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
        if !self.retained.is_empty() {
            self.retain_drop_nodes.insert(n);
        }
    }

    /// V2-5b: the resident sections of the smoothed levels are meshed again (the Smooth Lighting option changed what their merge key is); what is drawn stays until
    /// the new meshes are there.
    pub fn remesh_near(&mut self, cam: (f64, f64)) {
        let keys: Vec<SectionKey> = self.layers.sections().filter(|k| k.level() <= SMOOTH_LIGHT_MAX_LEVEL).collect();
        if !keys.is_empty() {
            self.dirty = true;
        }
        for k in keys {
            self.request_changed(k, cam);
        }
    }

    /// V2-7: every answered node of `max_level` or finer is asked again (the near seed land changed its making: `lod_seed_populate`); what is drawn stays until
    /// the new sections arrive (the stale rule of [`LodView::node_stale`]).
    pub fn restale_up_to(&mut self, max_level: u8) {
        let nodes: Vec<Node> = self.answered.iter().copied().filter(|n| n.level <= max_level).collect();
        if !nodes.is_empty() {
            self.stale_nodes.extend(nodes);
            self.dirty = true;
        }
        // (what is held out of the plan is of the old making too)
        let held: Vec<Node> = self.retained.keys().copied().filter(|k| k.level() <= max_level).map(Node::of_key).collect();
        self.retain_drop_nodes.extend(held);
    }

    /// LOD memory audit M2: the store's budget deleted these region files (`LodStore::take_evicted_view`): the nodes of the plan and the answered nodes whose
    /// sections lived in them are asked for again (their answer, landing and held version are forgotten) and, while a plan lists no section for them, are not
    /// ready (before: "ready but empty", a hole in the coarse fallback that nothing ever filled). What is resident of them stays drawn (the sticky rule).
    pub fn note_evicted(&mut self, regions: &[RegionId], dim: i8) {
        if regions.is_empty() {
            return;
        }
        if !self.retained.is_empty() {
            self.retain_drop_regions.extend(regions.iter().copied());
        }
        let set: FxSet<RegionId> = regions.iter().copied().collect();
        let hit = |n: &Node| set.contains(&SectionKey::new(dim, n.level, n.x, 0, n.z).region());
        let mut nodes: Vec<Node> = self.wanted.iter().map(|(n, _)| *n).filter(|n| hit(n)).collect();
        nodes.extend(self.answered.iter().copied().filter(|n| hit(n)));
        for n in nodes {
            self.answered.remove(&n);
            self.landed.remove(&n);
            self.stale_nodes.remove(&n);
            self.have.remove(&n);
            self.evicted_nodes.insert(n);
            self.touched.insert(n);
        }
        self.dirty = true;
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
        let waits = |keys: &Vec<SectionKey>| !keys.iter().all(|k| self.layers.contains(*k));
        let waiting = self.wanted.iter().filter(|(_, keys)| waits(keys)).count();
        let waiting_view = self.wanted.iter().filter(|(n, keys)| waits(keys) && self.horizon.class(*n) != Vis::Hidden).count();
        let fallback_leaves = self.leaves.iter().filter(|n| !self.ready_nodes.contains(n)).count();
        let fallback_view = self.leaves.iter().filter(|n| !self.ready_nodes.contains(n) && self.horizon.class(**n) != Vis::Hidden).count();
        let dk = self.mesh_disk.as_ref().map(|d| d.stats()).unwrap_or_default();
        ViewStats { resident: self.layers.len(), queued: self.queued.len(), wanted_nodes: self.wanted.len(), waiting_nodes: waiting, waiting_view, horizon: self.horizon.stats(), prof: self.prof, zoomed_nodes: self.cone.len(), fallback_leaves, fallback_view, retained: self.retained.len(), deferred: self.deferred.len(), disk_hits: dk.hits, disk_misses: dk.misses + dk.stale, disk_stale: dk.stale, disk_stale_own: dk.stale_own, disk_stale_nb: dk.stale_nb, ..self.stats }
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
                // (LOD keep-cache: the leaf must be complete, not just sticky: a real chunk ingested over seed land can add sections the old picture lacks)
                return has_data && self.full_nodes.contains(&node) && (level..=top).all(|l| self.ready_nodes.contains(&Node { level: l, x: cx >> (1 + l), z: cz >> (1 + l) }));
            }
        }
        false
    }

    /// CLI-CPU-SMALL: [`LodView::column_ready`] for every column of `window` (x0, x1, z0, z1, inclusive), row by row (z major), from one walk of the plan's
    /// leaves instead of a walk up the levels per column. A column takes the answer of the finest leaf over it, as `column_ready` does (leaves are a cover,
    /// but the coarse-first painting keeps the finest winning if two overlap).
    pub fn ready_columns(&self, window: (i32, i32, i32, i32)) -> Vec<bool> {
        let (x0, x1, z0, z1) = window;
        let (w, h) = (x1 as i64 - x0 as i64 + 1, z1 as i64 - z0 as i64 + 1);
        if w <= 0 || h <= 0 {
            return Vec::new();
        }
        let top = mc_lod::DEFAULT_TOP_LEVEL.min(mc_lod::MAX_LEVEL);
        let mut grid = vec![false; (w * h) as usize];
        let mut over: Vec<(Node, (i64, i64, i64, i64))> = Vec::new();
        for n in self.leaves.iter().filter(|n| n.level <= top) {
            let shift = 1 + n.level as u32;
            let (lx0, lz0) = ((n.x as i64) << shift, (n.z as i64) << shift);
            let (lx1, lz1) = (lx0 + (1i64 << shift) - 1, lz0 + (1i64 << shift) - 1);
            let (cx0, cx1, cz0, cz1) = (lx0.max(x0 as i64), lx1.min(x1 as i64), lz0.max(z0 as i64), lz1.min(z1 as i64));
            if cx0 <= cx1 && cz0 <= cz1 {
                over.push((*n, (cx0, cx1, cz0, cz1)));
            }
        }
        // (coarse first: a finer leaf over the same columns overwrites)
        over.sort_unstable_by_key(|(n, _)| std::cmp::Reverse(n.level));
        for (n, (cx0, cx1, cz0, cz1)) in over {
            let has_data = self.node_index.get(&n).is_some_and(|&i| !self.wanted[i].1.is_empty());
            let ready = has_data && self.full_nodes.contains(&n) && (n.level..=top).all(|l| self.ready_nodes.contains(&Node { level: l, x: n.x >> (l - n.level), z: n.z >> (l - n.level) }));
            for cz in cz0..=cz1 {
                let row = ((cz - z0 as i64) * w - x0 as i64) as isize;
                for cx in cx0..=cx1 {
                    grid[(row + cx as isize) as usize] = ready;
                }
            }
        }
        grid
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
        let all: Vec<SectionKey> = self.layers.sections().chain(self.retained.keys().copied()).collect();
        for k in all {
            target.remove(k);
        }
        self.retained.clear();
        self.retained_bytes = 0;
        self.sizes.clear();
        self.retain_drop_nodes.clear();
        self.retain_drop_regions.clear();
        for n in std::mem::take(&mut self.ready_nodes) {
            target.ready(n, false);
        }
        self.ready_strict.clear();
        self.full_nodes.clear();
        self.redo.clear();
        self.leaves.clear();
        self.layers = Layers::default();
        self.meshes.cancel_queued();
        self.plans.cancel_queued();
        self.queued.clear();
        self.pending_meshes.clear();
        self.groups.clear();
        self.group_of.clear();
        clear_no_plane();
        self.mesh_seq.clear();
        self.evicted_nodes.clear();
        self.plan_leaves.clear();
        if std::mem::take(&mut self.meshes_paused) {
            self.meshes.set_paused(false);
        }
        self.stale.clear();
        self.versions.clear();
        self.made.clear();
        self.wanted.clear();
        self.wanted_set.clear();
        self.node_index.clear();
        self.touched.clear();
        self.epoch += 1;
        self.plan_in_flight = false;
        self.last_plan = None;
        self.dirty = true;
        self.horizon.reset();
        self.queue_cam = None;
        self.rings = Rings::default();
        self.plan_zoom = None;
        self.cone.clear();
    }

    fn priority(key: SectionKey, cam: (f64, f64)) -> u64 {
        let s = key.block_size() as f64;
        let o = key.origin();
        let (dx, dz) = (o[0] as f64 + s * 0.5 - cam.0, o[2] as f64 + s * 0.5 - cam.1);
        dx.hypot(dz) as u64
    }

    /// The queue priority of a section's mesh job (lower first).
    fn prio_of(&self, key: SectionKey, cam: (f64, f64)) -> u64 {
        // (the ancestors first, coarsest first: they are what the walk falls back to while the finer nodes load; then the leaves, nearest first)
        let node = Node::of_key(key);
        // (L5: the zoomed view cone's extra nodes go before the other leaves, nearest first in bins of 256 blocks; they are in front of the eye)
        let cone = self.cone.contains(&node);
        let mut prio = if cone {
            CONE_PRIO + (Self::priority(key, cam) >> 8).min(7)
        } else if self.leaves.contains(&node) || !self.wanted_set.contains(&node) {
            16 + Self::priority(key, cam)
        } else if loadin_order() {
            // (load-in: an ancestor is only what the walk needs for the leaves under it (the chain that splits down to them, and the stand-in one level up): it is
            // queued with them, by its nearest point, 16 blocks ahead per level of coarseness and ahead of a leaf at the same distance. Before, every ancestor of the whole plan went first, a fifth of the
            // work, and the near leaves waited for the far chains)
            let near = node.distance(cam.0, cam.1) as u64;
            15 + near.saturating_sub(16 * key.level() as u64)
        } else {
            (mc_lod::DEFAULT_TOP_LEVEL - key.level().min(mc_lod::DEFAULT_TOP_LEVEL)) as u64
        };
        if v22() {
            // (V2-2: what the eye can see goes first, what it is about to see next, hidden land when nothing else waits; in front of the eye before behind it)
            let o = key.origin();
            let s = key.block_size() as f64 * 0.5;
            if !cone && self.behind((o[0] as f64 + s, o[2] as f64 + s)) {
                prio += 1 << 12;
            }
            prio += match self.horizon.class(node) {
                Vis::Seen => 0,
                Vis::Near => 1 << 20,
                Vis::Hidden => 1 << 40,
            };
            // (LOD-ORDER: the ring above all of it: the horizon class and "behind" only reorder inside a ring)
            if !cone {
                prio += u64::from(self.rings.ring_of(node)) << 44;
            }
        }
        // (LOD-KEEP-DETAIL: a new section under a node that is ready only refines a picture that is drawn already: the nodes that draw nothing yet go first)
        if keep_detail() && self.ready_nodes.contains(&node) && !self.layers.contains(key) {
            prio += 1 << 14;
        }
        prio
    }

    /// [`LodView::request`] for a section whose data changed: a job of it that is queued or running may have read the old version, so the section is meshed
    /// again when that job's result is in (LOD keep-cache; without it the old picture stayed for the session).
    fn request_changed(&mut self, key: SectionKey, cam: (f64, f64)) {
        if self.queued.contains(&key) {
            self.redo.insert(key);
        } else {
            self.request(key, cam);
        }
    }

    fn request(&mut self, key: SectionKey, cam: (f64, f64)) {
        self.request_held(key, cam, true);
    }

    /// `use_held`: the job may answer "unchanged" when the resident mesh was made from the very same input (a neighbour landed that this mesh had seen already). False for
    /// the repeat of a job whose result is about to replace the resident mesh: the picture it compares with is not the one that will be there.
    fn request_held(&mut self, key: SectionKey, cam: (f64, f64), use_held: bool) {
        if !self.queued.insert(key) {
            return;
        }
        let held = if use_held && self.layers.contains(key) { self.made.get(&key).copied() } else { None };
        let prio = self.prio_of(key, cam);
        self.stats.mesh_jobs += 1;
        let (store, cache, disk) = (self.store.clone(), self.sections.clone(), self.mesh_disk.clone());
        self.seq_clock += 1;
        let seq = self.seq_clock;
        self.mesh_seq.insert(key, seq);
        self.meshes.submit_tagged(prio, key.raw(), move || MeshResult { seq, ..mesh_job_full(&store, &cache, disk.as_deref(), held, key, plane_wanted(key)) });
    }

    /// LOD-KEEP-DETAIL: puts the queued mesh jobs in order for the camera's new place without dropping them (only the jobs of sections that are neither in the plan
    /// nor resident go: their result would be thrown away anyway).
    fn reprioritize_queue(&mut self, cam: (f64, f64)) {
        // (LOD memory audit M10: the priorities are worked out here from a snapshot of the queued tags, outside the pool's lock; the pool only looks them up
        // while it puts the heap in order again, so the workers are not held for `prio_of` of the whole queue)
        let tags = self.meshes.queued_tags();
        let mut new: FxMap<u64, Option<u64>> = FxMap::default();
        new.reserve(tags.len());
        let mut gone: Vec<SectionKey> = Vec::new();
        for tag in tags {
            let key = SectionKey::from_raw(tag);
            if !self.wanted_set.contains(&Node::of_key(key)) && !self.layers.contains(key) {
                gone.push(key);
                new.insert(tag, None);
            } else {
                new.insert(tag, Some(self.prio_of(key, cam)));
            }
        }
        let (kept, _) = self.meshes.apply_priorities(&new);
        for k in gone {
            self.queued.remove(&k);
            self.redo.remove(&k);
        }
        self.stats.queue_reprio += kept as u64;
    }

    /// The neighbours each key of the next [`LodView::update`]'s `changed` can reach (`LodIngest::take_changed_reach`): a change deep inside a section leaves its
    /// neighbours' meshes as they are, so they are not meshed again. Keys without a note (and the tests' plain lists) reach every neighbour.
    pub fn note_reach(&mut self, notes: &[(SectionKey, u8)]) {
        for &(k, faces) in notes {
            *self.reach.entry(k).or_insert(0) |= faces;
        }
    }

    /// One tick of work. `cam` is the camera's block x and z; `changed` the cache's notes (`LodIngest::take_changed`).
    pub fn update(&mut self, now: Instant, cam: (f64, f64), p: &ViewParams, changed: &[SectionKey], target: &mut dyn LodTarget) {
        self.max_distance = p.max_distance;
        if let Some(d) = &self.mesh_disk {
            if self.mesh_total_check.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(1)) {
                self.mesh_total_check = Some(now);
                follow_store_budget(&self.store, d, &mut self.mesh_total);
            }
        }
        // 0. LOD memory audit M2: region files the store's budget deleted (a tiny lock; never waits on store I/O)
        let evicted = self.store.take_evicted_view();
        if !evicted.is_empty() {
            self.note_evicted(&evicted, p.dim);
        }
        // 0b. V2-3: what is held out of the plan is given up when its data (or a neighbour's) changed, the server said so, or its region file went
        if !self.retained.is_empty() {
            self.drop_retained_changed(changed, p.dim, target);
        }
        // 1. changed sections: a resident one is meshed again (and its resident neighbours, whose boundary faces may differ); LOD-ATOMIC: a new section of a wanted node
        // is meshed at once too (before it waited for the next plan, and its neighbours, meshed against it, drew a hole where it was), and what one node's changes make is
        // handed to the renderer together
        set_plane_zone(p.cover, cam);
        let mut by_node: FxMap<Node, Vec<SectionKey>> = FxMap::default();
        for &k in changed {
            if k.dim() != p.dim {
                continue;
            }
            self.dirty = true;
            let faces = self.reach.get(&k).copied().unwrap_or(mc_lod::mesh::ALL_FACES);
            let node = Node::of_key(k);
            let members = if self.layers.contains(k) {
                self.stale.insert(k);
                self.touched.insert(node);
                self.request_with_neighbors(k, cam, true, faces)
            } else {
                // (a new section: its resident neighbours drew their boundary walls against "open"; they are meshed again with it present; a job of it that
                // started before this change is repeated when it is done)
                if self.queued.contains(&k) {
                    self.redo.insert(k);
                }
                let wanted = self.wanted_set.contains(&node);
                self.request_with_neighbors(k, cam, wanted, faces)
            };
            by_node.entry(node).or_default().extend(members);
        }
        for (_, mut members) in by_node {
            members.sort_by_key(|k| k.raw());
            members.dedup();
            self.form_group(members);
        }
        self.reach.clear();
        // 2. a plan when the camera moved, the numbers changed, or new data may be there
        let key = (p.plan_key(), self.zoom);
        if self.last_plan.as_ref().is_some_and(|(_, _, _, k)| k.0 != key.0) {
            self.requeue_pending = true;
        }
        let due = match &self.last_plan {
            None => true,
            Some((at, x, z, k)) => {
                (cam.0 - x).hypot(cam.1 - z) >= REPLAN_BLOCKS
                    || key_changed(k, &key, now.duration_since(*at))
                    || (self.dirty && now.duration_since(*at) >= if v22() { REPLAN_DIRTY } else { LEGACY_REPLAN_DIRTY })
            }
        };
        if due && !self.plan_in_flight {
            self.plan_in_flight = true;
            self.dirty = false;
            self.last_plan = Some((now, cam.0, cam.1, key));
            self.stats.plans += 1;
            let (store, epoch, dim, seq) = (self.store.clone(), self.epoch, p.dim, self.land_seq);
            let sp = SelectParams { zoom: self.zoom, ..SelectParams::new(cam.0, cam.1, p.cover, p.max_distance, p.quality_px) };
            let quality = p.quality_px;
            self.plans.submit(0, move || plan_job(&store, epoch, dim, &sp, quality, seq));
        }
        // 3. a finished plan
        while let Some(r) = self.plans.poll() {
            self.plan_in_flight = false;
            if r.epoch == self.epoch {
                let t = Instant::now();
                self.apply_plan(r, cam, target);
                self.prof[0] += t.elapsed().as_nanos() as u64;
            }
        }
        self.release_deferred(now, cam);
        // 3b. V2-2: the horizon (what the eye sees), and the worker budget while underground
        if v22() {
            let t = Instant::now();
            self.horizon_tick(now, cam);
            self.prof[1] += t.elapsed().as_nanos() as u64;
        }
        // 4. finished meshes: all of them are taken from the workers into `pending_meshes` (LOD memory audit M9: the latest result of a section wins, results
        // nobody wants any more are dropped at once), and handed to the target nearest first within the budget (V2-2: a count, bytes and a time; before: 6 meshes and 1 MiB)
        for r in self.meshes.poll_many(usize::MAX) {
            self.stats.mesh_ns += r.ns;
            if !self.mesh_threads.contains(&r.thread) {
                self.mesh_threads.insert(r.thread.clone());
            }
            // (a result of an earlier job than the latest request of its section: a job of before a cancel that ran on; never replaces what a later job made)
            if self.mesh_seq.get(&r.key).is_some_and(|&latest| r.seq != 0 && r.seq < latest) {
                self.stats.res_dropped += 1;
                continue;
            }
            if !(self.wanted_set.contains(&Node::of_key(r.key)) || self.layers.contains(r.key)) {
                self.mesh_seq.remove(&r.key);
                self.queued.remove(&r.key);
                self.redo.remove(&r.key);
                self.stats.res_dropped += 1;
                continue;
            }
            // (a result of a section that waits already is replaced: the later one was made from the later data. Versions are content hashes, no order)
            if self.pending_meshes.insert(r.key, r).is_some() {
                self.stats.res_replaced += 1;
            }
        }
        if self.mesh_seq.len() > 2 * (self.layers.len() + self.queued.len()) + 1024 {
            let (layers, queued) = (&self.layers, &self.queued);
            self.mesh_seq.retain(|k, _| queued.contains(k) || layers.contains(*k));
        }
        let (max_uploads, max_bytes) = if v22() { (MAX_UPLOADS, MAX_UPLOAD_BYTES) } else { (LEGACY_MAX_UPLOADS, LEGACY_MAX_UPLOAD_BYTES) };
        let spent = Instant::now();
        let mut bytes = 0usize;
        let mut taken = 0usize;
        if !self.pending_meshes.is_empty() {
            let mut order: std::collections::BinaryHeap<std::cmp::Reverse<(u64, u64)>> =
                self.pending_meshes.keys().map(|&k| std::cmp::Reverse((self.prio_of(k, cam), k.raw()))).collect();
            while taken < max_uploads && bytes < max_bytes && (taken == 0 || !v22() || spent.elapsed() < UPLOAD_TIME) {
                let Some(std::cmp::Reverse((_, raw))) = order.pop() else { break };
                let key = SectionKey::from_raw(raw);
                if !self.pending_meshes.contains_key(&key) {
                    continue;
                }
                if let Some(gid) = self.group_of.get(&key).copied() {
                    if self.groups.contains_key(&gid) {
                        // (LOD-ATOMIC: a mesh of a group waits for the others; when all are in, the whole group goes in one batch, whatever the budget)
                        if self.group_waits(gid, key) {
                            continue;
                        }
                        let members: Vec<SectionKey> = self.groups[&gid].members.iter().copied().filter(|m| self.group_of.get(m) == Some(&gid) && self.pending_meshes.contains_key(m)).collect();
                        let mut batch = Some(Vec::new());
                        for m in members {
                            self.group_of.remove(&m);
                            let Some(r) = self.pending_meshes.remove(&m) else { continue };
                            let (t, b) = self.hand_over(r, cam, target, &mut batch);
                            taken += t;
                            bytes += b;
                        }
                        self.groups.remove(&gid);
                        if let Some(b) = batch.filter(|b| !b.is_empty()) {
                            self.stats.batches += 1;
                            target.upload_batch(b);
                        }
                        continue;
                    }
                    self.group_of.remove(&key);
                }
                let Some(r) = self.pending_meshes.remove(&key) else { continue };
                let (t, b) = self.hand_over(r, cam, target, &mut None);
                taken += t;
                bytes += b;
            }
        }
        if !self.group_of.is_empty() {
            let groups = &mut self.groups;
            groups.retain(|_, g| g.since.elapsed() < 3 * GROUP_MAX_HOLD);
            let groups = &self.groups;
            self.group_of.retain(|_, g| groups.contains_key(g));
        }
        // (M9: more than two updates' worth waiting: the workers take no new job until the hand-over has caught up; a running job still delivers)
        // (LOD-ATOMIC: the results held for their group do not count: the jobs they wait for must not be paused by them)
        let (mut waiting, mut waiting_bytes) = (0usize, 0usize);
        for (k, r) in &self.pending_meshes {
            if self.group_of.get(k).is_some_and(|g| self.group_waits(*g, *k)) {
                continue;
            }
            waiting += 1;
            waiting_bytes += r.mesh.as_ref().map_or(0, |m| m.quads() * 8);
        }
        let hold = waiting > 2 * max_uploads || waiting_bytes > 2 * max_bytes;
        if hold != self.meshes_paused {
            self.meshes_paused = hold;
            self.meshes.set_paused(hold);
        }
        // 4b. uploads the target had to drop are not resident: the node stays unready (the walk draws the coarser parent) and the next plan asks again
        let failed = target.take_failed();
        if !failed.is_empty() && !self.retained.is_empty() {
            // (V2-3: the renderer is full: what is only held goes first, so the plan's own sections find room at the next ask)
            self.stats.retain_dropped += self.retained.len() as u64;
            self.drop_retained_where(target, |_| true);
        }
        // (LOD-SIDEBUF: a mesh merged by the plane's light found no plane slot: meshed again with the light in the key and no plane; what the renderer drew of it stays)
        for k in target.take_no_plane() {
            note_no_plane(k);
            self.stats.no_plane += 1;
            self.versions.remove(&k);
            self.made.remove(&k);
            if self.layers.contains(k) || self.wanted_set.contains(&Node::of_key(k)) {
                self.request_changed(k, cam);
            }
        }
        for k in failed {
            if self.layers.contains(k) {
                self.stats.upload_failed += 1;
                target.remove(k);
                self.layers.remove(k);
                self.versions.remove(&k);
                self.made.remove(&k);
                self.sizes.remove(&k);
                self.ready_strict.insert(Node::of_key(k));
                if flips_log() {
                    eprintln!("[lod-strict] upload failed {k:?}");
                }
                self.touched.insert(Node::of_key(k));
                self.dirty = true;
            }
        }
        self.prof[2] += spent.elapsed().as_nanos() as u64;
        // 5. nodes whose sections are all resident are ready for the GPU walk
        if self.check_all || !self.touched.is_empty() {
            let t = Instant::now();
            self.update_ready(target);
            self.prof[3] += t.elapsed().as_nanos() as u64;
        }
    }

    /// `faces`: the neighbours (bit per face, the order of `NEIGHBORS`) the change can reach; the others keep their meshes. Returns the sections asked for.
    fn request_with_neighbors(&mut self, k: SectionKey, cam: (f64, f64), itself: bool, faces: u8) -> Vec<SectionKey> {
        let mut asked = Vec::new();
        if itself {
            self.request_changed(k, cam);
            asked.push(k);
        }
        for (i, d) in NEIGHBORS.into_iter().enumerate() {
            if faces >> i & 1 == 0 {
                continue;
            }
            let (x, y, z) = (k.x() + d.0, k.y() + d.1, k.z() + d.2);
            if !(-256..256).contains(&y) {
                continue;
            }
            let n = SectionKey::new(k.dim(), k.level(), x, y, z);
            if self.layers.contains(n) {
                self.stale.insert(n);
                self.touched.insert(Node::of_key(n));
                self.request_changed(n, cam);
                asked.push(n);
            }
        }
        asked
    }

    /// LOD-ATOMIC: the sections `members` are meshed because of one change; their finished meshes are handed to the target in one [`LodTarget::upload_batch`] once all
    /// are done (or [`GROUP_MAX_HOLD`] passed). What is drawn of them stays until then (the old entry is only replaced by the batch).
    fn form_group(&mut self, members: Vec<SectionKey>) {
        if members.len() < 2 {
            return;
        }
        self.group_clock += 1;
        let id = self.group_clock;
        for m in &members {
            self.group_of.insert(*m, id);
        }
        self.groups.insert(id, BatchGroup { members, since: Instant::now() });
    }

    /// Whether the finished mesh of `key` waits for another member of its group whose job has not finished.
    fn group_waits(&self, gid: u64, key: SectionKey) -> bool {
        let Some(g) = self.groups.get(&gid) else { return false };
        g.since.elapsed() < GROUP_MAX_HOLD
            && g.members.iter().any(|m| *m != key && self.group_of.get(m) == Some(&gid) && self.queued.contains(m) && !self.pending_meshes.contains_key(m))
    }

    /// Hands one finished mesh to the target (or into `batch`); returns (hand-overs, bytes) spent of the update's budget.
    fn hand_over(&mut self, r: MeshResult, cam: (f64, f64), target: &mut dyn LodTarget, batch: &mut Option<MeshBatch>) -> (usize, usize) {
        self.queued.remove(&r.key);
        let relevant = self.wanted_set.contains(&Node::of_key(r.key)) || self.layers.contains(r.key);
        // (the data changed while this job ran: it is meshed again; this result is still used, it is the best picture until the new one is there)
        if self.redo.remove(&r.key) && relevant {
            self.request_held(r.key, cam, false);
        }
        if !relevant {
            self.stats.res_dropped += 1;
            return (0, 0);
        }
        if r.unchanged {
            // (PT22 KEEP: the resident mesh was made from this very input)
            self.stale.remove(&r.key);
            if self.layers.contains(r.key) && self.made.get(&r.key) == Some(&r.made_from) {
                self.touched.insert(Node::of_key(r.key));
                self.stats.res_unchanged += 1;
                return (0, 0);
            }
            // (it was dropped meanwhile: meshed again, for real)
            self.request_held(r.key, cam, false);
            return (0, 0);
        }
        let (mut taken, mut bytes) = (0, 0);
        match r.mesh {
            Some(m) => {
                self.stale.remove(&r.key);
                self.made.insert(r.key, r.made_from);
                if self.layers.contains(r.key) && self.versions.get(&r.key) == Some(&r.version) {
                    self.touched.insert(Node::of_key(r.key));
                    self.stats.res_same += 1;
                    return (0, 0); // (the same content: nothing to send, and nothing spent of the byte budget: M7)
                }
                bytes += m.quads() * 8;
                self.versions.insert(r.key, r.version);
                self.sizes.insert(r.key, m.quads() as u32);
                taken += 1; // (only real hand-overs spend the budget, not stale or repeated results)
                if m.is_empty() {
                    match batch {
                        Some(b) => b.push((r.key, None)),
                        None => target.remove(r.key),
                    }
                } else {
                    match batch {
                        Some(b) => b.push((r.key, Some(Arc::new(m)))),
                        None => target.upload(r.key, Arc::new(m)),
                    }
                    self.stats.uploads += 1;
                }
                self.layers.add(r.key);
            }
            None => {
                if self.layers.contains(r.key) {
                    // (PT22 L4: the section is empty now: it stops drawing but keeps its key resident-empty, as an empty mesh does, so the node stays ready while its
                    // plan lists the key; a strict mark made the node unready, its parent stood in and the children crossfaded back. A plan that does not list the key
                    // any more removes it with the rest of the unwanted)
                    taken += 1;
                    self.stats.mesh_gone += 1;
                    match batch {
                        Some(b) => b.push((r.key, None)),
                        None => target.remove(r.key),
                    }
                    self.versions.remove(&r.key);
                    self.made.remove(&r.key);
                    self.sizes.remove(&r.key);
                    if flips_log() {
                        let n = Node::of_key(r.key);
                        eprintln!("[lod-empty] mesh gone L{} ({}, {}) key {:?} kept", n.level, n.x, n.z, r.key);
                    }
                }
            }
        }
        self.touched.insert(Node::of_key(r.key));
        (taken, bytes)
    }

    fn apply_plan(&mut self, r: PlanResult, cam: (f64, f64), target: &mut dyn LodTarget) {
        // (V2-2: the queue is put in order again from scratch only when the camera moved: its priorities are distances. A plan that only lists new data
        // adds the sections that are not queued yet: resubmitting thousands of jobs a plan was most of the frame thread's time)
        let moved = self.queue_cam.is_none_or(|c| (cam.0 - c.0).hypot(cam.1 - c.1) >= REPLAN_BLOCKS * 0.5);
        // (L5: a new view cone also rebuilds it: the old cone's jobs would hold the workers, and the new cone's priorities are its own)
        // (the cone's factor or width, not its direction: a head turn of 2 degrees changes the nodes the cone lists, and `request_missing` below queues the new ones; the whole
        // queue is not cancelled and put in order again for it: lod-fix3 M5)
        let cone_changed = zoom_class(self.plan_zoom) != zoom_class(r.zoom);
        self.plan_zoom = r.zoom;
        self.cone = r.zoomed.iter().copied().collect();
        let requeue = moved || cone_changed || std::mem::take(&mut self.requeue_pending) || !v22();
        if requeue {
            if !keep_detail() {
                self.stats.queue_cancelled += self.meshes.cancel_queued() as u64;
                self.queued.clear();
            }
            self.queue_cam = Some(cam);
        }
        // (the nodes answered before this plan started are in its key lists now; their readiness may change, so they are checked)
        let mut landed_in_plan: Vec<Node> = Vec::new();
        self.landed.retain(|n, s| {
            if *s > r.seq {
                true
            } else {
                landed_in_plan.push(*n);
                false
            }
        });
        self.touched.extend(landed_in_plan);
        self.have = r.nodes.iter().zip(r.have.iter()).map(|((n, _), v)| (*n, *v)).collect();
        // (LOD memory audit M10: a plan is compared with the applied one before anything is rebuilt. The sets and indexes are rebuilt only when the node list
        // changed, only the nodes whose key list is new or changed are checked for readiness again (before: every node of the plan, every plan), and the leaves are
        // rebuilt only when they changed)
        let same_nodes = self.wanted == r.nodes;
        let same_leaves = self.plan_leaves == r.leaves;
        if !same_nodes {
            for (n, keys) in &r.nodes {
                let same = self.node_index.get(n).is_some_and(|&i| self.wanted[i].1 == *keys);
                if !same {
                    self.touched.insert(*n);
                }
            }
            self.wanted_set = r.nodes.iter().map(|(n, _)| *n).collect();
            self.node_index = r.nodes.iter().enumerate().map(|(i, (n, _))| (*n, i)).collect();
            self.wanted = r.nodes;
        }
        if !same_leaves {
            self.leaves = r.leaves.iter().copied().collect();
            self.plan_leaves = r.leaves.clone();
        }
        // (LOD-ORDER: the rings of the plan, round the camera it was made for)
        if !same_nodes || !same_leaves || self.rings.count() == 0 {
            let nodes: Vec<Node> = self.wanted.iter().map(|(n, _)| *n).collect();
            self.rings = Rings::compute(&nodes, &self.plan_leaves, cam);
        }
        // (M2: an evicted node that has sections in the plan again is as any other; one that left the plan is forgotten: it is asked for when it comes back)
        if !self.evicted_nodes.is_empty() {
            let done: Vec<Node> = self.evicted_nodes.iter().copied().filter(|n| self.node_index.get(n).is_none_or(|&i| !self.wanted[i].1.is_empty())).collect();
            for n in done {
                self.evicted_nodes.remove(&n);
                self.touched.insert(n);
            }
        }
        // (SESSION-AUDIT 1115: an answer is kept only for the nodes of the plan, or that landed after it started; the store's budget may delete the
        // files of a node that left the plan, and a node that comes back must be asked for again, not drawn empty. The server answers `Same` when it is still there)
        let (wanted_set, landed) = (&self.wanted_set, &self.landed);
        self.answered.retain(|n| wanted_set.contains(n) || landed.contains_key(n));
        let answered = &self.answered;
        self.stale_nodes.retain(|n| answered.contains(n));
        target.plan(&r.info);
        // out of range, under the real chunks, or below a leaf: gone
        // (V2-3, D1: a section that left the plan *under a leaf* (a zoom ended, the camera moved off) is not removed: it stays on the renderer as a retained section,
        // undrawn, and the next plan that wants it takes it back with no mesh job. What left the range or went under the real chunks goes at once)
        let (limit_bytes, _) = self.limits();
        let plan_no = self.stats.plans;
        for k in self.layers.unwanted_pyramid(&r.leaves) {
            let n = Node::of_key(k);
            if limit_bytes > 0 && !self.stale.contains(&k) && self.leaf_above(n) {
                self.layers.remove(k);
                let bytes = self.sizes.get(&k).copied().unwrap_or(0).saturating_mul(8).saturating_add(64);
                let near = (Self::priority(k, cam)).min(u32::MAX as u64 >> 1) as u32;
                // (rank: the newer plan is higher; inside a plan the nearer is higher)
                self.retained.insert(k, Held { rank: (plan_no << 32) | (u32::MAX - near) as u64, bytes });
                self.retained_bytes += bytes as usize;
                self.touched.insert(n);
                continue;
            }
            target.remove(k);
            self.layers.remove(k);
            self.versions.remove(&k);
            self.made.remove(&k);
            self.sizes.remove(&k);
            self.stale.remove(&k);
            self.ready_strict.insert(n);
            self.touched.insert(n);
            self.stats.removed += 1;
        }
        self.trim_retained(target);
        // what is not resident yet (the pool's priority puts the ancestors first, then the nearest), and what changed under the old meshes
        self.horizon.plan_changed();
        if requeue && keep_detail() {
            self.reprioritize_queue(cam);
        }
        self.request_missing(cam);
        // nodes that left the plan are not ready any more
        let gone: Vec<Node> = self.ready_nodes.iter().copied().filter(|n| !self.wanted_set.contains(n)).collect();
        for n in gone {
            self.ready_nodes.remove(&n);
            self.ready_strict.remove(&n);
            target.ready(n, false);
        }
        self.full_nodes.retain(|n| self.wanted_set.contains(n));
        if !(same_nodes && same_leaves) {
            self.ready_gen += 1;
        }
    }

    /// Queues a mesh job for every wanted section that is not resident or changed under its mesh (the queue was cleared before).
    fn request_missing(&mut self, cam: (f64, f64)) {
        let mut todo: Vec<SectionKey> = Vec::new();
        for (_, keys) in &self.wanted {
            for &k in keys {
                if !self.layers.contains(k) || self.stale.contains(&k) {
                    todo.push(k);
                }
            }
        }
        for k in todo {
            // (V2-3: a section the renderer still holds is resident again, with the mesh it had)
            if !self.stale.contains(&k) && self.take_retained(k) {
                self.layers.add(k);
                self.touched.insert(Node::of_key(k));
                self.stats.revived += 1;
                self.deferred.remove(&k);
                continue;
            }
            // (PT22 KEEP: a section whose neighbouring node has no data yet waits for it: meshed now it would be meshed again the moment the neighbour lands)
            if !self.queued.contains(&k) && self.neighbours_pending(k) {
                if !self.deferred.contains_key(&k) {
                    self.stats.deferred_total += 1;
                    self.deferred.insert(k, Instant::now());
                }
                continue;
            }
            self.deferred.remove(&k);
            self.request(k, cam);
        }
    }

    /// PT22 KEEP: whether a horizontal neighbour node (same level) of `k`'s node is in the plan, has no section in the store and has not been answered: its data is still
    /// to come, and `k`'s walls toward it would be drawn against "open" until it lands. Only a server- or seed-fed (gated) cache knows what is still to come.
    fn neighbours_pending(&self, k: SectionKey) -> bool {
        if !self.gated || !defer_on() {
            return false;
        }
        let n = Node::of_key(k);
        [(-1, 0), (1, 0), (0, -1), (0, 1)].into_iter().any(|(dx, dz)| {
            let m = Node { level: n.level, x: n.x + dx, z: n.z + dz };
            self.node_index.get(&m).is_some_and(|&i| self.wanted[i].1.is_empty()) && !self.answered.contains(&m)
        })
    }

    /// PT22 KEEP: asks for the held-back sections whose neighbours are in now, or that waited [`DEFER_MAX`]; drops the ones that left the plan or are resident.
    fn release_deferred(&mut self, now: Instant, cam: (f64, f64)) {
        if self.deferred.is_empty() {
            return;
        }
        if self.defer_check.is_some_and(|t| now.duration_since(t) < DEFER_EVERY) {
            return;
        }
        self.defer_check = Some(now);
        let keys: Vec<(SectionKey, Instant)> = self.deferred.iter().map(|(k, t)| (*k, *t)).collect();
        for (k, since) in keys {
            let wanted = self.wanted_set.contains(&Node::of_key(k)) && !self.layers.contains(k) && !self.queued.contains(&k);
            if !wanted {
                self.deferred.remove(&k);
            } else if now.duration_since(since) >= DEFER_MAX || !self.neighbours_pending(k) {
                self.deferred.remove(&k);
                self.request(k, cam);
            }
        }
    }

    fn limits(&self) -> (usize, usize) {
        self.retain_override.unwrap_or_else(retain_limits)
    }

    /// Whether a leaf of the applied plan stands above `n` (the node is finer than what the plan draws there).
    fn leaf_above(&self, n: Node) -> bool {
        (1..=(mc_lod::MAX_LEVEL - n.level.min(mc_lod::MAX_LEVEL))).any(|up| self.leaves.contains(&n.ancestor(up)))
    }

    /// Takes `k` out of the retained set (not off the renderer); whether it was held.
    fn take_retained(&mut self, k: SectionKey) -> bool {
        match self.retained.remove(&k) {
            Some(h) => {
                self.retained_bytes -= h.bytes as usize;
                true
            }
            None => false,
        }
    }

    /// Gives up the retained sections `f` says yes to (off the renderer, forgotten).
    fn drop_retained_where(&mut self, target: &mut dyn LodTarget, f: impl Fn(SectionKey) -> bool) {
        let gone: Vec<SectionKey> = self.retained.keys().copied().filter(|&k| f(k)).collect();
        for k in gone {
            self.take_retained(k);
            target.remove(k);
            self.versions.remove(&k);
            self.made.remove(&k);
            self.sizes.remove(&k);
            self.mesh_seq.remove(&k);
            self.stats.retain_dropped += 1;
        }
    }

    /// V2-3: the retained sections whose data changed (they and their neighbours, as a resident one is meshed again), whose node the server called stale, or whose
    /// region file the store deleted.
    fn drop_retained_changed(&mut self, changed: &[SectionKey], dim: i8, target: &mut dyn LodTarget) {
        let mut gone: FxSet<SectionKey> = FxSet::default();
        for &k in changed {
            if k.dim() != dim {
                continue;
            }
            gone.insert(k);
            for d in NEIGHBORS {
                gone.insert(SectionKey::new(k.dim(), k.level(), k.x() + d.0, k.y() + d.1, k.z() + d.2));
            }
        }
        let nodes = std::mem::take(&mut self.retain_drop_nodes);
        let regions: FxSet<RegionId> = std::mem::take(&mut self.retain_drop_regions).into_iter().collect();
        if gone.is_empty() && nodes.is_empty() && regions.is_empty() {
            return;
        }
        self.drop_retained_where(target, |k| gone.contains(&k) || nodes.contains(&Node::of_key(k)) || (!regions.is_empty() && regions.contains(&k.region())));
    }

    /// Over the budget: the oldest plan's sections go first, the farthest first within a plan.
    fn trim_retained(&mut self, target: &mut dyn LodTarget) {
        let (max_bytes, max_n) = self.limits();
        if self.retained.len() <= max_n && self.retained_bytes <= max_bytes {
            return;
        }
        let mut order: Vec<(u64, SectionKey)> = self.retained.iter().map(|(&k, h)| (h.rank, k)).collect();
        order.sort_unstable_by_key(|&(r, k)| (r, k.raw()));
        let mut drop: FxSet<SectionKey> = FxSet::default();
        let (mut n, mut bytes) = (self.retained.len(), self.retained_bytes);
        for (_, k) in order {
            if n <= max_n && bytes <= max_bytes {
                break;
            }
            n -= 1;
            bytes -= self.retained[&k].bytes as usize;
            drop.insert(k);
        }
        self.drop_retained_where(target, |k| drop.contains(&k));
    }

    /// V2-2: starts and takes the horizon sweeps, puts the queue in order again when classes changed, and sizes the mesh workers.
    fn horizon_tick(&mut self, now: Instant, cam: (f64, f64)) {
        if self.horizon.has_seed() {
            if self.last_plan.is_some() && self.max_distance > 0.0 {
                let wanted = &self.wanted;
                self.horizon.tick(now, self.eye, self.max_distance, &mut || wanted.iter().map(|(n, _)| *n).collect());
            }
            if self.horizon.poll(now) {
                if keep_detail() {
                    self.reprioritize_queue(cam);
                } else {
                    self.stats.queue_cancelled += self.meshes.cancel_queued() as u64;
                    self.queued.clear();
                }
                self.request_missing(cam);
            }
        }
        let want = if self.horizon.underground() { 1 } else { usize::MAX };
        if want != self.mesh_limit {
            self.mesh_limit = want;
            self.meshes.set_limit(want);
        }
    }

    /// Tells the target about the nodes that became ready or stopped being so.
    fn update_ready(&mut self, target: &mut dyn LodTarget) {
        let touched = std::mem::take(&mut self.touched);
        let all = std::mem::take(&mut self.check_all);
        let candidates: Vec<usize> = if all { (0..self.wanted.len()).collect() } else { touched.iter().filter_map(|n| self.node_index.get(n).copied()).collect() };
        for i in candidates {
            let (n, keys) = &self.wanted[i];
            // (M2: a node whose file the budget deleted and whose plan lists nothing is not complete: it is not "ready and empty")
            let full = keys.iter().all(|k| self.layers.contains(*k)) && self.settled(n) && !(keys.is_empty() && self.evicted_nodes.contains(n));
            // (LOD-KEEP-DETAIL: a ready node with resident sections stays ready while new keys of it load or its data is revalidated: it keeps drawing its old
            // meshes until the replacement is there, instead of pulling its whole parent square back to a coarser ancestor. It goes when it leaves the plan,
            // or lost a resident section for good)
            let sticky = !full && keep_detail() && self.ready_nodes.contains(n) && !self.ready_strict.contains(n) && keys.iter().any(|k| self.layers.contains(*k));
            let ready = full || sticky;
            if full {
                self.ready_strict.remove(n);
            }
            // (LOD keep-cache: complete = every section resident and none stale; the full-detail ring hides real chunk meshes only over complete leaves)
            let complete = full && !keys.iter().any(|k| self.stale.contains(k));
            if complete {
                if self.full_nodes.insert(*n) {
                    self.ready_gen += 1;
                }
            } else if self.full_nodes.remove(n) {
                self.ready_gen += 1;
            }
            if ready && self.ready_nodes.insert(*n) {
                self.ready_gen += 1;
                target.ready(*n, true);
            } else if !ready && self.ready_nodes.remove(n) {
                self.ready_gen += 1;
                self.stats.ready_flips += 1;
                // (PT22 diag: `MC_LOD_FLIPS=1` names why a drawn node stopped being ready: the plan's keys, how many are resident, the strict mark, the server gate)
                if flips_log() {
                    let resident = keys.iter().filter(|k| self.layers.contains(**k)).count();
                    eprintln!("[lod-flip] L{} ({}, {}) keys {} resident {} strict {} settled {}", n.level, n.x, n.z, keys.len(), resident, self.ready_strict.contains(n), self.settled(n));
                }
                target.ready(*n, false);
            }
        }
    }
}

const NEIGHBORS: [(i32, i32, i32); 6] = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];

fn plan_job(store: &StoreHandle, epoch: u64, dim: i8, sp: &SelectParams, quality_px: f64, seq: u64) -> PlanResult {
    // (L5: the base selection, refined in the zoomed view cone within the extra-node budget; without a cone exactly `select`. The cone's leaves are
    // listed first among the leaves, so the server is asked for them first)
    let planned = select_planned(sp, mc_lod::zoom::EXTRA_NODES);
    let zoomed = planned.zoomed;
    let zoom_factor = planned.factor;
    let leaves = if zoomed.is_empty() {
        planned.leaves
    } else {
        let cone: FxSet<Node> = zoomed.iter().copied().collect();
        let mut v = zoomed.clone();
        v.extend(planned.leaves.into_iter().filter(|n| !cone.contains(n)));
        v
    };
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
    let info = PlanInfo { quality_px, focal_px: sp.focal_px, top_level: sp.top_level.min(mc_lod::MAX_LEVEL), max_distance: sp.max_distance, cover: sp.cover, zoom_factor };
    PlanResult { epoch, seq, have, nodes, leaves, info, zoom: sp.zoom, zoomed }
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

/// Whether the parent of a section of `level` made from `source` is a mip of it, the target of the level morph (the rise toward the parent's top is predicted with the
/// mip rule). Seed LOD from level 2 up is sampled at its own spacing, not mipped (`lod_seed.rs`), so a seed section of level 1 or more has a sampled parent whose top
/// the mip rule does not predict: it takes the plain cut (lod-fix3 H2; the morph aimed at the mip top and the hills popped at the level switch). Level 0 -> 1 is a mip.
fn morphs_toward_mip(level: u8, source: Source) -> bool {
    !(level >= 1 && source == Source::Seed)
}

/// V2-5b: the Smooth Lighting option as the mesh jobs see it (`LodDraw::tick` sets it; default on like the option).
static PLANE_MERGE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// V2-5b: sets [`PLANE_MERGE`]; true when it changed.
pub fn set_plane_merge(on: bool) -> bool {
    PLANE_MERGE.swap(on, std::sync::atomic::Ordering::Relaxed) != on
}

/// LOD-SIDEBUF: how far beyond the real chunks' rectangle (blocks) the level-0 sections get a light plane (11k words each in the renderer's side buffer): the stretch of
/// "nearby chunks" where the smooth light of the real chunks is seen next to the LOD. Beyond it (and for every other level) the faces keep the baked light of their quad.
pub const PLANE_REACH: i64 = 128;

/// The rectangle (blocks `x0, z0, x1, z1`, end exclusive) in which level-0 sections get a plane: the cover grown by [`PLANE_REACH`] (set by `LodView::update`).
static PLANE_ZONE: Mutex<Option<[i64; 4]>> = Mutex::new(None);

/// LOD-SIDEBUF: sets [`PLANE_ZONE`]; without a cover (no real chunks yet) the square around the camera.
pub fn set_plane_zone(cover: Option<(i64, i64, i64, i64)>, cam: (f64, f64)) {
    let z = zone_of(cover, cam);
    if let Ok(mut g) = PLANE_ZONE.lock() {
        if *g != Some(z) {
            *g = Some(z);
        }
    }
}

fn zone_of(cover: Option<(i64, i64, i64, i64)>, cam: (f64, f64)) -> [i64; 4] {
    match cover {
        Some((x0, z0, x1, z1)) => [x0 - PLANE_REACH, z0 - PLANE_REACH, x1 + PLANE_REACH, z1 + PLANE_REACH],
        None => [cam.0 as i64 - 160, cam.1 as i64 - 160, cam.0 as i64 + 160, cam.1 as i64 + 160],
    }
}

/// Whether the level-0 section `key` touches the zone `z`.
fn zone_has(z: [i64; 4], key: SectionKey) -> bool {
    let o = key.origin();
    let size = key.block_size();
    key.level() == 0 && o[0] < z[2] && o[0] + size > z[0] && o[2] < z[3] && o[2] + size > z[1]
}

/// LOD-SIDEBUF: sections the renderer had no plane slot for: they are meshed with the light in the merge key and no plane, for good.
static NO_PLANE: Mutex<Option<FxSet<SectionKey>>> = Mutex::new(None);

fn note_no_plane(k: SectionKey) {
    if let Ok(mut g) = NO_PLANE.lock() {
        let set = g.get_or_insert_with(FxSet::default);
        if set.len() > 16384 {
            set.clear();
        }
        set.insert(k);
    }
}

#[cfg(test)]
fn clear_no_plane() {
    if let Ok(mut g) = NO_PLANE.lock() {
        *g = None;
    }
}

/// Whether the mesh of `key` gets a light plane (and with it the plane's merge key): a level-0 section in the zone near the real chunks that the renderer did not refuse.
fn plane_wanted(key: SectionKey) -> bool {
    if key.level() != 0 {
        return false;
    }
    if NO_PLANE.lock().is_ok_and(|g| g.as_ref().is_some_and(|s| s.contains(&key))) {
        return false;
    }
    match PLANE_ZONE.lock().ok().and_then(|g| *g) {
        Some(z) => zone_has(z, key),
        None => true,
    }
}

#[cfg(test)]
fn mesh_job(store: &StoreHandle, cache: &SectionCache, key: SectionKey) -> MeshResult {
    mesh_job_with(store, cache, key, plane_wanted(key))
}

/// [`mesh_job`] with the plane decision made by the caller (`plane`: the section gets a light plane and, with Smooth Lighting on, the plane's merge key; false: no plane,
/// the light of every face is part of the merge key, so a quad carries the light of every face it covers).
#[cfg(test)]
fn mesh_job_with(store: &StoreHandle, cache: &SectionCache, key: SectionKey, plane: bool) -> MeshResult {
    mesh_job_full(store, cache, None, None, key, plane)
}

/// PT22 KEEP: the mesh disk cache of a store's folder: `<folder>/meshes/`, a share of the store's budget (the store keeps the rest); `None` with `MC_LOD_MESH_CACHE=0`.
fn open_mesh_disk(store: &StoreHandle) -> Option<Arc<MeshCache>> {
    if !crate::lod_mesh_cache::enabled() {
        return None;
    }
    let total = store.budget();
    let share = mesh_share(total);
    store.reserve(if total == 0 { 0 } else { share });
    Some(MeshCache::open(&store.root().join("meshes"), share))
}

/// PT22 KEEP: the mesh cache's bytes for a store budget of `total` (0: the store has no limit, the mesh cache gets a fixed 256 MB).
fn mesh_share(total: u64) -> u64 {
    if total == 0 {
        256 << 20
    } else {
        crate::lod_mesh_cache::share_of(total)
    }
}

/// PT22 KEEP: a changed store budget (the `lod_cache_mb` setting applied live) moves the mesh cache's share and the store's reserved share with it.
fn follow_store_budget(store: &StoreHandle, disk: &MeshCache, seen: &mut u64) {
    let total = store.budget();
    if total == *seen {
        return;
    }
    *seen = total;
    disk.set_budget(mesh_share(total));
    store.reserve(if total == 0 { 0 } else { mesh_share(total) });
}

/// PT22 KEEP: the content versions a mesh is made from: the section's, then the six neighbours' (`None`: absent, counts 0).
fn parts_of(own: u32, neighbours: &[Option<u32>; 6]) -> crate::lod_mesh_cache::Parts {
    let mut p = [own, 0, 0, 0, 0, 0, 0];
    for (i, n) in neighbours.iter().enumerate() {
        p[i + 1] = n.unwrap_or(0);
    }
    p
}

/// PT22 KEEP: everything a mesh is made from, as one number: [`parts_of`] and the options (`flags`: light plane, plane merge key, morph; a section meshed again after one
/// of them changed is another input, never "the same content"). The key of the mesh disk cache, and what a job compares with the resident mesh's.
fn made_version(parts: &crate::lod_mesh_cache::Parts, plane_merge: bool, flags: u8) -> u32 {
    let mut v = parts[0];
    for n in &parts[1..] {
        v = (v ^ n).wrapping_mul(0x0100_0193).rotate_left(7);
    }
    if plane_merge {
        v ^= 0x5b5b_2d25;
    }
    (v ^ u32::from(flags).wrapping_mul(0x9E37_79B1)).wrapping_mul(0x0100_0193)
}

/// [`mesh_job_with`] that reads the mesh from the disk cache when one was made for this section's and its neighbours' content and these options, and keeps the ones it makes.
fn mesh_job_full(store: &StoreHandle, cache: &SectionCache, disk: Option<&MeshCache>, held: Option<u32>, key: SectionKey, plane: bool) -> MeshResult {
    let t0 = Instant::now();
    let thread = std::thread::current().name().unwrap_or("?").to_string();
    let not_found = |thread: String| MeshResult { key, version: 0, mesh: None, thread, ns: t0.elapsed().as_nanos() as u64, seq: 0, made_from: 0, unchanged: false };
    // (the six neighbours of the same level, by face: down, up, north, south, west, east)
    let nkeys: [Option<SectionKey>; 6] = std::array::from_fn(|i| {
        let d = NEIGHBORS[i];
        let y = key.y() + d.1;
        (-256..256).contains(&y).then(|| SectionKey::new(key.dim(), key.level(), key.x() + d.0, y, key.z() + d.2))
    });
    // (PT22 KEEP: the store's index knows each section's content version without reading it: the disk cache is asked first, from the seven versions alone, and the
    // sections are read and decoded only for a mesh that has to be made)
    let Some(meta) = store.meta(key) else { return not_found(thread) };
    // (V2 level morph, `MC_LOD_MORPH=1` only since V2-4 put the coarse tops at the mean ground: the column tops carry their rise toward the parent level's top; the
    // renderer reads the same variable)
    static MORPH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let morph = *MORPH.get_or_init(|| std::env::var("MC_LOD_MORPH").is_ok_and(|v| v == "1")) && morphs_toward_mip(key.level(), meta.source);
    // (V2-5b: the plane's merge key only while Smooth Lighting is on: the shader lights from the plane then; off, it takes the quad's baked light per face, as before)
    let plane_merge = plane && key.level() <= SMOOTH_LIGHT_MAX_LEVEL && PLANE_MERGE.load(std::sync::atomic::Ordering::Relaxed) && !crate::cp3_switch::off("lightplane") && !crate::cp3_switch::off("planemerge");
    // (V2-5: the light plane of the smoothed levels, for the renderer's per-vertex smooth light; the section must draw solid faces; `MC_CP3_OFF=lightplane` is the A/B switch)
    let want_light = plane && key.level() <= SMOOTH_LIGHT_MAX_LEVEL && !crate::cp3_switch::off("lightplane");
    // (what else decides the mesh, for the disk cache: the options above; the section's content and the neighbours' are in the version it is made from)
    let flags = u8::from(want_light) | u8::from(plane_merge) << 1 | u8::from(morph) << 2;
    // (the index lookups of the neighbours: a section only meshed with disk or held checks needs them; the voxels are read only for a mesh that has to be made)
    let needs_index = disk.is_some() || held.is_some();
    let nmeta: [Option<u32>; 6] = if needs_index { std::array::from_fn(|i| nkeys[i].and_then(|k| store.meta(k)).map(|m| m.version)) } else { [None; 6] };
    if needs_index {
        let parts = parts_of(meta.version, &nmeta);
        let made_from = made_version(&parts, plane_merge, flags);
        if held == Some(made_from) {
            return MeshResult { key, version: 0, mesh: None, thread, ns: t0.elapsed().as_nanos() as u64, seq: 0, made_from, unchanged: true };
        }
        if let Some(d) = disk {
            if let Some(mesh) = d.get_with(key, made_from, flags, &parts) {
                return MeshResult { key, version: crate::lod_mesh_cache::mesh_sum(&mesh), mesh: Some(mesh), thread, ns: t0.elapsed().as_nanos() as u64, seq: 0, made_from, unchanged: false };
            }
        }
    }
    let Some(section) = cache.get(store, key) else { return not_found(thread) };
    let owned: [Option<Arc<Section>>; 6] = std::array::from_fn(|i| nkeys[i].and_then(|k| cache.get(store, k)));
    let mut sides = [None; 6];
    for (i, o) in owned.iter().enumerate() {
        sides[i] = o.as_deref();
    }
    let nb = Neighbors { sides };
    // (the key of the record is made from what was read, which a write between the index lookup above and the read may have moved on)
    let nver: [Option<u32>; 6] = std::array::from_fn(|i| owned[i].as_ref().map(|n| n.version()));
    let parts = parts_of(section.version(), &nver);
    let made_from = made_version(&parts, plane_merge, flags);
    let mut mesh = if morph {
        mesh_section_morph(&section, &nb, mc_core::lod_vox::class_table(), &|state, face| crate::lod_tables::tinted(state, face))
    } else if !plane_merge {
        mesh_section_cut(&section, &nb, mc_core::lod_vox::class_table(), &|state, face| crate::lod_tables::tinted(state, face))
    } else {
        // (V2-5b: the faces the light plane lights merge without their baked light; `MC_CP3_OFF=planemerge` is the A/B switch)
        mesh_section_cut_plane(&section, &nb, mc_core::lod_vox::class_table(), &|state, face| crate::lod_tables::tinted(state, face))
    };
    // (LK-5: the occupancy of the section and its apron for the renderer's ambient occlusion: the finest levels only, and only a section with solid faces)
    if key.level() <= AO_MAX_LEVEL && !mesh.solid.is_empty() {
        mesh.occupancy = occupancy(&section, &nb, mc_core::lod_vox::class_table());
    }
    if want_light && !mesh.solid.is_empty() {
        mesh.light = light_plane(&section, &nb, mc_core::lod_vox::class_table());
    }
    // (LOD-SNOWGRASS diagnostics, `MC_LOD_LOG`: the sections of levels 0 to 2 that carry card quads, with their origin (blocks) and level; at most 400 lines)
    if key.level() <= 2 && std::env::var_os("MC_LOD_LOG").is_some() {
        static PRINTED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let cards = mesh.solid.iter().filter(|q| (q[0] >> 25) & 7 >= 6).count();
        if cards > 0 && PRINTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 400 {
            let o = key.origin();
            eprintln!("[lod-cards] level {} origin x {} z {} y {} source {:?}: {} card quads", key.level(), o[0], o[2], o[1], section.source, cards);
        }
    }
    if let Some(d) = disk {
        d.put_with(key, made_from, flags, parts, &mesh);
    }
    MeshResult { key, version: crate::lod_mesh_cache::mesh_sum(&mesh), mesh: Some(mesh), thread, ns: t0.elapsed().as_nanos() as u64, seq: 0, made_from, unchanged: false }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_head_turn_while_zoomed_replans_at_most_twice_a_second_and_never_rebuilds_the_queue() {
        let base: PlanKey = (0, 1, 2, None);
        let cone = |yaw: f64, half: f64, factor: f64| Some(ZoomSel { factor, yaw_deg: yaw, half });
        let (a, b) = ((base, cone(10.0, 0.5, 4.0)), (base, cone(12.0, 0.5, 4.0)));
        assert!(!key_changed(&a, &a, Duration::from_secs(9)), "the same key never plans");
        // only the direction: waits for REPLAN_DIRTY
        assert!(!key_changed(&a, &b, Duration::from_millis(100)));
        assert!(key_changed(&a, &b, REPLAN_DIRTY));
        // the factor, the width, the cone appearing or going, any other number: at once
        assert!(key_changed(&a, &(base, cone(10.0, 0.5, 5.0)), Duration::ZERO));
        assert!(key_changed(&a, &(base, cone(10.0, 0.6, 4.0)), Duration::ZERO));
        assert!(key_changed(&a, &(base, None), Duration::ZERO));
        assert!(key_changed(&(base, None), &a, Duration::ZERO));
        assert!(key_changed(&a, &((1, 1, 2, None), cone(10.0, 0.5, 4.0)), Duration::ZERO));
        // the queue is rebuilt for the cone's class only, not its direction
        assert_eq!(zoom_class(cone(10.0, 0.5, 4.0)), zoom_class(cone(300.0, 0.5, 4.0)));
        assert_ne!(zoom_class(cone(10.0, 0.5, 4.0)), zoom_class(cone(10.0, 0.5, 8.0)));
        assert_eq!(zoom_class(None), None);
    }

    #[test]
    fn the_level_morph_aims_only_at_parents_that_are_mips() {
        // real chunks and mixed mips: every level's parent is a mip of it
        for l in 0..=5 {
            assert!(morphs_toward_mip(l, Source::Real), "real level {l}");
            assert!(morphs_toward_mip(l, Source::Mixed), "mixed level {l}");
        }
        // seed LOD: level 0 -> 1 is a mip, from level 1 the parent (level 2 up) is sampled
        assert!(morphs_toward_mip(0, Source::Seed));
        for l in 1..=5 {
            assert!(!morphs_toward_mip(l, Source::Seed), "seed level {l}");
        }
    }
    use mc_core::lod_ingest::LodIngest;
    use mc_lod::voxel;

    #[derive(Default)]
    struct Rec {
        uploads: Vec<SectionKey>,
        removes: Vec<SectionKey>,
        live: HashSet<SectionKey>,
        per_call: usize,
        to_fail: Vec<SectionKey>,
        ready: HashSet<Node>,
        /// Every node the target was told is not ready any more.
        unready: Vec<Node>,
        plans: Vec<PlanInfo>,
        /// The batches the view handed over (LOD-ATOMIC) and the keys the renderer is to refuse for want of a plane slot (LOD-SIDEBUF).
        batches: Vec<Vec<SectionKey>>,
        to_no_plane: Vec<SectionKey>,
        /// The last mesh handed over per key: its ordinary faces (solid quads less the skirts) and its water quads.
        faces: std::collections::HashMap<SectionKey, (usize, usize)>,
    }

    impl LodTarget for Rec {
        fn upload_batch(&mut self, items: MeshBatch) {
            self.batches.push(items.iter().map(|(k, _)| *k).collect());
            for (k, m) in items {
                match m {
                    Some(m) => self.upload(k, m),
                    None => self.remove(k),
                }
            }
        }
        fn take_no_plane(&mut self) -> Vec<SectionKey> {
            std::mem::take(&mut self.to_no_plane)
        }
        fn upload(&mut self, key: SectionKey, mesh: Arc<SectionMesh>) {
            let skirts: usize = mesh.skirts.iter().map(|&n| n as usize).sum();
            self.faces.insert(key, (mesh.solid.len() - skirts, mesh.water.len()));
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
                self.unready.push(node);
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

    /// L5: a zoomed view plans level 0 far ahead in the view cone (nothing finer behind), lists those leaves first, and the plan after the zoom drops them.
    #[test]
    fn a_zoom_refines_the_view_cone_and_unzooming_coarsens_again() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = params(1280.0, None);
        let l0 = |v: &LodView, x: f64, z: f64| v.plan_nodes().iter().any(|n| n.level == 0 && n.distance(x, z) == 0.0);
        // not zoomed: level 0 ends near 771 blocks (2 px at the base focal length)
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |v, _| v.stats.plans >= 1 && !v.plan_in_flight && !v.wanted.is_empty());
        assert!(!l0(&view, 0.0, 1100.0));
        assert_eq!(view.stats().zoomed_nodes, 0);
        // zoom 4 at 70 degrees, looking along +z
        let zoom = ZoomSel::plan([0.0, 0.0, 1.0], 17.5, 17.5, 16.0 / 9.0);
        assert!(zoom.is_some());
        view.set_zoom(zoom);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |v, _| v.stats.plans >= 2 && !v.plan_in_flight);
        assert!(l0(&view, 0.0, 1100.0), "level 0 far ahead");
        assert!(!l0(&view, 0.0, -1100.0), "nothing finer behind");
        let s = view.stats();
        assert!(s.zoomed_nodes > 100 && s.zoomed_nodes <= mc_lod::zoom::EXTRA_NODES, "{s:?}");
        // the cone's leaves come first among the leaves (the server is asked for them first)
        let first_leaf = view.wanted.iter().position(|(n, _)| view.leaves.contains(n)).expect("leaves");
        assert!(view.cone.contains(&view.wanted[first_leaf].0));
        // the zoom ends: the next plan drops the cone
        view.set_zoom(None);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |v, _| v.stats.plans >= 3 && !v.plan_in_flight);
        assert!(!l0(&view, 0.0, 1100.0));
        assert_eq!(view.stats().zoomed_nodes, 0);
    }

    /// The L0 ground of the two-level world of the next tests, loaded at the near plan (L0 leaves, L1 ancestors), then left for the far plan (L1 leaves).
    fn loaded_near_then_far(view: &mut LodView, rec: &mut Rec) -> (ViewParams, ViewParams) {
        let far = ViewParams { quality_px: 4.0, ..params(1500.0, None) };
        let near = ViewParams { quality_px: 2.0, ..params(1500.0, None) };
        drive(view, rec, (256.0, 256.0), &near, &[], |v, _| {
            let s = v.stats();
            s.waiting_nodes == 0 && s.queued == 0 && s.wanted_nodes > 0 && v.resident().any(|k| k.level() == 0)
        });
        drive(view, rec, (1100.0, 256.0), &far, &[], |v, _| v.stats().retained > 0 && v.stats().queued == 0 && !v.plan_in_flight);
        (near, far)
    }

    /// V2-3 (D1): sections a plan lets go of under a leaf stay on the renderer, undrawn; the plan that wants them again takes them back with no mesh job.
    #[test]
    fn sections_that_leave_the_plan_under_a_leaf_are_held_and_come_back_without_a_mesh_job() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, 0, 15, 0, 15, 8);
        put_ground(&ing, 1, 0, 7, 0, 7, 4);
        let mut view = LodView::new(ing.store_handle());
        view.retain_override = Some((64 << 20, 12288));
        let mut rec = Rec::default();
        let (near, _far) = loaded_near_then_far(&mut view, &mut rec);
        let l0 = SectionKey::new(0, 0, 8, 0, 8);
        assert!(!view.is_resident(l0), "out of the plan: not resident for the walk");
        assert!(rec.live.contains(&l0), "but the renderer still holds it");
        assert!(!rec.ready.contains(&Node { level: 0, x: 8, z: 8 }), "and does not draw it");
        assert!(view.retained.contains_key(&l0) && view.retained_bytes > 0);
        assert!(!rec.removes.contains(&l0));
        let (jobs, ups) = (view.stats().mesh_jobs, view.stats().uploads);
        // back to the ground: taken back at once, nothing meshed or uploaded again
        drive(&mut view, &mut rec, (256.0, 256.0), &near, &[], |v, r| r.ready.contains(&Node { level: 0, x: 8, z: 8 }) && !v.plan_in_flight);
        let s = view.stats();
        assert!(s.revived > 0, "{s:?}");
        assert_eq!((s.mesh_jobs, s.uploads), (jobs, ups), "no new mesh job or upload: {s:?}");
        assert!(view.is_resident(l0) && !view.retained.contains_key(&l0));
    }

    /// V2-3: the budget evicts the oldest plan's sections (and the farthest of one plan) first, never more than it holds; a budget of 0 is the rules of before.
    #[test]
    fn the_held_sections_stay_inside_the_budget_and_zero_is_the_old_rule() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, 0, 15, 0, 15, 8);
        put_ground(&ing, 1, 0, 7, 0, 7, 4);
        // a budget of 10 sections
        let mut view = LodView::new(ing.store_handle());
        view.retain_override = Some((64 << 20, 10));
        let mut rec = Rec::default();
        loaded_near_then_far(&mut view, &mut rec);
        assert_eq!(view.retained.len(), 10);
        assert!(view.stats().retain_dropped > 0);
        let held = view.retained.len();
        let live_held = rec.live.iter().filter(|k| k.level() == 0).count();
        assert_eq!(live_held, held, "what the renderer keeps of L0 is what is held (the rest was removed)");
        // off
        let mut view = LodView::new(ing.store_handle());
        view.retain_override = Some((0, 0));
        let mut rec = Rec::default();
        let near = ViewParams { quality_px: 2.0, ..params(1500.0, None) };
        let far = ViewParams { quality_px: 4.0, ..params(1500.0, None) };
        drive(&mut view, &mut rec, (256.0, 256.0), &near, &[], |v, _| v.stats().waiting_nodes == 0 && v.stats().queued == 0 && v.resident().any(|k| k.level() == 0));
        drive(&mut view, &mut rec, (1100.0, 256.0), &far, &[], |v, _| !v.resident().any(|k| k.level() == 0) && !v.plan_in_flight);
        assert_eq!(view.retained.len(), 0);
        assert!(!rec.live.iter().any(|k| k.level() == 0), "removed at once");
    }

    /// V2-3: a held section whose data changed (or a neighbour's) is given up, never drawn stale; a renderer that is full empties the held ones first.
    #[test]
    fn a_held_section_is_given_up_when_its_data_changes_or_the_renderer_is_full() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, 0, 15, 0, 15, 8);
        put_ground(&ing, 1, 0, 7, 0, 7, 4);
        let mut view = LodView::new(ing.store_handle());
        view.retain_override = Some((64 << 20, 12288));
        let mut rec = Rec::default();
        let (_near, far) = loaded_near_then_far(&mut view, &mut rec);
        let held = view.retained.len();
        assert!(held > 4);
        let victim = SectionKey::new(0, 0, 8, 0, 8);
        assert!(view.retained.contains_key(&victim));
        drive(&mut view, &mut rec, (1100.0, 256.0), &far, &[victim], |_, _| true);
        assert!(!view.retained.contains_key(&victim) && !rec.live.contains(&victim), "its data changed: gone from the renderer");
        assert!(!view.retained.contains_key(&SectionKey::new(0, 0, 9, 0, 8)), "a neighbour of a changed section too");
        assert!(view.retained.len() < held);
        // an upload the renderer had no room for: the held ones go
        rec.to_fail.push(SectionKey::new(0, 1, 0, 0, 0));
        drive(&mut view, &mut rec, (1100.0, 256.0), &far, &[], |v, _| v.retained.is_empty());
        assert!(!rec.live.iter().any(|k| k.level() == 0), "nothing of L0 is left on the renderer");
        assert_eq!(view.retained_bytes, 0);
    }

    /// V2-3: clearing the view (a dimension change) takes the held sections off the renderer too.
    #[test]
    fn clearing_removes_the_held_sections_too() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, 0, 15, 0, 15, 8);
        put_ground(&ing, 1, 0, 7, 0, 7, 4);
        let mut view = LodView::new(ing.store_handle());
        view.retain_override = Some((64 << 20, 12288));
        let mut rec = Rec::default();
        loaded_near_then_far(&mut view, &mut rec);
        view.clear(&mut rec);
        assert!(rec.live.is_empty() && view.retained.is_empty() && view.retained_bytes == 0 && view.sizes.is_empty());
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
    fn a_section_that_hides_inside_its_neighbours_has_no_faces_and_is_still_resident() {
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
        // (LOD-SEAL: an enclosed section keeps its hidden border walls as skirts, drawn only where a neighbouring node is not drawn at this level; it has no face of its own)
        let faces = rec.faces.get(&centre).copied().unwrap_or((0, 0));
        assert_eq!(faces, (0, 0), "an enclosed section has no faces besides its seal walls");
    }

    /// LOD load-in: the mesh queue puts an ancestor where its ground is, not before every leaf of the plan: the near leaves are not held back by the far chains.
    #[test]
    fn an_ancestor_is_queued_by_its_distance_with_the_leaves_and_not_before_all_of_them() {
        assert!(loadin_order(), "the test runs with the load-in order (MC_LOD_LOADIN unset)");
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, 0, 15, 0, 15, 8);
        put_ground(&ing, 1, 0, 7, 0, 7, 4);
        put_ground(&ing, 2, 0, 3, 0, 3, 2);
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let cam = (16.0, 16.0);
        let p = params(1280.0, None);
        drive(&mut view, &mut rec, cam, &p, &[], |v, _| v.stats.plans >= 1 && !v.plan_in_flight && !v.wanted.is_empty());
        // (only nodes that have sections: the keys of the plan)
        let with_keys: Vec<(Node, SectionKey)> = view.wanted.iter().filter_map(|(n, keys)| keys.first().map(|k| (*n, *k))).collect();
        let pick = |want: &dyn Fn(Node) -> bool, by: &dyn Fn(Node) -> u8| with_keys.iter().copied().filter(|(n, _)| want(*n)).max_by_key(|(n, _)| by(*n)).expect("a node of that kind");
        let near = |n: Node| n.distance(cam.0, cam.1) < 64.0;
        let far = |n: Node| n.distance(cam.0, cam.1) > 300.0;
        let (_, near_anc) = pick(&|n| !view.leaves.contains(&n) && near(n), &|n| n.level);
        let (_, far_anc) = pick(&|n| !view.leaves.contains(&n) && far(n), &|n| n.level);
        let (_, near_leaf) = pick(&|n| view.leaves.contains(&n) && near(n), &|n| 255 - n.level);
        let (_, far_leaf) = pick(&|n| view.leaves.contains(&n) && far(n), &|n| n.level);
        let prio = |k: SectionKey| view.prio_of(k, cam);
        assert!(prio(near_anc) < prio(near_leaf), "the chain over the near ground goes before its leaves");
        assert!(prio(near_anc) < prio(far_leaf), "and before the far leaves");
        assert!(prio(near_leaf) < prio(far_anc), "a far ancestor waits for the near leaves");
        assert!(prio(near_leaf) < prio(far_leaf));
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
        // V2-7: `lod_seed_populate` switched: the answered nodes of levels 0 and 1 are asked again, the coarser ones are not
        view.restale_up_to(1);
        let near = view.asks(&|_| false, 10_000);
        assert!(!near.is_empty() && near.iter().all(|a| a.0.level <= 1), "only the near nodes");
        assert_eq!(near.len(), nodes.iter().filter(|n| n.level <= 1).count(), "every answered near node");
        for a in &near {
            view.node_landed(a.0);
        }
        assert!(view.asks(&|_| false, 10).is_empty());
    }

    /// A section of voxels that mesh to a great many quads (a 3D checkerboard: nothing merges).
    fn checker(key: SectionKey) -> Section {
        let table = mc_core::lod_vox::class_table();
        let mut v = vec![0u32; mc_lod::SECTION_VOLUME];
        for y in 0..32 {
            for z in 0..32 {
                for x in 0..32 {
                    if (x + y + z) % 2 == 0 {
                        v[voxel::index(x, y, z)] = voxel::pack(STONE << 4, 1, 0xF0);
                    }
                }
            }
        }
        Section::from_voxels(key, Source::Real, 1, v, table)
    }

    /// Hands finished results to the view's channel as if its workers made them, one every 15 ms (so they arrive in this order), and waits until all are in.
    fn inject(view: &LodView, results: Vec<MeshResult>) {
        for r in results {
            view.meshes.submit(0, move || r);
            std::thread::sleep(Duration::from_millis(15));
        }
        let t0 = Instant::now();
        while view.meshes.pending() > 0 {
            assert!(t0.elapsed() < Duration::from_secs(20), "the injected results never finished");
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_millis(30));
    }

    /// LOD memory audit M7: a result that changes nothing (a neighbour or mip re-mesh with the same content) does not spend the upload byte budget: the real
    /// hand-over behind it still goes in the same update.
    #[test]
    fn results_that_change_nothing_do_not_eat_the_upload_byte_budget() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        let all: Vec<SectionKey> = (-3..=3).flat_map(|x| (-3..=3).map(move |z| SectionKey::new(0, 0, x, 0, z))).collect();
        for k in &all {
            ing.store().put(&checker(*k)).unwrap();
        }
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = params(300.0, None);
        settle(&mut view, &mut rec, (0.0, 0.0), &p);
        // (the farthest resident section gets new content; the others are made again from the same content, and all of them are nearer)
        let mut resident: Vec<SectionKey> = all.iter().copied().filter(|k| view.is_resident(*k)).collect();
        resident.sort_by_key(|k| LodView::priority(*k, (0.0, 0.0)));
        assert!(resident.len() >= 6, "{} sections are resident", resident.len());
        let last = resident.pop().unwrap();
        // (not the sections beside it: since a mesh's version is its own checksum (PT22 KEEP) their meshes really change with it, the wall toward it is new)
        let noops: Vec<SectionKey> = resident.into_iter().filter(|k| LodView::priority(*k, (0.0, 0.0)) < LodView::priority(last, (0.0, 0.0)) && ((k.x() - last.x()).abs() > 1 || (k.z() - last.z()).abs() > 1)).collect();
        assert!(noops.len() >= 4);
        let h = ing.store_handle();
        ing.store().put(&ground(last, 12)).unwrap();
        let mut results: Vec<MeshResult> = noops.iter().map(|k| mesh_job(&h, &SectionCache::default(), *k)).collect();
        let total: usize = results.iter().map(|r| r.mesh.as_ref().map_or(0, |m| m.quads() * 8)).sum();
        assert!(total > MAX_UPLOAD_BYTES, "the no-op results alone are over the byte budget ({total} bytes)");
        // (the new content is the farthest of them: it comes after all the no-ops)
        results.push(mesh_job(&h, &SectionCache::default(), last));
        let before = rec.uploads.iter().filter(|u| **u == last).count();
        inject(&view, results);
        view.update(Instant::now(), (0.0, 0.0), &p, &[], &mut rec);
        assert_eq!(rec.uploads.iter().filter(|u| **u == last).count(), before + 1, "the new content is handed over in the same update");
    }

    /// LOD memory audit M9: the results of one update go nearest first, whatever order they finished in, and a later result of a section replaces an
    /// earlier one that still waited.
    #[test]
    fn finished_meshes_go_nearest_first_and_a_later_result_of_a_section_replaces_the_waiting_one() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, -3, 3, -3, 3, 8);
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = params(200.0, None);
        settle(&mut view, &mut rec, (0.0, 0.0), &p);
        let (near, far) = (SectionKey::new(0, 0, 0, 0, 0), SectionKey::new(0, 0, 1, 0, 1));
        assert!(view.is_resident(near) && view.is_resident(far));
        let h = ing.store_handle();
        let mut results = Vec::new();
        ing.store().put(&ground(far, 10)).unwrap();
        results.push(mesh_job(&h, &SectionCache::default(), far));
        ing.store().put(&ground(near, 10)).unwrap();
        results.push(mesh_job(&h, &SectionCache::default(), near));
        // (the far section again, from newer data, after the near one)
        ing.store().put(&ground(far, 14)).unwrap();
        let newest = mesh_job(&h, &SectionCache::default(), far);
        let newest_version = newest.version;
        results.push(newest);
        let seen = rec.uploads.len();
        inject(&view, results);
        view.update(Instant::now(), (0.0, 0.0), &p, &[], &mut rec);
        assert_eq!(&rec.uploads[seen..], &[near, far], "nearest first, one upload for the far section");
        assert_eq!(view.versions[&far], newest_version, "the later result is the one shown");
        assert!(view.pending_meshes.is_empty());
    }

    /// A late result of an earlier job (a job of before a cancel that ran on) never replaces the result of the later request of its section.
    #[test]
    fn a_late_result_of_an_earlier_request_never_replaces_a_newer_one() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, -3, 3, -3, 3, 8);
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = params(200.0, None);
        settle(&mut view, &mut rec, (0.0, 0.0), &p);
        let far = SectionKey::new(0, 0, 1, 0, 1);
        assert!(view.is_resident(far));
        let h = ing.store_handle();
        ing.store().put(&ground(far, 10)).unwrap();
        let mut older = mesh_job(&h, &SectionCache::default(), far);
        ing.store().put(&ground(far, 14)).unwrap();
        let mut newer = mesh_job(&h, &SectionCache::default(), far);
        assert_ne!(older.version, newer.version);
        let newer_version = newer.version;
        // the section was requested twice (the second after a cancel); the first job finishes last
        view.mesh_seq.insert(far, 7);
        older.seq = 6;
        newer.seq = 7;
        inject(&view, vec![newer, older]);
        view.update(Instant::now(), (0.0, 0.0), &p, &[], &mut rec);
        assert_eq!(view.versions[&far], newer_version, "the older job's late result is dropped");
        assert!(view.pending_meshes.is_empty());
    }

    /// LOD memory audit M9: more than two updates' worth of finished meshes waiting holds the mesh workers back; they go on when the hand-over caught up.
    #[test]
    fn a_pile_of_finished_meshes_holds_the_workers_until_the_hand_over_caught_up() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        let mut view = LodView::new(ing.store_handle());
        view.plan_in_flight = true; // (no plan comes back and replaces the made-up nodes)
        let mut rec = Rec::default();
        let p = params(300.0, None);
        let max = if v22() { MAX_UPLOADS } else { LEGACY_MAX_UPLOADS };
        for x in 0..(max as i32 * 3 + 20) {
            let k = SectionKey::new(0, 0, 1000 + x, 0, 0);
            view.wanted_set.insert(Node::of_key(k));
            view.queued.insert(k);
            view.pending_meshes.insert(k, MeshResult { key: k, version: x as u32 + 1, mesh: Some(SectionMesh::default()), thread: String::new(), ns: 0, seq: 0, made_from: 0, unchanged: false });
        }
        view.update(Instant::now(), (0.0, 0.0), &p, &[], &mut rec);
        assert!(view.pending_meshes.len() > 2 * max, "at most {max} are handed over an update, {} wait", view.pending_meshes.len());
        assert!(view.meshes_paused, "the workers are held back");
        let t0 = Instant::now();
        while !view.pending_meshes.is_empty() {
            view.update(Instant::now(), (0.0, 0.0), &p, &[], &mut rec);
            assert!(t0.elapsed() < Duration::from_secs(20), "the hand-over never caught up");
        }
        assert!(!view.meshes_paused, "the workers go on");
        assert!(view.queued.is_empty());
    }

    /// LOD memory audit M10: a plan that lists what the applied one did changes nothing: no node is checked or flipped again and the walk's generation stays.
    #[test]
    fn a_plan_equal_to_the_applied_one_changes_no_readiness() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, -2, 2, -2, 2, 8);
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = params(300.0, None);
        settle(&mut view, &mut rec, (0.0, 0.0), &p);
        let (generation, plans, flips, unready) = (view.ready_generation(), view.stats().plans, view.stats().ready_flips, rec.unready.len());
        let ready_before = rec.ready.clone();
        view.dirty = true;
        let later = Instant::now() + Duration::from_secs(5);
        let t0 = Instant::now();
        loop {
            view.update(later, (0.0, 0.0), &p, &[], &mut rec);
            if view.stats().plans > plans && !view.plan_in_flight {
                break;
            }
            assert!(t0.elapsed() < Duration::from_secs(20), "no plan came back");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(view.ready_generation(), generation, "the same plan: the same generation");
        assert_eq!((view.stats().ready_flips, rec.unready.len()), (flips, unready));
        assert_eq!(rec.ready, ready_before);
        assert!(view.touched.is_empty() && !view.check_all, "nothing was left to check");
    }

    /// LOD memory audit M2 (gated, a server fills the cache): the nodes of an evicted region file are asked for again, with no held version.
    #[test]
    fn an_evicted_region_makes_the_nodes_in_it_asked_for_again() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        let mut view = LodView::new(ing.store_handle());
        view.set_gated(true);
        let mut rec = Rec::default();
        let p = params(150.0, None);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |v, _| v.stats().wanted_nodes > 0);
        let nodes = view.plan_nodes();
        put_ground(&ing, 0, 0, 0, 0, 0, 8);
        for n in &nodes {
            view.node_landed(*n);
        }
        let origin = Node { level: 0, x: 0, z: 0 };
        let key = SectionKey::new(0, 0, 0, 0, 0);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |_, r| r.ready.contains(&origin) && r.uploads.contains(&key));
        assert!(view.asks(&|_| false, 10_000).is_empty(), "everything is answered");
        // the budget deletes the file the origin lives in
        let region = key.region();
        view.note_evicted(&[region], 0);
        let asks = view.asks(&|_| false, 10_000);
        assert!(asks.iter().any(|a| a.0 == origin && a.1 == 0), "the origin is asked for again, nothing held");
        assert!(asks.iter().all(|a| SectionKey::new(0, a.0.level, a.0.x, 0, a.0.z).region() == region), "only the nodes of that file");
        assert!(!view.answered.contains(&origin) && !view.landed.contains_key(&origin));
        // another dimension's file, or none: nothing happens
        let before = view.asks(&|_| false, 10_000).len();
        view.note_evicted(&[RegionId { dim: 1, x: 0, z: 0 }], 0);
        view.note_evicted(&[], 0);
        assert_eq!(view.asks(&|_| false, 10_000).len(), before);
        // the server answers again
        view.node_landed(origin);
        assert!(!view.asks(&|_| false, 10_000).iter().any(|a| a.0 == origin));
    }

    /// LOD memory audit M2: a node that was ready and empty and whose file the budget deleted is not "ready and empty" (a hole in the coarse fallback): the node
    /// is not ready until a plan lists its sections again.
    #[test]
    fn an_evicted_empty_node_is_not_ready_until_its_sections_are_back() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = params(150.0, None);
        let origin = Node { level: 0, x: 0, z: 0 };
        let key = SectionKey::new(0, 0, 0, 0, 0);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |_, r| r.ready.contains(&origin));
        assert!(view.evicted_nodes.is_empty());
        view.note_evicted(&[key.region()], 0);
        view.update(Instant::now(), (0.0, 0.0), &p, &[], &mut rec);
        assert!(!rec.ready.contains(&origin), "no longer ready and empty");
        assert!(rec.unready.contains(&origin));
        // the data is back (the ingest reports the section as changed): a plan lists it, the section is meshed and the node is ready again
        put_ground(&ing, 0, 0, 0, 0, 0, 8);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[key], |v, r| r.ready.contains(&origin) && r.uploads.contains(&key) && !v.evicted_nodes.contains(&origin));
    }

    /// M2, with a server filling the cache: the re-ask of an evicted node is answered with nothing (it is empty for good): the node is ready again, not a hole for ever.
    #[test]
    fn an_evicted_node_the_server_answers_with_nothing_is_ready_again() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        let mut view = LodView::new(ing.store_handle());
        view.set_gated(true);
        let mut rec = Rec::default();
        let p = params(150.0, None);
        let origin = Node { level: 0, x: 0, z: 0 };
        let key = SectionKey::new(0, 0, 0, 0, 0);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |v, _| v.stats().wanted_nodes > 0);
        view.node_landed(origin);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |_, r| r.ready.contains(&origin));
        view.note_evicted(&[key.region()], 0);
        view.update(Instant::now(), (0.0, 0.0), &p, &[], &mut rec);
        assert!(!rec.ready.contains(&origin), "evicted: not ready until the server answers again");
        assert!(view.asks(&|_| false, 10_000).iter().any(|a| a.0 == origin), "asked for again");
        view.node_landed(origin);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |v, r| r.ready.contains(&origin) && !v.evicted_nodes.contains(&origin));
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

    /// CLI-CPU-SMALL: the ring's one walk over the leaves gives the answer of `column_ready` for every column, on random plans (also with leaves of
    /// different levels over the same ground, nodes with no data, incomplete nodes and unready ancestors).
    #[test]
    fn the_leaf_walk_agrees_with_the_column_walk_on_random_plans() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = |m: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % m
        };
        let mut view = LodView::new(ing.store_handle());
        let mut ready_seen = 0usize;
        for round in 0..40 {
            view.leaves.clear();
            view.wanted.clear();
            view.node_index.clear();
            view.full_nodes.clear();
            view.ready_nodes.clear();
            let count = 1 + next(30) as usize;
            let mut nodes = Vec::new();
            for _ in 0..count {
                let level = next(8) as u8; // (levels above the top are no leaves to the walk, and must stay so)
                let spread = 3i64 + 40 / (1 + level as i64);
                nodes.push(Node { level, x: next(spread as u64 * 2) as i32 - spread as i32, z: next(spread as u64 * 2) as i32 - spread as i32 });
            }
            for n in &nodes {
                // (a random subset of leaves; the others are only wanted nodes, as the ancestors are)
                if next(10) < 8 {
                    view.leaves.insert(*n);
                }
                let sections = if next(6) == 0 { Vec::new() } else { vec![SectionKey::new(0, n.level, n.x, 0, n.z)] };
                let i = view.wanted.len();
                view.wanted.push((*n, sections));
                view.node_index.insert(*n, i);
                if next(10) < 8 {
                    view.full_nodes.insert(*n);
                }
                for l in n.level..=7 {
                    // (the ancestors: mostly ready)
                    if next(10) < 9 {
                        view.ready_nodes.insert(Node { level: l, x: n.x >> (l - n.level), z: n.z >> (l - n.level) });
                    }
                }
            }
            let window = (-70 + next(30) as i32, 20 + next(60) as i32, -60 + next(20) as i32, 30 + next(50) as i32);
            let grid = view.ready_columns(window);
            let (w, h) = (window.1 - window.0 + 1, window.3 - window.2 + 1);
            assert_eq!(grid.len(), (w * h) as usize);
            for cz in window.2..=window.3 {
                for cx in window.0..=window.1 {
                    let got = grid[((cz - window.2) * w + (cx - window.0)) as usize];
                    assert_eq!(got, view.column_ready(cx, cz), "round {round} column ({cx}, {cz})");
                    ready_seen += usize::from(got);
                }
            }
        }
        assert!(ready_seen > 0, "the plans had ready columns to compare");
        assert!(view.ready_columns((3, 2, 0, 5)).is_empty(), "an empty window");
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
    fn a_change_deep_inside_a_section_meshes_it_alone_and_a_note_without_reach_meshes_its_neighbours_too() {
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
        let east = SectionKey::new(0, 0, 1, 0, 0);
        let count = |rec: &Rec, key: SectionKey| rec.uploads.iter().filter(|u| **u == key).count();
        assert!(count(&rec, k) >= 1 && count(&rec, east) >= 1);
        let hole = |y: usize| {
            let mut dense = ground(k, 8).to_dense();
            dense[voxel::index(16, y, 16)] = voxel::pack(0, 1, 0xF0);
            Section::from_voxels(k, Source::Real, 2, dense, mc_core::lod_vox::class_table())
        };
        // a hole in the middle of the stone, the note says no neighbour is reached: the section is sent again, the one beside it is not
        let (k0, e0) = (count(&rec, k), count(&rec, east));
        ing.store().put(&hole(3)).unwrap();
        view.note_reach(&[(k, 0)]);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[k], |_, r| count(r, k) > k0);
        std::thread::sleep(Duration::from_millis(150));
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], ready);
        assert_eq!(count(&rec, east), e0, "the neighbour's mesh cannot have changed");
        // the same without a note about reach: every resident neighbour is meshed again with it (the mesh job's input holds the section's content; PT22 KEEP: the neighbour's
        // mesh comes out the same here, and what is the same is not sent to the renderer again)
        let (k1, e1, j1) = (count(&rec, k), count(&rec, east), view.stats().mesh_jobs);
        let mut dense = hole(3).to_dense();
        dense[voxel::index(16, 4, 16)] = voxel::pack(0, 1, 0xF0);
        ing.store().put(&Section::from_voxels(k, Source::Real, 3, dense, mc_core::lod_vox::class_table())).unwrap();
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[k], |v, r| count(r, k) > k1 && v.stats().mesh_jobs >= j1 + 2 && v.stats().queued == 0);
        assert_eq!(count(&rec, east), e1, "the same mesh is not sent twice");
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

    /// LOD-ATOMIC (was the diagnosis test `diag_a_new_section_above_leaves_a_ready_column_without_its_top`, mechanism C): a section that appears ABOVE a resident one.
    /// The one below is meshed again with its top culled against the new data, so the new section must be meshed at once (not at the next plan) and both must reach the
    /// target in ONE batch: no step at which the column is ready, the lower section is culled and the new one is not drawn (a see-through hole into the ground).
    #[test]
    fn a_new_section_above_a_ready_column_is_meshed_at_once_and_uploads_with_the_one_below() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, -2, 2, -2, 2, 32);
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = params(300.0, None);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], settled);
        let (a, up) = (SectionKey::new(0, 0, 0, 0, 0), SectionKey::new(0, 0, 0, 1, 0));
        let node = Node::of_key(a);
        assert!(rec.ready.contains(&node) && !view.is_resident(up));
        let before = rec.uploads.iter().filter(|u| **u == a).count();
        let batches = rec.batches.len();
        ing.store().put(&ground(up, 4)).unwrap();
        // (the first update after the change: both are asked for at once; before, `up` waited for a plan)
        view.update(Instant::now(), (0.0, 0.0), &p, &[up], &mut rec);
        assert!(view.queued.contains(&a) || view.pending_meshes.contains_key(&a), "the section below is meshed again at once");
        assert!(view.queued.contains(&up) || view.pending_meshes.contains_key(&up), "the new section is meshed at once, not at the next plan");
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |_, r| r.uploads.iter().filter(|u| **u == a).count() > before);
        assert!(view.is_resident(up), "when the lower section is re-uploaded, the new one is there too");
        assert!(rec.ready.contains(&node), "the node stayed ready");
        let batch = rec.batches[batches..].iter().find(|b| b.contains(&a)).expect("the re-meshed section went in a batch");
        assert!(batch.contains(&up), "in the same batch as the new section: {batch:?}");
        // the lower mesh has no top faces (they are culled against the new data): that is why the two must arrive together
        let table = mc_core::lod_vox::class_table();
        let (sa, su) = (ground(a, 32), ground(up, 4));
        let mut sides: [Option<&Section>; 6] = [None; 6];
        sides[mc_lod::mesh::FACE_UP as usize] = Some(&su);
        let m = mc_lod::mesh::mesh_section(&sa, &Neighbors { sides }, table, &|_, _| false);
        assert_eq!(m.solid.iter().filter(|&&q| mc_lod::mesh::unpack_quad(q).5 == mc_lod::mesh::FACE_UP).count(), 0, "a's top is culled against the new section");
    }

    /// LOD-ATOMIC: a group's finished mesh waits for the members whose job is still out, and a group never waits forever.
    #[test]
    fn the_finished_meshes_of_a_group_wait_for_each_other_and_a_lone_result_goes_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        let mut view = LodView::new(ing.store_handle());
        let (a, b) = (SectionKey::new(0, 0, 0, 0, 0), SectionKey::new(0, 0, 0, 1, 0));
        view.form_group(vec![a]);
        assert!(view.groups.is_empty(), "one section is no group");
        view.form_group(vec![a, b]);
        let gid = view.group_of[&a];
        assert_eq!(view.group_of[&b], gid);
        // b's job is out, a's result is in: a waits
        view.queued.insert(a);
        view.queued.insert(b);
        view.pending_meshes.insert(a, MeshResult { key: a, version: 1, mesh: None, thread: String::new(), ns: 0, seq: 0, made_from: 0, unchanged: false });
        assert!(view.group_waits(gid, a), "b has not finished");
        assert!(!view.group_waits(gid, b), "a has: nothing for b to wait for");
        view.queued.remove(&b);
        assert!(!view.group_waits(gid, a), "b is no longer asked for (dropped or done)");
        view.queued.insert(b);
        view.groups.get_mut(&gid).unwrap().since = Instant::now() - GROUP_MAX_HOLD - Duration::from_millis(1);
        assert!(!view.group_waits(gid, a), "after the hold time the group goes as it is");
        // a member that was put in a newer group does not hold the old one
        view.groups.get_mut(&gid).unwrap().since = Instant::now();
        view.form_group(vec![b, SectionKey::new(0, 0, 0, 2, 0)]);
        assert!(!view.group_waits(gid, a), "b belongs to another group now");
    }

    /// LOD-SIDEBUF: a section without a plane slot is meshed WITH its light in the merge key (and has no plane); a section with the plane merges the faces the plane
    /// lights whatever their baked light (fewer quads). Before, the plane's key was used with no plane in the renderer for the sections that did not fit its buffer:
    /// merged quads then carried the light of one face for all (the "nearby chunks with bad lighting").
    #[test]
    fn a_section_without_a_plane_slot_gets_its_light_in_the_merge_key() {
        set_plane_merge(true);
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        let key = SectionKey::new(0, 0, 3, 0, 3);
        let table = mc_core::lod_vox::class_table();
        let mut v = vec![0u32; mc_lod::SECTION_VOLUME];
        for y in 0..8 {
            for z in 0..32 {
                for x in 0..32 {
                    v[voxel::index(x, y, z)] = voxel::pack(STONE << 4, 1, 0xF0);
                }
            }
        }
        // (a sky light that falls off along x over the ground: every top face has a light of its own)
        for y in 8..32 {
            for z in 0..32 {
                for x in 0..32 {
                    v[voxel::index(x, y, z)] = voxel::pack(0, 0, 0xF0 | (x % 16) as u8);
                }
            }
        }
        ing.store().put(&Section::from_voxels(key, Source::Real, 1, v, table)).unwrap();
        let h = ing.store_handle();
        let with = mesh_job_with(&h, &SectionCache::default(), key, true).mesh.expect("a mesh");
        let without = mesh_job_with(&h, &SectionCache::default(), key, false).mesh.expect("a mesh");
        assert!(with.light.is_some(), "the plane comes with the plane's key");
        assert!(without.light.is_none(), "no plane without a slot for it");
        let tops = |m: &SectionMesh| -> Vec<u8> { m.solid.iter().map(|&q| mc_lod::mesh::unpack_quad(q)).filter(|q| q.5 == mc_lod::mesh::FACE_UP).map(|q| q.7).collect() };
        let (a, b) = (tops(&with), tops(&without));
        assert!(a.len() < b.len(), "the plane merges the top faces across the light gradient ({} quads against {})", a.len(), b.len());
        let mut lights = b.clone();
        lights.sort_unstable();
        lights.dedup();
        assert!(lights.len() >= 16, "without the plane every light of the gradient has quads of its own: {lights:?}");
        // a level above the smoothed ones, or a section outside the zone, is meshed as the second kind whatever the caller says
        assert!(mesh_job_with(&h, &SectionCache::default(), key, true).version != mesh_job_with(&h, &SectionCache::default(), key, false).version, "the key is part of the mesh's version");
    }

    /// LOD-SIDEBUF: which sections ask for a plane: level 0 within `PLANE_REACH` of the real chunks' rectangle, nothing else.
    #[test]
    fn only_level_zero_sections_near_the_real_chunks_ask_for_a_plane() {
        let z = zone_of(Some((0, 0, 384, 384)), (0.0, 0.0));
        assert_eq!(z, [-PLANE_REACH, -PLANE_REACH, 384 + PLANE_REACH, 384 + PLANE_REACH]);
        assert!(zone_has(z, SectionKey::new(0, 0, 5, 0, 5)), "under the real chunks");
        assert!(zone_has(z, SectionKey::new(0, 0, 15, 0, 3)), "x 480..512: within 128 blocks of the edge");
        assert!(!zone_has(z, SectionKey::new(0, 0, 17, 0, 3)), "x 544: beyond");
        assert!(!zone_has(z, SectionKey::new(0, 0, -5, 0, 0)), "-160..-128 ends where the zone begins");
        assert!(zone_has(z, SectionKey::new(0, 0, -4, 0, 0)), "-128..-96 is inside it");
        assert!(!zone_has(z, SectionKey::new(0, 1, 5, 0, 5)), "level 1 keeps the baked light");
        let none = zone_of(None, (1000.0, -50.0));
        assert!(zone_has(none, SectionKey::new(0, 0, 31, 0, -2)) && !zone_has(none, SectionKey::new(0, 0, 0, 0, 0)));
    }

    /// LOD-SIDEBUF: the renderer refused a section for want of a plane slot: it is meshed again without a plane (what the renderer drew of it stays), now and later.
    #[test]
    fn a_plane_refusal_meshes_the_section_again_without_the_plane_and_keeps_it_so() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, -2, 2, -2, 2, 8);
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = params(300.0, None);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], settled);
        let k = SectionKey::new(0, 0, 0, 0, 0);
        let uploads = rec.uploads.iter().filter(|u| **u == k).count();
        rec.to_no_plane.push(k);
        view.update(Instant::now(), (0.0, 0.0), &p, &[], &mut rec);
        assert!(view.is_resident(k), "the section is not dropped: the renderer keeps what it had");
        assert!(rec.ready.contains(&Node::of_key(k)), "the node stays ready");
        assert!(!plane_wanted(k), "from now on it is meshed without a plane");
        assert_eq!(view.stats().no_plane, 1);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |_, r| r.uploads.iter().filter(|u| **u == k).count() > uploads);
        clear_no_plane();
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

    fn node_of_key(x: i32, z: i32) -> Node {
        Node { level: 0, x, z }
    }

    /// V2-2: what the horizon calls hidden is meshed after everything in view (one worker: the pool's order is the order of the uploads), and is still
    /// all there in the end: the field only orders, it never drops.
    #[test]
    fn hidden_land_is_meshed_after_what_is_in_view_and_is_never_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, -4, 4, -4, 4, 8);
        let mut view = LodView::new(ing.store_handle());
        let hidden: Vec<(Node, Vis)> = (-4..=4).flat_map(|z| (0..=4).map(move |x| (node_of_key(x, z), Vis::Hidden))).collect();
        let near: Vec<(Node, Vis)> = (-4..=4).map(|z| (node_of_key(-1, z), Vis::Near)).collect();
        // (underground: one mesh worker, so the pool's priority order is the order of the uploads)
        view.horizon.inject(&hidden, true);
        view.horizon.inject(&near, true);
        let mut rec = Rec::default();
        let p = params(300.0, None);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |v, _| {
            let s = v.stats();
            s.wanted_nodes > 0 && s.waiting_nodes == 0 && s.queued == 0
        });
        let rank = |k: &SectionKey| match view.horizon.class(Node::of_key(*k)) {
            Vis::Seen => 0,
            Vis::Near => 1,
            Vis::Hidden => 2,
        };
        let classes: Vec<i32> = rec.uploads.iter().filter(|k| k.level() == 0).map(rank).collect();
        assert!(classes.contains(&0) && classes.contains(&1) && classes.contains(&2), "{classes:?}");
        // (the first jobs start the moment they are submitted, before the rest of the plan is in the queue and before the one-worker limit applies: they may be out of order)
        // (LOD-ORDER: the ring first, the horizon class only inside a ring: rings never go back, and inside one ring seen, then near, then hidden)
        let ringed: Vec<(u16, i32)> = rec.uploads.iter().filter(|k| k.level() == 0).map(|k| (view.rings.ring_of(Node::of_key(*k)), rank(k))).collect();
        assert!(ringed[8..].windows(2).all(|w| w[0].0 < w[1].0 || (w[0].0 == w[1].0 && w[0].1 <= w[1].1)), "ring by ring, in a ring seen, then near, then hidden: {ringed:?}");
        let all: HashSet<SectionKey> = (-4..=4).flat_map(|z| (-4..=4).map(move |x| SectionKey::new(0, 0, x, 0, z))).collect();
        assert!(all.iter().all(|k| rec.live.contains(k)), "every section of every class is resident in the end");
        assert!(rec.removes.is_empty(), "nothing was dropped");
    }

    #[test]
    fn the_underground_refines_with_one_mesh_worker_and_the_surface_gets_them_all_back() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = params(300.0, None);
        let full = view.mesh_limit;
        assert_eq!(full, usize::MAX);
        view.horizon.inject(&[], true);
        view.update(Instant::now(), (0.0, 0.0), &p, &[], &mut rec);
        assert_eq!(view.mesh_limit, 1);
        assert!(view.underground());
        view.horizon.inject(&[], false);
        view.update(Instant::now(), (0.0, 0.0), &p, &[], &mut rec);
        assert_eq!(view.mesh_limit, usize::MAX);
    }

    #[test]
    fn the_seed_source_is_asked_for_the_base_first_then_what_is_in_view_then_hidden_land() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        let mut view = LodView::new(ing.store_handle());
        view.horizon.inject(&[(Node { level: 0, x: 5, z: 5 }, Vis::Hidden), (Node { level: 1, x: 3, z: 3 }, Vis::Near)], false);
        let mut nodes = vec![(0u8, 5, 5), (0, 1, 1), (1, 3, 3), (4, 0, 0), (2, 9, 9), (0, 0, 1)];
        view.order_seed_asks(&mut nodes, (0, 0));
        assert_eq!(nodes, vec![(4, 0, 0), (2, 9, 9), (0, 0, 1), (0, 1, 1), (1, 3, 3), (0, 5, 5)]);
        // in front of the eye before behind it, at the same class and level (yaw 0 looks along +z)
        view.set_look((0.0, 90.0, 0.0), 0.0);
        let mut nodes = vec![(0u8, 0, -6), (0, 0, 8), (0, 0, 3), (0, 0, -5)];
        view.order_seed_asks(&mut nodes, (0, 0));
        assert_eq!(nodes[0], (0, 0, 3));
        assert_eq!(nodes[1], (0, 0, 8));
        assert!(nodes[2..].contains(&(0, 0, -5)) && nodes[2..].contains(&(0, 0, -6)));
    }

    /// A gated view (a cache the seed fills) with the plan of an empty cache applied: every node is unanswered.
    fn unanswered_view(max: f64) -> (tempfile::TempDir, LodIngest, LodView) {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        let mut view = LodView::new(ing.store_handle());
        view.set_gated(true);
        let mut rec = Rec::default();
        let p = params(max, None);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |v, _| v.stats().wanted_nodes > 0 && !v.plan_in_flight);
        (dir, ing, view)
    }

    /// LOD-ORDER (user 2026-11-25): the seed asks go ring by ring (PT22: the two nearest rings, then the coarse base); a ring is asked only once the one before is 95 % seeded. A simulated fill
    /// (the workers answer 7 asks at a time): no ask of ring r + 1 comes before ring r is 95 % seeded, and every node is asked in the end.
    #[test]
    fn the_seed_asks_go_ring_by_ring_and_no_ring_starts_before_the_one_before_is_95_percent_ready() {
        let (_d, _ing, mut view) = unanswered_view(1280.0);
        assert!(view.rings.count() > 3, "{} rings", view.rings.count());
        let first = view.seed_asks((0, 0), usize::MAX, None);
        // (PT22: the nearest ring is asked first, not the base: the base is one more ring after the two nearest)
        assert!(!first.is_empty() && first.iter().all(|(n, _)| n.0 < crate::lod_order::BASE_LEVEL && view.rings.ring_of(Node { level: n.0, x: n.1, z: n.2 }) == 0), "only ring 0 is asked first: {:?}", &first[..first.len().min(8)]);
        let total = view.asks(&|_| false, usize::MAX).len();
        let mut answered = 0;
        let mut steps = 0;
        loop {
            let asks = view.seed_asks((0, 0), 7, None);
            if asks.is_empty() {
                break;
            }
            let fill = view.ring_fill();
            let mut last_ring = 0;
            for (n, quick) in &asks {
                assert!(!quick, "no quick flags without a populating source");
                let r = view.rings.ring_of(Node { level: n.0, x: n.1, z: n.2 }) as usize;
                if r > 0 {
                    let (have, nodes) = fill[r - 1];
                    assert!(have * 100 >= nodes * 95, "ring {r} asked with ring {} at {have} of {nodes}", r - 1);
                }
                assert!(r >= last_ring, "the asks go outward: ring {r} after {last_ring}");
                last_ring = r;
            }
            for (n, _) in asks {
                view.node_landed(Node { level: n.0, x: n.1, z: n.2 });
                answered += 1;
            }
            steps += 1;
            assert!(steps < 100_000);
        }
        assert_eq!(answered, total, "every node is asked once");
        assert!(view.ring_fill().iter().all(|&(have, nodes)| have == nodes), "every ring is seeded");
    }

    /// LOD-ORDER (user 2026-11-25, "quick land, then details"): with a populating source the near nodes are asked as the quick land first; once a node's quick land is in,
    /// its populated version is asked, sorted [`POPULATE_LAG`] rings out, so no ring waits for population.
    #[test]
    fn a_near_node_is_asked_as_the_quick_land_first_and_its_populated_version_after() {
        let (_d, _ing, mut view) = unanswered_view(1280.0);
        let mut quick_done: HashSet<(u8, i32, i32)> = HashSet::new();
        // fill until a near node is asked
        let near = loop {
            let asks = view.seed_asks((0, 0), 7, Some(&quick_done));
            assert!(!asks.is_empty(), "stuck");
            assert!(asks.iter().all(|&(n, quick)| quick == (n.0 <= 1)), "level 0 and 1 are the quick land, the rest has one making: {asks:?}");
            if let Some(&(n, _)) = asks.iter().find(|a| a.0 .0 <= 1) {
                break n;
            }
            for (n, _) in asks {
                view.node_landed(Node { level: n.0, x: n.1, z: n.2 });
            }
        };
        // its quick land lands: the populated version is asked next (the node stays answered, stale: what is drawn stays)
        let node = Node { level: near.0, x: near.1, z: near.2 };
        view.node_landed(node);
        view.node_stale(node);
        quick_done.insert(near);
        let asks = view.seed_asks((0, 0), usize::MAX, Some(&quick_done));
        let at = asks.iter().position(|a| a.0 == near).expect("the populated pass is asked");
        assert!(!asks[at].1, "the populated version, not the quick land");
        let ring = view.rings.ring_of(node);
        for (i, &(n, quick)) in asks.iter().enumerate() {
            let r = view.rings.ring_of(Node { level: n.0, x: n.1, z: n.2 });
            if quick && r < ring + crate::lod_order::POPULATE_LAG {
                assert!(i < at, "a quick ask of ring {r} comes before the populated pass of ring {ring}");
            }
        }
        // ... and it is still answered for the readiness of the rings (the next ring does not wait for it)
        assert!(view.ring_fill()[ring as usize].0 > 0);
    }

    /// LOD-ORDER: the mesh queue's priority puts the ring above the horizon class: a hidden node of a near ring goes before a seen node of a far ring.
    #[test]
    fn the_mesh_priority_puts_the_ring_above_the_horizon_class_and_the_distance_inside_it() {
        let (_d, _ing, mut view) = unanswered_view(1280.0);
        let mut leaves: Vec<Node> = view.plan_leaves.iter().copied().filter(|n| n.level < crate::lod_order::BASE_LEVEL).collect();
        leaves.sort_by(|a, b| a.distance(0.0, 0.0).total_cmp(&b.distance(0.0, 0.0)));
        let (near, far) = (leaves[0], *leaves.last().unwrap());
        assert!(view.rings.ring_of(near) < view.rings.ring_of(far));
        view.horizon.inject(&[(near, Vis::Hidden)], false);
        let key = |n: Node| SectionKey::new(0, n.level, n.x, 0, n.z);
        assert!(view.prio_of(key(near), (0.0, 0.0)) < view.prio_of(key(far), (0.0, 0.0)), "a hidden near-ring node before a seen far-ring one");
        // (PT22: the two nearest rings before the base, the base before every ring after it)
        let base = view.wanted.iter().map(|(n, _)| *n).find(|n| n.level >= crate::lod_order::BASE_LEVEL).expect("a base node");
        assert!(view.rings.ring_of(near) < view.rings.base_ring() && view.rings.ring_of(far) > view.rings.base_ring());
        assert!(view.prio_of(key(near), (0.0, 0.0)) < view.prio_of(key(base), (0.0, 0.0)));
        assert!(view.prio_of(key(base), (0.0, 0.0)) < view.prio_of(key(far), (0.0, 0.0)));
    }

    #[test]
    fn a_node_seen_a_moment_ago_stays_seen_for_five_seconds() {
        use crate::lod_horizon::{Applied, HorizonCtl, HYSTERESIS};
        let t0 = Instant::now();
        let a = Applied { vis: Vis::Hidden, last_seen: Some(t0) };
        assert_eq!(HorizonCtl::effective(&a, t0 + Duration::from_secs(1)), Vis::Seen);
        assert_eq!(HorizonCtl::effective(&a, t0 + HYSTERESIS + Duration::from_millis(1)), Vis::Hidden);
        assert_eq!(HorizonCtl::effective(&Applied { vis: Vis::Near, last_seen: None }, t0), Vis::Near);
    }

    /// V2-2: the classes come from the seed's heights on the horizon worker; a world without a seed classifies nothing (all `Seen`).
    #[test]
    fn the_horizon_classes_the_fine_nodes_of_the_plan_from_the_seed_heights() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        let mut view = LodView::new(ing.store_handle());
        view.set_look((8.0, 120.0, 8.0), 0.0);
        let mut rec = Rec::default();
        let p = params(600.0, None);
        // no seed: nothing is classified
        for _ in 0..20 {
            view.update(Instant::now(), (8.0, 8.0), &p, &[], &mut rec);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(view.stats().horizon.sweeps, 0);
        // (the horizon is off unless `MC_LOD_HORIZON=1`: the test turns it on for this view)
        view.horizon.set_seed(Some(mc_core::lod_seed::SeedInfo::vanilla(1)));
        let t0 = Instant::now();
        loop {
            view.update(Instant::now(), (8.0, 8.0), &p, &[], &mut rec);
            let h = view.stats().horizon;
            if h.sweeps > 0 {
                assert!(h.tiles >= 1, "the field has tiles: {h:?}");
                assert_eq!(h.seen + h.near + h.hidden, view.wanted.iter().filter(|(n, _)| n.level < crate::lod_horizon::HIDDEN_LEVEL).count(), "every fine node has a class: {h:?}");
                break;
            }
            assert!(t0.elapsed() < Duration::from_secs(60), "no sweep: {:?}", view.stats());
            std::thread::sleep(Duration::from_millis(5));
        }
        // clearing forgets the field
        view.clear(&mut rec);
        assert_eq!(view.stats().horizon.tiles, 0);
    }

    /// V2-2 bench (`MC_LOD_BENCH=1`, release, on a VM; `MC_LOD_V22=0` is the A side): a join of a single-player world, headless: the seed source, the view
    /// and a recording target, ticked at 20 Hz like the game. Prints the time until the plan is sharp (all nodes answered, meshed, resident) and until
    /// what the horizon calls seen is, the frame thread's ns per tick, and the workers' wall ms. The result goes in the panic message so a summary run shows it.
    /// `MC_LOD_BENCH_CHUNKS` (default 48), `MC_LOD_BENCH_GROUND=1` puts the eye 2 blocks over the ground instead of 100 up.
    #[test]
    fn lod_refine_bench() {
        if std::env::var("MC_LOD_BENCH").ok().as_deref() != Some("1") {
            return;
        }
        use mc_core::lod_seed::{Sampler, SeedInfo};
        use mc_core::lod_seed_src::{thread_count, SeedSource};
        let chunks: f64 = std::env::var("MC_LOD_BENCH_CHUNKS").ok().and_then(|v| v.parse().ok()).unwrap_or(48.0);
        let ground = std::env::var("MC_LOD_BENCH_GROUND").ok().as_deref() == Some("1");
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        let info = SeedInfo::vanilla(1);
        let eye_y = if ground {
            let h = Sampler::new(&info).unwrap().heights(4, 0, 0);
            f64::from(h[0].1) + 3.6
        } else {
            100.0
        };
        let eye = (8.0, eye_y, 8.0);
        let logical = std::thread::available_parallelism().map_or(1, |n| n.get());
        let src = SeedSource::start(info.clone(), ing.seed_sink(), thread_count(0, logical), Duration::ZERO).unwrap();
        let mut view = LodView::new(ing.store_handle());
        view.set_gated(true);
        view.sync_horizon_seed(Some(1), &Some(info));
        let p = params(chunks * 16.0, None);
        let mut rec = Rec::default();
        let (mut ticks, mut frame_ns, mut worst_ns, mut stable, mut stable_view) = (0u64, 0u128, 0u128, 0u32, 0u32);
        let mut seed_part_ns = 0u128;
        let (mut t_all, mut t_view) = (None, None);
        let start = Instant::now();
        let center = (0i32, 0i32);
        let mut next = start;
        let mut lines: Vec<String> = Vec::new();
        // (LOD-ORDER: the near nodes made as the quick land; the ring a ring's fill time is reported for: seconds until each ring's nodes are all answered)
        let mut quick_done: HashSet<(u8, i32, i32)> = HashSet::new();
        let two_phase = src.populates() && v22();
        let mut ring_t: Vec<Option<f64>> = Vec::new();
        loop {
            let t = Instant::now();
            view.set_look(eye, 0.0);
            for (dim, level, x, z) in ing.take_remote_done() {
                if dim == 0 {
                    view.node_landed(Node { level, x, z });
                    if two_phase && level <= 1 && quick_done.insert((level, x, z)) {
                        view.node_stale(Node { level, x, z });
                    }
                }
            }
            rec.per_call = 0;
            view.update(t, (eye.0, eye.2), &p, &[], &mut rec);
            let upd_ns = t.elapsed().as_nanos();
            ticks += 1;
            let unanswered: Vec<Node> = view.asks(&|_| false, usize::MAX).into_iter().map(|(n, _)| n).collect();
            let seed_t = Instant::now();
            if ticks % if v22() { 8 } else { 4 } == 0 {
                let asks = if v22() { 1500 } else { 256 };
                let items = view.seed_asks(center, asks, two_phase.then_some(&quick_done));
                src.want_modes(&items);
                // (the seconds each ring was first all seeded)
                let counts = view.ring_fill();
                ring_t.resize(counts.len(), None);
                for (k, &(seeded, total)) in counts.iter().enumerate() {
                    if ring_t[k].is_none() && seeded == total {
                        ring_t[k] = Some(start.elapsed().as_secs_f64());
                    }
                }
                src.set_limit(if view.underground() { 1 } else { src.threads() });
            }
            seed_part_ns += seed_t.elapsed().as_nanos();
            let spent = upd_ns + seed_t.elapsed().as_nanos();
            frame_ns += spent;
            worst_ns = worst_ns.max(spent);
            let s = view.stats();
            let all_ok = s.wanted_nodes > 0 && unanswered.is_empty() && s.waiting_nodes == 0 && s.queued == 0;
            let view_ok = s.wanted_nodes > 0 && unanswered.iter().all(|n| view.horizon.class(*n) == Vis::Hidden) && s.waiting_view == 0;
            stable = if all_ok { stable + 1 } else { 0 };
            stable_view = if view_ok { stable_view + 1 } else { 0 };
            // (a hold of 2 s: a plan lists the newest sections up to a second after they landed; the time is the start of the hold)
            if stable_view >= 40 && t_view.is_none() {
                t_view = Some(start.elapsed().as_secs_f64() - 2.0);
            }
            if stable >= 40 {
                t_all = Some(start.elapsed().as_secs_f64() - 2.0);
                break;
            }
            if ticks % 100 == 0 {
                lines.push(format!("t {:.0}s wanted {} unanswered {} waiting {} view_waiting {} queued {} resident {} uploads {} horizon {:?}", start.elapsed().as_secs_f64(), s.wanted_nodes, unanswered.len(), s.waiting_nodes, s.waiting_view, s.queued, s.resident, s.uploads, s.horizon.hidden));
            }
            if start.elapsed() > Duration::from_secs(170) {
                break;
            }
            next += Duration::from_millis(50);
            if let Some(d) = next.checked_duration_since(Instant::now()) {
                std::thread::sleep(d);
            }
        }
        let s = view.stats();
        let st = src.stats();
        let up_per_s = s.uploads as f64 / start.elapsed().as_secs_f64();
        panic!(
            "[lodrefine-result] ring_fill_s={:?} v22={} chunks={} eye_y={:.0} threads(seed)={} mesh_workers={}: sharp_all={:?} s, sharp_view={:?} s | frame thread {} us a tick (worst {} us) over {} ticks | mesh workers {} ms, seed gen {} ms ({} nodes), horizon {} ms in {} sweeps, tiles {} | nodes seen/near/hidden {}/{}/{} | {} resident, {:.0} uploads/s | frame thread ms in apply_plan {} / horizon {} / uploads {} / ready {} | seed part of the tick {} ms\n{}",
            ring_t.iter().map(|t| t.map(|t| (t * 10.0).round() / 10.0)).collect::<Vec<_>>(),
            v22(),
            chunks,
            eye_y,
            src.threads(),
            mesh_workers(logical),
            t_all,
            t_view,
            frame_ns / u128::from(ticks) / 1000,
            worst_ns / 1000,
            ticks,
            s.mesh_ns / 1_000_000,
            st.gen_ns / 1_000_000,
            st.made,
            s.horizon.total_ns / 1_000_000,
            s.horizon.sweeps,
            s.horizon.tiles,
            s.horizon.seen,
            s.horizon.near,
            s.horizon.hidden,
            s.resident,
            up_per_s,
            s.prof[0] / 1_000_000,
            s.prof[1] / 1_000_000,
            s.prof[2] / 1_000_000,
            s.prof[3] / 1_000_000,
            seed_part_ns / 1_000_000,
            lines.join("\n")
        );
    }

    /// V2-2 bench (`MC_LOD_BENCH=1`): how much of the fine plan the horizon calls hidden on seed terrain, eyes 3.6 blocks over the ground at random places of
    /// three seeds (48 chunks of reach). The result goes in the panic message.
    #[test]
    fn lod_horizon_yield_bench() {
        if std::env::var("MC_LOD_BENCH").ok().as_deref() != Some("1") {
            return;
        }
        use mc_core::lod_seed::{Sampler, SeedInfo};
        use mc_lod::horizon::{self, HeightField, CELL, TILE};
        let reach = 768i64;
        let mut out = String::new();
        let (mut tot, mut hid, mut nea) = ([0u64; 24], [0u64; 24], [0u64; 24]);
        let mut names: Vec<String> = Vec::new();
        let (mut sweep_ns, mut sweeps, mut tile_ns, mut tiles) = (0u128, 0u64, 0u128, 0u64);
        let (mut above, mut eyes_n) = (0.0f64, 0.0f64);
        for (idx, (preset, variant, seed)) in [("vanilla", 0, 1i64), ("vanilla", 1, 1), ("more-mountains", 0, 1), ("more-mountains", 1, 1), ("grand-range", 0, 1), ("grand-range", 1, 1), ("grand-range", 0, 2), ("grand-range", 1, 2)].into_iter().enumerate() {
            let info = SeedInfo::preset(seed, preset).unwrap();
            let cfg = idx / 2;
            if idx % 2 == 0 {
                names.push(format!("{preset} s{seed}"));
            }
            let mut sampler = Sampler::new(&info).unwrap();
            let mut f = HeightField::new();
            for tz in -4..4 {
                for tx in -4..4 {
                    let t = Instant::now();
                    let mut tile = sampler.horizon_tile(tx, tz);
                    tile_ns += t.elapsed().as_nanos();
                    if variant == 1 {
                        for v in tile.lo.iter_mut() {
                            *v += 8;
                        }
                        for v in tile.hi.iter_mut() {
                            *v -= 40;
                        }
                    }
                    f.set_tile(tx, tz, tile);
                    tiles += 1;
                }
            }
            let mut r = 0x9E37_79B9u64 ^ seed as u64;
            for _ in 0..8 {
                // (the eye of the hilliest of 40 candidates: valleys and foot hills, where hiding can happen; the random eyes of before sit in the lowlands)
                let (mut ex, mut ez, mut best) = (0i64, 0i64, -1.0f64);
                for _ in 0..80 {
                    r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    let cx = ((r >> 33) % 1800) as i64 - 900;
                    r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    let cz = ((r >> 33) % 1800) as i64 - 900;
                    let (ccx, ccz) = (cx.div_euclid(16) as i32, cz.div_euclid(16) as i32);
                    let g = f32::from(f.cell(ccx, ccz).0 + 8) + 3.6;
                    let w = f.window(ccx, ccz, 50);
                    let share = w.lo.iter().filter(|&&v| f32::from(v) > g + 12.0).count() as f64 / w.lo.len() as f64;
                    if share > best {
                        (ex, ez, best) = (cx, cz, share);
                    }
                }
                let (ecx, ecz) = (ex.div_euclid(16) as i32, ez.div_euclid(16) as i32);
                let ground = f.cell(ecx, ecz).0 + 8;
                let eye = [(ex - i64::from(ecx) * 16) as f32, f32::from(ground) + 3.6, (ez - i64::from(ecz) * 16) as f32];
                let t = Instant::now();
                let win = f.window(ecx, ecz, 50);
                let hz = horizon::sweep(&win, eye);
                above += win.lo.iter().filter(|&&v| f32::from(v) > eye[1] + 12.0).count() as f64 / win.lo.len() as f64;
                eyes_n += 1.0;
                sweep_ns += t.elapsed().as_nanos();
                sweeps += 1;
                for level in 0..3u8 {
                    let size = 32i64 << level;
                    let (x0, x1, z0, z1) = ((ex - reach).div_euclid(size), (ex + reach).div_euclid(size), (ez - reach).div_euclid(size), (ez + reach).div_euclid(size));
                    for nz in z0..=z1 {
                        for nx in x0..=x1 {
                            let n = Node { level, x: nx as i32, z: nz as i32 };
                            let (a, b, c, d) = n.rect();
                            let hi = hz.hi_of_chunks(a >> 4, b >> 4, c >> 4, d >> 4);
                            let o = (i64::from(ecx) * i64::from(CELL), i64::from(ecz) * i64::from(CELL));
                            let rect = [(a - o.0) as f32, (b - o.1) as f32, (c - o.0) as f32, (d - o.1) as f32];
                            let k = level as usize + 3 * (variant + 2 * cfg);
                            tot[k] += 1;
                            match hz.classify(rect, hi) {
                                Vis::Hidden => hid[k] += 1,
                                Vis::Near => nea[k] += 1,
                                Vis::Seen => {}
                            }
                        }
                    }
                }
            }
        }
        let _ = TILE;
        for k in 0..24 {
            if k % 3 == 0 {
                out += &format!("\n{} {}: ", names[k / 6], if (k / 3) % 2 == 0 { "as built" } else { "no margins" });
            }
            out += &format!("L{}: {} nodes, hidden {:.1} %, near {:.1} % | ", k % 3, tot[k], 100.0 * hid[k] as f64 / tot[k] as f64, 100.0 * nea[k] as f64 / tot[k] as f64);
        }
        panic!("[lodyield-result] eyes 3.6 over the ground, the hilliest of 40 candidates, 72 places, {:.1} % of the cells of the window 12+ over the eye: {out}sweep {:.2} ms (window r=50), tile {:.1} ms each ({} tiles)", 100.0 * above / eyes_n, sweep_ns as f64 / sweeps as f64 / 1e6, tile_ns as f64 / tiles as f64 / 1e6, tiles);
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

    fn settle(view: &mut LodView, rec: &mut Rec, cam: (f64, f64), p: &ViewParams) {
        drive(view, rec, cam, p, &[], |v, _| {
            let s = v.stats();
            s.wanted_nodes > 0 && s.waiting_nodes == 0 && s.queued == 0
        });
    }

    /// LOD-KEEP-DETAIL: a ready node that gains a section (a tree top, a seed node landing, a mip that gains a y-section) stays ready while the new section meshes, and
    /// the new section uploads: no flip, so the walk never pulls the node's parent square back to a coarser ancestor.
    #[test]
    fn a_ready_node_that_gains_a_section_stays_ready_and_the_new_section_uploads() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, -4, 4, -4, 4, 8);
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = params(300.0, None);
        settle(&mut view, &mut rec, (0.0, 0.0), &p);
        let node = Node { level: 0, x: 0, z: 0 };
        assert!(rec.ready.contains(&node));
        let flips0 = view.stats().ready_flips;
        rec.unready.clear();
        // a new section above the ground (the plan lists it from the next plan on)
        let k = SectionKey::new(0, 0, 0, 1, 0);
        assert!(!view.is_resident(k));
        ing.store().put(&ground(k, 6)).unwrap();
        let mut seen_waiting = false;
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[k], |v, r| {
            // (the node is announced ready all the time, also in the windows where the new section is listed but not resident)
            assert!(r.ready.contains(&node), "the node went unready");
            let s = v.stats();
            seen_waiting |= s.waiting_nodes > 0;
            v.is_resident(k) && s.queued == 0 && s.waiting_nodes == 0
        });
        assert!(rec.uploads.contains(&k), "the new section was uploaded");
        assert!(rec.unready.is_empty(), "no node was announced unready: {:?}", rec.unready);
        assert_eq!(view.stats().ready_flips, flips0);
        let _ = seen_waiting;
    }

    /// PT22 (L4): a section whose new mesh is "gone" (the section is empty / not in the store any more) stops drawing but keeps its key: the node stays ready (no strict
    /// mark, no flip to the coarse parent and back) while its plan lists the key.
    #[test]
    fn an_empty_new_mesh_keeps_the_node_ready() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, -2, 2, -2, 2, 8);
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = params(200.0, None);
        settle(&mut view, &mut rec, (0.0, 0.0), &p);
        let node = Node { level: 0, x: 0, z: 0 };
        let k0 = SectionKey::new(0, 0, 0, 0, 0);
        assert!(rec.ready.contains(&node) && view.is_resident(k0));
        let flips = view.stats().ready_flips;
        let gone = MeshResult { key: k0, version: 0, mesh: None, thread: String::new(), ns: 0, seq: 0, made_from: 0, unchanged: false };
        view.hand_over(gone, (0.0, 0.0), &mut rec, &mut None);
        assert!(view.is_resident(k0), "the key stays (resident, empty)");
        assert!(!view.ready_strict.contains(&node), "no strict mark");
        view.update_ready(&mut rec);
        assert!(rec.ready.contains(&node), "the node stays ready");
        assert_eq!(view.stats().ready_flips, flips, "no flip to unready");
    }

    /// The rule itself: sticky only with a resident section, and a section removed for good makes the node strict again.
    #[test]
    fn a_ready_node_without_any_resident_section_or_after_a_removal_is_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, -2, 2, -2, 2, 8);
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = params(200.0, None);
        settle(&mut view, &mut rec, (0.0, 0.0), &p);
        let node = Node { level: 0, x: 0, z: 0 };
        let k0 = SectionKey::new(0, 0, 0, 0, 0);
        assert!(rec.ready.contains(&node) && view.is_resident(k0));
        let f0 = view.stats().ready_flips;
        // a new section is listed (not resident) and the only resident one is lost for good (its upload failed): strict again, the node is unready
        let k1 = SectionKey::new(0, 0, 0, 1, 0);
        view.wanted[view.node_index[&node]].1 = vec![k0, k1];
        view.ready_strict.insert(node);
        view.check_all = true;
        view.update_ready(&mut rec);
        assert!(!rec.ready.contains(&node), "a node that lost a section is ready only with all of them");
        assert_eq!(view.stats().ready_flips, f0 + 1);
        // all of them resident again: ready, and the strict mark is gone
        view.layers.add(k1);
        view.check_all = true;
        view.update_ready(&mut rec);
        assert!(rec.ready.contains(&node) && !view.ready_strict.contains(&node));
        // a node with sections listed and none resident is not sticky either
        let n2 = Node { level: 0, x: 1, z: 0 };
        view.wanted[view.node_index[&n2]].1 = vec![SectionKey::new(0, 0, 1, 1, 0)];
        view.check_all = true;
        view.update_ready(&mut rec);
        assert!(!rec.ready.contains(&n2), "no resident section: not ready");
    }

    /// LOD-KEEP-DETAIL: walking 300 blocks over loaded land never announces a node unready that stays in the plan, and the mesh queue is never thrown away.
    #[test]
    fn walking_over_loaded_land_flips_no_node_and_throws_no_queue_away() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, -12, 12, -12, 12, 8);
        put_ground(&ing, 1, -6, 6, -6, 6, 4);
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = ViewParams { quality_px: 4.0, ..params(500.0, None) };
        settle(&mut view, &mut rec, (0.0, 0.0), &p);
        let base = view.stats();
        for i in 1..=100 {
            let cam = (f64::from(i) * 3.0, f64::from(i) * 0.5);
            view.update(Instant::now(), cam, &p, &[], &mut rec);
            std::thread::sleep(Duration::from_millis(3));
        }
        settle(&mut view, &mut rec, (300.0, 50.0), &p);
        let s = view.stats();
        assert!(s.plans >= base.plans + 10, "the walk replanned: {s:?}");
        assert_eq!(s.ready_flips, 0, "a node of the plan flipped to unready: {:?}", rec.unready);
        assert_eq!(s.queue_cancelled, 0, "the queue was thrown away");
        assert_eq!(s.fallback_view, 0, "everything in view is ready at the end: {s:?}");
        assert!(s.fallback_leaves <= s.wanted_nodes);
    }

    /// LOD-KEEP-DETAIL: a camera move puts the queued jobs in order again: those that matter stay queued, those of sections that are neither in the plan nor
    /// resident go, and nothing is lost.
    #[test]
    fn reprioritizing_keeps_the_queued_jobs_of_the_plan_and_drops_the_stray_ones() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, -3, 3, -3, 3, 8);
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = params(200.0, None);
        settle(&mut view, &mut rec, (0.0, 0.0), &p);
        // every worker is busy with a job that waits for the test
        let release = Arc::new(AtomicBool::new(false));
        let started = Arc::new(AtomicUsize::new(0));
        let workers = view.meshes.threads();
        for i in 0..workers {
            let (r, s) = (release.clone(), started.clone());
            view.meshes.submit(0, move || {
                s.fetch_add(1, Ordering::SeqCst);
                while !r.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                MeshResult { key: SectionKey::new(0, 0, 9000 + i as i32, 0, 0), version: 0, mesh: None, thread: String::new(), ns: 0, seq: 0, made_from: 0, unchanged: false }
            });
        }
        let t0 = Instant::now();
        while started.load(Ordering::SeqCst) < workers {
            assert!(t0.elapsed() < Duration::from_secs(20), "workers never started");
            std::thread::sleep(Duration::from_millis(1));
        }
        let (kept, stray) = (SectionKey::new(0, 0, 1, 0, 1), SectionKey::new(0, 0, 400, 0, 400));
        assert!(view.is_resident(kept));
        view.stale.insert(kept);
        view.request(kept, (0.0, 0.0));
        view.request(stray, (0.0, 0.0));
        assert_eq!(view.queued.len(), 2);
        let before = view.stats();
        view.reprioritize_queue((100.0, 100.0));
        let after = view.stats();
        assert!(view.queued.contains(&kept) && !view.queued.contains(&stray), "{:?}", view.queued);
        assert_eq!(after.queue_reprio, before.queue_reprio + 1);
        assert_eq!(after.queue_cancelled, 0);
        release.store(true, Ordering::SeqCst);
        // the kept job still runs and its result is handed over
        drive(&mut view, &mut rec, (100.0, 100.0), &p, &[], |v, _| v.stats().queued == 0 && v.stats().waiting_nodes == 0);
    }

    /// LOD keep-cache: a section that changes while a mesh job of it is queued or running (the seed workers rewrite what the view is meshing) is meshed again
    /// when that job's result is in: the old picture does not stay for the session.
    #[test]
    fn a_section_changed_while_its_mesh_job_runs_is_meshed_again() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, -3, 3, -3, 3, 8);
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = params(200.0, None);
        settle(&mut view, &mut rec, (0.0, 0.0), &p);
        let k = SectionKey::new(0, 0, 1, 0, 1);
        assert!(view.is_resident(k));
        // a job that read the old data and is still "running" when the data changes
        let old = mesh_job(&ing.store_handle(), &SectionCache::default(), k);
        ing.store().put(&ground(k, 12)).unwrap();
        // (a mesh's version is the section's and its neighbours' together: what a mesh job reads now)
        let new_version = mesh_job(&ing.store_handle(), &SectionCache::default(), k).version;
        assert_ne!(old.version, new_version);
        view.queued.insert(k);
        view.meshes.submit(0, move || old);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[k], |v, _| v.versions.get(&k) == Some(&new_version) && v.stats().queued == 0);
        assert_eq!(view.versions[&k], new_version, "the section shows the new data");
        assert!(view.redo.is_empty());
        // a change that does not meet a job asks for nothing twice
        let jobs = view.stats().mesh_jobs;
        ing.store().put(&ground(k, 14)).unwrap();
        let latest = mesh_job(&ing.store_handle(), &SectionCache::default(), k).version;
        assert_ne!(latest, new_version);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[k], |v, _| v.versions.get(&k) == Some(&latest) && v.stats().queued == 0);
        assert!(view.stats().mesh_jobs - jobs <= 7, "the section and its neighbours: {} jobs", view.stats().mesh_jobs - jobs);
    }

    /// LOD keep-cache: a sticky node (ready with sections still missing) draws its old picture but is not complete: the full-detail ring keeps the real chunk
    /// meshes over it until all its sections are there.
    #[test]
    fn the_ring_hides_real_chunks_only_over_complete_nodes() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, -2, 2, -2, 2, 8);
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = params(200.0, None);
        settle(&mut view, &mut rec, (0.0, 0.0), &p);
        let leaf = *view.leaves.iter().find(|n| view.node_index.get(n).is_some_and(|&i| !view.wanted[i].1.is_empty())).expect("a leaf with data");
        let (cx, cz) = (leaf.x << (1 + leaf.level), leaf.z << (1 + leaf.level));
        assert!(view.column_ready(cx, cz), "a settled view hides the real chunks of its complete leaves");
        // a section of the leaf is listed that is not resident yet (a real chunk added a tall tree): the node stays ready (sticky), but it is not complete
        let missing = SectionKey::new(0, leaf.level, leaf.x, 5, leaf.z);
        let i = view.node_index[&leaf];
        view.wanted[i].1.push(missing);
        view.check_all = true;
        view.update_ready(&mut rec);
        assert!(rec.ready.contains(&leaf), "the node keeps drawing");
        assert!(!view.column_ready(cx, cz), "the real chunk meshes stay while the node is incomplete");
        // a stale section (its data changed, the new mesh is not in) is incomplete as well
        view.wanted[i].1.pop();
        let first = view.wanted[i].1[0];
        view.stale.insert(first);
        view.check_all = true;
        view.update_ready(&mut rec);
        assert!(!view.column_ready(cx, cz));
        view.stale.clear();
        view.check_all = true;
        view.update_ready(&mut rec);
        assert!(view.column_ready(cx, cz), "complete again");
    }

    /// LOD keep-cache: a live change of the quality or the distance puts the queued jobs in order for the new plan.
    #[test]
    fn a_changed_quality_or_distance_requeues_for_the_next_plan() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, -3, 3, -3, 3, 8);
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = params(200.0, None);
        settle(&mut view, &mut rec, (0.0, 0.0), &p);
        assert!(!view.requeue_pending);
        let p2 = ViewParams { quality_px: 3.0, ..params(200.0, None) };
        let plans_before = view.stats().plans;
        view.update(Instant::now(), (0.0, 0.0), &p2, &[], &mut rec);
        assert!(view.requeue_pending, "the numbers changed");
        // (that update started the plan for the new numbers: the flag is taken when it is applied)
        drive(&mut view, &mut rec, (0.0, 0.0), &p2, &[], |v, _| !v.requeue_pending && v.stats().plans > plans_before);
    }

    /// PT22 KEEP: a revisit reads the mesh from the disk cache: the same quads, side data and version as the mesher makes; a changed neighbour is another version and is
    /// meshed again; a different option set is not served from the cache.
    #[test]
    fn a_mesh_disk_hit_gives_the_same_mesh_and_a_changed_neighbour_or_option_is_a_miss() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        let key = SectionKey::new(0, 0, 0, 0, 0);
        ing.store().put(&ground(key, 8)).unwrap();
        let h = ing.store_handle();
        let disk = MeshCache::open_sync(&dir.path().join("meshes-test"), 1 << 28);
        let cold = mesh_job_full(&h, &SectionCache::default(), Some(&disk), None, key, true);
        let s = disk.stats();
        assert_eq!((s.hits, s.puts), (0, 1), "the first job made the mesh and kept it");
        let warm = mesh_job_full(&h, &SectionCache::default(), Some(&disk), None, key, true);
        assert_eq!(disk.stats().hits, 1, "the second job read it");
        assert_eq!(warm.version, cold.version);
        assert_eq!(warm.version, crate::lod_mesh_cache::mesh_sum(cold.mesh.as_ref().unwrap()));
        assert_eq!(warm.mesh, cold.mesh, "the same quads, occupancy and light");
        assert!(!cold.mesh.as_ref().unwrap().solid.is_empty());
        // (the same section made without the disk cache is the same mesh: what is read is what the mesher makes)
        assert_eq!(mesh_job_full(&h, &SectionCache::default(), None, None, key, true).mesh, cold.mesh);
        // (another option set: no plane, so another merge key and no light plane: not served from the plane's record)
        let flat = mesh_job_full(&h, &SectionCache::default(), Some(&disk), None, key, false);
        assert_eq!(disk.stats().hits, 1);
        assert_ne!(flat.mesh, cold.mesh);
        // (a neighbour appears: the version changes, the old record is stale and the section is meshed again, now against the neighbour)
        ing.store().put(&ground(SectionKey::new(0, 0, 1, 0, 0), 4)).unwrap();
        let changed = mesh_job_full(&h, &SectionCache::default(), Some(&disk), None, key, false);
        assert_ne!(changed.version, flat.version);
        assert_eq!(disk.stats().hits, 1, "no stale hit");
        assert!(disk.stats().stale >= 1);
        assert_ne!(changed.mesh, flat.mesh, "the wall toward the lower neighbour changed");
        // (a section that is not stored: no mesh, nothing kept)
        let puts = disk.stats().puts;
        assert!(mesh_job_full(&h, &SectionCache::default(), Some(&disk), None, SectionKey::new(0, 0, 40, 0, 40), true).mesh.is_none());
        assert_eq!(disk.stats().puts, puts);
        // (the resident mesh was made from this very input: the job says so, reads no section and makes no mesh; another input is meshed, with or without the disk)
        let again = mesh_job_full(&h, &SectionCache::default(), Some(&disk), Some(changed.made_from), key, false);
        assert!(again.unchanged && again.mesh.is_none());
        assert_eq!(again.made_from, changed.made_from);
        let other = mesh_job_full(&h, &SectionCache::default(), None, Some(cold.made_from), key, false);
        assert!(!other.unchanged && other.mesh.is_some());
        let same = mesh_job_full(&h, &SectionCache::default(), None, Some(changed.made_from), key, false);
        assert!(same.unchanged, "without the disk cache too");
    }

    /// PT22 KEEP: a section announced as changed whose input (own content, neighbours, options) is what its resident mesh was made from is not meshed or sent again.
    #[test]
    fn a_job_of_a_section_whose_input_did_not_change_sends_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, -1, 1, -1, 1, 8);
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = params(150.0, None);
        settle(&mut view, &mut rec, (0.0, 0.0), &p);
        let before = view.stats();
        let key = SectionKey::new(0, 0, 0, 0, 0);
        assert!(before.uploads > 0 && rec.live.contains(&key));
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[key], |v, _| v.stats().res_unchanged >= 2 && v.stats().queued == 0);
        let after = view.stats();
        assert_eq!(after.uploads, before.uploads, "nothing was sent again");
        assert!(after.mesh_jobs > before.mesh_jobs && after.res_unchanged >= 2, "the section and its resident neighbours were asked, and answered 'unchanged'");
        assert!(rec.live.contains(&key));
    }

    /// PT22 KEEP: a view reads its section meshes from the disk cache of its folder after a restart: no mesher run, the same uploads.
    #[test]
    fn a_new_view_on_the_same_folder_uploads_from_the_mesh_cache() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, -1, 1, -1, 1, 8);
        let p = params(150.0, None);
        let mut first_faces = None;
        for round in 0..2 {
            let mut view = LodView::new(ing.store_handle());
            let mut rec = Rec::default();
            settle(&mut view, &mut rec, (0.0, 0.0), &p);
            let st = view.stats();
            assert!(st.uploads > 0 && st.mesh_jobs > 0);
            if round == 0 {
                assert_eq!(st.disk_hits, 0, "a cold cache");
                first_faces = Some(rec.faces.clone());
            } else {
                assert_eq!(st.disk_hits as usize, st.mesh_jobs as usize - st.disk_misses as usize);
                assert!(st.disk_hits >= st.uploads, "every upload came from the cache ({} hits, {} uploads, {} misses)", st.disk_hits, st.uploads, st.disk_misses);
                assert_eq!(Some(&rec.faces), first_faces.as_ref(), "the same sections with the same faces");
            }
        }
    }

    /// PT22 KEEP: a section whose neighbouring node has no data yet (a gated cache, the node not answered) waits; it is meshed when the neighbour's answer is in, or after
    /// the longest wait. The node that is answered and empty does not hold anything.
    #[test]
    fn a_section_waits_for_the_unanswered_nodes_next_to_it_and_is_meshed_when_they_land_or_after_the_wait() {
        for by_wait in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
            let mut view = LodView::new(ing.store_handle());
            view.set_gated(true);
            let mut rec = Rec::default();
            let p = params(150.0, None);
            drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |v, _| v.stats().wanted_nodes > 0 && !v.plan_in_flight);
            let nodes = view.plan_nodes();
            let origin = Node { level: 0, x: 0, z: 0 };
            let key = SectionKey::new(0, 0, 0, 0, 0);
            put_ground(&ing, 0, 0, 0, 0, 0, 8);
            view.node_landed(origin);
            drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |v, _| v.stats().deferred > 0);
            std::thread::sleep(Duration::from_millis(300));
            view.update(Instant::now(), (0.0, 0.0), &p, &[], &mut rec);
            assert_eq!(view.stats().mesh_jobs, 0, "held back: its neighbours are not answered");
            assert!(!rec.live.contains(&key));
            assert_eq!(view.stats().deferred_total, 1);
            if by_wait {
                let long_ago = Instant::now().checked_sub(DEFER_MAX * 2).expect("an instant in the past");
                for t in view.deferred.values_mut() {
                    *t = long_ago;
                }
                view.defer_check = None;
            } else {
                for n in &nodes {
                    view.node_landed(*n);
                }
            }
            drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |_, r| r.live.contains(&key));
            assert_eq!(view.stats().deferred, 0);
            assert!(view.stats().mesh_jobs >= 1);
        }
    }

    /// PT22 KEEP: an ungated cache (a saved world imported at once) holds nothing back.
    #[test]
    fn an_ungated_view_holds_no_section_back() {
        let dir = tempfile::tempdir().unwrap();
        let ing = LodIngest::open(dir.path(), 0, 5).unwrap();
        put_ground(&ing, 0, 0, 0, 0, 0, 8);
        let mut view = LodView::new(ing.store_handle());
        let mut rec = Rec::default();
        let p = params(150.0, None);
        drive(&mut view, &mut rec, (0.0, 0.0), &p, &[], |_, r| r.live.contains(&SectionKey::new(0, 0, 0, 0, 0)));
        assert_eq!(view.stats().deferred_total, 0);
    }

    #[test]
    fn the_retain_budget_follows_the_gpu_tier() {
        assert_eq!((retain_tier_mb(0), retain_tier_mb(1), retain_tier_mb(2)), (64, 256, 512));
        assert_eq!(retain_tier_mb(9), 64, "unknown tiers get the smallest budget");
    }
}
