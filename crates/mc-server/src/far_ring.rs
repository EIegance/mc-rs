//! The server's side of `MCRS|Far` (the far ring, SRV-RD, see `mc_net::far_ring`): past `view-distance`, up to the smaller of
//! `max-lod-render-distance` and the client's render distance, a player is sent the chunks the save already holds.
//!
//! - **Never in the world.** The chunks are read from the region files on disk on reader threads ([`FarPool`], `mc_core::far_read`), encoded and
//!   compressed there, and the tick thread only copies the finished packet to the connection. Nothing is loaded into the `World`, ticked or
//!   generated; a chunk the save does not have is skipped (retried after [`ABSENT_RETRY_TICKS`]). No entities and no block entities are sent.
//! - **Lowest priority.** Reads and sends happen only on ticks when the player has no real chunk waiting; they use the same budget as the real
//!   chunks (the fixed `chunk-send-rate` or the HZ-2 pacer, which counts them in its batches).
//! - **Brake.** While ticks run long ([`mc_net::far_ring::Brake`]) new far chunks are asked for only within a smaller ring, then not at all.
//! - **Leaving the real view.** A chunk that leaves the real view but stays inside the ring is not unloaded: the client is told it is far now
//!   ("demote"), so what it holds (the freshest copy there is) stays, instead of a stale re-read from disk. A far chunk that enters the real view
//!   is replaced by the real chunk packet. A far chunk beyond the ring (the player moved, the client's render distance shrank) gets the vanilla
//!   unload packet.
//! - **Staleness.** Block updates are not sent for far chunks. A chunk read from disk is looked at again every few minutes (the save time in
//!   the region header) and sent again if the save changed; a demoted chunk is not refreshed until it re-enters the real view.
//!
//! With `max-lod-render-distance` 0 (a bare `Net`, vanilla) every entry point returns at its first line.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use mc_core::far_read::{FarRead, FarReader};
use mc_core::world::World;
use mc_net::far_ring as fr;
use mc_net::packets::{CustomPayload, WorldChunks};
use mc_net::JString;

use crate::{data, Net};

/// A far chunk the save did not have is looked for again after this many ticks (the world may have saved it since).
pub const ABSENT_RETRY_TICKS: i32 = 600;
/// Reads asked for and not yet sent, per player.
const MAX_AHEAD: usize = 24;
/// The most far chunks sent to a player in a tick.
const MAX_PER_TICK: usize = 24;
/// The most unload packets in a tick.
const MAX_UNLOAD_PER_TICK: usize = 64;
/// Cells of the ring looked at in a tick.
const SCAN_PER_TICK: usize = 512;
/// Ticks between two looks at the save time of already sent chunks, and how many chunks a look covers.
const RECHECK_EVERY: i32 = 100;
const RECHECK_COUNT: usize = 32;
/// The save time of a demoted chunk: never refreshed.
const DEMOTED: i32 = i32::MIN;

/// One read asked of a reader thread.
struct Job {
    eid: u64,
    epoch: u32,
    dir: PathBuf,
    cx: i32,
    cz: i32,
    has_sky: bool,
    /// ZSTD-WIRE: the viewer reads zstd frames.
    zstd: bool,
    /// A look at a chunk sent before: its save time then (nothing is read when the file still says so).
    known: Option<i32>,
}

enum Outcome {
    /// The save does not have the chunk.
    Absent,
    /// The save time is the one known.
    Unchanged,
    /// `foreign`: the chunk holds a block id above vanilla (the packet needs the rewrite of `fallback_sub` for a client that lacks some).
    Chunk { packet: Box<WorldChunks>, saved: i32, raw: usize, foreign: bool },
}

struct Done {
    at: std::time::Instant,
    eid: u64,
    epoch: u32,
    cx: i32,
    cz: i32,
    known: bool,
    outcome: Outcome,
}

#[derive(Default)]
struct Shared {
    queue: Mutex<VecDeque<Job>>,
    wake: Condvar,
    done: Mutex<Vec<Done>>,
    closed: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The reader threads of the far ring.
pub struct FarPool {
    shared: Arc<Shared>,
}

impl FarPool {
    pub fn new(threads: usize) -> Self {
        let shared = Arc::new(Shared::default());
        for i in 0..threads.max(1) {
            let s = shared.clone();
            let _ = std::thread::Builder::new().name(format!("far-ring-{i}")).spawn(move || worker(s));
        }
        Self { shared }
    }

