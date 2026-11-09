//! DEEP-BEACON-2: beacons in a real Deep world (the tall bounds, the `vanilla` worldgen preset: the vanilla bedrock layer at y 0..4 over the
//! Deep, the irregular bedrock underside of it, the floor bedrock at -128), on the integrated server's tick with a watchdog.
//!
//! * a beacon at y -2, -73 and -125, with and without a pyramid, ticks for 300 ticks with a player next to it without a panic or a hang;
//! * the Deep's sky rule (`mc_core::deep_beacon`): the column clear up to the bedrock ceiling is "sky" (levels), a block of anything but bedrock
//!   in it is not.
//!
//! `cargo test -p mc-server --release --test deep_beacon`

use mc_server::host::{Host, HostConfig};
use mc_worldgen_config::WorldBounds;
use std::sync::mpsc;
use std::time::Duration;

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

/// Runs `f` on a big-stack thread; a test that does not end in `secs` seconds is a hang (the thread is left, the test fails).
fn watchdog<T: Send + 'static>(secs: u64, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            let _ = tx.send(f());
        })
        .unwrap();
    match rx.recv_timeout(Duration::from_secs(secs)) {
        Ok(v) => v,
        Err(e) => panic!("the scene panicked or did not finish in {secs} s: {e:?}"),
    }
}

fn open(dir: &std::path::Path) -> Host {
    let cfg = HostConfig {
        seed: 7,
        generate_structures: false,
        worldgen: Some("vanilla".into()),
        worldgen_bounds: Some(WorldBounds::TALL),
        content_packs: false,
        monsters: false,
        spawn_animals: false,
        ..HostConfig::integrated(dir.join("world"), "dbeacon", 1, 0, dir.to_path_buf())
    };
    let mut host = Host::open(cfg, |_, _| {}).expect("opens");
    for cx in -3..=3 {
        for cz in -3..=3 {
            host.server.world.load_chunk(cx, cz);
        }
    }
    host
}

/// A cave scene round a beacon at `(x, by, z)`: an air pocket 9 x 9 from 6 under the beacon to 3 over it, the clear shaft from the beacon up to
/// y -1 (the bedrock layer of the core band is over it), and, if `layers` is above 0, a pyramid of that many iron layers under it.
fn build(w: &mut mc_core::world::World, x: i32, by: i32, z: i32, layers: i32) {
    for dx in -4..=4 {
        for dz in -4..=4 {
            for y in (by - 6).max(-127)..=(by + 3).min(-1) {
                w.set_block_with_metadata(x + dx, y, z + dz, 0, 0, 3);
            }
        }
    }
    for y in by + 1..=-1 {
        w.set_block_with_metadata(x, y, z, 0, 0, 3);
    }
    for i in 1..=layers {
        let ly = by - i;
        if ly < -127 {
            break;
        }
        for dx in -i..=i {
            for dz in -i..=i {
                w.set_block_with_metadata(x + dx, ly, z + dz, 42, 0, 3);
            }
        }
    }
    w.set_block_with_metadata(x, by, z, 138, 0, 3);
}

/// One server and one player standing next to the beacon: the ticks run, the chunks and block entities are sent; the beacon's levels come back
/// (None: it lost its block entity). `block_at` puts a stone block in the column at that row.
fn run_scene(by: i32, layers: i32, block_at: Option<i32>, ticks: usize) -> Option<i32> {
    let tmp = Scratch::new();
    let mut host = open(tmp.path());
    let (x, z) = (40, 40);
    build(&mut host.server.world, x, by, z, layers);
    if let Some(row) = block_at {
        host.server.world.set_block_with_metadata(x, row, z, 1, 0, 3);
    }
    let idx = host.server.login("deep");
    let eid = host.server.net().players[idx].eid;
    if let Some(mc_core::entity::Entity::Player(p)) = host.server.world.entity_map.get_mut(&eid) {
        mc_core::world::World::set_position_and_angles(&mut p.base, &mut p.living, f64::from(x) + 2.5, f64::from(by.max(-100)), f64::from(z) + 0.5, 0.0, 0.0);
    }
    host.server.world.sync_player_pos_from_map(eid);
    for _ in 0..ticks {
        host.tick(|_| {});
    }
    let state = host.server.world.beacon_state(x, by, z);
    host.save(true);
    state.map(|s| s.1)
}

#[test]
fn a_beacon_at_y_minus_2_with_and_without_a_pyramid_ticks_and_sees_the_bedrock_ceiling() {
    for (layers, levels) in [(0, 0), (1, 1), (4, 4)] {
        let r = watchdog(240, move || run_scene(-2, layers, None, 300));
        assert_eq!(r, Some(levels), "y -2, {layers} layers");
    }
}

#[test]
fn beacons_deep_in_the_deep_and_at_its_floor_are_active_under_the_bedrock_ceiling() {
    // (-125: only two layers fit over the floor bedrock at -128, whose row is no pyramid block)
    for (by, layers, levels) in [(-73, 4, 4), (-125, 4, 2), (-124, 4, 3)] {
        let r = watchdog(240, move || run_scene(by, layers, None, 300));
        assert_eq!(r, Some(levels), "y {by}");
    }
}

#[test]
fn a_block_in_the_column_puts_a_deep_beacon_out() {
    assert_eq!(watchdog(240, || run_scene(-73, 4, Some(-30), 300)), Some(0), "stone over it");
    assert_eq!(watchdog(240, || run_scene(-73, 4, Some(-2), 300)), Some(0), "stone right under the bedrock");
}
