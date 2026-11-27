//! The client's end of the voice transport (PLAN section 2, slice V2): a non-blocking UDP socket to the server, the session's AEAD, pings, and the **automatic
//! fallback to the game connection** when UDP does not get through. Time is passed in (`now_ms`, any monotonic clock) so the tests run it without sleeping.
//!
//! - **Connecting**: a ping every 250 ms. The first authenticated `Pong` makes the transport [`Transport::Udp`]. No pong within [`CONNECT_TIMEOUT_MS`] is the
//!   fallback.
//! - **Udp**: a ping every second (it keeps the NAT mapping open too). More than half of the pings of the last 10 s unanswered, or no pong for
//!   [`SILENCE_MS`], is the fallback.
//! - **Tcp**: audio goes in packet 248 over the game connection (the caller moves [`Link::take_tcp_out`] to it and feeds what arrives to
//!   [`Link::on_tcp_voice`]). Every [`RETRY_MS`] the link pings over UDP again; a pong switches back.
//!
//! Every change of transport queues a `MCRS|Voice` `Transport` message ([`Link::take_control`]) so the server sends this client's audio the same way.

use crate::control::{self, Hello};
use crate::wire::{self, Dir, Kind, Session, VoiceIn};
use std::collections::VecDeque;
use std::io;
use std::net::{SocketAddr, UdpSocket};

pub const CONNECT_PING_MS: u64 = 250;
pub const PING_MS: u64 = 1_000;
pub const CONNECT_TIMEOUT_MS: u64 = 3_000;
pub const SILENCE_MS: u64 = 5_000;
pub const LOSS_WINDOW_MS: u64 = 10_000;
pub const RETRY_MS: u64 = 60_000;

/// How the audio travels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    /// The first pings are out; no answer yet.
    Connecting,
    Udp,
    /// The fallback over the game connection.
    Tcp,
}

/// Counters for the Voice screen and the tests.
#[derive(Clone, Copy, Debug, Default)]
pub struct LinkStats {
    pub pings_sent: u64,
    pub pongs: u64,
    pub mic_sent_udp: u64,
    pub mic_sent_tcp: u64,
    pub voice_in_udp: u64,
    pub voice_in_tcp: u64,
    pub rejected: u64,
}

pub struct Link {
    socket: Option<UdpSocket>,
    server: SocketAddr,
    session: Session,
    transport: Transport,
    pub hello: Hello,
    started_ms: u64,
    last_ping_ms: Option<u64>,
    last_pong_ms: Option<u64>,
    next_nonce: u64,
    /// `(nonce, sent_ms, answered)` of the pings of the loss window.
    pings: VecDeque<(u64, u64, bool)>,
    tcp_since_ms: u64,
    probe_burst: u8,
    rtt_ms: Option<u32>,
    control_out: Vec<Vec<u8>>,
    tcp_out: Vec<Vec<u8>>,
    incoming: Vec<VoiceIn>,
    pub stats: LinkStats,
    payload: Vec<u8>,
    dgram: Vec<u8>,
}

impl Link {
    /// The link for the server's `Hello`; `server_ip` is where the game connection goes (the voice socket has the same address). `udp_port` 0 in the hello (or a
    /// socket that cannot be made) starts on the fallback.
    pub fn new(hello: Hello, server_ip: std::net::IpAddr, now_ms: u64) -> Link {
        Link::resume(hello, server_ip, now_ms, 0)
    }

    /// Like [`Link::new`] for a session the server already holds (the same Hello): the datagrams continue at `counter` (see [`Link::send_counter`]), so
    /// the server's replay window accepts them and no nonce repeats under the key.
    pub fn resume(hello: Hello, server_ip: std::net::IpAddr, now_ms: u64, counter: u64) -> Link {
        let server = SocketAddr::new(server_ip, hello.udp_port);
        let socket = if hello.udp_port == 0 { None } else { open_socket(&server).ok() };
        let mut l = Link {
            socket,
            server,
            session: Session::with_counter(hello.session, &hello.key, Dir::ToServer, counter),
            transport: Transport::Connecting,
            hello: hello.clone(),
            started_ms: now_ms,
            last_ping_ms: None,
            last_pong_ms: None,
            next_nonce: 1,
            pings: VecDeque::new(),
            tcp_since_ms: now_ms,
            probe_burst: 0,
            rtt_ms: None,
            control_out: vec![control::encode_ready(0)],
            tcp_out: Vec::new(),
            incoming: Vec::new(),
            stats: LinkStats::default(),
            payload: Vec::new(),
            dgram: Vec::new(),
        };
        if l.socket.is_none() {
            l.go_tcp(now_ms);
        }
        l
    }

