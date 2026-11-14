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
/// A wanted node whose region is not imported yet waits this long (ticks), then is answered from what the store has.
const WAIT_TICKS: i32 = 1200;
/// Ticks between two looks at the region files near the players.
pub const REFRESH_TICKS: i32 = 600;
/// Ticks between two `Dirty` messages.
const DIRTY_TICKS: i32 = 40;
/// The import reaches this far (chunks) past the farthest LOD distance a client may ask for.
const IMPORT_MARGIN: i32 = 8;
/// A player moved this far (chunks) from where the import was planned: plan it again.
const REPLAN_CHUNKS: i32 = 24;
/// The store's byte budget.
const STORE_BUDGET: u64 = 4 * 1024 * 1024 * 1024;
/// The store format: a different one empties `<world>/lod/`.
const STORE_VERSION: &str = "lod-server-store 1";
/// Brake level from which nothing new is read or sent.
const BRAKE_STOP: i32 = 6;
/// Brake level from which the import waits.
const BRAKE_PAUSE_IMPORT: i32 = 3;

type Node = (u8, i32, i32);

/// Whether a node's corner is inside the section key's range (`unsigned_abs`: `i32::MIN` has no `abs()`).
fn node_in_range(node: Node) -> bool {
    node.1.unsigned_abs() < (1 << 20) && node.2.unsigned_abs() < (1 << 20)
}

/// What a read job found.
enum Answer {
    Same(Node),
    Column { node: Node, payloads: Vec<Vec<u8>>, sections: usize },
}

struct ReadDone {
    at: Instant,
    eid: u64,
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
    /// Asked for and not read yet: the node, the version the client has, and the tick it was asked.
    queue: VecDeque<(Node, u32, i32)>,
    /// The nodes in `queue` (a new node is not looked for in the list).
    queued: HashSet<Node>,
    /// The tick `wants` and `reasks` count for.
    want_tick: i32,
    wants: u32,
    reasks: u32,
    /// Nodes answered: they get a `Dirty` when they change.
    held: HashSet<Node>,
    dirty: HashSet<Node>,
    dirty_tick: i32,
    inflight: usize,
    /// Finished payloads waiting for budget.
    outbox: VecDeque<Answer>,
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
    files_tick: i32,
    planned: Vec<(i32, i32)>,
    refresh_tick: i32,
}

