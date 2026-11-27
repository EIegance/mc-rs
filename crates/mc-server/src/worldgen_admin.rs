//! The extension `worldgen`, live mode (WG-B5): a loopback admin socket through which the World Studio app looks at a running world and
//! publishes / activates world generation configs. The protocol is in `mc_worldgen_config::admin` (JSON lines + binary frames).
//!
//! * Only exists with the extension on and a world that has a `worldgen/` folder; the shells start it ([`AdminServer::start`]) and call
//!   [`AdminServer::poll`] once per server tick. With the extension off nothing here runs: no socket, no file.
//! * 127.0.0.1 only, a random port and a random token per start, both in `<dir>/worldgen/admin.json` (readable by the local user only,
//!   as far as the platform allows). A connection must open with a hello carrying that token; at most [`MAX_CLIENTS`] at once.
//! * The world is `!Send`: connection threads only parse, authenticate and queue a job; the thread that owns the [`Host`] runs the jobs
//!   in `poll`, between ticks. So `activate` takes effect for the very next chunk the generator makes and never races it.

use crate::host::Host;
use mc_core::worldgen_ext::WorldgenConfig;
use mc_worldgen_config::admin::{
    read_line_limited, write_message, AdminError, AdminInfo, Area, Bounds, PublishResult, VersionEntry, WorldInfo, MAX_CHUNKS_PER_REQUEST, MAX_LINE,
    PROTOCOL_VERSION,
};
use mc_worldgen_config::{Context, ENGINE_VERSION};
use rand::RngCore;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::{BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long a refused connection is drained before its socket is dropped (see [`close_refused`]).
const REFUSAL_DRAIN: Duration = Duration::from_secs(1);

/// Connections at once (the app, plus a second window or a script).
pub const MAX_CLIENTS: usize = 4;
/// The protocol versions this server speaks.
const SUPPORTED: &[u32] = &[PROTOCOL_VERSION];
/// How many [`AdminServer::poll`] calls (server ticks) between two samples of the chunk counts for the event log.
pub const CHUNK_SAMPLE_EVERY: u32 = 20;
/// Jobs run per poll (a burst of requests cannot stall a tick).
const JOBS_PER_POLL: usize = 8;
/// The events the log keeps.
const EVENT_LOG: usize = 512;

enum Request {
    WorldInfo,
    Version(u32),
    Chunks(Area),
    /// The config as JSON text, and the sculpted stamps it refers to that the sender carries (Studio audit 1115: a stamp new to the server).
    Publish(String, Vec<Vec<u8>>),
    Activate(u32),
    /// ST-3: the world's content packs.
    ContentInfo,
    /// ST-3: a pack's bytes to store in the world's `content/` folder.
    /// With `Some`, laid over a pack of the same id instead of replacing it; the sections are the new pack's alone.
    ContentPublish(Vec<u8>, Option<Vec<mc_content::pack::Section>>),
    /// ST-3: remove a pack file from the world.
    ContentRemove(String),
}

type Answer = Result<(Value, Vec<u8>), AdminError>;

struct Job {
    request: Request,
    reply: Sender<Answer>,
}

#[derive(Default)]
struct EventLog {
    next: u64,
    items: VecDeque<Value>,
}

struct Shared {
    stop: AtomicBool,
    token: String,
    clients: AtomicUsize,
    conns: Mutex<Vec<TcpStream>>,
    events: Mutex<EventLog>,
    /// Counts of accepted hellos and refused connections (for the tests and the event log).
    refused: AtomicU64,
}

impl Shared {
    fn push_event(&self, kind: &str, mut extra: Value) {
        let mut log = self.events.lock().unwrap_or_else(|e| e.into_inner());
        log.next += 1;
        let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        extra["seq"] = Value::from(log.next);
        extra["t"] = Value::from(ms);
        extra["kind"] = Value::from(kind);
        log.items.push_back(extra);
        while log.items.len() > EVENT_LOG {
            log.items.pop_front();
        }
    }
}

/// The running admin socket. Dropping it closes the socket and removes `admin.json`.
pub struct AdminServer {
    rx: Receiver<Job>,
    shared: Arc<Shared>,
    file: PathBuf,
    port: u16,
    accept: Option<std::thread::JoinHandle<()>>,
    names: HashMap<String, String>,
    previous: Option<u32>,
    polls: u32,
    last_stamps: Option<BTreeMap<String, usize>>,
}

fn random_token() -> String {
    let mut bytes = [0u8; 24];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn same_token(a: &str, b: &str) -> bool {
    // (no early exit on the first difference)
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Best effort: the file readable and writable by the current user only.
fn restrict_to_user(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if let Some(user) = std::env::var_os("USERNAME") {
            let mut grant = user;
            grant.push(":(R,W,D)");
            // (drops the inherited entries, grants this user alone; a failure leaves the folder's own ACL, which is the user's profile)
            let _ = std::process::Command::new("icacls")
                .arg(path)
                .args(["/inheritance:r", "/grant:r"])
                .arg(grant)
                .creation_flags(0x0800_0000)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
    }
}

impl AdminServer {
    /// Opens the socket and writes `<dir>/worldgen/admin.json`.
    pub fn start(dir: &Path) -> Result<AdminServer, String> {
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).map_err(|e| format!("admin socket: {e}"))?;
        listener.set_nonblocking(true).map_err(|e| format!("admin socket: {e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let token = random_token();
        let file = AdminInfo::path_in(dir);
        let info = AdminInfo { protocol: PROTOCOL_VERSION, port, token: token.clone(), pid: std::process::id(), engine: ENGINE_VERSION };
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        // (an old file of a server that died may be there: it is replaced)
        std::fs::write(&file, serde_json::to_string_pretty(&info).expect("plain data")).map_err(|e| format!("{}: {e}", file.display()))?;
        restrict_to_user(&file);
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            token,
            clients: AtomicUsize::new(0),
            conns: Mutex::new(Vec::new()),
            events: Mutex::new(EventLog::default()),
            refused: AtomicU64::new(0),
        });
        let (tx, rx) = channel::<Job>();
        let accept = {
            let shared = shared.clone();
            std::thread::Builder::new()
                .name("worldgen-admin-accept".into())
                .spawn(move || accept_loop(listener, shared, tx))
                .map_err(|e| e.to_string())?
        };
        Ok(AdminServer { rx, shared, file, port, accept: Some(accept), names: HashMap::new(), previous: None, polls: 0, last_stamps: None })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn token(&self) -> &str {
        &self.shared.token
    }

    pub fn info_file(&self) -> &Path {
        &self.file
    }

    /// Studio clients connected now (a paused server stays awake for them, `pause-when-empty-seconds`).
    pub fn clients(&self) -> usize {
        self.shared.clients.load(Ordering::SeqCst)
    }

    /// Connections refused so far (a wrong token, a protocol mismatch, too many).
    pub fn refused(&self) -> u64 {
        self.shared.refused.load(Ordering::SeqCst)
    }

    /// Runs the queued requests (a few per call) and samples the chunk counts for the event log. Call once per server tick, on the thread
    /// that owns the host.
    pub fn poll(&mut self, host: &mut Host) {
        for _ in 0..JOBS_PER_POLL {
            let Ok(job) = self.rx.try_recv() else { break };
            let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.run(host, job.request)))
                .unwrap_or_else(|_| Err(AdminError::new("internal", "the request panicked")));
            if let Err(e) = &answer {
                if e.code == "internal" {
                    self.shared.push_event("error", json!({"message": e.message}));
                }
            }
            let _ = job.reply.send(answer);
        }
        self.polls = self.polls.wrapping_add(1);
        if self.polls.is_multiple_of(CHUNK_SAMPLE_EVERY) {
            self.sample_chunks(host);
        }
    }

    /// Pushes a `chunks` event when the loaded chunks' stamp counts changed since the last sample.
    pub fn sample_chunks(&mut self, host: &Host) {
        let stamps = stamp_counts(host);
        if self.last_stamps.as_ref() != Some(&stamps) {
            if self.last_stamps.is_some() {
                let total: usize = stamps.values().sum();
                self.shared.push_event("chunks", json!({"loaded": total, "stamps": stamps}));
            }
            self.last_stamps = Some(stamps);
        }
    }

    fn name_of(&mut self, host: &Host, hash: &str) -> String {
        if let Some(n) = self.names.get(hash) {
            return n.clone();
        }
        let name = host
            .worldgen
            .as_ref()
            .and_then(|w| w.store.config_for_hash(hash))
            .and_then(Result::ok)
            .map(|c| c.name)
            .unwrap_or_default();
        self.names.insert(hash.to_string(), name.clone());
        name
    }

    fn run(&mut self, host: &mut Host, request: Request) -> Answer {
        match request {
            Request::ContentInfo => return Ok((content_info(host), Vec::new())),
            Request::ContentPublish(bytes, merge) => {
                let r = host.publish_content_merging(&bytes, merge.as_deref()).map_err(|e| AdminError::new("content", e))?;
                self.shared.push_event("content", json!({"file": r.report.file, "name": r.report.name, "replaced": r.report.replaced}));
                let body = json!({
                    "file": r.report.file, "id": r.report.id, "name": r.report.name, "sha256": r.report.sha256, "replaced": r.report.replaced,
                    "summary": r.report.summary.describe(), "worldgen_applied": r.worldgen_applied, "restart_needed": r.restart_needed,
                    "warnings": r.report.warnings, "notes": r.notes,
                    "backup": r.report.backup.map(|b| b.display().to_string()),
                });
                return Ok((body, Vec::new()));
            }
            Request::ContentRemove(file) => {
                let notes = host.remove_content(&file).map_err(|e| AdminError::new("content", e))?;
                self.shared.push_event("content", json!({"removed": file}));
                return Ok((json!({"removed": file, "notes": notes}), Vec::new()));
            }
            _ => {}
        }
        if host.worldgen.is_none() {
            return Err(AdminError::new("no_worldgen", "this world has no worldgen folder (the extension is off, or the world predates it)"));
        }
        match request {
            Request::WorldInfo => {
                let info = self.world_info(host);
                Ok((serde_json::to_value(info).expect("plain data"), Vec::new()))
            }
            Request::Version(n) => {
                let setup = host.worldgen.as_ref().expect("checked");
                let info = setup.store.versions().iter().find(|v| v.number == n).ok_or_else(|| AdminError::new("no_such_version", format!("version {n} does not exist")))?;
                let cfg = setup.store.config_for_hash(&info.hash).expect("listed").map_err(|e| AdminError::new("damaged_version", e.to_string()))?;
                Ok((json!({"config": serde_json::from_str::<Value>(&cfg.version_file_json()).unwrap_or_else(|_| cfg.to_value()), "number": n, "hash": info.hash}), Vec::new()))
            }
            Request::Chunks(area) => chunks_answer(host, area),
            Request::Publish(text, stamps) => {
                // the stamps the sender made travel with the config: into the library (and so, with the version, into the world's folder)
                for bytes in &stamps {
                    mc_worldgen_config::stamps::register(bytes).map_err(|e| AdminError::new("invalid_config", format!("a stamp sent with the config is not usable: {e}")))?;
                }
                let ctx = Context { custom_biomes: host.worldgen.as_ref().expect("checked").store.registry().custom_ids() };
                let cfg = WorldgenConfig::load_with(&text, &ctx).map_err(|e| {
                    let issues: Vec<String> = match &e {
                        mc_worldgen_config::ConfigError::Invalid(list) => list.iter().map(|i| i.to_string()).collect(),
                        _ => Vec::new(),
                    };
                    let mut err = AdminError::new("invalid_config", e.to_string());
                    if !issues.is_empty() {
                        err.message = format!("{} problem(s): {}", issues.len(), issues.join("; "));
                    }
                    err
                })?;
                let before = host.worldgen.as_ref().expect("checked").store.versions().len();
                let number = host.add_worldgen_version(&cfg).map_err(|e| AdminError::new("store", e))?;
                let setup = host.worldgen.as_ref().expect("checked");
                let created = setup.store.versions().len() > before;
                let hash = setup.store.versions().iter().find(|v| v.number == number).map(|v| v.hash.clone()).unwrap_or_default();
                self.names.insert(hash.clone(), cfg.name.clone());
                self.shared.push_event("publish", json!({"version": number, "hash": hash, "created": created, "name": cfg.name}));
                Ok((serde_json::to_value(PublishResult { number, hash, created }).expect("plain data"), Vec::new()))
            }
            Request::ContentInfo | Request::ContentPublish(..) | Request::ContentRemove(_) => unreachable!("answered above"),
            Request::Activate(n) => {
                let old = host.worldgen.as_ref().expect("checked").store.active_number();
                host.activate_worldgen(n).map_err(|e| AdminError::new("no_such_version", e))?;
                if old != n {
                    self.previous = Some(old);
                }
                let hash = host.worldgen.as_ref().expect("checked").store.active_version().hash.clone();
                self.shared.push_event("activate", json!({"version": n, "hash": hash, "was": old}));
                Ok((json!({"active": n, "hash": hash, "previous": self.previous}), Vec::new()))
            }
        }
    }

    fn world_info(&mut self, host: &mut Host) -> WorldInfo {
        let (rows, active, active_hash) = {
            let setup = host.worldgen.as_ref().expect("checked");
            (setup.store.versions().to_vec(), setup.store.active_number(), setup.store.active_version().hash.clone())
        };
        let versions: Vec<VersionEntry> = rows.iter().map(|v| VersionEntry { number: v.number, hash: v.hash.clone(), name: self.name_of(host, &v.hash) }).collect();
        // the undo target: what was active before, else the newest version below the active one
        let previous = self
            .previous
            .filter(|p| *p != active && versions.iter().any(|v| v.number == *p))
            .or_else(|| versions.iter().map(|v| v.number).filter(|n| *n < active).max());
        let stamps = stamp_counts(host);
        WorldInfo {
            seed: host.server.world.source.as_ref().map_or(0, |s| s.seed),
            level_name: host.level.level_name.clone(),
            // (inclusive top, as the protocol always had it: vanilla is 0..255)
            bounds: { let b = host.server.world.bounds(); Bounds { min_y: b.min_y, max_y: b.max_y - 1 } },
            engine: ENGINE_VERSION,
            versions,
            active,
            active_hash,
            previous,
            players: host.server.net().players.iter().map(|p| p.name.clone()).collect(),
            loaded_chunks: stamps.values().sum(),
            stamps,
        }
    }
}

impl Drop for AdminServer {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        for c in self.shared.conns.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
            let _ = c.shutdown(Shutdown::Both);
        }
        if let Some(h) = self.accept.take() {
            let _ = h.join();
        }
        // (only our own file: a second server in the same folder may have replaced it)
        if AdminInfo::read(&self.file).is_ok_and(|i| same_token(&i.token, &self.shared.token)) {
            let _ = std::fs::remove_file(&self.file);
        }
    }
}

