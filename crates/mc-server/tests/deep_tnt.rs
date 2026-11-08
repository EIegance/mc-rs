//! DEEP-TNT-FREEZE: TNT in and around the bedrock layer of a real Deep world (tall bounds, the `vanilla` worldgen preset) on the integrated server's
//! tick, with a watchdog: single blasts at the band boundaries (y -128, -127, -5..-1, 0, 4, 5), a chain of 50 TNT blocks, a primed TNT falling
//! through a shaft from the surface into the Deep, each with and without the `breakable-bedrock` extension. Every scene ends in time (no hang), and
//! the slowest tick is printed (`--nocapture`).
//!
//! `cargo test -p mc-server --release --test deep_tnt -- --nocapture`

use mc_core::entity::{Entity, PrimedTntEntity};
use mc_server::host::{Host, HostConfig};
use mc_worldgen_config::WorldBounds;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// A scratch folder (removed when dropped); the test crate has no tempfile.
struct Scratch(std::path::PathBuf);
impl Scratch {
    fn new() -> Scratch {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!("mcrs-deep-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
        std::fs::create_dir_all(&p).unwrap();
        Scratch(p)
    }
    fn path(&self) -> &std::path::Path {
        &self.0
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Runs `f` on a big-stack thread; a scene that does not end in `secs` seconds is a hang (the thread is left, the test fails).
fn watchdog<T: Send + 'static>(what: &str, secs: u64, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            let _ = tx.send(f());
        })
        .unwrap();
    match rx.recv_timeout(Duration::from_secs(secs)) {
        Ok(v) => v,
        Err(e) => panic!("{what}: the scene panicked or did not finish in {secs} s: {e:?}"),
    }
}

fn open(dir: &std::path::Path, bedrock: bool) -> Host {
    let cfg = HostConfig {
        seed: 7,
        generate_structures: false,
        worldgen: Some("vanilla".into()),
        worldgen_bounds: Some(WorldBounds::TALL),
        content_packs: false,
        monsters: false,
        spawn_animals: false,
        ..HostConfig::integrated(dir.join("world"), "dtnt", 1, 0, dir.to_path_buf())
    };
    let mut host = Host::open(cfg, |_, _| {}).expect("opens");
    if bedrock {
        host.server.set_breakable_bedrock(Some(std::sync::Arc::new(mc_core::bedrock_ext::BedrockConfig::default())), None);
    }
    for cx in -4..=4 {
        for cz in -4..=4 {
            host.server.world.load_chunk(cx, cz);
        }
    }
    host
}

/// A player standing in an air pocket at (x, y, z).
fn stand(host: &mut Host, x: i32, y: i32, z: i32) {
    for dx in -3..=3 {
        for dz in -3..=3 {
            for dy in 0..3 {
                host.server.world.set_block_with_metadata(x + dx, y + dy, z + dz, 0, 0, 3);
            }
            host.server.world.set_block_with_metadata(x + dx, y - 1, z + dz, 1, 0, 3);
        }
    }
    let idx = host.server.login("deep");
    let eid = host.server.net().players[idx].eid;
    if let Some(Entity::Player(p)) = host.server.world.entity_map.get_mut(&eid) {
        mc_core::world::World::set_position_and_angles(&mut p.base, &mut p.living, f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5, 0.0, 0.0);
        p.abilities.invulnerable = true;
        p.abilities.creative_mode = true;
    }
    host.server.world.sync_player_pos_from_map(eid);
}

/// Ticks `n` times; the slowest tick in ms.
fn run(host: &mut Host, n: usize) -> u128 {
    let mut worst = 0;
    for _ in 0..n {
        let t = Instant::now();
        host.tick(|_| {});
        worst = worst.max(t.elapsed().as_millis());
    }
    worst
}

