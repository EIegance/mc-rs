//! The server's voice relay (PLAN section 2.3, slice V2): a **thread of its own** owns the UDP socket (the tick thread never touches audio). It authenticates
//! every datagram by its AEAD tag under the session's key, learns where the client is (the first valid datagram binds the address, a later one from a new
//! address rebinds it), answers pings, and forwards each `Mic` frame as a `Voice` frame to the players in range.
//!
//! **The server never decodes audio.** It does decrypt each incoming frame once and seals it again per listener, because every connection has its own key
//! (one ChaCha20-Poly1305 open plus one seal per forwarded frame, about a microsecond each, measured by `voice_relay_bench`). Frames of clients on the
//! fallback travel over the game connection instead: [`VoiceHost::tcp_frame`] takes the ones the listener read, [`VoiceHost::take_tcp_out`] hands the ones for
//! listeners on the fallback back to the game thread, which writes them as packet 248.
//!
//! The tick thread publishes a [`Snapshot`] of where everyone is once a tick ([`VoiceHost::publish`]); routing reads the latest one.

use crate::control::Hello;
use crate::route::{listeners, Ranges, Snapshot};
use crate::wire::{self, Dir, Kind, Session, FLAG_GROUP, FLAG_WHISPER, KEY_LEN};
use std::collections::{HashMap, VecDeque};
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// What the relay runs with.
#[derive(Clone, Copy, Debug)]
pub struct RelayConfig {
    pub ranges: Ranges,
    /// The most a client may encode at, kbit/s; frames far over it are dropped.
    pub max_bitrate_kbps: u32,
    /// Groups are allowed (told to the clients in the Hello; the server's group table refuses the requests when they are not).
    pub groups: bool,
}

impl RelayConfig {
    /// The largest Opus packet of a frame (20 ms at the cap, doubled for bursts, never under 60 bytes).
    pub fn max_frame_bytes(&self) -> usize {
        ((self.max_bitrate_kbps as usize * 1000 / 8 / 50) * 2).clamp(60, wire::MAX_OPUS)
    }
}

/// Frames a client may send in a second (a talker sends 50).
const MAX_FRAMES_PER_SECOND: u32 = 150;
/// Frames waiting for the game thread to write them to the fallback connections.
const MAX_TCP_QUEUE: usize = 4096;
/// The frames of one connection that may wait in that queue (a speaker sends 50 a second): a client that floods packet 248 fills its own share only.
const MAX_TCP_QUEUE_PER_CONN: usize = 256;

#[derive(Default)]
struct Counters {
    frames_in: AtomicU64,
    frames_out_udp: AtomicU64,
    frames_out_tcp: AtomicU64,
    bytes_out: AtomicU64,
    rejected: AtomicU64,
    oversize: AtomicU64,
    rate_limited: AtomicU64,
    busy_ns: AtomicU64,
}

/// A copy of the counters.
#[derive(Clone, Copy, Debug, Default)]
pub struct RelayStats {
    pub frames_in: u64,
    pub frames_out_udp: u64,
    pub frames_out_tcp: u64,
    pub bytes_out: u64,
    pub rejected: u64,
    pub oversize: u64,
    pub rate_limited: u64,
    /// Time the voice thread spent handling datagrams and frames (not waiting), nanoseconds.
    pub busy_ns: u64,
}

struct Entry {
    conn: u32,
    session: Session,
    addr: Option<SocketAddr>,
    tcp: bool,
    ready: bool,
    window_start: Instant,
    window_frames: u32,
}

#[derive(Default)]
struct Sessions {
    by_session: HashMap<u32, Entry>,
    by_conn: HashMap<u32, u32>,
}

struct Shared {
    sessions: Mutex<Sessions>,
    snapshot: Mutex<Arc<Snapshot>>,
    tcp_in: Mutex<VecDeque<(u32, Vec<u8>)>>,
    tcp_out: Mutex<VecDeque<(u32, Vec<u8>)>>,
    stop: AtomicBool,
    cfg: RelayConfig,
    counters: Counters,
}

/// The relay: the socket, the voice thread and the session table. Dropping it stops the thread.
pub struct VoiceHost {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
    port: u16,
}

