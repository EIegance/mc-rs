//! "Fly through" (WG-B6): the draft config on a throw-away world, joined by our own client in creative mode.
//!
//! 1. [`TempWorld::create`] writes a fresh folder: `world/` (a `level.dat` with the seed and the spawn at the picked point, and the
//!    `worldgen/` folder with the draft as its one, active version), `files/` (a `server.properties` that switches the worldgen
//!    extension on, creative, loopback, a free port) and `stats/`.
//! 2. [`run`] starts `mc_serve` there, waits for it to listen, starts `mc-client` joining it, and watches both. When the client
//!    ends (or the user presses Stop) the server is told to `stop`, and the folder is deleted unless "keep world" is ticked.
//!
//! The processes sit behind [`Spawner`] / [`Proc`] so the orchestration is tested with stubs (no window, no server).

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mc_core::level::NewLevel;
use mc_worldgen_config::{BaseKind, WorldgenConfig};

/// Where the player stands before the spawn search puts them on the surface (the server re-derives the height).
const SPAWN_Y: i32 = 64;
/// The line `mc_serve` prints when it accepts connections.
const READY_LINE: &str = "Listening on";

/// The `generatorName` a base is played with.
pub fn generator_name(base: BaseKind) -> &'static str {
    match base {
        BaseKind::VanillaDefault => "default",
        BaseKind::VanillaLargeBiomes => "largeBiomes",
        BaseKind::Vanilla11 => "default_1_1",
    }
}

/// What is shown of a fly-through, in the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Idle,
    /// What is being started ("Starting the server ...").
    Starting(String),
    Running,
    /// The client has ended, the server is being stopped.
    Stopping,
    /// Over. `kept` is the folder when "keep world" was ticked.
    Stopped { kept: Option<PathBuf> },
    Failed(String),
}

impl Status {
    pub fn active(&self) -> bool {
        matches!(self, Status::Starting(_) | Status::Running | Status::Stopping)
    }

    pub fn text(&self) -> String {
        match self {
            Status::Idle => String::new(),
            Status::Starting(what) => what.clone(),
            Status::Running => "Fly-through running: the game is open (close it to finish)".into(),
            Status::Stopping => "Stopping the server ...".into(),
            Status::Stopped { kept: None } => "Fly-through stopped, the throw-away world is deleted".into(),
            Status::Stopped { kept: Some(p) } => format!("Fly-through stopped, the world is kept in {}", p.display()),
            Status::Failed(e) => format!("Fly-through failed: {e}"),
        }
    }

    pub fn is_error(&self) -> bool {
        matches!(self, Status::Failed(_))
    }
}

/// The throw-away world folder.
#[derive(Clone, Debug)]
pub struct TempWorld {
    pub root: PathBuf,
    pub world: PathBuf,
    pub files: PathBuf,
    pub stats: PathBuf,
    pub port: u16,
}

/// What the world is made of: the draft, the preview's seed and the preview's selected block column.
pub struct Draft<'a> {
    pub cfg: &'a WorldgenConfig,
    pub seed: i64,
    pub spawn: (i32, i32),
    /// The 3D preview shows the deep layer: the world reaches down to -128, as the server's would with deep bounds.
    pub deep: bool,
    /// The server's `view-distance` for this world (the client's render distance cannot pass it): [`MIN_VIEW_DISTANCE`]..=[`MAX_VIEW_DISTANCE`].
    pub view_distance: i32,
}

/// The least `view-distance` the server runs with (`ChunkMap` refuses less).
pub const MIN_VIEW_DISTANCE: i32 = 3;
/// The most: the server's own limit (`mc_server::settings::MAX_VIEW_DISTANCE`, the render distance slider's end). Real chunks all the way: the far ring
/// (`max-lod-render-distance`) only sends chunks a save already holds, and a throw-away world holds none, so it would add nothing here.
pub const MAX_VIEW_DISTANCE: i32 = 80;
/// The fly-through's view distance when nothing else is known (vanilla's server default is 10, which capped the client's render distance).
pub const DEFAULT_VIEW_DISTANCE: i32 = 16;

/// `v` limited to what the server accepts.
pub fn clamp_view_distance(v: i32) -> i32 {
    v.clamp(MIN_VIEW_DISTANCE, MAX_VIEW_DISTANCE)
}

/// `render_distance=N` of a game folder's `rust-extensions.txt` (the client's saved render distance), if the file has the key.
pub fn saved_render_distance(game_dir: &Path) -> Option<i32> {
    let text = std::fs::read_to_string(game_dir.join("rust-extensions.txt")).ok()?;
    text.lines().filter(|l| !l.trim_start().starts_with('#')).find_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim() == "render_distance").then(|| v.trim().parse::<i32>().ok()).flatten()
    })
}

/// The view distance a fly-through starts with: 16, or the client's saved render distance when that is larger, limited to what the server accepts.
pub fn default_view_distance(saved_render_distance: Option<i32>) -> i32 {
    clamp_view_distance(saved_render_distance.unwrap_or(0).max(DEFAULT_VIEW_DISTANCE))
}

/// The game folder the fly-through's client runs in, so its options (render distance, keys, video settings) are kept from one fly-through to the next:
/// the launcher's Rust client folder (`<data>/client-rust`: `<install>/data` in an installed suite, else `run/` in the project) when it exists, else a
/// persistent folder of the studio (`studio_data/flythrough-client`), else one in the temp folder. Never a folder of the throw-away world.
pub fn pick_game_dir(root: Option<&Path>, studio_data: Option<&Path>, temp: &Path) -> PathBuf {
    if let Some(r) = root {
        let data = mc_update::suite::installed_data_dir(r).unwrap_or_else(|| r.join("run"));
        let launcher = data.join("client-rust");
        if launcher.is_dir() {
            return launcher;
        }
    }
    match studio_data {
        Some(d) => d.join("flythrough-client"),
        None => temp.join("mc-world-studio-flythrough-client"),
    }
}

