//! Pinging the servers of the multiplayer screen: `MultiplayerScreen.poll(ServerListEntry)` and the thread
//! `renderServerEntry` starts for an entry (`runningAttempts` < 5, `loaded`), with the signal icon and tooltip it picks from the result.
//! The request is the 1.6 `PingHostPacket` (`0xFE`, then the `MC|PingHost` plugin message); the answer is a kick (`0xFF`) whose text
//! is `§1\0protocol\0version\0motd\0online\0max` (1.6 servers) or `motd§online§max` (older ones, "1.3" / protocol 77).

use crate::connect::parse_address;
use mc_core::world::signs::is_valid_chat_character;
use mc_net::packets::PingHost;
use mc_net::{JString, Out, Packet};
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// `setSoTimeout(3000)` and the connect timeout.
pub const TIMEOUT: Duration = Duration::from_millis(3000);

/// The fields of `ServerListEntry` the poll writes (`status`, `motd`, `ping`, `protocol`, `version`, `loaded`).
#[derive(Clone, Debug)]
pub struct Fields {
    pub status: String,
    pub motd: String,
    /// -2: not answered yet, -1: failed, else the milliseconds.
    pub ping: i64,
    pub protocol: i32,
    pub version: String,
    pub loaded: bool,
    /// SRV-UPDATE: the update the server announced after the six fields of its answer (None: none, or an answer that is not the 1.6 one).
    pub update: Option<mc_update::announce::Announce>,
}

impl Default for Fields {
    fn default() -> Self {
        Self { status: String::new(), motd: String::new(), ping: 0, protocol: 78, version: "1.6.4".into(), loaded: false, update: None }
    }
}

/// An entry's poll state, shared with its thread.
#[derive(Clone, Debug, Default)]
pub struct Shared(pub Arc<Mutex<Fields>>);

