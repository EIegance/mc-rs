//! Locating the game files and building the Java command lines (mirrors tools/scripts/run_reference.py).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};

use crate::build_features::BuildFeatures;

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Build {
    /// Mojang's unmodified jars: the oracle.
    Original,
    /// Original bytecode with deobfuscated names.
    Named,
    /// Our decompiled + patched + recompiled Java reference.
    Recompiled,
    /// The Rust port: the client so far shows the title screen (no server yet).
    Rust,
}

impl Build {
    pub const ALL: [Build; 4] = [Build::Original, Build::Named, Build::Recompiled, Build::Rust];

    pub fn label(self) -> &'static str {
        match self {
            Build::Original => "Original 1.6.4 (oracle)",
            Build::Named => "Named (original bytecode)",
            Build::Recompiled => "Recompiled Java reference",
            Build::Rust => "Rust port",
        }
    }

    fn dir_name(self) -> &'static str {
        match self {
            Build::Original => "original",
            Build::Named => "named",
            Build::Recompiled => "recompiled",
            Build::Rust => "rust",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Client,
    Server,
}

impl Side {
    fn name(self) -> &'static str {
        match self {
            Side::Client => "client",
            Side::Server => "server",
        }
    }
}

/// What the user reads when `mc-client.exe` is not there (audit 2026-11-27 #5). In an install the likeliest cause is an antivirus program that
/// removed the unsigned file, and the Updates page puts it back; elsewhere it is a folder that was not unpacked whole.
pub fn missing_client_text(installed: bool) -> String {
    if installed {
        "mc-client.exe is missing - an antivirus program may have removed it. Updates > Check now puts it back.".into()
    } else {
        "mc-client.exe is missing next to the launcher. Unpack the whole folder before starting the launcher, or reinstall with the setup.".into()
    }
}

/// What the user reads when the game folder is not found (audit 2026-11-27 #5): a launcher started from inside a zip file or a temporary folder
/// (Windows runs a program from a zip's preview there, without its neighbours), an install that lost its files, or a loose copy of the exe.
pub fn layout_error_text(exe: Option<&Path>, installed: bool, temp: &Path) -> String {
    let in_zip_or_temp = exe.is_some_and(|e| {
        e.starts_with(temp) || e.components().any(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase().ends_with(".zip"))
    });
    if in_zip_or_temp {
        "Unpack the whole folder first: the launcher was started from inside a zip file or a temporary folder, without the game files next to it. \
         Extract everything, then start mc-launcher.exe from the extracted folder."
            .into()
    } else if installed {
        "The game files were not found in this install. Reinstall with the setup; your worlds and settings stay in the data folder.".into()
    } else {
        "The game files were not found next to the launcher. Start the launcher from the folder you unpacked or installed, with all the files beside it.".into()
    }
}

/// The program of a command as a file name (for the messages: "could not start the game (mc-client.exe)").
fn program_name(cmd: &Command) -> String {
    Path::new(cmd.get_program()).file_name().map_or_else(|| "the program".into(), |n| n.to_string_lossy().into_owned())
}

/// The message for a game process that could not be started (audit 2026-11-27 #5): names the program, so a blocked or removed file is found.
pub fn spawn_error_text(program: &str, err: &str) -> String {
    let what = if program.to_ascii_lowercase().starts_with("java") { "Java" } else { "the game" };
    format!("could not start {what} ({program}): {err}. An antivirus program may have blocked it; Updates > Check now restores removed files.")
}

/// The message for a game that closed with an error (audit 2026-11-27 #8): the exit code, the last line of its output and, when the output has the
/// crash line, where the crash report is. None for a normal end (code 0). `code` None: ended by a signal.
pub fn exit_text(code: Option<i32>, log: &[String]) -> Option<String> {
    if code == Some(0) {
        return None;
    }
    let mut text = match code {
        Some(c) => format!("The game closed (exit code {c})"),
        None => "The game closed unexpectedly".to_string(),
    };
    if let Some(last) = log.iter().rev().map(|l| l.trim()).find(|l| !l.is_empty()) {
        text.push_str(&format!(": {last}"));
    }
    const CRASH: &str = "#@!@# Game crashed! Crash report saved to: #@!@#";
    if let Some(path) = log.iter().rev().find_map(|l| l.split_once(CRASH).map(|(_, p)| p.trim())).filter(|p| !p.is_empty()) {
        text.push_str(&format!(". Crash report: {path}"));
    }
    Some(text)
}

/// Repository layout. The launcher looks for the project root (the folder holding `vendor-private/`) next to
/// or above its own executable, then in the working directory.
pub struct Layout {
    pub root: PathBuf,
}

impl Layout {
    pub fn discover() -> Result<Self, String> {
        let mut starts = Vec::new();
        if let Ok(exe) = std::env::current_exe() {
            starts.push(exe);
        }
        if let Ok(cwd) = std::env::current_dir() {
            starts.push(cwd);
        }
        for start in starts {
            for dir in start.ancestors() {
                if dir.join("vendor-private").join("1.6.4").join("1.6.4.json").is_file() {
                    return Ok(Self { root: dir.to_path_buf() });
                }
            }
        }
        let exe = std::env::current_exe().ok();
        let installed = mc_update::job::install_dir().join(mc_update::suite::INSTALL_INFO).is_file();
        Err(layout_error_text(exe.as_deref(), installed, &std::env::temp_dir()))
    }

    fn game(&self) -> PathBuf {
        self.root.join("vendor-private").join("1.6.4")
    }

