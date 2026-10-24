//! Locating the game files and building the Java command lines (mirrors tools/scripts/run_reference.py).

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};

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
        Err("Could not find the project folder (vendor-private/1.6.4). \
             Run tools/scripts/setup_reference.py first, and start the launcher from inside the project."
            .into())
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
        self.root.join("run").join(format!("{}-{}", side.name(), build.dir_name()))
    }

    /// The graphics options file of the Rust client.
    pub fn graphics_file(&self) -> PathBuf {
        self.game_dir(Build::Rust, Side::Client).join(GRAPHICS_FILE)
    }

    /// The game's Rust Graphics screens (VK-UI) write `rust-graphics.txt` under a header of their own ([`GAME_MARKER`]). When the file has it, its
    /// values become the launcher's graphics settings and the file is written again under the launcher's header (so the next look finds nothing new,
    /// and a launcher edit made after this is not undone). True when the settings changed.
    pub fn adopt_game_graphics(&self, settings: &mut Settings) -> bool {
        let path = self.graphics_file();
        let Ok(text) = std::fs::read_to_string(&path) else { return false };
        if !text.starts_with(GAME_MARKER) {
            return false;
        }
        let adopted = GraphicsSettings::from_file_text(&text);
        let changed = adopted != settings.graphics;
        settings.graphics = adopted;
        if let Err(e) = std::fs::write(&path, settings.graphics.file_text()) {
            eprintln!("{}: {e}", path.display());
        }
        changed
    }

    /// The launcher's data folder: settings, profiles, texture packs and the game folders.
    pub fn run_dir(&self) -> PathBuf {
        self.root.join("run")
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
                return Err(format!("Missing {} - build it with tools/scripts/setup_reference.py", p.display()));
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
            .ok_or_else(|| "mc-client.exe not found - build it with: cargo build --release -p client".into())
    }

    /// The client's command line. `connect` joins a server (Java builds); `open` is a save folder to open at start
    /// (`play:<folder>`, the Rust port). The selected profile's skin and cape and the texture pack go to the Rust client
    /// as flags; for the Java builds the pack is copied into the game's `resourcepacks/` and selected in options.txt as
    /// 1.6.4 expects (`skin:<file name>`). Java builds cannot show a skin or cape: 1.6.4 gets them from a skin server.
    pub fn client_command(&self, build: Build, settings: &Settings, connect: Option<&str>, open: Option<&str>) -> Result<Command, String> {
        let game_dir = self.game_dir(build, Side::Client);
        std::fs::create_dir_all(&game_dir).map_err(|e| e.to_string())?;
        let run = self.root.join("run");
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
            if !settings.share_skin {
                cmd.arg("--no-share-skin");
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
            // always set, so a cap in the launcher's own environment does not leak into an instance set to off
            cmd.env("MC_BG_FPS", settings.background_fps.min(60).to_string());
            // likewise always set: the uncapped switch (not vanilla) is off unless the instance's checkbox says so
            cmd.env("MC_UNCAPPED_FPS", if settings.uncapped_fps { "1" } else { "0" });
            // the Ctrl sprint (not vanilla; off unless the checkbox says so): the variable always, the flag only when on
            cmd.env("MC_CTRL_SPRINT", if settings.ctrl_sprint { "1" } else { "0" });
            if settings.ctrl_sprint {
                cmd.arg("--ctrl-sprint");
            }
            // instant dimension travel (not vanilla; ON unless the checkbox says vanilla): the variable always, the flag only when off
            cmd.env("MC_INSTANT_TRAVEL", if settings.instant_dimension_travel { "1" } else { "0" });
            if !settings.instant_dimension_travel {
                cmd.arg("--vanilla-dimension-screen");
            }
            // the entity render distance (not vanilla above 100 %): the flag and the variable, always set (100 % = vanilla)
            let factor = entity_distance_factor(settings.entity_distance_percent);
            cmd.args(["--entity-distance", &factor]).env("MC_ENTITY_DISTANCE", &factor);
            // the occlusion culling (not vanilla, no visible effect): the flag and the variable, always set, so the launcher's own environment
            // never leaks into an instance
            let occlusion = if settings.occlusion_culling { "on" } else { "off" };
            cmd.args(["--occlusion-culling", occlusion]).env("MC_OCCLUSION_CULLING", if settings.occlusion_culling { "1" } else { "0" });
            // the skin transparency (not vanilla, off by default): the flag and the variable, always set, for the same reason
            let skin_alpha = if settings.skin_transparency { "on" } else { "off" };
            cmd.args(["--skin-transparency", skin_alpha]).env("MC_SKIN_TRANSPARENCY", if settings.skin_transparency { "1" } else { "0" });
            // the leaf culling depth (not vanilla, off by default): the flag and the variable, always set, for the same reason
            let cull = cull_leaves_text(settings.cull_leaves);
            cmd.args(["--cull-leaves", cull.as_str()]).env("MC_CULL_LEAVES", cull.as_str());
            // the render scale and its upscaler (LOWEND-2, not vanilla, Vulkan renderer only; 100 % is off): flags and variables, always set
            let scale = render_scale_clamped(settings.render_scale).to_string();
            cmd.args(["--render-scale", scale.as_str()]).env("MC_RENDER_SCALE", scale.as_str());
            let upscaler = upscaler_word(&settings.upscaler);
            cmd.args(["--upscaler", upscaler]).env("MC_UPSCALER", upscaler);
            // the flight recorder (not vanilla): the variables always set, so the launcher's own environment never leaks into an instance
            cmd.env("MC_FLIGHT_RECORDER", if settings.flight_recorder { "1" } else { "0" });
            cmd.env("MC_FLIGHT_SECONDS", settings.flight_seconds.clamp(*FLIGHT_SECONDS_RANGE.start(), *FLIGHT_SECONDS_RANGE.end()).to_string());
            cmd.env("MC_FLIGHT_KEY", flight_key_letter(&settings.flight_key).to_string());
            // the statistics (A2, an extension): the profile's folder, and whether each world / server has its own record (default on); always
            // set, so the launcher's own environment never leaks into an instance. Off is vanilla's one record per user in the game folder
            let stats_dir = crate::profiles::profile_dir(&run, &settings.username).join("stats");
            cmd.arg("--stats-dir").arg(&stats_dir);
            cmd.args(["--stats-per-world", if settings.stats_per_world { "on" } else { "off" }]);
            cmd.env("MC_STATS_PER_WORLD", if settings.stats_per_world { "1" } else { "0" });
            // the modern statistics screen (EXT-STATS, not vanilla; off unless the checkbox says so): the variable always, the flag only when on
            cmd.env("MC_MODERN_STATS_SCREEN", if settings.modern_stats_screen { "1" } else { "0" });
            if settings.modern_stats_screen {
                cmd.arg("--modern-stats-screen");
            }
            // the integrated server's simulation and view distance (D1): always set (7 and 10 are vanilla), so the launcher's own
            // environment never leaks into an instance
            let sim = settings.simulation_distance.clamp(*SIMULATION_DISTANCE_RANGE.start(), *SIMULATION_DISTANCE_RANGE.end());
            let view = settings.server_view_distance.clamp(*SERVER_VIEW_DISTANCE_RANGE.start(), *SERVER_VIEW_DISTANCE_RANGE.end());
            cmd.env("MC_SIMULATION_DISTANCE", sim.to_string()).env("MC_INTEGRATED_VIEW", view.to_string());
            // the chunk fill order of the performance layer (slice C2): always set, so the launcher's own environment never leaks in
            cmd.env("MC_FILL_ORDER", if settings.fast_chunk_fill { "fast" } else { "vanilla" });
            apply_perf_layer(&mut cmd, settings.perf_layer);
            // the graphics options file (VK1, decision D6): written next to the game's other files, named by the flag; an `MC_GFX_<KEY>` variable of
            // the launcher's own environment would override a key of the file, so those are removed
            let graphics = game_dir.join(GRAPHICS_FILE);
            std::fs::write(&graphics, settings.graphics.file_text()).map_err(|e| format!("{}: {e}", graphics.display()))?;
            cmd.arg("--graphics").arg(&graphics).env_remove("MC_GRAPHICS");
            // the extensions file (EXT-UI): the same values as the flags and variables above, for the game's Options > Extensions... screens
            // (the launcher takes their edits back, `adopt_game_extensions`)
            let extensions = game_dir.join(crate::ext_file::EXTENSIONS_FILE);
            std::fs::write(&extensions, settings.extensions_file_text()).map_err(|e| format!("{}: {e}", extensions.display()))?;
            let details = DetailSettings::default().entries();
            for key in GRAPHICS_KEYS
                .into_iter()
                .chain(PARTICLE_AMOUNTS.iter().map(|(key, _)| *key))
                .chain(["potion_particles", "far_block_particles", "weather_opacity", "zoom_key", "connected_textures", "render_distance_gl", "depth_fog"])
                .chain(ZOOM_KEYS)
                .chain(SOUND_LEVELS.iter().map(|(key, _)| *key))
                .chain(details.iter().map(|(key, _)| *key))
                .chain(FogSettings::default().entries().iter().map(|(key, _)| *key))
                .chain(MipSettings::default().entries().iter().map(|(key, _)| *key))
                .chain(LightOverlaySettings::default().entries().iter().map(|(key, _)| *key))
            {
                cmd.env_remove(format!("MC_GFX_{}", key.to_ascii_uppercase()));
            }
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

/// The performance layer switch for a Rust process (client, `mc_serve`): off sets `MC_PERF_LAYER=0`, on leaves the
/// variable unset (and removes one inherited from the launcher's own environment), so the checkbox is the only say.
pub fn apply_perf_layer(cmd: &mut Command, on: bool) {
    if on {
        cmd.env_remove("MC_PERF_LAYER");
    } else {
        cmd.env("MC_PERF_LAYER", "0");
    }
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

/// The deepest `cull_leaves` setting (the client's `leaf_cull::MAX_DEPTH`).
pub const CULL_LEAVES_MAX: u8 = 4;

/// The text of a `cull_leaves` depth for the client: `off`, or `1` to `4` (more is 4).
pub fn cull_leaves_text(depth: u8) -> String {
    if depth == 0 { "off".to_string() } else { depth.min(CULL_LEAVES_MAX).to_string() }
}

/// The share of the window's size the Vulkan renderer draws the world at (Render Scale, LOWEND-2), in per cent: the range of the setting.
pub const RENDER_SCALE_RANGE: std::ops::RangeInclusive<u32> = 25..=100;

/// A render scale limited to its range.
pub fn render_scale_clamped(percent: u32) -> u32 {
    percent.clamp(*RENDER_SCALE_RANGE.start(), *RENDER_SCALE_RANGE.end())
}

/// The upscalers of the client (`render_scale.rs`): file words and labels.
pub const UPSCALERS: [(&str, &str); 2] = [("nearest", "Nearest"), ("bilinear", "Bilinear")];

/// The client's word of an upscaler setting: `nearest`, else `bilinear`.
pub fn upscaler_word(text: &str) -> &'static str {
    if text.trim().eq_ignore_ascii_case("nearest") { "nearest" } else { "bilinear" }
}

/// The seconds the flight recorder keeps: the range of the setting and its default.
pub const FLIGHT_SECONDS_RANGE: std::ops::RangeInclusive<u32> = 5..=120;
pub const FLIGHT_SECONDS_DEFAULT: u32 = 30;
/// The letters F3 + letter does something else with in 1.6.4 (`Minecraft.runTick`: S, T, F, A, H, B, P, C, D): not offered as the capture key.
pub const FLIGHT_KEYS_TAKEN: &str = "STFAHBPCD";

/// The capture key's letter from the setting's text: its first letter if that is a free letter of the keyboard, else R.
pub fn flight_key_letter(text: &str) -> char {
    text.trim().chars().next().map(|c| c.to_ascii_uppercase()).filter(|c| c.is_ascii_uppercase() && !FLIGHT_KEYS_TAKEN.contains(*c)).unwrap_or('R')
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
    /// The Rust client's background frame cap (`MC_BG_FPS`): frames per second while its window is unfocused, none
    /// while minimized; 0 = off (vanilla). Not vanilla behaviour, a convenience for running clients in the background.
    pub background_fps: u32,
    /// The performance layer (multithreaded chunk generation, meshing and saving; same game behaviour). Off sets
    /// `MC_PERF_LAYER=0` for the Rust processes the launcher starts.
    pub perf_layer: bool,
    /// The Rust client's uncapped frame rate (`MC_UNCAPPED_FPS=1`): no vsync and no frame sync. Not vanilla; for perf
    /// testing. Off by default.
    pub uncapped_fps: bool,
    /// The Rust client's Ctrl sprint (`--ctrl-sprint`, `MC_CTRL_SPRINT=1`): holding Left Ctrl while moving forward sprints, besides
    /// vanilla's double tap of forward. Not vanilla; off by default.
    pub ctrl_sprint: bool,
    /// The Rust client's instant dimension travel (`MC_INSTANT_TRAVEL`, `--vanilla-dimension-screen` when off): no "Downloading terrain" screen
    /// on a dimension change (the Nether, the End, the exit of the End); the new dimension is drawn at once as its chunks arrive. Not vanilla;
    /// on by default. Off is vanilla's screen.
    pub instant_dimension_travel: bool,
    /// The Rust client's entity render distance as a percentage of vanilla's (`--entity-distance`, `MC_ENTITY_DISTANCE`):
    /// 100 = vanilla (the default), up to 400. Not vanilla above 100. The original draws a dropped item only within 16
    /// blocks and a pig within 58; this stretches every such limit (and the block entities').
    pub entity_distance_percent: u32,
    /// The Rust client's occlusion culling (`--occlusion-culling on|off`, `MC_OCCLUSION_CULLING`): entities and block entities that lie wholly
    /// behind terrain the frame draws are not drawn. Changes no pixel; on by default.
    pub occlusion_culling: bool,
    /// The Rust client's flight recorder (`MC_FLIGHT_RECORDER`): an always-on in-memory record of the last seconds (ticks, packets, events,
    /// frame times, entity draws) that F3 + the capture key (or a panic) saves to the game folder's `flight-recorder/`. Not vanilla; on by default.
    pub flight_recorder: bool,
    /// The seconds the flight recorder keeps (`MC_FLIGHT_SECONDS`, 5..=120).
    pub flight_seconds: u32,
    /// The letter of the capture key (`MC_FLIGHT_KEY`): F3 + this. R by default (1.6.4 uses F3 + S, T, F, A, H, B, P, C, D).
    pub flight_key: String,
    /// The Rust client's skin transparency (`--skin-transparency on|off`, `MC_SKIN_TRANSPARENCY`): semi-transparent pixels of the players' skin and
    /// hat layers blend; fully deleted pixels stay invisible. Not vanilla (the original draws every visible skin pixel opaque); off by default.
    pub skin_transparency: bool,
    /// The Rust client's leaf culling (`--cull-leaves off|1..4`, `MC_CULL_LEAVES`; LOWEND-1): 0 is off (vanilla's faces), 1 to 4 hides the faces of
    /// fancy leaves that have that many leaf blocks in a row in front of them (1 = CullLeaves, more = Cull Less Leaves). Not vanilla; off by default.
    pub cull_leaves: u8,
    /// The Rust client's Render Scale (`--render-scale 25..100`, `MC_RENDER_SCALE`; LOWEND-2, Vulkan renderer only): the world is drawn at this
    /// share of the window's size and stretched to fit, the menus stay sharp. 100 is off (the default). Not vanilla.
    pub render_scale: u32,
    /// How Render Scale stretches the smaller picture (`--upscaler nearest|bilinear`, `MC_UPSCALER`). Bilinear by default.
    pub upscaler: String,
    /// The single-player server's simulation distance (`MC_SIMULATION_DISTANCE`, D1; an extension, vanilla 1.6.4 has no such setting):
    /// the chunk radius around the player that gets random ticks (crops, fire, ice, leaves ...); the mob spawner's radius is one more.
    /// 7 = vanilla (the default), 1..=15. Not vanilla otherwise.
    pub simulation_distance: u32,
    /// The single-player server's view distance in chunks (`MC_INTEGRATED_VIEW`): which chunks are sent to the player. 10 = vanilla
    /// (`IntegratedPlayerManager`; the client's render distance option is separate), 3..=15.
    pub server_view_distance: u32,
    /// `announce-achievements` (EXT-ACH, not vanilla; default off): the single-player server announces a player's first achievement in chat.
    pub announce_achievements: bool,
    /// `enchanting-rework` (ENCH-1, not vanilla; default off): the single-player server runs the enchanting / anvil / repair rework.
    pub enchanting_rework: bool,
    /// `enchanting_hints` (not vanilla; default off): the rework's extra texts (costs, quotes, refusals, repair debt) are shown in the Rust client.
    pub enchanting_hints: bool,
    /// The performance layer's chunk fill order (`MC_FILL_ORDER`, slice C2): false = "vanilla-like" (the default): new chunks fill in nearest-first,
    /// looking-direction-first like the original's (`DirtyChunkSorter`); true = "fastest": each section is meshed as its chunk arrives, which
    /// shows the server's square spiral as strips. Only matters with the performance layer on. The picture once filled is the same.
    pub fast_chunk_fill: bool,
    /// K1: share the profile's skin with the other Rust players of a server (`MCRS|Skin`, an extension; 1.6.4 shows an offline name's skin to
    /// nobody). On by default; off passes `--no-share-skin` to the Rust client. Only the skin of a profile that has one is ever sent.
    pub share_skin: bool,
    /// A2: statistics and achievements per world / server (an extension; `--stats-per-world on|off`, `MC_STATS_PER_WORLD`): each
    /// single-player world and each server has its own record, achievements map and statistics screen, kept in the profile's folder
    /// (`profiles/<profile>/stats/<scope>.dat`), and the profile's combined view leaves creative mode out. On by default; off is vanilla
    /// 1.6.4's one record per user in the game folder (`stats/stats_<user>_unsent.dat`).
    pub stats_per_world: bool,
    /// EXT-STATS (an extension, default off; `--modern-stats-screen`, `MC_MODERN_STATS_SCREEN`): the Statistics button opens the modern-style
    /// statistics screen (tabs General / Items / Mobs) instead of vanilla's.
    pub modern_stats_screen: bool,
    /// The Rust client's graphics options (client performance / Vulkan track): written to `rust-graphics.txt` for each Rust launch.
    pub graphics: GraphicsSettings,
    /// The launcher's own look: false = the light content panel (the default), true = the dark one. Only the launcher reads it.
    pub launcher_dark: bool,
}

/// The graphics options file the launcher writes into the Rust client's game folder, and passes as `--graphics`.
pub const GRAPHICS_FILE: &str = "rust-graphics.txt";

/// The first line of a `rust-graphics.txt` the game wrote (its in-game Rust Graphics screens, VK-UI; the client's `gfx_options::GAME_MARKER`).
/// The launcher takes the values of such a file over ([`Layout::adopt_game_graphics`]) and writes its own header back.
pub const GAME_MARKER: &str = "# written by the game";

/// The Rust client's graphics options (decision D6 of `docs/CLIENT_PERF_VULKAN.md`). Nested in [`Settings`] with serde defaults, so a
/// `launcher.json` from before loads with the defaults. The in-game sub-screen will edit the same file later.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct GraphicsSettings {
    /// `renderer` (VK5): `gl` (the vanilla-exact OpenGL renderer, default) or `vulkan` (needs a client build with Vulkan and a device that
    /// meets the baseline; otherwise the client says why and uses GL). Anything else is written as `gl`.
    pub renderer: String,
    /// `particle_culling`: a particle wholly outside the view is not built. Changes no pixel; on by default.
    pub particle_culling: bool,
    /// `client_relight` (VK-L): draw with light recomputed from the blocks, so the dark patches vanilla leaves after world generation
    /// are lit as vanilla itself shows them after a block update. Not vanilla's look by default: off.
    pub client_relight: bool,
    /// `rod_fix` (VK-R, not vanilla): the fishing line leaves the rod's tip as drawn. Off with the GL renderer (exactly vanilla), on
    /// with the Vulkan one ([`rod_fix_default`]).
    pub rod_fix: bool,
    /// `lazy_animation` (SOD-8, not vanilla, invisible): animated textures are written to the graphics card only when drawn. Off with the GL
    /// renderer, on with the Vulkan one ([`lazy_animation_default`]).
    pub lazy_animation: bool,
    /// `slab_shading_fix` (VK-S, not vanilla): a top slab or an upside-down stair also takes the light of its open lower half, so the walls
    /// and ceilings beside it lose the black band vanilla draws. Off: the vanilla look.
    pub slab_shading_fix: bool,
    /// `fps_limit` (VK-F): none = the game's own Performance option decides (the key is not written); `Some(0)` = unlimited; otherwise 10 to 260
    /// frames per second in steps of 10 ([`FPS_LIMIT_RANGE`]).
    pub fps_limit: Option<u32>,
    /// `frame_limiter` (VK-F): the smooth limiter (the default; no pixel changes) or vanilla's `Display.sync`.
    pub frame_limiter: FrameLimiter,
    /// `limiter_point` (VK-F): where the smooth limiter waits.
    pub limiter_point: LimiterPoint,
    /// `gpu_culling` (VK11, Vulkan renderer): the frustum and facing tests of the native terrain run in a compute pass, the opaque draws are
    /// `vkCmdDrawIndexedIndirectCount`. The picture is the same; [`GPU_CULLING_DEFAULT`] (the client's `gfx_options::GPU_CULLING_DEFAULT`).
    pub gpu_culling: bool,
    /// `vk_gpu_translucent` (SOD-7, Vulkan renderer): the translucent (water, glass) pass' commands are made on the GPU too, in the game's order. The
    /// picture is the same; [`VK_GPU_TRANSLUCENT_DEFAULT`] (the client's `gfx_options::VK_GPU_TRANSLUCENT_DEFAULT`).
    pub vk_gpu_translucent: bool,
    /// `section_graph` (SOD-6, Vulkan renderer) and `section_graph_gl` (the OpenGL renderer): terrain sections that no line of sight from the eye
    /// reaches past the drawn solid faces are not drawn. The picture is the same; [`SECTION_GRAPH_DEFAULT`] / off (the OpenGL renderer's call
    /// sequence is the parity reference).
    pub section_graph: bool,
    pub section_graph_gl: bool,
    /// `vk_opaque_front_to_back` (SOD-15, Vulkan renderer): the opaque terrain's regions are drawn nearest first (early-Z); the picture is the same,
    /// [`VK_OPAQUE_FRONT_TO_BACK_DEFAULT`] (the client's `gfx_options::VK_OPAQUE_FRONT_TO_BACK_DEFAULT`).
    pub vk_opaque_front_to_back: bool,
    /// `vk_solid_split` (SOD-10, Vulkan renderer): the opaque terrain's solid quads are drawn without the alpha test (early-Z); the picture is the same,
    /// [`VK_SOLID_SPLIT_DEFAULT`] (the client's `gfx_options::VK_SOLID_SPLIT_DEFAULT`).
    pub vk_solid_split: bool,
    /// `vk_watertight_seams` (SOD-6b, Vulkan renderer; not vanilla): the terrain's vertices are seam-exact, [`VK_WATERTIGHT_DEFAULT`].
    pub vk_watertight_seams: bool,
    /// `vk_vertex_palette` (SOD-5, Vulkan renderer): the terrain's vertices are 16 bytes (a palette of the exact values per section), [`VK_VERTEX_PALETTE_DEFAULT`].
    pub vk_vertex_palette: bool,
    /// `emu_thread` (EP2, Vulkan renderer): the GL emulator's work on a worker thread. The picture is the same; [`EMU_THREAD_DEFAULT`].
    pub emu_thread: bool,
    /// `entity_indirect` (SOD-16, Vulkan renderer): a batch of entities is one indirect draw. The picture is the same; [`ENTITY_INDIRECT_DEFAULT`].
    pub entity_indirect: bool,
    /// `vk_dry_entities_sink` (SOD-17, Vulkan renderer): a hidden entity's GL calls go to a sink, the emulator gets the net state change. The picture is the same; [`VK_DRY_ENTITIES_SINK_DEFAULT`].
    pub vk_dry_entities_sink: bool,
    /// `vk_native_model_walk` (SOD-18, Vulkan renderer with the worker thread): the model code's matrix ops reach the emulator in batches. The picture is the same; [`VK_NATIVE_MODEL_WALK_DEFAULT`].
    pub vk_native_model_walk: bool,
    /// `vk_cached_clouds` (SOD-20, Vulkan renderer): the fancy clouds are a mesh kept on the graphics card, the scroll is added by its vertex shader. The picture is the same; [`VK_CACHED_CLOUDS_DEFAULT`].
    pub vk_cached_clouds: bool,
    /// `render_distance` (VK-RD, Vulkan renderer): chunks drawn, 2 to 32 ([`RENDER_DISTANCE_RANGE`]), instead of the game's Far / Normal / Short /
    /// Tiny presets (16 / 8 / 4 / 2 chunks). It is also the single-player server's view distance (over `server_view_distance`), and on a server the
    /// client draws what the server sends. The OpenGL renderer keeps the presets and ignores it.
    pub render_distance: u32,
    /// `render_distance_gl` (VK-UI): the OpenGL renderer's render distance in chunks, 2 to 16 ([`GL_RENDER_DISTANCE_RANGE`]), for a distance that is not one of the
    /// presets (16 / 8 / 4 / 2); none (the default, not written) = the game's own Render Distance option decides. The in-game slider writes it.
    pub render_distance_gl: Option<u32>,
    /// `vk_tier` (M0, Vulkan renderer): `auto` uses the modern paths (bindless entity textures: model parts with different textures share a batch) where the
    /// graphics card has descriptor indexing; `baseline` never; `modern` insists (and says so when the card cannot).
    pub vk_tier: VkTier,
    /// `terrain_path` (VK7b, Vulkan renderer): the native terrain pass, or the game's display lists through the GL emulator (debugging, comparison).
    pub terrain_path: DrawPath,
    /// `particle_path` (VK7b, Vulkan renderer): instanced billboards, or the emulator's immediate mode.
    pub particle_path: DrawPath,
    /// `entity_path` (N1, Vulkan renderer): instanced model parts, or one display list per part through the emulator.
    pub entity_path: DrawPath,
    /// `gui_path` (N2, Vulkan renderer): glyphs and GUI batches handed to the renderer whole and merged, or every GL call through the emulator.
    pub gui_path: DrawPath,
    /// `sky_path` (N5, Vulkan renderer): the sky's display lists as a few merged draws, or one draw per tile through the emulator.
    pub sky_path: DrawPath,
    /// `item_path` (N3, Vulkan renderer): the extruded item sprites as cached meshes drawn as instances, or the tesselator batches through the emulator.
    pub item_path: DrawPath,
    /// `particle_amount_<group>` (VK-P, not vanilla): the per cent of the particles each group makes that are kept (100 = vanilla), in
    /// the order of [`PARTICLE_AMOUNTS`].
    pub particle_amounts: [u8; PARTICLE_AMOUNTS.len()],
    /// `potion_particles` (VK-P, not vanilla): off drops the potion swirls of mobs and witches.
    pub potion_particles: bool,
    /// `far_block_particles` (VK-P, not vanilla): off drops the block-break chips farther than 8 blocks from the camera.
    pub far_block_particles: bool,
    /// `weather_opacity` (EXT-RAIN, not vanilla): the rain and snow's alpha in per cent (100 = vanilla).
    pub weather_opacity: u8,
    /// `sound_<category>` (EXT-SND, not vanilla): the volume level of each sound category in per cent (100 = vanilla), in the order of
    /// [`SOUND_LEVELS`]. The game's Options > "Music & Sounds..." edits them too and applies them at once.
    pub sound_levels: [u8; SOUND_LEVELS.len()],
    /// `zoom_key` (EXT-ZOOM, not vanilla): holding the zoom key (C, rebindable in the game's Controls) zooms; on by default.
    pub zoom_key: bool,
    /// `zoom_amount` (EXT-ZOOM2, not vanilla): the zoom's divisor, 2 to 10 (4 is the plain zoom).
    pub zoom_amount: u8,
    /// `zoom_easing` (EXT-ZOOM2): the zoom glides in and out; off by default.
    pub zoom_easing: bool,
    /// `zoom_easing_speed` (EXT-ZOOM2): 1 to 10.
    pub zoom_easing_speed: u8,
    /// `zoom_scroll` (EXT-ZOOM2): the wheel sets the zoom amount while the zoom key is held; off by default (the wheel is the hotbar's).
    pub zoom_scroll: bool,
    /// `zoom_hide` (EXT-ZOOM2): what the HUD leaves out while zoomed, one of [`ZOOM_HIDES`].
    pub zoom_hide: String,
    /// `depth_fog` (EXT-DEPTHFOG, not vanilla unless 100): the darkening of the fog colour towards the void in per cent (100 = vanilla).
    pub depth_fog: u8,
    /// `connected_textures` (EXT-CTM, not vanilla): connected textures for glass (and panes and bars); off = vanilla.
    pub connected_textures: ConnectedTextures,
    /// The "Details" toggles (VK-D, not vanilla; all vanilla by default).
    pub details: DetailSettings,
    /// The fog presets and the custom fog curve (VK-FOG, not vanilla; vanilla fog by default).
    pub fog: FogSettings,
    /// Mipmaps and anisotropic filtering of the Vulkan terrain (F5, not vanilla; both off by default).
    pub mip: MipSettings,
    /// The light level overlay (EXT-LIGHTOV, not vanilla; off by default): the game's F9 key flips `on`.
    pub light_overlay: LightOverlaySettings,
}

/// The `light_overlay_mode` choices: the file's value and the launcher's label. The first is the default.
pub const OVERLAY_MODES: [(&str, &str); 4] = [("cross", "Cross"), ("carpet", "Carpet"), ("number", "Numbers"), ("marker", "Marker")];
/// The `light_overlay_source` choices: the file's value and the label. The first is the default.
pub const OVERLAY_SOURCES: [(&str, &str); 2] = [("block", "Block light"), ("both", "Block and sky light")];
/// The `light_overlay_radius` range in blocks, and its default.
pub const OVERLAY_RADIUS_RANGE: std::ops::RangeInclusive<u8> = 4..=32;
pub const OVERLAY_RADIUS_DEFAULT: u8 = 16;
/// The highest `light_overlay_red` (1.6.4's spawn rule: a mob spawns at light 7 or less).
pub const OVERLAY_RED_MAX: u8 = 7;

/// The light level overlay keys of the Rust client (EXT-LIGHTOV). Nested in [`GraphicsSettings`] with serde defaults.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct LightOverlaySettings {
    /// `light_overlay`: shown from the start (the key flips it in the game).
    pub on: bool,
    /// `light_overlay_mode`: one of [`OVERLAY_MODES`]; anything else is written as `cross`.
    pub mode: String,
    /// `light_overlay_radius`: in blocks, written within [`OVERLAY_RADIUS_RANGE`].
    pub radius: u8,
    /// `light_overlay_red`: red at or below this light level, 0 to [`OVERLAY_RED_MAX`].
    pub red_max: u8,
    /// `light_overlay_source`: one of [`OVERLAY_SOURCES`]; anything else is written as `block`.
    pub source: String,
    /// `light_overlay_hide_safe`: only the red marks.
    pub hide_safe: bool,
}

