//! The client's connection: `RemoteConnection` (the packet framing, AES/CFB8 after the key exchange) over a non-blocking socket,
//! or `LocalConnection` (the integrated server's [`MemoryPipe`]: whole packets, no encryption), without any threads of its own -
//! polled once per tick. Offline mode only: the key exchange is answered with a fresh secret, but the session server is never
//! contacted (the server id must be `-`, see `Remote`).

use super::chunk_decode::{ChunkDecoder, Env, Ticket};
use mc_net::{In, NetError, Out, Packet};
use mc_server::integrated::MemoryPipe;
use std::cell::Cell;
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::mpsc;
use std::time::Duration;

/// AES/CFB8/NoPadding, the key doubling as the IV (`EncryptionUtils`).
pub use mc_net::cfb8::Cfb8;

/// A packet as received: the id, then its body (`parse` gives the concrete type). With the decoder thread (C5) the packet comes already parsed
/// into its type, and `parse` hands that out; the bytes are read again only for a packet made from bytes (`new`).
pub struct Raw {
    id: u8,
    /// The packet's bytes, id first; empty for a packet the decoder made a type of (the type is then all there is, and it is taken out once).
    bytes: Vec<u8>,
    typed: Cell<Option<Box<dyn std::any::Any + Send>>>,
}

impl Raw {
    pub fn new(bytes: Vec<u8>) -> Self {
        Self { id: bytes[0], bytes, typed: Cell::new(None) }
    }
    /// A packet with the type the decoder already made of its bytes.
    fn typed(id: u8, packet: Box<dyn std::any::Any + Send>) -> Self {
        Self { id, bytes: Vec::new(), typed: Cell::new(Some(packet)) }
    }
    pub fn id(&self) -> u8 {
        self.id
    }
    /// The concrete packet: the decoder's (taken out once: every packet is applied by one arm that asks once), or read from the bytes.
    pub fn parse<T: Packet + Default>(&self) -> T {
        if let Some(b) = self.typed.take() {
            return *b.downcast::<T>().unwrap_or_else(|_| panic!("packet {} asked for as {}", self.id, std::any::type_name::<T>()));
        }
        assert!(!self.bytes.is_empty(), "packet {} was taken out already", self.id);
        let mut p = T::default();
        p.read(&mut In::new(&self.bytes[1..])).expect("a packet that parsed once parses again");
        p
    }
}

/// What the connection read: a packet's bytes, or a chunk packet on its way through the decoder thread.
pub enum Item {
    Raw(Raw),
    /// Packet 51 or 56 (`columns`: how many chunks it holds).
    Chunk { id: u8, columns: usize, ticket: Ticket },
}

/// `MC_TRACE_PKT=1` (INTERACT-AUDIT harness): every packet sent is printed as `[pkt] id=.. len=.. hex=..`.
fn trace_pkt() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MC_TRACE_PKT").is_some())
}

/// `InetAddress.getByName`: the first address, IPv4 before IPv6 (`java.net.preferIPv6Addresses` is false). "localhost" resolves to `::1` and
/// `127.0.0.1` on Windows, in that order, and a server that listens on IPv4 only (`mc_serve`, the original) is not on `::1`: taking the
/// resolver's first address made "localhost:25565" a "Connection refused" while the server-list ping (which sorts) reached the server.
/// (The helper lives in `mc_update::addr`, shared with the update code.)
pub use mc_update::addr::ipv4_first;

/// Connects to the first address; when that fails the others are tried (the original has only the first), and the error is the first one's.
fn connect_first(addrs: &[SocketAddr], timeout: Duration) -> Result<TcpStream, OpenError> {
    if addrs.is_empty() {
        return Err(OpenError::UnknownHost);
    }
    mc_update::addr::connect_first(addrs, timeout).map_err(OpenError::Failed)
}

/// The prefix of `Connection.closed` when the integrated server ended with an error (its message follows).
pub const SERVER_ERROR: &str = "integrated server: ";
/// The prefix when the integrated server's thread panicked (`MinecraftServer.run`'s `catch (Throwable)`; the message follows).
pub const SERVER_CRASH: &str = "integrated server crashed: ";

