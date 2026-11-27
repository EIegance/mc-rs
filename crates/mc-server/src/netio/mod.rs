//! The sockets: the handshake / key exchange / login of `ServerLoginNetworkHandler` and the framing and AES/CFB8 of
//! `RemoteConnection`, so the original client can join this server. Non-blocking; polled once per server tick.

pub mod codec;
pub mod threaded;

use crate::{Net, Server};
use codec::{ConnCodec, Control, Event, Phase, RsaResult};
use mc_net::packets::{ClientReply, Key, PingHost};
use mc_net::packets_gen::{ClientStatus, Disconnect, Handshake};
use mc_net::{In, JString, Out, Packet};
use rsa::pkcs8::EncodePublicKey;
use rsa::RsaPrivateKey;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::Ordering::{Acquire, Release};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// AES/CFB8/NoPadding, the key doubling as the IV (`EncryptionUtils`).
use mc_net::cfb8::Cfb8;

#[derive(PartialEq)]
enum State {
    Login,
    Play,
    Closed,
}

struct Conn {
    stream: TcpStream,
    addr: String,
    /// The accept order of the connection (0 for the first one ever accepted by the listener, never reused): the trace records this number, not
    /// the connection's position in `Listener::conns` (a closed connection is removed from that list, which moves the later ones).
    seq: usize,
    /// The peer's address (`max-connections-per-ip`).
    peer: Option<std::net::IpAddr>,
    state: State,
    /// The framing half (NIO-1): the read buffer, the decryptor, the packet ids of the phase.
    codec: ConnCodec,
    enc: Option<Cfb8>,
    /// The stream is encrypted (inline: `enc` is set; threaded: the writer and the reader were told).
    enc_on: bool,
    /// NIO-2: the threaded transport's half (None: the inline transport, which reads and writes `stream` itself).
    th: Option<threaded::ThConn>,
    name: Option<String>,
    nonce: [u8; 4],
    accepted: bool,
    authenticating: bool,
    ticks: i32,
    /// Bytes to write (already encrypted when encryption is on).
    wbuf: Vec<u8>,
    close_after_flush: bool,
    /// The player's connection number once logged in.
    player: Option<u32>,
    /// The server tick whose login tick this connection has had (`ListenThread.tick` runs once per server tick; the sockets are polled
    /// before and after it).
    counted_tick: i32,
    /// When a connection that was closed from our side (`RemoteConnection.close()`) is dropped for good: two seconds after the close,
    /// unless the client has gone by then (what was queued is written meanwhile; the reader reads no more).
    close_at: Option<Instant>,
    /// When the connection was accepted (`login-timeout`).
    accepted_at: Instant,
    /// When the close began (`close_after_flush` was first seen): [`CLOSE_DEADLINE`] later the connection is dropped whatever is left to write.
    closing_since: Option<Instant>,
    /// Since when the send queue has been non-empty with nothing written ([`WRITE_STALL`]).
    stalled_since: Option<Instant>,
    /// The start of the second the voice frames are counted in, and how many came in it.
    voice_window: (Instant, u32),
}

pub struct Listener {
    listener: TcpListener,
    conns: Vec<Conn>,
    key: Arc<RsaPrivateKey>,
    public_der: Vec<u8>,
    pub motd: String,
    /// Count a login tick on every poll instead of once per server tick (a test that polls without ticking the server).
    pub count_every_poll: bool,
    /// SRV-UPDATE (`serve-client-updates`): the client update of the `updates/` folder. None (the default) is vanilla: the ping answer is the
    /// 1.6 one and the download request's id is a "Bad packet id".
    pub updates: Option<std::sync::Arc<mc_update::server::UpdateServer>>,
    /// `max-connections-per-ip`: the most connections one address may have open at once (0: no limit). Loopback is never limited (a tunnel or
    /// proxy on the same machine forwards every player from it). The connection past the limit is refused with "Too many connections".
    pub max_connections_per_ip: usize,
    /// `login-timeout`: a connection that has not finished its login this long after it was accepted is dropped (zero: off).
    pub login_timeout: Duration,
    /// Whether loopback addresses count for `max_connections_per_ip` as well (false: they never do; a test sets it).
    pub limit_loopback: bool,
    /// `server-hardening` (the dedicated server sets it): a loopback address is still exempt from the per-address limits and the throttle, but its connections in the login
    /// phase count for `max_pending_logins` (a local tunnel or proxy agent makes every player a loopback one: one client could open connections without end).
    pub cap_loopback_pending: bool,
    /// A record of what the ticks applied (poll, connection, event, id, hash of the packet, tick tag): None (the default) records nothing.
    pub trace: Option<Vec<TraceRow>>,
    /// Audit #6 (threaded transport): the milliseconds a non-loopback address must wait between two connections (0: no throttle).
    pub throttle_ms: u64,
    /// `max-pending-logins`: connections in the login phase the listener holds in all (0: no cap; loopback is exempt unless `limit_loopback`).
    pub max_pending_logins: usize,
    /// `max-pending-per-ip`: connections in the login phase one address (IPv6: one /64) may hold (0: no cap).
    pub max_pending_per_ip: usize,
    /// [`WRITE_STALL`]: how long a client may read nothing of its queue (threaded transport; connections made after the change; a test shortens it).
    pub write_stall: Duration,
    /// NIO-2: the threaded transport (None: inline).
    th: Option<threaded::ThListener>,
    /// The inline transport's doorbell (the console thread rings it while the server is paused; the sockets are polled on a timer there).
    bell: Arc<threaded::Wake>,
    polls: u64,
    /// The accept order of the next connection (see [`Conn::seq`]).
    next_seq: usize,
}

/// How the sockets are served (NIO-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IoMode {
    /// Every read, decode, encode and write happens inside [`Listener::poll_at`] on the calling thread: the behaviour of the port before NIO-2
    /// (the default of [`Listener::bind`]; the goldens and the parity tests run on it).
    Inline,
    /// I/O threads read, decode, encode and write; the tick only drains what was decoded (`docs/decisions/pending/net-io-off-tick.md`).
    Threaded,
}

impl IoMode {
    /// `MC_NETIO` overrides the setting: `threaded` / `inline` (any case); anything else (or unset) leaves the choice to the setting.
    pub fn env_override() -> Option<Self> {
        Self::parse_override(std::env::var("MC_NETIO").ok().as_deref())
    }

    /// [`Self::env_override`] of a given value of `MC_NETIO` (None: unset).
    pub fn parse_override(value: Option<&str>) -> Option<Self> {
        match value {
            Some(v) if v.eq_ignore_ascii_case("threaded") => Some(IoMode::Threaded),
            Some(v) if v.eq_ignore_ascii_case("inline") => Some(IoMode::Inline),
            _ => None,
        }
    }

    /// The transport for the setting `threads` and a given `MC_NETIO` value: the override wins, else the setting.
    pub fn choose(threads: bool, env: Option<&str>) -> Self {
        Self::parse_override(env).unwrap_or(if threads { IoMode::Threaded } else { IoMode::Inline })
    }

    /// The transport of a server whose `network-io-threads` setting is `threads` (NIO-3): `MC_NETIO` first, else the setting.
    pub fn for_setting(threads: bool) -> Self {
        Self::choose(threads, std::env::var("MC_NETIO").ok().as_deref())
    }

    /// `MC_NETIO=threaded` selects the threaded transport, anything else the inline one (what [`Listener::bind`] uses: tests and the goldens stay inline).
    pub fn from_env() -> Self {
        Self::env_override().unwrap_or(IoMode::Inline)
    }
}

