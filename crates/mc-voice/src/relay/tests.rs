//! The relay over real UDP on 127.0.0.1 (the test sockets bind loopback only): authentication, routing by range / dimension, rebinding, replay and flood
//! protection, the TCP fallback and a lossy run through the codec.

use super::*;
use crate::control::{self, Message};
use crate::link::{Link, Transport};
use crate::route::{Place, Ranges};
use crate::wire::VoiceIn;
use std::net::UdpSocket;
use std::time::Instant;

fn loopback() -> SocketAddr {
    "127.0.0.1:0".parse().unwrap()
}

fn cfg() -> RelayConfig {
    RelayConfig { ranges: Ranges::new(48.0, 112.0), max_bitrate_kbps: 48, groups: true }
}

fn dead_port() -> u16 {
    UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn key_of(conn: u32) -> [u8; 32] {
    [conn as u8 ^ 0x5A; 32]
}

struct Client {
    conn: u32,
    link: Link,
    got: Vec<VoiceIn>,
    /// Added to the real clock: a test that must see 3 s pass skips them.
    skew_ms: u64,
}

struct Fx {
    host: VoiceHost,
    clients: Vec<Client>,
    t0: Instant,
}

/// Players `(conn, dimension, x)`, all in a row at y 64; `udp[i]` false gives that client a hello whose port nobody listens on (UDP blocked).
fn fixture(places: &[(u32, i32, f32)], udp: &[bool]) -> Fx {
    let host = VoiceHost::start(loopback(), cfg()).unwrap();
    let snap = Snapshot { players: places.iter().map(|&(conn, dim, x)| Place { conn, eid: 100 + conn as i32, dim, pos: [x, 64.0, 0.0], alive: true, group: 0, isolated: false }).collect() };
    host.publish(snap);
    let clients = places
        .iter()
        .zip(udp)
        .map(|(&(conn, _, _), &udp_ok)| {
            host.register(conn, 1000 + conn, &key_of(conn));
            let mut hello = host.hello(1000 + conn, key_of(conn));
            if !udp_ok {
                hello.udp_port = dead_port();
            }
            Client { conn, link: Link::new(hello, "127.0.0.1".parse().unwrap(), 0), got: Vec::new(), skew_ms: 0 }
        })
        .collect();
    Fx { host, clients, t0: Instant::now() }
}

impl Fx {
    fn client(&mut self, conn: u32) -> &mut Client {
        self.clients.iter_mut().find(|c| c.conn == conn).unwrap()
    }

    /// One round of what the game threads do: the links poll, their control messages and fallback frames go to the host, the host's fallback frames to the links.
    fn step(&mut self) {
        let real = self.t0.elapsed().as_millis() as u64;
        for c in &mut self.clients {
            c.link.poll(real + c.skew_ms);
            for m in c.link.take_control() {
                match control::decode(&m) {
                    Some(Message::Ready { .. }) => self.host.set_ready(c.conn),
                    Some(Message::Transport { tcp }) => self.host.set_tcp(c.conn, tcp),
                    other => panic!("unexpected control message {other:?}"),
                }
            }
            for body in c.link.take_tcp_out() {
                self.host.tcp_frame(c.conn, body);
            }
        }
        let mut out = Vec::new();
        self.host.take_tcp_out(&mut out);
        for (conn, body) in out {
            self.client(conn).link.on_tcp_voice(&body);
        }
        for c in &mut self.clients {
            let v = c.link.take_incoming();
            c.got.extend(v);
        }
    }

    fn pump_until(&mut self, what: &str, mut done: impl FnMut(&mut Fx) -> bool) {
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end {
            self.step();
            if done(self) {
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("timed out waiting for: {what}");
    }

    fn pump_ms(&mut self, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            self.step();
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn all_udp(&mut self) {
        self.pump_until("every link on UDP", |fx| fx.clients.iter().all(|c| c.link.transport() == Transport::Udp));
    }
}

fn frame(i: u32) -> Vec<u8> {
    vec![0x48, i as u8, (i >> 8) as u8, 7, 7, 7, 7, 7]
}

#[test]
fn voice_travels_over_real_udp_to_the_players_in_range_and_to_nobody_else() {
    // 1 talks; 2 is near, 3 is in the shout tail, 4 is out of range, 5 is in the Nether
    let mut fx = fixture(&[(1, 0, 0.0), (2, 0, 20.0), (3, 0, 90.0), (4, 0, 300.0), (5, -1, 1.0)], &[true; 5]);
    fx.all_udp();
    for i in 0..10 {
        fx.client(1).link.send_mic(i, 0, &frame(i));
        fx.pump_ms(3);
    }
    fx.pump_until("frames at 2 and 3", |fx| fx.clients[1].got.len() >= 10 && fx.clients[2].got.len() >= 10);
    fx.pump_ms(100);
    for who in [2usize, 3] {
        let got = &fx.clients[who - 1].got;
        assert_eq!(got.len(), 10, "player {who}");
        assert!(got.iter().all(|v| v.speaker == 101), "the speaker is player 1's entity id");
        assert!(got.iter().enumerate().all(|(i, v)| v.seq == i as u32 && v.data == frame(i as u32)), "the payload arrives intact and in order");
    }
    assert!(fx.clients[0].got.is_empty(), "the speaker does not hear itself");
    assert!(fx.clients[3].got.is_empty(), "out of range");
    assert!(fx.clients[4].got.is_empty(), "another dimension");
    let st = fx.host.stats();
    assert_eq!((st.frames_in, st.frames_out_udp), (10, 20));
}

#[test]
fn a_player_who_moves_into_range_is_heard_from_the_next_snapshot() {
    let mut fx = fixture(&[(1, 0, 0.0), (2, 0, 500.0)], &[true; 2]);
    fx.all_udp();
    fx.client(1).link.send_mic(1, 0, &frame(1));
    fx.pump_ms(60);
    assert!(fx.clients[1].got.is_empty());
    fx.host.publish(Snapshot { players: vec![Place { conn: 1, eid: 101, dim: 0, pos: [0.0, 64.0, 0.0], alive: true, group: 0, isolated: false }, Place { conn: 2, eid: 102, dim: 0, pos: [10.0, 64.0, 0.0], alive: true, group: 0, isolated: false }] });
    fx.client(1).link.send_mic(2, 0, &frame(2));
    fx.pump_until("the frame", |fx| !fx.clients[1].got.is_empty());
    assert_eq!(fx.clients[1].got[0].seq, 2);
}

#[test]
fn a_listener_that_is_not_ready_gets_nothing_and_a_dead_speaker_is_not_relayed() {
    let mut fx = fixture(&[(1, 0, 0.0), (2, 0, 5.0)], &[true; 2]);
    fx.all_udp();
    // 2 is not ready yet (a session in the table, but the game thread has not seen its Ready): simulate by registering anew
    fx.host.register(2, 1002, &key_of(2));
    fx.client(1).link.send_mic(1, 0, &frame(1));
    fx.pump_ms(80);
    assert!(fx.clients[1].got.is_empty());
    // a dead speaker
    fx.host.publish(Snapshot { players: vec![Place { conn: 1, eid: 101, dim: 0, pos: [0.0; 3], alive: false, group: 0, isolated: false }, Place { conn: 2, eid: 102, dim: 0, pos: [1.0; 3], alive: true, group: 0, isolated: false }] });
    fx.host.set_ready(2);
    fx.client(1).link.send_mic(2, 0, &frame(2));
    fx.pump_ms(80);
    assert!(fx.clients[1].got.is_empty(), "the dead do not speak");
}

#[test]
fn a_forged_datagram_is_dropped_and_a_replayed_one_is_forwarded_once() {
    let mut fx = fixture(&[(1, 0, 0.0), (2, 0, 5.0)], &[true; 2]);
    fx.all_udp();
    let port = fx.host.port();
    let raw = UdpSocket::bind("127.0.0.1:0").unwrap();
    // wrong key
    let mut forged = Session::new(1001, &[0xEE; 32], Dir::ToServer);
    let mut d = Vec::new();
    let mut body = Vec::new();
    wire::mic_payload(1, 0, &frame(1), &mut body);
    forged.seal(Kind::Mic, &body, &mut d);
    raw.send_to(&d, ("127.0.0.1", port)).unwrap();
    // an unknown session
    let mut stranger = Session::new(424242, &key_of(1), Dir::ToServer);
    let mut d2 = Vec::new();
    stranger.seal(Kind::Mic, &body, &mut d2);
    raw.send_to(&d2, ("127.0.0.1", port)).unwrap();
    fx.pump_ms(80);
    assert!(fx.clients[1].got.is_empty());
    assert_eq!(fx.host.stats().rejected, 2);
    // a genuine datagram, sent twice (a replay)
    let mut real = Session::new(1001, &key_of(1), Dir::ToServer);
    let mut good = Vec::new();
    // (the counters of the link's own pings are used already: skip ahead)
    for _ in 0..1000 {
        good.clear();
        real.seal(Kind::Mic, &body, &mut good);
    }
    raw.send_to(&good, ("127.0.0.1", port)).unwrap();
    raw.send_to(&good, ("127.0.0.1", port)).unwrap();
    fx.pump_until("the frame", |fx| !fx.clients[1].got.is_empty());
    fx.pump_ms(80);
    assert_eq!(fx.clients[1].got.len(), 1);
    assert_eq!(fx.host.stats().rejected, 3);
}

#[test]
fn a_client_that_changes_address_is_rebound_by_its_next_valid_datagram() {
    let mut fx = fixture(&[(1, 0, 0.0), (2, 0, 5.0)], &[true; 2]);
    fx.all_udp();
    let port = fx.host.port();
    // player 2's session is used from a new socket (a NAT rebinding)
    let new_socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    new_socket.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
    // continue the counter of the link's session: seal with a session whose counter is far ahead of the link's
    let mut s = Session::new(1002, &key_of(2), Dir::ToServer);
    let mut ping = Vec::new();
    // (skip ahead so the counter is new to the server's replay window)
    for _ in 0..1000 {
        ping.clear();
        s.seal(Kind::Ping, &7u64.to_be_bytes(), &mut ping);
    }
    new_socket.send_to(&ping, ("127.0.0.1", port)).unwrap();
    let mut buf = [0u8; 256];
    let (n, _) = new_socket.recv_from(&mut buf).expect("the pong comes back to the new address");
    let mut p = Vec::new();
    // (the client's end: it sends ToServer and opens what the server sealed)
    let mut check = Session::new(1002, &key_of(2), Dir::ToServer);
    assert_eq!(check.open(&buf[..n], &mut p), Ok(Kind::Pong));
    assert_eq!(p, 7u64.to_be_bytes());
    // now voice for player 2 goes to the new socket
    fx.client(1).link.send_mic(1, 0, &frame(1));
    let (n, _) = new_socket.recv_from(&mut buf).expect("the voice frame at the new address");
    assert_eq!(check.open(&buf[..n], &mut p), Ok(Kind::Voice));
    assert_eq!(wire::parse_voice(&p).unwrap().speaker, 101);
    assert_eq!(fx.host.transport_of(2), Some((false, true)));
}

#[test]
fn a_flood_is_rate_limited_and_an_oversized_frame_is_dropped() {
    let mut fx = fixture(&[(1, 0, 0.0), (2, 0, 5.0)], &[true; 2]);
    fx.all_udp();
    fx.client(1).link.send_mic(9999, 0, &vec![1u8; 700]);
    for i in 0..400 {
        fx.client(1).link.send_mic(i, 0, &frame(i));
    }
    fx.pump_ms(300);
    let st = fx.host.stats();
    assert!(st.rate_limited > 0, "{st:?}");
    assert_eq!(st.oversize, 1, "{st:?}");
    assert!(fx.clients[1].got.len() <= 150, "at most the allowed frames of the second got through");
}

#[test]
fn when_udp_is_blocked_both_directions_work_over_the_game_connection() {
    // 1 has UDP, 2 does not (its pings go to a dead port)
    let mut fx = fixture(&[(1, 0, 0.0), (2, 0, 5.0)], &[true, false]);
    fx.pump_until("player 1 on UDP", |fx| fx.clients[0].link.transport() == Transport::Udp);
    // three seconds pass for player 2
    fx.client(2).skew_ms = 3_500;
    fx.pump_until("player 2 on the fallback", |fx| fx.clients[1].link.transport() == Transport::Tcp);
    assert_eq!(fx.host.transport_of(2).map(|t| t.0), Some(true), "the server delivers player 2's audio over TCP now");
    // 1 -> 2: queued for the game connection by the relay, delivered through on_tcp_voice
    fx.client(1).link.send_mic(1, 0, &frame(1));
    fx.pump_until("the frame at 2", |fx| !fx.clients[1].got.is_empty());
    assert_eq!((fx.clients[1].got[0].speaker, fx.clients[1].got[0].data.clone()), (101, frame(1)));
    assert_eq!(fx.host.stats().frames_out_tcp, 1);
    // 2 -> 1: over the game connection into the relay, out by UDP
    fx.client(2).link.send_mic(5, 0, &frame(5));
    fx.pump_until("the frame at 1", |fx| !fx.clients[0].got.is_empty());
    assert_eq!((fx.clients[0].got[0].speaker, fx.clients[0].got[0].seq), (102, 5));
    assert_eq!(fx.clients[1].link.stats.mic_sent_udp, 0);
    assert_eq!(fx.clients[1].link.stats.mic_sent_tcp, 1);
}

#[test]
fn the_fallback_frames_of_a_connection_that_left_are_ignored() {
    let mut fx = fixture(&[(1, 0, 0.0), (2, 0, 5.0)], &[true; 2]);
    fx.all_udp();
    fx.host.unregister(1);
    let mut body = Vec::new();
    wire::mic_payload(1, 0, &frame(1), &mut body);
    fx.host.tcp_frame(1, body);
    fx.pump_ms(60);
    assert!(fx.clients[1].got.is_empty());
    assert!(!fx.host.has_session(1) && fx.host.has_session(2));
    // the left player's pings are no longer answered
    let before = fx.clients[0].link.stats.pongs;
    fx.pump_ms(1_300);
    assert_eq!(fx.clients[0].link.stats.pongs, before);
}

#[cfg(feature = "audio")]
#[test]
fn speech_survives_a_lossy_network_end_to_end_through_the_relay() {
    use crate::codec::VoiceEncoder;
    use crate::jitter::FLAG_END;
    use crate::netsim::{NetConfig, NetSim};
    use crate::stream::{FrameKind, SpeakerStream};
    use crate::{rms_db, synth, FRAME_SAMPLES};
    let mut fx = fixture(&[(1, 0, 0.0), (2, 0, 10.0)], &[true; 2]);
    fx.all_udp();
    let frames = 80usize;
    let mut enc = VoiceEncoder::new(24_000).unwrap();
    let sig = synth::voice(0, frames * FRAME_SAMPLES, 1.0);
    // the first leg's loss and delay are the seeded simulator's: 15 % lost, 20 ms of jitter
    let mut sim: NetSim<(u32, u8, Vec<u8>)> = NetSim::new(NetConfig::lossy(15.0), 7);
    let mut stream = SpeakerStream::new().unwrap();
    let mut pcm = vec![0.0f32; FRAME_SAMPLES];
    let mut kinds = Vec::new();
    let mut out = Vec::new();
    let mut seen = 0usize;
    for k in 0..frames + 20 {
        let now = k as f64 * 20.0;
        if k < frames {
            let packet = enc.encode_vec(&sig[k * FRAME_SAMPLES..(k + 1) * FRAME_SAMPLES]).unwrap();
            let flags = if k + 1 == frames { FLAG_END } else { 0 };
            sim.send(now, packet.len() + 40, (k as u32, flags, packet));
        }
        for (_, (seq, flags, packet)) in sim.recv(now) {
            fx.client(1).link.send_mic(seq, flags, &packet);
        }
        // (the real loopback is fast: give the relay and the listener a moment)
        std::thread::sleep(Duration::from_millis(2));
        fx.step();
        let arrived: Vec<VoiceIn> = std::mem::take(&mut fx.clients[1].got);
        seen += arrived.len();
        for v in arrived {
            stream.push(v.seq, v.flags, &v.data, now as u64);
        }
        kinds.push(stream.tick(now as u64, &mut pcm));
        out.extend_from_slice(&pcm);
    }
    assert!(sim.stats.lost >= 3, "the simulator did lose frames: {:?}", sim.stats);
    assert!(seen >= frames * 70 / 100, "{seen} of {frames} frames arrived");
    assert!(kinds.contains(&FrameKind::Voice));
    assert!(kinds.contains(&FrameKind::Recovered) || kinds.contains(&FrameKind::Concealed), "the losses were repaired by FEC / concealment");
    // the voice is there: loud in the middle of the spurt
    assert!(rms_db(&out[20 * FRAME_SAMPLES..60 * FRAME_SAMPLES]) > -30.0, "{}", rms_db(&out[20 * FRAME_SAMPLES..60 * FRAME_SAMPLES]));
}

#[test]
fn the_voice_thread_stops_when_the_host_is_dropped_and_the_port_is_free_again() {
    let host = VoiceHost::start(loopback(), cfg()).unwrap();
    let port = host.port();
    drop(host);
    assert!(UdpSocket::bind(("127.0.0.1", port)).is_ok());
}

#[test]
fn the_frame_size_cap_follows_the_bitrate_cap() {
    assert_eq!(cfg().max_frame_bytes(), 240);
    assert_eq!(RelayConfig { max_bitrate_kbps: 8, ..cfg() }.max_frame_bytes(), 60);
    assert_eq!(RelayConfig { max_bitrate_kbps: 9999, ..cfg() }.max_frame_bytes(), wire::MAX_OPUS);
}

// ---- V4: groups and whispers over the real relay ----

use crate::wire::{FLAG_GROUP, FLAG_WHISPER};

fn place(conn: u32, x: f32, group: u32, isolated: bool) -> Place {
    Place { conn, eid: 100 + conn as i32, dim: 0, pos: [x, 64.0, 0.0], alive: true, group, isolated }
}

/// Sends one frame of `speaker` with `flags` and waits long enough for every copy to land.
fn speak(fx: &mut Fx, speaker: u32, flags: u8) {
    fx.client(speaker).link.send_mic(1, flags, &frame(1));
    fx.pump_ms(120);
}

#[test]
fn a_group_member_far_away_hears_the_frame_flagged_as_group_and_the_neighbour_does_not() {
    let mut fx = fixture(&[(1, 0, 0.0), (2, 0, 500.0), (3, 0, 4.0), (4, 0, 600.0)], &[true; 4]);
    fx.all_udp();
    fx.host.publish(Snapshot { players: vec![place(1, 0.0, 7, false), place(2, 500.0, 7, false), place(3, 4.0, 0, false), place(4, 600.0, 0, false)] });
    // (a forged group bit of the speaker is cleared)
    speak(&mut fx, 1, FLAG_GROUP | 1);
    assert_eq!(fx.clients[1].got.len(), 1, "the far member hears");
    assert_eq!(fx.clients[1].got[0].flags, FLAG_GROUP | 1, "group copy, the speaker's end-of-speech bit kept");
    assert_eq!(fx.clients[1].got[0].speaker, 101);
    assert_eq!(fx.clients[2].got.len(), 1, "the neighbour hears by proximity");
    assert_eq!(fx.clients[2].got[0].flags, 1, "a proximity copy has no group bit, whatever the speaker sent");
    assert!(fx.clients[0].got.is_empty() && fx.clients[3].got.is_empty());
}

#[test]
fn an_isolated_group_is_not_heard_by_the_players_next_to_it() {
    let mut fx = fixture(&[(1, 0, 0.0), (2, 0, 500.0), (3, 0, 2.0)], &[true; 3]);
    fx.all_udp();
    fx.host.publish(Snapshot { players: vec![place(1, 0.0, 7, true), place(2, 500.0, 7, true), place(3, 2.0, 0, false)] });
    speak(&mut fx, 1, 0);
    assert_eq!(fx.clients[1].got.len(), 1);
    assert_eq!(fx.clients[1].got[0].flags & FLAG_GROUP, FLAG_GROUP);
    assert!(fx.clients[2].got.is_empty(), "the outsider next to the speaker hears nothing");
    // and the other way: the outsider is not heard by the member next to him
    fx.clients[1].got.clear();
    speak(&mut fx, 3, 0);
    assert!(fx.clients[0].got.is_empty() && fx.clients[1].got.is_empty());
}

#[test]
fn a_whisper_reaches_eight_blocks_and_keeps_its_flag() {
    let mut fx = fixture(&[(1, 0, 0.0), (2, 0, 5.0), (3, 0, 20.0), (4, 0, 500.0)], &[true; 4]);
    fx.all_udp();
    fx.host.publish(Snapshot { players: vec![place(1, 0.0, 7, false), place(2, 5.0, 0, false), place(3, 20.0, 0, false), place(4, 500.0, 7, false)] });
    speak(&mut fx, 1, FLAG_WHISPER);
    assert_eq!(fx.clients[1].got.len(), 1);
    assert_eq!(fx.clients[1].got[0].flags, FLAG_WHISPER);
    assert!(fx.clients[2].got.is_empty(), "20 blocks: too far for a whisper");
    assert!(fx.clients[3].got.is_empty(), "a whisper does not go to the group");
    // the same position, normal speech: the group member and the 20-block neighbour hear it
    speak(&mut fx, 1, 0);
    assert_eq!(fx.clients[2].got.len(), 1);
    assert_eq!(fx.clients[3].got.len(), 1);
}

#[test]
fn the_group_copy_reaches_a_listener_on_the_tcp_fallback_too() {
    let mut fx = fixture(&[(1, 0, 0.0), (2, 0, 500.0)], &[true, false]);
    fx.pump_until("player 1 on UDP", |fx| fx.clients[0].link.transport() == Transport::Udp);
    fx.client(2).skew_ms = 3_500;
    fx.pump_until("player 2 on the fallback", |fx| fx.clients[1].link.transport() == Transport::Tcp);
    fx.host.publish(Snapshot { players: vec![place(1, 0.0, 7, false), place(2, 500.0, 7, false)] });
    speak(&mut fx, 1, 0);
    assert_eq!(fx.clients[1].got.len(), 1);
    assert_eq!(fx.clients[1].got[0].flags, FLAG_GROUP);
}

#[test]
fn the_hello_tells_whether_groups_are_allowed() {
    let host = VoiceHost::start(loopback(), RelayConfig { groups: false, ..cfg() }).unwrap();
    assert!(!host.hello(1, [0; 32]).groups_allowed());
    drop(host);
    let host = VoiceHost::start(loopback(), cfg()).unwrap();
    assert!(host.hello(1, [0; 32]).groups_allowed());
}

/// Voice audit 2026-11-11 (6): one connection that floods packet 248 fills its own share of the fallback queue; another player's frame still gets in.
#[test]
fn a_flooding_connection_cannot_fill_the_fallback_queue_for_the_others() {
    let fx = fixture(&[(1, 0, 0.0), (2, 0, 5.0)], &[true; 2]);
    let mut body = Vec::new();
    wire::mic_payload(1, 0, &frame(1), &mut body);
    for _ in 0..MAX_TCP_QUEUE * 2 {
        fx.host.tcp_frame(1, body.clone());
    }
    {
        let q = fx.host.shared.tcp_in.lock().unwrap();
        assert_eq!(q.iter().filter(|(c, _)| *c == 1).count(), MAX_TCP_QUEUE_PER_CONN);
    }
    fx.host.tcp_frame(2, body);
    assert!(fx.host.shared.tcp_in.lock().unwrap().iter().any(|(c, _)| *c == 2), "the other player's frame is queued");
}

/// Packets audit 1125 S2: a panic of another thread while it held the sessions lock does not make the game thread's `register` / `unregister` panic.
#[test]
fn a_poisoned_lock_does_not_crash_the_game_thread() {
    let host = VoiceHost::start(loopback(), cfg()).unwrap();
    let shared = host.shared.clone();
    let poisoner = std::thread::spawn(move || {
        let _guard = shared.sessions.lock().unwrap();
        panic!("test: the relay thread panics holding the sessions lock");
    });
    assert!(poisoner.join().is_err());
    assert!(host.shared.sessions.is_poisoned());
    host.register(7, 1007, &key_of(7));
    assert!(host.has_session(7));
    host.unregister(7);
    assert!(!host.has_session(7));
}

// ---- a rebuilt link of the same session (Voice Chat off and on, a voice-thread restart) ----

/// The client talks 100 frames (100 datagrams: more than the relay's 64-entry replay window), then its link is rebuilt from the same Hello.
fn talk_then_rebuild(resume: bool) -> Fx {
    let mut fx = fixture(&[(1, 0, 0.0)], &[true]);
    fx.all_udp();
    for i in 0..100 {
        fx.client(1).link.send_mic(i, 0, &frame(i));
        fx.pump_ms(1);
    }
    let c = fx.client(1);
    let counter = c.link.send_counter();
    assert!(counter >= 100, "{counter}");
    let hello = c.link.hello.clone();
    c.link = if resume { Link::resume(hello, "127.0.0.1".parse().unwrap(), 0, counter) } else { Link::new(hello, "127.0.0.1".parse().unwrap(), 0) };
    c.skew_ms = 0;
    fx
}

#[test]
fn a_link_rebuilt_with_the_send_counter_is_on_udp_again_within_a_second() {
    let mut fx = talk_then_rebuild(true);
    let start = Instant::now();
    fx.pump_until("the rebuilt link on UDP", |fx| fx.clients[0].link.transport() == Transport::Udp);
    assert!(start.elapsed() < Duration::from_secs(1), "{:?}", start.elapsed());
}

#[test]
fn a_link_rebuilt_from_counter_zero_stays_off_udp_documenting_the_replay_window() {
    let mut fx = talk_then_rebuild(false);
    // (3 s of fake clock: the connect timeout)
    fx.client(1).skew_ms = 4_000;
    fx.pump_ms(200);
    assert_eq!(fx.clients[0].link.transport(), Transport::Tcp, "every datagram of the old counters is a replay for the relay");
}
