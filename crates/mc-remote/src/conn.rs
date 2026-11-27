//! The connection: one reader thread (decrypt, dispatch), one writer thread (priority queue: control frames first, DATA
//! round-robin between streams), per-stream credit flow control, and the three ways to use it:
//!
//! * client: [`Conn::request`] (a [`Pending`] the UI polls), [`Conn::open`] (a raw [`Stream`], e.g. `console.subscribe`),
//!   [`Conn::upload`] / [`Conn::download`] (a [`Transfer`] with progress and cancel);
//! * agent: a [`Handler`] gets a [`Request`] per REQ on its own thread and answers on the request's [`Stream`].
//!
//! Stream rules (both sides): the stream is opened by a REQ (client-chosen odd id). A RES with `"more": true` is a header and
//! leaves the stream open (`fs.write`'s `{resume_from}`); a RES without it, an END from the server, or a CANCEL closes it. DATA
//! and END of one stream travel in order through the stream's own queue.

use crate::error::{Error, Result};
use crate::handshake::{self, ClientMode, Established, Mode, Permit};
use crate::keys::{hex, Keypair};
use crate::options::Options;
use crate::wire::{kind, Frame, Sealer, INITIAL_CREDIT, MAX_DATA};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::ops::Bound;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError, TrySendError};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Receiver grants credit back once this much was consumed.
const GRANT_BATCH: u64 = 64 * 1024;
const WRITER_TICK: Duration = Duration::from_millis(200);
const READ_TICK: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Client,
    Server,
}

/// What a stream receives.
#[derive(Debug)]
pub enum Inbound {
    /// `more` = a header RES: the stream stays open.
    Res { value: Value, more: bool },
    Event(Value),
    Data(Vec<u8>),
    End(Value),
    Cancel,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct Credit {
    avail: Mutex<u64>,
    cv: Condvar,
}

/// What a stream's channel carries: the message and what it was charged against the queue budgets (see `Core::enqueue`).
type Queued = (Inbound, u32);

/// Every inbound frame counts at least this much against the queue budgets (an empty DATA frame still costs memory).
const MIN_CHARGE: u64 = 64;

struct StreamEntry {
    tx: Sender<Queued>,
    credit: Arc<Credit>,
    inflight: Arc<AtomicU64>,
    cancelled: Arc<AtomicBool>,
    queued: Arc<AtomicU64>,
}

#[derive(Default)]
struct OutQ {
    ctl: VecDeque<Frame>,
    data: BTreeMap<u32, VecDeque<Frame>>,
    last: u32,
    /// A PONG is queued and not yet written: further PINGs get no second one.
    pong_pending: bool,
}

impl OutQ {
    fn pop(&mut self) -> Option<Frame> {
        if let Some(f) = self.ctl.pop_front() {
            if f.kind == kind::PONG && f.stream == 0 {
                self.pong_pending = false;
            }
            return Some(f);
        }
        let key = self.data.range((Bound::Excluded(self.last), Bound::Unbounded)).next().map(|(k, _)| *k).or_else(|| self.data.keys().next().copied())?;
        let q = self.data.get_mut(&key)?;
        let f = q.pop_front();
        if q.is_empty() {
            self.data.remove(&key);
        }
        self.last = key;
        f
    }
}

pub(crate) type Authorizer = Arc<dyn Fn(&[u8; 32]) -> bool + Send + Sync>;

pub(crate) struct Core {
    role: Role,
    mode: Mode,
    peer: [u8; 32],
    peer_addr: Option<SocketAddr>,
    opts: Options,
    closed: AtomicBool,
    tcp: TcpStream,
    out: Mutex<OutQ>,
    out_cv: Condvar,
    /// Signalled when the writer made room in `out.ctl` (producers that wait for it: `push_bulk`).
    space_cv: Condvar,
    streams: Mutex<HashMap<u32, StreamEntry>>,
    next_id: AtomicU32,
    events: Mutex<Option<SyncSender<Value>>>,
    authorized: AtomicBool,
    /// A `pair.finish` is running on this connection (one at a time).
    finishing: AtomicBool,
    /// Bytes queued for stream owners that did not read them yet, all streams together.
    queued: AtomicU64,
    /// The server called `Handler::connected` (after the peer's first authentic frame).
    announced: AtomicBool,
    started: Instant,
    /// Server side: asks the policy whether the peer's key is still paired (`recheck`).
    authorizer: Option<Authorizer>,
    /// When the policy was asked last (shared by the reader and the writer thread).
    last_check: Mutex<Instant>,
    /// Server side: the handshake slot until the first frame decrypts, then the session slot.
    permit: Mutex<Option<Permit>>,
}

impl Core {
    #[allow(clippy::too_many_arguments)]
    fn new(role: Role, mode: Mode, peer: [u8; 32], peer_addr: Option<SocketAddr>, opts: Options, tcp: TcpStream, events: SyncSender<Value>, permit: Option<Permit>) -> Core {
        Core {
            role,
            mode,
            peer,
            peer_addr,
            opts,
            closed: AtomicBool::new(false),
            tcp,
            out: Mutex::new(OutQ::default()),
            out_cv: Condvar::new(),
            space_cv: Condvar::new(),
            streams: Mutex::new(HashMap::new()),
            next_id: AtomicU32::new(1),
            events: Mutex::new(Some(events)),
            authorized: AtomicBool::new(mode == Mode::Session),
            finishing: AtomicBool::new(false),
            queued: AtomicU64::new(0),
            announced: AtomicBool::new(false),
            started: Instant::now(),
            authorizer: None,
            last_check: Mutex::new(Instant::now()),
            permit: Mutex::new(permit),
        }
    }

    /// Asks the policy whether the peer's key is still paired, at most once per `recheck_interval` (reader and writer share
    /// the clock). A revoked key closes the connection. Both threads call it: the writer alone is not enough, it can be stuck
    /// in a write to a peer that reads a trickle while the reader keeps running that peer's requests.
    fn recheck(&self) -> bool {
        let pair_waiting = self.mode == Mode::Pair && !self.authorized.load(Acquire);
        let Some(a) = &self.authorizer else { return true };
        if pair_waiting {
            return true;
        }
        {
            let mut last = lock(&self.last_check);
            if last.elapsed() < self.opts.recheck_interval {
                return true;
            }
            *last = Instant::now();
        }
        if a(&self.peer) {
            return true;
        }
        self.close();
        false
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Acquire)
    }

    /// Small local control frames (REQ, CANCEL, CREDIT, PING): always queued.
    fn push_ctl(&self, f: Frame) {
        if self.is_closed() {
            return;
        }
        lock(&self.out).ctl.push_back(f);
        self.out_cv.notify_one();
    }

    /// RES / EVENT frames of the local handler: waits while the queue is full (the peer does not read), so a producer cannot
    /// grow it without bound. Gives up when the connection closes.
    fn push_bulk(&self, f: Frame) {
        let mut q = lock(&self.out);
        while q.ctl.len() >= self.opts.max_ctl_frames {
            if self.is_closed() {
                return;
            }
            q = self.space_cv.wait_timeout(q, WRITER_TICK).unwrap_or_else(|e| e.into_inner()).0;
        }
        if self.is_closed() {
            return;
        }
        q.ctl.push_back(f);
        drop(q);
        self.out_cv.notify_one();
    }

