//! The per-world `worldgen/` folder (world gen project, WG-A4):
//!
//! ```text
//! <world>/worldgen/
//!   engine.txt                  generator engine version that wrote the folder
//!   versions/0000-<hash>.json   every config version ever used: immutable, canonical JSON, named by number + hash
//!   active.txt                  the version new chunks use ("0001-<hash>")
//!   biome_ids.json              the biome id registry
//!   history.log                 one line per version made / activated
//!   frontier/v0001.bin          the chunks that existed when that version was activated (WG-C1, see [`crate::frontier`])
//!   blend/r.X.Z.bin             cached blend summaries of old chunks (written by mc-core, WG-C1)
//! ```
//!
//! A world without the folder generates vanilla (its chunks carry no stamp). Chunks carry a [`GenStamp`]: the config hash and
//! the engine version that made them.

use std::fmt;
use std::path::{Path, PathBuf};

use crate::biome_registry::BiomeRegistry;
use crate::document::{ConfigError, WorldgenConfig};
use crate::frontier::Frontier;
use crate::validate::Context;

/// The generator engine version this code is. A chunk made by engine N must keep coming out of engine N's code (the frozen-output
/// goldens of WG-A5 pin it); a change of output bumps this number and the old code stays runnable.
pub const ENGINE_VERSION: u32 = 1;

/// The folder inside a world.
pub const FOLDER: &str = "worldgen";

/// What made a chunk: the config hash (16 hex digits, [`WorldgenConfig::content_hash`]) and the engine version. A chunk without a
/// stamp is a vanilla-config, engine-1 chunk (every chunk of a world that predates the folder).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GenStamp {
    pub config: String,
    pub engine: u32,
}

impl GenStamp {
    pub fn new(config: impl Into<String>) -> Self {
        Self { config: config.into(), engine: ENGINE_VERSION }
    }
}

/// Why the folder could not be read or written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreError(pub String);

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StoreError {}

impl From<ConfigError> for StoreError {
    fn from(e: ConfigError) -> Self {
        StoreError(e.to_string())
    }
}

type Result<T> = std::result::Result<T, StoreError>;

fn io<T>(what: &Path, r: std::io::Result<T>) -> Result<T> {
    r.map_err(|e| StoreError(format!("{}: {e}", what.display())))
}

/// One stored version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionInfo {
    pub number: u32,
    pub hash: String,
}

impl VersionInfo {
    pub fn file_name(&self) -> String {
        format!("{:04}-{}.json", self.number, self.hash)
    }
}

/// `0003-1a2b3c4d5e6f7a8b` or `0003-1a2b3c4d5e6f7a8b.json`.
fn parse_stem(s: &str) -> Option<VersionInfo> {
    let s = s.trim().trim_end_matches(".json");
    let (n, h) = s.split_once('-')?;
    if n.len() != 4 || h.len() != 16 || !n.bytes().all(|b| b.is_ascii_digit()) || !h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return None;
    }
    Some(VersionInfo { number: n.parse().ok()?, hash: h.to_string() })
}

/// An open `worldgen/` folder.
#[derive(Debug)]
pub struct WorldGenStore {
    root: PathBuf,
    versions: Vec<VersionInfo>,
    active: u32,
    registry: BiomeRegistry,
}

/// Write through a temporary file so a crash never leaves half a file (the files here are small).
fn write_atomic(path: &Path, text: &str) -> Result<()> {
    write_atomic_bytes(path, text.as_bytes())
}

fn write_atomic_bytes(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    let written = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        std::io::Write::write_all(&mut f, bytes)?;
        f.sync_all()
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return io(&tmp, Err(e));
    }
    io(path, std::fs::rename(&tmp, path))
}

