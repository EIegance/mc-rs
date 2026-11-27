//! WG-D9: the fuzzer at the band edges. Random block placement and removal, pistons, fluids, falling blocks, explosions, entities, band sleep / wake
//! cycles and save / load cycles in a tall world (-128..512) with the deep layer generated, all crowded around the rows where the code changes
//! (-128, -1 | 0, 255 | 256, 511). Invariants after the steps: no panic; light a fixed point of the light rules (and equal to a world loaded from the
//! saved files, whose bands light themselves from scratch); saved == loaded (every block, metadata, block entity, height, the saved NBT of a
//! second save); a pristine deep section is regenerated identically and costs nothing; an unchanged world stores no band.
//!
//! `WG_FUZZ_SEEDS=N` (default 2) and `WG_FUZZ_STEPS=M` (default 120) size a run, `WG_FUZZ_FROM=S` starts at seed S (a failure names its seed);
//! `WG_FUZZ_WATCH=x,y,z` logs the block and block light of that cell after every step (a long failure log). `python -I tools/scripts/wg_gates.py fuzz`
//! passes them (a big run: 24 seeds x 250 steps takes about two minutes).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::chunk::Chunk;
use mc_core::chunk_bands::Band;
use mc_core::entity::{Entity, MobKind, XpOrbEntity};
use mc_core::world::storage::RegionStorage;
use mc_core::world::{BandStatus, ChunkSource, LightType, World};
use mc_worldgen_config::{GenConfig, WorldBounds};
use std::sync::{Arc, Mutex};

const SEED: i64 = 9009;
const STONE: i32 = 1;
const SAND: i32 = 12;
const TORCH: i32 = 50;
const GLOWSTONE: i32 = 89;
const GLASS: i32 = 20;

/// The rows where the code changes: the world's floor and ceiling, the deep | core | high band edges, the section edges next to them.
const EDGE_ROWS: [i32; 26] = [-128, -127, -126, -113, -112, -111, -17, -16, -15, -2, -1, 0, 1, 2, 15, 16, 254, 255, 256, 257, 271, 272, 273, 495, 510, 511];
/// Players' heights: the surface, the high band, the deep band, the edges.
const PLAYER_Y: [f64; 9] = [64.0, 300.0, -60.0, 20.0, 250.0, 260.0, -5.0, 5.0, 500.0];

struct Lcg(u64);
impl Lcg {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
    fn range(&mut self, lo: i32, hi: i32) -> i32 {
        lo + self.next((hi - lo) as u64) as i32
    }
}

/// (population and the deep generator recurse deeply)
fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

fn env_n(name: &str, default: u64) -> u64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// A 64-block stone plain with the vanilla-like bedrock mix at the bottom of the core band (sky light made).
fn flat_chunk(cx: i32, cz: i32) -> Chunk {
    let mut blocks = [0u8; 256];
    for (y, b) in blocks.iter_mut().enumerate().take(64) {
        *b = if y == 0 || (y < 3 && (cx + cz + y as i32) % 2 == 0) { 7 } else if y > 58 { 3 } else { 1 };
    }
    let mut c = Chunk::from_flat_layers(&blocks, &[0u8; 256], cx, cz, true);
    c.populate_height_map(true);
    // (a chunk that is not marked populated gets decorated when it is loaded: ores and dirt veins appear)
    c.terrain_populated = true;
    c
}

fn new_world(dir: Option<&std::path::Path>, seed: i64) -> World {
    let mut w = World::new(true);
    w.source = Some(Box::new(ChunkSource::with_config(seed, WorldGeneratorType::Default, false, Arc::new(GenConfig::default()))));
    w.set_bounds(WorldBounds::TALL);
    w.enable_deep_generation();
    w.do_mob_spawning = false;
    w.simulation_distance = 3;
    w.seed_unpinned(seed);
    if let Some(d) = dir {
        w.storage = Some(RegionStorage::new(d));
    }
    w
}

/// The chunks -1..=1, made from the flat plain; with `ring` the generated terrain around them out to 3 chunks (what the tick keeps loaded round
/// a player). Vanilla skips a light update whose 17-block area is not loaded, so edits near the border of the loaded chunks need the ring.
fn fresh_world(dir: Option<&std::path::Path>, seed: i64, ring: bool) -> World {
    let mut w = new_world(dir, seed);
    for cx in -1..=1 {
        for cz in -1..=1 {
            w.insert_chunk(flat_chunk(cx, cz));
        }
    }
    if ring {
        for cx in -3..=3 {
            for cz in -3..=3 {
                w.load_chunk(cx, cz);
            }
        }
    }
    w
}

