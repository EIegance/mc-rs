//! NIO-2: the threaded transport (`docs/decisions/pending/net-io-off-tick.md` section 2.1). Socket accept, reads, AES/CFB8, packet framing and the
//! RSA of the key reply, and the encryption and writes of what the players are sent, run on I/O threads; the tick (`Listener::poll_at`) only drains
//! the events the codec made, in the order and at the tick boundaries the inline transport has.
//!
//! Per listener one accept thread; per connection a reader (the [`ConnCodec`], a bounded queue of [`Item`]s, a mailbox of [`Control`]s for the
//! gates) and a writer (plain packets in, encrypted and written out; the 2 MB queue rule, the stall, the close linger).

use super::codec::{ConnCodec, Control, Event};
use super::{frame, write_stalled, CLOSE_DEADLINE, MAX_PENDING_SEND, MAX_READ_BUFFER, WRITE_STALL};
use mc_net::cfb8::Cfb8;
use mc_net::packets_gen::Disconnect;
use mc_net::JString;
use rsa::RsaPrivateKey;
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering::*};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// A reader waits (the TCP window closes on the client) while its queue holds more events or bytes than this.
pub const QUEUE_MAX_EVENTS: usize = 4096;
pub const QUEUE_MAX_BYTES: usize = 1024 * 1024;
/// One `read` of the reader (audit #4: no sender can make a reader chew on one buffer for long, and nothing here is on the tick).
pub const READ_CHUNK: usize = 64 * 1024;
/// A closing connection's reader throws away at most this much, then reads no more (audit #3).
pub const DISCARD_CAP: usize = 64 * 1024;
/// Audit #6: connections that have not finished their login (or are not yet taken by the tick) the accept thread allows, in all and per address.
pub const MAX_PENDING_LOGINS: usize = 64;
pub const MAX_PENDING_PER_IP: usize = 4;
const READ_TIMEOUT: Duration = Duration::from_secs(30);
const WRITE_TIMEOUT: Duration = Duration::from_millis(20);
/// After a close the writer waits this long for the client to go (what the original's `close()` does: the socket is closed 2 s later).
const LINGER: Duration = Duration::from_secs(2);
/// What a dropped connection's writer still tries to write.
const DROP_FLUSH: Duration = Duration::from_secs(2);
const STACK: usize = 128 * 1024;
/// The writer takes messages from its channel until it holds this much unwritten, then writes (and checks the limits).
const DRAIN_SLICE: usize = 256 * 1024;

/// [`Shared::w_state`]: what the writer reports to the tick.
pub const W_OK: u8 = 0;
/// The unwritten bytes were more than [`MAX_PENDING_SEND`] after a write pass ("disconnect.overflow").
pub const W_OVERFLOW: u8 = 1;
/// The client read nothing of a non-empty send queue for [`WRITE_STALL`].
pub const W_STALLED: u8 = 2;
/// The socket failed.
pub const W_ERROR: u8 = 3;
/// The close finished (the queue was written and the client went, or the linger / [`CLOSE_DEADLINE`] ran out).
pub const W_DONE: u8 = 4;

pub(super) fn lk<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The tick's doorbell: the I/O threads ring it when something is waiting, `poll_until` sleeps on it instead of a fixed millisecond.
#[derive(Default)]
pub struct Wake {
    flag: Mutex<bool>,
    cv: Condvar,
}

impl Wake {
    pub fn notify(&self) {
        *lk(&self.flag) = true;
        self.cv.notify_one();
    }

    pub fn wait(&self, d: Duration) {
        let mut g = lk(&self.flag);
        if !*g {
            g = self.cv.wait_timeout(g, d).unwrap_or_else(|e| e.into_inner()).0;
        }
        *g = false;
    }
}

