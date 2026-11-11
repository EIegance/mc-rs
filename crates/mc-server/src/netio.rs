//! The sockets: the handshake / key exchange / login of `ServerLoginNetworkHandler` and the framing and AES/CFB8 of
//! `RemoteConnection`, so the original client can join this server. Non-blocking; polled once per server tick.

use crate::{Net, Server};
use mc_net::packets::{ClientReply, Key, PingHost};
use mc_net::packets_gen::{ClientStatus, Disconnect, Handshake};
use mc_net::{In, JString, NetError, Out, Packet};
use rsa::pkcs8::EncodePublicKey;
use rsa::{Pkcs1v15Encrypt, RsaPrivateKey};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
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
    state: State,
    /// Decrypted bytes read and not yet parsed.
    rbuf: Vec<u8>,
    dec: Option<Cfb8>,
    enc: Option<Cfb8>,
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
    /// When bytes last arrived (`RemoteConnection`'s read timeout is 30 s; a ping packet that stops in the middle is given up after 1.5 s).
    last_data: Instant,
    /// The server tick whose login tick this connection has had (`ListenThread.tick` runs once per server tick; the sockets are polled
    /// before and after it).
    counted_tick: i32,
    /// When a connection that was closed from our side (`RemoteConnection.close()`) is dropped for good: two seconds after the close,
    /// unless the client has gone by then (what was queued is written meanwhile; the reader reads no more).
    close_at: Option<Instant>,
    /// `MCRS|Compat`: the compat the client said it has (a client of our protocol sends it before its `REGISTER`).
    compat: Option<u32>,
}

pub struct Listener {
    listener: TcpListener,
    conns: Vec<Conn>,
    key: RsaPrivateKey,
    public_der: Vec<u8>,
    pub motd: String,
    /// Count a login tick on every poll instead of once per server tick (a test that polls without ticking the server).
    pub count_every_poll: bool,
    /// SRV-UPDATE (`serve-client-updates`): the client update of the `updates/` folder. None (the default) is vanilla: the ping answer is the
    /// 1.6 one and the download request's id is a "Bad packet id".
    pub updates: Option<std::sync::Arc<mc_update::server::UpdateServer>>,
    /// The compat a client of our protocol must have to join (`MCRS|Compat`; a vanilla-protocol client says nothing and is not checked).
    /// Tests change it to play an older or newer server.
    pub server_compat: u32,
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

/// The most packets (and bytes) a player may have waiting for the tick's handler; a client that sends faster than the 1001 a tick the
/// handler reads is "disconnect.overflow" (a valid client sends a few dozen a tick).
pub const MAX_QUEUED_PACKETS: usize = 4096;
pub const MAX_QUEUED_BYTES: usize = 1024 * 1024;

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

fn who(c: &Conn) -> &str {
    c.name.as_deref().unwrap_or(&c.addr)
}

impl Listener {
    pub fn bind(host: &str, port: u16, motd: &str) -> std::io::Result<Self> {
        let listener = TcpListener::bind((host, port))?;
        listener.set_nonblocking(true)?;
        let key = RsaPrivateKey::new(&mut rand::thread_rng(), 1024).expect("an RSA key");
        let public_der = key.to_public_key().to_public_key_der().expect("the public key encodes").as_bytes().to_vec();
        Ok(Self { listener, conns: Vec::new(), key, public_der, motd: motd.to_string(), count_every_poll: false, updates: None, server_compat: mc_update::COMPAT })
    }

    /// The port the listener is bound to (the one the OS gave for port 0).
    pub fn local_port(&self) -> u16 {
        self.listener.local_addr().map_or(0, |a| a.port())
    }

    fn send(c: &mut Conn, p: &dyn Packet) {
        Self::send_raw(c, frame(p));
    }

    fn send_raw(c: &mut Conn, mut bytes: Vec<u8>) {
        if let Some(e) = &mut c.enc {
            e.encrypt(&mut bytes);
        }
        c.wbuf.extend_from_slice(&bytes);
    }

    fn disconnect(c: &mut Conn, reason: &str) {
        eprintln!("Disconnecting {}: {reason}", who(c));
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
            std::thread::sleep((until - now).min(Duration::from_millis(1)));
        }
    }