/// The `content_info` answer: the world's packs as the lock lists them.
fn content_info(host: &Host) -> Value {
    if !host.content_enabled {
        return json!({"enabled": false, "packs": [], "warnings": []});
    }
    let c = match mc_content::world::open(&host.dir) {
        Ok(c) => c,
        Err(e) => return json!({"enabled": true, "packs": [], "warnings": [e]}),
    };
    let Some(c) = c else { return json!({"enabled": true, "packs": [], "warnings": []}) };
    let packs: Vec<Value> = c
        .packs
        .iter()
        .map(|p| {
            json!({
                "file": p.file, "id": p.pack.manifest.id, "name": p.pack.manifest.name, "version": p.pack.manifest.version, "author": p.pack.manifest.author,
                "created_by": p.pack.manifest.created_by, "enabled": p.enabled, "active": p.active(), "pending_restart": p.pending_restart, "sha256": p.sha256, "summary": p.pack.summary().describe(),
                "size": p.bytes.len(),
            })
        })
        .collect();
    json!({"enabled": true, "packs": packs, "warnings": c.warnings, "bytes": c.active_bytes()})
}

/// The overworld's loaded chunks by the config hash that made them ("" = no stamp).
fn stamp_counts(host: &Host) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for chunk in host.server.world.chunk_map().values() {
        *counts.entry(chunk.gen_stamp.as_ref().map(|s| s.config.clone()).unwrap_or_default()).or_insert(0) += 1;
    }
    counts
}