/// What a reader hands the tick.
pub enum Item {
    /// An event of the codec; `gate`: the codec waits for the tick's [`Control`] after it.
    Ev { ev: Event, gate: bool },
    /// The end of the stream (terminal, subject to rule T1).
    Eof,
    Io(String),
    Timeout,
}

impl Item {
    fn is_terminal(&self) -> bool {
        !matches!(self, Item::Ev { .. })
    }
    fn size(&self) -> usize {
        match self {
            Item::Ev { ev: Event::Frame { raw, .. }, .. } => raw.len() + 64,
            _ => 64,
        }
    }
}

struct Q {
    items: VecDeque<Item>,
    bytes: usize,
    ctrl: VecDeque<Control>,
}

/// What a connection's reader, writer and the tick share.
pub struct Shared {
    q: Mutex<Q>,
    cv: Condvar,
    /// The queue is not empty (the tick's cheap check).
    ready: AtomicBool,
    /// The tick let go of the connection.
    closed: AtomicBool,
    /// The connection ends at once (shutdown of the socket when the tick lets go), not after its writer flushed.
    pub abort: AtomicBool,
    /// The socket went to the update download thread: no shutdown.
    pub handed_off: AtomicBool,
    /// The reader saw the end of the stream.
    pub eof: AtomicBool,
    pub w_state: AtomicU8,
    /// Bytes handed to the writer and not yet written.
    pub pending: AtomicUsize,
    /// The reader waits for bytes or for the tick (see [`super::Listener::settle`]).
    pub idle: AtomicBool,
    /// Raw bytes the reader has read (counted before they are framed; the reader is `idle` again once they are framed).
    pub read_total: AtomicU64,
    wake: Arc<Wake>,
    threads: Arc<AtomicUsize>,
    /// Buffers the writer gives back (a chunk burst's capacity is reused by the next outbox).
    pool: Mutex<Vec<Vec<u8>>>,
}

impl Shared {
    fn new(wake: Arc<Wake>, threads: Arc<AtomicUsize>) -> Self {
        Self {
            q: Mutex::new(Q { items: VecDeque::new(), bytes: 0, ctrl: VecDeque::new() }),
            cv: Condvar::new(),
            ready: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            abort: AtomicBool::new(false),
            handed_off: AtomicBool::new(false),
            eof: AtomicBool::new(false),
            w_state: AtomicU8::new(W_OK),
            pending: AtomicUsize::new(0),
            idle: AtomicBool::new(false),
            read_total: AtomicU64::new(0),
            wake,
            threads,
            pool: Mutex::new(Vec::new()),
        }
    }

    /// Queues an item; waits while the queue is full (backpressure). False when the connection was let go of.
    fn push(&self, item: Item) -> bool {
        let sz = item.size();
        let mut q = lk(&self.q);
        loop {
            if self.closed.load(Acquire) {
                return false;
            }
            if q.items.len() < QUEUE_MAX_EVENTS && q.bytes < QUEUE_MAX_BYTES {
                break;
            }
            q = self.cv.wait(q).unwrap_or_else(|e| e.into_inner());
        }
        q.bytes += sz;
        q.items.push_back(item);
        self.ready.store(true, Release);
        drop(q);
        self.wake.notify();
        true
    }

    /// A terminal item never waits for room.
    fn push_now(&self, item: Item) {
        let mut q = lk(&self.q);
        q.bytes += item.size();
        q.items.push_back(item);
        self.ready.store(true, Release);
        drop(q);
        self.wake.notify();
    }

    /// The tick takes the next item. A terminal item is only given when `allow_terminal` (rule T1: it is handled at the head of a drain, so
    /// the frames before it are handled in an earlier poll, as if the end of the stream had arrived on its own).
    pub fn pop(&self, allow_terminal: bool) -> Option<Item> {
        if !self.ready.load(Acquire) {
            return None;
        }
        let mut q = lk(&self.q);
        let front = q.items.front()?;
        if !allow_terminal && front.is_terminal() {
            return None;
        }
        let item = q.items.pop_front()?;
        q.bytes = q.bytes.saturating_sub(item.size());
        if q.items.is_empty() {
            self.ready.store(false, Release);
        }
        drop(q);
        self.cv.notify_all();
        Some(item)
    }