    /// Like [`Core::push_bulk`] but never waits: `false` (the frame is dropped) when the queue is full.
    fn try_push_bulk(&self, f: Frame) -> bool {
        let mut q = lock(&self.out);
        if self.is_closed() || q.ctl.len() >= self.opts.max_ctl_frames {
            return false;
        }
        q.ctl.push_back(f);
        drop(q);
        self.out_cv.notify_one();
        true
    }

    /// An answer to something the peer sent (busy, denied): a peer that never reads must not grow the queue, so it is cut
    /// off when the queue is far over its limit.
    fn push_reactive(&self, f: Frame) -> Result<()> {
        if self.is_closed() {
            return Ok(());
        }
        let mut q = lock(&self.out);
        if q.ctl.len() >= self.opts.max_ctl_frames.saturating_mul(2) {
            return Err(Error::Protocol("the peer does not read its answers".into()));
        }
        q.ctl.push_back(f);
        drop(q);
        self.out_cv.notify_one();
        Ok(())
    }

    /// The PONG for a PING: at most one is queued at a time.
    fn push_pong(&self) {
        if self.is_closed() {
            return;
        }
        let mut q = lock(&self.out);
        if !q.pong_pending {
            q.pong_pending = true;
            q.ctl.push_back(Frame::empty(kind::PONG, 0));
            drop(q);
            self.out_cv.notify_one();
        }
    }

    /// The peer's first frame decrypted: it holds the session key (a replayed handshake message gets here never). The
    /// server swaps the handshake slot for a session slot (full: the connection ends) and only now announces the connection.
    fn first_frame(self: &Arc<Self>, handler: &Option<Arc<dyn Handler>>) -> Result<()> {
        if self.role != Role::Server {
            return Ok(());
        }
        let permit = lock(&self.permit).take();
        if let Some(p) = permit {
            let Some(session) = p.into_session() else {
                return Err(Error::Closed);
            };
            *lock(&self.permit) = Some(session);
        }
        if let Some(h) = handler {
            self.announced.store(true, Release);
            h.connected(&ConnHandle(self.clone()));
        }
        Ok(())
    }

    /// Charges one inbound frame to the stream and connection queue budgets, then queues it. An `Err` closes the connection.
    fn enqueue(&self, tx: &Sender<Queued>, queued: &AtomicU64, msg: Inbound, len: usize) -> Result<()> {
        let charge = (len as u64).max(MIN_CHARGE);
        let stream_total = queued.fetch_add(charge, AcqRel) + charge;
        let conn_total = self.queued.fetch_add(charge, AcqRel) + charge;
        if stream_total > self.opts.max_stream_queue || conn_total > self.opts.max_conn_queue {
            return Err(Error::Protocol("too much inbound data nobody reads".into()));
        }
        if tx.send((msg, charge as u32)).is_err() {
            queued.fetch_sub(charge, AcqRel);
            self.queued.fetch_sub(charge, AcqRel);
        }
        Ok(())
    }

    fn push_data(&self, f: Frame) {
        if self.is_closed() {
            return;
        }
        lock(&self.out).data.entry(f.stream).or_default().push_back(f);
        self.out_cv.notify_one();
    }

    fn close(&self) {
        if self.closed.swap(true, AcqRel) {
            return;
        }
        let _ = self.tcp.shutdown(std::net::Shutdown::Both);
        self.out_cv.notify_all();
        self.space_cv.notify_all();
        let entries: Vec<StreamEntry> = lock(&self.streams).drain().map(|(_, e)| e).collect();
        for e in &entries {
            e.credit.cv.notify_all();
        }
        drop(entries); // dropping the senders wakes every blocked receiver with "closed"
        *lock(&self.events) = None;
    }

    fn register(self: &Arc<Self>, id: u32, pair_finish: bool) -> Stream {
        let (tx, rx) = mpsc::channel();
        let credit = Arc::new(Credit { avail: Mutex::new(INITIAL_CREDIT), cv: Condvar::new() });
        let inflight = Arc::new(AtomicU64::new(0));
        let cancelled = Arc::new(AtomicBool::new(false));
        let queued = Arc::new(AtomicU64::new(0));
        lock(&self.streams).insert(id, StreamEntry { tx, credit: credit.clone(), inflight: inflight.clone(), cancelled: cancelled.clone(), queued: queued.clone() });
        Stream { core: self.clone(), id, rx, credit, inflight, cancelled, queued, finished: AtomicBool::new(false), grant: AtomicU64::new(0), pair_finish }
    }

    fn open_client_stream(self: &Arc<Self>, op: &str, args: Value) -> Result<Stream> {
        if self.is_closed() {
            return Err(Error::Closed);
        }
        let id = self.next_id.fetch_add(2, SeqCst);
        let frame = Frame::json(kind::REQ, id, &json!({ "op": op, "args": args }))?;
        let st = self.register(id, false);
        self.push_ctl(frame);
        Ok(st)
    }

    fn remove_stream(&self, id: u32) {
        lock(&self.streams).remove(&id);
    }

    /// One decrypted frame. An `Err` closes the connection.
    fn dispatch(self: &Arc<Self>, f: Frame, handler: &Option<Arc<dyn Handler>>, last_id: &mut u32) -> Result<()> {
        match f.kind {
            kind::PING => {
                self.push_pong();
                Ok(())
            }
            kind::PONG => Ok(()),
            kind::REQ => {
                if self.role != Role::Server {
                    return Err(Error::Protocol("REQ sent to a client".into()));
                }
                self.handle_req(f, handler, last_id)
            }
            kind::RES | kind::EVENT | kind::DATA | kind::END | kind::CANCEL | kind::CREDIT => self.route(f),
            k => Err(Error::Protocol(format!("unknown frame kind {k}"))),
        }
    }

    fn handle_req(self: &Arc<Self>, f: Frame, handler: &Option<Arc<dyn Handler>>, last_id: &mut u32) -> Result<()> {
        let id = f.stream;
        if id.is_multiple_of(2) || id <= *last_id {
            return Err(Error::Protocol("stream ids must be odd and increasing".into()));
        }
        *last_id = id;
        let v = f.parse_json()?;
        let Some(op) = v.get("op").and_then(Value::as_str).map(str::to_owned) else {
            return Err(Error::Protocol("REQ without op".into()));
        };
        let args = v.get("args").cloned().unwrap_or(Value::Null);
        let refuse = |code: &str, msg: &str| -> Result<()> {
            match Frame::json(kind::RES, id, &json!({ "ok": false, "code": code, "msg": msg })) {
                Ok(f) => self.push_reactive(f),
                Err(_) => Ok(()),
            }
        };
        let authorized = self.mode == Mode::Session || self.authorized.load(Acquire);
        let pair_finish = op == "pair.finish" && !authorized;
        if !authorized && !pair_finish {
            return refuse("denied", "pair first");
        }
        // One `pair.finish` at a time: two racing ones would both see "not authorized yet" and both pair the key.
        if pair_finish && self.finishing.swap(true, AcqRel) {
            return refuse("busy", "pair.finish is already running");
        }
        if lock(&self.streams).len() >= self.opts.max_streams {
            if pair_finish {
                self.finishing.store(false, Release);
            }
            return refuse("busy", "too many open streams");
        }
        let Some(handler) = handler.clone() else {
            if pair_finish {
                self.finishing.store(false, Release);
            }
            return refuse("unsupported", "no handler");
        };
        let stream = self.register(id, pair_finish);
        let req = Request { op, args, stream, conn: ConnHandle(self.clone()) };
        let spawned = std::thread::Builder::new().name("mc-remote-op".into()).spawn(move || handler.handle(req));
        if spawned.is_err() {
            // `req` went down with the closure: its Stream's Drop sent the CANCEL.
        }
        Ok(())
    }

