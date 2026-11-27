//! RM-1 tests: pairing, sessions, limits, tampering, multiplexing under a 50 MB transfer. Everything on 127.0.0.1.

use mc_remote::{display_code, Acceptor, AgentPolicy, Conn, ConnGate, ConnHandle, Error, Handler, Inbound, Keypair, Mode, Options, PairCode, Request, CODE_TTL};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CODE: &str = "K7QF-2MXD";

fn pat(i: u64) -> u8 {
    (i.wrapping_mul(31).wrapping_add(7)) as u8
}

struct Gen {
    pos: u64,
    size: u64,
}

impl Read for Gen {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = buf.len().min((self.size - self.pos) as usize);
        for (i, b) in buf[..n].iter_mut().enumerate() {
            *b = pat(self.pos + i as u64);
        }
        self.pos += n as u64;
        Ok(n)
    }
}

struct Sink {
    n: Arc<AtomicU64>,
    hasher: Arc<Mutex<Sha256>>,
}

impl Write for Sink {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.n.fetch_add(b.len() as u64, SeqCst);
        self.hasher.lock().unwrap().update(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[derive(Default)]
struct State {
    code: Mutex<Option<Arc<PairCode>>>,
    paired: Mutex<Vec<[u8; 32]>>,
    failures: AtomicU32,
    conns: Mutex<Vec<ConnHandle>>,
    down_result: AtomicU32, // 0 running, 1 sent everything, 2 stopped early
    disconnects: AtomicU32,
    /// `Some(text)`: `check_peer` refuses every source with this text.
    refuse: Mutex<Option<String>>,
}

impl AgentPolicy for State {
    fn pair_code(&self) -> Option<String> {
        self.code.lock().unwrap().as_ref().and_then(|c| c.secret())
    }
    fn pair_failed(&self) {
        self.failures.fetch_add(1, SeqCst);
        if let Some(c) = self.code.lock().unwrap().as_ref() {
            c.record_failure();
        }
    }
    fn is_paired(&self, key: &[u8; 32]) -> bool {
        self.paired.lock().unwrap().contains(key)
    }
    fn check_peer(&self, _ip: std::net::IpAddr) -> Result<(), String> {
        match self.refuse.lock().unwrap().clone() {
            Some(t) => Err(t),
            None => Ok(()),
        }
    }
}

struct H(Arc<State>);

impl Handler for H {
    fn connected(&self, c: &ConnHandle) {
        self.0.conns.lock().unwrap().push(c.clone());
    }
    fn disconnected(&self, _c: &ConnHandle) {
        self.0.disconnects.fetch_add(1, SeqCst);
    }
    fn handle(&self, req: Request) {
        let st = &self.0;
        match req.op.as_str() {
            "pair.finish" => {
                st.paired.lock().unwrap().push(*req.conn.peer_key());
                if let Some(c) = st.code.lock().unwrap().as_ref() {
                    c.mark_used();
                }
                let name = req.args["pc_name"].clone();
                let _ = req.ok(json!({ "agent_name": "test-agent", "pc": name }));
            }
            "echo" => {
                let a = req.args.clone();
                let _ = req.ok(a);
            }
            "drop" => {} // never answered
            "hang" => loop {
                match req.stream.recv() {
                    Ok(Inbound::Cancel) | Err(_) => return,
                    Ok(_) => {}
                }
            },
            "ticker" => {
                let mut i = 0;
                while req.stream.event(&json!({ "n": i })).is_ok() {
                    i += 1;
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
            "flood" => {
                // Events as fast as they can be queued (for at most 3 s): keeps the agent's writer busy.
                let end = Instant::now() + Duration::from_secs(3);
                while Instant::now() < end && req.stream.event(&json!(0)).is_ok() {}
            }
            "up" => {
                let resume = req.args["resume"].as_u64().unwrap_or(0);
                let mut hasher = Sha256::new();
                for i in 0..resume {
                    hasher.update([pat(i)]);
                }
                if req.stream.res_more(json!({ "resume_from": resume })).is_err() {
                    return;
                }
                let mut got = 0u64;
                loop {
                    match req.stream.recv() {
                        Ok(Inbound::Data(d)) => {
                            got += d.len() as u64;
                            hasher.update(&d);
                        }
                        Ok(Inbound::End(t)) => {
                            let mine = mc_remote::keys::hex(&hasher.finalize());
                            let same = t["sha256"].as_str() == Some(mine.as_str());
                            let _ = if same { req.stream.res_ok(json!({ "received": got, "sha256": mine })) } else { req.stream.res_err("io", "hash mismatch") };
                            return;
                        }
                        Ok(_) => {}
                        Err(_) => return,
                    }
                }
            }
            "down" => {
                let size = req.args["size"].as_u64().unwrap();
                let mut g = Gen { pos: 0, size };
                let mut hasher = Sha256::new();
                let mut buf = vec![0u8; 60_000];
                let mut ok = true;
                loop {
                    let n = g.read(&mut buf).unwrap();
                    if n == 0 {
                        break;
                    }
                    hasher.update(&buf[..n]);
                    if req.stream.data(&buf[..n]).is_err() {
                        ok = false;
                        break;
                    }
                }
                if ok {
                    ok = req.stream.end(&json!({ "sha256": mc_remote::keys::hex(&hasher.finalize()), "size": size })).is_ok();
                }
                st.down_result.store(if ok { 1 } else { 2 }, SeqCst);
            }
            _ => {
                let _ = req.err("unsupported", "unknown op");
            }
        }
    }
}

fn fast() -> Options {
    Options {
        pair_interval: Duration::ZERO,
        recheck_interval: Duration::from_millis(100),
        handshake_timeout: Duration::from_secs(3),
        ..Options::default()
    }
}

struct Fixture {
    addr: SocketAddr,
    state: Arc<State>,
    agent_pub: [u8; 32],
    code: Option<Arc<PairCode>>,
    stop: Arc<AtomicBool>,
    opts: Options,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop.store(true, SeqCst);
        for c in self.state.conns.lock().unwrap().iter() {
            c.close();
        }
    }
}

fn fixture(opts: Options, with_code: bool) -> Fixture {
    let state = Arc::new(State::default());
    let code = with_code.then(|| Arc::new(PairCode::from_text(CODE, CODE_TTL).unwrap()));
    *state.code.lock().unwrap() = code.clone();
    let key = Keypair::generate().unwrap();
    let agent_pub = *key.public();
    let acc = Acceptor::new(key, state.clone(), opts.clone());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let (s2, h) = (stop.clone(), Arc::new(H(state.clone())));
    std::thread::spawn(move || {
        let _ = acc.serve(&listener, h, &s2);
    });
    Fixture { addr, state, agent_pub, code, stop, opts }
}

fn pair_and_finish(fx: &Fixture, mgr: &Keypair) -> Conn {
    let (conn, agent) = Conn::pair_with(fx.addr, CODE, mgr, &fx.opts).expect("pairing");
    assert_eq!(agent, fx.agent_pub, "the pairing hands out the agent's static key");
    let r = conn.request("pair.finish", json!({ "pc_name": "test-pc" })).wait(Duration::from_secs(5)).unwrap();
    assert_eq!(r["agent_name"], "test-agent");
    conn
}

fn wait_until(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("timed out waiting for {what}");
}

#[test]
fn pair_ok_then_session() {
    let fx = fixture(fast(), true);
    let mgr = Keypair::generate().unwrap();
    let c = pair_and_finish(&fx, &mgr);
    assert_eq!(c.handle().mode(), Mode::Pair);
    // The same connection continues as a normal session after pair.finish.
    let e = c.request("echo", json!({ "x": 1 })).wait(Duration::from_secs(5)).unwrap();
    assert_eq!(e["x"], 1);
    assert_eq!(e["ok"], true);
    assert!(fx.state.paired.lock().unwrap().contains(mgr.public()));
    assert!(fx.code.as_ref().unwrap().secret().is_none(), "single use");
    drop(c);

    // A new session by IK.
    let s = Conn::connect_with(fx.addr, &mgr, &fx.agent_pub, &fx.opts).expect("IK session");
    assert_eq!(s.handle().mode(), Mode::Session);
    assert_eq!(s.handle().peer_key(), &fx.agent_pub);
    let e = s.request("echo", json!("hi")).wait(Duration::from_secs(5)).unwrap();
    assert_eq!(e["value"], "hi");
    // An op the handler does not know is a clean error, not a hang.
    match s.request("nope", Value::Null).wait(Duration::from_secs(5)) {
        Err(Error::Remote { code, .. }) => assert_eq!(code, "unsupported"),
        other => panic!("{other:?}"),
    }
    assert_eq!(display_code("K7QF2MXD"), CODE);
}

#[test]
fn wrong_code_fails_and_is_counted_then_burns() {
    let fx = fixture(fast(), true);
    let mgr = Keypair::generate().unwrap();
    for i in 1..=10u32 {
        match Conn::pair_with(fx.addr, "ZZZZ-ZZZZ", &mgr, &fx.opts) {
            Err(Error::Rejected) => {}
            other => panic!("attempt {i}: {:?}", other.map(|_| ())),
        }
        wait_until("the failure to be counted", 3, || fx.state.failures.load(SeqCst) == i);
    }
    assert!(fx.code.as_ref().unwrap().is_burnt());
    // Burnt: even the right code is refused now, without a failure being counted (refused before any crypto).
    assert!(matches!(Conn::pair_with(fx.addr, CODE, &mgr, &fx.opts), Err(Error::Rejected)));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(fx.state.failures.load(SeqCst), 10);
    assert!(fx.state.paired.lock().unwrap().is_empty(), "nobody got paired");
}

#[test]
fn right_code_after_a_wrong_one_still_works() {
    let fx = fixture(fast(), true);
    let mgr = Keypair::generate().unwrap();
    assert!(matches!(Conn::pair_with(fx.addr, "ZZZZ-ZZZZ", &mgr, &fx.opts), Err(Error::Rejected)));
    wait_until("the failure to be counted", 3, || fx.state.failures.load(SeqCst) == 1);
    let _c = pair_and_finish(&fx, &mgr);
}

#[test]
fn no_active_code_refuses_pairing() {
    let fx = fixture(fast(), false);
    let mgr = Keypair::generate().unwrap();
    assert!(matches!(Conn::pair_with(fx.addr, CODE, &mgr, &fx.opts), Err(Error::Rejected)));
    assert_eq!(fx.state.failures.load(SeqCst), 0);
    assert!(matches!(Conn::pair_with(fx.addr, "K7QF-2MX!", &mgr, &fx.opts), Err(Error::Protocol(_))), "a malformed code never leaves the PC");
}

#[test]
fn pairing_rate_limit_is_global() {
    let opts = Options { pair_interval: Duration::from_millis(500), ..fast() };
    let fx = fixture(opts, true);
    let mgr = Keypair::generate().unwrap();
    assert!(matches!(Conn::pair_with(fx.addr, "ZZZZ-ZZZZ", &mgr, &fx.opts), Err(Error::Rejected)));
    wait_until("the first failure", 3, || fx.state.failures.load(SeqCst) == 1);
    // Immediately again: refused before any crypto, so not counted either.
    assert!(matches!(Conn::pair_with(fx.addr, CODE, &mgr, &fx.opts), Err(Error::Rejected)));
    assert_eq!(fx.state.failures.load(SeqCst), 1);
    std::thread::sleep(Duration::from_millis(600));
    let _c = pair_and_finish(&fx, &mgr);
}

#[test]
fn unknown_key_is_closed_and_agent_key_mismatch_too() {
    let fx = fixture(fast(), true);
    let stranger = Keypair::generate().unwrap();
    assert!(matches!(Conn::connect_with(fx.addr, &stranger, &fx.agent_pub, &fx.opts), Err(Error::Rejected)));
    // A paired PC that expects another agent key (impersonation, reinstalled agent) is refused as well.
    let mgr = Keypair::generate().unwrap();
    drop(pair_and_finish(&fx, &mgr));
    let other = Keypair::generate().unwrap();
    assert!(matches!(Conn::connect_with(fx.addr, &mgr, other.public(), &fx.opts), Err(Error::Rejected)));
    assert!(Conn::connect_with(fx.addr, &mgr, &fx.agent_pub, &fx.opts).is_ok());
}

#[test]
fn pairing_connection_may_only_finish_pairing() {
    let opts = Options { pair_finish_timeout: Duration::from_millis(400), ..fast() };
    let fx = fixture(opts, true);
    let mgr = Keypair::generate().unwrap();
    let (conn, _) = Conn::pair_with(fx.addr, CODE, &mgr, &fx.opts).unwrap();
    match conn.request("echo", json!(1)).wait(Duration::from_secs(5)) {
        Err(Error::Remote { code, .. }) => assert_eq!(code, "denied"),
        other => panic!("{other:?}"),
    }
    wait_until("the unfinished pairing connection to be closed", 3, || conn.is_closed());
    assert!(fx.state.paired.lock().unwrap().is_empty());
}

#[test]
fn unpaired_key_loses_its_live_session() {
    let fx = fixture(fast(), true);
    let mgr = Keypair::generate().unwrap();
    drop(pair_and_finish(&fx, &mgr));
    let s = Conn::connect_with(fx.addr, &mgr, &fx.agent_pub, &fx.opts).unwrap();
    assert!(s.request("echo", json!(1)).wait(Duration::from_secs(5)).is_ok());
    fx.state.paired.lock().unwrap().clear();
    wait_until("the live session to be closed", 5, || s.is_closed());
    assert!(s.request("echo", json!(1)).wait(Duration::from_secs(2)).is_err());
}

#[test]
fn a_busy_session_still_loses_its_key_when_unpaired() {
    let fx = fixture(fast(), true);
    let mgr = Keypair::generate().unwrap();
    drop(pair_and_finish(&fx, &mgr));
    let s = Conn::connect_with(fx.addr, &mgr, &fx.agent_pub, &fx.opts).unwrap();
    let flood = s.open("flood", json!({})).unwrap();
    wait_until("the first flood event", 5, || matches!(flood.try_recv(), Ok(Some(Inbound::Event(_)))));
    fx.state.paired.lock().unwrap().clear();
    let t = Instant::now();
    wait_until("the busy session to be closed", 6, || s.is_closed());
    assert!(t.elapsed() < Duration::from_millis(1500), "the unpair check must not wait for an idle writer ({:?})", t.elapsed());
}

/// A raw socket that sends a valid session prelude, then a handshake message that never completes, one byte per 200 ms.
#[test]
fn a_trickling_handshake_is_closed_at_the_deadline() {
    let fx = fixture(fast(), true); // handshake_timeout 3 s
    let mut s = TcpStream::connect(fx.addr).unwrap();
    let mut p = Vec::new();
    p.extend_from_slice(b"MCRA");
    p.push(2);
    p.extend_from_slice(&1u16.to_be_bytes());
    p.extend_from_slice(&1u16.to_be_bytes());
    s.write_all(&p).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let mut a = [0u8; 6];
    s.read_exact(&mut a).unwrap();
    assert_eq!(&a[..4], b"MCRA");
    let t = Instant::now();
    let _ = s.write_all(&[0xff, 0xff]);
    s.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
    let mut b = [0u8; 1];
    let closed = loop {
        if t.elapsed() > Duration::from_secs(8) {
            break false;
        }
        if s.write_all(&[0]).is_err() {
            break true;
        }
        match s.read(&mut b) {
            Ok(0) => break true,
            Ok(_) => {}
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(_) => break true,
        }
    };
    assert!(closed, "a trickling handshake must not outlive the handshake deadline");
    assert!(t.elapsed() < Duration::from_secs(5), "closed at the 3 s deadline, not later ({:?})", t.elapsed());
}

/// Forwards one session to `target`; once `trickle` is set, the client's bytes are dropped and the agent instead gets a
/// frame that never completes, one byte per 200 ms.
fn trickle_proxy(target: SocketAddr, trickle: Arc<AtomicBool>) -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        let Ok((client, _)) = l.accept() else { return };
        let server = TcpStream::connect(target).unwrap();
        let (mut from, mut to) = (server.try_clone().unwrap(), client.try_clone().unwrap());
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 70_000];
            loop {
                let n = match from.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                if to.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
            let _ = to.shutdown(std::net::Shutdown::Both);
        });
        let (mut from, mut to) = (client, server);
        from.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        let mut buf = vec![0u8; 70_000];
        let mut started = false;
        loop {
            if trickle.load(SeqCst) {
                let b: &[u8] = if started { &[0] } else { &[0xff, 0xff] };
                started = true;
                if to.write_all(b).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(200));
                continue;
            }
            match from.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if to.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                Err(_) => break,
            }
        }
    });
    addr
}

