//! The server's side of `MCRS|Lod` (LOD-SERVER-CACHE, LOD plan slice L5, `mc_net::lod_channel`): an on-disk LOD store of the world (`<world>/lod/`), built from the
//! region files, and the sections of it a client asks for. A Rust client with `lod` on that says Hello is sent the distant terrain instead of building it from
//! far-ring chunk packets (or, on a server without this, not having any).
//!
//! - **Never in the world.** The store is filled by `mc_core::lod_ingest` on its own threads from the region files (`FarReader`: read-only, never a `World` chunk,
//!   never generated). The tick thread only routes messages: it reads no file, decodes no section and voxelizes nothing; the stored bytes of a column are read on
//!   the `lod-send` threads ([`ReadJob`]) and the finished payloads are copied to the connection within the player's budget.
//! - **Surface only.** A section hidden by its six neighbours ([`mc_lod::column::is_buried`]) is not sent; a column's version covers what is sent.
//! - **Refresh.** Every [`REFRESH_TICKS`] the region files near players are looked at again; chunks saved since are voxelized again; the sections that changed
//!   are announced to the players that were sent them (`Dirty`), batched, and the client asks again.
//! - **Priority (LOD-MEM-E).** The wanted nodes are not read in the order they came: coarse levels first, then the nearest to where the player is *now*
//!   ([`LodState::pick_reads`]); an `Unwant` (the client's view moved on) drops a node from the queue and from the answers not sent yet. What a client holds
//!   (`held`, for `Dirty`) is pruned to the nodes near the player every [`HELD_PRUNE_TICKS`].
//! - **Limits.** Per player [`BYTES_PER_TICK`] bytes and [`SECTIONS_PER_TICK`] sections a tick, [`MAX_INFLIGHT`] reads, [`MAX_QUEUE`] wanted nodes; the tick brake
//!   (`far_brake`) scales the budget down and, when high, stops the reads, the sends and the import.
//! - **Versioned.** `<world>/lod/version.txt` names the store format; another one (or none) empties the store and it is rebuilt.
//!
//! With the property off (or `max-lod-render-distance` 0) every entry point returns at its first line: no thread, no file, no message.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::Instant;

use mc_core::lod_ingest::{list_regions, ImportPlan, LodIngest, RefreshPlan, RegionFileInfo, StoreHandle};
use mc_core::world::World;
use mc_lod::column::{column_version, is_buried};
use mc_lod::select::column_y_range;
use mc_lod::{JobPool, SectionKey, DEFAULT_TOP_LEVEL};
use mc_net::lod_channel as lc;
use mc_net::packets::CustomPayload;
use mc_net::JString;

use crate::Net;

/// Bytes a player is sent in a tick at most (about 1 MB/s).
pub const BYTES_PER_TICK: usize = 50 * 1024;
/// Sections a player is sent in a tick at most.
pub const SECTIONS_PER_TICK: usize = 16;
/// Reads asked of the `lod-send` threads for one player at a time.
pub const MAX_INFLIGHT: usize = 24;
/// Wanted nodes held per player (the client asks for what its view needs and paces itself).
pub const MAX_QUEUE: usize = 4096;
/// `Want` messages of one player handled in a tick (the client sends about one; the rest of a flood is dropped before it is decoded).
pub const MAX_WANTS_PER_TICK: u32 = 16;
/// Nodes a player may ask again (already wanted, so the older entry is replaced: a scan of the list) in a tick.
pub const MAX_REASKS_PER_TICK: u32 = 64;
/// Entries of the wanted list looked at in a tick.
const SCAN_PER_TICK: usize = 64;
/// A wanted node found not ready (its regions are not imported yet) is looked at again after this many ticks (the others are tried meanwhile).
const RETRY_TICKS: i32 = 10;
/// Ticks between two prunes of a player's `held` set.
pub const HELD_PRUNE_TICKS: i32 = 200;
/// A held node is kept while its nearest edge is within the player's LOD distance plus this many chunks.
pub const HELD_MARGIN: i64 = 16;
/// Cancelled nodes remembered (for reads already under way) at most.
const MAX_CANCELLED: usize = 1024;
/// A wanted node whose region is not imported yet waits this long (ticks), then is answered from what the store has.
const WAIT_TICKS: i32 = 1200;
/// Ticks between two looks at the region files near the players.
pub const REFRESH_TICKS: i32 = 600;
/// Ticks between two `Dirty` messages.
const DIRTY_TICKS: i32 = 40;
/// The import reaches this far (chunks) past the farthest LOD distance a client may ask for.
const IMPORT_MARGIN: i32 = 8;
/// A player moved this far (chunks) from where the import was planned: plan it again. Not past [`IMPORT_MARGIN`]: the plan reaches that far past the farthest
/// LOD distance, and a player closer than this to the planned centre sees no region the plan left out (audit S1: a hole at the rim until the next replan). A replan
/// is cheap (a listing and the state file on the import thread; the region under way finishes: audit S6).
const REPLAN_CHUNKS: i32 = IMPORT_MARGIN;
/// The store's byte budget.
const STORE_BUDGET: u64 = 4 * 1024 * 1024 * 1024;
/// The store format: a different one empties `<world>/lod/`.
const STORE_VERSION: &str = "lod-server-store 1";
/// A read the `lod-send` threads have not answered after this many ticks (60 s) is given up (a job that panicked is dropped by the pool): its slot is free again.
const READ_TIMEOUT_TICKS: i32 = 1200;
/// The answers waiting for budget hold at most this many bytes (2 s of a player's budget) before no new read is started for the player.
pub const OUTBOX_MAX_BYTES: usize = BYTES_PER_TICK * 40;
/// ... and at most this many answers (the small `Same` ones).
pub const OUTBOX_MAX_ANSWERS: usize = MAX_QUEUE;
/// Brake level from which nothing new is read or sent.
const BRAKE_STOP: i32 = 6;
/// Brake level from which the import waits.
const BRAKE_PAUSE_IMPORT: i32 = 3;

type Node = (u8, i32, i32);

/// Whether a node's corner is inside the section key's range (`unsigned_abs`: `i32::MIN` has no `abs()`).
fn node_in_range(node: Node) -> bool {
    node.1.unsigned_abs() < (1 << 20) && node.2.unsigned_abs() < (1 << 20)
}

/// The node's centre, in chunks, from `c` (a chunk): squared distance.
fn node_dist2(node: Node, c: (i32, i32)) -> i64 {
    let mid = |v: i32, c: i32| ((((v as i64) * 32 + 16) << node.0) >> 4) - c as i64;
    let (dx, dz) = (mid(node.1, c.0), mid(node.2, c.1));
    dx * dx + dz * dz
}

/// How far the node's nearest edge is from chunk `c`, in chunks (the larger of the two axes).
fn node_edge_dist(node: Node, c: (i32, i32)) -> i64 {
    let size = 2i64 << node.0;
    let d = |v: i32, c: i32| {
        let lo = v as i64 * size;
        (lo - c as i64).max(c as i64 - (lo + size - 1)).max(0)
    };
    d(node.1, c.0).max(d(node.2, c.1))
}

/// The region files under node `node` are all imported: every region the node spans either has no file (`has_file`) or is ready (`region_ready`).
fn regions_ready(node: Node, has_file: impl Fn(i32, i32) -> bool, region_ready: impl Fn(i32, i32) -> bool) -> bool {
    let size = 32i64 << node.0;
    let (x0, z0) = (node.1 as i64 * size, node.2 as i64 * size);
    let (rx0, rx1) = ((x0 >> 9) as i32, ((x0 + size - 1) >> 9) as i32);
    let (rz0, rz1) = ((z0 >> 9) as i32, ((z0 + size - 1) >> 9) as i32);
    (rz0..=rz1).all(|rz| (rx0..=rx1).all(|rx| !has_file(rx, rz) || region_ready(rx, rz)))
}

impl Answer {
    /// What the answer costs of the send budget.
    fn cost(&self) -> usize {
        match self {
            Answer::Same(_) => 9,
            Answer::Column { payloads, .. } => payloads.iter().map(|p| lc::wire_cost(p)).sum::<usize>(),
        }
    }

    fn node(&self) -> Node {
        match self {
            Answer::Same(n) => *n,
            Answer::Column { node, .. } => *node,
        }
    }
}