    fn route(self: &Arc<Self>, f: Frame) -> Result<()> {
        // Only the server's side of a stream sends RES / EVENT, and only to the client: the agent never expects them.
        if self.role == Role::Server && matches!(f.kind, kind::RES | kind::EVENT) {
            return Err(Error::Protocol("RES / EVENT sent to the server".into()));
        }
        if f.stream == 0 {
            if f.kind == kind::EVENT && self.role == Role::Client {
                let v = f.parse_json()?;
                if let Some(tx) = lock(&self.events).as_ref() {
                    match tx.try_send(v) {
                        Ok(()) | Err(TrySendError::Disconnected(_)) => {}
                        Err(TrySendError::Full(_)) => return Err(Error::Protocol("connection events are not being read".into())),
                    }
                }
            }
            return Ok(());
        }
        let (tx, credit, inflight, cancelled, queued) = {
            let m = lock(&self.streams);
            match m.get(&f.stream) {
                Some(e) => (e.tx.clone(), e.credit.clone(), e.inflight.clone(), e.cancelled.clone(), e.queued.clone()),
                None => return Ok(()), // closed locally: late frames are dropped
            }
        };
        let client = self.role == Role::Client;
        match f.kind {
            kind::CREDIT => {
                let b: [u8; 4] = f.payload.as_slice().try_into().map_err(|_| Error::Protocol("bad CREDIT".into()))?;
                let mut a = lock(&credit.avail);
                *a = a.saturating_add(u32::from_be_bytes(b) as u64);
                credit.cv.notify_all();
            }
            kind::DATA => {
                let n = f.payload.len();
                if inflight.fetch_add(n as u64, AcqRel) + n as u64 > INITIAL_CREDIT + MAX_DATA as u64 {
                    return Err(Error::Protocol("DATA beyond the granted credit".into()));
                }
                self.enqueue(&tx, &queued, Inbound::Data(f.payload), n)?;
            }
            kind::RES => {
                let n = f.payload.len();
                let value = f.parse_json()?;
                let more = value.get("more").and_then(Value::as_bool) == Some(true);
                self.enqueue(&tx, &queued, Inbound::Res { value, more }, n)?;
                if client && !more {
                    self.remove_stream(f.stream);
                }
            }
            kind::EVENT => {
                let n = f.payload.len();
                self.enqueue(&tx, &queued, Inbound::Event(f.parse_json()?), n)?;
            }
            kind::END => {
                let n = f.payload.len();
                self.enqueue(&tx, &queued, Inbound::End(f.parse_json()?), n)?;
                if client {
                    self.remove_stream(f.stream);
                }
            }
            _ => {
                // CANCEL
                cancelled.store(true, Release);
                credit.cv.notify_all();
                self.enqueue(&tx, &queued, Inbound::Cancel, 0)?;
                if client {
                    self.remove_stream(f.stream);
                }
            }
        }
        Ok(())
    }
}

// ---- threads ----

/// Fills `buf`. The connection is dead once `dead_after` has passed since the last frame that decrypted (`last_frame`), not
/// since the last byte: stray bytes that never complete an authentic frame (a trickle, or a replayed IK first message whose
/// sender cannot encrypt) must not hold the connection and its slot.
fn read_full(core: &Core, tcp: &mut TcpStream, buf: &mut [u8], last_frame: Instant, dead_after: Duration) -> Result<()> {
    let mut got = 0;
    while got < buf.len() {
        if last_frame.elapsed() > dead_after {
            return Err(Error::Timeout);
        }
        match tcp.read(&mut buf[got..]) {
            Ok(0) => return Err(Error::Closed),
            Ok(n) => got += n,
            Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {
                // An idle tick: a revoked key goes even when the writer is stuck and the peer sends nothing.
                if !core.recheck() {
                    return Err(Error::Closed);
                }
            }
            Err(e) => return Err(Error::Io(e)),
        }
    }
    Ok(())
}

