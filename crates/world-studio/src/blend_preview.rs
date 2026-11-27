//! The blend preview (WG-C5): the draft config's chunks next to the chunks of a real world, made exactly as the server makes them
//! after "publish and activate" (plan section 6: "preview blending against the user's actual world").
//!
//! **No second implementation.** The preview builds a small *mirror* of the real world in a temporary folder and runs the server's
//! own steps on it:
//!
//! 1. the saved chunks around the chosen point (the area, the load ring and [`MARGIN`] chunks more: the carvers and structures
//!    look up to 16 chunks away) are read from the world's region files (offline, read-only: nothing is written to the folder and
//!    `session.lock` is never taken) or fetched through the admin socket's `chunks(area)` (live);
//! 2. the mirror gets the world's `worldgen/` versions (offline: copied; live: fetched; a world without the folder gets a vanilla
//!    version 0, as a server that switches the extension on would make) and the saved chunks as region files;
//! 3. `WorldGenSetup::publish(draft)` stores the draft as a version and activates it: the frontier is taken from the mirror's
//!    region files, the very code the server runs;
//! 4. the area is loaded through `World::load_chunk` with a `ChunkSource` configured as the host does (config, stamp, blend
//!    context, saved structure data), in the 3D preview's load order. Saved chunks come back from the mirror's storage as they
//!    are; the missing ones are generated, blended against the frontier by the real generator.
//!
//! The chunks are classified for the seam highlight: saved (`ORIGIN_REAL`), generated inside a blend zone (`ORIGIN_BLENDED`, the
//! chunk's `gen_blended` flag), generated outside every zone (`ORIGIN_NEW`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::nbt::NbtCompound;
use mc_core::world::storage::RegionStorage;
use mc_core::world::{ChunkSource, World};
use mc_core::worldgen_ext::WorldGenSetup;
use mc_worldgen_config::admin::{AdminClient, AdminInfo, Area, MAX_CHUNKS_PER_REQUEST};
use mc_worldgen_config::{Frontier, WorldGenStore, WorldgenConfig};

use crate::gen3d::{load_order, populate_area, MAX_FULL};
use crate::map::ChunkRect;
use crate::voxel::{ChunkBlocks, ORIGIN_BLENDED, ORIGIN_NEW, ORIGIN_REAL};

/// Chunks beyond the area and its load ring that are read from the real world: the widest reach of the blending (carvers,
/// `blend::CarveMap`) is 16 chunks.
pub const MARGIN: i32 = 16;

/// The real world the preview blends against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RealWorld {
    /// A world folder opened offline (read only).
    Folder { dir: PathBuf, seed: i64, generator: String },
    /// A running server: `picked` is what was picked to connect (the server folder, its `worldgen` folder or `admin.json`).
    Live { picked: PathBuf, seed: i64, level: String },
}

/// What the app asks for.
#[derive(Clone)]
pub struct BlendRequest {
    pub world: RealWorld,
    /// The draft (the editor's document).
    pub cfg: Arc<WorldgenConfig>,
    /// The area: chunks `cx0 .. cx0 + n`, `cz0 .. cz0 + n` (n at most 32: every chunk is decorated).
    pub cx0: i32,
    pub cz0: i32,
    pub n: i32,
}

impl BlendRequest {
    pub fn rect(&self) -> ChunkRect {
        ChunkRect { x0: self.cx0, z0: self.cz0, x1: self.cx0 + self.n - 1, z1: self.cz0 + self.n - 1 }
    }

    /// The chunks that are read from the real world.
    pub fn saved_rect(&self) -> ChunkRect {
        let r = self.rect();
        let m = MARGIN + 1;
        ChunkRect { x0: r.x0 - m, z0: r.z0 - m, x1: r.x1 + m, z1: r.z1 + m }
    }
}

/// What the preview found out, for the status line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    /// Chunks of the area that were saved in the real world / generated inside a blend zone / generated outside every zone.
    pub saved: usize,
    pub blended: usize,
    pub new: usize,
    /// Saved chunks read around the area (the frontier of the preview).
    pub read: usize,
    /// How far from the nearest saved chunk the blend reaches, in blocks (0: nothing blended).
    pub band_blocks: i32,
    /// Why nothing is blended, or other things worth saying.
    pub note: String,
}

// ------------------------------------------------------------------------------------------------------ the saved chunks

