//! BENCH-SIEGE-COST: the per-tick cost of the villager overhaul's guards, Cleric minions and mob ragdolls stacking in a big village siege (pre-build audit 0720, "can wait").
//!
//! One village on a flat stone platform: 40 villagers (8 guards, 4 of them with a fletcher's bow, 2 master Clerics, the rest masons and farmers) around a bell, at night. After a calm
//! stretch a siege wave (12 zombies, 6 skeletons, 5 spiders, 1 creeper: the director's `Raider` focus) comes in from the east. The same wave and village run through the real
//! `Server::tick` (tracker, packets of one watching player) in five variants:
//!
//! - `off`: the overhaul off (the guards and Clerics are plain villagers, the mobs vanilla),
//! - `on`: the overhaul on, minions off (`parts.summon = false`),
//! - `minions`: + the Clerics' spectral minions,
//! - `on+rag`: the overhaul on, minions off, every mob a player kills dies as a physics ragdoll (odds 1; the bench player kills one mob every 10 ticks of the siege),
//! - `ragdolls`: minions on + the ragdolls.
//!
//! A bench, not a check: `SIEGE_BENCH=1 remote.py test --vm oracle --summary -- --profile release -p mc-server -k siege_bench_table --env SIEGE_BENCH=1` (Linux: user-space instructions of the
//! tick thread through `perf_event_open`, the CPU time elsewhere; ends in a panic that carries the table, which is what a runner shows of a test). `SIEGE_PERF=1` also runs
//! `sudo -n perf record` on the tick thread over the siege window of each variant and adds the flat self shares (`SIEGE_PERF=cg` adds `--call-graph dwarf` and children shares).
//! `SIEGE_ONLY=off,on` runs only those variants (the perf report of a variant takes minutes: profile one or two at a time, the test runner kills a test after 600 s). `SIEGE_TICKS=n` changes the siege window (default 500 ticks after 100 calm ones).
//!
//! The plain tests (every normal run) check the scene (the counts above), that a run is deterministic (a hash of every villager's cell), that the minions and the ragdoll corpses appear
//! under their switches and that nothing crashes with the overhaul off.

use mc_core::entity::{Entity, MobKind};
use mc_core::item::ItemStack;
use mc_core::vox_ext::threat::siege::Focus;
use mc_core::vox_ext::types::{duty, Prof, VoxVillage, VoxVillager};
use mc_core::vox_ext::VoxConfig;
use mc_core::world::vox::fletcher::{ARROW, BOW};
use mc_core::world::World;
use mc_net::packets::CustomPayload;
use mc_net::{JString, Out, Packet};
use mc_server::Server;
use std::sync::Arc;

#[cfg(target_os = "linux")]
mod hw {
    use std::cell::Cell;
    extern "C" {
        fn syscall(num: i64, ...) -> i64;
        fn clock_gettime(id: i32, ts: *mut [i64; 2]) -> i32;
    }
    thread_local!(static FD: Cell<Option<i32>> = const { Cell::new(None) });
    thread_local!(static TRIED: Cell<u8> = const { Cell::new(0) });

    /// The CPU time of this thread in ns.
    pub fn thread_cpu_ns() -> u128 {
        let mut t = [0i64; 2];
        unsafe { clock_gettime(3, &mut t) };
        t[0] as u128 * 1_000_000_000 + t[1] as u128
    }

    pub fn tid() -> i64 {
        unsafe { syscall(186) }
    }

    /// CLOCK_MONOTONIC in ns (the clock `perf record -k monotonic` stamps its samples with).
    pub fn mono_ns() -> u64 {
        let mut t = [0i64; 2];
        unsafe { clock_gettime(1, &mut t) };
        (t[0] as u64) * 1_000_000_000 + t[1] as u64
    }