/// One applied [`Event`] of [`Listener::trace`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceRow {
    pub poll: u64,
    /// The connection's accept order (the first connection the listener accepted is 0).
    pub conn: usize,
    /// "frame", "unparsed", "fail" or "updater".
    pub kind: &'static str,
    pub id: u8,
    /// FNV-1a of the packet (`raw`), 0 for an event without one.
    pub hash: u64,
    /// The tick the packet is queued for.
    pub tag: i32,
}

fn fnv(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf29ce484222325u64, |h, &x| (h ^ u64::from(x)).wrapping_mul(0x100000001b3))
}

fn frame(p: &dyn Packet) -> Vec<u8> {
    let mut o = Out::new();
    p.write(&mut o).expect("a server packet encodes");
    let mut v = vec![p.id()];
    v.extend_from_slice(&o.buf);
    v
}

/// Reads the body of a packet the registry made for its id (`raw`: id, then body).
fn parse<T: Packet + Default>(raw: &[u8]) -> T {
    let mut p = T::default();
    p.read(&mut In::new(&raw[1..])).expect("parsed once already");
    p
}

/// The play-state packets the server's tick handles (`queue_incoming`); every other id is ignored with a note. The list is
/// the handler's own dispatch ([`crate::handler::HANDLED_IDS`]), so the two cannot drift: 202 (player abilities, flying) was
/// once missing from a separate list here and was dropped on a live server.
pub fn is_queued(id: u8) -> bool {
    crate::handler::HANDLED_IDS.contains(&id)
}

/// The ids a client may send (`Packet.register(id, s2c, c2s, ..)` with `c2s`): any other id is "Bad packet id", an exception of the reader.
const C2S: [u8; 33] = [0, 1, 2, 3, 7, 9, 10, 11, 12, 13, 14, 15, 16, 18, 19, 27, 101, 102, 106, 107, 108, 130, 202, 203, 204, 205, 244, 245, 248, 250, 252, 254, 255];

/// The ids the login state handles (`handle`'s `State::Login` arms): any other id is "Protocol error" there, so its body is not parsed.
const LOGIN_IDS: [u8; 7] = [1, 2, 108, 205, 250, 252, 254];

/// The most bytes that may wait unwritten in a connection's send buffer (`RemoteConnection`: `sendQueueSize > 2097152` is
/// "disconnect.overflow"). Measured after the socket was written to, so a burst that a reading client takes at once does not count.
pub const MAX_PENDING_SEND: usize = 2 * 1024 * 1024;
/// ROBUST-NET (transport hardening, no gameplay): the most a connection is read per poll (a sender that is faster than the decryption cannot pin the
/// tick thread; the rest waits in the socket for the next poll, about 1 ms later).
pub const MAX_READ_PER_POLL: usize = 64 * 1024;
/// The most decrypted bytes a connection may have read and not parsed. Every client packet is at most about 33 KB, so a buffer past this is a
/// connection that sends junk faster than it is parsed, or a partial packet that never ends: it is dropped.
pub const MAX_READ_BUFFER: usize = 256 * 1024;
/// A closing connection (`close_after_flush`) is dropped this long after the close even when its client does not read what is left to send.
pub const CLOSE_DEADLINE: Duration = Duration::from_secs(5);
/// A connection whose client has read nothing of a non-empty send queue for this long is dropped (a client that stopped reading; the 2 MB
/// queue limit alone never fires for one that is sent little).
pub const WRITE_STALL: Duration = Duration::from_secs(30);
/// Voice frames of the TCP fallback (packet 248) one connection may send a second (a talking client sends 50, the relay's own ceiling is 150).
pub const MAX_VOICE_FRAMES_PER_SEC: u32 = 200;
/// The defaults of `max-connections-per-ip` and `login-timeout` (generous: a LAN behind one address, a slow modem).
pub const DEFAULT_MAX_CONNECTIONS_PER_IP: usize = 32;
pub const DEFAULT_LOGIN_TIMEOUT_SECS: u64 = 60;
/// The defaults of `max-pending-logins` and `max-pending-per-ip`: connections that have not finished their login (a ping counts until it closes), in all and
/// per address (an IPv6 address by its /64, see [`threaded::addr_key`]); 0 is no cap. Both transports apply them; loopback is exempt like for
/// `max-connections-per-ip`. The per-address cap leaves room for a classroom or a household behind one address logging in together; the total is
/// well above what a slowloris from a few addresses can hold, and a slot is freed by `login-timeout` (60 s).
pub const DEFAULT_MAX_PENDING_LOGINS: usize = 256;
pub const DEFAULT_MAX_PENDING_PER_ADDR: usize = 16;
/// The longest a paused server (`pause-when-empty-seconds`) waits between two polls of inline sockets: a login waits this long at most.
pub const INLINE_IDLE_POLL: Duration = Duration::from_millis(100);
/// The capacity a player's outbox keeps after a write (a chunk burst's larger buffer is let go).
const OUTBOX_KEEP: usize = 256 * 1024;

/// The most packets (and bytes) a player may have waiting for the tick's handler; a client that sends faster than the 1001 a tick the
/// handler reads is "disconnect.overflow" (a valid client sends a few dozen a tick).
pub const MAX_QUEUED_PACKETS: usize = 4096;
pub const MAX_QUEUED_BYTES: usize = 1024 * 1024;
/// Threaded transport: the events of one connection the tick applies in one poll (the rest waits for the next).
pub const MAX_DRAIN_PER_POLL: usize = 4096;

