//! The extension `server-relight` (P7-14, SRL-4): what the corrector and the light resend cost. Off the extension is vanilla's code
//! path, so the bench is "on against off", interleaved A B A B on fresh seed-3 servers, the same two scenarios as the perf probe:
//! `crowd` (8 creative players fly outwards for 400 ticks: generation, population, light, chunk packets) and `edit` (blocks dug and
//! filled around the spawn, 4 a tick, 600 ticks: the light engine on every block change, and the resends).
//!
//! A bench, not a check: it does nothing unless `SRL4_BENCH` is set (`remote.py test ... -- -k srl4_bench --env SRL4_BENCH=1`), and then
//! it ends in a panic that carries the numbers (a runner that hides the output of passing tests shows them). Wall time of the tick
//! thread (`Instant`), so run it on a quiet machine; the rounds are interleaved to share the noise.

use std::time::Instant;

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::Entity;
use mc_core::world::storage::RegionStorage;
use mc_net::Packet;
use mc_server::Server;

fn move_packet(x: f64, y: f64, z: f64, yaw: f32, pitch: f32, on_ground: bool) -> Vec<u8> {
    let pk = mc_net::packets_gen::PlayerMovePositionAndAngles { x, minY: y, z, y: y + 1.62, yaw, pitch, onGround: on_ground, hasPos: true, hasAngles: true };
    let mut o = mc_net::Out::new();
    pk.write(&mut o).unwrap();
    let mut v = vec![pk.id()];
    v.extend_from_slice(&o.buf);
    v
}

fn new_server(dir: &std::path::Path, on: bool) -> (Server, (i32, i32, i32)) {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.seed_unpinned(12345);
    world.storage = Some(RegionStorage::new(dir));
    world.random_tick_lcg = 7;
    world.init_weather_and_darkness();
    let mut server = Server::new(world, 10, 20, 16);
    server.net().net_mode = true;
    if on {
        server.set_server_relight(true);
        server.net().light_resend_log = Some(Vec::new());
    }
    (server, started.spawn)
}

/// Frames the outboxes as the listener would (their size is what a player would receive).
fn drain(server: &mut Server) -> u64 {
    let mut n = 0u64;
    for p in server.net().players.iter_mut() {
        n += std::mem::take(&mut p.outbox).len() as u64;
    }
    n
}

#[derive(Clone, Default)]
struct Stats {
    ms: Vec<f64>,
    bytes: u64,
    lightings: u64,
    runs: u64,
    engine_ms: f64,
    pending: usize,
    resend: [u64; 4],
    log_summary: String,
}

fn pct(v: &[f64], q: f64) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    s[((s.len() - 1) as f64 * q).round() as usize]
}

