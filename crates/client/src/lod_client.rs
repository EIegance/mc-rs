//! LOD slice L2, the client's side (`docs/extensions/lod/PLAN.md` sections 5 and 9; **not vanilla**, an extension; needs `lod` and the Vulkan
//! renderer): in a single-player world the chunks the client holds and the chunks the save holds become distant-terrain sections in
//! `<game dir>/lodcache/local/<world uid>/`. L3 draws that cache beyond the real chunks (`lod_draw`, `lod_render`, `render_vk::lod`).
//!
//! **The frame thread** only (1) notes which chunks arrived, changed or left, (2) once a tick copies at most [`SNAPSHOTS_PER_TICK`] chunks that have
//! been quiet for a while into plain snapshots (`mc_core::lod_vox::ChunkSnapshot`: a few memcpys, no block entities) and (3) hands them, and a
//! save-import request, to the worker threads of `mc_core::lod_ingest`. Voxelizing, mips, compression and every file access run there. With the
//! setting off, in the Nether, on a server or without Vulkan nothing is created and these hooks are no-ops.

use mc_core::chunk::Chunk;
use mc_core::lod_ingest::{ImportPlan, LodIngest};
use mc_core::lod_seed::SeedInfo;
use mc_core::lod_seed_src::{thread_count_env, SeedSource, SeedStats};
use mc_core::lod_vox::ChunkSnapshot;
use mc_core::world::World;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A chunk that just arrived is voxelized after this much quiet (the client lights it as the neighbours arrive).
pub const LOAD_QUIET: Duration = Duration::from_secs(3);
/// A chunk with a block change is voxelized again after this much quiet (a build or a fight is not re-ingested block by block).
pub const EDIT_QUIET: Duration = Duration::from_secs(5);
/// GP-1 R1: with the full detail ring on, a chunk beyond N - 2 is voxelized again this soon after a block or light change (the distant terrain draws it
/// from there; the changes of the chunks inside stay at [`EDIT_QUIET`]).
pub const RING_EDIT_QUIET: Duration = Duration::from_millis(500);
/// Snapshots the frame thread may copy in one tick (about 10 microseconds each).
pub const SNAPSHOTS_PER_TICK: usize = 4;
/// LOD-FLY-LEAK: the most snapshots waiting for the live worker (each a whole chunk's sections, ~100-300 KB: this caps them at a few tens of MB). Past it
/// the due chunks wait in [`Debounce`] (keys only) and a chunk that unloads with its snapshot unsent is left to the save import / the seed land: a flight
/// at render distance 32 brought chunks faster than the one live worker voxelizes them, and the queue held 80 000 snapshots (21 GB) after 90 minutes.
pub const MAX_LIVE_WAITING: usize = 128;
/// The player moved this many chunks from where the save import was planned: plan it again.
pub const REPLAN_CHUNKS: i32 = 24;
/// The save import reaches this far past the LOD distance (chunks).
pub const IMPORT_MARGIN: i32 = 32;
/// SEEDGEN-LOD: the seed workers make nothing for this long after the cache opened (a join or a dimension change: the real chunks come first).
pub const SEED_PAUSE: Duration = Duration::from_secs(3);
/// SEEDGEN-LOD: the most nodes the view is asked for at a time.
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
pub const SEED_ASKS: usize = 256;
/// V2-2: the most nodes listed at a time (the queue is replaced every few ticks: a few thousand entries are cheap).
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
pub const SEED_ASKS_V22: usize = 1500;

/// Where a single-player world lives.
#[derive(Clone, Debug)]
pub struct LodSite {
    pub game_dir: PathBuf,
    /// The world's folder (`saves/<name>`).
    pub save_dir: PathBuf,
}

/// Chunks waiting to be ingested, each with the moment it is due; a later note moves the moment back.
#[derive(Default)]
pub struct Debounce {
    due: HashMap<(i32, i32), Instant>,
}

impl Debounce {
    pub fn touch(&mut self, key: (i32, i32), due: Instant) {
        self.due.insert(key, due);
    }

    pub fn forget(&mut self, key: (i32, i32)) {
        self.due.remove(&key);
    }

    pub fn len(&self) -> usize {
        self.due.len()
    }

    /// The chunks waiting.
    pub fn keys(&self) -> Vec<(i32, i32)> {
        self.due.keys().copied().collect()
    }

    /// Up to `max` chunks whose moment has come, nearest to `center` first; they leave the set.
    pub fn take_due(&mut self, now: Instant, max: usize, center: (i32, i32)) -> Vec<(i32, i32)> {
        let mut ready: Vec<(i64, (i32, i32))> =
            self.due.iter().filter(|(_, &t)| t <= now).map(|(&k, _)| (dist2(k, center), k)).collect();
        if ready.is_empty() {
            return Vec::new();
        }
        ready.sort_unstable();
        ready.truncate(max);
        let keys: Vec<(i32, i32)> = ready.into_iter().map(|(_, k)| k).collect();
        for k in &keys {
            self.due.remove(k);
        }
        keys
    }
}

fn dist2(a: (i32, i32), b: (i32, i32)) -> i64 {
    let (dx, dz) = ((a.0 - b.0) as i64, (a.1 - b.1) as i64);
    dx * dx + dz * dz
}

/// The folder of a world's cache: `<game dir>/lodcache/local/<folder>-<id>`. The id lives in the save (`lod-world-id.txt`: the folder name, then
/// 16 hex digits) so that a world deleted and made again under the same name starts with an empty cache, and a copied folder gets its own.
pub fn cache_root(site: &LodSite) -> PathBuf {
    let folder = site.save_dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "world".into());
    let file = site.save_dir.join("lod-world-id.txt");
    let known = std::fs::read_to_string(&file).ok().and_then(|t| {
        let mut l = t.lines();
        let (name, id) = (l.next()?.trim().to_string(), l.next()?.trim().to_string());
        (name == folder && id.len() == 16 && id.chars().all(|c| c.is_ascii_hexdigit())).then_some(id)
    });
    let id = known.unwrap_or_else(|| {
        let id = format!("{:016x}", rand::random::<u64>());
        if std::fs::write(&file, format!("{folder}\n{id}\n")).is_err() {
            // (L7: a save the game cannot write to would get a new random folder on every open: a full rebuild each time; the id comes from the save's place and seed instead)
            return stable_id(site);
        }
        id
    });
    mc_lod::key::client_cache_dir(&site.game_dir, "local", &format!("{folder}-{id}"))
}

/// L7: an id for a save whose `lod-world-id.txt` cannot be written: the same on every open (the canonical folder of the save and its seed stand for "this world"; a copy
/// elsewhere differs).
fn stable_id(site: &LodSite) -> String {
    let path = std::fs::canonicalize(&site.save_dir).unwrap_or_else(|_| site.save_dir.clone());
    let seed = SeedInfo::from_save(&site.save_dir).map_or(0, |i| i.seed);
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in format!("{}|{seed}", path.display()).bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// The region folder of a dimension in a save (`None`: LOD does not cover the dimension; the Nether has a ceiling and thick fog).
pub fn region_dir(save_dir: &Path, dimension: i32) -> Option<PathBuf> {
    match dimension {
        0 => Some(save_dir.join("region")),
        1 => Some(save_dir.join("DIM1").join("region")),
        _ => None,
    }
}

/// What [`LodClient::start_remote`] needs.
pub struct RemoteStart<'a> {
    pub game_dir: &'a Path,
    pub server_key: &'a str,
    pub world_key: &'a str,
    pub dimension: i32,
    pub has_sky: bool,
    pub distance_chunks: u32,
    pub cache_mb: u32,
    /// The server's answer to the Hello (`None`: it has no LOD service).
    pub caps: Option<crate::lod_remote::Caps>,
    /// Without `caps`: start the client-built cache empty (the first start of a connection; a cache built from the chunks of one connection only: another
    /// world on the same address must not inherit it). Later starts of the same connection (a dimension round trip, LOD off and on) keep it.
    /// Ignored when `seed_wire` names the world.
    pub wipe: bool,
    /// Without `caps`: the server's generator message (`MCRS|Gen`) when it sent one. It names the world (seed, bounds, config): the client-built cache is then
    /// kept on disk per server and world (`client-built-<lineage>`) and found again on the next connection, never wiped (LOD keep-cache). `None`: the world
    /// cannot be told from another one on the same address, the cache starts empty once per connection as before.
    pub seed_wire: Option<std::sync::Arc<Vec<u8>>>,
}

/// The store's budget deletes the region files within this many regions (512 blocks) of the player last.
pub const PROTECT_REGIONS: i32 = 2;

/// The folder name of the client-built cache of the world a server's `MCRS|Gen` message describes: `client-built-<world>` (the seed and the bounds; not the generator
/// config or the sampler version: a changed config wipes the seed-made sections inside the folder, a newer sampler replaces them lazily, and the real sections stay).
/// `None` for a message that does not decode.
#[cfg(test)]
pub fn client_built_world_key(wire: &[u8]) -> Option<String> {
    SeedInfo::from_wire(wire).map(|i| format!("client-built-{:016x}", i.world64()))
}

/// SESSION-AUDIT 1115: a cache being opened on a thread of its own ([`LodClient::open`], [`LodClient::open_remote`]); the game thread polls it each tick.
pub struct LodOpening {
    rx: std::sync::mpsc::Receiver<std::io::Result<LodIngest>>,
    root: PathBuf,
    dimension: i32,
    build: Option<Box<dyn FnOnce(LodIngest) -> LodClient + Send>>,
}

/// The state of a [`LodOpening`].
pub enum OpenPoll {
    Waiting,
    /// The cache could not be opened (reported once; the caller starts again later or not at all).
    Failed,
    Ready(Box<LodClient>),
}

impl LodOpening {
    pub fn dimension(&self) -> i32 {
        self.dimension
    }