#[test]
fn bytes_without_a_whole_frame_do_not_keep_a_session_alive() {
    let opts = Options { ping_interval: Duration::from_millis(300), dead_after: Duration::from_millis(1500), ..fast() };
    let fx = fixture(opts, true);
    let mgr = Keypair::generate().unwrap();
    drop(pair_and_finish(&fx, &mgr));
    let trickle = Arc::new(AtomicBool::new(false));
    let proxy = trickle_proxy(fx.addr, trickle.clone());
    let conn = Conn::connect_with(proxy, &mgr, &fx.agent_pub, &fx.opts).unwrap();
    assert!(conn.request("echo", json!(1)).wait(Duration::from_secs(5)).is_ok());
    std::thread::sleep(Duration::from_millis(2000));
    assert!(!conn.is_closed(), "PINGs keep a quiet session alive past dead_after");
    let before = fx.state.disconnects.load(SeqCst);
    trickle.store(true, SeqCst);
    let t = Instant::now();
    wait_until("the agent to drop the trickling session", 6, || fx.state.disconnects.load(SeqCst) > before);
    assert!(t.elapsed() < Duration::from_secs(4), "dead_after counts from the last authentic frame ({:?})", t.elapsed());
}

/// Forwards one TCP connection to `target`; the next chunk in the chosen direction gets one bit flipped when its flag is set.
fn tamper_proxy(target: SocketAddr, c2s: Arc<AtomicBool>, s2c: Arc<AtomicBool>) -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        let Ok((client, _)) = l.accept() else { return };
        let server = TcpStream::connect(target).unwrap();
        for (mut from, mut to, flag) in [(client.try_clone().unwrap(), server.try_clone().unwrap(), c2s), (server, client, s2c)] {
            std::thread::spawn(move || {
                let mut buf = vec![0u8; 70_000];
                loop {
                    let n = match from.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    if flag.swap(false, SeqCst) {
                        buf[n - 1] ^= 1;
                    }
                    if to.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
                let _ = to.shutdown(std::net::Shutdown::Both);
            });
        }
    });
    addr
}

