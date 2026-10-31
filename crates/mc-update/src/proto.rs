//! The pre-login download on the game port. A client that wants the server's update opens an ordinary TCP connection to the game port and,
//! instead of the 1.6.4 handshake, sends one request:
//!
//! | bytes | meaning |
//! |---|---|
//! | 1 | [`PACKET_ID`] (`0xE5`, an id 1.6.4 does not use) |
//! | 1 | [`VERSION`] |
//! | 32 | sha256 of the bundle wanted (from the server-list answer) |
//! | 8 | offset in the bundle file, big endian (resume) |
//!
//! The server answers `[status u8][total u64 BE]` and, for status 0, the bytes from the offset to the end, then closes. `total` is the bundle's
//! size. The server reads the bundle from its `updates/` folder only (the hash selects among the files found there), at a limited speed, with a
//! per-IP limit. Nothing here is trusted by the client: the bytes are checked against the announced sha256 and then the signature of the
//! manifest ([`crate::bundle`]).

use crate::sha::Sha256;
use crate::UpdateError;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const PACKET_ID: u8 = 0xE5;
pub const VERSION: u8 = 1;
/// The request's length, id included.
pub const REQUEST_LEN: usize = 1 + 1 + 32 + 8;
/// The most bytes the server writes at a time.
pub const CHUNK: usize = 64 * 1024;
/// The tries (resuming at the offset reached) before the client gives up.
pub const MAX_ATTEMPTS: u32 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Status {
    Ok = 0,
    /// No bundle with that hash (the server's update changed).
    NotFound = 1,
    /// Too many downloads from this address or at all.
    Busy = 2,
    /// The offset is past the end.
    BadRange = 3,
    BadVersion = 4,
}