/// The saved chunks of `area`: loaded ones as a save would write them, the others from the region files; chunks that exist nowhere are left out.
fn chunks_answer(host: &mut Host, area: Area) -> Answer {
    let count = area.count();
    if count > MAX_CHUNKS_PER_REQUEST {
        return Err(AdminError::new("too_large", format!("{count} chunks asked for, at most {MAX_CHUNKS_PER_REQUEST} per request")));
    }
    let world = &mut host.server.world;
    let mut list = Vec::new();
    let mut payload = Vec::new();
    if count == 0 {
        return Ok((json!({"chunks": list}), payload));
    }
    for cz in area.z0..=area.z1 {
        for cx in area.x0..=area.x1 {
            let (root, source) = if world.chunk(cx, cz).is_some() {
                (Some(world.saved_chunk_root(cx, cz)), "memory")
            } else {
                (world.storage.as_mut().and_then(|s| s.read(cx, cz)), "disk")
            };
            let Some(root) = root else { continue };
            let stamp = root.get_compound("Level").and_then(|l| l.get_compound("MCRS.Gen")).and_then(|g| g.get_string("Config")).map(|s| s.to_string());
            let bytes = mc_core::nbt::write_ref(&mc_jvm::JString::new(), &root).map_err(|e| AdminError::new("internal", format!("chunk {cx},{cz}: {e:?}")))?;
            let packed = mc_core::compression::gzip_compress(&bytes);
            list.push(json!({"x": cx, "z": cz, "source": source, "stamp": stamp, "len": packed.len()}));
            payload.extend_from_slice(&packed);
        }
    }
    Ok((json!({"chunks": list}), payload))
}

