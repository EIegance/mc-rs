//! One remote host (plan section 4, "Connection loss"): a background thread keeps a session open (`hello`, the servers' status EVENTs, one
//! `console.subscribe` stream per server feeding that server's `Console`, the config mirror), and when the connection drops it shows
//! "reconnecting", retries with backoff 1, 2, 5, 10, 30 s (then every 30 s) and picks the console up again from the last line it had.
//!
//! The UI only reads shared state (`state()`, `servers()`, the consoles) and sends buttons as fire-and-forget requests ([`HostLink::call`]).

use super::mirror::{connection_lost, Mirror, Notes};
use super::shared::SharedConn;
use super::store::HostEntry;
use mc_host::console::{Console, Level, LineTime};
use mc_remote::{Conn, Error, Inbound, Keypair, Options};
use mc_settings::logtime::LogStamp;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// The wire protocol version this Manager speaks (`mc-remote`'s only version so far).
const OUR_PROTOCOL: u16 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkState {
    /// The first attempt of this run.
    Connecting,
    Connected,
    /// The session dropped or the host is not answering: trying again in `retry_in` seconds (the attempt is the number of failures in a row).
    Reconnecting { attempt: u32, reason: String, retry_in: u64 },
    /// Retrying will not help until the user acts (this PC was unpaired, the versions do not match); still tried every 30 s.
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HelloInfo {
    pub agent_version: String,
    pub build_version: String,
    pub caps: Vec<String>,
    pub fingerprint: String,
}

/// The agent's view of one server (`server.status`, the status EVENTs).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SrvStatus {
    /// stopped / starting / running / stopping / crashed / backoff (empty: not known yet).
    pub status: String,
    pub pid: Option<u64>,
    pub players: u64,
    pub restart_in: Option<u64>,
}

impl SrvStatus {
    /// A process runs, or a restart after a crash is pending: the header offers Stop / Kill, not Start.
    pub fn alive(&self) -> bool {
        matches!(self.status.as_str(), "starting" | "running" | "stopping" | "backoff")
    }

    pub fn from_json(v: &Value) -> SrvStatus {
        let v = if v["status"].is_object() { &v["status"] } else { v };
        SrvStatus { status: v["status"].as_str().unwrap_or("").to_string(), pid: v["pid"].as_u64(), players: v["players"].as_u64().unwrap_or(0), restart_in: v["restart_in"].as_u64() }
    }
}

pub struct RemoteServer {
    pub name: String,
    /// What the Console and Players tabs read; fed by the console stream.
    pub console: Arc<Mutex<Console>>,
    status: Mutex<SrvStatus>,
    /// The next console line number wanted (`since_seq` after a reconnect).
    next_seq: AtomicU64,
    subscribed_once: AtomicBool,
}

impl RemoteServer {
    fn new(name: &str) -> Self {
        RemoteServer { name: name.to_string(), console: Arc::new(Mutex::new(Console::default())), status: Mutex::new(SrvStatus::default()), next_seq: AtomicU64::new(0), subscribed_once: AtomicBool::new(false) }
    }

    pub fn status(&self) -> SrvStatus {
        lock(&self.status).clone()
    }

    fn set_status(&self, s: SrvStatus) {
        // (the banner may be older than the ring: "running" is what says the server accepts players)
        let mut c = lock(&self.console);
        match s.status.as_str() {
            "running" => c.ready = true,
            "starting" | "stopped" | "crashed" => c.ready = false,
            _ => {}
        }
        drop(c);
        *lock(&self.status) = s;
    }
}

/// Timings of the link; the tests shorten them.
#[derive(Clone, Debug)]
pub struct Timing {
    pub backoff: Vec<Duration>,
    /// Local edits are looked for this often.
    pub push_every: Duration,
    /// The host's copies of the mirrored files are read this often.
    pub pull_every: Duration,
    pub list_every: Duration,
    pub request_timeout: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        let s = Duration::from_secs;
        Timing { backoff: vec![s(1), s(2), s(5), s(10), s(30)], push_every: Duration::from_millis(400), pull_every: s(4), list_every: s(5), request_timeout: s(15) }
    }
}

