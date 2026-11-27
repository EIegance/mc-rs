//! The decoder thread of the chunk packets (51 and 56): the main thread cuts a chunk packet out of the receive buffer by its header
//! ([`mc_net::packets::chunk_packet_len`]) and hands the bytes over; a worker inflates them, splits the bulk packet into columns and builds
//! the `Chunk` of every column that is new (the very code the main thread ran: `Chunk::empty`, `update_chunk`). The packets stay in the order they
//! came - the main thread applies them from a queue - so a block change after a chunk still lands after it. Nothing here touches the world: a
//! column is built for the world as the main thread saw it when it cut the packet out (`Env`: the sky light, the bounds), and the main thread
//! builds the column again the old way when the world no longer matches (a respawn packet in between) or the build failed.

use super::chunks::update_chunk;
use crate::client_light::LightChunk;
use mc_core::chunk::Chunk;
use mc_net::packets::{WorldChunk, WorldChunks};
use mc_net::{In, NetError, Packet};
use mc_core::worldgen_ext::WorldBounds;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// What a column is built for: the world the packet will be applied to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Env {
    pub has_sky: bool,
    pub bounds: WorldBounds,
}

/// A packet, decoded.
pub enum Decoded {
    /// Packet 51: inflated; the main thread applies it with `apply_chunk` (partial updates and unloads need the chunk that is in the world).
    One(Box<WorldChunk>),
    /// Packet 56: inflated and split; `built[i]` is the new `Chunk` of column `i` (`None`: not built, the main thread does that column the old way).
    /// `lit[i]`: the client relight's first light of column `i`, made when the overlay was on and `chunk_prep_thread` too (else `None`).
    Bulk { p: Box<WorldChunks>, built: Vec<Option<Chunk>>, lit: Vec<Option<LightChunk>>, env: Env },
}

enum State {
    Queued(Vec<u8>),
    Running,
    Done(Option<Result<Decoded, NetError>>),
}

/// One packet on its way through the decoder.
pub struct Job {
    id: u8,
    env: Env,
    state: Mutex<State>,
    cv: Condvar,
    submitted: Instant,
}

pub type Ticket = Arc<Job>;

/// What [`ChunkDecoder::poll`] found.
pub enum Poll {
    Ready(Result<Decoded, NetError>),
    /// Not decoded yet (the worker has it).
    Pending,
}

/// How the main thread waits for a packet it needs.
#[derive(Clone, Copy, Debug)]
pub struct Policy {
    /// A packet nobody has started on after this long is decoded by the main thread itself.
    pub steal_after: Duration,
    /// A packet the worker is on is waited for (tests); false: the main thread goes on with the frame and looks again at the next one.
    pub block: bool,
}

impl Policy {
    pub const GAME: Policy = Policy { steal_after: Duration::from_millis(20), block: false };
    /// Deterministic: the main thread never leaves a packet to the worker for later.
    pub const SYNC: Policy = Policy { steal_after: Duration::ZERO, block: true };
}

struct Shared {
    queue: Mutex<VecDeque<Ticket>>,
    cv: Condvar,
    shutdown: AtomicBool,
}

/// The queue of the packets to decode and the thread that does it (started by the first packet).
pub struct ChunkDecoder {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Default for ChunkDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl ChunkDecoder {
    pub fn new() -> Self {
        Self { shared: Arc::new(Shared { queue: Mutex::new(VecDeque::new()), cv: Condvar::new(), shutdown: AtomicBool::new(false) }), thread: None }
    }

