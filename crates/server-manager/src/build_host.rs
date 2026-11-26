//! INST-2: the HTTP host of the published builds (plain HTTP/1.1, std only, one thread per connection).
//!
//! Routes (GET and HEAD): `/manifest.json`, `/manifest.sig`, `/files/<sha256>` (Content-Length, single `Range` -> 206 for resume, as
//! `mc_update::suite_update` expects), `/setup.exe` (INST-4's web setup; 404 until one is in the store, and while the current signed manifest does not name exactly that file), `/` (a line of text). Everything else
//! is 404. Nothing outside the store is reachable: a file name is only ever a 64-digit lowercase hex string looked up in the blob folder, the
//! path is never percent-decoded and never joined to a directory. No access key (user decision 2026-10-31). The host runs without any game server.

use crate::builds::{is_blob_name, Store};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const DEFAULT_PORT: u16 = 25580;
const MAX_CONNECTIONS: usize = 64;
const READ_TIMEOUT: Duration = Duration::from_secs(10);
const WRITE_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_HEAD: usize = 8192;
/// The whole request head (line and headers) must arrive within this, however slowly it trickles in: a client sending one byte per 9 seconds kept
/// a slot for hours (update audit 2026-11-11, finding 12; the per-read timeout alone never fires).
const HEAD_DEADLINE: Duration = Duration::from_secs(15);

/// A reader of the stream that fails with `TimedOut` once `deadline` has passed, and never waits longer than [`READ_TIMEOUT`] for one read.
struct DeadlineReader<'a> {
    stream: &'a TcpStream,
    deadline: Instant,
}

impl Read for DeadlineReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "the request head took too long"));
        }
        self.stream.set_read_timeout(Some(left.min(READ_TIMEOUT)))?;
        // (a read that waits out its socket timeout is `WouldBlock` on Unix and `TimedOut` on Windows: both mean the same here)
        self.stream.read(buf).map_err(|e| match e.kind() {
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => std::io::Error::new(std::io::ErrorKind::TimedOut, "the request head took too long"),
            _ => e,
        })
    }
}

/// What the status line shows.
#[derive(Default)]
pub struct Stats {
    pub requests: AtomicU64,
    pub bytes_sent: AtomicU64,
    /// Completed `/files/` answers.
    pub files_served: AtomicU64,
    pub last_client: Mutex<Option<(String, Instant)>>,
}

pub struct Host {
    stop: Arc<AtomicBool>,
    pub stats: Arc<Stats>,
    port: u16,
    join: Option<JoinHandle<()>>,
}

impl Host {
    /// Listens on all interfaces (the other PC reaches it as minecraft.boak.website).
    pub fn start(store: Store, port: u16) -> std::io::Result<Host> {
        Self::start_on(store, SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)))
    }

    pub fn start_on(store: Store, addr: SocketAddr) -> std::io::Result<Host> {
        let listener = TcpListener::bind(addr)?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let stats = Arc::new(Stats::default());
        let (s2, st2) = (stop.clone(), stats.clone());
        let join = std::thread::spawn(move || accept_loop(listener, store, s2, st2));
        Ok(Host { stop, stats, port, join: Some(join) })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stop();
    }
}

fn accept_loop(listener: TcpListener, store: Store, stop: Arc<AtomicBool>, stats: Arc<Stats>) {
    let active = Arc::new(AtomicUsize::new(0));
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, peer)) => {
                let _ = stream.set_nonblocking(false);
                if active.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
                    let _ = (&stream).write_all(b"HTTP/1.1 503 Busy\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    continue;
                }
                active.fetch_add(1, Ordering::Relaxed);
                let (store, stats, stop, active) = (store.clone(), stats.clone(), stop.clone(), active.clone());
                std::thread::spawn(move || {
                    let _ = serve(stream, peer, &store, &stats, &stop);
                    active.fetch_sub(1, Ordering::Relaxed);
                });
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

/// The request line and the `Range` header.
struct Request {
    head_only: bool,
    path: String,
    range: Option<String>,
}

enum Parsed {
    Ok(Request),
    Bad(u16),
}

fn read_request(stream: &TcpStream) -> std::io::Result<Parsed> {
    read_request_within(stream, HEAD_DEADLINE)
}

fn read_request_within(stream: &TcpStream, within: Duration) -> std::io::Result<Parsed> {
    let mut r = BufReader::new(DeadlineReader { stream, deadline: Instant::now() + within }.take(MAX_HEAD as u64));
    let mut line = String::new();
    if r.read_line(&mut line)? == 0 {
        return Ok(Parsed::Bad(400));
    }
    let mut it = line.split_whitespace();
    let (Some(method), Some(target), Some(version)) = (it.next(), it.next(), it.next()) else { return Ok(Parsed::Bad(400)) };
    if !version.starts_with("HTTP/1.") {
        return Ok(Parsed::Bad(400));
    }
    let head_only = method == "HEAD";
    let bad_method = !matches!(method, "GET" | "HEAD");
    // (only the path: a query or fragment is ignored; an absolute-form target is not accepted)
    let path = target.split(['?', '#']).next().unwrap_or("").to_string();
    let mut range = None;
    // (the whole header block is read before any answer, so closing the socket never resets a client that is still sending)
    loop {
        line.clear();
        if r.read_line(&mut line)? == 0 {
            return Ok(Parsed::Bad(400));
        }
        let l = line.trim_end();
        if l.is_empty() {
            break;
        }
        if let Some((k, v)) = l.split_once(':') {
            if k.trim().eq_ignore_ascii_case("range") {
                range = Some(v.trim().to_string());
            }
        }
    }
    if bad_method {
        return Ok(Parsed::Bad(405));
    }
    Ok(Parsed::Ok(Request { head_only, path, range }))
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        206 => "Partial Content",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        416 => "Range Not Satisfiable",
        _ => "Error",
    }
}