    /// The counter of the next datagram: keep it to [`Link::resume`] the session after the link is dropped.
    pub fn send_counter(&self) -> u64 {
        self.session.next_counter()
    }

    pub fn transport(&self) -> Transport {
        self.transport
    }

    /// The round trip of the last answered ping.
    pub fn rtt_ms(&self) -> Option<u32> {
        self.rtt_ms
    }

    fn go_tcp(&mut self, now_ms: u64) {
        if self.transport != Transport::Tcp {
            self.transport = Transport::Tcp;
            self.tcp_since_ms = now_ms;
            self.probe_burst = 0;
            self.control_out.push(control::encode_transport(true));
        }
    }

    fn go_udp(&mut self) {
        if self.transport == Transport::Tcp {
            self.control_out.push(control::encode_transport(false));
        }
        self.transport = Transport::Udp;
    }

    fn send_ping(&mut self, now_ms: u64) {
        let Some(sock) = &self.socket else { return };
        let nonce = self.next_nonce;
        self.next_nonce += 1;
        self.dgram.clear();
        self.session.seal(Kind::Ping, &nonce.to_be_bytes(), &mut self.dgram);
        let _ = sock.send_to(&self.dgram, self.server);
        self.pings.push_back((nonce, now_ms, false));
        self.last_ping_ms = Some(now_ms);
        self.stats.pings_sent += 1;
    }

