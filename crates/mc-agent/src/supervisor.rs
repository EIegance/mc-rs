//! Supervision of `mc_serve` (plan section 5): one thread per server runs a small state machine over
//! `mc_host::console::ServerProcess`; its output goes into a numbered ring (20 000 lines, `seq` never repeats while the agent runs).
//!
//! * Stop: `stop` on stdin; the process is never killed while it still prints: only after `Timing::stop_timeout` of silence, or by an
//!   explicit [`Supervisor::kill`].
//! * Auto-restart after a crash (an exit nobody asked for): 5 s, 10, 20, 40 ... capped at 300 s; the delay starts again after 10 minutes of
//!   uptime; 5 crashes within 15 minutes -> `crashed`, no more tries until Start (or the hourly retry, `ServerConfig::retry_crashed_hourly`).
//!   Status `backoff` carries `restart_in`.
//! * [`Supervisor::boot`] starts every server with `start_at_boot && desired_running`; [`Supervisor::shutdown`] stops all (SIGTERM).

use crate::state::{now_unix, Paths, ServerConfig};
use mc_host::console::{CommandSender, Level, ServerProcess};
use mc_host::layout::Layout;
use mc_host::profiles::{self, ProfileSettings};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Lines the ring keeps.
pub const RING_LINES: usize = 20_000;
/// Lines a new subscriber without `since_seq` gets.
pub const TAIL_LINES: usize = 2_000;

/// The plan's timings; [`Timing::fast`] shortens them for the tests.
#[derive(Clone, Debug)]
pub struct Timing {
    pub backoff_base: Duration,
    pub backoff_cap: Duration,
    /// A crash counts for this long.
    pub crash_window: Duration,
    pub max_crashes: usize,
    /// An uptime of this long forgets the earlier crashes.
    pub reset_after: Duration,
    /// Silence during a stop after which the process is killed.
    pub stop_timeout: Duration,
    /// SIGTERM: the longest wait for all servers to stop.
    pub shutdown_wait: Duration,
    /// How long after a process ended its last output lines are still collected.
    pub drain: Duration,
    /// The state machine's tick.
    pub tick: Duration,
    /// L5: a server that stays `crashed` is started again after this long (`ServerConfig::retry_crashed_hourly`).
    pub crash_retry: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            backoff_base: Duration::from_secs(5),
            backoff_cap: Duration::from_secs(300),
            crash_window: Duration::from_secs(15 * 60),
            max_crashes: 5,
            reset_after: Duration::from_secs(10 * 60),
            stop_timeout: mc_host::console::STOP_TIMEOUT,
            shutdown_wait: Duration::from_secs(240),
            drain: Duration::from_millis(150),
            tick: Duration::from_millis(50),
            crash_retry: Duration::from_secs(3600),
        }
    }
}

impl Timing {
    pub fn fast() -> Self {
        Timing {
            backoff_base: Duration::from_millis(100),
            backoff_cap: Duration::from_millis(400),
            crash_window: Duration::from_secs(60),
            max_crashes: 5,
            reset_after: Duration::from_secs(60),
            stop_timeout: Duration::from_secs(5),
            shutdown_wait: Duration::from_secs(20),
            drain: Duration::from_millis(100),
            tick: Duration::from_millis(10),
            crash_retry: Duration::from_secs(3600),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Stopped,
    Starting,
    Running,
    Stopping,
    Crashed,
    Backoff,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Stopped => "stopped",
            Status::Starting => "starting",
            Status::Running => "running",
            Status::Stopping => "stopping",
            Status::Crashed => "crashed",
            Status::Backoff => "backoff",
        }
    }
}

/// An op's refusal: one of the plan's error codes and a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupErr {
    pub code: &'static str,
    pub msg: String,
}

impl SupErr {
    pub fn new(code: &'static str, msg: impl Into<String>) -> Self {
        SupErr { code, msg: msg.into() }
    }
}

// ---- the ring ----

#[derive(Clone, Debug)]
pub struct Entry {
    pub seq: u64,
    pub text: String,
    pub level: &'static str,
    pub stamp: String,
    pub approx: bool,
}