    /// The user's own `client.jar` (the Rust client's resources; the profile statistics read the achievement map and the names from it).
    pub fn client_jar(&self) -> PathBuf {
        self.game().join("client.jar")
    }

    pub fn java(&self) -> PathBuf {
        self.root.join("tools").join("jdk").join("zulu8").join("bin").join("java.exe")
    }

    pub fn game_dir(&self, build: Build, side: Side) -> PathBuf {
        self.run_dir().join(format!("{}-{}", side.name(), build.dir_name()))
    }

    /// The launcher's data folder: settings, profiles, texture packs and the game folders.
    /// `<install>/data` in a folder the setup made (INST-4; updates never touch it), else `run/` next to the launcher.
    pub fn run_dir(&self) -> PathBuf {
        mc_update::suite::installed_data_dir(&self.root).unwrap_or_else(|| self.root.join("run"))
    }

    pub fn settings_file(&self) -> PathBuf {
        self.run_dir().join("launcher.json")
    }

    /// Library jars (no natives) from the version JSON, in order; same rules as setup_reference.py.
    fn library_jars(&self) -> Result<Vec<PathBuf>, String> {
        let text = std::fs::read_to_string(self.game().join("1.6.4.json")).map_err(|e| e.to_string())?;
        let json: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for lib in json["libraries"].as_array().ok_or("version JSON has no libraries")? {
            if lib.get("natives").is_some() || !rules_allow(&lib["rules"]) {
                continue;
            }
            if let Some(path) = lib["downloads"]["artifact"]["path"].as_str() {
                out.push(self.game().join("libraries").join(path));
            }
        }
        Ok(out)
    }

    fn classpath(&self, build: Build, side: Side) -> Result<String, String> {
        let mut parts: Vec<PathBuf> = match build {
            Build::Original => vec![self.game().join(format!("{}.jar", side.name()))],
            Build::Named => vec![self.root.join("reference").join("jars").join(format!("{}-named.jar", side.name()))],
            Build::Recompiled => vec![
                self.root.join("reference").join("build").join(side.name()).join("classes"),
                self.root.join("reference").join("resources").join(side.name()),
            ],
            Build::Rust => return Err("The Rust port is not playable yet.".into()),
        };
        for p in &parts {
            if !p.exists() {
                return Err(format!("This build is not available in this folder (missing {}). Choose the Rust port in the build list.", p.display()));
            }
        }
        // The server jar bundles its own libraries; the recompiled classes directory does not.
        if side == Side::Client || build == Build::Recompiled {
            parts.extend(self.library_jars()?);
        }
        let parts: Vec<String> = parts.iter().map(|p| p.display().to_string()).collect();
        Ok(parts.join(";"))
    }

    /// The Rust client: `mc-client.exe` next to the launcher (or in `target/release`), reading the original
    /// client.jar's resources.
    fn rust_client(&self) -> Result<PathBuf, String> {
        let mut candidates = Vec::new();
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                candidates.push(dir.join("mc-client.exe"));
            }
        }
        candidates.push(self.root.join("target").join("release").join("mc-client.exe"));
        candidates
            .into_iter()
            .find(|p| p.is_file())
            .ok_or_else(|| missing_client_text(mc_update::job::install_dir().join(mc_update::suite::INSTALL_INFO).is_file()))
    }

    /// What the Rust client of the build list has (the Extensions tab hides the Vulkan rows of a build without it): read from the bytes of
    /// the executable, never by running it. No client found: nothing.
    pub fn rust_features(&self) -> BuildFeatures {
        self.rust_client().map(|p| BuildFeatures::of_file(&p)).unwrap_or_default()
    }

    /// The client's command line. `connect` joins a server (Java builds); `open` is a save folder to open at start
    /// (`play:<folder>`, the Rust port). The selected profile's skin and cape and the texture pack go to the Rust client
    /// as flags; for the Java builds the pack is copied into the game's `resourcepacks/` and selected in options.txt as
    /// 1.6.4 expects (`skin:<file name>`). Java builds cannot show a skin or cape: 1.6.4 gets them from a skin server.
    pub fn client_command(&self, build: Build, settings: &Settings, connect: Option<&str>, open: Option<&str>) -> Result<Command, String> {
        let game_dir = self.game_dir(build, Side::Client);
        std::fs::create_dir_all(&game_dir).map_err(|e| e.to_string())?;
        let run = self.run_dir();
        if build == Build::Rust {
            let mut cmd = Command::new(self.rust_client()?);
            cmd.arg("--jar")
                .arg(self.game().join("client.jar"))
                .args(["--username", &settings.username])
                // started for a human: focus and the cursor grab (every other start of the client is a background test window, D216)
                .arg("--user")
                .env_remove("MC_NO_FOCUS")
                .current_dir(&game_dir);
            if let Some(p) = crate::profiles::asset_path(&run, &settings.username, crate::profiles::Asset::Skin) {
                cmd.arg("--skin").arg(p);
            }
            if let Some(p) = crate::profiles::asset_path(&run, &settings.username, crate::profiles::Asset::Cape) {
                cmd.arg("--cape").arg(p);
            }
            if let Some(name) = &settings.texture_pack {
                let p = crate::packs::installed_path(&run, name);
                if !p.exists() {
                    return Err(format!("The texture pack {name} is missing from the launcher's folder."));
                }
                cmd.arg("--resourcepack").arg(p);
            }
            if let Some(folder) = open {
                cmd.args(["--open", folder]);
            }
            // the statistics (A2, an extension): the profile's folder (a path, not an option; whether each world has its own record is the file's
            // `stats_per_world`)
            let stats_dir = crate::profiles::profile_dir(&run, &settings.username).join("stats");
            cmd.arg("--stats-dir").arg(&stats_dir);
            // every option is the game folder's `rust-extensions.txt` (SET-5): no flag and no variable carries one, and an option variable of the
            // launcher's own environment is dropped, so the file is the only say
            cmd.arg("--extensions").arg(game_dir.join(mc_settings::file::FILE_NAME));
            for name in mc_settings::file::option_variables() {
                cmd.env_remove(name);
            }
            cmd.env_remove("MC_GRAPHICS");
            return Ok(cmd);
        }
        let pack_name = match &settings.texture_pack {
            Some(name) => {
                let src = crate::packs::installed_path(&run, name);
                if !src.exists() {
                    return Err(format!("The texture pack {name} is missing from the launcher's folder."));
                }
                let dest = game_dir.join("resourcepacks").join(name);
                if !dest.exists() {
                    copy_pack(&src, &dest)?;
                }
                name.clone()
            }
            None => "Default".to_string(),
        };
        set_option(&game_dir, "skin", &pack_name)?;
        let mut cmd = Command::new(self.java());
        cmd.arg(xmx_arg(settings.memory_mb))
            .arg(format!("-Djava.library.path={}", self.game().join("natives").display()))
            .arg("-cp")
            .arg(self.classpath(build, Side::Client)?)
            .arg("net.minecraft.client.main.Main")
            .args(["--username", &settings.username, "--session", "-", "--version", "1.6.4"])
            .arg("--gameDir")
            .arg(&game_dir)
            .arg("--assetsDir")
            .arg(self.game().join("assets").join("virtual").join("legacy"))
            .current_dir(&game_dir);
        if let Some(addr) = connect {
            let (host, port) = addr.split_once(':').unwrap_or((addr, "25565"));
            cmd.args(["--server", host, "--port", port]);
        }
        Ok(cmd)
    }

    pub fn server_command(&self, build: Build, settings: &Settings) -> Result<Command, String> {
        let game_dir = self.game_dir(build, Side::Server);
        std::fs::create_dir_all(&game_dir).map_err(|e| e.to_string())?;
        write_server_properties(&game_dir, settings.server_port)?;
        let mut cmd = Command::new(self.java());
        cmd.arg(xmx_arg(settings.memory_mb))
            .arg("-cp")
            .arg(self.classpath(build, Side::Server)?)
            .arg("net.minecraft.server.MinecraftServer")
            .arg("nogui")
            .current_dir(&game_dir);
        Ok(cmd)
    }
}

