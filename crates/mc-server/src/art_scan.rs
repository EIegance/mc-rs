//! ART-MANAGE M5 (`docs/extensions/custom-art/MANAGE-PLAN.md` sections 2b and 6): the uses scan. It counts, for every stored art file, the places of a world that
//! name its hash: custom painting entities, art items in chests / hoppers / dispensers / jukeboxes (block entities), in item frames, dropped items and minecart or mob
//! inventories (entities), in players' inventories and in their ender chests. The result is `<world>/custom_art/uses.json`:
//!
//! ```text
//! {"version":1,"scanned_at":<unix s>,"duration_ms":..,"chunks":..,"memory_chunks":..,"unreadable":..,"players":..,
//!  "files":{"<hash>":{"total":5,"paintings":1,"containers":2,"entities":1,"players":1,"enders":0,"examples":["overworld 12,64,-30","player alice"]}}}
//! ```
//!
//! A reference is found by walking the NBT: any compound with a `CustomArt` compound that holds a valid `Hash` (a painting entity has it itself, an item stack under `tag`).
//! So a nested container (a chest in a minecart, an item frame's item) counts without the scan knowing the container; what it counts are places (a stack of 64 is one).
//!
//! **Stopped world** ([`scan_world`], `mc_serve --art-scan <world>`): the region files of every dimension (`region`, `DIM-1/region`, `DIM1/region`, `DIM<n>/region`),
//! `players/*.dat` and, when there are no player files, the `Player` of `level.dat`. **Running server** ([`LiveScan`], the `art scan` command): the chunks the server has
//! loaded are read from memory (the region files lag them) a few at a time inside the server's ticks, within a time budget, and so are the online players; a worker thread
//! reads everything else from the files, so the ticks never wait for the disk. A chunk the server was rewriting at that moment can read as damaged: it is read a second
//! time at the end, and what still fails is counted in `unreadable` (the numbers are then a lower bound; `art prune` refuses on such a scan).

use mc_core::nbt::{Nbt, NbtCompound};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

/// The file in `custom_art/`.
pub const FILE_NAME: &str = "uses.json";
pub const USES_VERSION: u64 = 1;
/// Example places kept per file.
pub const EXAMPLES: usize = 5;
/// The most loaded chunks the running server reads from memory in one tick, and the time it may spend on them (one chunk is always read).
pub const CHUNKS_PER_TICK: usize = 16;
pub const TICK_BUDGET: Duration = Duration::from_millis(3);
/// Seconds between two progress lines.
pub const PROGRESS_SECS: u64 = 2;

/// What kind of place holds a reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UseKind {
    /// A custom painting hanging in the world.
    Painting,
    /// An item in a block entity: chest, hopper, dispenser, dropper, furnace, jukebox ...
    Container,
    /// An item in an entity: dropped item, item frame, minecart chest, a mob's gear.
    Entity,
    /// An item in a player's inventory.
    Player,
    /// An item in a player's ender chest.
    Ender,
}

impl UseKind {
    pub const ALL: [UseKind; 5] = [UseKind::Painting, UseKind::Container, UseKind::Entity, UseKind::Player, UseKind::Ender];

    /// The key in `uses.json`.
    pub fn key(self) -> &'static str {
        match self {
            UseKind::Painting => "paintings",
            UseKind::Container => "containers",
            UseKind::Entity => "entities",
            UseKind::Player => "players",
            UseKind::Ender => "enders",
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// The places of one file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileUses {
    pub counts: [u32; 5],
    pub examples: Vec<String>,
}

impl FileUses {
    pub fn total(&self) -> u32 {
        self.counts.iter().fold(0u32, |a, c| a.saturating_add(*c))
    }

    pub fn count(&self, kind: UseKind) -> u32 {
        self.counts[kind.index()]
    }
}

/// The result of a scan.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Uses {
    /// Unix seconds the scan started.
    pub scanned_at: u64,
    pub duration_ms: u64,
    /// Chunks read (from the files and from memory), of which from memory.
    pub chunks: u64,
    pub memory_chunks: u64,
    /// Chunks and player files that could not be read.
    pub unreadable: u64,
    /// Player files and online players read.
    pub players: u64,
    pub files: BTreeMap<String, FileUses>,
}