    pub fn poll(&mut self) -> OpenPoll {
        match self.rx.try_recv() {
            Ok(Ok(ingest)) => match self.build.take() {
                Some(b) => OpenPoll::Ready(Box::new(b(ingest))),
                None => OpenPoll::Failed,
            },
            Ok(Err(e)) => {
                eprintln!("[lod] the terrain cache {} could not be opened: {e}", self.root.display());
                OpenPoll::Failed
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => OpenPoll::Waiting,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => OpenPoll::Failed,
        }
    }
}

type Build = Box<dyn FnOnce(LodIngest) -> LodClient + Send>;

/// The world64 of the wire a keyed cache was opened for (set by the opening thread before the cache is handed over; LOD cache fix L6).
type Lineage = std::sync::Arc<std::sync::Mutex<Option<u64>>>;

/// LOD-SERVER-CACHE: a server fills the cache over `MCRS|Lod` (see `lod_remote`).
struct RemoteLink {
    session: crate::lod_remote::Session,
    caps: crate::lod_remote::Caps,
    age: u32,
}

/// SEEDGEN-LOD: the workers that make the distant terrain the client has no data for from the world's seed.
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
struct SeedLink {
    src: SeedSource,
    /// The `lod_seed_threads` word the source was started with (0 = Auto).
    setting: u32,
    /// V2-7: the `lod_seed_populate` setting the source was started with.
    populate: bool,
    /// The `seed_gen` of the info the source was made from (L4: a new generator message ends it).
    made_from: u64,
    age: u32,
    /// The first moment the view had nodes for the source (the debug line of the fill time).
    busy_since: Option<Instant>,
    /// LOD-ORDER (user 2026-11-25, "quick land, then details"): the near nodes (level 0 and 1) the source made as the quick statistical land; their populated version
    /// is asked next, and replaces the quick land when it is there (only with a populating source).
    quick_done: std::collections::HashSet<(u8, i32, i32)>,
    /// LOD-ORDER (`MC_LOD_LOG`): when the source started, and the seconds each ring was first all seeded (the fill line).
    started: Instant,
    ring_done: Vec<Option<f64>>,
}

/// SEEDGEN-LOD: the seed's work that runs off the frame thread: reading the save's seed and config, making the source (the generator is built there), and the sources that
/// end. The threads that can write to the cache are joined when the cache closes (`LodClient::drop`), so a quick rejoin cannot open it beside them.
#[derive(Default)]
struct SeedAsync {
    /// The save's seed info being read.
    info: Option<std::sync::mpsc::Receiver<Option<SeedInfo>>>,
    /// A source being made.
    start: Option<SeedStart>,
    /// Retired sources ending, and finished starts.
    retiring: Vec<std::thread::JoinHandle<()>>,
}

struct SeedStart {
    rx: std::sync::mpsc::Receiver<Option<SeedSource>>,
    /// The `seed_gen` of the info it is made from.
    made_from: u64,
    /// The `lod_seed_threads` word it is made for.
    setting: u32,
    /// V2-7: the `lod_seed_populate` setting it is made for.
    populate: bool,
    handle: std::thread::JoinHandle<()>,
}

pub struct LodClient {
    ingest: Option<LodIngest>,
    seed_async: SeedAsync,
    /// SEEDGEN-LOD: what the sampler needs (single player: the save's seed and config; a server: slice S3), and the source while it runs.
    seed_info: Option<SeedInfo>,
    seed: Option<SeedLink>,
    /// L4: the id of the server's generator message `seed_info` was read from (0: none; single player reads the save), and how many `seed_info`s arrived (a running
    /// source made from an older one ends).
    seed_wire_id: u64,
    seed_gen: u64,
    /// WORLDGEN-FIX-A: the `seed_gen` whose stamps are not all here yet (the source starts when they are; logged once per message).
    seed_stamp_wait: u64,
    /// V2-7: the setting `lod_seed_populate` ([`LodClient::set_seed_populate`]), and whether the near nodes must be asked again once its source runs.
    seed_populate: bool,
    reseed_near: bool,
    dim: i32,
    has_sky: bool,
    /// The save to import (single player); None on a server.
    region_dir: Option<PathBuf>,
    /// Chunks the client holds feed the cache (single player, and a server without LOD service: the client builds its own); false while a server fills it.
    live: bool,
    remote: Option<RemoteLink>,
    pending: Debounce,
    /// Where (and the LOD distance) the save import was last planned.
    planned: Option<(i32, i32)>,
    distance: i32,
    cache_mb: u32,
    /// GP-1 R1: N (chunks) of the full detail ring while it is on, and the player's chunk of the last tick.
    ring: Option<i32>,
    center: (i32, i32),
    /// The region the store's budget protection was last set around (`(dimension, x, z)`).
    protected_at: Option<(i8, i32, i32)>,
    /// The cache is the client-built one of the world the server's `MCRS|Gen` named (a folder per lineage): the lineage of the first generator message the client
    /// read, and whether a later one names another world (the folder is then the old world's: the game reopens the cache at the new one).
    keyed: bool,
    keyed_lineage: Option<u64>,
    reopen: bool,
    /// Snapshots handed to the workers (the debug line).
    pub submitted: u64,
    /// LOD-FLY-LEAK: snapshots of unloading chunks not handed over because [`MAX_LIVE_WAITING`] were waiting (the debug line).
    pub dropped: u64,
    /// L3: the drawing side (the view that picks and meshes sections, and the renderer's pass); None without the Vulkan terrain.
    #[cfg(feature = "vulkan")]
    draw: Option<crate::lod_draw::LodDraw>,
    /// The cache's change notes the drawing side has not seen.
    #[cfg(feature = "vulkan")]
    changed: Vec<mc_lod::SectionKey>,
    /// What each of `changed` can reach of its neighbours (`LodIngest::take_changed_reach`).
    #[cfg(feature = "vulkan")]
    reach: Vec<(mc_lod::SectionKey, u8)>,
    #[cfg(feature = "vulkan")]
    draw_wait: u32,
}

impl LodClient {
    /// Opens the cache of the world and starts the workers; `None` when the dimension is not covered or the cache cannot be opened (logged once).
    #[cfg(test)]
    pub fn start(site: &LodSite, dimension: i32, has_sky: bool, distance_chunks: u32, cache_mb: u32) -> Option<LodClient> {
        let (root, build) = Self::local_plan(site, dimension, has_sky, distance_chunks, cache_mb)?;
        match LodIngest::open(&root, cache_mb as u64 * 1024 * 1024, mc_lod::DEFAULT_TOP_LEVEL) {
            Ok(ingest) => Some(build(ingest)),
            Err(e) => {
                eprintln!("[lod] the terrain cache {} could not be opened: {e}", root.display());
                None
            }
        }
    }

    /// [`LodClient::start`] with the cache opened on a thread of its own (the game thread never waits for the close of the previous cache or the scan of
    /// its files; SESSION-AUDIT 1115). `None`: the dimension is not covered or no thread.
    pub fn open(site: &LodSite, dimension: i32, has_sky: bool, distance_chunks: u32, cache_mb: u32) -> Option<LodOpening> {
        let (root, build) = Self::local_plan(site, dimension, has_sky, distance_chunks, cache_mb)?;
        Self::spawn_open(root, cache_mb, dimension, false, build)
    }