    /// User-space instructions of this thread so far (`perf_event_open`, as the town bench); None where the VM has no PMU.
    pub fn instructions() -> Option<u64> {
        if FD.with(|f| f.get()).is_none() && TRIED.with(|t| t.get()) < 2 {
            if TRIED.with(|t| t.replace(t.get() + 1)) == 1 {
                let _ = std::process::Command::new("sudo").args(["-n", "sysctl", "-w", "kernel.perf_event_paranoid=1"]).output();
            }
            let mut attr = [0u64; 14];
            attr[0] = 112u64 << 32;
            attr[1] = 1; // INSTRUCTIONS
            attr[5] = (1 << 5) | (1 << 6); // exclude_kernel, exclude_hv
            let fd = unsafe { syscall(298, attr.as_ptr(), 0i32, -1i32, -1i32, 8u64) as i32 };
            if fd >= 0 {
                FD.with(|f| f.set(Some(fd)));
            }
        }
        let fd = FD.with(|f| f.get())?;
        let mut v = 0u64;
        let r = unsafe { syscall(0, fd as i64, &mut v as *mut u64, 8i64) };
        (r == 8).then_some(v)
    }
}

#[cfg(not(target_os = "linux"))]
mod hw {
    pub fn thread_cpu_ns() -> u128 {
        0
    }
    pub fn tid() -> i64 {
        0
    }
    pub fn mono_ns() -> u64 {
        0
    }
    pub fn instructions() -> Option<u64> {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Variant {
    Off,
    On,
    Minions,
    OnRag,
    Ragdolls,
}

impl Variant {
    const ALL: [Variant; 5] = [Variant::Off, Variant::On, Variant::Minions, Variant::OnRag, Variant::Ragdolls];

    fn name(self) -> &'static str {
        match self {
            Variant::Off => "off",
            Variant::On => "on",
            Variant::Minions => "minions",
            Variant::OnRag => "on+rag",
            Variant::Ragdolls => "ragdolls",
        }
    }
    fn vox(self) -> bool {
        self != Variant::Off
    }
    fn summon(self) -> bool {
        matches!(self, Variant::Minions | Variant::Ragdolls)
    }
    fn ragdoll(self) -> bool {
        matches!(self, Variant::OnRag | Variant::Ragdolls)
    }
}

const NIGHT: i64 = 14_000;
const CALM: usize = 100;
const COLS: i32 = 6;
const VILLAGERS: i32 = 40;

fn put(w: &mut World, x: i32, y: i32, z: i32, id: i32, meta: i32) {
    let c = w.chunk_mut(x >> 4, z >> 4).expect("the chunk is loaded");
    c.set_block(x & 15, y, z & 15, id, meta, true);
}

/// What the scene holds: the ids of the guards, Clerics and the wave (in spawn order).
struct Scene {
    server: Server,
    idx: usize,
    player: u64,
    guards: Vec<u64>,
    clerics: Vec<u64>,
    wave: Vec<u64>,
}

fn player_pos(server: &mut Server, eid: u64, x: f64, y: f64, z: f64) {
    server.with_net(|_n, w| {
        if let Some(Entity::Player(p)) = w.entity_map.get_mut(&eid) {
            World::set_position_and_angles(&mut p.base, &mut p.living, x, y, z, 0.0, 0.0);
            p.base.on_ground = true;
            p.spawn_protection_ticks = 0;
            p.abilities.invulnerable = true;
            p.abilities.creative_mode = true;
            p.abilities.allow_flying = true;
            p.abilities.flying = true;
        }
    });
}

fn raw(p: &dyn Packet) -> Vec<u8> {
    let mut o = Out::new();
    p.write(&mut o).expect("the packet encodes");
    let mut bytes = vec![p.id()];
    bytes.extend_from_slice(&o.buf);
    bytes
}

/// The village, the player and the (not yet spawned) wave. `huts`: villagers and guards stand in their huts (the layout of the town bench).
fn build(v: Variant) -> Scene {
    let started = mc_core::server::start_flat(3, "", false);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    world.difficulty = 2;
    world.ambient_darkness = 11;
    world.spawn_point = (0, 61, 0);
    world.time = NIGHT;
    world.day_time = NIGHT;
    if std::env::var_os("SIEGE_RAIN").is_some() {
        // (SIEGE_RAIN=1: it rains for the whole run, at full strength: every moved entity asks `is_raining_at`)
        world.weather.raining = true;
        world.weather.rain = 1.0;
        world.weather.prev_rain = 1.0;
        world.weather.rain_time = i32::MAX / 2;
    }
    // (a wider square than the platform: a mob that wanders off must not make the world generate a chunk inside the measured tick)
    for cx in -9..=9 {
        for cz in -8..=8 {
            world.load_chunk(cx, cz);
        }
    }
    for x in -50..=64 {
        for z in -40..=40 {
            put(&mut world, x, 60, z, 1, 0);
        }
    }
    // the bell hangs under a stone block at the heart (the attached bell the alarm looks for)
    put(&mut world, 0, 62, 0, 1, 0);
    put(&mut world, 0, 61, 0, i32::from(mc_backports::ids::BELL), mc_core::bp_ext::vox_blocks::BELL_CEILING);
    let a = world.villages.new_village();
    world.villages.list.push(a);
    world.villages.arena[a].center = (0, 61, 0);
    world.villages.arena[a].radius = 32;
    let mut server = Server::new(world, 6, 20, 0);
    server.net().arbitrary_attr_hashes = true;
    server.net().keep_bytes_up_to = 1 << 20;
    let mut cfg = VoxConfig::default();
    cfg.parts.summon = v.summon();
    if v.vox() {
        server.set_villager_overhaul(Some(Arc::new(cfg)));
        server.world.vox.as_mut().expect("VOX").villages.push(VoxVillage { id: 1, happiness: 50, last_day: -1, last_cycle: -1, center: (0, 61, 0), radius: 32, ..Default::default() });
    }
    server.world.spawn_animals = false;
    if v.ragdoll() {
        server.net().ragdoll_physics = true;
        server.net().ragdoll_mob_odds = 1;
    }
    let idx = server.login("siege");
    let player = server.net().players[idx].eid;
    player_pos(&mut server, player, 2.5, 62.0, 4.5);
    if v.ragdoll() {
        // (the channel list: the corpses' stream goes to the player too)
        let t = server.net().ticks + 1;
        let data = mc_net::ench_channel::register_list(&["MCRS|Ragdoll"]);
        server.queue_incoming(idx, t, raw(&CustomPayload { channel: JString::from("REGISTER"), size: data.len() as i32, data: Some(data) }));
    }
    let vil = server.world.villages.list[0];
    let (mut guards, mut clerics) = (Vec::new(), Vec::new());
    let mut guard_n = 0;
    server.with_net(|_n, w| {
        for i in 0..VILLAGERS {
            let row = i / COLS + i32::from(i / COLS >= 4);
            let (ox, oz) = (-5 * COLS + 10 * (i % COLS), -26 + 6 * row);
            for x in -1..=4 {
                for z in -1..=3 {
                    for y in 61..=64 {
                        if y == 64 || x == -1 || x == 4 || z == -1 || z == 3 {
                            put(w, ox + x, y, oz + z, 5, 0);
                        }
                    }
                }
            }
            put(w, ox - 1, 61, oz + 1, 64, 0);
            put(w, ox - 1, 62, oz + 1, 64, 8);
            // (the village record keeps its doors: vanilla drops a village without one at its first tick, and the overhaul finds its village through the record)
            let d = w.villages.new_door(mc_core::village::VillageDoor::new(ox - 1, 61, oz + 1, 1, 0, 0));
            w.villages.village_add_door(vil, d);
            put(w, ox + 1, 61, oz + 1, 26, 8);
            let post = [ox + 3, 61, oz + 2];
            let guard = i % 5 == 1;
            let cleric = i == 3 || i == 23;
            let mason = i % 2 == 0 && !cleric;
            if mason {
                put(w, post[0], post[1], post[2], 200, 0);
            }
            if cleric {
                // (the cleric's workstation: without it the first evaluation takes the profession away)
                put(w, post[0], post[1], post[2], i32::from(mc_core::vox_ext::types::BREWING_STAND), 0);
            }
            if guard {
                put(w, post[0], post[1], post[2], mc_backports::ids::GUARD_POST.into(), 0);
            }
            let (x, z) = (f64::from(ox) + 2.5, f64::from(oz) + 1.5);
            let mut m = w.new_villager(0, x, 61.0, z);
            World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
            if v.vox() {
                let mut vv = VoxVillager::fresh(-1);
                vv.bell = Some([0, 61, 0]);
                if mason {
                    vv.prof = Prof::Mason;
                    vv.job = Some(post);
                    vv.locked = true;
                }
                if cleric {
                    vv.prof = Prof::Cleric;
                    vv.job = Some(post);
                    vv.locked = true;
                    vv.level = 5;
                }
                if guard {
                    vv.prof = Prof::Guard;
                    vv.job = Some(post);
                    vv.locked = true;
                    vv.level = 3;
                    vv.duty = duty::ON;
                    let mut g = mc_core::world::vox::guards::new_guard(&VoxConfig::default(), 0);
                    g.weapon_tier = 1;
                    vv.guard = Some(g);
                    m.living.equipment = [Some(ItemStack::new(272, 1, 0)), Some(ItemStack::new(301, 1, 0)), Some(ItemStack::new(300, 1, 0)), Some(ItemStack::new(299, 1, 0)), Some(ItemStack::new(298, 1, 0))];
                    m.living.attack_damage = None;
                    // (a fletcher's bow and arrows in the post's store: the guard is an archer; four of the eight)
                    if guard_n % 2 == 0 {
                        let vw = w.vox.as_mut().expect("VOX");
                        vw.store_put(post, Prof::Guard.id(), &ItemStack::new(BOW, 1, 0));
                        vw.store_put(post, Prof::Guard.id(), &ItemStack::new(ARROW, 64, 0));
                    }
                    guard_n += 1;
                }
                m.vil.vox = Some(mc_core::world::vox::share(vv));
            }
            let id = w.add_entity_id(Entity::PathMob(Box::new(m))).expect("the chunk is loaded");
            if guard {
                guards.push(id);
            }
            if cleric {
                clerics.push(id);
            }
        }
    });
    Scene { server, idx, player, guards, clerics, wave: Vec::new() }
}

/// The siege wave: 12 zombies, 6 skeletons, 5 spiders, 1 creeper in a block at the east edge of the village (x 30..44; `SIEGE_WAVE=n` repeats the wave n times), the director's `Raider` focus (vanilla aim with the overhaul off).
fn spawn_wave(s: &mut Scene, v: Variant) {
    let times: usize = std::env::var("SIEGE_WAVE").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let kinds: Vec<MobKind> = (0..times).flat_map(|_| std::iter::repeat_n(MobKind::Zombie, 12).chain(std::iter::repeat_n(MobKind::Skeleton, 6)).chain(std::iter::repeat_n(MobKind::Spider, 5)).chain([MobKind::Creeper])).collect();
    let mut ids = Vec::new();
    s.server.with_net(|_n, w| {
        for (k, kind) in kinds.into_iter().enumerate() {
            let (x, z) = (30.5 + 2.5 * f64::from(k as i32 % 6), -12.5 + 2.0 * f64::from((k as i32 / 6) % 12) + 0.3 * f64::from(k as i32 % 3));
            let mut m = w.new_animal(kind, x, 61.0, z);
            World::set_position_and_angles(&mut m.base, &mut m.living, x, 61.0, z, 0.0, 0.0);
            if kind == MobKind::Zombie {
                // (a helmet: the night is the scenario, not the sun)
                m.living.equipment[4] = Some(ItemStack::new(298, 1, 0));
            }
            if v.vox() {
                mc_core::world::vox::threat::siege::apply_focus(&mut m, Focus::Raider);
            }
            ids.push(w.add_entity_id(Entity::PathMob(Box::new(m))).expect("the chunk is loaded"));
        }
    });
    s.wave = ids;
}

/// The bench player kills the first living mob of the wave (health to 0.5, then its blow: `living_die` with a player attacker rolls the ragdoll dice).
fn player_kills_one(s: &mut Scene) -> bool {
    let (player, wave) = (s.player, s.wave.clone());
    s.server.with_net(|_n, w| {
        let Some(t) = wave.into_iter().find(|id| matches!(w.entity_map.get(id), Some(Entity::PathMob(m)) if !m.living.dead && !m.base.removed)) else { return false };
        if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&t) {
            m.living.health = 0.5;
            m.living.invulnerable_timer = 0;
        }
        mc_server::handler::with_player(w, player, |w, p| w.player_attack(p, t));
        true
    })
}

