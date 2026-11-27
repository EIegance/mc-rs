//! The world gen admin socket protocol (WG-B5): what the server's loopback socket and the World Studio app both speak, and a
//! blocking client.
//!
//! **Transport.** TCP on 127.0.0.1. Every message is one JSON object on one line (`\n`-terminated, at most [`MAX_LINE`] bytes). A
//! response may be followed by raw bytes: its `"binary"` member says how many (the `chunks` command's frames).
//!
//! **Handshake.** The first message of a connection must be
//! `{"id":0,"cmd":"hello","token":"<admin.json token>","versions":[1],"app":"world-studio"}`. The server answers `{"id":0,"ok":true,
//! "protocol":1,"engine":1,...}`, or `{"ok":false,"code":"bad_token"|"protocol_mismatch"|"too_many_clients",...}` and closes the
//! connection. A connection that does not start with a valid hello is closed. `versions` lists the protocol versions the client
//! speaks; the server takes the highest it speaks too.
//!
//! **Commands** (`{"id":N,"cmd":...}` -> `{"id":N,"ok":true,...}` or `{"id":N,"ok":false,"code":...,"error":"text"}`):
//! `world_info`, `version{version}`, `chunks{area:{x0,z0,x1,z1}}` (chunk coordinates, inclusive; saved or loaded chunks only; the
//! response lists `chunks:[{x,z,source,stamp,len}]` and the payload is the gzip-compressed NBT root of each, in that order),
//! `publish{config}` (stores a new immutable version, does not activate it), `activate{version}`, `events{since}`.
//!
//! Where the connection details are: `<server folder>/worldgen/admin.json` ([`AdminInfo`]), rewritten at every start of the
//! server with a new port and a new token; removed when the server stops.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::document::WorldgenConfig;

/// The protocol version this code speaks.
pub const PROTOCOL_VERSION: u32 = 1;
/// The connection file, inside `<server>/worldgen/`.
pub const ADMIN_FILE: &str = "admin.json";
/// The longest line either side accepts (a config is a few hundred KB at most).
pub const MAX_LINE: usize = 16 << 20;
/// How long a write waits for a peer that does not read before it fails.
const WRITE_PATIENCE: Duration = Duration::from_secs(60);
/// How long the client waits for the answer to one request (activating saves every loaded chunk first: on a busy host that is slow).
pub const REPLY_PATIENCE: Duration = Duration::from_secs(120);
/// The socket's own read / write timeout: the client wakes up this often to see whether it has waited long enough.
const SOCKET_TICK: Duration = Duration::from_secs(1);
/// Most chunks one `chunks` request may ask for.
pub const MAX_CHUNKS_PER_REQUEST: i64 = 256;

/// `admin.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminInfo {
    pub protocol: u32,
    pub port: u16,
    pub token: String,
    pub pid: u32,
    pub engine: u32,
}

impl AdminInfo {
    /// `<dir>/worldgen/admin.json`.
    pub fn path_in(dir: &Path) -> PathBuf {
        dir.join(crate::store::FOLDER).join(ADMIN_FILE)
    }

    /// Finds the connection file from what the user picked: the file itself, a server (or world) folder, or the `worldgen` folder.
    pub fn locate(picked: &Path) -> Option<PathBuf> {
        if picked.is_file() {
            return Some(picked.to_path_buf());
        }
        [Self::path_in(picked), picked.join(ADMIN_FILE)].into_iter().find(|p| p.is_file())
    }

    pub fn read(file: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))
    }
}

/// Why a call failed: `code` is machine-readable (`io`, `bad_token`, `protocol_mismatch`, `invalid_config`, `too_large`, ...).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdminError {
    pub code: String,
    pub message: String,
}

impl AdminError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self { code: code.to_string(), message: message.into() }
    }
}

impl std::fmt::Display for AdminError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.message, self.code)
    }
}

impl std::error::Error for AdminError {}

impl From<std::io::Error> for AdminError {
    fn from(e: std::io::Error) -> Self {
        AdminError::new("io", e.to_string())
    }
}

/// An area in chunk coordinates, both corners inclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Area {
    pub x0: i32,
    pub z0: i32,
    pub x1: i32,
    pub z1: i32,
}

