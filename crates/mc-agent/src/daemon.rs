//! The daemon (`mc-agent run`): the key, the listener with its `mc_remote::Acceptor`, the policy over the state files, the supervisor, the op
//! dispatcher and the status broadcast. [`Daemon::start`] is what the tests use (port 0, a temp root); [`run`] adds the signals and the root check.

use crate::ops::{self, Ctx, Dispatcher};
use crate::state::{self, AgentConfig, FilePolicy, Paths};
use crate::supervisor::{Supervisor, Timing};
use mc_remote::{fingerprint, Acceptor, Keypair, Options};
use std::net::{SocketAddr, TcpListener, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

pub struct DaemonOptions {
    pub root: PathBuf,
    /// Overrides `config.json` (tests: 0 = any free port).
    pub port: Option<u16>,
    pub bind: Option<String>,
    pub timing: Timing,
    pub remote: Options,
    /// How often the pair-code file is re-read (the plan: 2 s).
    pub policy_poll: Duration,
    /// Tests: run this program instead of `builds/current/mc_serve`.
    pub serve_override: Option<PathBuf>,
    /// Start the servers of `start_at_boot && desired_running`.
    pub boot: bool,
    /// Run the backup schedule (RM-3); tests turn it off and call `backup::tick` with a time of their own.
    pub schedule: bool,
    /// RM-7: the key updates are checked against (default: the build's embedded one; tests use a throwaway key).
    pub update_key: Option<[u8; 32]>,
    pub update_stop_wait: Duration,
    pub update_start_wait: Duration,
}

impl DaemonOptions {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        DaemonOptions { root: root.into(), port: None, bind: None, timing: Timing::default(), remote: Options::default(), policy_poll: Duration::from_secs(2), serve_override: None, boot: true, schedule: true, update_key: mc_update::embedded_pubkey(), update_stop_wait: Duration::from_secs(300), update_start_wait: Duration::from_secs(180) }
    }
}

/// L3: how often the sweep runs, and how old (mtime) a leftover must be.
pub const SWEEP_EVERY: Duration = Duration::from_secs(24 * 3600);
pub const STALE_AFTER: Duration = Duration::from_secs(7 * 86_400);

/// Deletes the `*.mcpart` files of cancelled uploads under `servers/` and `backups/` and every file of `state/incoming/` that was not
/// written for `older_than` (an upload that is still going keeps its mtime fresh). Links are not followed. Returns how many it deleted.
pub fn sweep_stale(paths: &Paths, older_than: Duration) -> usize {
    fn old(m: &std::fs::Metadata, older_than: Duration) -> bool {
        m.modified().ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d > older_than)
    }
    fn walk(dir: &std::path::Path, parts_only: bool, older_than: Duration, n: &mut usize) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let Ok(t) = e.file_type() else { continue };
            let path = e.path();
            if t.is_dir() {
                walk(&path, parts_only, older_than, n);
            } else if t.is_file() && (!parts_only || path.extension().is_some_and(|x| x == "mcpart")) && e.metadata().is_ok_and(|m| old(&m, older_than)) && std::fs::remove_file(&path).is_ok() {
                *n += 1;
            }
        }
    }
    let mut n = 0;
    walk(&paths.servers(), true, older_than, &mut n);
    walk(&paths.backups(), true, older_than, &mut n);
    walk(&paths.incoming(), false, older_than, &mut n);
    n
}

/// M4: a status EVENT to every paired connection. The list is copied first, so `ctx.conns` is not held while sending, and a peer whose queue
/// is full (it does not read) misses the event instead of holding up the status thread and with it every other PC (`hello` / `server.status`
/// bring a PC back in step).
pub fn broadcast_status(ctx: &Ctx, ev: &serde_json::Value) {
    let list: Vec<mc_remote::ConnHandle> = {
        let mut conns = ctx.conns.lock().unwrap_or_else(|e| e.into_inner());
        conns.retain(|c| !c.is_closed());
        conns.clone()
    };
    for c in list {
        if c.mode() == mc_remote::Mode::Session || ctx.policy.paired.is_paired(c.peer_key()) {
            let _ = c.try_event(ev);
        }
    }
}

pub struct Daemon {
    pub addr: SocketAddr,
    pub fingerprint: String,
    pub public_key: [u8; 32],
    pub ctx: Arc<Ctx>,
    stop: Arc<AtomicBool>,
    threads: Mutex<Vec<JoinHandle<()>>>,
    down: AtomicBool,
}