fn crowd(on: bool, dir: &std::path::Path) -> Stats {
    let (mut server, _spawn) = new_server(dir, on);
    let mut flyers = Vec::new();
    for i in 0..8 {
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
    let mut st = Stats::default();
    st.bytes += drain(&mut server);
    let n0 = server.world.server_relight_engine_nanos();
    let start_tick = server.net().ticks;
    for (i, &(idx, eid)) in flyers.iter().enumerate() {
        let (x0, y0, z0, yaw, pitch) = match &server.world.entity_map[&eid] {
            Entity::Player(p) => (p.base.x, p.base.y, p.base.z, p.base.yaw, p.living.pitch),
            _ => unreachable!(),
        };
        server.queue_incoming(idx, start_tick + 1, move_packet(x0, y0, z0, yaw, pitch, true));
        let a = i as f64 * std::f64::consts::TAU / 8.0;
        let (dx, dz) = (a.cos(), a.sin());
        for t in 1..=400 {
            let y = y0 + 40.0 + if t % 10 == 0 { -1.0 } else if t % 10 == 5 { 1.0 } else { 0.0 };
            server.queue_incoming(idx, start_tick + 1 + t, move_packet(x0 + dx * t as f64, y, z0 + dz * t as f64, ((t * 7) % 360) as f32 - 180.0, 10.0, false));
        }
    }
    for _ in 0..=400 {
        let t = Instant::now();
        server.tick();
        st.ms.push(t.elapsed().as_secs_f64() * 1000.0);
        st.bytes += drain(&mut server);
    }
    let (s, r) = server.world.server_relight_counts();
    st.lightings = s;
    st.runs = r;
    st.engine_ms = (server.world.server_relight_engine_nanos() - n0) as f64 / 1e6 / st.ms.len() as f64;
    st.pending = server.world.server_relight_pending();
    st.resend = server.net().light_resend_stats;
    st.log_summary = summarize(server.net().light_resend_log.as_deref().unwrap_or(&[]));
    st
}

fn edit(on: bool, dir: &std::path::Path) -> Stats {
    let (mut server, spawn) = new_server(dir, on);
    let idx = server.login("editor");
    let eid = server.net().players[idx].eid;
    if let Some(Entity::Player(pl)) = server.world.entity_map.get_mut(&eid) {
        pl.abilities.creative_mode = true;
        pl.abilities.invulnerable = true;
    }
    let mut st = Stats::default();
    st.bytes += drain(&mut server);
    // let the join and the first light settle, then measure
    for _ in 0..100 {
        server.tick();
        drain(&mut server);
    }
    let base = server.net().light_resend_stats;
    let n0 = server.world.server_relight_engine_nanos();
    let mut rng = 0x2545_F491_4F6C_DD1Du64;
    let mut next = move |m: u64| {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        (rng % m) as i32
    };
    for _ in 0..600 {
        let tk = server.net().ticks + 1;
        let cells: Vec<(i32, i32, bool)> = (0..4).map(|_| (spawn.0 + next(49) - 24, spawn.2 + next(49) - 24, next(2) == 0)).collect();
        server.world_edit_at(tk, |w| {
            for &(x, z, dig) in &cells {
                let h = w.get_height(x, z);
                if dig {
                    w.set_block_with_metadata(x, h - 1, z, 0, 0, 3);
                } else {
                    w.set_block_with_metadata(x, h, z, 1, 0, 3);
                }
            }
        });
        let t = Instant::now();
        server.tick();
        st.ms.push(t.elapsed().as_secs_f64() * 1000.0);
        st.bytes += drain(&mut server);
    }
    let (s, r) = server.world.server_relight_counts();
    st.lightings = s;
    st.runs = r;
    st.engine_ms = (server.world.server_relight_engine_nanos() - n0) as f64 / 1e6 / st.ms.len() as f64;
    st.pending = server.world.server_relight_pending();
    st.resend = server.net().light_resend_stats;
    for (r, b) in st.resend.iter_mut().zip(base) {
        *r -= b;
    }
    st.log_summary = summarize(server.net().light_resend_log.as_deref().unwrap_or(&[]));
    st
}

fn summarize(log: &[(i32, i32, i32, i32)]) -> String {
    let mut seen = std::collections::HashMap::<(i32, i32, i32), u32>::new();
    let mut by_sec = [0u32; 16];
    let mut total = 0;
    for &(_, cx, cz, m) in log {
        for s in 0..16 {
            if m & 1 << s != 0 {
                *seen.entry((cx, cz, s)).or_default() += 1;
                by_sec[s as usize] += 1;
                total += 1;
            }
        }
    }
    let dup = seen.values().filter(|&&n| n > 1).count();
    let chunks: std::collections::HashSet<_> = log.iter().map(|&(_, x, z, _)| (x, z)).collect();
    format!("sections {total} distinct {} (sent more than once {dup}) chunks {} by section {by_sec:?}", seen.len(), chunks.len())
}

fn run_side(name: &str, on: bool, round: usize) -> Stats {
    let dir = std::env::temp_dir().join(format!("srl4-bench-{}-{name}-{on}-{round}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let st = if name == "crowd" { crowd(on, &dir) } else { edit(on, &dir) };
    let _ = std::fs::remove_dir_all(&dir);
    st
}

fn bench() -> String {
    let rounds: usize = std::env::var("SRL4_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(3);
    let mut out = String::new();
    for name in ["crowd", "edit"] {
        let mut sides: [Vec<Stats>; 2] = [Vec::new(), Vec::new()];
        for r in 0..rounds {
            for on in [false, true] {
                sides[on as usize].push(run_side(name, on, r));
            }
        }
        for (i, label) in ["off", "on "].iter().enumerate() {
            let mean = |f: &dyn Fn(&Stats) -> f64| -> f64 {
                let mut v: Vec<f64> = sides[i].iter().map(f).collect();
                v.sort_by(|a, b| a.partial_cmp(b).unwrap());
                v[v.len() / 2]
            };
            let m = mean(&|s| s.ms.iter().sum::<f64>() / s.ms.len() as f64);
            let med = mean(&|s| pct(&s.ms, 0.5));
            let p95 = mean(&|s| pct(&s.ms, 0.95));
            let p99 = mean(&|s| pct(&s.ms, 0.99));
            let max = mean(&|s| pct(&s.ms, 1.0));
            let bytes = mean(&|s| s.bytes as f64);
            let means: Vec<String> = sides[i].iter().map(|s| format!("{:.2}", s.ms.iter().sum::<f64>() / s.ms.len() as f64)).collect();
            let last = sides[i].last().unwrap();
            out.push_str(&format!(
                "{name:5} {label}: tick ms mean {m:.2} median {med:.2} p95 {p95:.2} p99 {p99:.2} max {max:.2} (round means {means:?}); sent {:.2} MB; engine {:.3} ms a tick; initial lightings {} block runs {} pending {}; resends {} sections {} (lazy {}) bytes {:.3} MB\n",
                bytes / 1e6,
                last.engine_ms,
                last.lightings,
                last.runs,
                last.pending,
                last.resend[0],
                last.resend[1],
                last.resend[2],
                last.resend[3] as f64 / 1e6
            ));
            out.push_str(&format!("      log {}\n", last.log_summary));
        }
    }
    out
}

#[test]
fn srl4_bench() {
    if std::env::var("SRL4_BENCH").is_err() {
        return;
    }
    // (as mc_serve: generation recurses deeply)
    let text = std::thread::Builder::new().stack_size(256 << 20).spawn(bench).unwrap().join().unwrap();
    panic!("SRL4_BENCH numbers:\n{text}");
}