impl Shared {
    pub fn get(&self) -> Fields {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// What `renderServerEntry`'s catch clauses tell apart.
#[derive(Clone, Debug, PartialEq)]
pub enum PollError {
    /// `UnknownHostException`.
    UnknownHost,
    /// `SocketTimeoutException` and `ConnectException`.
    Reach,
    /// Any other `IOException` (including "Bad message").
    Communication,
    /// Any other exception: the class name for `"ERROR: " + e.getClass()`.
    Other(&'static str),
}

impl PollError {
    /// The `motd` the catch clause sets.
    pub fn motd(&self) -> String {
        match self {
            PollError::UnknownHost => "\u{a7}4Can't resolve hostname".into(),
            PollError::Reach => "\u{a7}4Can't reach server".into(),
            PollError::Communication => "\u{a7}4Communication error".into(),
            PollError::Other(class) => format!("ERROR: class {class}"),
        }
    }
}

const INDEX_OUT_OF_BOUNDS: PollError = PollError::Other("java.lang.ArrayIndexOutOfBoundsException");

/// The bytes the poll sends: the id `0xFE` and `new PingHostPacket(78, address, port).write`.
pub fn request_bytes(host: &str, port: i32) -> Vec<u8> {
    let p = PingHost { protocol: 78, address: Some(JString::from(host)), port };
    let mut o = Out::new();
    p.write(&mut o).expect("the ping encodes");
    let mut v = vec![254u8];
    v.extend_from_slice(&o.buf);
    v
}

/// `String.split(single char)`: the trailing empty strings are dropped, no match gives the string itself.
fn java_split(s: &str, sep: char) -> Vec<String> {
    if !s.contains(sep) {
        return vec![s.to_string()];
    }
    let mut v: Vec<String> = s.split(sep).map(String::from).collect();
    while v.last().is_some_and(|x| x.is_empty()) {
        v.pop();
    }
    v
}

fn at(v: &[String], i: usize) -> Result<&str, PollError> {
    v.get(i).map(String::as_str).ok_or(INDEX_OUT_OF_BOUNDS)
}

/// `MathHelper.parseInt(s, default)` (`Integer.parseInt`).
fn parse_int(s: &str, default: i32) -> i32 {
    s.parse::<i32>().unwrap_or(default)
}

/// The text of the kick, as `poll` reads it: every character that is not `§`, NUL or a valid chat character becomes `?`.
pub fn sanitize(units: &[u16]) -> String {
    units
        .iter()
        .map(|&u| if u != 167 && u != 0 && !is_valid_chat_character(u) { '?' } else { char::from_u32(u as u32).unwrap_or('?') })
        .collect()
}

/// The rest of `poll` after the read: sets `motd`, `protocol`, `version`, `status` of `f` in the original's order (an exception
/// leaves the ones set before it).
pub fn apply_reply(text: &str, f: &mut Fields) -> Result<(), PollError> {
    let status = |online: i32, max: i32, ok: bool| {
        if ok {
            format!("\u{a7}7{online}\u{a7}8/\u{a7}7{max}")
        } else {
            "\u{a7}8???".to_string()
        }
    };
    if text.starts_with('\u{a7}') && text.chars().count() > 1 {
        let parts = java_split(&text['\u{a7}'.len_utf8()..], '\0');
        if parse_int(at(&parts, 0)?, 0) == 1 {
            f.motd = at(&parts, 3)?.to_string();
            f.protocol = parse_int(at(&parts, 1)?, f.protocol);
            f.version = at(&parts, 2)?.to_string();
            let online = parse_int(at(&parts, 4)?, 0);
            let max = parse_int(at(&parts, 5)?, 0);
            f.status = status(online, max, online >= 0 && max >= 0);
            // (fields after the sixth are an extension: a vanilla answer has none, and a vanilla client never looks)
            f.update = parts.get(6..).and_then(mc_update::announce::Announce::from_parts);
        } else {
            f.version = "???".into();
            f.motd = "\u{a7}8???".into();
            f.protocol = 79;
            f.status = "\u{a7}8???".into();
        }
    } else {
        let parts = java_split(text, '\u{a7}');
        let motd = at(&parts, 0)?;
        let (mut online, mut max) = (-1, -1);
        // (`Integer.parseInt(var29[1])` and `[2]`: the first failure ends the try, the second is not tried)
        if let Some(Ok(a)) = parts.get(1).map(|s| s.parse::<i32>()) {
            online = a;
            if let Some(Ok(b)) = parts.get(2).map(|s| s.parse::<i32>()) {
                max = b;
            }
        }
        f.motd = format!("\u{a7}7{motd}");
        f.status = status(online, max, online >= 0 && max > 0);
        f.version = "1.3".into();
        f.protocol = 77;
    }
    Ok(())
}

fn is_timeout(e: &std::io::Error) -> bool {
    matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock)
}

fn read_error(e: &std::io::Error) -> PollError {
    if is_timeout(e) {
        PollError::Reach
    } else {
        PollError::Communication
    }
}

/// `MultiplayerScreen.poll(server)`: connect, send the ping, read the kick and set the fields of `f`.
pub fn poll(ip: &str, f: &mut Fields, timeout: Duration) -> Result<(), PollError> {
    let text = fetch(ip, timeout)?;
    apply_reply(&text, f)
}

/// The first half of [`poll`]: the sanitized text of the server's answer to the ping.
pub fn fetch(ip: &str, timeout: Duration) -> Result<String, PollError> {
    let (host, port) = parse_address(ip);
    if !(0..=65535).contains(&port) {
        // (`new InetSocketAddress`)
        return Err(PollError::Other("java.lang.IllegalArgumentException"));
    }
    // (`InetAddress.getByName`: IPv4 before IPv6; the next address when one does not answer, each with its own timeout)
    let addrs = mc_update::addr::resolve(&host, port as u16).map_err(|_| PollError::UnknownHost)?;
    let mut stream = mc_update::addr::connect_first(&addrs, timeout).map_err(|e| {
        if is_timeout(&e) || e.kind() == std::io::ErrorKind::ConnectionRefused {
            PollError::Reach
        } else {
            PollError::Communication
        }
    })?;
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(timeout));
    stream.write_all(&request_bytes(&host, port)).map_err(|_| PollError::Communication)?;
    let mut b = [0u8; 1];
    loop {
        match stream.read(&mut b) {
            // (`read()` returned -1 or another id: "Bad message")
            Ok(0) => return Err(PollError::Communication),
            Ok(_) => break,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(read_error(&e)),
        }
    }
    if b[0] != 255 {
        return Err(PollError::Communication);
    }
    let mut len = [0u8; 2];
    stream.read_exact(&mut len).map_err(|e| read_error(&e))?;
    let n = i16::from_be_bytes(len);
    if !(0..=256).contains(&n) {
        return Err(PollError::Communication);
    }
    let mut raw = vec![0u8; n as usize * 2];
    stream.read_exact(&mut raw).map_err(|e| read_error(&e))?;
    let units: Vec<u16> = raw.chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
    Ok(sanitize(&units))
}

/// Entries being polled (`runningAttempts`).
static RUNNING: Mutex<i32> = Mutex::new(0);

/// The start of `renderServerEntry`: an entry not polled yet gets its thread while fewer than 5 are running.
pub fn start_if_needed(shared: &Shared, ip: &str) {
    let mut running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
    let mut f = shared.0.lock().unwrap_or_else(|e| e.into_inner());
    if *running < 5 && !f.loaded {
        f.loaded = true;
        f.ping = -2;
        f.motd.clear();
        f.status.clear();
        *running += 1;
        let (shared, ip) = (shared.clone(), ip.to_string());
        std::thread::spawn(move || {
            run(&shared, &ip, TIMEOUT);
            *RUNNING.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        });
    }
}

/// The thread's body.
pub fn run(shared: &Shared, ip: &str, timeout: Duration) {
    let mut local = {
        let mut f = shared.0.lock().unwrap_or_else(|e| e.into_inner());
        f.motd = "\u{a7}8Polling..".into();
        f.clone()
    };
    let start = Instant::now();
    match poll(ip, &mut local, timeout) {
        Ok(()) => local.ping = start.elapsed().as_millis() as i64,
        Err(e) => {
            local.ping = -1;
            local.motd = e.motd();
        }
    }
    *shared.0.lock().unwrap_or_else(|e| e.into_inner()) = local;
}

/// The signal icon of an answered entry: 0 (best) to 4, 5 for none.
pub fn bars(ping: i64) -> i32 {
    match ping {
        ..=-1 => 5,
        0..=149 => 0,
        150..=299 => 1,
        300..=599 => 2,
        600..=999 => 3,
        _ => 4,
    }
}

/// What `renderServerEntry` draws for the signal: the icon's column (0: answered, 1: polling), row and the tooltip text.
pub fn icon(f: &Fields, index: usize, time_ms: i64) -> (i32, i32, String) {
    if f.protocol != 78 {
        let older_client = f.protocol > 78;
        return (0, 5, (if older_client { "Client out of date!" } else { "Server out of date!" }).to_string());
    }
    if f.loaded && f.ping != -2 {
        let tip = if f.ping < 0 { "(no connection)".to_string() } else { format!("{}ms", f.ping) };
        (0, bars(f.ping), tip)
    } else {
        let mut v = ((time_ms / 100 + index as i64 * 2) & 7) as i32;
        if v > 4 {
            v = 8 - v;
        }
        (1, v, "Polling..".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn kick(text: &str) -> Vec<u8> {
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut v = vec![255u8];
        v.extend((units.len() as i16).to_be_bytes());
        v.extend(units.iter().flat_map(|u| u.to_be_bytes()));
        v
    }

    fn reply(text: &str) -> Result<Fields, PollError> {
        let mut f = Fields::default();
        let units: Vec<u16> = text.encode_utf16().collect();
        apply_reply(&sanitize(&units), &mut f).map(|()| f)
    }

    /// A one-shot server: reads the request, answers with `answer`; returns the port and the request it saw.
    fn server(answer: Vec<u8>, delay: Duration) -> (u16, std::thread::JoinHandle<Vec<u8>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut got = vec![0u8; 64];
            let n = s.read(&mut got).unwrap();
            got.truncate(n);
            std::thread::sleep(delay);
            let _ = s.write_all(&answer);
            got
        });
        (port, h)
    }

    #[test]
    fn the_request_is_fe_then_the_ping_host_plugin_message() {
        let b = request_bytes("localhost", 25565);
        // 0xFE, 0x01, 0xFA, "MC|PingHost" (UTF-16 with a short length), the payload length 3 + 2 * 9 + 4, protocol 78, host, port
        let mut want = vec![0xFE, 0x01, 0xFA, 0, 11];
        want.extend("MC|PingHost".encode_utf16().flat_map(|u| u.to_be_bytes()));
        want.extend([0, 25]);
        want.push(78);
        want.extend([0, 9]);
        want.extend("localhost".encode_utf16().flat_map(|u| u.to_be_bytes()));
        want.extend(25565i32.to_be_bytes());
        assert_eq!(b, want);
    }

    #[test]
    fn the_1_6_answer_is_parsed() {
        let f = reply("\u{a7}1\u{0}78\u{0}1.6.4\u{0}A Minecraft Server\u{0}3\u{0}20").unwrap();
        assert_eq!((f.motd.as_str(), f.version.as_str(), f.protocol), ("A Minecraft Server", "1.6.4", 78));
        assert_eq!(f.status, "\u{a7}73\u{a7}8/\u{a7}720");
        // an empty motd in the middle is kept
        let f = reply("\u{a7}1\u{0}79\u{0}1.7\u{0}\u{0}0\u{0}0").unwrap();
        assert_eq!((f.motd.as_str(), f.protocol, f.status.as_str()), ("", 79, "\u{a7}70\u{a7}8/\u{a7}70"));
        // negative counts: "???"
        assert_eq!(reply("\u{a7}1\u{0}78\u{0}1.6.4\u{0}m\u{0}-1\u{0}5").unwrap().status, "\u{a7}8???");
        // garbage numbers: the protocol keeps 78, the counts are 0
        let f = reply("\u{a7}1\u{0}x\u{0}1.6.4\u{0}m\u{0}y\u{0}z").unwrap();
        assert_eq!((f.protocol, f.status.as_str()), (78, "\u{a7}70\u{a7}8/\u{a7}70"));
    }

    #[test]
    fn an_answer_that_is_not_version_1_is_unknown_and_too_new() {
        let f = reply("\u{a7}2\u{0}78\u{0}x\u{0}m\u{0}1\u{0}2").unwrap();
        assert_eq!((f.version.as_str(), f.motd.as_str(), f.protocol, f.status.as_str()), ("???", "\u{a7}8???", 79, "\u{a7}8???"));
        let f = reply("\u{a7}x").unwrap();
        assert_eq!(f.protocol, 79);
    }

    #[test]
    fn a_short_1_6_answer_is_the_array_index_error_and_keeps_what_was_set_before() {
        // `split` drops the trailing empty string: five fields instead of six
        let mut f = Fields::default();
        let r = apply_reply("\u{a7}1\u{0}77\u{0}1.5\u{0}m\u{0}1\u{0}", &mut f);
        assert_eq!(r, Err(INDEX_OUT_OF_BOUNDS));
        assert_eq!((f.protocol, f.version.as_str(), f.motd.as_str()), (77, "1.5", "m"));
        assert_eq!(r.unwrap_err().motd(), "ERROR: class java.lang.ArrayIndexOutOfBoundsException");
        // the lone section sign: `"\u{a7}".split("\u{a7}")` is empty
        assert_eq!(reply("\u{a7}").unwrap_err(), INDEX_OUT_OF_BOUNDS);
    }

    #[test]
    fn the_legacy_answer_is_parsed() {
        let f = reply("Hello\u{a7}3\u{a7}20").unwrap();
        assert_eq!((f.motd.as_str(), f.version.as_str(), f.protocol), ("\u{a7}7Hello", "1.3", 77));
        assert_eq!(f.status, "\u{a7}73\u{a7}8/\u{a7}720");
        // max 0 is "???" here (`> 0`), a missing field too
        assert_eq!(reply("Hello\u{a7}3\u{a7}0").unwrap().status, "\u{a7}8???");
        assert_eq!(reply("Hello").unwrap().status, "\u{a7}8???");
        assert_eq!(reply("").unwrap().motd, "\u{a7}7");
    }

    #[test]
    fn characters_outside_the_font_become_question_marks() {
        let f = reply("Hi\u{1f600}\u{a7}1\u{a7}2").unwrap();
        assert_eq!(f.motd, "\u{a7}7Hi??");
        assert_eq!(sanitize(&[0xd83d, 0x41, 0, 0xa7, 0x2302, 0x7f, 0x1b]), "?A\u{0}\u{a7}\u{2302}??");
    }

    #[test]
    fn the_bars_follow_the_ping() {
        let want = [(-1, 5), (0, 0), (149, 0), (150, 1), (299, 1), (300, 2), (599, 2), (600, 3), (999, 3), (1000, 4), (50000, 4)];
        for (ping, bars_) in want {
            assert_eq!(bars(ping), bars_, "{ping} ms");
        }
    }

    #[test]
    fn the_icon_and_tooltip_of_each_state() {
        let mut f = Fields { loaded: true, ping: 42, ..Default::default() };
        assert_eq!(icon(&f, 0, 0), (0, 0, "42ms".to_string()));
        f.ping = 700;
        assert_eq!(icon(&f, 0, 0), (0, 3, "700ms".to_string()));
        f.ping = -1;
        assert_eq!(icon(&f, 0, 0), (0, 5, "(no connection)".to_string()));
        f.protocol = 79;
        assert_eq!(icon(&f, 0, 0), (0, 5, "Client out of date!".to_string()));
        f.protocol = 77;
        assert_eq!(icon(&f, 0, 0), (0, 5, "Server out of date!".to_string()));
        // not answered yet: the second column, the bar runs 0..4..0 with the time and 2 per index
        let f = Fields { loaded: true, ping: -2, ..Default::default() };
        let seq: Vec<i32> = (0..16).map(|t| icon(&f, 0, t * 100).1).collect();
        assert_eq!(seq, vec![0, 1, 2, 3, 4, 3, 2, 1, 0, 1, 2, 3, 4, 3, 2, 1]);
        assert_eq!(icon(&f, 1, 0), (1, 2, "Polling..".to_string()));
        assert_eq!(icon(&Fields::default(), 0, 0).0, 1, "not started: polling");
    }

    #[test]
    fn a_server_answers_and_the_ping_time_is_set() {
        let (port, h) = server(kick("\u{a7}1\u{0}78\u{0}1.6.4\u{0}Hi\u{0}1\u{0}8"), Duration::from_millis(30));
        let shared = Shared::default();
        shared.0.lock().unwrap().loaded = true;
        run(&shared, &format!("127.0.0.1:{port}"), TIMEOUT);
        let f = shared.get();
        assert_eq!((f.motd.as_str(), f.version.as_str(), f.protocol), ("Hi", "1.6.4", 78));
        assert!(f.ping >= 30 && f.ping < 2000, "{}", f.ping);
        assert_eq!(h.join().unwrap(), request_bytes("127.0.0.1", port as i32));
    }

    #[test]
    fn failures_are_told_apart() {
        let free = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut f = Fields::default();
        assert_eq!(poll(&format!("127.0.0.1:{free}"), &mut f, TIMEOUT), Err(PollError::Reach), "refused");
        // another id than 255
        let (port, _h) = server(vec![1, 2, 3], Duration::ZERO);
        assert_eq!(poll(&format!("127.0.0.1:{port}"), &mut f, TIMEOUT), Err(PollError::Communication), "bad message");
        // closed without an answer
        let (port, _h) = server(vec![], Duration::ZERO);
        assert_eq!(poll(&format!("127.0.0.1:{port}"), &mut f, TIMEOUT), Err(PollError::Communication), "closed");
        // a string longer than 256
        let (port, _h) = server(vec![255, 1, 1], Duration::ZERO);
        assert_eq!(poll(&format!("127.0.0.1:{port}"), &mut f, TIMEOUT), Err(PollError::Communication), "too long");
        // a cut string
        let (port, _h) = server(vec![255, 0, 5, 0, 65], Duration::ZERO);
        assert_eq!(poll(&format!("127.0.0.1:{port}"), &mut f, TIMEOUT), Err(PollError::Communication), "cut");
        // a port out of range, a host that does not exist
        assert_eq!(poll("127.0.0.1:70000", &mut f, TIMEOUT), Err(PollError::Other("java.lang.IllegalArgumentException")));
        assert_eq!(poll("no-such-host.invalid", &mut f, TIMEOUT), Err(PollError::UnknownHost));
        assert_eq!(PollError::UnknownHost.motd(), "\u{a7}4Can't resolve hostname");
        assert_eq!(PollError::Reach.motd(), "\u{a7}4Can't reach server");
        assert_eq!(PollError::Communication.motd(), "\u{a7}4Communication error");
    }

    #[test]
    fn a_silent_server_times_out_as_unreachable() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let h = std::thread::spawn(move || {
            let (_s, _) = l.accept().unwrap();
            let _ = rx.recv();
        });
        let shared = Shared::default();
        let t = Instant::now();
        run(&shared, &format!("127.0.0.1:{port}"), Duration::from_millis(300));
        let f = shared.get();
        assert!(t.elapsed() >= Duration::from_millis(300));
        // (the upper bound is a wall-clock bound: only where debug assertions are off, as the particle timing tests)
        #[cfg(not(debug_assertions))]
        assert!(t.elapsed() < Duration::from_secs(30));
        assert_eq!((f.ping, f.motd.as_str()), (-1, "\u{a7}4Can't reach server"));
        let _ = tx.send(());
        h.join().unwrap();
    }