#[test]
fn a_tampered_frame_closes_the_connection() {
    for client_to_server in [true, false] {
        let fx = fixture(fast(), true);
        let mgr = Keypair::generate().unwrap();
        drop(pair_and_finish(&fx, &mgr));
        let (c2s, s2c) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let proxy = tamper_proxy(fx.addr, c2s.clone(), s2c.clone());
        let conn = Conn::connect_with(proxy, &mgr, &fx.agent_pub, &fx.opts).unwrap();
        assert!(conn.request("echo", json!(1)).wait(Duration::from_secs(5)).is_ok(), "untampered traffic passes the proxy");
        let before = fx.state.disconnects.load(SeqCst);
        if client_to_server {
            c2s.store(true, SeqCst);
        } else {
            s2c.store(true, SeqCst);
        }
        assert!(conn.request("echo", json!(2)).wait(Duration::from_secs(5)).is_err(), "a tampered frame is never answered");
        wait_until("the connection to close", 5, || conn.is_closed());
        wait_until("the agent to see the close", 5, || fx.state.disconnects.load(SeqCst) > before);
        assert!(conn.request("echo", json!(3)).wait(Duration::from_secs(1)).is_err());
    }
}

#[test]
fn version_mismatch_is_reported_not_fatal() {
    let fx = fixture(fast(), true);
    let mut s = TcpStream::connect(fx.addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let mut p = Vec::new();
    p.extend_from_slice(b"MCRA");
    p.push(2);
    p.extend_from_slice(&2u16.to_be_bytes());
    p.extend_from_slice(&3u16.to_be_bytes());
    s.write_all(&p).unwrap();
    let mut a = [0u8; 10];
    s.read_exact(&mut a).unwrap();
    assert_eq!(&a[..4], b"MCRA");
    assert_eq!(u16::from_be_bytes([a[4], a[5]]), 0, "no common version");
    assert_eq!(u16::from_be_bytes([a[6], a[7]]), 1);
    assert_eq!(u16::from_be_bytes([a[8], a[9]]), 1);
}

#[test]
fn connection_limit_per_ip() {
    let opts = Options { max_handshakes_per_ip: 2, ..fast() };
    let fx = fixture(opts, true);
    let _a = TcpStream::connect(fx.addr).unwrap();
    let _b = TcpStream::connect(fx.addr).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    let mut c = TcpStream::connect(fx.addr).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut b = [0u8; 1];
    match c.read(&mut b) {
        Ok(0) => {}
        Err(e) if e.kind() != std::io::ErrorKind::WouldBlock && e.kind() != std::io::ErrorKind::TimedOut => {}
        other => panic!("the third connection from one IP must be closed at once, got {other:?}"),
    }
}

#[test]
fn stream_limit_gives_busy_and_frees_up() {
    let opts = Options { max_streams: 4, ..fast() };
    let fx = fixture(opts, true);
    let mgr = Keypair::generate().unwrap();
    let c = pair_and_finish(&fx, &mgr);
    let hung: Vec<_> = (0..4).map(|_| c.open("hang", Value::Null).unwrap()).collect();
    // `pair.finish` and the echo above are done; four hung streams fill the table.
    std::thread::sleep(Duration::from_millis(200));
    match c.request("echo", json!(1)).wait(Duration::from_secs(5)) {
        Err(Error::Remote { code, .. }) => assert_eq!(code, "busy"),
        other => panic!("{other:?}"),
    }
    hung[0].cancel();
    wait_until("a slot to free up", 5, || c.request("echo", json!(1)).wait(Duration::from_secs(2)).is_ok());
}

#[test]
fn a_request_dropped_without_an_answer_is_cancelled() {
    let fx = fixture(fast(), true);
    let mgr = Keypair::generate().unwrap();
    let c = pair_and_finish(&fx, &mgr);
    assert!(matches!(c.request("drop", Value::Null).wait(Duration::from_secs(5)), Err(Error::Cancelled)));
    assert!(c.request("echo", json!(1)).wait(Duration::from_secs(5)).is_ok(), "the connection is fine");
}

#[test]
fn connection_events_and_close_wake_everything() {
    let fx = fixture(fast(), true);
    let mgr = Keypair::generate().unwrap();
    let c = pair_and_finish(&fx, &mgr);
    let h = fx.state.conns.lock().unwrap()[0].clone();
    h.event(&json!({ "status": "running" })).unwrap();
    let e = c.events().recv_timeout(Duration::from_secs(3)).unwrap();
    assert_eq!(e["status"], "running");
    let hang = c.open("hang", Value::Null).unwrap();
    h.close();
    assert!(matches!(hang.recv(), Err(Error::Closed)), "a blocked receiver wakes with Closed");
    assert!(c.events().recv_timeout(Duration::from_secs(3)).is_err(), "the event channel disconnects");
    assert!(c.request("echo", json!(1)).wait(Duration::from_secs(1)).is_err());
}

#[test]
fn upload_resume_hash_and_download_cancel() {
    let fx = fixture(fast(), true);
    let mgr = Keypair::generate().unwrap();
    let c = pair_and_finish(&fx, &mgr);

    // Upload that resumes at 1000: the agent already had the first 1000 bytes; the END hash covers the whole file.
    let size = 3_000_000u64;
    let r = c.upload("up", json!({ "resume": 1000 }), Gen { pos: 0, size }, size).wait().unwrap();
    assert_eq!(r["received"], size - 1000);

    // Download, verified against the trailer.
    let (n, hasher) = (Arc::new(AtomicU64::new(0)), Arc::new(Mutex::new(Sha256::new())));
    let t = c.download("down", json!({ "size": 5_000_000u64 }), Sink { n: n.clone(), hasher: hasher.clone() });
    let trailer = t.wait().unwrap();
    assert_eq!(n.load(SeqCst), 5_000_000);
    let got = mc_remote::keys::hex(&hasher.lock().unwrap().clone().finalize());
    assert_eq!(trailer["sha256"], got.as_str());

    // Cancel a big download: the agent's sender stops.
    fx.state.down_result.store(0, SeqCst);
    let n2 = Arc::new(AtomicU64::new(0));
    let t = c.download("down", json!({ "size": 2_000_000_000u64 }), Sink { n: n2.clone(), hasher: Arc::new(Mutex::new(Sha256::new())) });
    wait_until("1 MB to arrive", 10, || t.bytes() > 1_000_000);
    t.cancel();
    assert!(matches!(t.wait(), Err(Error::Cancelled)));
    wait_until("the agent's sender to stop", 10, || fx.state.down_result.load(SeqCst) == 2);
    assert!(n2.load(SeqCst) < 100_000_000, "flow control kept the sender within its credit");
    assert!(c.request("echo", json!(1)).wait(Duration::from_secs(5)).is_ok());
}

#[test]
fn streams_interleave_with_a_50_mb_upload_and_latency_stays_low() {
    let fx = fixture(fast(), true);
    let mgr = Keypair::generate().unwrap();
    let c = pair_and_finish(&fx, &mgr);

    let size = 50_000_000u64;
    let started = Instant::now();
    let mut up = c.upload("up", json!({}), Gen { pos: 0, size }, size);
    let (dn, hasher) = (Arc::new(AtomicU64::new(0)), Arc::new(Mutex::new(Sha256::new())));
    let mut down = c.download("down", json!({ "size": 20_000_000u64 }), Sink { n: dn.clone(), hasher });
    let ticker = c.open("ticker", Value::Null).unwrap();

    let (mut lat, mut ticks) = (Vec::new(), 0u32);
    let (mut up_done, mut down_done) = (None, None);
    while (up_done.is_none() || down_done.is_none()) && started.elapsed() < Duration::from_secs(120) {
        let t0 = Instant::now();
        let r = c.request("echo", json!({ "i": lat.len() })).wait(Duration::from_secs(5)).expect("echo during the transfer");
        lat.push(t0.elapsed());
        assert_eq!(r["i"], lat.len() - 1);
        while let Some(Inbound::Event(_)) = ticker.try_recv().unwrap() {
            ticks += 1;
        }
        if up_done.is_none() {
            up_done = up.poll();
        }
        if down_done.is_none() {
            down_done = down.poll();
        }
    }
    let up_r = up_done.expect("upload finished").expect("upload ok");
    assert_eq!(up_r["received"], size, "all 50 MB arrived, hash verified by the agent");
    down_done.expect("download finished").expect("download ok");
    assert_eq!(dn.load(SeqCst), 20_000_000);
    assert!(ticks > 5, "the event stream kept flowing ({ticks} events)");
    assert!(lat.len() >= 20, "only {} echoes ran", lat.len());
    lat.sort();
    let p90 = lat[lat.len() * 9 / 10];
    let max = *lat.last().unwrap();
    eprintln!("[rm1] {} echoes during the transfers: median {:?}, p90 {:?}, max {:?}", lat.len(), lat[lat.len() / 2], p90, max);
    assert!(p90 < Duration::from_millis(100), "REQ/RES p90 {p90:?} must stay < 100 ms while 50 MB move");
    assert!(max < Duration::from_millis(1000), "REQ/RES max {max:?}");
}

// ---- RM-SEC-M: handshake slots vs session slots, /64 limits, replayed first messages ----

fn ip(s: &str) -> std::net::IpAddr {
    s.parse().unwrap()
}

#[test]
fn handshake_limits_are_per_address_and_per_ipv6_64() {
    let gate = ConnGate::with_handshake_limits(8, 3, 4, 1);
    let a = gate.admit_handshake(ip("203.0.113.5")).expect("first handshake of an address");
    assert!(gate.admit_handshake(ip("203.0.113.5")).is_none(), "IPv4: one handshake per address");
    assert!(gate.admit_handshake(ip("203.0.113.6")).is_some(), "another address is another key");
    assert!(gate.admit_handshake(ip("::ffff:203.0.113.5")).is_none(), "a v4-mapped v6 address is the v4 address");

    let v6 = gate.admit_handshake(ip("2001:db8:1:2::1")).expect("an IPv6 address");
    assert!(gate.admit_handshake(ip("2001:db8:1:2::2")).is_none(), "the same /64");
    assert!(gate.admit_handshake(ip("2001:db8:1:2:ffff:ffff:ffff:ffff")).is_none(), "the same /64, other end");
    assert!(gate.admit_handshake(ip("2001:db8:1:3::1")).is_some(), "the next /64 is another key");
    drop(v6);
    assert!(gate.admit_handshake(ip("2001:db8:1:2::2")).is_some(), "the slot is free again when the permit drops");
    drop(a);
    assert!(gate.admit_handshake(ip("203.0.113.5")).is_some());

    // Sessions are limited per /64 too.
    let gate = ConnGate::with_handshake_limits(8, 2, 4, 4);
    let _s1 = gate.admit(ip("2001:db8::1")).unwrap();
    let _s2 = gate.admit(ip("2001:db8::2")).unwrap();
    assert!(gate.admit(ip("2001:db8::3")).is_none(), "3 sessions from one /64 with max_per_ip 2");
    assert!(gate.admit(ip("2001:db8:0:1::3")).is_some());
}

#[test]
fn strangers_cannot_fill_the_session_slots_and_a_known_address_keeps_a_handshake_reserve() {
    let gate = ConnGate::with_handshake_limits(2, 2, 2, 1);
    // A paired PC authenticates: its handshake permit becomes a session permit.
    let pc = ip("198.51.100.7");
    let session = gate.admit_handshake(pc).unwrap().into_session().expect("a session slot");
    assert_eq!((gate.count(), gate.handshakes()), (1, 0));

    // Strangers fill every handshake slot.
    let _s1 = gate.admit_handshake(ip("192.0.2.1")).unwrap();
    let _s2 = gate.admit_handshake(ip("192.0.2.2")).unwrap();
    assert!(gate.admit_handshake(ip("192.0.2.3")).is_none(), "the handshake pool is full");
    assert_eq!(gate.count(), 1, "and the session count is untouched");
    // The PC (it has a live session) still gets in to reconnect, and its session slot is there.
    let again = gate.admit_handshake(pc).expect("the paired PC's address has a handshake reserve");
    assert!(again.into_session().is_some(), "a session slot is free for it");
    assert!(gate.admit_handshake(ip("192.0.2.3")).is_none(), "a stranger still is not admitted");
    drop(session);

    // Sessions full: a handshake that authenticated loses its slot and gets none.
    let gate = ConnGate::with_handshake_limits(1, 1, 4, 4);
    let _only = gate.admit(ip("198.51.100.1")).unwrap();
    let hs = gate.admit_handshake(ip("198.51.100.2")).unwrap();
    assert!(hs.into_session().is_none());
    assert_eq!(gate.handshakes(), 0, "the handshake slot is released either way");
}

#[test]
fn strangers_holding_handshake_slots_do_not_block_paired_sessions() {
    let opts = Options { max_connections: 2, max_handshakes: 3, max_handshakes_per_ip: 3, ..fast() };
    let fx = fixture(opts, true);
    let mgr = Keypair::generate().unwrap();
    let first = pair_and_finish(&fx, &mgr);
    // Two strangers connect and say nothing: before the pools were separate they took the two connection slots.
    let _s1 = TcpStream::connect(fx.addr).unwrap();
    let _s2 = TcpStream::connect(fx.addr).unwrap();
    std::thread::sleep(Duration::from_millis(150));
    let second = Conn::connect_with(fx.addr, &mgr, &fx.agent_pub, &fx.opts).expect("a paired session while strangers hold handshakes");
    assert!(second.request("echo", json!(1)).wait(Duration::from_secs(5)).is_ok());
    assert!(first.request("echo", json!(2)).wait(Duration::from_secs(5)).is_ok(), "the live session is untouched");
}

/// Forwards one TCP connection to `target` and records the first bytes the client sent.
fn recording_proxy(target: SocketAddr, record: Arc<Mutex<Vec<u8>>>) -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        let Ok((client, _)) = l.accept() else { return };
        let server = TcpStream::connect(target).unwrap();
        for (mut from, mut to, rec) in [(client.try_clone().unwrap(), server.try_clone().unwrap(), Some(record)), (server, client, None)] {
            std::thread::spawn(move || {
                let mut buf = vec![0u8; 70_000];
                loop {
                    let n = match from.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    if let Some(r) = &rec {
                        let mut r = r.lock().unwrap();
                        if r.len() < 4096 {
                            r.extend_from_slice(&buf[..n]);
                        }
                    }
                    if to.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
                let _ = to.shutdown(std::net::Shutdown::Both);
            });
        }
    });
    addr
}