fn accept_loop(listener: TcpListener, shared: Arc<Shared>, tx: Sender<Job>) {
    // (the wait grows while nobody connects, 15 ms to 240 ms: a socket that is polled at 66 Hz all day keeps a paused server's CPU awake)
    let mut idle = 0u32;
    while !shared.stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                idle = 0;
                let _ = stream.set_nonblocking(false);
                if shared.clients.fetch_add(1, Ordering::SeqCst) >= MAX_CLIENTS {
                    shared.clients.fetch_sub(1, Ordering::SeqCst);
                    shared.refused.fetch_add(1, Ordering::SeqCst);
                    // its own thread: the drain may take a while, and the accept loop must keep going
                    let _ = std::thread::Builder::new().name("worldgen-admin-refuse".into()).spawn(move || {
                        let mut s = stream;
                        let _ = write_message(&mut s, &json!({"ok": false, "code": "too_many_clients", "error": "too many admin connections"}), &[]);
                        close_refused(&mut s);
                    });
                    continue;
                }
                if let Ok(clone) = stream.try_clone() {
                    shared.conns.lock().unwrap_or_else(|e| e.into_inner()).push(clone);
                }
                let (shared2, tx2) = (shared.clone(), tx.clone());
                let spawned = std::thread::Builder::new().name("worldgen-admin-conn".into()).spawn(move || {
                    let mut slot = Slot { shared: &shared2, held: true };
                    serve_connection(stream, &shared2, &tx2, &mut slot);
                });
                if spawned.is_err() {
                    shared.clients.fetch_sub(1, Ordering::SeqCst);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                idle = (idle + 1).min(16);
                std::thread::sleep(Duration::from_millis(15 * u64::from(idle)));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

/// One of the [`MAX_CLIENTS`] places of a connection; freed once, by [`Slot::release`] or when the connection thread ends.
struct Slot<'a> {
    shared: &'a Shared,
    held: bool,
}

impl Slot<'_> {
    fn release(&mut self) {
        if std::mem::take(&mut self.held) {
            self.shared.clients.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.release();
    }
}

fn refuse(stream: &mut TcpStream, shared: &Shared, slot: &mut Slot, id: &Value, code: &str, message: &str, extra: Value) {
    shared.refused.fetch_add(1, Ordering::SeqCst);
    // The place is free before the client can read the refusal: a refused connection used to keep it until its thread had drained the
    // socket, so a client that connected again straight away (or five refused ones in a row on a loaded machine) met "too_many_clients".
    slot.release();
    let mut body = json!({"id": id, "ok": false, "code": code, "error": message});
    if let Value::Object(map) = extra {
        for (k, v) in map {
            body[k] = v;
        }
    }
    let _ = write_message(stream, &body, &[]);
    close_refused(stream);
}

/// Ends a refused connection so the client reads the refusal. Dropping the socket with the client's bytes (its hello)
/// still unread makes Windows send an RST, which can throw the refusal away on the client side ("io" error). So: flush,
/// send our FIN, then read and discard what the client still sends until it closes or [`REFUSAL_DRAIN`] has passed.
fn close_refused(stream: &mut TcpStream) {
    let _ = stream.flush();
    let _ = stream.shutdown(Shutdown::Write);
    let deadline = Instant::now() + REFUSAL_DRAIN;
    let mut sink = [0u8; 1024];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || stream.set_read_timeout(Some(left)).is_err() {
            return;
        }
        match stream.read(&mut sink) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
    }
}