    fn submit(&self, job: Job) {
        lock(&self.shared.queue).push_back(job);
        self.shared.wake.notify_one();
    }

    /// Drops the reads of player `eid` that no thread has taken yet.
    fn cancel(&self, eid: u64) {
        lock(&self.shared.queue).retain(|j| j.eid != eid);
    }

    fn take(&self, eid: u64) -> Vec<Done> {
        let mut done = lock(&self.shared.done);
        if done.is_empty() {
            return Vec::new();
        }
        let (mine, rest): (Vec<Done>, Vec<Done>) = std::mem::take(&mut *done).into_iter().partition(|d| d.eid == eid);
        // (the results of a player who left are never taken: they go after a while)
        *done = rest.into_iter().filter(|d| d.at.elapsed() < std::time::Duration::from_secs(30)).collect();
        mine
    }

    /// Reads waiting or being read (tests wait for it to reach 0).
    pub fn outstanding(&self) -> usize {
        lock(&self.shared.queue).len() + lock(&self.shared.done).len()
    }
}

impl std::fmt::Debug for FarPool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "FarPool")
    }
}

impl Drop for FarPool {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::SeqCst);
        self.shared.wake.notify_all();
    }
}

fn worker(shared: Arc<Shared>) {
    let mut readers: HashMap<PathBuf, FarReader> = HashMap::new();
    loop {
        let job = {
            let mut q = lock(&shared.queue);
            loop {
                if shared.closed.load(Ordering::SeqCst) {
                    return;
                }
                if let Some(j) = q.pop_front() {
                    break j;
                }
                q = shared.wake.wait_timeout(q, std::time::Duration::from_millis(500)).unwrap_or_else(PoisonError::into_inner).0;
            }
        };
        if readers.len() > 4 {
            readers.clear();
        }
        let reader = readers.entry(job.dir.clone()).or_insert_with(|| FarReader::new(job.dir.clone()));
        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_job(reader, &job)));
        let outcome = run.unwrap_or(Outcome::Absent);
        lock(&shared.done).push(Done { at: std::time::Instant::now(), eid: job.eid, epoch: job.epoch, cx: job.cx, cz: job.cz, known: job.known.is_some(), outcome });
    }
}

fn run_job(reader: &mut FarReader, job: &Job) -> Outcome {
    if let Some(known) = job.known {
        match reader.saved(job.cx, job.cz) {
            Some(t) if t == known => return Outcome::Unchanged,
            None => return Outcome::Unchanged,
            _ => {}
        }
    }
    match reader.read(job.cx, job.cz, job.has_sky) {
        FarRead::Absent => Outcome::Absent,
        FarRead::Chunk { chunk, saved } => {
            let (packet, raw) = data::far_chunk_packet(&chunk, job.cx, job.cz, job.has_sky, job.zstd);
            let foreign = crate::fallback_sub::chunk_has_foreign_any(&chunk);
            Outcome::Chunk { packet: Box::new(packet), saved, raw, foreign }
        }
    }
}

/// A far chunk read and encoded, waiting for budget.
struct Ready {
    key: (i32, i32),
    packet: Box<WorldChunks>,
    saved: i32,
    raw: usize,
    foreign: bool,
}

/// One player's far ring.
#[derive(Default)]
pub(crate) struct FarState {
    /// Bumped when the dimension changes: older results are dropped.
    epoch: u32,
    center: Option<(i32, i32)>,
    /// The radius the cells were made for.
    built_for: i32,
    cells: Vec<(i32, i32)>,
    cursor: usize,
    /// The brake's allowed radius when the cursor last started over.
    scanned_at: i32,
    /// The tick the cursor last started over.
    wrapped_at: i32,
    /// Chunks the client holds as far chunks: the save time of what was sent (or [`DEMOTED`]).
    sent: HashMap<(i32, i32), i32>,
    /// Chunks the save did not have: the tick of the miss.
    absent: HashMap<(i32, i32), i32>,
    inflight: HashSet<(i32, i32)>,
    ready: VecDeque<Ready>,
    /// Chunks that left the real view and stay: announced to the client next far tick.
    demoted: Vec<(i32, i32)>,
    unload: VecDeque<(i32, i32)>,
    recheck: Vec<(i32, i32)>,
    recheck_tick: i32,
    /// Set by `chunk_map_move_player` while it removes the chunks the player left: the new centre and radius.
    moving: Option<((i32, i32), i32)>,
}