impl Uses {
    /// How many places use `hash` (0 for a file the scan did not meet: a scan knows every reference it could read).
    pub fn count(&self, hash: &str) -> u32 {
        self.files.get(hash).map_or(0, FileUses::total)
    }

    /// All the places of all files.
    pub fn total_uses(&self) -> u64 {
        self.files.values().map(|f| f.total() as u64).sum()
    }

    pub fn record(&mut self, hash: &str, kind: UseKind, place: impl FnOnce() -> String) {
        let f = self.files.entry(hash.to_string()).or_default();
        f.counts[kind.index()] = f.counts[kind.index()].saturating_add(1);
        if f.examples.len() < EXAMPLES {
            f.examples.push(place());
        }
    }

    /// Adds another tally (the memory side into the file side).
    pub fn merge(&mut self, o: Uses) {
        self.chunks += o.chunks;
        self.memory_chunks += o.memory_chunks;
        self.unreadable += o.unreadable;
        self.players += o.players;
        for (h, f) in o.files {
            let mine = self.files.entry(h).or_default();
            for (a, b) in mine.counts.iter_mut().zip(f.counts) {
                *a = a.saturating_add(b);
            }
            for e in f.examples {
                if mine.examples.len() < EXAMPLES {
                    mine.examples.push(e);
                }
            }
        }
    }

    pub fn to_json(&self) -> Value {
        let files: serde_json::Map<String, Value> = self
            .files
            .iter()
            .map(|(h, f)| {
                let mut v = json!({ "total": f.total() });
                for k in UseKind::ALL {
                    if f.count(k) > 0 {
                        v[k.key()] = f.count(k).into();
                    }
                }
                v["examples"] = f.examples.clone().into();
                (h.clone(), v)
            })
            .collect();
        json!({
            "version": USES_VERSION, "scanned_at": self.scanned_at, "duration_ms": self.duration_ms, "chunks": self.chunks, "memory_chunks": self.memory_chunks,
            "unreadable": self.unreadable, "players": self.players, "files": files,
        })
    }

    /// Reads a `uses.json` (a file of a newer version, or a damaged one: `None`).
    pub fn from_json(v: &Value) -> Option<Uses> {
        if v.get("version")?.as_u64()? > USES_VERSION {
            return None;
        }
        let num = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
        let mut u = Uses { scanned_at: v.get("scanned_at")?.as_u64()?, duration_ms: num("duration_ms"), chunks: num("chunks"), memory_chunks: num("memory_chunks"), unreadable: num("unreadable"), players: num("players"), files: BTreeMap::new() };
        for (h, f) in v.get("files")?.as_object()? {
            if !mc_core::custom_art::tag::valid_hash(h) {
                continue;
            }
            let mut fu = FileUses::default();
            for k in UseKind::ALL {
                fu.counts[k.index()] = f.get(k.key()).and_then(Value::as_u64).unwrap_or(0).min(u32::MAX as u64) as u32;
            }
            fu.examples = f.get("examples").and_then(Value::as_array).map(|a| a.iter().filter_map(|e| e.as_str().map(str::to_string)).take(EXAMPLES).collect()).unwrap_or_default();
            u.files.insert(h.clone(), fu);
        }
        Some(u)
    }

    /// `<dir>/uses.json` (`dir` is the `custom_art` folder); `None` when there is none or it cannot be read.
    pub fn load(dir: &Path) -> Option<Uses> {
        let bytes = std::fs::read(dir.join(FILE_NAME)).ok()?;
        Uses::from_json(&serde_json::from_slice(&bytes).ok()?)
    }

    /// Writes `<dir>/uses.json` (a temporary name, then a rename: the Server Manager reads it while the server runs).
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join("uses.json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&self.to_json()).expect("uses serialise"))?;
        std::fs::rename(&tmp, dir.join(FILE_NAME))
    }
}

// ------------------------------------------------------------------------------------------------ walking NBT