    fn spawn_open(root: PathBuf, cache_mb: u32, dimension: i32, wipe: bool, build: Build) -> Option<LodOpening> {
        crate::net_client::chunks::tap_clear(); // (a new LOD client: nothing of the old one's watching is left)
        // (the launcher's prune goes by when a cache was last opened; after the wipe, which would delete the mark with the folder)
        let marked = root.clone();
        let _ = std::thread::Builder::new().name("lod-cache-used".into()).spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            if marked.is_dir() {
                mc_core::lod_cache_admin::touch_used(&marked);
                // (a game not started by the launcher keeps the total in bounds too: `lodcache/<server>/<world>`, the oldest folders go first)
                if let Some(root) = marked.parent().and_then(Path::parent) {
                    mc_core::lod_cache_admin::prune_to_total(root, mc_core::lod_cache_admin::TOTAL_CAP_BYTES);
                }
            }
        });
        let rx = LodIngest::open_in_background(root.clone(), cache_mb as u64 * 1024 * 1024, mc_lod::DEFAULT_TOP_LEVEL, wipe)?;
        Some(LodOpening { rx, root, dimension, build: Some(build) })
    }

    fn local_plan(site: &LodSite, dimension: i32, has_sky: bool, distance_chunks: u32, cache_mb: u32) -> Option<(PathBuf, Build)> {
        let region_dir = region_dir(&site.save_dir, dimension)?;
        let root = cache_root(site);
        let build: Build = Box::new(move |ingest| LodClient {
            #[cfg(feature = "vulkan")]
            draw: crate::lod_draw::LodDraw::start(ingest.store_handle()),
            #[cfg(feature = "vulkan")]
            changed: Vec::new(),
            #[cfg(feature = "vulkan")]
            reach: Vec::new(),
            #[cfg(feature = "vulkan")]
            draw_wait: 0,
            ingest: Some(ingest),
            seed_info: None,
            seed_async: SeedAsync::default(),
            seed: None,
            seed_wire_id: 0,
            seed_gen: 0,
            seed_stamp_wait: 0,
            seed_populate: true,
            reseed_near: false,
            dim: dimension,
            has_sky,
            region_dir: Some(region_dir),
            live: true,
            remote: None,
            pending: Debounce::default(),
            planned: None,
            distance: distance_chunks as i32,
            cache_mb,
            ring: None,
            center: (0, 0),
            protected_at: None,
            keyed: false,
            keyed_lineage: None,
            reopen: false,
            submitted: 0,
            dropped: 0,
        });
        Some((root, build))
    }

    /// LOD-SERVER-CACHE: the cache of a server (`lodcache/<server>/<world>`). With `caps` (the server answered the Hello) the server fills it and the client
    /// ingests nothing of its own; without (the server has no LOD service) the client builds its own from the chunks it holds, like single player does but
    /// without a save to import. `None` when the dimension is not covered or the cache cannot be opened.
    #[cfg(test)]
    pub fn start_remote(a: RemoteStart<'_>) -> Option<LodClient> {
        let (root, cache_mb, wipe, build, _) = Self::remote_plan(a)?;
        if wipe {
            let _ = std::fs::remove_dir_all(&root);
        }
        match LodIngest::open(&root, cache_mb as u64 * 1024 * 1024, mc_lod::DEFAULT_TOP_LEVEL) {
            Ok(ingest) => Some(build(ingest)),
            Err(e) => {
                eprintln!("[lod] the terrain cache {} could not be opened: {e}", root.display());
                None
            }
        }
    }

    /// [`LodClient::start_remote`] with the wipe (when asked for) and the opening of the cache on a thread of its own, in that order, after the close of the
    /// previous ingest of the root (SESSION-AUDIT 1115). `None`: the dimension is not covered or no thread.
    pub fn open_remote(a: RemoteStart<'_>) -> Option<LodOpening> {
        let dimension = a.dimension;
        let wire = a.seed_wire.clone().filter(|_| a.caps.is_none());
        let (root, cache_mb, wipe, build, lineage) = Self::remote_plan(a)?;
        match wire {
            Some(w) => Self::spawn_open_keyed(root, w, cache_mb, dimension, wipe, build, lineage),
            None => Self::spawn_open(root, cache_mb, dimension, wipe, build),
        }
    }

    /// The root of the client-built cache of the world `wire` describes (and `false`: no wipe), made from `default_root` (`lodcache/<server>/client-built`); the
    /// default root and `wipe` when the message does not decode. The folder is marked as used now (the launcher prunes the ones not used for a while).
    /// Also the world64 the folder was named by (`None` with the default root): the lineage of the opening wire (LOD cache fix L6).
    fn keyed_root(default_root: &Path, wire: &[u8], wipe: bool) -> (PathBuf, bool, Option<u64>) {
        let (Some(info), Some(server_dir)) = (SeedInfo::from_wire(wire), default_root.parent()) else { return (default_root.to_path_buf(), wipe, None) };
        let world64 = info.world64();
        let root = server_dir.join(format!("client-built-{world64:016x}"));
        mc_core::lod_cache_admin::touch_used(&root);
        // (audit 1124 S6: a server that changes its world id at every join does not collect a cache folder each time)
        if let Some(lodcache) = server_dir.parent() {
            mc_core::lod_cache_admin::trim_keyed_folders(lodcache, server_dir, mc_core::lod_cache_admin::KEYED_FOLDERS_PER_SERVER, &root);
        }
        (root, false, Some(world64))
    }

    /// [`LodClient::spawn_open`] for a cache named by the server's world: the message is decoded (a config is parsed) and the folder chosen on a thread of its own.
    fn spawn_open_keyed(default_root: PathBuf, wire: std::sync::Arc<Vec<u8>>, cache_mb: u32, dimension: i32, wipe: bool, build: Build, lineage: Lineage) -> Option<LodOpening> {
        crate::net_client::chunks::tap_clear();
        let (tx, rx) = std::sync::mpsc::channel();
        let shown = default_root.clone();
        std::thread::Builder::new()
            .name("lod-cache-key".into())
            .spawn(move || {
                let (root, wipe, world64) = Self::keyed_root(&default_root, &wire, wipe);
                // (L6: the folder belongs to the world of THIS wire, whatever message the game reads while the cache opens)
                *lineage.lock().unwrap_or_else(|e| e.into_inner()) = world64;
                let r = match LodIngest::open_in_background(root, cache_mb as u64 * 1024 * 1024, mc_lod::DEFAULT_TOP_LEVEL, wipe) {
                    Some(rx) => rx.recv().unwrap_or_else(|_| Err(std::io::Error::other("the cache thread ended"))),
                    None => Err(std::io::Error::other("no thread for the cache")),
                };
                let _ = tx.send(r);
            })
            .ok()?;
        Some(LodOpening { rx, root: shown, dimension, build: Some(build) })
    }

    fn remote_plan(a: RemoteStart<'_>) -> Option<(PathBuf, u32, bool, Build, Lineage)> {
        let RemoteStart { game_dir, server_key, world_key, dimension, has_sky, distance_chunks, cache_mb, caps, wipe, seed_wire } = a;
        let keyed = caps.is_none() && seed_wire.is_some();
        region_dir(Path::new(""), dimension)?;
        let root = mc_lod::key::client_cache_dir(game_dir, server_key, world_key);
        let lineage: Lineage = std::sync::Arc::new(std::sync::Mutex::new(None));
        let lineage_in = lineage.clone();
        let build: Build = Box::new(move |ingest| {
            #[cfg_attr(not(feature = "vulkan"), allow(unused_mut))]
            let mut c = LodClient {
                #[cfg(feature = "vulkan")]
                draw: crate::lod_draw::LodDraw::start(ingest.store_handle()),
                #[cfg(feature = "vulkan")]
                changed: Vec::new(),
                #[cfg(feature = "vulkan")]
                reach: Vec::new(),
                #[cfg(feature = "vulkan")]
                draw_wait: 0,
                ingest: Some(ingest),
                seed_info: None,
                seed_async: SeedAsync::default(),
                seed: None,
                seed_wire_id: 0,
                seed_gen: 0,
            seed_stamp_wait: 0,
            seed_populate: true,
            reseed_near: false,
                dim: dimension,
                has_sky,
                region_dir: None,
                live: caps.is_none(),
                remote: caps.map(|caps| RemoteLink { session: crate::lod_remote::Session::new(dimension as i8), caps, age: 0 }),
                pending: Debounce::default(),
                planned: None,
                distance: distance_chunks as i32,
                cache_mb,
                ring: None,
                center: (0, 0),
                protected_at: None,
                keyed,
                keyed_lineage: *lineage_in.lock().unwrap_or_else(|e| e.into_inner()),
                reopen: false,
                submitted: 0,
                dropped: 0,
            };
            #[cfg(feature = "vulkan")]
            if let Some(d) = c.draw.as_mut() {
                d.gate(c.remote.is_some());
            }
            c
        });
        Some((root, cache_mb, wipe && caps.is_none(), build, lineage))
    }

    /// SEEDGEN-LOD: reads the save's seed and generator config (single player) on a thread of its own: it opens the save and the worldgen store, which must not hold a frame.
    /// [`LodClient::apply_seed`] takes the answer when it is there; until then the world is "not known yet".
    pub fn set_seed_save(&mut self, save_dir: PathBuf) {
        self.seed_info = None;
        let (tx, rx) = std::sync::mpsc::channel();
        if std::thread::Builder::new().name("lod-seed-info".into()).spawn(move || drop(tx.send(SeedInfo::from_save(&save_dir)))).is_ok() {
            self.seed_async.info = Some(rx);
        }
    }

    /// L4: the server's generator message (`MCRS|Gen`), read on a thread of its own (a config is parsed: not on the frame thread). `id` numbers the message (the
    /// game keeps the newest and offers it to every client it opens; one already offered is not read again). The source restarts when the world's generator changed.
    pub fn offer_seed_wire(&mut self, id: u64, bytes: &std::sync::Arc<Vec<u8>>) {
        if self.seed_wire_id == id {
            return;
        }
        self.seed_wire_id = id;
        self.seed_info = None;
        let (tx, rx) = std::sync::mpsc::channel();
        let bytes = bytes.clone();
        if std::thread::Builder::new()
            .name("lod-seed-info".into())
            .spawn(move || {
                let info = SeedInfo::from_wire(&bytes);
                if info.is_none() {
                    eprintln!("[lod] the server's generator message is not one this client can use (another version, or damaged): no terrain from the seed");
                }
                drop(tx.send(info));
            })
            .is_ok()
        {
            self.seed_async.info = Some(rx);
        }
    }

    /// Ends the source `old` on a thread of its own (ending the workers waits for the node that runs); the cache's close waits for that thread.
    fn retire_seed(&mut self, old: SeedLink) {
        if let Ok(h) = std::thread::Builder::new().name("lod-seed-close".into()).spawn(move || drop(old)) {
            self.seed_async.retiring.push(h);
        }
    }

    /// SEEDGEN-LOD: the settings `lod_seed` (already ANDed with `lod`) and `lod_seed_threads` (0 = Auto), once a second: starts, restarts or ends the source.
    /// Only the overworld of a world the client knows the seed of, and never while a server fills the cache. Nothing here waits: the save is read, the source made
    /// (its generator built, its config hashed) and the old one ended on helper threads, and the answers are taken on a later call.
    /// The server's generator changed to another world (seed, bounds or config) while this client-built cache, kept per world, is open: the game closes it and opens
    /// the one of the new world (LOD keep-cache; the sections of this connection would otherwise be orphaned in the old world's folder).
    pub fn needs_reopen(&self) -> bool {
        self.reopen
    }

    /// V2-7: the setting `lod_seed_populate` (live): read by the next [`LodClient::apply_seed`], which restarts the source when it changed; the near nodes already
    /// answered are then asked again (what is drawn stays until the new land arrives).
    pub fn set_seed_populate(&mut self, on: bool) {
        if self.seed_populate != on {
            self.seed_populate = on;
            self.reseed_near = true;
        }
    }

    pub fn apply_seed(&mut self, enabled: bool, threads_setting: u32) {
        let populate = self.seed_populate;
        self.seed_async.retiring.retain(|h| !h.is_finished());
        if let Some(rx) = self.seed_async.info.as_ref() {
            match rx.try_recv() {
                Ok(info) => {
                    // (a keyed cache belongs to the world of the first message; a later one that names another world ends it: see `needs_reopen`)
                    if self.keyed {
                        if let Some(l) = info.as_ref().map(|i| i.world64()) {
                            match self.keyed_lineage {
                                None => self.keyed_lineage = Some(l),
                                Some(k) if k != l => self.reopen = true,
                                _ => {}
                            }
                        }
                    }
                    self.seed_info = info;
                    self.seed_gen += 1;
                    self.seed_async.info = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.seed_async.info = None,
            }
        }
        let want = enabled && self.dim == 0 && !self.is_server_fed() && self.seed_info.is_some() && self.ingest.is_some();
        let running = self.seed.as_ref().map(|s| s.setting);
        let stale = self.seed.as_ref().is_some_and(|s| s.made_from != self.seed_gen);
        let other_pop = self.seed.as_ref().is_some_and(|s| s.populate != populate);
        if !want || stale || other_pop || running.is_some_and(|r| r != threads_setting) {
            if let Some(old) = self.seed.take() {
                self.retire_seed(old);
            }
        }
        // (a start that is no longer wanted: its receiver goes, and the thread drops the source it made)
        if !want || self.seed_async.start.as_ref().is_some_and(|s| s.setting != threads_setting || s.populate != populate || s.made_from != self.seed_gen) {
            if let Some(st) = self.seed_async.start.take() {
                drop(st.rx);
                self.seed_async.retiring.push(st.handle);
            }
        }
        if let Some(st) = self.seed_async.start.as_ref() {
            let got = match st.rx.try_recv() {
                Ok(r) => Some(r),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(None),
            };
            if let Some(result) = got {
                let st = self.seed_async.start.take().expect("a start");
                let (setting, made_from, populate) = (st.setting, st.made_from, st.populate);
                self.seed_async.retiring.push(st.handle);
                match result {
                    Some(src) => {
                        eprintln!("[lod] terrain from the seed: {} worker threads", src.threads());
                        self.seed = Some(SeedLink { src, setting, populate, made_from, age: 0, busy_since: None, quick_done: Default::default(), started: Instant::now(), ring_done: Vec::new() });
                    }
                    None => {
                        eprintln!("[lod] terrain from the seed: this world's generator is not supported yet");
                        self.seed_info = None;
                    }
                }
            }
        }
        // (WORLDGEN-FIX-A: a world whose config refers to stamps this client does not have yet (the pack's `MCRS|Content` may still be arriving, or the server is
        // older and sends none) makes nothing from the seed until all are in the library: terrain without them would differ from the server's chunks. Retried every call.)
        let stamps_wait = want && self.seed.is_none() && self.seed_async.start.is_none() && self.seed_info.as_ref().is_some_and(|i| {
            let missing = i.missing_stamps();
            if !missing.is_empty() && self.seed_stamp_wait != self.seed_gen {
                self.seed_stamp_wait = self.seed_gen;
                eprintln!("[lod] terrain from the seed waits for {} stamp(s) of the world's generator ({})", missing.len(), missing.iter().map(|r| r.name.as_str()).collect::<Vec<_>>().join(", "));
            }
            !missing.is_empty()
        });
        if want && !stamps_wait && self.seed.is_none() && self.seed_async.start.is_none() {
            let (Some(info), Some(ingest)) = (self.seed_info.clone(), self.ingest.as_ref()) else { return };
            let sink = ingest.seed_sink();
            sink.set_has_save(self.region_dir.is_some());
            let logical = std::thread::available_parallelism().map_or(1, |n| n.get());
            let threads = thread_count_env(threads_setting, logical, std::env::var("MC_LOD_SEED_THREADS").ok().as_deref());
            let (tx, rx) = std::sync::mpsc::channel();
            // (`supported()` builds a generator and `stamp()` formats the whole config: both inside `start`, on this thread)
            if let Ok(handle) = std::thread::Builder::new().name("lod-seed-start".into()).spawn(move || drop(tx.send(SeedSource::start_with(info, sink, threads, SEED_PAUSE, populate)))) {
                self.seed_async.start = Some(SeedStart { rx, setting: threads_setting, populate, made_from: self.seed_gen, handle });
            }
        }
        #[cfg(feature = "vulkan")]
        {
            let gated = self.remote.is_some() || self.seed.is_some();
            if let Some(d) = self.draw.as_mut() {
                d.gate(gated);
            }
        }
    }

    pub fn seed_stats(&self) -> Option<SeedStats> {
        self.seed.as_ref().map(|s| s.src.stats())
    }

    /// SEEDGEN-LOD, once a tick after [`LodClient::draw_tick`]: tells the view which nodes the workers answered and, every few ticks, hands them the nodes the view
    /// wants (coarse levels first, then the nearest). The frame thread does hash-map bookkeeping and one queue swap; the generating runs on the workers.
    #[cfg(feature = "vulkan")]
    pub fn seed_tick(&mut self) {
        // (V2-2: the horizon field is made from the same seed as the terrain, and follows its source)
        let hgen = self.seed.as_ref().map(|s| s.made_from);
        if let Some(d) = self.draw.as_mut() {
            d.sync_horizon_seed(hgen, &self.seed_info);
        }
        let (Some(s), Some(ingest), Some(d)) = (self.seed.as_mut(), self.ingest.as_ref(), self.draw.as_mut()) else { return };
        // (V2-7: the near seed land changed its making and the source of the new setting runs: the answered near nodes are asked again)
        if self.reseed_near && s.populate == self.seed_populate {
            self.reseed_near = false;
            d.restale_near();
        }
        // (V2-2: while the player is underground the refine goes on with one worker: the game comes first)
        let limit = if d.underground() { 1 } else { s.src.threads() };
        if s.src.limit() != limit {
            s.src.set_limit(limit);
        }
        // (LOD-ORDER: a source that populates makes a near node as the quick land first: its landing asks the populated version next, which replaces the quick land
        // when it is there; the node stays drawn meanwhile (the stale rule))
        let two_phase = s.src.populates() && crate::lod_render::v22();
        for (dim, level, x, z) in ingest.take_remote_done() {
            if dim == 0 {
                d.node_landed((level, x, z));
                if two_phase && level <= 1 && s.quick_done.insert((level, x, z)) {
                    d.node_stale((level, x, z));
                }
            }
        }
        s.age = s.age.wrapping_add(1);
        // (V2-2: every 8 ticks: the ordering of a longer list costs more, and 0.4 s of lateness does not show)
        if !s.age.is_multiple_of(if crate::lod_render::v22() { 8 } else { 4 }) {
            return;
        }
        // (V2-2: more nodes are listed, so what is seen can come before coarse hidden land; the order is the view's. LOD-ORDER: the whole plan is ordered, ring by ring,
        // then cut to the cap: before, the first 1500 in the plan's pyramid order went first, the coarsest levels of the whole view before the near ring)
        let asks = if crate::lod_render::v22() { SEED_ASKS_V22 } else { SEED_ASKS };
        let c = self.center;
        if std::env::var_os("MC_LOD_LOG").is_some() {
            let fill = d.ring_fill();
            s.ring_done.resize(fill.len(), None);
            let t = s.started.elapsed().as_secs_f64();
            for (k, &(have, total)) in fill.iter().enumerate() {
                if s.ring_done[k].is_none() && have == total && total > 0 {
                    s.ring_done[k] = Some(t);
                    eprintln!("[lod-order] ring {k} seeded ({total} nodes) at {t:.1} s");
                }
            }
            if s.age.is_multiple_of(160) {
                let st = d.stats();
                let line: Vec<String> = fill.iter().map(|(h, n)| format!("{h}/{n}")).collect();
                eprintln!(
                    "[lod-order] t {t:.0} s: rings {} | fallback leaves {} (in view {}) | resident {} | mesh jobs {} uploads {} disk hits {} misses {} (stale {}: own {} nb {}) deferred {} | results same {} unchanged {} dropped {} replaced {}",
                    line.join(" "),
                    st.fallback_leaves,
                    st.fallback_view,
                    st.resident,
                    st.mesh_jobs,
                    st.uploads,
                    st.disk_hits,
                    st.disk_misses,
                    st.disk_stale,
                    st.disk_stale_own,
                    st.disk_stale_nb,
                    st.deferred_total,
                    st.res_same,
                    st.res_unchanged,
                    st.res_dropped,
                    st.res_replaced
                );
            }
        }
        let items = d.seed_asks(c, asks, two_phase.then_some(&s.quick_done));
        let nodes: Vec<(u8, i32, i32)> = items.iter().map(|i| i.0).collect();
        if nodes.is_empty() {
            if let Some(t) = s.busy_since.take() {
                if s.src.idle() && std::env::var_os("MC_LOD_LOG").is_some() {
                    let st = s.src.stats();
                    eprintln!(
                        "[lod-seed] filled: {} nodes made, {} skipped in {:.1} s wall, {:.1} s of generating on {} threads",
                        st.made,
                        st.skipped,
                        t.elapsed().as_secs_f64(),
                        st.gen_ns as f64 / 1e9,
                        st.threads
                    );
                    let per_level: Vec<String> = st
                        .by_level
                        .iter()
                        .enumerate()
                        .filter(|(_, (n, _))| *n > 0)
                        .map(|(l, (n, ns))| format!("L{l} {n} nodes {:.3} ms/column", *ns as f64 / 1e6 / *n as f64 / ((2u64 << l) * (2u64 << l)) as f64))
                        .collect();
                    eprintln!("[lod-seed] cost: {}", per_level.join(", "));
                }
            }
        } else {
            s.busy_since.get_or_insert_with(Instant::now);
        }
        s.src.want_modes(&items);
    }

    /// A server fills the cache.
    pub fn is_server_fed(&self) -> bool {
        self.remote.is_some()
    }

    /// The farthest distance (chunks) the server serves (`None`: no server service).
    pub fn server_cap(&self) -> Option<u32> {
        self.remote.as_ref().map(|r| r.caps.max_distance_chunks as u32)
    }

    pub fn remote_stats(&self) -> Option<crate::lod_remote::Stats> {
        self.remote.as_ref().map(|r| r.session.stats)
    }

    /// A message of the server's `MCRS|Lod`: sections go to the cache's worker, announced changes are asked for again. Returns new capabilities when the message was a
    /// `Caps` (the server answered a later Hello).
    pub fn remote_message(&mut self, data: &[u8]) -> Option<crate::lod_remote::Caps> {
        use crate::lod_remote::Inbound;
        let r = self.remote.as_mut()?;
        match r.session.message(data) {
            Inbound::Caps(c) => {
                r.caps = c;
                return Some(c);
            }
            Inbound::Items(items) => {
                if let Some(i) = &self.ingest {
                    i.submit_remote(items);
                }
            }
            Inbound::Dirty(nodes) => {
                #[cfg(feature = "vulkan")]
                if let Some(d) = self.draw.as_mut() {
                    for n in nodes {
                        d.node_stale(n);
                    }
                }
                #[cfg(not(feature = "vulkan"))]
                let _ = nodes;
            }
            Inbound::Nothing => {}
        }
        None
    }

    /// Once a tick after [`LodClient::draw_tick`] while a server fills the cache: tells the view which answers landed and returns the `Want` messages to send.
    pub fn remote_tick(&mut self, now: Instant) -> Vec<Vec<u8>> {
        let (Some(r), Some(ingest)) = (self.remote.as_mut(), self.ingest.as_ref()) else { return Vec::new() };
        let done = ingest.take_remote_done();
        r.age = r.age.wrapping_add(1);
        #[cfg(feature = "vulkan")]
        {
            let Some(d) = self.draw.as_mut() else { return Vec::new() };
            for (dim, level, x, z) in done {
                if dim == r.session.dim() {
                    d.node_landed((level, x, z));
                }
            }
            if r.age.is_multiple_of(4) {
                r.session.purge(now);
                // (LOD-MEM-E: the whole unanswered plan in the view's priority order (seen and near first); the session cancels the asks that fell out of the
                // first of it and asks the first ones it has not asked)
                let center = self.center;
                let plan = d.asks(&|_| false, usize::MAX);
                if plan.is_empty() && r.session.in_flight() == 0 {
                    return Vec::new();
                }
                let mut nodes: Vec<(u8, i32, i32)> = plan.iter().map(|p| p.0).collect();
                d.order_seed_asks(&mut nodes, center);
                let have: HashMap<(u8, i32, i32), u32> = plan.into_iter().collect();
                let ordered: Vec<((u8, i32, i32), u32)> = nodes.into_iter().map(|n| (n, have.get(&n).copied().unwrap_or(0))).collect();
                return r.session.round(&ordered, now);
            }
        }
        #[cfg(not(feature = "vulkan"))]
        let _ = (done, now);
        Vec::new()
    }

    pub fn dimension(&self) -> i32 {
        self.dim
    }

    /// The numbers the settings can change while playing.
    pub fn apply_settings(&mut self, distance_chunks: u32, cache_mb: u32) {
        if distance_chunks as i32 != self.distance {
            self.distance = distance_chunks as i32;
            self.planned = None; // plan the import again for the new reach
        }
        if cache_mb != self.cache_mb {
            self.cache_mb = cache_mb;
            if let Some(i) = &self.ingest {
                i.store().set_budget(cache_mb as u64 * 1024 * 1024);
            }
        }
    }

    /// GP-1 R1: the full detail ring's N (`None`: off). Changes of the chunks beyond N - 2 are voxelized again within [`RING_EDIT_QUIET`].
    pub fn set_ring(&mut self, n: Option<i32>) {
        self.ring = n;
    }

    /// How long a change in chunk (cx, cz) waits before its snapshot.
    fn edit_quiet(&self, cx: i32, cz: i32) -> Duration {
        match self.ring {
            Some(n) if (cx - self.center.0).abs().max((cz - self.center.1).abs()) > n - 2 => RING_EDIT_QUIET,
            _ => EDIT_QUIET,
        }
    }

    /// The light of a block's neighbourhood changed (with the ring on, the chunk's distant terrain follows; without it light changes are not noted).
    pub fn light_changed(&mut self, x: i32, z: i32, now: Instant) {
        if self.ring.is_some() {
            self.chunk_changed(x >> 4, z >> 4, now);
        }
    }

    /// A chunk packet put chunk (cx, cz) in the world.
    pub fn chunk_loaded(&mut self, cx: i32, cz: i32, now: Instant) {
        if !self.live {
            return;
        }
        if let Some(i) = &self.ingest {
            i.mark_live(cx, cz);
        }
        self.pending.touch((cx, cz), now + LOAD_QUIET);
        crate::net_client::chunks::tap_watch(cx, cz);
    }

    /// Part of a loaded chunk changed (a partial chunk packet, a band, a block).
    pub fn chunk_changed(&mut self, cx: i32, cz: i32, now: Instant) {
        if !self.live {
            return;
        }
        let quiet = self.edit_quiet(cx, cz);
        self.pending.touch((cx, cz), now + quiet);
        crate::net_client::chunks::tap_watch(cx, cz);
    }

    /// A block change at block column (x, z).
    pub fn block_changed(&mut self, x: i32, z: i32, now: Instant) {
        self.chunk_changed(x >> 4, z >> 4, now);
    }

    pub fn chunk_unloaded(&mut self, cx: i32, cz: i32) {
        if let Some(i) = &self.ingest {
            i.unmark_live(cx, cz);
        }
        self.pending.forget((cx, cz));
        // LOD data audit L6: a chunk that left with its edit or load still waiting was snapshotted as it went: the cache gets it
        let taken = crate::net_client::chunks::tap_take();
        if let Some(ingest) = self.ingest.as_ref() {
            for snap in taken {
                // (LOD-FLY-LEAK: past the cap the snapshot is dropped here, not queued: the chunk is gone from the world, the save import or the seed covers it)
                if ingest.live_waiting() >= MAX_LIVE_WAITING {
                    self.dropped += 1;
                    continue;
                }
                let prio = dist2((snap.x, snap.z), self.center) as u64;
                ingest.submit_chunks(self.dim as i8, self.has_sky, prio, vec![snap]);
                self.submitted += 1;
            }
        }
    }

    /// Notes every chunk the world holds as just loaded (the cache was opened with chunks already there).
    pub fn adopt_world(&mut self, world: &World, now: Instant) {
        let keys: Vec<(i32, i32)> = world.chunk_map().keys().copied().collect();
        for (cx, cz) in keys {
            self.chunk_loaded(cx, cz, now);
        }
    }

    /// Once a tick: snapshots of the chunks that are due go to the workers, the mip rebuild is checked, and the save import is planned when the
    /// player has moved. `center` is the player's chunk.
    pub fn tick(&mut self, world: &World, center: (i32, i32), now: Instant) {
        self.center = center;
        let Some(ingest) = self.ingest.as_ref() else { return };
        ingest.tick_flush();
        // (LOD keep-cache: the 2 GB budget deletes the region files around the player last, whatever their age)
        // (`center` is in chunks, a region file covers 32 chunks: 512 blocks)
        let at = (self.dim as i8, center.0 >> 5, center.1 >> 5);
        if self.protected_at != Some(at) {
            ingest.store_handle().protect_around(at.0, at.1, at.2, PROTECT_REGIONS);
            self.protected_at = Some(at);
        }
        // (the drawing side reads the notes; without it they must not pile up)
        #[cfg(feature = "vulkan")]
        {
            let notes = ingest.take_changed_reach();
            if self.draw.is_some() {
                self.changed.extend(notes.iter().map(|n| n.0));
                self.reach.extend(notes);
            }
        }
        #[cfg(not(feature = "vulkan"))]
        let _ = ingest.take_changed();
        // (LOD-FLY-LEAK: no more snapshots than the live worker has room for; the due chunks stay due)
        let room = MAX_LIVE_WAITING.saturating_sub(ingest.live_waiting()).min(SNAPSHOTS_PER_TICK);
        let due = if room > 0 { self.pending.take_due(now, room, center) } else { Vec::new() };
        for chunk_key in due {
            crate::net_client::chunks::tap_unwatch(chunk_key.0, chunk_key.1);
            let Some(chunk) = world.chunk(chunk_key.0, chunk_key.1) else { continue };
            let snap = snapshot(chunk);
            let prio = dist2(chunk_key, center) as u64;
            ingest.submit_chunks(self.dim as i8, self.has_sky, prio, vec![snap]);
            self.submitted += 1;
        }
        let moved = self.planned.is_none_or(|p| (p.0 - center.0).abs().max((p.1 - center.1).abs()) >= REPLAN_CHUNKS);
        if let (true, Some(region_dir)) = (moved, self.region_dir.as_ref()) {
            self.planned = Some(center);
            ingest.plan_import(ImportPlan {
                region_dir: region_dir.clone(),
                dim: self.dim as i8,
                has_sky: self.has_sky,
                center,
                radius: self.distance + IMPORT_MARGIN,
                more: Vec::new(),
                track_saves: false,
            });
        }
    }

    /// L3, once a tick after [`LodClient::tick`]: the drawing side picks, meshes and uploads sections.
    #[cfg(feature = "vulkan")]
    pub fn draw_tick(&mut self, args: crate::lod_draw::DrawArgs<'_>) {
        let changed = std::mem::take(&mut self.changed);
        let reach = std::mem::take(&mut self.reach);
        // (the terrain may not exist yet when the cache opens, a world that starts straight away: the drawing side is asked for again once a second)
        self.draw_wait = self.draw_wait.wrapping_add(1);
        if self.draw.is_none() && self.draw_wait.is_multiple_of(20) {
            if let Some(i) = self.ingest.as_ref() {
                self.draw = crate::lod_draw::LodDraw::start(i.store_handle());
                let gated = self.remote.is_some() || self.seed.is_some();
                if let Some(d) = self.draw.as_mut() {
                    d.gate(gated);
                }
            }
        }
        if let Some(d) = self.draw.as_mut() {
            d.note_reach(&reach);
            d.tick(&args, &changed);
        }
    }

    /// P19-9: the columns a lower render distance gives up are drawn by the distant terrain already (true when nothing is drawn: nothing to wait for).
    #[cfg(feature = "vulkan")]
    pub fn drop_covered(&self) -> bool {
        self.draw.as_ref().is_none_or(|d| d.drop_covered())
    }

    /// The debug line of the drawing side.
    #[cfg(feature = "vulkan")]
    pub fn draw_line(&self) -> Option<String> {
        let d = self.draw.as_ref()?;
        let (v, r) = (d.stats(), d.renderer_stats());
        Some(format!(
            "view {:?} | pass {} sections {} quads {} arenas, {} dropped | AO side data {} sections {:.1} MB ({} evicted, {} without AO) | {} columns meshed",
            v, r.resident, r.resident_quads, r.arenas, r.dropped_uploads, r.side_sections, r.side_words as f64 * 4.0 / 1e6, r.side_evicted, r.side_dropped, d.meshed_columns
        ))
    }

    /// LOD-V2 V2-0: one progress line for the time-until-sharp measure: the plan's nodes and how many still wait for their sections, the mesh queue, the
    /// upload counter (it stops moving when the drawn detail has settled).
    #[cfg(feature = "vulkan")]
    pub fn ttd_line(&self, age: u64) -> Option<String> {
        let v = self.draw.as_ref()?.stats();
        Some(ttd_format(
            age,
            crate::bench::tick_index(),
            &TtdFields { wanted: v.wanted_nodes, waiting: v.waiting_nodes, queued: v.queued, resident: v.resident, uploads: v.uploads, view_waiting: v.waiting_view, hidden: v.horizon.hidden, ready_flips: v.ready_flips, fallback_leaves: v.fallback_leaves, fallback_view: v.fallback_view, queue_cancelled: v.queue_cancelled, queue_reprio: v.queue_reprio, retained: v.retained, revived: v.revived, zoomed: v.zoomed_nodes },
        ))
    }

    /// Chunks waiting for their quiet time.
    pub fn waiting(&self) -> usize {
        self.pending.len()
    }

    /// LOD-FLY-LEAK: snapshots waiting for the live worker (the debug line, `MC_MEMSTAT`).
    pub fn live_waiting(&self) -> usize {
        self.ingest.as_ref().map_or(0, |i| i.live_waiting())
    }

    /// What the workers did (the debug line).
    pub fn stats(&self) -> Option<mc_core::lod_ingest::IngestStats> {
        self.ingest.as_ref().map(|i| i.stats())
    }

}