    /// Reads the socket and runs the timers. Voice frames that arrived are in [`Link::take_incoming`] afterwards.
    pub fn poll(&mut self, now_ms: u64) {
        let mut buf = [0u8; wire::MAX_DATAGRAM + 64];
        // (taken out for the loop: the handlers below borrow the link)
        let socket = self.socket.take();
        if let Some(sock) = &socket {
            // (bounded: a flood of junk cannot keep the caller in here)
            for _ in 0..512 {
                match sock.recv_from(&mut buf) {
                    Ok((n, _from)) => {
                        let mut payload = std::mem::take(&mut self.payload);
                        match self.session.open(&buf[..n], &mut payload) {
                            Ok(Kind::Pong) => {
                                if payload.len() == 8 {
                                    let nonce = u64::from_be_bytes(payload[..8].try_into().expect("8 bytes"));
                                    self.on_pong(nonce, now_ms);
                                }
                            }
                            Ok(Kind::Voice) => {
                                if let Some(v) = wire::parse_voice(&payload) {
                                    self.stats.voice_in_udp += 1;
                                    self.incoming.push(v);
                                }
                            }
                            Ok(_) => {}
                            Err(_) => self.stats.rejected += 1,
                        }
                        self.payload = payload;
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    // (Windows reports an earlier ICMP "port unreachable" on the socket: not a failure of the next read)
                    Err(e) if matches!(e.kind(), io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionRefused | io::ErrorKind::Interrupted) => continue,
                    Err(_) => break,
                }
            }
        }
        self.socket = socket;
        self.timers(now_ms);
    }

    fn on_pong(&mut self, nonce: u64, now_ms: u64) {
        let Some(entry) = self.pings.iter_mut().find(|p| p.0 == nonce && !p.2) else { return };
        entry.2 = true;
        self.rtt_ms = Some(now_ms.saturating_sub(entry.1) as u32);
        self.last_pong_ms = Some(now_ms);
        self.stats.pongs += 1;
        match self.transport {
            Transport::Connecting | Transport::Tcp => self.go_udp(),
            Transport::Udp => {}
        }
    }

    fn timers(&mut self, now_ms: u64) {
        while self.pings.front().is_some_and(|p| now_ms.saturating_sub(p.1) > LOSS_WINDOW_MS) {
            self.pings.pop_front();
        }
        match self.transport {
            Transport::Connecting => {
                if self.last_ping_ms.is_none_or(|t| now_ms.saturating_sub(t) >= CONNECT_PING_MS) {
                    self.send_ping(now_ms);
                }
                if now_ms.saturating_sub(self.started_ms) >= CONNECT_TIMEOUT_MS {
                    self.go_tcp(now_ms);
                }
            }
            Transport::Udp => {
                if self.last_ping_ms.is_none_or(|t| now_ms.saturating_sub(t) >= PING_MS) {
                    self.send_ping(now_ms);
                }
                // pings that had 2 s to be answered
                let (matured, answered) = self.pings.iter().filter(|p| now_ms.saturating_sub(p.1) >= 2_000).fold((0u32, 0u32), |(m, a), p| (m + 1, a + p.2 as u32));
                let silent = self.last_pong_ms.is_none_or(|t| now_ms.saturating_sub(t) >= SILENCE_MS);
                if silent || (matured >= 6 && answered * 2 < matured) {
                    self.go_tcp(now_ms);
                }
            }
            Transport::Tcp => {
                // every minute: three pings half a second apart; a pong switches back
                let since = now_ms.saturating_sub(self.tcp_since_ms);
                if since >= RETRY_MS && self.probe_burst < 3 && self.last_ping_ms.is_none_or(|t| now_ms.saturating_sub(t) >= 500) {
                    self.probe_burst += 1;
                    self.send_ping(now_ms);
                    if self.probe_burst == 3 {
                        self.tcp_since_ms = now_ms;
                        self.probe_burst = 0;
                    }
                }
            }
        }
    }

    /// One microphone frame: over UDP, or queued for packet 248 on the fallback.
    pub fn send_mic(&mut self, seq: u32, flags: u8, opus: &[u8]) {
        if opus.is_empty() || opus.len() > wire::MAX_OPUS {
            return;
        }
        let mut body = std::mem::take(&mut self.payload);
        wire::mic_payload(seq, flags, opus, &mut body);
        match (self.transport, &self.socket) {
            (Transport::Tcp, _) | (_, None) => {
                self.tcp_out.push(body.clone());
                self.stats.mic_sent_tcp += 1;
            }
            (_, Some(sock)) => {
                self.dgram.clear();
                self.session.seal(Kind::Mic, &body, &mut self.dgram);
                let _ = sock.send_to(&self.dgram, self.server);
                self.stats.mic_sent_udp += 1;
            }
        }
        self.payload = body;
    }

    /// A packet 248 body from the server (the fallback's voice frame).
    pub fn on_tcp_voice(&mut self, body: &[u8]) {
        if let Some(v) = wire::parse_voice(body) {
            self.stats.voice_in_tcp += 1;
            self.incoming.push(v);
        }
    }

    /// The voice frames received since the last call.
    pub fn take_incoming(&mut self) -> Vec<VoiceIn> {
        std::mem::take(&mut self.incoming)
    }

    /// `MCRS|Voice` messages to send over the game connection.
    pub fn take_control(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.control_out)
    }

    /// Packet 248 bodies (`Mic` payloads) to send over the game connection.
    pub fn take_tcp_out(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.tcp_out)
    }
}