impl Area {
    /// The number of chunks (0 for an inverted area).
    pub fn count(&self) -> i64 {
        if self.x1 < self.x0 || self.z1 < self.z0 {
            return 0;
        }
        (i64::from(self.x1) - i64::from(self.x0) + 1) * (i64::from(self.z1) - i64::from(self.z0) + 1)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionEntry {
    pub number: u32,
    pub hash: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bounds {
    pub min_y: i32,
    pub max_y: i32,
}

/// The answer to `world_info`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldInfo {
    pub seed: i64,
    pub level_name: String,
    pub bounds: Bounds,
    pub engine: u32,
    pub versions: Vec<VersionEntry>,
    pub active: u32,
    pub active_hash: String,
    /// The version that was active before the current one (the "undo" target); None when there is none.
    pub previous: Option<u32>,
    pub players: Vec<String>,
    pub loaded_chunks: usize,
    /// Loaded overworld chunks by the config hash that made them ("" = no stamp).
    pub stamps: std::collections::BTreeMap<String, usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublishResult {
    pub number: u32,
    pub hash: String,
    /// False when an identical version existed already (versions are never duplicated).
    pub created: bool,
}

/// One chunk of a `chunks` answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChunkFrame {
    pub x: i32,
    pub z: i32,
    /// `memory` (a loaded chunk, as a save would write it) or `disk`.
    pub source: String,
    /// The `MCRS.Gen` config hash, when the chunk has a stamp.
    pub stamp: Option<String>,
    /// The chunk's NBT root, gzip-compressed.
    pub gzip_nbt: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EventBatch {
    /// The newest sequence number the server has made (pass it as `since` next time).
    pub last: u64,
    pub events: Vec<Value>,
}

pub struct Reply {
    pub json: Value,
    pub binary: Vec<u8>,
}

/// Reads one `\n`-terminated line of at most `max` bytes. `Ok(None)` at the end of the stream. A read timeout of the socket is an
/// error here (the server uses that to drop a connection that says nothing); a client that waits for an answer uses
/// [`read_line_retrying`].
pub fn read_line_limited<R: BufRead>(r: &mut R, max: usize) -> std::io::Result<Option<String>> {
    read_line_core(r, max, None)
}

/// A read or write that failed only because nothing could move yet (a socket timeout is `WouldBlock` on Linux and macOS, `TimedOut`
/// on Windows) or was interrupted: the connection is fine and the call can be tried again.
pub fn is_transient(e: &std::io::Error) -> bool {
    use std::io::ErrorKind::{Interrupted, TimedOut, WouldBlock};
    matches!(e.kind(), WouldBlock | TimedOut | Interrupted)
}

fn waited_too_long(what: &str, waited: Duration) -> AdminError {
    AdminError::new("io", format!("no {what} from the server within {} s (is it busy?)", waited.as_secs()))
}

/// [`read_line_limited`] for a client waiting for an answer: a transient error (see [`is_transient`]) keeps what has arrived and waits
/// on, until `deadline` (then the transient error comes back).
pub fn read_line_retrying<R: BufRead>(r: &mut R, max: usize, deadline: Instant) -> std::io::Result<Option<String>> {
    read_line_core(r, max, Some(deadline))
}

/// True when `e` is worth another try before `deadline` (an interruption always is).
fn try_again(e: &std::io::Error, deadline: Instant) -> bool {
    if !is_transient(e) {
        return false;
    }
    if e.kind() == std::io::ErrorKind::WouldBlock {
        // (a socket without a timeout that is non-blocking would spin)
        std::thread::sleep(Duration::from_millis(2));
    }
    e.kind() == std::io::ErrorKind::Interrupted || Instant::now() < deadline
}

fn read_line_core<R: BufRead>(r: &mut R, max: usize, retry_until: Option<Instant>) -> std::io::Result<Option<String>> {
    let mut line: Vec<u8> = Vec::new();
    loop {
        let (used, done) = match r.fill_buf() {
            Ok([]) => break,
            Ok(avail) => {
                let room = (max + 1).saturating_sub(line.len());
                let window = &avail[..avail.len().min(room)];
                match window.iter().position(|b| *b == b'\n') {
                    Some(i) => {
                        line.extend_from_slice(&window[..=i]);
                        (i + 1, true)
                    }
                    None => {
                        line.extend_from_slice(window);
                        (window.len(), line.len() > max)
                    }
                }
            }
            Err(e) => match retry_until {
                Some(deadline) if try_again(&e, deadline) => continue,
                _ => return Err(e),
            },
        };
        r.consume(used);
        if done {
            break;
        }
    }
    if line.is_empty() {
        return Ok(None);
    }
    if !line.ends_with(b"\n") {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, if line.len() > max { "line too long" } else { "connection closed in the middle of a line" }));
    }
    String::from_utf8(line).map(Some).map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "stream did not contain valid UTF-8"))
}