    #[test]
    fn at_most_five_entries_are_polled_at_once() {
        // five silent servers hold the slots; the sixth entry waits (`loaded` stays false)
        let mut keep = Vec::new();
        let mut shared = Vec::new();
        for _ in 0..6 {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = l.local_addr().unwrap().port();
            keep.push(l);
            shared.push((Shared::default(), format!("127.0.0.1:{port}")));
        }
        // (other tests in this process may hold slots: count what this test started)
        for (s, ip) in &shared {
            start_if_needed(s, ip);
        }
        let started = shared.iter().filter(|(s, _)| s.get().loaded).count();
        assert_eq!(started, 5);
        for (s, _) in &shared {
            let f = s.get();
            if f.loaded {
                assert_eq!(f.ping, -2);
            } else {
                assert_eq!(f.motd, "");
            }
        }
        // (the threads end by their 3 s timeout: the listeners queue the connection without accepting)
    }
}

/// The client's poll against `mc_serve`'s listener and against the original's dedicated server, on 127.0.0.1.
#[cfg(test)]
mod live {
    use super::*;
    use mc_core::biome_layer::WorldGeneratorType;
    use mc_server::netio::Listener;
    use mc_server::Server;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::sync::mpsc;

    const MOTD: &str = "Q22 ping test";