/// Where in a save the NBT being walked comes from.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    /// `TileEntities` of a chunk.
    Tile,
    /// `Entities` (and any other list of a chunk).
    Entity,
    Player,
    Ender,
}

/// The position a block entity or an entity says it is at.
fn own_pos(c: &NbtCompound) -> Option<[i32; 3]> {
    if let (Some(x), Some(y), Some(z)) = (c.get_int("x"), c.get_int("y"), c.get_int("z")) {
        return Some([x, y, z]);
    }
    if let (Some(x), Some(y), Some(z)) = (c.get_int("TileX"), c.get_int("TileY"), c.get_int("TileZ")) {
        return Some([x, y, z]);
    }
    let list = c.get_list("Pos")?;
    let v: Vec<i32> = list.elements.iter().filter_map(|e| if let Nbt::Double(d) = e { Some(d.floor() as i32) } else { None }).collect();
    (v.len() == 3).then(|| [v[0], v[1], v[2]])
}

/// What a hit is named after: `<base> x,y,z`, or `<base> <fallback>` without a position.
struct Place<'a> {
    base: &'a str,
    fallback: &'a str,
}

impl Place<'_> {
    fn text(&self, pos: Option<[i32; 3]>) -> String {
        match pos {
            Some([x, y, z]) => format!("{} {x},{y},{z}", self.base),
            None if self.fallback.is_empty() => self.base.to_string(),
            None => format!("{} {}", self.base, self.fallback),
        }
    }
}

fn walk_compound(c: &NbtCompound, section: Section, place: &Place, pos: Option<[i32; 3]>, out: &mut Uses) {
    let pos = own_pos(c).or(pos);
    if let Some(art) = c.get_compound(mc_core::custom_art::tag::KEY) {
        if let Some(hash) = art.get_string("Hash").map(|h| h.to_string()).filter(|h| mc_core::custom_art::tag::valid_hash(h)) {
            let painting = c.get_string("id").is_some_and(|id| id.to_string() == "Painting");
            let kind = match section {
                _ if painting => UseKind::Painting,
                Section::Tile => UseKind::Container,
                Section::Entity => UseKind::Entity,
                Section::Player => UseKind::Player,
                Section::Ender => UseKind::Ender,
            };
            out.record(&hash, kind, || place.text(pos));
        }
    }
    for (k, v) in c.iter() {
        if k.to_string() != mc_core::custom_art::tag::KEY {
            walk(v, section, place, pos, out);
        }
    }
}

fn walk(n: &Nbt, section: Section, place: &Place, pos: Option<[i32; 3]>, out: &mut Uses) {
    match n {
        Nbt::Compound(c) => walk_compound(c, section, place, pos, out),
        Nbt::List(l) => {
            for e in &l.elements {
                walk(e, section, place, pos, out);
            }
        }
        _ => {}
    }
}

/// The name of a dimension in an example place.
pub fn dim_name(dim: i32) -> String {
    match dim {
        0 => "overworld".to_string(),
        -1 => "nether".to_string(),
        1 => "end".to_string(),
        n => format!("dim{n}"),
    }
}

/// The references in one chunk's NBT (`{Level: {Entities, TileEntities, ...}}`, as a save writes it).
pub fn scan_chunk_root(root: &NbtCompound, dim: i32, cx: i32, cz: i32, out: &mut Uses) {
    let level = root.get_compound("Level").unwrap_or(root);
    let base = dim_name(dim);
    let fallback = format!("chunk {cx},{cz}");
    let place = Place { base: &base, fallback: &fallback };
    for (k, v) in level.iter() {
        let section = match k.to_string().as_str() {
            "TileEntities" => Section::Tile,
            // the bands above and below the vanilla height: a zlib blob with its own TileEntities / Entities (a blob that does not
            // read counts as unreadable, so `art prune` refuses on that scan)
            "MCRS.Deep" | "MCRS.High" => {
                if let Nbt::ByteArray(blob) = v {
                    match mc_core::nbt::read_zlib(blob) {
                        Ok(named) => {
                            for (bk, bv) in named.compound.iter() {
                                match bk.to_string().as_str() {
                                    "TileEntities" => walk(bv, Section::Tile, &place, None, out),
                                    "Entities" => walk(bv, Section::Entity, &place, None, out),
                                    _ => {}
                                }
                            }
                        }
                        Err(_) => out.unreadable += 1,
                    }
                }
                continue;
            }
            // (the sky and the terrain hold no stacks)
            "Sections" | "Biomes" | "HeightMap" | "TileTicks" => continue,
            _ => Section::Entity,
        };
        walk(v, section, &place, None, out);
    }
}