fn head(status: u16, length: u64, ctype: &str, extra: &str) -> String {
    format!("HTTP/1.1 {status} {}\r\nContent-Type: {ctype}\r\nContent-Length: {length}\r\nAccept-Ranges: bytes\r\n{extra}Connection: close\r\nServer: mc-rs-builds\r\n\r\n", reason(status))
}

/// A single `bytes=` range of a file of `len` bytes: `Ok(None)` = no usable range (serve everything), `Ok(Some((first, last)))` inclusive,
/// `Err(())` = not satisfiable.
pub fn parse_range(h: &str, len: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some(spec) = h.trim().strip_prefix("bytes=") else { return Ok(None) };
    if spec.contains(',') {
        return Ok(None);
    }
    let Some((a, b)) = spec.trim().split_once('-') else { return Ok(None) };
    let (a, b) = (a.trim(), b.trim());
    let num = |s: &str| -> Option<u64> { (!s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())).then(|| s.parse().ok()).flatten() };
    match (num(a), num(b)) {
        (Some(first), None) if b.is_empty() => {
            if first >= len {
                Err(())
            } else {
                Ok(Some((first, len - 1)))
            }
        }
        (Some(first), Some(last)) if last >= first => {
            if first >= len {
                Err(())
            } else {
                Ok(Some((first, last.min(len - 1))))
            }
        }
        (None, Some(n)) if a.is_empty() => {
            if n == 0 || len == 0 {
                Err(())
            } else {
                Ok(Some((len.saturating_sub(n), len - 1)))
            }
        }
        _ => Ok(None),
    }
}

fn serve(stream: TcpStream, peer: SocketAddr, store: &Store, stats: &Stats, stop: &AtomicBool) -> std::io::Result<()> {
    stream.set_read_timeout(Some(READ_TIMEOUT))?;
    stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
    let parsed = read_request(&stream)?;
    stats.requests.fetch_add(1, Ordering::Relaxed);
    *stats.last_client.lock().unwrap() = Some((peer.ip().to_string(), Instant::now()));
    let mut out = &stream;
    let req = match parsed {
        Parsed::Ok(r) => r,
        Parsed::Bad(s) => return message(&mut out, s, "Bad request.\n", false, stats),
    };
    match req.path.as_str() {
        "/" => {
            let t = match store.current_name() {
                Some(n) => format!("Minecraft 1.6.4 RS builds. Serving {n}.\n"),
                None => "Minecraft 1.6.4 RS builds. Nothing is published yet.\n".to_string(),
            };
            message(&mut out, 200, &t, req.head_only, stats)
        }
        "/manifest.json" | "/manifest.sig" => match store.current_manifest() {
            Some((m, s)) => {
                let (body, ctype) = if req.path == "/manifest.json" { (m, "application/json") } else { (s, "application/octet-stream") };
                out.write_all(head(200, body.len() as u64, ctype, "Cache-Control: no-store\r\n").as_bytes())?;
                if !req.head_only {
                    out.write_all(&body)?;
                    stats.bytes_sent.fetch_add(body.len() as u64, Ordering::Relaxed);
                }
                Ok(())
            }
            None => message(&mut out, 404, "No build is published.\n", req.head_only, stats),
        },
        "/setup.exe" => match store.setup_path() {
            Some(p) => send_file(&mut out, &p, &req, "application/octet-stream", stats, stop),
            None => message(&mut out, 404, "No setup is published yet.\n", req.head_only, stats),
        },
        "/mc-agent" => match agent_path(store) {
            Some(p) => send_file(&mut out, &p, &req, "application/octet-stream", stats, stop),
            None => message(&mut out, 404, "No Linux agent is published yet.\n", req.head_only, stats),
        },
        p => match p.strip_prefix("/files/") {
            Some(sha) if is_blob_name(sha) => match store.blob_path(sha) {
                Some(path) => send_file(&mut out, &path, &req, "application/octet-stream", stats, stop),
                None => message(&mut out, 404, "No such file.\n", req.head_only, stats),
            },
            _ => message(&mut out, 404, "Not found.\n", req.head_only, stats),
        },
    }
}

