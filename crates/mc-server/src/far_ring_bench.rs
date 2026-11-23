//! Cost of the server's far ring (SRV-RD) for one player at render distance 80 (view 20, ring 80): a measurement, not a test of behaviour. Runs only with the env
//! `FAR_BENCH=1` (the body is skipped otherwise, so the suites and the flake gate pass it at once), and then ends by panicking with its result lines, which is what
//! `remote.py test --summary` prints: `remote.py test --vm oracle --summary --no-goldens -- --profile release -p mc-server -k far_ring_bench --test-timeout 0 --env FAR_BENCH=1`.
//! Instruction counts need a PMU (Linux `perf_event_open`, user space only); without one the CPU time columns are all there is.
//!
//! The world: a 32x32 tile of real terrain (the default generator) is generated and saved, then copied to every chunk of a 199 x 199 square round the spawn, so the
//! save has real chunk sizes for about 40 000 chunks without generating them. Each stage is a fresh server on that save with creative players (nobody dies), the
//! real view loaded, then the ring switched on. Ticks run at 50 ms so the reader threads get real time. Measured: the tick thread's instructions per tick (ring off
//! vs on: during the fill, in steady state, and while one player walks at sprint speed), the reader threads (instructions and CPU time), the bytes of the outbox
//! (parsed frame by frame), the fill time at a fixed rate of 12 and with the HZ-2 pacer (an ideal client, and links of 100 and 20 Mbit/s simulated by delaying the acks),
//! the memory of the ring state, and four players at different spots.

use crate::Server;
use mc_core::entity::Entity;
use mc_core::far_read::{FarRead, FarReader};
use mc_core::nbt::Nbt;
use mc_core::world::storage::RegionStorage;
use mc_core::world::{ChunkSource, World};
use mc_net::chunk_pace as cp;
use mc_net::far_ring as fr;
use mc_net::packets::{CustomPayload, WorldChunk, WorldChunks};
use mc_net::{In, Packet};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const SEED: i64 = 7;
const VIEW: i32 = 20;
const RING: i32 = 80;
/// The tile of real terrain that is generated, in chunks.
const TILE: i32 = 32;
/// The other three players of the four-player run stand this many chunks east and south of the first.
const OFF: i32 = 32;
/// Blocks a tick at sprint speed (5.612 blocks a second).
const SPRINT: f64 = 0.2806;

#[cfg(target_os = "linux")]
pub(crate) mod hw {
    extern "C" {
        fn syscall(num: i64, ...) -> i64;
        fn clock_gettime(id: i32, ts: *mut Ts) -> i32;
        fn close(fd: i32) -> i32;
    }

    #[repr(C)]
    struct Ts {
        s: i64,
        ns: i64,
    }

    /// An instruction counter (user space) of one thread; `open(0)` is the calling thread.
    pub struct Counter(i32);

    impl Counter {
        pub fn open(tid: i32) -> Option<Counter> {
            for attempt in 0..2 {
                let mut attr = [0u64; 14];
                attr[0] = 112u64 << 32; // type 0 = HARDWARE, size 112
                attr[1] = 1; // INSTRUCTIONS
                attr[5] = (1 << 5) | (1 << 6); // exclude_kernel, exclude_hv
                let fd = unsafe { syscall(298, attr.as_ptr(), tid, -1i32, -1i32, 8u64) } as i32;
                if fd >= 0 {
                    return Some(Counter(fd));
                }
                if attempt == 0 {
                    let _ = std::process::Command::new("sudo").args(["-n", "sysctl", "-w", "kernel.perf_event_paranoid=1"]).output();
                }
            }
            None
        }