/// Warns once per version about what today's validator would say of a stored version (the world keeps opening: see `WorldgenConfig::load_stored`).
fn warn_stored(path: &Path, issues: &[crate::validate::Issue]) {
    static WARNED: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<PathBuf>>> = std::sync::OnceLock::new();
    if issues.is_empty() {
        return;
    }
    let first = WARNED.get_or_init(Default::default).lock().map_or(true, |mut s| s.insert(path.to_path_buf()));
    if first {
        eprintln!("[worldgen] {}: this build's validator now objects ({} issue(s), first: {} {}); the stored version is used as it is", path.display(), issues.len(), issues[0].path, issues[0].message);
    }
}

fn warn_hash_mismatch(path: &Path, computed: &str, named: &str) {
    static WARNED: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<PathBuf>>> = std::sync::OnceLock::new();
    let first = WARNED.get_or_init(Default::default).lock().map_or(true, |mut s| s.insert(path.to_path_buf()));
    if first {
        eprintln!("[worldgen] {}: the file's content hashes to {computed}, not the {named} in its name (a newer build's config format, or an edited file); the stored version is used as it is", path.display());
    }
}

impl WorldGenStore {
    /// `<world>/worldgen`.
    pub fn folder(world_dir: &Path) -> PathBuf {
        world_dir.join(FOLDER)
    }

    pub fn exists(world_dir: &Path) -> bool {
        Self::folder(world_dir).is_dir()
    }

    /// Make the folder of a new world: `first` becomes version 0 and the active one. Refuses an invalid config and a folder that
    /// already exists.
    pub fn create(world_dir: &Path, first: &WorldgenConfig) -> Result<Self> {
        Self::create_impl(world_dir, first, true)
    }

    /// The folder of a world that ALREADY has chunks (WG-UPG, the upgrade of an old world): like [`create`](Self::create), but version 0 takes
    /// no frontier. Every existing chunk is vanilla-config terrain and version 0 is the vanilla config, so nothing is foreign yet and new
    /// chunks continue the old terrain exactly; the first activation of another version snapshots the frontier (the existing chunks).
    pub fn create_for_existing_world(world_dir: &Path, first: &WorldgenConfig) -> Result<Self> {
        Self::create_impl(world_dir, first, false)
    }

    fn create_impl(world_dir: &Path, first: &WorldgenConfig, frontier: bool) -> Result<Self> {
        let root = Self::folder(world_dir);
        if root.exists() {
            return Err(StoreError(format!("{}: already exists", root.display())));
        }
        let issues = first.validate();
        if !issues.is_empty() {
            return Err(ConfigError::Invalid(issues).into());
        }
        io(&root, std::fs::create_dir_all(root.join("versions")))?;
        write_atomic(&root.join("engine.txt"), &format!("{ENGINE_VERSION}\n"))?;
        let mut store = Self { root, versions: Vec::new(), active: 0, registry: BiomeRegistry::vanilla() };
        write_atomic(&store.root.join("biome_ids.json"), &store.registry.to_json())?;
        let number = store.add_version(first)?;
        store.activate_impl(number, frontier)?;
        Ok(store)
    }

    /// Open the folder of a world: `Ok(None)` when it has none (vanilla). An unreadable or inconsistent folder is an error (the
    /// caller refuses to open the world: generating other terrain than the world's would be worse).
    pub fn open(world_dir: &Path) -> Result<Option<Self>> {
        Self::open_impl(world_dir, true)
    }

    /// What is wrong with the stamps of a world's folder (see `open`), `None` when they are fine or the folder is not usable otherwise (the
    /// other problems are `open`'s). For a tool that opens a world gently (the Studio) and still has to say so.
    pub fn stamp_problem(world_dir: &Path) -> Option<String> {
        let store = Self::open_impl(world_dir, false).ok()??;
        store.check_stamps().err().map(|e| e.0)
    }