impl LodState {
    /// The client no longer needs these nodes: they leave the queue and the answers not sent yet; a read of one that is under way is dropped when it
    /// finishes (`cancelled`).
    fn unwant(&mut self, nodes: &[Node]) {
        let set: HashSet<Node> = nodes.iter().copied().collect();
        let mut in_queue = false;
        for n in &set {
            in_queue |= self.queued.remove(n);
            if !self.pending.is_empty() && self.cancelled.len() < MAX_CANCELLED {
                self.cancelled.insert(*n);
            }
        }
        if in_queue {
            self.queue.retain(|e| !set.contains(&e.0));
        }
        let before = self.outbox.len();
        self.outbox.retain(|a| !set.contains(&a.node()));
        if self.outbox.len() != before {
            self.outbox_bytes = self.outbox.iter().map(Answer::cost).sum();
        }
    }

    fn outbox_push(&mut self, a: Answer) {
        self.outbox_bytes += a.cost();
        self.outbox.push_back(a);
    }

    fn outbox_pop(&mut self) -> Option<Answer> {
        let a = self.outbox.pop_front()?;
        self.outbox_bytes = self.outbox_bytes.saturating_sub(a.cost());
        Some(a)
    }

    /// The answers waiting are as many as the player's budget can carry in a couple of seconds: no new read is started (back-pressure: the nodes stay
    /// in the queue, none is dropped, and they are read as the outbox drains).
    fn outbox_full(&self) -> bool {
        self.outbox_bytes >= OUTBOX_MAX_BYTES || self.outbox.len() >= OUTBOX_MAX_ANSWERS
    }

    /// A read was handed to the `lod-send` threads.
    fn begin_read(&mut self, node: Node, have: u32, tick: i32) {
        self.pending.push(Pending { node, have, at: tick, stale: false });
    }

    /// A read finished: the entry of the oldest read of the node. `None`: it was given up (or never asked of this link), the answer is dropped.
    fn finish_read(&mut self, node: Node) -> Option<Pending> {
        let i = self.pending.iter().position(|p| p.node == node)?;
        Some(self.pending.remove(i))
    }

    /// Reads that never came back (a job lost to a panic, a pool that did not get to it) free their slot.
    fn expire_reads(&mut self, tick: i32) {
        self.pending.retain(|p| tick - p.at < READ_TIMEOUT_TICKS);
    }

    /// The player holds, waits for or is being read something: a change of the store matters to it.
    fn has_stake(&self) -> bool {
        !self.held.is_empty() || !self.pending.is_empty() || !self.outbox.is_empty()
    }

    /// Queues the node again (an answer made before a change of its sections is not sent). `have` 0: the whole column.
    fn requeue(&mut self, node: Node, have: u32, tick: i32) {
        if self.queued.insert(node) {
            self.queue.push_back((node, have, tick, 0));
        }
    }

    /// The sections of the `routed` nodes changed: what the client holds of them is announced (`Dirty`); a read under way or an answer waiting that was
    /// made before the change is not sent (the node is read again), so the client never keeps a column older than the announcement.
    fn apply_changes(&mut self, dim: i8, routed: &HashSet<(i8, Node)>, tick: i32) {
        for &(d, n) in routed {
            if d == dim && self.held.contains(&n) {
                self.dirty.insert(n);
            }
        }
        for p in &mut self.pending {
            if routed.contains(&(dim, p.node)) {
                p.stale = true;
            }
        }
        let hit: Vec<Node> = self.outbox.iter().map(Answer::node).filter(|n| routed.contains(&(dim, *n))).collect();
        if !hit.is_empty() {
            let set: HashSet<Node> = hit.iter().copied().collect();
            self.outbox.retain(|a| !set.contains(&a.node()));
            self.outbox_bytes = self.outbox.iter().map(Answer::cost).sum();
            for n in hit {
                self.requeue(n, 0, tick);
            }
        }
    }

    /// The reads to start now (at most the room left of [`MAX_INFLIGHT`]): coarse levels first, then the nearest to the player's chunk `center`, a node
    /// that is not ready (`ready`; at most [`SCAN_PER_TICK`] are looked at in a tick) is tried again [`RETRY_TICKS`] later, and one that waited
    /// [`WAIT_TICKS`] is read as it is. They leave the queue.
    fn pick_reads(&mut self, center: (i32, i32), tick: i32, mut ready: impl FnMut(Node) -> bool) -> Vec<(Node, u32)> {
        let room = if self.outbox_full() { 0 } else { MAX_INFLIGHT.saturating_sub(self.pending.len()) };
        if room == 0 || self.queue.is_empty() {
            return Vec::new();
        }
        let mut order: Vec<(std::cmp::Reverse<u8>, i64, usize)> = self
            .queue
            .iter()
            .enumerate()
            .filter(|(_, e)| e.3 <= tick || tick - e.2 >= WAIT_TICKS)
            .map(|(i, e)| (std::cmp::Reverse(e.0 .0), node_dist2(e.0, center), i))
            .collect();
        // (the loop below looks at no more than `room + SCAN_PER_TICK` entries, in key order: a partial select of that many smallest keys, sorted, is the same
        // prefix of the full sort, as the key ends in the index and the order is total)
        let look = room + SCAN_PER_TICK;
        if order.len() > look {
            order.select_nth_unstable(look - 1);
            order.truncate(look);
        }
        order.sort_unstable();
        let (mut checks, mut picked, mut deferred) = (0usize, Vec::<usize>::new(), Vec::new());
        for &(_, _, i) in &order {
            if picked.len() >= room || checks >= SCAN_PER_TICK {
                break;
            }
            let e = self.queue[i];
            if tick - e.2 < WAIT_TICKS {
                checks += 1;
                if !ready(e.0) {
                    deferred.push(i);
                    continue;
                }
            }
            picked.push(i);
        }
        for i in deferred {
            self.queue[i].3 = tick + RETRY_TICKS;
        }
        if picked.is_empty() {
            return Vec::new();
        }
        // (in priority order: the pool reads in the order it is given)
        let out: Vec<(Node, u32)> = picked.iter().map(|&i| (self.queue[i].0, self.queue[i].1)).collect();
        // (the picked leave the queue in place, the rest keeps its order)
        picked.sort_unstable();
        let (mut i, mut next) = (0usize, 0usize);
        let queued = &mut self.queued;
        self.queue.retain(|e| {
            let gone = picked.get(next) == Some(&i);
            i += 1;
            if gone {
                next += 1;
                queued.remove(&e.0);
            }
            !gone
        });
        out
    }

    /// Forgets the held nodes that are further from the player (chunk `center`) than its LOD `distance` plus [`HELD_MARGIN`]. A client drops its answer for
    /// a node that left its plan, so such a node is asked for again when it comes back: no `Dirty` is needed for it meanwhile. Returns how many went.
    fn prune_held(&mut self, center: (i32, i32), distance: i32) -> usize {
        let limit = i64::from(distance) + HELD_MARGIN;
        let before = self.held.len();
        self.held.retain(|&n| node_edge_dist(n, center) <= limit);
        let held = &self.held;
        self.dirty.retain(|n| held.contains(n));
        before - self.held.len()
    }
}

/// What a read job found.
enum Answer {
    Same(Node),
    Column { node: Node, payloads: Vec<Vec<u8>>, sections: usize },
}

struct ReadDone {
    at: Instant,
    /// The connection the read is for (`PlayerEntry::conn`, which a respawn keeps: the entity id does not).
    link: u64,
    epoch: u32,
    answer: Answer,
}

/// One player's `MCRS|Lod` state.
#[derive(Default)]
pub struct LodLink {
    /// The distance (chunks) the client asked for in its Hello; 0: no Hello.
    pub distance: i32,
    caps_due: bool,
    pub(crate) st: LodState,
}

impl LodLink {
    /// The nodes wanted and not read yet (tests).
    pub fn queued_len(&self) -> usize {
        self.st.queue.len()
    }

    /// The reads handed to the `lod-send` threads and not finished (tests).
    pub fn reads_pending(&self) -> usize {
        self.st.pending.len()
    }

    /// The wanted nodes with the tick they were first asked (tests).
    pub fn queue_ticks(&self) -> Vec<(Node, i32)> {
        self.st.queue.iter().map(|e| (e.0, e.2)).collect()
    }
}

impl std::fmt::Debug for LodLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "LodLink {{ distance: {}, held: {}, queued: {} }}", self.distance, self.st.held.len(), self.st.queue.len())
    }
}