impl Drop for LodClient {
    /// Ends the workers on a thread of their own: the service waits for the job that runs and rebuilds the mips, which must not hold a frame.
    fn drop(&mut self) {
        // (the chunks this client waited for are not watched any more)
        for k in self.pending.keys() {
            crate::net_client::chunks::tap_unwatch(k.0, k.1);
        }
        let seed = self.seed.take();
        // (the retired sources and a start under way write to the cache too: the close waits for their threads)
        let mut waits = std::mem::take(&mut self.seed_async.retiring);
        if let Some(st) = self.seed_async.start.take() {
            drop(st.rx);
            waits.push(st.handle);
        }
        if let Some(ingest) = self.ingest.take() {
            // (the root counts as closing at once: a quick rejoin of the same world waits for the end of this close; THREADS-AUDIT 6;
            // the seed workers hold the cache open: they end first)
            ingest.close_in_background_after(move || {
                drop(seed);
                for h in waits {
                    let _ = h.join();
                }
            });
        }
    }
}

fn snapshot(chunk: &Chunk) -> ChunkSnapshot {
    ChunkSnapshot::take(chunk)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t0() -> Instant {
        Instant::now()
    }

    #[test]
    fn a_chunk_is_due_after_its_quiet_time_and_an_edit_moves_it_back() {
        let mut d = Debounce::default();
        let now = t0();
        d.touch((1, 1), now + LOAD_QUIET);
        assert!(d.take_due(now, 10, (0, 0)).is_empty());
        assert!(d.take_due(now + Duration::from_secs(2), 10, (0, 0)).is_empty());
        // an edit at +2 s: due at +7 s
        d.touch((1, 1), now + Duration::from_secs(2) + EDIT_QUIET);
        assert!(d.take_due(now + Duration::from_secs(4), 10, (0, 0)).is_empty());
        assert_eq!(d.take_due(now + Duration::from_secs(8), 10, (0, 0)), vec![(1, 1)]);
        assert_eq!(d.len(), 0, "taken");
    }

    #[test]
    fn the_nearest_chunks_go_first_and_at_most_max_a_tick() {
        let mut d = Debounce::default();
        let now = t0();
        for k in [(9, 9), (1, 0), (0, 3), (-5, 5), (0, 1)] {
            d.touch(k, now);
        }
        assert_eq!(d.take_due(now, 2, (0, 0)), vec![(0, 1), (1, 0)]);
        assert_eq!(d.len(), 3);
        assert_eq!(d.take_due(now, 10, (0, 0)), vec![(0, 3), (-5, 5), (9, 9)]);
    }

    #[test]
    fn an_unloaded_chunk_is_forgotten() {
        let mut d = Debounce::default();
        d.touch((2, 2), t0());
        d.forget((2, 2));
        d.forget((7, 7));
        assert!(d.take_due(t0() + Duration::from_secs(60), 10, (0, 0)).is_empty());
    }

    /// LOD data audit L6: a chunk that unloads (a teleport, a portal) before its quiet time is over is still ingested, from the snapshot taken as it went.
    #[test]
    fn a_chunk_that_unloads_with_its_edit_still_waiting_reaches_the_cache() {
        let game = tempfile::tempdir().unwrap();
        let save = game.path().join("saves").join("w");
        std::fs::create_dir_all(&save).unwrap();
        let site = LodSite { game_dir: game.path().to_path_buf(), save_dir: save };
        let mut world = world_with(&[(70, 70), (71, 71)]);
        let mut lod = LodClient::start(&site, 0, true, 80, 256).expect("the cache opens");
        let now = t0();
        lod.chunk_loaded(70, 70, now);
        lod.block_changed(70 * 16, 70 * 16, now);
        // the chunk the LOD does not wait for goes without a snapshot
        assert!(matches!(crate::net_client::chunks::unload(&mut world, 71, 71), crate::net_client::chunks::ChunkEvent::Unloaded(71, 71)));
        // the waiting one is snapshotted before it leaves
        assert!(matches!(crate::net_client::chunks::unload(&mut world, 70, 70), crate::net_client::chunks::ChunkEvent::Unloaded(70, 70)));
        lod.chunk_unloaded(70, 70);
        assert_eq!(lod.waiting(), 0);
        assert_eq!(lod.submitted, 1, "the snapshot went to the cache");
        let key = mc_lod::SectionKey::new(0, 0, 70 >> 1, 0, 70 >> 1);
        let t = Instant::now();
        while !lod.ingest.as_ref().unwrap().store().contains(key) && t.elapsed() < Duration::from_secs(20) {
            lod.tick(&world, (0, 0), now);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(lod.ingest.as_ref().unwrap().store().contains(key), "the chunk's rows are in the store");
    }

    #[test]
    fn with_the_ring_a_far_change_is_voxelized_within_half_a_second_and_a_near_one_waits() {
        let game = tempfile::tempdir().unwrap();
        let save = game.path().join("saves").join("w");
        std::fs::create_dir_all(&save).unwrap();
        let site = LodSite { game_dir: game.path().to_path_buf(), save_dir: save };
        let world = world_with(&[(0, 0), (20, 0)]);
        let mut lod = LodClient::start(&site, 0, true, 80, 256).unwrap();
        let now = t0();
        lod.tick(&world, (0, 0), now);
        // without the ring both wait EDIT_QUIET
        lod.block_changed(20 * 16, 0, now);
        assert!(lod.pending.take_due(now + Duration::from_millis(600), 10, (0, 0)).is_empty());
        lod.pending.forget((20, 0));
        // with it (N 8: chunks past 6 count as far): the far one is due at 0.5 s, the near one still waits 5 s
        lod.set_ring(Some(8));
        lod.block_changed(20 * 16, 0, now);
        lod.light_changed(0, 0, now);
        lod.light_changed(3 * 16, 0, now);
        assert_eq!(lod.pending.take_due(now + Duration::from_millis(600), 10, (0, 0)), vec![(20, 0)]);
        assert!(lod.pending.take_due(now + Duration::from_secs(4), 10, (0, 0)).is_empty(), "inside N - 2 the quiet time is the old one");
        assert_eq!(lod.pending.take_due(now + Duration::from_secs(6), 10, (0, 0)).len(), 2);
        // a light change without the ring is not noted at all
        lod.set_ring(None);
        lod.light_changed(20 * 16, 0, now);
        assert_eq!(lod.waiting(), 0);
    }

    #[test]
    fn only_the_overworld_and_the_end_are_covered() {
        let s = Path::new("saves/w");
        assert_eq!(region_dir(s, 0), Some(s.join("region")));
        assert_eq!(region_dir(s, 1), Some(s.join("DIM1").join("region")));
        assert_eq!(region_dir(s, -1), None, "the Nether has a ceiling");
        assert_eq!(region_dir(s, 7), None);
    }

    #[test]
    fn the_cache_folder_belongs_to_the_world_not_to_its_name() {
        let game = tempfile::tempdir().unwrap();
        let saves = tempfile::tempdir().unwrap();
        let save = saves.path().join("New World");
        std::fs::create_dir_all(&save).unwrap();
        let site = LodSite { game_dir: game.path().to_path_buf(), save_dir: save.clone() };
        let a = cache_root(&site);
        assert_eq!(cache_root(&site), a, "stable across calls and sessions");
        assert!(a.starts_with(game.path().join("lodcache").join("local")));
        // deleted and created again under the same name: a new id
        std::fs::remove_file(save.join("lod-world-id.txt")).unwrap();
        assert_ne!(cache_root(&site), a);
        // a copied folder (the id file names the old folder) does not share the cache
        let copy = saves.path().join("Copy");
        std::fs::create_dir_all(&copy).unwrap();
        std::fs::copy(save.join("lod-world-id.txt"), copy.join("lod-world-id.txt")).unwrap();
        let c = cache_root(&LodSite { game_dir: game.path().to_path_buf(), save_dir: copy });
        assert_ne!(c, cache_root(&site));
    }

    /// A world with some stone chunks.
    fn world_with(chunks: &[(i32, i32)]) -> World {
        let mut w = World::new(true);
        for &(cx, cz) in chunks {
            let mut c = Chunk::empty(cx, cz);
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..20 {
                        c.set_block(x, y, z, 1, 0, true);
                    }
                }
            }
            w.insert_chunk(c);
        }
        w
    }

    /// LOD-FLY-LEAK: a flight across new land with a live worker that keeps nothing up (paused): the snapshots waiting for it stay at
    /// [`MAX_LIVE_WAITING`], the chunks still waiting for their quiet time at most the loaded ones, and the unloading chunks' snapshots past the cap are
    /// dropped instead of queued. The soak's flight at render distance 32 piled 80 000 snapshots (21 GB) in 90 minutes.
    #[test]
    fn a_long_flight_with_a_slow_live_worker_keeps_the_snapshot_queue_bounded() {
        let game = tempfile::tempdir().unwrap();
        let save = game.path().join("saves").join("w");
        std::fs::create_dir_all(&save).unwrap();
        let site = LodSite { game_dir: game.path().to_path_buf(), save_dir: save };
        let mut lod = LodClient::start(&site, 0, true, 80, 256).expect("the cache opens");
        lod.ingest.as_ref().unwrap().set_live_paused(true);
        // 400 chunks east (6.4 km) with a window of 9 x 9 chunks, a second a chunk: every chunk is due 3 s after it arrives, and leaves 9 s later
        const R: i32 = 4;
        const Z0: i32 = 9000;
        let mut world = world_with(&[]);
        let start = t0();
        let load = |world: &mut World, lod: &mut LodClient, cx: i32, now: Instant| {
            for cz in Z0 - R..=Z0 + R {
                let mut c = Chunk::empty(cx, cz);
                for x in 0..16 {
                    for z in 0..16 {
                        c.set_block(x, 0, z, 1, 0, true);
                    }
                }
                world.insert_chunk(c);
                lod.chunk_loaded(cx, cz, now);
            }
        };
        for cx in -R..=R {
            load(&mut world, &mut lod, cx, start);
        }
        let mut most = 0;
        for step in 0..400 {
            let now = start + Duration::from_secs(step as u64);
            load(&mut world, &mut lod, step + R + 1, now);
            for cz in Z0 - R..=Z0 + R {
                let _ = crate::net_client::chunks::unload(&mut world, step - R, cz);
                lod.chunk_unloaded(step - R, cz);
            }
            lod.tick(&world, (step, Z0), now);
            most = most.max(lod.live_waiting());
            assert!(lod.waiting() <= ((2 * R + 1) * (2 * R + 1)) as usize, "the due list holds only loaded chunks: {}", lod.waiting());
        }
        assert!(most <= MAX_LIVE_WAITING, "at most {MAX_LIVE_WAITING} snapshots wait for the worker, {most} did");
        assert_eq!(lod.live_waiting(), MAX_LIVE_WAITING, "the queue filled up to the cap");
        assert!(lod.dropped > 0, "the unloading chunks past the cap were not queued");
        // the worker catches up once it runs again
        lod.ingest.as_ref().unwrap().set_live_paused(false);
        let t = Instant::now();
        while lod.live_waiting() > 0 && t.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(lod.live_waiting(), 0);
    }

    #[test]
    fn loaded_chunks_reach_the_cache_after_their_quiet_time_and_unloaded_ones_do_not() {
        let game = tempfile::tempdir().unwrap();
        let save = game.path().join("saves").join("w");
        std::fs::create_dir_all(&save).unwrap();
        let site = LodSite { game_dir: game.path().to_path_buf(), save_dir: save };
        let world = world_with(&[(0, 0), (1, 0), (5, 5)]);
        let mut lod = LodClient::start(&site, 0, true, 80, 256).expect("the cache opens");
        let now = t0();
        for (cx, cz) in [(0, 0), (1, 0), (5, 5)] {
            lod.chunk_loaded(cx, cz, now);
        }
        lod.chunk_unloaded(5, 5);
        lod.tick(&world, (0, 0), now);
        assert_eq!(lod.submitted, 0, "not quiet yet");
        lod.tick(&world, (0, 0), now + LOAD_QUIET);
        assert_eq!(lod.submitted, 2);
        // the workers do the rest (the tick also finds the mip rebuild due once the writes were quiet)
        let t = Instant::now();
        loop {
            lod.tick(&world, (0, 0), now + LOAD_QUIET);
            let s = lod.ingest.as_ref().unwrap().store();
            if s.get(mc_lod::SectionKey::new(0, 0, 0, 0, 0)).unwrap().is_some() && s.get(mc_lod::SectionKey::new(0, 3, 0, 0, 0)).unwrap().is_some() {
                break;
            }
            assert!(t.elapsed() < Duration::from_secs(30), "the cache is written in the background");
            std::thread::sleep(Duration::from_millis(20));
        }
        let store = lod.ingest.as_ref().unwrap().store();
        let s = store.get(mc_lod::SectionKey::new(0, 0, 0, 0, 0)).unwrap().unwrap();
        assert_eq!(mc_lod::voxel::block_id(s.get(1, 1, 1)), 1);
        assert!(store.get(mc_lod::SectionKey::new(0, 0, 2, 0, 2)).unwrap().is_none(), "chunk (5,5) was unloaded before it was due");
        drop(lod.ingest.take()); // (here, before the folder goes)
    }

    /// L4: a client of a server with no LOD service makes the terrain of unexplored land from the seed the server sent (`MCRS|Gen`): it starts when the message is
    /// read, restarts when a new one arrives (a published config), and ends for one it cannot read.
    #[test]
    fn a_client_of_a_server_builds_from_the_seed_the_server_sent() {
        use mc_core::worldgen_ext::WorldBounds;
        let game = tempfile::tempdir().unwrap();
        let mut lod = LodClient::start_remote(RemoteStart { game_dir: game.path(), server_key: "host_25565", world_key: "client-built", dimension: 0, has_sky: true, distance_chunks: 80, cache_mb: 256, caps: None, wipe: true, seed_wire: None }).expect("the cache opens");
        let info = |seed: i64| SeedInfo::new(seed, mc_core::gen_config::for_world(mc_core::biome_layer::WorldGeneratorType::Default), WorldBounds::VANILLA);
        let wait = |lod: &mut LodClient, f: &dyn Fn(&LodClient) -> bool| {
            let t = Instant::now();
            loop {
                lod.apply_seed(true, 1);
                if f(lod) {
                    return;
                }
                assert!(t.elapsed() < Duration::from_secs(60), "the seed source did not settle");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        // no message yet: no source
        lod.apply_seed(true, 1);
        assert!(lod.seed_stats().is_none());
        lod.offer_seed_wire(1, &std::sync::Arc::new(info(7).to_wire()));
        wait(&mut lod, &|l| l.seed_stats().is_some());
        let g = lod.seed_gen;
        // the same message again: not read again, nothing restarts
        lod.offer_seed_wire(1, &std::sync::Arc::new(info(8).to_wire()));
        lod.apply_seed(true, 1);
        assert_eq!(lod.seed_gen, g);
        // a new message: the source made from the old one ends and one from the new one starts
        lod.offer_seed_wire(2, &std::sync::Arc::new(info(8).to_wire()));
        wait(&mut lod, &|l| l.seed_gen == g + 1 && l.seed.as_ref().is_some_and(|s| s.made_from == l.seed_gen));
        assert_eq!(lod.seed_info.as_ref().map(|i| i.seed), Some(8));
        // a message that cannot be read: no terrain from the seed, and nothing crashes
        lod.offer_seed_wire(3, &std::sync::Arc::new(vec![1, 2, 3]));
        wait(&mut lod, &|l| l.seed_gen == g + 2 && l.seed.is_none());
        assert!(lod.seed_stats().is_none());
        // the switch off ends it too
        lod.offer_seed_wire(4, &std::sync::Arc::new(info(9).to_wire()));
        wait(&mut lod, &|l| l.seed_stats().is_some());
        lod.apply_seed(false, 1);
        assert!(lod.seed_stats().is_none());
        drop(lod.ingest.take());
    }

    /// WORLDGEN-FIX-A: a message whose config names a stamp this client does not have (the pack still arriving, or an older server that sends none) builds nothing from
    /// the seed; the source starts by itself once the stamp is in the library (nothing is made, so nothing is stored under the stamp short).
    #[test]
    fn a_source_waits_for_a_stamp_that_has_not_arrived() {
        use mc_core::lod_seed::stamped_world_for_tests;
        let (info, sha) = stamped_world_for_tests(5, 21);
        use mc_core::worldgen_ext::stamps;
        let bytes = stamps::raw(&sha).expect("registered").to_vec();
        // (an older server's message: made while the sender had no copy)
        stamps::forget(&sha);
        let wire = std::sync::Arc::new(info.to_wire());

        let game = tempfile::tempdir().unwrap();
        let mut lod = LodClient::start_remote(RemoteStart { game_dir: game.path(), server_key: "host_25565", world_key: "client-built", dimension: 0, has_sky: true, distance_chunks: 80, cache_mb: 256, caps: None, wipe: true, seed_wire: None }).expect("the cache opens");
        lod.offer_seed_wire(1, &wire);
        let t = Instant::now();
        while lod.seed_info.is_none() {
            lod.apply_seed(true, 1);
            assert!(t.elapsed() < Duration::from_secs(60), "the message was read");
            std::thread::sleep(Duration::from_millis(20));
        }
        for _ in 0..5 {
            lod.apply_seed(true, 1);
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(lod.seed_stats().is_none() && lod.seed_async.start.is_none(), "no source while the stamp is missing");
        assert!(lod.seed_info.is_some(), "the world is kept: the source is only waiting");
        // the pack's copy arrives
        stamps::register(&bytes).unwrap();
        let t = Instant::now();
        while lod.seed_stats().is_none() {
            lod.apply_seed(true, 1);
            assert!(t.elapsed() < Duration::from_secs(60), "the source started after the stamp arrived");
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(lod.ingest.take());
    }

    fn caps() -> crate::lod_remote::Caps {
        crate::lod_remote::Caps { world_uid: 5, max_distance_chunks: 80, top_level: 5 }
    }

    #[test]
    fn a_cache_a_server_fills_takes_what_the_server_sends_and_ingests_nothing_of_its_own() {
        use mc_net::lod_channel as lc;
        let game = tempfile::tempdir().unwrap();
        let mut lod = LodClient::start_remote(RemoteStart { game_dir: game.path(), server_key: "host_25565", world_key: "0000000000000005", dimension: 0, has_sky: true, distance_chunks: 80, cache_mb: 256, caps: Some(caps()), wipe: false, seed_wire: None }).expect("the cache opens");
        assert!(lod.is_server_fed());
        assert_eq!(lod.server_cap(), Some(80));
        assert!(game.path().join("lodcache").join("host_25565").join("0000000000000005").exists());
        // the chunks the client holds are not voxelized: the server's sections are the data
        let world = world_with(&[(0, 0)]);
        let now = t0();
        lod.chunk_loaded(0, 0, now);
        lod.block_changed(3, 3, now);
        lod.tick(&world, (0, 0), now + LOAD_QUIET + EDIT_QUIET);
        assert_eq!((lod.submitted, lod.waiting()), (0, 0));
        // a section and the end of its column, as the server sends them; they land in the cache on the worker
        let key = mc_lod::SectionKey::new(0, 0, 3, 0, 4);
        let mut v = vec![0u32; mc_lod::SECTION_VOLUME];
        v[mc_lod::voxel::index(1, 1, 1)] = mc_lod::voxel::pack(1 << 4, 1, 0xF0);
        let s = mc_lod::Section::from_voxels(key, mc_lod::Source::Real, 1, v, mc_core::lod_vox::class_table());
        let bytes = mc_lod::codec::encode(&s);
        for m in lc::section_payloads(key.raw(), &bytes).unwrap() {
            assert_eq!(lod.remote_message(&m), None);
        }
        assert_eq!(lod.remote_message(&lc::ToClient::ColumnEnd { dim: 0, node: (0, 3, 4), version: 1, rows: vec![0] }.encode()), None);
        let t = Instant::now();
        loop {
            lod.tick(&world, (0, 0), now);
            if lod.ingest.as_ref().unwrap().store().contains(key) {
                break;
            }
            assert!(t.elapsed() < Duration::from_secs(30), "the section lands in the background");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(lod.ingest.as_ref().unwrap().store().get(key).unwrap().unwrap().same_content(&s));
        assert_eq!(lod.remote_stats().map(|r| (r.sections, r.columns)), Some((1, 1)));
        // the server may answer a later Hello with new capabilities; garbage is ignored
        let c = lc::ToClient::Caps { world_uid: 5, max_distance_chunks: 40, top_level: 5 };
        assert_eq!(lod.remote_message(&c.encode()).map(|c| c.max_distance_chunks), Some(40));
        assert_eq!(lod.server_cap(), Some(40));
        assert_eq!(lod.remote_message(&[9, 9]), None);
        drop(lod.ingest.take());
    }

    fn wait_open(mut o: LodOpening) -> LodClient {
        let t = Instant::now();
        loop {
            match o.poll() {
                OpenPoll::Ready(c) => return *c,
                OpenPoll::Failed => panic!("the cache did not open"),
                OpenPoll::Waiting => {}
            }
            assert!(t.elapsed() < Duration::from_secs(30), "the cache opens in the background");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_client_built_cache_survives_a_restart_of_the_lod_client_and_is_wiped_only_on_the_first_start_of_a_connection() {
        let game = tempfile::tempdir().unwrap();
        let dir = mc_lod::key::client_cache_dir(game.path(), "host_25565", "client-built");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("old.txt"), b"from an earlier connection").unwrap();
        let start = |wipe: bool, dimension: i32| {
            LodClient::open_remote(RemoteStart { game_dir: game.path(), server_key: "host_25565", world_key: "client-built", dimension, has_sky: true, distance_chunks: 80, cache_mb: 256, caps: None, wipe, seed_wire: None })
        };
        // the first start of the connection: empty (and the game thread did not wait for it)
        let t = Instant::now();
        let opening = start(true, 0).expect("the overworld is covered");
        assert!(t.elapsed() < Duration::from_secs(1));
        assert_eq!(opening.dimension(), 0);
        let lod = wait_open(opening);
        assert!(!dir.join("old.txt").exists());
        // this connection's terrain
        std::fs::write(dir.join("built-this-session.txt"), b"x").unwrap();
        // a dimension round trip: the client is dropped (its cache closes in the background) and a new one starts at once, without a wipe
        drop(lod);
        let lod = wait_open(start(false, 0).unwrap());
        assert!(dir.join("built-this-session.txt").exists(), "the cache built this session is kept across the restart");
        drop(lod);
        let lod = wait_open(start(false, 0).unwrap());
        assert!(dir.join("built-this-session.txt").exists());
        drop(lod);
        // the Nether is not covered: nothing is started, nothing deleted
        assert!(start(true, -1).is_none());
        assert!(dir.join("built-this-session.txt").exists());
        // (the close of the last client must be over before the temp dir goes)
        drop(wait_open(start(false, 0).unwrap()));
    }

    /// LOD keep-cache: a server without the LOD service that tells its world (`MCRS|Gen`) gets a client-built cache kept per server and world: a reconnect finds
    /// it (no wipe even on the first start of a connection), another seed or server has its own, a message that does not decode behaves as before.
    #[test]
    fn a_client_built_cache_of_a_named_world_is_kept_across_connections_and_each_world_and_server_has_its_own() {
        let game = tempfile::tempdir().unwrap();
        let wire = |seed: i64| std::sync::Arc::new(SeedInfo::vanilla(seed).to_wire());
        let start = |server: &'static str, w: Option<std::sync::Arc<Vec<u8>>>| {
            LodClient::open_remote(RemoteStart { game_dir: game.path(), server_key: server, world_key: "client-built", dimension: 0, has_sky: true, distance_chunks: 80, cache_mb: 256, caps: None, wipe: true, seed_wire: w })
        };
        let dir_of = |server: &str, seed: i64| mc_lod::key::client_cache_dir(game.path(), server, &client_built_world_key(&wire(seed)).unwrap());
        // the first connection builds something
        let t = Instant::now();
        let opening = start("host_1", Some(wire(7))).expect("the overworld is covered");
        assert!(t.elapsed() < Duration::from_secs(1), "the game thread does not wait for the folder");
        drop(wait_open(opening));
        std::fs::write(dir_of("host_1", 7).join("built.txt"), b"x").unwrap();
        // a reconnect (the first start of a connection asks for a wipe): the same world is found again
        drop(wait_open(start("host_1", Some(wire(7))).unwrap()));
        assert!(dir_of("host_1", 7).join("built.txt").exists(), "same server and seed: the cache is reused");
        // another seed on the same address: its own folder, the first one stays
        drop(wait_open(start("host_1", Some(wire(8))).unwrap()));
        assert_ne!(dir_of("host_1", 7), dir_of("host_1", 8));
        assert!(!dir_of("host_1", 8).join("built.txt").exists() && dir_of("host_1", 7).join("built.txt").exists());
        // another server with the same seed: its own folder
        drop(wait_open(start("host_2", Some(wire(7))).unwrap()));
        assert!(!dir_of("host_2", 7).join("built.txt").exists());
        // no message (a vanilla server): the world is not known, the old rule (wipe on the first start of a connection)
        let unnamed = mc_lod::key::client_cache_dir(game.path(), "host_1", "client-built");
        std::fs::create_dir_all(&unnamed).unwrap();
        std::fs::write(unnamed.join("old.txt"), b"x").unwrap();
        drop(wait_open(start("host_1", None).unwrap()));
        assert!(!unnamed.join("old.txt").exists());
        // a message that does not decode: the same
        std::fs::write(unnamed.join("old.txt"), b"x").unwrap();
        drop(wait_open(start("host_1", Some(std::sync::Arc::new(vec![1, 2, 3]))).unwrap()));
        assert!(!unnamed.join("old.txt").exists());
        // the name is the world's (seed and bounds), not the generator config or the sampler's version: a content pack on the server keeps the folder (the seed-made
        // sections in it are wiped by the cache, the real ones stay), and another seed is another name
        assert_eq!(client_built_world_key(&wire(7)), client_built_world_key(&wire(7)));
        assert_ne!(client_built_world_key(&wire(7)), client_built_world_key(&wire(8)));
        let pack = SeedInfo::preset(7, "more-mountains").expect("a preset");
        assert_ne!(pack.lineage(), SeedInfo::vanilla(7).lineage(), "the config is part of the lineage");
        assert_eq!(client_built_world_key(&pack.to_wire()), client_built_world_key(&wire(7)));
        // every opened cache is marked as used (the launcher prunes by it)
        assert!(dir_of("host_1", 7).join("used.txt").exists());
    }

    /// LOD world id: the same server, seed and config with another world stamp (the server's world was reset) is another cache; the same stamp is reused; a server that
    /// sends none keeps the key of before.
    #[test]
    fn a_world_made_anew_on_the_same_server_and_seed_gets_a_fresh_client_built_cache() {
        let game = tempfile::tempdir().unwrap();
        let wire = |id: Option<u64>| std::sync::Arc::new(SeedInfo::vanilla(7).with_world_id(id).to_wire());
        let start = |w: std::sync::Arc<Vec<u8>>| {
            LodClient::open_remote(RemoteStart { game_dir: game.path(), server_key: "host_1", world_key: "client-built", dimension: 0, has_sky: true, distance_chunks: 80, cache_mb: 256, caps: None, wipe: true, seed_wire: Some(w) })
        };
        let dir_of = |id: Option<u64>| mc_lod::key::client_cache_dir(game.path(), "host_1", &client_built_world_key(&wire(id)).unwrap());
        drop(wait_open(start(wire(Some(0xA1))).unwrap()));
        std::fs::write(dir_of(Some(0xA1)).join("built.txt"), b"old world").unwrap();
        // the same stamp: the cache is found again
        drop(wait_open(start(wire(Some(0xA1))).unwrap()));
        assert!(dir_of(Some(0xA1)).join("built.txt").exists());
        // the world was reset: a fresh cache, the old one stays for the launcher's age prune
        drop(wait_open(start(wire(Some(0xB2))).unwrap()));
        assert_ne!(dir_of(Some(0xA1)), dir_of(Some(0xB2)));
        assert!(!dir_of(Some(0xB2)).join("built.txt").exists());
        assert!(dir_of(Some(0xA1)).join("built.txt").exists());
        // a server that sends no stamp: the folder of before (seed and bounds only), and it is not either of the stamped ones
        assert_eq!(client_built_world_key(&wire(None)), Some(format!("client-built-{:016x}", SeedInfo::vanilla(7).world64())));
        assert_ne!(dir_of(None), dir_of(Some(0xA1)));
        drop(wait_open(start(wire(None)).unwrap()));
        assert!(dir_of(None).join("used.txt").exists() && !dir_of(None).join("built.txt").exists());
        // the open cache of a stamped world asks to be reopened when the server then names another stamp
        let mut lod = LodClient::start_remote(RemoteStart { game_dir: game.path(), server_key: "host_2", world_key: "client-built", dimension: 0, has_sky: true, distance_chunks: 80, cache_mb: 256, caps: None, wipe: true, seed_wire: Some(wire(Some(0xA1))) }).expect("the cache opens");
        let mut offer = |id: u64, w: std::sync::Arc<Vec<u8>>| {
            let want = lod.seed_gen + 1;
            lod.offer_seed_wire(id, &w);
            let t = Instant::now();
            while lod.seed_gen < want {
                lod.apply_seed(false, 1);
                assert!(t.elapsed() < Duration::from_secs(30), "the message is read on a thread");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        offer(1, wire(Some(0xA1)));
        offer(2, wire(Some(0xB2)));
        assert!(lod.needs_reopen(), "the server's world was made anew while connected");
        drop(lod.ingest.take());
    }

    /// LOD keep-cache review: the budget protects the region files around the player (a region is 32 chunks a side), wherever the player is.
    #[test]
    fn the_budget_protects_the_region_files_around_the_players_chunk() {
        let game = tempfile::tempdir().unwrap();
        let mut lod = LodClient::start_remote(RemoteStart { game_dir: game.path(), server_key: "host_25565", world_key: "client-built", dimension: 0, has_sky: true, distance_chunks: 80, cache_mb: 256, caps: None, wipe: true, seed_wire: None }).expect("the cache opens");
        let world = world_with(&[]);
        lod.tick(&world, (100, -100), t0());
        let store = lod.ingest.as_ref().unwrap().store();
        let region = |x, z| mc_lod::RegionId { dim: 0, x, z };
        // chunk 100 is block 1600: region 3; chunk -100 is block -1600: region -4
        assert!(store.is_protected(region(3, -4)) && store.is_protected(region(1, -6)) && store.is_protected(region(5, -2)));
        assert!(!store.is_protected(region(6, -4)) && !store.is_protected(region(6, -3)) && !store.is_protected(region(0, 0)));
        // the player moves to another region: the protection follows
        lod.tick(&world, (-1, 0), t0());
        let store = lod.ingest.as_ref().unwrap().store();
        assert!(store.is_protected(region(-1, 0)) && store.is_protected(region(0, 0)) && !store.is_protected(region(3, -4)));
        drop(lod.ingest.take());
    }

    /// LOD keep-cache review: a generator message that names another world while the keyed cache is open asks for a reopen; one of the same world does not.
    #[test]
    fn a_generator_message_for_another_world_asks_to_reopen_the_keyed_cache() {
        let game = tempfile::tempdir().unwrap();
        let wire = |seed: i64| std::sync::Arc::new(SeedInfo::vanilla(seed).to_wire());
        let mut lod = LodClient::start_remote(RemoteStart { game_dir: game.path(), server_key: "host_1", world_key: "client-built", dimension: 0, has_sky: true, distance_chunks: 80, cache_mb: 256, caps: None, wipe: true, seed_wire: Some(wire(7)) }).expect("the cache opens");
        let offer = |lod: &mut LodClient, id: u64, w: &std::sync::Arc<Vec<u8>>| {
            let want = lod.seed_gen + 1;
            lod.offer_seed_wire(id, w);
            let t = Instant::now();
            while lod.seed_gen < want {
                lod.apply_seed(false, 1);
                assert!(t.elapsed() < Duration::from_secs(30), "the message is read on a thread");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        offer(&mut lod, 1, &wire(7));
        assert!(!lod.needs_reopen(), "the first message names the cache's world");
        offer(&mut lod, 2, &wire(7));
        assert!(!lod.needs_reopen(), "the same world again (a republish): nothing to do");
        let pack = std::sync::Arc::new(SeedInfo::preset(7, "more-mountains").expect("a preset").to_wire());
        offer(&mut lod, 3, &pack);
        assert!(!lod.needs_reopen(), "the same world with another config (a content pack): the folder stays, its seed-made sections are wiped by the cache");
        offer(&mut lod, 4, &wire(8));
        assert!(lod.needs_reopen(), "another seed: the folder is the old world's");
        // a cache that is not keyed never asks
        let mut plain = LodClient::start_remote(RemoteStart { game_dir: game.path(), server_key: "host_2", world_key: "client-built", dimension: 0, has_sky: true, distance_chunks: 80, cache_mb: 256, caps: None, wipe: true, seed_wire: None }).expect("the cache opens");
        offer(&mut plain, 1, &wire(7));
        offer(&mut plain, 2, &wire(8));
        assert!(!plain.needs_reopen());
        drop(lod.ingest.take());
        drop(plain.ingest.take());
    }

    /// LOD cache fix L6: the folder of an opening belongs to the world of the wire it was opened for: the first message the client reads after the open (a new
    /// `MCRS|Gen` that arrived while the open waited) is not taken as the cache's world.
    #[test]
    fn the_keyed_cache_belongs_to_the_wire_it_was_opened_for_not_the_first_message_read_after() {
        let game = tempfile::tempdir().unwrap();
        let wire = |seed: i64| std::sync::Arc::new(SeedInfo::vanilla(seed).to_wire());
        let opening = LodClient::open_remote(RemoteStart { game_dir: game.path(), server_key: "host_1", world_key: "client-built", dimension: 0, has_sky: true, distance_chunks: 80, cache_mb: 256, caps: None, wipe: true, seed_wire: Some(wire(7)) }).expect("the overworld is covered");
        let mut lod = wait_open(opening);
        assert_eq!(lod.keyed_lineage, Some(SeedInfo::vanilla(7).world64()));
        lod.offer_seed_wire(1, &wire(8));
        let t = Instant::now();
        while lod.seed_gen < 1 {
            lod.apply_seed(false, 1);
            assert!(t.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(lod.needs_reopen(), "the world of the next message is not the folder's: reopen");
        drop(lod.ingest.take());
    }

    /// LOD cache fix L7: a save whose `lod-world-id.txt` cannot be written keeps one cache folder across opens.
    #[test]
    fn an_unwritable_world_id_file_still_gives_the_same_cache_folder_every_time() {
        let game = tempfile::tempdir().unwrap();
        let save = game.path().join("saves").join("World");
        std::fs::create_dir_all(save.join("lod-world-id.txt")).unwrap(); // (a folder there: the write fails)
        let site = LodSite { game_dir: game.path().to_path_buf(), save_dir: save.clone() };
        let (a, b) = (cache_root(&site), cache_root(&site));
        assert_eq!(a, b);
        // another save folder is another cache
        let other = game.path().join("saves").join("Other");
        std::fs::create_dir_all(other.join("lod-world-id.txt")).unwrap();
        assert_ne!(cache_root(&LodSite { game_dir: game.path().to_path_buf(), save_dir: other }), a);
        // a writable save keeps its random id file
        let ok = game.path().join("saves").join("Fine");
        std::fs::create_dir_all(&ok).unwrap();
        let site = LodSite { game_dir: game.path().to_path_buf(), save_dir: ok.clone() };
        assert_eq!(cache_root(&site), cache_root(&site));
        assert!(ok.join("lod-world-id.txt").is_file());
    }

    #[test]
    fn a_server_without_the_service_gets_a_cache_built_from_the_chunks_the_client_holds_and_started_empty() {
        let game = tempfile::tempdir().unwrap();
        let dir = mc_lod::key::client_cache_dir(game.path(), "host_25565", "client-built");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("old.txt"), b"from an earlier session").unwrap();
        let mut lod = LodClient::start_remote(RemoteStart { game_dir: game.path(), server_key: "host_25565", world_key: "client-built", dimension: 0, has_sky: true, distance_chunks: 80, cache_mb: 256, caps: None, wipe: true, seed_wire: None }).expect("the cache opens");
        assert!(!lod.is_server_fed() && lod.server_cap().is_none());
        assert!(!dir.join("old.txt").exists(), "another session's chunks are not this world's");
        let world = world_with(&[(0, 0)]);
        let now = t0();
        lod.chunk_loaded(0, 0, now);
        lod.tick(&world, (0, 0), now + LOAD_QUIET);
        assert_eq!(lod.submitted, 1, "the chunk the server sent is voxelized, as in single player");
        assert_eq!(lod.remote_message(&[1, 2, 3]), None, "no remote link: nothing to route");
        assert!(lod.remote_tick(now).is_empty());
        assert!(LodClient::start_remote(RemoteStart { game_dir: game.path(), server_key: "host_25565", world_key: "x", dimension: -1, has_sky: false, distance_chunks: 80, cache_mb: 256, caps: None, wipe: true, seed_wire: None }).is_none(), "the Nether is not covered");
        drop(lod.ingest.take());
    }

    #[test]
    fn a_chunk_missing_from_the_world_when_due_is_skipped_and_a_second_dimension_is_not_covered() {
        let game = tempfile::tempdir().unwrap();
        let save = game.path().join("saves").join("w");
        std::fs::create_dir_all(&save).unwrap();
        let site = LodSite { game_dir: game.path().to_path_buf(), save_dir: save };
        assert!(LodClient::start(&site, -1, false, 80, 256).is_none());
        let mut lod = LodClient::start(&site, 0, true, 80, 256).unwrap();
        let now = t0();
        lod.chunk_loaded(3, 3, now);
        lod.tick(&World::new(true), (0, 0), now + LOAD_QUIET);
        assert_eq!(lod.submitted, 0);
        assert_eq!(lod.waiting(), 0);
    }

    #[test]
    fn the_import_is_planned_once_and_again_after_the_player_moved_far() {
        let game = tempfile::tempdir().unwrap();
        let save = game.path().join("saves").join("w");
        std::fs::create_dir_all(&save).unwrap();
        let site = LodSite { game_dir: game.path().to_path_buf(), save_dir: save };
        let mut lod = LodClient::start(&site, 0, true, 80, 256).unwrap();
        let w = World::new(true);
        lod.tick(&w, (0, 0), t0());
        assert_eq!(lod.planned, Some((0, 0)));
        lod.tick(&w, (REPLAN_CHUNKS - 1, 0), t0());
        assert_eq!(lod.planned, Some((0, 0)), "close: kept");
        lod.tick(&w, (REPLAN_CHUNKS, 0), t0());
        assert_eq!(lod.planned, Some((REPLAN_CHUNKS, 0)));
        lod.apply_settings(120, 512);
        assert_eq!(lod.planned, None, "a new reach plans again");
    }
}

/// The `[lod-ttd]` line (see [`LodClient::ttd_line`]); `tools/scripts/lod_look_metrics.py` `ttd_from_log` parses exactly this.
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
pub fn ttd_format(age: u64, bench_tick: u64, f: &TtdFields) -> String {
    format!(
        "[lod-ttd] age {age} bt {bench_tick} wanted {} waiting {} queued {} resident {} uploads {} view_waiting {} hidden {} ready_flips {} fallback_leaves {} fallback_view {} queue_cancelled {} queue_reprio {} retained {} revived {} zoomed {}",
        f.wanted, f.waiting, f.queued, f.resident, f.uploads, f.view_waiting, f.hidden, f.ready_flips, f.fallback_leaves, f.fallback_view, f.queue_cancelled, f.queue_reprio, f.retained, f.revived, f.zoomed
    )
}

/// The numbers of a `[lod-ttd]` line.
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
#[derive(Clone, Copy, Debug, Default)]
pub struct TtdFields {
    pub wanted: usize,
    pub waiting: usize,
    pub queued: usize,
    pub resident: usize,
    pub uploads: u64,
    /// V2-2: the waiting nodes the horizon does not call hidden, and the hidden ones.
    pub view_waiting: usize,
    pub hidden: usize,
    /// LOD-KEEP-DETAIL: ready -> unready flips, the plan's leaves that draw a coarser ancestor (all / not hidden), jobs thrown away / put in order again.
    pub ready_flips: u64,
    pub fallback_leaves: usize,
    pub fallback_view: usize,
    pub queue_cancelled: u64,
    pub queue_reprio: u64,
    /// V2-3: sections held out of the plan, sections a plan took back with no mesh job, the plan's zoom-cone leaves.
    pub retained: usize,
    pub revived: u64,
    pub zoomed: usize,
}

#[cfg(test)]
mod ttd_tests {
    #[test]
    fn the_progress_line_has_the_fields_the_rig_parses() {
        assert_eq!(super::ttd_format(40, 0, &super::TtdFields { wanted: 120, waiting: 3, queued: 7, resident: 500, uploads: 77, view_waiting: 1, hidden: 9, ready_flips: 4, fallback_leaves: 2, fallback_view: 1, queue_cancelled: 0, queue_reprio: 30, retained: 5, revived: 6, zoomed: 7 }), "[lod-ttd] age 40 bt 0 wanted 120 waiting 3 queued 7 resident 500 uploads 77 view_waiting 1 hidden 9 ready_flips 4 fallback_leaves 2 fallback_view 1 queue_cancelled 0 queue_reprio 30 retained 5 revived 6 zoomed 7");
    }
}