impl Default for LightOverlaySettings {
    fn default() -> Self {
        Self { on: false, mode: OVERLAY_MODES[0].0.to_string(), radius: OVERLAY_RADIUS_DEFAULT, red_max: 0, source: OVERLAY_SOURCES[0].0.to_string(), hide_safe: false }
    }
}

impl LightOverlaySettings {
    /// The `key=value` pairs of the six keys, in the order of the file.
    pub fn entries(&self) -> Vec<(&'static str, String)> {
        let onoff = |b: bool| if b { "on" } else { "off" }.to_string();
        let mode = OVERLAY_MODES.iter().find(|(k, _)| *k == self.mode).unwrap_or(&OVERLAY_MODES[0]).0;
        let source = OVERLAY_SOURCES.iter().find(|(k, _)| *k == self.source).unwrap_or(&OVERLAY_SOURCES[0]).0;
        vec![
            ("light_overlay", onoff(self.on)),
            ("light_overlay_mode", mode.to_string()),
            ("light_overlay_radius", self.radius.clamp(*OVERLAY_RADIUS_RANGE.start(), *OVERLAY_RADIUS_RANGE.end()).to_string()),
            ("light_overlay_red", self.red_max.min(OVERLAY_RED_MAX).to_string()),
            ("light_overlay_source", source.to_string()),
            ("light_overlay_hide_safe", onoff(self.hide_safe)),
        ]
    }
}