/// The chunks the world holds (the tick keeps a window around the players loaded: generated terrain around the nine flat chunks).
fn loaded_keys(w: &World) -> Vec<(i32, i32)> {
    (-8..=8).flat_map(|cx| (-8..=8).map(move |cz| (cx, cz))).filter(|&(cx, cz)| w.chunk(cx, cz).is_some()).collect()
}

fn loaded_world(dir: &std::path::Path, seed: i64, keys: &[(i32, i32)]) -> World {
    let mut w = new_world(Some(dir), seed);
    for &(cx, cz) in keys {
        w.load_chunk(cx, cz);
    }
    w
}

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("mc-wg-d9-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// Every block, metadata and block entity of the chunks -1..=1 over the whole range (`None` for a chunk or row that is not there), plus the
/// column heights, and with `light` both light layers.
#[derive(PartialEq, Debug)]
struct Snapshot {
    cells: Vec<(i32, u8)>,
    block_entities: Vec<(i32, i32, i32)>,
    heights: Vec<Vec<i32>>,
    light: Vec<u8>,
}

fn snapshot(w: &mut World, light: bool) -> Snapshot {
    let (lo, hi) = (w.min_y(), w.max_y());
    let mut cells = Vec::with_capacity(48 * 48 * 640);
    let mut be = Vec::new();
    let mut lt = Vec::new();
    for x in -16..32 {
        for z in -16..32 {
            for y in lo..hi {
                let b = w.get_block(x, y, z);
                let m = if b != 0 { w.get_block_metadata(x, y, z) as u8 } else { 0 };
                cells.push((b, m));
                if b != 0 && w.get_block_entity(x, y, z).is_some() {
                    be.push((x, y, z));
                }
                if light {
                    lt.push(w.get_light(LightType::Sky, x, y, z) as u8);
                    lt.push(w.get_light(LightType::Block, x, y, z) as u8);
                }
            }
        }
    }
    let heights = (-1..=1).flat_map(|cx| (-1..=1).map(move |cz| (cx, cz))).map(|(cx, cz)| w.chunk(cx, cz).map(|c| c.height_map.clone()).unwrap_or_default()).collect();
    Snapshot { cells, block_entities: be, heights, light: lt }
}

/// Parses every band of every loaded column (reads one cell in each) so that no cell reads an approximation (a band that is not in memory
/// reads as open sky / dark, and the light of a neighbour is pulled in when it is loaded).
fn parse_all(w: &mut World) {
    for (cx, cz) in loaded_keys(w) {
        w.get_block(cx * 16 + 8, -5, cz * 16 + 8);
        w.get_block(cx * 16 + 8, 300, cz * 16 + 8);
    }
}

/// The cell and its six neighbours: block id, block light, sky light.
fn around_cell(w: &mut World, x: i32, y: i32, z: i32) -> String {
    [(0, 0, 0), (1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)]
        .iter()
        .map(|&(dx, dy, dz)| format!("({},{},{}) id {} block {} sky {}", x + dx, y + dy, z + dz, w.get_block(x + dx, y + dy, z + dz), w.get_light(LightType::Block, x + dx, y + dy, z + dz), w.get_light(LightType::Sky, x + dx, y + dy, z + dz)))
        .collect::<Vec<_>>()
        .join("\n  ")
}

fn first_diff(a: &Snapshot, b: &Snapshot) -> String {
    if let Some(i) = a.cells.iter().zip(&b.cells).position(|(x, y)| x != y) {
        let (x, z, y) = ((i / (48 * 640)) as i32 - 16, (i / 640 % 48) as i32 - 16, (i % 640) as i32 - 128);
        return format!("cell ({x},{y},{z}): {:?} against {:?}", a.cells[i], b.cells[i]);
    }
    if a.block_entities != b.block_entities {
        return format!("block entities {:?} against {:?}", a.block_entities, b.block_entities);
    }
    if a.heights != b.heights {
        let (c, i) = a.heights.iter().zip(&b.heights).enumerate().find_map(|(c, (x, y))| x.iter().zip(y).position(|(p, q)| p != q).map(|i| (c, i))).unwrap_or((0, 0));
        return format!("height of chunk #{c} column {i}: {} against {}", a.heights[c].get(i).unwrap_or(&-1), b.heights[c].get(i).unwrap_or(&-1));
    }
    if let Some(i) = a.light.iter().zip(&b.light).position(|(x, y)| x != y) {
        let cell = i / 2;
        let (x, z, y) = ((cell / (48 * 640)) as i32 - 16, (cell / 640 % 48) as i32 - 16, (cell % 640) as i32 - 128);
        return format!("{} light at ({x},{y},{z}): {} against {}", if i % 2 == 0 { "sky" } else { "block" }, a.light[i], b.light[i]);
    }
    "no difference".into()
}

/// The bytes of one tag of a chunk's `Level` (None: the tag is not there).
fn tag_bytes(level: &mc_core::nbt::NbtCompound, key: &str) -> Option<Vec<u8>> {
    let v = level.get(key)?.clone();
    let mut c = mc_core::nbt::NbtCompound::new();
    c.put("v", v);
    Some(mc_core::nbt::write(&mc_core::nbt::NamedCompound { name: Default::default(), compound: c }).unwrap())
}

fn ser(v: &mc_core::nbt::Nbt) -> Vec<u8> {
    let mut c = mc_core::nbt::NbtCompound::new();
    c.put("v", v.clone());
    mc_core::nbt::write(&mc_core::nbt::NamedCompound { name: Default::default(), compound: c }).unwrap()
}

/// What differs between the band blobs `MCRS.Deep` / `MCRS.High` of two saves of a chunk (decoded: the compressed bytes may differ with equal content).
fn blob_diff(a: &mc_core::nbt::NbtCompound, b: &mc_core::nbt::NbtCompound, key: &str) -> Option<String> {
    use mc_core::nbt::Nbt;
    let blob = |c: &mc_core::nbt::NbtCompound| match c.get(key) {
        Some(Nbt::ByteArray(v)) => Some(mc_core::nbt::read_zlib(v).expect("a readable blob").compound),
        _ => None,
    };
    let (ba, bb) = (blob(a), blob(b));
    let (ba, bb) = match (ba, bb) {
        (None, None) => return None,
        (Some(x), Some(y)) => (x, y),
        (x, _) => return Some(format!("{key} is only in the {} save", if x.is_some() { "first" } else { "second" })),
    };
    let keys: std::collections::BTreeSet<String> = ba.iter().chain(bb.iter()).map(|(k, _)| k.to_string()).collect();
    for k in keys {
        match (ba.get(&k), bb.get(&k)) {
            (Some(Nbt::List(x)), Some(Nbt::List(y))) => {
                if x.elements.len() != y.elements.len() {
                    return Some(format!("{key}.{k}: {} elements against {}", x.elements.len(), y.elements.len()));
                }
                for (i, (p, q)) in x.elements.iter().zip(&y.elements).enumerate() {
                    // (the stored light of a band is a cache: parsing the band computes it again, and the light the two worlds read is compared separately)
                    let bare = |v: &Nbt| match v {
                        Nbt::Compound(c) if k == "Sections" => {
                            let mut c2 = mc_core::nbt::NbtCompound::new();
                            for (kk, vv) in c.iter() {
                                if !matches!(kk.to_string().as_str(), "BlockLight" | "SkyLight") {
                                    c2.put(kk.to_string().as_str(), vv.clone());
                                }
                            }
                            ser(&Nbt::Compound(c2))
                        }
                        other => ser(other),
                    };
                    if bare(p) != bare(q) {
                        let detail = match (p, q) {
                            (Nbt::Compound(p), Nbt::Compound(q)) => p.iter().find(|(kk, v)| q.get(kk.to_string().as_str()).is_none_or(|w| ser(v) != ser(w))).map(|(kk, _)| kk.to_string()).unwrap_or_default(),
                            _ => String::new(),
                        };
                        return Some(format!("{key}.{k}[{i}] differs (tag {detail})"));
                    }
                }
            }
            (x, y) => {
                if x.map(ser) != y.map(ser) {
                    return Some(format!("{key}.{k} differs"));
                }
            }
        }
    }
    None
}

/// What the last steps were (printed when an invariant fails or the world panics).
static LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());
fn log_tail() -> std::sync::MutexGuard<'static, Vec<String>> {
    LOG.lock().unwrap_or_else(|e| e.into_inner())
}
fn note(s: String) {
    let mut l = LOG.lock().unwrap_or_else(|e| e.into_inner());
    if l.len() >= if std::env::var_os("WG_FUZZ_WATCH").is_some() { 400 } else { 40 } {
        l.remove(0);
    }
    l.push(s);
}