    /// [`Listener::poll`] with the tick the packets read are queued for: the next one between ticks; inside a tick's connection phase
    /// (the integrated server's `ListenThread.tick()`) the tick that is running, whose handlers come right after.
    pub fn poll_at(&mut self, server: &mut Server, next_tick: i32) {
        // VOICE: the relay's frames for listeners on the TCP fallback go to their outboxes before the sockets are written (nothing with voice off)
        server.net().voice_pump();
        while let Ok((stream, a)) = self.listener.accept() {
            let _ = stream.set_nonblocking(true);
            let _ = stream.set_nodelay(true);
            self.conns.push(Conn {
                stream,
                addr: a.to_string(),
                state: State::Login,
                rbuf: Vec::new(),
                dec: None,
                enc: None,
                name: None,
                nonce: [0; 4],
                accepted: false,
                authenticating: false,
                ticks: 0,
                wbuf: Vec::new(),
                close_after_flush: false,
                player: None,
                last_data: Instant::now(),
                counted_tick: -1,
                close_at: None,
                compat: None,
            });
        }
        let mut conns = std::mem::take(&mut self.conns);
        for c in conns.iter_mut() {
            self.service(c, server, next_tick);
        }
        self.conns = conns;
        self.reap(server);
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
                server.net().departed.retain(|p| p.conn != eid);
            }
        }
        conns.retain(|c| c.state != State::Closed);
        self.conns = conns;
    }

    /// The reader of `RemoteConnection` met an exception (a bad packet id, a string too long, a read timeout ...): the connection is closed
    /// at once, with no packet to the client.
    fn fail(c: &mut Conn, why: &str) {
        eprintln!("{} lost connection: Internal exception: {why}", who(c));
        c.state = State::Closed;
    }

    fn service(&self, c: &mut Conn, server: &mut Server, next_tick: i32) {
        let mut buf = [0u8; 8192];
        loop {
            match c.stream.read(&mut buf) {
                Ok(0) => {
                    c.state = State::Closed;
                    eprintln!("{} lost connection", who(c));
                    return;
                }
                Ok(n) => {
                    c.last_data = Instant::now();
                    let mut chunk = buf[..n].to_vec();
                    if let Some(d) = &mut c.dec {
                        d.decrypt(&mut chunk);
                    }
                    c.rbuf.extend_from_slice(&chunk);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => {
                    c.state = State::Closed;
                    eprintln!("{} lost connection: {e}", who(c));
                    return;
                }
            }
        }
        // (`socket.setSoTimeout(30000)`: a connection that sends nothing for 30 s is dropped)
        if c.last_data.elapsed() > Duration::from_secs(30) && !c.close_after_flush {
            Self::fail(c, "java.net.SocketTimeoutException: Read timed out");
            return;
        }
        while !c.rbuf.is_empty() && !c.close_after_flush && c.state != State::Closed {
            let id = c.rbuf[0];
            // (the original's reader blocks for the rest of a ping that arrived in pieces, 1.5 s at most (`setSoTimeout(1500)`), then
            // reads what it has: `PingHostPacket.read` swallows the failure)
            if id == 254 && !ping_complete(&c.rbuf[1..]) && c.last_data.elapsed() < Duration::from_millis(1500) {
                break;
            }
            // SRV-UPDATE: a client that wants the server's update asks for it before any handshake; the connection goes to the download thread
            if id == mc_update::proto::PACKET_ID && c.state == State::Login && c.name.is_none() && c.dec.is_none() {
                if let Some(updates) = &self.updates {
                    if c.rbuf.len() < mc_update::proto::REQUEST_LEN {
                        break;
                    }
                    let request = c.rbuf[..mc_update::proto::REQUEST_LEN].to_vec();
                    if let (Ok(clone), Ok(peer)) = (c.stream.try_clone(), c.stream.peer_addr()) {
                        updates.spawn(clone, request, peer.ip());
                    }
                    // (this end is dropped: the clone keeps the socket open for the download thread)
                    c.rbuf.clear();
                    c.state = State::Closed;
                    break;
                }
            }
            if !C2S.contains(&id) {
                Self::fail(c, &format!("java.io.IOException: Bad packet id {id}"));
                break;
            }
            // (a state's unknown id is `handleUnknownPacket`: the login state does not parse what it will not use)
            if c.state == State::Login && !LOGIN_IDS.contains(&id) {
                Self::disconnect(c, "Protocol error");
                break;
            }
            let Some(mut p) = mc_net::create(id) else {
                Self::fail(c, &format!("java.io.IOException: Bad packet id {id}"));
                break;
            };
            let mut r = In::new(&c.rbuf[1..]);
            match p.read(&mut r) {
                Err(NetError::Eof) => break,
                Err(e) => {
                    Self::fail(c, &format!("{e:?}"));
                    break;
                }
                Ok(()) => {}
            }
            let used = c.rbuf.len() - r.remaining();
            let raw: Vec<u8> = c.rbuf[..used].to_vec();
            c.rbuf.drain(..used);
            self.handle(c, server, next_tick, id, &raw);
        }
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
                    eprintln!("Failed to handle packet for {}: java.lang.NullPointerException", c.addr);
                    Self::disconnect(c, "Internal server error");
                    Self::write_out(c, server);
                    return;
                };
                if let Some(reason) = net.can_login(&ip, &name) {
                    Self::disconnect(c, &reason);
                } else {
                    // PlayerManager.createForLogin: a player of that name (ignoring case) already in the game is let go of first
                    server.kick_same_name(&name, "You logged in from another location");
                    eprintln!("{name} [{}] logged in", c.addr);
                    let idx = server.login(&name);
                    // (ServerPlayerEntity.getIp: the address of the connection)
                    server.net().players[idx].ip = Some(ip);
                    c.player = Some(server.net().players[idx].conn);
                    c.state = State::Play;
                }
            } else if c.ticks > 600 && first {
                Self::disconnect(c, "Took too long to log in");
            }
        }
        Self::write_out(c, server);
    }

    /// The outbox of the connection's player (or, for one the server let go of, its last packets and the close) into the socket.
    fn write_out(c: &mut Conn, server: &mut Server) {
        Self::write_out_net(c, server.net());
    }

    /// [`Listener::write_out`] on the server's state: the mid-tick flush of [`Net::flush_now`] has no `Server`, only the `Net`.
    fn write_out_net(c: &mut Conn, net: &mut Net) {
        if let Some(eid) = c.player {
            let out = if let Some(p) = net.players.iter_mut().find(|p| p.conn == eid) {
                // the keep-alive leaves now: its send time is the write, not the tick that queued it (tick work after it is not wire time)
                if p.keepalive_unwritten && !p.outbox.is_empty() {
                    p.keepalive_unwritten = false;
                    p.keepalive_sent = p.keepalive_sent.map(|(_, id)| (Instant::now(), id));
                }
                std::mem::take(&mut p.outbox)
            } else if let Some(i) = net.departed.iter().position(|p| p.conn == eid) {
                // the server let the player go (a kick): what it was sent last, then the connection closes
                let mut p = net.departed.remove(i);
                c.player = None;
                c.close_after_flush = true;
                // (`NetworkManager.serverShutdown` after the 255: what the removal sends the kicked player later - the chunk unloads, its
                // own "left the game" - is dropped, as `closed_at` records. The original client fails in its world tick on a chat
                // line that follows the kick: a kicked or banned original client crashed.)
                if let Some(n) = p.closed_at {
                    p.outbox.truncate(n);
                }
                p.outbox
            } else {
                Vec::new()
            };
            if !out.is_empty() {
                Self::send_raw(c, out);
            }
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
        if c.wbuf.len() > MAX_PENDING_SEND && !c.close_after_flush {
            // `RemoteConnection.send`: a queue past 2 MB is "disconnect.overflow"; the client does not read, so nothing more is sent to it
            eprintln!("{} lost connection: disconnect.overflow", who(c));
            c.wbuf.clear();
            c.state = State::Closed;
            return;
        }
        if c.close_after_flush && c.wbuf.is_empty() {
            // (`close()`: the writer sends the queue, and `disconnect("disconnect.closed")` follows 2 s later if the socket is still open)
            let now = Instant::now();
            match c.close_at {
                None => c.close_at = Some(now + Duration::from_secs(2)),
                Some(t) if now >= t => c.state = State::Closed,
                Some(_) => {}
            }
        }
    }

    fn handle(&self, c: &mut Conn, server: &mut Server, next_tick: i32, id: u8, raw: &[u8]) {
        match c.state {
            State::Play => match id {
                // the keep-alive answer is stamped as it is read (not queued for the tick: `Net::keepalive_answered`)
                0 => {
                    if let Some(eid) = c.player {
                        if let Some(idx) = server.net().players.iter().position(|p| p.conn == eid) {
                            let k: mc_net::packets_gen::KeepAlive = parse(raw);
                            server.net().keepalive_answered(idx, k.timeMillis, Instant::now());
                        }
                    }
                }
                id if is_queued(id) => {
                    // the join-time compat check: a client of our protocol says its compat before its REGISTER (a vanilla one says nothing)
                    if id == 250 {
                        let p: mc_net::packets::CustomPayload = parse(raw);
                        let channel = p.channel.to_string_lossy();
                        // (the version to update to is looked up only when a check is due: the updates folder may be rescanned)
                        let due = channel == mc_net::compat_channel::CHANNEL || channel == "REGISTER";
                        let version = if due { self.updates.as_ref().and_then(|u| u.announce()).map(|a| a.version) } else { None };
                        let (seen, kick) = mc_net::compat_channel::on_payload(
                            self.server_compat,
                            version.as_deref().unwrap_or(""),
                            c.compat,
                            &channel,
                            p.data.as_deref().unwrap_or(&[]),
                        );
                        c.compat = seen;
                        if let (Some(reason), Some(eid)) = (kick, c.player) {
                            eprintln!("{} was kicked: {reason}", who(c));
                            return server.disconnect_conn(eid, &reason);
                        }
                    }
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
                    eprintln!("{} left the game", who(c));
                    c.state = State::Closed;
                }
                // (`handlePlayerRespawn` does nothing)
                9 => {}
                // VOICE: a frame of the TCP fallback goes straight to the relay thread (not through the tick); ignored with voice off
                mc_net::voice_packet::ID => {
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
                    let r: ClientReply = parse(raw);
                    // (the reader thread decrypts the secret as the packet comes in: a block that is no RSA block, or a secret that is no
                    // AES key, is an exception that closes the connection)
                    let secret = match self.key.decrypt(Pkcs1v15Encrypt, &r.reply) {
                        Ok(s) if s.len() == 16 => s,
                        _ => return Self::fail(c, "javax.crypto.BadPaddingException"),
                    };
                    // (the handler then reads the nonce: an exception there is the listener's "Internal server error")
                    let Ok(n) = self.key.decrypt(Pkcs1v15Encrypt, &r.nonce) else {
                        eprintln!("Failed to handle packet for {}: javax.crypto.BadPaddingException", who(c));
                        return Self::disconnect(c, "Internal server error");
                    };
                    if n != c.nonce {
                        return Self::disconnect(c, "Invalid client reply");
                    }
                    // the empty reply goes out in the clear, then both directions are encrypted (what follows in the read buffer was read
                    // in the clear: it is decrypted now)
                    Self::send(c, &ClientReply::default());
                    c.enc = Some(Cfb8::new(&secret));
                    let mut d = Cfb8::new(&secret);
                    d.decrypt(&mut c.rbuf);
                    c.dec = Some(d);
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
                        eprintln!("{} lost connection: Internal exception: java.lang.NullPointerException", who(c));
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

/// Whether `PingHost.read` has all the bytes it reads (`body`: after the id): a short buffer is the original blocking for more.
fn ping_complete(body: &[u8]) -> bool {
    let mut r = In::new(body);
    let mut all = || -> Result<(), NetError> {
        r.byte()?;
        r.byte()?;
        r.string(255)?;
        r.short()?;
        if r.byte()? >= 73 {
            r.string(255)?;
            r.int()?;
        }
        Ok(())
    };
    !matches!(all(), Err(NetError::Eof))
}

#[cfg(test)]
mod tests {
    use super::{is_queued, ping_complete, ping_reply};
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