    fn open_impl(world_dir: &Path, stamps: bool) -> Result<Option<Self>> {
        let root = Self::folder(world_dir);
        if !root.is_dir() {
            return Ok(None);
        }
        let engine_text = std::fs::read_to_string(root.join("engine.txt")).unwrap_or_default();
        let engine: u32 = engine_text.trim().parse().map_err(|_| StoreError(format!("{}: engine.txt is missing or not a number", root.display())))?;
        if engine > ENGINE_VERSION {
            return Err(StoreError(format!(
                "{}: this world's generator is engine version {engine}, newer than this game's ({ENGINE_VERSION})",
                root.display()
            )));
        }
        let registry_path = root.join("biome_ids.json");
        let registry = BiomeRegistry::from_json(&io(&registry_path, std::fs::read_to_string(&registry_path))?).map_err(StoreError)?;
        let versions_dir = root.join("versions");
        let mut versions = Vec::new();
        for entry in io(&versions_dir, std::fs::read_dir(&versions_dir))? {
            let name = io(&versions_dir, entry)?.file_name().to_string_lossy().into_owned();
            if let Some(v) = name.ends_with(".json").then(|| parse_stem(&name)).flatten() {
                versions.push(v);
            }
        }
        versions.sort_by_key(|v| v.number);
        if let Some(w) = versions.windows(2).find(|w| w[0].number == w[1].number) {
            return Err(StoreError(format!("{}: version {} exists twice", versions_dir.display(), w[0].number)));
        }
        let active_path = root.join("active.txt");
        let active_text = io(&active_path, std::fs::read_to_string(&active_path))?;
        let active = parse_stem(&active_text).ok_or_else(|| StoreError(format!("{}: \"{}\" is not a version name", active_path.display(), active_text.trim())))?;
        if !versions.contains(&active) {
            return Err(StoreError(format!("{}: the active version {} has no file", active_path.display(), active.file_name())));
        }
        let store = Self { root, versions, active: active.number, registry };
        // the stamps the versions refer to (content addressed, so every version keeps its own)
        crate::stamps::load_dir(&store.root.join("stamps"));
        // the active file must hold what its name says (a hand-edited version would change every new chunk silently)
        store.active_config()?;
        // and every stamp a version names must be in the world's folder: a missing one would make new chunks come out without the sculpted
        // features (a seam against the old terrain) and the hash check would still pass
        if stamps {
            store.check_stamps()?;
        }
        Ok(Some(store))
    }