/// `write_all` with one deadline for the whole buffer. The socket's write timeout alone applies to each `write` call, so a peer
/// that reads a trickle (every call makes progress) would hold the writer for as long as it likes; this re-arms the timeout
/// with the time that is left before every call.
fn write_all_deadline(tcp: &mut TcpStream, mut buf: &[u8], deadline: Instant) -> io::Result<()> {
    while !buf.is_empty() {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "write deadline passed"));
        }
        tcp.set_write_timeout(Some(left))?;
        match tcp.write(buf) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => buf = &buf[n..],
            Err(e) if matches!(e.kind(), io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn reader_loop(core: Arc<Core>, mut tcp: TcpStream, mut opener: crate::wire::Opener, handler: Option<Arc<dyn Handler>>) {
    let mut last_frame = Instant::now();
    let mut last_id = 0u32;
    let mut first = true;
    let result: Result<()> = (|| loop {
        // Until the peer's first authentic frame only the handshake budget counts: a replayed handshake message gets a
        // connection (and a handshake slot) for no longer than a real handshake.
        let dead_after = if first { core.opts.handshake_timeout.min(core.opts.dead_after) } else { core.opts.dead_after };
        let mut l = [0u8; 2];
        read_full(&core, &mut tcp, &mut l, last_frame, dead_after)?;
        let mut ct = vec![0u8; u16::from_be_bytes(l) as usize];
        read_full(&core, &mut tcp, &mut ct, last_frame, dead_after)?;
        let frame = opener.open(&ct)?;
        last_frame = Instant::now();
        if first {
            first = false;
            core.first_frame(&handler)?;
        }
        if !core.recheck() {
            return Err(Error::Closed);
        }
        core.dispatch(frame, &handler, &mut last_id)?;
        if core.is_closed() {
            return Err(Error::Closed);
        }
    })();
    let _ = result;
    core.close();
    if let Some(h) = &handler {
        if core.announced.load(Acquire) {
            h.disconnected(&ConnHandle(core.clone()));
        }
    }
}

fn writer_loop(core: Arc<Core>, mut tcp: TcpStream, mut sealer: Sealer) {
    let mut last_sent = Instant::now();
    loop {
        let next = {
            let mut q = lock(&core.out);
            if core.is_closed() {
                return;
            }
            match q.pop() {
                Some(f) => Some(f),
                None => {
                    let (g, _) = core.out_cv.wait_timeout(q, WRITER_TICK).unwrap_or_else(|e| e.into_inner());
                    drop(g);
                    None
                }
            }
        };
        if next.is_some() {
            core.space_cv.notify_all();
        }
        match next {
            Some(f) => {
                let ok = sealer.seal(&f).ok().is_some_and(|bytes| write_all_deadline(&mut tcp, &bytes, Instant::now() + core.opts.dead_after).is_ok());
                if !ok {
                    core.close();
                    return;
                }
                last_sent = Instant::now();
            }
            None => {
                if last_sent.elapsed() >= core.opts.ping_interval {
                    core.push_ctl(Frame::empty(kind::PING, 0));
                }
            }
        }
        // Checked on every turn, not only when the queue is empty: a peer that keeps the writer busy (a PING flood, a long
        // download, an event stream) must not keep an unpaired key's session or an unfinished pairing connection alive.
        let pair_waiting = core.mode == Mode::Pair && !core.authorized.load(Acquire);
        if pair_waiting && core.started.elapsed() > core.opts.pair_finish_timeout {
            core.close();
            return;
        }
        if !core.recheck() {
            return;
        }
    }
}

/// Starts the two threads of an established connection.
pub(crate) fn start(est: Established, role: Role, handler: Option<Arc<dyn Handler>>, authorizer: Option<Authorizer>, permit: Option<Permit>, opts: Options) -> Result<(ConnHandle, Receiver<Value>)> {
    let Established { stream, sealer, opener, peer, mode, .. } = est;
    let peer_addr = stream.peer_addr().ok();
    stream.set_read_timeout(Some(READ_TICK))?;
    stream.set_write_timeout(Some(opts.dead_after))?;
    let _ = stream.set_nodelay(true);
    let (etx, erx) = mpsc::sync_channel(opts.max_event_queue.max(1));
    let mut core = Core::new(role, mode, peer, peer_addr, opts, stream.try_clone()?, etx, permit);
    core.authorizer = authorizer;
    let core = Arc::new(core);
    let handle = ConnHandle(core.clone());
    match role {
        // The "ready" frame the client's handshake waits for. `Handler::connected` follows the peer's first frame instead.
        Role::Server => core.push_pong(),
        // The client's first transport frame: the proof (the handshake alone can be replayed) that makes the agent announce it.
        Role::Client => core.push_ctl(Frame::empty(kind::PING, 0)),
    }
    let rtcp = stream.try_clone()?;
    let (c1, h1) = (core.clone(), handler);
    std::thread::Builder::new().name("mc-remote-read".into()).spawn(move || reader_loop(c1, rtcp, opener, h1))?;
    let c2 = core;
    std::thread::Builder::new().name("mc-remote-write".into()).spawn(move || writer_loop(c2, stream, sealer))?;
    Ok((handle, erx))
}

// ---- public: handler side ----

/// A cloneable, thread-safe reference to a live connection.
#[derive(Clone)]
pub struct ConnHandle(Arc<Core>);

impl ConnHandle {
    /// The other side's static key (the paired PC's key on the agent, the agent's key on the Manager).
    pub fn peer_key(&self) -> &[u8; 32] {
        &self.0.peer
    }

    pub fn peer_addr(&self) -> Option<SocketAddr> {
        self.0.peer_addr
    }

    pub fn mode(&self) -> Mode {
        self.0.mode
    }

    pub fn is_closed(&self) -> bool {
        self.0.is_closed()
    }

    pub fn close(&self) {
        self.0.close();
    }

    /// A connection-wide EVENT (stream 0): status changes, for example.
    pub fn event(&self, v: &Value) -> Result<()> {
        if self.0.is_closed() {
            return Err(Error::Closed);
        }
        self.0.push_bulk(Frame::json(kind::EVENT, 0, v)?);
        Ok(())
    }

    /// [`ConnHandle::event`] that never waits for room: `Ok(false)` when the peer's queue is full and the event was dropped (for events a
    /// later one or a re-sync repairs, like status changes: one peer that does not read must not hold up the others).
    pub fn try_event(&self, v: &Value) -> Result<bool> {
        if self.0.is_closed() {
            return Err(Error::Closed);
        }
        Ok(self.0.try_push_bulk(Frame::json(kind::EVENT, 0, v)?))
    }

    pub fn same_conn(&self, other: &ConnHandle) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// One REQ, handed to the agent's handler on its own thread. Answer on `stream`; a request dropped without an answer is
/// cancelled for the client.
pub struct Request {
    pub op: String,
    pub args: Value,
    pub stream: Stream,
    pub conn: ConnHandle,
}

impl Request {
    pub fn ok(self, v: Value) -> Result<()> {
        self.stream.res_ok(v)
    }

    pub fn err(self, code: &str, msg: &str) -> Result<()> {
        self.stream.res_err(code, msg)
    }
}

/// The agent side of a connection. `handle` runs on a fresh thread per request (at most `Options::max_streams` at once).
pub trait Handler: Send + Sync + 'static {
    fn handle(&self, req: Request);
    /// A session is ready (before any request).
    fn connected(&self, _conn: &ConnHandle) {}
    /// The connection closed, for whatever reason.
    fn disconnected(&self, _conn: &ConnHandle) {}
}

impl<F: Fn(Request) + Send + Sync + 'static> Handler for F {
    fn handle(&self, req: Request) {
        self(req)
    }
}

// ---- public: the stream ----

/// One multiplexed stream. Send from one thread while another receives only through separate `Stream`-free atomics
/// (`is_cancelled`); the handle itself is `Send`, not `Sync`.
pub struct Stream {
    core: Arc<Core>,
    id: u32,
    rx: Receiver<Queued>,
    credit: Arc<Credit>,
    inflight: Arc<AtomicU64>,
    cancelled: Arc<AtomicBool>,
    /// Bytes queued in `rx` and not read yet (the stream's share of the queue budget).
    queued: Arc<AtomicU64>,
    finished: AtomicBool,
    grant: AtomicU64,
    pair_finish: bool,
}

fn merge_ok(v: Value, more: bool) -> Value {
    let mut o = match v {
        Value::Object(o) => o,
        Value::Null => serde_json::Map::new(),
        other => {
            let mut m = serde_json::Map::new();
            m.insert("value".into(), other);
            m
        }
    };
    o.insert("ok".into(), Value::Bool(true));
    if more {
        o.insert("more".into(), Value::Bool(true));
    }
    Value::Object(o)
}

