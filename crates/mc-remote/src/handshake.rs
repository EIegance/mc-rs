//! The two handshakes (plan section 2) and the agent-side acceptor with its limits.
//!
//! Pairing (mode 1): clear prelude, SPAKE2 over the pair code -> 32-byte key K, then Noise `XXpsk3` with psk = K.
//! Session (mode 2): Noise `IK`, initiator = Manager, accepted only for keys the policy lists as paired.
//! Every refusal on the agent side is a silent close: the client sees EOF and reports `Error::Rejected`.

use crate::conn::{self, Handler, Role};
use crate::error::{Error, Result};
use crate::keys::{normalise_code, Keypair, NOISE_IK, NOISE_XX_PSK3};
use crate::options::Options;
use crate::wire::{self, kind, Opener, Prelude, Sealer, MAGIC, MAX_NOISE_MSG, MAX_VERSION, MIN_VERSION, MODE_PAIR, MODE_SESSION};
use spake2::{Ed25519Group, Identity, Password, Spake2};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// The "version" word of a refusal answer: `MAGIC, 0xFFFF, len u8, text` (see [`AgentPolicy::check_peer`]).
const REFUSED: u16 = 0xFFFF;

const ID_MANAGER: &[u8] = b"mc-rs manager";
const ID_AGENT: &[u8] = b"mc-rs agent";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Pair,
    Session,
}

/// A finished handshake: the socket, the two transport halves and who is on the other side.
pub struct Established {
    pub(crate) stream: TcpStream,
    pub(crate) sealer: Sealer,
    pub(crate) opener: Opener,
    /// The other side's static key.
    pub peer: [u8; 32],
    pub version: u16,
    pub mode: Mode,
}

/// What the agent tells the acceptor (the daemon implements it over `pair-code.json` / `paired.json`).
pub trait AgentPolicy: Send + Sync {
    /// The normalised pair code that is valid right now, or `None`: then every pairing connection is closed before any
    /// crypto.
    fn pair_code(&self) -> Option<String>;
    /// A pairing handshake failed its proof (counted towards the burn limit).
    fn pair_failed(&self);
    /// Is this static key paired? Asked at every IK handshake and every `Options::recheck_interval` of a live session.
    fn is_paired(&self, key: &[u8; 32]) -> bool;
    /// May this source address talk to the agent at all? Asked before any handshake work (no slot, no crypto). `Err(text)`: the socket
    /// gets `text` as a short readable refusal ([`Error::Refused`] on the Manager) and is closed. The default accepts everybody.
    fn check_peer(&self, _ip: IpAddr) -> std::result::Result<(), String> {
        Ok(())
    }
}

// ---- connection limits ----

/// How long an address that proved itself (a live session, a finished handshake) keeps its handshake reserve.
const KNOWN_TTL: Duration = Duration::from_secs(3600);
/// Extra handshake slots for such addresses: strangers filling `max_handshakes` cannot lock a paired PC out.
const KNOWN_RESERVE: usize = 2;
const KNOWN_MAX: usize = 64;

/// The limit key of an address: IPv4 per address, IPv6 per /64 (one customer holds a whole /64), v4-mapped v6 as v4.
fn ip_key(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => {
            let mut o = v6.octets();
            o[8..].fill(0);
            IpAddr::V6(Ipv6Addr::from(o))
        }
        v4 => v4,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    /// Unauthenticated: nothing is known about the peer yet.
    Handshake,
    /// Noise message 1 named a paired key (not yet proven by a transport frame): a pool of its own, so silent strangers cannot
    /// starve it.
    Claimed,
    Session,
}

#[derive(Default)]
struct Slots {
    total: usize,
    per_ip: HashMap<IpAddr, usize>,
}

/// A pre-session permit that can be evicted: the socket to shut down and when it was admitted.
struct Victim {
    key: IpAddr,
    since: Instant,
    sock: TcpStream,
    claimed: bool,
}

#[derive(Default)]
struct GateState {
    handshakes: Slots,
    claimed: Slots,
    sessions: Slots,
    known: HashMap<IpAddr, Instant>,
    victims: HashMap<u64, Victim>,
    next_id: u64,
}

impl GateState {
    fn slots(&mut self, kind: Kind) -> &mut Slots {
        match kind {
            Kind::Handshake => &mut self.handshakes,
            Kind::Claimed => &mut self.claimed,
            Kind::Session => &mut self.sessions,
        }
    }

