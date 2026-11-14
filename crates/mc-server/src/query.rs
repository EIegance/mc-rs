//! The query listener of a dedicated server (`net.minecraft.server.rcon.QueryResponseHandler` of 1.6.4, the GameSpy 4 protocol over
//! UDP), enabled by `enable-query=true`: a handshake gives the client a challenge token, which its basic (15 bytes: no) and full
//! (15 bytes: with four padding bytes) stat requests must carry. Polled by the server's tick, no thread.
//!
//! Wire, big-endian unless noted: request `FE FD`, type, session id (4 bytes), then the token (4 bytes, BE) for stat requests.
//! Types: 9 handshake (reply: 9, the session id, the token in decimal, NUL), 0 stat (basic: the server's name, game, world, player
//! counts, port (LE), address; full: the key/value list, then the player list). Anything else gets no reply.
//!
//! Quirks kept on purpose (`QueryResponseHandler`): the tokens of every client are dropped every 30 s (since the query started, at
//! the first packet after the interval); the full stat is served from the last one built while it is under 5 s old, with the
//! asking session's id put in; the reply to a handshake repeats the session bytes the request carried, and the packet buffer keeps
//! what an earlier, shorter packet left past its end.

use crate::properties::ServerProperties;
use crate::Server;
use mc_jvm::JavaRandom;
use std::collections::HashMap;
use std::net::{SocketAddr, UdpSocket};

/// `new byte[1460]` (`QueryResponseHandler.packetBuffer`).
const PACKET_LIMIT: usize = 1460;
/// The full stat is served from the last one built for this long (`createRulesReply`: 5000 ms).
const RULES_CACHE_MS: i64 = 5000;
/// The challenge tokens are dropped at this interval (`cleanUp`: 30000 ms).
const CLEAN_MS: i64 = 30000;

/// `QueryResponseHandler.Query`: a handshake's session id (4 bytes), its token, and when it was made.
struct Query {
    start_ms: i64,
    id: i32,
    message: [u8; 4],
}

/// `QueryResponseHandler` after `start()`: the socket, the values read at construction (`motd`, the world's name, the player
/// maximum, the host address), and the state of the protocol.
pub struct QueryServer {
    socket: UdpSocket,
    motd: String,
    world_name: String,
    max_players: i32,
    host_ip: String,
    port: i32,
    queries: HashMap<SocketAddr, Query>,
    packet_buffer: Vec<u8>,
    last_clean_ms: i64,
    last_response_ms: i64,
    rules_cache: Vec<u8>,
    random: JavaRandom,
}

/// `QueryResponseHandler(server)` and `start()`: `query.port` read (added to the file when missing); when it is 0 it becomes the
/// server's port, written with `debug=false`; the host address (`hostIp`: the listening address, or the machine's own when the server
/// listens on every address); then the socket, or the warning vanilla prints. `ip` is the address the server listens on.
pub fn start(props: &mut ServerProperties, ip: &str, server_port: i32, motd: &str, world_name: &str, max_players: i32) -> Option<QueryServer> {
    let mut query_port = props.get_int("query.port", 0);
    let file = props.path().map_or("No settings file".to_string(), |p| p.display().to_string());
    let mut ip = ip.to_string();
    let mut host_ip = "0.0.0.0".to_string();
    if !ip.is_empty() && host_ip != ip {
        host_ip = ip.clone();
    } else {
        ip = "0.0.0.0".to_string();
        match local_host_ip() {
            Some(a) => host_ip = a,
            None => crate::slog!("Unable to determine local host IP, please set server-ip in '{file}' : no address for this host"),
        }
    }
    if query_port == 0 {
        query_port = server_port;
        crate::slog!("Setting default query port to {query_port}");
        props.set("query.port", query_port);
        props.set("debug", false);
        props.save();
    }
    if !(query_port > 0 && query_port <= 65535) {
        crate::slog!("Invalid query port {query_port} found in '{file}' (queries disabled)");
        return None;
    }
    let socket = match UdpSocket::bind((ip.as_str(), query_port as u16)) {
        Ok(s) => s,
        Err(e) => {
            crate::slog!("Unable to initialise query system on {ip}:{query_port} (Socket): {e}");
            return None;
        }
    };
    let _ = socket.set_nonblocking(true);
    let seed = crate::settings::unseeded_random_long(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as i64).unwrap_or(1));
    crate::slog!("Query running on {ip}:{query_port}");
    let now = now_ms();
    Some(QueryServer {
        socket,
        motd: motd.to_string(),
        world_name: world_name.to_string(),
        max_players,
        host_ip,
        port: server_port,
        queries: HashMap::new(),
        packet_buffer: vec![0; PACKET_LIMIT],
        last_clean_ms: now,
        last_response_ms: 0,
        rules_cache: Vec::new(),
        random: JavaRandom::new(seed),
    })
}

/// `MinecraftServer.getTimeMillis()`.
fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// `InetAddress.getLocalHost().getHostAddress()`: the machine's name, resolved to its first IPv4 address.
fn local_host_ip() -> Option<String> {
    let name = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok().map(|s| s.trim().to_string()))?;
    use std::net::ToSocketAddrs;
    (name.as_str(), 0).to_socket_addrs().ok()?.find(|a| a.is_ipv4()).map(|a| a.ip().to_string())
}

/// `DataStreamHelper`: the reply being built. `writeBytes` writes the low byte of each character, then a NUL.
#[derive(Default)]
struct Reply(Vec<u8>);

impl Reply {
    fn byte(&mut self, b: u8) -> &mut Self {
        self.0.push(b);
        self
    }
    fn bytes(&mut self, b: &[u8]) -> &mut Self {
        self.0.extend_from_slice(b);
        self
    }
    fn name(&mut self, s: &str) -> &mut Self {
        self.0.extend(s.encode_utf16().map(|c| c as u8));
        self.0.push(0);
        self
    }
    fn short_le(&mut self, v: i16) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
}