/// The JVM's heap limit for a Java launch: the memory setting as `-Xmx<N>M` (the launcher sets no `-Xms`). The Rust
/// client has no JVM heap and gets no such argument: its memory is native, so the setting does not limit it.
pub fn xmx_arg(memory_mb: u32) -> String {
    format!("-Xmx{memory_mb}M")
}

/// Copies a texture pack (zip file or folder) into a game's `resourcepacks/`.
fn copy_pack(src: &Path, dest: &Path) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if src.is_dir() {
        copy_tree(src, dest)
    } else {
        std::fs::copy(src, dest).map(|_| ()).map_err(|e| format!("{}: {e}", src.display()))
    }
}

fn copy_tree(src: &Path, dest: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    for entry in std::fs::read_dir(src).map_err(|e| e.to_string())?.flatten() {
        let (from, to) = (entry.path(), dest.join(entry.file_name()));
        if from.is_dir() {
            copy_tree(&from, &to)?;
        } else {
            std::fs::copy(&from, &to).map_err(|e| format!("{}: {e}", from.display()))?;
        }
    }
    Ok(())
}

/// Sets `key:value` in the game's options.txt (1.6.4's format), keeping every other line.
fn set_option(game_dir: &Path, key: &str, value: &str) -> Result<(), String> {
    let path = game_dir.join("options.txt");
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    let prefix = format!("{key}:");
    let mut lines: Vec<String> = Vec::new();
    let mut seen = false;
    for line in existing.lines() {
        if line.starts_with(&prefix) {
            if !seen {
                lines.push(format!("{prefix}{value}"));
            }
            seen = true;
        } else {
            lines.push(line.to_string());
        }
    }
    if !seen {
        lines.push(format!("{prefix}{value}"));
    }
    std::fs::write(&path, lines.join("\n") + "\n").map_err(|e| e.to_string())
}

/// Mojang library rules for Windows (the only OS-specific rule in 1.6.4 targets OS X 10.5).
fn rules_allow(rules: &serde_json::Value) -> bool {
    let Some(rules) = rules.as_array() else { return true };
    let mut allowed = false;
    for rule in rules {
        let os = &rule["os"];
        if os.is_null() || (os["name"] == "windows" && os.get("version").is_none()) {
            allowed = rule["action"] == "allow";
        }
    }
    allowed
}

/// Offline accounts only (CLAUDE.md rule 5): servers always get online-mode=false.
fn write_server_properties(dir: &Path, port: u16) -> Result<(), String> {
    let path = dir.join("server.properties");
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<String> = Vec::new();
    let (mut saw_mode, mut saw_port) = (false, false);
    for line in existing.lines() {
        if line.starts_with("online-mode=") {
            lines.push("online-mode=false".into());
            saw_mode = true;
        } else if line.starts_with("server-port=") {
            lines.push(format!("server-port={port}"));
            saw_port = true;
        } else {
            lines.push(line.into());
        }
    }
    if !saw_mode {
        lines.push("online-mode=false".into());
    }
    if !saw_port {
        lines.push(format!("server-port={port}"));
    }
    std::fs::write(&path, lines.join("\n") + "\n").map_err(|e| e.to_string())
}