fn pick_y(rng: &mut Lcg) -> i32 {
    if rng.next(10) < 7 {
        (EDGE_ROWS[rng.next(EDGE_ROWS.len() as u64) as usize] + rng.range(-1, 2)).clamp(-128, 511)
    } else {
        rng.range(-128, 512)
    }
}

/// The palette of placed blocks: (id, metadata). Pistons face any way, torches stand on their side, sand and water move.
fn pick_block(rng: &mut Lcg) -> (i32, i32) {
    match rng.next(24) {
        0..=3 => (0, 0),
        4 | 5 => (STONE, 0),
        6 => (3, 0),
        7 => (GLASS, 0),
        8 => (GLOWSTONE, 0),
        9 => (TORCH, rng.range(1, 6)),
        10 | 11 => (SAND, 0),
        12 => (13, 0),
        13 | 14 => (8, 0),
        15 => (10, 0),
        16 => (152, 0),
        17 | 18 => (33, rng.range(0, 6)),
        19 => (29, rng.range(0, 6)),
        20 => (54, 2),
        21 => (7, 0),
        22 => (46, 0),
        _ => (89, 0),
    }
}

struct Run {
    w: World,
    dir: std::path::PathBuf,
    rng: Lcg,
    player: (f64, f64, f64),
    edits: u32,
    cycles: u32,
    wakes: u32,
}