/// [`pick_game_dir`] for this machine.
pub fn game_dir_for(root: Option<&Path>) -> PathBuf {
    let studio = crate::vkhost::Storage::path().and_then(|p| p.parent().map(Path::to_path_buf));
    pick_game_dir(root, studio.as_deref(), &std::env::temp_dir())
}

/// The view distance to start a fly-through with when the studio has no saved choice: [`default_view_distance`] of the client's saved render distance.
pub fn initial_view_distance() -> i32 {
    let root = crate::atlas3d::find_jar().as_deref().and_then(project_root);
    default_view_distance(saved_render_distance(&game_dir_for(root.as_deref())))
}

/// The marker a kept fly world carries: the sweep never removes a folder with it.
pub const KEEP_MARK: &str = "KEEP";

/// A temp folder older than this, of a process that is gone, is swept.
const STALE_AFTER: Duration = Duration::from_secs(86_400);

/// Whether a process with this id is running (Windows: it can be opened; elsewhere: it has a /proc entry).
#[cfg(windows)]
pub fn process_alive(pid: u32) -> bool {
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
        fn CloseHandle(h: *mut std::ffi::c_void) -> i32;
    }
    // SAFETY: plain Win32 calls; a handle opened here is closed here.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        CloseHandle(h);
        true
    }
}

/// Whether a process with this id is running (see the Windows version).
#[cfg(not(windows))]
pub fn process_alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

/// The process id a temp folder of ours was made by: `flythrough-<pid>-…` or `mc-studio-blend-<pid>-…`.
fn owner_pid(name: &str) -> Option<u32> {
    let rest = name.strip_prefix("flythrough-").or_else(|| name.strip_prefix("mc-studio-blend-"))?;
    rest.split('-').next()?.parse().ok()
}

/// Removes the folders of earlier runs that a crash or a kill left in `dir`: a `flythrough-` or `mc-studio-blend-` folder whose process is
/// gone, that was last written at least `older_than` ago and that is not a kept fly world ([`KEEP_MARK`]). Returns how many were removed.
pub fn sweep_stale_in(dir: &Path, older_than: Duration) -> usize {
    let Ok(rd) = std::fs::read_dir(dir) else { return 0 };
    let mut removed = 0;
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(pid) = owner_pid(&name) else { continue };
        let p = e.path();
        if !p.is_dir() || pid == std::process::id() || process_alive(pid) || p.join(KEEP_MARK).exists() {
            continue;
        }
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age >= older_than);
        if old && std::fs::remove_dir_all(&p).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// [`sweep_stale_in`] with the day's age.
pub fn sweep_stale(dir: &Path) -> usize {
    sweep_stale_in(dir, STALE_AFTER)
}

impl TempWorld {
    /// A fresh `flythrough-<pid>-<nanos>` folder under `parent`, ready for `mc_serve --world world --files files`.
    pub fn create(parent: &Path, draft: &Draft, port: u16) -> Result<TempWorld, String> {
        sweep_stale(parent);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let root = parent.join(format!("flythrough-{}-{nanos}", std::process::id()));
        let w = TempWorld { world: root.join("world"), files: root.join("files"), stats: root.join("stats"), root, port };
        let made = w.write(draft);
        if let Err(e) = made {
            w.remove();
            return Err(e);
        }
        Ok(w)
    }

    fn write(&self, draft: &Draft) -> Result<(), String> {
        let io = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
        for d in [&self.world, &self.files, &self.stats] {
            std::fs::create_dir_all(d).map_err(|e| io(d, e))?;
        }
        // the world is as tall (and as deep) as the preview makes it, as the server would make it for this config (a vanilla-bounds world would cut the
        // peaks at 256 and have no deep band)
        let bounds = mc_worldgen_config::WorldBounds { min_y: if draft.deep { -128 } else { 0 }, max_y: crate::gen3d::preview_top(&draft.cfg.gen) };
        // the draft is the world's one version, active from the first chunk
        mc_worldgen_config::store::WorldGenStore::create(&self.world, draft.cfg).map_err(|e| e.to_string())?;
        bounds.save(&self.world).map_err(|e| e.to_string())?;
        // level.dat: the preview's seed, the spawn at the picked point (the server puts the player on the surface within a few blocks)
        let name = generator_name(draft.cfg.base);
        let level = NewLevel {
            seed: draft.seed,
            generator_name: name.into(),
            generator_options: String::new(),
            game_type: 1,
            map_features: true,
            spawn: (draft.spawn.0, SPAWN_Y, draft.spawn.1),
            level_name: "Fly-through".into(),
            hardcore: false,
            allow_commands: true,
            last_played: 0,
            size_on_disk: 0,
        };
        let dat = self.world.join("level.dat");
        std::fs::write(&dat, level.to_bytes()).map_err(|e| io(&dat, e))?;
        let props = self.files.join("server.properties");
        std::fs::write(&props, self.properties(draft.seed, name, draft.view_distance)).map_err(|e| io(&props, e))?;
        Ok(())
    }

    /// `server.properties`: the worldgen extension on, creative, loopback, no monsters, a spawn area without protection.
    fn properties(&self, seed: i64, generator: &str, view_distance: i32) -> String {
        let level_type = generator.to_ascii_uppercase();
        format!(
            "# written by World Studio for a throw-away fly-through world\n\
             online-mode=false\n\
             server-ip=127.0.0.1\n\
             server-port={}\n\
             level-name=world\n\
             level-seed={seed}\n\
             level-type={level_type}\n\
             generate-structures=true\n\
             gamemode=1\n\
             force-gamemode=true\n\
             spawn-monsters=false\n\
             spawn-protection=0\n\
             allow-flight=true\n\
             max-players=2\n\
             view-distance={view_distance}\n\
             enable-query=false\n\
             enable-rcon=false\n\
             worldgen=true\n\
             worldgen-preset=vanilla\n",
            self.port,
            view_distance = clamp_view_distance(view_distance)
        )
    }