    /// Frees one slot of the pre-session pool `kind` for a newcomer from `key`: the oldest evictable handshake of an address that
    /// holds more than one slot more than the newcomer's address would after admission (so a silent crowd from two addresses
    /// gives way to a third address, and a lone address never evicts its own connections). The victim's socket is shut down.
    fn evict_for(&mut self, kind: Kind, key: IpAddr) -> bool {
        let claimed = kind == Kind::Claimed;
        let mine = self.slots(kind).per_ip.get(&key).copied().unwrap_or(0);
        let per_ip = self.slots(kind).per_ip.clone();
        let victim = self
            .victims
            .iter()
            .filter(|(_, v)| v.claimed == claimed && per_ip.get(&v.key).copied().unwrap_or(0) > mine + 1)
            .min_by_key(|(_, v)| v.since)
            .map(|(id, _)| *id);
        let Some(v) = victim.and_then(|id| self.victims.remove(&id)) else { return false };
        let slots = self.slots(kind);
        slots.total = slots.total.saturating_sub(1);
        if let Some(n) = slots.per_ip.get_mut(&v.key) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                slots.per_ip.remove(&v.key);
            }
        }
        let _ = v.sock.shutdown(std::net::Shutdown::Both);
        true
    }
}

/// Two separate pools of slots: handshakes in flight (nobody is authenticated yet: short-lived, few) and live sessions
/// (authenticated only). A permit starts as a handshake permit ([`ConnGate::admit_handshake`]) and becomes a session permit
/// when the peer proved itself ([`Permit::into_session`]). Strangers can fill the handshake pool, never the session pool, and
/// an address that has a live session or authenticated lately has a small handshake reserve on top.
pub struct ConnGate {
    max_total: usize,
    max_per_ip: usize,
    max_handshakes: usize,
    max_handshakes_per_ip: usize,
    state: Mutex<GateState>,
}

pub struct Permit {
    gate: Arc<ConnGate>,
    key: IpAddr,
    kind: Kind,
    /// The registry entry of an evictable permit (`admit_handshake_evictable`); gone from the registry = evicted, the slot is
    /// already released.
    id: Option<u64>,
}

impl ConnGate {
    /// `max_total` live sessions, `max_per_ip` per address / IPv6 /64; handshakes in flight: 4, two per address / /64.
    pub fn new(max_total: usize, max_per_ip: usize) -> Arc<ConnGate> {
        ConnGate::with_handshake_limits(max_total, max_per_ip, 4, 2)
    }

    pub fn with_handshake_limits(max_total: usize, max_per_ip: usize, max_handshakes: usize, max_handshakes_per_ip: usize) -> Arc<ConnGate> {
        Arc::new(ConnGate { max_total, max_per_ip, max_handshakes, max_handshakes_per_ip, state: Mutex::default() })
    }

    fn state(&self) -> std::sync::MutexGuard<'_, GateState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A live-session slot (no handshake first).
    pub fn admit(self: &Arc<Self>, ip: IpAddr) -> Option<Permit> {
        self.take(ip_key(ip), Kind::Session, None)
    }

    /// A handshake slot for a new, still unauthenticated connection.
    pub fn admit_handshake(self: &Arc<Self>, ip: IpAddr) -> Option<Permit> {
        self.take(ip_key(ip), Kind::Handshake, None)
    }

    /// Like [`admit_handshake`](Self::admit_handshake), and the permit may be evicted (its `sock` shut down) by a newcomer when
    /// the pool is full: see `Options::max_handshakes`.
    pub fn admit_handshake_evictable(self: &Arc<Self>, ip: IpAddr, sock: &TcpStream) -> Option<Permit> {
        self.take(ip_key(ip), Kind::Handshake, Some(sock))
    }

    fn take(self: &Arc<Self>, key: IpAddr, kind: Kind, sock: Option<&TcpStream>) -> Option<Permit> {
        let mut g = self.state();
        let (limit_total, limit_ip) = match kind {
            Kind::Session => (self.max_total, self.max_per_ip),
            Kind::Handshake => {
                let known = g.known.get(&key).is_some_and(|t| t.elapsed() < KNOWN_TTL) || g.sessions.per_ip.contains_key(&key);
                (self.max_handshakes + if known { KNOWN_RESERVE } else { 0 }, self.max_handshakes_per_ip)
            }
            Kind::Claimed => (self.max_handshakes, self.max_handshakes_per_ip),
        };
        let slots = g.slots(kind);
        if slots.per_ip.get(&key).copied().unwrap_or(0) >= limit_ip {
            return None;
        }
        if slots.total >= limit_total && (kind == Kind::Session || !g.evict_for(kind, key)) {
            return None;
        }
        let slots = g.slots(kind);
        slots.total += 1;
        *slots.per_ip.entry(key).or_insert(0) += 1;
        let mut id = None;
        if let Some(sock) = sock.and_then(|s| s.try_clone().ok()) {
            g.next_id += 1;
            let n = g.next_id;
            id = Some(n);
            g.victims.insert(n, Victim { key, since: Instant::now(), sock, claimed: kind == Kind::Claimed });
        }
        Some(Permit { gate: self.clone(), key, kind, id })
    }

    /// Live sessions.
    pub fn count(&self) -> usize {
        self.state().sessions.total
    }

