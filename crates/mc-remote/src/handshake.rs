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
    Handshake,
    Session,
}

#[derive(Default)]
struct Slots {
    total: usize,
    per_ip: HashMap<IpAddr, usize>,
}

#[derive(Default)]
struct GateState {
    handshakes: Slots,
    sessions: Slots,
    known: HashMap<IpAddr, Instant>,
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
        self.take(ip_key(ip), Kind::Session)
    }

    /// A handshake slot for a new, still unauthenticated connection.
    pub fn admit_handshake(self: &Arc<Self>, ip: IpAddr) -> Option<Permit> {
        self.take(ip_key(ip), Kind::Handshake)
    }

    fn take(self: &Arc<Self>, key: IpAddr, kind: Kind) -> Option<Permit> {
        let mut g = self.state();
        let (limit_total, limit_ip) = match kind {
            Kind::Session => (self.max_total, self.max_per_ip),
            Kind::Handshake => {
                let known = g.known.get(&key).is_some_and(|t| t.elapsed() < KNOWN_TTL) || g.sessions.per_ip.contains_key(&key);
                (self.max_handshakes + if known { KNOWN_RESERVE } else { 0 }, self.max_handshakes_per_ip)
            }
        };
        let slots = if kind == Kind::Session { &mut g.sessions } else { &mut g.handshakes };
        if slots.total >= limit_total || slots.per_ip.get(&key).copied().unwrap_or(0) >= limit_ip {
            return None;
        }
        slots.total += 1;
        *slots.per_ip.entry(key).or_insert(0) += 1;
        Some(Permit { gate: self.clone(), key, kind })
    }

    /// Live sessions.
    pub fn count(&self) -> usize {
        self.state().sessions.total
    }

    /// Handshakes in flight.
    pub fn handshakes(&self) -> usize {
        self.state().handshakes.total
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
        drop(self);
        let p = gate.take(key, Kind::Session)?;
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

impl Drop for Permit {
    fn drop(&mut self) {
        let mut g = self.gate.state();
        let slots = if self.kind == Kind::Session { &mut g.sessions } else { &mut g.handshakes };
        slots.total = slots.total.saturating_sub(1);
        if let Some(n) = slots.per_ip.get_mut(&self.key) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                slots.per_ip.remove(&self.key);
            }
        }
    }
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
        let Some(permit) = self.gate.admit_handshake(peer_addr.ip()) else { return };
        let me = self.clone();
        let _ = std::thread::Builder::new().name("mc-remote-handshake".into()).spawn(move || {
            let Ok(est) = me.handshake(stream) else { return };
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
    pub fn serve(self: &Arc<Self>, listener: &TcpListener, handler: Arc<dyn Handler>, stop: &AtomicBool) -> io::Result<()> {
        listener.set_nonblocking(true)?;
        while !stop.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((s, _)) => self.handle(s, handler.clone()),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(20)),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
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

    fn handshake(&self, s: TcpStream) -> Result<Established> {
        let deadline = Instant::now() + self.opts.handshake_timeout;
        let _ = s.set_nodelay(true);
        let mut io = Timed { s: &s, deadline };
        let mut pre = [0u8; 9];
        io.read_exact(&mut pre)?;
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
            if !self.policy.is_paired(&peer) {
                return Err(Error::Rejected);
            }
            hs_write(&mut h, &mut io)?;
            (h, peer, Mode::Session)
        };
        let (sealer, opener) = wire::split(hstate.into_stateless_transport_mode()?);
        Ok(Established { stream: s, sealer, opener, peer, version: chosen, mode })
    }
}