/// `read_exact` that waits on through transient errors until `deadline`.
pub fn read_exact_retrying<R: Read>(r: &mut R, mut buf: &mut [u8], deadline: Instant) -> std::io::Result<()> {
    while !buf.is_empty() {
        match r.read(buf) {
            Ok(0) => return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "the server closed the connection in the middle of an answer")),
            Ok(n) => buf = &mut buf[n..],
            Err(e) if try_again(&e, deadline) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// `write_all` + `flush` that waits on through transient errors (a send timeout of the socket while its buffer is full) until
/// `deadline`; what was written before the error is not written again.
pub fn write_all_retrying<W: Write>(w: &mut W, mut buf: &[u8], deadline: Instant) -> std::io::Result<()> {
    while !buf.is_empty() {
        match w.write(buf) {
            Ok(0) => return Err(std::io::Error::new(std::io::ErrorKind::WriteZero, "the peer stopped reading")),
            Ok(n) => buf = &buf[n..],
            Err(e) if try_again(&e, deadline) => {}
            Err(e) => return Err(e),
        }
    }
    loop {
        match w.flush() {
            Err(e) if try_again(&e, deadline) => {}
            r => return r,
        }
    }
}

/// Writes one JSON line followed by the raw bytes it announces.
pub fn write_message<W: Write>(w: &mut W, json: &Value, binary: &[u8]) -> std::io::Result<()> {
    write_message_until(w, json, binary, Instant::now() + WRITE_PATIENCE)
}

/// [`write_message`] that gives up (with the transient error) after `deadline` of a socket that keeps saying "not now".
pub fn write_message_until<W: Write>(w: &mut W, json: &Value, binary: &[u8], deadline: Instant) -> std::io::Result<()> {
    let mut json = json.clone();
    if !binary.is_empty() {
        json["binary"] = Value::from(binary.len());
    }
    let mut line = serde_json::to_vec(&json).map_err(std::io::Error::other)?;
    line.push(b'\n');
    write_all_retrying(w, &line, deadline)?;
    write_all_retrying(w, binary, deadline)
}

/// The blocking client (the World Studio's worker thread, the tests).
pub struct AdminClient {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
    next_id: u64,
    /// How long one request may wait for its answer.
    reply_patience: Duration,
    /// The server's answer to hello.
    pub hello: Value,
}

impl std::fmt::Debug for AdminClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AdminClient").field("peer", &self.writer.peer_addr().ok()).finish()
    }
}

impl AdminClient {
    /// Connects and says hello with the protocol versions this code speaks.
    pub fn connect(info: &AdminInfo, app: &str) -> Result<Self, AdminError> {
        Self::connect_with(info.port, &info.token, &[PROTOCOL_VERSION], app)
    }