fn prime(host: &mut Host, x: f64, y: f64, z: f64, fuse: i32) {
    let mut t = PrimedTntEntity::new(x, y, z);
    t.fuse = fuse;
    host.server.world.add_entity(Entity::PrimedTnt(t));
}

/// Single blasts at the boundaries of the bands: primed TNT (fuse 1) and the `explode` call itself, with a player 20 blocks off.
fn blasts(bedrock: bool) -> u128 {
    let tmp = Scratch::new();
    let mut host = open(tmp.path(), bedrock);
    stand(&mut host, 40, -60, 40);
    let mut worst = run(&mut host, 20);
    for (i, y) in [-128, -127, -126, -5, -4, -3, -2, -1, 0, 1, 4, 5, 6].into_iter().enumerate() {
        let x = 20 + (i as i32) * 5;
        if bedrock {
            host.server.world.bedrock_blast_next = true;
        }
        host.server.world.explode(None, f64::from(x) + 0.5, f64::from(y) + 0.5, 20.5, 4.0);
        prime(&mut host, f64::from(x) + 0.5, f64::from(y) + 0.5, 30.5, 1);
        worst = worst.max(run(&mut host, 12));
    }
    // a bigger blast and a blast at the edge of the world's columns (unloaded chunks around)
    host.server.world.explode(None, 64.0 * 3.0 + 0.5, -60.5, 8.5, 12.0);
    host.server.world.explode(None, 0.5, -2.5, 0.5, 8.0);
    worst.max(run(&mut host, 100))
}

/// 50 TNT blocks packed in a cube in a pocket at `y`, one of them primed.
fn chain(y: i32, bedrock: bool) -> u128 {
    let tmp = Scratch::new();
    let mut host = open(tmp.path(), bedrock);
    stand(&mut host, 40, -60, 40);
    let mut worst = run(&mut host, 20);
    let n = 5;
    let w = &mut host.server.world;
    for i in 0..n * n * 2 {
        let (x, z, dy) = (60 + i % n, 60 + (i / n) % n, i / (n * n));
        w.set_block_with_metadata(x, y + dy, z, 46, 0, 3);
    }
    host.server.world.light_tnt_block(60, y, 60);
    worst = worst.max(run(&mut host, 400));
    worst
}

/// A primed TNT dropped from the surface down a shaft through the bedrock layer into the Deep.
fn falling(bedrock: bool) -> u128 {
    let tmp = Scratch::new();
    let mut host = open(tmp.path(), bedrock);
    stand(&mut host, 40, -60, 40);
    let mut worst = run(&mut host, 20);
    for y in -100..=120 {
        for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            host.server.world.set_block_with_metadata(80 + dx, y, 80 + dz, 0, 0, 3);
        }
    }
    prime(&mut host, 80.5, 110.5, 80.5, 400);
    prime(&mut host, 80.5, 112.5, 80.5, 40);
    worst = worst.max(run(&mut host, 500));
    worst
}

#[test]
fn single_blasts_at_the_band_boundaries_end_in_time() {
    for bedrock in [false, true] {
        let worst = watchdog("blasts", 600, move || blasts(bedrock));
        println!("[deep_tnt] blasts bedrock={bedrock}: slowest tick {worst} ms");
    }
}

#[test]
fn a_chain_of_50_tnt_blocks_in_and_under_the_bedrock_layer_ends_in_time() {
    for (y, bedrock) in [(-30, false), (-3, false), (-3, true), (1, true), (-125, true)] {
        let worst = watchdog("chain", 600, move || chain(y, bedrock));
        println!("[deep_tnt] chain y {y} bedrock={bedrock}: slowest tick {worst} ms");
    }
}

#[test]
fn a_primed_tnt_falling_through_a_shaft_into_the_deep_ends_in_time() {
    for bedrock in [false, true] {
        let worst = watchdog("falling", 600, move || falling(bedrock));
        println!("[deep_tnt] falling bedrock={bedrock}: slowest tick {worst} ms");
    }
}