/// The references in a player's NBT (inventory, armour, ender chest, a vehicle the player rides).
pub fn scan_player(root: &NbtCompound, name: &str, out: &mut Uses) {
    let (inv, ender) = (format!("player {name}"), format!("ender chest of {name}"));
    for (k, v) in root.iter() {
        if k.to_string() == "EnderItems" {
            walk(v, Section::Ender, &Place { base: &ender, fallback: "" }, None, out);
        } else {
            walk(v, Section::Player, &Place { base: &inv, fallback: "" }, None, out);
        }
    }
}

// ------------------------------------------------------------------------------------------------ reading files

/// A region file opened to look only (nothing is written, nothing is locked for long: one `File` per region).
pub struct RegionReader {
    file: std::fs::File,
    len: u64,
    header: Vec<u8>,
}

/// What reading a chunk gave.
pub enum ChunkRead {
    Absent,
    Chunk(NbtCompound),
    /// Cut off, damaged or being rewritten.
    Bad,
}

impl RegionReader {
    /// `None` for a file that is missing, unreadable or shorter than its two header sectors.
    pub fn open(path: &Path) -> Option<RegionReader> {
        let mut file = std::fs::File::open(path).ok()?;
        let len = file.metadata().ok()?.len();
        if len < 8192 {
            return None;
        }
        let mut header = vec![0u8; 8192];
        file.read_exact(&mut header).ok()?;
        Some(RegionReader { file, len, header })
    }

    fn location(&self, slot: usize) -> u32 {
        let b = &self.header[slot * 4..slot * 4 + 4];
        u32::from_be_bytes([b[0], b[1], b[2], b[3]])
    }

    /// The slots (x + z * 32) that hold a chunk.
    pub fn slots(&self) -> Vec<usize> {
        (0..1024).filter(|s| self.location(*s) != 0).collect()
    }

    pub fn read(&mut self, slot: usize) -> ChunkRead {
        let loc = self.location(slot);
        if loc == 0 {
            return ChunkRead::Absent;
        }
        let (sector, count) = ((loc >> 8) as u64, (loc & 0xff) as u64);
        let offset = sector * 4096;
        if sector < 2 || count == 0 || offset + 5 > self.len {
            return ChunkRead::Bad;
        }
        let mut head = [0u8; 5];
        if self.file.seek(SeekFrom::Start(offset)).is_err() || self.file.read_exact(&mut head).is_err() {
            return ChunkRead::Bad;
        }
        let len = i32::from_be_bytes([head[0], head[1], head[2], head[3]]);
        if len <= 1 || len as u64 > count * 4096 || offset + 4 + len as u64 > self.len {
            return ChunkRead::Bad;
        }
        let mut data = vec![0u8; len as usize - 1];
        if self.file.read_exact(&mut data).is_err() {
            return ChunkRead::Bad;
        }
        let root = match head[4] {
            1 => mc_core::nbt::read_compressed(&data),
            2 | mc_core::region::COMPRESSION_ZSTD => mc_core::nbt::read_zlib(&data),
            _ => return ChunkRead::Bad,
        };
        match root {
            Ok(r) => ChunkRead::Chunk(r.compound),
            Err(_) => ChunkRead::Bad,
        }
    }
}

/// The region folder of a dimension of a world.
pub fn region_dir(world: &Path, dim: i32) -> PathBuf {
    if dim == 0 {
        world.join("region")
    } else {
        world.join(format!("DIM{dim}")).join("region")
    }
}