    /// [`connect`](Self::connect) with an explicit token and list of protocol versions (the tests send wrong ones).
    pub fn connect_with(port: u16, token: &str, versions: &[u32], app: &str) -> Result<Self, AdminError> {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))?;
        stream.set_nodelay(true).ok();
        stream.set_read_timeout(Some(SOCKET_TICK))?;
        stream.set_write_timeout(Some(SOCKET_TICK))?;
        let mut client = Self { reader: BufReader::new(stream.try_clone()?), writer: stream, next_id: 1, reply_patience: REPLY_PATIENCE, hello: Value::Null };
        let reply = client.call_raw(json!({"id": 0, "cmd": "hello", "token": token, "versions": versions, "app": app}))?;
        client.hello = reply.json;
        Ok(client)
    }

    /// How long one request waits for its answer before the call fails with an `io` error (the default is [`REPLY_PATIENCE`]). A slow
    /// server is waited for; only when the time is up is the connection given up (its late answer would be out of step).
    pub fn set_reply_patience(&mut self, patience: Duration) {
        self.reply_patience = patience;
    }

    /// Sends one request object (it carries its own `id`) and reads the answer; an `ok:false` answer is an `Err`.
    pub fn call_raw(&mut self, request: Value) -> Result<Reply, AdminError> {
        let patience = self.reply_patience;
        let deadline = Instant::now() + patience;
        let late = |e: std::io::Error| if is_transient(&e) { waited_too_long("answer", patience) } else { AdminError::from(e) };
        write_message_until(&mut self.writer, &request, &[], deadline).map_err(late)?;
        let line = read_line_retrying(&mut self.reader, MAX_LINE, deadline).map_err(late)?.ok_or_else(|| AdminError::new("io", "the server closed the connection"))?;
        let json: Value = serde_json::from_str(&line).map_err(|e| AdminError::new("protocol", format!("not JSON: {e}")))?;
        let mut binary = Vec::new();
        if let Some(n) = json.get("binary").and_then(Value::as_u64) {
            if n as usize > MAX_LINE * 4 {
                return Err(AdminError::new("protocol", "binary payload too large"));
            }
            binary.resize(n as usize, 0);
            read_exact_retrying(&mut self.reader, &mut binary, deadline).map_err(late)?;
        }
        if json.get("ok").and_then(Value::as_bool) != Some(true) {
            let code = json.get("code").and_then(Value::as_str).unwrap_or("error");
            let message = json.get("error").and_then(Value::as_str).unwrap_or("the server refused");
            return Err(AdminError::new(code, message));
        }
        Ok(Reply { json, binary })
    }

    /// `cmd` with the members of `args` (an object or null).
    pub fn call(&mut self, cmd: &str, args: Value) -> Result<Reply, AdminError> {
        let id = self.next_id;
        self.next_id += 1;
        let mut request = json!({"id": id, "cmd": cmd});
        if let Value::Object(map) = args {
            for (k, v) in map {
                request[k] = v;
            }
        }
        self.call_raw(request)
    }

    pub fn world_info(&mut self) -> Result<WorldInfo, AdminError> {
        let reply = self.call("world_info", Value::Null)?;
        serde_json::from_value(reply.json).map_err(|e| AdminError::new("protocol", e.to_string()))
    }

    /// A stored version's config.
    pub fn version(&mut self, number: u32) -> Result<WorldgenConfig, AdminError> {
        let reply = self.call("version", json!({"version": number}))?;
        let text = reply.json.get("config").map(Value::to_string).unwrap_or_default();
        WorldgenConfig::from_json_str(&text).map_err(|e| AdminError::new("protocol", e.to_string()))
    }

    /// Stores `cfg` as a version (not activated).
    pub fn publish(&mut self, cfg: &WorldgenConfig) -> Result<PublishResult, AdminError> {
        let config: Value = serde_json::from_str(&cfg.version_file_json()).map_err(|e| AdminError::new("protocol", e.to_string()))?;
        let reply = self.call("publish", json!({"config": config}))?;
        serde_json::from_value(reply.json).map_err(|e| AdminError::new("protocol", e.to_string()))
    }

    /// New chunks use version `number` from now on.
    pub fn activate(&mut self, number: u32) -> Result<(), AdminError> {
        self.call("activate", json!({"version": number})).map(|_| ())
    }

    pub fn chunks(&mut self, area: Area) -> Result<Vec<ChunkFrame>, AdminError> {
        let reply = self.call("chunks", json!({"area": area}))?;
        let list = reply.json.get("chunks").and_then(Value::as_array).ok_or_else(|| AdminError::new("protocol", "no chunk list"))?;
        let mut out = Vec::new();
        let mut at = 0usize;
        for c in list {
            let int = |k: &str| c.get(k).and_then(Value::as_i64).ok_or_else(|| AdminError::new("protocol", format!("chunk entry without {k}")));
            let len = int("len")? as usize;
            let bytes = reply.binary.get(at..at + len).ok_or_else(|| AdminError::new("protocol", "chunk frames shorter than announced"))?;
            at += len;
            out.push(ChunkFrame {
                x: int("x")? as i32,
                z: int("z")? as i32,
                source: c.get("source").and_then(Value::as_str).unwrap_or("").to_string(),
                stamp: c.get("stamp").and_then(Value::as_str).map(str::to_string),
                gzip_nbt: bytes.to_vec(),
            });
        }
        Ok(out)
    }

    /// The events after sequence number `since` (0: all the server still has).
    pub fn events(&mut self, since: u64) -> Result<EventBatch, AdminError> {
        let reply = self.call("events", json!({"since": since}))?;
        Ok(EventBatch {
            last: reply.json.get("last").and_then(Value::as_u64).unwrap_or(since),
            events: reply.json.get("events").and_then(Value::as_array).cloned().unwrap_or_default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_area_counts_its_chunks() {
        assert_eq!(Area { x0: 0, z0: 0, x1: 15, z1: 15 }.count(), 256);
        assert_eq!(Area { x0: 3, z0: 3, x1: 3, z1: 3 }.count(), 1);
        assert_eq!(Area { x0: 3, z0: 0, x1: 2, z1: 5 }.count(), 0, "inverted");
        assert_eq!(Area { x0: i32::MIN, z0: 0, x1: i32::MAX, z1: 0 }.count(), 1i64 << 32, "no overflow");
    }

    #[test]
    fn lines_are_bounded_and_frames_carry_their_length() {
        let mut buf = Vec::new();
        write_message(&mut buf, &json!({"ok": true}), b"abc").unwrap();
        let mut r = BufReader::new(&buf[..]);
        let line = read_line_limited(&mut r, 100).unwrap().unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["binary"], 3);
        let mut rest = Vec::new();
        r.read_to_end(&mut rest).unwrap();
        assert_eq!(rest, b"abc");
        let mut r = BufReader::new(&b"0123456789\n"[..]);
        assert!(read_line_limited(&mut r, 5).is_err(), "too long");
        let mut r = BufReader::new(&b""[..]);
        assert_eq!(read_line_limited(&mut r, 5).unwrap(), None);
        let mut r = BufReader::new(&b"no newline"[..]);
        assert!(read_line_limited(&mut r, 100).is_err(), "cut off");
    }

    /// A reader that hands out its pieces with a `WouldBlock` / `TimedOut` / `Interrupted` error in between: what a socket with a
    /// read timeout does while the peer is slow.
    struct Choppy {
        steps: std::collections::VecDeque<Result<Vec<u8>, std::io::ErrorKind>>,
    }

    impl Read for Choppy {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            match self.steps.pop_front() {
                None => Ok(0),
                Some(Err(kind)) => Err(kind.into()),
                Some(Ok(mut bytes)) => {
                    let n = bytes.len().min(out.len());
                    out[..n].copy_from_slice(&bytes[..n]);
                    if n < bytes.len() {
                        self.steps.push_front(Ok(bytes.split_off(n)));
                    }
                    Ok(n)
                }
            }
        }
    }

    fn choppy(steps: Vec<Result<&[u8], std::io::ErrorKind>>) -> BufReader<Choppy> {
        BufReader::new(Choppy { steps: steps.into_iter().map(|s| s.map(<[u8]>::to_vec)).collect() })
    }

    #[test]
    fn an_answer_that_is_slow_is_waited_for_with_what_has_arrived_kept() {
        use std::io::ErrorKind::{Interrupted, TimedOut, WouldBlock};
        let soon = Instant::now() + Duration::from_secs(30);
        let mut r = choppy(vec![Err(WouldBlock), Ok(b"{\"ok\":"), Err(TimedOut), Err(Interrupted), Ok(b"true}\n"), Ok(b"abc"), Err(WouldBlock), Ok(b"def")]);
        let line = read_line_retrying(&mut r, 100, soon).unwrap().unwrap();
        assert_eq!(line, "{\"ok\":true}\n", "no byte lost across the timeouts");
        let mut tail = [0u8; 6];
        read_exact_retrying(&mut r, &mut tail, soon).unwrap();
        assert_eq!(&tail, b"abcdef");
        // the plain reader (the server's hello wait) still reports the timeout
        let mut r = choppy(vec![Err(WouldBlock)]);
        assert_eq!(read_line_limited(&mut r, 100).unwrap_err().kind(), WouldBlock);
        // and a read that has no answer by the deadline gives the transient error back
        let mut r = choppy(vec![Err(TimedOut), Err(TimedOut)]);
        let past = Instant::now() - Duration::from_secs(1);
        assert_eq!(read_line_retrying(&mut r, 100, past).unwrap_err().kind(), TimedOut);
        // a closed stream is still the end, not a timeout
        let mut r = choppy(vec![Err(WouldBlock)]);
        assert_eq!(read_line_retrying(&mut r, 100, soon).unwrap(), None);
        let mut r = choppy(vec![Ok(b"cut"), Err(WouldBlock)]);
        assert_eq!(read_line_retrying(&mut r, 100, soon).unwrap_err().kind(), std::io::ErrorKind::InvalidData);
    }

    #[test]
    fn a_write_that_would_block_goes_on_where_it_stopped() {
        use std::io::ErrorKind::{Interrupted, WouldBlock};
        struct Pinched {
            got: Vec<u8>,
            hiccups: Vec<std::io::ErrorKind>,
        }
        impl Write for Pinched {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                if let Some(k) = self.hiccups.pop() {
                    return Err(k.into());
                }
                let n = b.len().min(3);
                self.got.extend_from_slice(&b[..n]);
                Ok(n)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut w = Pinched { got: Vec::new(), hiccups: vec![WouldBlock, Interrupted, WouldBlock] };
        write_message_until(&mut w, &json!({"ok": true}), b"payload", Instant::now() + Duration::from_secs(30)).unwrap();
        assert_eq!(String::from_utf8(w.got).unwrap(), "{\"binary\":7,\"ok\":true}\npayload");
        let mut w = Pinched { got: Vec::new(), hiccups: vec![WouldBlock; 4] };
        let e = write_message_until(&mut w, &json!({}), &[], Instant::now() - Duration::from_secs(1)).unwrap_err();
        assert_eq!(e.kind(), WouldBlock, "gives up after the deadline");
    }

    #[test]
    fn a_server_slower_than_the_socket_timeout_is_waited_for() {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (s, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(s.try_clone().unwrap());
            let mut s = s;
            for n in 0..2 {
                let _ = read_line_limited(&mut reader, 4096).unwrap().unwrap();
                // longer than the client's socket timeout, so its reads fail with WouldBlock / TimedOut meanwhile
                std::thread::sleep(SOCKET_TICK * 2 + Duration::from_millis(300));
                write_message(&mut s, &json!({"ok": true, "n": n}), if n == 1 { b"xyz" } else { b"" }).unwrap();
            }
        });
        let started = Instant::now();
        let mut c = AdminClient::connect_with(port, "t", &[PROTOCOL_VERSION], "test").expect("hello waits for the slow answer");
        let r = c.call("anything", Value::Null).expect("a slow answer is an answer");
        assert_eq!(r.binary, b"xyz");
        assert!(started.elapsed() > SOCKET_TICK * 4, "it really waited");
        server.join().unwrap();
        // a server that goes silent and then closes: an io error, after the wait, not at the first timeout
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let silent = std::thread::spawn(move || {
            let (s, _) = listener.accept().unwrap();
            std::thread::sleep(Duration::from_secs(4));
            drop(s);
        });
        let e = AdminClient::connect_with(port, "t", &[PROTOCOL_VERSION], "test").expect_err("no hello answer");
        assert_eq!(e.code, "io");
        silent.join().unwrap();
    }

    #[test]
    fn the_connection_file_is_found_from_a_folder_or_itself() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(AdminInfo::locate(tmp.path()), None);
        let file = AdminInfo::path_in(tmp.path());
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let info = AdminInfo { protocol: 1, port: 4321, token: "t".into(), pid: 1, engine: 1 };
        std::fs::write(&file, serde_json::to_string(&info).unwrap()).unwrap();
        assert_eq!(AdminInfo::locate(tmp.path()), Some(file.clone()));
        assert_eq!(AdminInfo::locate(file.parent().unwrap()), Some(file.clone()));
        assert_eq!(AdminInfo::locate(&file), Some(file.clone()));
        assert_eq!(AdminInfo::read(&file).unwrap(), info);
    }
}
