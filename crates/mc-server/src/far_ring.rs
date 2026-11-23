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
//! - **Staleness.** Block updates are not sent for far chunks. The save times in the region headers are looked at region by region (one header
//!   read covers 1024 chunks, nearest region first, one region every [`REGION_EVERY`] ticks, so a pass over the ring takes about a minute at
//!   render distance 80): a chunk whose save changed is read and sent again. A demoted chunk (the client holds the live copy) is read again when
//!   its region header says it was saved after the demotion.
//! - **Upload caps (slice C).** Far data never builds a queue in front of real chunks on a slow link: a far chunk goes out only while (a) the
//!   connection's byte budget lasts ([`CONN_BYTES_PER_TICK`], 1 MB/s, a token bucket, on the fixed-rate path as well), (b) the unwritten bytes of
//!   the socket plus this tick's far bytes are under [`BACKLOG_MAX`] (`Player::write_backlog`, set by the transport), (c) with the HZ-2 pacer at
//!   most [`FAR_MAX_UNACKED`] batches wait for their ack, and (d) the server-wide budget (`far-upload-limit`, `Net::far_upload_bytes_per_tick`,
//!   split evenly between the players that have far chunks ready) lasts. A memory connection (the integrated server) has none of these.
//! - **Faulty chunks.** A reader that panics on a chunk is counted ([`FarStats::panics`]), reported once, and the chunk is skipped for the rest
//!   of the session.
//!
//! With `max-lod-render-distance` 0 (a bare `Net`, vanilla) every entry point returns at its first line.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use mc_core::far_read::{FarRead, FarReader};
use mc_core::world::World;
use mc_net::far_ring as fr;
use mc_net::packets::{CustomPayload, WorldChunks};
use mc_net::JString;

use crate::{data, Net};

#[cfg(test)]
#[path = "far_ring_fix_tests.rs"]
mod fix_tests;
#[cfg(test)]
#[path = "far_ring_fresh_tests.rs"]
mod fresh_tests;
#[cfg(test)]
#[path = "far_ring_caps_tests.rs"]
mod caps_tests;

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
/// Ticks between two looks at the save times of one region (the header of a region file holds the time of its 1024 chunks).
pub const REGION_EVERY: i32 = 40;
/// The far bytes one connection may be sent a second (1 MB/s = 8 Mbit/s), as a token bucket refilled every tick.
pub const CONN_BYTES_PER_TICK: i64 = 50_000;
/// The most a connection's bucket holds (two ticks of refill).
const CONN_BURST: i64 = 2 * CONN_BYTES_PER_TICK;
/// A far chunk is sent only while the socket's unwritten bytes and the far bytes of this tick are under this: a real chunk queued after it waits about
/// this much (0.2 s at 2 Mbit/s).
pub const BACKLOG_MAX: usize = 48 * 1024;
/// With the HZ-2 pacer, far chunks are sent only while at most this many batches wait for their ack (the pacer's own limit is 8, which on a thin link
/// leaves 350 to 390 KB of far data in front of a real chunk).
pub const FAR_MAX_UNACKED: usize = 2;
/// The server-wide bucket holds this many ticks of the limit.
const GLOBAL_BURST_TICKS: i64 = 4;
/// What a far packet costs on the wire besides its data (the packet id, the counts and the arrays).
const PACKET_OVERHEAD: usize = 24;
/// Test hook (the far-ring bench's before / after): the per-connection caps are skipped.
#[cfg(test)]
pub(crate) static FAR_CAPS_OFF: AtomicBool = AtomicBool::new(false);
/// The save time of a demoted chunk (the client holds the live copy, not a save): `FarState::demoted_at` says since when.
const DEMOTED: i32 = i32::MIN;

/// The wall-clock second the region headers count in.
fn wall_secs() -> i32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i32)
}