/// The flight recorder's captures in the Rust client's game folder, newest first (file name, without the folder).
pub fn flight_captures(game_dir: &std::path::Path, n: usize) -> Vec<String> {
    let mut v: Vec<(std::time::SystemTime, String)> = std::fs::read_dir(game_dir.join("flight-recorder"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "txt"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.file_name().to_string_lossy().into_owned())))
        .collect();
    v.sort_by_key(|a| std::cmp::Reverse(a.0));
    v.into_iter().take(n).map(|(_, name)| name).collect()
}

/// The launcher's own settings (`run/launcher.json`). Every extension option of the Rust client lives in the game folder's `rust-extensions.txt`
/// instead (SET-5; `ext_store.rs`); `launcher.json` still carries the old copies until its next save, and `legacy.rs` reads them once to migrate.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    pub username: String,
    pub build: Build,
    /// The memory for a Java launch (`-Xmx`, see `xmx_arg`); the Rust client has no JVM heap and does not use it.
    pub memory_mb: u32,
    pub server_port: u16,
    pub join_local_server: bool,
    /// The selected profile's name (the username is always this name; see `profiles`).
    pub profile: String,
    /// The texture pack's file name in the launcher's `resourcepacks/`, or none (the default textures).
    pub texture_pack: Option<String>,
    /// The launcher's own look: false = the light content panel (the default), true = the dark one. Only the launcher reads it.
    pub launcher_dark: bool,
    /// INST-3: where suite updates come from (`host:port` of the Server Manager's build host).
    pub update_source: String,
    /// The terrain cache folders the game has not opened for this many days are deleted when the launcher starts (0: never; `Terrain cache` in the Profiles tab).
    pub lod_cache_prune_days: u32,
}

impl Settings {
    /// Reads the launcher settings from `path`. A missing file gives the defaults; a file that does not parse (a hand edit, a downgrade with a value this
    /// version does not know) is kept as `launcher.json.bad` before the defaults replace it at the next save (installer audit 2026-11-25, S2). In an
    /// installed suite (`installed`: it has no Java builds) the defaults start on the Rust port, as the setup's own first-start file does.
    pub fn load_from(path: &Path, installed: bool) -> Self {
        let defaults = || Self { build: if installed { Build::Rust } else { Build::Named }, ..Self::default() };
        let Ok(text) = std::fs::read_to_string(path) else { return defaults() };
        match serde_json::from_str(&text) {
            Ok(s) => s,
            Err(_) => {
                let mut bad = path.as_os_str().to_owned();
                bad.push(".bad");
                let _ = std::fs::copy(path, bad);
                defaults()
            }
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            username: "Player".into(),
            build: Build::Named,
            memory_mb: 1024,
            server_port: 25565,
            join_local_server: false,
            profile: "Player".into(),
            texture_pack: None,
            launcher_dark: false,
            update_source: crate::suite_ctl::DEFAULT_SOURCE.into(),
            lod_cache_prune_days: 30,
        }
    }
}

/// The file a game's console output goes to (in its own game folder, else the temp folder).
pub const CONSOLE_LOG: &str = "launcher-console.log";

/// A running game process with its output collected for the log view.
///
/// The game's stdout and stderr go to a FILE that the launcher tails, not to pipes (installer audit 2026-11-25, M3): with pipes, closing the launcher
/// while a game ran closed the read ends, and the Rust client panicked on its next `println!` ("failed printing to stderr") and lost the session.
/// A file never breaks, whether or not anyone is still reading it.
pub struct Running {
    pub title: String,
    child: Child,
    stdin: Option<ChildStdin>,
    pub log: Arc<Mutex<Vec<String>>>,
    stop_reader: Arc<std::sync::atomic::AtomicBool>,
    /// The output reader has drained the console file and ended.
    reader_done: Arc<std::sync::atomic::AtomicBool>,
    /// How the process ended (set by `is_running`).
    exit: Option<std::process::ExitStatus>,
    /// The launcher itself killed it (Stop, or a server that did not stop): not an error to report.
    killed: bool,
    /// The exit was already reported ([`Running::exit_notice`]).
    notified: bool,
}

/// Opens `<dir>/launcher-console.log` (truncated) for the child's output, once for stdout and once for stderr (both write to the one file).
fn console_file(dir: Option<&Path>) -> Option<(PathBuf, std::fs::File, std::fs::File)> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(d) = dir {
        candidates.push(d.join(CONSOLE_LOG));
    }
    candidates.push(std::env::temp_dir().join(format!("mc-{}-{}", std::process::id(), CONSOLE_LOG)));
    candidates.into_iter().find_map(|path| {
        let f = std::fs::OpenOptions::new().create(true).write(true).truncate(true).open(&path).ok()?;
        let g = f.try_clone().ok()?;
        Some((path, f, g))
    })
}

/// Reads `path` as it grows and pushes each complete line to `log` until `stop` is set and the file is drained.
fn tail_into(path: PathBuf, log: Arc<Mutex<Vec<String>>>, notify: Arc<dyn Fn() + Send + Sync>, stop: Arc<std::sync::atomic::AtomicBool>) {
    use std::io::Read;
    use std::sync::atomic::Ordering;
    let Ok(mut f) = std::fs::File::open(&path) else { return };
    let mut pending: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; 16 * 1024];
    loop {
        let stopping = stop.load(Ordering::Relaxed);
        match f.read(&mut chunk) {
            Ok(0) | Err(_) => {
                if stopping {
                    if !pending.is_empty() {
                        push_line(&log, &notify, &pending);
                    }
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(60));
            }
            Ok(n) => {
                pending.extend_from_slice(&chunk[..n]);
                while let Some(i) = pending.iter().position(|&c| c == b'\n') {
                    let line: Vec<u8> = pending.drain(..=i).collect();
                    push_line(&log, &notify, &line);
                }
            }
        }
    }
}