pub(crate) struct LodService {
    ingest: LodIngest,
    uid: u64,
    pool: JobPool<ReadDone>,
    dims: HashMap<i8, DimInfo>,
    /// Where each player is: (dim, chunk, the tick it was last seen).
    seen: HashMap<u64, (i8, (i32, i32), i32)>,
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
        if self.ingest.import_idle() {
            return true;
        }
        let Some(info) = self.dims.get(&dim) else { return true };
        let size = 32i64 << node.0;
        let (x0, z0) = (node.1 as i64 * size, node.2 as i64 * size);
        let (rx0, rx1) = ((x0 >> 9) as i32, ((x0 + size - 1) >> 9) as i32);
        let (rz0, rz1) = ((z0 >> 9) as i32, ((z0 + size - 1) >> 9) as i32);
        (rz0..=rz1).all(|rz| (rx0..=rx1).all(|rx| !info.files.iter().any(|f| f.rx == rx && f.rz == rz) || self.ingest.region_ready(dim, rx, rz)))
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
            self.done.entry(r.eid).or_default().push(r);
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
            if tick - info.files_tick >= 100 || info.files.is_empty() {
                info.files = list_regions(&info.region_dir);
                info.files_tick = tick;
            }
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
            } else if tick - info.refresh_tick >= REFRESH_TICKS && self.ingest.import_idle() {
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
    for k in &shown {
        let Ok(Some(bytes)) = store.get_bytes(*k) else { continue };
        if let Some(p) = lc::section_payloads(k.raw(), &bytes) {
            payloads.extend(p);
            rows.push(k.y() as i16);
        }
    }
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
        self.lod_svc.as_ref().is_none_or(|s| s.ingest.import_idle() && s.ingest.busy() == 0 && s.pool.pending() == 0 && s.done.is_empty())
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
                    if l.st.queue.len() >= MAX_QUEUE {
                        break;
                    }
                    // (a node no client's view can ask for: a level above the pyramid's top, a corner outside the section key's range)
                    if node.0 > DEFAULT_TOP_LEVEL || !node_in_range(node) {
                        continue;
                    }
                    // (asked again: the older entry goes, and what the client holds is not "held" any more until it is answered; a
                    // flood of asks again is left with the older entry, which is answered all the same)
                    if !l.st.queued.insert(node) {
                        if l.st.reasks >= MAX_REASKS_PER_TICK {
                            continue;
                        }
                        l.st.reasks += 1;
                        l.st.queue.retain(|e| e.0 != node);
                    }
                    l.st.queue.push_back((node, have, tick));
                }
                if let Some(s) = self.lod_svc.as_mut() {
                    s.stats.wants += 1;
                }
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
        let eid = self.players[idx].eid;
        if self.lod_svc.is_none() {
            let world_dir = if world.dimension == 0 { storage.dir.clone() } else { storage.dir.parent().map(Path::to_path_buf).unwrap_or_else(|| storage.dir.clone()) };
            match LodService::open(&world_dir) {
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
        let any_held = self.players.iter().any(|p| !p.lod.st.held.is_empty());
        let mut svc = self.lod_svc.take().expect("made above");
        svc.housekeeping(tick, brake, far_max, any_held);
        if covered {
            svc.dims.entry(dim).or_insert_with(|| DimInfo {
                region_dir: storage.dir.join("region"),
                has_sky: world.has_sky_light,
                files: Vec::new(),
                files_tick: i32::MIN / 2,
                planned: Vec::new(),
                refresh_tick: tick,
            });
            svc.seen.insert(eid, (dim, ((x.floor() as i32) >> 4, (z.floor() as i32) >> 4), tick));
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
        if covered && brake < BRAKE_STOP {
            let st = &mut link.st;
            // 1. finished reads
            if let Some(list) = svc.done.remove(&eid) {
                for d in list {
                    if d.epoch == st.epoch {
                        st.inflight = st.inflight.saturating_sub(1);
                        st.outbox.push_back(d.answer);
                    }
                }
            }
            // 2. new reads: the wanted nodes whose region is imported
            let mut scanned = 0;
            let store = svc.ingest.store_handle();
            while st.inflight < MAX_INFLIGHT && scanned < SCAN_PER_TICK && scanned < st.queue.len() {
                let Some((node, have, asked)) = st.queue.pop_front() else { break };
                scanned += 1;
                if !svc.node_ready(dim, node) && tick - asked < WAIT_TICKS {
                    st.queue.push_back((node, have, asked));
                    continue;
                }
                st.queued.remove(&node);
                st.inflight += 1;
                svc.stats.nodes_read += 1;
                let (s2, epoch) = (store.clone(), st.epoch);
                svc.pool.submit(0, move || ReadDone { at: Instant::now(), eid, epoch, answer: read_column(&s2, dim, node, have) });
            }
            // 3. send within the budget (the brake scales it)
            let scale = (mc_net::far_ring::Brake::MAX_LEVEL - brake).max(0) as usize;
            let max_bytes = BYTES_PER_TICK * scale / mc_net::far_ring::Brake::MAX_LEVEL as usize;
            let max_sections = (SECTIONS_PER_TICK * scale).div_ceil(mc_net::far_ring::Brake::MAX_LEVEL as usize);
            let (mut bytes, mut sections) = (0usize, 0usize);
            let mut same: Vec<Node> = Vec::new();
            while let Some(a) = st.outbox.front() {
                let (cost, n) = match a {
                    Answer::Same(_) => (9, 0),
                    Answer::Column { payloads, sections, .. } => (payloads.iter().map(|p| lc::wire_cost(p)).sum::<usize>(), *sections),
                };
                if (bytes > 0 || sections > 0) && (bytes + cost > max_bytes || sections + n > max_sections) {
                    break;
                }
                let a = st.outbox.pop_front().expect("peeked");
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
        // 4. what changed since it was sent (batched)
        if svc.routed_tick == tick && !link.st.held.is_empty() {
            for &(d, n) in &svc.routed {
                if d == dim && link.st.held.contains(&n) {
                    link.st.dirty.insert(n);
                }
            }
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