    fn free_port() -> u16 {
        std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port()
    }

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
    }

    /// The Rust server (`mc_serve`'s `Listener` over a `Server`), pumped from the calling thread while `work` runs on another.
    fn with_rust_server<T: Send + 'static>(max_players: i32, work: impl FnOnce(u16) -> T + Send + 'static) -> T {
        let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
        let mut world = started.world;
        world.spawn_animals = false;
        world.do_mob_spawning = false;
        let mut server = Server::new(world, 3, max_players, 16);
        let port = free_port();
        let mut listener = Listener::bind("127.0.0.1", port, MOTD).expect("the port is free");
        let h = std::thread::spawn(move || work(port));
        while !h.is_finished() {
            listener.poll(&mut server);
            std::thread::sleep(Duration::from_millis(2));
        }
        h.join().unwrap()
    }

    /// The text of the kick the server answers a raw request with (`pieces`: sent in parts with pauses); none when the server
    /// closes without an answer.
    fn raw_answer(port: u16, request: &[u8], pieces: bool) -> Option<String> {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_nodelay(true).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        if pieces {
            // (the id, then the message cut in the middle of its string, then the rest: the original's reader blocks for each)
            for part in [&request[..1], &request[1..9], &request[9..]] {
                s.write_all(part).unwrap();
                std::thread::sleep(Duration::from_millis(150));
            }
        } else {
            s.write_all(request).unwrap();
        }
        let mut head = [0u8; 3];
        match s.read_exact(&mut head) {
            Ok(()) => {}
            Err(e) if matches!(e.kind(), std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::ConnectionReset) => return None,
            Err(e) => panic!("no answer to {request:02x?}: {e}"),
        }
        assert_eq!(head[0], 255);
        let n = u16::from_be_bytes([head[1], head[2]]) as usize;
        let mut raw = vec![0u8; n * 2];
        s.read_exact(&mut raw).unwrap();
        Some(String::from_utf16(&raw.chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>()).unwrap())
    }

    use std::net::TcpStream;

    /// What a server answers to the three kinds of ping: the 1.6 one, an old one (`FE 00 FA` and a string longer than 255: the
    /// original's inner read fails, protocol 0 and an empty host), and one whose protocol byte is 0 with no host (the original's
    /// `getSize()` throws and it drops the connection).
    #[derive(Debug, PartialEq)]
    struct Answers {
        new: Option<String>,
        old: Option<String>,
        no_host: Option<String>,
        /// The 1.6 ping sent in three pieces 150 ms apart.
        in_pieces: Option<String>,
    }

    fn answers(port: u16) -> Answers {
        Answers {
            in_pieces: raw_answer(port, &request_with_protocol(port, 78), true),
            new: raw_answer(port, &request_with_protocol(port, 78), false),
            old: raw_answer(port, &[254, 0, 250, 0x7f, 0xff], false),
            no_host: raw_answer(port, &request_with_protocol(port, 0), false),
        }
    }

    /// The 1.6 ping with the protocol byte of the plugin payload set to `protocol`; below 73 the host and port are not there.
    fn request_with_protocol(port: u16, protocol: u8) -> Vec<u8> {
        let mut b = request_bytes("127.0.0.1", port as i32);
        // 0xFE, 0x01, 0xFA, len(2) + "MC|PingHost" (22), payload length (2), then the protocol byte
        b[3 + 2 + 22 + 2] = protocol;
        if protocol < 73 {
            // (the original does not read the host and port of an old ping; unread bytes would make its close a reset)
            b.truncate(3 + 2 + 22 + 2 + 1);
        }
        b
    }

    #[test]
    fn mc_serve_answers_a_ping_like_the_original_server() {
        let (fields, got) = with_rust_server(20, |port| {
            let mut f = Fields::default();
            let t = Instant::now();
            poll(&format!("127.0.0.1:{port}"), &mut f, TIMEOUT).expect("the ping is answered");
            f.ping = t.elapsed().as_millis() as i64;
            (f, answers(port))
        });
        eprintln!("mc_serve: {fields:?} {got:?}");
        let want = Answers {
            in_pieces: Some(format!("\u{a7}1\u{0}78\u{0}1.6.4\u{0}{MOTD}\u{0}0\u{0}20")),
            new: Some(format!("\u{a7}1\u{0}78\u{0}1.6.4\u{0}{MOTD}\u{0}0\u{0}20")),
            old: Some(format!("{MOTD}\u{a7}0\u{a7}20")),
            no_host: None,
        };
        assert_eq!(got, want);
        assert_eq!((fields.motd.as_str(), fields.version.as_str(), fields.protocol), (MOTD, "1.6.4", 78));
        assert_eq!(fields.status, "\u{a7}70\u{a7}8/\u{a7}720");
        assert!(fields.ping >= 0);
    }

    struct Original(Child, mpsc::Receiver<String>);

    impl Drop for Original {
        fn drop(&mut self) {
            if let Some(stdin) = self.0.stdin.as_mut() {
                let _ = stdin.write_all(b"stop\n");
            }
            let t = Instant::now();
            while self.0.try_wait().ok().flatten().is_none() && t.elapsed() < Duration::from_secs(20) {
                std::thread::sleep(Duration::from_millis(100));
            }
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// The time the original server may still take to get ready, charged by the looks at the clock: a gap between two looks longer than a wait
    /// can take (the VM stopped the thread while a build ran beside the test) counts at most [`Self::MAX_GAP`], so a stall of minutes does not
    /// use the budget up (the flake of the land check: 180 s of wall time on a loaded VM). `HARD_CAP` is the wall time after which a server that
    /// never says anything is given up on all the same.
    struct Budget {
        left: Duration,
        last: Instant,
    }

    impl Budget {
        const MAX_GAP: Duration = Duration::from_millis(400);
        const HARD_CAP: Duration = Duration::from_secs(20 * 60);

        fn charge(&mut self) {
            let now = Instant::now();
            self.left = self.left.saturating_sub(now.saturating_duration_since(self.last).min(Self::MAX_GAP));
            self.last = now;
        }
    }

    /// What a server that said nothing (or not "Done") is doing: its exit status, its state and the load on the machine, and the thread dump the
    /// JVM prints on SIGQUIT (read for 3 s), with every line it wrote.
    fn diagnose(o: &mut Original, seen: &mut Vec<String>) -> String {
        let pid = o.0.id();
        let status = o.0.try_wait();
        let mut out = format!("pid {pid}, exit status {status:?}");
        if cfg!(unix) {
            for f in [format!("/proc/{pid}/stat"), "/proc/loadavg".to_string(), "/proc/meminfo".to_string()] {
                let text = std::fs::read_to_string(&f).unwrap_or_default();
                out += &format!("\n{f}: {}", text.lines().take(3).collect::<Vec<_>>().join(" | "));
            }
            let _ = Command::new("kill").args(["-QUIT", &pid.to_string()]).status();
        }
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(3) {
            match o.1.recv_timeout(Duration::from_millis(100)) {
                Ok(line) => seen.push(line),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => break,
            }
        }
        out += &format!("\noutput ({} lines, first 15 and last 60):", seen.len());
        for l in seen.iter().take(15).chain(seen.iter().skip(15).skip(seen.len().saturating_sub(75))) {
            out += &format!("\n  {l}");
        }
        out
    }

    /// How long (charged time) a JVM may print nothing before it is taken for a hung start.
    const SILENCE: Duration = Duration::from_secs(90);

    /// How a start of the original ended.
    enum Started {
        Ready(Original),
        /// The port was taken before the server bound it (the test's `free_port` is free only until something else on the machine takes it).
        PortTaken,
        /// The JVM printed nothing at all for [`SILENCE`] (a start that hung: the thread dump of it is in the test's output); a new one is started.
        Silent,
    }

    /// Starts the original on a free port, and again on another one when the port was taken (up to 5 times); the port it listens on.
    ///
    /// A JVM that printed nothing at all for [`SILENCE`] of charged time is killed and started again (twice; the third one is waited for to the
    /// end of the budget): the land check that failed with "last output: []" had a JVM that never wrote a line in 195 s while 12 others ran.
    fn start_original(dir: &Path) -> Option<(Original, u16)> {
        let mut silent = 0;
        for attempt in 1..=7 {
            let port = free_port();
            match start_original_on(dir, port, silent < 2)? {
                Started::Ready(o) => return Some((o, port)),
                Started::PortTaken => eprintln!("(the original could not bind port {port}, attempt {attempt}: another port)"),
                Started::Silent => {
                    silent += 1;
                    eprintln!("(the original printed nothing in {SILENCE:?} on port {port}, attempt {attempt}: started again)");
                }
            }
        }
        panic!("the original server could not be started in 7 attempts");
    }

    /// The original's dedicated server (`vendor-private/1.6.4/server.jar` on `tools/jdk/zulu8`), offline, flat, with the test's MOTD.
    fn start_original_on(dir: &Path, port: u16, may_restart: bool) -> Option<Started> {
        let root = root();
        let jar = root.join("vendor-private/1.6.4/server.jar");
        let java = root.join("tools/jdk/zulu8/bin").join(if cfg!(windows) { "java.exe" } else { "java" });
        if !jar.exists() || !java.exists() {
            eprintln!("(skipped: no original server jar or JDK 8)");
            return None;
        }
        std::fs::write(
            dir.join("server.properties"),
            format!("online-mode=false\nserver-port={port}\nserver-ip=127.0.0.1\nmotd={MOTD}\nmax-players=20\nlevel-type=FLAT\nview-distance=3\ngenerate-structures=false\n"),
        )
        .unwrap();
        let mut child = Command::new(java)
            .args(["-Xmx512M", "-cp"])
            .arg(&jar)
            .args(["net.minecraft.server.MinecraftServer", "nogui"])
            .current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("java starts");
        let (tx, rx) = mpsc::channel();
        let out = child.stdout.take().unwrap();
        let err = child.stderr.take().unwrap();
        for s in [Box::new(out) as Box<dyn Read + Send>, Box::new(err)] {
            let tx = tx.clone();
            std::thread::spawn(move || {
                use std::io::BufRead;
                for line in std::io::BufReader::new(s).lines().map_while(Result::ok) {
                    let _ = tx.send(line);
                }
            });
        }
        drop(tx);
        let o = Original(child, rx);
        let start = Instant::now();
        let mut budget = Budget { left: Duration::from_secs(240), last: start };
        let mut seen: Vec<String> = Vec::new();
        loop {
            match o.1.recv_timeout(Duration::from_millis(200)) {
                Ok(line) if line.contains("Done (") => return Some(Started::Ready(o)),
                Ok(line) => {
                    let taken = line.contains("FAILED TO BIND") || line.contains("already running on that port");
                    seen.push(line);
                    if taken {
                        return Some(Started::PortTaken);
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                // (both output streams closed: the process ended; a bind failure is told above, in the lines that came before)
                Err(_) => {
                    if seen.iter().any(|l| l.contains("BIND") || l.contains("Address already in use")) {
                        return Some(Started::PortTaken);
                    }
                    panic!("the original server ended before it was ready: {seen:?}");
                }
            }
            budget.charge();
            if may_restart && seen.is_empty() && Duration::from_secs(240) - budget.left >= SILENCE {
                let why = diagnose(&mut { o }, &mut seen);
                eprintln!("{why}");
                return Some(Started::Silent);
            }
            if budget.left.is_zero() || start.elapsed() >= Budget::HARD_CAP {
                let mut o = o;
                let why = diagnose(&mut o, &mut seen);
                panic!("the original server did not get ready after {:?} wall time: {why}", start.elapsed());
            }
        }
    }

    #[test]
    fn the_client_reads_the_original_server_and_mc_serve_alike() {
        let dir = tempfile::tempdir().unwrap();
        let Some((_original, port)) = start_original(dir.path()) else { return };
        let mut a = Fields::default();
        let t = Instant::now();
        poll(&format!("127.0.0.1:{port}"), &mut a, TIMEOUT).expect("the original answers");
        a.ping = t.elapsed().as_millis() as i64;
        let orig = answers(port);
        eprintln!("original: {a:?}\n  {orig:?}");

        let (b, got) = with_rust_server(20, |port| {
            let mut f = Fields::default();
            poll(&format!("127.0.0.1:{port}"), &mut f, TIMEOUT).expect("mc_serve answers");
            (f, answers(port))
        });
        eprintln!("mc_serve: {b:?}\n  {got:?}");
        assert!(orig.new.is_some() && orig.in_pieces.is_some() && orig.old.is_some() && orig.no_host.is_none(), "the original: {orig:?}");
        assert_eq!(got, orig, "the three answers, byte for byte");
        assert_eq!((&a.motd, &a.status, &a.version, a.protocol), (&b.motd, &b.status, &b.version, b.protocol));
        assert_eq!(a.motd, MOTD);
        println!("ping live: original answered in {} ms, motd {:?}, status {:?}, version {:?}, protocol {}", a.ping, a.motd, a.status, a.version, a.protocol);    }
}