    /// Every stamp a readable version refers to is a good file in `worldgen/stamps/` (the folder, not the process-wide library another pack read
    /// may have filled: the world must generate the same in every process).
    fn check_stamps(&self) -> Result<()> {
        let dir = self.root.join("stamps");
        for v in &self.versions {
            let Ok(cfg) = self.load_version(v) else { continue }; // (a damaged old version is reported where it is read)
            for r in crate::stamps::referenced(&cfg.gen) {
                let path = dir.join(format!("{}.stamp", r.sha));
                let problem = match std::fs::read(&path) {
                    Err(_) => Some("is missing"),
                    Ok(bytes) if crate::canonical::sha256_hex(&bytes) != r.sha => Some("does not hold the stamp its name says (damaged or edited)"),
                    Ok(bytes) if crate::stamps::Stamp::decode(&bytes).is_err() => Some("is damaged"),
                    Ok(_) => None,
                };
                if let Some(p) = problem {
                    return Err(StoreError(format!(
                        "{}: version {} uses the stamp \"{}\" ({}), whose file {p}; the world is not opened because its new chunks would come out different (restore the file in worldgen/stamps)",
                        self.root.display(),
                        v.number,
                        r.name,
                        path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())
                    )));
                }
            }
        }
        Ok(())
    }

    pub fn versions(&self) -> &[VersionInfo] {
        &self.versions
    }

    pub fn active_number(&self) -> u32 {
        self.active
    }

    pub fn active_version(&self) -> &VersionInfo {
        self.versions.iter().find(|v| v.number == self.active).expect("the active version is in the list")
    }

    /// The stamp new chunks get.
    pub fn active_stamp(&self) -> GenStamp {
        GenStamp::new(self.active_version().hash.clone())
    }

    pub fn registry(&self) -> &BiomeRegistry {
        &self.registry
    }

    /// Register a custom biome name and save the registry (the id is stable from now on).
    pub fn register_biome(&mut self, name: &str) -> Result<u8> {
        let before = self.registry.clone();
        let id = self.registry.register(name).map_err(StoreError)?;
        if self.registry != before {
            let path = self.root.join("biome_ids.json");
            if let Err(e) = write_atomic(&path, &self.registry.to_json()) {
                self.registry = before;
                return Err(e);
            }
        }
        Ok(id)
    }

    /// Record the band biomes of a config in the registry (WG-E1; saved when it changed).
    fn register_band_biomes(&mut self, gen: &crate::types::GenConfig) -> Result<()> {
        if gen.band_biomes.is_empty() {
            return Ok(());
        }
        let before = self.registry.clone();
        for b in &gen.band_biomes {
            self.registry.ensure(&b.name, b.id as u8).map_err(StoreError)?;
        }
        if self.registry != before {
            let path = self.root.join("biome_ids.json");
            if let Err(e) = write_atomic(&path, &self.registry.to_json()) {
                self.registry = before;
                return Err(e);
            }
        }
        Ok(())
    }

    fn context(&self) -> Context {
        Context { custom_biomes: self.registry.custom_ids() }
    }

    /// The config a stored version file holds, and whether it hashes to the name it carries.
    fn read_version(&self, v: &VersionInfo) -> Result<(WorldgenConfig, bool)> {
        let path = self.root.join("versions").join(v.file_name());
        let text = io(&path, std::fs::read_to_string(&path))?;
        let (cfg, issues) = WorldgenConfig::load_stored(&text, &self.context()).map_err(|e| StoreError(format!("{}: {e}", path.display())))?;
        warn_stored(&path, &issues);
        let ok = cfg.matches_stored_hash(&v.hash);
        Ok((cfg, ok))
    }

    /// A version is identified by the hash in its NAME (the chunk stamps say the same), not by what this build computes from the file: a build
    /// that adds a key to the config (completed from the base on load) must not make older worlds refuse to open. A file that does not hash to its
    /// name (drift of the canonical form, or a hand edit) is used as it is, with one note in the log.
    fn load_version(&self, v: &VersionInfo) -> Result<WorldgenConfig> {
        let (cfg, ok) = self.read_version(v)?;
        if !ok {
            warn_hash_mismatch(&self.root.join("versions").join(v.file_name()), &cfg.content_hash(), &v.hash);
        }
        Ok(cfg)
    }

    pub fn active_config(&self) -> Result<WorldgenConfig> {
        self.load_version(self.active_version())
    }

    /// The config a chunk's stamp names, if this world has it.
    pub fn config_for_hash(&self, hash: &str) -> Option<Result<WorldgenConfig>> {
        self.versions.iter().find(|v| v.hash == hash).map(|v| self.load_version(v))
    }

    /// A detached reader of this folder's stored versions (for the generator threads of chunk blending: they need the config an old
    /// chunk's stamp names, long after this store is gone from their reach).
    pub fn config_loader(&self) -> ConfigLoader {
        ConfigLoader { root: self.root.clone(), versions: self.versions.clone(), context: self.context() }
    }

    /// Store `cfg` as a version (the number of the identical one when it exists already; versions are immutable and never
    /// duplicated). Does not activate it.
    pub fn add_version(&mut self, cfg: &WorldgenConfig) -> Result<u32> {
        let issues = cfg.validate_with(&self.context());
        if !issues.is_empty() {
            return Err(ConfigError::Invalid(issues).into());
        }
        // the band biomes (WG-E1) take their ids in this world's registry for good: a config that clashes with an id the world gave another
        // name is refused before anything is written
        self.register_band_biomes(&cfg.gen)?;
        self.keep_stamps(&cfg.gen)?;
        let hash = cfg.content_hash();
        // (the identical version, by identity: a version named in an older hash form (`deep.ruins: false` in the input) is the same config)
        if let Some(v) = self.versions.iter().find(|v| v.hash == hash || cfg.matches_stored_hash(&v.hash)).cloned() {
            // a file a crash or a full disk left damaged is written again (atomically) before its number is handed out: the version is
            // immutable, so the config in hand is exactly what the file should hold
            if !self.read_version(&v).is_ok_and(|(_, ok)| ok) {
                write_atomic(&self.root.join("versions").join(v.file_name()), &cfg.version_file_json())?;
                self.log("repaired", &v, &cfg.name);
            }
            return Ok(v.number);
        }
        let number = self.versions.last().map_or(0, |v| v.number + 1);
        if number > 9999 {
            return Err(StoreError("the world has 10000 config versions".into()));
        }
        let info = VersionInfo { number, hash };
        let path = self.root.join("versions").join(info.file_name());
        // (a file with this number is never overwritten: the list says it does not exist; a leftover that was not listed is a refused write)
        if path.exists() {
            return Err(StoreError(format!("{}: exists already but is not one of the world's versions", path.display())));
        }
        write_atomic(&path, &cfg.version_file_json())?;
        self.log("created", &info, &cfg.name);
        self.versions.push(info);
        Ok(number)
    }

    /// Writes the stamps the config refers to into `worldgen/stamps/<sha>.stamp` (a version is immutable, so its stamps are kept for good);
    /// a stamp that is neither in the library nor in the folder refuses the config.
    fn keep_stamps(&self, gen: &crate::types::GenConfig) -> Result<()> {
        let refs = crate::stamps::referenced(gen);
        if refs.is_empty() {
            return Ok(());
        }
        let dir = self.root.join("stamps");
        io(&dir, std::fs::create_dir_all(&dir))?;
        for r in refs {
            let path = dir.join(format!("{}.stamp", r.sha));
            if path.exists() {
                crate::stamps::load_dir(&dir);
                continue;
            }
            let bytes = crate::stamps::raw(&r.sha).ok_or_else(|| StoreError(format!("the stamp \"{}\" ({}) is not available: import it first", r.name, r.sha)))?;
            write_atomic_bytes(&path, &bytes)?;
        }
        Ok(())
    }

    /// New chunks use this version from now on (chunks already made keep their stamp).
    pub fn activate(&mut self, number: u32) -> Result<()> {
        self.activate_impl(number, true)
    }

    fn activate_impl(&mut self, number: u32, frontier: bool) -> Result<()> {
        let info = self.versions.iter().find(|v| v.number == number).cloned().ok_or_else(|| StoreError(format!("version {number} does not exist")))?;
        let mut taken = String::new();
        if frontier && (self.active != number || self.versions.len() == 1) {
            // the frontier first: a failure leaves the old version active (PACK-AUTO-FRONTIER: every switch to another version takes it by itself,
            // from the region headers of the chunks on disk, so swapping packs needs no manual re-take)
            let started = std::time::Instant::now();
            let n = self.snapshot_frontier(number)?;
            taken = format!("frontier {n} chunks, {} ms", started.elapsed().as_millis());
        }
        write_atomic(&self.root.join("active.txt"), &format!("{}\n", info.file_name().trim_end_matches(".json")))?;
        if self.active != number || self.versions.len() == 1 {
            self.log("activated", &info, &taken);
        }
        self.active = number;
        Ok(())
    }

    /// Go back to `number` without taking a frontier: the undo of a switch that failed after its frontier was taken (taking it again for the
    /// old version would replace its real frontier with the chunks that exist now).
    pub fn reactivate_without_frontier(&mut self, number: u32) -> Result<()> {
        self.activate_impl(number, false)
    }

    /// PACK-AUTO-FRONTIER: make sure the ACTIVE version has a frontier, at the moment a pack's world gen is (re)applied. A switch to another version
    /// takes it by itself ([`activate`](Self::activate)); this covers the version that is already active but has no usable file (a pack applied
    /// again after a lost or damaged file, a world switched by an older build). The chunks on disk now count as old, exactly like
    /// [`retake_frontier`](Self::retake_frontier). `Ok(Some(chunks))` when one was taken; `Ok(None)` when there is nothing to do (the world's first
    /// config, a good frontier already, or no chunks yet). The world must be closed or its chunks saved.
    pub fn ensure_frontier(&self) -> Result<Option<usize>> {
        if self.versions.len() <= 1 || self.load_frontier(self.active).is_some() || self.nothing_older_path(self.active).exists() {
            return Ok(None);
        }
        let started = std::time::Instant::now();
        let n = self.snapshot_frontier(self.active)?;
        if n == 0 {
            return Ok(None);
        }
        let _ = std::fs::remove_dir_all(self.blend_dir());
        self.log("frontier taken", self.active_version(), &format!("{n} chunks, {} ms", started.elapsed().as_millis()));
        Ok(Some(n))
    }

    /// `<world>/worldgen/blend`: the cached blend summaries.
    pub fn blend_dir(&self) -> PathBuf {
        self.root.join("blend")
    }

    /// `frontier/vNNNN.none`: version `number` was activated on a world without chunks (see `snapshot_frontier`).
    fn nothing_older_path(&self, number: u32) -> PathBuf {
        self.root.join("frontier").join(format!("v{number:04}.none"))
    }

    /// `frontier/v0001.bin`.
    pub fn frontier_path(&self, number: u32) -> PathBuf {
        self.root.join("frontier").join(format!("v{number:04}.bin"))
    }

    /// The world folder this `worldgen/` folder is in.
    pub fn world_dir(&self) -> &Path {
        self.root.parent().unwrap_or(&self.root)
    }

    /// The chunks that existed when `number` was activated; `None` when none did (a new world) or the file is damaged (then nothing
    /// blends: the safe direction).
    pub fn load_frontier(&self, number: u32) -> Option<Frontier> {
        let bytes = std::fs::read(self.frontier_path(number)).ok()?;
        Frontier::decode(&bytes).filter(|(f, v)| *v == number && !f.is_empty()).map(|(f, _)| f)
    }

    /// Take the frontier of the world as it is on disk now (region headers only) for the activation of `number`. An empty world
    /// leaves no file (and removes an older one of the same number): "no frontier" is the zero-cost case. The caller must have
    /// written the loaded chunks out first (`World::save_all_chunks`), or they are missing.
    fn snapshot_frontier(&self, number: u32) -> Result<usize> {
        let frontier = Frontier::scan_world(self.world_dir());
        let path = self.frontier_path(number);
        let marker = self.nothing_older_path(number);
        if frontier.is_empty() {
            let _ = std::fs::remove_file(&path);
            // (AUDIT-1115 #7: a version activated on a world without chunks has nothing older to blend with; a marker says so, so the status
            // is not "no frontier, re-take it" (a world made with a content pack is always in this state), and a later pack apply does not
            // take the chunks the version made itself as old ones)
            io(&marker, std::fs::create_dir_all(marker.parent().expect("a file in frontier/")))?;
            io(&marker, std::fs::write(&marker, b"no chunks existed when this version was activated\n"))?;
            return Ok(0);
        }
        let _ = std::fs::remove_file(&marker);
        io(&path, std::fs::create_dir_all(path.parent().expect("a file in frontier/")))?;
        write_atomic_bytes(&path, &frontier.encode(number))?;
        Ok(frontier.chunk_count())
    }

    /// Whether chunk blending (WG-C1) has what it needs for the active version, for the logs and the managers. A missing, damaged or empty frontier
    /// file switches blending off without a word (`load_frontier` gives `None`: the safe direction), so this says it.
    pub fn blend_status(&self) -> BlendStatus {
        let version = self.active;
        let state = match std::fs::read(self.frontier_path(version)) {
            Err(_) if self.versions.len() <= 1 => BlendState::FirstVersion,
            Err(_) if self.nothing_older_path(version).exists() => BlendState::NothingOlder,
            Err(_) => BlendState::NoFrontier,
            Ok(bytes) => match Frontier::decode(&bytes) {
                Some((f, v)) if v == version && !f.is_empty() => BlendState::On { chunks: f.chunk_count() },
                _ => BlendState::Damaged,
            },
        };
        BlendStatus { version, state }
    }

    /// Take the frontier of the world as it is on disk now for the ACTIVE version again (blending was off because the file was lost or damaged, or
    /// the chunks that exist now should count as old). Returns the chunks on the new frontier. The world must be closed (or its chunks saved first),
    /// and the cached blend summaries are dropped (they are rebuilt from the chunks on first use).
    pub fn retake_frontier(&self) -> Result<usize> {
        let n = self.snapshot_frontier(self.active)?;
        let _ = std::fs::remove_dir_all(self.blend_dir());
        self.log("frontier retaken", self.active_version(), &format!("{n} chunks"));
        Ok(n)
    }

    /// [`add_version`](Self::add_version) then [`activate`](Self::activate).
    pub fn publish(&mut self, cfg: &WorldgenConfig) -> Result<u32> {
        let n = self.add_version(cfg)?;
        self.activate(n)?;
        Ok(n)
    }

    /// A line in `history.log` (failing to log never fails the operation).
    fn log(&self, what: &str, v: &VersionInfo, name: &str) {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let line = format!("{secs}\t{what}\t{}-{}\t{name}\n", format_args!("{:04}", v.number), v.hash);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(self.root.join("history.log")) {
            let _ = std::io::Write::write_all(&mut f, line.as_bytes());
        }
    }
}