impl Stream {
    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Acquire) || self.core.is_closed()
    }

    fn check(&self) -> Result<()> {
        if self.core.is_closed() {
            return Err(Error::Closed);
        }
        if self.cancelled.load(Acquire) {
            return Err(Error::Cancelled);
        }
        Ok(())
    }

    fn send_json(&self, k: u8, v: &Value, fin: bool) -> Result<()> {
        self.check()?;
        let f = Frame::json(k, self.id, v)?;
        if k == kind::END {
            self.core.push_data(f);
        } else {
            self.core.push_bulk(f);
        }
        if fin {
            self.finished.store(true, Release);
        }
        Ok(())
    }

    /// Final success answer: `{"ok": true, ...value}`.
    pub fn res_ok(&self, v: Value) -> Result<()> {
        let r = self.send_json(kind::RES, &merge_ok(v, false), true);
        if r.is_ok() && self.pair_finish {
            self.core.authorized.store(true, Release);
        }
        r
    }

    /// A header answer (`{"ok": true, "more": true, ...}`): the stream stays open for DATA.
    pub fn res_more(&self, v: Value) -> Result<()> {
        self.send_json(kind::RES, &merge_ok(v, true), false)
    }

    pub fn res_err(&self, code: &str, msg: &str) -> Result<()> {
        self.send_json(kind::RES, &json!({ "ok": false, "code": code, "msg": msg }), true)
    }

    pub fn event(&self, v: &Value) -> Result<()> {
        self.send_json(kind::EVENT, v, false)
    }

    /// Sends DATA, in frames of at most 65 000 bytes, waiting for the peer's credit. Wakes with an error when the stream is
    /// cancelled or the connection closes.
    pub fn data(&self, mut bytes: &[u8]) -> Result<()> {
        while !bytes.is_empty() {
            let want = bytes.len().min(MAX_DATA);
            let got = self.take_credit(want as u64)? as usize;
            self.core.push_data(Frame::new(kind::DATA, self.id, bytes[..got].to_vec()));
            bytes = &bytes[got..];
        }
        Ok(())
    }

    fn take_credit(&self, want: u64) -> Result<u64> {
        let mut a = lock(&self.credit.avail);
        loop {
            self.check()?;
            if *a > 0 {
                let take = (*a).min(want);
                *a -= take;
                return Ok(take);
            }
            a = self.credit.cv.wait_timeout(a, Duration::from_millis(250)).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// The sender is finished with DATA (`{"sha256", "size"}` and the like). From the server this also closes the stream.
    pub fn end(&self, trailer: &Value) -> Result<()> {
        self.send_json(kind::END, trailer, self.core.role == Role::Server)
    }

    pub fn cancel(&self) {
        if !self.core.is_closed() {
            self.core.push_ctl(Frame::empty(kind::CANCEL, self.id));
        }
        self.finished.store(true, Release);
        self.cancelled.store(true, Release);
        self.credit.cv.notify_all();
        self.core.remove_stream(self.id);
    }

    /// The owner takes a message out of the channel: gives its charge back to the queue budgets.
    fn release(&self, charge: u32) {
        let c = charge as u64;
        self.queued.fetch_sub(c.min(self.queued.load(Acquire)), AcqRel);
        self.core.queued.fetch_sub(c.min(self.core.queued.load(Acquire)), AcqRel);
    }

    fn observe(&self, m: &Inbound) {
        match m {
            Inbound::Data(d) => {
                let n = d.len() as u64;
                self.inflight.fetch_sub(n.min(self.inflight.load(Acquire)), AcqRel);
                if self.grant.fetch_add(n, AcqRel) + n >= GRANT_BATCH {
                    let g = self.grant.swap(0, AcqRel);
                    if g > 0 {
                        self.core.push_ctl(Frame::new(kind::CREDIT, self.id, (g as u32).to_be_bytes().to_vec()));
                    }
                }
            }
            Inbound::Cancel => self.finished.store(true, Release),
            Inbound::Res { more: false, .. } | Inbound::End(_) if self.core.role == Role::Client => self.finished.store(true, Release),
            _ => {}
        }
    }

    /// Blocks until something arrives; `Err(Closed)` when the connection is gone.
    pub fn recv(&self) -> Result<Inbound> {
        match self.rx.recv() {
            Ok((m, charge)) => {
                self.release(charge);
                self.observe(&m);
                Ok(m)
            }
            Err(_) => Err(Error::Closed),
        }
    }

    pub fn recv_timeout(&self, d: Duration) -> Result<Option<Inbound>> {
        match self.rx.recv_timeout(d) {
            Ok((m, charge)) => {
                self.release(charge);
                self.observe(&m);
                Ok(Some(m))
            }
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(Error::Closed),
        }
    }

    pub fn try_recv(&self) -> Result<Option<Inbound>> {
        match self.rx.try_recv() {
            Ok((m, charge)) => {
                self.release(charge);
                self.observe(&m);
                Ok(Some(m))
            }
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(Error::Closed),
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.core.remove_stream(self.id);
        // What nobody read goes back to the connection's budget.
        while let Ok((_, charge)) = self.rx.try_recv() {
            self.release(charge);
        }
        if self.pair_finish {
            // A failed `pair.finish` may be retried; after a successful one the connection is authorised anyway.
            self.core.finishing.store(false, Release);
        }
        if !self.finished.load(Acquire) && !self.cancelled.load(Acquire) && !self.core.is_closed() {
            self.core.push_ctl(Frame::empty(kind::CANCEL, self.id));
        }
    }
}

fn res_to_result(v: Value) -> Result<Value> {
    if v.get("ok").and_then(Value::as_bool) == Some(false) {
        return Err(Error::Remote {
            code: v.get("code").and_then(Value::as_str).unwrap_or("io").to_owned(),
            msg: v.get("msg").and_then(Value::as_str).unwrap_or("").to_owned(),
        });
    }
    Ok(v)
}

// ---- public: the client ----

/// The Manager's side of a connection to one agent.
pub struct Conn {
    handle: ConnHandle,
    events: Receiver<Value>,
}

impl Conn {
    /// Pairs with the agent using the code it printed. Returns the connection (a pairing connection: send `pair.finish` next)
    /// and the agent's static key, which the caller stores with the host entry. A wrong code, no active code, the burn limit
    /// and the rate limit all show as `Error::Rejected`.
    pub fn pair(addr: SocketAddr, code: &str, key: &Keypair) -> Result<(Conn, [u8; 32])> {
        Conn::pair_with(addr, code, key, &Options::default())
    }

    pub fn pair_with(addr: SocketAddr, code: &str, key: &Keypair, opts: &Options) -> Result<(Conn, [u8; 32])> {
        let est = handshake::client_handshake(addr, ClientMode::Pair { code }, key, opts.handshake_timeout)?;
        let agent = est.peer;
        Ok((Conn::from_established(est, opts)?, agent))
    }

    /// A session with an already paired agent (`agent_pub` from the host entry). `Error::Rejected` = this PC is not (or no
    /// longer) paired, or the agent's key changed.
    pub fn connect(addr: SocketAddr, key: &Keypair, agent_pub: &[u8; 32]) -> Result<Conn> {
        Conn::connect_with(addr, key, agent_pub, &Options::default())
    }

    pub fn connect_with(addr: SocketAddr, key: &Keypair, agent_pub: &[u8; 32], opts: &Options) -> Result<Conn> {
        let est = handshake::client_handshake(addr, ClientMode::Session { agent_pub }, key, opts.handshake_timeout)?;
        Conn::from_established(est, opts)
    }

    fn from_established(est: Established, opts: &Options) -> Result<Conn> {
        let (handle, events) = start(est, Role::Client, None, None, None, opts.clone())?;
        Ok(Conn { handle, events })
    }

    pub fn handle(&self) -> ConnHandle {
        self.handle.clone()
    }

    pub fn is_closed(&self) -> bool {
        self.handle.is_closed()
    }

    pub fn close(&self) {
        self.handle.close();
    }

    /// Connection-wide EVENTs (stream 0). The channel disconnects when the connection closes.
    pub fn events(&self) -> &Receiver<Value> {
        &self.events
    }

    /// A raw stream for ops with several answers (`console.subscribe`) and the building block of the rest.
    pub fn open(&self, op: &str, args: Value) -> Result<Stream> {
        self.handle.0.open_client_stream(op, args)
    }

    /// A plain request; poll the [`Pending`] each frame.
    pub fn request(&self, op: &str, args: Value) -> Pending {
        match self.open(op, args) {
            Ok(s) => Pending { stream: Some(s), failed: None },
            Err(e) => Pending { stream: None, failed: Some(e) },
        }
    }

    /// Downloads into `sink` (`fs.read`, `fs.zip`, `backup` files): the agent answers with DATA then END, or a failing RES.
    /// The result is the END trailer.
    pub fn download(&self, op: &str, args: Value, sink: impl Write + Send + 'static) -> Transfer {
        let st = self.open(op, args);
        Transfer::spawn(move |progress, cancel| {
            let st = st?;
            let mut sink = sink;
            loop {
                if cancel.load(Acquire) {
                    st.cancel();
                    return Err(Error::Cancelled);
                }
                match st.recv_timeout(Duration::from_millis(100))? {
                    None => {}
                    Some(Inbound::Data(d)) => {
                        sink.write_all(&d)?;
                        progress.fetch_add(d.len() as u64, AcqRel);
                    }
                    Some(Inbound::End(v)) => {
                        sink.flush()?;
                        return Ok(v);
                    }
                    Some(Inbound::Res { value, more: false }) => return res_to_result(value),
                    Some(Inbound::Res { .. }) | Some(Inbound::Event(_)) => {}
                    Some(Inbound::Cancel) => return Err(Error::Cancelled),
                }
            }
        })
    }

    /// Uploads `size` bytes of `src` (`fs.write`, `update.upload`, `fs.text_put`): REQ, the agent's header RES
    /// (`{"resume_from": n}`, default 0), DATA from there, END `{"sha256", "size"}` (sha256 of the whole content, so the
    /// skipped prefix is read once for the hash), then the agent's final RES, which is the result.
    pub fn upload(&self, op: &str, args: Value, src: impl Read + Send + 'static, size: u64) -> Transfer {
        let st = self.open(op, args);
        Transfer::spawn(move |progress, cancel| {
            let st = st?;
            let mut src = src;
            let header = loop {
                match st.recv_timeout(Duration::from_millis(100))? {
                    None if cancel.load(Acquire) => {
                        st.cancel();
                        return Err(Error::Cancelled);
                    }
                    None | Some(Inbound::Event(_)) => {}
                    Some(Inbound::Res { value, more }) => {
                        let v = res_to_result(value)?;
                        if !more {
                            return Ok(v);
                        }
                        break v;
                    }
                    Some(_) => return Err(Error::Cancelled),
                }
            };
            let resume = header.get("resume_from").and_then(Value::as_u64).unwrap_or(0).min(size);
            let mut hasher = Sha256::new();
            let mut buf = vec![0u8; MAX_DATA];
            let mut skipped = 0u64;
            while skipped < resume {
                let want = buf.len().min((resume - skipped) as usize);
                src.read_exact(&mut buf[..want])?;
                hasher.update(&buf[..want]);
                skipped += want as u64;
            }
            progress.store(resume, Release);
            let mut sent = resume;
            while sent < size {
                if cancel.load(Acquire) {
                    st.cancel();
                    return Err(Error::Cancelled);
                }
                let want = buf.len().min((size - sent) as usize);
                src.read_exact(&mut buf[..want])?;
                hasher.update(&buf[..want]);
                st.data(&buf[..want])?;
                sent += want as u64;
                progress.store(sent, Release);
            }
            st.end(&json!({ "sha256": hex(&hasher.finalize()), "size": size }))?;
            loop {
                if cancel.load(Acquire) {
                    st.cancel();
                    return Err(Error::Cancelled);
                }
                match st.recv_timeout(Duration::from_millis(100))? {
                    Some(Inbound::Res { value, more: false }) => return res_to_result(value),
                    Some(Inbound::Cancel) => return Err(Error::Cancelled),
                    _ => {}
                }
            }
        })
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        self.handle.close();
    }
}

/// The answer of a [`Conn::request`], polled without blocking.
pub struct Pending {
    stream: Option<Stream>,
    failed: Option<Error>,
}

impl Pending {
    /// Tells the agent to stop working on the request (a long `fs.zip_build`); the answer then never comes.
    pub fn cancel(&self) {
        if let Some(st) = &self.stream {
            st.cancel();
        }
    }

    /// `None` while the answer is outstanding (and again after it was taken).
    pub fn try_get(&mut self) -> Option<Result<Value>> {
        if let Some(e) = self.failed.take() {
            return Some(Err(e));
        }
        let st = self.stream.as_ref()?;
        let r = loop {
            match st.try_recv() {
                Ok(None) => return None,
                Ok(Some(Inbound::Res { value, more: false })) => break res_to_result(value),
                Ok(Some(Inbound::Cancel)) => break Err(Error::Cancelled),
                Ok(Some(_)) => {}
                Err(e) => break Err(e),
            }
        };
        self.stream = None;
        Some(r)
    }

    pub fn wait(mut self, timeout: Duration) -> Result<Value> {
        if let Some(e) = self.failed.take() {
            return Err(e);
        }
        let deadline = Instant::now() + timeout;
        loop {
            let st = self.stream.as_ref().ok_or(Error::Closed)?;
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::Timeout);
            }
            match st.recv_timeout(left)? {
                None => return Err(Error::Timeout),
                Some(Inbound::Res { value, more: false }) => return res_to_result(value),
                Some(Inbound::Cancel) => return Err(Error::Cancelled),
                Some(_) => {}
            }
        }
    }
}

