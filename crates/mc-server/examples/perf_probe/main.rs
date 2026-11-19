//! Performance probe (docs/PERF.md, docs/SERVER_PERF.md section 4): drives the port in-process through the workloads of
//! a live `mc_serve` and reports the main thread's CPU time per phase. Windows: Win32 thread cycle counters and the
//! optional in-process sampling profile (`--profile`). Linux (the GCP VM): `CLOCK_THREAD_CPUTIME_ID`, and the phase
//! windows (`window NAME START END`, CLOCK_MONOTONIC ns, and `thread TID`) that `remote.py perf` cuts the `perf record`
//! samples with; there is no `--profile` on Linux (the shares come from perf). Built only with the feature `perf-probe`:
//!   cargo run --release -p mc-server --features perf-probe --example perf_probe -- [--profile] [--digest] [--out DIR] [phases]
//! Phases: gen (spawn area of a new world), fly (a creative player flies 3 blocks a tick through new terrain, chunks
//! unload to region files), back (the same flight again over the saved chunks), busy (night, monsters, animals, 16
//! repeater clocks around a standing player; `--dmd LEVEL` turns Dynamic Mob Difficulty on with its defaults and sets the
//! player's experience level, for the DMD-8 A/B: tools/scripts/dmd_tick_bench.py; `--mobs N` places N zombies and skeletons
//! on a ring around the player, `--vulnerable` lets mobs chase it), save (save-all of the worlds), tnt (a 9^3 TNT cube), crowd (`--crowd N`
//! players fly outwards from the spawn at `--crowd-speed` blocks a tick for `--fly` ticks). Nothing here changes the port; the
//! packets a client would get are encrypted with AES/CFB8 as `netio` does and then dropped.

#[cfg(windows)]
mod sampler;

/// HZ-3: the probe measures the tick thread with the shipped allocator (feature `mimalloc`, part of `perf-layer`).
#[cfg(feature = "mimalloc")]
#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::Entity;
use mc_core::world::storage::RegionStorage;
use mc_net::cfb8::Cfb8;
use mc_net::Packet;
use mc_server::Server;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[cfg(windows)]
#[cfg_attr(windows, link(name = "kernel32"))]
extern "system" {
    fn GetCurrentThread() -> *mut std::ffi::c_void;
    fn QueryThreadCycleTime(h: *mut std::ffi::c_void, cycles: *mut u64) -> i32;
}

/// `clock_gettime` on Linux (`CLOCK_MONOTONIC` = 1, `CLOCK_THREAD_CPUTIME_ID` = 3).
#[cfg(not(windows))]
#[repr(C)]
struct Timespec {
    tv_sec: i64,
    tv_nsec: i64,
}
#[cfg(not(windows))]
extern "C" {
    fn clock_gettime(clock: i32, ts: *mut Timespec) -> i32;
}
#[cfg(not(windows))]
const CLOCK_MONOTONIC: i32 = 1;
#[cfg(not(windows))]
const CLOCK_THREAD_CPUTIME_ID: i32 = 3;

#[cfg(not(windows))]
fn clock_ns(clock: i32) -> u64 {
    let mut ts = Timespec { tv_sec: 0, tv_nsec: 0 };
    assert_eq!(unsafe { clock_gettime(clock, &mut ts) }, 0, "clock_gettime");
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
}

#[cfg(windows)]
static TSC_HZ: std::sync::OnceLock<f64> = std::sync::OnceLock::new();

/// The calling thread's CPU time in seconds. Windows: its cycle count (`QueryThreadCycleTime`, TSC ticks while it runs,
/// so waiting for a core on a loaded machine does not count; GetThreadTimes has a 15.6 ms granularity) over the TSC
/// rate. Linux: `CLOCK_THREAD_CPUTIME_ID`, which has the same property at ns resolution.
#[cfg(windows)]
fn cpu() -> f64 {
    let hz = *TSC_HZ.get_or_init(|| {
        let t = std::time::Instant::now();
        let a = unsafe { core::arch::x86_64::_rdtsc() };
        while t.elapsed().as_millis() < 200 {}
        let b = unsafe { core::arch::x86_64::_rdtsc() };
        (b - a) as f64 / t.elapsed().as_secs_f64()
    });
    let mut c = 0u64;
    unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut c) };
    c as f64 / hz
}

/// The whole process's CPU seconds (all threads: the compression and generation workers too; Linux only, 0 on Windows).
#[cfg(not(windows))]
fn process_cpu() -> f64 {
    clock_ns(2) as f64 / 1e9
}

#[cfg(windows)]
fn process_cpu() -> f64 {
    0.0
}

#[cfg(not(windows))]
fn cpu() -> f64 {
    clock_ns(CLOCK_THREAD_CPUTIME_ID) as f64 / 1e9
}

/// CLOCK_MONOTONIC ns (Linux; 0 on Windows, where no window is printed).
#[cfg(windows)]
fn mono_ns() -> u64 {
    0
}

#[cfg(not(windows))]
fn mono_ns() -> u64 {
    clock_ns(CLOCK_MONOTONIC)
}

/// The probe's thread id (Linux: `/proc/thread-self` links to `PID/task/TID`), so `perf script --tid` keeps its samples.
#[cfg(not(windows))]
fn thread_id() -> String {
    std::fs::read_link("/proc/thread-self")
        .map(|p| p.to_string_lossy().rsplit('/').next().unwrap_or("").to_string())
        .unwrap_or_default()
}

/// The tick thread's hardware counters (BENCH-DET): user-space instructions and cycles through `perf_event_open`. Instructions
/// do not move with the load of the other jobs on a shared VM (time does, 15 ms against 22 ms per tick), so the A/B compares them.
/// Needs `kernel.perf_event_paranoid <= 2` (perfbench.py sets it); without the counters the per-tick vectors stay empty.
#[cfg(target_os = "linux")]
mod hw {
    use std::cell::Cell;
    extern "C" {
        fn syscall(num: i64, ...) -> i64;
        fn read(fd: i32, buf: *mut u8, n: usize) -> isize;
    }
    const SYS_PERF_EVENT_OPEN: i64 = 298; // x86_64
    thread_local!(static FDS: Cell<Option<(i32, i32)>> = const { Cell::new(None) });
    thread_local!(static TRIED: Cell<bool> = const { Cell::new(false) });

    fn open(config: u64) -> i32 {
        // struct perf_event_attr (PERF_ATTR_SIZE_VER5 = 112 bytes): type 0 = HARDWARE, size, config, ..., flags at 40
        let mut attr = [0u64; 14];
        attr[0] = 112u64 << 32; // type (u32) = 0 | size (u32) = 112
        attr[1] = config; // 0 = CPU_CYCLES, 1 = INSTRUCTIONS
        // flags: disabled = 0 (counts at once), exclude_kernel (bit 5), exclude_hv (bit 6)
        attr[5] = (1 << 5) | (1 << 6);
        // pid 0 = this thread, cpu -1 = any, no group, PERF_FLAG_FD_CLOEXEC
        unsafe { syscall(SYS_PERF_EVENT_OPEN, attr.as_ptr(), 0i32, -1i32, -1i32, 8u64) as i32 }
    }

    /// (instructions, cycles) so far on the calling thread, or None when the counters cannot be opened.
    pub fn read_pair() -> Option<(u64, u64)> {
        if !TRIED.with(|t| t.replace(true)) {
            let (i, c) = (open(1), open(0));
            if i >= 0 && c >= 0 {
                FDS.with(|f| f.set(Some((i, c))));
            }
        }
        let (fi, fc) = FDS.with(|f| f.get())?;
        let rd = |fd: i32| {
            let mut v = 0u64;
            let n = unsafe { read(fd, &mut v as *mut u64 as *mut u8, 8) };
            (n == 8).then_some(v)
        };
        Some((rd(fi)?, rd(fc)?))
    }
}

/// The start of a tick: cpu seconds, and the hardware counters where there are any.
#[derive(Clone, Copy)]
struct Mark {
    cpu: f64,
    hw: Option<(u64, u64)>,
}

fn mark() -> Mark {
    #[cfg(target_os = "linux")]
    let hw = hw::read_pair();
    #[cfg(not(target_os = "linux"))]
    let hw = None;
    Mark { cpu: cpu(), hw }
}

struct Phase {
    name: &'static str,
    cpu: f64,
    wall: f64,
    /// CLOCK_MONOTONIC ns at the start and the end (Linux): the window that `perf script` samples are cut to.
    window: (u64, u64),
    ticks: u32,
    tick_cpu: Vec<f64>,
    /// User-space instructions and cycles of the tick thread per tick (Linux, `perf_event_open`; empty when unavailable).
    tick_ins: Vec<u64>,
    tick_cyc: Vec<u64>,
    notes: Vec<String>,
}