/// Whether chunk blending works for the active version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlendState {
    /// The frontier of `chunks` old chunks is there: new chunks blend into them.
    On { chunks: usize },
    /// The world has only its first config: there is nothing older to blend with.
    FirstVersion,
    /// A later version that was activated on a world without chunks: everything the world has was made by it, nothing to blend.
    NothingOlder,
    /// A later version without a frontier file (the world had no chunks when it was activated, or the file was deleted).
    NoFrontier,
    /// The frontier file is unreadable, empty or belongs to another version.
    Damaged,
}

/// [`WorldGenStore::blend_status`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlendStatus {
    pub version: u32,
    pub state: BlendState,
}

impl BlendStatus {
    /// Blending is working or has nothing to do (no problem to report).
    pub fn is_fine(&self) -> bool {
        matches!(self.state, BlendState::On { .. } | BlendState::FirstVersion | BlendState::NothingOlder)
    }

    /// One line for a log or a status label.
    pub fn line(&self) -> String {
        let v = self.version;
        match self.state {
            BlendState::On { chunks } => format!("Blending: on ({chunks} chunks on the frontier of version {v})"),
            BlendState::FirstVersion => format!("Blending: nothing to blend (version {v} is the world's first config)"),
            BlendState::NothingOlder => format!("Blending: nothing to blend (version {v} was activated on a world without chunks)"),
            BlendState::NoFrontier => format!("Blending: off (no frontier for version {v}: new chunks do not blend into the old ones; re-take the frontier to fix it)"),
            BlendState::Damaged => format!("Blending: off (the frontier file of version {v} is damaged or belongs to another version; re-take the frontier to fix it)"),
        }
    }
}

/// Reads the versions of a `worldgen/` folder by hash; a snapshot of the version list at the time it was made (versions are immutable,
/// and a stamp can only name a version that existed when its chunk was made).
#[derive(Clone, Debug)]
pub struct ConfigLoader {
    root: PathBuf,
    versions: Vec<VersionInfo>,
    context: Context,
}

impl ConfigLoader {
    /// The config with this hash; `None` when the world has no such version or its file cannot be read.
    pub fn config_for_hash(&self, hash: &str) -> Option<WorldgenConfig> {
        let v = self.versions.iter().find(|v| v.hash == hash)?;
        let text = std::fs::read_to_string(self.root.join("versions").join(v.file_name())).ok()?;
        let (cfg, issues) = WorldgenConfig::load_stored(&text, &self.context).ok()?;
        let path = self.root.join("versions").join(v.file_name());
        warn_stored(&path, &issues);
        if !cfg.matches_stored_hash(&v.hash) {
            warn_hash_mismatch(&path, &cfg.content_hash(), &v.hash);
        }
        Some(cfg)
    }
}