fn drain(s: &mut Scene) {
    for p in s.server.net().players.iter_mut() {
        std::hint::black_box(std::mem::take(&mut p.outbox));
    }
}

/// FNV over every villager's id and cell (an eighth of a block) in id order.
fn hash(s: &Scene) -> u64 {
    let w = &s.server.world;
    let mut ids: Vec<u64> = w.entity_map.iter().filter(|(_, e)| matches!(e, Entity::PathMob(m) if m.kind == MobKind::Villager)).map(|(i, _)| *i).collect();
    ids.sort_unstable();
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for i in ids {
        let Some(Entity::PathMob(m)) = w.entity_map.get(&i) else { continue };
        for v in [i, (m.base.x * 8.0) as i64 as u64, (m.base.y * 8.0) as i64 as u64, (m.base.z * 8.0) as i64 as u64] {
            h = (h ^ v).wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

#[derive(Default, Clone)]
struct Row {
    /// Instructions and CPU ns of one `Server::tick`.
    ins: u64,
    ns: u128,
    minions: usize,
    corpses: usize,
    mobs: usize,
    /// CLOCK_MONOTONIC at the start and the end of the tick.
    t0: u64,
    t1: u64,
}

#[derive(Default)]
struct Run {
    calm: Vec<Row>,
    siege: Vec<Row>,
    hash: u64,
    villagers_dead: usize,
    guards_alive: usize,
    mobs_left: usize,
    kills_by_player: usize,
    peak_minions: usize,
    peak_corpses: usize,
    profile: String,
}

fn census(s: &Scene) -> (usize, usize, usize) {
    let w = &s.server.world;
    let mut minions = 0;
    let mut mobs = 0;
    for e in w.entity_map.values() {
        let Entity::PathMob(m) = e else { continue };
        if m.base.removed || m.living.dead {
            continue;
        }
        if m.living.minion {
            minions += 1;
        } else if m.kind != MobKind::Villager && m.kind != MobKind::IronGolem {
            mobs += 1;
        }
    }
    (minions, w.ragdoll_hold.len(), mobs)
}

fn perf_start(tag: &str) -> Option<(std::process::Child, String)> {
    let mode = std::env::var("SIEGE_PERF").ok()?;
    let cg = mode == "cg";
    // (`pkill -f` takes the file name as a regex: no `+` in it)
    let file = format!("/tmp/siegeperf_{}_{}.data", std::process::id(), tag.replace('+', "_"));
    let c = std::process::Command::new("sudo")
        .args(["-n", "perf", "record", "-k", "monotonic", "-e", "instructions:u", "-c", if cg { "300000" } else { "200000" }, "-o", &file, "-t", &hw::tid().to_string()])
        .args(if cg { vec!["--call-graph", "dwarf,12288"] } else { vec![] })
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::inherit())
        .spawn()
        .ok()?;
    std::thread::sleep(std::time::Duration::from_millis(1500));
    Some((c, file))
}

/// `window`: the monotonic ns span of the window's most expensive tick; its samples are listed by symbol too (the flat profile of the whole window hides a one-tick spike).
fn perf_stop(h: Option<(std::process::Child, String)>, tag: &str, window: Option<(u64, u64)>) -> String {
    let Some((mut c, file)) = h else { return String::new() };
    let _ = std::process::Command::new("sudo").args(["-n", "pkill", "-INT", "-f", &file.replacen("siegeperf", "[s]iegeperf", 1)]).status();
    let _ = c.wait();
    let cg = std::env::var("SIEGE_PERF").as_deref() == Ok("cg");
    let r = std::process::Command::new("sudo")
        .args(["-n", "perf", "report", "-i", &file, if cg { "--children" } else { "--no-children" }, "--stdio", "--sort", "symbol", "-g", "none", "--percent-limit", if cg { "1.5" } else { "0.7" }])
        .output();
    let txt = r.map(|o| String::from_utf8_lossy(&o.stdout).lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()).take(45).collect::<Vec<_>>().join("\n")).unwrap_or_default();
    let mut spike = String::new();
    if let Some((a, b)) = window {
        let o = std::process::Command::new("sudo").args(["-n", "perf", "script", "-i", &file, "--ns", "-F", "time,ip,sym"]).output();
        let text = o.map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
        let mut by: std::collections::HashMap<String, u64> = std::collections::HashMap::new();
        let mut n = 0u64;
        for l in text.lines() {
            let l = l.trim();
            let Some((t, rest)) = l.split_once(':') else { continue };
            // (`ip sym`: the address, then the symbol)
            let sym = rest.trim().split_once(' ').map_or("?", |x| x.1);
            let Some((sec, ns)) = t.trim().split_once('.') else { continue };
            let (Ok(sec), Ok(ns)) = (sec.parse::<u64>(), ns.parse::<u64>()) else { continue };
            let t = sec * 1_000_000_000 + ns;
            if t >= a && t <= b {
                *by.entry(sym.trim().to_string()).or_default() += 1;
                n += 1;
            }
        }
        let mut v: Vec<(String, u64)> = by.into_iter().collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.1));
        spike = format!("\nSPIKE TICK of {tag} ({n} samples x 200000 instr)\n{}", v.iter().take(14).map(|(k, c)| format!("{:>5.1}%  {k}", *c as f64 * 100.0 / n.max(1) as f64)).collect::<Vec<_>>().join("\n"));
    }
    format!("PROFILE {tag} (siege window, tick thread)\n{txt}{spike}")
}