/// What the server knows about one player's `MCRS|Far` state.
#[derive(Default)]
pub struct FarLink {
    /// The client listed `MCRS|Far` in its REGISTER.
    pub registered: bool,
    /// The render distance the client reported (chunks; 0: none yet).
    pub client_rd: i32,
    pub(crate) st: FarState,
}

impl std::fmt::Debug for FarLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "FarLink {{ registered: {}, client_rd: {}, sent: {} }}", self.registered, self.client_rd, self.st.sent.len())
    }
}

/// Counters of the far ring (tests, measurements).
#[derive(Clone, Copy, Debug, Default)]
pub struct FarStats {
    /// Chunk packets of the far ring sent.
    pub sent: u64,
    /// Unload packets sent for far chunks.
    pub unloaded: u64,
    /// Reads asked of the reader threads.
    pub reads: u64,
    /// Reads that found no chunk.
    pub absent: u64,
    /// Chunks announced as demoted.
    pub demoted: u64,
}

impl Net {
    /// The chunks the client of player `idx` holds as far chunks (tests, measurements).
    pub fn far_sent_keys(&self, idx: usize) -> Vec<(i32, i32)> {
        let mut v: Vec<(i32, i32)> = self.players[idx].far.st.sent.keys().copied().collect();
        v.sort_unstable();
        v
    }

    /// No reader thread has been made (tests).
    pub fn far_pool_none(&self) -> bool {
        self.far_pool.is_none()
    }

    /// The reader threads have nothing queued or finished and waiting (tests).
    pub fn far_pool_idle(&self) -> bool {
        self.far_pool.as_ref().is_none_or(|p| p.outstanding() == 0)
    }

    /// Whether player `idx` has a far ring at all (the server allows it, the client registered and told its render distance).
    fn far_wanted(&self, idx: usize) -> i32 {
        let p = &self.players[idx].far;
        if self.far_max <= 0 || !p.registered {
            return 0;
        }
        fr::radius(self.far_max, p.client_rd)
    }

    /// `REGISTER` from player `idx`: it listed `MCRS|Far`.
    pub(crate) fn far_register(&mut self, idx: usize, data: Option<&[u8]>) {
        if data.is_some_and(fr::registers) {
            self.players[idx].far.registered = true;
        }
    }

    /// `MCRS|Far` from player `idx`: its render distance.
    pub(crate) fn far_message(&mut self, idx: usize, data: Option<&[u8]>) {
        if self.far_max <= 0 {
            return;
        }
        if let Some(rd) = data.and_then(fr::decode_distance) {
            self.players[idx].far.client_rd = rd;
        }
    }

    /// The player's chunks are all new (a dimension change, a respawn): forget what the old world's client held.
    pub(crate) fn far_reset(&mut self, idx: usize) {
        if self.far_max <= 0 {
            return;
        }
        let eid = self.players[idx].eid;
        if let Some(pool) = &self.far_pool {
            pool.cancel(eid);
        }
        let epoch = self.players[idx].far.st.epoch.wrapping_add(1);
        self.players[idx].far.st = FarState { epoch, ..Default::default() };
    }

    /// `chunk_map_move_player` is about to remove the chunks the player left for the new chunk (cx, cz).
    pub(crate) fn far_begin_move(&mut self, idx: usize, cx: i32, cz: i32) {
        if self.far_max <= 0 {
            return;
        }
        let want = self.far_wanted(idx);
        self.players[idx].far.st.moving = (want > self.chunk_map.view_distance).then_some(((cx, cz), want));
    }

    pub(crate) fn far_end_move(&mut self, idx: usize) {
        if self.far_max > 0 {
            self.players[idx].far.st.moving = None;
        }
    }

    /// A chunk left the real view of player `idx` (`ChunkHolder.removePlayer`). True: the vanilla unload packet is not sent, the chunk stays on the
    /// client as a far chunk. `pending`: the chunk was never sent as a real chunk.
    pub(crate) fn far_keeps_left_chunk(&mut self, idx: usize, key: (i32, i32), pending: bool) -> bool {
        if self.far_max <= 0 {
            return false;
        }
        let view = self.chunk_map.view_distance;
        let st = &mut self.players[idx].far.st;
        let Some((center, want)) = st.moving else { return false };
        let d = fr::distance(center, key.0, key.1);
        let inside = d > view && d <= want;
        if pending {
            // (the client may hold a far copy of it)
            if st.sent.contains_key(&key) {
                if inside {
                    return true;
                }
                st.sent.remove(&key);
            }
            return false;
        }
        if inside {
            st.demoted.push(key);
            st.sent.insert(key, DEMOTED);
            self.far_stats.demoted += 1;
            return true;
        }
        false
    }