impl VoiceHost {
    /// Binds the UDP socket (`bind` may use port 0 for any) and starts the voice thread.
    pub fn start(bind: SocketAddr, cfg: RelayConfig) -> io::Result<VoiceHost> {
        let socket = UdpSocket::bind(bind)?;
        socket.set_read_timeout(Some(Duration::from_millis(5)))?;
        let port = socket.local_addr()?.port();
        let shared = Arc::new(Shared {
            sessions: Mutex::new(Sessions::default()),
            snapshot: Mutex::new(Arc::new(Snapshot::default())),
            tcp_in: Mutex::new(VecDeque::new()),
            tcp_out: Mutex::new(VecDeque::new()),
            stop: AtomicBool::new(false),
            cfg,
            counters: Counters::default(),
        });
        let s2 = shared.clone();
        let thread = std::thread::Builder::new().name("voice-relay".into()).spawn(move || run(s2, socket))?;
        Ok(VoiceHost { shared, thread: Some(thread), port })
    }

    /// The UDP port the socket is bound to.
    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn config(&self) -> &RelayConfig {
        &self.shared.cfg
    }

    /// The `Hello` for a client with this session and key.
    pub fn hello(&self, session: u32, key: [u8; KEY_LEN]) -> Hello {
        let r = &self.shared.cfg.ranges;
        Hello {
            udp_port: self.port,
            session,
            key,
            range: r.talk.range.round() as u16,
            shout_range: r.talk.shout_range.round() as u16,
            whisper_range: r.whisper.range.round() as u16,
            max_bitrate_kbps: self.shared.cfg.max_bitrate_kbps.min(u16::MAX as u32) as u16,
            flags: if self.shared.cfg.groups { crate::control::HELLO_GROUPS } else { 0 },
        }
    }

    /// A player's session (made at its `MCRS|Voice` registration). Replaces an earlier one of the connection.
    pub fn register(&self, conn: u32, session: u32, key: &[u8; KEY_LEN]) {
        let mut s = lock(&self.shared.sessions);
        if let Some(old) = s.by_conn.insert(conn, session) {
            s.by_session.remove(&old);
        }
        s.by_session.insert(session, Entry { conn, session: Session::new(session, key, Dir::ToClient), addr: None, tcp: false, ready: false, window_start: Instant::now(), window_frames: 0 });
    }

    /// The connection ended: its session and queued frames go.
    pub fn unregister(&self, conn: u32) {
        let mut s = lock(&self.shared.sessions);
        if let Some(id) = s.by_conn.remove(&conn) {
            s.by_session.remove(&id);
        }
        drop(s);
        lock(&self.shared.tcp_out).retain(|(c, _)| *c != conn);
        lock(&self.shared.tcp_in).retain(|(c, _)| *c != conn);
    }

    fn with_entry(&self, conn: u32, f: impl FnOnce(&mut Entry)) {
        let mut s = lock(&self.shared.sessions);
        if let Some(id) = s.by_conn.get(&conn).copied() {
            if let Some(e) = s.by_session.get_mut(&id) {
                f(e);
            }
        }
    }

    /// The client built its end (`Ready`): it is sent voice from now on.
    pub fn set_ready(&self, conn: u32) {
        self.with_entry(conn, |e| e.ready = true);
    }

    /// The client's audio goes over the game connection (`Transport` message).
    pub fn set_tcp(&self, conn: u32, tcp: bool) {
        self.with_entry(conn, |e| e.tcp = tcp);
    }

    /// Whether a session id is taken.
    pub fn has_session_id(&self, id: u32) -> bool {
        lock(&self.shared.sessions).by_session.contains_key(&id)
    }

    /// Whether the connection has a session.
    pub fn has_session(&self, conn: u32) -> bool {
        lock(&self.shared.sessions).by_conn.contains_key(&conn)
    }

    /// The transport the connection's audio is delivered by, and whether UDP has a bound address (for the Manager's live view): `(tcp, udp_bound)`.
    pub fn transport_of(&self, conn: u32) -> Option<(bool, bool)> {
        let s = lock(&self.shared.sessions);
        let e = s.by_session.get(s.by_conn.get(&conn)?)?;
        Some((e.tcp, e.addr.is_some()))
    }

    /// The snapshot routing reads now (the last one published).
    pub fn snapshot(&self) -> Arc<Snapshot> {
        lock(&self.shared.snapshot).clone()
    }