/// The suite path of the one-file Linux agent installer (RM-4: `package_personal.py` packs it as `MC-RS/linux/mc-agent`).
pub const AGENT_SUITE_PATH: &str = "linux/mc-agent";

/// The blob of the current signed manifest's `linux/mc-agent` entry (RM-4): what `curl http://<host>/mc-agent` fetches onto a VPS. Like the
/// blobs it is content-addressed and was checked against the signed manifest when the version was published; `None` while nothing is published
/// or the build has no such file (a build from before the agent).
fn agent_path(store: &Store) -> Option<std::path::PathBuf> {
    let (m, _) = store.current_manifest()?;
    let manifest: mc_update::suite::SuiteManifest = serde_json::from_slice(&m).ok()?;
    let entry = manifest.files.iter().find(|f| f.path == AGENT_SUITE_PATH)?;
    store.blob_path(&entry.sha256)
}

fn message(out: &mut &TcpStream, status: u16, text: &str, head_only: bool, stats: &Stats) -> std::io::Result<()> {
    out.write_all(head(status, text.len() as u64, "text/plain; charset=utf-8", "").as_bytes())?;
    if !head_only {
        out.write_all(text.as_bytes())?;
        stats.bytes_sent.fetch_add(text.len() as u64, Ordering::Relaxed);
    }
    Ok(())
}