impl Entry {
    /// The EVENT of a console line: `{"t":"line","seq","text","level","stamp","approx"}`.
    pub fn to_event(&self) -> Value {
        json!({"t": "line", "seq": self.seq, "text": self.text, "level": self.level, "stamp": self.stamp, "approx": self.approx})
    }
}

fn level_name(l: Level) -> &'static str {
    match l {
        Level::Info => "info",
        Level::Warn => "warn",
        Level::Error => "error",
        Level::Echo => "echo",
        Level::System => "system",
    }
}

#[derive(Default)]
struct RingInner {
    lines: VecDeque<Entry>,
    next_seq: u64,
    /// Bumped on every status change too (subscribers wake for it).
    version: u64,
}

/// The console lines of one server across restarts.
#[derive(Default)]
pub struct Ring {
    inner: Mutex<RingInner>,
    cv: Condvar,
}

/// What a subscriber gets: the lines from `first`, the next `seq` to ask for, how many lines it missed and whether its `since_seq` was from before
/// an agent restart.
pub struct Read {
    pub lines: Vec<Entry>,
    pub next_seq: u64,
    pub missed: u64,
    pub reset: bool,
}

impl Ring {
    fn lock(&self) -> MutexGuard<'_, RingInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn push(&self, text: &str, level: Level, stamp: String, approx: bool) {
        let mut g = self.lock();
        let seq = g.next_seq;
        g.next_seq += 1;
        g.lines.push_back(Entry { seq, text: text.to_string(), level: level_name(level), stamp, approx });
        while g.lines.len() > RING_LINES {
            g.lines.pop_front();
        }
        drop(g);
        self.cv.notify_all();
    }

    /// A line of the agent itself ("Server crashed, restarting in 5 s").
    pub fn push_system(&self, text: &str) {
        self.push(text, Level::System, mc_settings::logtime::LogStamp::now().full(), false);
    }

    pub fn next_seq(&self) -> u64 {
        self.lock().next_seq
    }

    /// Wakes the subscribers (a status change).
    pub fn poke(&self) {
        self.lock().version += 1;
        self.cv.notify_all();
    }

    /// The lines with `seq >= since` (at most `max`); `None`: the last [`TAIL_LINES`].
    pub fn read(&self, since: Option<u64>, max: usize) -> Read {
        let g = self.lock();
        let next = g.next_seq;
        let first = g.lines.front().map(|e| e.seq).unwrap_or(next);
        let (start, missed, reset) = match since {
            None => (next.saturating_sub(TAIL_LINES as u64).max(first), 0, false),
            Some(s) if s > next => (next.saturating_sub(TAIL_LINES as u64).max(first), 0, true),
            Some(s) if s < first => (first, first - s, false),
            Some(s) => (s, 0, false),
        };
        let skip = (start - first) as usize;
        let lines: Vec<Entry> = g.lines.iter().skip(skip).take(max).cloned().collect();
        Read { lines, next_seq: next, missed, reset }
    }

    /// Blocks until a line with `seq >= since` exists, the version changed from `version`, or `timeout` passed. Returns the current version.
    pub fn wait(&self, since: u64, version: u64, timeout: Duration) -> u64 {
        let g = self.lock();
        let (g, _) = self.cv.wait_timeout_while(g, timeout, |r| r.next_seq <= since && r.version == version).unwrap_or_else(|e| e.into_inner());
        g.version
    }

    pub fn version(&self) -> u64 {
        self.lock().version
    }
}

// ---- one server ----

struct St {
    status: Status,
    since: u64,
    proc: Option<ServerProcess>,
    /// When the exit of `proc` was noticed (its last lines are collected for `Timing::drain` more).
    exit_seen: Option<Instant>,
    stop_requested: bool,
    kill_requested: bool,
    restart_after: bool,
    start_requested: bool,
    crashes: VecDeque<Instant>,
    consecutive: u32,
    started_at: Option<Instant>,
    backoff_until: Option<Instant>,
    /// L5: when a `crashed` server is tried again (None: never, e.g. automatic restart is off).
    retry_at: Option<Instant>,
    /// `ServerProcess::console.total` already copied into the ring.
    drained: u64,
    joins: u64,
}