fn serve_connection(mut stream: TcpStream, shared: &Shared, tx: &Sender<Job>, slot: &mut Slot) {
    stream.set_nodelay(true).ok();
    // a connection that says nothing must not hold a slot for ever
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
    let Ok(read_half) = stream.try_clone() else { return };
    let mut reader = BufReader::new(read_half);
    let hello = match read_line_limited(&mut reader, 64 * 1024) {
        Ok(Some(line)) => serde_json::from_str::<Value>(&line).ok(),
        _ => None,
    };
    let Some(hello) = hello.filter(|h| h.get("cmd").and_then(Value::as_str) == Some("hello")) else {
        refuse(&mut stream, shared, slot, &Value::Null, "bad_hello", "the first message must be hello", Value::Null);
        return;
    };
    let id = hello.get("id").cloned().unwrap_or(Value::Null);
    if !hello.get("token").and_then(Value::as_str).is_some_and(|t| same_token(t, &shared.token)) {
        refuse(&mut stream, shared, slot, &id, "bad_token", "the token is wrong (read admin.json again: it changes at every server start)", Value::Null);
        return;
    }
    let theirs: Vec<u64> = hello.get("versions").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_u64).collect()).unwrap_or_default();
    let Some(chosen) = SUPPORTED.iter().rev().find(|v| theirs.contains(&u64::from(**v))) else {
        refuse(&mut stream, shared, slot, &id, "protocol_mismatch", &format!("this server speaks protocol {SUPPORTED:?}, the client {theirs:?}"), json!({"server_versions": SUPPORTED}));
        return;
    };
    stream.set_read_timeout(None).ok();
    let app = hello.get("app").and_then(Value::as_str).unwrap_or("?").to_string();
    shared.push_event("connect", json!({"app": app}));
    let welcome = json!({"id": id, "ok": true, "protocol": chosen, "engine": ENGINE_VERSION, "server": "mc-rs", "version": env!("CARGO_PKG_VERSION")});
    if write_message(&mut stream, &welcome, &[]).is_err() {
        return;
    }
    loop {
        let line = match read_line_limited(&mut reader, MAX_LINE) {
            Ok(Some(l)) => l,
            _ => return,
        };
        let request: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                let _ = write_message(&mut stream, &json!({"id": Value::Null, "ok": false, "code": "bad_request", "error": format!("not JSON: {e}")}), &[]);
                continue;
            }
        };
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let answer = dispatch(&request, shared, tx);
        let (mut body, binary) = match answer {
            Ok((body, binary)) => (body, binary),
            Err(e) => (json!({"ok": false, "code": e.code, "error": e.message}), Vec::new()),
        };
        if body.get("ok").is_none() {
            body["ok"] = Value::Bool(true);
        }
        body["id"] = id;
        if write_message(&mut stream, &body, &binary).is_err() {
            return;
        }
    }
}