    pub fn queued(&self) -> usize {
        lk(&self.q).items.len()
    }

    pub fn send_ctrl(&self, c: Control) {
        lk(&self.q).ctrl.push_back(c);
        self.cv.notify_all();
    }

    fn take_ctrl(&self) -> Vec<Control> {
        lk(&self.q).ctrl.drain(..).collect()
    }

    /// Blocks until the tick sent a control or let go. Empty: let go.
    fn wait_ctrl(&self) -> Vec<Control> {
        let mut q = lk(&self.q);
        loop {
            if self.closed.load(Acquire) {
                return Vec::new();
            }
            if !q.ctrl.is_empty() {
                return q.ctrl.drain(..).collect();
            }
            q = self.cv.wait(q).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn wait_closed(&self) {
        let mut q = lk(&self.q);
        while !self.closed.load(Acquire) {
            q = self.cv.wait(q).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn finish_thread(&self) {
        self.threads.fetch_sub(1, AcqRel);
        self.wake.notify();
    }
}

fn is_timeout(e: &std::io::Error) -> bool {
    matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut)
}

// ---------------------------------------------------------------------------------------------------------------------------- reader

fn reader(mut stream: TcpStream, sh: Arc<Shared>, key: Arc<RsaPrivateKey>, updates: bool) {
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| reader_loop(&mut stream, &sh, &key, updates)));
    if r.is_err() {
        sh.push_now(Item::Ev { ev: Event::Fail("java.lang.RuntimeException: the reader panicked".to_string()), gate: false });
    }
    sh.finish_thread();
}

fn reader_loop(stream: &mut TcpStream, sh: &Shared, key: &RsaPrivateKey, updates: bool) {
    let mut codec = ConnCodec::new(Instant::now());
    let mut buf = vec![0u8; READ_CHUNK];
    let mut stopped = false;
    let mut discarded = 0usize;
    loop {
        if sh.closed.load(Acquire) {
            return;
        }
        for c in sh.take_ctrl() {
            stopped |= matches!(c, Control::Stop);
            codec.resume(c);
        }
        if stopped && discarded >= DISCARD_CAP {
            // (nothing more is read: the writer's close ends the socket)
            sh.idle.store(true, Release);
            sh.wait_closed();
            return;
        }
        let now = Instant::now();
        let to = codec.ping_wait(now).unwrap_or_else(|| READ_TIMEOUT.saturating_sub(now.saturating_duration_since(codec.last_data()))).max(Duration::from_millis(1));
        let _ = stream.set_read_timeout(Some(to));
        sh.idle.store(true, Release);
        let r = stream.read(&mut buf);
        sh.idle.store(false, Release);
        match r {
            Ok(0) => {
                sh.eof.store(true, Release);
                sh.push_now(Item::Eof);
                return;
            }
            Ok(n) => {
                if stopped {
                    discarded += n;
                    sh.read_total.fetch_add(n as u64, AcqRel);
                    continue;
                }
                codec.feed(&buf[..n], Instant::now());
                // (counted before the framing: a gate waits for the tick inside it. `idle` is false from the read's return to the end of the framing)
                sh.read_total.fetch_add(n as u64, AcqRel);
                if !frame_loop(&mut codec, sh, key, updates, &mut stopped) {
                    return;
                }
                // ROBUST-NET: bytes that wait unparsed past the limit are no packet a client sends
                if !stopped && codec.buffered() > MAX_READ_BUFFER {
                    sh.push_now(Item::Ev { ev: Event::Fail("java.io.IOException: receive buffer overflow".to_string()), gate: false });
                    stopped = true;
                    codec.resume(Control::Stop);
                }
            }
            Err(e) if is_timeout(&e) => {
                if stopped {
                    continue;
                }
                // (`socket.setSoTimeout(30000)`)
                if codec.last_data().elapsed() >= READ_TIMEOUT {
                    sh.eof.store(true, Release);
                    sh.push_now(Item::Timeout);
                    return;
                }
                // (a ping that stopped in the middle is given up after 1.5 s)
                if !frame_loop(&mut codec, sh, key, updates, &mut stopped) {
                    return;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => {
                sh.eof.store(true, Release);
                sh.push_now(Item::Io(e.to_string()));
                return;
            }
        }
    }
}

/// Frames what the codec holds and queues it; at a gate waits for the tick. False: the reader ends (let go of, or the socket went to the updater).
fn frame_loop(codec: &mut ConnCodec, sh: &Shared, key: &RsaPrivateKey, updates: bool, stopped: &mut bool) -> bool {
    loop {
        let Some(ev) = codec.next(Instant::now(), key, updates) else { return true };
        let gate = codec.is_gated();
        let terminal = matches!(ev, Event::Fail(_));
        let updater = matches!(ev, Event::ToUpdater(_));
        if !sh.push(Item::Ev { ev, gate }) {
            return false;
        }
        if updater {
            return false;
        }
        if terminal {
            *stopped = true;
            return true;
        }
        if gate {
            sh.idle.store(true, Release);
            while codec.is_gated() && !*stopped {
                let cs = sh.wait_ctrl();
                if cs.is_empty() {
                    return false;
                }
                for c in cs {
                    *stopped |= matches!(c, Control::Stop);
                    codec.resume(c);
                }
            }
            sh.idle.store(false, Release);
        }
        if *stopped {
            return true;
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------- writer

/// What the tick hands the writer.
pub enum OutMsg {
    /// Whole plain packets (the writer encrypts them once the stream is).
    Bytes(Vec<u8>),
    /// Everything after the bytes handed so far is encrypted (the key reply's clear answer is the last plain packet).
    EncryptFrom([u8; 16]),
    /// Write what is queued, then wait for the client to go (2 s) and close; 5 s at the most.
    Close,
}

fn writer(mut stream: TcpStream, rx: Receiver<OutMsg>, sh: Arc<Shared>) {
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    let state = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| writer_loop(&mut stream, &rx, &sh)));
    let end = state.unwrap_or(W_ERROR);
    if end != W_OK {
        sh.w_state.store(end, Release);
    }
    if !sh.handed_off.load(Acquire) {
        let _ = stream.shutdown(Shutdown::Both);
    }
    sh.writer_done();
}

impl Shared {
    fn writer_done(&self) {
        self.finish_thread();
    }
}

/// Runs the writer until the connection's end; the returned state is what the tick is told (W_OK: the tick let go and nothing is to be reported).
fn writer_loop(stream: &mut TcpStream, rx: &Receiver<OutMsg>, sh: &Shared) -> u8 {
    let mut enc: Option<Cfb8> = None;
    let mut wbuf: Vec<u8> = Vec::new();
    let mut closing: Option<Instant> = None;
    let mut drained_at: Option<Instant> = None;
    let mut disconnected: Option<Instant> = None;
    let mut stall: Option<Instant> = None;
    loop {
        if sh.abort.load(Acquire) {
            return W_OK;
        }
        let handle = |m: OutMsg, enc: &mut Option<Cfb8>, wbuf: &mut Vec<u8>, closing: &mut Option<Instant>| match m {
            OutMsg::Bytes(mut v) => {
                if let Some(e) = enc {
                    e.encrypt(&mut v);
                }
                wbuf.extend_from_slice(&v);
                v.clear();
                if v.capacity() >= 4096 {
                    let mut pool = lk(&sh.pool);
                    if pool.len() < 2 {
                        pool.push(v);
                    }
                }
            }
            OutMsg::EncryptFrom(secret) => *enc = Some(Cfb8::new(&secret)),
            OutMsg::Close => {
                closing.get_or_insert_with(Instant::now);
            }
        };
        // wait for work: nothing to write means block on the channel (a closing connection polls for the client's end)
        if wbuf.is_empty() && disconnected.is_none() {
            let got = if closing.is_some() { rx.recv_timeout(Duration::from_millis(10)) } else { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) };
            match got {
                Ok(m) => handle(m, &mut enc, &mut wbuf, &mut closing),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => disconnected = Some(Instant::now()),
            }
        }
        // (at most a slice of the backlog per pass: the encryption of a backlog that the tick keeps adding to would otherwise never end, and the pass
        // with its overflow check never come)
        while wbuf.len() < DRAIN_SLICE {
            match rx.try_recv() {
                Ok(m) => handle(m, &mut enc, &mut wbuf, &mut closing),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    disconnected.get_or_insert_with(Instant::now);
                    break;
                }
            }
        }
        let mut written = 0;
        while written < wbuf.len() {
            match stream.write(&wbuf[written..]) {
                Ok(0) => break,
                Ok(n) => written += n,
                Err(e) if is_timeout(&e) => break,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => return W_ERROR,
            }
        }
        if written > 0 {
            wbuf.drain(..written);
            sh.pending.fetch_sub(written, AcqRel);
        }
        let now = Instant::now();
        // a client that reads nothing of what it was sent is let go after [`WRITE_STALL`]
        if write_stalled(&mut stall, now, wbuf.is_empty(), written, WRITE_STALL) {
            return W_STALLED;
        }
        // `RemoteConnection.send`: a queue past 2 MB is "disconnect.overflow", measured after the socket was written to
        if closing.is_none() && sh.pending.load(Acquire) > MAX_PENDING_SEND {
            return W_OVERFLOW;
        }
        if let Some(since) = closing {
            if wbuf.is_empty() {
                let d = *drained_at.get_or_insert(now);
                if sh.eof.load(Acquire) || now.duration_since(d) >= LINGER {
                    return W_DONE;
                }
            }
            if now.duration_since(since) >= CLOSE_DEADLINE {
                return W_DONE;
            }
        }
        if let Some(t) = disconnected {
            // the tick let go: what was queued is written for a moment, then the socket closes
            if wbuf.is_empty() || now.duration_since(t) >= DROP_FLUSH {
                return W_OK;
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------- accept

struct IpState {
    pending: usize,
    last: Instant,
}

/// What the accept thread and the tick share about connections that are not done with their login.
pub struct AcceptShared {
    queue: Mutex<Vec<(TcpStream, SocketAddr, bool)>>,
    stop: AtomicBool,
    pending: AtomicUsize,
    ips: Mutex<HashMap<IpAddr, IpState>>,
    pub throttle_ms: AtomicU64,
    pub limit_loopback: AtomicBool,
    pub max_pending: AtomicUsize,
    pub max_pending_per_ip: AtomicUsize,
}

impl AcceptShared {
    /// The tick: a connection is no longer pending (logged in, or gone).
    pub fn release(&self, ip: IpAddr) {
        self.pending.fetch_sub(1, AcqRel);
        if let Some(st) = lk(&self.ips).get_mut(&ip) {
            st.pending = st.pending.saturating_sub(1);
        }
    }

    /// The connections accepted since the last call, with whether each is counted in the pending logins.
    pub fn take_new(&self) -> Vec<(TcpStream, SocketAddr, bool)> {
        std::mem::take(&mut *lk(&self.queue))
    }

    pub fn is_empty(&self) -> bool {
        lk(&self.queue).is_empty()
    }
}

/// The listener's threaded half.
pub struct ThListener {
    pub acc: Arc<AcceptShared>,
    pub wake: Arc<Wake>,
    pub threads: Arc<AtomicUsize>,
    handle: Option<std::thread::JoinHandle<()>>,
    local: SocketAddr,
}

impl ThListener {
    /// `listener` must be blocking.
    pub fn start(listener: &TcpListener) -> std::io::Result<Self> {
        let local = listener.local_addr()?;
        let acc = Arc::new(AcceptShared {
            queue: Mutex::new(Vec::new()),
            stop: AtomicBool::new(false),
            pending: AtomicUsize::new(0),
            ips: Mutex::new(HashMap::new()),
            throttle_ms: AtomicU64::new(0),
            limit_loopback: AtomicBool::new(false),
            max_pending: AtomicUsize::new(MAX_PENDING_LOGINS),
            max_pending_per_ip: AtomicUsize::new(MAX_PENDING_PER_IP),
        });
        let wake = Arc::new(Wake::default());
        let (a, w, l) = (acc.clone(), wake.clone(), listener.try_clone()?);
        let handle = std::thread::Builder::new().name("accept".to_string()).stack_size(STACK).spawn(move || accept_loop(l, a, w))?;
        Ok(Self { acc, wake, threads: Arc::new(AtomicUsize::new(0)), handle: Some(handle), local })
    }

    pub fn live_threads(&self) -> usize {
        self.threads.load(Acquire)
    }

    /// Ends the accept thread (a self-connect wakes it from `accept`).
    pub fn stop(&mut self) {
        self.acc.stop.store(true, Release);
        let Some(h) = self.handle.take() else { return };
        let target = if self.local.ip().is_unspecified() { SocketAddr::from(([127, 0, 0, 1], self.local.port())) } else { self.local };
        if TcpStream::connect_timeout(&target, Duration::from_millis(500)).is_ok() {
            let _ = h.join();
        }
    }
}

fn accept_loop(listener: TcpListener, acc: Arc<AcceptShared>, wake: Arc<Wake>) {
    loop {
        match listener.accept() {
            Ok((mut s, a)) => {
                if acc.stop.load(Acquire) {
                    return;
                }
                let ip = a.ip();
                let exempt = ip.is_loopback() && !acc.limit_loopback.load(Acquire);
                if !exempt {
                    let now = Instant::now();
                    let throttle = Duration::from_millis(acc.throttle_ms.load(Acquire));
                    let mut ips = lk(&acc.ips);
                    ips.retain(|_, st| st.pending > 0 || now.duration_since(st.last) < throttle);
                    let refuse = if !throttle.is_zero() && ips.get(&ip).is_some_and(|st| now.duration_since(st.last) < throttle) {
                        Some("Connection throttled! Please wait before reconnecting.")
                    } else if ips.get(&ip).map_or(0, |st| st.pending) >= acc.max_pending_per_ip.load(Acquire) || acc.pending.load(Acquire) >= acc.max_pending.load(Acquire) {
                        Some("Too many connections")
                    } else {
                        None
                    };
                    if let Some(why) = refuse {
                        drop(ips);
                        eprintln!("{a} refused: {why}");
                        let _ = s.set_write_timeout(Some(Duration::from_millis(100)));
                        let _ = s.write(&frame(&Disconnect { reason: JString::from(why) }));
                        continue;
                    }
                    let st = ips.entry(ip).or_insert(IpState { pending: 0, last: now });
                    st.pending += 1;
                    st.last = now;
                    acc.pending.fetch_add(1, AcqRel);
                }
                let _ = s.set_nonblocking(false);
                let _ = s.set_nodelay(true);
                lk(&acc.queue).push((s, a, !exempt));
                wake.notify();
            }
            Err(_) => {
                if acc.stop.load(Acquire) {
                    return;
                }
                // (descriptors exhausted or a reset before the accept: do not spin)
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------- the tick's handle

/// The tick's half of a threaded connection.
pub struct ThConn {
    pub sh: Arc<Shared>,
    tx: Option<Sender<OutMsg>>,
    ctl: TcpStream,
    /// The address this connection is counted pending under (None: not counted, or already released).
    pending_ip: Option<IpAddr>,
    acc: Arc<AcceptShared>,
    pub close_sent: bool,
    /// The last [`ThConn::ctrl`] answered a gate.
    pub gate_answered: bool,
}

/// Starts the reader and the writer of an accepted connection. `counted`: the connection is counted in the accept thread's pending logins.
pub fn spawn_conn(stream: &TcpStream, addr: &str, th: &ThListener, key: Arc<RsaPrivateKey>, updates: bool, counted: Option<IpAddr>) -> std::io::Result<ThConn> {
    let sh = Arc::new(Shared::new(th.wake.clone(), th.threads.clone()));
    let (tx, rx) = channel();
    let (rs, ws, ctl) = (stream.try_clone()?, stream.try_clone()?, stream.try_clone()?);
    let (s1, s2) = (sh.clone(), sh.clone());
    th.threads.fetch_add(2, AcqRel);
    let r = std::thread::Builder::new().name(format!("{addr} read")).stack_size(STACK).spawn(move || reader(rs, s1, key, updates));
    if let Err(e) = r {
        th.threads.fetch_sub(2, AcqRel);
        return Err(e);
    }
    let w = std::thread::Builder::new().name(format!("{addr} write")).stack_size(STACK).spawn(move || writer(ws, rx, s2));
    if let Err(e) = w {
        // (the reader ends when the connection is let go of)
        th.threads.fetch_sub(1, AcqRel);
        sh.closed.store(true, Release);
        sh.cv.notify_all();
        let _ = ctl.shutdown(Shutdown::Both);
        return Err(e);
    }
    Ok(ThConn { sh, tx: Some(tx), ctl, pending_ip: counted, acc: th.acc.clone(), close_sent: false, gate_answered: false })
}

impl ThConn {
    /// Plain bytes for the writer (login-phase packets, the departed player's last packets).
    pub fn out(&self, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        self.sh.pending.fetch_add(bytes.len(), AcqRel);
        if let Some(tx) = &self.tx {
            let _ = tx.send(OutMsg::Bytes(bytes));
        }
    }

    /// `outbox` is handed over whole; it gets an empty buffer back (a recycled one when the writer has one).
    pub fn hand(&self, outbox: &mut Vec<u8>) {
        let mut next = lk(&self.sh.pool).pop().unwrap_or_default();
        next.clear();
        std::mem::swap(outbox, &mut next);
        self.out(next);
    }

    pub fn encrypt_from(&self, secret: [u8; 16]) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(OutMsg::EncryptFrom(secret));
        }
    }

    pub fn close(&mut self) {
        if !self.close_sent {
            self.close_sent = true;
            self.sh.send_ctrl(Control::Stop);
            if let Some(tx) = &self.tx {
                let _ = tx.send(OutMsg::Close);
            }
        }
    }

    pub fn ctrl(&mut self, c: Control) {
        self.gate_answered |= matches!(c, Control::Resume { .. } | Control::Stop);
        self.sh.send_ctrl(c);
    }

    /// The connection is no longer a pending login.
    pub fn release_pending(&mut self) {
        if let Some(ip) = self.pending_ip.take() {
            self.acc.release(ip);
        }
    }

    pub fn writer_finished(&self) -> bool {
        self.sh.w_state.load(Acquire) == W_DONE
    }
}

impl Drop for ThConn {
    fn drop(&mut self) {
        self.release_pending();
        self.sh.closed.store(true, Release);
        // (the sender goes: the writer flushes what is queued for a moment and closes the socket)
        self.tx = None;
        if self.sh.abort.load(Acquire) && !self.sh.handed_off.load(Acquire) {
            let _ = self.ctl.shutdown(Shutdown::Both);
        }
        lk(&self.sh.q).items.clear();
        self.sh.cv.notify_all();
    }
}