/// One read asked of a reader thread.
struct Job {
    /// The ring ticket of the player's current far state (server-wide unique, see [`FarState::ticket`]).
    ticket: u64,
    dir: PathBuf,
    cx: i32,
    cz: i32,
    has_sky: bool,
    /// ZSTD-WIRE: the viewer reads zstd frames.
    zstd: bool,
    /// A look at a chunk sent before: its save time then (nothing is read when the file still says so).
    known: Option<i32>,
    /// Not a chunk: the save times of region (cx, cz) (a look at its header).
    region: bool,
}

enum Outcome {
    /// The save does not have the chunk.
    Absent,
    /// `(cx, cz, save time)` of the chunks a region header holds.
    Region(Vec<(i32, i32, i32)>),
    /// The save time is the one known.
    Unchanged,
    /// `foreign`: the chunk holds a block id above vanilla (the packet needs the rewrite of `fallback_sub` for a client that lacks some).
    Chunk { packet: Box<WorldChunks>, saved: i32, raw: usize, foreign: bool },
}

struct Done {
    ticket: u64,
    cx: i32,
    cz: i32,
    /// A look at a chunk sent before: the save time then.
    known: Option<i32>,
    outcome: Outcome,
}

/// The finished reads and the tickets that still want theirs.
#[derive(Default)]
struct Results {
    done: Vec<Done>,
    /// Tickets with reads submitted and not released: a result of any other ticket is dropped.
    live: HashSet<u64>,
}

#[derive(Default)]
struct Shared {
    queue: Mutex<VecDeque<Job>>,
    wake: Condvar,
    done: Mutex<Results>,
    closed: AtomicBool,
    /// Reads whose reader panicked: `(region folder, cx, cz, region look)`. Never run again.
    bad: Mutex<HashSet<(PathBuf, i32, i32, bool)>>,
    panics: AtomicU64,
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
        lock(&self.shared.done).live.insert(job.ticket);
        lock(&self.shared.queue).push_back(job);
        self.shared.wake.notify_one();
    }

    /// The ticket is dead (the player's far state was reset or the player left): its queued reads are dropped, the ones a thread is running
    /// finish into nothing, and its finished results go.
    fn release(&self, ticket: u64) {
        {
            let mut r = lock(&self.shared.done);
            r.live.remove(&ticket);
            r.done.retain(|d| d.ticket != ticket);
        }
        lock(&self.shared.queue).retain(|j| j.ticket != ticket);
    }

    /// The finished reads of `ticket` (the results of the other tickets stay for their owners).
    fn take(&self, ticket: u64) -> Vec<Done> {
        let mut r = lock(&self.shared.done);
        if r.done.is_empty() {
            return Vec::new();
        }
        let (mine, rest): (Vec<Done>, Vec<Done>) = std::mem::take(&mut r.done).into_iter().partition(|d| d.ticket == ticket);
        r.done = rest;
        mine
    }

    /// Reads whose reader panicked so far (each such read is skipped from then on).
    pub fn panics(&self) -> u64 {
        self.shared.panics.load(Ordering::Relaxed)
    }

    /// Reads waiting or being read (tests wait for it to reach 0).
    pub fn outstanding(&self) -> usize {
        lock(&self.shared.queue).len() + lock(&self.shared.done).done.len()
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
        let bad_key = (job.dir.clone(), job.cx, job.cz, job.region);
        let skipped = |job: &Job| if job.region { Outcome::Region(Vec::new()) } else { Outcome::Absent };
        let outcome = if lock(&shared.bad).contains(&bad_key) {
            skipped(&job)
        } else {
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_job(reader, &job))) {
                Ok(o) => o,
                Err(e) => {
                    let msg = e.downcast_ref::<&str>().map(|s| (*s).to_string()).or_else(|| e.downcast_ref::<String>().cloned()).unwrap_or_default();
                    eprintln!(
                        "[far-ring] the reader panicked on {} ({}, {}) of {}: {msg}; it is skipped for the rest of this session",
                        if job.region { "region" } else { "chunk" },
                        job.cx,
                        job.cz,
                        job.dir.display()
                    );
                    lock(&shared.bad).insert(bad_key);
                    shared.panics.fetch_add(1, Ordering::Relaxed);
                    skipped(&job)
                }
            }
        };
        let mut r = lock(&shared.done);
        if r.live.contains(&job.ticket) {
            r.done.push(Done { ticket: job.ticket, cx: job.cx, cz: job.cz, known: job.known, outcome });
        }
    }
}

