//! `pause-when-empty-seconds` on the real `mc_serve` binary (SERVER-PAUSE): with nobody on for the configured seconds the server saves, prints
//! `[pause] paused` and stops ticking; the server list still answers; a login resumes it; `stop` works while paused; the world's clock does not move
//! in the pause. (The loop itself is tested in `src/pause_empty.rs`.)

use aes::cipher::{generic_array::GenericArray, BlockEncrypt, KeyInit};
use aes::Aes128;
use mc_net::packets::{ClientReply, Key};
use mc_net::packets_gen::{ClientStatus, Handshake};
use mc_net::{In, JString, Out, Packet};
use rsa::pkcs8::DecodePublicKey;
use rsa::{Pkcs1v15Encrypt, RsaPublicKey};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

/// AES/CFB8/NoPadding with the key as the IV (`EncryptionUtils`), the client's half.
struct Cfb8 {
    cipher: Aes128,
    iv: [u8; 16],
}

impl Cfb8 {
    fn new(key: &[u8]) -> Self {
        let mut iv = [0u8; 16];
        iv.copy_from_slice(key);
        Self { cipher: Aes128::new(GenericArray::from_slice(key)), iv }
    }
    fn keystream(&self) -> u8 {
        let mut blk = GenericArray::clone_from_slice(&self.iv);
        self.cipher.encrypt_block(&mut blk);
        blk[0]
    }
    fn encrypt(&mut self, data: &mut [u8]) {
        for b in data {
            *b ^= self.keystream();
            self.iv.copy_within(1.., 0);
            self.iv[15] = *b;
        }
    }
    fn decrypt(&mut self, data: &mut [u8]) {
        for b in data {
            let c = *b;
            *b ^= self.keystream();
            self.iv.copy_within(1.., 0);
            self.iv[15] = c;
        }
    }
}

struct Client {
    stream: TcpStream,
    enc: Option<Cfb8>,
    dec: Option<Cfb8>,
    /// Bytes received (decrypted) and not yet looked at.
    inbuf: Vec<u8>,
    /// The server closed the connection.
    closed: bool,
}

impl Client {
    fn connect(port: u16) -> Client {
        let stream = TcpStream::connect(("127.0.0.1", port)).expect("the server accepts");
        stream.set_nonblocking(true).unwrap();
        stream.set_nodelay(true).unwrap();
        Client { stream, enc: None, dec: None, inbuf: Vec::new(), closed: false }
    }

    fn send(&mut self, id: u8, body: &[u8]) {
        let mut bytes = vec![id];
        bytes.extend_from_slice(body);
        if let Some(e) = &mut self.enc {
            e.encrypt(&mut bytes);
        }
        // (a closed connection is the test's business, not an error of the helper)
        let _ = self.stream.write_all(&bytes);
    }

    fn send_packet(&mut self, p: &dyn Packet) {
        let mut o = Out::new();
        p.write(&mut o).expect("the packet encodes");
        let body = o.buf.clone();
        self.send(p.id(), &body);
    }