    /// Handshakes in flight (strangers and claimed paired keys).
    pub fn handshakes(&self) -> usize {
        let g = self.state();
        g.handshakes.total + g.claimed.total
    }
}

impl Permit {
    /// The peer authenticated: swaps this handshake permit for a session slot (`None` when sessions are full; the handshake
    /// slot is released either way). A session permit stays as it is.
    pub fn into_session(self) -> Option<Permit> {
        if self.kind == Kind::Session {
            return Some(self);
        }
        let (gate, key) = (self.gate.clone(), self.key);
        // Evicted while waiting for the first frame: the connection is shut down, no session.
        let evicted = self.id.is_some_and(|id| !gate.state().victims.contains_key(&id));
        drop(self);
        if evicted {
            return None;
        }
        let p = gate.take(key, Kind::Session, None)?;
        let mut g = gate.state();
        if g.known.len() >= KNOWN_MAX {
            g.known.retain(|_, t| t.elapsed() < KNOWN_TTL);
            if g.known.len() >= KNOWN_MAX {
                if let Some(oldest) = g.known.iter().min_by_key(|(_, t)| **t).map(|(k, _)| *k) {
                    g.known.remove(&oldest);
                }
            }
        }
        g.known.insert(key, Instant::now());
        drop(g);
        Some(p)
    }
}

impl Permit {
    /// Server side, Noise message 1 named a paired key: moves this handshake from the strangers' pool to the claimed pool
    /// (same limits). `false` when that pool is full of connections no more evictable than this one (the caller closes).
    pub(crate) fn claim(&mut self) -> bool {
        if self.kind != Kind::Handshake {
            return true;
        }
        let gate = self.gate.clone();
        let mut g = gate.state();
        if let Some(id) = self.id {
            if !g.victims.contains_key(&id) {
                return false; // evicted meanwhile
            }
        }
        let slots = g.slots(Kind::Claimed);
        if slots.per_ip.get(&self.key).copied().unwrap_or(0) >= gate.max_handshakes_per_ip {
            return false;
        }
        if slots.total >= gate.max_handshakes && !g.evict_for(Kind::Claimed, self.key) {
            return false;
        }
        let old = g.slots(Kind::Handshake);
        old.total = old.total.saturating_sub(1);
        if let Some(n) = old.per_ip.get_mut(&self.key) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                old.per_ip.remove(&self.key);
            }
        }
        let new = g.slots(Kind::Claimed);
        new.total += 1;
        *new.per_ip.entry(self.key).or_insert(0) += 1;
        if let Some(v) = self.id.and_then(|id| g.victims.get_mut(&id)) {
            v.claimed = true;
            v.since = Instant::now();
        }
        self.kind = Kind::Claimed;
        true
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        let mut g = self.gate.state();
        if let Some(id) = self.id {
            if g.victims.remove(&id).is_none() {
                return; // evicted: the slot was released then
            }
        }
        let slots = g.slots(self.kind);
        slots.total = slots.total.saturating_sub(1);
        if let Some(n) = slots.per_ip.get_mut(&self.key) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                slots.per_ip.remove(&self.key);
            }
        }
    }
}

/// What the accept loop does with an `accept` error: how long to wait before the next try, or `None` when retrying is
/// pointless (the listening socket itself is dead: bad descriptor, not a socket, not listening; only on Linux, where the
/// errno values are known). Everything else is retried: a connection that died before we took it (ECONNABORTED, EPROTO, ...),
/// a blocking-mode `WouldBlock`, a signal, and the resource limits (EMFILE, ENFILE, ENOBUFS, ENOMEM), which pass when load
/// does and get the longer wait.
pub(crate) fn accept_retry(e: &io::Error) -> Option<Duration> {
    match e.kind() {
        io::ErrorKind::WouldBlock => return Some(Duration::from_millis(20)),
        io::ErrorKind::Interrupted => return Some(Duration::ZERO),
        _ => {}
    }
    #[cfg(target_os = "linux")]
    match e.raw_os_error() {
        Some(9 | 22 | 88) => return None, // EBADF, EINVAL, ENOTSOCK
        Some(12 | 23 | 24 | 105) => return Some(Duration::from_secs(1)), // ENOMEM, ENFILE, EMFILE, ENOBUFS
        _ => {}
    }
    Some(Duration::from_millis(100))
}

// ---- helpers ----

/// Socket I/O that fails once `deadline` has passed, however the peer paces its bytes. A socket timeout alone applies to
/// each `read` call, so a peer that trickles one byte at a time would hold a handshake (and its connection slot, and a pair
/// code it fetched) forever; this re-arms the timeout with the time that is left before every call.
struct Timed<'a> {
    s: &'a TcpStream,
    deadline: Instant,
}

impl Timed<'_> {
    fn left(&self) -> io::Result<Duration> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "handshake deadline passed"));
        }
        Ok(left)
    }
}

impl Read for Timed<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.s.set_read_timeout(Some(self.left()?))?;
        let mut s = self.s;
        s.read(buf)
    }
}