/// Why [`Connection::open`] failed.
#[derive(Debug)]
pub enum OpenError {
    UnknownHost,
    Failed(std::io::Error),
    /// Any other exception, as `Exception.toString()`.
    Other(String),
}

/// What the packets travel over: a socket (`RemoteConnection`) or the integrated server's pipe (`LocalConnection`).
enum Transport {
    Tcp(TcpStream),
    Memory(MemoryPipe),
}

pub struct Connection {
    transport: Transport,
    /// The bytes read go to the decoder (a thread, or inline); its packets come back in `ready`, in order.
    decode: Decode,
    /// Jobs given to the decoder whose batch is not taken yet.
    pending: usize,
    /// Batches to drop when they come back (after `fail`).
    skip: usize,
    ready: VecDeque<Parsed>,
    wbuf: Vec<u8>,
    enc: Option<Cfb8>,
    /// The secret the key exchange made: the receive side turns on when the server's reply arrives.
    pub secret: Option<[u8; 16]>,
    /// The connection ended (the reason); no more packets come.
    pub closed: Option<String>,
    /// Bytes sent / received, for the log.
    pub sent: u64,
    pub received: u64,
}

impl Connection {
    /// `new Socket(InetAddress.getByName(address), port)`, then non-blocking. The errors are the ones `ConnectScreen` tells apart:
    /// `UnknownHostException` and `ConnectException` (whose message the screen shows).
    pub fn open(host: &str, port: u16) -> Result<Self, OpenError> {
        Self::open_with(host, port, DecodeMode::from_settings())
    }

    /// [`Connection::open`] with the decoding mode chosen.
    pub fn open_with(host: &str, port: u16, mode: DecodeMode) -> Result<Self, OpenError> {
        let addrs = ipv4_first((host, port).to_socket_addrs().map_err(|_| OpenError::UnknownHost)?.collect());
        let stream = connect_first(&addrs, Duration::from_secs(10))?;
        stream.set_nonblocking(true).map_err(OpenError::Failed)?;
        let _ = stream.set_nodelay(true);
        Ok(Self::with(Transport::Tcp(stream), mode))
    }

    /// The client's end of an integrated server's pipe (`new LocalConnection(...)`): packets cross whole and in the clear.
    pub fn memory(pipe: MemoryPipe) -> Self {
        Self::with(Transport::Memory(pipe), DecodeMode::from_settings())
    }

    /// [`Connection::memory`] with the decoding mode chosen (the tests compare the two).
    pub fn memory_with(pipe: MemoryPipe, mode: DecodeMode) -> Self {
        Self::with(Transport::Memory(pipe), mode)
    }

    fn with(transport: Transport, mode: DecodeMode) -> Self {
        Self {
            transport,
            decode: Decode::new(mode),
            pending: 0,
            skip: 0,
            ready: VecDeque::new(),
            wbuf: Vec::new(),
            enc: None,
            secret: None,
            closed: None,
            sent: 0,
            received: 0,
        }
    }

    /// The address of the server (VOICE: its voice socket has the game port's number on the same host). The integrated server's pipe is this machine.
    pub fn peer_ip(&self) -> Option<std::net::IpAddr> {
        match &self.transport {
            Transport::Tcp(s) => s.peer_addr().ok().map(|a| a.ip()),
            Transport::Memory(_) => Some(std::net::IpAddr::from([127, 0, 0, 1])),
        }
    }

    /// An integrated game's block bounds, shared with the server's worlds (the pipe's; a socket's game has none).
    pub fn shared_block_bounds(&self) -> Option<mc_core::world::BlockBounds> {
        match &self.transport {
            Transport::Memory(pipe) => Some(pipe.block_bounds()),
            Transport::Tcp(_) => None,
        }
    }