#[test]
fn a_replayed_first_handshake_message_never_announces_a_connection() {
    let opts = Options { handshake_timeout: Duration::from_millis(1200), ..fast() };
    let fx = fixture(opts, true);
    let mgr = Keypair::generate().unwrap();
    drop(pair_and_finish(&fx, &mgr));
    wait_until("the pairing connection to end", 5, || fx.state.disconnects.load(SeqCst) == 1);

    // A real session through a recording proxy: the attacker sees prelude + IK message 1.
    let rec = Arc::new(Mutex::new(Vec::new()));
    let proxy = recording_proxy(fx.addr, rec.clone());
    let real = Conn::connect_with(proxy, &mgr, &fx.agent_pub, &fx.opts).unwrap();
    assert!(real.request("echo", json!(1)).wait(Duration::from_secs(5)).is_ok());
    assert_eq!(fx.state.conns.lock().unwrap().len(), 2, "the real session was announced (pairing + IK)");
    drop(real);
    wait_until("the real session to end", 5, || fx.state.disconnects.load(SeqCst) == 2);
    let bytes = rec.lock().unwrap().clone();
    let msg_len = u16::from_be_bytes([bytes[9], bytes[10]]) as usize;
    let first_msgs = bytes[..9 + 2 + msg_len].to_vec();

    // The replay: the same prelude and the same message, from a client that holds no session key.
    let mut s = TcpStream::connect(fx.addr).unwrap();
    s.write_all(&first_msgs).unwrap();
    s.set_read_timeout(Some(Duration::from_millis(400))).unwrap();
    let mut buf = [0u8; 4096];
    let n = s.read(&mut buf).unwrap_or(0);
    assert!(n >= 6, "the agent answered the replayed message ({n} bytes): the handshake itself is replayable by design");
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(fx.state.conns.lock().unwrap().len(), 2, "no `connected` without a frame the peer could encrypt");
    // Garbage that does not decrypt does not announce it either, and the connection ends within the handshake budget.
    let _ = s.write_all(&[0, 40]).and_then(|()| s.write_all(&[9u8; 40]));
    let t = Instant::now();
    s.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
    loop {
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => panic!("the replayed connection was not closed in time"),
            Err(_) => break,
        }
    }
    assert!(t.elapsed() < Duration::from_secs(4));
    assert_eq!(fx.state.conns.lock().unwrap().len(), 2);
    assert_eq!(fx.state.disconnects.load(SeqCst), 2, "never announced, so never reported as disconnected");
}