impl Write for Timed<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.s.set_write_timeout(Some(self.left()?))?;
        let mut s = self.s;
        s.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Client side: an agent that closes during the handshake is a refusal, not an I/O fault.
fn hs<T>(r: io::Result<T>) -> Result<T> {
    r.map_err(|e| match e.kind() {
        io::ErrorKind::UnexpectedEof | io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted | io::ErrorKind::BrokenPipe => Error::Rejected,
        _ => Error::from(e),
    })
}

fn hs_write<W: Write>(h: &mut snow::HandshakeState, s: &mut W) -> Result<()> {
    let mut buf = vec![0u8; MAX_NOISE_MSG];
    let n = h.write_message(&[], &mut buf)?;
    hs(wire::write_msg(s, &buf[..n]))
}

fn hs_read<R: Read>(h: &mut snow::HandshakeState, s: &mut R) -> Result<()> {
    let m = hs(wire::read_msg(s))?;
    let mut buf = vec![0u8; MAX_NOISE_MSG];
    h.read_message(&m, &mut buf)?;
    Ok(())
}

fn key32(v: Option<&[u8]>) -> Result<[u8; 32]> {
    v.and_then(|b| <[u8; 32]>::try_from(b).ok()).ok_or_else(|| Error::Crypto("no remote static key".into()))
}

/// The SPAKE2 key is the Noise psk: wiped when dropped.
fn spake_key(r: std::result::Result<Vec<u8>, spake2::Error>) -> Result<Zeroizing<[u8; 32]>> {
    let k = Zeroizing::new(r.map_err(|e| Error::Crypto(format!("spake2: {e:?}")))?);
    Ok(Zeroizing::new(<[u8; 32]>::try_from(k.as_slice()).map_err(|_| Error::Crypto("spake2 key is not 32 bytes".into()))?))
}

// ---- client ----