    /// An integrated game: the server's current flags byte of the player (its `SyncedData` entries are what an `EntityDataPacket` carries over the
    /// memory connection: the objects themselves).
    pub fn live_owner_flags(&self) -> Option<i32> {
        match &self.transport {
            Transport::Memory(pipe) => pipe.owner_flags(),
            Transport::Tcp(_) => None,
        }
    }

    /// Queues a packet (id, body).
    pub fn send(&mut self, p: &dyn Packet) {
        let mut o = Out::new();
        if p.write(&mut o).is_err() {
            return;
        }
        // (`LocalConnection`: the server gets the packet object, so a use packet's cursor is not rounded to sixteenths)
        if let (Transport::Memory(pipe), Some(c)) = (&self.transport, p.exact_cursor()) {
            pipe.push_exact_use(c);
        }
        // (INTERACT-AUDIT harness, `MC_TRACE_PKT=1`: the wire bytes of every packet sent, as `SceneShot`'s `simpkt` logs the original's)
        if trace_pkt() {
            let hex: String = o.buf.iter().map(|b| format!("{b:02x}")).collect();
            let cur = p.exact_cursor().map_or(String::new(), |c| format!(" cur={:x},{:x},{:x}", c[0].to_bits(), c[1].to_bits(), c[2].to_bits()));
            eprintln!("[pkt] id={} len={} hex={hex}{cur}", p.id(), o.buf.len());
        }
        let mut v = vec![p.id()];
        v.extend_from_slice(&o.buf);
        // (the flight recorder: what went out, with the packet's own field dump)
        // (a typed chat line or command is not copied: it may hold a password)
        crate::flight::packet('>', p.id(), v.len(), || if p.id() == 3 { String::from("(chat text left out)") } else { p.dump() });
        if let Some(e) = &mut self.enc {
            e.encrypt(&mut v);
        }
        self.wbuf.extend_from_slice(&v);
    }

    /// Everything sent from now on is encrypted (after the `ClientReply` went out in the clear).
    pub fn encrypt_from_now(&mut self, secret: &[u8; 16]) {
        self.enc = Some(Cfb8::new(secret));
        self.secret = Some(*secret);
        self.submit(Job::Secret(*secret));
    }