struct Saved {
    seed: i64,
    generator: WorldGeneratorType,
    chunks: Vec<((i32, i32), NbtCompound)>,
    /// Offline: the real world's `worldgen/` folder, when it has one.
    worldgen_dir: Option<PathBuf>,
    /// Live: the server's versions in order, and the hash of the active one.
    versions: Vec<WorldgenConfig>,
    active_hash: Option<String>,
    /// Where the world's `data/*.dat` (saved structures) are, when they can be reached.
    data_dir: Option<PathBuf>,
}

pub fn generator_type(name: &str) -> Result<WorldGeneratorType, String> {
    match name {
        "largeBiomes" => Ok(WorldGeneratorType::LargeBiomes),
        "default_1_1" => Ok(WorldGeneratorType::Default11),
        "default" | "" => Ok(WorldGeneratorType::Default),
        other => Err(format!("a '{other}' world has no generator config to blend")),
    }
}

fn read_folder(dir: &Path, seed: i64, generator: &str, rect: ChunkRect, live: &dyn Fn() -> bool) -> Result<Saved, String> {
    let generator = generator_type(generator)?;
    if !dir.join("region").is_dir() {
        return Err(format!("{}: no region folder: this world has no saved chunks", dir.display()));
    }
    // (read only: a RegionStorage in its default mode writes only when asked to, which nothing here does)
    let mut storage = RegionStorage::new(dir);
    let mut chunks = Vec::new();
    for cz in rect.z0..=rect.z1 {
        if !live() {
            break;
        }
        for cx in rect.x0..=rect.x1 {
            if let Some(root) = storage.read(cx, cz) {
                chunks.push(((cx, cz), root));
            }
        }
    }
    let worldgen = WorldGenStore::folder(dir);
    Ok(Saved {
        seed,
        generator,
        chunks,
        worldgen_dir: worldgen.is_dir().then_some(worldgen),
        versions: Vec::new(),
        active_hash: None,
        data_dir: dir.join("data").is_dir().then(|| dir.join("data")),
    })
}

fn read_live(picked: &Path, seed: i64, rect: ChunkRect, live: &dyn Fn() -> bool) -> Result<Saved, String> {
    let file = AdminInfo::locate(picked).ok_or_else(|| format!("{}: no worldgen/admin.json here", picked.display()))?;
    let info = AdminInfo::read(&file)?;
    let mut client = AdminClient::connect(&info, "mc-world-studio blend preview").map_err(|e| e.to_string())?;
    let world = client.world_info().map_err(|e| e.to_string())?;
    let mut versions = Vec::new();
    for v in &world.versions {
        versions.push(client.version(v.number).map_err(|e| e.to_string())?);
    }
    let mut chunks = Vec::new();
    // requests of at most 256 chunks: 16 x 16 pieces
    let mut z = rect.z0;
    while z <= rect.z1 {
        let mut x = rect.x0;
        while x <= rect.x1 {
            if !live() {
                break;
            }
            let side = (MAX_CHUNKS_PER_REQUEST as f64).sqrt() as i32;
            let area = Area { x0: x, z0: z, x1: (x + side - 1).min(rect.x1), z1: (z + side - 1).min(rect.z1) };
            for f in client.chunks(area).map_err(|e| e.to_string())? {
                let root = mc_core::nbt::read_compressed(&f.gzip_nbt).map_err(|e| format!("chunk {},{}: {e:?}", f.x, f.z))?;
                chunks.push(((f.x, f.z), root.compound));
            }
            x += side;
        }
        z += (MAX_CHUNKS_PER_REQUEST as f64).sqrt() as i32;
    }
    // the world's saved structures, when the server runs on this PC: <picked>/data (integrated server) or <picked>/<level>/data
    let bases: Vec<PathBuf> = [file.parent().and_then(Path::parent), file.parent()].into_iter().flatten().map(Path::to_path_buf).collect();
    let data_dir = bases.iter().flat_map(|b| [b.join("data"), b.join(&world.level_name).join("data")]).find(|d| d.is_dir());
    Ok(Saved { seed, generator: WorldGeneratorType::Default, chunks, worldgen_dir: None, versions, active_hash: Some(world.active_hash), data_dir })
}

// ------------------------------------------------------------------------------------------------------------- the mirror