impl Daemon {
    pub fn start(opts: DaemonOptions) -> Result<Daemon, String> {
        let paths = Paths::new(&opts.root);
        paths.ensure_dirs().map_err(|e| format!("{}: {e}", paths.root.display()))?;
        let key = Keypair::load_or_create(&paths.key()).map_err(|e| format!("{}: {e}", paths.key().display()))?;
        let mut config = AgentConfig::load(&paths);
        if let Some(p) = opts.port {
            config.port = p;
        }
        if let Some(b) = &opts.bind {
            config.bind = b.clone();
        }
        let addr = (config.bind.as_str(), config.port).to_socket_addrs().map_err(|e| format!("bad address {}:{}: {e}", config.bind, config.port))?.next().ok_or("bad address")?;
        // The default bind (every address): IPv6 as well as IPv4, so a host that is only reachable over IPv6 (or a user who types the IPv6 address
        // `install` prints) connects too. `::` takes IPv4 as well on a normal Linux; with net.ipv6.bindv6only=1 IPv4 needs a socket of its own; a
        // machine without IPv6 gets the plain IPv4 socket.
        let mut extra: Vec<TcpListener> = Vec::new();
        let listener = if config.bind == "0.0.0.0" && config.port != 0 {
            match TcpListener::bind(("::", config.port)) {
                Ok(l6) => {
                    if let Ok(l4) = TcpListener::bind(("0.0.0.0", config.port)) {
                        extra.push(l4);
                    }
                    l6
                }
                Err(_) => TcpListener::bind(addr).map_err(|e| format!("cannot listen on {addr}: {e}"))?,
            }
        } else {
            TcpListener::bind(addr).map_err(|e| format!("cannot listen on {addr}: {e}"))?
        };
        let addr = listener.local_addr().map_err(|e| e.to_string())?;
        let public_key = *key.public();

        let policy = Arc::new(FilePolicy::new(&paths, opts.policy_poll));
        policy.set_remote_any(config.remote_any());
        let sup = Supervisor::new(paths.clone(), opts.timing, opts.serve_override);
        let table = ops::table();
        let ctx = Arc::new(Ctx { paths: paths.clone(), sup: sup.clone(), policy: policy.clone(), config, public_key, conns: Mutex::new(Vec::new()),
            caps: table.caps(),
            update_key: opts.update_key,
            update_stop_wait: opts.update_stop_wait,
            update_start_wait: opts.update_start_wait,
            update_lock: Mutex::new(()),
            restart: Arc::new(AtomicBool::new(false)),
        });
        let handler = Arc::new(Dispatcher::new(ctx.clone(), table));
        let acceptor = Acceptor::new(key, policy.clone(), opts.remote);
        let stop = Arc::new(AtomicBool::new(false));
        let mut threads = Vec::new();

        for l in extra {
            let (a, s2, h) = (acceptor.clone(), stop.clone(), handler.clone());
            threads.push(std::thread::Builder::new().name("mc-agent-accept4".into()).spawn(move || {
                let _ = a.serve(&l, h, &s2);
            }).map_err(|e| e.to_string())?);
        }
        let (a, s2, h) = (acceptor, stop.clone(), handler);
        threads.push(std::thread::Builder::new().name("mc-agent-accept".into()).spawn(move || {
            let _ = a.serve(&listener, h, &s2);
        }).map_err(|e| e.to_string())?);

        // the pair-code file is polled, and a dead code's file deleted, even when nobody connects
        let (p2, s2, every) = (policy.clone(), stop.clone(), opts.policy_poll.clamp(Duration::from_millis(20), Duration::from_secs(2)));
        threads.push(std::thread::Builder::new().name("mc-agent-policy".into()).spawn(move || {
            while !s2.load(Ordering::Relaxed) {
                p2.refresh();
                std::thread::sleep(every);
            }
        }).map_err(|e| e.to_string())?);

        // status changes go to every paired connection as a stream-0 EVENT
        let rx = sup.subscribe_status();
        let (c2, s2) = (ctx.clone(), stop.clone());
        threads.push(std::thread::Builder::new().name("mc-agent-status".into()).spawn(move || {
            while !s2.load(Ordering::Relaxed) {
                // (idle wakeups: a server that is paused for lack of players must leave the CPU asleep; 2 a second)
                if let Ok(ev) = rx.recv_timeout(Duration::from_millis(500)) {
                    broadcast_status(&c2, &ev);
                }
            }
        }).map_err(|e| e.to_string())?);

        if opts.schedule {
            let (c2, s2) = (ctx.clone(), stop.clone());
            threads.push(std::thread::Builder::new().name("mc-agent-backups".into()).spawn(move || {
                while !s2.load(Ordering::Relaxed) {
                    let now = state::now_unix();
                    crate::backup::tick(&c2, now, crate::backup::local_offset(now));
                    let end = std::time::Instant::now() + crate::backup::TICK;
                    // (parked, not polled: shutdown unparks the thread; one wakeup a second while idle)
                    while std::time::Instant::now() < end && !s2.load(Ordering::Relaxed) {
                        std::thread::park_timeout(Duration::from_secs(1));
                    }
                }
            }).map_err(|e| e.to_string())?);
        }

        if opts.schedule {
            // L3: leftovers of cancelled uploads go once a day (and at the start)
            let (p2, s2) = (paths.clone(), stop.clone());
            threads.push(std::thread::Builder::new().name("mc-agent-sweep".into()).spawn(move || {
                while !s2.load(Ordering::Relaxed) {
                    sweep_stale(&p2, STALE_AFTER);
                    let end = std::time::Instant::now() + SWEEP_EVERY;
                    while std::time::Instant::now() < end && !s2.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(200));
                    }
                }
            }).map_err(|e| e.to_string())?);
        }

        if opts.boot {
            sup.boot();
        }
        Ok(Daemon { addr, fingerprint: fingerprint(&public_key), public_key, ctx, stop, threads: Mutex::new(threads), down: AtomicBool::new(false) })
    }

    pub fn supervisor(&self) -> &Supervisor {
        &self.ctx.sup
    }

    pub fn paths(&self) -> &Paths {
        &self.ctx.paths
    }

    /// Stops accepting, stops every server gracefully (the plan's SIGTERM behaviour), closes the connections.
    pub fn shutdown(&self) {
        if self.down.swap(true, Ordering::SeqCst) {
            return;
        }
        self.stop.store(true, Ordering::Relaxed);
        self.ctx.sup.shutdown();
        for c in self.ctx.conns.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            c.close();
        }
        let threads: Vec<JoinHandle<()>> = std::mem::take(&mut *self.threads.lock().unwrap_or_else(|e| e.into_inner()));
        for t in &threads {
            t.thread().unpark();
        }
        for t in threads {
            let _ = t.join();
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.shutdown();
    }
}