    /// Writes what the socket takes (the pipe takes everything).
    pub fn flush(&mut self) {
        let stream = match &mut self.transport {
            Transport::Tcp(stream) => stream,
            Transport::Memory(pipe) => {
                if !self.wbuf.is_empty() && self.closed.is_none() {
                    self.sent += self.wbuf.len() as u64;
                    pipe.send(std::mem::take(&mut self.wbuf));
                }
                return;
            }
        };
        while !self.wbuf.is_empty() && self.closed.is_none() {
            match stream.write(&self.wbuf) {
                Ok(0) => break,
                Ok(n) => {
                    self.sent += n as u64;
                    self.wbuf.drain(..n);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => {
                    self.closed = Some(e.to_string());
                }
            }
        }
    }

    /// The end of a connection that says goodbye (`TcpConnection.serverShutdown` after the "Quitting" packet): everything queued is
    /// written (blocking, a moment at most), then the socket stays open for up to two seconds (vanilla's "Network shutdown" thread
    /// sleeps 2000 ms) while what the server still sends is read, until the server closes it. Closing at once would let the server's
    /// reader see the end of the stream before the main thread handled the packet ("lost connection: disconnect.endOfStream" instead
    /// of "disconnect.quitting"), and a socket closed with unread data is reset, which discards the packet too.
    pub fn finish(&mut self) {
        if let Transport::Memory(pipe) = &self.transport {
            // `LocalConnection`: the packet is handed over at once; `stop()` of this end (`setWorld(null)`) is all that is left
            let pipe = pipe.clone();
            self.flush();
            pipe.close_client();
            return;
        }
        let end = std::time::Instant::now() + Duration::from_millis(500);
        while !self.wbuf.is_empty() && self.closed.is_none() && std::time::Instant::now() < end {
            self.flush();
            if !self.wbuf.is_empty() {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        let Transport::Tcp(stream) = &mut self.transport else { return };
        let end = std::time::Instant::now() + Duration::from_millis(2000);
        let mut buf = [0u8; 16384];
        while std::time::Instant::now() < end {
            match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(2)),
                Err(_) => break,
            }
        }
    }

    /// Reads what the socket (or the pipe) has and hands it to the decoder; nothing is parsed here.
    fn fill(&mut self) {
        self.fill_up_to(FILL_CAP);
    }

    /// [`Connection::fill`] reading at most about `cap` bytes from a socket in this call.
    fn fill_up_to(&mut self, cap: usize) {
        let stream = match &mut self.transport {
            Transport::Tcp(stream) => stream,
            Transport::Memory(pipe) => {
                if self.closed.is_some() {
                    return;
                }
                // (the end is read before the queue: what the server sent before it ended is all in the queue by then)
                let gone = pipe.server_closed() || pipe.is_finished();
                let mut chunks = pipe.recv_all();
                let got = match chunks.len() {
                    0 => None,
                    1 => chunks.pop(),
                    _ => Some(chunks.concat()),
                };
                if let Some(bytes) = got {
                    self.received += bytes.len() as u64;
                    self.submit(Job::Bytes(bytes));
                }
                if gone {
                    // a server that ended with an error (a failed open, a crash) says why; else `LocalConnection`'s close
                    let Transport::Memory(pipe) = &self.transport else { return };
                    self.closed = Some(match pipe.error() {
                        Some(message) if pipe.crashed() => format!("{SERVER_CRASH}{message}"),
                        Some(message) => format!("{SERVER_ERROR}{message}"),
                        None => "End of stream".into(),
                    });
                }
                return;
            }
        };
        let mut buf = [0u8; 16384];
        let mut got: Vec<u8> = Vec::new();
        let mut closed = None;
        // (THREADS-AUDIT 13: a server that keeps the socket full - a chunk flood on localhost or a LAN - would keep the frame thread in this
        // loop; what is left waits for the next call)
        while closed.is_none() && self.closed.is_none() && got.len() < cap {
            match stream.read(&mut buf) {
                Ok(0) => closed = Some("End of stream".to_string()),
                Ok(n) => {
                    self.received += n as u64;
                    got.extend_from_slice(&buf[..n]);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => closed = Some(e.to_string()),
            }
        }
        if !got.is_empty() {
            self.submit(Job::Bytes(got));
        }
        if closed.is_some() {
            self.closed = closed;
        }
    }

    /// Gives the decoder a job (on its thread, or at once when the decoding is inline).
    fn submit(&mut self, job: Job) {
        self.pending += 1;
        match &mut self.decode {
            Decode::Thread { tx, .. } => {
                if tx.send(job).is_err() {
                    self.pending -= 1;
                    self.closed.get_or_insert_with(|| "the packet decoder ended".to_string());
                }
            }
            Decode::Inline { parser, out } => out.push_back(parser.run(job)),
        }
    }

    /// Takes the decoder's finished batches (all of them when `wait`: the packets the connection has read up to now are then all in `ready`, as
    /// they are when the reading and the parsing are one step). Keep-alives are answered here, at once.
    fn absorb(&mut self, wait: bool) {
        let mut answered = false;
        while self.pending > 0 {
            let batch = match &mut self.decode {
                Decode::Thread { rx, .. } => {
                    if wait {
                        rx.recv().ok()
                    } else {
                        match rx.try_recv() {
                            Ok(b) => Some(b),
                            Err(mpsc::TryRecvError::Empty) => break,
                            Err(mpsc::TryRecvError::Disconnected) => None,
                        }
                    }
                }
                Decode::Inline { out, .. } => out.pop_front(),
            };
            let Some(batch) = batch else {
                // (the decoder thread is gone: nothing more will come)
                self.pending = 0;
                self.closed.get_or_insert_with(|| "the packet decoder ended".to_string());
                break;
            };
            self.pending -= 1;
            if self.skip > 0 {
                self.skip -= 1;
                continue;
            }
            // (the flight recorder: the decode time, in the frame of the tick that takes the packets)
            crate::flight::stage_add(crate::flight::Stage::NetDecode, batch.decode_us);
            for item in batch.items {
                match item {
                    Parsed::Keepalive { id, dump } => {
                        crate::flight::packet_dumped('<', 0, 5, dump);
                        self.send(&mc_net::packets_gen::KeepAlive { timeMillis: id });
                        answered = true;
                    }
                    // VOICE: a frame of the TCP fallback goes to the voice engine as soon as it is decoded, not behind the queued packets and
                    // chunks until the next tick (frames carry their own seq: the order against other packets does not matter)
                    Parsed::Packet { raw, .. } if raw.id() == 248 => {
                        let frame: mc_net::voice_packet::VoiceFrame = raw.parse();
                        crate::voice::net::on_tcp_voice(frame.to_voice_payload());
                    }
                    other => self.ready.push_back(other),
                }
            }
        }
        if answered {
            self.flush();
        }
    }

    /// Answers the keep-alives that are in the socket now (the frame loop calls this between the game's ticks: a keep-alive read at a tick is
    /// answered up to a tick late, which the server's ping counts). The bytes go to the decoder; the answers go out as its batches come back
    /// (the next call at the latest). The other packets wait for `next_packet`.
    pub fn answer_keepalives(&mut self) {
        if self.closed.is_some() {
            return;
        }
        self.fill();
        self.absorb(false);
    }

    /// The connection ends with `reason` and what is unread is dropped (a packet that does not read).
    pub fn fail(&mut self, reason: String) {
        self.closed = Some(reason);
        self.ready.clear();
        self.submit(Job::Discard);
        // (what the decoder still hands back is dropped)
        self.skip = self.pending;
    }

    /// `MC_MEMSTAT` (leak hunt): the parsed packets waiting for the game, their bytes, and the decoder jobs not yet taken back.
    pub fn mem_counts(&self) -> [usize; 3] {
        let bytes = self.ready.iter().map(|p| match p {
            Parsed::Packet { size, .. } => *size,
            Parsed::Chunk { body, .. } => body.capacity(),
            _ => 0,
        }).sum::<usize>();
        [self.ready.len(), bytes >> 10, self.pending]
    }

    /// Nothing is left of what was read: every packet was taken out. (A closed connection reports its end only then.)
    pub fn drained(&self) -> bool {
        self.ready.is_empty() && self.pending == 0
    }

    /// The next complete packet (reads the socket first). `Err`: a malformed packet (the connection is then closed).
    pub fn next_packet(&mut self) -> Option<Raw> {
        match self.next_item(None) {
            Some(Item::Raw(raw)) => Some(raw),
            _ => None,
        }
    }

    /// [`Connection::next_packet`] for the game: with a `decoder`, a chunk packet (51, 56) is cut out by its header and handed to the decoder
    /// thread with the `Env` of the world it will be applied to (it is not inflated here); every other packet is read as before.
    pub fn next_item(&mut self, decoder: Option<(&mut ChunkDecoder, Env)>) -> Option<Item> {
        self.flush();
        if self.ready.is_empty() {
            crate::frame_log::span("net_fill", || self.fill());
            self.absorb(true);
        }
        match self.ready.pop_front()? {
            Parsed::Packet { raw, size, dump } => {
                crate::flight::packet_dumped('<', raw.id(), size, dump);
                Some(Item::Raw(raw))
            }
            Parsed::Chunk { id, body, size } => {
                // (the flight recorder lists a chunk packet as "(not decoded)")
                crate::flight::packet_dumped('<', id, size, None);
                match decoder {
                    Some((decoder, env)) => crate::frame_log::span("net_parse_chunk", || {
                        let columns = if id == 56 { u16::from_be_bytes([body[0], body[1]]) as usize } else { 1 };
                        Some(Item::Chunk { id, columns, ticket: decoder.submit(id, body, env) })
                    }),
                    None => {
                        let mut bytes = Vec::with_capacity(1 + body.len());
                        bytes.push(id);
                        bytes.extend_from_slice(&body);
                        Some(Item::Raw(Raw::new(bytes)))
                    }
                }
            }
            Parsed::Error(e) => {
                self.closed = Some(e);
                self.ready.clear();
                None
            }
            Parsed::Keepalive { .. } => None,
        }
    }
}

/// How the bytes read become packets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeMode {
    /// On a thread of its own: the typed packets come back, the game only applies them.
    Thread,
    /// On the thread that reads, packets kept as bytes and read again where they are applied (before C5).
    Inline,
}

impl DecodeMode {
    /// The setting `net_decode_thread`.
    pub fn from_settings() -> Self {
        if crate::ext_options::current().net_decode_thread {
            Self::Thread
        } else {
            Self::Inline
        }
    }
}

/// Where the decoding runs.
enum Decode {
    Thread { tx: mpsc::Sender<Job>, rx: mpsc::Receiver<Batch> },
    Inline { parser: Box<Parser>, out: VecDeque<Batch> },
}

impl Decode {
    fn new(mode: DecodeMode) -> Self {
        match mode {
            DecodeMode::Inline => Decode::Inline { parser: Box::new(Parser::new(false)), out: VecDeque::new() },
            DecodeMode::Thread => {
                let (tx, jobs) = mpsc::channel::<Job>();
                let (done, rx) = mpsc::channel::<Batch>();
                let spawned = std::thread::Builder::new().name("net-decode".into()).spawn(move || {
                    let mut parser = Parser::new(true);
                    while let Ok(job) = jobs.recv() {
                        if done.send(parser.run(job)).is_err() {
                            break;
                        }
                    }
                });
                match spawned {
                    Ok(_) => Decode::Thread { tx, rx },
                    Err(_) => Decode::new(DecodeMode::Inline),
                }
            }
        }
    }
}

/// What the connection gives the decoder.
enum Job {
    /// Bytes as they were read (still encrypted when the key exchange is through).
    Bytes(Vec<u8>),
    /// The key exchange's secret: the bytes after the server's empty `ClientReply` are encrypted with it.
    Secret([u8; 16]),
    /// The connection failed: what is unread is dropped.
    Discard,
}

/// What the decoder makes of a job.
struct Batch {
    items: Vec<Parsed>,
    /// Microseconds the job took.
    decode_us: u64,
}

enum Parsed {
    /// A packet, read: `size` its bytes with the id, `dump` its field dump when the flight recorder lists it.
    Packet { raw: Raw, size: usize, dump: Option<String> },
    /// Packet 51 or 56, cut out by its header (not inflated).
    Chunk { id: u8, body: Vec<u8>, size: usize },
    Keepalive { id: i32, dump: Option<String> },
    /// A packet that does not read: the connection ends with this reason, after the packets before it.
    Error(String),
}

/// The framing, decryption and parse of the bytes read: `Connection::next_item` of before, as a state machine that takes jobs.
struct Parser {
    rbuf: Vec<u8>,
    /// The start of what is unread in `rbuf` (a packet taken out moves this, not the whole buffer: the buffer can hold megabytes of chunks).
    rpos: usize,
    dec: Option<Cfb8>,
    secret: Option<[u8; 16]>,
    /// A packet did not read, or the connection failed: no more is parsed.
    dead: bool,
    /// Keep the parsed packet with its bytes (the game then takes it without reading them again).
    typed: bool,
}

impl Parser {
    fn new(typed: bool) -> Self {
        Self { rbuf: Vec::new(), rpos: 0, dec: None, secret: None, dead: false, typed }
    }