/// A running upload or download.
pub struct Transfer {
    progress: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Result<Value>>,
    done: Option<Result<Value>>,
}

impl Transfer {
    fn spawn(job: impl FnOnce(&AtomicU64, &AtomicBool) -> Result<Value> + Send + 'static) -> Transfer {
        let progress = Arc::new(AtomicU64::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let (p, c) = (progress.clone(), cancel.clone());
        let spawned = std::thread::Builder::new().name("mc-remote-transfer".into()).spawn(move || {
            let _ = tx.send(job(&p, &c));
        });
        let mut t = Transfer { progress, cancel, rx, done: None };
        if let Err(e) = spawned {
            t.done = Some(Err(Error::Io(e)));
        }
        t
    }

    /// Bytes moved so far (for an upload that resumed: including the part the agent already had).
    pub fn bytes(&self) -> u64 {
        self.progress.load(Acquire)
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Release);
    }

    /// `Some(result)` once, when the transfer ended.
    pub fn poll(&mut self) -> Option<Result<Value>> {
        if let Some(d) = self.done.take() {
            return Some(d);
        }
        match self.rx.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(Error::Closed)),
        }
    }

    pub fn wait(mut self) -> Result<Value> {
        if let Some(d) = self.done.take() {
            return d;
        }
        self.rx.recv().unwrap_or(Err(Error::Closed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// A `Core` over a loopback socket, no threads: frames are fed straight into `dispatch`.
    fn core(role: Role, mode: Mode, opts: Options) -> (Arc<Core>, Receiver<Value>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let c = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        std::mem::forget(l.accept().unwrap());
        let (etx, erx) = mpsc::sync_channel(opts.max_event_queue.max(1));
        (Arc::new(Core::new(role, mode, [7; 32], None, opts, c, etx, None)), erx)
    }

    fn feed(core: &Arc<Core>, f: Frame) -> Result<()> {
        core.dispatch(f, &None, &mut 0)
    }

    fn ctl_len(core: &Core) -> usize {
        lock(&core.out).ctl.len()
    }

    #[test]
    fn a_flood_of_empty_data_frames_closes() {
        let opts = Options { max_stream_queue: 64 * 100, ..Options::default() };
        let (core, _e) = core(Role::Server, Mode::Session, opts);
        let _st = core.register(1, false);
        let mut n = 0;
        let r = loop {
            n += 1;
            if let Err(e) = feed(&core, Frame::empty(kind::DATA, 1)) {
                break e;
            }
            assert!(n < 1000, "an unbounded queue");
        };
        assert!(matches!(r, Error::Protocol(_)));
        assert_eq!(n, 101, "every empty frame is charged 64 bytes");
    }

    #[test]
    fn reading_gives_the_budget_back_and_so_does_dropping_the_stream() {
        let opts = Options { max_stream_queue: 64 * 100, ..Options::default() };
        let (core, _e) = core(Role::Server, Mode::Session, opts);
        let st = core.register(1, false);
        for _ in 0..100 {
            feed(&core, Frame::empty(kind::DATA, 1)).unwrap();
        }
        assert_eq!(core.queued.load(Acquire), 6400);
        while st.try_recv().unwrap().is_some() {}
        assert_eq!(core.queued.load(Acquire), 0);
        for _ in 0..100 {
            feed(&core, Frame::empty(kind::DATA, 1)).unwrap();
        }
        drop(st); // unread messages go back with the stream
        assert_eq!(core.queued.load(Acquire), 0);
    }

    #[test]
    fn the_connection_budget_covers_all_streams() {
        let opts = Options { max_stream_queue: 1 << 20, max_conn_queue: 64 * 10, ..Options::default() };
        let (core, _e) = core(Role::Server, Mode::Session, opts);
        let _a = core.register(1, false);
        let _b = core.register(3, false);
        for i in 0..10 {
            feed(&core, Frame::empty(kind::DATA, if i % 2 == 0 { 1 } else { 3 })).unwrap();
        }
        assert!(feed(&core, Frame::empty(kind::DATA, 1)).is_err());
    }

    #[test]
    fn the_server_refuses_res_and_event_frames() {
        let (core, _e) = core(Role::Server, Mode::Session, Options::default());
        let _st = core.register(1, false);
        assert!(feed(&core, Frame::json(kind::RES, 1, &json!({ "ok": true })).unwrap()).is_err());
        assert!(feed(&core, Frame::json(kind::EVENT, 1, &json!(0)).unwrap()).is_err());
        assert!(feed(&core, Frame::json(kind::EVENT, 0, &json!(0)).unwrap()).is_err());
        // END / CANCEL / DATA are what a client sends on a stream.
        assert!(feed(&core, Frame::json(kind::END, 1, &json!({})).unwrap()).is_ok());
    }

    #[test]
    fn a_ping_flood_queues_one_pong() {
        let (core, _e) = core(Role::Server, Mode::Session, Options::default());
        for _ in 0..5000 {
            feed(&core, Frame::empty(kind::PING, 0)).unwrap();
        }
        assert_eq!(ctl_len(&core), 1, "one PONG however many PINGs");
        assert!(lock(&core.out).pop().is_some());
        feed(&core, Frame::empty(kind::PING, 0)).unwrap();
        assert_eq!(ctl_len(&core), 1, "after the writer took it, the next PING gets its PONG");
    }

    #[test]
    fn a_pairing_connection_that_floods_requests_and_never_reads_is_cut_off() {
        let opts = Options { max_ctl_frames: 10, ..Options::default() };
        let (core, _e) = core(Role::Server, Mode::Pair, opts);
        let mut last_id = 0;
        let mut n = 0u32;
        let r = loop {
            n += 1;
            let id = 2 * n - 1;
            let f = Frame::json(kind::REQ, id, &json!({ "op": "fs.read", "args": {} })).unwrap();
            if let Err(e) = core.dispatch(f, &None, &mut last_id) {
                break e;
            }
            assert!(n < 1000, "an unbounded answer queue");
        };
        assert!(matches!(r, Error::Protocol(_)));
        assert_eq!(ctl_len(&core), 20, "closed at twice max_ctl_frames");
    }

    #[test]
    fn local_producers_wait_for_room_instead_of_growing_the_queue() {
        let opts = Options { max_ctl_frames: 4, ..Options::default() };
        let (core, _e) = core(Role::Server, Mode::Session, opts);
        for i in 0..4 {
            core.push_bulk(Frame::json(kind::EVENT, 0, &json!(i)).unwrap());
        }
        let c2 = core.clone();
        let t = std::thread::spawn(move || c2.push_bulk(Frame::json(kind::EVENT, 0, &json!(4)).unwrap()));
        std::thread::sleep(Duration::from_millis(300));
        assert!(!t.is_finished(), "the fifth event waits");
        assert_eq!(ctl_len(&core), 4);
        lock(&core.out).pop();
        core.space_cv.notify_all();
        t.join().unwrap();
        assert_eq!(ctl_len(&core), 4);
        // Closing wakes a waiter.
        let c3 = core.clone();
        let t = std::thread::spawn(move || c3.push_bulk(Frame::json(kind::EVENT, 0, &json!(5)).unwrap()));
        std::thread::sleep(Duration::from_millis(100));
        core.close();
        t.join().unwrap();
    }

    #[test]
    fn try_event_drops_instead_of_waiting_when_the_queue_is_full() {
        let opts = Options { max_ctl_frames: 4, ..Options::default() };
        let (core, _e) = core(Role::Server, Mode::Session, opts);
        let h = ConnHandle(core.clone());
        for i in 0..4 {
            assert!(h.try_event(&json!(i)).unwrap());
        }
        let t = Instant::now();
        assert!(!h.try_event(&json!(4)).unwrap(), "the fifth is dropped");
        assert!(t.elapsed() < Duration::from_millis(200), "and never waits");
        assert_eq!(ctl_len(&core), 4);
        lock(&core.out).pop();
        assert!(h.try_event(&json!(5)).unwrap(), "room again");
        core.close();
        assert!(h.try_event(&json!(6)).is_err());
    }

    #[test]
    fn unread_connection_events_close_the_manager_side() {
        let opts = Options { max_event_queue: 3, ..Options::default() };
        let (core, erx) = core(Role::Client, Mode::Session, opts);
        let ev = || Frame::json(kind::EVENT, 0, &json!({ "s": 1 })).unwrap();
        for _ in 0..3 {
            feed(&core, ev()).unwrap();
        }
        assert!(feed(&core, ev()).is_err(), "the 4th unread event closes the connection");
        while erx.try_recv().is_ok() {}
        assert!(feed(&core, ev()).is_ok(), "a UI that polls is never cut off");
    }

    #[test]
    fn pair_finish_runs_one_at_a_time() {
        let (core, _e) = core(Role::Server, Mode::Pair, Options::default());
        let (started_tx, started_rx) = mpsc::channel::<()>();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let release_rx = Mutex::new(release_rx);
        let handler: Arc<dyn Handler> = Arc::new(move |req: Request| {
            let _ = started_tx.send(());
            let _ = release_rx.lock().unwrap().recv_timeout(Duration::from_secs(10));
            drop(req);
        });
        let h = Some(handler);
        let mut last = 0;
        let fin = |id| Frame::json(kind::REQ, id, &json!({ "op": "pair.finish", "args": {} })).unwrap();
        core.dispatch(fin(1), &h, &mut last).unwrap();
        started_rx.recv_timeout(Duration::from_secs(5)).expect("the first pair.finish runs");
        core.dispatch(fin(3), &h, &mut last).unwrap();
        let busy = lock(&core.out).ctl.iter().any(|f| f.kind == kind::RES && f.stream == 3 && String::from_utf8_lossy(&f.payload).contains("busy"));
        assert!(busy, "the second pair.finish gets busy while the first runs");
        assert!(started_rx.recv_timeout(Duration::from_millis(200)).is_err(), "and its handler never ran");
        // The first one ends without pairing: a retry is allowed again.
        release_tx.send(()).unwrap();
        let t = Instant::now();
        while core.finishing.load(Acquire) {
            assert!(t.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(10));
        }
        core.dispatch(fin(5), &h, &mut last).unwrap();
        started_rx.recv_timeout(Duration::from_secs(5)).expect("a retry after the first one ended");
        release_tx.send(()).unwrap();
    }

    struct Pol(AtomicBool);

    impl crate::handshake::AgentPolicy for Pol {
        fn pair_code(&self) -> Option<String> {
            None
        }
        fn pair_failed(&self) {}
        fn is_paired(&self, _key: &[u8; 32]) -> bool {
            self.0.load(Acquire)
        }
    }

    struct Count(AtomicU32);

    impl Handler for Count {
        fn handle(&self, req: Request) {
            self.0.fetch_add(1, AcqRel);
            let _ = req.ok(json!(1));
        }
    }

    /// RM-FIX-A H1: the server side has NO writer thread here (a writer stuck in a write to a peer that reads a trickle), only
    /// the reader. A key that is unpaired meanwhile must not get its next REQ run, and the connection closes.
    #[test]
    fn a_revoked_key_cannot_run_requests_while_the_writer_is_stuck() {
        use crate::handshake::{Acceptor, ConnGate};
        let opts = Options { recheck_interval: Duration::from_millis(100), handshake_timeout: Duration::from_secs(5), ..Options::default() };
        let pol = Arc::new(Pol(AtomicBool::new(true)));
        let (server_key, client_key) = (Keypair::generate().unwrap(), Keypair::generate().unwrap());
        let server_pub = *server_key.public();
        let acc = Acceptor::new(server_key, pol.clone(), opts.clone());
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let client = std::thread::spawn(move || handshake::client_handshake(addr, ClientMode::Session { agent_pub: &server_pub }, &client_key, Duration::from_secs(5)));
        let (sock, _) = l.accept().unwrap();
        let mut permit = ConnGate::new(8, 3).admit_handshake(addr.ip()).unwrap();
        let mut est = acc.handshake(sock, &mut permit).expect("server handshake");
        // The ready PONG the writer thread would have sent.
        let pong = est.sealer.seal(&Frame::empty(kind::PONG, 0)).unwrap();
        (&est.stream).write_all(&pong).unwrap();
        let mut c = client.join().unwrap().expect("client handshake");

        let (etx, _erx) = mpsc::sync_channel(16);
        let mut core = Core::new(Role::Server, Mode::Session, est.peer, None, opts, est.stream.try_clone().unwrap(), etx, None);
        let auth_pol = pol.clone();
        core.authorizer = Some(Arc::new(move |k| crate::handshake::AgentPolicy::is_paired(&*auth_pol, k)));
        let core = Arc::new(core);
        let counter = Arc::new(Count(AtomicU32::new(0)));
        let handler: Arc<dyn Handler> = counter.clone();
        let (c2, rtcp) = (core.clone(), est.stream.try_clone().unwrap());
        std::thread::spawn(move || reader_loop(c2, rtcp, est.opener, Some(handler)));

        let send = |c: &mut Established, f: Frame| {
            let bytes = c.sealer.seal(&f).unwrap();
            let _ = (&c.stream).write_all(&bytes);
        };
        send(&mut c, Frame::empty(kind::PING, 0));
        send(&mut c, Frame::json(kind::REQ, 1, &json!({ "op": "echo" })).unwrap());
        let end = Instant::now() + Duration::from_secs(5);
        while counter.0.load(Acquire) == 0 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(counter.0.load(Acquire), 1, "a paired key runs its request");

        pol.0.store(false, Release);
        let revoked = Instant::now();
        std::thread::sleep(Duration::from_millis(150)); // past recheck_interval
        send(&mut c, Frame::json(kind::REQ, 3, &json!({ "op": "echo" })).unwrap());
        while !core.is_closed() && revoked.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(core.is_closed(), "the revoked key's connection is closed");
        assert!(revoked.elapsed() < Duration::from_secs(2), "closed within an idle tick ({:?})", revoked.elapsed());
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(counter.0.load(Acquire), 1, "the request after the revocation never ran");
    }

    /// RM-FIX-A H1: one deadline for a whole frame, however the peer paces its reads.
    #[test]
    fn a_write_to_a_peer_that_reads_a_trickle_hits_the_frame_deadline() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut c = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let (mut peer, _) = l.accept().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = stop.clone();
        let reader = std::thread::spawn(move || {
            let mut b = [0u8; 1024];
            while !s2.load(Acquire) {
                if peer.read(&mut b).is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        let t = Instant::now();
        let r = write_all_deadline(&mut c, &vec![0u8; 64 << 20], Instant::now() + Duration::from_millis(400));
        stop.store(true, Release);
        let _ = c.shutdown(std::net::Shutdown::Both);
        let _ = reader.join();
        assert_eq!(r.unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert!(t.elapsed() < Duration::from_secs(5), "the deadline is total, not per call ({:?})", t.elapsed());
    }
}