fn run(v: Variant, siege_ticks: usize, profile: bool) -> Run {
    let mut s = build(v);
    let mut out = Run::default();
    let mut killed = 0;
    let tick = |s: &mut Scene, into: &mut Vec<Row>| {
        let i0 = hw::instructions();
        let c0 = hw::thread_cpu_ns();
        let t0 = hw::mono_ns();
        s.server.tick();
        let t1 = hw::mono_ns();
        let ns = hw::thread_cpu_ns() - c0;
        let ins = match (i0, hw::instructions()) {
            (Some(a), Some(b)) => b - a,
            _ => 0,
        };
        drain(s);
        let (minions, corpses, mobs) = census(s);
        into.push(Row { ins, ns, minions, corpses, mobs, t0, t1 });
    };
    // (the first ticks settle the login and the chunk sends; they stay out of the calm window)
    let mut settle = Vec::new();
    for _ in 0..40 {
        tick(&mut s, &mut settle);
    }
    for _ in 0..CALM - 40 {
        tick(&mut s, &mut out.calm);
    }
    spawn_wave(&mut s, v);
    let ph = if profile { perf_start(v.name()) } else { None };
    for t in 0..siege_ticks {
        if v.ragdoll() && t >= 30 && t % 10 == 0 && player_kills_one(&mut s) {
            killed += 1;
        }
        tick(&mut s, &mut out.siege);
    }
    let top = out.siege.iter().max_by_key(|r| r.ins).map(|r| (r.t0, r.t1));
    out.profile = perf_stop(ph, v.name(), top);
    let w = &s.server.world;
    out.hash = hash(&s);
    out.villagers_dead = (VILLAGERS as usize).saturating_sub(w.entity_map.values().filter(|e| matches!(e, Entity::PathMob(m) if m.kind == MobKind::Villager && !m.base.removed && !m.living.dead)).count());
    out.guards_alive = s.guards.iter().filter(|g| matches!(w.entity_map.get(g), Some(Entity::PathMob(m)) if !m.base.removed && !m.living.dead)).count();
    out.mobs_left = census(&s).2;
    out.kills_by_player = killed;
    out.peak_minions = out.siege.iter().map(|r| r.minions).max().unwrap_or(0);
    out.peak_corpses = out.siege.iter().map(|r| r.corpses).max().unwrap_or(0);
    let _ = (s.idx, &s.clerics);
    out
}