#[derive(Default)]
pub(crate) struct LodState {
    /// Bumped when the dimension changes: older reads are dropped.
    epoch: u32,
    dim: Option<i8>,
    /// Asked for and not read yet: the node, the version the client has, the tick it was asked, and the tick before which it is not looked at again
    /// (it was found not ready).
    queue: VecDeque<(Node, u32, i32, i32)>,
    /// The nodes in `queue` (a new node is not looked for in the list).
    queued: HashSet<Node>,
    /// The tick `wants` and `reasks` count for.
    want_tick: i32,
    wants: u32,
    reasks: u32,
    /// Nodes answered: they get a `Dirty` when they change. Pruned to the nodes near the player (`prune_held`).
    held: HashSet<Node>,
    held_prune_tick: i32,
    /// Nodes the client cancelled (`Unwant`) while a read of them was under way: that read's answer is dropped when it finishes.
    cancelled: HashSet<Node>,
    dirty: HashSet<Node>,
    dirty_tick: i32,
    /// The reads handed to the `lod-send` threads and not finished (the slots of [`MAX_INFLIGHT`]).
    pending: Vec<Pending>,
    /// Finished payloads waiting for budget.
    outbox: VecDeque<Answer>,
    /// What the answers in `outbox` cost.
    outbox_bytes: usize,
    /// The chunk the player was at in its last tick (a `Want` far from it is not taken).
    center: Option<(i32, i32)>,
}

/// A read under way.
struct Pending {
    node: Node,
    /// The version the client had when it asked (for asking again).
    have: u32,
    at: i32,
    /// A section of the node changed while the read was under way: the answer is dropped and the node is read again.
    stale: bool,
}

/// Counters of the service (tests, measurements).
#[derive(Clone, Copy, Debug, Default)]
pub struct LodStats {
    pub caps: u64,
    pub wants: u64,
    pub nodes_read: u64,
    pub same: u64,
    pub columns: u64,
    pub sections: u64,
    pub payload_bytes: u64,
    pub dirty: u64,
    /// Nanoseconds the tick thread spent in `lod_tick` and `lod_message`.
    pub tick_ns: u64,
}

struct DimInfo {
    region_dir: PathBuf,
    has_sky: bool,
    files: Vec<RegionFileInfo>,
    /// `(rx, rz)` of every entry of `files` (`node_ready` looks a region up, not scans the list).
    file_set: HashSet<(i32, i32)>,
    files_tick: i32,
    planned: Vec<(i32, i32)>,
    refresh_tick: i32,
    /// The reach of the last import plan (chunks from `planned`).
    radius: i32,
    /// `files` holds a listing (the first one comes from a thread: the tick does not read the folder).
    listed: bool,
    /// A listing under way.
    listing: Option<std::sync::mpsc::Receiver<Vec<RegionFileInfo>>>,
}

impl DimInfo {
    /// The last import plan reaches region (rx, rz) (no plan yet: every region counts as reached).
    fn in_plan(&self, rx: i32, rz: i32) -> bool {
        self.planned.is_empty() || self.planned.iter().any(|&c| region_distance(rx, rz, c) <= self.radius)
    }
}

pub(crate) struct LodService {
    ingest: LodIngest,
    uid: u64,
    pool: JobPool<ReadDone>,
    dims: HashMap<i8, DimInfo>,
    /// Where each connection's player is: (dim, chunk, the tick it was last seen).
    seen: HashMap<u64, (i8, (i32, i32), i32)>,
    /// Finished reads by connection (not by entity id: a respawn gives the player a new one).
    done: HashMap<u64, Vec<ReadDone>>,
    housekeeping_tick: i32,
    /// The nodes (with their neighbours) whose sections changed in the drain of tick `routed_tick`.
    routed: HashSet<(i8, Node)>,
    routed_tick: i32,
    pub(crate) stats: LodStats,
}

fn read_uid(root: &Path) -> u64 {
    let file = root.join("uid.txt");
    if let Some(v) = std::fs::read_to_string(&file).ok().and_then(|t| u64::from_str_radix(t.trim(), 16).ok()) {
        return v;
    }
    let v: u64 = rand::random();
    let _ = std::fs::write(&file, format!("{v:016x}\n"));
    v
}

/// Opens `<world>/lod/`: a store of another format is emptied first.
fn open_store_dir(root: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(root)?;
    let version = root.join("version.txt");
    let found = std::fs::read_to_string(&version).unwrap_or_default();
    let want = format!("{STORE_VERSION} codec {}", mc_lod::codec::FORMAT);
    if found.trim() != want {
        for e in std::fs::read_dir(root)?.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let p = e.path();
            if p.is_dir() && name.starts_with('d') {
                let _ = std::fs::remove_dir_all(&p);
            } else if name.starts_with("import-d") {
                let _ = std::fs::remove_file(&p);
            }
        }
        std::fs::write(&version, format!("{want}\n"))?;
    }
    Ok(())
}

impl LodService {
    fn open(world_dir: &Path) -> std::io::Result<LodService> {
        let root = world_dir.join("lod");
        open_store_dir(&root)?;
        let ingest = LodIngest::open(&root, STORE_BUDGET, DEFAULT_TOP_LEVEL)?;
        Ok(LodService {
            ingest,
            uid: read_uid(&root),
            pool: JobPool::new("lod-send", 2),
            dims: HashMap::new(),
            seen: HashMap::new(),
            done: HashMap::new(),
            housekeeping_tick: i32::MIN,
            routed: HashSet::new(),
            routed_tick: i32::MIN,
            stats: LodStats::default(),
        })
    }

    /// The region files under node `(level, x, z)` are all imported (or there is nothing to import).
    fn node_ready(&self, dim: i8, node: Node) -> bool {
        let Some(info) = self.dims.get(&dim) else { return true };
        // (the folder was not listed yet: which regions exist is not known)
        if !info.listed {
            return false;
        }
        if self.ingest.import_idle() {
            return true;
        }
        // (a region the import plan does not reach is not going to be imported, so it is not waited for: the node is answered as it is, and a `Dirty` follows when a
        // later plan imports it)
        regions_ready(node, |rx, rz| info.file_set.contains(&(rx, rz)) && info.in_plan(rx, rz), |rx, rz| self.ingest.region_ready(dim, rx, rz))
    }