impl Run {
    fn edit(&mut self) {
        let (x, z) = (self.rng.range(-6, 22), self.rng.range(-6, 22));
        let y = pick_y(&mut self.rng);
        let (id, meta) = pick_block(&mut self.rng);
        note(format!("set ({x},{y},{z}) = {id}:{meta}"));
        if self.w.set_block_with_metadata(x, y, z, id, meta, 3) {
            self.edits += 1;
        }
        // a cell is dug or filled with a neighbour: a pocket that traps light and a column that carries sand
        if self.rng.next(4) == 0 {
            let (dx, dz) = [(1, 0), (-1, 0), (0, 1), (0, -1)][self.rng.next(4) as usize];
            note(format!("set ({},{y},{}) = air", x + dx, z + dz));
            self.w.set_block_with_metadata(x + dx, y, z + dz, 0, 0, 3);
        }
        self.check_light_near(y);
    }

    fn explode(&mut self) {
        let (x, z) = (self.rng.range(0, 16) as f64 + 0.5, self.rng.range(0, 16) as f64 + 0.5);
        let y = pick_y(&mut self.rng);
        let power = 2.0 + self.rng.next(3) as f32;
        note(format!("explode ({x},{y},{z}) power {power}"));
        self.w.explode(None, x, y as f64, z, power);
        self.check_light_near(y);
    }

    fn entity(&mut self) {
        let (x, z) = (self.rng.range(0, 16) as f64 + 0.5, self.rng.range(0, 16) as f64 + 0.5);
        let y = pick_y(&mut self.rng) as f64;
        note(format!("entity at ({x},{y},{z})"));
        match self.rng.next(3) {
            0 => {
                self.w.add_entity_id(Entity::XpOrb(XpOrbEntity::new(x, y, z, 3, 0)));
            }
            1 => {
                let mut pig = self.w.new_animal(MobKind::Pig, x, y, z);
                World::set_position_and_angles(&mut pig.base, &mut pig.living, x, y, z, 0.0, 0.0);
                self.w.add_entity(Entity::PathMob(Box::new(pig)));
            }
            _ => {
                // sand over a gap, which falls as an entity across the edges
                self.w.set_block_with_metadata(x as i32, y as i32, z as i32, SAND, 0, 3);
            }
        }
    }

    fn ticks(&mut self, n: u32) {
        note(format!("{n} ticks, player at y {}", self.player.1));
        for _ in 0..n {
            self.w.tick_sandbox(vec![self.player]);
        }
    }