pub struct Server {
    pub name: String,
    st: Mutex<St>,
    wake: Condvar,
    pub ring: Ring,
    /// The thread has ended (shutdown).
    done: AtomicBool,
}

/// What `server.status` answers.
#[derive(Clone, Debug)]
pub struct StatusInfo {
    pub status: Status,
    pub pid: Option<u32>,
    pub since: u64,
    pub players: usize,
    pub restart_in: Option<f64>,
}

impl Server {
    fn lock(&self) -> MutexGuard<'_, St> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn status(&self) -> Status {
        self.lock().status
    }

    pub fn info(&self) -> StatusInfo {
        let g = self.lock();
        StatusInfo {
            status: g.status,
            pid: g.proc.as_ref().map(|p| p.pid()),
            since: g.since,
            players: g.proc.as_ref().map(|p| p.console.lock().map(|c| c.roster.players.len()).unwrap_or(0)).unwrap_or(0),
            restart_in: g.backoff_until.filter(|_| g.status == Status::Backoff).map(|t| t.saturating_duration_since(Instant::now()).as_secs_f64()),
        }
    }

    /// Players that joined since the agent started (for the backup rule "skipped when nobody played").
    pub fn joins(&self) -> u64 {
        self.lock().joins
    }

    /// The handle for save-off / save-all / save-on while the server runs (RM-3's backups).
    pub fn sender(&self) -> Option<CommandSender> {
        self.lock().proc.as_ref().map(|p| p.sender())
    }
}

pub fn status_json(name: &str, i: &StatusInfo) -> Value {
    json!({"t": "status", "server": name, "status": i.status.as_str(), "pid": i.pid, "since": i.since, "players": i.players, "restart_in": i.restart_in})
}

struct Inner {
    paths: Paths,
    timing: Timing,
    /// Tests: the program to run instead of `builds/current/mc_serve`.
    serve_override: Option<PathBuf>,
    servers: Mutex<HashMap<String, Arc<Server>>>,
    subs: Mutex<Vec<Sender<Value>>>,
    shutting_down: AtomicBool,
}

/// The supervisor of every server of the machine. Cheap to clone.
#[derive(Clone)]
pub struct Supervisor {
    inner: Arc<Inner>,
}

impl Supervisor {
    pub fn new(paths: Paths, timing: Timing, serve_override: Option<PathBuf>) -> Supervisor {
        Supervisor { inner: Arc::new(Inner { paths, timing, serve_override, servers: Mutex::new(HashMap::new()), subs: Mutex::new(Vec::new()), shutting_down: AtomicBool::new(false) }) }
    }

    pub fn paths(&self) -> &Paths {
        &self.inner.paths
    }