fn push_line(log: &Mutex<Vec<String>>, notify: &Arc<dyn Fn() + Send + Sync>, raw: &[u8]) {
    let line = String::from_utf8_lossy(raw).trim_end_matches(['\n', '\r']).to_string();
    let mut l = log.lock().unwrap();
    l.push(line);
    if l.len() > 5000 {
        l.drain(..1000);
    }
    drop(l);
    notify();
}

impl Running {
    pub fn spawn(title: String, mut cmd: Command, on_output: impl Fn() + Send + Sync + 'static) -> Result<Self, String> {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let console = console_file(cmd.get_current_dir());
        cmd.stdin(Stdio::piped());
        let path = match console {
            Some((path, out, err)) => {
                cmd.stdout(Stdio::from(out)).stderr(Stdio::from(err));
                Some(path)
            }
            // (no writable place for a log: the game gets no console at all rather than one that can break)
            None => {
                cmd.stdout(Stdio::null()).stderr(Stdio::null());
                None
            }
        };
        let program = program_name(&cmd);
        let mut child = cmd.spawn().map_err(|e| spawn_error_text(&program, &e.to_string()))?;
        let log = Arc::new(Mutex::new(Vec::new()));
        let stop_reader = Arc::new(std::sync::atomic::AtomicBool::new(false));
        // (no console file: nothing to wait for)
        let reader_done = Arc::new(std::sync::atomic::AtomicBool::new(path.is_none()));
        if let Some(path) = path {
            let (log, stop, done) = (Arc::clone(&log), Arc::clone(&stop_reader), Arc::clone(&reader_done));
            let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(on_output);
            std::thread::spawn(move || {
                tail_into(path, log, Arc::clone(&notify), stop);
                done.store(true, std::sync::atomic::Ordering::Relaxed);
                // (a repaint: the window looks at the exit once the last line is in)
                notify();
            });
        }
        let stdin = child.stdin.take();
        Ok(Self { title, child, stdin, log, stop_reader, reader_done, exit: None, killed: false, notified: false })
    }

    pub fn is_running(&mut self) -> bool {
        if self.exit.is_some() {
            return false;
        }
        match self.child.try_wait() {
            Ok(None) => true,
            other => {
                if let Ok(Some(status)) = other {
                    self.exit = Some(status);
                }
                // (the reader drains what is left and ends)
                self.stop_reader.store(true, std::sync::atomic::Ordering::Relaxed);
                false
            }
        }
    }

    /// Once, after the process ended on its own with an error: the text for the user ([`exit_text`]: exit code, last output line, crash report).
    /// Waits for the output reader, so the last lines are in the log. None while it runs, after a normal end, after [`Running::kill`] and once told.
    pub fn exit_notice(&mut self) -> Option<String> {
        if self.notified || self.is_running() || !self.reader_done.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        self.notified = true;
        let status = self.exit?;
        if self.killed {
            return None;
        }
        exit_text(status.code(), &self.log.lock().map(|l| l.clone()).unwrap_or_default())
    }

    /// Ask a server to save and stop, like typing `stop` in its console.
    pub fn send_command(&mut self, command: &str) {
        if let Some(stdin) = self.stdin.as_mut() {
            let _ = writeln!(stdin, "{command}");
            let _ = stdin.flush();
        }
    }

    pub fn kill(&mut self) {
        self.killed = true;
        let _ = self.child.kill();
    }

    /// SAVE-LOAD-FIX S7: asks the server to stop (it saves the worlds) and waits for it to end, as the Server Manager does: for as long as it keeps
    /// writing to its console ([`STOP_SILENCE`] without a new line gives up, [`STOP_CAP`] at the most), then kills it. True when it ended by itself.
    pub fn stop_and_wait(&mut self) -> bool {
        self.send_command("stop");
        let log = Arc::clone(&self.log);
        let ended = wait_for_stop(
            || self.is_running(),
            || log.lock().map_or(0, |l| l.len()),
            std::thread::sleep,
            std::time::Duration::from_millis(100),
            STOP_SILENCE,
            STOP_CAP,
        );
        if !ended {
            self.kill();
        }
        ended
    }
}