    fn move_player(&mut self) {
        let y = PLAYER_Y[self.rng.next(PLAYER_Y.len() as u64) as usize];
        self.player = (self.rng.range(0, 16) as f64 + 0.5, y, self.rng.range(0, 16) as f64 + 0.5);
        note(format!("player to y {y}, 120 ticks of clock"));
        // a sleep / wake cycle: the clock jumps past the grace, the sweeps run
        for _ in 0..3 {
            self.w.time += 60;
            self.w.players = vec![self.player];
            self.w.band_sweep();
        }
        self.wakes += 1;
        // bands that fell asleep with the player away come back through a read, entities and ticks with them
        self.ticks(2);
    }

    fn evict(&mut self) {
        let band = if self.rng.next(2) == 0 { Band::Deep } else { Band::High };
        let (cx, cz) = (self.rng.range(-1, 2), self.rng.range(-1, 2));
        note(format!("evict {band:?} of ({cx},{cz})"));
        self.w.evict_band(cx, cz, band);
        if self.rng.next(2) == 0 {
            self.w.add_band_ticket(cx, cz, band, 30);
        }
    }

    /// The cells of the middle column near row `y` are what the light rules make them (a cheap window; the whole column is checked every few steps).
    fn check_light_near(&mut self, y: i32) {
        // (a band that went to sleep with nothing to store is "loaded" but unlit until something makes it ready: light reads see its approximation, by design)
        for (cx, cz) in (-1..=1).flat_map(|cx| (-1..=1).map(move |cz| (cx, cz))) {
            for band in Band::ALL {
                self.w.make_band_readable(cx, cz, band);
            }
        }
        let bad = self.w.band_light_violations(0, 0, y - 18, y + 18);
        if !bad.is_empty() {
            let (bx, by, bz, ..) = bad[0];
            let around = around_cell(&mut self.w, bx, by, bz);
            let h = self.w.chunk(0, 0).map(|c| c.height_map[((bz & 15) * 16 + (bx & 15)) as usize]);
            panic!("light is not a fixed point near y {y}: {} cells, first {:?}\nheight there {h:?}\n  {around}\nlast steps: {:#?}", bad.len(), &bad[..bad.len().min(5)], log_tail());
        }
    }

    fn check_light_all(&mut self) {
        // (a read in each band, so that nothing is an approximation: a band out of memory is skipped by the check)
        parse_all(&mut self.w);
        let bad = self.w.band_light_violations(0, 0, -128, 511);
        assert!(bad.is_empty(), "light is not a fixed point: {} cells, first {:?}\nlast steps: {:#?}", bad.len(), &bad[..bad.len().min(5)], log_tail());
    }