#[test]
fn a_silent_replay_is_closed_at_the_handshake_budget_not_the_dead_timer() {
    let opts = Options { handshake_timeout: Duration::from_millis(1000), dead_after: Duration::from_secs(30), ..fast() };
    let fx = fixture(opts, true);
    let mgr = Keypair::generate().unwrap();
    drop(pair_and_finish(&fx, &mgr));
    let rec = Arc::new(Mutex::new(Vec::new()));
    let proxy = recording_proxy(fx.addr, rec.clone());
    let real = Conn::connect_with(proxy, &mgr, &fx.agent_pub, &fx.opts).unwrap();
    assert!(real.request("echo", json!(1)).wait(Duration::from_secs(5)).is_ok());
    drop(real);
    let bytes = rec.lock().unwrap().clone();
    let msg_len = u16::from_be_bytes([bytes[9], bytes[10]]) as usize;
    let mut s = TcpStream::connect(fx.addr).unwrap();
    s.write_all(&bytes[..9 + 2 + msg_len]).unwrap();
    let t = Instant::now();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut buf = [0u8; 4096];
    loop {
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => panic!("still open after 5 s"),
            Err(_) => break,
        }
    }
    assert!(t.elapsed() < Duration::from_secs(4), "closed after {:?} (handshake budget 1 s, dead_after 30 s)", t.elapsed());
}