        pub fn read(&self) -> u64 {
            use std::io::Read;
            use std::os::fd::FromRawFd;
            // (a perf event fd reads as one u64; the File must not close it)
            let mut f = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(self.0) });
            let mut buf = [0u8; 8];
            f.read_exact(&mut buf).map_or(0, |()| u64::from_le_bytes(buf))
        }
    }

    impl Drop for Counter {
        fn drop(&mut self) {
            unsafe { close(self.0) };
        }
    }

    /// CPU time in ns: 3 = this thread, 2 = the whole process.
    pub fn cpu_ns(id: i32) -> u64 {
        let mut t = Ts { s: 0, ns: 0 };
        unsafe { clock_gettime(id, &mut t) };
        (t.s as u64) * 1_000_000_000 + t.ns as u64
    }

    /// The reader threads of the far ring (`far-ring-N`): (tid, utime + stime in clock ticks of 10 ms).
    pub fn far_threads() -> Vec<(i32, u64)> {
        let mut v = Vec::new();
        let Ok(rd) = std::fs::read_dir("/proc/self/task") else { return v };
        for e in rd.flatten() {
            let Some(tid) = e.file_name().to_str().and_then(|s| s.parse::<i32>().ok()) else { continue };
            let comm = std::fs::read_to_string(e.path().join("comm")).unwrap_or_default();
            if !comm.trim().starts_with("far-ring") {
                continue;
            }
            let stat = std::fs::read_to_string(e.path().join("stat")).unwrap_or_default();
            let Some(p) = stat.rfind(')') else { continue };
            let f: Vec<&str> = stat[p + 1..].split_whitespace().collect();
            let t = |i: usize| f.get(i).and_then(|x| x.parse::<u64>().ok()).unwrap_or(0);
            v.push((tid, t(11) + t(12)));
        }
        v
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) mod hw {
    pub struct Counter;
    impl Counter {
        pub fn open(_tid: i32) -> Option<Counter> {
            None
        }
        pub fn read(&self) -> u64 {
            0
        }
    }
    pub fn cpu_ns(_id: i32) -> u64 {
        0
    }
    pub fn far_threads() -> Vec<(i32, u64)> {
        Vec::new()
    }
}

