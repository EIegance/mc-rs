//! NIO-2: the threaded transport (`docs/decisions/pending/net-io-off-tick.md` section 2.1). Socket accept, reads, AES/CFB8, packet framing and the
//! RSA of the key reply, and the encryption and writes of what the players are sent, run on I/O threads; the tick (`Listener::poll_at`) only drains
//! the events the codec made, in the order and at the tick boundaries the inline transport has.
//!
//! Per listener one accept thread; per connection a reader (the [`ConnCodec`], a bounded queue of [`Item`]s, a mailbox of [`Control`]s for the
//! gates) and a writer (plain packets in, encrypted and written out; the 2 MB queue rule, the stall, the close linger).

use super::codec::{ConnCodec, Control, Event};
use super::{frame, CLOSE_DEADLINE, DEFAULT_MAX_PENDING_LOGINS, DEFAULT_MAX_PENDING_PER_ADDR, MAX_PENDING_SEND, MAX_READ_BUFFER, WRITE_STALL};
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
const READ_TIMEOUT: Duration = Duration::from_secs(30);
/// A send call that blocks this long means the socket buffer is full (the client does not keep up): with more than [`MAX_PENDING_SEND`] queued
/// that is "disconnect.overflow" (what the 20 ms send timeout of the first NIO-2 writer measured; there is no send timeout any more, see [`write_pass`]).
pub const WRITE_BLOCKED: Duration = Duration::from_millis(20);
/// The writer sends at most this much in one call, so the time inside one call is a fair measure of "the client reads nothing" ([`Shared::writing_for`]).
pub const WRITE_PIECE: usize = 16 * 1024;
/// After a close the writer waits this long for the client to go (what the original's `close()` does: the socket is closed 2 s later).
const LINGER: Duration = Duration::from_secs(2);
/// What a dropped connection's writer still tries to write.
const DROP_FLUSH: Duration = Duration::from_secs(2);
/// I/O thread stack: a packet parse on a reader (gzip + NBT to depth 64, the RSA of the key reply) must not overflow it (a stack overflow aborts the
/// process); only touched pages are committed.
const STACK: usize = 512 * 1024;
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
    /// The writer thread has ended (its socket is shut down).
    pub wr_done: AtomicBool,
    /// Bytes handed to the writer and not yet written.
    pub pending: AtomicUsize,
    /// The reader waits for bytes or for the tick (see [`super::Listener::settle`]).
    pub idle: AtomicBool,
    /// Raw bytes the reader has read (counted before they are framed; the reader is `idle` again once they are framed).
    pub read_total: AtomicU64,
    wake: Arc<Wake>,
    threads: Arc<AtomicUsize>,
    /// This connection's threads that have not ended (the reader and the writer).
    pub alive: AtomicUsize,
    epoch: Instant,
    /// Milliseconds since `epoch` plus one at which the writer entered its current send call (0: it is not inside one). The tick reads it: a call that
    /// does not return for [`Shared::stall`] is a client that reads nothing, one past [`WRITE_BLOCKED`] with a full queue is "disconnect.overflow".
    wr_since: AtomicU64,
    /// Windows: when the reader (which has no socket timeout there) must be woken by the tick (milliseconds since `epoch` plus one; 0: none).
    rd_deadline: AtomicU64,
    /// [`WRITE_STALL`] of this connection (a test shortens it).
    pub stall: Duration,
    /// Buffers the writer gives back (a chunk burst's capacity is reused by the next outbox).
    pool: Mutex<Vec<Vec<u8>>>,
}

impl Shared {
    fn new(wake: Arc<Wake>, threads: Arc<AtomicUsize>, stall: Duration) -> Self {
        Self {
            q: Mutex::new(Q { items: VecDeque::new(), bytes: 0, ctrl: VecDeque::new() }),
            cv: Condvar::new(),
            ready: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            abort: AtomicBool::new(false),
            handed_off: AtomicBool::new(false),
            eof: AtomicBool::new(false),
            w_state: AtomicU8::new(W_OK),
            wr_done: AtomicBool::new(false),
            pending: AtomicUsize::new(0),
            idle: AtomicBool::new(false),
            read_total: AtomicU64::new(0),
            wake,
            threads,
            alive: AtomicUsize::new(2),
            epoch: Instant::now(),
            wr_since: AtomicU64::new(0),
            rd_deadline: AtomicU64::new(0),
            stall,
            pool: Mutex::new(Vec::new()),
        }
    }