    /// The player's far ring for this tick. `real_waiting`: real chunks are still waiting for the player (or went out this tick): the far ring
    /// asks for nothing and sends nothing then.
    pub(crate) fn far_tick(&mut self, world: &World, idx: usize, x: f64, z: f64, real_waiting: bool) {
        if self.far_max <= 0 {
            return;
        }
        let want = self.far_wanted(idx);
        let held = !self.players[idx].far.st.sent.is_empty() || !self.players[idx].far.st.inflight.is_empty();
        if want == 0 && !held && self.players[idx].far.st.demoted.is_empty() {
            // (results of reads asked for before a reset are taken and dropped)
            if let Some(pool) = &self.far_pool {
                let eid = self.players[idx].eid;
                drop(pool.take(eid));
            }
            return;
        }
        let tick = self.ticks;
        let view = self.chunk_map.view_distance;
        let center = ((x as i32) >> 4, (z as i32) >> 4);
        let eid = self.players[idx].eid;
        let mut st = std::mem::take(&mut self.players[idx].far.st);
        let want = if want > view { want } else { 0 };

        // 1. the ring changed: the cells again, and what no longer belongs to it
        if st.center != Some(center) || st.built_for != want {
            st.center = Some(center);
            st.built_for = want;
            st.cells = fr::ring_cells(center, view, want);
            st.cursor = 0;
            st.wrapped_at = tick;
            let keys: Vec<(i32, i32)> = st.sent.keys().copied().collect();
            for key in keys {
                let d = fr::distance(center, key.0, key.1);
                if d <= view {
                    // (the real chunk replaces what the client holds)
                    st.sent.remove(&key);
                } else if d > want {
                    st.sent.remove(&key);
                    st.unload.push_back(key);
                }
            }
            st.absent.retain(|k, _| fr::distance(center, k.0, k.1) <= want);
            st.ready.retain(|r| {
                let d = fr::distance(center, r.key.0, r.key.1);
                d > view && d <= want
            });
        }

        // 2. unloads and the demote announcement
        let mut n = 0;
        while n < MAX_UNLOAD_PER_TICK {
            let Some(key) = st.unload.pop_front() else { break };
            self.send(idx, tick, &data::unload_packet(key.0, key.1));
            self.far_stats.unloaded += 1;
            n += 1;
        }
        if !st.demoted.is_empty() {
            let list = std::mem::take(&mut st.demoted);
            for part in list.chunks(fr::MAX_MARKED) {
                self.send_far_marker(idx, tick, fr::Mark::Demote, part);
            }
        }

        // 3. the finished reads
        if let Some(pool) = self.far_pool.clone() {
            for d in pool.take(eid) {
                if d.epoch != st.epoch {
                    continue;
                }
                let key = (d.cx, d.cz);
                st.inflight.remove(&key);
                match d.outcome {
                    Outcome::Absent => {
                        self.far_stats.absent += 1;
                        if !d.known {
                            st.absent.insert(key, tick);
                        }
                    }
                    Outcome::Unchanged => {}
                    Outcome::Chunk { packet, saved, raw, foreign } => {
                        let dist = fr::distance(center, key.0, key.1);
                        if dist > view && dist <= want {
                            st.ready.push_back(Ready { key, packet, saved, raw, foreign });
                        }
                    }
                }
            }
        }

        // 4. send
        if !real_waiting && !st.ready.is_empty() {
            let budget = self.pace_budget(idx).min(MAX_PER_TICK);
            let take = budget.min(st.ready.len());
            if take > 0 {
                let batch: Vec<Ready> = st.ready.drain(..take).collect();
                let keys: Vec<(i32, i32)> = batch.iter().map(|r| r.key).collect();
                for part in keys.chunks(fr::MAX_MARKED) {
                    self.send_far_marker(idx, tick, fr::Mark::Expect, part);
                }
                let mut raw = 0;
                for r in batch {
                    raw += r.raw;
                    // (a chunk of vanilla ids only needs no rewrite whatever the client: it is not inflated and scanned again)
                    self.fb_skip = !r.foreign;
                    self.send(idx, tick, r.packet.as_ref());
                    self.fb_skip = false;
                    st.sent.insert(r.key, r.saved);
                    self.far_stats.sent += 1;
                }
                self.pace_sent(idx, take, raw);
            }
        }

        // 5. ask for more
        if want > 0 && !real_waiting {
            self.far_ask(world, idx, &mut st, tick, view, want);
        }
        self.players[idx].far.st = st;
    }