impl Phase {
    /// The tick that started at `m` ends now.
    fn rec(&mut self, m: Mark) {
        let c = cpu() - m.cpu;
        if let (Some((i0, c0)), Some((i1, c1))) = (m.hw, mark_hw()) {
            self.tick_ins.push(i1 - i0);
            self.tick_cyc.push(c1 - c0);
        }
        self.tick_cpu.push(c);
    }
}

fn mark_hw() -> Option<(u64, u64)> {
    #[cfg(target_os = "linux")]
    return hw::read_pair();
    #[cfg(not(target_os = "linux"))]
    None
}

struct Timer {
    cpu: f64,
    wall: std::time::Instant,
    mono: u64,
}
impl Timer {
    fn start() -> Self {
        Self { cpu: cpu(), wall: std::time::Instant::now(), mono: mono_ns() }
    }
    fn stop(&self) -> (f64, f64) {
        (cpu() - self.cpu, self.wall.elapsed().as_secs_f64())
    }
    fn window(&self) -> (u64, u64) {
        (self.mono, mono_ns())
    }
}

struct Net {
    cipher: Cfb8,
    bytes: u64,
    enc_cpu: f64,
    /// One line per drained tick (`--digest`): the packet stream's hash, `World.random`'s seed, the entity and
    /// pending-tick counts. The determinism check compares these files between runs (PERF.md, round 2).
    digest: Option<Vec<String>>,
}

impl Net {
    /// What `Listener::poll` does with a player's outbox: frame (already framed: id + body), encrypt, write.
    fn drain(&mut self, server: &mut Server) {
        if let Some(d) = self.digest.as_mut() {
            d.push(digest_line(server));
        }
        let t = cpu();
        for p in server.net().players.iter_mut() {
            let mut out = std::mem::take(&mut p.outbox);
            self.bytes += out.len() as u64;
            self.cipher.encrypt(&mut out);
            std::hint::black_box(&out);
        }
        self.enc_cpu += cpu() - t;
    }
}

/// The `--digest` line of one tick: the packet stream's hash, `World.random`'s seed, the entity and pending-tick counts.
fn digest_line(server: &mut Server) -> String {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let mut n = 0usize;
    for p in server.net().players.iter() {
        h.write(&p.outbox);
        n += p.outbox.len();
    }
    let tick = server.net().ticks;
    format!(
        "tick {} out {:016x} {} rnd {} ents {} pending {} chunks {}",
        tick,
        h.finish(),
        n,
        server.world.random.internal_seed(),
        server.world.entity_map.len(),
        server.world.scheduled_ticks().count(),
        server.world.loaded_chunk_count()
    )
}