struct Temp(PathBuf);
impl Temp {
    fn new() -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-farbench-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn new_world(dir: &Path) -> World {
    let mut world = World::new(true);
    world.source = Some(Box::new(ChunkSource::new(SEED, mc_core::biome_layer::WorldGeneratorType::Default, false)));
    world.storage = Some(RegionStorage::new(dir.to_path_buf()));
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    world
}

fn dir_bytes(dir: &Path) -> u64 {
    std::fs::read_dir(dir.join("region")).map(|rd| rd.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum()).unwrap_or(0)
}

/// Generates the tile of real terrain round the spawn, saves it and copies it over the square the rings of all players need. Returns the spawn point.
fn build(dir: &Path) -> (i32, i32, i32) {
    let mut world = new_world(dir);
    let spawn = mc_core::server::init_spawn_point(&mut world, SEED);
    world.spawn_point = spawn;
    let (sx, sz) = (spawn.0 >> 4, spawn.2 >> 4);
    let (tx, tz) = (sx - TILE / 2, sz - TILE / 2);
    for dx in 0..TILE {
        for dz in 0..TILE {
            world.load_chunk(tx + dx, tz + dz);
        }
    }
    world.save_all_chunks().expect("the tile saves");
    drop(world);
    let mut st = RegionStorage::new(dir.to_path_buf());
    let roots: Vec<Option<mc_core::nbt::NbtCompound>> = (0..TILE * TILE).map(|i| st.read(tx + i / TILE, tz + i % TILE)).collect();
    let (x0, x1, z0, z1) = (sx - RING - 3, sx + RING + OFF + 3, sz - RING - 3, sz + RING + OFF + 3);
    for cx in x0..=x1 {
        for cz in z0..=z1 {
            let (dx, dz) = ((cx - tx).rem_euclid(TILE), (cz - tz).rem_euclid(TILE));
            if cx - tx == dx && cz - tz == dz {
                continue; // (the tile itself is saved)
            }
            let Some(root) = &roots[(dx * TILE + dz) as usize] else { continue };
            let mut root = root.copy();
            if let Some(level) = root.get_compound_mut("Level") {
                level.put("xPos", Nbt::Int(cx));
                level.put("zPos", Nbt::Int(cz));
                // (their positions are absolute: a copy would refuse to load; the far ring strips both anyway)
                level.put("Entities", Nbt::List(mc_core::nbt::NbtList::new()));
                level.put("TileEntities", Nbt::List(mc_core::nbt::NbtList::new()));
                level.remove("TileTicks");
            }
            st.write(cx, cz, &root);
        }
    }
    st.flush().expect("the square saves");
    spawn
}

/// What the link of one player does with the acks of the HZ-2 pacer: the bytes sent are queued, the link drains `rate` bytes a tick (None: an ideal link) and
/// the client acks a batch two ticks after its last byte arrived.
#[derive(Default)]
struct Link {
    rate: Option<u64>,
    enq: u64,
    drained: u64,
    batches: VecDeque<(u64, u32)>,
    deliver: VecDeque<(i32, u32)>,
    peak_queue: u64,
    queue_sum: u64,
    ticks: u64,
}

struct Stage {
    server: Server,
    idx: Vec<usize>,
    links: Vec<Link>,
    expect: HashSet<(i32, i32)>,
    parse_errors: u32,
}

/// A fresh server on the save, view 20, creative players at the spawn plus (`offs`, in chunks) from it, each registered for the far ring at render distance 80
/// and for zstd; with `auto` the HZ-2 pacer and the dedicated server's byte cap, else the fixed rate 12. The ring is off (`far_max` 0) until the bench turns it on.
fn stage(dir: &Path, spawn: (i32, i32, i32), offs: &[(i32, i32)], auto: bool) -> Stage {
    let mut world = new_world(dir);
    world.spawn_point = spawn;
    let mut server = Server::new(world, VIEW, 20, 0);
    {
        let n = server.net();
        n.arbitrary_attr_hashes = true;
        n.net_mode = true;
        n.default_game_mode = 1;
        n.chunk_send_rate = 12;
        n.far_max = 0;
        n.far_threads = 2;
        if auto {
            n.chunk_send_auto = true;
            n.chunk_bytes_cap = crate::REMOTE_CHUNK_BYTES_PER_TICK;
        }
        // (the dedicated server's default of `far-upload-limit`; the integrated server has none)
        n.far_upload_bytes_per_tick = crate::far_upload_bytes_per_tick(8);
    }
    let mut idx = Vec::new();
    for (k, &(ox, oz)) in offs.iter().enumerate() {
        server.world.spawn_point = if (ox, oz) == (0, 0) { spawn } else { (spawn.0 + 16 * ox, 200, spawn.2 + 16 * oz) };
        let i = server.login(&format!("far{k}"));
        let n = server.net();
        n.players[i].far.registered = true;
        n.players[i].far.client_rd = RING;
        n.players[i].zstd_wire = true;
        n.players[i].fb_level = mc_core::fallback::sub_ceiling();
        n.players[i].pace.registered = auto;
        idx.push(i);
    }
    server.world.spawn_point = spawn;
    let links = offs.iter().map(|_| Link::default()).collect();
    Stage { server, idx, links, expect: HashSet::new(), parse_errors: 0 }
}

#[derive(Default, Clone)]
struct Tick {
    ins: u64,
    cpu_ns: u64,
    far_n: u64,
    far_bytes: u64,
    real_bytes: u64,
    unload_bytes: u64,
    marker_bytes: u64,
    other_bytes: u64,
    pending: u32,
    sent_cum: u64,
    queue: u64,
}

/// Takes the outbox of player slot `k` apart frame by frame, adds its bytes to `t` by kind and runs the link.
fn classify(s: &mut Stage, k: usize, t: &mut Tick) {
    let i = s.idx[k];
    let out = std::mem::take(&mut s.server.net().players[i].outbox);
    t.pending += s.server.net().players[i].pending_chunks.len() as u32;
    let mut pos = 0;
    while pos < out.len() {
        let id = out[pos];
        let rest = &out[pos + 1..];
        let mut r = In::new(rest);
        let ok;
        let mut batch = None;
        enum Kind {
            Other,
            Marker,
            FarOrReal(Option<(i32, i32)>),
            Unload,
            RealUnload,
        }
        let mut kind = Kind::Other;
        match id {
            250 => {
                let mut c = CustomPayload::default();
                ok = c.read(&mut r).is_ok();
                if ok {
                    kind = Kind::Marker;
                    let ch = c.channel.to_string();
                    if ch == fr::CHANNEL {
                        if let Some((fr::Mark::Expect, keys)) = c.data.as_deref().and_then(fr::decode) {
                            s.expect.extend(keys);
                        }
                    } else if ch == cp::CHANNEL {
                        batch = c.data.as_deref().and_then(cp::decode_batch);
                    }
                }
            }
            56 => {
                let mut w = WorldChunks::default();
                ok = w.read(&mut r).is_ok();
                if ok {
                    let key = match (w.chunkX.as_deref(), w.chunkZ.as_deref()) {
                        (Some([x]), Some([z])) => Some((*x, *z)),
                        _ => None,
                    };
                    kind = Kind::FarOrReal(key);
                }
            }
            51 => {
                let mut w = WorldChunk::default();
                ok = w.read(&mut r).is_ok();
                if ok {
                    kind = if w.full && w.sectionsWithData == 0 { Kind::Unload } else { Kind::RealUnload };
                }
            }
            _ => match mc_net::create(id) {
                Some(mut p) => ok = p.read(&mut r).is_ok(),
                None => ok = false,
            },
        }
        if !ok {
            t.other_bytes += (out.len() - pos) as u64;
            s.parse_errors += 1;
            break;
        }
        let used = (1 + rest.len() - r.remaining()) as u64;
        pos += used as usize;
        match kind {
            Kind::Other => t.other_bytes += used,
            Kind::Marker => t.marker_bytes += used,
            Kind::Unload => t.unload_bytes += used,
            Kind::RealUnload => t.real_bytes += used,
            Kind::FarOrReal(key) => {
                if key.is_some_and(|k| s.expect.remove(&k)) {
                    t.far_n += 1;
                    t.far_bytes += used;
                } else {
                    t.real_bytes += used;
                }
            }
        }
        let l = &mut s.links[k];
        l.enq += used;
        if let Some(b) = batch {
            l.batches.push_back((l.enq, b.seq));
        }
    }
    let tick = s.server.net().ticks;
    let l = &mut s.links[k];
    l.drained = match l.rate {
        Some(rate) => (l.drained + rate).min(l.enq),
        None => l.enq,
    };
    while l.batches.front().is_some_and(|&(end, _)| end <= l.drained) {
        let (_, seq) = l.batches.pop_front().unwrap();
        l.deliver.push_back((tick + 2, seq));
    }
    let queue = l.enq - l.drained;
    l.peak_queue = l.peak_queue.max(queue);
    l.queue_sum += queue;
    l.ticks += 1;
    t.queue = t.queue.max(queue);
    while let Some(&(due, seq)) = s.links[k].deliver.front() {
        if due > tick {
            break;
        }
        s.links[k].deliver.pop_front();
        // (an ideal client: nothing waits to be meshed, and it meshes far faster than the floor)
        let data = cp::encode_ack(&cp::Ack { seq, backlog: 0, throughput: 2000 });
        s.server.net().pace_message(i, Some(&data));
    }
}

/// One server tick, with player 0 stepping `walk` blocks east first (the move is part of the measured tick: a handler does it inside the tick).
fn tick_one(s: &mut Stage, cnt: &Option<hw::Counter>, walk: Option<f64>) -> Tick {
    // (what the socket layer tells the server: the bytes of this player still queued on the link at the end of the last tick)
    for k in 0..s.idx.len() {
        let l = &s.links[k];
        s.server.net().players[s.idx[k]].write_backlog = (l.enq - l.drained) as usize;
    }
    let c0 = hw::cpu_ns(3);
    let i0 = cnt.as_ref().map_or(0, hw::Counter::read);
    if let Some(step) = walk {
        let i = s.idx[0];
        s.server.with_net(|net, world| {
            let eid = net.players[i].eid;
            if let Some(Entity::Player(p)) = world.entity_map.get_mut(&eid) {
                p.base.x += step;
            }
            net.player_manager_move(world, eid);
        });
    }
    s.server.tick();
    let i1 = cnt.as_ref().map_or(0, hw::Counter::read);
    let c1 = hw::cpu_ns(3);
    // (the brake follows the real time of a tick; the bench PC is not the question)
    s.server.net().far_brake = Default::default();
    let mut t = Tick { ins: i1 - i0, cpu_ns: c1 - c0, sent_cum: s.server.net().far_stats.sent, ..Default::default() };
    for k in 0..s.idx.len() {
        classify(s, k, &mut t);
    }
    t
}

/// The reader threads' instruction counters and CPU time since they were attached.
#[derive(Default)]
struct Probe {
    threads: Vec<(i32, hw::Counter, u64)>,
}

impl Probe {
    fn attach(&mut self) {
        if !self.threads.is_empty() {
            return;
        }
        for (tid, cpu) in hw::far_threads() {
            if let Some(c) = hw::Counter::open(tid) {
                self.threads.push((tid, c, cpu));
            }
        }
    }