#[test]
fn a_refused_source_gets_a_readable_text_before_any_handshake_work() {
    let fx = fixture(fast(), true);
    *fx.state.refuse.lock().unwrap() = Some("only on the local network".into());
    let mgr = Keypair::generate().unwrap();
    match Conn::pair_with(fx.addr, CODE, &mgr, &fx.opts) {
        Err(Error::Refused(t)) => assert_eq!(t, "only on the local network"),
        other => panic!("expected a refusal, got ok={}", other.is_ok()),
    }
    assert!(matches!(Conn::connect_with(fx.addr, &mgr, &fx.agent_pub, &fx.opts), Err(Error::Refused(_))), "a session is refused the same way");
    assert_eq!(fx.state.failures.load(SeqCst), 0, "no handshake work: no pairing try was counted");
    assert!(fx.state.conns.lock().unwrap().is_empty());
    // a long text is cut at a character boundary (the length is one byte)
    *fx.state.refuse.lock().unwrap() = Some("\u{e9}".repeat(200));
    match Conn::pair_with(fx.addr, CODE, &mgr, &fx.opts) {
        Err(Error::Refused(t)) => assert!(t.len() <= 255 && t.chars().all(|c| c == '\u{e9}') && t.len() >= 254),
        other => panic!("expected a refusal, got ok={}", other.is_ok()),
    }
    // a flood of silent refused sockets (each would wait for its prelude) costs the accept loop nothing: the policy opened again, a pairing works at once
    let flood: Vec<std::net::TcpStream> = (0..40).map(|_| std::net::TcpStream::connect(fx.addr).unwrap()).collect();
    std::thread::sleep(Duration::from_millis(500)); // the accept loop has judged them all
    *fx.state.refuse.lock().unwrap() = None;
    let Ok((c, _)) = Conn::pair_with(fx.addr, CODE, &mgr, &fx.opts) else { panic!("accepted after the policy opened") };
    drop(c);
    drop(flood);
}