#[cfg(windows)]
fn set_phase(p: u32) {
    sampler::PHASE.store(p, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(not(windows))]
fn set_phase(_p: u32) {}

fn move_packet(x: f64, y: f64, z: f64, yaw: f32, pitch: f32, on_ground: bool) -> Vec<u8> {
    let pk = mc_net::packets_gen::PlayerMovePositionAndAngles { x, minY: y, z, y: y + 1.62, yaw, pitch, onGround: on_ground, hasPos: true, hasAngles: true };
    let mut o = mc_net::Out::new();
    pk.write(&mut o).unwrap();
    let mut v = vec![pk.id()];
    v.extend_from_slice(&o.buf);
    v
}

fn player_pos(server: &Server, eid: u64) -> (f64, f64, f64, f32, f32) {
    match &server.world.entity_map[&eid] {
        Entity::Player(p) => (p.base.x, p.base.y, p.base.z, p.base.yaw, p.living.pitch),
        _ => unreachable!(),
    }
}

fn new_server(seed: i64, dir: &std::path::Path) -> (Server, (i32, i32, i32)) {
    let started = mc_core::server::start_with(seed, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.seed_unpinned(12345);
    world.storage = Some(RegionStorage::new(dir));
    world.random_tick_lcg = 7;
    world.init_weather_and_darkness();
    let mut server = Server::new(world, 10, 20, 16);
    server.net().net_mode = true;
    (server, started.spawn)
}

/// A creative player at spawn flies `ticks` ticks at `speed` blocks a tick along +x (40 blocks up), as the fly probe.
fn fly(server: &mut Server, idx: usize, net: &mut Net, ticks: u32, speed: f64, ph: &mut Phase) {
    let eid = server.net().players[idx].eid;
    let (x0, y0, z0, yaw, pitch) = player_pos(server, eid);
    let start_tick = server.net().ticks;
    // the client answers the login teleport first
    server.queue_incoming(idx, start_tick + 1, move_packet(x0, y0, z0, yaw, pitch, true));
    let alt = y0 + 40.0;
    for t in 1..=ticks {
        let x = x0 + speed * t as f64;
        let y = alt + if t % 10 == 0 { -1.0 } else if t % 10 == 5 { 1.0 } else { 0.0 };
        server.queue_incoming(idx, start_tick + 1 + t as i32, move_packet(x, y, z0, ((t * 7) % 360) as f32 - 180.0, ((t * 3) % 90) as f32 - 45.0, false));
    }
    for _ in 0..=ticks {
        let c = mark();
        server.tick();
        net.drain(server);
        ph.rec(c);
        ph.ticks += 1;
    }
    // the client's pending chunks, if it kept flying would still arrive: let the queue drain a little
    let pending = server.net().players[idx].pending_chunks.len();
    ph.notes.push(format!("pending chunks at the end {pending}, loaded chunks {}", server.world.loaded_chunk_count()));
}

/// 16 repeater clocks (4 repeaters at delay 4 and 4 dust corners on stone, one repeater starting powered) on a
/// platform 20 blocks above the spawn.
fn build_clocks(server: &mut Server, spawn: (i32, i32, i32)) {
    let t = server.net().ticks + 1;
    server.world_edit_at(t, |w| {
        let y = spawn.1 + 20;
        for k in 0..16 {
            let ox = spawn.0 - 16 + (k % 4) * 8;
            let oz = spawn.2 - 16 + (k / 4) * 8;
            for dx in 0..3 {
                for dz in 0..3 {
                    w.set_block_with_metadata(ox + dx, y - 1, oz + dz, 1, 0, 3);
                }
            }
            // clockwise: top row +x (dir 1), right side +z (2), bottom -x (3), left -z (0); delay 4 = bits 12
            for (dx, dz) in [(0, 0), (2, 0), (2, 2), (0, 2)] {
                w.set_block_with_metadata(ox + dx, y, oz + dz, 55, 0, 3);
            }
            w.set_block_with_metadata(ox + 2, y, oz + 1, 93, 2 | 12, 3);
            w.set_block_with_metadata(ox + 1, y, oz + 2, 93, 3 | 12, 3);
            w.set_block_with_metadata(ox, y, oz + 1, 93, 12, 3);
            w.set_block_with_metadata(ox + 1, y, oz, 94, 1 | 12, 3);
        }
    });
}

fn report_phase(p: &Phase) {
    let mut v = p.tick_cpu.clone();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let q = |f: f64| if v.is_empty() { 0.0 } else { v[((v.len() - 1) as f64 * f) as usize] * 1000.0 };
    let mean = if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() * 1000.0 / v.len() as f64 };
    // `mean` and `p95` are read back by remote.py perf (perfbench.py parses this line: keep the words)
    println!(
        "phase {:<6} cpu {:8.3} s  wall {:8.3} s  ticks {:5}  tick cpu ms: mean {:7.3} median {:7.3} p90 {:7.3} p95 {:7.3} p99 {:7.3} max {:7.3}",
        p.name,
        p.cpu,
        p.wall,
        p.ticks,
        mean,
        q(0.5),
        q(0.9),
        q(0.95),
        q(0.99),
        q(1.0)
    );
    if !p.tick_ins.is_empty() {
        // `insn` is read back by perfbench.py (keep the words); millions of user-space instructions per tick
        let mut v: Vec<f64> = p.tick_ins.iter().map(|&x| x as f64 / 1e6).collect();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let q = |f: f64| v[((v.len() - 1) as f64 * f) as usize];
        let (ti, tc) = (p.tick_ins.iter().sum::<u64>() as f64, p.tick_cyc.iter().sum::<u64>() as f64);
        println!(
            "insn {:<6} ticks {:5}  total Minsn {:10.2}  total Mcyc {:10.2}  ipc {:5.3}  Minsn/tick: mean {:8.4} median {:8.4} p90 {:8.4} p95 {:8.4} p99 {:8.4} max {:8.4}",
            p.name,
            v.len(),
            ti / 1e6,
            tc / 1e6,
            ti / tc,
            ti / 1e6 / v.len() as f64,
            q(0.5),
            q(0.9),
            q(0.95),
            q(0.99),
            q(1.0)
        );
    }
    if p.window.1 > 0 {
        println!("window {} {} {}", p.name, p.window.0, p.window.1);
    }
    for n in &p.notes {
        println!("       {n}");
    }
}

/// BENCH-DET: before a measured phase the background work of the performance layer is over (the terrain pool has nothing
/// queued or running, every queued chunk is in its region file), so a window starts without the previous phase's leftovers.
/// Waiting only; nothing the game sees changes.
fn quiesce(server: &mut Server) {
    server.world.wait_chunk_io();
    #[cfg(feature = "perf-layer")]
    for _ in 0..2000 {
        match server.world.prefetch_stats() {
            Some((_, (queued, running, _))) if queued + running > 0 => std::thread::sleep(std::time::Duration::from_millis(5)),
            _ => break,
        }
    }
}

fn main() {
    // (as mc_serve: generation recurses deeply)
    std::thread::Builder::new().stack_size(256 << 20).spawn(run).unwrap().join().unwrap();
}

fn run() {
    let mut profile = false;
    let mut out = PathBuf::from("perf-out");
    let mut phases: Vec<String> = Vec::new();
    let mut seed = 3i64;
    let mut fly_ticks = 400u32;
    let mut busy_ticks = 1200u32;
    let mut digest = false;
    let mut viewers = 0usize;
    let mut crowd = 8usize;
    let mut crowd_speed = 1.0f64;
    let mut dmd_level: Option<i32> = None;
    let mut mobs = 0usize;
    let mut vulnerable = false;
    let mut no_parkour = false;
    let mut no_path_memo = false;
    let mut no_push_fused = false;
    let mut no_dormant = false;
    let mut no_shared_chunks = false;
    let mut no_push_cap = false;
    let mut far_player = 4.5f64;
    let mut far_boat = false;
    let mut hoppers = 0usize;
    let mut open_pen = false;
    let mut fuse = 600i32;
    let mut ticklog: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--profile" => profile = true,
            "--out" => out = PathBuf::from(args.next().unwrap()),
            "--seed" => seed = args.next().unwrap().parse().unwrap(),
            "--fly" => fly_ticks = args.next().unwrap().parse().unwrap(),
            "--busy" => busy_ticks = args.next().unwrap().parse().unwrap(),
            "--digest" => digest = true,
            // more connected players standing at the spawn (viewers of every tracked entity there: the tracker's per-viewer work)
            "--viewers" => viewers = args.next().unwrap().parse().unwrap(),
            "--crowd" => crowd = args.next().unwrap().parse().unwrap(),
            "--crowd-speed" => crowd_speed = args.next().unwrap().parse().unwrap(),
            "--dmd" => dmd_level = Some(args.next().unwrap().parse().unwrap()),
            "--mobs" => mobs = args.next().unwrap().parse().unwrap(),
            "--vulnerable" => vulnerable = true,
            "--no-parkour" => no_parkour = true,
            "--no-path-memo" => no_path_memo = true,
            "--no-push-fused" => no_push_fused = true,
            // DORMANT-MOBS: A/B switches (the shipped server has both on), and how far outside the pen the watching player stands (default 4.5)
            "--no-dormant" => no_dormant = true,
            // SHARED-CHUNK-PACKETS: the A/B switch (the shipped server shares the compression of chunk packets between players)
            "--no-shared-chunks" => no_shared_chunks = true,
            "--no-push-cap" => no_push_cap = true,
            "--far-player" => far_player = args.next().unwrap().parse().unwrap(),
            "--far-boat" => far_boat = true,
            // STRESS suite (tools/scripts/stress.py): `--hoppers N` adds N rows of 24 hoppers (a chest at the end, the first hopper full) to the
            // farm / hall phases; `--fuse N` is the fuse of the primed TNT the `tntbuild` phase leaves in the saved world
            // `--open`: the farm / hall pen has no roof and no slit (3-high walls) and holds creepers (daylight-proof, visible from above)
            "--open" => open_pen = true,
            "--hoppers" => hoppers = args.next().unwrap().parse().unwrap(),
            "--fuse" => fuse = args.next().unwrap().parse().unwrap(),
            "--ticklog" => ticklog = Some(PathBuf::from(args.next().unwrap())),
            p => phases.push(p.to_string()),
        }
    }
    if phases.is_empty() {
        phases = ["fly", "back", "save", "busy", "savebusy"].iter().map(|s| s.to_string()).collect();
    }
    cpu();
    #[cfg(windows)]
    println!("TSC {:.4} GHz", TSC_HZ.get().unwrap() / 1e9);
    #[cfg(not(windows))]
    println!("clock CLOCK_THREAD_CPUTIME_ID (thread {})", thread_id());
    std::fs::create_dir_all(&out).unwrap();
    let world_dir = out.join("world");
    let _ = std::fs::remove_dir_all(&world_dir);
    let names = ["idle", "gen", "fly", "back", "save", "busy", "savebusy", "tnt", "crowd", "edit", "farm", "sealed", "hall", "convoy", "forest", "field", "base", "clocks", "tntbuild"];
    #[cfg(windows)]
    let sampler = profile.then(|| sampler::Sampler::start(1000));
    #[cfg(not(windows))]
    if profile {
        eprintln!("--profile is Windows only: on Linux profile with `remote.py perf` (perf record)");
        std::process::exit(2);
    }
    let mut results: Vec<Phase> = Vec::new();
    let mut net = Net { cipher: Cfb8::new(&[7; 16]), bytes: 0, enc_cpu: 0.0, digest: digest.then(Vec::new) };

    // gen: MinecraftServer.prepareWorlds of a new world (the spawn search + 625 chunks)
    set_phase(1);
    let t = Timer::start();
    let (mut server, spawn) = new_server(seed, &world_dir);
    let (c, w) = t.stop();
    set_phase(0);
    let n = server.world.loaded_chunk_count();
    println!("spawn {} {} {}", spawn.0, spawn.1, spawn.2);
    if let Some(d) = net.digest.as_mut() {
        d.push(format!("gen spawn {spawn:?} rnd {} chunks {n}", server.world.random.internal_seed()));
    }
    #[cfg(feature = "perf-layer")]
    let gen_note = server.world.prefetch_stats().map(|(st, sz)| format!("terrain layer {st:?}, queued/running/held {sz:?}"));
    #[cfg(not(feature = "perf-layer"))]
    let gen_note: Option<String> = None;
    results.push(Phase { name: "gen", cpu: c, wall: w, window: (0, 0), ticks: 0, tick_cpu: vec![], tick_ins: vec![], tick_cyc: vec![], notes: std::iter::once(format!("{n} chunks loaded, {:.3} ms cpu per chunk", c * 1000.0 / n as f64)).chain(gen_note).collect() });

    server.world.path_memo.enabled = !no_path_memo;
    server.world.push_fused = !no_push_fused;
    server.set_mob_perf(mc_core::world::MobPerf { dormant: !no_dormant, push_cap: !no_push_cap });
    server.net().shared_chunk_packets = !no_shared_chunks;
    let idx = server.login("perf");
    let eid = server.net().players[idx].eid;
    if let Some(Entity::Player(p)) = server.world.entity_map.get_mut(&eid) {
        p.abilities.creative_mode = true;
        p.abilities.allow_flying = true;
        p.abilities.flying = true;
        p.abilities.invulnerable = true;
    }
    for i in 0..viewers {
        server.login(&format!("viewer{i}"));
    }
    net.drain(&mut server);
    for ph in phases.iter().filter(|p| *p != "gen") {
        let id = names.iter().position(|n| n == ph).expect("a phase name") as u32;
        quiesce(&mut server);
        let t = Timer::start();
        let b0 = net.bytes;
        let e0 = net.enc_cpu;
        let digest0 = net.digest.as_ref().map_or(0, |d| d.len());
        let mut p = Phase { name: names[id as usize], cpu: 0.0, wall: 0.0, window: (0, 0), ticks: 0, tick_cpu: vec![], tick_ins: vec![], tick_cyc: vec![], notes: vec![] };
        set_phase(id);
        match ph.as_str() {
            "fly" | "back" => {
                if ph == "back" {
                    // back to the spawn (the chunks on the way were unloaded to the region files)
                    let (x, y, z) = (spawn.0 as f64 + 0.5, spawn.1 as f64 + 2.0, spawn.2 as f64 + 0.5);
                    let tk = server.net().ticks + 1;
                    server.teleport_player_at(idx, tk, x, y, z, 0.0, 0.0);
                    for _ in 0..60 {
                        server.tick();
                        net.drain(&mut server);
                    }
                    let tk = server.net().ticks + 1;
                    server.teleport_player_at(idx, tk, x, y, z, 0.0, 0.0);
                }
                let gen0 = server.world.loaded_chunk_count();
                fly(&mut server, idx, &mut net, fly_ticks, 3.0, &mut p);
                p.notes.push(format!("loaded chunks before {gen0}"));
            }
            "busy" => {
                let (x, y, z) = (spawn.0 as f64 + 0.5, spawn.1 as f64 + 2.0, spawn.2 as f64 + 0.5);
                let tk = server.net().ticks + 1;
                server.teleport_player_at(idx, tk, x, y, z, 0.0, 0.0);
                if let Some(Entity::Player(pl)) = server.world.entity_map.get_mut(&eid) {
                    pl.abilities.creative_mode = false;
                    // a mob targets a vulnerable player only (vanilla: disableDamage; DMD: `dmd_key`): with --vulnerable or --dmd the
                    // player is vulnerable and its health is reset by hand each tick instead, so the mobs chase it in both arms
                    pl.abilities.invulnerable = !(vulnerable || dmd_level.is_some());
                    if let Some(level) = dmd_level {
                        pl.xp_level = level;
                    }
                }
                if dmd_level.is_some() {
                    // DMD-8: the extension on with its defaults (the off arm is the vanilla path: no flag, no DmdWorld)
                    server.set_mob_difficulty(Some(std::sync::Arc::new(mc_core::dmd_ext::DmdConfig { parkour_enabled: !no_parkour, ..mc_core::dmd_ext::DmdConfig::default() })));
                }
                server.world.day_time = 13800;
                server.world.difficulty = 2;
                server.world.spawn_animals = true;
                server.world.spawn_monsters = true;
                build_clocks(&mut server, spawn);
                if mobs > 0 {
                    // DMD-8 bench (`--mobs N`, both arms): N zombies and every third one a skeleton, on a ring 6 to 12 blocks from
                    // the spawn, where the standing player is: the crowd the extension is measured on
                    let t = server.net().ticks + 1;
                    server.world_edit_at(t, |w| {
                        for i in 0..mobs {
                            let a = i as f64 * std::f64::consts::TAU / mobs as f64;
                            let r = 6.0 + (i % 7) as f64;
                            let (x, y, z) = (spawn.0 as f64 + 0.5 + r * a.cos(), spawn.1 as f64 + 2.0, spawn.2 as f64 + 0.5 + r * a.sin());
                            let kind = if i % 3 == 2 { mc_core::entity::MobKind::Skeleton } else { mc_core::entity::MobKind::Zombie };
                            let mut m = w.new_animal(kind, x, y, z);
                            mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, 0.0, 0.0);
                            let _ = w.add_entity(Entity::PathMob(m.into()));
                        }
                    });
                }
                let (px, py, pz, yaw, pitch) = player_pos(&server, eid);
                let start = server.net().ticks;
                for t in 1..=busy_ticks as i32 {
                    // the client stands still: a position packet each tick
                    server.queue_incoming(idx, start + t, move_packet(px, py, pz, yaw, pitch, true));
                }
                for k in 0..busy_ticks {
                    if vulnerable || dmd_level.is_some() {
                        if let Some(Entity::Player(pl)) = server.world.entity_map.get_mut(&eid) {
                            pl.living.health = 20.0;
                        }
                    }
                    let c = mark();
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| server.tick()));
                    if let Err(e) = r {
                        let msg = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                        p.notes.push(format!("stopped at busy tick {k}: {msg}"));
                        break;
                    }
                    net.drain(&mut server);
                    p.rec(c);
                    p.ticks += 1;
                }
                p.notes.push(format!("entities at the end {}, loaded chunks {}", server.world.entity_map.len(), server.world.loaded_chunk_count()));
                let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
                for e in server.world.entity_map.values() {
                    *kinds.entry(kind(e)).or_default() += 1;
                }
                p.notes.push(format!("kinds {kinds:?}"));
                p.notes.push(format!("path memo: {} searches, {} hits, {} stored", server.world.path_memo.searches, server.world.path_memo.hits, server.world.path_memo.stores));
                if dmd_level.is_some() {
                    // DMD-8: how many mobs carry the extension's speed bonus at the end (the A/B's proof that it acted)
                    let boosted = server
                        .world
                        .entity_map
                        .values()
                        .filter(|e| matches!(e, Entity::PathMob(m) if m.living.speed_mods.iter().any(|x| x.id == mc_core::dmd_ext::SPEED_UUID)))
                        .count();
                    let (px, py, pz, _, _) = player_pos(&server, eid);
                    let near = server
                        .world
                        .entity_map
                        .values()
                        .filter(|e| matches!(e, Entity::PathMob(m) if (m.base.x - px).hypot(m.base.z - pz) <= 32.0 && (m.base.y - py).abs() <= 8.0))
                        .count();
                    let targeted = server.world.entity_map.values().filter(|e| matches!(e, Entity::PathMob(m) if m.mob.attack_target.is_some())).count();
                    p.notes.push(format!("dmd speed bonus on {boosted} mobs at the end; {near} mobs within 32 blocks; {targeted} with an attack target"));
                    if let Some(d) = server.world.dmd.as_deref() {
                        p.notes.push(format!("dmd parkour: {} jump searches, {} leaps", d.parkour_searches, d.parkour_leaps));
                    }
                }
            }
            "farm" | "sealed" | "hall" => {
                // SRV-FARM: `farm` = `--mobs N` (default 120) zombies / skeletons / creepers crammed in a sealed 3 x 3 cell, `sealed` =
                // one zombie in a sealed 7 x 7 room, `hall` = `--mobs N` (default 100) in a sealed 21 x 21 hall; all with a player
                // outside who sees them through a slit at eye level that no mob can pass, high in the sky (night, no natural spawns,
                // the player's health reset each tick so the mobs keep targeting it). 100 ticks of warm-up are not measured.
                let n = match ph.as_str() {
                    "farm" => if mobs > 0 { mobs } else { 120 },
                    "hall" => if mobs > 0 { mobs } else { 100 },
                    _ => 1,
                };
                let half: i32 = match ph.as_str() {
                    "farm" => 1,
                    "sealed" => 3,
                    _ => 10,
                };
                let (cx, cz, by) = (spawn.0, spawn.2, (spawn.1 + 90).min(200));
                let px0 = cx as f64 - (half + 1) as f64 - far_player;
                if let Some(Entity::Player(pl)) = server.world.entity_map.get_mut(&eid) {
                    pl.abilities.creative_mode = false;
                    pl.abilities.invulnerable = false;
                }
                server.world.day_time = 13800;
                server.world.difficulty = 2;
                server.world.spawn_animals = false;
                server.world.spawn_monsters = false;
                if far_boat {
                    // ENT-COLLIDE: one boat 60 blocks away turns `has_vehicles` on, so every move runs the entity part of the collision query
                    let boat = server.world.new_boat(cx as f64 + 60.5, by as f64 + 50.0, cz as f64 + 0.5);
                    let _ = server.world.add_entity(boat);
                }
                let tk = server.net().ticks + 1;
                server.teleport_player_at(idx, tk, px0, by as f64, cz as f64 + 0.5, -90.0, 0.0);
                let t = server.net().ticks + 1;
                server.world_edit_at(t, |w| {
                    for x in cx - half - 10..=cx + half + 3 {
                        for z in cz - half - 4..=cz + half + 4 {
                            w.set_block_with_metadata(x, by - 1, z, 1, 0, 3);
                            for y in by..by + 3 {
                                w.set_block_with_metadata(x, y, z, 0, 0, 3);
                            }
                        }
                    }
                    let o = half + 1;
                    for x in cx - o..=cx + o {
                        for z in cz - o..=cz + o {
                            let wall = (x - cx).abs() == o || (z - cz).abs() == o;
                            for y in by..=by + 2 {
                                let slit = x == cx - o && y == by + 1 && (z - cz).abs() <= half;
                                if open_pen && wall || !open_pen && (y == by + 2 || wall && !slit) {
                                    w.set_block_with_metadata(x, y, z, 1, 0, 3);
                                }
                            }
                        }
                    }
                    for i in 0..n {
                        let a = i as f64 * 2.399963;
                        let r = if n == 1 { 0.0 } else { (half as f64 + 0.15) * ((i as f64 + 0.5) / n as f64).sqrt() };
                        let (x, z) = (cx as f64 + 0.5 + r * a.cos(), cz as f64 + 0.5 + r * a.sin());
                        let kind = match (open_pen, i % 4) {
                            // (creepers: the one hostile mob that does not burn in the daylight a client world has)
                            (true, _) => mc_core::entity::MobKind::Creeper,
                            (_, 2) => mc_core::entity::MobKind::Skeleton,
                            (_, 3) => mc_core::entity::MobKind::Creeper,
                            _ => mc_core::entity::MobKind::Zombie,
                        };
                        let mut m = w.new_animal(kind, x, by as f64, z);
                        if open_pen {
                            m.living.persistent = true; // (a client's world must not despawn them: the player is far from the pen at the first ticks)
                        }
                        mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, by as f64, z, 0.0, 0.0);
                        let _ = w.add_entity(Entity::PathMob(m.into()));
                    }
                });
                if hoppers > 0 {
                    // hopper chains east of the pen: 24 hoppers pointing east into a chest, 5 stacks of cobblestone in the first one
                    let t = server.net().ticks + 1;
                    server.world_edit_at(t, |w| {
                        let x0 = cx + half + 8;
                        for r in 0..hoppers as i32 {
                            let z = cz - hoppers as i32 + r * 2;
                            for k in 0..24 {
                                w.set_block_with_metadata(x0 + k, by, z, 154, 5, 3);
                            }
                            w.set_block_with_metadata(x0 + 24, by, z, 54, 2, 3);
                            if let Some(mc_core::block_entity::BlockEntity::Hopper(h)) = w.get_block_entity(x0, by, z) {
                                for slot in h.inventory.iter_mut() {
                                    *slot = Some(mc_core::item::ItemStack { id: 4, size: 64, metadata: 0, nbt: None });
                                }
                            }
                        }
                    });
                }
                let (px, py, pz, yaw, pitch) = (px0, by as f64, cz as f64 + 0.5, -90.0f32, 0.0f32);
                let start = server.net().ticks;
                for t in 1..=busy_ticks as i32 + 100 {
                    server.queue_incoming(idx, start + t, move_packet(px, py, pz, yaw, pitch, true));
                }
                set_phase(0);
                for k in 0..busy_ticks + 100 {
                    if let Some(Entity::Player(pl)) = server.world.entity_map.get_mut(&eid) {
                        pl.living.health = 20.0;
                    }
                    if k == 100 {
                        quiesce(&mut server);
                        set_phase(id);
                    }
                    let c = mark();
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| server.tick()));
                    if let Err(e) = r {
                        let msg = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                        p.notes.push(format!("stopped at tick {k}: {msg}"));
                        break;
                    }
                    net.drain(&mut server);
                    if k >= 100 {
                        p.rec(c);
                        p.ticks += 1;
                    }
                }
                let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
                let (mut targeted, mut inside, mut asleep) = (0, 0, 0);
                let (mut rsum, mut rn, mut wsum) = (0.0f64, 0usize, 0.0f64);
                for e in server.world.entity_map.values() {
                    *kinds.entry(kind(e)).or_default() += 1;
                    if let Entity::PathMob(m) = e {
                        targeted += m.mob.attack_target.is_some() as usize;
                        asleep += m.mob.dorm.asleep as usize;
                        // (the crowd's shape: mean distance from the pen centre, mean x towards the player's wall)
                        rsum += (m.base.x - cx as f64 - 0.5).hypot(m.base.z - cz as f64 - 0.5);
                        wsum += m.base.x - cx as f64 - 0.5;
                        rn += 1;
                        inside += ((m.base.x - cx as f64 - 0.5).abs() < half as f64 + 1.0 && (m.base.z - cz as f64 - 0.5).abs() < half as f64 + 1.0) as usize;
                    }
                }
                p.notes.push(format!("path memo: {} searches, {} hits, {} stored", server.world.path_memo.searches, server.world.path_memo.hits, server.world.path_memo.stores));
                p.notes.push(format!("mob perf: {:?}", server.world.mob_perf_stats));
                p.notes.push(format!("kinds {kinds:?}; {targeted} mobs with an attack target, {asleep} asleep, {inside} inside the pen at the end; crowd mean radius {:.3}, mean x {:.3}", rsum / rn.max(1) as f64, wsum / rn.max(1) as f64));
            }
            "field" => {
                // SRV-MOB-MOVE: `--mobs N` (default 120) mobs spread over the open ground within 28 blocks of the spawn: a mix of
                // kinds (cow, pig, sheep, chicken, zombie, skeleton, creeper, spider) wandering, the monsters chasing the player, who
                // stands still with his health reset each tick. Night, no natural spawns. 100 ticks of warm-up are not measured.
                let n = if mobs > 0 { mobs } else { 120 };
                let (cx, cz) = (spawn.0, spawn.2);
                let (px, py, pz) = (cx as f64 + 0.5, spawn.1 as f64 + 2.0, cz as f64 + 0.5);
                let tk = server.net().ticks + 1;
                server.teleport_player_at(idx, tk, px, py, pz, 0.0, 0.0);
                if let Some(Entity::Player(pl)) = server.world.entity_map.get_mut(&eid) {
                    pl.abilities.creative_mode = false;
                    pl.abilities.invulnerable = false;
                }
                server.world.day_time = 13800;
                server.world.difficulty = 2;
                server.world.spawn_animals = false;
                server.world.spawn_monsters = false;
                let t = server.net().ticks + 1;
                server.world_edit_at(t, |w| {
                    let rnd = mc_jvm::JavaRandom::new(777);
                    let kinds = [
                        mc_core::entity::MobKind::Cow,
                        mc_core::entity::MobKind::Zombie,
                        mc_core::entity::MobKind::Pig,
                        mc_core::entity::MobKind::Skeleton,
                        mc_core::entity::MobKind::Sheep,
                        mc_core::entity::MobKind::Creeper,
                        mc_core::entity::MobKind::Chicken,
                        mc_core::entity::MobKind::Spider,
                    ];
                    for i in 0..n {
                        let x = cx as f64 + 0.5 + (rnd.next_double() * 2.0 - 1.0) * 28.0;
                        let z = cz as f64 + 0.5 + (rnd.next_double() * 2.0 - 1.0) * 28.0;
                        let y = w.get_height(x.floor() as i32, z.floor() as i32) as f64 + 0.1;
                        let mut m = w.new_animal(kinds[i % kinds.len()], x, y, z);
                        mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, 0.0, 0.0);
                        let _ = w.add_entity(Entity::PathMob(m.into()));
                    }
                });
                let start = server.net().ticks;
                for t in 1..=busy_ticks as i32 + 100 {
                    server.queue_incoming(idx, start + t, move_packet(px, py, pz, 0.0, 0.0, true));
                }
                set_phase(0);
                for k in 0..busy_ticks + 100 {
                    if let Some(Entity::Player(pl)) = server.world.entity_map.get_mut(&eid) {
                        pl.living.health = 20.0;
                    }
                    if k == 100 {
                        quiesce(&mut server);
                        set_phase(id);
                    }
                    let c = mark();
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| server.tick()));
                    if let Err(e) = r {
                        let msg = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                        p.notes.push(format!("stopped at tick {k}: {msg}"));
                        break;
                    }
                    net.drain(&mut server);
                    if k >= 100 {
                        p.rec(c);
                        p.ticks += 1;
                    }
                }
                let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
                let mut targeted = 0;
                for e in server.world.entity_map.values() {
                    *kinds.entry(kind(e)).or_default() += 1;
                    if let Entity::PathMob(m) = e {
                        targeted += m.mob.attack_target.is_some() as usize;
                    }
                }
                p.notes.push(format!("kinds {kinds:?}; {targeted} mobs with an attack target"));
                p.notes.push(format!("path memo: {} searches, {} hits, {} stored", server.world.path_memo.searches, server.world.path_memo.hits, server.world.path_memo.stores));
            }
            "forest" => {
                // SRV-RANDOM-TICK: a forest in the ticking chunks (oak trees every 4 blocks over 96 blocks around the spawn, every third
                // tree's trunk cut so the leaves around it carry the decay flag) and a player standing still: the random ticks of
                // many leaves, grass and air sections, no mobs. 100 ticks of warm-up are not measured.
                let (cx, cz) = (spawn.0, spawn.2);
                let (px, py, pz) = (cx as f64 + 0.5, spawn.1 as f64 + 2.0, cz as f64 + 0.5);
                let tk = server.net().ticks + 1;
                server.teleport_player_at(idx, tk, px, py, pz, 0.0, 0.0);
                if let Some(Entity::Player(pl)) = server.world.entity_map.get_mut(&eid) {
                    pl.abilities.creative_mode = false;
                    pl.abilities.invulnerable = true;
                }
                server.world.difficulty = 2;
                server.world.spawn_animals = false;
                server.world.spawn_monsters = false;
                let trees = std::cell::Cell::new((0usize, 0usize));
                let t = server.net().ticks + 1;
                server.world_edit_at(t, |w| {
                    let rnd = mc_jvm::JavaRandom::new(12345);
                    let mut k = 0usize;
                    for gx in -12..12 {
                        for gz in -12..12 {
                            let (x, z) = (cx + gx * 4, cz + gz * 4);
                            let y = w.get_height(x, z);
                            if mc_core::tree::TreeFeature::oak().place(w, &rnd, x, y, z) {
                                k += 1;
                                if k % 3 == 0 {
                                    for yy in y..y + 8 {
                                        if w.get_block(x, yy, z) == 17 {
                                            w.set_block_with_metadata(x, yy, z, 0, 0, 3);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    let mut n = 0usize;
                    for x in cx - 60..cx + 60 {
                        for z in cz - 60..cz + 60 {
                            for yy in 0..200 {
                                if w.get_block(x, yy, z) == 18 && w.get_block_metadata(x, yy, z) & 8 != 0 {
                                    n += 1;
                                }
                            }
                        }
                    }
                    trees.set((k, n));
                });
                let (placed, flagged) = trees.get();
                p.notes.push(format!("{placed} trees placed, {flagged} leaves flagged for decay at the start"));
                let start = server.net().ticks;
                for t in 1..=busy_ticks as i32 + 100 {
                    server.queue_incoming(idx, start + t, move_packet(px, py, pz, 0.0, 0.0, true));
                }
                set_phase(0);
                for k in 0..busy_ticks + 100 {
                    if k == 100 {
                        quiesce(&mut server);
                        set_phase(id);
                    }
                    let c = mark();
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| server.tick()));
                    if let Err(e) = r {
                        let msg = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                        p.notes.push(format!("stopped at tick {k}: {msg}"));
                        break;
                    }
                    net.drain(&mut server);
                    if k >= 100 {
                        p.rec(c);
                        p.ticks += 1;
                    }
                }
                let mut n = 0usize;
                for x in cx - 60..cx + 60 {
                    for z in cz - 60..cz + 60 {
                        for yy in 0..200 {
                            if server.world.get_block(x, yy, z) == 18 {
                                n += 1;
                            }
                        }
                    }
                }
                p.notes.push(format!("{n} leaves left in the forest at the end"));
            }
            "crowd" => {
                // PERF.md round 6: `--crowd N` creative players log in at the spawn and fly outwards, each along its
                // own direction (angle 2 pi i / N), at `--crowd-speed` blocks a tick, 40 blocks up, for `--fly` ticks:
                // N chunk-load storms at once (generation, population, light, N players' chunk packets)
                let mut flyers = Vec::new();
                for i in 0..crowd {
                    let idx = server.login(&format!("crowd{i}"));
                    let eid = server.net().players[idx].eid;
                    if let Some(Entity::Player(pl)) = server.world.entity_map.get_mut(&eid) {
                        pl.abilities.creative_mode = true;
                        pl.abilities.allow_flying = true;
                        pl.abilities.flying = true;
                        pl.abilities.invulnerable = true;
                    }
                    flyers.push((idx, eid));
                }
                net.drain(&mut server);
                let start_tick = server.net().ticks;
                for (i, &(idx, eid)) in flyers.iter().enumerate() {
                    let (x0, y0, z0, yaw, pitch) = player_pos(&server, eid);
                    server.queue_incoming(idx, start_tick + 1, move_packet(x0, y0, z0, yaw, pitch, true));
                    let a = i as f64 * std::f64::consts::TAU / crowd as f64;
                    let (dx, dz) = (a.cos() * crowd_speed, a.sin() * crowd_speed);
                    for t in 1..=fly_ticks {
                        let y = y0 + 40.0 + if t % 10 == 0 { -1.0 } else if t % 10 == 5 { 1.0 } else { 0.0 };
                        let pk = move_packet(x0 + dx * t as f64, y, z0 + dz * t as f64, ((t * 7) % 360) as f32 - 180.0, 10.0, false);
                        server.queue_incoming(idx, start_tick + 1 + t as i32, pk);
                    }
                }
                for _ in 0..=fly_ticks {
                    let c = mark();
                    server.tick();
                    net.drain(&mut server);
                    p.rec(c);
                    p.ticks += 1;
                }
                let pending: usize = flyers.iter().map(|&(idx, _)| server.net().players[idx].pending_chunks.len()).sum();
                p.notes.push(format!("{crowd} players at {crowd_speed} blocks a tick; pending chunks at the end {pending}, loaded chunks {}", server.world.loaded_chunk_count()));
            }
            "convoy" => {
                // SHARED-CHUNK-PACKETS: `--crowd N` creative players log in at the spawn together and fly the SAME line (+x, `--crowd-speed`
                // blocks a tick, 40 up) for `--fly` ticks: every chunk they load is loaded by all N (the same chunk packets). Reports the tick
                // thread, the packet encryption (the network thread's work) and the other threads of the process (compression workers, terrain)
                let mut flyers = Vec::new();
                for i in 0..crowd {
                    let idx = server.login(&format!("convoy{i}"));
                    let eid = server.net().players[idx].eid;
                    if let Some(Entity::Player(pl)) = server.world.entity_map.get_mut(&eid) {
                        pl.abilities.creative_mode = true;
                        pl.abilities.allow_flying = true;
                        pl.abilities.flying = true;
                        pl.abilities.invulnerable = true;
                    }
                    flyers.push((idx, eid));
                }
                net.drain(&mut server);
                let start_tick = server.net().ticks;
                for &(idx, eid) in flyers.iter() {
                    let (x0, y0, z0, yaw, pitch) = player_pos(&server, eid);
                    server.queue_incoming(idx, start_tick + 1, move_packet(x0, y0, z0, yaw, pitch, true));
                    for t in 1..=fly_ticks {
                        let y = y0 + 40.0 + if t % 10 == 0 { -1.0 } else if t % 10 == 5 { 1.0 } else { 0.0 };
                        let pk = move_packet(x0 + crowd_speed * t as f64, y, z0, ((t * 7) % 360) as f32 - 180.0, 10.0, false);
                        server.queue_incoming(idx, start_tick + 1 + t as i32, pk);
                    }
                }
                let (pc0, tc0, ec0) = (process_cpu(), cpu(), net.enc_cpu);
                for _ in 0..=fly_ticks {
                    let c = mark();
                    server.tick();
                    net.drain(&mut server);
                    p.rec(c);
                    p.ticks += 1;
                }
                let (pc, tc, ec) = (process_cpu() - pc0, cpu() - tc0, net.enc_cpu - ec0);
                let (chunks, bands) = server.net().shared_chunk_stats();
                p.notes.push(format!(
                    "convoy {crowd} players, {crowd_speed} blocks a tick: process cpu {pc:.3} s, tick thread {tc:.3} s, encrypt {ec:.3} s, other threads {:.3} s; loaded chunks {}",
                    pc - tc,
                    server.world.loaded_chunk_count()
                ));
                p.notes.push(format!("memo chunks {chunks:?} bands {bands:?}"));
            }
            "tnt" => {
                // explosions (PERF.md 10.3): a 9 x 9 x 9 cube of TNT on the ground 8 blocks east of the spawn, the
                // centre lit, 300 ticks: the chain goes off, the blocks and the item drops are what explosions leave
                let (sx, sy, sz) = (spawn.0 + 8, server.world.get_height(spawn.0 + 8, spawn.2), spawn.2);
                let tk = server.net().ticks + 1;
                server.world_edit_at(tk, |w| {
                    for dx in -4..=4 {
                        for dy in 0..9 {
                            for dz in -4..=4 {
                                w.set_block_with_metadata(sx + dx, sy + dy, sz + dz, 46, 0, 3);
                            }
                        }
                    }
                    w.light_tnt_block(sx, sy + 4, sz);
                });
                for _ in 0..300 {
                    let c = mark();
                    server.tick();
                    net.drain(&mut server);
                    p.rec(c);
                    p.ticks += 1;
                }
                p.notes.push(format!("TNT left {}, entities {}", (-4..=4).flat_map(|dx| (0..9).flat_map(move |dy| (-4..=4).map(move |dz| (dx, dy, dz)))).filter(|&(dx, dy, dz)| server.world.get_block(sx + dx, sy + dy, sz + dz) == 46).count(), server.world.entity_map.len()));
            }
            "base" => {
                // SP3-BE: a storage / smelting base in the air next to the spawn: 12 hopper lines of 12 (facing east, the first hopper
                // of every third line holds items) ending in chests, 48 chests (every other one next to a neighbour: double chests),
                // 40 furnaces (half hold ore and coal), 20 comparators behind chests. The player stands next to it (no mobs).
                let (x, y, z) = (spawn.0 as f64 + 0.5, spawn.1 as f64 + 2.0, spawn.2 as f64 + 0.5);
                let tk = server.net().ticks + 1;
                server.teleport_player_at(idx, tk, x, y, z, 0.0, 0.0);
                server.world.spawn_animals = false;
                server.world.spawn_monsters = false;
                let y0 = spawn.1 + 30;
                let t = server.net().ticks + 1;
                server.world_edit_at(t, |w| {
                    let (bx, bz) = (spawn.0 - 20, spawn.2 - 20);
                    for dx in 0..42 {
                        for dz in 0..42 {
                            w.set_block_with_metadata(bx + dx, y0 - 1, bz + dz, 1, 0, 3);
                        }
                    }
                    let stack = |id: i32, n: i32| {
                        let mut s = mc_core::item::ItemStack::new(id, n, 0);
                        s.size = n;
                        s
                    };
                    for row in 0..12 {
                        let z = bz + 1 + row * 3;
                        for i in 0..12 {
                            w.set_block_with_metadata(bx + 1 + i, y0, z, 154, 5, 3);
                        }
                        w.set_block_with_metadata(bx + 13, y0, z, 54, 2, 3);
                        if row % 3 == 0 {
                            if let Some(mc_core::block_entity::BlockEntity::Hopper(h)) = w.get_block_entity(bx + 1, y0, z) {
                                h.inventory[0] = Some(stack(4, 64));
                                h.inventory[1] = Some(stack(1, 64));
                            }
                        }
                    }
                    for i in 0..48 {
                        let (cx, cz) = (bx + 16 + (i % 12) * 2 + (i / 24), bz + 1 + (i / 12) * 3);
                        w.set_block_with_metadata(cx, y0, cz, 54, 2, 3);
                        if i % 2 == 0 {
                            w.set_block_with_metadata(cx, y0, cz + 1, 54, 2, 3);
                        }
                    }
                    for i in 0..20 {
                        w.set_block_with_metadata(bx + 16 + i, y0, bz + 38, 54, 2, 3);
                        w.set_block_with_metadata(bx + 16 + i, y0, bz + 39, 149, 2, 3);
                    }
                    for i in 0..40 {
                        let (fx, fz) = (bx + 1 + (i % 20) * 2, bz + 36 - (i / 20) * 2);
                        w.set_block_with_metadata(fx, y0, fz, 61, 2, 3);
                        if i % 2 == 0 {
                            if let Some(mc_core::block_entity::BlockEntity::Furnace(f)) = w.get_block_entity(fx, y0, fz) {
                                f.inventory[0] = Some(stack(15, 64));
                                f.inventory[1] = Some(stack(263, 64));
                            }
                        }
                    }
                });
                let (px, py, pz, yaw, pitch) = player_pos(&server, eid);
                let start = server.net().ticks;
                for t in 1..=busy_ticks as i32 + 100 {
                    server.queue_incoming(idx, start + t, move_packet(px, py, pz, yaw, pitch, true));
                }
                set_phase(0);
                for k in 0..busy_ticks + 100 {
                    if k == 100 {
                        quiesce(&mut server);
                        set_phase(id);
                    }
                    let c = mark();
                    server.tick();
                    net.drain(&mut server);
                    if k >= 100 {
                        p.rec(c);
                        p.ticks += 1;
                    }
                }
                p.notes.push(format!("entities {}", server.world.entity_map.len()));
            }
            "clocks" => {
                // STRESS: a wall of 8 x 6 redstone clocks (the busy phase's ring, delay 4) with a (sticky) piston under two corners of
                // each ring, floating over the spawn; 300 ticks measured, `head_ticks` counts the piston heads seen (the pistons work)
                let (cx, cz, y) = (spawn.0, spawn.2, spawn.1 + 20);
                let mut pistons: Vec<(i32, i32, i32)> = Vec::new();
                let t = server.net().ticks + 1;
                server.world_edit_at(t, |w| {
                    for k in 0..48i32 {
                        let ox = cx - 16 + (k % 8) * 4;
                        let oz = cz - 12 + (k / 8) * 4;
                        for dx in 0..3 {
                            for dz in 0..3 {
                                w.set_block_with_metadata(ox + dx, y - 1, oz + dz, 1, 0, 3);
                            }
                        }
                        for (dx, dz) in [(0, 0), (2, 0), (2, 2), (0, 2)] {
                            w.set_block_with_metadata(ox + dx, y, oz + dz, 55, 0, 3);
                        }
                        w.set_block_with_metadata(ox + 2, y, oz + 1, 93, 2 | 12, 3);
                        w.set_block_with_metadata(ox + 1, y, oz + 2, 93, 3 | 12, 3);
                        w.set_block_with_metadata(ox, y, oz + 1, 93, 12, 3);
                        w.set_block_with_metadata(ox + 1, y, oz, 94, 1 | 12, 3);
                        for (dx, dz) in [(0, 0), (2, 2)] {
                            let (px, pz) = (ox + dx, oz + dz);
                            // facing down (0), a block under its head to push
                            w.set_block_with_metadata(px, y - 1, pz, if k % 2 == 0 { 33 } else { 29 }, 0, 3);
                            w.set_block_with_metadata(px, y - 2, pz, 4, 0, 3);
                            pistons.push((px, y - 1, pz));
                        }
                    }
                });
                let mut head_ticks = 0usize;
                let (mut lit_ticks, mut moved_ticks) = (0usize, 0usize);
                for _ in 0..300 {
                    let c = mark();
                    server.tick();
                    net.drain(&mut server);
                    p.rec(c);
                    p.ticks += 1;
                    head_ticks += pistons.iter().filter(|&&(x, py, z)| server.world.get_block(x, py - 1, z) == 34).count();
                    lit_ticks += pistons.iter().filter(|&&(x, py, z)| server.world.get_block_metadata(x, py + 1, z) > 0).count();
                    moved_ticks += pistons.iter().filter(|&&(x, py, z)| server.world.get_block(x, py - 1, z) != 4).count();
                }
                p.notes.push(format!("{} pistons, head_ticks {head_ticks}, lit_dust_ticks {lit_ticks}, changed_below_ticks {moved_ticks}, entities {}", pistons.len(), server.world.entity_map.len()));
            }
            "tntbuild" => {
                // STRESS: the `tnt` phase's cube, lit, but nothing ticks: every primed TNT gets fuse `--fuse` (600) and the world is saved by
                // the next phase (`save`), so a client that loads it sees the chain go off that many ticks after the load
                let (sx, sy, sz) = (spawn.0 + 8, server.world.get_height(spawn.0 + 8, spawn.2), spawn.2);
                let tk = server.net().ticks + 1;
                server.world_edit_at(tk, |w| {
                    for dx in -4..=4 {
                        for dy in 0..9 {
                            for dz in -4..=4 {
                                w.set_block_with_metadata(sx + dx, sy + dy, sz + dz, 46, 0, 3);
                            }
                        }
                    }
                    w.light_tnt_block(sx, sy + 4, sz);
                });
                let mut primed = 0usize;
                for e in server.world.entity_map.values_mut() {
                    if let Entity::PrimedTnt(t) = e {
                        t.fuse = fuse;
                        primed += 1;
                    }
                }
                p.notes.push(format!("cube at {sx} {sy} {sz}, {primed} primed with fuse {fuse}"));
            }
            "edit" => {
                // light stress (SERVER_PERF SP6): 8 block changes a tick around the spawn for 400 ticks, dug out,
                // filled with stone or glass, or glowstone (an emitter): the vanilla light engine on every change
                let mut rng = 0x2545_F491_4F6C_DD1Du64;
                let mut next = move |m: u64| {
                    rng ^= rng << 13;
                    rng ^= rng >> 7;
                    rng ^= rng << 17;
                    (rng % m) as i32
                };
                for _ in 0..400 {
                    let c = mark(); // the edits are part of the measured tick: the light engine runs inside them
                    let tk = server.net().ticks + 1;
                    let cells: Vec<(i32, i32, i32)> = (0..8).map(|_| (spawn.0 + next(49) - 24, spawn.2 + next(49) - 24, next(4))).collect();
                    server.world_edit_at(tk, |w| {
                        for &(x, z, what) in &cells {
                            let h = w.get_height(x, z);
                            match what {
                                0 => {
                                    w.set_block_with_metadata(x, h - 1, z, 0, 0, 3);
                                }
                                1 => {
                                    w.set_block_with_metadata(x, h, z, 1, 0, 3);
                                }
                                2 => {
                                    w.set_block_with_metadata(x, h, z, 20, 0, 3);
                                }
                                _ => {
                                    w.set_block_with_metadata(x, h, z, 89, 0, 3);
                                }
                            }
                        }
                    });
                    server.tick();
                    net.drain(&mut server);
                    p.rec(c);
                    p.ticks += 1;
                }
                p.notes.push(format!("loaded chunks {}", server.world.loaded_chunk_count()));
            }
            "save" | "savebusy" => {
                let n = server.world.loaded_chunk_count();
                server.world.save_all_chunks().unwrap();
                p.notes.push(format!("{n} chunks saved"));
            }
            other => panic!("unknown phase {other}"),
        }
        set_phase(0);
        let (c, w) = t.stop();
        p.cpu = c;
        p.wall = w;
        p.window = t.window();
        let bytes = net.bytes - b0;
        if bytes > 0 {
            p.notes.push(format!("{:.1} MB to the client, CFB8 encryption {:.3} s cpu", bytes as f64 / 1e6, net.enc_cpu - e0));
        }
        #[cfg(feature = "perf-layer")]
        if let Some((st, sz)) = server.world.prefetch_stats() {
            p.notes.push(format!("terrain layer {st:?}, queued/running/held {sz:?}"));
        }
        #[cfg(feature = "perf-layer")]
        if let Some((r, w)) = server.world.storage.as_ref().and_then(|s| s.io_stats()) {
            p.notes.push(format!("region reads {r:?}, region writes {w:?}"));
        }
        p.notes.push(format!(
            "pending block ticks {}, entities {}, chunks unloaded so far {}",
            server.world.scheduled_ticks().count(),
            server.world.entity_map.len(),
            server.world.chunks_unloaded_total
        ));
        if let Some(d) = &net.digest {
            // the phase's determinism line (perfbench.py prints it per round): the per-tick lines (packets, World.random, counts) and the
            // blocks and metadata of the 15 x 15 chunks around the spawn after the last tick, one hash each
            use std::hash::Hasher;
            let mut h = std::collections::hash_map::DefaultHasher::new();
            for l in &d[digest0..] {
                h.write(l.as_bytes());
            }
            let mut hw = std::collections::hash_map::DefaultHasher::new();
            for x in spawn.0 - 112..spawn.0 + 112 {
                for z in spawn.2 - 112..spawn.2 + 112 {
                    for y in 0..256 {
                        hw.write_i32(server.world.get_block(x, y, z) | server.world.get_block_metadata(x, y, z) << 12);
                    }
                }
            }
            p.notes.push(format!("DIGEST {} ticks {:016x} world {:016x} lcg {}", p.name, h.finish(), hw.finish(), server.world.random_tick_lcg));
        }
        results.push(p);
    }
    if let Some(d) = &net.digest {
        std::fs::write(out.join("digest.txt"), d.join("\n") + "\n").unwrap();
    }
    if let Some(path) = &ticklog {
        // one line per tick: phase, tick number inside the phase, cpu microseconds, instructions, cycles (0 without counters)
        let mut t = String::from("phase,tick,cpu_us,instructions,cycles\n");
        for p in &results {
            for (k, c) in p.tick_cpu.iter().enumerate() {
                t.push_str(&format!("{},{},{:.1},{},{}\n", p.name, k, c * 1e6, p.tick_ins.get(k).copied().unwrap_or(0), p.tick_cyc.get(k).copied().unwrap_or(0)));
            }
        }
        std::fs::write(path, t).unwrap();
    }
    println!("perf_probe seed {seed} fly {fly_ticks} busy {busy_ticks}");
    for p in &results {
        report_phase(p);
    }
    #[cfg(windows)]
    if let Some(s) = sampler {
        let samples = s.finish();
        write_profile(&samples, &names, &out);
    }
}

/// Per phase: the self (leaf) and total (inclusive) share of each function, and collapsed stacks for a flame graph.
#[cfg(windows)]
fn write_profile(s: &sampler::Samples, names: &[&str], out: &std::path::Path) {
    let mut syms = sampler::Symbols::new();
    let mut offset = 0usize;
    // phase -> (stack string -> weight)
    let mut collapsed: BTreeMap<u32, BTreeMap<String, u64>> = BTreeMap::new();
    let mut selfw: BTreeMap<u32, BTreeMap<String, u64>> = BTreeMap::new();
    let mut total: BTreeMap<u32, BTreeMap<String, u64>> = BTreeMap::new();
    let mut leaf_lines: BTreeMap<u32, BTreeMap<String, u64>> = BTreeMap::new();
    let mut phase_w: BTreeMap<u32, u64> = BTreeMap::new();
    for &(phase, w, n) in &s.head {
        let frames = &s.frames[offset..offset + n as usize];
        offset += n as usize;
        let mut names_stack: Vec<String> = Vec::new();
        for (i, &a) in frames.iter().enumerate() {
            for f in syms.resolve(a, i > 0) {
                names_stack.push(f.clone());
            }
        }
        // only the frames below main (and std's runtime) are interesting
        if let Some(p) = names_stack.iter().position(|f| f.ends_with("perf_probe::main")) {
            names_stack.truncate(p + 1);
        }
        *phase_w.entry(phase).or_default() += w;
        if let Some(leaf) = names_stack.first() {
            *selfw.entry(phase).or_default().entry(leaf.clone()).or_default() += w;
            if let Some(l) = sampler::line_of(frames[0]) {
                *leaf_lines.entry(phase).or_default().entry(format!("{leaf} @ {l}")).or_default() += w;
            }
        }
        let mut seen = std::collections::HashSet::new();
        for f in &names_stack {
            if seen.insert(f.as_str()) {
                *total.entry(phase).or_default().entry(f.clone()).or_default() += w;
            }
        }
        let st: Vec<&str> = names_stack.iter().rev().map(|s| s.as_str()).collect();
        *collapsed.entry(phase).or_default().entry(st.join(";")).or_default() += w;
    }
    let mut report = String::new();
    for (phase, pw) in &phase_w {
        let name = names.get(*phase as usize).copied().unwrap_or("?");
        report.push_str(&format!("\n=== phase {name}: {} samples-weight {:.3} Gcycles\n", s.head.iter().filter(|h| h.0 == *phase).count(), *pw as f64 / 1e9));
        let top = |m: &BTreeMap<String, u64>, k: usize, r: &mut String| {
            let mut v: Vec<_> = m.iter().collect();
            v.sort_by(|a, b| b.1.cmp(a.1));
            for (f, w) in v.into_iter().take(k) {
                r.push_str(&format!("  {:6.2}%  {}\n", *w as f64 * 100.0 / *pw as f64, shorten(f)));
            }
        };
        report.push_str("-- self\n");
        top(&selfw[phase], 45, &mut report);
        report.push_str("-- total (inclusive)\n");
        top(&total[phase], 90, &mut report);
        report.push_str("-- hottest leaf lines\n");
        if let Some(m) = leaf_lines.get(phase) {
            top(m, 30, &mut report);
        }
        let mut f = String::new();
        for (st, w) in &collapsed[phase] {
            f.push_str(&format!("{st} {w}\n"));
        }
        std::fs::write(out.join(format!("stacks-{name}.txt")), f).unwrap();
    }
    std::fs::write(out.join("profile.txt"), &report).unwrap();
    println!("profile: {} samples, written to {}", s.head.len(), out.join("profile.txt").display());
}

fn kind(e: &Entity) -> String {
    match e {
        Entity::PathMob(m) => format!("{:?}", m.kind),
        Entity::Item(_) => "Item".into(),
        Entity::Player(_) => "Player".into(),
        Entity::Bat(_) => "Bat".into(),
        Entity::XpOrb(_) => "XpOrb".into(),
        Entity::Arrow(_) => "Arrow".into(),
        _ => "other".into(),
    }
}

#[cfg(windows)]
fn shorten(f: &str) -> String {
    let s: String = f.chars().take(160).collect();
    s
}