    /// Saves, loads the files into a second world and compares everything; then goes on with the loaded world (the changed-section bits and
    /// the dormant content must survive the round trip too).
    fn save_load_cycle(&mut self, tag: &str) {
        note("save and load".into());
        // (nothing may be in flight: the pending block changes of the saved chunks are in their lists)
        self.w.save_all_chunks().unwrap();
        parse_all(&mut self.w);
        for (cx, cz) in (-1..=1).flat_map(|cx| (-1..=1).map(move |cz| (cx, cz))) {
            let bad = self.w.band_light_violations(cx, cz, -128, 511);
            if !bad.is_empty() {
                let (x, y, z, ..) = bad[0];
                let here = around_cell(&mut self.w, x, y, z);
                panic!("{tag}: the live light of ({cx},{cz}) is not a fixed point: {} cells, first {:?}\n  {here}\nlast steps: {:#?}", bad.len(), &bad[..bad.len().min(5)], log_tail());
            }
        }
        let live = snapshot(&mut self.w, true);
        let keys = loaded_keys(&self.w);
        assert_eq!(keys.len(), self.w.loaded_chunk_count(), "every loaded chunk is within 8 of the origin");
        let mut loaded = loaded_world(&self.dir, SEED, &keys);
        parse_all(&mut loaded);
        for (cx, cz) in (-1..=1).flat_map(|cx| (-1..=1).map(move |cz| (cx, cz))) {
            let bad = loaded.band_light_violations(cx, cz, -128, 511);
            if !bad.is_empty() {
                let (x, y, z, ..) = bad[0];
                let there = around_cell(&mut loaded, x, y, z);
                let here = around_cell(&mut self.w, x, y, z);
                panic!("{tag}: the loaded light of ({cx},{cz}) is not a fixed point: {} cells, first {:?}\nloaded:\n  {there}\nlive:\n  {here}\nlast steps: {:#?}", bad.len(), &bad[..bad.len().min(5)], log_tail());
            }
        }
        let back = snapshot(&mut loaded, true);
        if live != back {
            let d = first_diff(&live, &back);
            let around = |w: &mut World| -> String {
                let Some(i) = live.light.iter().zip(&back.light).position(|(x, y)| x != y) else { return String::new() };
                let cell = i / 2;
                around_cell(w, (cell / (48 * 640)) as i32 - 16, (cell % 640) as i32 - 128, (cell / 640 % 48) as i32 - 16)
            };
            let (l1, l2) = (around(&mut self.w), around(&mut loaded));
            panic!("{tag}: saved != loaded: {d}\nlive:\n  {l1}\nloaded:\n  {l2}\nlast steps: {:#?}", log_tail());
        }
        // the second save of the loaded world is the same NBT (the stored sections stay stored, the pristine ones are not made stored by a load)
        let dir2 = temp_dir(&format!("{tag}-again"));
        std::fs::create_dir_all(&dir2).unwrap();
        loaded.storage = Some(RegionStorage::new(&dir2));
        // (a loaded chunk nobody changed is not saved again, like a vanilla one: this check wants every chunk written)
        for &(cx, cz) in &keys {
            loaded.chunk_mut(cx, cz).expect("loaded").mark_dirty();
        }
        loaded.save_all_chunks().unwrap();
        for cx in -1..=1 {
            for cz in -1..=1 {
                let a = RegionStorage::new(&self.dir).read(cx, cz).expect("saved chunk");
                let b = RegionStorage::new(&dir2).read(cx, cz).expect("saved again");
                let (la, lb) = (a.get_compound("Level").unwrap().clone(), b.get_compound("Level").unwrap().clone());
                for key in ["MCRS.Deep", "MCRS.High"] {
                    let d = blob_diff(&la, &lb, key);
                    assert!(d.is_none(), "{tag}: chunk ({cx},{cz}): {}\nlast steps: {:#?}", d.unwrap_or_default(), log_tail());
                }
                for key in ["MCRS.Bands", "MCRS.Heights", "MCRS.Format", "Sections", "HeightMap"] {
                    assert!(tag_bytes(&la, key) == tag_bytes(&lb, key), "{tag}: chunk ({cx},{cz}): the tag {key} changed in the second save\nlast steps: {:#?}", log_tail());
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir2);
        loaded.storage = Some(RegionStorage::new(&self.dir));
        self.w = loaded;
        self.cycles += 1;
    }
}

/// One fuzz run: `steps` random steps, a save / load cycle every 40, the invariants at the end. Returns (edits, cycles, band wake cycles).
fn run(seed: u64, steps: u64) -> (u32, u32, u32) {
    let dir = temp_dir(&format!("run{seed}"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut r = Run { w: fresh_world(Some(&dir), SEED, true), dir: dir.clone(), rng: Lcg(seed.wrapping_mul(0x9E3779B97F4A7C15) ^ 0xD9), player: (8.5, 64.0, 8.5), edits: 0, cycles: 0, wakes: 0 };
    parse_all(&mut r.w);
    log_tail().clear();
    for step in 0..steps {
        match r.rng.next(20) {
            0..=8 => r.edit(),
            9 | 10 => r.explode(),
            11 | 12 => r.entity(),
            13 | 14 => {
                let n = r.rng.range(1, 9) as u32;
                r.ticks(n);
            }
            15 | 16 => r.move_player(),
            17 => r.evict(),
            18 => {
                // a quiet moment: the whole column's light
                r.ticks(6);
                r.check_light_all();
            }
            _ => {
                let n = r.rng.range(20, 60) as u32;
                r.ticks(n);
            }
        }
        if let Ok(wc) = std::env::var("WG_FUZZ_WATCH") {
            let v: Vec<i32> = wc.split(",").map(|x| x.trim().parse().unwrap()).collect();
            let st = (r.w.get_block(v[0], v[1], v[2]), r.w.get_light(LightType::Block, v[0], v[1], v[2]));
            note(format!("WATCH step {step}: block {} light {}", st.0, st.1));
        }
        if step % 40 == 39 {
            r.save_load_cycle(&format!("s{seed}-{step}"));
        }
        // no entity out of the world, none in a band that is not awake
        let (void, top) = (r.w.void_y(), r.w.max_y() as f64);
        for id in r.w.entity_order.clone() {
            if let Some(e) = r.w.entity_map.get(&id) {
                let b = e.base();
                // (an entity is removed in the tick after it passes the void line, so one fall step below it is normal; a mob that fell below it takes void damage in 4-point hits, 10 ticks apart, so it falls on for 25 ticks or so; a falling block does not take part in the void rule, it drops after 100 ticks of falling outside the world)
                let dying = matches!(e, Entity::PathMob(m) if m.base.y >= void - 160.0) || matches!(e, Entity::FallingBlock(f) if f.falling_ticks <= 101);
                assert!(b.removed || dying || (b.y >= void - 8.0 && b.y < top + 64.0), "step {step}: an entity at y {} lives outside the world: {}", b.y, format!("{e:?}").chars().take(90).collect::<String>());
            }
        }
    }
    // the end: a settled world, the whole-column light, one more round trip
    r.ticks(40);
    r.check_light_all();
    r.save_load_cycle(&format!("s{seed}-end"));

    // a pristine deep section is the generator's: every deep section the world does NOT store equals a fresh world's, and a world nobody touched stores no band
    parse_all(&mut r.w);
    let mut reference = fresh_world(None, SEED, false);
    parse_all(&mut reference);
    let mut pristine_sections = 0;
    for cx in -1..=1 {
        for cz in -1..=1 {
            let stored: Vec<i32> = r.w.chunk(cx, cz).unwrap().ext.as_ref().unwrap().stored_sections(Band::Deep).iter().map(|(sy, _)| *sy).collect();
            for sy in -8..0 {
                if stored.contains(&sy) {
                    continue;
                }
                pristine_sections += 1;
                for i in 0..4096 {
                    let (x, y, z) = (cx * 16 + (i & 15), sy * 16 + (i >> 8), cz * 16 + ((i >> 4) & 15));
                    assert_eq!(r.w.get_block(x, y, z), reference.get_block(x, y, z), "the pristine deep section {sy} of ({cx},{cz}) differs from the generated one at ({x},{y},{z})");
                }
            }
        }
    }
    assert!(pristine_sections > 0, "the run left some deep section untouched");
    let _ = std::fs::remove_dir_all(&dir);
    (r.edits, r.cycles, r.wakes)
}

#[test]
fn the_fuzzer_finds_no_panic_and_keeps_light_storage_and_regeneration_consistent_at_the_band_edges() {
    let (seeds, steps) = (env_n("WG_FUZZ_SEEDS", 2), env_n("WG_FUZZ_STEPS", 120));
    let totals = big(move || {
        let mut t = (0, 0, 0);
        for seed in env_n("WG_FUZZ_FROM", 1)..env_n("WG_FUZZ_FROM", 1) + seeds {
            let r = std::panic::catch_unwind(|| run(seed, steps));
            match r {
                Ok((e, c, w)) => {
                    t = (t.0 + e, t.1 + c, t.2 + w);
                }
                Err(p) => {
                    eprintln!("fuzz seed {seed} failed after: {:#?}", log_tail());
                    std::panic::resume_unwind(p);
                }
            }
        }
        t
    });
    eprintln!("fuzz: {seeds} seeds x {steps} steps: {} edits, {} save/load cycles, {} sleep/wake cycles", totals.0, totals.1, totals.2);
    assert!(totals.0 > 20 * seeds as u32 && totals.1 >= seeds as u32 && totals.2 > 0, "the fuzzer really did something: {totals:?}");
}

/// The check can fail: a wrong block in the loaded world and a wrong light value are found by the comparison.
#[test]
fn the_comparison_notices_a_difference() {
    big(|| {
        let mut a = fresh_world(None, SEED, false);
        let mut b = fresh_world(None, SEED, false);
        parse_all(&mut a);
        parse_all(&mut b);
        let (sa, sb) = (snapshot(&mut a, true), snapshot(&mut b, true));
        assert!(sa == sb, "two equal worlds: {}", first_diff(&sa, &sb));
        b.set_block_with_metadata(3, 300, 3, STONE, 0, 3);
        assert!(snapshot(&mut a, true) != snapshot(&mut b, true));
        b.set_block_with_metadata(3, 300, 3, 0, 0, 3);
        let sb = snapshot(&mut b, true);
        assert!(snapshot(&mut a, true) == sb, "dug again: the same");
        let cur = b.get_light(LightType::Block, 3, 400, 3);
        b.set_light(LightType::Block, 3, 400, 3, (cur + 5).min(15) - if cur >= 10 { 10 } else { 0 });
        let sb = snapshot(&mut b, true);
        assert!(snapshot(&mut a, true) != sb);
        assert!(!b.band_light_violations(0, 0, 390, 410).is_empty());
        assert_ne!(a.band_status(0, 0, Band::High), BandStatus::Awake);
    });
}

// ---- regression tests of the bugs the fuzzer found (each failed before its fix) ----

/// A tall world of the flat chunks -2..=2 with the deep band solid stone (no generator).
fn plain_tall_world() -> World {
    let mut w = World::new(true);
    w.set_bounds(WorldBounds::TALL);
    w.do_mob_spawning = false;
    w.set_deep_fill(mc_core::world::DeepFill::Stone);
    for cx in -2..=2 {
        for cz in -2..=2 {
            w.insert_chunk(flat_chunk(cx, cz));
        }
    }
    w
}

/// An emitter inside a section that is solid otherwise (glowstone in the deep band's stone) lights its own cell after the band went out of memory and came back.
#[test]
fn an_emitter_in_a_solid_deep_section_keeps_its_light_through_an_eviction() {
    let mut w = plain_tall_world();
    assert!(w.set_block_with_metadata(3, -60, 3, GLOWSTONE, 0, 3));
    assert_eq!(w.get_light(LightType::Block, 3, -60, 3), 15);
    assert!(w.evict_band(0, 0, Band::Deep));
    w.get_block(3, -60, 3);
    assert_eq!(w.get_light(LightType::Block, 3, -60, 3), 15, "the glowstone's own cell");
    // and the neighbour it is dug open to
    assert!(w.set_block_with_metadata(4, -60, 3, 0, 0, 3));
    assert_eq!(w.get_light(LightType::Block, 4, -60, 3), 14);
}

/// A water block in the world's top row takes 15 less its opacity from the open sky above the world, when the high band loads as when a block changes.
#[test]
fn the_top_row_of_the_world_is_lit_by_the_sky_above_it_when_the_band_loads() {
    let mut w = plain_tall_world();
    assert!(w.set_block_with_metadata(5, 511, 5, 9, 0, 3));
    let live = w.get_light(LightType::Sky, 5, 511, 5);
    assert_eq!(live, 12, "water (opacity 3) under the open sky");
    assert!(w.evict_band(0, 0, Band::High));
    w.get_block(5, 400, 5);
    assert_eq!(w.get_light(LightType::Sky, 5, 511, 5), 12, "the same after the band was parsed again");
    assert!(w.band_light_violations(0, 0, 400, 511).is_empty());
}

/// The light a lava lake or torch in the core band throws above y 255 is not stored (the empty high band has no blob), and was lost on a reload.
#[test]
fn light_thrown_over_the_core_edge_survives_a_reload_into_an_empty_high_band() {
    let dir = temp_dir("edge-light");
    std::fs::create_dir_all(&dir).unwrap();
    let live = {
        let mut w = plain_tall_world();
        w.storage = Some(RegionStorage::new(&dir));
        for x in 0..3 {
            assert!(w.set_block_with_metadata(x, 254, 4, GLOWSTONE, 0, 3));
        }
        let l = (0..6).map(|dy| w.get_light(LightType::Block, 1, 255 + dy, 4)).collect::<Vec<_>>();
        assert_eq!(l, vec![14, 13, 12, 11, 10, 9], "the light climbs into the high band");
        w.save_all_chunks().unwrap();
        l
    };
    let mut loaded = new_world(Some(&dir), SEED);
    loaded.set_deep_fill(mc_core::world::DeepFill::Stone);
    for cx in -2..=2 {
        for cz in -2..=2 {
            loaded.load_chunk(cx, cz);
        }
    }
    let after = (0..6).map(|dy| loaded.get_light(LightType::Block, 1, 255 + dy, 4)).collect::<Vec<_>>();
    assert_eq!(after, live, "the rows above 255 read what they read before the save");
    let _ = std::fs::remove_dir_all(&dir);
}