pub struct HostLink {
    pub entry: HostEntry,
    key: Keypair,
    host_dir: PathBuf,
    opts: Options,
    timing: Timing,
    pc_name: String,
    state: Mutex<LinkState>,
    info: Mutex<Option<HelloInfo>>,
    conn: Mutex<Option<Arc<SharedConn>>>,
    servers: Mutex<BTreeMap<String, Arc<RemoteServer>>>,
    /// Per server: files with edits the host does not have yet.
    pending: Mutex<BTreeMap<String, usize>>,
    notes: Mutex<Notes>,
    /// Server names of the host that were refused (not a plain name), noted once each.
    refused_names: Mutex<HashSet<String>>,
    stop: AtomicBool,
    /// Bumped at every session; the console pumps of an older one end.
    generation: AtomicU64,
    wake: (Mutex<bool>, Condvar),
    repaint: Arc<dyn Fn() + Send + Sync>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl HostLink {
    /// Starts the link thread. `host_dir` = `<data>/remote/<id>` (the mirror's cache folders live under it, one per server).
    pub fn start(entry: HostEntry, key: Keypair, host_dir: PathBuf, pc_name: String, opts: Options, timing: Timing, repaint: Arc<dyn Fn() + Send + Sync>) -> Arc<HostLink> {
        let link = Arc::new(HostLink {
            entry,
            key,
            host_dir,
            opts,
            timing,
            pc_name,
            state: Mutex::new(LinkState::Connecting),
            info: Mutex::new(None),
            conn: Mutex::new(None),
            servers: Mutex::new(BTreeMap::new()),
            pending: Mutex::new(BTreeMap::new()),
            notes: Mutex::new(Vec::new()),
            refused_names: Mutex::new(HashSet::new()),
            stop: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            wake: (Mutex::new(false), Condvar::new()),
            repaint,
        });
        let me = link.clone();
        let _ = std::thread::Builder::new().name(format!("remote-host-{}", link.entry.id)).spawn(move || me.run());
        link
    }

    pub fn state(&self) -> LinkState {
        lock(&self.state).clone()
    }

    pub fn connected(&self) -> bool {
        matches!(self.state(), LinkState::Connected)
    }

    pub fn info(&self) -> Option<HelloInfo> {
        lock(&self.info).clone()
    }

    pub fn servers(&self) -> Vec<Arc<RemoteServer>> {
        lock(&self.servers).values().cloned().collect()
    }

    pub fn server(&self, name: &str) -> Option<Arc<RemoteServer>> {
        lock(&self.servers).get(name).cloned()
    }

    /// The mirror's cache folder of a server (what `ProfileView` loads).
    /// `None` for a name that is not a plain server name: the names come from the host, so a `..\x` or `C:\x` must never become a local path.
    pub fn cache_dir(&self, server: &str) -> Option<PathBuf> {
        mc_host::profiles::valid_name(server).ok()?;
        Some(self.host_dir.join(server))
    }

    /// Files of `server` with edits the host does not have yet (saved while offline, or not pushed yet).
    pub fn pending_edits(&self, server: &str) -> usize {
        lock(&self.pending).get(server).copied().unwrap_or(0)
    }

    /// Messages for the status line (a refused edit, a failed button), taken once.
    pub fn take_notes(&self) -> Notes {
        std::mem::take(&mut *lock(&self.notes))
    }

    pub fn note(&self, ok: bool, text: String) {
        lock(&self.notes).push((ok, text));
        (self.repaint)();
    }

    /// Retry at once (the Host tab's button).
    pub fn reconnect_now(&self) {
        *lock(&self.wake.0) = true;
        self.wake.1.notify_all();
    }

    /// Ends the link thread and the connection (the Manager closes, or the host is removed). The host's servers keep running.
    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(c) = lock(&self.conn).take() {
            c.close();
        }
        self.wake.1.notify_all();
    }

    /// The current session's connection (none while the host is offline); the Files page asks again for every operation.
    pub(crate) fn conn(&self) -> Option<Arc<SharedConn>> {
        lock(&self.conn).clone()
    }

    /// The open session, for the pages' own requests and transfers (RM-7); `None` while the host is unreachable.
    pub fn connection(&self) -> Option<Arc<SharedConn>> {
        self.conn()
    }

    /// Asks the window to redraw (a background job moved on).
    pub fn repaint(&self) {
        (self.repaint)();
    }

    /// A button: sends `op` and tells the status line when it is refused. Nothing happens while the host is unreachable.
    pub fn call(self: &Arc<Self>, op: &str, args: Value, what: &str) {
        let Some(conn) = self.conn() else {
            self.note(false, format!("Cannot {what}: {} is not connected.", self.entry.name));
            return;
        };
        let pending = conn.request(op, args);
        let (me, what) = (self.clone(), what.to_string());
        let _ = std::thread::Builder::new().name("remote-call".into()).spawn(move || match pending.wait(me.timing.request_timeout) {
            Ok(_) => (me.repaint)(),
            Err(Error::Remote { code, msg }) => me.note(false, format!("Could not {what}: {msg} ({code})")),
            Err(e) => me.note(false, format!("Could not {what}: {e}")),
        });
    }