/// The `mipmap_levels` choices: the file's value and the launcher's label. The first is the default (off: vanilla has no mipmaps).
pub const MIPMAP_LEVELS: [(&str, &str); 5] = [("0", "Off (vanilla)"), ("1", "1 level"), ("2", "2 levels"), ("3", "3 levels"), ("4", "4 levels")];
/// The `anisotropic` choices: the file's value and the label. The first is the default.
pub const ANISOTROPIC_CHOICES: [(&str, &str); 5] = [("off", "Off"), ("2", "2x"), ("4", "4x"), ("8", "8x"), ("16", "16x")];

/// The mipmap and anisotropic filtering keys of the Rust client's Vulkan terrain (F5). Nested in [`GraphicsSettings`] with serde defaults.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct MipSettings {
    /// `mipmap_levels`: one of [`MIPMAP_LEVELS`]; anything else is written as `0`.
    pub levels: String,
    /// `anisotropic`: one of [`ANISOTROPIC_CHOICES`] (only works with mipmaps); anything else is written as `off`.
    pub anisotropic: String,
}

impl Default for MipSettings {
    fn default() -> Self {
        Self { levels: MIPMAP_LEVELS[0].0.to_string(), anisotropic: ANISOTROPIC_CHOICES[0].0.to_string() }
    }
}

impl MipSettings {
    /// The `key=value` pairs of the two keys, in the order of the file.
    pub fn entries(&self) -> Vec<(&'static str, String)> {
        let levels = MIPMAP_LEVELS.iter().find(|(k, _)| *k == self.levels).unwrap_or(&MIPMAP_LEVELS[0]).0;
        let aniso = ANISOTROPIC_CHOICES.iter().find(|(k, _)| *k == self.anisotropic).unwrap_or(&ANISOTROPIC_CHOICES[0]).0;
        vec![("mipmap_levels", levels.to_string()), ("anisotropic", aniso.to_string())]
    }
}

/// The `fog_mode` choices: the file's value and the launcher's label. The first is the default.
pub const FOG_MODES: [(&str, &str); 3] = [("vanilla", "Vanilla"), ("preset", "Preset (OptiFine's Fog Start)"), ("curve", "Custom curve (Vulkan only)")];
/// The `fog_start` choices: the file's value and the label. `0.8` is the default.
pub const FOG_STARTS: [(&str, &str); 5] = [("off", "Off (no fog)"), ("0.8", "0.8 (thin)"), ("0.6", "0.6"), ("0.4", "0.4"), ("0.2", "0.2 (thickest)")];
/// The default `fog_curve`: vanilla's linear fog (none up to a quarter of the render distance, full at it).
pub const FOG_CURVE_DEFAULT: &str = "0.25:0,1:1";
/// The most points of a fog curve (the client's `fog_options::MAX_CURVE_POINTS`).
pub const FOG_CURVE_MAX_POINTS: usize = 16;

/// The fog presets and curve of the Rust client's graphics (VK-FOG). Nested in [`GraphicsSettings`] with serde defaults.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct FogSettings {
    /// `fog_mode`: one of [`FOG_MODES`]; anything else is written as `vanilla`.
    pub mode: String,
    /// `fog_start`: one of [`FOG_STARTS`] (used by the preset mode); anything else is written as `0.8`.
    pub start: String,
    /// `fog_curve`: `x:y,x:y,...` (used by the curve mode); written as typed when it is a valid curve, else as [`FOG_CURVE_DEFAULT`].
    pub curve: String,
}

impl Default for FogSettings {
    fn default() -> Self {
        Self { mode: FOG_MODES[0].0.to_string(), start: FOG_STARTS[1].0.to_string(), curve: FOG_CURVE_DEFAULT.to_string() }
    }
}

/// What is wrong with a `fog_curve` text, if anything (the client's `FogCurve::parse` has the same rules: 2 to 16 points `x:y`, x and y from 0 to 1,
/// x strictly increasing).
pub fn fog_curve_error(text: &str) -> Option<String> {
    let mut prev: Option<f32> = None;
    let mut n = 0;
    for (i, part) in text.split(',').enumerate() {
        let part = part.trim();
        let Some((x, y)) = part.split_once(':') else { return Some(format!("point {} '{part}' is not x:y", i + 1)) };
        let (Ok(x), Ok(y)) = (x.trim().parse::<f32>(), y.trim().parse::<f32>()) else {
            return Some(format!("point {} '{part}' has a coordinate that is not a number", i + 1));
        };
        if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
            return Some(format!("point {} '{part}' is not from 0 to 1", i + 1));
        }
        if prev.is_some_and(|p| x <= p) {
            return Some(format!("point {} '{part}': x must come after the previous x", i + 1));
        }
        prev = Some(x);
        n += 1;
    }
    if n < 2 {
        return Some(format!("needs at least 2 points, has {n}"));
    }
    if n > FOG_CURVE_MAX_POINTS {
        return Some(format!("has {n} points, at most {FOG_CURVE_MAX_POINTS}"));
    }
    None
}

impl FogSettings {
    /// The `key=value` pairs of the fog keys, in the order of the file.
    pub fn entries(&self) -> Vec<(&'static str, String)> {
        let mode = FOG_MODES.iter().find(|(k, _)| *k == self.mode).unwrap_or(&FOG_MODES[0]).0;
        let start = FOG_STARTS.iter().find(|(k, _)| *k == self.start).unwrap_or(&FOG_STARTS[1]).0;
        let curve = if fog_curve_error(&self.curve).is_none() { self.curve.trim().to_string() } else { FOG_CURVE_DEFAULT.to_string() };
        vec![("fog_mode", mode.to_string()), ("fog_start", start.to_string()), ("fog_curve", curve)]
    }
}

/// The Details toggles of the Rust client's graphics (VK-D): what to leave out of the picture, and the fog's reach. The defaults draw vanilla's
/// frame; `fps_overlay` is the one Rust-only addition (off). The keys are the client's `gfx_options` Details block.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct DetailSettings {
    /// `fog_scale` in percent (100 = vanilla): the render-distance fog starts and ends at this share of its distance.
    pub fog_scale_percent: u32,
    /// `sky`: the sky planes, the horizon's dark disc and the sunrise glow.
    pub sky: bool,
    /// `stars`.
    pub stars: bool,
    /// `sun_moon`.
    pub sun_moon: bool,
    /// `clouds`.
    pub clouds: bool,
    /// `animated_textures`: off, water, lava, fire, the portal, the compass and the clock keep their first frame.
    pub animated_textures: bool,
    /// `name_tags`.
    pub name_tags: bool,
    /// `beacon_beam`.
    pub beacon_beam: bool,
    /// `fps_overlay`: a small frame-rate counter at the top left (off).
    pub fps_overlay: bool,
}

/// The range of the fog slider, in percent (the client's `gfx_options::FOG_SCALE_RANGE` times 100).
/// The keys of the zoom after `zoom_key` (EXT-ZOOM2; the client's `gfx_options::ZOOM_KEYS`).
pub const ZOOM_KEYS: [&str; 5] = ["zoom_amount", "zoom_easing", "zoom_easing_speed", "zoom_scroll", "zoom_hide"];
/// The range of the zoom amount (the client's `zoom::AMOUNT_RANGE`) and its default.
pub const ZOOM_AMOUNT_RANGE: (u8, u8) = (2, 10);
pub const ZOOM_AMOUNT_DEFAULT: u8 = 4;
/// The range of the easing speed (the client's `zoom::SPEED_RANGE`) and its default.
pub const ZOOM_SPEED_RANGE: (u8, u8) = (1, 10);
pub const ZOOM_SPEED_DEFAULT: u8 = 5;
/// The choices of `zoom_hide`: what the HUD leaves out while zoomed (file value, label).
pub const ZOOM_HIDES: [(&str, &str); 4] = [("nothing", "Nothing"), ("crosshair", "Crosshair"), ("hud", "HUD"), ("both", "Crosshair and HUD")];

pub const FOG_SCALE_PERCENT_RANGE: std::ops::RangeInclusive<u32> = 25..=400;

/// The `fog_scale` value for a percentage (clamped to the slider's range): `100` -> `1`, `85` -> `0.85`, `250` -> `2.5`.
pub fn fog_scale_text(percent: u32) -> String {
    let p = percent.clamp(*FOG_SCALE_PERCENT_RANGE.start(), *FOG_SCALE_PERCENT_RANGE.end());
    format!("{}.{:02}", p / 100, p % 100).trim_end_matches('0').trim_end_matches('.').to_string()
}

impl Default for DetailSettings {
    fn default() -> Self {
        Self { fog_scale_percent: 100, sky: true, stars: true, sun_moon: true, clouds: true, animated_textures: true, name_tags: true, beacon_beam: true, fps_overlay: false }
    }
}

impl DetailSettings {
    /// The `key=value` pairs of the Details keys, in the order of the file.
    pub fn entries(&self) -> Vec<(&'static str, String)> {
        let onoff = |b: bool| if b { "on" } else { "off" }.to_string();
        vec![
            ("fog_scale", fog_scale_text(self.fog_scale_percent)),
            ("sky", onoff(self.sky)),
            ("stars", onoff(self.stars)),
            ("sun_moon", onoff(self.sun_moon)),
            ("clouds", onoff(self.clouds)),
            ("animated_textures", onoff(self.animated_textures)),
            ("name_tags", onoff(self.name_tags)),
            ("beacon_beam", onoff(self.beacon_beam)),
            ("fps_overlay", onoff(self.fps_overlay)),
        ]
    }
}

/// The `frame_limiter` choices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FrameLimiter {
    #[default]
    Smooth,
    Vanilla,
}

impl FrameLimiter {
    pub fn key(self) -> &'static str {
        match self {
            Self::Smooth => "smooth",
            Self::Vanilla => "vanilla",
        }
    }
}

/// The `vk_tier` choices (the client's `gfx_options::VkTier`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VkTier {
    #[default]
    Auto,
    Baseline,
    Modern,
}

impl VkTier {
    pub fn key(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Baseline => "baseline",
            Self::Modern => "modern",
        }
    }
}

/// The `connected_textures` choices (the client's `ctm::CtmLevel`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ConnectedTextures {
    #[default]
    #[serde(rename = "off")]
    Off,
    #[serde(rename = "pack")]
    Pack,
    #[serde(rename = "glass")]
    Glass,
    #[serde(rename = "glass+panes")]
    GlassPanes,
}

impl ConnectedTextures {
    pub fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Pack => "pack",
            Self::Glass => "glass",
            Self::GlassPanes => "glass+panes",
        }
    }
}

/// The `terrain_path` / `particle_path` / `entity_path` / `gui_path` / `sky_path` choices (the client's `gfx_options::DrawPath`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DrawPath {
    #[default]
    Native,
    Emulated,
}

impl DrawPath {
    pub fn key(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Emulated => "emulated",
        }
    }
}

/// The `limiter_point` choices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimiterPoint {
    BeforeInput,
    AfterPresent,
    #[default]
    BeforePresent,
}

impl LimiterPoint {
    pub fn key(self) -> &'static str {
        match self {
            Self::BeforeInput => "before_input",
            Self::AfterPresent => "after_present",
            Self::BeforePresent => "before_present",
        }
    }
}

/// The launcher's FPS slider: 10 to 260 in steps of 10 (the slider's last notch, [`FPS_LIMIT_UNLIMITED_NOTCH`], is Unlimited).
pub const FPS_LIMIT_RANGE: std::ops::RangeInclusive<u32> = 10..=260;
pub const FPS_LIMIT_UNLIMITED_NOTCH: u32 = 270;

/// The `fps_limit` value of the file for a setting (`Some(0)` is `unlimited`; other values are clamped to the slider's range and step).
pub fn fps_limit_text(limit: u32) -> String {
    if limit == 0 {
        return "unlimited".to_string();
    }
    let n = (limit.clamp(*FPS_LIMIT_RANGE.start(), *FPS_LIMIT_RANGE.end()) + 5) / 10 * 10;
    n.min(*FPS_LIMIT_RANGE.end()).to_string()
}

/// The base keys of `rust-graphics.txt` (so the launcher can drop an `MC_GFX_<KEY>` of its own environment for each; the particle
/// keys of VK-P are dropped too, see [`PARTICLE_AMOUNTS`] and `potion_particles` / `far_block_particles`).
pub const GRAPHICS_KEYS: [&str; 30] = [
    "renderer",
    "particle_culling",
    "client_relight",
    "rod_fix",
    "lazy_animation",
    "slab_shading_fix",
    "fps_limit",
    "frame_limiter",
    "limiter_point",
    "gpu_culling",
    "vk_gpu_translucent",
    "vk_opaque_front_to_back",
    "vk_solid_split",
    "section_graph",
    "section_graph_gl",
    "vk_watertight_seams",
    "vk_vertex_palette",
    "emu_thread",
    "entity_indirect",
    "vk_dry_entities_sink",
    "vk_native_model_walk",
    "vk_cached_clouds",
    "render_distance",
    "vk_tier",
    "terrain_path",
    "particle_path",
    "entity_path",
    "gui_path",
    "sky_path",
    "item_path",
];