    fn finish(&self) -> (u64, f64) {
        let now: HashMap<i32, u64> = hw::far_threads().into_iter().collect();
        let ins = self.threads.iter().map(|(_, c, _)| c.read()).sum();
        let cpu = self.threads.iter().map(|(tid, _, c0)| now.get(tid).copied().unwrap_or(*c0).saturating_sub(*c0)).sum::<u64>() as f64 / 100.0;
        (ins, cpu)
    }
}

struct Run {
    rows: Vec<Tick>,
    wall: Duration,
    proc_cpu_ns: u64,
    reader_ins: u64,
    reader_cpu_s: f64,
}

/// Ticks until `stop` (checked after each tick) or `max` ticks, one every `pace_ms`.
fn run(s: &mut Stage, cnt: &Option<hw::Counter>, max: usize, pace_ms: u64, walk: Option<f64>, probe: bool, stop: &mut dyn FnMut(&mut Stage, &[Tick]) -> bool) -> Run {
    let mut rows: Vec<Tick> = Vec::with_capacity(max.min(8000));
    let mut pr = Probe::default();
    let (start, p0) = (Instant::now(), hw::cpu_ns(2));
    for n in 0..max {
        rows.push(tick_one(s, cnt, walk));
        if probe && n < 10 {
            pr.attach();
        }
        if stop(s, &rows) {
            break;
        }
        let at = start + Duration::from_millis(pace_ms * (n as u64 + 1));
        let now = Instant::now();
        if at > now {
            std::thread::sleep(at - now);
        }
    }
    let (reader_ins, reader_cpu_s) = pr.finish();
    Run { rows, wall: start.elapsed(), proc_cpu_ns: hw::cpu_ns(2) - p0, reader_ins, reader_cpu_s }
}

/// The real view loaded and sent, then a while more.
fn warm(s: &mut Stage, cnt: &Option<hw::Counter>) {
    run(s, cnt, 4000, 10, None, false, &mut |s, rows| rows.len() >= 20 && s.idx.iter().all(|&i| s.server.net().players[i].pending_chunks.is_empty()));
    // (the world keeps settling for a while after the view is sent: chunk work, lighting; the baseline must not include that)
    run(s, cnt, 3000, 5, None, false, &mut |_, _| false);
    s.expect.clear();
    for l in &mut s.links {
        *l = Link { rate: l.rate, ..Default::default() };
    }
}

fn pct(v: &mut [u64], p: f64) -> u64 {
    if v.is_empty() {
        return 0;
    }
    v.sort_unstable();
    v[(((v.len() - 1) as f64) * p) as usize]
}

fn mb(b: u64) -> f64 {
    b as f64 / 1e6
}

/// One line of the result table: ticks, tick-thread instructions (mean, median, p99, max), CPU, bytes by kind, the whole process's CPU in cores.
fn describe(label: &str, r: &Run) -> String {
    let n = r.rows.len().max(1) as u64;
    let secs = r.wall.as_secs_f64();
    let mut ins: Vec<u64> = r.rows.iter().map(|t| t.ins).collect();
    let mean = ins.iter().sum::<u64>() / n;
    let (p50, p99, max) = (pct(&mut ins, 0.5), pct(&mut ins, 0.99), pct(&mut ins, 1.0));
    let cpu_us = r.rows.iter().map(|t| t.cpu_ns).sum::<u64>() as f64 / n as f64 / 1000.0;
    let sum = |f: fn(&Tick) -> u64| r.rows.iter().map(f).sum::<u64>();
    let (far, farb, realb, unl, mark, oth) = (sum(|t| t.far_n), sum(|t| t.far_bytes), sum(|t| t.real_bytes), sum(|t| t.unload_bytes), sum(|t| t.marker_bytes), sum(|t| t.other_bytes));
    let pend = r.rows.iter().filter(|t| t.pending > 0).count();
    let pend_peak = r.rows.iter().map(|t| t.pending).max().unwrap_or(0);
    let tot = farb + realb + unl + mark + oth;
    format!(
        "{label}: {} ticks {:.1} s | tick thread: mean {} p50 {} p99 {} max {} instr, {:.0} us cpu | far chunks {far} ({:.1} MB, {:.1} KB each), real {:.2} MB, unload {:.2} MB, markers {:.2} MB, other {:.2} MB, total {:.1} MB = {:.2} MB/s ({:.1} Mbit/s) | ticks with real chunks pending {pend} (peak {pend_peak}) | process cpu {:.2} cores | readers: {:.0} M instr, {:.1} s cpu",
        r.rows.len(),
        secs,
        mean,
        p50,
        p99,
        max,
        cpu_us,
        mb(farb),
        if far > 0 { farb as f64 / far as f64 / 1000.0 } else { 0.0 },
        mb(realb),
        mb(unl),
        mb(mark),
        mb(oth),
        mb(tot),
        mb(tot) / secs,
        mb(tot) * 8.0 / secs,
        r.proc_cpu_ns as f64 / 1e9 / secs,
        r.reader_ins as f64 / 1e6,
        r.reader_cpu_s,
    )
}

/// The fill is over: something was sent, and nothing in the last 300 ticks.
fn stalled(rows: &[Tick]) -> bool {
    let n = rows.len();
    n > 300 && rows[n - 1].sent_cum > 0 && rows[n - 1].sent_cum == rows[n - 301].sent_cum
}

/// The fill's milestones: the tick (and seconds of game time) at which 50 %, 90 % and 100 % of the far chunks the fill reached had been sent.
fn milestones(r: &Run) -> String {
    let total = r.rows.last().map_or(0, |t| t.sent_cum);
    let at = |p: u64| r.rows.iter().position(|t| t.sent_cum >= total * p / 100).map_or("not reached".to_string(), |i| format!("{:.0} s", (i + 1) as f64 * 0.05));
    format!("   {total} chunks reached; 50 % at {}, 90 % at {}, 100 % at {}", at(50), at(90), at(100))
}

fn link_line(s: &Stage) -> String {
    let l = &s.links[0];
    let rate = l.rate.map_or("ideal link".to_string(), |r| format!("link {:.0} Mbit/s", r as f64 * 8.0 * 20.0 / 1e6));
    let mean = l.queue_sum as f64 / l.ticks.max(1) as f64;
    let delay = |b: f64| l.rate.map_or(0.0, |r| b / r as f64 * 0.05);
    format!("   {rate}: queued on the link: mean {:.0} KB, peak {:.0} KB (a real chunk behind it waits {:.2} s at the mean, {:.2} s at the peak)", mean / 1000.0, l.peak_queue as f64 / 1000.0, delay(mean), delay(l.peak_queue as f64))
}

fn ring_memory(s: &mut Stage) -> String {
    let mut parts = Vec::new();
    for k in 0..s.idx.len() {
        let i = s.idx[k];
        let n = s.server.net().far_sent_keys(i).len();
        parts.push(format!("player {k}: {} chunks known, {:.2} MB", n, s.server.net().players[i].far.st.heap_bytes() as f64 / 1e6));
    }
    format!("   ring state memory: {}", parts.join("; "))
}

/// What one reader thread spends on one chunk, on this thread: the read (region file, inflate, NBT, chunk), the encode and the compression, for deflate and zstd.
fn sample(dir: &Path, cnt: &Option<hw::Counter>, center: (i32, i32), n: usize) -> Vec<String> {
    let cells = fr::ring_cells(center, VIEW, RING);
    let step = (cells.len() / n).max(1);
    let picks: Vec<(i32, i32)> = cells.iter().step_by(step).copied().take(n).collect();
    let mut reader = FarReader::new(dir.join("region"));
    let ins = || cnt.as_ref().map_or(0, hw::Counter::read);
    let mut out = Vec::new();
    for zstd in [false, true] {
        let (mut ri, mut ei, mut ci, mut raw, mut wire, mut ns, mut done, mut nsec) = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
        for &(cx, cz) in &picks {
            let (n0, i0) = (hw::cpu_ns(3), ins());
            let FarRead::Chunk { chunk, .. } = reader.read(cx, cz, true) else { continue };
            let i1 = ins();
            let (bytes, secs, _) = crate::data::write_chunk_data(&chunk, true, 65535, true);
            nsec += u64::from((secs as u32).count_ones());
            let i2 = ins();
            let comp = crate::data::compress_wire(&bytes, zstd);
            let i3 = ins();
            let _ = crate::fallback_sub::chunk_has_foreign_any(&chunk);
            ns += hw::cpu_ns(3) - n0;
            ri += i1 - i0;
            ei += i2 - i1;
            ci += i3 - i2;
            raw += bytes.len() as u64;
            wire += comp.len() as u64;
            done += 1;
        }
        let d = done.max(1) as f64;
        out.push(format!(
            "reader, one chunk, {} ({done} chunks, {:.1} sections each): read {:.0}k instr, encode {:.0}k, compress {:.0}k, total {:.0}k instr = {:.2} ms cpu | raw {:.1} KB -> wire {:.1} KB",
            if zstd { "zstd" } else { "deflate" },
            nsec as f64 / d,
            ri as f64 / d / 1000.0,
            ei as f64 / d / 1000.0,
            ci as f64 / d / 1000.0,
            (ri + ei + ci) as f64 / d / 1000.0,
            ns as f64 / d / 1e6,
            raw as f64 / d / 1000.0,
            wire as f64 / d / 1000.0,
        ));
    }
    out
}

#[test]
fn far_ring_cost() {
    let Ok(sel) = std::env::var("FAR_BENCH") else { return };
    let want = |p: &str| sel == "1" || sel.contains(p);
    let mut out: Vec<String> = Vec::new();
    let mut log = |s: String| {
        println!("{s}");
        out.push(s);
    };
    let dir = Temp::new();
    let t0 = Instant::now();
    let spawn = build(&dir.0);
    log(format!("world: {:.0} s to build, {:.0} MB of region files, spawn chunk ({}, {})", t0.elapsed().as_secs_f64(), mb(dir_bytes(&dir.0)), spawn.0 >> 4, spawn.2 >> 4));
    let center = (spawn.0 >> 4, spawn.2 >> 4);
    let total = fr::ring_cells(center, VIEW, RING).len() as u64;
    let cnt = hw::Counter::open(0);
    log(format!("view {VIEW}, ring {RING}: {total} chunks in the ring; PMU instruction counter: {}", if cnt.is_some() { "yes" } else { "NO (CPU time only)" }));

    if want("sample") {
        for l in sample(&dir.0, &cnt, center, 300) {
            log(l);
        }
    }

    // ring off: the same server and player, the baseline of every comparison
    if want("off") || want("fixed") || want("walk") {
        let mut s = stage(&dir.0, spawn, &[(0, 0)], false);
        warm(&mut s, &cnt);
        let still = run(&mut s, &cnt, 600, 50, None, false, &mut |_, _| false);
        log(describe("OFF still (600 ticks)", &still));
        let walk = run(&mut s, &cnt, 600, 50, Some(SPRINT), false, &mut |_, _| false);
        log(describe("OFF walking at sprint speed (600 ticks, 10.5 chunks)", &walk));
    }

    // ring on, fixed rate 12: the fill, the steady state, the walk
    if want("fixed") || want("walk") {
        let mut s = stage(&dir.0, spawn, &[(0, 0)], false);
        warm(&mut s, &cnt);
        s.server.net().far_max = RING;
        let fill = run(&mut s, &cnt, 4000, 50, None, true, &mut |_, rows| stalled(rows));
        log(describe("ON fixed 12/tick, FILL", &fill));
        log(milestones(&fill));
        log(link_line(&s));
        log(ring_memory(&mut s));
        let steady = run(&mut s, &cnt, 900, 5, None, true, &mut |_, _| false);
        log(describe("ON steady state, standing still (900 ticks, includes rescans)", &steady));
        let walk = run(&mut s, &cnt, 600, 50, Some(SPRINT), true, &mut |_, _| false);
        log(describe("ON walking at sprint speed (600 ticks, 10.5 chunks)", &walk));
        log(ring_memory(&mut s));
        let st = s.server.net().far_stats;
        log(format!("   far stats after all: sent {} unloaded {} reads {} absent {} demoted {}; parse errors {}", st.sent, st.unloaded, st.reads, st.absent, st.demoted, s.parse_errors));
    }

    // slice C, before / after (`FAR_CAPS_OFF` in `far_ring`): the pacer on an ideal link and on links of 4 and 2 Mbit/s, the fixed rate on the thin links, four players.
    // The fill ends when nothing was sent for 300 ticks (the chunks the world has not populated are never sent, so the ring is not whole); the milestones count
    // from what was reached.
    if want("auto") || want("four") {
        for caps in [false, true] {
            let tag = if caps { "AFTER (caps on)" } else { "BEFORE (caps off)" };
            crate::far_ring::FAR_CAPS_OFF.store(!caps, std::sync::atomic::Ordering::SeqCst);
            let limit = if caps { crate::far_upload_bytes_per_tick(8) } else { 0 };
            if want("auto") {
                let cases: [(&str, bool, Option<u64>); 5] = [
                    ("auto pacer, ideal link", true, None),
                    ("auto pacer, 4 Mbit/s link", true, Some(25_000)),
                    ("auto pacer, 2 Mbit/s link", true, Some(12_500)),
                    ("fixed 12/tick, 4 Mbit/s link", false, Some(25_000)),
                    ("fixed 12/tick, 2 Mbit/s link", false, Some(12_500)),
                ];
                for (name, auto, rate) in cases {
                    let mut s = stage(&dir.0, spawn, &[(0, 0)], auto);
                    s.links[0].rate = rate;
                    s.server.net().far_upload_bytes_per_tick = limit;
                    warm(&mut s, &cnt);
                    s.server.net().far_max = RING;
                    let fill = run(&mut s, &cnt, 8000, 50, None, true, &mut |_, rows| stalled(rows));
                    log(describe(&format!("{tag}: {name}, FILL"), &fill));
                    log(milestones(&fill));
                    log(link_line(&s));
                }
            }
            if want("four") {
                let mut s = stage(&dir.0, spawn, &[(0, 0), (OFF, 0), (0, OFF), (OFF, OFF)], true);
                s.server.net().far_upload_bytes_per_tick = limit;
                warm(&mut s, &cnt);
                s.server.net().far_max = RING;
                let fill = run(&mut s, &cnt, 8000, 50, None, true, &mut |_, rows| stalled(rows));
                log(describe(&format!("{tag}: FOUR players, auto pacer, ideal links, FILL"), &fill));
                log(milestones(&fill));
            }
        }
        crate::far_ring::FAR_CAPS_OFF.store(false, std::sync::atomic::Ordering::SeqCst);
    }

    drop(log);
    panic!("FAR RING COST RESULTS\n{}", out.join("\n"));
}