    /// The players' places at the end of a tick.
    pub fn publish(&self, snap: Snapshot) {
        *lock(&self.shared.snapshot) = Arc::new(snap);
    }

    /// A `Mic` payload that arrived over the game connection (packet 248) from `conn`.
    pub fn tcp_frame(&self, conn: u32, body: Vec<u8>) {
        let mut q = lock(&self.shared.tcp_in);
        if q.len() < MAX_TCP_QUEUE && q.iter().filter(|(c, _)| *c == conn).count() < MAX_TCP_QUEUE_PER_CONN {
            q.push_back((conn, body));
        }
    }

    /// Moves the `Voice` payloads waiting for listeners on the fallback into `out` (the game thread writes each as packet 248).
    pub fn take_tcp_out(&self, out: &mut Vec<(u32, Vec<u8>)>) {
        let mut q = lock(&self.shared.tcp_out);
        out.extend(q.drain(..));
    }

    pub fn stats(&self) -> RelayStats {
        let c = &self.shared.counters;
        let g = |a: &AtomicU64| a.load(Ordering::Relaxed);
        RelayStats {
            frames_in: g(&c.frames_in),
            frames_out_udp: g(&c.frames_out_udp),
            frames_out_tcp: g(&c.frames_out_tcp),
            bytes_out: g(&c.bytes_out),
            rejected: g(&c.rejected),
            oversize: g(&c.oversize),
            rate_limited: g(&c.rate_limited),
            busy_ns: g(&c.busy_ns),
        }
    }
}

impl Drop for VoiceHost {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Locks `m`; a lock poisoned by a panic of another thread is taken over (the data is a table of sessions and queues: a half-done update is not worse than no relay) with a
/// log line, so one bug of the relay thread never becomes a panic of the game thread (packets audit 1125 S2).
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| {
        eprintln!("[voice] a relay lock was poisoned by a panic; continuing with its data");
        poisoned.into_inner()
    })
}

/// The buffers of the voice thread (nothing is allocated per frame).
#[derive(Default)]
struct Scratch {
    /// The opened payload of the datagram being handled.
    rx: Vec<u8>,
    tx: Tx,
}

#[derive(Default)]
struct Tx {
    /// The `Voice` payload for a proximity listener and the one for a listener who hears the speaker as a group member.
    body: Vec<u8>,
    body_group: Vec<u8>,
    dgram: Vec<u8>,
    to: Vec<(u32, bool)>,
}

fn run(sh: Arc<Shared>, socket: UdpSocket) {
    let mut buf = [0u8; wire::MAX_DATAGRAM + 64];
    let mut scratch = Scratch::default();
    while !sh.stop.load(Ordering::Relaxed) {
        match socket.recv_from(&mut buf) {
            Ok((n, from)) => {
                let t = Instant::now();
                // (packets audit 1125 S2: a panic on one datagram is logged and the relay goes on)
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| on_datagram(&sh, &socket, &buf[..n], from, &mut scratch))).is_err() {
                    eprintln!("[voice] the relay panicked on a datagram; dropped");
                }
                sh.counters.busy_ns.fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
            }
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::ConnectionReset | io::ErrorKind::Interrupted) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(2)),
        }
        // the fallback's frames (the game thread read them off the connections)
        for _ in 0..256 {
            let Some((conn, body)) = lock(&sh.tcp_in).pop_front() else { break };
            let t = Instant::now();
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| on_tcp(&sh, &socket, conn, &body, &mut scratch))).is_err() {
                eprintln!("[voice] the relay panicked on a fallback frame; dropped");
            }
            sh.counters.busy_ns.fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
        }
    }
}