    /// `MC_MEMSTAT`: the jobs waiting for the decoder thread.
    pub fn queued(&self) -> usize {
        self.shared.queue.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Queues the body of chunk packet `id` (the bytes after the id byte).
    pub fn submit(&mut self, id: u8, body: Vec<u8>, env: Env) -> Ticket {
        let job = Arc::new(Job { id, env, state: Mutex::new(State::Queued(body)), cv: Condvar::new(), submitted: Instant::now() });
        if self.thread.is_none() {
            let shared = self.shared.clone();
            self.thread = std::thread::Builder::new().name("chunk-decode".into()).spawn(move || worker(&shared)).ok();
        }
        self.shared.queue.lock().unwrap_or_else(|e| e.into_inner()).push_back(job.clone());
        self.shared.cv.notify_one();
        job
    }

    /// The result of `job` when it is there (taken: ask once). Under `policy` the main thread decodes a packet the worker has not started on.
    pub fn poll(&self, job: &Job, policy: Policy) -> Poll {
        let steal_ok = self.thread.is_none() || job.submitted.elapsed() >= policy.steal_after;
        let mut st = job.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            match &*st {
                State::Done(_) => {
                    let State::Done(r) = std::mem::replace(&mut *st, State::Done(None)) else { unreachable!() };
                    return Poll::Ready(r.unwrap_or(Err(NetError::Io)));
                }
                State::Queued(_) if steal_ok => {
                    let State::Queued(body) = std::mem::replace(&mut *st, State::Running) else { unreachable!() };
                    drop(st);
                    return Poll::Ready(decode(job.id, &body, job.env));
                }
                State::Queued(_) => return Poll::Pending,
                State::Running if policy.block => st = job.cv.wait(st).unwrap_or_else(|e| e.into_inner()),
                State::Running => return Poll::Pending,
            }
        }
    }
}

impl Drop for ChunkDecoder {
    fn drop(&mut self) {
        self.shared.shutdown.store(true, Ordering::SeqCst);
        self.shared.cv.notify_all();
        // (the worker is not joined: a packet it is on finishes by itself, and the thread ends at the flag)
        self.thread.take();
    }
}

fn worker(shared: &Shared) {
    loop {
        let job = {
            let mut q = shared.queue.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if shared.shutdown.load(Ordering::SeqCst) {
                    return;
                }
                if let Some(j) = q.pop_front() {
                    break j;
                }
                q = shared.cv.wait(q).unwrap_or_else(|e| e.into_inner());
            }
        };
        let body = {
            let mut st = job.state.lock().unwrap_or_else(|e| e.into_inner());
            match std::mem::replace(&mut *st, State::Running) {
                State::Queued(b) => b,
                // (the main thread took it)
                other => {
                    *st = other;
                    continue;
                }
            }
        };
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| decode(job.id, &body, job.env))).unwrap_or(Err(NetError::Io));
        *job.state.lock().unwrap_or_else(|e| e.into_inner()) = State::Done(Some(r));
        job.cv.notify_all();
    }
}

/// Packet `id`'s body, read as `Packet::read` reads it (the same inflate, the same errors), then the columns built for `env`.
pub fn decode(id: u8, body: &[u8], env: Env) -> Result<Decoded, NetError> {
    let mut r = In::new(body);
    match id {
        51 => {
            let mut p = WorldChunk::default();
            p.read(&mut r)?;
            Ok(Decoded::One(Box::new(p)))
        }
        56 => {
            let mut p = WorldChunks::default();
            p.read(&mut r)?;
            let built = build(&p, env);
            let prep = crate::ext_options::chunk_prep_thread();
            let lit = built.iter().map(|c| c.as_ref().filter(|_| prep).and_then(|c| crate::client_light::prepare_chunk(c, env.has_sky))).collect();
            Ok(Decoded::Bulk { p: Box::new(p), built, lit, env })
        }
        _ => Err(NetError::Io),
    }
}

/// The new `Chunk` of every column of a bulk packet: `Chunk::empty`, the world's bounds, `update_chunk` (what `apply_chunks` does to a column
/// the world does not have yet, before the chunk goes into the world). `None`: the data is short (the main thread meets the same error in its
/// own pass).
fn build(p: &WorldChunks, env: Env) -> Vec<Option<Chunk>> {
    let (Some(xs), Some(zs), Some(secs), Some(uppers), Some(datas)) = (&p.chunkX, &p.chunkZ, &p.sections, &p.sectionsWithBlockIdsUpper, &p.data) else {
        return Vec::new();
    };
    (0..xs.len())
        .map(|i| {
            let data = datas[i].as_deref()?;
            let mut chunk = Chunk::empty(xs[i], zs[i]);
            chunk.adopt_bounds(env.bounds);
            update_chunk(&mut chunk, data, secs[i], uppers[i], true, env.has_sky).ok()?;
            Some(chunk)
        })
        .collect()
}