pub(crate) enum ClientMode<'a> {
    Pair { code: &'a str },
    Session { agent_pub: &'a [u8; 32] },
}

pub(crate) fn client_handshake(addr: SocketAddr, mode: ClientMode<'_>, key: &Keypair, timeout: Duration) -> Result<Established> {
    let deadline = Instant::now() + timeout;
    // A malformed code never leaves the PC.
    let norm_code = match &mode {
        ClientMode::Pair { code } => Some(Zeroizing::new(normalise_code(code).ok_or_else(|| Error::Protocol("invalid pair code".into()))?)),
        ClientMode::Session { .. } => None,
    };
    let s = TcpStream::connect_timeout(&addr, timeout)?;
    let _ = s.set_nodelay(true);
    let mut io = Timed { s: &s, deadline };
    let (pmode, nmode) = match mode {
        ClientMode::Pair { .. } => (MODE_PAIR, Mode::Pair),
        ClientMode::Session { .. } => (MODE_SESSION, Mode::Session),
    };
    let prelude = Prelude { mode: pmode, min: MIN_VERSION, max: MAX_VERSION }.to_bytes();
    hs(io.write_all(&prelude))?;
    let mut answer = [0u8; 6];
    hs(io.read_exact(&mut answer))?;
    if answer[..4] != MAGIC {
        return Err(Error::Protocol("bad magic in the agent's answer".into()));
    }
    let chosen = u16::from_be_bytes([answer[4], answer[5]]);
    if chosen == REFUSED {
        let mut len = [0u8; 1];
        hs(io.read_exact(&mut len))?;
        let mut text = vec![0u8; len[0] as usize];
        hs(io.read_exact(&mut text))?;
        return Err(Error::Refused(String::from_utf8_lossy(&text).into_owned()));
    }
    if chosen == 0 {
        let mut r = [0u8; 4];
        hs(io.read_exact(&mut r))?;
        return Err(Error::Version { min: u16::from_be_bytes([r[0], r[1]]), max: u16::from_be_bytes([r[2], r[3]]) });
    }
    let pro = wire::prologue(&prelude, &answer);

    let (hstate, peer) = match mode {
        ClientMode::Pair { .. } => {
            let norm = norm_code.unwrap_or_default();
            let (sp, msg) = Spake2::<Ed25519Group>::start_a(&Password::new(norm.as_bytes()), &Identity::new(ID_MANAGER), &Identity::new(ID_AGENT));
            hs(wire::write_msg(&mut io, &msg))?;
            let theirs = hs(wire::read_msg(&mut io))?;
            let k = spake_key(sp.finish(&theirs))?;
            let params = NOISE_XX_PSK3.parse().map_err(|e: snow::Error| Error::Crypto(e.to_string()))?;
            let mut h = snow::Builder::new(params).local_private_key(key.secret()).psk(3, &k[..]).prologue(&pro).build_initiator()?;
            hs_write(&mut h, &mut io)?;
            hs_read(&mut h, &mut io)?;
            let peer = key32(h.get_remote_static())?;
            hs_write(&mut h, &mut io)?;
            (h, peer)
        }
        ClientMode::Session { agent_pub } => {
            let params = NOISE_IK.parse().map_err(|e: snow::Error| Error::Crypto(e.to_string()))?;
            let mut h = snow::Builder::new(params).local_private_key(key.secret()).remote_public_key(agent_pub).prologue(&pro).build_initiator()?;
            hs_write(&mut h, &mut io)?;
            hs_read(&mut h, &mut io)?;
            (h, *agent_pub)
        }
    };
    let (sealer, mut opener) = wire::split(hstate.into_stateless_transport_mode()?);
    // The agent's first transport frame is a PONG: proof that it accepted us (a wrong pair code only shows at its last
    // handshake message, which we cannot check ourselves).
    let ct = hs(wire::read_msg(&mut io))?;
    let f = opener.open(&ct)?;
    if f.kind != kind::PONG {
        return Err(Error::Protocol("the agent's first frame is not the ready PONG".into()));
    }
    Ok(Established { stream: s, sealer, opener, peer, version: chosen, mode: nmode })
}

// ---- agent side ----

/// Accepts connections for the agent: limits, handshake, then the connection plumbing.
pub struct Acceptor {
    key: Keypair,
    policy: Arc<dyn AgentPolicy>,
    gate: Arc<ConnGate>,
    opts: Options,
    pair_last: Mutex<Option<Instant>>,
    /// Refusal writers in flight (bounded: a flood from a refused range costs no more than a few threads).
    refusing: AtomicUsize,
}

/// Refusal writers that may run at once; more refused sockets are closed without an answer.
const MAX_REFUSALS: usize = 8;

impl Acceptor {
    pub fn new(key: Keypair, policy: Arc<dyn AgentPolicy>, opts: Options) -> Arc<Acceptor> {
        let gate = ConnGate::with_handshake_limits(opts.max_connections, opts.max_per_ip, opts.max_handshakes, opts.max_handshakes_per_ip);
        Arc::new(Acceptor { key, policy, gate, opts, pair_last: Mutex::new(None), refusing: AtomicUsize::new(0) })
    }

    pub fn public_key(&self) -> &[u8; 32] {
        self.key.public()
    }

    pub fn connections(&self) -> usize {
        self.gate.count()
    }

    /// Takes one accepted socket: checks the limits and does the handshake on its own thread (never blocks the caller), then
    /// serves the connection with `handler`. A refused or failed connection is closed without any answer.
    pub fn handle(self: &Arc<Self>, stream: TcpStream, handler: Arc<dyn Handler>) {
        let _ = stream.set_nonblocking(false);
        let Ok(peer_addr) = stream.peer_addr() else { return };
        // The policy's address filter comes first: nothing is spent on a refused source but a bounded refusal writer.
        if let Err(text) = self.policy.check_peer(peer_addr.ip()) {
            self.refuse(stream, text);
            return;
        }
        // A handshake slot: it becomes a session slot only when the peer's first frame decrypts (see `conn::start`).
        let Some(mut permit) = self.gate.admit_handshake_evictable(peer_addr.ip(), &stream) else { return };
        let me = self.clone();
        let _ = std::thread::Builder::new().name("mc-remote-handshake".into()).spawn(move || {
            let Ok(est) = me.handshake(stream, &mut permit) else { return };
            let policy = me.policy.clone();
            let auth: conn::Authorizer = Arc::new(move |k| policy.is_paired(k));
            let _ = conn::start(est, Role::Server, Some(handler), Some(auth), Some(permit), me.opts.clone());
        });
    }

    /// Answers a refused source with `MAGIC, 0xFFFF, len, text` (after its 9-byte prelude, so the close is a clean FIN) and closes.
    fn refuse(self: &Arc<Self>, stream: TcpStream, text: String) {
        if self.refusing.fetch_add(1, Ordering::AcqRel) >= MAX_REFUSALS {
            self.refusing.fetch_sub(1, Ordering::AcqRel);
            return;
        }
        let me = self.clone();
        let spawned = std::thread::Builder::new().name("mc-remote-refuse".into()).spawn(move || {
            let t = Duration::from_secs(2);
            let _ = stream.set_read_timeout(Some(t));
            let _ = stream.set_write_timeout(Some(t));
            let mut pre = [0u8; 9];
            if (&stream).read_exact(&mut pre).is_ok() {
                let mut end = text.len().min(255);
                while !text.is_char_boundary(end) {
                    end -= 1;
                }
                let mut m = Vec::with_capacity(7 + end);
                m.extend_from_slice(&MAGIC);
                m.extend_from_slice(&REFUSED.to_be_bytes());
                m.push(end as u8);
                m.extend_from_slice(&text.as_bytes()[..end]);
                let _ = (&stream).write_all(&m);
                let _ = stream.shutdown(std::net::Shutdown::Write);
            }
            me.refusing.fetch_sub(1, Ordering::AcqRel);
        });
        if spawned.is_err() {
            self.refusing.fetch_sub(1, Ordering::AcqRel);
        }
    }

    /// Accept loop until `stop` is set (polls a non-blocking listener).
    ///
    /// An error of `accept` never ends the loop (EMFILE / ENFILE under load, ECONNABORTED, ...): it is logged (at most once a
    /// minute), the loop waits ([`accept_retry`]) and goes on. Only an error that says the listener itself is dead returns.
    pub fn serve(self: &Arc<Self>, listener: &TcpListener, handler: Arc<dyn Handler>, stop: &AtomicBool) -> io::Result<()> {
        listener.set_nonblocking(true)?;
        // (the idle wait grows while nobody connects, 20 ms to 200 ms: a socket polled at 50 Hz all day keeps an idle machine's CPU awake)
        let idle = std::cell::Cell::new(0u32);
        let accept = || {
            let r = listener.accept().map(|(s, _)| s);
            if r.is_ok() {
                idle.set(0);
            }
            r
        };
        let sleep = |d: Duration| {
            if d == Duration::from_millis(20) {
                idle.set((idle.get() + 1).min(10));
                std::thread::sleep(d * idle.get());
            } else {
                std::thread::sleep(d);
            }
        };
        self.serve_with(accept, handler, stop, sleep)
    }

    /// `serve` over any source of sockets (a test feeds errors) and any way of waiting.
    pub(crate) fn serve_with(self: &Arc<Self>, mut accept: impl FnMut() -> io::Result<TcpStream>, handler: Arc<dyn Handler>, stop: &AtomicBool, sleep: impl Fn(Duration)) -> io::Result<()> {
        let mut last_log: Option<Instant> = None;
        while !stop.load(Ordering::Relaxed) {
            match accept() {
                Ok(s) => self.handle(s, handler.clone()),
                Err(e) => {
                    let Some(wait) = accept_retry(&e) else { return Err(e) };
                    if !matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) && last_log.is_none_or(|t| t.elapsed() >= Duration::from_secs(60)) {
                        last_log = Some(Instant::now());
                        eprintln!("mc-remote: accept failed ({e}); retrying");
                    }
                    if !wait.is_zero() {
                        sleep(wait);
                    }
                }
            }
        }
        Ok(())
    }

    fn pair_rate_ok(&self) -> bool {
        let mut last = self.pair_last.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if let Some(t) = *last {
            if now.duration_since(t) < self.opts.pair_interval {
                return false;
            }
        }
        *last = Some(now);
        true
    }

    pub(crate) fn handshake(&self, s: TcpStream, permit: &mut Permit) -> Result<Established> {
        let deadline = Instant::now() + self.opts.handshake_timeout;
        let _ = s.set_nodelay(true);
        // A silent connection gets the short prelude deadline, the Noise messages the rest of the budget.
        let mut io = Timed { s: &s, deadline: Instant::now() + self.opts.prelude_timeout.min(self.opts.handshake_timeout) };
        let mut pre = [0u8; 9];
        io.read_exact(&mut pre)?;
        io.deadline = deadline;
        let p = Prelude::from_bytes(&pre)?;
        let Some(chosen) = wire::choose_version(p.min, p.max) else {
            let mut m = [0u8; 10];
            m[..4].copy_from_slice(&MAGIC);
            m[6..8].copy_from_slice(&MIN_VERSION.to_be_bytes());
            m[8..10].copy_from_slice(&MAX_VERSION.to_be_bytes());
            let _ = io.write_all(&m);
            return Err(Error::Version { min: MIN_VERSION, max: MAX_VERSION });
        };
        // Pairing gates run before the agent says anything and before any crypto.
        let code = if p.mode == MODE_PAIR {
            let c = Zeroizing::new(self.policy.pair_code().ok_or(Error::Rejected)?);
            if !self.pair_rate_ok() {
                return Err(Error::Rejected);
            }
            Some(c)
        } else {
            None
        };
        let mut answer = [0u8; 6];
        answer[..4].copy_from_slice(&MAGIC);
        answer[4..].copy_from_slice(&chosen.to_be_bytes());
        io.write_all(&answer)?;
        let pro = wire::prologue(&pre, &answer);

        let (hstate, peer, mode) = if let Some(code) = code {
            let theirs = wire::read_msg(&mut io)?;
            let (sp, msg) = Spake2::<Ed25519Group>::start_b(&Password::new(code.as_bytes()), &Identity::new(ID_MANAGER), &Identity::new(ID_AGENT));
            wire::write_msg(&mut io, &msg)?;
            let k = spake_key(sp.finish(&theirs))?;
            let params = NOISE_XX_PSK3.parse().map_err(|e: snow::Error| Error::Crypto(e.to_string()))?;
            let mut h = snow::Builder::new(params).local_private_key(self.key.secret()).psk(3, &k[..]).prologue(&pro).build_responder()?;
            hs_read(&mut h, &mut io)?;
            hs_write(&mut h, &mut io)?;
            // The proof of the code: with a wrong code this message does not authenticate.
            let m3 = wire::read_msg(&mut io)?;
            let mut buf = vec![0u8; MAX_NOISE_MSG];
            if h.read_message(&m3, &mut buf).is_err() {
                self.policy.pair_failed();
                return Err(Error::Rejected);
            }
            let peer = key32(h.get_remote_static())?;
            (h, peer, Mode::Pair)
        } else {
            let params = NOISE_IK.parse().map_err(|e: snow::Error| Error::Crypto(e.to_string()))?;
            let mut h = snow::Builder::new(params).local_private_key(self.key.secret()).prologue(&pro).build_responder()?;
            hs_read(&mut h, &mut io)?;
            let peer = key32(h.get_remote_static())?;
            if !self.policy.is_paired(&peer) || !permit.claim() {
                return Err(Error::Rejected);
            }
            hs_write(&mut h, &mut io)?;
            (h, peer, Mode::Session)
        };
        let (sealer, opener) = wire::split(hstate.into_stateless_transport_mode()?);
        Ok(Established { stream: s, sealer, opener, peer, version: chosen, mode })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conn::Request;
    use std::cell::RefCell;
    use std::sync::atomic::AtomicUsize;

    struct NoPolicy;

    impl AgentPolicy for NoPolicy {
        fn pair_code(&self) -> Option<String> {
            None
        }
        fn pair_failed(&self) {}
        fn is_paired(&self, _key: &[u8; 32]) -> bool {
            false
        }
    }

    struct NoHandler;

    impl Handler for NoHandler {
        fn handle(&self, _req: Request) {}
    }

    fn acceptor(opts: Options) -> Arc<Acceptor> {
        Acceptor::new(Keypair::generate().unwrap(), Arc::new(NoPolicy), opts)
    }

    /// A connected loopback pair (client side first).
    fn pair() -> (TcpStream, TcpStream) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let c = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        (c, l.accept().unwrap().0)
    }

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    /// True when the other end of `s` was shut down (EOF or an error within a second).
    fn shut_down(s: &mut TcpStream) -> bool {
        s.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let mut b = [0u8; 1];
        match s.read(&mut b) {
            Ok(0) => true,
            Ok(_) => false,
            Err(e) => !matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut),
        }
    }

    /// RM-FIX-A H3.
    #[test]
    fn accept_errors_are_retried() {
        use io::ErrorKind::*;
        for kind in [WouldBlock, Interrupted, ConnectionAborted, ConnectionReset, TimedOut, Other, OutOfMemory, PermissionDenied] {
            assert!(accept_retry(&io::Error::from(kind)).is_some(), "{kind:?} is retried");
        }
        assert_eq!(accept_retry(&io::Error::from(Interrupted)), Some(Duration::ZERO));
        #[cfg(target_os = "linux")]
        {
            for (errno, what) in [(24, "EMFILE"), (23, "ENFILE"), (105, "ENOBUFS"), (12, "ENOMEM")] {
                assert_eq!(accept_retry(&io::Error::from_raw_os_error(errno)), Some(Duration::from_secs(1)), "{what} waits longer");
            }
            for (errno, what) in [(103, "ECONNABORTED"), (71, "EPROTO"), (100, "ENETDOWN"), (113, "EHOSTUNREACH")] {
                assert_eq!(accept_retry(&io::Error::from_raw_os_error(errno)), Some(Duration::from_millis(100)), "{what} is retried");
            }
            for (errno, what) in [(9, "EBADF"), (22, "EINVAL"), (88, "ENOTSOCK")] {
                assert_eq!(accept_retry(&io::Error::from_raw_os_error(errno)), None, "{what}: the listener is dead");
            }
        }
    }

    /// RM-FIX-A H3: EMFILE, then a good socket: the loop waits, goes on and serves the socket; it stops only on `stop`.
    #[test]
    fn serve_survives_an_accept_error_and_serves_the_next_socket() {
        let acc = acceptor(Options::default());
        let (_client, server) = pair();
        let stop = AtomicBool::new(false);
        let calls = AtomicUsize::new(0);
        let sleeps = RefCell::new(Vec::new());
        let mut server = Some(server);
        let r = acc.serve_with(
            || match calls.fetch_add(1, Ordering::Relaxed) {
                0 => Err(io::Error::from_raw_os_error(24)),
                1 => Ok(server.take().unwrap()),
                _ => {
                    stop.store(true, Ordering::Relaxed);
                    Err(io::Error::from(io::ErrorKind::WouldBlock))
                }
            },
            Arc::new(NoHandler),
            &stop,
            |d| sleeps.borrow_mut().push(d),
        );
        assert!(r.is_ok(), "{r:?}");
        let sleeps = sleeps.into_inner();
        #[cfg(target_os = "linux")]
        assert_eq!(sleeps[0], Duration::from_secs(1), "EMFILE waits 1 s");
        assert!(!sleeps.is_empty() && sleeps.iter().all(|d| !d.is_zero()));
        assert_eq!(acc.gate.handshakes(), 1, "the socket after the error got its handshake slot");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn serve_returns_when_the_listener_is_dead() {
        let acc = acceptor(Options::default());
        let r = acc.serve_with(|| Err(io::Error::from_raw_os_error(9)), Arc::new(NoHandler), &AtomicBool::new(false), |_| {});
        assert!(r.is_err());
    }

    /// RM-FIX-A M3: 2 addresses hold the strangers' pool with silent sockets; a third address still gets in (the oldest silent
    /// socket of a crowded address is shut down), the crowd cannot take the slot back, and the paired key's claim moves it to a
    /// pool of its own.
    #[test]
    fn strangers_cannot_lock_out_a_paired_key() {
        let gate = ConnGate::with_handshake_limits(8, 3, 4, 2);
        let mut socks = Vec::new(); // client ends, to see which got shut down
        let mut held = Vec::new();
        fn admit(gate: &Arc<ConnGate>, socks: &mut Vec<(TcpStream, TcpStream)>, addr: &str) -> Option<Permit> {
            let (c, s) = pair();
            let p = gate.admit_handshake_evictable(ip(addr), &s);
            socks.push((c, s));
            p
        }
        for a in ["10.0.0.1", "10.0.0.1", "10.0.0.2", "10.0.0.2"] {
            held.push(admit(&gate, &mut socks, a).expect("fills the pool"));
        }
        assert_eq!(gate.handshakes(), 4);
        // The attacker's per-address limit still holds.
        assert!(admit(&gate, &mut socks, "10.0.0.1").is_none(), "a third socket from a full address is refused");
        // The paired PC from a third address (not known to the gate) gets in.
        let mut pc = admit(&gate, &mut socks, "10.0.0.3").expect("a third address evicts a silent socket of a crowded one");
        assert_eq!(gate.handshakes(), 4);
        assert!(shut_down(&mut socks[0].0), "the oldest silent socket was shut down");
        // The crowd reconnects at once: it cannot evict the newcomer (the addresses hold 1 + 2 + 1).
        assert!(admit(&gate, &mut socks, "10.0.0.1").is_none(), "an attacker address with one slot does not evict");
        assert!(!shut_down(&mut socks[5].0), "the newcomer is still connected");
        // Its Noise message 1 names a paired key: it leaves the strangers' pool.
        assert!(pc.claim());
        assert_eq!(gate.state().claimed.total, 1);
        // Dropped / evicted permits do not leak slots.
        drop(pc);
        drop(held);
        assert_eq!(gate.handshakes(), 0);
    }

    /// RM-FIX-A M3: the claimed pool is fair the same way (a replayed message 1 from 2 addresses does not hold it).
    #[test]
    fn claimed_handshakes_are_fair_between_addresses() {
        let gate = ConnGate::with_handshake_limits(8, 3, 4, 2);
        let mut keep = Vec::new();
        let mut claimed = Vec::new();
        for a in ["10.0.1.1", "10.0.1.1", "10.0.1.2", "10.0.1.2"] {
            let (c, s) = pair();
            let mut p = gate.admit_handshake_evictable(ip(a), &s).unwrap();
            assert!(p.claim());
            keep.push((c, s));
            claimed.push(p);
        }
        let (_c, s) = pair();
        let mut p = gate.admit_handshake_evictable(ip("10.0.1.3"), &s).expect("the strangers' pool is empty");
        assert!(p.claim(), "a third address evicts the oldest claimed handshake of a crowded one");
        assert!(shut_down(&mut keep[0].0));
        // An evicted permit releases nothing a second time.
        drop(claimed);
        assert_eq!(gate.handshakes(), 1);
        drop(p);
        assert_eq!(gate.handshakes(), 0);
    }

    /// RM-FIX-A M3: a connection that sends no prelude is cut at `prelude_timeout`, not at the handshake budget.
    #[test]
    fn a_silent_connection_is_cut_at_the_prelude_deadline() {
        let opts = Options { prelude_timeout: Duration::from_millis(300), handshake_timeout: Duration::from_secs(10), ..Options::default() };
        let acc = acceptor(opts);
        let (mut client, server) = pair();
        acc.handle(server, Arc::new(NoHandler));
        let t = Instant::now();
        client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut b = [0u8; 1];
        assert!(matches!(client.read(&mut b), Ok(0) | Err(_)));
        assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
        let end = Instant::now() + Duration::from_secs(2);
        while acc.gate.handshakes() > 0 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(acc.gate.handshakes(), 0, "the slot is free again");
    }
}