/// Every dimension folder of a world that has a `region` folder: the overworld, then `DIM<n>` by number.
pub fn dimensions(world: &Path) -> Vec<(i32, PathBuf)> {
    let mut dims = Vec::new();
    if world.join("region").is_dir() {
        dims.push((0, world.join("region")));
    }
    let mut others: Vec<i32> = std::fs::read_dir(world)
        .map(|rd| rd.flatten().filter_map(|e| e.file_name().to_string_lossy().strip_prefix("DIM").and_then(|n| n.parse::<i32>().ok())).filter(|n| *n != 0).collect())
        .unwrap_or_default();
    others.sort_unstable();
    for n in others {
        let d = region_dir(world, n);
        if d.is_dir() {
            dims.push((n, d));
        }
    }
    dims
}

/// The `r.X.Z.mca` files of one region folder: `(rx, rz, path)`.
type RegionList = Vec<(i32, i32, PathBuf)>;

/// The `r.X.Z.mca` files of a region folder, sorted.
fn region_files(dir: &Path) -> RegionList {
    let mut v: RegionList = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    let mut it = name.split('.');
                    let (Some("r"), Some(x), Some(z), Some("mca"), None) = (it.next(), it.next(), it.next(), it.next(), it.next()) else { return None };
                    Some((x.parse().ok()?, z.parse().ok()?, e.path()))
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// What the files pass should leave out because the server has it in memory.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub world: PathBuf,
    /// `(dimension, cx, cz)` of the chunks read from memory.
    pub skip_chunks: HashSet<(i32, i32, i32)>,
    /// Lower case names of the online players, read from memory.
    pub skip_players: HashSet<String>,
}

/// How far the files pass is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub regions_done: usize,
    pub regions: usize,
    pub chunks: u64,
}

/// The files pass: every region file, then the player files. `bad` gets the chunks that could not be read (`(dimension, cx, cz)`), to be read again.
pub fn scan_files(plan: &Plan, out: &mut Uses, bad: &mut Vec<(i32, i32, i32)>, progress: &mut dyn FnMut(&Progress)) {
    let dims: Vec<(i32, RegionList)> = dimensions(&plan.world).into_iter().map(|(d, dir)| (d, region_files(&dir))).collect();
    let mut p = Progress { regions: dims.iter().map(|(_, r)| r.len()).sum(), ..Progress::default() };
    progress(&p);
    for (dim, regions) in &dims {
        for (rx, rz, path) in regions {
            if let Some(mut r) = RegionReader::open(path) {
                for slot in r.slots() {
                    let (cx, cz) = (rx * 32 + (slot % 32) as i32, rz * 32 + (slot / 32) as i32);
                    if plan.skip_chunks.contains(&(*dim, cx, cz)) {
                        continue;
                    }
                    match r.read(slot) {
                        ChunkRead::Chunk(root) => {
                            scan_chunk_root(&root, *dim, cx, cz, out);
                            out.chunks += 1;
                            p.chunks += 1;
                        }
                        ChunkRead::Bad => bad.push((*dim, cx, cz)),
                        ChunkRead::Absent => {}
                    }
                }
            } else if std::fs::metadata(path).is_ok_and(|m| m.len() > 0) {
                // (a file under its header sectors is not a region; one that cannot be opened is counted)
                out.unreadable += 1;
            }
            p.regions_done += 1;
            progress(&p);
        }
    }
    scan_player_files(plan, out);
}

fn scan_player_files(plan: &Plan, out: &mut Uses) {
    let mut any_file = false;
    if let Ok(rd) = std::fs::read_dir(plan.world.join("players")) {
        let mut files: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "dat")).collect();
        files.sort();
        for path in files {
            any_file = true;
            let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            if plan.skip_players.contains(&name.to_ascii_lowercase()) {
                continue;
            }
            match std::fs::read(&path).ok().and_then(|b| mc_core::nbt::read_compressed(&b).ok()) {
                Some(root) => {
                    scan_player(&root.compound, &name, out);
                    out.players += 1;
                }
                None => out.unreadable += 1,
            }
        }
    }
    // (a single-player world that never wrote players/<name>.dat keeps its player in level.dat; with player files that one is their copy)
    if !any_file {
        let Ok(bytes) = std::fs::read(plan.world.join("level.dat")) else { return };
        match mc_core::nbt::read_compressed(&bytes) {
            Ok(root) => {
                if let Some(p) = root.compound.get_compound("Data").and_then(|d| d.get_compound("Player")) {
                    scan_player(p, "(single player)", out);
                    out.players += 1;
                }
            }
            Err(_) => out.unreadable += 1,
        }
    }
}