    fn run(&mut self, job: Job) -> Batch {
        let t = std::time::Instant::now();
        let mut items = Vec::new();
        match job {
            Job::Bytes(mut bytes) => {
                if !self.dead {
                    if let Some(d) = &mut self.dec {
                        d.decrypt(&mut bytes);
                    }
                    if self.rpos >= self.rbuf.len() {
                        self.discard();
                        self.rbuf = bytes;
                    } else {
                        self.rbuf.extend_from_slice(&bytes);
                    }
                    self.parse(&mut items);
                }
            }
            Job::Secret(s) => self.secret = Some(s),
            Job::Discard => {
                self.discard();
                self.dead = true;
            }
        }
        Batch { items, decode_us: t.elapsed().as_micros() as u64 }
    }

    /// Drops everything unread.
    fn discard(&mut self) {
        self.rbuf.clear();
        self.rpos = 0;
    }

    /// Takes the consumed start off the buffer (done where the unread bytes must start at 0: the switch to encryption).
    fn compact(&mut self) {
        if self.rpos > 0 {
            self.rbuf.drain(..self.rpos);
            self.rpos = 0;
        }
    }

    /// `n` bytes of the unread start are consumed. The buffer shrinks when it is all read, or when the consumed start is a good part of it.
    fn consume(&mut self, n: usize) {
        self.rpos += n;
        if self.rpos >= self.rbuf.len() {
            self.discard();
        } else if self.rpos >= (1 << 20) && self.rpos * 2 >= self.rbuf.len() {
            self.compact();
        }
    }