fn send_file(out: &mut &TcpStream, path: &Path, req: &Request, ctype: &str, stats: &Stats, stop: &AtomicBool) -> std::io::Result<()> {
    let mut f = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(_) => return message(out, 404, "No such file.\n", req.head_only, stats),
    };
    let len = f.metadata()?.len();
    let (status, first, last) = match req.range.as_deref().map(|h| parse_range(h, len)) {
        Some(Err(())) => {
            out.write_all(head(416, 0, ctype, &format!("Content-Range: bytes */{len}\r\n")).as_bytes())?;
            return Ok(());
        }
        Some(Ok(Some((a, b)))) => (206, a, b),
        _ => (200, 0, len.saturating_sub(1)),
    };
    let n = if len == 0 { 0 } else { last - first + 1 };
    let extra = if status == 206 { format!("Content-Range: bytes {first}-{last}/{len}\r\n") } else { String::new() };
    out.write_all(head(status, n, ctype, &extra).as_bytes())?;
    if req.head_only {
        return Ok(());
    }
    f.seek(SeekFrom::Start(first))?;
    let mut left = n;
    let mut buf = vec![0u8; 1 << 16];
    while left > 0 {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        let want = buf.len().min(left as usize);
        let got = f.read(&mut buf[..want])?;
        if got == 0 {
            // (the file shrank under us: the client sees a short body and retries)
            return Ok(());
        }
        out.write_all(&buf[..got])?;
        stats.bytes_sent.fetch_add(got as u64, Ordering::Relaxed);
        left -= got as u64;
    }
    if req.path.starts_with("/files/") {
        stats.files_served.fetch_add(1, Ordering::Relaxed);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builds::Store;
    use mc_update::ed25519;
    use mc_update::sha::{hex, sha256};
    use mc_update::suite::testing::{manifest_for, write_host_dir};
    use mc_update::suite_update;
    use std::sync::atomic::AtomicBool;
    use std::net::Shutdown;

    const SEED: [u8; 32] = [41; 32];

    fn key() -> [u8; 32] {
        ed25519::public_key(&SEED)
    }

    /// Publishes a suite of `files` as `version` into the store under `app`.
    fn publish(tmp: &Path, app: &Path, version: &str, created: &str, files: &[(&str, &[u8])]) -> Store {
        let mut m = manifest_for(version, files);
        m.created = created.into();
        let src = tmp.join(format!("src-{version}"));
        write_host_dir(&src, &SEED, &m, files);
        let store = Store::new(app);
        store.publish(&src, Some(&key()), &mut |_, _| {}).unwrap();
        store
    }

    fn start(store: Store) -> Host {
        Host::start_on(store, "127.0.0.1:0".parse().unwrap()).unwrap()
    }

    /// One raw request; returns (status, headers lower-cased, body).
    fn raw(port: u16, request: &str) -> (u16, String, Vec<u8>) {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        s.write_all(request.as_bytes()).unwrap();
        let mut all = Vec::new();
        let _ = s.read_to_end(&mut all);
        let at = all.windows(4).position(|w| w == b"\r\n\r\n").expect("a header block");
        let h = String::from_utf8_lossy(&all[..at]).to_ascii_lowercase();
        let status = h.split_whitespace().nth(1).unwrap().parse().unwrap();
        (status, h, all[at + 4..].to_vec())
    }

    fn get(port: u16, path: &str, extra: &str) -> (u16, String, Vec<u8>) {
        raw(port, &format!("GET {path} HTTP/1.1\r\nHost: x\r\n{extra}\r\n"))
    }

    #[test]
    fn serves_the_manifest_the_signature_and_blobs_with_length() {
        let t = tempfile::tempdir().unwrap();
        let data: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let store = publish(t.path(), &t.path().join("app"), "1.0", "2026-10-31T10:00:00Z", &[("a.bin", &data), ("b.txt", b"hello")]);
        let h = start(store.clone());
        let p = h.port();
        let (st, hd, body) = get(p, "/manifest.json", "");
        assert_eq!(st, 200);
        assert!(hd.contains(&format!("content-length: {}", body.len())));
        let (st2, _, sig) = get(p, "/manifest.sig", "");
        assert_eq!((st2, sig.len()), (200, 64));
        assert!(mc_update::suite::verify(&body, &sig, Some(&key())).is_ok());
        let sha = hex(&sha256(&data));
        let (st, hd, blob) = get(p, &format!("/files/{sha}"), "");
        assert_eq!(st, 200);
        assert!(hd.contains(&format!("content-length: {}", data.len())) && hd.contains("accept-ranges: bytes"));
        assert_eq!(blob, data);
        // HEAD: the same headers, no body
        let (st, hd, body) = raw(p, &format!("HEAD /files/{sha} HTTP/1.1\r\n\r\n"));
        assert_eq!((st, body.len()), (200, 0));
        assert!(hd.contains(&format!("content-length: {}", data.len())));
        assert_eq!(get(p, "/", "").0, 200);
        assert_eq!(get(p, "/manifest.json?x=1", "").0, 200, "a query is ignored");
        assert!(h.stats.requests.load(Ordering::Relaxed) >= 6);
        assert_eq!(h.stats.last_client.lock().unwrap().as_ref().unwrap().0, "127.0.0.1");
        assert!(h.stats.files_served.load(Ordering::Relaxed) >= 1);
    }

    #[test]
    fn range_requests_answer_206_for_resume_and_416_past_the_end() {
        let t = tempfile::tempdir().unwrap();
        let data: Vec<u8> = (0..1000u32).map(|i| (i % 7) as u8).collect();
        let store = publish(t.path(), &t.path().join("app"), "1.0", "2026-10-31T10:00:00Z", &[("a.bin", &data)]);
        let h = start(store);
        let sha = hex(&sha256(&data));
        let path = format!("/files/{sha}");
        let (st, hd, body) = get(h.port(), &path, "Range: bytes=600-\r\n");
        assert_eq!(st, 206);
        assert!(hd.contains("content-range: bytes 600-999/1000") && hd.contains("content-length: 400"));
        assert_eq!(body, &data[600..]);
        let (st, hd, body) = get(h.port(), &path, "range: bytes=10-19\r\n");
        assert_eq!((st, body.as_slice()), (206, &data[10..20]));
        assert!(hd.contains("content-range: bytes 10-19/1000"));
        let (st, _, body) = get(h.port(), &path, "Range: bytes=-5\r\n");
        assert_eq!((st, body.as_slice()), (206, &data[995..]));
        let (st, _, body) = get(h.port(), &path, "Range: bytes=990-5000\r\n");
        assert_eq!((st, body.as_slice()), (206, &data[990..]), "an end past the file is cut");
        let (st, hd, body) = get(h.port(), &path, "Range: bytes=1000-\r\n");
        assert_eq!((st, body.len()), (416, 0));
        assert!(hd.contains("content-range: bytes */1000"));
        // unusable ranges are ignored: the whole file
        for r in ["bytes=0-1,5-6", "items=1-2", "bytes=x-", "bytes=9-3"] {
            let (st, _, body) = get(h.port(), &path, &format!("Range: {r}\r\n"));
            assert_eq!((st, body.len()), (200, 1000), "{r}");
        }
        assert_eq!(parse_range("bytes=0-", 0), Err(()));
    }

    #[test]
    fn nothing_outside_the_store_is_reachable() {
        let t = tempfile::tempdir().unwrap();
        let app = t.path().join("app");
        let store = publish(t.path(), &app, "1.0", "2026-10-31T10:00:00Z", &[("a.bin", b"data")]);
        // secrets next to and above the store
        std::fs::write(app.join("secret.txt"), "TOP SECRET").unwrap();
        std::fs::write(app.join("published").join("current.txt.bak"), "x").unwrap();
        std::fs::write(t.path().join("outside.txt"), "OUTSIDE").unwrap();
        let h = start(store);
        let p = h.port();
        let sha = hex(&sha256(b"data"));
        let upper = sha.to_ascii_uppercase();
        for bad in [
            "/files/../secret.txt".to_string(),
            "/files/..%2fsecret.txt".to_string(),
            "/files/%2e%2e/secret.txt".to_string(),
            format!("/files/{sha}/../../secret.txt"),
            format!("/files/../blobs/{sha}"),
            "/files/".to_string(),
            "/files".to_string(),
            format!("/files/{upper}"),
            format!("/files/{sha}x"),
            format!("/files//{sha}"),
            "/files/..\\..\\secret.txt".to_string(),
            "/published/current.txt".to_string(),
            "/secret.txt".to_string(),
            "/../secret.txt".to_string(),
            "//secret.txt".to_string(),
            "/versions/1.0-abcd1234/manifest.json".to_string(),
            "/manifest.json/".to_string(),
            "/setup.exe/../secret.txt".to_string(),
            "http://127.0.0.1/../secret.txt".to_string(),
            "/C:/Windows/win.ini".to_string(),
            format!("/files/{}", "0".repeat(64)),
        ] {
            let (st, _, body) = get(p, &bad, "");
            assert_eq!(st, 404, "{bad}");
            let t = String::from_utf8_lossy(&body);
            assert!(!t.contains("SECRET") && !t.contains("OUTSIDE"), "{bad}");
        }
        // a raw (unescaped) traversal and a null byte in the request line
        assert_eq!(raw(p, "GET /files/../../outside.txt HTTP/1.1\r\n\r\n").0, 404);
        assert_eq!(raw(p, "GET /files/%00 HTTP/1.1\r\n\r\n").0, 404);
        // wrong methods and garbage
        assert_eq!(raw(p, "POST /manifest.json HTTP/1.1\r\nContent-Length: 0\r\n\r\n").0, 405);
        assert_eq!(raw(p, "DELETE /files/x HTTP/1.1\r\n\r\n").0, 405);
        assert_eq!(raw(p, "garbage\r\n\r\n").0, 400);
        assert_eq!(raw(p, "GET /manifest.json SPDY/3\r\n\r\n").0, 400);
        // the host still answers after all that
        assert_eq!(get(p, &format!("/files/{sha}"), "").0, 200);
    }

    #[test]
    fn setup_exe_is_a_placeholder_until_one_is_in_the_store_and_nothing_published_is_404() {
        let t = tempfile::tempdir().unwrap();
        let app = t.path().join("app");
        let empty = Store::new(&app);
        let h = start(empty.clone());
        assert_eq!(get(h.port(), "/manifest.json", "").0, 404, "nothing published");
        assert_eq!(get(h.port(), "/manifest.sig", "").0, 404);
        assert_eq!(get(h.port(), "/setup.exe", "").0, 404, "no setup yet");
        assert_eq!(get(h.port(), "/", "").0, 200);
        // a setup.exe dropped in the store without a published manifest naming it is not served
        std::fs::create_dir_all(empty.root()).unwrap();
        std::fs::write(empty.root().join("setup.exe"), b"MZsetup").unwrap();
        assert_eq!(get(h.port(), "/setup.exe", "").0, 404, "unsigned, unnamed: never served");
        // published with a manifest that names it: served
        let mut m = manifest_for("1.0", &[("a", b"one")]);
        m.created = "2026-10-31T10:00:00Z".into();
        m.setup_sha256 = hex(&sha256(b"MZsetup"));
        let src = t.path().join("src-setup");
        write_host_dir(&src, &SEED, &m, &[("a", b"one")]);
        std::fs::write(src.join("setup.exe"), b"MZsetup").unwrap();
        empty.publish(&src, Some(&key()), &mut |_, _| {}).unwrap();
        let (st, _, body) = get(h.port(), "/setup.exe", "");
        assert_eq!((st, body.as_slice()), (200, &b"MZsetup"[..]));
        // swapped afterwards in the store: not served any more
        std::fs::write(empty.root().join("setup.exe"), b"MZevil").unwrap();
        assert_eq!(get(h.port(), "/setup.exe", "").0, 404);
        std::fs::write(empty.root().join("setup.exe"), b"MZsetup").unwrap();
        assert_eq!(get(h.port(), "/setup.exe", "Range: bytes=2-\r\n").2, b"setup");
    }

    #[test]
    fn mc_agent_is_the_one_file_of_the_current_manifest_and_404_without_one() {
        let t = tempfile::tempdir().unwrap();
        let app = t.path().join("app");
        let h = start(Store::new(&app));
        assert_eq!(get(h.port(), "/mc-agent", "").0, 404, "nothing published");
        // a build without the agent (from before RM-4): 404, the other routes unaffected
        publish(t.path(), &app, "1.0", "2026-10-31T10:00:00Z", &[("a", b"one")]);
        assert_eq!(get(h.port(), "/mc-agent", "").0, 404, "the manifest names no linux/mc-agent");
        assert_eq!(get(h.port(), "/manifest.json", "").0, 200);
        // a build with it: the blob of that entry, with Content-Length and resume like /files/
        let agent: Vec<u8> = b"\x7fELF the one file, then a bundle".to_vec();
        publish(t.path(), &app, "1.1", "2026-11-01T10:00:00Z", &[("a", b"one"), ("linux/mc-agent", &agent)]);
        let (st, hd, body) = get(h.port(), "/mc-agent", "");
        assert_eq!((st, body.as_slice()), (200, agent.as_slice()));
        assert!(hd.contains(&format!("content-length: {}", agent.len())), "{hd}");
        let (st, _, rest) = get(h.port(), "/mc-agent", "Range: bytes=5-\r\n");
        assert_eq!((st, rest.as_slice()), (206, &agent[5..]));
        let (st, hd, none) = raw(h.port(), "HEAD /mc-agent HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(st == 200 && none.is_empty() && hd.contains("content-length"), "HEAD answers without a body");
        // path tricks do not reach it or anything else
        for p in ["/mc-agent/", "/mc-agent/../secret", "/linux/mc-agent", "/MC-AGENT", "/files/linux/mc-agent"] {
            assert_eq!(get(h.port(), p, "").0, 404, "{p}");
        }
    }

    #[test]
    fn a_new_publish_is_served_without_restarting_and_stop_frees_the_port() {
        let t = tempfile::tempdir().unwrap();
        let app = t.path().join("app");
        let store = publish(t.path(), &app, "1.0", "2026-10-31T10:00:00Z", &[("a", b"one")]);
        let mut h = start(store.clone());
        let p = h.port();
        let ver = |port: u16| -> String {
            let v = suite_update::fetch_manifest(&format!("http://127.0.0.1:{port}"), Some(&key())).unwrap();
            v.manifest.version
        };
        assert_eq!(ver(p), "1.0");
        publish(t.path(), &app, "1.1", "2026-10-31T11:00:00Z", &[("a", b"two")]);
        assert_eq!(ver(p), "1.1");
        store.set_current("1.0-abcd1234").unwrap();
        assert_eq!(ver(p), "1.0", "a rollback is served at once");
        h.stop();
        assert!(TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], p)), Duration::from_millis(500)).is_err(), "stopped: nobody listens");
        // the port can be taken again, and a port in use is an error, not a panic
        let h2 = Host::start_on(store.clone(), SocketAddr::from(([127, 0, 0, 1], p))).unwrap();
        assert!(Host::start_on(store, SocketAddr::from(([127, 0, 0, 1], p))).is_err());
        drop(h2);
    }

    type Log = Mutex<Vec<(String, Option<String>)>>;

    /// A test proxy in front of the host. It records every request (path, Range) before it forwards the request, so the log is complete
    /// by the time the client has read any answer. With `cut` = (path, n) the first unranged answer for that path is closed after exactly
    /// `n` body bytes: a cut at a byte offset, not at a time.
    struct Proxy {
        port: u16,
        log: Arc<Log>,
        stop: Arc<AtomicBool>,
        join: Option<JoinHandle<()>>,
    }

    impl Proxy {
        fn start(upstream: u16, cut: Option<(String, u64)>) -> Proxy {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let port = listener.local_addr().unwrap().port();
            let log: Arc<Log> = Arc::new(Mutex::new(Vec::new()));
            let cut = Arc::new(Mutex::new(cut));
            let stop = Arc::new(AtomicBool::new(false));
            let (log2, stop2) = (log.clone(), stop.clone());
            let join = std::thread::spawn(move || {
                while !stop2.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((client, _)) => {
                            let (log, cut) = (log2.clone(), cut.clone());
                            std::thread::spawn(move || {
                                let _ = relay(client, upstream, &log, &cut);
                            });
                        }
                        Err(_) => std::thread::sleep(Duration::from_millis(5)),
                    }
                }
            });
            Proxy { port, log, stop, join: Some(join) }
        }

        fn requests(&self) -> Vec<(String, Option<String>)> {
            self.log.lock().unwrap().clone()
        }

        fn clear(&self) {
            self.log.lock().unwrap().clear();
        }
    }

    impl Drop for Proxy {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(j) = self.join.take() {
                let _ = j.join();
            }
        }
    }

    fn relay(mut client: TcpStream, upstream: u16, log: &Log, cut: &Mutex<Option<(String, u64)>>) -> std::io::Result<()> {
        client.set_nonblocking(false)?;
        client.set_read_timeout(Some(Duration::from_secs(10)))?;
        // the request head, byte by byte up to the blank line (a GET has no body)
        let mut head = Vec::new();
        let mut b = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            if head.len() > 8192 || client.read(&mut b)? == 0 {
                return Ok(());
            }
            head.push(b[0]);
        }
        let text = String::from_utf8_lossy(&head).to_string();
        let path = text.split_whitespace().nth(1).unwrap_or("").to_string();
        let range = text.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim().eq_ignore_ascii_case("range").then(|| v.trim().to_string())
        });
        let mut cut_at = None;
        if range.is_none() {
            let mut c = cut.lock().unwrap();
            if c.as_ref().is_some_and(|(p, _)| *p == path) {
                cut_at = c.take().map(|(_, at)| at);
            }
        }
        log.lock().unwrap().push((path, range));
        let mut up = TcpStream::connect(("127.0.0.1", upstream))?;
        up.set_read_timeout(Some(Duration::from_secs(10)))?;
        up.write_all(&head)?;
        let mut resp = Vec::new();
        let mut in_body = false;
        let mut body_sent = 0u64;
        let mut buf = vec![0u8; 1 << 16];
        loop {
            let n = match up.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            let body: Vec<u8> = if in_body {
                buf[..n].to_vec()
            } else {
                resp.extend_from_slice(&buf[..n]);
                match resp.windows(4).position(|w| w == b"\r\n\r\n") {
                    Some(p) => {
                        in_body = true;
                        client.write_all(&resp[..p + 4])?;
                        resp[p + 4..].to_vec()
                    }
                    None => continue,
                }
            };
            match cut_at {
                Some(at) if body_sent + body.len() as u64 >= at => {
                    client.write_all(&body[..(at - body_sent) as usize])?;
                    let _ = client.shutdown(Shutdown::Both);
                    let _ = up.shutdown(Shutdown::Both);
                    return Ok(());
                }
                _ => {
                    client.write_all(&body)?;
                    body_sent += body.len() as u64;
                }
            }
        }
        Ok(())
    }

    #[test]
    fn an_inst_1_client_updates_from_the_host_end_to_end_and_resumes_after_a_cut_connection() {
        let t = tempfile::tempdir().unwrap();
        let app = t.path().join("app");
        let big: Vec<u8> = (0..300_000u32).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
        let v1: Vec<(&str, &[u8])> = vec![("mc-client.exe", b"client v1"), ("keep.dat", &big), ("old/gone.txt", b"gone")];
        let v2: Vec<(&str, &[u8])> = vec![("mc-client.exe", b"client v2 NEW"), ("keep.dat", &big), ("docs/new.txt", b"new file")];
        let store = publish(t.path(), &app, "1.0", "2026-10-31T10:00:00Z", &v1);
        let h = start(store.clone());
        // the first answer for the big blob is closed after 100000 body bytes
        let big_path = format!("/files/{}", hex(&sha256(&big)));
        let px = Proxy::start(h.port(), Some((big_path.clone(), 100_000)));
        let base = format!("http://127.0.0.1:{}", px.port);
        let key = key();
        // first install: everything from the host
        let inst = t.path().join("install");
        std::fs::create_dir_all(inst.join("data")).unwrap();
        std::fs::write(inst.join("data/options.txt"), "PRECIOUS").unwrap();
        let verified = suite_update::fetch_manifest(&base, Some(&key)).unwrap();
        let cancel = AtomicBool::new(false);
        let r = suite_update::update(&inst, &base, &verified, Some(&key), &[], &cancel, &mut |_| {}).unwrap();
        assert_eq!(r.bytes_downloaded, (9 + big.len() + 4) as u64);
        assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"client v1");
        // the cut answer, then one resume with a Range from the byte the connection was cut at
        let big_reqs: Vec<Option<String>> = px.requests().into_iter().filter(|(p, _)| *p == big_path).map(|(_, r)| r).collect();
        assert_eq!(big_reqs, vec![None, Some("bytes=100000-".to_string())], "cut after 100000 bytes, resumed from there");
        mc_update::suite::write_installed(&inst, &verified).unwrap();
        // a new build is published; the client fetches only what changed and drops the file the build no longer has
        publish(t.path(), &app, "1.1", "2026-10-31T11:00:00Z", &v2);
        let v = suite_update::fetch_manifest(&base, Some(&key)).unwrap();
        assert_eq!(v.manifest.version, "1.1");
        let plan = suite_update::plan(&inst, &v.manifest, Some(&key));
        assert_eq!((plan.changed.len(), plan.unchanged, plan.remove.len()), (2, 1, 1));
        px.clear();
        suite_update::update(&inst, &base, &v, Some(&key), &[], &cancel, &mut |_| {}).unwrap();
        let blob_reqs: Vec<String> = px.requests().into_iter().map(|(p, _)| p).filter(|p| p.starts_with("/files/")).collect();
        assert_eq!(blob_reqs.len(), 2, "the big unchanged blob was not sent again: {blob_reqs:?}");
        assert!(!blob_reqs.contains(&big_path), "the big unchanged blob was not sent again");
        assert_eq!(std::fs::read(inst.join("mc-client.exe")).unwrap(), b"client v2 NEW");
        assert_eq!(std::fs::read(inst.join("docs/new.txt")).unwrap(), b"new file");
        assert!(!inst.join("old/gone.txt").exists());
        assert_eq!(std::fs::read(inst.join("data/options.txt")).unwrap(), b"PRECIOUS");
        // resume: a client that already has the first 100000 bytes of a blob in staging gets only the rest (Range, 206)
        let sha = hex(&sha256(&big));
        let (st, hd, rest) = get(h.port(), &format!("/files/{sha}"), "Range: bytes=100000-\r\n");
        assert_eq!(st, 206);
        assert!(hd.contains(&format!("content-length: {}", big.len() - 100_000)));
        assert_eq!(rest, &big[100_000..]);
        let inst2 = t.path().join("install2");
        let staging = inst2.join(mc_update::suite::STAGING_DIR).join("blobs");
        std::fs::create_dir_all(&staging).unwrap();
        std::fs::write(staging.join(format!("{sha}.part")), &big[..100_000]).unwrap();
        let r = suite_update::update(&inst2, &base, &v, Some(&key), &[], &cancel, &mut |_| {}).unwrap();
        assert_eq!(std::fs::read(inst2.join("keep.dat")).unwrap(), big);
        assert_eq!(r.bytes_downloaded, (13 + 8 + big.len() - 100_000) as u64, "the first 100000 bytes were not downloaded again");
    }

    #[test]
    fn a_request_head_that_trickles_in_is_cut_off_at_the_deadline() {
        use std::io::Write;
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let slow = std::thread::spawn(move || {
            let mut c = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            // one byte every 100 ms: each read arrives well inside the per-read timeout, so only the total deadline can stop it
            for b in b"GET /manifest.json HTTP/1.1\r\nX-Slow: ".iter().cycle().take(200) {
                if c.write_all(&[*b]).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        let (s, _) = l.accept().unwrap();
        let t = Instant::now();
        let r = read_request_within(&s, Duration::from_millis(600));
        let took = t.elapsed();
        assert!(matches!(&r, Err(e) if e.kind() == std::io::ErrorKind::TimedOut), "cut off, not served");
        assert!(took < Duration::from_secs(3), "{took:?}");
        drop(s);
        let _ = slow.join();
        // a normal request is read as before
        let l2 = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let p2 = l2.local_addr().unwrap().port();
        let mut c = std::net::TcpStream::connect(("127.0.0.1", p2)).unwrap();
        c.write_all(b"GET /setup.exe HTTP/1.1\r\nRange: bytes=2-\r\n\r\n").unwrap();
        let (s2, _) = l2.accept().unwrap();
        assert!(matches!(read_request(&s2), Ok(Parsed::Ok(r)) if r.path == "/setup.exe" && r.range.as_deref() == Some("bytes=2-")));
    }
}
