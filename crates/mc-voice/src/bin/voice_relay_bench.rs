//! `voice_relay_bench [--quick]`: what the voice transport costs (PLAN answer 6, "as long as it's not heavy on the server or weak client machines").
//!
//! 1. The AEAD alone: ChaCha20-Poly1305 seal and open of a 70-byte voice payload (one 20 ms Opus frame at 24 kbit/s is about 60 bytes).
//! 2. The relay thread over real UDP on 127.0.0.1: P players in range, everyone talking at 50 frames/s, each listener receiving the other P-1; the busy time
//!    of the voice thread (decrypt + route + P-1 seals + P-1 sends per frame, the syscalls included) per second of wall time is the share of one core.
//!
//! The client side of the same cost: per second a client seals 50 frames and opens 50 per talking neighbour, which is the AEAD line times that.

use mc_voice::relay::{RelayConfig, VoiceHost};
use mc_voice::route::{Place, Ranges, Snapshot};
use mc_voice::wire::{self, Dir, Kind, Session};
use std::net::UdpSocket;
use std::time::{Duration, Instant};

fn aead(iterations: u32) {
    let key = [9u8; 32];
    let mut tx = Session::new(1, &key, Dir::ToServer);
    let payload = vec![0x5Au8; 70];
    let mut d = Vec::with_capacity(128);
    let mut out = Vec::with_capacity(128);
    let t = Instant::now();
    let mut sealed = Vec::with_capacity(iterations as usize);
    for _ in 0..iterations {
        d.clear();
        tx.seal(Kind::Mic, &payload, &mut d);
        if sealed.len() < 1000 {
            sealed.push(d.clone());
        }
    }
    let seal_ns = t.elapsed().as_nanos() as f64 / iterations as f64;
    // open: the same 1000 datagrams, each with a fresh session so the replay window accepts them
    let rounds = (iterations / 1000).max(1);
    let t = Instant::now();
    for _ in 0..rounds {
        let mut rx2 = Session::new(1, &key, Dir::ToClient);
        for dg in &sealed {
            rx2.open(dg, &mut out).expect("opens");
        }
    }
    let open_ns = t.elapsed().as_nanos() as f64 / (rounds as f64 * sealed.len() as f64);
    println!("aead      seal {seal_ns:7.0} ns   open {open_ns:7.0} ns   (70-byte payload, {} byte datagram)", wire::HEADER_LEN + 70 + wire::TAG_LEN);
    println!("          a client: 50 seals + 50 opens per talking neighbour per second = {:.3} % of one core per neighbour", (50.0 * (seal_ns + open_ns)) / 1.0e7);
}

fn relay(players: usize, seconds: u64) {
    let cfg = RelayConfig { ranges: Ranges::new(48.0, 112.0), max_bitrate_kbps: 48, groups: true };
    let host = VoiceHost::start("127.0.0.1:0".parse().unwrap(), cfg).unwrap();
    let port = host.port();
    let places: Vec<Place> = (0..players).map(|i| Place { conn: i as u32 + 1, eid: 100 + i as i32, dim: 0, pos: [i as f32, 64.0, 0.0], alive: true, group: 0, isolated: false }).collect();
    host.publish(Snapshot { players: places });
    struct P {
        sock: UdpSocket,
        tx: Session,
        rx: Session,
    }
    let mut ps: Vec<P> = Vec::new();
    for i in 0..players {
        let conn = i as u32 + 1;
        let key = [conn as u8; 32];
        host.register(conn, 5000 + conn, &key);
        host.set_ready(conn);
        let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        sock.set_nonblocking(true).unwrap();
        let mut tx = Session::new(5000 + conn, &key, Dir::ToServer);
        // a ping binds the address
        let mut d = Vec::new();
        tx.seal(Kind::Ping, &1u64.to_be_bytes(), &mut d);
        sock.send_to(&d, ("127.0.0.1", port)).unwrap();
        ps.push(P { sock, tx, rx: Session::new(5000 + conn, &key, Dir::ToServer) });
    }
    std::thread::sleep(Duration::from_millis(100));
    let opus = vec![0x3Cu8; 60];
    let mut body = Vec::new();
    let mut d = Vec::new();
    let mut buf = [0u8; 2048];
    let mut payload = Vec::new();
    let mut received = 0u64;
    let before = host.stats();
    let start = Instant::now();
    let mut seq = 0u32;
    let mut next = start;
    while start.elapsed() < Duration::from_secs(seconds) {
        for p in &mut ps {
            wire::mic_payload(seq, 0, &opus, &mut body);
            d.clear();
            p.tx.seal(Kind::Mic, &body, &mut d);
            let _ = p.sock.send_to(&d, ("127.0.0.1", port));
        }
        seq += 1;
        next += Duration::from_millis(20);
        // drain while waiting for the next 20 ms tick
        while Instant::now() < next {
            let mut any = false;
            for p in &mut ps {
                while let Ok((n, _)) = p.sock.recv_from(&mut buf) {
                    any = true;
                    if p.rx.open(&buf[..n], &mut payload).is_ok() {
                        received += 1;
                    }
                }
            }
            if !any {
                std::thread::sleep(Duration::from_micros(300));
            }
        }
    }
    let wall = start.elapsed().as_secs_f64();
    std::thread::sleep(Duration::from_millis(100));
    let st = host.stats();
    let frames_in = st.frames_in - before.frames_in;
    let out = st.frames_out_udp - before.frames_out_udp;
    let busy = (st.busy_ns - before.busy_ns) as f64;
    println!("relay     {players} players, all talking: {:.0} frames/s in, {:.0} forwarded/s ({:.0} received by the test)", frames_in as f64 / wall, out as f64 / wall, received as f64 / wall);
    println!(
        "          voice thread busy {:.1} ms per second = {:.2} % of one core; {:.1} us per incoming frame ({:.2} us per forwarded copy); rejected {}",
        busy / 1.0e6 / wall,
        busy / 1.0e9 / wall * 100.0,
        busy / frames_in.max(1) as f64 / 1000.0,
        busy / out.max(1) as f64 / 1000.0,
        st.rejected
    );
}

fn main() {
    let quick = std::env::args().any(|a| a == "--quick");
    aead(if quick { 50_000 } else { 1_000_000 });
    let seconds = if quick { 2 } else { 8 };
    for players in [2usize, 10, 40] {
        relay(players, seconds);
    }
}