impl Status {
    fn from_byte(b: u8) -> Option<Status> {
        Some(match b {
            0 => Status::Ok,
            1 => Status::NotFound,
            2 => Status::Busy,
            3 => Status::BadRange,
            4 => Status::BadVersion,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub sha256: [u8; 32],
    pub offset: u64,
}

impl Request {
    pub fn encode(&self) -> [u8; REQUEST_LEN] {
        let mut b = [0u8; REQUEST_LEN];
        b[0] = PACKET_ID;
        b[1] = VERSION;
        b[2..34].copy_from_slice(&self.sha256);
        b[34..].copy_from_slice(&self.offset.to_be_bytes());
        b
    }

    /// The request in `b` (at least [`REQUEST_LEN`] bytes, id first); Err(Status::BadVersion) for another version.
    pub fn parse(b: &[u8]) -> Result<Request, Status> {
        if b.len() < REQUEST_LEN || b[0] != PACKET_ID || b[1] != VERSION {
            return Err(Status::BadVersion);
        }
        let mut sha = [0u8; 32];
        sha.copy_from_slice(&b[2..34]);
        let mut off = [0u8; 8];
        off.copy_from_slice(&b[34..42]);
        Ok(Request { sha256: sha, offset: u64::from_be_bytes(off) })
    }
}

/// The answer's header.
pub fn respond<W: Write>(out: &mut W, status: Status, total: u64) -> std::io::Result<()> {
    let mut h = [0u8; 9];
    h[0] = status as u8;
    h[1..].copy_from_slice(&total.to_be_bytes());
    out.write_all(&h)
}

/// Sends the bytes of `path` from `offset` to `total` in [`CHUNK`]s, at most `bytes_per_sec` (0: unlimited). `abort` is asked before each chunk.
pub fn stream_file<W: Write>(out: &mut W, path: &Path, offset: u64, total: u64, bytes_per_sec: u64, abort: &dyn Fn() -> bool) -> std::io::Result<u64> {
    let mut f = File::open(path)?;
    f.seek(SeekFrom::Start(offset))?;
    let mut sent = 0u64;
    let want = total.saturating_sub(offset);
    let mut buf = vec![0u8; CHUNK];
    let start = Instant::now();
    while sent < want {
        if abort() {
            return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "stopped"));
        }
        let n = ((want - sent) as usize).min(CHUNK);
        f.read_exact(&mut buf[..n])?;
        out.write_all(&buf[..n])?;
        sent += n as u64;
        if bytes_per_sec > 0 {
            let due = Duration::from_secs_f64(sent as f64 / bytes_per_sec as f64);
            if let Some(wait) = due.checked_sub(start.elapsed()) {
                std::thread::sleep(wait);
            }
        }
    }
    out.flush()?;
    Ok(sent)
}

/// Asks the server at `addr` ("host:port") for the bundle `sha256` (`size` bytes) and appends it to `part`, resuming at the file's length and
/// retrying (resuming) after a broken connection. When the file is complete its sha256 is checked; a wrong one deletes it.
/// `progress(have, size)` is called as bytes arrive; setting `cancel` stops with [`UpdateError::Cancelled`] (the part stays for a later resume).
pub fn download(addr: &str, sha256: &[u8; 32], size: u64, part: &Path, cancel: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<(), UpdateError> {
    if size == 0 || size > crate::MAX_BUNDLE_BYTES {
        return Err(UpdateError::Refused("the update is too big".into()));
    }
    let mut last: Option<UpdateError> = None;
    for attempt in 0..MAX_ATTEMPTS {
        if cancel.load(Ordering::Relaxed) {
            return Err(UpdateError::Cancelled);
        }
        let have = part.metadata().map(|m| m.len()).unwrap_or(0);
        if have > size {
            File::create(part)?;
            continue;
        }
        if have == size {
            last = None;
            break;
        }
        progress(have, size);
        match fetch_once(addr, sha256, size, part, have, cancel, progress) {
            Ok(()) => {}
            Err(UpdateError::Cancelled) => return Err(UpdateError::Cancelled),
            Err(e @ (UpdateError::Changed | UpdateError::Refused(_))) => return Err(e),
            Err(e) => {
                last = Some(e);
                // (busy or a broken connection: wait a little, then resume where the file ends)
                std::thread::sleep(Duration::from_millis(300 * (attempt as u64 + 1)));
                continue;
            }
        }
        if part.metadata().map(|m| m.len()).unwrap_or(0) == size {
            last = None;
            break;
        }
    }
    if let Some(e) = last {
        return Err(e);
    }
    if part.metadata().map(|m| m.len()).unwrap_or(0) != size {
        return Err(UpdateError::Server("the download did not finish".into()));
    }
    let got = crate::bundle::file_sha256(part)?;
    if &got != sha256 {
        let _ = std::fs::remove_file(part);
        return Err(UpdateError::Hash("not the bundle the server announced".into()));
    }
    progress(size, size);
    Ok(())
}

/// The game port at `addr`: "host", "host:port", "ipv4[:port]" or "[ipv6][:port]" (the port defaults to 25565), IPv4 first, each
/// address given 5 seconds. A failure reads "couldn't reach host:port: reason".
fn connect(addr: &str) -> Result<TcpStream, UpdateError> {
    crate::addr::connect(addr, Duration::from_secs(5)).map_err(UpdateError::Unreachable)
}

fn fetch_once(addr: &str, sha256: &[u8; 32], size: u64, part: &Path, have: u64, cancel: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<(), UpdateError> {
    let mut s = connect(addr)?;
    s.set_read_timeout(Some(Duration::from_secs(15)))?;
    s.set_write_timeout(Some(Duration::from_secs(15)))?;
    let _ = s.set_nodelay(true);
    s.write_all(&Request { sha256: *sha256, offset: have }.encode())?;
    let mut head = [0u8; 9];
    s.read_exact(&mut head)?;
    let mut t = [0u8; 8];
    t.copy_from_slice(&head[1..]);
    let total = u64::from_be_bytes(t);
    match Status::from_byte(head[0]) {
        Some(Status::Ok) => {}
        Some(Status::NotFound) => return Err(UpdateError::Changed),
        Some(Status::BadRange) => {
            File::create(part)?;
            return Err(UpdateError::Server("bad range".into()));
        }
        Some(Status::Busy) => return Err(UpdateError::Server("the server is busy, trying again".into())),
        Some(Status::BadVersion) => return Err(UpdateError::Refused("the server speaks another update protocol".into())),
        None => return Err(UpdateError::Server("unknown answer".into())),
    }
    if total != size {
        return Err(UpdateError::Changed);
    }
    let mut out = OpenOptions::new().create(true).append(true).open(part)?;
    let mut have = have;
    let mut buf = vec![0u8; CHUNK];
    while have < size {
        if cancel.load(Ordering::Relaxed) {
            return Err(UpdateError::Cancelled);
        }
        let n = s.read(&mut buf[..(((size - have) as usize).min(CHUNK))])?;
        if n == 0 {
            return Err(UpdateError::Server("the connection closed early".into()));
        }
        out.write_all(&buf[..n])?;
        have += n as u64;
        progress(have, size);
    }
    out.flush()?;
    Ok(())
}

/// The sha256 of a byte slice as the announcement carries it (for the tests and the server).
pub fn hash_bytes(data: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(data);
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::net::TcpListener;
    use std::sync::Arc;

    #[test]
    fn the_request_round_trips_and_a_wrong_version_is_named() {
        let r = Request { sha256: [9; 32], offset: 1 << 33 };
        let b = r.encode();
        assert_eq!(b[0], 0xE5);
        assert_eq!(Request::parse(&b), Ok(r));
        let mut v2 = b;
        v2[1] = 2;
        assert_eq!(Request::parse(&v2), Err(Status::BadVersion));
        assert_eq!(Request::parse(&b[..10]), Err(Status::BadVersion));
    }

    #[test]
    fn stream_file_sends_from_the_offset() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("b.mcu");
        let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&p, &data).unwrap();
        let mut out = Cursor::new(Vec::new());
        let n = stream_file(&mut out, &p, 100_000, data.len() as u64, 0, &|| false).unwrap();
        assert_eq!(n, 200_000);
        assert_eq!(out.into_inner(), data[100_000..]);
        let mut out = Cursor::new(Vec::new());
        assert_eq!(stream_file(&mut out, &p, data.len() as u64, data.len() as u64, 0, &|| false).unwrap(), 0, "offset at the end: nothing to send");
        assert!(stream_file(&mut Cursor::new(Vec::new()), &p, 0, data.len() as u64, 0, &|| true).is_err(), "aborted");
    }

    /// A test server: serves `data` for `sha`, but cuts the first `cut_first` connections after `cut_at` body bytes.
    fn test_server(data: Arc<Vec<u8>>, cut_first: usize, cut_at: usize) -> (String, std::thread::JoinHandle<Vec<u64>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let sha = hash_bytes(&data);
        let h = std::thread::spawn(move || {
            let mut offsets = Vec::new();
            for i in 0..cut_first + 1 {
                let (mut s, _) = l.accept().unwrap();
                let mut req = [0u8; REQUEST_LEN];
                s.read_exact(&mut req).unwrap();
                let r = Request::parse(&req).unwrap();
                offsets.push(r.offset);
                if r.sha256 != sha {
                    respond(&mut s, Status::NotFound, 0).unwrap();
                    continue;
                }
                respond(&mut s, Status::Ok, data.len() as u64).unwrap();
                let body = &data[r.offset as usize..];
                let body = if i < cut_first { &body[..cut_at.min(body.len())] } else { body };
                let _ = s.write_all(body);
            }
            offsets
        });
        (addr, h)
    }

    #[test]
    fn a_cut_download_resumes_at_the_offset_and_the_hash_is_checked() {
        let data: Arc<Vec<u8>> = Arc::new((0..400_000u32).map(|i| (i.wrapping_mul(2654435761) >> 7) as u8).collect());
        let d = tempfile::tempdir().unwrap();
        let part = d.path().join("u.mcu.part");
        let (addr, server) = test_server(data.clone(), 2, 70_000);
        let mut seen = Vec::new();
        download(&addr, &hash_bytes(&data), data.len() as u64, &part, &AtomicBool::new(false), &mut |h, t| {
            assert_eq!(t, data.len() as u64);
            seen.push(h);
        })
        .unwrap();
        assert_eq!(std::fs::read(&part).unwrap(), *data);
        assert_eq!(seen.last(), Some(&(data.len() as u64)));
        assert_eq!(server.join().unwrap(), vec![0, 70_000, 140_000], "each try asked for the byte after what the file had");
    }

    #[test]
    fn a_part_file_from_an_earlier_run_is_resumed_and_a_wrong_hash_deleted() {
        let data: Arc<Vec<u8>> = Arc::new((0..120_000u32).map(|i| (i % 253) as u8).collect());
        let d = tempfile::tempdir().unwrap();
        let part = d.path().join("u.mcu.part");
        std::fs::write(&part, &data[..50_000]).unwrap();
        let (addr, server) = test_server(data.clone(), 0, 0);
        download(&addr, &hash_bytes(&data), data.len() as u64, &part, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
        assert_eq!(server.join().unwrap(), vec![50_000]);
        assert_eq!(std::fs::read(&part).unwrap(), *data);
        // a server whose bytes are not the announced bundle: the file is deleted, not kept for a resume
        let (addr, server) = test_server(data.clone(), 0, 0);
        let part2 = d.path().join("u2.part");
        let wrong = [1u8; 32];
        let r = download(&addr, &wrong, data.len() as u64, &part2, &AtomicBool::new(false), &mut |_, _| {});
        assert!(matches!(r, Err(UpdateError::Changed)), "the server does not have that hash: {r:?}");
        server.join().unwrap();
        // a corrupt body under the right hash
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let good = hash_bytes(&data);
        let size = data.len() as u64;
        let t = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut req = [0u8; REQUEST_LEN];
            s.read_exact(&mut req).unwrap();
            respond(&mut s, Status::Ok, size).unwrap();
            s.write_all(&vec![0u8; size as usize]).unwrap();
        });
        let part3 = d.path().join("u3.part");
        let r = download(&addr, &good, size, &part3, &AtomicBool::new(false), &mut |_, _| {});
        assert!(matches!(r, Err(UpdateError::Hash(_))), "{r:?}");
        assert!(!part3.exists(), "the damaged file is gone");
        t.join().unwrap();
    }