// ---- `mc-agent run` ----

static TERM: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
extern "C" fn on_term(_: libc::c_int) {
    TERM.store(true, Ordering::SeqCst);
}

#[cfg(unix)]
fn install_signals() {
    // SAFETY: the handler only stores into an atomic (async-signal-safe).
    unsafe {
        libc::signal(libc::SIGTERM, on_term as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, on_term as *const () as libc::sighandler_t);
    }
}

#[cfg(not(unix))]
fn install_signals() {}

/// The unit's ExecStart: refuses to run as root (exit 2), runs until SIGTERM / SIGINT, then stops the servers and exits 0.
pub fn run(opts: DaemonOptions) -> i32 {
    if state::getuid() == 0 {
        eprintln!("mc-agent: refusing to run as root. The service runs as the '{}' user (`sudo mc-agent install` sets it up).", state::SERVICE_USER);
        return 2;
    }
    install_signals();
    // an agent that an update just installed and that keeps dying gives way to the old one (see update::trial_on_start)
    if crate::update::trial_on_start(&Paths::new(&opts.root)) {
        return crate::update::EXIT_RESTART;
    }
    let root = opts.root.clone();
    let d = match Daemon::start(opts) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("mc-agent: {e}");
            return 1;
        }
    };
    eprintln!("mc-agent {} listening on {} (fingerprint {})", env!("CARGO_PKG_VERSION"), d.addr, d.fingerprint);
    let started = std::time::Instant::now();
    let mut trial_cleared = false;
    while !TERM.load(Ordering::SeqCst) && !d.ctx.restart.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(500));
        if !trial_cleared && started.elapsed() >= crate::update::TRIAL_OK_AFTER {
            trial_cleared = true;
            crate::update::trial_ok(&Paths::new(&root));
        }
    }
    let restart = d.ctx.restart.load(Ordering::SeqCst) && !TERM.load(Ordering::SeqCst);
    eprintln!("mc-agent: stopping the servers...");
    d.shutdown();
    if restart {
        eprintln!("mc-agent: restarting to run the updated program");
        return crate::update::EXIT_RESTART;
    }
    0
}