fn on_datagram(sh: &Shared, socket: &UdpSocket, d: &[u8], from: SocketAddr, sc: &mut Scratch) {
    let Some(id) = wire::peek_session(d) else {
        sh.counters.rejected.fetch_add(1, Ordering::Relaxed);
        return;
    };
    let mut guard = lock(&sh.sessions);
    let s = &mut *guard;
    let Some(e) = s.by_session.get_mut(&id) else {
        sh.counters.rejected.fetch_add(1, Ordering::Relaxed);
        return;
    };
    let kind = match e.session.open(d, &mut sc.rx) {
        Ok(k) => k,
        Err(_) => {
            sh.counters.rejected.fetch_add(1, Ordering::Relaxed);
            return;
        }
    };
    // (authenticated: this is where the client is now, however it got there)
    e.addr = Some(from);
    match kind {
        Kind::Ping => {
            // the pong echoes the 8-byte nonce and nothing else (no amplification)
            if sc.rx.len() == 8 {
                sc.tx.dgram.clear();
                e.session.seal(Kind::Pong, &sc.rx, &mut sc.tx.dgram);
                let _ = socket.send_to(&sc.tx.dgram, from);
            }
        }
        Kind::Mic => {
            let Some((seq, flags, opus)) = wire::parse_mic(&sc.rx) else { return };
            let conn = e.conn;
            forward(sh, s, socket, conn, seq, flags, opus, &mut sc.tx);
        }
        Kind::Pong | Kind::Voice => {}
    }
}

fn on_tcp(sh: &Shared, socket: &UdpSocket, conn: u32, body: &[u8], sc: &mut Scratch) {
    let Some((seq, flags, opus)) = wire::parse_mic(body) else { return };
    let mut guard = lock(&sh.sessions);
    let s = &mut *guard;
    if !s.by_conn.contains_key(&conn) {
        return;
    }
    forward(sh, s, socket, conn, seq, flags, opus, &mut sc.tx);
}

/// Routes one frame of `speaker` to the players in range and delivers it (UDP sealed per listener, or the fallback's queue).
#[allow(clippy::too_many_arguments)]
fn forward(sh: &Shared, s: &mut Sessions, socket: &UdpSocket, speaker: u32, seq: u32, flags: u8, opus: &[u8], tx: &mut Tx) {
    // the speaker's rate and size limits
    if let Some(e) = s.by_conn.get(&speaker).and_then(|id| s.by_session.get_mut(id)) {
        let now = Instant::now();
        if now.duration_since(e.window_start) >= Duration::from_secs(1) {
            e.window_start = now;
            e.window_frames = 0;
        }
        e.window_frames += 1;
        if e.window_frames > MAX_FRAMES_PER_SECOND {
            sh.counters.rate_limited.fetch_add(1, Ordering::Relaxed);
            return;
        }
    }
    if opus.len() > sh.cfg.max_frame_bytes() {
        sh.counters.oversize.fetch_add(1, Ordering::Relaxed);
        return;
    }
    sh.counters.frames_in.fetch_add(1, Ordering::Relaxed);
    let snap = lock(&sh.snapshot).clone();
    let Some(place) = snap.place(speaker) else { return };
    tx.to.clear();
    listeners(&snap, speaker, flags & FLAG_WHISPER != 0, &sh.cfg.ranges, &mut tx.to);
    if tx.to.is_empty() {
        return;
    }
    // (a speaker sets END and WHISPER; the group bit is the server's to set)
    let flags = flags & (crate::jitter::FLAG_END | FLAG_WHISPER);
    wire::voice_payload(place.eid, seq, flags, opus, &mut tx.body);
    wire::voice_payload(place.eid, seq, flags | FLAG_GROUP, opus, &mut tx.body_group);
    for &(conn, by_group) in &tx.to {
        let Some(e) = s.by_conn.get(&conn).and_then(|id| s.by_session.get_mut(id)) else { continue };
        if !e.ready {
            continue;
        }
        let body = if by_group { &tx.body_group } else { &tx.body };
        if e.tcp {
            let mut q = lock(&sh.tcp_out);
            if q.len() < MAX_TCP_QUEUE {
                q.push_back((conn, body.clone()));
                sh.counters.frames_out_tcp.fetch_add(1, Ordering::Relaxed);
            }
        } else if let Some(addr) = e.addr {
            tx.dgram.clear();
            e.session.seal(Kind::Voice, body, &mut tx.dgram);
            if socket.send_to(&tx.dgram, addr).is_ok() {
                sh.counters.frames_out_udp.fetch_add(1, Ordering::Relaxed);
                sh.counters.bytes_out.fetch_add(tx.dgram.len() as u64, Ordering::Relaxed);
            }
        }
    }
}

#[cfg(test)]
mod tests;