    fn read_available(&mut self) {
        let mut buf = [0u8; 65536];
        loop {
            match self.stream.read(&mut buf) {
                Ok(0) => {
                    self.closed = true;
                    return;
                }
                Ok(n) => {
                    let mut chunk = buf[..n].to_vec();
                    if let Some(d) = &mut self.dec {
                        d.decrypt(&mut chunk);
                    }
                    self.inbuf.extend_from_slice(&chunk);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return,
                Err(_) => {
                    self.closed = true;
                    return;
                }
            }
        }
    }
}

/// The login of `name`: the handshake, the key exchange, `ClientStatus 0`; `step` lets the server run (and the client read).
fn log_in(client: &mut Client, port: u16, name: &str, step: &mut dyn FnMut(&mut Client)) {
    let hs = Handshake { version: 78, username: JString::from(name), address: JString::from("localhost"), port: port.into() };
    client.send_packet(&hs);
    let started = Instant::now();
    let key = loop {
        step(client);
        if client.inbuf.first() == Some(&253) {
            let mut k = Key::default();
            let mut r = In::new(&client.inbuf[1..]);
            if k.read(&mut r).is_ok() {
                break k;
            }
        }
        assert!(started.elapsed() < Duration::from_secs(60), "no key from the server");
    };
    client.inbuf.clear();
    let public = RsaPublicKey::from_public_key_der(key.publicKey.as_ref().expect("a public key")).expect("a key");
    let secret = [7u8, 1, 2, 3, 4, 5, 6, 8, 9, 10, 11, 12, 13, 14, 15, 16];
    let mut rng = rand::thread_rng();
    let reply = ClientReply { reply: public.encrypt(&mut rng, Pkcs1v15Encrypt, &secret).unwrap(), nonce: public.encrypt(&mut rng, Pkcs1v15Encrypt, &key.nonce).unwrap() };
    client.send_packet(&reply);
    loop {
        step(client);
        if client.inbuf.first() == Some(&252) && client.inbuf.len() >= 5 {
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(60), "no answer to the key exchange");
    }
    client.inbuf.clear();
    client.enc = Some(Cfb8::new(&secret));
    client.dec = Some(Cfb8::new(&secret));
    client.send_packet(&ClientStatus { status: 0 });
}

fn free_port() -> u16 {
    let l = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a free port");
    l.local_addr().unwrap().port()
}

/// Reads the lines of the child's stderr; `wait_for` returns once a line contains the text.
struct Log {
    lines: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

impl Log {
    fn text(&self) -> String {
        self.lines.lock().unwrap().join("\n")
    }
    fn wait_for(&self, needle: &str, secs: u64) -> bool {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(secs) {
            if self.text().contains(needle) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }
}


fn ping_text(port: u16) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let p = mc_net::packets::PingHost { protocol: 78, address: Some(JString::from("localhost")), port: port.into() };
    let mut o = Out::new();
    p.write(&mut o).unwrap();
    let mut req = vec![254u8];
    req.extend_from_slice(&o.buf);
    s.write_all(&req).unwrap();
    let mut head = [0u8; 3];
    s.read_exact(&mut head).unwrap();
    assert_eq!(head[0], 255);
    let n = i16::from_be_bytes([head[1], head[2]]) as usize;
    let mut raw = vec![0u8; n * 2];
    s.read_exact(&mut raw).unwrap();
    let units: Vec<u16> = raw.chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
    String::from_utf16(&units).unwrap()
}

fn saved_time(world: &std::path::Path) -> i64 {
    let dat = std::fs::read(world.join("level.dat")).unwrap();
    match mc_core::level::load_level(Some(&dat), None) {
        mc_core::level::LevelLoad::Loaded { data, .. } => data.time,
        _ => panic!("level.dat does not load"),
    }
}

#[test]
fn an_empty_server_pauses_answers_the_list_resumes_on_login_pauses_again_and_stops_while_paused() {
    let tmp = std::env::temp_dir().join(format!("mc_pause_empty_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("server.properties"), "pause-when-empty-seconds=2\nmotd=pause-motd\n").unwrap();
    let world_dir = tmp.join("world");
    let port = free_port();
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_mc_serve"))
        .args(["--world", world_dir.to_str().unwrap(), "--files", tmp.to_str().unwrap(), "--port", &port.to_string(), "--seed", "3", "--view", "3"])
        .current_dir(&tmp)
        .stdin(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("mc_serve starts");
    let stderr = child.stderr.take().unwrap();
    let lines = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = lines.clone();
    std::thread::spawn(move || {
        use std::io::BufRead;
        for l in std::io::BufReader::new(stderr).lines().map_while(Result::ok) {
            sink.lock().unwrap().push(l);
        }
    });
    let log = Log { lines };
    assert!(log.wait_for("Listening on", 300), "the server did not start:\n{}", log.text());
    assert!(log.wait_for("[pause] paused", 120), "it did not pause:\n{}", log.text());

    // paused: the server list answers (nobody on), and the clock stands still
    let text = ping_text(port);
    assert!(text.contains("pause-motd"), "{text:?}");
    let at_pause = saved_time(&world_dir);
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(saved_time(&world_dir), at_pause, "the world was saved at the pause and nothing wrote it since");

    // a login resumes it at once
    let mut client = Client::connect(port);
    log_in(&mut client, port, "keeper", &mut |c| {
        c.read_available();
        std::thread::sleep(Duration::from_millis(5));
    });
    let t = Instant::now();
    while !log.text().contains("keeper [") {
        client.read_available();
        std::thread::sleep(Duration::from_millis(5));
        assert!(t.elapsed() < Duration::from_secs(60), "keeper did not log in:\n{}", log.text());
    }
    assert!(log.wait_for("[pause] resumed", 10), "{}", log.text());
    // ... and he leaves: the count starts again and it pauses a second time
    drop(client);
    let t = Instant::now();
    while log.text().matches("[pause] paused").count() < 2 {
        std::thread::sleep(Duration::from_millis(50));
        assert!(t.elapsed() < Duration::from_secs(60), "it did not pause again:\n{}", log.text());
    }
    let at_second_pause = saved_time(&world_dir);
    assert!(at_second_pause > at_pause, "the second pause saved the ticks of the visit: {at_pause} -> {at_second_pause}");

    // `stop` works while paused (one more tick at most, then the usual save and exit)
    {
        let stdin = child.stdin.as_mut().unwrap();
        writeln!(stdin, "stop").unwrap();
        stdin.flush().unwrap();
    }
    let t = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        assert!(t.elapsed() < Duration::from_secs(60), "the paused server did not stop:\n{}", log.text());
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(status.success(), "{}", log.text());
    let end = saved_time(&world_dir);
    assert!(end - at_second_pause <= 3, "the pause did not tick on: {at_second_pause} -> {end}");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// (utime + stime in clock ticks, voluntary + involuntary context switches of every thread) of a Linux process.
#[cfg(target_os = "linux")]
fn proc_cost(pid: u32) -> (u64, u64) {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    // (the fields after the command's closing parenthesis: state is field 3, utime 14, stime 15)
    let rest: Vec<&str> = stat.rsplit_once(')').unwrap().1.split_whitespace().collect();
    let cpu = rest[11].parse::<u64>().unwrap() + rest[12].parse::<u64>().unwrap();
    let mut switches = 0;
    for t in std::fs::read_dir(format!("/proc/{pid}/task")).unwrap().flatten() {
        let status = std::fs::read_to_string(t.path().join("status")).unwrap_or_default();
        for l in status.lines() {
            if l.starts_with("voluntary_ctxt_switches") || l.starts_with("nonvoluntary_ctxt_switches") {
                switches += l.split_whitespace().nth(1).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
            }
        }
    }
    (cpu, switches)
}

/// The context switches of every thread of `/proc/<dir>` as (thread id, name, switches).
fn thread_switches(dir: &str) -> Vec<(String, String, u64)> {
    let mut v = Vec::new();
    for t in std::fs::read_dir(format!("{dir}/task")).unwrap().flatten() {
        let status = std::fs::read_to_string(t.path().join("status")).unwrap_or_default();
        let n: u64 = status.lines().filter(|l| l.starts_with("voluntary_ctxt_switches") || l.starts_with("nonvoluntary_ctxt_switches")).filter_map(|l| l.split_whitespace().nth(1).and_then(|x| x.parse::<u64>().ok())).sum();
        let name = std::fs::read_to_string(t.path().join("comm")).unwrap_or_default().trim().to_string();
        v.push((t.file_name().to_string_lossy().to_string(), name, n));
    }
    v
}

/// The threads that woke most between two [`thread_switches`] samples, as "name x switches" for the report.
fn busiest(before: &[(String, String, u64)], after: &[(String, String, u64)]) -> String {
    let mut d: Vec<(u64, String)> = after.iter().map(|(id, name, n)| (n.saturating_sub(before.iter().find(|b| &b.0 == id).map_or(0, |b| b.2)), name.clone())).collect();
    d.sort_by_key(|x| std::cmp::Reverse(x.0));
    d.iter().take(6).map(|(n, name)| format!("{name} x{n}")).collect::<Vec<_>>().join(", ")
}

/// A measurement, not a check (it returns at once unless `MC_IDLE_MEASURE=SECONDS` is set, on Linux): the CPU time and the thread wakeups of an empty
/// `mc_serve` over SECONDS, with the pause off (the old loop: 20 ticks a second) and on. The numbers are in the failure message of the test.
#[cfg(target_os = "linux")]
#[test]
fn measure_the_idle_cost_of_an_empty_server_paused_and_not() {
    let Some(window) = std::env::var("MC_IDLE_MEASURE").ok().and_then(|v| v.parse::<u64>().ok()) else { return };
    let mut report = String::new();
    for (label, seconds) in [("before: pause off (0)", 0), ("after: paused (2 s)", 2)] {
        let tmp = std::env::temp_dir().join(format!("mc_pause_measure_{}_{seconds}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(tmp.join("server.properties"), format!("pause-when-empty-seconds={seconds}\n")).unwrap();
        // (a port below the ephemeral range: a busy machine's other processes cannot take it between the pick and the bind)
        let port = 21000 + (std::process::id() % 9000) as u16 + seconds as u16;
        let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_mc_serve"))
            .args(["--world", tmp.join("world").to_str().unwrap(), "--files", tmp.to_str().unwrap(), "--port", &port.to_string(), "--seed", "3", "--view", "3"])
            .current_dir(&tmp)
            .stdin(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("mc_serve starts");
        let stderr = child.stderr.take().unwrap();
        let lines = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = lines.clone();
        std::thread::spawn(move || {
            use std::io::BufRead;
            for l in std::io::BufReader::new(stderr).lines().map_while(Result::ok) {
                sink.lock().unwrap().push(l);
            }
        });
        let log = Log { lines };
        assert!(log.wait_for("Listening on", 300), "the server did not start:\n{}", log.text());
        if seconds > 0 {
            assert!(log.wait_for("[pause] paused", 120), "it did not pause:\n{}", log.text());
        }
        // (the startup work settles first)
        std::thread::sleep(Duration::from_secs(10));
        let before = proc_cost(child.id());
        let threads_before = thread_switches(&format!("/proc/{}", child.id()));
        let t = Instant::now();
        std::thread::sleep(Duration::from_secs(window));
        let after = proc_cost(child.id());
        let threads_after = thread_switches(&format!("/proc/{}", child.id()));
        let wall = t.elapsed().as_secs_f64();
        let hz = 100.0;
        report += &format!(
            "\nMEASURE {label}: {wall:.0} s window, cpu {:.2} s ({:.3} %), {} context switches = {:.1} wakeups/s; busiest threads: {}",
            (after.0 - before.0) as f64 / hz,
            (after.0 - before.0) as f64 / hz / wall * 100.0,
            after.1 - before.1,
            (after.1 - before.1) as f64 / wall,
            busiest(&threads_before, &threads_after)
        );
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&tmp);
    }
    panic!("{report}");
}