/// The Vulkan renderer's render distance in chunks (`render_distance`, VK-RD): the accepted range (the client's `gfx_options::RENDER_DISTANCE_RANGE`)
/// and the default, 12 (modern Minecraft's).
pub const RENDER_DISTANCE_RANGE: std::ops::RangeInclusive<u32> = 2..=32;
pub const RENDER_DISTANCE_DEFAULT: u32 = 12;
/// The range of `render_distance_gl` (the client's `gfx_options::GL_RENDER_DISTANCE_RANGE`): vanilla's Far, 16 chunks, is the most.
pub const GL_RENDER_DISTANCE_RANGE: std::ops::RangeInclusive<u32> = 2..=16;

/// The default of `gpu_culling` (the client's `gfx_options::GPU_CULLING_DEFAULT`).
pub const GPU_CULLING_DEFAULT: bool = true;

/// The default of `vk_gpu_translucent` (the client's `gfx_options::VK_GPU_TRANSLUCENT_DEFAULT`).
pub const VK_GPU_TRANSLUCENT_DEFAULT: bool = true;

/// The default of `vk_opaque_front_to_back` (the client's `gfx_options::VK_OPAQUE_FRONT_TO_BACK_DEFAULT`).
pub const VK_OPAQUE_FRONT_TO_BACK_DEFAULT: bool = true;

/// The default of `vk_solid_split` (the client's `gfx_options::VK_SOLID_SPLIT_DEFAULT`).
pub const VK_SOLID_SPLIT_DEFAULT: bool = false;

/// The default of `section_graph` (the client's `gfx_options::SECTION_GRAPH_DEFAULT`).
pub const SECTION_GRAPH_DEFAULT: bool = true;

/// The default of `vk_watertight_seams` (the client's `gfx_options::VK_WATERTIGHT_DEFAULT`).
pub const VK_WATERTIGHT_DEFAULT: bool = true;

/// The default of `vk_vertex_palette` (the client's `gfx_options::VK_VERTEX_PALETTE_DEFAULT`).
pub const VK_VERTEX_PALETTE_DEFAULT: bool = true;

/// The default of `entity_indirect` (the client's `gfx_options::ENTITY_INDIRECT_DEFAULT`).
pub const ENTITY_INDIRECT_DEFAULT: bool = true;

/// The default of `vk_dry_entities_sink` (the client's `gfx_options::VK_DRY_ENTITIES_SINK_DEFAULT`).
pub const VK_DRY_ENTITIES_SINK_DEFAULT: bool = true;

/// The default of `vk_native_model_walk` (the client's `gfx_options::VK_NATIVE_MODEL_WALK_DEFAULT`).
pub const VK_NATIVE_MODEL_WALK_DEFAULT: bool = true;
/// The default of `vk_cached_clouds` (the client's `gfx_options::VK_CACHED_CLOUDS_DEFAULT`).
pub const VK_CACHED_CLOUDS_DEFAULT: bool = true;

/// The default of `emu_thread` (the client's `gfx_options::EMU_THREAD_DEFAULT`).
pub const EMU_THREAD_DEFAULT: bool = true;

/// The particle groups of the amounts (VK-P): the file's key of each and the label the launcher shows. The client's
/// `gfx_options::PARTICLE_GROUPS` has the same keys in the same order.
pub const PARTICLE_AMOUNTS: [(&str, &str); 10] = [
    ("particle_amount_block_break", "Block break"),
    ("particle_amount_explosion", "Explosion"),
    ("particle_amount_smoke", "Smoke"),
    ("particle_amount_water", "Water and rain splash"),
    ("particle_amount_potion", "Potion swirl"),
    ("particle_amount_crit", "Crit"),
    ("particle_amount_portal", "Portal"),
    ("particle_amount_redstone", "Redstone dust"),
    ("particle_amount_flame", "Flame and lava"),
    ("particle_amount_other", "Other"),
];

/// The sound categories of the volume levels (EXT-SND): the file's key of each and the label the launcher shows. The client's
/// `sound_category::KEYS` has the same keys in the same order.
pub const SOUND_LEVELS: [(&str, &str); 9] = [
    ("sound_master", "Master volume"),
    ("sound_music", "Music"),
    ("sound_jukebox", "Jukebox / note blocks"),
    ("sound_weather", "Weather"),
    ("sound_blocks", "Blocks"),
    ("sound_hostile", "Hostile creatures"),
    ("sound_friendly", "Friendly creatures"),
    ("sound_players", "Players"),
    ("sound_ambient", "Ambient / environment"),
];

/// The renderers the Rust client knows (`renderer` in the file); the first is the default.
pub const GRAPHICS_RENDERERS: [&str; 2] = ["gl", "vulkan"];

/// The value written for `renderer`: a known name, else the default.
pub fn renderer_value(name: &str) -> &'static str {
    GRAPHICS_RENDERERS.into_iter().find(|r| *r == name).unwrap_or(GRAPHICS_RENDERERS[0])
}

/// The default of `rod_fix` for a renderer (the client's `gfx_options::default_rod_fix`): off for `gl`, on for `vulkan`.
pub fn rod_fix_default(renderer: &str) -> bool {
    renderer == "vulkan"
}

/// The default of `lazy_animation` for a renderer (the client's `gfx_options::default_lazy_animation`): off for `gl`, on for `vulkan`.
pub fn lazy_animation_default(renderer: &str) -> bool {
    renderer == "vulkan"
}

impl Default for GraphicsSettings {
    fn default() -> Self {
        Self {
            renderer: GRAPHICS_RENDERERS[0].to_string(),
            particle_culling: true,
            client_relight: false,
            rod_fix: rod_fix_default(GRAPHICS_RENDERERS[0]),
            lazy_animation: lazy_animation_default(GRAPHICS_RENDERERS[0]),
            slab_shading_fix: false,
            fps_limit: None,
            frame_limiter: FrameLimiter::default(),
            limiter_point: LimiterPoint::default(),
            gpu_culling: GPU_CULLING_DEFAULT,
            vk_gpu_translucent: VK_GPU_TRANSLUCENT_DEFAULT,
            vk_opaque_front_to_back: VK_OPAQUE_FRONT_TO_BACK_DEFAULT,
            vk_solid_split: VK_SOLID_SPLIT_DEFAULT,
            section_graph: SECTION_GRAPH_DEFAULT,
            section_graph_gl: false,
            vk_watertight_seams: VK_WATERTIGHT_DEFAULT,
            vk_vertex_palette: VK_VERTEX_PALETTE_DEFAULT,
            emu_thread: EMU_THREAD_DEFAULT,
            entity_indirect: ENTITY_INDIRECT_DEFAULT,
            vk_dry_entities_sink: VK_DRY_ENTITIES_SINK_DEFAULT,
            vk_native_model_walk: VK_NATIVE_MODEL_WALK_DEFAULT,
            vk_cached_clouds: VK_CACHED_CLOUDS_DEFAULT,
            render_distance: RENDER_DISTANCE_DEFAULT,
            render_distance_gl: None,
            vk_tier: VkTier::default(),
            terrain_path: DrawPath::default(),
            particle_path: DrawPath::default(),
            entity_path: DrawPath::default(),
            gui_path: DrawPath::default(),
            sky_path: DrawPath::default(),
            item_path: DrawPath::default(),
            particle_amounts: [100; PARTICLE_AMOUNTS.len()],
            potion_particles: true,
            far_block_particles: true,
            weather_opacity: 100,
            sound_levels: [100; SOUND_LEVELS.len()],
            zoom_key: true,
            zoom_amount: ZOOM_AMOUNT_DEFAULT,
            zoom_easing: false,
            zoom_easing_speed: ZOOM_SPEED_DEFAULT,
            zoom_scroll: false,
            zoom_hide: ZOOM_HIDES[0].0.to_string(),
            depth_fog: 100,
            connected_textures: ConnectedTextures::Off,
            details: DetailSettings::default(),
            fog: FogSettings::default(),
            mip: MipSettings::default(),
            light_overlay: LightOverlaySettings::default(),
        }
    }
}

impl GraphicsSettings {
    /// The `key=value` pairs of the file, in the file's order (every key, so the client never depends on its own defaults; `fps_limit` only
    /// when the launcher sets one: absent, the game's Performance option decides).
    pub fn entries(&self) -> Vec<(&'static str, String)> {
        let mut v = vec![
            ("renderer", renderer_value(&self.renderer).to_string()),
            ("particle_culling", if self.particle_culling { "on" } else { "off" }.to_string()),
            ("client_relight", if self.client_relight { "on" } else { "off" }.to_string()),
            ("rod_fix", if self.rod_fix { "on" } else { "off" }.to_string()),
        ("lazy_animation", if self.lazy_animation { "on" } else { "off" }.to_string()),
            ("slab_shading_fix", if self.slab_shading_fix { "on" } else { "off" }.to_string()),
        ];
        if let Some(limit) = self.fps_limit {
            v.push(("fps_limit", fps_limit_text(limit)));
        }
        v.push(("frame_limiter", self.frame_limiter.key().to_string()));
        v.push(("limiter_point", self.limiter_point.key().to_string()));
        v.push(("gpu_culling", if self.gpu_culling { "on" } else { "off" }.to_string()));
        v.push(("vk_gpu_translucent", if self.vk_gpu_translucent { "on" } else { "off" }.to_string()));
        v.push(("vk_opaque_front_to_back", if self.vk_opaque_front_to_back { "on" } else { "off" }.to_string()));
        v.push(("vk_solid_split", if self.vk_solid_split { "on" } else { "off" }.to_string()));
        v.push(("section_graph", if self.section_graph { "on" } else { "off" }.to_string()));
        v.push(("section_graph_gl", if self.section_graph_gl { "on" } else { "off" }.to_string()));
        v.push(("vk_watertight_seams", if self.vk_watertight_seams { "on" } else { "off" }.to_string()));
        v.push(("vk_vertex_palette", if self.vk_vertex_palette { "on" } else { "off" }.to_string()));
        v.push(("emu_thread", if self.emu_thread { "on" } else { "off" }.to_string()));
        v.push(("entity_indirect", if self.entity_indirect { "on" } else { "off" }.to_string()));
        v.push(("vk_dry_entities_sink", if self.vk_dry_entities_sink { "on" } else { "off" }.to_string()));
        v.push(("vk_native_model_walk", if self.vk_native_model_walk { "on" } else { "off" }.to_string()));
        v.push(("vk_cached_clouds", if self.vk_cached_clouds { "on" } else { "off" }.to_string()));
        v.push(("render_distance", self.render_distance.clamp(*RENDER_DISTANCE_RANGE.start(), *RENDER_DISTANCE_RANGE.end()).to_string()));
        if let Some(gl) = self.render_distance_gl {
            v.push(("render_distance_gl", gl.clamp(*GL_RENDER_DISTANCE_RANGE.start(), *GL_RENDER_DISTANCE_RANGE.end()).to_string()));
        }
        v.push(("vk_tier", self.vk_tier.key().to_string()));
        v.push(("terrain_path", self.terrain_path.key().to_string()));
        v.push(("particle_path", self.particle_path.key().to_string()));
        v.push(("entity_path", self.entity_path.key().to_string()));
        v.push(("gui_path", self.gui_path.key().to_string()));
        v.push(("sky_path", self.sky_path.key().to_string()));
        v.push(("item_path", self.item_path.key().to_string()));
        v.extend(PARTICLE_AMOUNTS.iter().zip(self.particle_amounts).map(|((key, _), pct)| (*key, pct.to_string())));
        v.push(("potion_particles", if self.potion_particles { "on" } else { "off" }.to_string()));
        v.push(("far_block_particles", if self.far_block_particles { "on" } else { "off" }.to_string()));
        v.push(("weather_opacity", self.weather_opacity.to_string()));
        v.push(("zoom_key", if self.zoom_key { "on" } else { "off" }.to_string()));
        v.push(("zoom_amount", self.zoom_amount.clamp(ZOOM_AMOUNT_RANGE.0, ZOOM_AMOUNT_RANGE.1).to_string()));
        v.push(("zoom_easing", if self.zoom_easing { "on" } else { "off" }.to_string()));
        v.push(("zoom_easing_speed", self.zoom_easing_speed.clamp(ZOOM_SPEED_RANGE.0, ZOOM_SPEED_RANGE.1).to_string()));
        v.push(("zoom_scroll", if self.zoom_scroll { "on" } else { "off" }.to_string()));
        v.push(("zoom_hide", ZOOM_HIDES.iter().find(|(k, _)| *k == self.zoom_hide).unwrap_or(&ZOOM_HIDES[0]).0.to_string()));
        v.push(("depth_fog", self.depth_fog.min(100).to_string()));
        v.push(("connected_textures", self.connected_textures.key().to_string()));
        v.extend(SOUND_LEVELS.iter().zip(self.sound_levels).map(|((key, _), pct)| (*key, pct.to_string())));
        v.extend(self.details.entries());
        v.extend(self.fog.entries());
        v.extend(self.mip.entries());
        v.extend(self.light_overlay.entries());
        v
    }