    fn now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64 + 1
    }

    /// How long the writer has been inside its current send call (None: not inside one).
    pub fn writing_for(&self) -> Option<Duration> {
        match self.wr_since.load(Acquire) {
            0 => None,
            t => Some(Duration::from_millis(self.now_ms().saturating_sub(t))),
        }
    }

    fn set_reader_deadline(&self, after: Duration) {
        self.rd_deadline.store(self.now_ms() + after.as_millis() as u64, Release);
    }

    /// Whether the tick must wake the reader now (Windows readers block without a timeout; the tick enforces the 30 s idle rule and the 1.5 s ping rule).
    pub fn reader_wake_due(&self) -> bool {
        reader_wake_due(self.rd_deadline.load(Acquire), self.now_ms())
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
        self.alive.fetch_sub(1, AcqRel);
        self.threads.fetch_sub(1, AcqRel);
        self.wake.notify();
    }
}

/// A read that ended without data and without an end of the stream: a timeout, or (Windows) the tick's wake of a reader that has no timeout.
fn is_timeout(e: &std::io::Error) -> bool {
    is_timeout_code(e.kind(), e.raw_os_error(), cfg!(windows))
}

/// The classification behind `is_timeout`, pure so both platforms' rules are tested everywhere. `windows`: the raw codes of a `cancel_io` wake-up count
/// as timeouts too, WSAEINTR (10004) and ERROR_OPERATION_ABORTED (995). std does not map WSAEINTR to `Interrupted` (it is `Uncategorized`).
fn is_timeout_code(kind: std::io::ErrorKind, raw: Option<i32>, windows: bool) -> bool {
    matches!(kind, std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted)
        || (windows && matches!(raw, Some(10004 | 995)))
}

/// The deadline the reader published has passed (0: none published).
pub fn reader_wake_due(deadline: u64, now: u64) -> bool {
    deadline != 0 && now >= deadline
}

/// Wakes a thread blocked in a read or write on `s` (the socket's other handles) without ending the connection: Windows only (`CancelIoEx`; the blocked
/// call fails with WSAEINTR (10004), which `is_timeout` counts as a timeout, and the socket stays usable). Windows ignores `shutdown` for a blocked `recv`, which is why this exists;
/// elsewhere a read has its own timeout and `shutdown` wakes everything.
pub fn cancel_io(s: &TcpStream) {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawSocket;
        #[link(name = "kernel32")]
        extern "system" {
            fn CancelIoEx(handle: *mut core::ffi::c_void, overlapped: *mut core::ffi::c_void) -> i32;
        }
        // SAFETY: the handle is a live socket of this process (the caller holds `s`); a null OVERLAPPED cancels every pending request on it.
        unsafe {
            CancelIoEx(s.as_raw_socket() as *mut core::ffi::c_void, std::ptr::null_mut());
        }
    }
    #[cfg(not(windows))]
    let _ = s;
}

/// The end of a connection from the tick's side: the socket is shut down and anything blocked on it is woken.
pub fn wake_io(s: &TcpStream) {
    let _ = s.shutdown(Shutdown::Both);
    cancel_io(s);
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
        // (Windows: a receive timeout leaves the socket in an indeterminate state, so the reader blocks without one and the tick wakes it at the deadline
        // it publishes: `Shared::reader_wake_due`, `cancel_io`)
        #[cfg(not(windows))]
        let _ = stream.set_read_timeout(Some(to));
        sh.set_reader_deadline(to);
        sh.idle.store(true, Release);
        let r = stream.read(&mut buf);
        sh.idle.store(false, Release);
        sh.rd_deadline.store(0, Release);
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
    // (no send timeout: on Windows a send that times out may already have put part of the buffer on the wire without saying how much, and sending the
    // rest again would repeat bytes inside the encrypted stream. The writer blocks in `write`; the tick watches how long it has been inside one call.)
    let state = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| writer_loop(&mut stream, &rx, &sh)));
    let end = state.unwrap_or(W_ERROR);
    if end != W_OK {
        sh.w_state.store(end, Release);
    }
    if !sh.handed_off.load(Acquire) {
        let _ = stream.shutdown(Shutdown::Both);
    }
    sh.wr_done.store(true, Release);
    sh.finish_thread();
}