/// The message for a launch that must not happen because a client of this launcher is still running (two clients on one save), else None.
pub fn refuse_second_client(client: &mut Option<Running>) -> Option<String> {
    client.as_mut().is_some_and(|c| c.is_running()).then(|| "The game is already running. Close it before opening a world.".to_string())
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop_reader.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// How long a stopping server may stay silent before the launcher gives up on it (the Server Manager's `STOP_TIMEOUT`).
pub const STOP_SILENCE: std::time::Duration = std::time::Duration::from_secs(90);
/// The most the launcher waits for a stop, however much the server prints.
pub const STOP_CAP: std::time::Duration = std::time::Duration::from_secs(600);

/// The wait of [`Running::stop_and_wait`], with the clock and the process injected: polls `running` every `poll`; `activity` changing (a new
/// console line) restarts the silence. False when the process is still there after `silence` without activity or after `cap`.
pub fn wait_for_stop(
    mut running: impl FnMut() -> bool,
    mut activity: impl FnMut() -> usize,
    mut sleep: impl FnMut(std::time::Duration),
    poll: std::time::Duration,
    silence: std::time::Duration,
    cap: std::time::Duration,
) -> bool {
    let (mut quiet, mut total) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
    let mut seen = activity();
    while running() {
        if quiet >= silence || total >= cap {
            return false;
        }
        sleep(poll);
        quiet += poll;
        total += poll;
        let now = activity();
        if now != seen {
            seen = now;
            quiet = std::time::Duration::ZERO;
        }
    }
    true
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn rules_follow_mojang_semantics() {
        // Shapes taken from the 1.6.4 version JSON (the OS X version is a regex there; its value is irrelevant).
        let osx_only = serde_json::json!([{"action": "allow", "os": {"name": "osx", "version": "10.5"}}]);
        let not_old_osx =
            serde_json::json!([{"action": "allow"}, {"action": "disallow", "os": {"name": "osx", "version": "10.5"}}]);
        assert!(rules_allow(&serde_json::Value::Null));
        assert!(!rules_allow(&osx_only));
        assert!(rules_allow(&not_old_osx));
    }

    /// A throwaway project folder holding the few files the command lines look for: the jars, the version JSON and a
    /// stand-in `mc-client.exe` (the command is only built, never run). Lets the tests run without the game files.
    pub(crate) fn scratch_layout(tag: &str) -> Layout {
        let root = std::env::temp_dir().join(format!("mc-launcher-{tag}-{}", std::process::id()));
        let game = root.join("vendor-private").join("1.6.4");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::create_dir_all(root.join("target").join("release")).unwrap();
        std::fs::write(game.join("client.jar"), b"").unwrap();
        std::fs::write(game.join("server.jar"), b"").unwrap();
        std::fs::write(game.join("1.6.4.json"), r#"{"libraries":[]}"#).unwrap();
        std::fs::write(root.join("target").join("release").join("mc-client.exe"), b"").unwrap();
        Layout { root }
    }

    fn args_of(cmd: &Command) -> Vec<String> {
        cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    fn env_of(cmd: &Command, key: &str) -> Vec<Option<std::ffi::OsString>> {
        cmd.get_envs().filter(|(k, _)| *k == key).map(|(_, v)| v.map(|v| v.to_owned())).collect()
    }

    #[test]
    fn the_memory_setting_is_the_java_heap_limit() {
        assert_eq!(xmx_arg(2048), "-Xmx2048M");
        let layout = scratch_layout("xmx");
        let settings = Settings { memory_mb: 2048, ..Settings::default() };
        let client = layout.client_command(Build::Original, &settings, None, None).expect("client command");
        assert_eq!(args_of(&client)[0], "-Xmx2048M");
        let server = layout.server_command(Build::Original, &settings).expect("server command");
        assert_eq!(args_of(&server)[0], "-Xmx2048M");
        // the Rust client has no JVM heap: no -Xmx for it
        let rust = layout.client_command(Build::Rust, &settings, None, None).expect("rust command");
        assert!(!args_of(&rust).iter().any(|a| a.starts_with("-Xmx")));
        let _ = std::fs::remove_dir_all(&layout.root);
    }

    /// D216: the launcher starts the Rust client for a human (`--user`: focus and cursor grab); every other start is a background test window.
    #[test]
    fn the_rust_client_is_started_for_a_human() {
        let layout = scratch_layout("user-flag");
        let cmd = layout.client_command(Build::Rust, &Settings::default(), None, None).expect("command");
        assert!(args_of(&cmd).iter().any(|a| a == "--user"));
        assert_eq!(env_of(&cmd, "MC_NO_FOCUS"), vec![None], "removed, so the launcher's own environment never makes a test window");
        let _ = std::fs::remove_dir_all(&layout.root);
    }

    /// SAVE-LOAD-FIX S7: the launcher gives a saving server the time it needs (the old exit waited 5 s, then killed it in the middle of the save).
    #[test]
    fn a_server_that_saves_for_a_minute_is_waited_for_and_a_silent_one_is_given_up() {
        use std::cell::Cell;
        use std::time::Duration;
        let poll = Duration::from_millis(100);
        // saves silently for 60 s, then ends
        let polls = Cell::new(0u32);
        let ended = wait_for_stop(|| polls.get() < 600, || 0, |_| polls.set(polls.get() + 1), poll, STOP_SILENCE, STOP_CAP);
        assert!(ended, "60 s of silence is not a hang");
        // prints a line every second for 5 minutes, then ends
        let polls = Cell::new(0u32);
        let ended = wait_for_stop(|| polls.get() < 3000, || (polls.get() / 10) as usize, |_| polls.set(polls.get() + 1), poll, STOP_SILENCE, STOP_CAP);
        assert!(ended, "a server that keeps printing is not killed");
        // never says anything and never ends: given up after the silence
        let polls = Cell::new(0u32);
        let ended = wait_for_stop(|| true, || 0, |_| polls.set(polls.get() + 1), poll, STOP_SILENCE, STOP_CAP);
        assert!(!ended);
        assert_eq!(polls.get(), 900, "90 s of silence");
        // prints for ever and never ends: the cap
        let polls = Cell::new(0u32);
        assert!(!wait_for_stop(|| true, || polls.get() as usize, |_| polls.set(polls.get() + 1), poll, STOP_SILENCE, STOP_CAP));
        assert_eq!(polls.get(), 6000);
    }

    fn sh(script: &str, dir: &Path) -> Command {
        let mut c = Command::new("sh");
        c.arg("-c").arg(script).current_dir(dir);
        c
    }

    /// A command that prints a line and exits with `code` (a program that ends at start).
    fn exits_with(code: i32, dir: &Path) -> Command {
        if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.arg("/C").arg(format!("echo some output & exit {code}")).current_dir(dir);
            c
        } else {
            sh(&format!("echo some output; exit {code}"), dir)
        }
    }

    /// Waits (at most 20 s) for the exit notice of `g`.
    fn wait_notice(g: &mut Running) -> Option<String> {
        let started = std::time::Instant::now();
        while started.elapsed().as_secs() < 20 {
            if let Some(n) = g.exit_notice() {
                return Some(n);
            }
            if g.notified {
                return None;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("no exit seen");
    }

    /// Audit 2026-11-27 #8: a game that dies at start is reported with its exit code and its last line, once.
    #[test]
    fn a_game_that_exits_with_an_error_is_reported_with_its_exit_code_once() {
        let t = tempfile::tempdir().unwrap();
        let mut g = Running::spawn("Client".into(), exits_with(3, t.path()), || {}).unwrap();
        let n = wait_notice(&mut g).expect("a notice");
        assert!(n.contains("exit code 3") && n.contains("some output"), "{n}");
        assert!(g.exit_notice().is_none(), "told once");
    }

    #[test]
    fn a_normal_end_and_a_kill_are_not_reported() {
        let t = tempfile::tempdir().unwrap();
        let mut g = Running::spawn("Client".into(), exits_with(0, t.path()), || {}).unwrap();
        assert!(wait_notice(&mut g).is_none());
        let sleeper = if cfg!(windows) {
            let mut c = Command::new("ping");
            c.args(["-n", "30", "127.0.0.1"]).current_dir(t.path());
            c
        } else {
            sh("sleep 30", t.path())
        };
        let mut k = Running::spawn("Client".into(), sleeper, || {}).unwrap();
        assert!(k.exit_notice().is_none(), "still running");
        k.kill();
        assert!(wait_notice(&mut k).is_none(), "a kill by the launcher is no error");
    }

    #[test]
    fn exit_text_names_the_code_the_last_line_and_the_crash_report() {
        assert_eq!(exit_text(Some(0), &[]), None);
        assert_eq!(exit_text(Some(1), &[]).unwrap(), "The game closed (exit code 1)");
        assert!(exit_text(None, &[]).unwrap().contains("unexpectedly"));
        let log: Vec<String> = ["starting", "#@!@# Game crashed! Crash report saved to: #@!@# C:\\g\\crash-reports\\crash-1.txt", "", "  bye  "].map(String::from).to_vec();
        let t = exit_text(Some(1), &log).unwrap();
        assert!(t.contains("exit code 1") && t.contains(": bye") && t.contains("Crash report: C:\\g\\crash-reports\\crash-1.txt"), "{t}");
    }

    /// Audit 2026-11-27 #5: user texts, not developer texts.
    #[test]
    fn missing_files_read_for_a_user() {
        let inst = missing_client_text(true);
        assert!(inst.contains("antivirus") && inst.contains("Check now"), "{inst}");
        let loose = missing_client_text(false);
        assert!(loose.contains("Unpack") && !loose.contains("cargo"), "{loose}");
        let tmp = Path::new("/tmp/x");
        let zip = layout_error_text(Some(Path::new("/tmp/x/Temp1_mc.zip/mc-launcher.exe")), false, tmp);
        assert!(zip.contains("Unpack the whole folder first"), "{zip}");
        assert!(layout_error_text(Some(Path::new("/home/u/dl/mc-launcher.exe")), false, tmp).contains("next to the launcher"));
        assert!(layout_error_text(Some(Path::new("/home/u/Downloads/Temp1_a.ZIP/x/mc-launcher.exe")), false, tmp).contains("Unpack"));
        assert!(layout_error_text(Some(Path::new("/opt/mc/mc-launcher.exe")), true, tmp).contains("Reinstall"));
        for t in [&zip, &inst, &loose] {
            assert!(!t.contains("setup_reference") && !t.contains("cargo"), "{t}");
        }
    }

    #[test]
    fn a_program_that_cannot_start_is_named() {
        let t = tempfile::tempdir().unwrap();
        let mut c = Command::new(t.path().join("no-such-dir").join("mc-client.exe"));
        c.current_dir(t.path());
        let e = Running::spawn("Client".into(), c, || {}).err().expect("must fail");
        assert!(e.contains("mc-client.exe") && e.contains("the game"), "{e}");
    }

    /// Installer audit 2026-11-25, M3: the game's output must not go through pipes that break when the launcher closes.
    #[cfg(unix)]
    #[test]
    fn a_second_client_is_refused_while_one_runs_but_not_after_it_ended() {
        let t = tempfile::tempdir().unwrap();
        let mut none: Option<Running> = None;
        assert!(refuse_second_client(&mut none).is_none());
        let mut one = Some(Running::spawn("t".into(), sh("sleep 30", t.path()), || {}).unwrap());
        assert!(refuse_second_client(&mut one).is_some());
        one.as_mut().unwrap().kill();
        let started = std::time::Instant::now();
        while refuse_second_client(&mut one).is_some() {
            assert!(started.elapsed().as_secs() < 20);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn a_missing_or_unreadable_settings_file_starts_the_rust_port_in_an_install_and_keeps_a_bad_copy() {
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("launcher.json");
        assert_eq!(Settings::load_from(&f, true).build, Build::Rust);
        assert_eq!(Settings::load_from(&f, false).build, Build::Named, "a project checkout keeps its default");
        std::fs::write(&f, "{\"build\": \"FromTheFuture\", \"x\"").unwrap();
        assert_eq!(Settings::load_from(&f, true).build, Build::Rust);
        assert_eq!(std::fs::read_to_string(t.path().join("launcher.json.bad")).unwrap(), "{\"build\": \"FromTheFuture\", \"x\"", "the user's file is not lost");
        std::fs::write(&f, "{\"build\": \"Rust\", \"memory_mb\": 2048}").unwrap();
        assert_eq!(Settings::load_from(&f, false).memory_mb, 2048);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_games_console_is_a_file_not_a_pipe_so_closing_the_launcher_cannot_break_its_printing() {
        let t = tempfile::tempdir().unwrap();
        let mut g = Running::spawn("t".into(), sh("sleep 2", t.path()), || {}).unwrap();
        let id = g.child.id();
        for fd in [1, 2] {
            let target = std::fs::read_link(format!("/proc/{id}/fd/{fd}")).unwrap().to_string_lossy().into_owned();
            assert!(!target.starts_with("pipe:") && target.ends_with(CONSOLE_LOG), "fd {fd} is {target}");
        }
        g.kill();
    }

    #[cfg(unix)]
    #[test]
    fn a_games_output_reaches_the_log_even_without_a_final_newline_and_the_game_keeps_printing_after_the_launcher_stopped_reading() {
        let t = tempfile::tempdir().unwrap();
        let mut g = Running::spawn("t".into(), sh("echo first; echo err >&2; printf tail", t.path()), || {}).unwrap();
        let started = std::time::Instant::now();
        while g.is_running() {
            assert!(started.elapsed().as_secs() < 20);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        while g.log.lock().unwrap().len() < 3 {
            assert!(started.elapsed().as_secs() < 20, "{:?}", g.log.lock().unwrap());
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let lines = g.log.lock().unwrap().clone();
        assert!(lines.contains(&"first".to_string()) && lines.contains(&"err".to_string()) && lines.contains(&"tail".to_string()), "{lines:?}");
        // the launcher goes away (the reader is dropped) while the game still prints: the game must not fail
        let done = t.path().join("done.txt");
        let g2 = Running::spawn("t2".into(), sh("sleep 1; echo late; echo late >&2; echo ok > done.txt", t.path()), || {}).unwrap();
        drop(g2);
        let started = std::time::Instant::now();
        while !done.exists() {
            assert!(started.elapsed().as_secs() < 20, "the game died while printing");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    /// Starts the named dedicated server through the same code the Start/Stop buttons use.
    /// Needs the local game files: `cargo test -p launcher -- --ignored`.
    #[test]
    #[ignore]
    fn named_server_starts_and_stops_cleanly() {
        let layout = Layout::discover().expect("project layout");
        let settings = Settings { server_port: 25599, ..Settings::default() };
        let cmd = layout.server_command(Build::Named, &settings).expect("command");
        let mut server = Running::spawn("test".into(), cmd, || {}).expect("spawn");
        let started = std::time::Instant::now();
        while !server.log.lock().unwrap().iter().any(|l| l.contains("Done (")) {
            assert!(server.is_running(), "server exited early: {:?}", server.log.lock().unwrap());
            assert!(started.elapsed().as_secs() < 120, "server did not start in time");
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        let props = std::fs::read_to_string(layout.game_dir(Build::Named, Side::Server).join("server.properties")).unwrap();
        assert!(props.contains("online-mode=false") && props.contains("server-port=25599"));
        server.send_command("stop");
        for _ in 0..300 {
            if !server.is_running() {
                let log = server.log.lock().unwrap();
                assert!(log.iter().any(|l| l.contains("Stopping server")), "no clean stop: {log:?}");
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        server.kill();
        panic!("server did not stop after `stop`");
    }
}

// INST-4: a folder the setup made keeps the launcher's data (profiles, settings, game folders) in `data/`, a portable folder in `run/`
#[cfg(test)]
mod data_dir_tests {
    use super::*;

    #[test]
    fn the_data_folder_follows_the_install_info_file() {
        let t = tempfile::tempdir().unwrap();
        let layout = Layout { root: t.path().to_path_buf() };
        assert_eq!(layout.run_dir(), t.path().join("run"));
        std::fs::write(t.path().join("install-info.json"), b"{}").unwrap();
        assert_eq!(layout.run_dir(), t.path().join("data"));
        assert_eq!(layout.settings_file(), t.path().join("data").join("launcher.json"));
        assert_eq!(layout.game_dir(Build::Rust, Side::Client), t.path().join("data").join("client-rust"));
    }

    /// The terrain cache prune age: 30 days by default, also for a launcher.json from before the setting; 0 means never.
    #[test]
    fn the_terrain_cache_prune_age_defaults_to_30_days_and_old_settings_files_still_load() {
        assert_eq!(Settings::default().lod_cache_prune_days, 30);
        let old: Settings = serde_json::from_str(r#"{"username":"Steve","memory_mb":2048}"#).unwrap();
        assert_eq!((old.username.as_str(), old.lod_cache_prune_days), ("Steve", 30));
        let never: Settings = serde_json::from_str(r#"{"lod_cache_prune_days":0}"#).unwrap();
        assert_eq!(never.lod_cache_prune_days, 0);
        assert!(mc_core::lod_cache_admin::days(never.lod_cache_prune_days).is_zero());
        assert_eq!(mc_core::lod_cache_admin::days(30).as_secs(), 30 * 86_400);
    }
}

// SET-5: the launch command carries `--extensions` and no option flag or variable (`ext_store_tests.rs`)
#[cfg(test)]
#[path = "ext_store_tests.rs"]
mod ext_store_tests;