    /// Deletes the folder (a process that was just killed may hold a file a moment: it tries a few times). Only ever the
    /// `flythrough-` folder this struct made.
    pub fn remove(&self) -> bool {
        let named = self.root.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("flythrough-"));
        if !named {
            return false;
        }
        for _ in 0..20 {
            if !self.root.exists() || std::fs::remove_dir_all(&self.root).is_ok() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        !self.root.exists()
    }
}

/// A free loopback port (bound and released; another program could in theory take it before the server does).
pub fn free_port() -> Result<u16, String> {
    let l = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| format!("no free port: {e}"))?;
    l.local_addr().map(|a| a.port()).map_err(|e| e.to_string())
}

/// How a process ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exit {
    /// Exit code 0.
    pub ok: bool,
    pub text: String,
}

/// A running process, as the orchestration sees it.
pub trait Proc: Send {
    /// `Some` once the process has ended.
    fn exited(&mut self) -> Option<Exit>;
    fn kill(&mut self);
    /// What it printed so far (the tail).
    fn output(&self) -> String;
    fn send_line(&mut self, line: &str);
}

/// Starts the two programs.
pub trait Spawner: Send {
    fn server(&mut self, world: &TempWorld) -> Result<Box<dyn Proc>, String>;
    fn client(&mut self, world: &TempWorld) -> Result<Box<dyn Proc>, String>;
    /// The fly-through is over (both programs are stopped): remove what the session left outside its throw-away world.
    fn session_ended(&mut self, _world: &TempWorld) {}
}

/// The client builds distant terrain into `<game dir>/lodcache/127.0.0.1_<port>/`: a new folder for each run (the port is random), so it is deleted
/// when the run ends (the link-safe delete of the launcher's Terrain cache page; a link is never followed).
pub fn remove_session_cache(game_dir: &Path, port: u16) {
    let root = mc_core::lod_cache_admin::cache_root(game_dir);
    let server = format!("127.0.0.1_{port}");
    for e in mc_core::lod_cache_admin::list(&root).iter().filter(|e| e.server == server) {
        let _ = mc_core::lod_cache_admin::delete_entry(&root, e);
    }
}

/// Waits and limits of [`run`]; the tests use short ones.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    pub poll: Duration,
    /// How long the server may take to listen (a spawn area of a heavy config).
    pub server_ready: Duration,
    /// How long the server gets to save and stop after the `stop` line.
    pub stop_grace: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing { poll: Duration::from_millis(100), server_ready: Duration::from_secs(180), stop_grace: Duration::from_secs(20) }
    }
}

fn last_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(n)..].join(" / ")
}

fn set(status: &Mutex<Status>, s: Status) {
    if let Ok(mut g) = status.lock() {
        *g = s;
    }
}

/// Server, then client, then wait for the client (or `cancel`), then stop the server and clean up. Everything it started is gone
/// when it returns; the last [`Status`] is `Stopped` or `Failed`.
pub fn run(spawner: &mut dyn Spawner, world: &TempWorld, keep: bool, status: &Mutex<Status>, cancel: &AtomicBool, timing: Timing) {
    let outcome = run_inner(spawner, world, status, cancel, timing);
    spawner.session_ended(world);
    let kept = if keep {
        // (the marker keeps the sweep of a later run away from the world)
        let _ = std::fs::write(world.root.join(KEEP_MARK), "kept on purpose\n");
        Some(world.root.clone())
    } else {
        if !world.remove() {
            set(status, Status::Failed(format!("the throw-away world {} could not be deleted", world.root.display())));
            return;
        }
        None
    };
    match outcome {
        Ok(()) => set(status, Status::Stopped { kept }),
        Err(e) => set(status, Status::Failed(e)),
    }
}

fn run_inner(spawner: &mut dyn Spawner, world: &TempWorld, status: &Mutex<Status>, cancel: &AtomicBool, timing: Timing) -> Result<(), String> {
    set(status, Status::Starting("Starting the server ...".into()));
    let mut server = spawner.server(world)?;
    let result = (|| {
        // wait until it listens
        let started = Instant::now();
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            if let Some(how) = server.exited() {
                return Err(format!("the server ended before it was ready ({}): {}", how.text, last_lines(&server.output(), 4)));
            }
            if server.output().contains(READY_LINE) {
                break;
            }
            if started.elapsed() > timing.server_ready {
                return Err(format!("the server did not start listening in {} s: {}", timing.server_ready.as_secs(), last_lines(&server.output(), 4)));
            }
            std::thread::sleep(timing.poll);
        }
        set(status, Status::Starting("Starting the game ...".into()));
        let mut client = spawner.client(world)?;
        set(status, Status::Running);
        let end = loop {
            if cancel.load(Ordering::Relaxed) {
                client.kill();
                break Ok(());
            }
            if let Some(how) = client.exited() {
                // a crash is told; a normal exit is what the user does
                let out = client.output();
                break if how.ok { Ok(()) } else { Err(format!("the game ended ({}): {}", how.text, last_lines(&out, 4))) };
            }
            if let Some(how) = server.exited() {
                client.kill();
                break Err(format!("the server ended while the game was open ({}): {}", how.text, last_lines(&server.output(), 4)));
            }
            std::thread::sleep(timing.poll);
        };
        end
    })();
    set(status, Status::Stopping);
    stop_server(server.as_mut(), timing);
    result
}