/// Sends `wbuf` in pieces of at most [`WRITE_PIECE`], each with one blocking `write`, and removes what was sent. Returns the bytes sent, or the state the
/// writer ends in: `W_OK` when `give_up` says the connection is let go of, `W_OVERFLOW` when a call that blocked [`WRITE_BLOCKED`] left more than
/// [`MAX_PENDING_SEND`] queued (`check_overflow`), `W_ERROR` for any socket error.
///
/// Every error is final, including a timeout or "would block": a send that failed that way may have sent part of the buffer already (Windows documents the
/// socket state as indeterminate), so the same bytes are never sent again. (`Interrupted`, a call that did nothing, is retried.)
pub fn write_pass<W: Write>(w: &mut W, wbuf: &mut Vec<u8>, sh: &Shared, check_overflow: bool, give_up: &mut dyn FnMut() -> bool) -> Result<usize, u8> {
    let mut written = 0;
    let mut result = Ok(());
    while written < wbuf.len() {
        if give_up() {
            result = Err(W_OK);
            break;
        }
        let end = (written + WRITE_PIECE).min(wbuf.len());
        let began = Instant::now();
        sh.wr_since.store(sh.now_ms(), Release);
        let r = w.write(&wbuf[written..end]);
        sh.wr_since.store(0, Release);
        match r {
            Ok(0) => {
                result = Err(W_ERROR);
                break;
            }
            Ok(n) => {
                written += n;
                sh.pending.fetch_sub(n, AcqRel);
                if check_overflow && began.elapsed() >= WRITE_BLOCKED && sh.pending.load(Acquire) > MAX_PENDING_SEND {
                    result = Err(W_OVERFLOW);
                    break;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => {
                result = Err(W_ERROR);
                break;
            }
        }
    }
    wbuf.drain(..written);
    result.map(|_| written)
}

/// Runs the writer until the connection's end; the returned state is what the tick is told (W_OK: the tick let go and nothing is to be reported).
/// What a client that reads nothing costs is decided by the tick (`Listener::th_flush`: [`Shared::writing_for`]), which shuts the socket down.
pub fn writer_loop<W: Write>(stream: &mut W, rx: &Receiver<OutMsg>, sh: &Shared) -> u8 {
    let mut enc: Option<Cfb8> = None;
    let mut wbuf: Vec<u8> = Vec::new();
    let mut closing: Option<Instant> = None;
    let mut drained_at: Option<Instant> = None;
    let mut disconnected: Option<Instant> = None;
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
        let flush_over = |disconnected: &Option<Instant>| disconnected.is_some_and(|t| t.elapsed() >= DROP_FLUSH);
        let overflow_check = closing.is_none();
        let mut give_up = || sh.abort.load(Acquire) || flush_over(&disconnected);
        match write_pass(stream, &mut wbuf, sh, overflow_check, &mut give_up) {
            Ok(_) => {}
            Err(end) => return end,
        }
        let now = Instant::now();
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

/// The address a pending-login cap and the reconnect throttle count under: an IPv4 address itself, an IPv6 address by its /64 (one subscriber or one
/// host holds a whole /64, so counting each /128 would let a single machine open as many connections as it likes), an IPv4-mapped IPv6 address as its IPv4.
pub fn addr_key(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(_) => ip,
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => {
                let mut o = v6.octets();
                o[8..].fill(0);
                IpAddr::V6(o.into())
            }
        },
    }
}

/// A connection the tick let go of whose threads may still be inside a socket call: the sweeper shuts the socket down (and wakes them) at `kill_at`, or
/// at once when the writer has ended (only a reader is left).
struct Dying {
    ctl: TcpStream,
    sh: Arc<Shared>,
    kill_at: Instant,
}

/// What the accept thread and the tick share about connections that are not done with their login.
pub struct AcceptShared {
    queue: Mutex<Vec<(TcpStream, SocketAddr, bool)>>,
    stop: AtomicBool,
    pending: AtomicUsize,
    ips: Mutex<HashMap<IpAddr, IpState>>,
    pub throttle_ms: AtomicU64,
    pub limit_loopback: AtomicBool,
    /// `server-hardening`: loopback connections count for the total pending-login cap (a tunnel or proxy agent makes every player a loopback one).
    pub cap_loopback: AtomicBool,
    pub max_pending: AtomicUsize,
    pub max_pending_per_ip: AtomicUsize,
    /// [`WRITE_STALL`] for the connections made from now on (a test shortens it).
    pub stall_ms: AtomicU64,
    dying: Mutex<Vec<Dying>>,
    dying_cv: Condvar,
    /// How many times the accept loop panicked and restarted.
    pub panics: AtomicUsize,
    /// Test hook: the accept loop panics at its next turn.
    pub fail_next: AtomicBool,
}

impl AcceptShared {
    /// The tick: a connection is no longer pending (logged in, or gone).
    pub fn release(&self, ip: IpAddr) {
        self.pending.fetch_sub(1, AcqRel);
        if let Some(st) = lk(&self.ips).get_mut(&addr_key(ip)) {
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

    /// One pass over the connections the tick let go of: those whose threads ended are forgotten, the others are woken when their time is up.
    fn sweep(&self) -> usize {
        let mut d = lk(&self.dying);
        let now = Instant::now();
        d.retain(|e| {
            if e.sh.alive.load(Acquire) == 0 {
                return false;
            }
            if now >= e.kill_at || e.sh.wr_done.load(Acquire) {
                wake_io(&e.ctl);
            }
            true
        });
        d.len()
    }

    /// The connections the tick let go of that still have a thread.
    pub fn dying_count(&self) -> usize {
        lk(&self.dying).len()
    }
}

/// The sweeper: sleeps while nothing is dying, else checks every 25 ms. It ends once the listener is stopped, nothing is dying and no connection thread is
/// left; a connection dropped later finds its threads gone (`ThConn::drop` checks under the same lock) or is pushed while the sweeper still runs.
fn sweeper(acc: Arc<AcceptShared>, live: Arc<AtomicUsize>) {
    loop {
        let left = acc.sweep();
        let g = lk(&acc.dying);
        if acc.stop.load(Acquire) && g.is_empty() && live.load(Acquire) == 0 {
            return;
        }
        let wait = if left == 0 { Duration::from_millis(500) } else { Duration::from_millis(25) };
        let _ = acc.dying_cv.wait_timeout(g, wait);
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
            cap_loopback: AtomicBool::new(false),
            max_pending: AtomicUsize::new(DEFAULT_MAX_PENDING_LOGINS),
            max_pending_per_ip: AtomicUsize::new(DEFAULT_MAX_PENDING_PER_ADDR),
            stall_ms: AtomicU64::new(WRITE_STALL.as_millis() as u64),
            dying: Mutex::new(Vec::new()),
            dying_cv: Condvar::new(),
            panics: AtomicUsize::new(0),
            fail_next: AtomicBool::new(false),
        });
        let wake = Arc::new(Wake::default());
        let (a, w, l) = (acc.clone(), wake.clone(), listener.try_clone()?);
        let handle = std::thread::Builder::new().name("accept".to_string()).stack_size(STACK).spawn(move || accept_thread(l, a, w))?;
        let threads = Arc::new(AtomicUsize::new(0));
        let (a2, t2) = (acc.clone(), threads.clone());
        std::thread::Builder::new().name("net sweep".to_string()).stack_size(STACK).spawn(move || sweeper(a2, t2))?;
        Ok(Self { acc, wake, threads, handle: Some(handle), local })
    }

    pub fn live_threads(&self) -> usize {
        self.threads.load(Acquire)
    }

    /// Ends the accept thread (a self-connect wakes it from `accept`).
    pub fn stop(&mut self) {
        self.acc.stop.store(true, Release);
        let Some(h) = self.handle.take() else { return };
        for target in stop_targets(self.local) {
            if TcpStream::connect_timeout(&target, Duration::from_millis(500)).is_ok() {
                let _ = h.join();
                break;
            }
        }
        self.acc.dying_cv.notify_all();
    }
}

/// The addresses that reach the listener from this machine, for the self-connect that wakes the accept thread: the bound address itself, or loopback
/// of its family for a wildcard bind (an IPv6-only `::` bind, the Windows default, is not reached from 127.0.0.1), then the other family.
pub fn stop_targets(local: SocketAddr) -> Vec<SocketAddr> {
    let port = local.port();
    if !local.ip().is_unspecified() {
        return vec![local];
    }
    let (v4, v6) = (SocketAddr::from(([127, 0, 0, 1], port)), SocketAddr::from((std::net::Ipv6Addr::LOCALHOST, port)));
    if local.is_ipv6() {
        vec![v6, v4]
    } else {
        vec![v4, v6]
    }
}

/// The accept thread: a panic in the loop is logged and the loop restarts (an accept thread that just ended would silently stop all new connections).
fn accept_thread(listener: TcpListener, acc: Arc<AcceptShared>, wake: Arc<Wake>) {
    loop {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| accept_loop(&listener, &acc, &wake)));
        match r {
            Ok(()) => return,
            Err(_) => {
                eprintln!("the accept thread panicked; accepting again");
                if acc.stop.load(Acquire) {
                    return;
                }
                acc.panics.fetch_add(1, AcqRel);
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

fn accept_loop(listener: &TcpListener, acc: &AcceptShared, wake: &Wake) {
    loop {
        match listener.accept() {
            Ok((mut s, a)) => {
                if acc.stop.load(Acquire) {
                    return;
                }
                if acc.fail_next.swap(false, AcqRel) {
                    panic!("accept thread test panic");
                }
                let ip = addr_key(a.ip());
                let exempt = ip.is_loopback() && !acc.limit_loopback.load(Acquire);
                // (an exempt address under `cap_loopback`: no throttle and no per-address cap, but its logins in progress count in the total)
                let cap_lo = exempt && acc.cap_loopback.load(Acquire);
                if !exempt || cap_lo {
                    let now = Instant::now();
                    let throttle = if cap_lo { Duration::ZERO } else { Duration::from_millis(acc.throttle_ms.load(Acquire)) };
                    let mut ips = lk(&acc.ips);
                    ips.retain(|_, st| st.pending > 0 || now.duration_since(st.last) < throttle);
                    // (0: no cap)
                    let (per_ip, total) = (if cap_lo { 0 } else { acc.max_pending_per_ip.load(Acquire) }, acc.max_pending.load(Acquire));
                    let refuse = if !throttle.is_zero() && ips.get(&ip).is_some_and(|st| now.duration_since(st.last) < throttle) {
                        Some("Connection throttled! Please wait before reconnecting.")
                    } else if (per_ip > 0 && ips.get(&ip).map_or(0, |st| st.pending) >= per_ip) || (total > 0 && acc.pending.load(Acquire) >= total) {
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
                lk(&acc.queue).push((s, a, !exempt || cap_lo));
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
    let sh = Arc::new(Shared::new(th.wake.clone(), th.threads.clone(), Duration::from_millis(th.acc.stall_ms.load(Acquire))));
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
        wake_io(&ctl);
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

    /// Windows: wakes the reader if the deadline it published has passed (no-op elsewhere, where the read has a timeout).
    pub fn wake_reader_if_due(&self) {
        #[cfg(windows)]
        if self.sh.reader_wake_due() {
            cancel_io(&self.ctl);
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
        let aborted = self.sh.abort.load(Acquire);
        if !self.sh.handed_off.load(Acquire) {
            if aborted {
                wake_io(&self.ctl);
            }
            // (a thread may still be blocked in a socket call: the sweeper shuts the socket down when the flush time is up, or when only the reader is left)
            if let Ok(ctl) = self.ctl.try_clone() {
                let kill_at = Instant::now() + if aborted { Duration::ZERO } else { DROP_FLUSH + Duration::from_millis(500) };
                // (under the sweeper's lock: a connection whose threads are gone has nothing to wake, and the sweeper ends only with nothing dying)
                let mut d = lk(&self.acc.dying);
                if self.sh.alive.load(Acquire) != 0 {
                    d.push(Dying { ctl, sh: self.sh.clone(), kill_at });
                    self.acc.dying_cv.notify_all();
                }
            }
        }
        lk(&self.sh.q).items.clear();
        self.sh.cv.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    fn shared() -> Arc<Shared> {
        Arc::new(Shared::new(Arc::new(Wake::default()), Arc::new(AtomicUsize::new(0)), WRITE_STALL))
    }

    /// A socket as the Windows documentation describes one after a send timeout: the call fails, and part of the buffer went out anyway (without a count).
    struct TimingOutSocket {
        /// What reached the "wire", in order.
        wire: Vec<u8>,
        calls: usize,
        /// The call (1-based) that times out after sending `leak` bytes more than it reports.
        fail_on: usize,
        leak: usize,
        after_failure: usize,
    }

    impl Write for TimingOutSocket {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.calls += 1;
            if self.calls > self.fail_on {
                self.after_failure += 1;
            }
            if self.calls == self.fail_on {
                let n = self.leak.min(buf.len());
                self.wire.extend_from_slice(&buf[..n]);
                return Err(std::io::Error::from(std::io::ErrorKind::TimedOut));
            }
            self.wire.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// The first writer retried from the last byte it counted after a timed-out send: with the partial send above that repeats bytes and the encrypted
    /// stream is garbage to the client. The writer now ends the connection on the first such error and never sends the buffer again.
    #[test]
    fn a_send_that_timed_out_after_a_partial_send_is_never_repeated() {
        let sh = shared();
        let payload: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
        sh.pending.fetch_add(payload.len(), AcqRel);
        let (tx, rx) = channel();
        tx.send(OutMsg::Bytes(payload.clone())).unwrap();
        let mut sock = TimingOutSocket { wire: Vec::new(), calls: 0, fail_on: 3, leak: 5_000, after_failure: 0 };
        let end = writer_loop(&mut sock, &rx, &sh);
        assert_eq!(end, W_ERROR, "the connection ends");
        assert_eq!(sock.after_failure, 0, "nothing is sent after the failed call");
        // what reached the wire is a prefix of the stream: no byte twice, none out of place
        assert!(sock.wire.len() <= payload.len());
        assert_eq!(sock.wire[..], payload[..sock.wire.len()], "a clean prefix");
        // (the same socket under the old loop: the retry would have written payload[2 * WRITE_PIECE..] again after the 5 000 leaked bytes of it)
        drop(tx);
    }

    /// A writer that is blocked in a send call is visible to the tick (`writing_for`), and the tick's shutdown ends it.
    #[test]
    fn a_blocked_send_is_visible_to_the_tick_and_ends_when_the_connection_is_aborted() {
        struct Blocked(Arc<Shared>);
        impl Write for Blocked {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                while !self.0.abort.load(Acquire) {
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(std::io::Error::from(std::io::ErrorKind::Interrupted))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let sh = shared();
        sh.pending.fetch_add(10, AcqRel);
        let (tx, rx) = channel();
        tx.send(OutMsg::Bytes(vec![7; 10])).unwrap();
        let s2 = sh.clone();
        let h = std::thread::spawn(move || writer_loop(&mut Blocked(s2.clone()), &rx, &s2));
        let started = Instant::now();
        while sh.writing_for().is_none_or(|d| d < Duration::from_millis(120)) {
            assert!(started.elapsed() < Duration::from_secs(5), "the tick never saw the blocked send");
            std::thread::sleep(Duration::from_millis(5));
        }
        sh.abort.store(true, Release);
        assert_eq!(h.join().unwrap(), W_OK, "an aborted writer reports nothing");
        assert!(sh.writing_for().is_none());
        drop(tx);
    }

    /// The pieces: a buffer larger than one piece is sent in several calls, each at most [`WRITE_PIECE`].
    #[test]
    fn a_buffer_is_sent_in_pieces_and_the_pending_count_follows() {
        let sh = shared();
        let mut buf = vec![1u8; WRITE_PIECE * 2 + 10];
        sh.pending.fetch_add(buf.len(), AcqRel);
        let mut sock = TimingOutSocket { wire: Vec::new(), calls: 0, fail_on: 0, leak: 0, after_failure: 0 };
        let n = write_pass(&mut sock, &mut buf, &sh, true, &mut || false).unwrap();
        assert_eq!((n, sock.calls, buf.len(), sh.pending.load(Acquire)), (WRITE_PIECE * 2 + 10, 3, 0, 0));
    }

    #[test]
    fn ipv6_counts_by_its_64_and_a_mapped_address_as_its_ipv4() {
        let a: Ipv6Addr = "2001:db8:1:2:aaaa:bbbb:cccc:dddd".parse().unwrap();
        let b: Ipv6Addr = "2001:db8:1:2:1::9".parse().unwrap();
        let c: Ipv6Addr = "2001:db8:1:3::1".parse().unwrap();
        assert_eq!(addr_key(IpAddr::V6(a)), addr_key(IpAddr::V6(b)), "one /64");
        assert_ne!(addr_key(IpAddr::V6(a)), addr_key(IpAddr::V6(c)), "another /64");
        assert_eq!(addr_key(IpAddr::V6("::ffff:10.1.2.3".parse().unwrap())), IpAddr::V4(Ipv4Addr::new(10, 1, 2, 3)));
        assert_eq!(addr_key(IpAddr::V4(Ipv4Addr::new(10, 1, 2, 3))), IpAddr::V4(Ipv4Addr::new(10, 1, 2, 3)));
    }

    #[test]
    fn the_windows_reader_is_woken_by_the_tick_at_its_published_deadline() {
        assert!(!reader_wake_due(0, 1_000_000), "no deadline published");
        assert!(!reader_wake_due(5_000, 4_999));
        assert!(reader_wake_due(5_000, 5_000));
        let sh = shared();
        assert!(!sh.reader_wake_due());
        sh.set_reader_deadline(Duration::from_millis(30));
        assert!(!sh.reader_wake_due());
        std::thread::sleep(Duration::from_millis(40));
        assert!(sh.reader_wake_due());
        sh.rd_deadline.store(0, Release);
        assert!(!sh.reader_wake_due());
    }

    /// The self-connect that ends the accept thread: a wildcard IPv6 bind (the Windows default for `server-ip=::`, v6-only there) is reached on `::1`.
    #[test]
    fn the_stop_connect_uses_the_family_of_the_wildcard_bind() {
        let v6 = stop_targets(SocketAddr::from((Ipv6Addr::UNSPECIFIED, 25565)));
        assert_eq!(v6[0], SocketAddr::from((Ipv6Addr::LOCALHOST, 25565)));
        assert_eq!(v6[1], SocketAddr::from(([127, 0, 0, 1], 25565)));
        let v4 = stop_targets(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 25565)));
        assert_eq!(v4[0], SocketAddr::from(([127, 0, 0, 1], 25565)));
        let fixed = SocketAddr::from(([192, 168, 1, 5], 25565));
        assert_eq!(stop_targets(fixed), vec![fixed]);
    }

    /// The listener's threads end and the port is free again after `stop` (the accept thread is woken by the self-connect).
    #[test]
    fn a_cancelled_read_is_a_timeout_on_windows_only() {
        // WSAEINTR: the reader's wake-up (`cancel_io`); ERROR_OPERATION_ABORTED: the same wake-up on another path
        let wsaeintr = std::io::Error::from_raw_os_error(10004);
        let aborted = std::io::Error::from_raw_os_error(995);
        assert!(is_timeout_code(wsaeintr.kind(), wsaeintr.raw_os_error(), true));
        assert!(is_timeout_code(aborted.kind(), aborted.raw_os_error(), true));
        assert!(!is_timeout_code(wsaeintr.kind(), wsaeintr.raw_os_error(), false));
        // a real socket error (connection reset, WSAECONNRESET) still ends the connection as an I/O error
        let reset = std::io::Error::from_raw_os_error(10054);
        assert!(!is_timeout_code(reset.kind(), reset.raw_os_error(), true));
        // the kinds that were timeouts before stay timeouts everywhere
        for kind in [std::io::ErrorKind::WouldBlock, std::io::ErrorKind::TimedOut, std::io::ErrorKind::Interrupted] {
            assert!(is_timeout_code(kind, None, false));
        }
        assert!(!is_timeout_code(std::io::ErrorKind::UnexpectedEof, None, true));
    }

    #[test]
    fn stop_ends_the_accept_thread_and_frees_the_port() {
        let l = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        let mut th = ThListener::start(&l).unwrap();
        th.stop();
        drop(l);
        assert!(TcpListener::bind(("127.0.0.1", port)).is_ok(), "the port is free");
    }
}