/// A temporary folder, removed when it goes out of scope.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Result<Self, String> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let temp = std::env::temp_dir();
        crate::flythrough::sweep_stale(&temp);
        let dir = temp.join(format!("mc-studio-blend-{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(Self(dir))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn copy_dir_files(from: &Path, to: &Path, only_ext: Option<&str>) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    for e in std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))?.flatten() {
        let path = e.path();
        if path.is_file() && only_ext.is_none_or(|x| path.extension().is_some_and(|y| y == x)) {
            std::fs::copy(&path, to.join(e.file_name())).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(())
}

/// The mirror's `worldgen/` folder (before the chunks and the draft).
fn make_worldgen(tmp: &Path, saved: &Saved) -> Result<WorldGenSetup, String> {
    if let Some(src) = &saved.worldgen_dir {
        // the world's own versions, exactly as they are (the frontier and blend caches are not copied: the draft's own are made)
        let dst = WorldGenStore::folder(tmp);
        std::fs::create_dir_all(&dst).map_err(|e| e.to_string())?;
        for name in ["engine.txt", "biome_ids.json", "active.txt"] {
            std::fs::copy(src.join(name), dst.join(name)).map_err(|e| format!("{}: {e}", src.join(name).display()))?;
        }
        copy_dir_files(&src.join("versions"), &dst.join("versions"), Some("json"))?;
        // (AUDIT-1115 #8: the stamps a version refers to, or it fails the stamp check; the world's vertical bounds, or a tall / deep world
        // previews with the vanilla ones and shows terrain cut where the server's is not)
        if src.join("stamps").is_dir() {
            copy_dir_files(&src.join("stamps"), &dst.join("stamps"), None)?;
        }
        let bounds = src.join(mc_worldgen_config::bounds::BOUNDS_FILE);
        if bounds.is_file() {
            std::fs::copy(&bounds, dst.join(mc_worldgen_config::bounds::BOUNDS_FILE)).map_err(|e| format!("{}: {e}", bounds.display()))?;
        }
        return WorldGenSetup::open(tmp)?.ok_or_else(|| "the world's worldgen folder cannot be used".to_string());
    }
    if let Some(first) = saved.versions.first() {
        // a live server: its versions in order, the active one activated
        let mut store = WorldGenStore::create(tmp, first).map_err(|e| e.to_string())?;
        for v in &saved.versions[1..] {
            store.add_version(v).map_err(|e| e.to_string())?;
        }
        if let Some(h) = &saved.active_hash {
            if let Some(v) = store.versions().iter().find(|v| &v.hash == h).map(|v| v.number) {
                store.activate(v).map_err(|e| e.to_string())?;
            }
        }
        drop(store);
        return WorldGenSetup::open(tmp)?.ok_or_else(|| "the mirror's worldgen folder cannot be used".to_string());
    }
    // a world without the folder: what a server that switches the extension on makes, a vanilla version 0 (its chunks have no stamp)
    WorldGenSetup::create(tmp, "vanilla", saved.generator)
}

/// What a preview made, for the tests and the app.
pub struct Made {
    pub stats: Stats,
    /// The origin of every chunk of the area, as last sent (the tests read it).
    #[allow(dead_code)]
    pub origins: HashMap<(i32, i32), u8>,
}

/// Makes the blend preview of `req`, calling `emit` for each chunk of the area the moment it is final. `live` returns false when
/// the job was cancelled (then `Ok(None)`). `stage` hears the steps ("Reading the saved chunks" ...).
pub fn generate(req: &BlendRequest, live: &dyn Fn() -> bool, stage: &mut dyn FnMut(&'static str), emit: &mut dyn FnMut(ChunkBlocks)) -> Result<Option<Made>, String> {
    if req.n > MAX_FULL {
        return Err(format!("the blend preview decorates every chunk: at most {MAX_FULL} x {MAX_FULL}"));
    }
    stage("Reading the saved chunks");
    let rect = req.saved_rect();
    let saved = match &req.world {
        RealWorld::Folder { dir, seed, generator } => read_folder(dir, *seed, generator, rect, live)?,
        RealWorld::Live { picked, seed, .. } => read_live(picked, *seed, rect, live)?,
    };
    if !live() {
        return Ok(None);
    }
    let tmp = TempDir::new()?;
    stage("Setting up the draft");
    let mut setup = make_worldgen(&tmp.0, &saved)?;
    let real: HashSet<(i32, i32)> = saved.chunks.iter().map(|c| c.0).collect();
    {
        let mut storage = RegionStorage::new(&tmp.0);
        for ((cx, cz), root) in &saved.chunks {
            storage.write(*cx, *cz, root);
        }
        storage.flush().map_err(|e| format!("the preview's scratch folder: {e}"))?;
    }
    if let Some(data) = &saved.data_dir {
        copy_dir_files(data, &tmp.0.join("data"), Some("dat"))?;
    }
    let was_active = setup.stamp.clone();
    // the server's own publish + activate: the frontier is the mirror's region files
    setup.publish(&req.cfg)?;
    let mut note = String::new();
    if setup.stamp == was_active {
        note = "The draft is the version the world uses now: nothing differs, so nothing blends.".to_string();
    } else if real.is_empty() {
        note = "The world has no saved chunks near this spot: nothing to blend with. Pick a point next to explored land.".to_string();
    } else if setup.blend.is_none() {
        note = "The saved chunks are not on the frontier of the draft.".to_string();
    }
    stage("Generating");
    let mut world = World::new(true);
    let mut source = ChunkSource::with_config(saved.seed, saved.generator, true, setup.config.clone());
    source.gen_stamp = Some(setup.stamp.clone());
    source.set_blend(setup.blend.clone());
    for name in source.structure_data_names() {
        let Ok(bytes) = std::fs::read(tmp.0.join("data").join(format!("{name}.dat"))) else { continue };
        if let Ok(root) = mc_core::nbt::read_compressed(&bytes) {
            source.load_structure_data(name, root.compound.get_compound("data").unwrap_or(&NbtCompound::new()));
        }
    }
    world.source = Some(Box::new(source));
    world.storage = Some(RegionStorage::new(&tmp.0));
    // (the world's bounds, as the server sets them before its chunks load; this also gives the generator its top)
    world.set_bounds(setup.bounds);
    world.seed_unpinned(saved.seed);

    let full = req.rect();
    let order = load_order(full);
    let mut origins: HashMap<(i32, i32), u8> = HashMap::new();
    let finished = populate_area(&mut world, &order, full, full, live, &mut |mut data, chunk| {
        data.origin = if real.contains(&(data.cx, data.cz)) {
            ORIGIN_REAL
        } else if chunk.gen_blended {
            ORIGIN_BLENDED
        } else {
            ORIGIN_NEW
        };
        origins.insert((data.cx, data.cz), data.origin);
        emit(data);
    });
    if !finished {
        return Ok(None);
    }
    let count = |o: u8| origins.values().filter(|&&v| v == o).count();
    let mut band = 0f32;
    if let Some(ctx) = &setup.blend {
        for (&(cx, cz), _) in origins.iter().filter(|(_, &o)| o == ORIGIN_BLENDED) {
            if let Some(field) = ctx.field(cx, cz) {
                for p in field.points.iter().filter(|p| !p.nearest.is_none()) {
                    band = band.max(p.nearest.distance);
                }
            }
        }
    }
    let stats = Stats { saved: count(ORIGIN_REAL), blended: count(ORIGIN_BLENDED), new: count(ORIGIN_NEW), read: real.len(), band_blocks: band.ceil() as i32, note };
    Ok(Some(Made { stats, origins }))
}

/// The block position on the nearest border between saved and unsaved chunks of a world folder (the middle of the edge between a
/// saved chunk and an unsaved neighbour), from the region file headers only.
pub fn nearest_edge(world_dir: &Path, cx: i32, cz: i32) -> Option<(i32, i32)> {
    let frontier = Frontier::scan_world(world_dir);
    let d = |c: &(i32, i32)| (i64::from(c.0 - cx)).pow(2) + (i64::from(c.1 - cz)).pow(2);
    let edge = |c: &(i32, i32)| [(1, 0), (-1, 0), (0, 1), (0, -1)].into_iter().any(|(dx, dz)| !frontier.contains(c.0 + dx, c.1 + dz));
    let c = frontier.chunks().filter(edge).min_by_key(d)?;
    let (dx, dz) = [(1, 0), (-1, 0), (0, 1), (0, -1)].into_iter().find(|&(dx, dz)| !frontier.contains(c.0 + dx, c.1 + dz))?;
    Some((c.0 * 16 + 8 + dx * 8, c.1 * 16 + 8 + dz * 8))
}

/// The world folder behind a live connection, when the server runs on this PC.
pub fn live_world_dir(picked: &Path, level_name: &str) -> Option<PathBuf> {
    let file = AdminInfo::locate(picked)?;
    let bases: Vec<PathBuf> = [file.parent().and_then(Path::parent), file.parent()].into_iter().flatten().map(Path::to_path_buf).collect();
    bases.iter().flat_map(|b| [b.clone(), b.join(level_name)]).find(|d| d.join("region").is_dir())
}

// ------------------------------------------------------------------------------------------------------------- the job

pub enum BMsg {
    Chunk { epoch: u64, data: Arc<ChunkBlocks> },
    Stage { epoch: u64, text: &'static str },
    Done { epoch: u64, stats: Stats, ms: Duration },
    Failed { epoch: u64, text: String },
}

/// Runs the blend previews on a thread; a newer request cancels the running one (it stops at its next chunk).
pub struct BlendGen {
    tx: mpsc::Sender<BMsg>,
    rx: mpsc::Receiver<BMsg>,
    latest: Arc<AtomicU64>,
    epoch: u64,
    pub running: bool,
    pub stage: &'static str,
    pub failure: Option<String>,
    pub stats: Option<Stats>,
    pub ms: Option<Duration>,
    pub seen: usize,
    pub total: usize,
}

impl BlendGen {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self { tx, rx, latest: Arc::new(AtomicU64::new(0)), epoch: 0, running: false, stage: "", failure: None, stats: None, ms: None, seen: 0, total: 0 }
    }

    pub fn update(&mut self, req: &BlendRequest) {
        self.epoch += 1;
        self.latest.store(self.epoch, Ordering::SeqCst);
        self.running = true;
        self.failure = None;
        self.stats = None;
        self.ms = None;
        self.seen = 0;
        self.total = req.rect().count();
        self.stage = "Reading the saved chunks";
        let (epoch, latest, tx, req) = (self.epoch, self.latest.clone(), self.tx.clone(), req.clone());
        std::thread::Builder::new()
            .name("blend-preview".into())
            .spawn(move || {
                let t0 = Instant::now();
                let alive = || latest.load(Ordering::Relaxed) == epoch;
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    generate(
                        &req,
                        &alive,
                        &mut |text| {
                            let _ = tx.send(BMsg::Stage { epoch, text });
                        },
                        &mut |data| {
                            let _ = tx.send(BMsg::Chunk { epoch, data: Arc::new(data) });
                        },
                    )
                }));
                let msg = match r {
                    Ok(Ok(Some(made))) => BMsg::Done { epoch, stats: made.stats, ms: t0.elapsed() },
                    Ok(Ok(None)) => return,
                    Ok(Err(text)) => BMsg::Failed { epoch, text },
                    Err(e) => BMsg::Failed { epoch, text: e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default() },
                };
                let _ = tx.send(msg);
            })
            .expect("a blend preview thread");
    }

    /// The messages of the current job (older ones are dropped).
    pub fn poll(&mut self) -> Vec<BMsg> {
        let mut out = Vec::new();
        while let Ok(m) = self.rx.try_recv() {
            let e = match &m {
                BMsg::Chunk { epoch, .. } | BMsg::Stage { epoch, .. } | BMsg::Done { epoch, .. } | BMsg::Failed { epoch, .. } => *epoch,
            };
            if e != self.epoch {
                continue;
            }
            match &m {
                BMsg::Chunk { .. } => self.seen += 1,
                BMsg::Stage { text, .. } => self.stage = text,
                BMsg::Done { stats, ms, .. } => {
                    self.stats = Some(stats.clone());
                    self.ms = Some(*ms);
                    self.running = false;
                }
                BMsg::Failed { text, .. } => {
                    self.failure = Some(text.clone());
                    self.running = false;
                }
            }
            out.push(m);
        }
        out
    }

    /// Stops the running job and forgets its results (the mode was switched off).
    pub fn cancel(&mut self) {
        self.epoch += 1;
        self.latest.store(self.epoch, Ordering::SeqCst);
        self.running = false;
    }
}

impl Default for BlendGen {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for BlendGen {
    fn drop(&mut self) {
        self.latest.store(u64::MAX, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests;