    /// Once a server tick (the first player's): positions, import plans, refresh, the changed sections, the finished reads.
    fn housekeeping(&mut self, tick: i32, brake: i32, far_max: i32, any_held: bool) {
        if self.housekeeping_tick == tick {
            return;
        }
        self.housekeeping_tick = tick;
        self.ingest.tick_flush();
        self.drain_changes(tick, any_held);
        self.ingest.set_paused(brake >= BRAKE_PAUSE_IMPORT);
        self.seen.retain(|_, v| tick - v.2 < 100);
        for r in self.pool.poll_many(256) {
            self.done.entry(r.link).or_default().push(r);
        }
        if tick % 100 == 0 {
            self.done.retain(|_, v| {
                v.retain(|d| d.at.elapsed().as_secs() < 30);
                !v.is_empty()
            });
        }
        let radius = far_max + IMPORT_MARGIN;
        let dims: Vec<i8> = self.dims.keys().copied().collect();
        for dim in dims {
            let centers: Vec<(i32, i32)> = self.seen.values().filter(|v| v.0 == dim).map(|v| v.1).collect();
            if centers.is_empty() {
                continue;
            }
            let info = self.dims.get_mut(&dim).expect("listed");
            // (audit S5: the folder is read on a thread, never by the tick; the listing is taken when it is there)
            let got = info.listing.as_ref().map(|rx| rx.try_recv());
            if let Some(got) = got {
                match got {
                    Ok(files) => {
                        info.file_set = files.iter().map(|f| (f.rx, f.rz)).collect();
                        info.files = files;
                        info.listed = true;
                        info.listing = None;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => info.listing = None,
                }
            }
            if info.listing.is_none() && (tick - info.files_tick >= 100 || !info.listed) {
                info.files_tick = tick;
                let dir = info.region_dir.clone();
                let (tx, rx) = std::sync::mpsc::channel();
                match std::thread::Builder::new().name("lod-list".into()).spawn(move || {
                    let _ = tx.send(list_regions(&dir));
                }) {
                    Ok(_) => info.listing = Some(rx),
                    // (no thread: read it here, as before)
                    Err(_) => {
                        info.files = list_regions(&info.region_dir);
                        info.file_set = info.files.iter().map(|f| (f.rx, f.rz)).collect();
                        info.listed = true;
                    }
                }
            }
            info.radius = radius;
            let moved = centers.iter().any(|c| !info.planned.iter().any(|p| (p.0 - c.0).abs().max((p.1 - c.1).abs()) < REPLAN_CHUNKS));
            if moved {
                info.planned = centers.clone();
                self.ingest.plan_import(ImportPlan {
                    region_dir: info.region_dir.clone(),
                    dim,
                    has_sky: info.has_sky,
                    center: centers[0],
                    radius,
                    more: centers[1..].to_vec(),
                    track_saves: true,
                });
            } else if info.listed && tick - info.refresh_tick >= REFRESH_TICKS && self.ingest.import_idle() {
                info.refresh_tick = tick;
                let near: Vec<&RegionFileInfo> = info.files.iter().filter(|f| centers.iter().any(|&c| region_distance(f.rx, f.rz, c) <= radius)).collect();
                if near.iter().any(|f| !self.ingest.region_ready(dim, f.rx, f.rz)) {
                    // (a region file that appeared since: explored land, imported like the first ones)
                    self.ingest.plan_import(ImportPlan {
                        region_dir: info.region_dir.clone(),
                        dim,
                        has_sky: info.has_sky,
                        center: centers[0],
                        radius,
                        more: centers[1..].to_vec(),
                        track_saves: true,
                    });
                } else {
                    let regions: Vec<(i32, i32)> = near.iter().map(|f| (f.rx, f.rz)).collect();
                    self.ingest.plan_refresh(RefreshPlan { region_dir: info.region_dir.clone(), dim, has_sky: info.has_sky, regions });
                }
            }
        }
    }

    /// Every 20 ticks: the sections that changed (a changed section hides or shows its neighbours' faces: the nodes around it count too), for the players'
    /// ticks of this tick to look their held nodes up in. Without a player holding anything the notes are dropped.
    fn drain_changes(&mut self, tick: i32, any_held: bool) {
        if tick % 20 != 0 {
            return;
        }
        let changed = self.ingest.take_changed();
        self.routed.clear();
        if changed.is_empty() || !any_held {
            return;
        }
        for k in changed {
            for dx in -1..=1 {
                for dz in -1..=1 {
                    self.routed.insert((k.dim(), (k.level(), k.x() + dx, k.z() + dz)));
                }
            }
        }
        self.routed_tick = tick;
    }
}

fn region_distance(rx: i32, rz: i32, center: (i32, i32)) -> i32 {
    let d = |r: i32, c: i32| (r * 32 - c).max(c - (r * 32 + 31)).max(0);
    d(rx, center.0).max(d(rz, center.1))
}

/// One column's answer: `Same` when the client's version is the current one, else the sections (surface only) and the end marker.
fn read_column(store: &StoreHandle, dim: i8, node: Node, have: u32) -> Answer {
    let (level, x, z) = node;
    let keys: Vec<SectionKey> = column_y_range(level).map(|y| SectionKey::new(dim, level, x, y, z)).filter(|&k| store.contains(k)).collect();
    let edges = |k: SectionKey| store.meta(k).map(|m| m.edges);
    let shown: Vec<SectionKey> = keys.into_iter().filter(|&k| !is_buried(k, &edges)).collect();
    let parts: Vec<(i32, u32)> = shown.iter().filter_map(|k| store.meta(*k).map(|m| (k.y(), m.version))).collect();
    let version = column_version(&parts);
    if version == have {
        return Answer::Same(node);
    }
    let mut payloads = Vec::new();
    let mut rows = Vec::new();
    let mut sent_parts = Vec::new();
    for k in &shown {
        let Ok(Some(bytes)) = store.get_bytes(*k) else { continue };
        if let Some(p) = lc::section_payloads(k.raw(), &bytes) {
            payloads.extend(p);
            rows.push(k.y() as i16);
            sent_parts.extend(parts.iter().find(|p| p.0 == k.y()).copied());
        }
    }
    // (a section that could not be read — evicted or compacted away meanwhile — is a hole: the version names what was sent, so the client asks again
    // instead of keeping the hole under the current version)
    let version = if sent_parts.len() == parts.len() { version } else { column_version(&sent_parts) };
    let sections = rows.len();
    payloads.push(lc::ToClient::ColumnEnd { dim, node, version, rows }.encode());
    Answer::Column { node, payloads, sections }
}

impl Net {
    fn lod_on(&self) -> bool {
        self.lod_cache && self.far_max > 0
    }

    fn send_lod(&mut self, idx: usize, payload: Vec<u8>) {
        let tick = self.ticks;
        let size = payload.len() as i32;
        self.send(idx, tick, &CustomPayload { channel: JString::from(lc::CHANNEL), size, data: Some(payload) });
    }

    /// The counters of the service (`None` before it started).
    pub fn lod_stats(&self) -> Option<LodStats> {
        self.lod_svc.as_ref().map(|s| s.stats)
    }

    /// The service has no read queued or finished waiting and its import is idle (tests).
    pub fn lod_idle(&self) -> bool {
        self.lod_opening.is_none() && self.lod_svc.as_ref().is_none_or(|s| s.ingest.import_idle() && s.ingest.busy() == 0 && s.pool.pending() == 0 && s.done.is_empty())
    }

    /// One line for the console (`MC_TICKSTAT`, the measurements): what the service sent and what building the store cost.
    pub fn lod_report(&self) -> Option<String> {
        let s = self.lod_svc.as_ref()?;
        let (st, ing) = (s.stats, s.ingest.stats());
        Some(format!(
            "caps {} wants {} nodes read {} (same {}, columns {}), {} sections {} KB sent, dirty {}, tick thread {:.1} ms in all | store {} KB in {} files; built from {} chunks in {} regions: import {:.1} s, mips {:.1} s of worker time, {} errors",
            st.caps,
            st.wants,
            st.nodes_read,
            st.same,
            st.columns,
            st.sections,
            st.payload_bytes / 1024,
            st.dirty,
            st.tick_ns as f64 / 1e6,
            s.ingest.store().total_bytes() / 1024,
            s.ingest.store().file_count(),
            ing.imported_chunks,
            ing.imported_regions,
            ing.import_ns as f64 / 1e9,
            ing.mips_ns as f64 / 1e9,
            ing.errors
        ))
    }

    /// No service has been made (tests: off is off).
    pub fn lod_svc_none(&self) -> bool {
        self.lod_svc.is_none()
    }

    /// The store of the service (tests).
    pub fn lod_store(&self) -> Option<StoreHandle> {
        self.lod_svc.as_ref().map(|s| s.ingest.store_handle())
    }

    /// `MCRS|Lod` from player `idx`.
    pub(crate) fn lod_message(&mut self, idx: usize, data: Option<&[u8]>) {
        if !self.lod_on() {
            return;
        }
        let t0 = Instant::now();
        // (the Want messages of a tick are counted before one is decoded: a flood costs a compare each)
        if data.is_some_and(lc::ToServer::is_want) {
            let (tick, l) = (self.ticks, &mut self.players[idx].lod);
            if l.st.want_tick != tick {
                (l.st.want_tick, l.st.wants, l.st.reasks) = (tick, 0, 0);
            }
            l.st.wants += 1;
            if l.st.wants > MAX_WANTS_PER_TICK {
                return;
            }
        }
        match data.and_then(lc::ToServer::decode) {
            Some(lc::ToServer::Hello { distance_chunks }) => {
                let l = &mut self.players[idx].lod;
                l.distance = (distance_chunks as i32).clamp(1, self.far_max);
                l.caps_due = true;
            }
            Some(lc::ToServer::Want { dim, nodes }) => {
                let l = &mut self.players[idx].lod;
                if l.distance == 0 || l.st.dim != Some(dim) {
                    return;
                }
                let tick = self.ticks;
                if l.st.want_tick != tick {
                    (l.st.want_tick, l.st.wants, l.st.reasks) = (tick, 0, 0);
                }
                for (node, have) in nodes {
                    l.st.cancelled.remove(&node);
                    if l.st.queue.len() >= MAX_QUEUE {
                        break;
                    }
                    // (a node no client's view can ask for: a level above the pyramid's top, a corner outside the section key's range)
                    if node.0 > DEFAULT_TOP_LEVEL || !node_in_range(node) {
                        continue;
                    }
                    // (a node far past the player's LOD distance: no client's plan has it; it would only cost reads and `held` entries)
                    if l.st.center.is_some_and(|c| node_edge_dist(node, c) > i64::from(l.distance) + HELD_MARGIN) {
                        continue;
                    }
                    // (asked again: the older entry goes, and what the client holds is not "held" any more until it is answered; a
                    // flood of asks again is left with the older entry, which is answered all the same)
                    // (the tick of the first ask stays: a client asking every 20 s must not push the forced read of a node that never gets ready
                    // back for ever)
                    let mut asked_at = tick;
                    if !l.st.queued.insert(node) {
                        if l.st.reasks >= MAX_REASKS_PER_TICK {
                            continue;
                        }
                        l.st.reasks += 1;
                        if let Some(e) = l.st.queue.iter().find(|e| e.0 == node) {
                            asked_at = e.2;
                        }
                        l.st.queue.retain(|e| e.0 != node);
                    }
                    l.st.queue.push_back((node, have, asked_at, 0));
                }
                if let Some(s) = self.lod_svc.as_mut() {
                    s.stats.wants += 1;
                }
            }
            Some(lc::ToServer::Unwant { dim, nodes }) => {
                let l = &mut self.players[idx].lod;
                if l.distance == 0 || l.st.dim != Some(dim) {
                    return;
                }
                l.st.unwant(&nodes);
            }
            None => {}
        }
        if let Some(s) = self.lod_svc.as_mut() {
            s.stats.tick_ns += t0.elapsed().as_nanos() as u64;
        }
    }