fn dispatch(request: &Value, shared: &Shared, tx: &Sender<Job>) -> Answer {
    let cmd = request.get("cmd").and_then(Value::as_str).unwrap_or("");
    let bad = |m: &str| AdminError::new("bad_request", m);
    let version = || request.get("version").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok()).ok_or_else(|| bad("\"version\" must be a version number"));
    let req = match cmd {
        "events" => {
            let since = request.get("since").and_then(Value::as_u64).unwrap_or(0);
            let log = shared.events.lock().unwrap_or_else(|e| e.into_inner());
            let events: Vec<&Value> = log.items.iter().filter(|e| e["seq"].as_u64().unwrap_or(0) > since).collect();
            return Ok((json!({"last": log.next, "events": events}), Vec::new()));
        }
        "world_info" => Request::WorldInfo,
        "version" => Request::Version(version()?),
        "activate" => Request::Activate(version()?),
        "chunks" => {
            let area: Area = serde_json::from_value(request.get("area").cloned().unwrap_or(Value::Null)).map_err(|e| bad(&format!("\"area\" must be {{x0,z0,x1,z1}}: {e}")))?;
            Request::Chunks(area)
        }
        "content_info" => Request::ContentInfo,
        "content_publish" => {
            let text = request.get("data").and_then(Value::as_str).ok_or_else(|| bad("\"data\" must be the pack as base64 text"))?;
            let bytes = mc_content::b64::decode(text).map_err(|e| bad(&format!("\"data\": {e}")))?;
            // (World Studio: `"merge": {"replace": ["loot", ...]}` lays the pack over the world's pack with the same id)
            let merge = match request.get("merge") {
                None | Some(Value::Null) => None,
                Some(m) => {
                    let keys = m.get("replace").and_then(Value::as_array).ok_or_else(|| bad("\"merge\" must be {\"replace\": [section names]}"))?;
                    let mut list = Vec::new();
                    for k in keys {
                        let k = k.as_str().ok_or_else(|| bad("\"merge.replace\" holds section names"))?;
                        list.push(mc_content::pack::Section::from_key(k).ok_or_else(|| bad(&format!("\"merge.replace\": unknown section \"{k}\"")))?);
                    }
                    Some(list)
                }
            };
            Request::ContentPublish(bytes, merge)
        }
        "content_remove" => Request::ContentRemove(request.get("file").and_then(Value::as_str).ok_or_else(|| bad("\"file\" must be a pack file name"))?.to_string()),
        "publish" => {
            let config = request.get("config").ok_or_else(|| bad("\"config\" is missing"))?;
            let mut stamps = Vec::new();
            if let Some(m) = request.get("stamps").and_then(Value::as_object) {
                for text in m.values() {
                    let text = text.as_str().ok_or_else(|| bad("\"stamps\" must map a sha to base64 text"))?;
                    stamps.push(mc_content::b64::decode(text).map_err(|e| bad(&format!("\"stamps\": {e}")))?);
                }
            }
            Request::Publish(config.to_string(), stamps)
        }
        other => return Err(AdminError::new("unknown_command", format!("unknown command \"{other}\""))),
    };
    let (reply_tx, reply_rx) = channel();
    tx.send(Job { request: req, reply: reply_tx }).map_err(|_| AdminError::new("stopped", "the server is stopping"))?;
    match reply_rx.recv_timeout(Duration::from_secs(30)) {
        Ok(answer) => answer,
        Err(_) => Err(AdminError::new("busy", "the server did not answer in time")),
    }
}