/// Reads the listed chunks (again): returns how many could not be read.
pub fn read_listed(world: &Path, list: &[(i32, i32, i32)], out: &mut Uses) -> u64 {
    let mut failed = 0;
    let mut open: Option<((i32, i32, i32), Option<RegionReader>)> = None;
    for &(dim, cx, cz) in list {
        let key = (dim, cx >> 5, cz >> 5);
        if open.as_ref().map(|o| o.0) != Some(key) {
            open = Some((key, RegionReader::open(&region_dir(world, dim).join(format!("r.{}.{}.mca", cx >> 5, cz >> 5)))));
        }
        let Some((_, Some(r))) = open.as_mut() else {
            // (no region file: the chunk is not saved yet, or never was; nothing to count)
            continue;
        };
        match r.read(((cx & 31) + (cz & 31) * 32) as usize) {
            ChunkRead::Chunk(root) => {
                scan_chunk_root(&root, dim, cx, cz, out);
                out.chunks += 1;
            }
            ChunkRead::Bad => failed += 1,
            ChunkRead::Absent => {}
        }
    }
    failed
}

/// Scans a stopped world (`mc_serve --art-scan`): everything from the files. `now` is the unix time written as `scanned_at`.
pub fn scan_world(world: &Path, now: u64, progress: &mut dyn FnMut(&Progress)) -> Result<Uses, String> {
    if !world.is_dir() {
        return Err(format!("{} is not a world folder", world.display()));
    }
    let started = Instant::now();
    let plan = Plan { world: world.to_path_buf(), ..Plan::default() };
    let mut out = Uses { scanned_at: now, ..Uses::default() };
    let mut bad = Vec::new();
    scan_files(&plan, &mut out, &mut bad, progress);
    out.unreadable += read_listed(world, &bad, &mut out);
    out.duration_ms = started.elapsed().as_millis() as u64;
    Ok(out)
}

/// The `[art] scan done ...` line.
pub fn done_line(u: &Uses) -> String {
    format!(
        "[art] scan done files={} uses={} chunks={} memory={} players={} unreadable={} seconds={:.1}",
        u.files.len(),
        u.total_uses(),
        u.chunks,
        u.memory_chunks,
        u.players,
        u.unreadable,
        u.duration_ms as f64 / 1000.0
    )
}

// ------------------------------------------------------------------------------------------------ the running server

/// What the worker thread sends to the tick.
pub enum Event {
    Progress(Progress),
    Done(Result<Uses, String>),
}

/// What the tick hands the worker when its part is done.
pub struct Memory {
    pub uses: Uses,
    /// Chunks that were loaded when the scan started and were gone (saved to their files) by the time the tick came to them.
    pub extra: Vec<(i32, i32, i32)>,
}

/// A scan of a running server: the worker thread reads the files, the server's ticks read the loaded chunks.
pub struct LiveScan {
    events: Receiver<Event>,
    memory_tx: Option<Sender<Memory>>,
    /// The memory side's tally so far (the online players are in it from the start).
    memory: Uses,
    todo: Vec<(i32, i32, i32)>,
    next: usize,
    extra: Vec<(i32, i32, i32)>,
    pub started: Instant,
    pub started_at: u64,
    last_line: Instant,
    last_progress: Progress,
    done: Option<Result<Uses, String>>,
}