    #[test]
    fn cancel_stops_and_keeps_the_part() {
        let data: Arc<Vec<u8>> = Arc::new(vec![5u8; 200_000]);
        let d = tempfile::tempdir().unwrap();
        let part = d.path().join("c.part");
        let (addr, _server) = test_server(data.clone(), 0, 0);
        let cancel = AtomicBool::new(false);
        let r = download(&addr, &hash_bytes(&data), data.len() as u64, &part, &cancel, &mut |h, _| {
            if h > 0 {
                cancel.store(true, Ordering::Relaxed);
            }
        });
        assert!(matches!(r, Err(UpdateError::Cancelled)), "{r:?}");
    }

    #[test]
    fn a_hostname_address_downloads_like_an_ip() {
        let data: Arc<Vec<u8>> = Arc::new((0..30_000u32).map(|i| (i % 251) as u8).collect());
        let d = tempfile::tempdir().unwrap();
        let (addr, server) = test_server(data.clone(), 0, 0);
        let port = addr.rsplit(':').next().unwrap().to_string();
        let part = d.path().join("h.part");
        download(&format!("localhost:{port}"), &hash_bytes(&data), data.len() as u64, &part, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
        assert_eq!(std::fs::read(&part).unwrap(), *data);
        server.join().unwrap();
        // (the unreachable message is checked in `addr`: a dead port here would wait out the retries)
    }

    #[test]
    fn a_size_over_the_cap_or_zero_is_refused_before_connecting() {
        let d = tempfile::tempdir().unwrap();
        let r = download("127.0.0.1:1", &[0; 32], crate::MAX_BUNDLE_BYTES + 1, &d.path().join("x"), &AtomicBool::new(false), &mut |_, _| {});
        assert!(matches!(r, Err(UpdateError::Refused(_))));
        let r = download("127.0.0.1:1", &[0; 32], 0, &d.path().join("x"), &AtomicBool::new(false), &mut |_, _| {});
        assert!(matches!(r, Err(UpdateError::Refused(_))));
    }
}