/// `StringUtils.stripFormatting`: every `\u00A7` followed by one of `0-9 a-f k-o r` (any case) is cut out.
pub fn strip_formatting(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\u{a7}' && i + 1 < chars.len() && matches!(chars[i + 1].to_ascii_lowercase(), '0'..='9' | 'a'..='f' | 'k'..='o' | 'r') {
            i += 2;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// Whether a send queue has been non-empty with nothing written for `limit` (`since` is where the stall began: reset when the queue is empty or
/// something was written).
fn write_stalled(since: &mut Option<Instant>, now: Instant, queue_empty: bool, written: usize, limit: Duration) -> bool {
    if queue_empty || written > 0 {
        *since = None;
        return false;
    }
    now.duration_since(*since.get_or_insert(now)) >= limit
}

/// Whether a closing connection that still has bytes to write has been closing for `limit`.
fn close_expired(since: &mut Option<Instant>, now: Instant, queue_empty: bool, limit: Duration) -> bool {
    if queue_empty {
        *since = None;
        return false;
    }
    now.duration_since(*since.get_or_insert(now)) >= limit
}

fn who(c: &Conn) -> &str {
    c.name.as_deref().unwrap_or(&c.addr)
}

impl Listener {
    pub fn bind(host: &str, port: u16, motd: &str) -> std::io::Result<Self> {
        Self::bind_with(host, port, motd, IoMode::from_env())
    }

    pub fn bind_with(host: &str, port: u16, motd: &str, mode: IoMode) -> std::io::Result<Self> {
        let listener = TcpListener::bind((host, port))?;
        listener.set_nonblocking(mode == IoMode::Inline)?;
        let key = RsaPrivateKey::new(&mut rand::thread_rng(), 1024).expect("an RSA key");
        let public_der = key.to_public_key().to_public_key_der().expect("the public key encodes").as_bytes().to_vec();
        let th = if mode == IoMode::Threaded { Some(threaded::ThListener::start(&listener)?) } else { None };
        Ok(Self { listener, conns: Vec::new(), key: Arc::new(key), public_der, motd: motd.to_string(), count_every_poll: false, updates: None, max_connections_per_ip: DEFAULT_MAX_CONNECTIONS_PER_IP, login_timeout: Duration::from_secs(DEFAULT_LOGIN_TIMEOUT_SECS), limit_loopback: false, cap_loopback_pending: false, trace: None, throttle_ms: 0, max_pending_logins: DEFAULT_MAX_PENDING_LOGINS, max_pending_per_ip: DEFAULT_MAX_PENDING_PER_ADDR, write_stall: WRITE_STALL, th, bell: Arc::new(threaded::Wake::default()), polls: 0, next_seq: 0 })
    }

    /// Sets `max-pending-logins` and `max-pending-per-ip` (0: no cap) at once, also on the threaded accept thread (which would otherwise learn them at the
    /// next poll).
    pub fn set_pending_caps(&mut self, total: usize, per_ip: usize) {
        self.max_pending_logins = total;
        self.max_pending_per_ip = per_ip;
        if let Some(th) = &self.th {
            th.acc.max_pending.store(total, Release);
            th.acc.max_pending_per_ip.store(per_ip, Release);
        }
    }

    pub fn mode(&self) -> IoMode {
        if self.th.is_some() {
            IoMode::Threaded
        } else {
            IoMode::Inline
        }
    }

    /// The connections the listener holds now (those that ended are gone after the poll that saw them end).
    pub fn connection_count(&self) -> usize {
        self.conns.len()
    }

    /// The decrypted bytes the connections have read and not parsed (bounded: [`MAX_READ_BUFFER`]).
    pub fn read_buffered(&self) -> usize {
        self.conns.iter().map(|c| c.codec.buffered()).sum()
    }

    /// The port the listener is bound to (the one the OS gave for port 0).
    pub fn local_port(&self) -> u16 {
        self.listener.local_addr().map_or(0, |a| a.port())
    }

    fn send(c: &mut Conn, p: &dyn Packet) {
        Self::send_raw(c, frame(p));
    }

    fn send_raw(c: &mut Conn, mut bytes: Vec<u8>) {
        if let Some(th) = &c.th {
            return th.out(bytes);
        }
        if let Some(e) = &mut c.enc {
            e.encrypt(&mut bytes);
        }
        c.wbuf.extend_from_slice(&bytes);
    }

    fn disconnect(c: &mut Conn, reason: &str) {
        crate::slog!("Disconnecting {}: {reason}", who(c));
        Self::send(c, &Disconnect { reason: JString::from(reason) });
        c.close_after_flush = true;
    }

    /// Reads what the sockets have, runs the login state machines and queues the packets of logged-in players for the
    /// handler of the next server tick; writes what the players were sent.
    pub fn poll(&mut self, server: &mut Server) {
        let next_tick = server.net().ticks + 1;
        self.poll_at(server, next_tick);
    }

    /// The wait between two server ticks: the sockets are polled about every millisecond until `until`, and `between` runs after each
    /// poll (a client answers its keep-alives there in a test). A packet read in the wait is queued for the next tick, as a poll between
    /// ticks always is; only its arrival time is closer to the truth (see `Net::keepalive_answered`).
    pub fn poll_until(&mut self, server: &mut Server, until: Instant, mut between: impl FnMut()) {
        loop {
            self.poll(server);
            between();
            let now = Instant::now();
            if now >= until {
                return;
            }
            let d = (until - now).min(Duration::from_millis(1));
            match &self.th {
                // (the I/O threads ring the doorbell when a packet is waiting)
                Some(th) => th.wake.wait(d),
                None => std::thread::sleep(d),
            }
        }
    }

    /// The doorbell a paused server sleeps on (`pause-when-empty-seconds`): the I/O threads ring it when a packet or a connection arrives (the threaded
    /// transport); whoever else wants the server awake (the console thread) rings it too.
    pub fn doorbell(&self) -> Arc<threaded::Wake> {
        self.th.as_ref().map_or_else(|| self.bell.clone(), |th| th.wake.clone())
    }

    /// A paused server's wait: until the doorbell rings or `d` has passed. The inline transport has no doorbell for its sockets, so it is polled at least
    /// every [`INLINE_IDLE_POLL`].
    pub fn wait_idle(&self, d: Duration) {
        match &self.th {
            Some(th) => th.wake.wait(d),
            None => self.bell.wait(d.min(INLINE_IDLE_POLL)),
        }
    }

    /// [`Listener::poll`] with the tick the packets read are queued for: the next one between ticks; inside a tick's connection phase
    /// (the integrated server's `ListenThread.tick()`) the tick that is running, whose handlers come right after.
    pub fn poll_at(&mut self, server: &mut Server, next_tick: i32) {
        // VOICE: the relay's frames for listeners on the TCP fallback go to their outboxes before the sockets are written (nothing with voice off)
        server.net().voice_pump();
        self.polls += 1;
        if self.th.is_some() {
            return self.poll_threaded(server, next_tick);
        }
        while let Ok((mut stream, a)) = self.listener.accept() {
            let _ = stream.set_nonblocking(true);
            let _ = stream.set_nodelay(true);
            if self.refuse_for_limit(&mut stream, a.ip()) {
                continue;
            }
            let seq = self.take_seq();
            self.conns.push(Self::new_conn(seq, stream, a, None));
        }
        let mut conns = std::mem::take(&mut self.conns);
        let mut trace = self.trace.take();
        for c in conns.iter_mut() {
            self.service(c, (c.seq, self.polls), server, next_tick, &mut trace);
        }
        self.trace = trace;
        self.conns = conns;
        self.reap(server);
    }

    /// `max-connections-per-ip`: the connection past the limit is refused with "Too many connections" (best effort: the 255 in the clear, then the
    /// socket is dropped; no `Conn` is made for it).
    fn refuse_for_limit(&self, stream: &mut TcpStream, ip: std::net::IpAddr) -> bool {
        // (inline: the pending-login caps; the threaded transport's accept thread has applied them already, counting from the accept)
        let capped_lo = self.cap_loopback_pending && ip.is_loopback() && !self.limit_loopback;
        if self.th.is_none() && (self.limit_loopback || !ip.is_loopback() || capped_lo) {
            let key = threaded::addr_key(ip);
            let pending = |c: &&Conn| c.state == State::Login;
            let total = self.conns.iter().filter(pending).count();
            let mine = self.conns.iter().filter(pending).filter(|c| c.peer.map(threaded::addr_key) == Some(key)).count();
            if (!capped_lo && self.max_pending_per_ip > 0 && mine >= self.max_pending_per_ip) || (self.max_pending_logins > 0 && total >= self.max_pending_logins) {
                eprintln!("{ip} refused: too many connections that have not logged in");
                let _ = stream.write(&frame(&Disconnect { reason: JString::from("Too many connections") }));
                return true;
            }
        }
        if self.max_connections_per_ip > 0 && (self.limit_loopback || !ip.is_loopback()) && self.conns.iter().filter(|c| c.peer == Some(ip) && c.state != State::Closed).count() >= self.max_connections_per_ip {
            eprintln!("{ip} refused: too many connections from this address");
            let _ = stream.write(&frame(&Disconnect { reason: JString::from("Too many connections") }));
            return true;
        }
        false
    }

    fn take_seq(&mut self) -> usize {
        self.next_seq += 1;
        self.next_seq - 1
    }

    fn new_conn(seq: usize, stream: TcpStream, a: std::net::SocketAddr, th: Option<threaded::ThConn>) -> Conn {
        Conn {
            peer: Some(a.ip()),
            stream,
            addr: a.to_string(),
            seq,
            state: State::Login,
            codec: ConnCodec::new(Instant::now()),
            enc: None,
            enc_on: false,
            th,
            name: None,
            nonce: [0; 4],
            accepted: false,
            authenticating: false,
            ticks: 0,
            wbuf: Vec::new(),
            close_after_flush: false,
            player: None,
            counted_tick: -1,
            close_at: None,
            accepted_at: Instant::now(),
            closing_since: None,
            stalled_since: None,
            voice_window: (Instant::now(), 0),
        }
    }

    /// The threaded transport's poll: the connections the accept thread queued join the list (in accept order), then each connection's queue is
    /// drained in list order, then the login tick and the hand-off of what the players were sent, as `service` does inline.
    fn poll_threaded(&mut self, server: &mut Server, next_tick: i32) {
        self.intake();
        let mut conns = std::mem::take(&mut self.conns);
        let mut trace = self.trace.take();
        for c in conns.iter_mut() {
            self.service_threaded(c, (c.seq, self.polls), server, next_tick, &mut trace);
        }
        self.trace = trace;
        self.conns = conns;
        self.reap(server);
    }

    /// Takes the connections the accept thread queued: the per-address limit, then the connection's threads.
    fn intake(&mut self) {
        let Some(th) = &self.th else { return };
        th.acc.throttle_ms.store(self.throttle_ms, Release);
        th.acc.limit_loopback.store(self.limit_loopback, Release);
        th.acc.cap_loopback.store(self.cap_loopback_pending, Release);
        th.acc.max_pending.store(self.max_pending_logins, Release);
        th.acc.max_pending_per_ip.store(self.max_pending_per_ip, Release);
        th.acc.stall_ms.store(self.write_stall.as_millis() as u64, Release);
        for (mut stream, a, counted) in th.acc.take_new() {
            if self.refuse_for_limit(&mut stream, a.ip()) {
                if counted {
                    th.acc.release(a.ip());
                }
                continue;
            }
            match threaded::spawn_conn(&stream, &a.to_string(), th, self.key.clone(), self.updates.is_some(), counted.then(|| a.ip())) {
                Ok(tc) => {
                    let seq = self.next_seq;
                    self.next_seq += 1;
                    self.conns.push(Self::new_conn(seq, stream, a, Some(tc)));
                }
                Err(e) => {
                    eprintln!("{a} refused: no threads for the connection ({e})");
                    if counted {
                        th.acc.release(a.ip());
                    }
                }
            }
        }
    }

    /// Test hook (threaded transport): takes the queued connections and returns when the accept thread and every reader are idle (blocked in a
    /// read with nothing left to frame, or at a gate), checked twice. A test that knows how many bytes it sent also waits for
    /// [`Listener::bytes_read`]. Inline: returns at once.
    pub fn settle(&mut self, timeout: Duration) -> bool {
        if self.th.is_none() {
            return true;
        }
        let deadline = Instant::now() + timeout;
        let mut rounds = 0;
        loop {
            self.intake();
            let quiet = self.th.as_ref().is_some_and(|t| t.acc.is_empty()) && self.conns.iter().all(|c| c.th.as_ref().is_none_or(|t| t.sh.idle.load(Acquire) || t.sh.eof.load(Acquire)));
            rounds = if quiet { rounds + 1 } else { 0 };
            if rounds >= 2 {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Test hook (threaded transport): the raw bytes the reader of connection `idx` (list order) has read and framed.
    pub fn bytes_read(&self, idx: usize) -> u64 {
        self.conns.get(idx).and_then(|c| c.th.as_ref()).map_or(0, |t| t.sh.read_total.load(Acquire))
    }

    /// Test hook (threaded transport): the raw bytes the reader of the connection with accept number `seq` ([`TraceRow::conn`]) has read and framed;
    /// None when that connection is no longer in the list (let go of) or the transport is inline. Unlike [`Listener::bytes_read`] it does not shift when
    /// an earlier connection was reaped.
    pub fn bytes_read_by_seq(&self, seq: usize) -> Option<u64> {
        self.conns.iter().find(|c| c.seq == seq).and_then(|c| c.th.as_ref()).map(|t| t.sh.read_total.load(Acquire))
    }

    /// Test hook (threaded transport): every connection's writer has written all the bytes the tick handed it (a test that reads the clients' side
    /// after a poll waits for this, instead of for a sleep that a loaded machine stretches). Inline: true (the poll wrote them itself).
    pub fn writers_drained(&self) -> bool {
        self.conns.iter().all(|c| c.th.as_ref().is_none_or(|t| t.sh.pending.load(Acquire) == 0))
    }

    /// Test hook (threaded transport): the writer's view of connection `idx`: bytes handed and not written, the state it reported, whether its
    /// reader is idle.
    pub fn debug_state(&self, idx: usize) -> String {
        match self.conns.get(idx).and_then(|c| c.th.as_ref()) {
            Some(t) => format!("pending {} w_state {} idle {} eof {} queued {}", t.sh.pending.load(Acquire), t.sh.w_state.load(Acquire), t.sh.idle.load(Acquire), t.sh.eof.load(Acquire), t.sh.queued()),
            None => "no such threaded connection".to_string(),
        }
    }

    /// Test hook (threaded transport): the accept thread panics at the next connection it takes (and must go on accepting).
    pub fn test_panic_accept_thread(&self) {
        if let Some(th) = &self.th {
            th.acc.fail_next.store(true, Release);
        }
    }

    /// Test hook: how many times the accept thread panicked and was restarted.
    pub fn accept_panics(&self) -> usize {
        self.th.as_ref().map_or(0, |t| t.acc.panics.load(Acquire))
    }

    /// Test hook: the I/O threads alive (readers, writers).
    pub fn io_threads(&self) -> usize {
        self.th.as_ref().map_or(0, |t| t.live_threads())
    }

    /// Test hook: the events waiting in the queue of connection `idx`.
    pub fn queued_events(&self, idx: usize) -> usize {
        self.conns.get(idx).and_then(|c| c.th.as_ref()).map_or(0, |t| t.sh.queued())
    }

    /// The end of the server (threaded transport): no more connections are accepted, every connection is told to close, and the writers get
    /// `timeout` to send what is queued (the "Server closed" kicks). Returns whether every I/O thread ended.
    pub fn shutdown(&mut self, timeout: Duration) -> bool {
        let Some(th) = &mut self.th else { return true };
        th.stop();
        for c in self.conns.iter_mut() {
            if let Some(t) = &mut c.th {
                t.close();
            }
        }
        let deadline = Instant::now() + timeout;
        while self.th.as_ref().is_some_and(|t| t.live_threads() > 0) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(2));
        }
        for c in self.conns.iter() {
            Self::abort(c);
        }
        self.conns.clear();
        let end = Instant::now() + Duration::from_millis(500);
        while self.th.as_ref().is_some_and(|t| t.live_threads() > 0) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(2));
        }
        self.th.as_ref().is_none_or(|t| t.live_threads() == 0)
    }

    /// Writes what the players were sent since the last poll (the integrated server calls it at the end of its tick: the packets the
    /// tick made go out at once, not with the next tick's poll).
    pub fn flush(&mut self, server: &mut Server) {
        let mut conns = std::mem::take(&mut self.conns);
        for c in conns.iter_mut() {
            Self::write_out(c, server);
        }
        self.conns = conns;
        self.reap(server);
    }

    /// Writes what the player on connection `conn` was sent so far (the mid-tick flush, [`Net::flush_now`]); the other connections and the
    /// ones that ended wait for the tick's [`Listener::flush`].
    pub fn flush_player(&mut self, net: &mut Net, conn: u32) {
        for c in self.conns.iter_mut().filter(|c| c.player == Some(conn)) {
            Self::write_out_net(c, net);
        }
    }

    /// The connections that ended: a player still in the game is let go of (`onDisconnect`).
    fn reap(&mut self, server: &mut Server) {
        let mut conns = std::mem::take(&mut self.conns);
        for c in conns.iter_mut().filter(|c| c.state == State::Closed) {
            // a connection that ends while its player is in the game: onDisconnect
            if let Some(eid) = c.player.take() {
                let net = server.net();
                if let Some(idx) = net.players.iter().position(|p| p.conn == eid) {
                    let t = net.ticks;
                    server.lost_connection(idx, t);
                }
                server.net().drop_departed(eid);
            }
        }
        conns.retain(|c| c.state != State::Closed);
        self.conns = conns;
    }

    /// The reader of `RemoteConnection` met an exception (a bad packet id, a string too long, a read timeout ...): the connection is closed
    /// at once, with no packet to the client.
    fn fail(c: &mut Conn, why: &str) {
        crate::slog!("{} lost connection: Internal exception: {why}", who(c));
        c.state = State::Closed;
        Self::abort(c);
    }

    /// The connection ends at once when the tick lets go of it (threaded transport: the socket is shut down, not left to its writer).
    fn abort(c: &Conn) {
        if let Some(th) = &c.th {
            th.sh.abort.store(true, Release);
        }
    }

    fn service(&self, c: &mut Conn, at: (usize, u64), server: &mut Server, next_tick: i32, trace: &mut Option<Vec<TraceRow>>) {
        let mut buf = [0u8; 8192];
        let mut read_now = 0usize;
        // ROBUST-NET: a closing connection reads no more into its buffer (what arrives is thrown away, so the client's socket does not reset
        // and cut the kick message short), and no connection is read past [`MAX_READ_PER_POLL`] bytes in one poll
        while read_now < MAX_READ_PER_POLL {
            match c.stream.read(&mut buf) {
                Ok(0) => {
                    c.state = State::Closed;
                    crate::slog!("{} lost connection", who(c));
                    return;
                }
                Ok(n) if c.close_after_flush => {
                    read_now += n;
                }
                Ok(n) => {
                    read_now += n;
                    c.codec.feed(&buf[..n], Instant::now());
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => {
                    c.state = State::Closed;
                    crate::slog!("{} lost connection: {e}", who(c));
                    return;
                }
            }
        }
        // (`socket.setSoTimeout(30000)`: a connection that sends nothing for 30 s is dropped)
        if c.codec.last_data().elapsed() > Duration::from_secs(30) && !c.close_after_flush {
            Self::fail(c, "java.net.SocketTimeoutException: Read timed out");
            return;
        }
        // the inline transport applies each event of the codec as it comes (a gate is answered before the next packet is framed)
        let now = Instant::now();
        while !c.close_after_flush && c.state != State::Closed {
            let Some(ev) = c.codec.next(now, &self.key, self.updates.is_some()) else { break };
            self.apply(c, at, server, next_tick, ev, trace);
            if c.codec.is_gated() {
                if c.close_after_flush || c.state == State::Closed {
                    c.codec.resume(Control::Stop);
                } else {
                    c.codec.resume(Control::Resume { phase: if c.state == State::Play { Phase::Play } else { Phase::Login }, decrypt: None });
                }
            }
        }
        // ROBUST-NET: bytes that wait unparsed past the limit are no packet a client sends
        if c.codec.buffered() > MAX_READ_BUFFER && c.state != State::Closed && !c.close_after_flush {
            Self::fail(c, "java.io.IOException: receive buffer overflow");
            return;
        }
        self.login_tick(c, server);
        Self::write_out(c, server);
    }

    /// The threaded transport's end of [`Listener::write_out_net`]: what the writer thread reported, what the tick sees of a writer that is stuck inside a
    /// send call (a client that reads nothing: there is no send timeout, so the tick decides and shuts the socket down), and the close once the tick asked
    /// for it. Returns true when the connection ended.
    fn th_flush(c: &mut Conn) -> bool {
        use threaded::{W_DONE, W_ERROR, W_OVERFLOW, W_STALLED};
        let Some(th) = &mut c.th else { return false };
        let mut state = th.sh.w_state.load(Acquire);
        if state == threaded::W_OK {
            // (what the writer cannot report itself because it is blocked in `write`)
            if let Some(blocked) = th.sh.writing_for() {
                if blocked >= th.sh.stall {
                    state = W_STALLED;
                } else if !c.close_after_flush && blocked >= threaded::WRITE_BLOCKED && th.sh.pending.load(Acquire) > MAX_PENDING_SEND {
                    state = W_OVERFLOW;
                }
            }
            if state == threaded::W_OK && c.close_after_flush {
                // (a close does not wait for a client that never reads what is left)
                let since = *c.closing_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= CLOSE_DEADLINE && th.sh.pending.load(Acquire) > 0 {
                    state = W_DONE;
                }
            }
        }
        match state {
            W_OVERFLOW => {
                // `RemoteConnection.send`: a queue past 2 MB is "disconnect.overflow"; the client does not read, so nothing more is sent to it
                crate::slog!("{} lost connection: disconnect.overflow", who(c));
                c.state = State::Closed;
                Self::abort(c);
            }
            W_STALLED => {
                eprintln!("{} lost connection: the client stopped reading", who(c));
                c.state = State::Closed;
                Self::abort(c);
            }
            W_ERROR => {
                c.state = State::Closed;
                Self::abort(c);
            }
            // (`close()`: the writer sent the queue and waited for the client or 2 s)
            W_DONE => {
                c.state = State::Closed;
                // (the deadline passed with bytes unsent: the socket must be shut down, the writer may be blocked)
                Self::abort(c);
            }
            _ => {
                if c.close_after_flush {
                    th.close();
                }
            }
        }
        c.state == State::Closed
    }

    /// Moves the codec's phase (inline: here; threaded: the reader thread applies it when it next looks at its mailbox).
    fn set_phase(c: &mut Conn, phase: Phase) {
        match &mut c.th {
            Some(th) => th.ctrl(Control::SetPhase(phase)),
            None => c.codec.set_phase(phase),
        }
    }

    /// The tick's answer at a gate (or the decryptor switch).
    fn resume(c: &mut Conn, ctrl: Control) {
        match &mut c.th {
            Some(th) => th.ctrl(ctrl),
            None => c.codec.resume(ctrl),
        }
    }

    /// One poll of one connection on the threaded transport: its queue is drained (what the inline `service` did as it read), then the login tick
    /// and the hand-off of its outbox.
    fn service_threaded(&self, c: &mut Conn, at: (usize, u64), server: &mut Server, next_tick: i32, trace: &mut Option<Vec<TraceRow>>) {
        use threaded::Item;
        // (the writer's own verdict first: when it cut a client off ("disconnect.overflow", "stopped reading") the reader's end of the stream that follows
        // must not be what the log says)
        if c.state != State::Closed && c.th.as_ref().is_some_and(|t| matches!(t.sh.w_state.load(Acquire), threaded::W_OVERFLOW | threaded::W_STALLED)) && Self::th_flush(c) {
            return;
        }
        if let Some(th) = &c.th {
            th.wake_reader_if_due();
        }
        let mut applied = 0usize;
        while applied < MAX_DRAIN_PER_POLL && c.state != State::Closed {
            let Some(item) = c.th.as_ref().and_then(|t| t.sh.pop(applied == 0)) else { break };
            applied += 1;
            match item {
                Item::Ev { ev, gate } => {
                    if c.close_after_flush {
                        // (a closing connection handles nothing more: the rest is thrown away)
                        continue;
                    }
                    if let Some(th) = &mut c.th {
                        th.gate_answered = false;
                    }
                    // (a login-phase gate the connection has outlived: the codec ran ahead of the login the tick did meanwhile; bytes that came
                    // after the login are the play state's, which the codec frames on `Resume`)
                    let stale = matches!(ev, Event::Unparsed { .. }) && c.state == State::Play;
                    if stale {
                        // (the login's `SetPhase` already let the reader frame the id again: no answer to this gate)
                        if let Some(th) = &mut c.th {
                            th.gate_answered = true;
                        }
                    } else {
                        self.apply(c, at, server, next_tick, ev, trace);
                    }
                    if gate && !c.th.as_ref().is_some_and(|t| t.gate_answered) {
                        let ctrl = if c.close_after_flush || c.state == State::Closed { Control::Stop } else { Control::Resume { phase: if c.state == State::Play { Phase::Play } else { Phase::Login }, decrypt: None } };
                        Self::resume(c, ctrl);
                    }
                }
                // (no `abort` for the end of the stream or a socket error: what was handed to the writer is still written for a moment, as the inline
                // transport wrote it at once; a pinger that half-closes after its request still gets the answer)
                Item::Eof => {
                    crate::slog!("{} lost connection", who(c));
                    c.state = State::Closed;
                }
                Item::Io(e) => {
                    crate::slog!("{} lost connection: {e}", who(c));
                    c.state = State::Closed;
                }
                Item::Timeout => Self::fail(c, "java.net.SocketTimeoutException: Read timed out"),
            }
        }
        if c.state == State::Closed {
            return;
        }
        self.login_tick(c, server);
        Self::write_out(c, server);
    }

    /// The login clock and the acceptance of a connection in the login state (`ListenThread.tick`), after its packets were handled.
    fn login_tick(&self, c: &mut Conn, server: &mut Server) {
        // (a handler that disconnected is off the listener's list: it is not ticked again)
        if c.state == State::Login && !c.close_after_flush {
            // (`ListenThread.tick`: once per server tick)
            let tick_now = server.net().ticks;
            let first = self.count_every_poll || tick_now != c.counted_tick;
            c.counted_tick = tick_now;
            if first {
                c.ticks += 1;
            }
            if c.accepted && !c.close_after_flush {
                c.accepted = false;
                let net = server.net();
                let ip = c.addr.rsplit_once(':').map_or(c.addr.clone(), |(h, _)| h.to_string());
                let Some(name) = c.name.clone() else {
                    // a client status before any handshake: `canLogin(address, null)` throws, `ListenThread.tick` disconnects
                    crate::slog!("Failed to handle packet for {}: java.lang.NullPointerException", c.addr);
                    Self::disconnect(c, "Internal server error");
                    return;
                };
                if let Some(reason) = net.can_login(&ip, &name) {
                    Self::disconnect(c, &reason);
                } else {
                    // PlayerManager.createForLogin: a player of that name (ignoring case) already in the game is let go of first
                    server.kick_same_name(&name, "You logged in from another location");
                    crate::slog!("{name} [{}] logged in", c.addr);
                    let idx = server.login(&name);
                    // (ServerPlayerEntity.getIp: the address of the connection)
                    server.net().players[idx].ip = Some(ip);
                    c.player = Some(server.net().players[idx].conn);
                    c.state = State::Play;
                    Self::set_phase(c, Phase::Play);
                    if let Some(th) = &mut c.th {
                        th.release_pending();
                    }
                }
            } else if (c.ticks > 600 && first) || (!self.login_timeout.is_zero() && c.accepted_at.elapsed() > self.login_timeout) {
                // (`login-timeout` is wall-clock time: the 600 ticks stretch when the server lags, and a client that sends a byte now and then
                // never trips the 30 s read timeout)
                Self::disconnect(c, "Took too long to log in");
            }
        }
    }

    /// The outbox of the connection's player (or, for one the server let go of, its last packets and the close) into the socket.
    fn write_out(c: &mut Conn, server: &mut Server) {
        Self::write_out_net(c, server.net());
    }

    /// [`Listener::write_out`] on the server's state: the mid-tick flush of [`Net::flush_now`] has no `Server`, only the `Net`.
    fn write_out_net(c: &mut Conn, net: &mut Net) {
        if let Some(eid) = c.player {
            if let Some(p) = net.players.iter_mut().find(|p| p.conn == eid) {
                if p.send_overflow {
                    eprintln!("{} lost connection: disconnect.overflow (more than {} bytes, or {} of them not chunks, queued in one tick)", who(c), crate::MAX_TICK_OUTBOX, crate::MAX_TICK_ANSWER_OUTBOX);
                    p.outbox.clear();
                    c.wbuf.clear();
                    c.state = State::Closed;
                    Self::abort(c);
                    return;
                }
                // the keep-alive leaves now: its send time is the write, not the tick that queued it (tick work after it is not wire time)
                if p.keepalive_unwritten && !p.outbox.is_empty() {
                    p.keepalive_unwritten = false;
                    p.keepalive_sent = p.keepalive_sent.map(|(_, id)| (Instant::now(), id));
                }
                // (SP3-SEND: the outbox is copied to the end of the write buffer and encrypted there, and keeps its capacity for the next
                // tick: it was taken out whole, encrypted in a `Vec` and copied again, and grown from zero every tick)
                if let (Some(th), false) = (&c.th, p.outbox.is_empty()) {
                    // (NIO-2: the writer thread encrypts and writes; the tick hands the outbox over and keeps an empty buffer)
                    th.hand(&mut p.outbox);
                    if p.outbox.capacity() > OUTBOX_KEEP {
                        p.outbox.shrink_to(OUTBOX_KEEP);
                    }
                } else if !p.outbox.is_empty() {
                    let n = c.wbuf.len();
                    c.wbuf.extend_from_slice(&p.outbox);
                    p.outbox.clear();
                    if p.outbox.capacity() > OUTBOX_KEEP {
                        p.outbox.shrink_to(OUTBOX_KEEP);
                    }
                    if let Some(e) = &mut c.enc {
                        e.encrypt(&mut c.wbuf[n..]);
                    }
                }
                // (SRV-RD slice C: the far ring sends no far chunk while this much is queued in front of a real one)
                p.write_backlog = c.th.as_ref().map_or(c.wbuf.len(), |t| t.sh.pending.load(Acquire));
            } else if let Some(i) = net.departed.iter().position(|p| p.conn == eid) {
                // the server let the player go (a kick): what it was sent last, then the connection closes
                let mut p = net.departed.remove(i);
                net.forget_conn(eid, p.network_id, &p.name);
                c.player = None;
                c.close_after_flush = true;
                // (`NetworkManager.serverShutdown` after the 255: what the removal sends the kicked player later - the chunk unloads, its
                // own "left the game" - is dropped, as `closed_at` records. The original client fails in its world tick on a chat
                // line that follows the kick: a kicked or banned original client crashed.)
                if let Some(n) = p.closed_at {
                    p.outbox.truncate(n);
                }
                if !p.outbox.is_empty() {
                    Self::send_raw(c, p.outbox);
                }
            }
        }
        if c.th.is_some() {
            Self::th_flush(c);
            return;
        }
        let mut written = 0;
        while written < c.wbuf.len() {
            match c.stream.write(&c.wbuf[written..]) {
                Ok(0) => break,
                Ok(n) => written += n,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => {
                    c.state = State::Closed;
                    return;
                }
            }
        }
        // (one move of the rest, not one per partial write)
        c.wbuf.drain(..written);
        // ROBUST-NET: a client that reads nothing of what it was sent is let go after [`WRITE_STALL`] (a bounded queue alone does not end it)
        let now = Instant::now();
        if write_stalled(&mut c.stalled_since, now, c.wbuf.is_empty(), written, WRITE_STALL) {
            eprintln!("{} lost connection: the client stopped reading", who(c));
            c.wbuf.clear();
            c.state = State::Closed;
            return;
        }
        // (and a close does not wait for a client that never reads what is left)
        if c.close_after_flush && close_expired(&mut c.closing_since, now, c.wbuf.is_empty(), CLOSE_DEADLINE) {
            c.wbuf.clear();
            c.state = State::Closed;
            return;
        }
        if c.wbuf.len() > MAX_PENDING_SEND && !c.close_after_flush {
            // `RemoteConnection.send`: a queue past 2 MB is "disconnect.overflow"; the client does not read, so nothing more is sent to it
            crate::slog!("{} lost connection: disconnect.overflow", who(c));
            c.wbuf.clear();
            c.state = State::Closed;
            return;
        }
        if c.close_after_flush && c.wbuf.is_empty() {
            c.closing_since = None;
            // (`close()`: the writer sends the queue, and `disconnect("disconnect.closed")` follows 2 s later if the socket is still open)
            let now = Instant::now();
            match c.close_at {
                None => c.close_at = Some(now + Duration::from_secs(2)),
                Some(t) if now >= t => c.state = State::Closed,
                Some(_) => {}
            }
        }
    }

    /// One event of the codec on the tick: what `service` did inline before the split.
    fn apply(&self, c: &mut Conn, at: (usize, u64), server: &mut Server, next_tick: i32, ev: Event, trace: &mut Option<Vec<TraceRow>>) {
        if let Some(t) = trace {
            let (kind, id, hash) = match &ev {
                Event::Frame { id, raw, .. } => ("frame", *id, fnv(raw)),
                Event::Unparsed { id } => ("unparsed", *id, 0),
                Event::Fail(_) => ("fail", 0, 0),
                Event::ToUpdater(_) => ("updater", mc_update::proto::PACKET_ID, 0),
            };
            t.push(TraceRow { poll: at.1, conn: at.0, kind, id, hash, tag: next_tick });
        }
        match ev {
            Event::Frame { id, raw, at, rsa } => self.handle(c, server, next_tick, id, &raw, at, rsa),
            Event::Unparsed { .. } => Self::disconnect(c, "Protocol error"),
            Event::Fail(why) => Self::fail(c, &why),
            Event::ToUpdater(request) => {
                if let (Some(updates), Ok(clone), Ok(peer)) = (&self.updates, c.stream.try_clone(), c.stream.peer_addr()) {
                    if let Some(th) = &c.th {
                        // (the reader ended with the request; the socket must not be shut down with the connection)
                        th.sh.handed_off.store(true, Release);
                    }
                    updates.spawn(clone, request, peer.ip());
                }
                // (this end is dropped: the clone keeps the socket open for the download thread)
                c.state = State::Closed;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle(&self, c: &mut Conn, server: &mut Server, next_tick: i32, id: u8, raw: &[u8], at: Instant, rsa: Option<RsaResult>) {
        match c.state {
            State::Play => match id {
                // the keep-alive answer is stamped as it is read (not queued for the tick: `Net::keepalive_answered`)
                0 => {
                    if let Some(eid) = c.player {
                        if let Some(idx) = server.net().players.iter().position(|p| p.conn == eid) {
                            let k: mc_net::packets_gen::KeepAlive = parse(raw);
                            server.net().keepalive_answered(idx, k.timeMillis, at);
                        }
                    }
                }
                id if is_queued(id) => {
                    if let Some(eid) = c.player {
                        if let Some(idx) = server.net().players.iter().position(|p| p.conn == eid) {
                            if server.incoming_full(idx) {
                                server.disconnect_conn(eid, "disconnect.overflow");
                            } else {
                                server.queue_incoming(idx, next_tick, raw.to_vec());
                            }
                        }
                    }
                }
                255 => {
                    crate::slog!("{} left the game", who(c));
                    c.state = State::Closed;
                }
                // (`handlePlayerRespawn` does nothing)
                9 => {}
                // VOICE: a frame of the TCP fallback goes straight to the relay thread (not through the tick); ignored with voice off
                mc_net::voice_packet::ID => {
                    let now = Instant::now();
                    if now.duration_since(c.voice_window.0) >= Duration::from_secs(1) {
                        c.voice_window = (now, 0);
                    }
                    c.voice_window.1 = c.voice_window.1.saturating_add(1);
                    // (past the budget the frames are dropped unparsed: voice is lossy by design)
                    if c.voice_window.1 > MAX_VOICE_FRAMES_PER_SEC {
                        return;
                    }
                    if let Some(conn) = c.player {
                        let frame: mc_net::voice_packet::VoiceFrame = parse(raw);
                        server.net().voice_tcp_frame(conn, &frame);
                    }
                }
                // the packets of the login (and a ping) have no handler in the game: `handleUnknownPacket` kicks
                1 | 2 | 252 | 254 => {
                    if let Some(eid) = c.player {
                        server.disconnect_conn(eid, "Protocol error, unexpected packet");
                    }
                }
                // (NP4, unreachable: the reader accepts only the ids of `C2S` ("Bad packet id" otherwise), and each is a case above or in `HANDLED_IDS`)
                other => panic!("handling packet {other} is not ported"),
            },
            State::Login => match id {
                2 => {
                    let h: Handshake = parse(raw);
                    if c.name.is_some() {
                        return Self::disconnect(c, "Quit repeating yourself!");
                    }
                    let name = h.username.to_string();
                    c.name = Some(name.clone());
                    if name != strip_formatting(&name) || !crate::path_safe(&name) {
                        return Self::disconnect(c, "Invalid username!");
                    }
                    if h.version != 78 {
                        return Self::disconnect(c, if h.version > 78 { "Outdated server!" } else { "Outdated client!" });
                    }
                    use rand::RngCore;
                    rand::thread_rng().fill_bytes(&mut c.nonce);
                    let k = Key { key: JString::from("-"), publicKey: Some(self.public_der.clone()), nonce: c.nonce.to_vec() };
                    Self::send(c, &k);
                }
                252 => {
                    // ROBUST-NET: the secret is answered once; each further reply would cost two RSA private-key decryptions on the tick thread
                    if c.enc_on {
                        return Self::disconnect(c, "Protocol error");
                    }
                    // (the codec decrypted both RSA blocks where it framed the packet: the reader thread decrypts the secret as the packet comes
                    // in; a block that is no RSA block, or a secret that is no AES key, is an exception that closes the connection)
                    let Some(rsa) = rsa else { return Self::disconnect(c, "Protocol error") };
                    let Ok(secret) = rsa.secret else { return Self::fail(c, "javax.crypto.BadPaddingException") };
                    // (the handler then reads the nonce: an exception there is the listener's "Internal server error")
                    let Some(Ok(n)) = rsa.nonce else {
                        crate::slog!("Failed to handle packet for {}: javax.crypto.BadPaddingException", who(c));
                        return Self::disconnect(c, "Internal server error");
                    };
                    if n != c.nonce {
                        return Self::disconnect(c, "Invalid client reply");
                    }
                    // the empty reply goes out in the clear, then both directions are encrypted (what follows in the read buffer was read
                    // in the clear: it is decrypted now)
                    Self::send(c, &ClientReply::default());
                    match &c.th {
                        // (the writer encrypts what follows this packet; the reader decrypts what follows the key reply)
                        Some(th) => th.encrypt_from(secret),
                        None => c.enc = Some(Cfb8::new(&secret)),
                    }
                    c.enc_on = true;
                    Self::resume(c, Control::Resume { phase: Phase::Login, decrypt: Some(secret) });
                }
                205 => {
                    let s: ClientStatus = parse(raw);
                    if s.status == 0 {
                        if c.authenticating {
                            return Self::disconnect(c, "Duplicate login");
                        }
                        c.authenticating = true;
                        // (offline mode: accepted at once)
                        c.accepted = true;
                    }
                }
                254 => {
                    let ph: PingHost = parse(raw);
                    if ph.address.is_none() {
                        // an old-protocol ping with no host: `RemoteConnection.read` calls `getSize()` on it (`address.length()`), the
                        // NullPointerException ends the connection with no answer
                        crate::slog!("{} lost connection: Internal exception: java.lang.NullPointerException", who(c));
                        c.state = State::Closed;
                        return;
                    }
                    let net = server.net();
                    let (count, max) = (net.players.len(), net.max_players);
                    let mut reply = ping_reply(ph.protocol == 0, &self.motd, count, max);
                    // SRV-UPDATE: the update's announcement after the six fields (a vanilla client ignores them), when there is a bundle and it fits
                    if ph.protocol != 0 {
                        if let Some(a) = self.updates.as_ref().and_then(|u| u.announce()) {
                            let extra = a.ping_suffix();
                            if reply.encode_utf16().count() + extra.encode_utf16().count() <= 256 {
                                reply.push_str(&extra);
                            }
                        }
                    }
                    Self::send(c, &Disconnect { reason: JString::from(reply.as_str()) });
                    c.close_after_flush = true;
                }
                // `handleLogin` does nothing; so do the default `handleMenuClickButton` and `handleCustomPayload`
                1 | 108 | 250 => {}
                // everything else: `handleUnknownPacket`
                _ => Self::disconnect(c, "Protocol error"),
            },
            State::Closed => {}
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // (the accept thread ends and releases the port; the connections' threads end with their connections)
        if let Some(th) = &mut self.th {
            th.stop();
        }
    }
}

/// `ServerLoginNetworkHandler.handlePingHost`'s answer: the legacy `motd` § `count` § `max` for a protocol-0 ping, else the 1.6
/// form `§` + the fields (1, 78, game version, motd, count, max) joined by NUL, each with its NULs removed.
pub fn ping_reply(legacy: bool, motd: &str, count: usize, max: i32) -> String {
    if legacy {
        return format!("{motd}\u{a7}{count}\u{a7}{max}");
    }
    let mut out = String::new();
    for f in ["1".to_string(), "78".to_string(), "1.6.4".to_string(), motd.to_string(), count.to_string(), max.to_string()] {
        out.push(if out.is_empty() { '\u{a7}' } else { '\u{0}' });
        out.push_str(&f.replace('\u{0}', ""));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::codec::ping_complete;
    use super::{is_queued, ping_reply};
    use mc_net::packets::PingHost;
    use mc_net::{JString, Out, Packet};

    #[test]
    fn strip_formatting_cuts_the_codes_the_regex_names() {
        use super::strip_formatting as sf;
        assert_eq!(sf("abc"), "abc");
        assert_eq!(sf("a\u{a7}b"), "a");
        assert_eq!(sf("a\u{a7}Fz"), "az");
        assert_eq!(sf("a\u{a7}z"), "a\u{a7}z", "z is no code");
        assert_eq!(sf("\u{a7}"), "\u{a7}", "nothing follows");
        assert_eq!(sf("\u{a7}\u{a7}1"), "\u{a7}", "the second section sign and the 1 are a code");
        for c in "0123456789abcdefklmnorABCDEFKLMNOR".chars() {
            assert_eq!(sf(&format!("x\u{a7}{c}y")), "xy", "{c}");
        }
        for c in "ghijpqstuvwxyzGHIJPQSTUVWXYZ".chars() {
            assert_eq!(sf(&format!("x\u{a7}{c}y")), format!("x\u{a7}{c}y"), "{c}");
        }
    }

    #[test]
    fn a_name_is_a_safe_file_name_or_nothing_is_saved_for_it() {
        use crate::path_safe as safe;
        // (what the original accepts stays valid: spaces, accents, dots, a section sign that is no code, even a NUL)
        for n in ["Steve", "Player 1", "caf\u{e9}", "a.b", "..", "", "a\u{a7}z", "a\0z", "x.dat"] {
            assert!(safe(n), "{n:?}");
        }
        for n in ["../level", "a/b", "a\\b", "C:x", "a:b", "a*b", "a?b", "a\"b", "a<b", "a>b", "a|b"] {
            assert!(!safe(n), "{n:?}");
        }
    }

    #[test]
    fn the_ping_answer_is_the_originals_string() {
        assert_eq!(ping_reply(false, "A Minecraft Server", 2, 20), "\u{a7}1\u{0}78\u{0}1.6.4\u{0}A Minecraft Server\u{0}2\u{0}20");
        assert_eq!(ping_reply(true, "A Minecraft Server", 2, 20), "A Minecraft Server\u{a7}2\u{a7}20");
        // a NUL in the motd is removed
        assert_eq!(ping_reply(false, "a\u{0}b", 0, 1), "\u{a7}1\u{0}78\u{0}1.6.4\u{0}ab\u{0}0\u{0}1");
    }

    #[test]
    fn a_ping_in_pieces_is_waited_for() {
        let p = PingHost { protocol: 78, address: Some(JString::from("localhost")), port: 25565 };
        let mut o = Out::new();
        p.write(&mut o).unwrap();
        for n in 0..o.buf.len() {
            assert!(!ping_complete(&o.buf[..n]), "{n} bytes");
        }
        assert!(ping_complete(&o.buf));
    }

    #[test]
    fn a_send_queue_that_is_not_written_for_the_stall_time_is_dropped() {
        use super::write_stalled;
        use std::time::{Duration, Instant};
        let t0 = Instant::now();
        let mut since = None;
        let limit = Duration::from_secs(30);
        assert!(!write_stalled(&mut since, t0, false, 0, limit), "the stall begins");
        assert!(!write_stalled(&mut since, t0 + Duration::from_secs(29), false, 0, limit));
        assert!(write_stalled(&mut since, t0 + Duration::from_secs(31), false, 0, limit), "30 s of nothing written");
        // a write, or an empty queue, starts it over
        assert!(!write_stalled(&mut since, t0 + Duration::from_secs(40), false, 10, limit));
        assert!(!write_stalled(&mut since, t0 + Duration::from_secs(41), false, 0, limit));
        assert!(!write_stalled(&mut since, t0 + Duration::from_secs(60), true, 0, limit));
        assert!(since.is_none());
    }

    #[test]
    fn a_closing_connection_with_unwritten_bytes_is_dropped_at_the_deadline() {
        use super::close_expired;
        use std::time::{Duration, Instant};
        let t0 = Instant::now();
        let mut since = None;
        let limit = Duration::from_secs(5);
        assert!(!close_expired(&mut since, t0, false, limit));
        assert!(!close_expired(&mut since, t0 + Duration::from_secs(4), false, limit));
        assert!(close_expired(&mut since, t0 + Duration::from_secs(5), false, limit));
        assert!(!close_expired(&mut since, t0 + Duration::from_secs(9), true, limit), "nothing left to write: the vanilla 2 s close applies");
    }

    #[test]
    fn the_tab_completion_request_reaches_the_server_tick() {
        assert!(is_queued(203), "CommandSuggestionsPacket");
        // chat, the movement packets and the menu clicks as before; the login-only and unknown ids stay out
        for id in [0u8, 3, 7, 10, 13, 15, 27, 102, 202, 205, 250] {
            assert!(is_queued(id), "{id}");
        }
        for id in [1u8, 2, 9, 17, 252, 254] {
            assert!(!is_queued(id), "{id}");
        }
    }
}