    fn send_far_marker(&mut self, idx: usize, tick: i32, kind: fr::Mark, keys: &[(i32, i32)]) {
        let data = fr::encode(kind, keys);
        let size = data.len() as i32;
        self.send(idx, tick, &CustomPayload { channel: JString::from(fr::CHANNEL), size, data: Some(data) });
    }

    fn far_ask(&mut self, world: &World, idx: usize, st: &mut FarState, tick: i32, view: i32, want: i32) {
        let Some(storage) = world.storage.as_ref() else { return };
        if self.far_brake.level() >= fr::Brake::MAX_LEVEL {
            return;
        }
        let center = st.center.unwrap_or((0, 0));
        let allowed = self.far_brake.allowed(view, want);
        if allowed != st.scanned_at {
            st.scanned_at = allowed;
            st.cursor = 0;
        }
        let pool = self.far_pool.get_or_insert_with(|| Arc::new(FarPool::new(self.far_threads))).clone();
        let dir = storage.dir.join("region");
        let (eid, epoch, has_sky, zstd) = (self.players[idx].eid, st.epoch, world.has_sky_light, self.wire_zstd(idx));
        let mut scanned = 0;
        while st.inflight.len() + st.ready.len() < MAX_AHEAD && st.cursor < st.cells.len() && scanned < SCAN_PER_TICK {
            let key = st.cells[st.cursor];
            st.cursor += 1;
            scanned += 1;
            if st.sent.contains_key(&key) || st.inflight.contains(&key) || fr::distance(center, key.0, key.1) > allowed {
                continue;
            }
            if st.absent.get(&key).is_some_and(|t| tick - t < ABSENT_RETRY_TICKS) {
                continue;
            }
            st.inflight.insert(key);
            self.far_stats.reads += 1;
            pool.submit(Job { eid, epoch, dir: dir.clone(), cx: key.0, cz: key.1, has_sky, zstd, known: None });
        }
        // the whole ring was looked at: start over after a while (a miss may have been saved since)
        if st.cursor >= st.cells.len() && tick - st.wrapped_at >= ABSENT_RETRY_TICKS / 2 {
            st.cursor = 0;
            st.wrapped_at = tick;
        }
        // a slow look at the save time of what was sent: a chunk the world saved again is sent again
        if tick - st.recheck_tick >= RECHECK_EVERY {
            st.recheck_tick = tick;
            if st.recheck.is_empty() {
                st.recheck = st.sent.iter().filter(|(_, t)| **t != DEMOTED).map(|(k, _)| *k).collect();
                st.recheck.sort_unstable();
            }
            for _ in 0..RECHECK_COUNT {
                let Some(key) = st.recheck.pop() else { break };
                let Some(&known) = st.sent.get(&key) else { continue };
                if known == DEMOTED || st.inflight.contains(&key) {
                    continue;
                }
                st.inflight.insert(key);
                self.far_stats.reads += 1;
                pool.submit(Job { eid, epoch, dir: dir.clone(), cx: key.0, cz: key.1, has_sky, zstd, known: Some(known) });
            }
        }
    }
}

#[cfg(test)]
impl FarState {
    /// The heap this player's ring state holds, from the capacities (the far-ring bench).
    pub(crate) fn heap_bytes(&self) -> usize {
        fn map<K, V>(m: &HashMap<K, V>) -> usize {
            m.capacity() * (std::mem::size_of::<(K, V)>() + 1)
        }
        let ready: usize = self.ready.iter().map(|r| std::mem::size_of::<WorldChunks>() + r.packet.compressedData.as_ref().map_or(0, Vec::capacity)).sum();
        map(&self.sent)
            + map(&self.absent)
            + self.inflight.capacity() * (std::mem::size_of::<(i32, i32)>() + 1)
            + (self.cells.capacity() + self.demoted.capacity() + self.unload.capacity() + self.recheck.capacity()) * std::mem::size_of::<(i32, i32)>()
            + self.ready.capacity() * std::mem::size_of::<Ready>()
            + ready
    }
}
