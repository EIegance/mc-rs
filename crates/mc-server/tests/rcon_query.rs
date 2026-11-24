//! The remote console (`enable-rcon`) and the query listener (`enable-query`) of `mc_serve` (F1), against the replies the original
//! 1.6.4 dedicated server gave to the same requests: `tools/scripts/rcon_query_probe.py` records both (`all` runs the two servers and
//! compares them byte for byte). The RCON replies below are the original's, verbatim; the query replies are built the way the
//! original builds them, with this run's port (the probe masks the port the same way).

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The original 1.6.4 server's answers to the probe's RCON requests (`tools/scripts/rcon_query_probe.py`, explicit mode, recorded on
/// the GCP VM): (step, request hex, reply hex, closed by the server). Each request that opens a connection is listed under the
/// connection it was sent on (see `rcon_replies_match_the_original`).
const ORIGINAL_RCON: &[(&str, &str, &str, bool)] = &[
    ("r1 auth, wrong password", "0f000000010000000300000077726f6e670000", "0a000000ffffffff020000000000", false),
    ("r2 command before authenticating", "0e00000002000000020000006c6973740000", "0a000000ffffffff020000000000", false),
    ("r3 auth, right password", "1000000003000000030000007365637265740000", "0a00000003000000020000000000", false),
    ("r4 list", "0e00000004000000020000006c6973740000", "28000000040000000000000054686572652061726520302f323020706c6179657273206f6e6c696e653a0000", false),
    ("r5 say", "1d00000005000000020000007361792068656c6c6f2066726f6d2072636f6e0000", "0a00000005000000000000000000", false),
    ("r6 time set 0", "14000000060000000200000074696d652073657420300000", "1b0000000600000000000000536574207468652074696d6520746f20300000", false),
    ("r7 unknown command", "1700000007000000020000006e6f73756368636f6d6d616e640000", "3b0000000700000000000000556e6b6e6f776e20636f6d6d616e642e20547279202f68656c7020666f722061206c697374206f6620636f6d6d616e64730000", false),
    ("r8 time set (usage)", "12000000080000000200000074696d65207365740000", "28000000080000000000000055736167653a202f74696d65203c7365747c6164643e203c76616c75653e0000", false),
    ("r9 unknown request type 7f", "0a000000090000007f0000000000", "1c0000000900000000000000556e6b6e6f776e20726571756573742037660000", false),
    ("r10 empty command", "0a0000000a000000020000000000", "3b0000000a00000000000000556e6b6e6f776e20636f6d6d616e642e20547279202f68656c7020666f722061206c697374206f6620636f6d6d616e64730000", false),
    ("r11 auth, empty password", "0a0000000b000000030000000000", "0a000000ffffffff020000000000", false),
    ("r12 short packet (8 bytes)", "0400000001000000", "", true),
    ("r13 length field not matching", "6300000001000000030000007365637265740000", "", true),
];

const PASSWORD: &str = "secret";
const SID_A: [u8; 4] = [1, 2, 3, 4];
const SID_B: [u8; 4] = [0x0a, 0x0b, 0x0c, 0x0d];

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

/// A running `mc_serve` with its console (stderr) collected.
struct Run {
    child: Child,
    lines: Arc<Mutex<Vec<String>>>,
}

impl Run {
    fn start(tmp: &std::path::Path, props: &str, port: u16) -> Run {
        let _ = std::fs::remove_dir_all(tmp);
        std::fs::create_dir_all(tmp).unwrap();
        std::fs::write(tmp.join("server.properties"), props).unwrap();
        let mut args = vec!["--world".to_string(), tmp.join("world").to_str().unwrap().to_string(), "--files".to_string(), tmp.to_str().unwrap().to_string(), "--port".to_string(), port.to_string(), "--seed".to_string(), "3".to_string(), "--view".to_string(), "3".to_string()];
        if let Some(jar) = client_jar() {
            args.extend(["--jar".to_string(), jar.to_str().unwrap().to_string()]);
        }
        let mut child = Command::new(env!("CARGO_BIN_EXE_mc_serve"))
            .args(&args)
            .current_dir(tmp)
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .expect("mc_serve starts");
        let stderr = child.stderr.take().unwrap();
        let lines = Arc::new(Mutex::new(Vec::new()));
        let sink = lines.clone();
        std::thread::spawn(move || {
            use std::io::BufRead;
            for l in std::io::BufReader::new(stderr).lines().map_while(Result::ok) {
                sink.lock().unwrap().push(l);
            }
        });
        Run { child, lines }
    }

    fn text(&self) -> String {
        self.lines.lock().unwrap().join("\n")
    }

    fn wait_for(&self, what: &str, secs: u64) -> bool {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(secs) {
            if self.text().contains(what) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    fn stop(mut self) {
        if let Some(stdin) = self.child.stdin.as_mut() {
            let _ = stdin.write_all(b"stop\n");
        }
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(120) {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        panic!("mc_serve did not stop:\n{}", self.text());
    }
}

/// What the server sends on `conn`: waits (up to 30 s) until `expect_len` bytes have come, or, with `expect_closed`, until the server has
/// closed the connection; then looks 200 ms more for anything extra (or for a close nobody expected). The server answers on its tick, which a
/// loaded VM can stall for seconds, so a short fixed window after the request read the reply as missing (flake, 2026-11).
fn read_for(conn: &mut TcpStream, expect_len: usize, expect_closed: bool) -> (Vec<u8>, bool) {
    let mut data = Vec::new();
    let mut closed = false;
    let give_up = Instant::now() + Duration::from_secs(30);
    let mut buf = [0u8; 4096];
    let mut grace_until: Option<Instant> = None;
    loop {
        let done = data.len() >= expect_len && (!expect_closed || closed);
        if done && grace_until.is_none() {
            grace_until = Some(Instant::now() + Duration::from_millis(200));
        }
        let end = grace_until.unwrap_or(give_up);
        let left = end.saturating_duration_since(Instant::now());
        if closed || left.is_zero() {
            return (data, closed);
        }
        conn.set_read_timeout(Some(left.min(Duration::from_millis(200)))).unwrap();
        match conn.read(&mut buf) {
            Ok(0) => closed = true,
            Ok(n) => data.extend_from_slice(&buf[..n]),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                if grace_until.is_some() {
                    return (data, closed);
                }
            }
            Err(_) => closed = true,
        }
    }
}

/// The client jar of vendor-private (its English text is the console's: without it the replies carry message keys).
fn client_jar() -> Option<std::path::PathBuf> {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor-private/1.6.4/client.jar");
    p.exists().then_some(p)
}

/// Starts `mc_serve` on three free ports and waits for `ready` in its console. `free_port` is a bind-and-drop, so another test (the VMs run
/// dozens at once) can take a port between the look and the server's own bind: the console then says "Address already in use", and the run
/// is started again on other ports (the flake was a 240 s wait for a listener that never came).
fn start_on_free_ports(tmp: &std::path::Path, ready: &str) -> (Run, u16, u16, u16) {
    for _ in 0..8 {
        let (port, rcon, query) = (free_port(), free_port(), free_port());
        let run = Run::start(tmp, &rcon_props(rcon, query), port);
        let t = Instant::now();
        loop {
            let text = run.text();
            if text.contains(ready) {
                return (run, port, rcon, query);
            }
            if text.contains("Address already in use") || t.elapsed() > Duration::from_secs(240) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let text = run.text();
        assert!(text.contains("Address already in use"), "no `{ready}` in the console:\n{text}");
        run.stop();
    }
    panic!("eight tries, every one on a port somebody else had taken");
}

fn rcon_props(rcon: u16, query: u16) -> String {
    format!(
        "online-mode=false\nserver-ip=127.0.0.1\nenable-rcon=true\nrcon.port={rcon}\nrcon.password={PASSWORD}\nenable-query=true\nquery.port={query}\n\
         level-name=world\nview-distance=3\nmotd=A Minecraft Server\nmax-players=20\n"
    )
}

#[test]
fn rcon_replies_match_the_original() {
    if client_jar().is_none() {
        eprintln!("skipped: vendor-private/1.6.4/client.jar is not here (the console text is in it)");
        return;
    }
    let tmp = std::env::temp_dir().join(format!("rcon-query-{}", std::process::id()));
    let (run, _port, rcon, _query) = start_on_free_ports(&tmp, "RCON running on 127.0.0.1");
    let addr = format!("127.0.0.1:{rcon}");
    let mut conn: Option<TcpStream> = None;
    for (name, sent, reply, closed) in ORIGINAL_RCON {
        // the steps r11, r12 and r13 each have a connection of their own; the rest share the first one
        let fresh = matches!(&name[..3], "r11" | "r12" | "r13");
        if fresh || conn.is_none() {
            conn = Some(TcpStream::connect(&addr).expect("the RCON port accepts"));
        }
        let c = conn.as_mut().unwrap();
        let request = hex(sent);
        if !request.is_empty() {
            c.write_all(&request).unwrap();
        }
        let (got, was_closed) = read_for(c, hex(reply).len(), *closed);
        assert_eq!(got, hex(reply), "{name}: the reply");
        assert_eq!(was_closed, *closed, "{name}: closed by the server");
    }
    drop(conn);
    run.stop();
    let _ = std::fs::remove_dir_all(&tmp);
}

/// `QueryResponseHandler` replies, built as the original builds them, for session `sid`, port `port`, with `players` none.
fn full_stat(sid: [u8; 4], port: u16) -> Vec<u8> {
    let port_text = port.to_string();
    let mut e = vec![0u8];
    e.extend_from_slice(&sid);
    e.extend_from_slice(b"splitnum\0");
    e.extend_from_slice(&[0x80, 0]);
    let kv = [
        ("hostname", "A Minecraft Server"),
        ("gametype", "SMP"),
        ("game_id", "MINECRAFT"),
        ("version", "1.6.4"),
        ("plugins", ""),
        ("map", "world"),
        ("numplayers", "0"),
        ("maxplayers", "20"),
        ("hostport", port_text.as_str()),
        ("hostip", "127.0.0.1"),
    ];
    for (k, v) in kv {
        e.extend_from_slice(k.as_bytes());
        e.push(0);
        e.extend_from_slice(v.as_bytes());
        e.push(0);
    }
    e.extend_from_slice(&[0, 1]);
    // "player_", its NUL, a NUL (write(0)) and the final NUL after the names
    e.extend_from_slice(b"player_\0\0\0");
    e
}

fn basic_stat(sid: [u8; 4], port: u16) -> Vec<u8> {
    let mut e = vec![0u8];
    e.extend_from_slice(&sid);
    e.extend_from_slice(b"A Minecraft Server\0SMP\0world\x000\x0020\0");
    e.extend_from_slice(&port.to_le_bytes());
    e.extend_from_slice(b"127.0.0.1\0");
    e
}

/// The challenge token of a handshake reply: 9, the session bytes, the token in decimal, NUL.
fn token_of(reply: &[u8], sid: [u8; 4]) -> i32 {
    assert_eq!(reply[0], 9, "a handshake reply: {reply:?}");
    assert_eq!(&reply[1..5], &sid, "the session bytes come back");
    let end = reply.iter().skip(5).position(|&b| b == 0).expect("NUL") + 5;
    std::str::from_utf8(&reply[5..end]).unwrap().parse().expect("a decimal token")
}

/// A request that must be answered: waits up to 30 s (the server answers on its tick, which a loaded VM can stall).
fn request(sock: &UdpSocket, to: &str, bytes: &[u8]) -> Option<Vec<u8>> {
    sock.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    send_and_read(sock, to, bytes)
}

/// A request that must stay unanswered: looks 400 ms.
fn no_reply(sock: &UdpSocket, to: &str, bytes: &[u8]) -> bool {
    sock.set_read_timeout(Some(Duration::from_millis(400))).unwrap();
    send_and_read(sock, to, bytes).is_none()
}

fn send_and_read(sock: &UdpSocket, to: &str, bytes: &[u8]) -> Option<Vec<u8>> {
    sock.send_to(bytes, to).unwrap();
    let mut buf = [0u8; 1460];
    match sock.recv_from(&mut buf) {
        Ok((n, _)) => Some(buf[..n].to_vec()),
        Err(_) => None,
    }
}

#[test]
fn query_replies_match_the_original() {
    let tmp = std::env::temp_dir().join(format!("query-{}", std::process::id()));
    let (run, port, _rcon, query) = start_on_free_ports(&tmp, "Query running on 127.0.0.1");
    let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
    sock.set_read_timeout(Some(Duration::from_millis(400))).unwrap();
    let to = format!("127.0.0.1:{query}");
    let stat = |sid: [u8; 4], token: i32, pad: bool| -> Vec<u8> {
        let mut p = vec![0xfe, 0xfd, 0];
        p.extend_from_slice(&sid);
        p.extend_from_slice(&token.to_be_bytes());
        if pad {
            p.extend_from_slice(&[0, 0, 0, 0]);
        }
        p
    };
    // a handshake, then the basic and the full stat with its token
    let mut hs = vec![0xfe, 0xfd, 9];
    hs.extend_from_slice(&SID_A);
    let t1 = token_of(&request(&sock, &to, &hs).expect("a handshake reply"), SID_A);
    assert_eq!(request(&sock, &to, &stat(SID_A, t1, false)).unwrap(), basic_stat(SID_A, port));
    assert_eq!(request(&sock, &to, &stat(SID_A, t1, true)).unwrap(), full_stat(SID_A, port));
    // a second session replaces the first one's token; the full stat comes from the cache (the session id put in)
    let mut hs = vec![0xfe, 0xfd, 9];
    hs.extend_from_slice(&SID_B);
    let t2 = token_of(&request(&sock, &to, &hs).expect("a handshake reply"), SID_B);
    assert_eq!(request(&sock, &to, &stat(SID_B, t2, true)).unwrap(), full_stat(SID_B, port), "served from the cache, session B");
    assert!(no_reply(&sock, &to, &stat(SID_A, t1, false)), "the first token was replaced: no reply");
    assert!(no_reply(&sock, &to, &stat(SID_B, t2 + 1, false)), "a wrong token: no reply");
    assert_eq!(request(&sock, &to, &stat(SID_B, t2, false)).unwrap(), basic_stat(SID_B, port));
    assert!(no_reply(&sock, &to, &[0xfe, 0xfd, 5, 0, 0, 0, 0]), "an unknown type: no reply");
    assert!(no_reply(&sock, &to, &[0xfe, 0xfd]), "too short: no reply");
    drop(sock);
    run.stop();
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn rcon_and_query_defaults_are_written_as_vanilla_writes_them() {
    // no rcon.port and no query.port: vanilla takes server-port + 10 for RCON and server-port for the query, and writes both back
    // (with debug=false)
    let tmp = std::env::temp_dir().join(format!("rcon-defaults-{}", std::process::id()));
    let port = std::iter::repeat_with(free_port)
        .find(|p| TcpListener::bind(("127.0.0.1", p + 10)).is_ok() && UdpSocket::bind(("127.0.0.1", *p)).is_ok())
        .expect("a port with port + 10 free");
    let props = format!("online-mode=false\nserver-ip=127.0.0.1\nenable-rcon=true\nrcon.password={PASSWORD}\nenable-query=true\nlevel-name=world\nview-distance=3\n");
    let run = Run::start(&tmp, &props, port);
    assert!(run.wait_for(&format!("RCON running on 127.0.0.1:{}", port + 10), 240), "{}", run.text());
    let file = std::fs::read_to_string(tmp.join("server.properties")).unwrap();
    let has = |line: String| file.lines().any(|l| l == line);
    assert!(has(format!("rcon.port={}", port + 10)), "{file}");
    assert!(has(format!("query.port={port}")), "{file}");
    assert!(has("debug=false".to_string()), "{file}");
    let mut conn = TcpStream::connect(("127.0.0.1", port + 10)).expect("the default RCON port accepts");
    let mut auth = Vec::new();
    let body = format!("{PASSWORD}\0\0");
    auth.extend_from_slice(&((8 + body.len()) as i32).to_le_bytes());
    auth.extend_from_slice(&7i32.to_le_bytes());
    auth.extend_from_slice(&3i32.to_le_bytes());
    auth.extend_from_slice(body.as_bytes());
    conn.write_all(&auth).unwrap();
    let (got, _) = read_for(&mut conn, 14, false);
    assert_eq!(got, vec![0x0au8, 0, 0, 0, 7, 0, 0, 0, 2, 0, 0, 0, 0, 0], "authenticated with the password");
    drop(conn);
    run.stop();
    let _ = std::fs::remove_dir_all(&tmp);
}