    /// A console command line.
    pub fn send_command(self: &Arc<Self>, server: &str, line: &str) {
        self.call("server.command", json!({"server": server, "line": line}), "send the command");
    }

    /// The agent unpairs this PC. `Err` = offline or refused (the caller then only forgets the host locally).
    pub fn unpair_self(&self) -> Result<(), String> {
        let conn = self.conn().ok_or("not connected")?;
        conn.request("pair.remove", json!({"name": "self"})).wait(self.timing.request_timeout.min(Duration::from_secs(5))).map(|_| ()).map_err(|e| e.to_string())
    }

    // ---- the link thread ----

    fn run(self: Arc<Self>) {
        let mut mirrors: BTreeMap<String, Mirror> = BTreeMap::new();
        let mut failures = 0u32;
        while !self.stop.load(Ordering::SeqCst) {
            if failures == 0 {
                *lock(&self.state) = LinkState::Connecting;
                (self.repaint)();
            }
            let permanent = match self.connect() {
                Ok(conn) => {
                    let conn = Arc::new(SharedConn::new(conn));
                    let outcome = self.session(&conn, &mut mirrors);
                    conn.close();
                    *lock(&self.conn) = None;
                    self.generation.fetch_add(1, Ordering::SeqCst);
                    match outcome {
                        SessionEnd::Stop => break,
                        SessionEnd::Lost(why) => {
                            failures = 1;
                            self.set_reconnecting(failures, why);
                            None
                        }
                        SessionEnd::Failed(why) => {
                            failures = failures.max(1);
                            Some(why)
                        }
                    }
                }
                Err(e) => {
                    failures += 1;
                    match classify(&e) {
                        Some(why) => Some(why),
                        None => {
                            self.set_reconnecting(failures, e.to_string());
                            None
                        }
                    }
                }
            };
            if let Some(why) = permanent {
                *lock(&self.state) = LinkState::Failed(why);
                (self.repaint)();
            }
            if self.stop.load(Ordering::SeqCst) {
                break;
            }
            let delay = if permanent_state(&self.state()) { Duration::from_secs(30) } else { self.delay(failures) };
            self.sleep(delay);
        }
    }

    fn delay(&self, failures: u32) -> Duration {
        let i = (failures.saturating_sub(1) as usize).min(self.timing.backoff.len().saturating_sub(1));
        self.timing.backoff.get(i).copied().unwrap_or(Duration::from_secs(30))
    }

    fn set_reconnecting(&self, attempt: u32, reason: String) {
        let retry_in = self.delay(attempt).as_secs();
        *lock(&self.state) = LinkState::Reconnecting { attempt, reason, retry_in };
        (self.repaint)();
    }