    /// Player `idx`'s share of the tick: answers its Hello, starts the reads it asked for, sends what finished within its budget, announces what changed.
    pub(crate) fn lod_tick(&mut self, world: &World, idx: usize, x: f64, z: f64) {
        if !self.lod_on() || self.players[idx].lod.distance == 0 {
            return;
        }
        let t0 = Instant::now();
        let dim = world.dimension as i8;
        let covered = world.dimension == 0 || world.dimension == 1;
        let Some(storage) = world.storage.as_ref() else { return };
        let tick = self.ticks;
        let link_id = u64::from(self.players[idx].conn);
        let center = ((x.floor() as i32) >> 4, (z.floor() as i32) >> 4);
        if self.lod_svc.is_none() {
            // (audit S5: the store is opened on a thread of its own: an old one is deleted there (GBs), a big one is scanned; the Hello is answered when it is open)
            use std::sync::mpsc::TryRecvError;
            let opened = match self.lod_opening.as_ref().map(|rx| rx.try_recv()) {
                None => {
                    let world_dir = if world.dimension == 0 { storage.dir.clone() } else { storage.dir.parent().map(Path::to_path_buf).unwrap_or_else(|| storage.dir.clone()) };
                    let (tx, rx) = std::sync::mpsc::channel();
                    let dir = world_dir.clone();
                    match std::thread::Builder::new().name("lod-svc-open".into()).spawn(move || {
                        let _ = tx.send(LodService::open(&dir));
                    }) {
                        Ok(_) => {
                            self.lod_opening = Some(rx);
                            return;
                        }
                        // (no thread: here, as before)
                        Err(_) => LodService::open(&world_dir),
                    }
                }
                Some(Err(TryRecvError::Empty)) => return,
                Some(Err(TryRecvError::Disconnected)) => Err(std::io::Error::other("the opening thread ended")),
                Some(Ok(r)) => r,
            };
            self.lod_opening = None;
            match opened {
                Ok(s) => self.lod_svc = Some(s),
                Err(e) => {
                    crate::slog!("[lod] the world's LOD store could not be opened: {e}");
                    self.lod_cache = false;
                    return;
                }
            }
        }
        let brake = self.far_brake.level();
        let far_max = self.far_max;
        let any_held = self.players.iter().any(|p| p.lod.st.has_stake());
        let mut svc = self.lod_svc.take().expect("made above");
        svc.housekeeping(tick, brake, far_max, any_held);
        if covered {
            svc.dims.entry(dim).or_insert_with(|| DimInfo {
                region_dir: storage.dir.join("region"),
                has_sky: world.has_sky_light,
                files: Vec::new(),
                file_set: HashSet::new(),
                files_tick: i32::MIN / 2,
                planned: Vec::new(),
                refresh_tick: tick,
                radius: 0,
                listed: false,
                listing: None,
            });
            svc.seen.insert(link_id, (dim, center, tick));
        }
        // a new dimension starts the client over
        let mut link = std::mem::take(&mut self.players[idx].lod);
        if link.st.dim != Some(dim) {
            link.st = LodState { epoch: link.st.epoch.wrapping_add(1), dim: Some(dim), ..Default::default() };
        }
        let mut out: Vec<Vec<u8>> = Vec::new();
        // the Hello: the capabilities
        if link.caps_due {
            link.caps_due = false;
            svc.stats.caps += 1;
            out.push(lc::ToClient::Caps { world_uid: svc.uid, max_distance_chunks: far_max as u16, top_level: DEFAULT_TOP_LEVEL }.encode());
        }
        link.st.center = Some(center);
        if covered {
            let st = &mut link.st;
            // 1. finished reads (whatever the brake says: a read not claimed would hold its slot for good)
            st.expire_reads(tick);
            if let Some(list) = svc.done.remove(&link_id) {
                for d in list {
                    if d.epoch != st.epoch {
                        continue;
                    }
                    let node = d.answer.node();
                    // (a read that was given up: its answer is not wanted any more)
                    let Some(p) = st.finish_read(node) else { continue };
                    // (the client cancelled the node while this read was under way: the answer is not sent)
                    if st.cancelled.remove(&node) {
                        continue;
                    }
                    if p.stale {
                        st.requeue(node, p.have, tick);
                    } else {
                        st.outbox_push(d.answer);
                    }
                }
            }
            if st.pending.is_empty() {
                st.cancelled.clear();
            }
        }
        if covered && brake < BRAKE_STOP {
            let st = &mut link.st;
            // 2. new reads: the wanted nodes whose region is imported, coarse first, the nearest to the player first
            let store = svc.ingest.store_handle();
            let reads = st.pick_reads(center, tick, |node| svc.node_ready(dim, node));
            for (node, have) in reads {
                st.begin_read(node, have, tick);
                svc.stats.nodes_read += 1;
                let (s2, epoch) = (store.clone(), st.epoch);
                svc.pool.submit(0, move || ReadDone { at: Instant::now(), link: link_id, epoch, answer: read_column(&s2, dim, node, have) });
            }
            // 3. send within the budget (the brake scales it)
            let scale = (mc_net::far_ring::Brake::MAX_LEVEL - brake).max(0) as usize;
            let max_bytes = BYTES_PER_TICK * scale / mc_net::far_ring::Brake::MAX_LEVEL as usize;
            let max_sections = (SECTIONS_PER_TICK * scale).div_ceil(mc_net::far_ring::Brake::MAX_LEVEL as usize);
            let (mut bytes, mut sections) = (0usize, 0usize);
            let mut same: Vec<Node> = Vec::new();
            while let Some(a) = st.outbox.front() {
                let (cost, n) = (a.cost(), if let Answer::Column { sections, .. } = a { *sections } else { 0 });
                if (bytes > 0 || sections > 0) && (bytes + cost > max_bytes || sections + n > max_sections) {
                    break;
                }
                let a = st.outbox_pop().expect("peeked");
                bytes += cost;
                sections += n;
                match a {
                    Answer::Same(node) => {
                        st.held.insert(node);
                        svc.stats.same += 1;
                        same.push(node);
                    }
                    Answer::Column { node, payloads, sections: n } => {
                        st.held.insert(node);
                        svc.stats.columns += 1;
                        svc.stats.sections += n as u64;
                        svc.stats.payload_bytes += payloads.iter().map(|p| p.len() as u64).sum::<u64>();
                        out.extend(payloads);
                    }
                }
            }
            for part in same.chunks(lc::MAX_NODES) {
                out.push(lc::ToClient::Same { dim, nodes: part.to_vec() }.encode());
            }
        }
        // (the held set follows the player: what it left far behind is forgotten)
        if tick - link.st.held_prune_tick >= HELD_PRUNE_TICKS {
            link.st.held_prune_tick = tick;
            if covered {
                link.st.prune_held(center, link.distance);
            }
        }
        // 4. what changed since it was sent (batched)
        if svc.routed_tick == tick && link.st.has_stake() {
            link.st.apply_changes(dim, &svc.routed, tick);
        }
        if !link.st.dirty.is_empty() && tick - link.st.dirty_tick >= DIRTY_TICKS {
            link.st.dirty_tick = tick;
            let nodes: Vec<Node> = link.st.dirty.drain().collect();
            for n in &nodes {
                link.st.held.remove(n);
            }
            for part in nodes.chunks(lc::MAX_NODES) {
                svc.stats.dirty += part.len() as u64;
                out.push(lc::ToClient::Dirty { dim, nodes: part.to_vec() }.encode());
            }
        }
        svc.stats.tick_ns += t0.elapsed().as_nanos() as u64;
        self.players[idx].lod = link;
        self.lod_svc = Some(svc);
        for p in out {
            self.send_lod(idx, p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st_with(nodes: &[Node]) -> LodState {
        let mut st = LodState::default();
        for &n in nodes {
            st.queued.insert(n);
            st.queue.push_back((n, 0, 0, 0));
        }
        st
    }

    fn fill_pending(st: &mut LodState, n: usize) {
        for i in 0..n {
            st.begin_read((0, 90_000 + i as i32, 0), 0, 0);
        }
    }

    /// `pick_reads` as it was before the partial select (a full sort of the keys, the queue rebuilt through a set), for the comparison.
    fn pick_reads_old(st: &mut LodState, center: (i32, i32), tick: i32, mut ready: impl FnMut(Node) -> bool) -> Vec<(Node, u32)> {
        let room = if st.outbox_full() { 0 } else { MAX_INFLIGHT.saturating_sub(st.pending.len()) };
        if room == 0 || st.queue.is_empty() {
            return Vec::new();
        }
        let mut order: Vec<(std::cmp::Reverse<u8>, i64, usize)> = st
            .queue
            .iter()
            .enumerate()
            .filter(|(_, e)| e.3 <= tick || tick - e.2 >= WAIT_TICKS)
            .map(|(i, e)| (std::cmp::Reverse(e.0 .0), node_dist2(e.0, center), i))
            .collect();
        order.sort_unstable();
        let (mut checks, mut picked, mut deferred) = (0usize, Vec::<usize>::new(), Vec::new());
        for &(_, _, i) in &order {
            if picked.len() >= room || checks >= SCAN_PER_TICK {
                break;
            }
            let e = st.queue[i];
            if tick - e.2 < WAIT_TICKS {
                checks += 1;
                if !ready(e.0) {
                    deferred.push(i);
                    continue;
                }
            }
            picked.push(i);
        }
        for i in deferred {
            st.queue[i].3 = tick + RETRY_TICKS;
        }
        if picked.is_empty() {
            return Vec::new();
        }
        let out: Vec<(Node, u32)> = picked.iter().map(|&i| (st.queue[i].0, st.queue[i].1)).collect();
        let gone: HashSet<usize> = picked.into_iter().collect();
        let old = std::mem::take(&mut st.queue);
        for (i, e) in old.into_iter().enumerate() {
            if gone.contains(&i) {
                st.queued.remove(&e.0);
            } else {
                st.queue.push_back(e);
            }
        }
        out
    }

    /// A queue of `n` nodes on a small grid (many equal keys: the same level and distance from the player), with a mix of waiting ticks and retry ticks.
    fn random_state(seed: &mut u64, n: usize, tick: i32) -> LodState {
        let mut next = move |m: u64| {
            *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (*seed >> 33) % m
        };
        let mut st = LodState::default();
        while st.queue.len() < n {
            let node = (next(3) as u8, next(40) as i32 - 20, next(40) as i32 - 20);
            if !st.queued.insert(node) {
                continue;
            }
            let asked = match next(8) {
                0 => tick - WAIT_TICKS - next(50) as i32, // waited long enough: read as it is
                _ => tick - next(100) as i32,
            };
            let retry = if next(4) == 0 { tick + 1 + next(20) as i32 } else { 0 };
            st.queue.push_back((node, next(5) as u32, asked, retry));
        }
        st
    }

    #[test]
    fn pick_reads_gives_the_same_picks_and_queue_as_the_full_sort() {
        let mut seed = 0x5eed_u64;
        for round in 0..400 {
            let n = [0usize, 1, 5, 30, 87, 88, 89, 90, 300, 1500][round % 10];
            let tick = 5000 + round as i32;
            let center = ((round as i32 % 17) - 8, (round as i32 % 11) - 5);
            let mut a = random_state(&mut seed, n, tick);
            let mut b = LodState::default();
            b.queue = a.queue.clone();
            b.queued = a.queued.clone();
            fill_pending(&mut a, round % 25);
            fill_pending(&mut b, round % 25);
            // (a node is "not ready" by a fixed rule of its coordinates, so both runs see the same answers; the order of the calls is the same too)
            let (mut ca, mut cb) = (Vec::new(), Vec::new());
            let got_a = pick_reads_old(&mut a, center, tick, |n| {
                ca.push(n);
                (n.1 + n.2).rem_euclid(3) != 0
            });
            let got_b = b.pick_reads(center, tick, |n| {
                cb.push(n);
                (n.1 + n.2).rem_euclid(3) != 0
            });
            assert_eq!(got_a, got_b, "round {round}: the picks");
            assert_eq!(ca, cb, "round {round}: the nodes asked about");
            assert_eq!(a.queue, b.queue, "round {round}: the queue (order and retry ticks)");
            assert_eq!(a.queued, b.queued, "round {round}: the queued set");
        }
    }

    /// Instructions (a PMU) of old and new `pick_reads` on 8 players filling a 4000-node queue: `LOD_PICK_BENCH=1`; the body is skipped otherwise.
    #[test]
    fn pick_reads_bench() {
        if std::env::var("LOD_PICK_BENCH").is_err() {
            return;
        }
        let Some(ctr) = crate::far_ring_bench::hw::Counter::open(0) else { panic!("no PMU") };
        let mut seed = 7u64;
        let tick = 5000;
        let ticks = 40;
        let mut res = String::new();
        for (name, old) in [("old", true), ("new", false), ("old", true), ("new", false)] {
            let mut players: Vec<LodState> = (0..8)
                .map(|_| {
                    let mut st = random_state(&mut seed, 4000, tick);
                    for e in st.queue.iter_mut() {
                        e.2 = tick;
                        e.3 = 0;
                    }
                    st
                })
                .collect();
            let (mut picks, mut t0) = (0usize, 0u64);
            let before = ctr.read();
            for t in 0..ticks {
                for (i, st) in players.iter_mut().enumerate() {
                    st.pending.clear();
                    let center = (i as i32, -(i as i32));
                    let got = if old { pick_reads_old(st, center, tick + t, |_| true) } else { st.pick_reads(center, tick + t, |_| true) };
                    picks += got.len();
                }
                if t == 0 {
                    t0 = ctr.read() - before;
                }
            }
            let total = ctr.read() - before;
            res += &format!("{name}: {} instr per tick (8 players, queue 4000 shrinking, {picks} picks over {ticks} ticks; first tick {t0})
", total / ticks as u64);
        }
        panic!("
{res}");
    }

    fn column(node: Node, bytes: usize) -> Answer {
        Answer::Column { node, payloads: vec![vec![0u8; bytes]], sections: 1 }
    }

    /// `node_ready`'s old scan of the file list, for the comparison.
    fn scan_ready(files: &[RegionFileInfo], node: Node, ready: impl Fn(i32, i32) -> bool) -> bool {
        let size = 32i64 << node.0;
        let (x0, z0) = (node.1 as i64 * size, node.2 as i64 * size);
        let (rx0, rx1) = ((x0 >> 9) as i32, ((x0 + size - 1) >> 9) as i32);
        let (rz0, rz1) = ((z0 >> 9) as i32, ((z0 + size - 1) >> 9) as i32);
        (rz0..=rz1).all(|rz| (rx0..=rx1).all(|rx| !files.iter().any(|f| f.rx == rx && f.rz == rz) || ready(rx, rz)))
    }

    fn tmp_world(tag: &str) -> PathBuf {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-lodsvc-unit-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(p.join("region")).unwrap();
        p
    }

    fn fake_region(world: &Path, rx: i32, rz: i32) {
        std::fs::write(world.join("region").join(format!("r.{rx}.{rz}.mca")), vec![0u8; 9000]).unwrap();
    }

    fn dim_info(world: &Path) -> DimInfo {
        DimInfo {
            region_dir: world.join("region"),
            has_sky: true,
            files: Vec::new(),
            file_set: HashSet::new(),
            files_tick: i32::MIN / 2,
            planned: Vec::new(),
            refresh_tick: 0,
            radius: 0,
            listed: false,
            listing: None,
        }
    }

    /// Audit S1: a region the import plan does not reach is never going to be ready, so a node over it is not held back while the import is busy.
    #[test]
    fn a_region_outside_the_import_plan_does_not_hold_a_node_back() {
        let world = tmp_world("s1");
        fake_region(&world, 0, 0);
        fake_region(&world, 50, 50);
        let mut svc = LodService::open(&world).unwrap();
        let mut info = dim_info(&world);
        info.files = list_regions(&info.region_dir);
        info.file_set = info.files.iter().map(|f| (f.rx, f.rz)).collect();
        info.planned = vec![(0, 0)];
        info.radius = 28;
        info.listed = true;
        svc.dims.insert(0, info);
        // the import is busy (paused inside the first region)
        svc.ingest.set_paused(true);
        svc.ingest.plan_import(ImportPlan { region_dir: world.join("region"), dim: 0, has_sky: true, center: (0, 0), radius: 28, more: Vec::new(), track_saves: true });
        let t0 = Instant::now();
        while svc.ingest.paused_waits() == 0 && t0.elapsed() < std::time::Duration::from_secs(20) {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(!svc.ingest.import_idle());
        let far = (0u8, 50 * 16, 50 * 16);
        let near = (0u8, 1, 1);
        assert!(svc.node_ready(0, far), "region (50,50) is outside the plan: the node is read as it is");
        assert!(!svc.node_ready(0, near), "region (0,0) is in the plan and not imported yet");
        svc.ingest.set_paused(false);
        let _ = std::fs::remove_dir_all(&world);
    }

    /// Audit S1: a player who moved less than `REPLAN_CHUNKS` from the planned centre sees nothing past the plan's radius.
    #[test]
    #[allow(clippy::assertions_on_constants)]
    fn the_replan_distance_is_inside_the_import_margin() {
        assert!(REPLAN_CHUNKS <= IMPORT_MARGIN, "a player {REPLAN_CHUNKS} chunks from the plan's centre would see regions the plan did not import");
    }

    /// Audit S5: the region folder is listed on a thread, not by the tick; a node is not read before the first listing is in.
    #[test]
    fn the_region_folder_is_listed_off_the_tick_thread() {
        let world = tmp_world("s5l");
        fake_region(&world, 0, 0);
        fake_region(&world, 1, 0);
        let mut svc = LodService::open(&world).unwrap();
        svc.dims.insert(0, dim_info(&world));
        svc.seen.insert(1, (0, (0, 0), 0));
        svc.housekeeping(0, 6, 12, false);
        assert!(svc.dims[&0].files.is_empty(), "the tick did not read the folder");
        assert!(!svc.node_ready(0, (0, 1, 1)), "no listing yet: not ready");
        let mut tick = 1;
        let t0 = Instant::now();
        while svc.dims[&0].files.len() < 2 && t0.elapsed() < std::time::Duration::from_secs(20) {
            svc.seen.insert(1, (0, (0, 0), tick));
            svc.housekeeping(tick, 6, 12, false);
            tick += 1;
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(svc.dims[&0].files.len(), 2, "the listing arrived");
        assert!(svc.dims[&0].file_set.contains(&(1, 0)));
        // a folder listed again later is picked up (every 100 ticks)
        fake_region(&world, 2, 0);
        let t0 = Instant::now();
        while svc.dims[&0].files.len() < 3 && t0.elapsed() < std::time::Duration::from_secs(20) {
            tick += 1;
            svc.seen.insert(1, (0, (0, 0), tick + 100));
            svc.housekeeping(tick + 100, 6, 12, false);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(svc.dims[&0].files.len(), 3);
        svc.ingest.set_paused(false);
        let _ = std::fs::remove_dir_all(&world);
    }

    #[test]
    fn node_ready_by_the_index_is_what_the_scan_says() {
        let files: Vec<RegionFileInfo> =
            (-6i32..6).flat_map(|rx| (-6i32..6).map(move |rz| (rx, rz))).filter(|&(rx, rz)| (rx * 7 + rz * 13).rem_euclid(3) != 0).map(|(rx, rz)| RegionFileInfo { rx, rz, len: 1, mtime: 1 }).collect();
        let set: HashSet<(i32, i32)> = files.iter().map(|f| (f.rx, f.rz)).collect();
        let ready = |rx: i32, rz: i32| (rx + rz).rem_euclid(2) == 0;
        let (mut yes, mut no) = (0, 0);
        for level in 0..=7u8 {
            for x in -9..9 {
                for z in -9..9 {
                    let want = scan_ready(&files, (level, x, z), ready);
                    assert_eq!(regions_ready((level, x, z), |rx, rz| set.contains(&(rx, rz)), ready), want, "node {level} {x} {z}");
                    if want {
                        yes += 1;
                    } else {
                        no += 1;
                    }
                }
            }
        }
        assert!(yes > 100 && no > 100, "the comparison is not vacuous: {yes} ready, {no} not");
        // no file at all: ready
        assert!(regions_ready((7, 0, 0), |_, _| false, |_, _| false));
    }

    #[test]
    fn reads_start_coarse_first_then_the_nearest_to_where_the_player_is_now() {
        let mut nodes: Vec<Node> = (0..40).map(|i| (0u8, i, 0)).collect();
        nodes.push((3, 0, 0));
        nodes.push((2, 5, 5));
        let mut st = st_with(&nodes);
        let got: Vec<Node> = st.pick_reads((0, 0), 100, |_| true).into_iter().map(|p| p.0).collect();
        assert_eq!(got.len(), MAX_INFLIGHT, "up to the room");
        assert_eq!(&got[..4], &[(3, 0, 0), (2, 5, 5), (0, 0, 0), (0, 1, 0)], "coarse levels first, then the nearest");
        assert_eq!(st.queue.len(), nodes.len() - MAX_INFLIGHT);
        assert_eq!(st.queued.len(), st.queue.len(), "the set follows the list");
        // the same queue with the player far along x (a fast move): the nodes at its feet go first, whatever the order they were asked in
        let mut st = st_with(&nodes);
        let got: Vec<Node> = st.pick_reads((79, 0), 100, |_| true).into_iter().map(|p| p.0).collect();
        assert_eq!(&got[2..5], &[(0, 39, 0), (0, 38, 0), (0, 37, 0)]);
        // no room: nothing
        fill_pending(&mut st, MAX_INFLIGHT);
        assert!(st.pick_reads((0, 0), 100, |_| true).is_empty());
    }

    #[test]
    fn a_node_that_is_not_ready_waits_its_turn_without_holding_the_others_and_is_read_anyway_after_the_wait() {
        let mut nodes: Vec<Node> = vec![(5, 0, 0)];
        nodes.extend((0..30).map(|i| (0u8, i, 0)));
        let mut st = st_with(&nodes);
        let got = st.pick_reads((0, 0), 10, |n| n.0 != 5);
        assert_eq!(got.len(), MAX_INFLIGHT);
        assert!(got.iter().all(|p| p.0 .0 == 0), "the coarse node that is not ready is passed over");
        assert_eq!(st.queue.iter().find(|e| e.0 == (5, 0, 0)).map(|e| e.3), Some(10 + RETRY_TICKS), "and looked at again later");
        // until then it is not even asked about
        st.pending.clear();
        let mut asked = Vec::new();
        let got = st.pick_reads((0, 0), 12, |n| {
            asked.push(n);
            true
        });
        assert_eq!(got.len(), 6);
        assert!(!asked.contains(&(5, 0, 0)));
        // a node that waited WAIT_TICKS is read as it is
        st.pending.clear();
        let got = st.pick_reads((0, 0), WAIT_TICKS, |_| panic!("a forced read is not looked at"));
        assert_eq!(got.iter().map(|p| p.0).collect::<Vec<_>>(), vec![(5, 0, 0)]);
        assert!(st.queue.is_empty() && st.queued.is_empty());
    }

    #[test]
    fn a_long_list_of_nodes_that_are_not_ready_does_not_starve_a_ready_one_behind_them() {
        let mut nodes: Vec<Node> = (0..200).map(|i| (1u8, i, 0)).collect();
        nodes.push((0, 500, 0));
        let mut st = st_with(&nodes);
        let mut found = None;
        for tick in 0..6 {
            let got = st.pick_reads((0, 0), tick, |n| n.0 == 0);
            if !got.is_empty() {
                found = Some((tick, got));
                break;
            }
        }
        let (tick, got) = found.expect("found within a few ticks");
        assert!(tick <= 4, "tick {tick}");
        assert_eq!(got[0].0, (0, 500, 0));
    }

    #[test]
    fn an_unwant_leaves_nothing_of_the_node_to_send_and_remembers_a_read_under_way() {
        let mut st = st_with(&[(0, 1, 1), (0, 2, 2), (0, 3, 3)]);
        st.outbox.push_back(Answer::Same((0, 2, 2)));
        st.outbox.push_back(Answer::Same((0, 9, 9)));
        fill_pending(&mut st, 1);
        st.unwant(&[(0, 2, 2), (0, 3, 3), (0, 7, 7)]);
        assert_eq!(st.queue.iter().map(|e| e.0).collect::<Vec<_>>(), vec![(0, 1, 1)]);
        assert_eq!(st.queued, HashSet::from([(0, 1, 1)]));
        assert_eq!(st.outbox.len(), 1);
        assert_eq!(st.outbox[0].node(), (0, 9, 9));
        assert!(st.cancelled.contains(&(0, 2, 2)) && st.cancelled.contains(&(0, 7, 7)));
        // nothing under way: nothing to remember
        let mut st = LodState::default();
        st.unwant(&[(0, 1, 1)]);
        assert!(st.cancelled.is_empty());
        // the cap holds
        fill_pending(&mut st, 1);
        let many: Vec<Node> = (0..MAX_CANCELLED as i32 + 50).map(|i| (0, i, 0)).collect();
        st.unwant(&many);
        assert_eq!(st.cancelled.len(), MAX_CANCELLED);
    }

    #[test]
    fn the_held_set_follows_the_player_and_stays_bounded_over_a_long_flight() {
        let mut st = LodState::default();
        // a flight along x, 4 chunks a step, 4 level-0 nodes answered each step (a node is 2 chunks wide), the set pruned every 50 steps
        let mut peak = 0;
        for step in 0..5000i32 {
            let cx = step * 4;
            for k in 0..4 {
                st.held.insert((0, (cx >> 1) + 20 + k, 0));
            }
            if step % 50 == 49 {
                st.prune_held((cx, 0), 32);
                peak = peak.max(st.held.len());
            }
        }
        assert!(peak < 200, "held peaked at {peak}");
        assert!(st.held.len() < 200);
        // what stays is near the player
        let cx = 4999 * 4;
        assert!(st.held.iter().all(|&n| node_edge_dist(n, (cx, 0)) <= 32 + HELD_MARGIN));
        // a coarse node over the player stays, a far one goes; the dirty set follows
        let mut st = LodState::default();
        st.held.extend([(7, 7, 0), (7, 100, 100), (0, 10, 0), (0, 10, 1)]);
        st.dirty.extend([(7, 100, 100), (7, 7, 0)]);
        let gone = st.prune_held((2000, 0), 32);
        assert_eq!(gone, 3);
        assert_eq!(st.held, HashSet::from([(7, 7, 0)]));
        assert_eq!(st.dirty, HashSet::from([(7, 7, 0)]));
        // nothing held, nothing to do
        assert_eq!(LodState::default().prune_held((0, 0), 80), 0);
    }

    #[test]
    fn node_distances() {
        assert!(node_in_range((0, (1 << 20) - 1, -((1 << 20) - 1))) && !node_in_range((0, 1 << 20, 0)) && !node_in_range((0, i32::MIN, 0)));
        // level 0, node 0: chunks 0..1, centre at chunk 1 (block 16 -> chunk 1)
        assert_eq!(node_edge_dist((0, 0, 0), (0, 0)), 0);
        assert_eq!(node_edge_dist((0, 0, 0), (5, 0)), 4);
        assert_eq!(node_edge_dist((0, -1, 0), (5, 0)), 6);
        assert_eq!(node_edge_dist((7, 0, 0), (200, 100)), 0, "inside a level 7 node (256 chunks)");
        assert_eq!(node_dist2((0, 0, 0), (1, 1)), 0);
        assert!(node_dist2((0, 0, 0), (0, 0)) < node_dist2((0, 5, 0), (0, 0)));
        // the extreme corner does not overflow
        let _ = node_dist2((7, (1 << 20) - 1, -(1 << 20) + 1), (1_875_000, -1_875_000));
        let _ = node_edge_dist((7, (1 << 20) - 1, -(1 << 20) + 1), (i32::MIN, i32::MAX));
    }
    #[test]
    fn a_read_that_never_comes_back_frees_its_slot_and_a_late_answer_is_dropped() {
        let mut st = LodState::default();
        fill_pending(&mut st, MAX_INFLIGHT);
        st.queue.push_back(((0, 1, 1), 0, 0, 0));
        st.queued.insert((0, 1, 1));
        assert!(st.pick_reads((0, 0), 5, |_| true).is_empty(), "all slots are taken");
        st.expire_reads(READ_TIMEOUT_TICKS - 1);
        assert_eq!(st.pending.len(), MAX_INFLIGHT, "not yet");
        st.expire_reads(READ_TIMEOUT_TICKS);
        assert!(st.pending.is_empty());
        let got = st.pick_reads((0, 0), READ_TIMEOUT_TICKS, |_| true);
        assert_eq!(got.len(), 1, "a read starts again");
        st.begin_read(got[0].0, got[0].1, READ_TIMEOUT_TICKS);
        // the answer of an expired read finds no entry: it is dropped, it does not free a slot of another read
        assert!(st.finish_read((0, 90_000, 0)).is_none());
        assert_eq!(st.pending.len(), 1);
    }

    #[test]
    fn a_flood_of_wanted_nodes_cannot_grow_the_outbox_past_its_cap() {
        // every read finishes at once with a big column; the client's budget drains BYTES_PER_TICK a tick
        let mut st = LodState::default();
        let col = 20 * 1024;
        let mut next = 0i32;
        let mut peak = 0usize;
        for tick in 0..2000 {
            // (a modified client keeps the queue full of nodes it holds nothing of)
            while st.queue.len() < MAX_QUEUE {
                st.queued.insert((0, next, 0));
                st.queue.push_back(((0, next, 0), 0, tick, 0));
                next += 1;
            }
            for (node, have) in st.pick_reads((0, 0), tick, |_| true) {
                st.begin_read(node, have, tick);
                let p = st.finish_read(node).expect("pending");
                assert_eq!(p.have, have);
                st.outbox_push(column(node, col));
            }
            // the send: a tick's bytes
            let mut bytes = 0;
            while let Some(a) = st.outbox.front() {
                if bytes > 0 && bytes + a.cost() > BYTES_PER_TICK {
                    break;
                }
                bytes += a.cost();
                st.outbox_pop();
            }
            peak = peak.max(st.outbox_bytes);
            assert_eq!(st.outbox_bytes, st.outbox.iter().map(Answer::cost).sum::<usize>(), "the byte count follows the list");
        }
        assert!(peak <= OUTBOX_MAX_BYTES + MAX_INFLIGHT * (col + 64), "outbox peaked at {peak} bytes");
        assert!(peak >= OUTBOX_MAX_BYTES, "the flood did reach the cap ({peak}): the test is not vacuous");
        // nothing was dropped silently: the nodes not read yet are all still in the queue, and the reads go on as it drains
        assert_eq!(st.queued.len(), st.queue.len());
        assert!(st.queue.len() >= MAX_QUEUE - MAX_INFLIGHT);
        // many tiny answers are capped by count
        let mut st = LodState::default();
        for i in 0..OUTBOX_MAX_ANSWERS as i32 {
            st.outbox_push(Answer::Same((0, i, 0)));
        }
        assert!(st.outbox_full());
        st.queued.insert((1, 0, 0));
        st.queue.push_back(((1, 0, 0), 0, 0, 0));
        assert!(st.pick_reads((0, 0), 1, |_| true).is_empty());
        st.outbox_pop();
        assert_eq!(st.pick_reads((0, 0), 1, |_| true).len(), 1);
    }

    #[test]
    fn unwant_keeps_the_outbox_byte_count() {
        let mut st = LodState::default();
        st.outbox_push(column((0, 1, 1), 1000));
        st.outbox_push(column((0, 2, 2), 2000));
        st.unwant(&[(0, 1, 1)]);
        assert_eq!(st.outbox_bytes, st.outbox.iter().map(Answer::cost).sum::<usize>());
        assert_eq!(st.outbox.len(), 1);
    }

    #[test]
    fn a_change_while_an_answer_is_under_way_or_waiting_is_never_lost() {
        let mut st = LodState::default();
        let routed: HashSet<(i8, Node)> = HashSet::from([(0, (0, 1, 1)), (0, (0, 2, 2)), (0, (0, 3, 3)), (1, (0, 4, 4))]);
        // 1: a read under way: its answer is not sent but read again, with the version the client had
        st.begin_read((0, 1, 1), 77, 5);
        // 2: an answer waiting: it leaves the outbox and the node is read again
        st.outbox_push(column((0, 2, 2), 500));
        // 3: sent before: announced
        st.held.insert((0, 3, 3));
        // 4: another dimension's change is not ours
        st.begin_read((0, 4, 4), 0, 5);
        assert!(st.has_stake());
        st.apply_changes(0, &routed, 9);
        assert!(st.pending[0].stale && !st.pending[1].stale);
        assert!(st.outbox.is_empty() && st.outbox_bytes == 0);
        assert_eq!(st.queue.iter().map(|e| e.0).collect::<Vec<_>>(), vec![(0, 2, 2)]);
        assert_eq!(st.dirty, HashSet::from([(0, 3, 3)]));
        // the stale read finishes: requeue (what the tick does)
        let p = st.finish_read((0, 1, 1)).unwrap();
        assert!(p.stale);
        st.requeue((0, 1, 1), p.have, 10);
        assert!(st.queue.iter().any(|e| e.0 == (0, 1, 1) && e.1 == 77));
        // asked twice is one entry
        st.requeue((0, 1, 1), 0, 11);
        assert_eq!(st.queue.len(), 2);
        // nothing at stake: nothing to do
        assert!(!LodState::default().has_stake());
    }
}