impl LiveScan {
    /// Starts the worker. `memory` holds what the caller already read from memory (the online players), `todo` the loaded chunks left for the ticks (`(dimension, cx, cz)`;
    /// the plan skips them in the files).
    pub fn start(plan: Plan, memory: Uses, todo: Vec<(i32, i32, i32)>, now: u64) -> LiveScan {
        let (tx, events) = std::sync::mpsc::channel();
        let (memory_tx, memory_rx) = std::sync::mpsc::channel::<Memory>();
        let world = plan.world.clone();
        std::thread::Builder::new()
            .name("art-scan".into())
            .spawn(move || {
                let mut out = Uses::default();
                let mut bad = Vec::new();
                scan_files(&plan, &mut out, &mut bad, &mut |p| {
                    let _ = tx.send(Event::Progress(*p));
                });
                let result = match memory_rx.recv() {
                    Ok(mem) => {
                        out.merge(mem.uses);
                        bad.extend(mem.extra);
                        // (a chunk the server was rewriting while it was read: once more, at the end)
                        out.unreadable += read_listed(&world, &bad, &mut out);
                        Ok(out)
                    }
                    Err(_) => Err("the server stopped before the scan finished".to_string()),
                };
                let _ = tx.send(Event::Done(result));
            })
            .expect("a thread starts");
        LiveScan {
            events,
            memory_tx: Some(memory_tx),
            memory,
            todo,
            next: 0,
            extra: Vec::new(),
            started: Instant::now(),
            started_at: now,
            last_line: Instant::now(),
            last_progress: Progress::default(),
            done: None,
        }
    }

    /// The loaded chunks left to read from memory.
    pub fn remaining(&self) -> usize {
        self.todo.len() - self.next
    }

    pub fn total_memory(&self) -> usize {
        self.todo.len()
    }

    /// The next loaded chunk for the tick to read, within its budget: `None` when none is left or the time is used (`spent` counts since the tick's first chunk).
    pub fn next_chunk(&mut self, taken: usize, spent: Duration) -> Option<(i32, i32, i32)> {
        if self.next >= self.todo.len() || (taken > 0 && (taken >= CHUNKS_PER_TICK || spent >= TICK_BUDGET)) {
            return None;
        }
        self.next += 1;
        Some(self.todo[self.next - 1])
    }

    /// The tick read this chunk from memory.
    pub fn read_from_memory(&mut self, dim: i32, cx: i32, cz: i32, root: &NbtCompound) {
        scan_chunk_root(root, dim, cx, cz, &mut self.memory);
        self.memory.chunks += 1;
        self.memory.memory_chunks += 1;
    }

    /// The chunk was no longer loaded: the worker reads its file at the end.
    pub fn read_from_file_later(&mut self, dim: i32, cx: i32, cz: i32) {
        self.extra.push((dim, cx, cz));
    }

    /// Hands the memory side to the worker once every loaded chunk is read.
    pub fn hand_over_if_done(&mut self) {
        if self.next >= self.todo.len() {
            if let Some(tx) = self.memory_tx.take() {
                let _ = tx.send(Memory { uses: std::mem::take(&mut self.memory), extra: std::mem::take(&mut self.extra) });
            }
        }
    }

    /// The worker's news: the progress line to print (at most one every [`PROGRESS_SECS`]), and the finished result.
    pub fn poll(&mut self) -> (Option<String>, Option<Result<Uses, String>>) {
        while let Ok(ev) = self.events.try_recv() {
            match ev {
                Event::Progress(p) => self.last_progress = p,
                Event::Done(r) => self.done = Some(r),
            }
        }
        if let Some(r) = self.done.take() {
            return (None, Some(r));
        }
        if self.last_line.elapsed() >= Duration::from_secs(PROGRESS_SECS) {
            self.last_line = Instant::now();
            return (Some(self.progress_line()), None);
        }
        (None, None)
    }

    /// `[art] scan progress ...`
    pub fn progress_line(&self) -> String {
        let p = &self.last_progress;
        format!("[art] scan progress regions={}/{} chunks={} memory={}/{}", p.regions_done, p.regions, p.chunks, self.next, self.todo.len())
    }

    /// `[art] scan started ...`
    pub fn start_line(&self, regions: usize, players: u64) -> String {
        format!("[art] scan started regions={regions} loaded_chunks={} players={players}", self.todo.len())
    }
}

/// The number of region files of a world (for the start line).
pub fn count_regions(world: &Path) -> usize {
    dimensions(world).iter().map(|(_, d)| region_files(d).len()).sum()
}