    /// The options a `rust-graphics.txt` holds (the game writes one from its Rust Graphics screens, VK-UI): every key of the file in its own words,
    /// a key that is missing or has a value the launcher does not know takes the launcher's default. The rules are the client's: `on` / `off` (and
    /// `true`, `1`, `yes` ...), `fps_limit` is a number or `unlimited` (limited to the slider's 10 to 260 in steps of 10), `render_distance` 2 to 32,
    /// the amounts 0 to 100 (a `%` is fine), `fog_scale` a factor from 0.25 to 4, `fog_curve` only a valid curve.
    pub fn from_file_text(text: &str) -> GraphicsSettings {
        let mut map = std::collections::HashMap::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                map.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
            }
        }
        let get = |key: &str| map.get(key).map(String::as_str);
        let flag = |key: &str| {
            get(key).and_then(|v| match v.to_ascii_lowercase().as_str() {
                "on" | "true" | "1" | "yes" => Some(true),
                "off" | "false" | "0" | "no" => Some(false),
                _ => None,
            })
        };
        let mut g = GraphicsSettings::default();
        if let Some(r) = get("renderer").map(|v| v.to_ascii_lowercase()).and_then(|v| GRAPHICS_RENDERERS.into_iter().find(|r| *r == v)) {
            g.renderer = r.to_string();
        }
        // (the default of rod_fix follows the renderer chosen above)
        g.rod_fix = flag("rod_fix").unwrap_or_else(|| rod_fix_default(&g.renderer));
        // (the default of lazy_animation follows the renderer too)
        g.lazy_animation = flag("lazy_animation").unwrap_or_else(|| lazy_animation_default(&g.renderer));
        g.particle_culling = flag("particle_culling").unwrap_or(g.particle_culling);
        g.client_relight = flag("client_relight").unwrap_or(g.client_relight);
        g.slab_shading_fix = flag("slab_shading_fix").unwrap_or(g.slab_shading_fix);
        g.fps_limit = get("fps_limit").and_then(|v| match v.to_ascii_lowercase().as_str() {
            "unlimited" | "off" | "none" | "0" => Some(0),
            n => n.parse::<u32>().ok().map(|n| n.clamp(*FPS_LIMIT_RANGE.start(), *FPS_LIMIT_RANGE.end())),
        });
        let choice = |key: &str, options: &[&'static str]| get(key).map(|v| v.to_ascii_lowercase()).and_then(|v| options.iter().position(|o| *o == v));
        if let Some(i) = choice("frame_limiter", &["smooth", "vanilla"]) {
            g.frame_limiter = [FrameLimiter::Smooth, FrameLimiter::Vanilla][i];
        }
        if let Some(i) = choice("limiter_point", &["before_present", "before_input", "after_present"]) {
            g.limiter_point = [LimiterPoint::BeforePresent, LimiterPoint::BeforeInput, LimiterPoint::AfterPresent][i];
        }
        g.gpu_culling = flag("gpu_culling").unwrap_or(g.gpu_culling);
        g.vk_gpu_translucent = flag("vk_gpu_translucent").unwrap_or(g.vk_gpu_translucent);
        g.section_graph = flag("section_graph").unwrap_or(g.section_graph);
        g.section_graph_gl = flag("section_graph_gl").unwrap_or(g.section_graph_gl);
        g.vk_opaque_front_to_back = flag("vk_opaque_front_to_back").unwrap_or(g.vk_opaque_front_to_back);
        g.vk_solid_split = flag("vk_solid_split").unwrap_or(g.vk_solid_split);
        g.vk_watertight_seams = flag("vk_watertight_seams").unwrap_or(g.vk_watertight_seams);
        g.vk_vertex_palette = flag("vk_vertex_palette").unwrap_or(g.vk_vertex_palette);
        g.emu_thread = flag("emu_thread").unwrap_or(g.emu_thread);
        g.entity_indirect = flag("entity_indirect").unwrap_or(g.entity_indirect);
        g.vk_dry_entities_sink = flag("vk_dry_entities_sink").unwrap_or(g.vk_dry_entities_sink);
        g.vk_native_model_walk = flag("vk_native_model_walk").unwrap_or(g.vk_native_model_walk);
        g.vk_cached_clouds = flag("vk_cached_clouds").unwrap_or(g.vk_cached_clouds);
        if let Some(n) = get("render_distance").and_then(|v| v.parse::<i64>().ok()) {
            g.render_distance = n.clamp(i64::from(*RENDER_DISTANCE_RANGE.start()), i64::from(*RENDER_DISTANCE_RANGE.end())) as u32;
        }
        g.render_distance_gl = get("render_distance_gl")
            .and_then(|v| v.parse::<i64>().ok())
            .map(|n| n.clamp(i64::from(*GL_RENDER_DISTANCE_RANGE.start()), i64::from(*GL_RENDER_DISTANCE_RANGE.end())) as u32);
        if let Some(i) = choice("vk_tier", &["auto", "baseline", "modern"]) {
            g.vk_tier = [VkTier::Auto, VkTier::Baseline, VkTier::Modern][i];
        }
        for (key, slot) in [("terrain_path", &mut g.terrain_path), ("particle_path", &mut g.particle_path), ("entity_path", &mut g.entity_path), ("gui_path", &mut g.gui_path), ("sky_path", &mut g.sky_path), ("item_path", &mut g.item_path)] {
            if let Some(i) = choice(key, &["native", "emulated"]) {
                *slot = [DrawPath::Native, DrawPath::Emulated][i];
            }
        }
        for ((key, _), slot) in PARTICLE_AMOUNTS.iter().zip(g.particle_amounts.iter_mut()) {
            if let Some(p) = get(key).and_then(|v| v.trim_end_matches('%').trim().parse::<u8>().ok()).filter(|p| *p <= 100) {
                *slot = p;
            }
        }
        g.potion_particles = flag("potion_particles").unwrap_or(g.potion_particles);
        g.far_block_particles = flag("far_block_particles").unwrap_or(g.far_block_particles);
        if let Some(p) = get("weather_opacity").and_then(|v| v.trim_end_matches('%').trim().parse::<u8>().ok()).filter(|p| *p <= 100) {
            g.weather_opacity = p;
        }
        g.zoom_key = flag("zoom_key").unwrap_or(g.zoom_key);
        let ranged = |key: &str, lo: u8, hi: u8, unit: char| get(key).and_then(|v| v.trim_end_matches(unit).trim().parse::<u8>().ok()).filter(|n| (lo..=hi).contains(n));
        g.zoom_amount = ranged("zoom_amount", ZOOM_AMOUNT_RANGE.0, ZOOM_AMOUNT_RANGE.1, 'x').unwrap_or(g.zoom_amount);
        g.zoom_easing = flag("zoom_easing").unwrap_or(g.zoom_easing);
        g.zoom_easing_speed = ranged("zoom_easing_speed", ZOOM_SPEED_RANGE.0, ZOOM_SPEED_RANGE.1, ' ').unwrap_or(g.zoom_easing_speed);
        g.zoom_scroll = flag("zoom_scroll").unwrap_or(g.zoom_scroll);
        if let Some(h) = get("zoom_hide").map(|v| v.trim().to_ascii_lowercase()).and_then(|v| ZOOM_HIDES.iter().find(|(k, _)| *k == v)) {
            g.zoom_hide = h.0.to_string();
        }
        g.depth_fog = ranged("depth_fog", 0, 100, '%').unwrap_or(g.depth_fog);
        if let Some(i) = choice("connected_textures", &["off", "pack", "glass", "glass+panes"]) {
            g.connected_textures = [ConnectedTextures::Off, ConnectedTextures::Pack, ConnectedTextures::Glass, ConnectedTextures::GlassPanes][i];
        }
        for ((key, _), slot) in SOUND_LEVELS.iter().zip(g.sound_levels.iter_mut()) {
            if let Some(p) = get(key).and_then(|v| v.trim_end_matches('%').trim().parse::<u8>().ok()).filter(|p| *p <= 100) {
                *slot = p;
            }
        }
        if let Some(x) = get("fog_scale").and_then(|v| v.parse::<f32>().ok()).filter(|x| x.is_finite()) {
            g.details.fog_scale_percent = ((x * 100.0).round() as i64).clamp(i64::from(*FOG_SCALE_PERCENT_RANGE.start()), i64::from(*FOG_SCALE_PERCENT_RANGE.end())) as u32;
        }
        let d = &mut g.details;
        for (key, slot) in [
            ("sky", &mut d.sky),
            ("stars", &mut d.stars),
            ("sun_moon", &mut d.sun_moon),
            ("clouds", &mut d.clouds),
            ("animated_textures", &mut d.animated_textures),
            ("name_tags", &mut d.name_tags),
            ("beacon_beam", &mut d.beacon_beam),
            ("fps_overlay", &mut d.fps_overlay),
        ] {
            *slot = flag(key).unwrap_or(*slot);
        }
        if let Some(m) = get("fog_mode").map(|v| v.to_ascii_lowercase()).and_then(|v| FOG_MODES.iter().find(|(k, _)| *k == v)) {
            g.fog.mode = m.0.to_string();
        }
        if let Some(st) = get("fog_start").map(|v| v.to_ascii_lowercase()).and_then(|v| FOG_STARTS.iter().find(|(k, _)| *k == v)) {
            g.fog.start = st.0.to_string();
        }
        if let Some(c) = get("fog_curve").filter(|c| fog_curve_error(c).is_none()) {
            g.fog.curve = c.to_string();
        }
        if let Some(l) = get("mipmap_levels").map(|v| v.to_ascii_lowercase()).map(|v| if v == "off" { "0".to_string() } else { v }).and_then(|v| MIPMAP_LEVELS.iter().find(|(k, _)| *k == v)) {
            g.mip.levels = l.0.to_string();
        }
        if let Some(a) = get("anisotropic").map(|v| v.to_ascii_lowercase()).map(|v| v.trim_end_matches('x').to_string()).and_then(|v| ANISOTROPIC_CHOICES.iter().find(|(k, _)| *k == v)) {
            g.mip.anisotropic = a.0.to_string();
        }
        let l = &mut g.light_overlay;
        l.on = flag("light_overlay").unwrap_or(l.on);
        if let Some(m) = get("light_overlay_mode").map(|v| v.to_ascii_lowercase()).and_then(|v| OVERLAY_MODES.iter().find(|(k, _)| *k == v)) {
            l.mode = m.0.to_string();
        }
        if let Some(r) = get("light_overlay_radius").and_then(|v| v.trim().parse::<u8>().ok()).filter(|r| OVERLAY_RADIUS_RANGE.contains(r)) {
            l.radius = r;
        }
        if let Some(r) = get("light_overlay_red").and_then(|v| v.trim().parse::<u8>().ok()).filter(|r| *r <= OVERLAY_RED_MAX) {
            l.red_max = r;
        }
        if let Some(s) = get("light_overlay_source").map(|v| v.to_ascii_lowercase()).and_then(|v| OVERLAY_SOURCES.iter().find(|(k, _)| *k == v)) {
            l.source = s.0.to_string();
        }
        l.hide_safe = flag("light_overlay_hide_safe").unwrap_or(l.hide_safe);
        g
    }

    /// The text of `rust-graphics.txt`.
    pub fn file_text(&self) -> String {
        let mut text = String::from("# written by the launcher before each start; edit the options in the launcher\n");
        for (k, v) in self.entries() {
            text.push_str(&format!("{k}={v}\n"));
        }
        text
    }
}

/// The accepted simulation distances, and vanilla's.
pub const SIMULATION_DISTANCE_RANGE: std::ops::RangeInclusive<u32> = 1..=15;
pub const VANILLA_SIMULATION_DISTANCE: u32 = 7;
/// The accepted single-player view distances, and vanilla's.
pub const SERVER_VIEW_DISTANCE_RANGE: std::ops::RangeInclusive<u32> = 3..=15;
pub const VANILLA_SERVER_VIEW_DISTANCE: u32 = 10;

/// The range of the entity render distance slider, in percent.
pub const ENTITY_DISTANCE_RANGE: std::ops::RangeInclusive<u32> = 100..=400;

/// The `--entity-distance` value for a percentage (clamped to the slider's range): `100` -> `1`, `250` -> `2.5`.
pub fn entity_distance_factor(percent: u32) -> String {
    let p = percent.clamp(*ENTITY_DISTANCE_RANGE.start(), *ENTITY_DISTANCE_RANGE.end());
    // (hundredths exactly: a percentage is an integer, so the text is the factor to two places, trailing zeros dropped)
    let text = format!("{}.{:02}", p / 100, p % 100);
    text.trim_end_matches('0').trim_end_matches('.').to_string()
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
            background_fps: 0,
            perf_layer: true,
            uncapped_fps: false,
            ctrl_sprint: false,
            instant_dimension_travel: true,
            entity_distance_percent: 100,
            occlusion_culling: true,
            flight_recorder: true,
            flight_seconds: FLIGHT_SECONDS_DEFAULT,
            flight_key: "R".into(),
            skin_transparency: false,
            cull_leaves: 0,
            render_scale: 100,
            upscaler: "bilinear".into(),
            simulation_distance: VANILLA_SIMULATION_DISTANCE,
            server_view_distance: VANILLA_SERVER_VIEW_DISTANCE,
            announce_achievements: false,
            enchanting_rework: false,
            enchanting_hints: false,
            fast_chunk_fill: false,
            share_skin: true,
            stats_per_world: true,
            modern_stats_screen: false,
            graphics: GraphicsSettings::default(),
            launcher_dark: false,
        }
    }
}

/// A running game process with its output collected for the log view.
pub struct Running {
    pub title: String,
    child: Child,
    stdin: Option<ChildStdin>,
    pub log: Arc<Mutex<Vec<String>>>,
}

impl Running {
    pub fn spawn(title: String, mut cmd: Command, on_output: impl Fn() + Send + Sync + 'static) -> Result<Self, String> {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("could not start Java: {e}"))?;
        let log = Arc::new(Mutex::new(Vec::new()));
        let notify = Arc::new(on_output);
        for stream in [
            child.stdout.take().map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
            child.stderr.take().map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
        ]
        .into_iter()
        .flatten()
        {
            let log = Arc::clone(&log);
            let notify = Arc::clone(&notify);
            std::thread::spawn(move || {
                for line in BufReader::new(stream).lines().map_while(Result::ok) {
                    let mut l = log.lock().unwrap();
                    l.push(line);
                    if l.len() > 5000 {
                        l.drain(..1000);
                    }
                    drop(l);
                    notify();
                }
            });
        }
        let stdin = child.stdin.take();
        Ok(Self { title, child, stdin, log })
    }

    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Ask a server to save and stop, like typing `stop` in its console.
    pub fn send_command(&mut self, command: &str) {
        if let Some(stdin) = self.stdin.as_mut() {
            let _ = writeln!(stdin, "{command}");
            let _ = stdin.flush();
        }
    }

    pub fn kill(&mut self) {
        let _ = self.child.kill();
    }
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