fn open_socket(server: &SocketAddr) -> io::Result<UdpSocket> {
    let bind: SocketAddr = if server.is_ipv4() { "0.0.0.0:0".parse().expect("an address") } else { "[::]:0".parse().expect("an address") };
    let s = UdpSocket::bind(bind)?;
    s.set_nonblocking(true)?;
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hello(port: u16) -> Hello {
        Hello { udp_port: port, session: 77, key: [3; 32], range: 48, shout_range: 112, whisper_range: 8, max_bitrate_kbps: 48, flags: 0 }
    }

    /// A UDP port nothing listens on (a bound socket that is dropped).
    fn dead_port() -> u16 {
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        s.local_addr().unwrap().port()
    }

    #[test]
    fn a_new_link_announces_itself_and_pings_at_once() {
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        server.set_nonblocking(true).unwrap();
        let mut l = Link::new(hello(server.local_addr().unwrap().port()), "127.0.0.1".parse().unwrap(), 0);
        assert_eq!(l.take_control(), [control::encode_ready(0)]);
        assert_eq!(l.transport(), Transport::Connecting);
        l.poll(0);
        std::thread::sleep(std::time::Duration::from_millis(30));
        let mut buf = [0u8; 256];
        let (n, _) = server.recv_from(&mut buf).expect("the first ping");
        let mut s = Session::new(77, &[3; 32], Dir::ToClient);
        let mut p = Vec::new();
        assert_eq!(s.open(&buf[..n], &mut p), Ok(Kind::Ping));
        assert_eq!(p.len(), 8);
    }

    #[test]
    fn with_no_answer_the_link_falls_back_to_tcp_after_three_seconds_and_says_so() {
        let mut l = Link::new(hello(dead_port()), "127.0.0.1".parse().unwrap(), 0);
        l.take_control();
        for t in (0..2_900).step_by(50) {
            l.poll(t);
            assert_eq!(l.transport(), Transport::Connecting, "at {t}");
        }
        l.poll(3_000);
        assert_eq!(l.transport(), Transport::Tcp);
        assert_eq!(l.take_control(), [control::encode_transport(true)]);
        // from now on the microphone frames go to the game connection
        l.send_mic(1, 0, b"opus");
        l.send_mic(2, 1, b"opus2");
        let out = l.take_tcp_out();
        assert_eq!(out.len(), 2);
        assert_eq!(wire::parse_mic(&out[1]), Some((2, 1, &b"opus2"[..])));
        assert_eq!(l.stats.mic_sent_udp, 0);
        // ... and a frame from the server's packet 248 arrives
        let mut body = Vec::new();
        wire::voice_payload(5, 9, 0, b"abc", &mut body);
        l.on_tcp_voice(&body);
        assert_eq!(l.take_incoming(), [VoiceIn { speaker: 5, seq: 9, flags: 0, data: b"abc".to_vec() }]);
    }

    #[test]
    fn a_hello_without_a_udp_port_starts_on_the_fallback() {
        let mut l = Link::new(hello(0), "127.0.0.1".parse().unwrap(), 0);
        assert_eq!(l.transport(), Transport::Tcp);
        assert_eq!(l.take_control(), [control::encode_ready(0), control::encode_transport(true)]);
        l.poll(10_000);
        assert_eq!(l.transport(), Transport::Tcp);
    }

    #[test]
    fn junk_and_forged_datagrams_are_counted_and_ignored() {
        let mut l = Link::new(hello(dead_port()), "127.0.0.1".parse().unwrap(), 0);
        let port = l.socket.as_ref().unwrap().local_addr().unwrap().port();
        let attacker = UdpSocket::bind("127.0.0.1:0").unwrap();
        attacker.send_to(&[1, 2, 3], ("127.0.0.1", port)).unwrap();
        // a well-formed pong with the wrong key
        let mut forged = Session::new(77, &[9; 32], Dir::ToClient);
        let mut d = Vec::new();
        forged.seal(Kind::Pong, &1u64.to_be_bytes(), &mut d);
        attacker.send_to(&d, ("127.0.0.1", port)).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        l.poll(100);
        assert_eq!(l.stats.rejected, 2, "the 3 bytes are not even ours, the forged one fails its tag");
        assert_eq!(l.stats.pongs, 0);
        assert_eq!(l.transport(), Transport::Connecting);
    }

    #[test]
    fn an_oversized_or_empty_mic_frame_is_not_sent() {
        let mut l = Link::new(hello(0), "127.0.0.1".parse().unwrap(), 0);
        l.send_mic(1, 0, &[]);
        l.send_mic(2, 0, &vec![1u8; wire::MAX_OPUS + 1]);
        assert!(l.take_tcp_out().is_empty());
    }
}