fn stop_server(server: &mut dyn Proc, timing: Timing) {
    if server.exited().is_some() {
        return;
    }
    server.send_line("stop");
    let started = Instant::now();
    while started.elapsed() < timing.stop_grace {
        if server.exited().is_some() {
            return;
        }
        std::thread::sleep(timing.poll);
    }
    server.kill();
    // let the operating system release the files
    for _ in 0..50 {
        if server.exited().is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A fly-through in progress: its status, and the thread that runs it. Dropping it stops the game and the server.
pub struct Session {
    pub status: Arc<Mutex<Status>>,
    cancel: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Session {
    /// Writes the world and runs the orchestration on a thread. A failure before that is the returned error.
    pub fn start(mut spawner: Box<dyn Spawner>, parent: &Path, draft: &Draft, keep: bool, timing: Timing) -> Result<Session, String> {
        let port = free_port()?;
        let world = TempWorld::create(parent, draft, port)?;
        let status = Arc::new(Mutex::new(Status::Starting("Starting the server ...".into())));
        let cancel = Arc::new(AtomicBool::new(false));
        let (s, c) = (status.clone(), cancel.clone());
        let thread = std::thread::Builder::new()
            .name("fly-through".into())
            .spawn(move || run(spawner.as_mut(), &world, keep, &s, &c, timing))
            .map_err(|e| e.to_string())?;
        Ok(Session { status, cancel, thread: Some(thread) })
    }

    pub fn status(&self) -> Status {
        self.status.lock().map(|s| s.clone()).unwrap_or(Status::Idle)
    }

    /// Asks the game and the server to end; the thread finishes the clean-up.
    pub fn stop(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn finished(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

// ---- the real programs ----------------------------------------------------------------------------------------------

/// A child process with its output collected.
struct Child_ {
    child: Child,
    out: Arc<Mutex<String>>,
}

const OUTPUT_CAP: usize = 24 * 1024;

fn collect(stream: impl std::io::Read + Send + 'static, out: Arc<Mutex<String>>) {
    std::thread::spawn(move || {
        for line in BufReader::new(stream).lines().map_while(Result::ok) {
            if let Ok(mut o) = out.lock() {
                o.push_str(&line);
                o.push('\n');
                if o.len() > OUTPUT_CAP {
                    let cut = o.len() - OUTPUT_CAP / 2;
                    let cut = (cut..o.len()).find(|i| o.is_char_boundary(*i)).unwrap_or(o.len());
                    o.drain(..cut);
                }
            }
        }
    });
}

impl Child_ {
    fn spawn(mut cmd: Command, stdin: bool) -> Result<Child_, String> {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // no console window of its own (the studio has none)
            cmd.creation_flags(0x0800_0000);
        }
        cmd.stdin(if stdin { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| format!("{}: {e}", cmd.get_program().to_string_lossy()))?;
        let out = Arc::new(Mutex::new(String::new()));
        if let Some(s) = child.stdout.take() {
            collect(s, out.clone());
        }
        if let Some(s) = child.stderr.take() {
            collect(s, out.clone());
        }
        Ok(Child_ { child, out })
    }
}

impl Proc for Child_ {
    fn exited(&mut self) -> Option<Exit> {
        match self.child.try_wait() {
            Ok(Some(st)) => Some(Exit { ok: st.success(), text: st.to_string() }),
            Ok(None) => None,
            Err(e) => Some(Exit { ok: false, text: e.to_string() }),
        }
    }

    fn kill(&mut self) {
        let _ = self.child.kill();
    }

    fn output(&self) -> String {
        self.out.lock().map(|o| o.clone()).unwrap_or_default()
    }

    fn send_line(&mut self, line: &str) {
        if let Some(stdin) = self.child.stdin.as_mut() {
            let _ = writeln!(stdin, "{line}");
            let _ = stdin.flush();
        }
    }
}

impl Drop for Child_ {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// Where the programs and the game's files are.
#[derive(Clone, Debug)]
pub struct Tools {
    pub server: PathBuf,
    pub client: PathBuf,
    pub jar: PathBuf,
    /// The game folder the client runs in ([`pick_game_dir`]): the launcher's Rust client folder or a persistent one of the studio, never the world's.
    pub game_dir: PathBuf,
    /// The launcher profile's offline name.
    pub username: String,
    /// `Some(png)`: a background test window that saves a picture and ends (no focus, no `--user`). `None`: the normal game window.
    pub screenshot: Option<PathBuf>,
}

fn exe(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

/// `name` next to the studio, then in `target/release` above the studio, the working directory and the source tree.
fn find_program(name: &str, env_key: &str) -> Result<PathBuf, String> {
    if let Some(v) = std::env::var_os(env_key).filter(|v| !v.is_empty()) {
        let p = PathBuf::from(v);
        return if p.is_file() { Ok(p) } else { Err(format!("{env_key} points to {}, which is not a file", p.display())) };
    }
    let mut starts: Vec<PathBuf> = Vec::new();
    if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        starts.push(d);
    }
    if let Ok(d) = std::env::current_dir() {
        starts.push(d);
    }
    starts.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    let file = exe(name);
    for s in &starts {
        for dir in s.ancestors() {
            for p in [dir.join(&file), dir.join("target").join("release").join(&file)] {
                if p.is_file() {
                    return Ok(p);
                }
            }
        }
    }
    Err(format!("{file} was not found next to the studio or in a target/release folder above it. Build it with: cargo build --release -p {}", if name == "mc_serve" { "mc-server --bin mc_serve" } else { "client" }))
}

/// The project folder: the one holding `vendor-private/1.6.4/client.jar` (the studio finds the jar the same way).
fn project_root(jar: &Path) -> Option<PathBuf> {
    // <root>/vendor-private/1.6.4/client.jar
    let root = jar.parent()?.parent()?.parent()?;
    (jar.parent()?.parent()?.file_name()? == "vendor-private").then(|| root.to_path_buf())
}

/// `username` of the launcher's `run/launcher.json`, if there is one.
pub fn launcher_username(root: &Path) -> Option<String> {
    let text = std::fs::read_to_string(root.join("run").join("launcher.json")).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    let name = json.get("username")?.as_str()?.trim().to_string();
    (!name.is_empty()).then_some(name)
}

impl Tools {
    /// Finds everything, or says in one message what is missing.
    pub fn locate() -> Result<Tools, String> {
        let server = find_program("mc_serve", "MC_STUDIO_SERVE");
        let client = find_program("mc-client", "MC_STUDIO_CLIENT");
        let jar = crate::atlas3d::find_jar().ok_or_else(|| "the 1.6.4 client.jar was not found (vendor-private/1.6.4/client.jar); the game needs it".to_string());
        let mut missing = Vec::new();
        for r in [&server, &client] {
            if let Err(e) = r {
                missing.push(e.clone());
            }
        }
        if let Err(e) = &jar {
            missing.push(e.clone());
        }
        if !missing.is_empty() {
            return Err(missing.join(" | "));
        }
        let (server, client, jar) = (server?, client?, jar?);
        let root = project_root(&jar);
        let username = root.as_deref().and_then(launcher_username).unwrap_or_else(|| "Player".into());
        let game_dir = game_dir_for(root.as_deref());
        Ok(Tools { server, client, jar, game_dir, username, screenshot: None })
    }
}

/// The two programs as the launcher starts them.
pub struct RealSpawner {
    pub tools: Tools,
}

impl Spawner for RealSpawner {
    fn session_ended(&mut self, w: &TempWorld) {
        remove_session_cache(&self.tools.game_dir, w.port);
    }

    fn server(&mut self, w: &TempWorld) -> Result<Box<dyn Proc>, String> {
        let mut cmd = Command::new(&self.tools.server);
        cmd.arg("--world")
            .arg(&w.world)
            .arg("--files")
            .arg(&w.files)
            .args(["--port", &w.port.to_string(), "--host", "127.0.0.1", "--op", &self.tools.username])
            .arg("--jar")
            .arg(&self.tools.jar)
            .current_dir(&w.files);
        Ok(Box::new(Child_::spawn(cmd, true)?))
    }

    fn client(&mut self, w: &TempWorld) -> Result<Box<dyn Proc>, String> {
        let t = &self.tools;
        let game_dir = t.game_dir.clone();
        std::fs::create_dir_all(&game_dir).map_err(|e| format!("{}: {e}", game_dir.display()))?;
        let mut cmd = Command::new(&t.client);
        cmd.arg("--jar")
            .arg(&t.jar)
            .arg("--gameDir")
            .arg(&game_dir)
            .args(["--username", &t.username])
            .args(["--connect", &format!("127.0.0.1:{}", w.port)])
            // the statistics of a throw-away world do not go into the profile's record
            .arg("--stats-dir")
            .arg(&w.stats)
            .current_dir(&game_dir);
        let ext = game_dir.join("rust-extensions.txt");
        if ext.is_file() {
            cmd.arg("--extensions").arg(ext);
        }
        match &t.screenshot {
            // a test window: no focus, no cursor grab, saves a picture and ends
            Some(png) => {
                cmd.arg("--screenshot").arg(png).env("MC_NO_FOCUS", "1");
            }
            // started for a human: focus and the cursor grab, as the launcher starts it
            None => {
                cmd.arg("--user").env_remove("MC_NO_FOCUS");
            }
        }
        Ok(Box::new(Child_::spawn(cmd, false)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::level::{load_level, LevelLoad};
    use mc_core::worldgen_ext::WorldGenSetup;
    use mc_worldgen_config::GenConfig;
    use std::collections::VecDeque;

    fn draft_cfg() -> WorldgenConfig {
        let mut cfg = WorldgenConfig::vanilla();
        cfg.name = "my draft".into();
        cfg.gen.terrain.sea_level = 70;
        cfg
    }

    #[test]
    fn the_temp_world_is_as_tall_and_deep_as_the_config() {
        let tmp = tempfile::tempdir().unwrap();
        let mut cfg = draft_cfg();
        let flat = TempWorld::create(tmp.path(), &Draft { cfg: &cfg, seed: 1, spawn: (0, 0), deep: false, view_distance: DEFAULT_VIEW_DISTANCE }, 1).unwrap();
        assert_eq!(mc_worldgen_config::WorldBounds::load(&flat.world).unwrap(), mc_worldgen_config::WorldBounds::VANILLA);
        cfg.gen.terrain.max_height = 384;
        let tall = TempWorld::create(tmp.path(), &Draft { cfg: &cfg, seed: 1, spawn: (0, 0), deep: true, view_distance: DEFAULT_VIEW_DISTANCE }, 2).unwrap();
        let setup = WorldGenSetup::open(&tall.world).unwrap().expect("a worldgen folder");
        assert_eq!(setup.bounds, mc_worldgen_config::WorldBounds { min_y: -128, max_y: 384 });
    }

    #[test]
    fn the_temp_world_has_the_draft_active_the_seed_and_the_spawn() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = draft_cfg();
        let w = TempWorld::create(tmp.path(), &Draft { cfg: &cfg, seed: -987654321, spawn: (-1200, 345), deep: false, view_distance: DEFAULT_VIEW_DISTANCE }, 25599).unwrap();
        // the worldgen folder: the draft is the one version and the active one
        let setup = WorldGenSetup::open(&w.world).unwrap().expect("a worldgen folder");
        assert_eq!(setup.store.versions().len(), 1);
        assert_eq!(setup.config.terrain.sea_level, 70, "the draft's value generates, not the vanilla one");
        assert_ne!(setup.config.terrain.sea_level, GenConfig::vanilla(cfg.base).terrain.sea_level);
        assert_eq!(setup.store.active_config().unwrap().name, "my draft");
        // level.dat: seed, creative, spawn, generator
        let bytes = std::fs::read(w.world.join("level.dat")).unwrap();
        let LevelLoad::Loaded { data, .. } = load_level(Some(&bytes), None) else { panic!("level.dat does not load") };
        assert_eq!(data.seed, -987654321);
        assert_eq!(data.spawn, (-1200, SPAWN_Y, 345));
        assert_eq!(data.game_type, 1);
        assert_eq!(data.version, 19133);
        assert_eq!(data.generator_key(), "default");
        // server.properties
        let props = std::fs::read_to_string(w.files.join("server.properties")).unwrap();
        for line in ["worldgen=true", "gamemode=1", "online-mode=false", "server-port=25599", "server-ip=127.0.0.1", "level-seed=-987654321", "force-gamemode=true"] {
            assert!(props.lines().any(|l| l == line), "missing {line} in\n{props}");
        }
    }

    #[test]
    fn every_base_is_played_with_its_own_generator() {
        let tmp = tempfile::tempdir().unwrap();
        for (base, key) in [(BaseKind::VanillaDefault, "default"), (BaseKind::VanillaLargeBiomes, "largeBiomes"), (BaseKind::Vanilla11, "default_1_1")] {
            let cfg = WorldgenConfig::new("b", base, GenConfig::vanilla(base));
            let w = TempWorld::create(tmp.path(), &Draft { cfg: &cfg, seed: 1, spawn: (0, 0), deep: false, view_distance: DEFAULT_VIEW_DISTANCE }, 1).unwrap();
            let bytes = std::fs::read(w.world.join("level.dat")).unwrap();
            let LevelLoad::Loaded { data, .. } = load_level(Some(&bytes), None) else { panic!() };
            assert_eq!(data.generator_key(), key);
            assert!(w.remove());
        }
    }

    #[test]
    fn an_invalid_draft_leaves_no_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let mut cfg = draft_cfg();
        cfg.gen.terrain.sea_level = 100_000;
        assert!(!cfg.validate().is_empty(), "the test needs an invalid config");
        let err = TempWorld::create(tmp.path(), &Draft { cfg: &cfg, seed: 1, spawn: (0, 0), deep: false, view_distance: DEFAULT_VIEW_DISTANCE }, 1).unwrap_err();
        assert!(!err.is_empty());
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0, "the half-written folder is removed");
    }

    #[test]
    fn a_stale_folder_of_a_dead_process_is_swept_and_the_rest_stays() {
        let tmp = tempfile::tempdir().unwrap();
        let dead = 999_999_999u32; // no such process
        let mk = |n: &str| {
            let d = tmp.path().join(n);
            std::fs::create_dir_all(d.join("world")).unwrap();
            d
        };
        let stale = mk(&format!("flythrough-{dead}-1"));
        let blend = mk(&format!("mc-studio-blend-{dead}-2"));
        let kept = mk(&format!("flythrough-{dead}-3"));
        std::fs::write(kept.join(KEEP_MARK), "x").unwrap();
        let live = mk(&format!("flythrough-{}-4", std::process::id()));
        let other = mk("not-ours");
        // a fresh folder is not old enough yet; with no age limit the dead ones go
        assert_eq!(sweep_stale_in(tmp.path(), Duration::from_secs(86_400)), 0);
        assert!(stale.exists());
        assert_eq!(sweep_stale_in(tmp.path(), Duration::ZERO), 2);
        assert!(!stale.exists() && !blend.exists());
        assert!(kept.exists(), "a kept fly world stays");
        assert!(live.exists(), "a running process's folder stays");
        assert!(other.exists(), "a folder that is not ours stays");
    }

    #[test]
    fn remove_only_touches_its_own_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let other = tmp.path().join("precious");
        std::fs::create_dir_all(&other).unwrap();
        let fake = TempWorld { root: other.clone(), world: other.join("w"), files: other.join("f"), stats: other.join("s"), port: 1 };
        assert!(!fake.remove());
        assert!(other.exists());
    }

    // ---- orchestration with stubs ----

    #[derive(Default)]
    struct Script {
        output: String,
        /// Poll counts until it ends (None: never, until killed / stopped).
        ends_after: Option<u32>,
        exit_text: String,
        stops_on_line: bool,
    }

    struct Stub {
        script: Script,
        polls: u32,
        ended: bool,
        log: Arc<Mutex<Vec<String>>>,
        name: &'static str,
    }

    impl Proc for Stub {
        fn exited(&mut self) -> Option<Exit> {
            self.polls += 1;
            if self.ended || self.script.ends_after.is_some_and(|n| self.polls > n) {
                self.ended = true;
                return Some(Exit { ok: self.script.exit_text.ends_with(" 0") || self.script.exit_text == "killed", text: self.script.exit_text.clone() });
            }
            None
        }
        fn kill(&mut self) {
            self.log.lock().unwrap().push(format!("{} killed", self.name));
            self.ended = true;
            self.script.exit_text = "killed".into();
        }
        fn output(&self) -> String {
            self.script.output.clone()
        }
        fn send_line(&mut self, line: &str) {
            self.log.lock().unwrap().push(format!("{} <- {line}", self.name));
            if line == "stop" && self.script.stops_on_line {
                self.ended = true;
                self.script.exit_text = "exit code: 0".into();
            }
        }
    }

    struct Stubs {
        server: VecDeque<Script>,
        client: VecDeque<Script>,
        log: Arc<Mutex<Vec<String>>>,
        world_seen: Arc<Mutex<Option<TempWorld>>>,
    }

    impl Spawner for Stubs {
        fn server(&mut self, w: &TempWorld) -> Result<Box<dyn Proc>, String> {
            *self.world_seen.lock().unwrap() = Some(w.clone());
            self.log.lock().unwrap().push("server started".into());
            let script = self.server.pop_front().ok_or("no server stub")?;
            Ok(Box::new(Stub { script, polls: 0, ended: false, log: self.log.clone(), name: "server" }))
        }
        fn client(&mut self, w: &TempWorld) -> Result<Box<dyn Proc>, String> {
            assert!(w.world.join("level.dat").exists(), "the world is written before the game starts");
            self.log.lock().unwrap().push("client started".into());
            let script = self.client.pop_front().ok_or("no client stub")?;
            Ok(Box::new(Stub { script, polls: 0, ended: false, log: self.log.clone(), name: "client" }))
        }
    }

    fn quick() -> Timing {
        Timing { poll: Duration::from_millis(2), server_ready: Duration::from_millis(300), stop_grace: Duration::from_millis(100) }
    }

    fn ready_server() -> Script {
        Script { output: "Done. Listening on 127.0.0.1:1 (type op NAME ...)\n".into(), stops_on_line: true, ..Default::default() }
    }

    fn drive(stubs: Stubs, keep: bool, cancel_after_ms: Option<u64>) -> (Status, Vec<String>, TempWorld, tempfile::TempDir) {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = draft_cfg();
        let log = stubs.log.clone();
        let seen = stubs.world_seen.clone();
        let session = Session::start(Box::new(stubs), tmp.path(), &Draft { cfg: &cfg, seed: 5, spawn: (10, 20), deep: false, view_distance: DEFAULT_VIEW_DISTANCE }, keep, quick()).unwrap();
        if let Some(ms) = cancel_after_ms {
            std::thread::sleep(Duration::from_millis(ms));
            session.stop();
        }
        let started = Instant::now();
        while !session.finished() && started.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(session.finished(), "the orchestration ended");
        let status = session.status();
        let world = seen.lock().unwrap().clone().expect("the server stub saw the world");
        drop(session);
        let log = log.lock().unwrap().clone();
        (status, log, world, tmp)
    }

    fn stubs(server: Script, client: Script) -> Stubs {
        Stubs { server: VecDeque::from([server]), client: VecDeque::from([client]), log: Arc::default(), world_seen: Arc::default() }
    }

    #[test]
    fn a_normal_fly_through_ends_with_the_client_and_deletes_the_world() {
        let client = Script { ends_after: Some(5), exit_text: "exit code: 0".into(), ..Default::default() };
        let (status, log, world, _tmp) = drive(stubs(ready_server(), client), false, None);
        assert_eq!(status, Status::Stopped { kept: None });
        assert_eq!(log, ["server started", "client started", "server <- stop"]);
        assert!(!world.root.exists(), "the throw-away world is deleted");
    }

    #[test]
    fn keep_world_keeps_the_folder() {
        let client = Script { ends_after: Some(2), exit_text: "exit code: 0".into(), ..Default::default() };
        let (status, _log, world, _tmp) = drive(stubs(ready_server(), client), true, None);
        assert_eq!(status, Status::Stopped { kept: Some(world.root.clone()) });
        assert!(world.world.join("worldgen").is_dir(), "the world is still there");
    }

    #[test]
    fn stop_closes_the_game_and_the_server() {
        let (status, log, world, _tmp) = drive(stubs(ready_server(), Script::default()), false, Some(60));
        assert_eq!(status, Status::Stopped { kept: None });
        assert!(log.contains(&"client killed".to_string()) && log.contains(&"server <- stop".to_string()), "{log:?}");
        assert!(!world.root.exists());
    }

    #[test]
    fn a_server_that_dies_before_it_listens_is_an_error_and_the_client_never_starts() {
        let server = Script { output: "thread 'main' panicked: the port is taken\n".into(), ends_after: Some(1), exit_text: "exit code: 101".into(), ..Default::default() };
        let (status, log, world, _tmp) = drive(stubs(server, Script::default()), false, None);
        let Status::Failed(e) = &status else { panic!("{status:?}") };
        assert!(e.contains("before it was ready") && e.contains("port is taken"), "{e}");
        assert!(!log.contains(&"client started".to_string()));
        assert!(!world.root.exists(), "cleaned up after an error too");
    }

    #[test]
    fn a_server_that_never_listens_times_out_and_is_killed() {
        let server = Script { output: "Preparing the spawn area\n".into(), ..Default::default() };
        let (status, log, world, _tmp) = drive(stubs(server, Script::default()), false, None);
        let Status::Failed(e) = &status else { panic!("{status:?}") };
        assert!(e.contains("did not start listening"), "{e}");
        assert!(log.contains(&"server killed".to_string()), "a server that ignores stop is killed: {log:?}");
        assert!(!world.root.exists());
    }

    #[test]
    fn a_crashing_client_is_reported() {
        let client = Script { output: "mc-client: no window\n".into(), ends_after: Some(1), exit_text: "exit code: 1".into(), ..Default::default() };
        let (status, log, _world, _tmp) = drive(stubs(ready_server(), client), false, None);
        let Status::Failed(e) = &status else { panic!("{status:?}") };
        assert!(e.contains("the game ended") && e.contains("no window"), "{e}");
        assert!(log.contains(&"server <- stop".to_string()));
    }

    #[test]
    fn a_server_that_dies_under_the_game_takes_the_game_down() {
        let mut server = ready_server();
        server.ends_after = Some(8);
        server.exit_text = "exit code: 101".into();
        let (status, log, _world, _tmp) = drive(stubs(server, Script::default()), false, None);
        let Status::Failed(e) = &status else { panic!("{status:?}") };
        assert!(e.contains("server ended while the game was open"), "{e}");
        assert!(log.contains(&"client killed".to_string()));
    }

    #[test]
    fn a_missing_binary_is_a_message_and_leaves_no_folder_running() {
        struct Missing;
        impl Spawner for Missing {
            fn server(&mut self, _: &TempWorld) -> Result<Box<dyn Proc>, String> {
                Err("mc_serve.exe was not found; build it with: cargo build --release -p mc-server --bin mc_serve".into())
            }
            fn client(&mut self, _: &TempWorld) -> Result<Box<dyn Proc>, String> {
                unreachable!()
            }
        }
        let tmp = tempfile::tempdir().unwrap();
        let cfg = draft_cfg();
        let session = Session::start(Box::new(Missing), tmp.path(), &Draft { cfg: &cfg, seed: 1, spawn: (0, 0), deep: false, view_distance: DEFAULT_VIEW_DISTANCE }, false, quick()).unwrap();
        while !session.finished() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let Status::Failed(e) = session.status() else { panic!() };
        assert!(e.contains("mc_serve.exe was not found"));
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
    }

    #[test]
    fn the_status_texts_tell_the_story() {
        assert!(Status::Running.active() && Status::Starting("x".into()).active() && Status::Stopping.active());
        assert!(!Status::Idle.active() && !Status::Stopped { kept: None }.active() && !Status::Failed("e".into()).active());
        assert!(Status::Failed("boom".into()).text().contains("boom") && Status::Failed("boom".into()).is_error());
        assert!(Status::Stopped { kept: Some(PathBuf::from("X:/w")) }.text().contains("X:/w") || Status::Stopped { kept: Some(PathBuf::from("X:/w")) }.text().contains("X:\\w"));
    }

    #[test]
    fn the_launcher_name_is_read_when_there_is_one() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(launcher_username(tmp.path()), None);
        std::fs::create_dir_all(tmp.path().join("run")).unwrap();
        std::fs::write(tmp.path().join("run").join("launcher.json"), r#"{"username":"Steve","build":"Rust"}"#).unwrap();
        assert_eq!(launcher_username(tmp.path()).as_deref(), Some("Steve"));
        let jar = tmp.path().join("vendor-private").join("1.6.4").join("client.jar");
        assert_eq!(project_root(&jar).as_deref(), Some(tmp.path()));
        assert_eq!(project_root(Path::new("C:/x/client.jar")), None);
    }

    #[test]
    fn the_session_lod_cache_is_removed_and_other_caches_stay() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("lodcache");
        for (server, world) in [("127.0.0.1_50000", "client-built-aa"), ("127.0.0.1_50001", "client-built-aa"), ("local", "w")] {
            std::fs::create_dir_all(cache.join(server).join(world)).unwrap();
            std::fs::write(cache.join(server).join(world).join("r.lod"), b"x").unwrap();
        }
        remove_session_cache(dir.path(), 50000);
        assert!(!cache.join("127.0.0.1_50000").exists(), "this run's cache is gone");
        assert!(cache.join("127.0.0.1_50001").exists() && cache.join("local").exists(), "other caches stay");
        remove_session_cache(dir.path(), 50000); // nothing left: no panic
        remove_session_cache(&dir.path().join("none"), 1);
    }

    #[test]
    fn a_free_port_is_a_loopback_port() {
        let p = free_port().unwrap();
        assert!(p > 0);
    }

    fn view_distance_line(props: &str) -> Option<i32> {
        props.lines().find_map(|l| l.strip_prefix("view-distance=")).and_then(|v| v.parse().ok())
    }

    #[test]
    fn the_server_properties_carry_the_chosen_view_distance_limited_to_what_the_server_accepts() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = draft_cfg();
        for (asked, written) in [(16, 16), (32, 32), (80, 80), (500, 80), (1, 3), (-5, 3)] {
            let draft = Draft { cfg: &cfg, seed: 1, spawn: (0, 0), deep: false, view_distance: asked };
            let w = TempWorld::create(tmp.path(), &draft, 1).unwrap();
            let props = std::fs::read_to_string(w.files.join("server.properties")).unwrap();
            assert_eq!(view_distance_line(&props), Some(written), "asked {asked}");
            assert_eq!(props.matches("view-distance=").count(), 1);
            w.remove();
        }
    }

    #[test]
    fn the_default_view_distance_is_16_or_the_saved_render_distance_when_larger() {
        assert_eq!(default_view_distance(None), 16);
        assert_eq!(default_view_distance(Some(12)), 16);
        assert_eq!(default_view_distance(Some(24)), 24);
        assert_eq!(default_view_distance(Some(200)), MAX_VIEW_DISTANCE);
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(saved_render_distance(tmp.path()), None);
        std::fs::write(tmp.path().join("rust-extensions.txt"), "# Rust client extensions (format 2)\n# render_distance=5\nfoo=1\nrender_distance = 40\n").unwrap();
        assert_eq!(saved_render_distance(tmp.path()), Some(40));
        std::fs::write(tmp.path().join("rust-extensions.txt"), "render_distance=abc\n").unwrap();
        assert_eq!(saved_render_distance(tmp.path()), None);
    }

    #[test]
    fn the_game_folder_is_the_launchers_or_the_studios_persistent_one_never_the_temp_world() {
        let tmp = tempfile::tempdir().unwrap();
        let temp = tmp.path().join("temp");
        let studio = tmp.path().join("appdata").join("mc-world-studio");
        // project layout: run/client-rust exists -> it
        let project = tmp.path().join("project");
        std::fs::create_dir_all(project.join("run").join("client-rust")).unwrap();
        assert_eq!(pick_game_dir(Some(&project), Some(&studio), &temp), project.join("run").join("client-rust"));
        // installed suite: the data folder's client-rust, not run/
        let suite = tmp.path().join("suite");
        std::fs::create_dir_all(suite.join("data").join("client-rust")).unwrap();
        std::fs::create_dir_all(suite.join("run").join("client-rust")).unwrap();
        std::fs::write(suite.join(mc_update::suite::INSTALL_INFO), "{}").unwrap();
        assert_eq!(pick_game_dir(Some(&suite), Some(&studio), &temp), suite.join("data").join("client-rust"));
        // the launcher folder is not there (yet): the studio's persistent folder, in both layouts
        let bare = tmp.path().join("bare");
        std::fs::create_dir_all(&bare).unwrap();
        assert_eq!(pick_game_dir(Some(&bare), Some(&studio), &temp), studio.join("flythrough-client"));
        std::fs::write(bare.join(mc_update::suite::INSTALL_INFO), "{}").unwrap();
        assert_eq!(pick_game_dir(Some(&bare), Some(&studio), &temp), studio.join("flythrough-client"));
        assert_eq!(pick_game_dir(None, Some(&studio), &temp), studio.join("flythrough-client"));
        // no studio data folder either: a fixed folder in temp, still not the throw-away world's
        let last = pick_game_dir(None, None, &temp);
        assert_eq!(last, temp.join("mc-world-studio-flythrough-client"));
        let w = TempWorld::create(&temp, &Draft { cfg: &draft_cfg(), seed: 1, spawn: (0, 0), deep: false, view_distance: 16 }, 3).unwrap();
        for d in [&last, &studio.join("flythrough-client")] {
            assert!(!d.starts_with(&w.root));
        }
    }
}