    #[test]
    fn background_fps_defaults_to_off() {
        // a launcher.json from before the setting loads with the cap off
        let old: Settings = serde_json::from_str(r#"{"username":"Steve","memory_mb":2048}"#).unwrap();
        assert_eq!(old.background_fps, 0);
        assert_eq!(Settings::default().background_fps, 0);
    }

    #[test]
    fn perf_layer_defaults_on_and_switches_the_env() {
        // a launcher.json from before the setting loads with the layer on
        let old: Settings = serde_json::from_str(r#"{"username":"Steve"}"#).unwrap();
        assert!(old.perf_layer && Settings::default().perf_layer);
        let envs = |cmd: &Command| cmd.get_envs().filter(|(k, _)| *k == "MC_PERF_LAYER").map(|(_, v)| v.map(|v| v.to_owned())).collect::<Vec<_>>();
        let mut off = Command::new("x");
        apply_perf_layer(&mut off, false);
        assert_eq!(envs(&off), vec![Some(std::ffi::OsString::from("0"))]);
        // on: the variable is explicitly removed from the child, never set
        let mut on = Command::new("x");
        apply_perf_layer(&mut on, true);
        assert_eq!(envs(&on), vec![None]);
    }

    /// The Rust client gets the cap as `MC_BG_FPS`, also when it is off (0), so the launcher's own environment never
    /// leaks into an instance. Skipped when `mc-client.exe` is not built.
    #[test]
    fn the_rust_client_gets_the_background_cap() {
        let Ok(layout) = Layout::discover() else { return };
        if layout.rust_client().is_err() {
            return;
        }
        for (fps, want) in [(0, "0"), (15, "15"), (99, "60")] {
            let settings = Settings { background_fps: fps, ..Settings::default() };
            let cmd = layout.client_command(Build::Rust, &settings, None, None).expect("command");
            let env: Vec<_> = cmd.get_envs().filter(|(k, _)| *k == "MC_BG_FPS").map(|(_, v)| v.map(|v| v.to_owned())).collect();
            assert_eq!(env, vec![Some(std::ffi::OsString::from(want))]);
        }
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

    #[test]
    fn the_rust_client_gets_the_uncapped_switch() {
        let layout = scratch_layout("uncapped");
        for (on, want) in [(false, "0"), (true, "1")] {
            let settings = Settings { uncapped_fps: on, ..Settings::default() };
            let cmd = layout.client_command(Build::Rust, &settings, None, None).expect("command");
            assert_eq!(env_of(&cmd, "MC_UNCAPPED_FPS"), vec![Some(std::ffi::OsString::from(want))]);
        }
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

    /// Q21: the Ctrl sprint reaches the Rust client as the variable (always set) and the flag (only when on); off is vanilla.
    #[test]
    fn the_rust_client_gets_the_ctrl_sprint_switch() {
        let layout = scratch_layout("ctrl-sprint");
        for (on, want) in [(false, "0"), (true, "1")] {
            let settings = Settings { ctrl_sprint: on, ..Settings::default() };
            let cmd = layout.client_command(Build::Rust, &settings, None, None).expect("command");
            assert_eq!(env_of(&cmd, "MC_CTRL_SPRINT"), vec![Some(std::ffi::OsString::from(want))]);
            assert_eq!(args_of(&cmd).iter().any(|a| a == "--ctrl-sprint"), on, "the flag only when on");
        }
        let _ = std::fs::remove_dir_all(&layout.root);
    }

    /// EXT-STATS: the modern statistics screen reaches the Rust client as the variable (always set) and the flag (only when on); off is vanilla.
    #[test]
    fn the_rust_client_gets_the_modern_stats_screen_switch() {
        assert!(!Settings::default().modern_stats_screen);
        let layout = scratch_layout("modern-stats");
        for (on, want) in [(false, "0"), (true, "1")] {
            let settings = Settings { modern_stats_screen: on, ..Settings::default() };
            let cmd = layout.client_command(Build::Rust, &settings, None, None).expect("command");
            assert_eq!(env_of(&cmd, "MC_MODERN_STATS_SCREEN"), vec![Some(std::ffi::OsString::from(want))]);
            assert_eq!(args_of(&cmd).iter().any(|a| a == "--modern-stats-screen"), on, "the flag only when on");
        }
        let _ = std::fs::remove_dir_all(&layout.root);
    }

    /// K1: the skin is shared with the other Rust players unless the launcher's toggle is off (`--no-share-skin`); the Java builds know no such flag.
    #[test]
    fn the_skin_is_shared_by_default_and_the_toggle_reaches_the_rust_client() {
        let old: Settings = serde_json::from_str(r#"{"username":"Steve"}"#).unwrap();
        assert!(old.share_skin && Settings::default().share_skin, "a launcher.json from before the setting shares");
        let layout = scratch_layout("share-skin");
        for (on, flag) in [(true, false), (false, true)] {
            let settings = Settings { share_skin: on, ..Settings::default() };
            let cmd = layout.client_command(Build::Rust, &settings, None, None).expect("command");
            assert_eq!(args_of(&cmd).iter().any(|a| a == "--no-share-skin"), flag, "share_skin {on}");
            let java = layout.client_command(Build::Original, &settings, None, None).expect("java command");
            assert!(!args_of(&java).iter().any(|a| a == "--no-share-skin"));
        }
        let _ = std::fs::remove_dir_all(&layout.root);
        let s = Settings { share_skin: false, ..Settings::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string_pretty(&s).unwrap()).unwrap();
        assert!(!back.share_skin);
    }

    /// P7-1: instant dimension travel is on by default (also for a launcher.json from before the setting) and reaches the Rust client as the
    /// variable (always set) and the flag `--vanilla-dimension-screen` (only when off); the Java builds know no such flag.
    #[test]
    fn instant_dimension_travel_is_on_by_default_and_reaches_the_rust_client() {
        let old: Settings = serde_json::from_str(r#"{"username":"Steve"}"#).unwrap();
        assert!(old.instant_dimension_travel && Settings::default().instant_dimension_travel);
        let layout = scratch_layout("instant-travel");
        for (on, want) in [(true, "1"), (false, "0")] {
            let settings = Settings { instant_dimension_travel: on, ..Settings::default() };
            let cmd = layout.client_command(Build::Rust, &settings, None, None).expect("command");
            assert_eq!(env_of(&cmd, "MC_INSTANT_TRAVEL"), vec![Some(std::ffi::OsString::from(want))]);
            assert_eq!(args_of(&cmd).iter().any(|a| a == "--vanilla-dimension-screen"), !on, "the flag only when off");
            let java = layout.client_command(Build::Original, &settings, None, None).expect("java command");
            assert!(!args_of(&java).iter().any(|a| a == "--vanilla-dimension-screen"));
        }
        let _ = std::fs::remove_dir_all(&layout.root);
        let s = Settings { instant_dimension_travel: false, ..Settings::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string_pretty(&s).unwrap()).unwrap();
        assert!(!back.instant_dimension_travel);
    }

    #[test]
    fn the_ctrl_sprint_setting_round_trips() {
        let s = Settings { ctrl_sprint: true, ..Settings::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string_pretty(&s).unwrap()).unwrap();
        assert!(back.ctrl_sprint);
        // a launcher.json from before the setting loads with it off (vanilla's double tap only)
        let old: Settings = serde_json::from_str(r#"{"username":"Steve"}"#).unwrap();
        assert!(!old.ctrl_sprint);
        assert!(!Settings::default().ctrl_sprint);
    }

    #[test]
    fn the_factor_text_is_the_percentage_over_100() {
        assert_eq!(entity_distance_factor(100), "1");
        assert_eq!(entity_distance_factor(250), "2.5");
        assert_eq!(entity_distance_factor(125), "1.25");
        assert_eq!(entity_distance_factor(400), "4");
        // out of the slider's range: clamped (below 100 is vanilla)
        assert_eq!(entity_distance_factor(0), "1");
        assert_eq!(entity_distance_factor(1000), "4");
    }

    #[test]
    fn the_rust_client_gets_the_entity_distance_as_flag_and_variable() {
        let layout = scratch_layout("entity-distance");
        // the default is vanilla, and is passed explicitly (the launcher's own environment never leaks into an instance)
        let cmd = layout.client_command(Build::Rust, &Settings::default(), None, None).expect("command");
        let args = args_of(&cmd);
        let at = args.iter().position(|a| a == "--entity-distance").expect("flag");
        assert_eq!(args[at + 1], "1");
        assert_eq!(env_of(&cmd, "MC_ENTITY_DISTANCE"), vec![Some(std::ffi::OsString::from("1"))]);
        let settings = Settings { entity_distance_percent: 300, ..Settings::default() };
        let cmd = layout.client_command(Build::Rust, &settings, None, None).expect("command");
        let args = args_of(&cmd);
        let at = args.iter().position(|a| a == "--entity-distance").expect("flag");
        assert_eq!(args[at + 1], "3");
        assert_eq!(env_of(&cmd, "MC_ENTITY_DISTANCE"), vec![Some(std::ffi::OsString::from("3"))]);
        // the Java builds know no such flag
        let java = layout.client_command(Build::Original, &settings, None, None).expect("java command");
        assert!(!args_of(&java).iter().any(|a| a == "--entity-distance"));
        assert!(env_of(&java, "MC_ENTITY_DISTANCE").is_empty());
        let _ = std::fs::remove_dir_all(&layout.root);
    }

    #[test]
    fn the_flight_recorder_is_on_by_default_and_reaches_the_rust_client() {
        let old: Settings = serde_json::from_str(r#"{"username":"Steve"}"#).unwrap();
        assert!(old.flight_recorder && old.flight_seconds == 30 && old.flight_key == "R");
        let layout = scratch_layout("flight");
        let settings = Settings { flight_recorder: false, flight_seconds: 500, flight_key: "t".into(), ..Settings::default() };
        let cmd = layout.client_command(Build::Rust, &settings, None, None).expect("command");
        assert_eq!(env_of(&cmd, "MC_FLIGHT_RECORDER"), vec![Some(std::ffi::OsString::from("0"))]);
        // (clamped to 120 s; T is F3 + T, the reload of the resources: R instead)
        assert_eq!(env_of(&cmd, "MC_FLIGHT_SECONDS"), vec![Some(std::ffi::OsString::from("120"))]);
        assert_eq!(env_of(&cmd, "MC_FLIGHT_KEY"), vec![Some(std::ffi::OsString::from("R"))]);
        let on = layout.client_command(Build::Rust, &Settings { flight_key: "m".into(), ..Settings::default() }, None, None).expect("command");
        assert_eq!(env_of(&on, "MC_FLIGHT_RECORDER"), vec![Some(std::ffi::OsString::from("1"))]);
        assert_eq!(env_of(&on, "MC_FLIGHT_KEY"), vec![Some(std::ffi::OsString::from("M"))]);
        let java = layout.client_command(Build::Original, &Settings::default(), None, None).expect("java command");
        assert!(env_of(&java, "MC_FLIGHT_RECORDER").is_empty());
        let _ = std::fs::remove_dir_all(&layout.root);
    }

    #[test]
    fn the_occlusion_culling_is_on_by_default_and_reaches_the_rust_client() {
        // a launcher.json from before the setting loads with it on
        let old: Settings = serde_json::from_str(r#"{"username":"Steve"}"#).unwrap();
        assert!(old.occlusion_culling && Settings::default().occlusion_culling);
        let layout = scratch_layout("occlusion");
        for (on, flag, var) in [(true, "on", "1"), (false, "off", "0")] {
            let settings = Settings { occlusion_culling: on, ..Settings::default() };
            let cmd = layout.client_command(Build::Rust, &settings, None, None).expect("command");
            let args = args_of(&cmd);
            let at = args.iter().position(|a| a == "--occlusion-culling").expect("flag");
            assert_eq!(args[at + 1], flag);
            assert_eq!(env_of(&cmd, "MC_OCCLUSION_CULLING"), vec![Some(std::ffi::OsString::from(var))]);
        }
        // the Java builds know no such flag
        let java = layout.client_command(Build::Original, &Settings::default(), None, None).expect("java command");
        assert!(!args_of(&java).iter().any(|a| a == "--occlusion-culling"));
        assert!(env_of(&java, "MC_OCCLUSION_CULLING").is_empty());
        let _ = std::fs::remove_dir_all(&layout.root);
        // and it survives a save and a load
        let s = Settings { occlusion_culling: false, ..Settings::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string_pretty(&s).unwrap()).unwrap();
        assert!(!back.occlusion_culling);
    }

    #[test]
    fn the_skin_transparency_is_off_by_default_and_reaches_the_rust_client() {
        // a launcher.json from before the setting loads with it off
        let old: Settings = serde_json::from_str(r#"{"username":"Steve"}"#).unwrap();
        assert!(!old.skin_transparency && !Settings::default().skin_transparency);
        let layout = scratch_layout("skin-transparency");
        for (on, flag, var) in [(true, "on", "1"), (false, "off", "0")] {
            let settings = Settings { skin_transparency: on, ..Settings::default() };
            let cmd = layout.client_command(Build::Rust, &settings, None, None).expect("command");
            let args = args_of(&cmd);
            let at = args.iter().position(|a| a == "--skin-transparency").expect("flag");
            assert_eq!(args[at + 1], flag);
            assert_eq!(env_of(&cmd, "MC_SKIN_TRANSPARENCY"), vec![Some(std::ffi::OsString::from(var))]);
        }
        // the Java builds know no such flag
        let java = layout.client_command(Build::Original, &Settings::default(), None, None).expect("java command");
        assert!(!args_of(&java).iter().any(|a| a == "--skin-transparency"));
        assert!(env_of(&java, "MC_SKIN_TRANSPARENCY").is_empty());
        let _ = std::fs::remove_dir_all(&layout.root);
        // and it survives a save and a load
        let s = Settings { skin_transparency: true, ..Settings::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string_pretty(&s).unwrap()).unwrap();
        assert!(back.skin_transparency);
    }

    #[test]
    fn the_leaf_culling_is_off_by_default_and_reaches_the_rust_client() {
        // a launcher.json from before the setting loads with it off
        let old: Settings = serde_json::from_str(r#"{"username":"Steve"}"#).unwrap();
        assert!(old.cull_leaves == 0 && Settings::default().cull_leaves == 0);
        assert_eq!((cull_leaves_text(0), cull_leaves_text(1), cull_leaves_text(4), cull_leaves_text(9)), ("off".into(), "1".into(), "4".into(), "4".into()));
        let layout = scratch_layout("cull-leaves");
        for (depth, flag) in [(0, "off"), (1, "1"), (3, "3"), (4, "4")] {
            let settings = Settings { cull_leaves: depth, ..Settings::default() };
            let cmd = layout.client_command(Build::Rust, &settings, None, None).expect("command");
            let args = args_of(&cmd);
            let at = args.iter().position(|a| a == "--cull-leaves").expect("flag");
            assert_eq!(args[at + 1], flag);
            assert_eq!(env_of(&cmd, "MC_CULL_LEAVES"), vec![Some(std::ffi::OsString::from(flag))]);
        }
        // the Java builds know no such flag
        let java = layout.client_command(Build::Original, &Settings::default(), None, None).expect("java command");
        assert!(!args_of(&java).iter().any(|a| a == "--cull-leaves"));
        assert!(env_of(&java, "MC_CULL_LEAVES").is_empty());
        let _ = std::fs::remove_dir_all(&layout.root);
        // and it survives a save and a load
        let s = Settings { cull_leaves: 2, ..Settings::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string_pretty(&s).unwrap()).unwrap();
        assert_eq!(back.cull_leaves, 2);
    }

    #[test]
    fn the_render_scale_is_off_by_default_and_reaches_the_rust_client() {
        // a launcher.json from before the setting loads with it off and bilinear
        let old: Settings = serde_json::from_str(r#"{"username":"Steve"}"#).unwrap();
        assert!(old.render_scale == 100 && old.upscaler == "bilinear" && Settings::default().render_scale == 100);
        assert_eq!((render_scale_clamped(5), render_scale_clamped(50), render_scale_clamped(500)), (25, 50, 100));
        assert_eq!((upscaler_word("Nearest"), upscaler_word("bilinear"), upscaler_word("fsr")), ("nearest", "bilinear", "bilinear"));
        let layout = scratch_layout("render-scale");
        for (scale, upscaler) in [(100, "bilinear"), (75, "bilinear"), (50, "nearest"), (10, "nearest")] {
            let settings = Settings { render_scale: scale, upscaler: upscaler.into(), ..Settings::default() };
            let cmd = layout.client_command(Build::Rust, &settings, None, None).expect("command");
            let args = args_of(&cmd);
            let flag = render_scale_clamped(scale).to_string();
            let at = args.iter().position(|a| a == "--render-scale").expect("flag");
            assert_eq!(args[at + 1], flag);
            assert_eq!(env_of(&cmd, "MC_RENDER_SCALE"), vec![Some(std::ffi::OsString::from(flag))]);
            let at = args.iter().position(|a| a == "--upscaler").expect("flag");
            assert_eq!(args[at + 1], upscaler);
            assert_eq!(env_of(&cmd, "MC_UPSCALER"), vec![Some(std::ffi::OsString::from(upscaler))]);
        }
        // the Java builds know no such flag
        let java = layout.client_command(Build::Original, &Settings::default(), None, None).expect("java command");
        assert!(!args_of(&java).iter().any(|a| a == "--render-scale" || a == "--upscaler"));
        assert!(env_of(&java, "MC_RENDER_SCALE").is_empty() && env_of(&java, "MC_UPSCALER").is_empty());
        let _ = std::fs::remove_dir_all(&layout.root);
        // and it survives a save and a load
        let s = Settings { render_scale: 60, upscaler: "nearest".into(), ..Settings::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string_pretty(&s).unwrap()).unwrap();
        assert_eq!((back.render_scale, back.upscaler.as_str()), (60, "nearest"));
    }

    #[test]
    fn the_graphics_options_default_to_particle_culling_on_and_round_trip() {
        // a launcher.json from before the group loads with the defaults, and so does a group missing a key
        let old: Settings = serde_json::from_str(r#"{"username":"Steve"}"#).unwrap();
        assert_eq!(old.graphics, GraphicsSettings::default());
        assert!(old.graphics.particle_culling);
        let partial: Settings = serde_json::from_str(r#"{"graphics":{}}"#).unwrap();
        assert!(partial.graphics.particle_culling);
        // off survives a save and a load
        let s = Settings { graphics: GraphicsSettings { particle_culling: false, client_relight: true, ..GraphicsSettings::default() }, ..Settings::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string_pretty(&s).unwrap()).unwrap();
        assert!(!back.graphics.particle_culling && back.graphics.client_relight);
        assert_eq!(back.graphics, s.graphics);
        assert!(!old.graphics.client_relight, "off unless asked for");
    }

    #[test]
    fn the_particle_options_default_to_vanilla_and_round_trip() {
        let d = GraphicsSettings::default();
        assert!(d.particle_amounts.iter().all(|&p| p == 100) && d.potion_particles && d.far_block_particles);
        // a launcher.json from before the group has vanilla's amounts; a group missing a key keeps the rest
        let old: Settings = serde_json::from_str(r#"{"username":"Steve"}"#).unwrap();
        assert_eq!(old.graphics.particle_amounts, [100; 10]);
        let partial: Settings = serde_json::from_str(r#"{"graphics":{"potion_particles":false}}"#).unwrap();
        assert!(!partial.graphics.potion_particles && partial.graphics.far_block_particles);
        assert_eq!(partial.graphics.particle_amounts, [100; 10]);
        // the amounts, the switches and the file survive a save and a load
        let mut g = GraphicsSettings::default();
        g.particle_amounts[2] = 50;
        g.particle_amounts[0] = 0;
        g.far_block_particles = false;
        let s = Settings { graphics: g.clone(), ..Settings::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string_pretty(&s).unwrap()).unwrap();
        assert_eq!(back.graphics, g);
        let text = g.file_text();
        assert!(text.contains("particle_amount_block_break=0\n") && text.contains("particle_amount_smoke=50\n"), "{text}");
        // (the particle keys are followed by the Details keys)
        assert!(text.contains("particle_amount_other=100\npotion_particles=on\nfar_block_particles=off\nweather_opacity=100\nzoom_key=on\nzoom_amount=4\nzoom_easing=off\nzoom_easing_speed=5\nzoom_scroll=off\nzoom_hide=nothing\ndepth_fog=100\nconnected_textures=off\nsound_master=100\nsound_music=100\nsound_jukebox=100\nsound_weather=100\nsound_blocks=100\nsound_hostile=100\nsound_friendly=100\nsound_players=100\nsound_ambient=100\nfog_scale=1\n"), "{text}");
        assert_eq!(PARTICLE_AMOUNTS.len(), 10);
    }

    #[test]
    fn the_rod_fix_is_off_for_gl_on_for_vulkan_and_round_trips() {
        assert!(!rod_fix_default("gl") && rod_fix_default("vulkan"));
        assert!(!GraphicsSettings::default().rod_fix);
        // (a launcher.json from before the key has it off)
        let partial: Settings = serde_json::from_str(r#"{"graphics":{"particle_culling":false}}"#).unwrap();
        assert!(!partial.graphics.rod_fix && !partial.graphics.particle_culling);
        let s = Settings { graphics: GraphicsSettings { rod_fix: true, ..GraphicsSettings::default() }, ..Settings::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string_pretty(&s).unwrap()).unwrap();
        assert!(back.graphics.rod_fix);
        assert!(s.graphics.file_text().contains("rod_fix=on\n"));
        assert!(GraphicsSettings::default().file_text().contains("rod_fix=off\n"));
    }

    #[test]
    fn the_graphics_file_lists_every_key() {
        let text = GraphicsSettings::default().file_text();
        assert!(text.starts_with("# written by the launcher before each start; edit the options in the launcher\nrenderer=gl\nparticle_culling=on\nclient_relight=off\nrod_fix=off\n"), "{text}");
        assert!(text.ends_with("particle_amount_other=100\npotion_particles=on\nfar_block_particles=on\nweather_opacity=100\nzoom_key=on\nzoom_amount=4\nzoom_easing=off\nzoom_easing_speed=5\nzoom_scroll=off\nzoom_hide=nothing\ndepth_fog=100\nconnected_textures=off\nsound_master=100\nsound_music=100\nsound_jukebox=100\nsound_weather=100\nsound_blocks=100\nsound_hostile=100\nsound_friendly=100\nsound_players=100\nsound_ambient=100\nfog_scale=1\nsky=on\nstars=on\nsun_moon=on\nclouds=on\nanimated_textures=on\nname_tags=on\nbeacon_beam=on\nfps_overlay=off\nfog_mode=vanilla\nfog_start=0.8\nfog_curve=0.25:0,1:1\nmipmap_levels=0\nanisotropic=off\nlight_overlay=off\nlight_overlay_mode=cross\nlight_overlay_radius=16\nlight_overlay_red=0\nlight_overlay_source=block\nlight_overlay_hide_safe=off\n"), "{text}");
        assert!(GraphicsSettings { particle_culling: false, ..GraphicsSettings::default() }.file_text().contains("particle_culling=off\nclient_relight=off\nrod_fix=off\n"));
        assert!(GraphicsSettings { client_relight: true, ..GraphicsSettings::default() }.file_text().contains("client_relight=on\n"));
    }

    #[test]
    fn the_render_distance_is_written_limited_to_2_to_32_and_round_trips() {
        for (set, want) in [(12, "12"), (2, "2"), (32, "32"), (0, "2"), (1, "2"), (33, "32"), (500, "32")] {
            let text = GraphicsSettings { render_distance: set, ..GraphicsSettings::default() }.file_text();
            assert!(text.contains(&format!("\nrender_distance={want}\n")), "{set}: {text}");
        }
        let s = Settings { graphics: GraphicsSettings { render_distance: 24, ..GraphicsSettings::default() }, ..Settings::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string_pretty(&s).unwrap()).unwrap();
        assert_eq!(back.graphics.render_distance, 24);
        assert_eq!(GraphicsSettings::default().render_distance, 12, "modern Minecraft's default");
        // a launcher.json from before the key has the default
        let old: Settings = serde_json::from_str(r#"{"graphics":{"particle_culling":false}}"#).unwrap();
        assert_eq!(old.graphics.render_distance, RENDER_DISTANCE_DEFAULT);
    }

    #[test]
    fn the_fog_defaults_are_vanilla_and_round_trip_into_the_file() {
        let d = FogSettings::default();
        assert_eq!((d.mode.as_str(), d.start.as_str(), d.curve.as_str()), ("vanilla", "0.8", "0.25:0,1:1"));
        assert_eq!(d.entries(), vec![("fog_mode", "vanilla".to_string()), ("fog_start", "0.8".to_string()), ("fog_curve", "0.25:0,1:1".to_string())]);
        // a launcher.json from before the keys has the defaults; a partial one keeps what it says
        let old: Settings = serde_json::from_str(r#"{"graphics":{"particle_culling":false}}"#).unwrap();
        assert_eq!(old.graphics.fog, d);
        let part: Settings = serde_json::from_str(r#"{"graphics":{"fog":{"mode":"preset"}}}"#).unwrap();
        assert_eq!((part.graphics.fog.mode.as_str(), part.graphics.fog.start.as_str()), ("preset", "0.8"));
        // each choice is written as itself
        for (mode, _) in FOG_MODES {
            for (start, _) in FOG_STARTS {
                let g = GraphicsSettings { fog: FogSettings { mode: mode.into(), start: start.into(), curve: "0:0,0.5:0.5,1:1".into() }, ..GraphicsSettings::default() };
                let text = g.file_text();
                assert!(text.contains(&format!("fog_mode={mode}\nfog_start={start}\nfog_curve=0:0,0.5:0.5,1:1\n")), "{text}");
                let back: Settings = serde_json::from_str(&serde_json::to_string(&Settings { graphics: g.clone(), ..Settings::default() }).unwrap()).unwrap();
                assert_eq!(back.graphics.fog, g.fog);
            }
        }
        // an unknown choice or a broken curve is written as the default
        let odd = FogSettings { mode: "thick".into(), start: "0.5".into(), curve: "1:1,0:0".into() };
        assert_eq!(odd.entries(), d.entries());
    }

    #[test]
    fn the_mipmap_keys_are_off_by_default_and_round_trip_through_the_file() {
        let d = MipSettings::default();
        assert_eq!(d.entries(), vec![("mipmap_levels", "0".to_string()), ("anisotropic", "off".to_string())]);
        // a launcher.json from before the keys has them off; a partial one keeps what it says
        let old: Settings = serde_json::from_str(r#"{"graphics":{"particle_culling":false}}"#).unwrap();
        assert_eq!(old.graphics.mip, d);
        let part: Settings = serde_json::from_str(r#"{"graphics":{"mip":{"levels":"3"}}}"#).unwrap();
        assert_eq!((part.graphics.mip.levels.as_str(), part.graphics.mip.anisotropic.as_str()), ("3", "off"));
        for (levels, _) in MIPMAP_LEVELS {
            for (aniso, _) in ANISOTROPIC_CHOICES {
                let g = GraphicsSettings { mip: MipSettings { levels: levels.into(), anisotropic: aniso.into() }, ..GraphicsSettings::default() };
                let text = g.file_text();
                assert!(text.contains(&format!("mipmap_levels={levels}\nanisotropic={aniso}\nlight_overlay=")), "{text}");
                assert_eq!(GraphicsSettings::from_file_text(&text).mip, g.mip);
            }
        }
        // the file's other spellings (the client accepts `off` for the levels and `16x` for the anisotropy)
        let g = GraphicsSettings::from_file_text("mipmap_levels=off\nanisotropic=16x\n");
        assert_eq!((g.mip.levels.as_str(), g.mip.anisotropic.as_str()), ("0", "16"));
        // an unknown choice is written as the default
        let odd = MipSettings { levels: "9".into(), anisotropic: "3".into() };
        assert_eq!(odd.entries(), d.entries());
        assert_eq!(GraphicsSettings::from_file_text("mipmap_levels=9\nanisotropic=3\n").mip, d);
    }

    #[test]
    fn the_fog_curve_check_names_each_fault() {
        for ok in ["0:0,1:1", "0.25:0,1:1", " 0 : 0 , 1 : 1 ", "0:1,0.5:0,1:1", "0.1:0.2,0.3:0.4,0.5:0.6,0.7:0.8"] {
            assert_eq!(fog_curve_error(ok), None, "{ok}");
        }
        for (bad, why) in [
            ("", "x:y"),
            ("0:0", "at least 2"),
            ("0:0,1", "x:y"),
            ("0:0,b:1", "not a number"),
            ("0:0,2:1", "from 0 to 1"),
            ("0:0,1:-1", "from 0 to 1"),
            ("0.5:0,0.5:1", "after the previous"),
            ("0.7:0,0.2:1", "after the previous"),
        ] {
            let e = fog_curve_error(bad).unwrap_or_default();
            assert!(e.contains(why), "'{bad}': {e}");
        }
        let many = (0..=FOG_CURVE_MAX_POINTS).map(|i| format!("{}:0.5", i as f32 / 20.0)).collect::<Vec<_>>().join(",");
        assert!(fog_curve_error(&many).unwrap().contains("at most 16"));
        // the most is accepted
        let most = (0..FOG_CURVE_MAX_POINTS).map(|i| format!("{}:0.5", i as f32 / 20.0)).collect::<Vec<_>>().join(",");
        assert_eq!(fog_curve_error(&most), None);
    }

    #[test]
    fn gpu_culling_is_written_after_the_limiter_and_round_trips() {
        let default = GraphicsSettings::default().file_text();
        let word = if GPU_CULLING_DEFAULT { "on" } else { "off" };
        let sg = if SECTION_GRAPH_DEFAULT { "on" } else { "off" };
        assert!(default.contains(&format!("limiter_point=before_present\ngpu_culling={word}\nvk_gpu_translucent=on\nvk_opaque_front_to_back=on\nvk_solid_split=off\nsection_graph={sg}\nsection_graph_gl=off\nvk_watertight_seams=on\nvk_vertex_palette=on\nemu_thread=on\nentity_indirect=on\nvk_dry_entities_sink=on\nvk_native_model_walk=on\nvk_cached_clouds=on\nrender_distance=12\nvk_tier=auto\nterrain_path=native\nparticle_path=native\nentity_path=native\ngui_path=native\nsky_path=native\nitem_path=native\nparticle_amount_block_break=100\n")), "{default}");
        let off = GraphicsSettings { gpu_culling: false, ..GraphicsSettings::default() };
        assert!(off.file_text().contains("gpu_culling=off\n"));
        let s = Settings { graphics: off, ..Settings::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string_pretty(&s).unwrap()).unwrap();
        assert!(!back.graphics.gpu_culling);
        // a launcher.json from before the key has the default
        let old: Settings = serde_json::from_str(r#"{"graphics":{"particle_culling":false}}"#).unwrap();
        assert_eq!(old.graphics.gpu_culling, GPU_CULLING_DEFAULT);
    }

    #[test]
    fn the_renderer_choice_is_written_and_round_trips() {
        assert!(GraphicsSettings::default().file_text().starts_with("# written by the launcher before each start; edit the options in the launcher\nrenderer=gl\nparticle_culling=on\nclient_relight=off\nrod_fix=off\n"));
        assert!(GraphicsSettings { particle_culling: false, rod_fix: false, ..GraphicsSettings::default() }
            .file_text()
            .contains("particle_culling=off\nclient_relight=off\nrod_fix=off\n"));
        // the renderer choice is written; an unknown name is written as the default
        let vulkan = GraphicsSettings { renderer: "vulkan".into(), ..GraphicsSettings::default() };
        assert!(vulkan.file_text().contains("renderer=vulkan\n"), "{}", vulkan.file_text());
        let odd = GraphicsSettings { renderer: "metal".into(), ..GraphicsSettings::default() };
        assert!(odd.file_text().contains("renderer=gl\n") && !odd.file_text().contains("metal"));
        // a launcher.json from before the key has gl, and vulkan survives a save and a load
        let old: Settings = serde_json::from_str(r#"{"graphics":{"particle_culling":false}}"#).unwrap();
        assert_eq!(old.graphics.renderer, "gl");
        let s = Settings { graphics: vulkan.clone(), ..Settings::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string_pretty(&s).unwrap()).unwrap();
        assert_eq!(back.graphics.renderer, "vulkan");
    }

    #[test]
    fn vk_tier_is_written_after_gpu_culling_and_round_trips() {
        for (tier, word) in [(VkTier::Auto, "auto"), (VkTier::Baseline, "baseline"), (VkTier::Modern, "modern")] {
            let g = GraphicsSettings { vk_tier: tier, ..GraphicsSettings::default() };
            assert!(g.file_text().contains(&format!("vk_tier={word}\n")), "{word}");
            let s = Settings { graphics: g, ..Settings::default() };
            let back: Settings = serde_json::from_str(&serde_json::to_string_pretty(&s).unwrap()).unwrap();
            assert_eq!(back.graphics.vk_tier, tier);
        }
        // a launcher.json from before the key has auto
        let old: Settings = serde_json::from_str(r#"{"graphics":{"particle_culling":false}}"#).unwrap();
        assert_eq!(old.graphics.vk_tier, VkTier::Auto);
    }

    #[test]
    fn the_fps_slider_writes_a_number_unlimited_or_nothing() {
        // none: the key is absent (the game's Performance option decides)
        assert!(!GraphicsSettings::default().file_text().contains("fps_limit"));
        for (limit, want) in [(60, "fps_limit=60\n"), (260, "fps_limit=260\n"), (0, "fps_limit=unlimited\n"), (10, "fps_limit=10\n"), (144, "fps_limit=140\n"), (145, "fps_limit=150\n"), (5, "fps_limit=10\n"), (999, "fps_limit=260\n")] {
            let g = GraphicsSettings { fps_limit: Some(limit), ..GraphicsSettings::default() };
            let text = g.file_text();
            assert!(text.contains(want), "{limit}: {text}");
            // (after rod_fix, before the limiter choice: the order of GRAPHICS_KEYS)
            assert!(text.find("rod_fix").unwrap() < text.find("fps_limit").unwrap() && text.find("fps_limit").unwrap() < text.find("frame_limiter").unwrap());
        }
        let keys: Vec<&str> = GraphicsSettings { fps_limit: Some(60), ..GraphicsSettings::default() }.entries().iter().map(|(k, _)| *k).collect();
        // the base keys first, then the particle keys (VK-P)
        assert_eq!(&keys[..GRAPHICS_KEYS.len()], &GRAPHICS_KEYS[..]);
        assert_eq!(keys.len(), GRAPHICS_KEYS.len() + PARTICLE_AMOUNTS.len() + 5 + ZOOM_KEYS.len() + 1 + SOUND_LEVELS.len() + DetailSettings::default().entries().len() + FogSettings::default().entries().len() + MipSettings::default().entries().len() + LightOverlaySettings::default().entries().len());
    }

    #[test]
    fn the_limiter_choices_round_trip_and_default_to_smooth_before_present() {
        let old: Settings = serde_json::from_str(r#"{"graphics":{"rod_fix":true}}"#).unwrap();
        assert_eq!((old.graphics.fps_limit, old.graphics.frame_limiter, old.graphics.limiter_point), (None, FrameLimiter::Smooth, LimiterPoint::BeforePresent));
        let s = Settings {
            graphics: GraphicsSettings { fps_limit: Some(144), frame_limiter: FrameLimiter::Vanilla, limiter_point: LimiterPoint::AfterPresent, ..GraphicsSettings::default() },
            ..Settings::default()
        };
        let text = serde_json::to_string_pretty(&s).unwrap();
        assert!(text.contains("\"after_present\"") && text.contains("\"vanilla\""), "{text}");
        let back: Settings = serde_json::from_str(&text).unwrap();
        assert_eq!(back.graphics, s.graphics);
        let file = back.graphics.file_text();
        assert!(file.contains("frame_limiter=vanilla\nlimiter_point=after_present\n"), "{file}");
        for (point, want) in [(LimiterPoint::BeforeInput, "limiter_point=before_input\n"), (LimiterPoint::BeforePresent, "limiter_point=before_present\n")] {
            assert!(GraphicsSettings { limiter_point: point, ..GraphicsSettings::default() }.file_text().contains(want), "{want}");
        }
    }

    /// VK-D: the Details toggles default to vanilla (and the fps counter off), survive a save and a load, load from an older launcher.json, and
    /// reach the client's file as `key=value`.
    #[test]
    fn the_details_default_to_vanilla_and_round_trip_into_the_file() {
        let d = DetailSettings::default();
        assert_eq!((d.fog_scale_percent, d.sky, d.stars, d.sun_moon, d.clouds, d.animated_textures, d.name_tags, d.beacon_beam, d.fps_overlay), (100, true, true, true, true, true, true, true, false));
        // a launcher.json from before the Details (or with a half-written group) loads with the defaults
        let old: Settings = serde_json::from_str(r#"{"graphics":{"rod_fix":true}}"#).unwrap();
        assert_eq!(old.graphics.details, d);
        let part: Settings = serde_json::from_str(r#"{"graphics":{"details":{"clouds":false}}}"#).unwrap();
        assert!(!part.graphics.details.clouds && part.graphics.details.sky && part.graphics.details.fog_scale_percent == 100);
        // every field survives a save and a load, and lands on its own line of the file
        let all_changed = DetailSettings { fog_scale_percent: 85, sky: false, stars: false, sun_moon: false, clouds: false, animated_textures: false, name_tags: false, beacon_beam: false, fps_overlay: true };
        let s = Settings { graphics: GraphicsSettings { details: all_changed.clone(), ..GraphicsSettings::default() }, ..Settings::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string_pretty(&s).unwrap()).unwrap();
        assert_eq!(back.graphics.details, all_changed);
        let text = s.graphics.file_text();
        for want in ["fog_scale=0.85", "sky=off", "stars=off", "sun_moon=off", "clouds=off", "animated_textures=off", "name_tags=off", "beacon_beam=off", "fps_overlay=on"] {
            assert!(text.lines().any(|l| l == want), "{want} in {text}");
        }
        // one key alone
        for i in 1..9 {
            let mut one = DetailSettings::default();
            match i {
                1 => one.sky = false,
                2 => one.stars = false,
                3 => one.sun_moon = false,
                4 => one.clouds = false,
                5 => one.animated_textures = false,
                6 => one.name_tags = false,
                7 => one.beacon_beam = false,
                _ => one.fps_overlay = true,
            }
            let diff: Vec<_> = one.entries().into_iter().zip(d.entries()).filter(|(a, b)| a != b).map(|(a, _)| a.0).collect();
            let want = ["sky", "stars", "sun_moon", "clouds", "animated_textures", "name_tags", "beacon_beam", "fps_overlay"][i - 1];
            assert_eq!(diff, vec![want], "{i}");
        }
    }

    #[test]
    fn the_fog_scale_text_is_the_factor_to_two_places_clamped() {
        for (p, want) in [(100, "1"), (85, "0.85"), (50, "0.5"), (25, "0.25"), (250, "2.5"), (400, "4"), (105, "1.05"), (0, "0.25"), (1000, "4")] {
            assert_eq!(fog_scale_text(p), want, "{p}");
        }
    }

    #[test]
    fn the_rust_client_gets_the_graphics_file_and_the_java_builds_do_not() {
        let layout = scratch_layout("graphics");
        for (on, want, relight) in [(true, "particle_culling=on", "client_relight=on"), (false, "particle_culling=off", "client_relight=off")] {
            let settings = Settings { graphics: GraphicsSettings { particle_culling: on, client_relight: on, ..GraphicsSettings::default() }, ..Settings::default() };
            let cmd = layout.client_command(Build::Rust, &settings, None, None).expect("command");
            let args = args_of(&cmd);
            let at = args.iter().position(|a| a == "--graphics").expect("flag");
            let path = std::path::PathBuf::from(&args[at + 1]);
            assert_eq!(path.file_name().unwrap(), GRAPHICS_FILE);
            assert!(path.starts_with(layout.game_dir(Build::Rust, Side::Client)));
            let text = std::fs::read_to_string(&path).expect("the file is written");
            assert!(text.lines().any(|l| l == want) && text.lines().any(|l| l == relight) && text.lines().any(|l| l == "renderer=gl"), "{text}");
            // the launcher's own environment must not override a key of the file
            assert_eq!(env_of(&cmd, "MC_GFX_PARTICLE_CULLING"), vec![None]);
            assert_eq!(env_of(&cmd, "MC_GFX_CLIENT_RELIGHT"), vec![None]);
            assert_eq!(env_of(&cmd, "MC_GFX_RENDERER"), vec![None]);
            assert_eq!(env_of(&cmd, "MC_GFX_ROD_FIX"), vec![None]);
            for key in ["MC_GFX_FPS_LIMIT", "MC_GFX_FRAME_LIMITER", "MC_GFX_LIMITER_POINT"] {
                assert_eq!(env_of(&cmd, key), vec![None], "{key}");
            }
            assert_eq!(env_of(&cmd, "MC_GFX_PARTICLE_AMOUNT_SMOKE"), vec![None]);
            assert_eq!(env_of(&cmd, "MC_GFX_FAR_BLOCK_PARTICLES"), vec![None]);
            assert_eq!(env_of(&cmd, "MC_GRAPHICS"), vec![None]);
        }
        let java = layout.client_command(Build::Original, &Settings::default(), None, None).expect("java command");
        assert!(!args_of(&java).iter().any(|a| a == "--graphics"));
        assert!(!layout.game_dir(Build::Original, Side::Client).join(GRAPHICS_FILE).exists());
        let _ = std::fs::remove_dir_all(&layout.root);
    }

    #[test]
    fn stats_per_world_is_on_by_default_and_the_rust_client_gets_the_profile_folder() {
        // a launcher.json from before the setting loads with it on
        let old: Settings = serde_json::from_str(r#"{"username":"Steve"}"#).unwrap();
        assert!(old.stats_per_world && Settings::default().stats_per_world);
        let layout = scratch_layout("statsperworld");
        for (on, flag, var) in [(true, "on", "1"), (false, "off", "0")] {
            let settings = Settings { stats_per_world: on, username: "Steve".into(), ..Settings::default() };
            let cmd = layout.client_command(Build::Rust, &settings, None, None).expect("command");
            let args = args_of(&cmd);
            let at = args.iter().position(|a| a == "--stats-per-world").expect("flag");
            assert_eq!(args[at + 1], flag);
            assert_eq!(env_of(&cmd, "MC_STATS_PER_WORLD"), vec![Some(std::ffi::OsString::from(var))]);
            let dir = args.iter().position(|a| a == "--stats-dir").expect("the profile's folder");
            let want = layout.root.join("run").join("profiles").join("Steve").join("stats");
            assert_eq!(std::path::PathBuf::from(&args[dir + 1]), want);
        }
        // the Java builds know no such flag
        let java = layout.client_command(Build::Original, &Settings::default(), None, None).expect("java command");
        assert!(!args_of(&java).iter().any(|a| a == "--stats-per-world" || a == "--stats-dir"));
        let _ = std::fs::remove_dir_all(&layout.root);
        let s = Settings { stats_per_world: false, ..Settings::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string_pretty(&s).unwrap()).unwrap();
        assert!(!back.stats_per_world);
    }

    #[test]
    fn the_chunk_fill_order_is_vanilla_like_by_default_and_reaches_the_rust_client() {
        // a launcher.json from before the setting loads as vanilla-like
        let old: Settings = serde_json::from_str(r#"{"username":"Steve"}"#).unwrap();
        assert!(!old.fast_chunk_fill && !Settings::default().fast_chunk_fill);
        let layout = scratch_layout("fillorder");
        for (fast, var) in [(false, "vanilla"), (true, "fast")] {
            let settings = Settings { fast_chunk_fill: fast, ..Settings::default() };
            let cmd = layout.client_command(Build::Rust, &settings, None, None).expect("command");
            assert_eq!(env_of(&cmd, "MC_FILL_ORDER"), vec![Some(std::ffi::OsString::from(var))]);
        }
        // the Java builds know nothing of it
        let java = layout.client_command(Build::Original, &Settings::default(), None, None).expect("java command");
        assert!(env_of(&java, "MC_FILL_ORDER").is_empty());
        let _ = std::fs::remove_dir_all(&layout.root);
        // and it survives a save and a load
        let s = Settings { fast_chunk_fill: true, ..Settings::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string_pretty(&s).unwrap()).unwrap();
        assert!(back.fast_chunk_fill);
    }

    #[test]
    fn the_integrated_servers_distances_default_to_vanilla_and_reach_the_rust_client() {
        // a launcher.json from before the settings loads as vanilla
        let old: Settings = serde_json::from_str(r#"{"username":"Steve"}"#).unwrap();
        assert_eq!((old.simulation_distance, old.server_view_distance), (7, 10));
        let layout = scratch_layout("sim-distance");
        let cmd = layout.client_command(Build::Rust, &Settings::default(), None, None).expect("command");
        assert_eq!(env_of(&cmd, "MC_SIMULATION_DISTANCE"), vec![Some(std::ffi::OsString::from("7"))]);
        assert_eq!(env_of(&cmd, "MC_INTEGRATED_VIEW"), vec![Some(std::ffi::OsString::from("10"))]);
        let settings = Settings { simulation_distance: 3, server_view_distance: 14, ..Settings::default() };
        let cmd = layout.client_command(Build::Rust, &settings, None, None).expect("command");
        assert_eq!(env_of(&cmd, "MC_SIMULATION_DISTANCE"), vec![Some(std::ffi::OsString::from("3"))]);
        assert_eq!(env_of(&cmd, "MC_INTEGRATED_VIEW"), vec![Some(std::ffi::OsString::from("14"))]);
        // out of range values are clamped (a hand-edited launcher.json)
        let settings = Settings { simulation_distance: 0, server_view_distance: 99, ..Settings::default() };
        let cmd = layout.client_command(Build::Rust, &settings, None, None).expect("command");
        assert_eq!(env_of(&cmd, "MC_SIMULATION_DISTANCE"), vec![Some(std::ffi::OsString::from("1"))]);
        assert_eq!(env_of(&cmd, "MC_INTEGRATED_VIEW"), vec![Some(std::ffi::OsString::from("15"))]);
        // the Java builds know neither
        let java = layout.client_command(Build::Original, &settings, None, None).expect("java command");
        assert!(env_of(&java, "MC_SIMULATION_DISTANCE").is_empty() && env_of(&java, "MC_INTEGRATED_VIEW").is_empty());
        let _ = std::fs::remove_dir_all(&layout.root);
        // and they survive a save and a load
        let s = Settings { simulation_distance: 12, server_view_distance: 5, ..Settings::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string_pretty(&s).unwrap()).unwrap();
        assert_eq!((back.simulation_distance, back.server_view_distance), (12, 5));
    }

    #[test]
    fn the_entity_distance_setting_round_trips() {
        let s = Settings { entity_distance_percent: 275, ..Settings::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string_pretty(&s).unwrap()).unwrap();
        assert_eq!(back.entity_distance_percent, 275);
        // a launcher.json from before the setting loads as vanilla
        let old: Settings = serde_json::from_str(r#"{"username":"Steve"}"#).unwrap();
        assert_eq!(old.entity_distance_percent, 100);
    }

    #[test]
    fn the_ram_and_uncapped_settings_round_trip() {
        let s = Settings { memory_mb: 3072, uncapped_fps: true, ..Settings::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string_pretty(&s).unwrap()).unwrap();
        assert_eq!((back.memory_mb, back.uncapped_fps), (3072, true));
        // a launcher.json from before these settings loads with the defaults (1024 MB, off)
        let old: Settings = serde_json::from_str(r#"{"username":"Steve"}"#).unwrap();
        assert_eq!((old.memory_mb, old.uncapped_fps), (1024, false));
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

#[cfg(test)]
#[path = "game_graphics_tests.rs"]
mod graphics_readback_tests;