fn pct(v: &mut [u64], p: f64) -> u64 {
    if v.is_empty() {
        return 0;
    }
    v.sort_unstable();
    v[(((v.len() - 1) as f64) * p).round() as usize]
}

fn stats(rows: &[Row]) -> (f64, u64, u64, u64, f64, f64) {
    let n = rows.len().max(1) as f64;
    let mut ins: Vec<u64> = rows.iter().map(|r| r.ins).collect();
    let mean = ins.iter().sum::<u64>() as f64 / n;
    let (med, p99, max) = (pct(&mut ins, 0.5), pct(&mut ins, 0.99), pct(&mut ins, 1.0));
    let ms_mean = rows.iter().map(|r| r.ns).sum::<u128>() as f64 / n / 1e6;
    let ms_max = rows.iter().map(|r| r.ns).max().unwrap_or(0) as f64 / 1e6;
    (mean, med, p99, max, ms_mean, ms_max)
}

#[test]
fn siege_bench_table() {
    let Some(mode) = std::env::var_os("SIEGE_BENCH") else { return };
    let _ = mode;
    let siege: usize = std::env::var("SIEGE_TICKS").ok().and_then(|v| v.parse().ok()).unwrap_or(500);
    let profile = std::env::var_os("SIEGE_PERF").is_some();
    let m = |x: f64| x / 1e6;
    let mut lines = vec![format!(
        "SIEGE BENCH: {VILLAGERS} villagers (8 guards, 4 bows, 2 master clerics), wave of {} x (12 zombies, 6 skeletons, 5 spiders, 1 creeper), {CALM} calm ticks then {siege} siege ticks (Minsn = million user instructions of the tick thread; PMU {})",
        std::env::var("SIEGE_WAVE").unwrap_or_else(|_| "1".into()),
        if hw::instructions().is_some() { "available" } else { "NOT available: instr columns are 0" }
    )];
    lines.push("variant   | calm mean | siege mean median p99 max (Minsn) | cpu ms mean / max | >50ms-equiv | peak minions corpses | mobs left (clear tick) | vill dead | guards alive | hash".to_string());
    let mut profs = Vec::new();
    let only = std::env::var("SIEGE_ONLY").unwrap_or_default();
    for v in Variant::ALL.into_iter().filter(|v| only.is_empty() || only.split(',').any(|o| o == v.name())) {
        let r = run(v, siege, profile);
        let (cm, ..) = stats(&r.calm);
        let (sm, med, p99, max, ms_mean, ms_max) = stats(&r.siege);
        let ins_total: u64 = r.siege.iter().map(|x| x.ins).sum();
        let ns_total: u128 = r.siege.iter().map(|x| x.ns).sum();
        // 50 ms of this run's own speed: (instructions per ns of the siege window) x 50 ms
        let per_ms = if ns_total > 0 { ins_total as f64 / (ns_total as f64 / 1e6) } else { 0.0 };
        let budget = (per_ms * 50.0) as u64;
        let over_ins = if budget > 0 { r.siege.iter().filter(|x| x.ins > budget).count() } else { 0 };
        let over_cpu = r.siege.iter().filter(|x| x.ns > 50_000_000).count();
        lines.push(format!(
            "{:<9} | {:>9.3} | {:>9.3} {:>6.3} {:>6.3} {:>6.3} | {:>6.2} / {:>6.2} | {} by insn ({:.0} Minsn = 50 ms), {} by cpu | {:>3} {:>3} | {:>3} ({}) | {:>2} | {} | {:016x}",
            v.name(),
            m(cm),
            m(sm),
            m(med as f64),
            m(p99 as f64),
            m(max as f64),
            ms_mean,
            ms_max,
            over_ins,
            m(budget as f64),
            over_cpu,
            r.peak_minions,
            r.peak_corpses,
            r.mobs_left,
            r.siege.iter().position(|x| x.mobs == 0).map_or("-".to_string(), |t| t.to_string()),
            r.villagers_dead,
            r.guards_alive,
            r.hash,
        ));
        if !r.profile.is_empty() {
            profs.push(r.profile.clone());
        }
        let mut top: Vec<(usize, u64, f64)> = r.siege.iter().enumerate().map(|(i, x)| (i, x.ins, x.ns as f64 / 1e6)).collect();
        top.sort_by_key(|t| std::cmp::Reverse(t.1));
        lines.push(format!("          top5 ticks of the window (tick: Minsn, ms) {}", top.iter().take(5).map(|t| format!("{}: {:.2}, {:.1}", t.0, m(t.1 as f64), t.2)).collect::<Vec<_>>().join(" | ")));
    }
    lines.extend(profs);
    panic!("{}", lines.join("\n"));
}

