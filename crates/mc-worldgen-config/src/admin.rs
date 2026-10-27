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
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::document::WorldgenConfig;

/// The protocol version this code speaks.
pub const PROTOCOL_VERSION: u32 = 1;
/// The connection file, inside `<server>/worldgen/`.
pub const ADMIN_FILE: &str = "admin.json";
/// The longest line either side accepts (a config is a few hundred KB at most).
pub const MAX_LINE: usize = 16 << 20;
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

/// Reads one `\n`-terminated line of at most `max` bytes. `Ok(None)` at the end of the stream.
pub fn read_line_limited<R: BufRead>(r: &mut R, max: usize) -> std::io::Result<Option<String>> {
    let mut line = String::new();
    let n = (&mut *r).take(max as u64 + 1).read_line(&mut line)?;
    if n == 0 {
        return Ok(None);
    }
    if !line.ends_with('\n') {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, if n > max { "line too long" } else { "connection closed in the middle of a line" }));
    }
    Ok(Some(line))
}

/// Writes one JSON line followed by the raw bytes it announces.
pub fn write_message<W: Write>(w: &mut W, json: &Value, binary: &[u8]) -> std::io::Result<()> {
    let mut json = json.clone();
    if !binary.is_empty() {
        json["binary"] = Value::from(binary.len());
    }
    let mut line = serde_json::to_vec(&json).map_err(std::io::Error::other)?;
    line.push(b'\n');
    w.write_all(&line)?;
    w.write_all(binary)?;
    w.flush()
}

/// The blocking client (the World Studio's worker thread, the tests).
pub struct AdminClient {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
    next_id: u64,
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
        stream.set_read_timeout(Some(Duration::from_secs(20)))?;
        stream.set_write_timeout(Some(Duration::from_secs(20)))?;
        let mut client = Self { reader: BufReader::new(stream.try_clone()?), writer: stream, next_id: 1, hello: Value::Null };
        let reply = client.call_raw(json!({"id": 0, "cmd": "hello", "token": token, "versions": versions, "app": app}))?;
        client.hello = reply.json;
        Ok(client)
    }

    /// Sends one request object (it carries its own `id`) and reads the answer; an `ok:false` answer is an `Err`.
    pub fn call_raw(&mut self, request: Value) -> Result<Reply, AdminError> {
        write_message(&mut self.writer, &request, &[])?;
        let line = read_line_limited(&mut self.reader, MAX_LINE)?.ok_or_else(|| AdminError::new("io", "the server closed the connection"))?;
        let json: Value = serde_json::from_str(&line).map_err(|e| AdminError::new("protocol", format!("not JSON: {e}")))?;
        let mut binary = Vec::new();
        if let Some(n) = json.get("binary").and_then(Value::as_u64) {
            if n as usize > MAX_LINE * 4 {
                return Err(AdminError::new("protocol", "binary payload too large"));
            }
            binary.resize(n as usize, 0);
            self.reader.read_exact(&mut binary)?;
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
        let config: Value = serde_json::from_str(&cfg.pretty_json()).map_err(|e| AdminError::new("protocol", e.to_string()))?;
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