    /// The server folders (valid names only), sorted.
    pub fn names(&self) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(self.inner.paths.servers())
            .map(|rd| rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).filter_map(|e| e.file_name().into_string().ok()).filter(|n| profiles::valid_name(n).is_ok()).collect())
            .unwrap_or_default();
        v.sort();
        v
    }

    /// The server of this name (its folder must exist), started lazily with its thread.
    pub fn server(&self, name: &str) -> Result<Arc<Server>, SupErr> {
        profiles::valid_name(name).map_err(|m| SupErr::new("bad_path", m))?;
        if self.inner.shutting_down.load(Ordering::Relaxed) {
            return Err(SupErr::new("busy", "the agent is shutting down"));
        }
        let mut map = self.inner.servers.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = map.get(name) {
            return Ok(s.clone());
        }
        if !self.inner.paths.server_dir(name).is_dir() {
            return Err(SupErr::new("not_found", format!("no server named '{name}'")));
        }
        let s = Arc::new(Server {
            name: name.to_string(),
            st: Mutex::new(St {
                status: Status::Stopped,
                since: now_unix(),
                proc: None,
                exit_seen: None,
                stop_requested: false,
                kill_requested: false,
                restart_after: false,
                start_requested: false,
                crashes: VecDeque::new(),
                consecutive: 0,
                started_at: None,
                backoff_until: None,
                retry_at: None,
                drained: 0,
                joins: 0,
            }),
            wake: Condvar::new(),
            ring: Ring::default(),
            done: AtomicBool::new(false),
        });
        map.insert(name.to_string(), s.clone());
        let (inner, srv) = (self.inner.clone(), s.clone());
        std::thread::Builder::new().name(format!("mc-agent-server-{name}")).spawn(move || run_server(inner, srv)).map_err(|e| SupErr::new("io", e.to_string()))?;
        Ok(s)
    }

    /// A channel of status EVENTs (`status_json`) for every change of every server.
    pub fn subscribe_status(&self) -> Receiver<Value> {
        let (tx, rx) = channel();
        self.inner.subs.lock().unwrap_or_else(|e| e.into_inner()).push(tx);
        rx
    }

    /// A new, empty server folder; its port is the first free one from 25565 (not used by another server of this machine).
    pub fn create(&self, name: &str) -> Result<(), SupErr> {
        profiles::valid_name(name).map_err(|m| SupErr::new("bad_path", m))?;
        let paths = &self.inner.paths;
        let dir = profiles::create_empty(&paths.servers(), name).map_err(|m| if paths.server_dir(name).exists() { SupErr::new("exists", m) } else { SupErr::new("io", m) })?;
        let used: Vec<u16> = self.names().iter().filter(|n| n.as_str() != name).filter_map(|n| server_port(&paths.server_dir(n))).collect();
        let mut port = 25565u16;
        while used.contains(&port) {
            port += 1;
        }
        if let Ok(mut p) = mc_host::props::PropsFile::load(&dir.join("server.properties")) {
            p.set("server-port", &port.to_string());
            let _ = p.save(&dir.join("server.properties"));
        }
        ServerConfig::default().save(paths, name).map_err(|m| SupErr::new("io", m))?;
        Ok(())
    }

    fn persist_desired(&self, name: &str, desired: bool) {
        let mut c = ServerConfig::load(&self.inner.paths, name);
        if c.desired_running != desired {
            c.desired_running = desired;
            let _ = c.save(&self.inner.paths, name);
        }
    }

    /// Start (idempotent while starting / running). From `backoff` or `crashed` it starts at once and forgets the crash history.
    pub fn start(&self, name: &str) -> Result<(), SupErr> {
        let s = self.server(name)?;
        let mut g = s.lock();
        match g.status {
            Status::Starting | Status::Running => return Ok(()),
            Status::Stopping => return Err(SupErr::new("busy", "the server is stopping")),
            Status::Stopped | Status::Crashed | Status::Backoff => {}
        }
        g.start_requested = true;
        g.restart_after = false;
        g.crashes.clear();
        g.consecutive = 0;
        drop(g);
        self.persist_desired(name, true);
        s.wake.notify_all();
        Ok(())
    }

    /// A graceful stop (`stop` on the server's console); `desired_running` is cleared. Idempotent.
    pub fn stop(&self, name: &str) -> Result<(), SupErr> {
        self.stop_inner(name, true)
    }

    fn stop_inner(&self, name: &str, persist: bool) -> Result<(), SupErr> {
        let s = self.server(name)?;
        let mut g = s.lock();
        g.restart_after = false;
        g.start_requested = false;
        match g.status {
            Status::Starting | Status::Running => g.stop_requested = true,
            Status::Backoff | Status::Crashed => {
                g.backoff_until = None;
                set_status(&self.inner, &s, &mut g, Status::Stopped);
            }
            Status::Stopping | Status::Stopped => {}
        }
        drop(g);
        if persist {
            self.persist_desired(name, false);
        }
        s.wake.notify_all();
        Ok(())
    }

    /// A graceful stop that leaves `desired_running` as it is (an update stops the servers around a swap and starts them again).
    pub fn stop_keep_desired(&self, name: &str) -> Result<(), SupErr> {
        self.stop_inner(name, false)
    }

    /// Stop, then start again.
    pub fn restart(&self, name: &str) -> Result<(), SupErr> {
        let s = self.server(name)?;
        let g = s.lock();
        let running = matches!(g.status, Status::Starting | Status::Running | Status::Stopping);
        drop(g);
        if !running {
            return self.start(name);
        }
        let mut g = s.lock();
        if matches!(g.status, Status::Starting | Status::Running) {
            g.stop_requested = true;
        }
        g.restart_after = true;
        drop(g);
        self.persist_desired(name, true);
        s.wake.notify_all();
        Ok(())
    }

    /// Kills the process now (the user's answer to "it does not stop"). From `backoff` it cancels the restart.
    pub fn kill(&self, name: &str) -> Result<(), SupErr> {
        let s = self.server(name)?;
        let mut g = s.lock();
        if g.proc.is_some() {
            g.kill_requested = true;
            g.stop_requested = true;
            g.restart_after = false;
            drop(g);
            self.persist_desired(name, false);
        } else if g.status == Status::Backoff {
            g.backoff_until = None;
            set_status(&self.inner, &s, &mut g, Status::Stopped);
            drop(g);
            self.persist_desired(name, false);
        } else {
            return Err(SupErr::new("not_running", "the server is not running"));
        }
        s.wake.notify_all();
        Ok(())
    }

    /// A console command to the running server.
    pub fn command(&self, name: &str, line: &str) -> Result<(), SupErr> {
        let s = self.server(name)?;
        let sender = s.sender().ok_or_else(|| SupErr::new("not_running", "the server is not running"))?;
        if !sender.send(line) {
            return Err(SupErr::new("not_running", "the server is not running"));
        }
        s.wake.notify_all();
        Ok(())
    }

    pub fn sender(&self, name: &str) -> Option<CommandSender> {
        self.server(name).ok().and_then(|s| s.sender())
    }

    /// Daemon start: every server with `start_at_boot && desired_running` starts.
    pub fn boot(&self) {
        for name in self.names() {
            let c = ServerConfig::load(&self.inner.paths, &name);
            if c.start_at_boot && c.desired_running {
                let _ = self.start(&name);
            }
        }
    }

    /// SIGTERM: `stop` to every server (their `desired_running` stays, so the next boot starts them), wait up to `Timing::shutdown_wait`, then
    /// kill what is left. The server threads end.
    pub fn shutdown(&self) {
        let names: Vec<String> = self.inner.servers.lock().unwrap_or_else(|e| e.into_inner()).keys().cloned().collect();
        for n in &names {
            let _ = self.stop_inner(n, false);
        }
        self.inner.shutting_down.store(true, Ordering::Relaxed);
        let servers: Vec<Arc<Server>> = self.inner.servers.lock().unwrap_or_else(|e| e.into_inner()).values().cloned().collect();
        for s in &servers {
            s.wake.notify_all();
        }
        let end = Instant::now() + self.inner.timing.shutdown_wait;
        while Instant::now() < end && !servers.iter().all(|s| s.done.load(Ordering::Relaxed)) {
            std::thread::sleep(Duration::from_millis(20));
        }
        for s in &servers {
            if !s.done.load(Ordering::Relaxed) {
                s.lock().kill_requested = true;
                s.wake.notify_all();
            }
        }
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end && !servers.iter().all(|s| s.done.load(Ordering::Relaxed)) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// The `server-port` of a server folder, if its `server.properties` names a valid one.
pub fn server_port(dir: &std::path::Path) -> Option<u16> {
    mc_host::props::PropsFile::load(&dir.join("server.properties")).ok()?.get("server-port")?.trim().parse().ok()
}

fn set_status(inner: &Inner, s: &Server, g: &mut St, status: Status) {
    if g.status == status {
        return;
    }
    g.status = status;
    g.since = now_unix();
    let players = g.proc.as_ref().map(|p| p.console.lock().map(|c| c.roster.players.len()).unwrap_or(0)).unwrap_or(0);
    let info = StatusInfo {
        status,
        pid: g.proc.as_ref().map(|p| p.pid()),
        since: g.since,
        players,
        restart_in: g.backoff_until.filter(|_| status == Status::Backoff).map(|t| t.saturating_duration_since(Instant::now()).as_secs_f64()),
    };
    let ev = status_json(&s.name, &info);
    inner.subs.lock().unwrap_or_else(|e| e.into_inner()).retain(|tx| tx.send(ev.clone()).is_ok());
    s.ring.poke();
}

/// Copies the lines the process printed since the last call into the ring.
fn pump(s: &Server, g: &mut St) {
    let Some(p) = &g.proc else { return };
    let c = p.console.lock().unwrap_or_else(|e| e.into_inner());
    let new = c.total.saturating_sub(g.drained) as usize;
    if new == 0 {
        return;
    }
    let take = new.min(c.lines.len());
    let skipped = new - take;
    if skipped > 0 {
        s.ring.push_system(&format!("... {skipped} lines were dropped"));
    }
    let start = c.lines.len() - take;
    for line in c.lines.iter().skip(start) {
        if line.text.contains(" joined the game") {
            g.joins += 1;
        }
        s.ring.push(&line.text, line.level, line.time.stamp.full(), line.time.approx);
    }
    g.drained = c.total;
}

/// Server options that take a path: with them the server could write its files anywhere under the agent's root.
const PATH_FLAGS: [&str; 5] = ["--world", "--files", "--jar", "--upgrade-world", "--art-scan"];

/// L2: `Err` (the console line) when `extra_args` holds a path option or `level-name` is not a plain folder name.
fn server_paths_ok(extra_args: &str, level_name: &Option<String>) -> Result<(), String> {
    for a in mc_host::launch::split_args(extra_args) {
        let flag = a.split('=').next().unwrap_or("");
        if PATH_FLAGS.contains(&flag) {
            return Err(format!("the extra arguments hold {flag}, which names a folder: the agent starts the server in its own folder only. Remove it from the server's extra arguments."));
        }
    }
    if let Some(l) = level_name.as_deref().filter(|l| !l.is_empty()) {
        profiles::valid_world_folder(l).map_err(|m| format!("level-name '{l}' is not a folder name inside the server folder ({m})"))?;
    }
    Ok(())
}

/// L3: `server.log` (written with the `server-log-times` extension) is rotated at a server start when it is bigger than this.
pub const LOG_ROTATE_BYTES: u64 = 64 << 20;

/// Renames `log` to `<log>.1` (replacing an older one) when it is over `max` bytes; whether it did.
pub fn rotate_log(log: &std::path::Path, max: u64) -> bool {
    if !std::fs::metadata(log).is_ok_and(|m| m.is_file() && m.len() > max) {
        return false;
    }
    let mut old = log.as_os_str().to_owned();
    old.push(".1");
    std::fs::rename(log, PathBuf::from(old)).is_ok()
}

fn spawn_process(inner: &Inner, s: &Arc<Server>, g: &mut St) -> Result<(), String> {
    let paths = &inner.paths;
    if inner.serve_override.is_none() {
        // RM-7: a build recorded by `update.apply {when: next_start}` becomes `current` now
        if let Some(note) = crate::update::activate_pending(paths) {
            s.ring.push_system(&note);
        }
    }
    let serve = inner.serve_override.clone().unwrap_or_else(|| paths.current().join("mc_serve"));
    if !serve.is_file() {
        return Err(format!("no server build is installed ({} is missing): run `mc-agent install` or push an update", serve.display()));
    }
    let jar = paths.lang_jar();
    let layout = Layout {
        app_dir: paths.root.clone(),
        servers_dir: paths.servers(),
        backups_dir: paths.backups(),
        mc_serve: Some(serve),
        world_studio: None,
        jar: jar.is_file().then_some(jar),
    };
    let dir = paths.server_dir(&s.name);
    let settings = ProfileSettings::load(&dir);
    // L2: a paired PC writes manager.json and server.properties; they must not point the server outside its own folder
    server_paths_ok(&settings.extra_args, &mc_host::props::PropsFile::load(&dir.join("server.properties")).ok().and_then(|p| p.get("level-name").map(|s| s.trim().to_string())))?;
    if rotate_log(&dir.join("server.log"), LOG_ROTATE_BYTES) {
        s.ring.push_system("server.log was over 64 MiB: kept as server.log.1, a new server.log starts.");
    }
    let cmd = mc_host::launch::server_command(&layout, &dir, &settings)?;
    let srv = s.clone();
    let p = ServerProcess::spawn(cmd, move || srv.wake.notify_all())?;
    g.proc = Some(p);
    g.drained = 0;
    g.exit_seen = None;
    g.stop_requested = false;
    g.kill_requested = false;
    g.start_requested = false;
    g.started_at = Some(Instant::now());
    g.backoff_until = None;
    Ok(())
}

fn begin_start(inner: &Inner, s: &Arc<Server>, g: &mut St) {
    s.ring.push_system("Starting the server...");
    g.retry_at = None;
    match spawn_process(inner, s, g) {
        Ok(()) => set_status(inner, s, g, Status::Starting),
        Err(e) => {
            // a start that cannot even begin will not get better by retrying: no backoff loop
            s.ring.push_system(&format!("Could not start the server: {e}"));
            g.proc = None;
            g.retry_at = Some(Instant::now() + inner.timing.crash_retry);
            set_status(inner, s, g, Status::Crashed);
        }
    }
}

fn handle_exit(inner: &Inner, s: &Arc<Server>, g: &mut St) {
    let exit = g.proc.as_mut().and_then(|p| p.exit_text()).unwrap_or_default();
    g.proc = None;
    g.exit_seen = None;
    let shutting_down = inner.shutting_down.load(Ordering::Relaxed);
    if g.stop_requested || shutting_down {
        s.ring.push_system(&format!("The server stopped ({exit})."));
        g.stop_requested = false;
        g.kill_requested = false;
        set_status(inner, s, g, Status::Stopped);
        if g.restart_after && !shutting_down {
            g.restart_after = false;
            g.start_requested = true;
        }
        return;
    }
    // a crash: an exit nobody asked for
    let t = &inner.timing;
    let now = Instant::now();
    if g.started_at.is_some_and(|st| now.duration_since(st) >= t.reset_after) {
        g.crashes.clear();
        g.consecutive = 0;
    }
    g.crashes.push_back(now);
    while g.crashes.front().is_some_and(|c| now.duration_since(*c) > t.crash_window) {
        g.crashes.pop_front();
    }
    g.consecutive += 1;
    let auto = ServerConfig::load(&inner.paths, &s.name).auto_restart;
    if !auto || g.crashes.len() >= t.max_crashes {
        let why = if auto { format!("It crashed {} times within {} minutes: not restarting. Start it again when the cause is fixed.", g.crashes.len(), t.crash_window.as_secs() / 60) } else { "Automatic restart is off.".to_string() };
        s.ring.push_system(&format!("The server crashed ({exit}). {why}"));
        // L5: the crash-loop stop is tried again after an hour; with automatic restart off the user wants it to stay down
        g.retry_at = auto.then(|| now + t.crash_retry);
        set_status(inner, s, g, Status::Crashed);
    } else {
        let factor = 1u32 << (g.consecutive - 1).min(16);
        let delay = (t.backoff_base * factor).min(t.backoff_cap);
        g.backoff_until = Some(now + delay);
        s.ring.push_system(&format!("The server crashed ({exit}). Restarting in {:.0} s.", delay.as_secs_f64().max(0.0).ceil()));
        set_status(inner, s, g, Status::Backoff);
    }
}

fn step(inner: &Inner, s: &Arc<Server>, g: &mut St) {
    pump(s, g);
    if g.proc.is_some() {
        let running = g.proc.as_mut().is_some_and(|p| p.is_running());
        if !running {
            let seen = *g.exit_seen.get_or_insert_with(Instant::now);
            if seen.elapsed() >= inner.timing.drain {
                pump(s, g);
                handle_exit(inner, s, g);
            }
            return;
        }
        if g.status == Status::Starting && g.proc.as_ref().is_some_and(|p| p.console.lock().map(|c| c.ready).unwrap_or(false)) {
            set_status(inner, s, g, Status::Running);
        }
        if g.kill_requested {
            g.kill_requested = false;
            s.ring.push_system("Killing the server process.");
            if let Some(p) = g.proc.as_mut() {
                p.kill();
            }
            return;
        }
        if g.stop_requested && g.status != Status::Stopping {
            if let Some(p) = g.proc.as_mut() {
                p.request_stop();
            }
            set_status(inner, s, g, Status::Stopping);
        }
        if g.status == Status::Stopping {
            let limit = inner.timing.stop_timeout;
            if g.proc.as_mut().is_some_and(|p| p.stop_overdue_after(limit)) {
                s.ring.push_system(&format!("The server printed nothing for {:.1} s while stopping: killing it.", limit.as_secs_f64()));
                if let Some(p) = g.proc.as_mut() {
                    p.kill();
                }
            }
        }
        return;
    }
    match g.status {
        Status::Backoff => {
            if g.start_requested || g.backoff_until.is_some_and(|t| Instant::now() >= t) {
                begin_start(inner, s, g);
            }
        }
        Status::Crashed if g.retry_at.is_some_and(|t| Instant::now() >= t) && !g.start_requested && !inner.shutting_down.load(Ordering::Relaxed) => {
            if ServerConfig::load(&inner.paths, &s.name).retry_crashed_hourly {
                s.ring.push_system("Trying to start the crashed server again (once an hour).");
                g.crashes.clear();
                g.consecutive = 0;
                begin_start(inner, s, g);
            } else {
                g.retry_at = Some(Instant::now() + inner.timing.crash_retry);
            }
        }
        Status::Stopped | Status::Crashed if g.start_requested && !inner.shutting_down.load(Ordering::Relaxed) => begin_start(inner, s, g),
        _ => {}
    }
}

fn run_server(inner: Arc<Inner>, s: Arc<Server>) {
    loop {
        let mut g = s.lock();
        step(&inner, &s, &mut g);
        if inner.shutting_down.load(Ordering::Relaxed) && g.proc.is_none() {
            if g.status == Status::Backoff {
                set_status(&inner, &s, &mut g, Status::Stopped);
            }
            break;
        }
        // (a steady running server: its output wakes this thread, the 50 ms tick only polls for an exit; a paused server must not cost 20 wakeups a second)
        let steady = g.status == Status::Running && g.proc.is_some() && !g.stop_requested && !g.kill_requested;
        let wait = if steady { inner.timing.tick * 10 } else { inner.timing.tick };
        let (g, _) = s.wake.wait_timeout(g, wait).unwrap_or_else(|e| e.into_inner());
        drop(g);
    }
    s.done.store(true, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_numbers_lines_and_reports_what_a_late_reader_missed() {
        let r = Ring::default();
        for i in 0..5 {
            r.push(&format!("l{i}"), Level::Info, "t".into(), false);
        }
        let all = r.read(None, 100);
        assert_eq!((all.lines.len(), all.next_seq, all.missed, all.reset), (5, 5, 0, false));
        let from3 = r.read(Some(3), 100);
        assert_eq!(from3.lines.iter().map(|e| e.seq).collect::<Vec<_>>(), [3, 4]);
        // an agent restart: the client asks for a seq from the future
        let future = r.read(Some(50), 100);
        assert!(future.reset && future.lines.len() == 5);
        for i in 0..RING_LINES + 10 {
            r.push(&format!("m{i}"), Level::Info, "t".into(), false);
        }
        let late = r.read(Some(2), 10);
        assert!(late.missed > 0 && late.lines[0].seq == late.missed + 2, "the lines before the ring's start are reported missed");
        assert_eq!(r.read(None, usize::MAX).lines.len(), TAIL_LINES);
    }

    #[test]
    fn backoff_doubles_up_to_the_cap() {
        let t = Timing::default();
        let delays: Vec<u64> = (1..=8u32).map(|n| (t.backoff_base * (1u32 << (n - 1))).min(t.backoff_cap).as_secs()).collect();
        assert_eq!(delays, [5, 10, 20, 40, 80, 160, 300, 300]);
    }
}