/// Test hook: reads of these `(region folder, cx, cz)` panic.
#[cfg(test)]
pub(crate) static TEST_PANIC: Mutex<Vec<(PathBuf, i32, i32)>> = Mutex::new(Vec::new());

fn run_job(reader: &mut FarReader, job: &Job) -> Outcome {
    #[cfg(test)]
    if lock(&TEST_PANIC).iter().any(|(d, x, z)| *d == job.dir && *x == job.cx && *z == job.cz) {
        panic!("test reader panic");
    }
    if job.region {
        return Outcome::Region(reader.saved_in_region(job.cx, job.cz));
    }
    if let Some(known) = job.known {
        match reader.saved(job.cx, job.cz) {
            Some(t) if t == known => return Outcome::Unchanged,
            None => return Outcome::Unchanged,
            _ => {}
        }
    }
    match reader.read(job.cx, job.cz, job.has_sky) {
        FarRead::Absent => Outcome::Absent,
        // (SRV-RD user decision 2026-11-16: a chunk the world has not populated yet (no trees, ores, snow) is not sent: the LOD covers the spot,
        // and it is looked for again like a missing one, in case it is populated by then)
        FarRead::Chunk { chunk, .. } if !chunk.terrain_populated => Outcome::Absent,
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

/// The bytes a ready far chunk takes on the wire (its compressed data and the packet's framing).
fn wire_size(r: &Ready) -> usize {
    r.packet.compressedData.as_ref().map_or(0, Vec::len) + PACKET_OVERHEAD
}

/// One player's far ring.
#[derive(Default)]
pub(crate) struct FarState {
    /// The server-wide unique number the reads of this state carry (0: none asked yet). A new one is made at every reset, so the results of
    /// older reads are never taken for these.
    ticket: u64,
    center: Option<(i32, i32)>,
    /// The radius the cells were made for.
    built_for: i32,
    /// The ring's cells as offsets from `center`, nearest first (shared by every ring of the same view and radius).
    offsets: std::sync::Arc<[(i32, i32)]>,
    cursor: usize,
    /// The brake's allowed radius when the cursor last started over.
    scanned_at: i32,
    /// The tick the cursor last started over.
    wrapped_at: i32,
    /// Chunks the client holds as far chunks: the save time of what was sent (or [`DEMOTED`]).
    sent: HashMap<(i32, i32), i32>,
    /// For the chunks of `sent` that are [`DEMOTED`]: the wall-clock second of the demotion. A save after it is newer than the client's copy.
    demoted_at: HashMap<(i32, i32), i32>,
    /// Chunks the save did not have: the tick of the miss.
    absent: HashMap<(i32, i32), i32>,
    inflight: HashSet<(i32, i32)>,
    ready: VecDeque<Ready>,
    /// Chunks that left the real view and stay: announced to the client next far tick.
    demoted: Vec<(i32, i32)>,
    unload: VecDeque<(i32, i32)>,
    /// The regions this pass of the save-time look still has to visit (the nearest at the end).
    regions: Vec<(i32, i32)>,
    region_tick: i32,
    /// A region look is out.
    region_busy: bool,
    /// Chunks whose save changed since they were sent (nearest first) with the save time they were sent with; the set holds the same keys.
    refresh: VecDeque<((i32, i32), i32)>,
    refresh_set: HashSet<(i32, i32)>,
    /// Set by `chunk_map_move_player` while it removes the chunks the player left: the new centre and radius.
    moving: Option<((i32, i32), i32)>,
    /// This connection's far byte bucket (negative: it went over by a chunk and pays it back).
    credit: i64,
}

/// What the server knows about one player's `MCRS|Far` state.
#[derive(Default)]
pub struct FarLink {
    /// The client listed `MCRS|Far` in its REGISTER.
    pub registered: bool,
    /// The render distance the client reported (chunks; 0: none yet).
    pub client_rd: i32,
    /// The dimension the client's far chunks belong to (a reset in another one forgets them, in the same one keeps them).
    pub(crate) dim_seen: i32,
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
    /// Reads whose reader thread panicked (each is reported once and skipped from then on).
    pub panics: u64,
    /// Bytes of far chunk packets sent to socket connections (what the upload caps count).
    pub bytes: u64,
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

    /// The reads of player `idx` are no longer wanted (a reset, a disconnect): its ticket is dead.
    pub(crate) fn far_release(&mut self, idx: usize) {
        let ticket = std::mem::take(&mut self.players[idx].far.st.ticket);
        if ticket != 0 {
            if let Some(pool) = &self.far_pool {
                pool.release(ticket);
            }
        }
    }

    /// The player's chunks are all new (a dimension change, a respawn): forget what the old world's client held. In the same dimension (a respawn)
    /// the client keeps its far chunks (it clears them only when the dimension changes): the server keeps what it sent, so the next tick
    /// unloads what is outside the new ring.
    pub(crate) fn far_reset(&mut self, idx: usize) {
        if self.far_max <= 0 {
            return;
        }
        self.far_release(idx);
        let dim = self.players[idx].dim;
        let link = &mut self.players[idx].far;
        let same = link.dim_seen == dim;
        link.dim_seen = dim;
        let old = std::mem::take(&mut link.st);
        link.st = if same { FarState { sent: old.sent, demoted_at: old.demoted_at, demoted: old.demoted, unload: old.unload, ..Default::default() } } else { FarState::default() };
    }

    /// The real view distance changed live (`Net::chunk_map_resize_view`): the ring is made again for the new inner radius at the next far tick (what the
    /// client holds as far chunks inside the new view is replaced by the real chunks, what left the view stays as far chunks).
    pub(crate) fn far_view_changed(&mut self, idx: usize) {
        if self.far_max > 0 {
            self.players[idx].far.st.center = None;
        }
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
            st.demoted_at.insert(key, wall_secs());
            self.far_stats.demoted += 1;
            return true;
        }
        false
    }

    /// The player's far ring for this tick. `real_waiting`: real chunks are still waiting for the player (or went out this tick): the far ring
    /// asks for nothing and sends nothing then.
    pub(crate) fn far_tick(&mut self, world: &World, idx: usize, real_waiting: bool) {
        if self.far_max <= 0 {
            return;
        }
        let want = self.far_wanted(idx);
        let held = !self.players[idx].far.st.sent.is_empty() || !self.players[idx].far.st.inflight.is_empty();
        if want == 0 && !held && self.players[idx].far.st.demoted.is_empty() {
            // (results of reads asked for before a reset are taken and dropped)
            if let Some(pool) = &self.far_pool {
                drop(pool.take(self.players[idx].far.st.ticket));
            }
            return;
        }
        let tick = self.ticks;
        self.far_refill();
        let view = self.chunk_map.view_distance;
        // (the centre of the chunk map's real view, which follows the player only after 8 blocks of drift: the ring and the view must agree
        // on it, or the ring covers a real chunk at the view edge)
        let center = ((self.players[idx].tracked_x as i32) >> 4, (self.players[idx].tracked_z as i32) >> 4);
        let mut st = std::mem::take(&mut self.players[idx].far.st);
        st.credit = (st.credit + CONN_BYTES_PER_TICK).min(CONN_BURST);
        let want = if want > view { want } else { 0 };

        // 1. the ring changed: the cells again, and what no longer belongs to it
        if st.center != Some(center) || st.built_for != want {
            st.center = Some(center);
            st.built_for = want;
            st.offsets = fr::ring_offsets(view, want);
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
            let sent = &st.sent;
            st.demoted_at.retain(|k, _| sent.get(k) == Some(&DEMOTED));
            st.refresh.retain(|(k, known)| sent.get(k) == Some(known));
            st.refresh_set = st.refresh.iter().map(|(k, _)| *k).collect();
            // (an unload queued for a chunk that is inside the ring or the view again must not go out)
            st.unload.retain(|k| fr::distance(center, k.0, k.1) > want.max(view));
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
            // (the ring may have changed since it was queued: a chunk that came back, was sent again or is real now stays)
            if st.sent.contains_key(&key) || st.ready.iter().any(|r| r.key == key) || fr::distance(center, key.0, key.1) <= want.max(view) {
                continue;
            }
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
            self.far_stats.panics = pool.panics();
            for d in if st.ticket == 0 { Vec::new() } else { pool.take(st.ticket) } {
                let key = (d.cx, d.cz);
                if let Outcome::Region(list) = d.outcome {
                    st.region_busy = false;
                    let mut changed: Vec<((i32, i32), i32)> = Vec::new();
                    for (cx, cz, t) in list {
                        let key = (cx, cz);
                        let Some(&known) = st.sent.get(&key) else { continue };
                        let newer = if known == DEMOTED { st.demoted_at.get(&key).is_some_and(|&at| t > at) } else { t != known };
                        if newer && !st.inflight.contains(&key) && st.refresh_set.insert(key) {
                            changed.push((key, known));
                        }
                    }
                    changed.sort_by_key(|(k, _)| (fr::distance(center, k.0, k.1), *k));
                    st.refresh.extend(changed);
                    continue;
                }
                st.inflight.remove(&key);
                match d.outcome {
                    Outcome::Region(_) => {}
                    Outcome::Absent => {
                        self.far_stats.absent += 1;
                        if d.known.is_none() {
                            st.absent.insert(key, tick);
                        }
                    }
                    Outcome::Unchanged => {}
                    Outcome::Chunk { packet, saved, raw, foreign } => {
                        let dist = fr::distance(center, key.0, key.1);
                        // (a read that was out while the chunk entered the real view and left it again: the client holds the live copy now, or a
                        // newer far copy, and the disk copy must not replace it)
                        let stale = match (d.known, st.sent.get(&key)) {
                            (None, Some(_)) | (Some(_), None) => true,
                            (Some(known), Some(&now)) => now != known,
                            (None, None) => false,
                        };
                        if !stale && dist > view && dist <= want {
                            st.ready.push_back(Ready { key, packet, saved, raw, foreign });
                        }
                    }
                }
            }
        }

        // 4. send
        if !real_waiting && !st.ready.is_empty() {
            let budget = self.pace_budget(idx).min(MAX_PER_TICK);
            let take = self.far_affordable(idx, &st, budget);
            if take > 0 {
                let batch: Vec<Ready> = st.ready.drain(..take).collect();
                let keys: Vec<(i32, i32)> = batch.iter().map(|r| r.key).collect();
                for part in keys.chunks(fr::MAX_MARKED) {
                    self.send_far_marker(idx, tick, fr::Mark::Expect, part);
                }
                let mut raw = 0;
                let mut wire = 0usize;
                for r in batch {
                    raw += r.raw;
                    wire += wire_size(&r);
                    // (a chunk of vanilla ids only needs no rewrite whatever the client: it is not inflated and scanned again)
                    self.fb_skip = !r.foreign;
                    self.send(idx, tick, r.packet.as_ref());
                    self.fb_skip = false;
                    st.sent.insert(r.key, r.saved);
                    st.demoted_at.remove(&r.key);
                    self.far_stats.sent += 1;
                }
                if !self.players[idx].memory {
                    st.credit -= wire as i64;
                    self.far_credit -= wire as i64;
                    self.far_stats.bytes += wire as u64;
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

    /// How many of the ready chunks (in order, at most `budget`) player `idx` may be sent now under the upload caps (see the module docs). A chunk
    /// is sent while room is left, so the last one may go over (its bytes are paid back from the next ticks' refill).
    fn far_affordable(&self, idx: usize, st: &FarState, budget: usize) -> usize {
        let n = budget.min(st.ready.len());
        let p = &self.players[idx];
        #[cfg(test)]
        if FAR_CAPS_OFF.load(Ordering::Relaxed) {
            return n;
        }
        if p.memory {
            return n;
        }
        if self.pace_active(idx) && p.pace.pacer.unacked() >= FAR_MAX_UNACKED {
            return 0;
        }
        let mut room = st.credit.min(self.far_share);
        let mut link = p.write_backlog;
        let mut take = 0;
        for r in st.ready.iter().take(n) {
            if room <= 0 || link >= BACKLOG_MAX {
                break;
            }
            let w = wire_size(r);
            room -= w as i64;
            link += w;
            take += 1;
        }
        take
    }

    /// Once a tick, before the first player's far step: the buckets are refilled and the server-wide one is split between the players that have far
    /// chunks ready or being read (`far_share`).
    fn far_refill(&mut self) {
        if self.far_credit_tick == self.ticks {
            return;
        }
        self.far_credit_tick = self.ticks;
        let limit = self.far_upload_bytes_per_tick as i64;
        if limit == 0 {
            self.far_share = i64::MAX;
            return;
        }
        self.far_credit = (self.far_credit + limit).min(limit * GLOBAL_BURST_TICKS);
        let active = self.players.iter().filter(|p| !p.memory && (!p.far.st.ready.is_empty() || !p.far.st.inflight.is_empty())).count().max(1) as i64;
        self.far_share = self.far_credit.max(0) / active;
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
        if st.ticket == 0 {
            self.far_ticket += 1;
            st.ticket = self.far_ticket;
        }
        let (ticket, has_sky, zstd) = (st.ticket, world.has_sky_light, self.wire_zstd(idx));
        let mut scanned = 0;
        while st.inflight.len() + st.ready.len() < MAX_AHEAD && st.cursor < st.offsets.len() && scanned < SCAN_PER_TICK {
            let (ox, oz) = st.offsets[st.cursor];
            let key = (center.0 + ox, center.1 + oz);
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
            pool.submit(Job { ticket, dir: dir.clone(), cx: key.0, cz: key.1, has_sky, zstd, known: None, region: false });
        }
        // the whole ring was looked at: start over after a while (a miss may have been saved since)
        if st.cursor >= st.offsets.len() && tick - st.wrapped_at >= ABSENT_RETRY_TICKS / 2 {
            st.cursor = 0;
            st.wrapped_at = tick;
        }
        // chunks whose save changed since they were sent (found by the region looks below): read again, nearest first
        while st.inflight.len() + st.ready.len() < MAX_AHEAD {
            let Some((key, known)) = st.refresh.pop_front() else { break };
            st.refresh_set.remove(&key);
            if st.sent.get(&key) != Some(&known) || st.inflight.contains(&key) || fr::distance(center, key.0, key.1) > allowed {
                continue;
            }
            st.inflight.insert(key);
            self.far_stats.reads += 1;
            pool.submit(Job { ticket, dir: dir.clone(), cx: key.0, cz: key.1, has_sky, zstd, known: Some(known), region: false });
        }
        // a slow look at the save times of what was sent, one region header at a time (nearest region first)
        if tick - st.region_tick >= REGION_EVERY && !st.region_busy {
            st.region_tick = tick;
            if st.regions.is_empty() {
                let mut v: Vec<(i32, i32)> = st.sent.keys().map(|k| (k.0 >> 5, k.1 >> 5)).collect::<HashSet<_>>().into_iter().collect();
                let dist = |r: &(i32, i32)| (center.0 - (r.0 * 32 + 16)).abs().max((center.1 - (r.1 * 32 + 16)).abs());
                v.sort_unstable_by_key(|r| (std::cmp::Reverse(dist(r)), *r));
                st.regions = v;
            }
            if let Some((rx, rz)) = st.regions.pop() {
                st.region_busy = true;
                pool.submit(Job { ticket, dir: dir.clone(), cx: rx, cz: rz, has_sky, zstd, known: None, region: true });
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
            + (self.demoted.capacity() + self.unload.capacity() + self.regions.capacity()) * std::mem::size_of::<(i32, i32)>()
            + self.refresh.capacity() * std::mem::size_of::<((i32, i32), i32)>()
            + self.ready.capacity() * std::mem::size_of::<Ready>()
            + ready
    }
}