impl QueryServer {
    /// One pass of `QueryResponseHandler.run`: `cleanUp` and every datagram waiting (`handle`), then `cleanUp` again on the timeout.
    pub fn poll(&mut self, server: &mut Server) {
        self.clean_up();
        // (an error ends the pass: a would-block, or an ICMP port-unreachable, which the original ignores as PortUnreachableException)
        while let Ok((n, from)) = self.socket.recv_from(&mut self.packet_buffer) {
            self.clean_up();
            self.handle(server, n, from);
        }
    }

    /// `QueryResponseHandler.handle(packet)`: the packet's length and the buffer's bytes as the packet left them.
    fn handle(&mut self, server: &mut Server, n: usize, from: SocketAddr) {
        let buf = self.packet_buffer.clone();
        if n < 3 || buf[0] != 0xFE || buf[1] != 0xFD {
            return;
        }
        match buf[2] {
            0 => {
                if !self.is_valid_query(&buf, n, from) {
                    return;
                }
                let reply = if n == 15 { self.rules_reply(server, from) } else { self.status_reply(server, from) };
                self.send(&reply, from);
            }
            9 => {
                let reply = self.create_query(&buf, from);
                self.send(&reply, from);
            }
            _ => {}
        }
    }

    fn send(&self, reply: &[u8], to: SocketAddr) {
        let _ = self.socket.send_to(reply, to);
    }

    /// `isValidQuery`: the sender has a handshake, and the token it carries is that handshake's (`getIntBE(buf, 7, length)`: 0 when
    /// the packet is shorter than 11 bytes).
    fn is_valid_query(&self, buf: &[u8], n: usize, from: SocketAddr) -> bool {
        let Some(q) = self.queries.get(&from) else { return false };
        let token = if (n as i64) - 7 - 4 < 0 { 0 } else { i32::from_be_bytes([buf[7], buf[8], buf[9], buf[10]]) };
        q.id == token
    }

    /// `createQuery`: a new token for the sender (replacing its old one), and the handshake reply: 9, the session bytes, the token.
    fn create_query(&mut self, buf: &[u8], from: SocketAddr) -> Vec<u8> {
        let message = [buf[3], buf[4], buf[5], buf[6]];
        let id = self.random.next_int_bounded(16777216);
        let now = now_ms();
        self.queries.insert(from, Query { start_ms: now, id, message });
        let mut r = Reply::default();
        r.byte(9).bytes(&message).bytes(id.to_string().as_bytes()).byte(0);
        r.0
    }

    /// `getMessageBytes(address)`: the session id the sender's handshake gave.
    fn session(&self, from: SocketAddr) -> [u8; 4] {
        self.queries.get(&from).map_or([0; 4], |q| q.message)
    }

    /// `QueryResponseHandler.handle`'s status reply (the basic stat).
    fn status_reply(&self, server: &mut Server, from: SocketAddr) -> Vec<u8> {
        let count = server.net().players.len();
        let mut r = Reply::default();
        r.byte(0).bytes(&self.session(from));
        r.name(&self.motd).name("SMP").name(&self.world_name).name(&count.to_string()).name(&self.max_players.to_string());
        r.short_le(self.port as i16);
        r.name(&self.host_ip);
        r.0
    }

    /// `createRulesReply`: the full stat. Served from the last one built when that is under 5 s old (the session id patched in);
    /// otherwise built now: the key/value list, then the player names, last joined first.
    fn rules_reply(&mut self, server: &mut Server, from: SocketAddr) -> Vec<u8> {
        let now = now_ms();
        if now < self.last_response_ms + RULES_CACHE_MS {
            let mut cached = self.rules_cache.clone();
            let session = self.session(from);
            cached[1..5].copy_from_slice(&session);
            return cached;
        }
        self.last_response_ms = now;
        let names: Vec<String> = server.net().players.iter().map(|p| p.name.clone()).collect();
        let count = names.len();
        let mut r = Reply::default();
        r.byte(0).bytes(&self.session(from));
        r.name("splitnum").byte(128).byte(0);
        r.name("hostname").name(&self.motd);
        r.name("gametype").name("SMP");
        r.name("game_id").name("MINECRAFT");
        r.name("version").name("1.6.4");
        r.name("plugins").name("");
        r.name("map").name(&self.world_name);
        r.name("numplayers").name(&count.to_string());
        r.name("maxplayers").name(&self.max_players.to_string());
        r.name("hostport").name(&self.port.to_string());
        r.name("hostip").name(&self.host_ip);
        r.byte(0).byte(1);
        r.name("player_").byte(0);
        // `(byte) names.length` and `(byte) (count - 1)`: the loop walks the names from the last down to the first
        let var5 = count as i8;
        let mut var6 = (var5 as i32 - 1) as i8;
        while var6 >= 0 {
            if let Some(n) = names.get(var6 as usize) {
                r.name(n);
            }
            var6 = var6.wrapping_sub(1);
        }
        r.byte(0);
        self.rules_cache = r.0.clone();
        r.0
    }

    /// `cleanUp`: once per 30 s, every token made before now is dropped.
    fn clean_up(&mut self) {
        let now = now_ms();
        if now >= self.last_clean_ms + CLEAN_MS {
            self.last_clean_ms = now;
            self.queries.retain(|_, q| q.start_ms >= now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_fields_are_nul_terminated_low_bytes() {
        let mut r = Reply::default();
        r.name("ab").short_le(0x1234);
        assert_eq!(r.0, vec![b'a', b'b', 0, 0x34, 0x12]);
    }
}