    /// Waits `d`, or until "reconnect now" / shutdown.
    fn sleep(&self, d: Duration) {
        let (m, cv) = &self.wake;
        let mut g = lock(m);
        let end = Instant::now() + d;
        while !*g && !self.stop.load(Ordering::SeqCst) {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            g = cv.wait_timeout(g, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        *g = false;
    }

    fn connect(&self) -> Result<Conn, Error> {
        let addr = self.entry.resolve().map_err(Error::Io)?;
        let pubkey = self.entry.agent_key().ok_or_else(|| Error::Protocol("the stored key of the host is damaged".into()))?;
        Conn::connect_with(addr, &self.key, &pubkey, &self.opts)
    }

    fn session(self: &Arc<Self>, conn: &Arc<SharedConn>, mirrors: &mut BTreeMap<String, Mirror>) -> SessionEnd {
        let t = self.timing.request_timeout;
        let hello = match conn.request("hello", json!({"pc_name": self.pc_name})).wait(t) {
            Ok(v) => v,
            Err(Error::Remote { code, msg }) => return SessionEnd::Failed(format!("the host refused hello: {msg} ({code})")),
            Err(e) => return SessionEnd::Lost(e.to_string()),
        };
        *lock(&self.info) = Some(HelloInfo {
            agent_version: hello["agent_version"].as_str().unwrap_or("").to_string(),
            build_version: hello["build_version"].as_str().unwrap_or("").to_string(),
            caps: hello["caps"].as_array().map(|a| a.iter().filter_map(|c| c.as_str().map(String::from)).collect()).unwrap_or_default(),
            fingerprint: hello["fingerprint"].as_str().unwrap_or("").to_string(),
        });
        let generation = self.generation.load(Ordering::SeqCst);
        *lock(&self.conn) = Some(conn.clone());
        let mut pumped = HashSet::new();
        self.sync_servers(conn, &hello["servers"], generation, &mut pumped, mirrors);
        // the mirror's first pull is part of connecting: the pages show the host's files when they open
        let mut notes = Vec::new();
        for m in mirrors.values_mut() {
            if let Err(e) = m.pull_all(conn, &mut notes) {
                if connection_lost(&e) {
                    return SessionEnd::Lost(e.to_string());
                }
            }
        }
        self.flush_notes(notes);
        self.refresh_pending(mirrors);
        *lock(&self.state) = LinkState::Connected;
        (self.repaint)();

        let (mut last_list, mut last_push, mut last_pull) = (Instant::now(), Instant::now(), Instant::now());
        loop {
            if self.stop.load(Ordering::SeqCst) {
                return SessionEnd::Stop;
            }
            if conn.is_closed() {
                return SessionEnd::Lost("the connection was closed".into());
            }
            for _ in 0..200 {
                match conn.next_event() {
                    Ok(Some(ev)) => self.on_event(&ev),
                    Ok(None) => break,
                    Err(()) => return SessionEnd::Lost("the connection was closed".into()),
                }
            }
            if last_list.elapsed() >= self.timing.list_every {
                last_list = Instant::now();
                match conn.request("server.list", json!({})).wait(t) {
                    Ok(v) => {
                        self.sync_servers(conn, &v["servers"], generation, &mut pumped, mirrors);
                    }
                    Err(Error::Remote { .. }) => {}
                    Err(e) => return SessionEnd::Lost(e.to_string()),
                }
            }
            let mut notes = Vec::new();
            if last_push.elapsed() >= self.timing.push_every {
                last_push = Instant::now();
                for m in mirrors.values_mut() {
                    if m.needs_base() {
                        if let Err(e) = m.pull_all(conn, &mut notes) {
                            if connection_lost(&e) {
                                return SessionEnd::Lost(e.to_string());
                            }
                        }
                    }
                    if let Err(e) = m.push_all(conn, &mut notes) {
                        if connection_lost(&e) {
                            return SessionEnd::Lost(e.to_string());
                        }
                    }
                }
                self.refresh_pending(mirrors);
            }
            if last_pull.elapsed() >= self.timing.pull_every {
                last_pull = Instant::now();
                for m in mirrors.values_mut() {
                    if let Err(e) = m.pull_all(conn, &mut notes) {
                        if connection_lost(&e) {
                            return SessionEnd::Lost(e.to_string());
                        }
                    }
                }
                self.refresh_pending(mirrors);
            }
            self.flush_notes(notes);
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    fn flush_notes(&self, notes: Notes) {
        if !notes.is_empty() {
            lock(&self.notes).extend(notes);
            (self.repaint)();
        }
    }

    fn refresh_pending(&self, mirrors: &BTreeMap<String, Mirror>) {
        *lock(&self.pending) = mirrors.iter().map(|(n, m)| (n.clone(), m.pending())).collect();
    }

    fn on_event(&self, ev: &Value) {
        if ev["t"] == "status" {
            if let Some(name) = ev["server"].as_str() {
                if let Some(s) = self.server(name) {
                    s.set_status(SrvStatus::from_json(ev));
                    (self.repaint)();
                }
            }
        }
    }

    /// Makes the server list of the host the one shown; a console pump and a mirror for each server this session has not seen yet.
    pub(super) fn sync_servers(self: &Arc<Self>, conn: &Arc<SharedConn>, list: &Value, generation: u64, pumped: &mut HashSet<String>, mirrors: &mut BTreeMap<String, Mirror>) {
        let Some(list) = list.as_array() else { return };
        let mut names = Vec::new();
        for item in list {
            let Some(name) = item["name"].as_str() else { continue };
            let Some(dir) = self.cache_dir(name) else {
                if lock(&self.refused_names).insert(name.to_string()) {
                    self.note(false, format!("{} listed a server named {:?}: not a plain name, so it is ignored.", self.entry.name, name));
                }
                continue;
            };
            names.push(name.to_string());
            let srv = lock(&self.servers).entry(name.to_string()).or_insert_with(|| Arc::new(RemoteServer::new(name))).clone();
            if let Some(st) = item["status"].as_str() {
                let mut cur = srv.status();
                if cur.status != st {
                    cur.status = st.to_string();
                    srv.set_status(cur);
                }
            }
            mirrors.entry(name.to_string()).or_insert_with(|| Mirror::new(name, dir));
            if pumped.insert(name.to_string()) {
                let (me, conn, srv) = (self.clone(), conn.clone(), srv.clone());
                let _ = std::thread::Builder::new().name(format!("remote-console-{name}")).spawn(move || me.pump(&conn, &srv, generation));
            }
        }
        // a server that is gone from the host (deleted there) leaves the list
        lock(&self.servers).retain(|n, _| names.contains(n));
        (self.repaint)();
    }

    /// One server's console stream of this session: lines into its `Console`, status EVENTs into its status.
    fn pump(&self, conn: &SharedConn, srv: &RemoteServer, generation: u64) {
        let resumed = srv.subscribed_once.swap(true, Ordering::SeqCst);
        let mut args = json!({"server": srv.name});
        if resumed {
            args["since_seq"] = json!(srv.next_seq.load(Ordering::SeqCst));
        }
        let Ok(stream) = conn.open("console.subscribe", args) else { return };
        match stream.recv_timeout(self.timing.request_timeout) {
            Ok(Some(Inbound::Res { value, more: true })) => {
                srv.set_status(SrvStatus::from_json(&value));
                let (missed, reset) = (value["missed"].as_u64().unwrap_or(0), value["reset"].as_bool().unwrap_or(false));
                let mut c = lock(&srv.console);
                if reset && resumed {
                    c.push("--- the agent was restarted: the earlier console lines are gone ---", Some(Level::System));
                } else if missed > 0 && resumed {
                    c.push(&format!("--- {missed} lines missed while disconnected ---"), Some(Level::System));
                }
            }
            _ => return,
        }
        while !self.stop.load(Ordering::SeqCst) && self.generation.load(Ordering::SeqCst) == generation {
            match stream.recv_timeout(Duration::from_millis(200)) {
                Ok(None) => {}
                Ok(Some(Inbound::Event(v))) => {
                    match v["t"].as_str() {
                        Some("line") => push_line(srv, &v),
                        Some("status") => srv.set_status(SrvStatus::from_json(&v)),
                        _ => {}
                    }
                    (self.repaint)();
                }
                Ok(Some(Inbound::Cancel | Inbound::Res { .. } | Inbound::End(_))) | Err(_) => break,
                Ok(Some(Inbound::Data(_))) => {}
            }
        }
    }
}

enum SessionEnd {
    Stop,
    /// The connection dropped: reconnect with backoff.
    Lost(String),
    /// The host answered but refused: shown as failed, tried again every 30 s.
    Failed(String),
}

fn permanent_state(s: &LinkState) -> bool {
    matches!(s, LinkState::Failed(_))
}

/// `Some(reason)` for errors that retrying alone does not cure.
fn classify(e: &Error) -> Option<String> {
    match e {
        Error::Rejected => Some("This PC is not (or no longer) paired with the host, or the host's key changed. Unpair this host and add it again with a new pair code.".into()),
        Error::Refused(text) => Some(text.clone()),
        Error::Version { min, .. } if *min > OUR_PROTOCOL => Some("The agent needs a newer Server Manager.".into()),
        Error::Version { .. } => Some("The agent is too old for this Server Manager: update the agent.".into()),
        _ => None,
    }
}

fn level_of(s: &str) -> Level {
    match s {
        "warn" => Level::Warn,
        "error" => Level::Error,
        "echo" => Level::Echo,
        "system" => Level::System,
        _ => Level::Info,
    }
}

/// `2026-11-26 16:24:05`.
pub fn parse_stamp(s: &str) -> Option<LogStamp> {
    let (d, t) = s.split_once(' ')?;
    let mut di = d.split('-');
    let mut ti = t.split(':');
    Some(LogStamp {
        year: di.next()?.parse().ok()?,
        month: di.next()?.parse().ok()?,
        day: di.next()?.parse().ok()?,
        hour: ti.next()?.parse().ok()?,
        minute: ti.next()?.parse().ok()?,
        second: ti.next()?.parse().ok()?,
    })
}

fn push_line(srv: &RemoteServer, v: &Value) {
    let (Some(text), Some(seq)) = (v["text"].as_str(), v["seq"].as_u64()) else { return };
    let stamp = v["stamp"].as_str().and_then(parse_stamp);
    {
        let mut c = lock(&srv.console);
        c.push_at(text, Some(level_of(v["level"].as_str().unwrap_or("info"))), stamp.unwrap_or_else(LogStamp::now));
        // (the host's own time and whether it was exact, instead of the receive time `push_at` took)
        if let (Some(stamp), Some(l)) = (stamp, c.lines.back_mut()) {
            l.time = LineTime { stamp, approx: v["approx"].as_bool().unwrap_or(false) };
        }
    }
    srv.next_seq.store(seq + 1, Ordering::SeqCst);
}