#[test]
fn the_scene_holds_what_the_bench_says() {
    let mut s = build(Variant::Minions);
    spawn_wave(&mut s, Variant::Minions);
    let w = &s.server.world;
    let count = |k: MobKind| s.wave.iter().filter(|id| matches!(w.entity_map.get(id), Some(Entity::PathMob(m)) if m.kind == k)).count();
    assert_eq!((count(MobKind::Zombie), count(MobKind::Skeleton), count(MobKind::Spider), count(MobKind::Creeper)), (12, 6, 5, 1));
    assert_eq!(s.guards.len(), 8);
    assert_eq!(s.clerics.len(), 2);
    let vox_guards = s.guards.iter().filter(|g| matches!(w.entity_map.get(g), Some(Entity::PathMob(m)) if m.vil.vox.as_ref().is_some_and(|v| v.prof == Prof::Guard))).count();
    assert_eq!(vox_guards, 8, "every guard is a VOX guard");
    let folk = w.entity_map.values().filter(|e| matches!(e, Entity::PathMob(m) if m.kind == MobKind::Villager)).count();
    assert_eq!(folk, VILLAGERS as usize);
    // the overhaul off: the same villagers, none of them a VOX villager
    let s = build(Variant::Off);
    assert!(s.server.world.vox.is_none());
    assert!(s.server.world.entity_map.values().all(|e| !matches!(e, Entity::PathMob(m) if m.vil.vox.is_some())));
}

#[test]
fn a_run_is_deterministic_and_survives_every_variant() {
    for v in [Variant::Off, Variant::Ragdolls] {
        let a = run(v, 120, false);
        let b = run(v, 120, false);
        assert_eq!(a.hash, b.hash, "{}: the villagers end in the same cells", v.name());
        assert_eq!(a.mobs_left, b.mobs_left, "{}", v.name());
    }
}

#[test]
fn the_switches_bring_the_minions_and_the_corpses() {
    // the wave is released at once and the guards and Clerics have 400 ticks
    let on = run(Variant::On, 400, false);
    assert_eq!(on.peak_minions, 0, "minions off");
    assert_eq!(on.peak_corpses, 0, "ragdoll odds 0");
    let minions = run(Variant::Minions, 500, false);
    assert!(minions.peak_minions > 0, "a master cleric casts in the fight");
    let rag = run(Variant::OnRag, 400, false);
    assert!(rag.kills_by_player > 0, "the bench player killed some");
    assert!(rag.peak_corpses > 0, "odds 1: every player kill is a corpse");
}