    fn fail(&mut self, items: &mut Vec<Parsed>, why: String) {
        items.push(Parsed::Error(why));
        self.discard();
        self.dead = true;
    }

    /// Every complete packet in the buffer, in order.
    fn parse(&mut self, items: &mut Vec<Parsed>) {
        while !self.dead && self.rpos < self.rbuf.len() {
            let id = self.rbuf[self.rpos];
            if id == 51 || id == 56 {
                match mc_net::packets::chunk_packet_len(id, &self.rbuf[self.rpos + 1..]) {
                    Ok(None) => break,
                    Err(e) => {
                        self.fail(items, format!("Protocol error in packet {id}: {e:?}"));
                        break;
                    }
                    Ok(Some(len)) => {
                        let at = self.rpos + 1;
                        let body = self.rbuf[at..at + len].to_vec();
                        self.consume(1 + len);
                        items.push(Parsed::Chunk { id, body, size: 1 + len });
                        continue;
                    }
                }
            }
            let Some(mut p) = mc_net::create(id) else {
                self.fail(items, format!("Bad packet id {id}"));
                break;
            };
            let mut r = In::new(&self.rbuf[self.rpos + 1..]);
            match p.read(&mut r) {
                Err(NetError::Eof) => break,
                Err(e) => {
                    self.fail(items, format!("Protocol error in packet {id}: {e:?}"));
                    break;
                }
                Ok(()) => {}
            }
            let used = self.rbuf.len() - self.rpos - r.remaining();
            let dump = crate::flight::wants_summary(id, used).then(|| p.dump());
            if id == 0 {
                let b = &self.rbuf[self.rpos + 1..self.rpos + 5];
                items.push(Parsed::Keepalive { id: i32::from_be_bytes([b[0], b[1], b[2], b[3]]), dump });
                self.consume(used);
                continue;
            }
            let raw = if self.typed {
                Raw::typed(id, p.into_any())
            } else {
                Raw::new(self.rbuf[self.rpos..self.rpos + used].to_vec())
            };
            self.consume(used);
            items.push(Parsed::Packet { raw, size: used, dump });
            // the server's empty `ClientReply` is the last clear packet: what follows (already read in the clear) is decrypted
            if id == 252 {
                if let Some(s) = self.secret {
                    let mut d = Cfb8::new(&s);
                    self.compact();
                    d.decrypt(&mut self.rbuf);
                    self.dec = Some(d);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr, TcpListener};

    /// The user's 0.6.10 report ("Connection refused" on a running server, the server only logging "lost connection" for the list ping):
    /// the launcher joins `localhost:<port>`, the resolver lists `::1` before `127.0.0.1`, and the server listens on IPv4 only.
    #[test]
    fn ipv4_addresses_come_before_ipv6_ones() {
        let v6: SocketAddr = (Ipv6Addr::LOCALHOST, 25565).into();
        let v4: SocketAddr = (Ipv4Addr::LOCALHOST, 25565).into();
        let v4b: SocketAddr = (Ipv4Addr::new(10, 0, 0, 2), 25565).into();
        assert_eq!(ipv4_first(vec![v6, v4, v4b]), vec![v4, v4b, v6], "stable among the IPv4 ones");
        assert_eq!(ipv4_first(vec![v6]), vec![v6]);
    }

    #[test]
    fn a_dead_first_address_falls_through_to_the_next_and_the_error_is_the_first_ones() {
        let live = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let dead_port = {
            let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            l.local_addr().unwrap().port()
        };
        let dead: SocketAddr = (Ipv4Addr::LOCALHOST, dead_port).into();
        let alive = live.local_addr().unwrap();
        assert!(connect_first(&[dead, alive], Duration::from_secs(5)).is_ok());
        match connect_first(&[dead, dead], Duration::from_secs(5)) {
            Err(OpenError::Failed(e)) => assert_eq!(e.kind(), std::io::ErrorKind::ConnectionRefused),
            other => panic!("a refused connection, got {:?}", other.map(|_| ())),
        }
        assert!(matches!(connect_first(&[], Duration::from_secs(1)), Err(OpenError::UnknownHost)));
    }

    /// `Connection::open("localhost", port)` reaches a server that listens on IPv4 only, whatever order the resolver lists localhost in.
    #[test]
    fn localhost_reaches_an_ipv4_only_listener() {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        assert!(Connection::open("localhost", port).is_ok());
    }
}

/// The most one [`Connection::fill`] reads from a socket (1 MiB; the rest waits for the next call).
const FILL_CAP: usize = 1 << 20;

#[cfg(test)]
mod fill_cap_tests {
    use super::Connection;
    use std::io::Write;
    use std::time::{Duration, Instant};

    #[test]
    fn one_fill_reads_a_bounded_amount_and_the_rest_comes_with_the_next_calls() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut conn = Connection::open("127.0.0.1", port).ok().unwrap();
        let (mut peer, _) = listener.accept().unwrap();
        // 20000 keep-alives (5 bytes each, ids 0): well over the 16 KiB cap used here
        let total = 5 * 20_000;
        let sender = std::thread::spawn(move || peer.write_all(&vec![0u8; total]).map(|()| peer));
        let mut calls = 0;
        let mut max_step = 0;
        let until = Instant::now() + Duration::from_secs(10);
        while conn.received < total as u64 && Instant::now() < until {
            let before = conn.received;
            conn.fill_up_to(16384);
            max_step = max_step.max(conn.received - before);
            calls += 1;
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(conn.received, total as u64, "everything arrives");
        assert!(max_step <= 2 * 16384, "one call read {max_step} bytes");
        assert!(calls > 3, "the capped reads took {calls} calls");
        let _ = sender.join();
    }
}

#[cfg(test)]
mod keepalive_answers {
    use super::Connection;
    use std::io::{Read, Write};
    use std::time::{Duration, Instant};

    #[test]
    fn a_keepalive_is_answered_when_it_is_read_not_at_the_tick() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut conn = Connection::open("127.0.0.1", port).ok().unwrap();
        let (mut peer, _) = listener.accept().unwrap();
        peer.set_nonblocking(true).unwrap();
        // the keep-alive 7 as the server sends it; `next_packet` (the tick) is never called
        peer.write_all(&[0, 0, 0, 0, 7]).unwrap();
        let mut got = Vec::new();
        let until = Instant::now() + Duration::from_secs(2);
        while got.len() < 5 && Instant::now() < until {
            conn.answer_keepalives();
            let mut b = [0u8; 8];
            match peer.read(&mut b) {
                Ok(n) => got.extend_from_slice(&b[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(1)),
                Err(e) => panic!("the peer: {e}"),
            }
        }
        assert_eq!(got, vec![0, 0, 0, 0, 7], "the answer carries the keep-alive's id");
        assert!(conn.next_packet().is_none(), "the keep-alive left the buffer");
    }
}
