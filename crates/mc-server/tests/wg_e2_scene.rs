//! WG-E2: builds the world the screenshots of the vertical biomes are taken in (run by hand, `#[ignore]`d): a tall `tall-mountains` world (seed 43)
//! with a grass / leaves / water platform on the peak of chunk (-8, 5) (Frozen Peaks), one on the slope (the column biome), and a room in the Deep
//! Caverns, so that the tint of the three can be seen side by side. The world is written to `$WG_E2_SCENE_DIR/world`; the coordinates of the
//! platforms are printed (`[scene] ...`).
//!
//! `WG_E2_SCENE_DIR=<dir> cargo test -p mc-server --release --test wg_e2_scene -- --ignored --nocapture`

use mc_server::host::{Host, HostConfig};
use mc_worldgen_config::WorldBounds;

/// A platform: grass on dirt, two oak leaves over it, a 3 x 3 pond in a stone rim. `top` is the grass row.
fn platform(w: &mut mc_core::world::World, cx: i32, top: i32, cz: i32) {
    let mut set = |x: i32, y: i32, z: i32, id: i32, meta: i32| {
        w.set_block_with_metadata(x, y, z, id, meta, 3);
    };
    for x in cx - 4..=cx + 10 {
        for z in cz - 4..=cz + 4 {
            for y in top - 3..top {
                set(x, y, z, 3, 0);
            }
            for y in top..top + 6 {
                set(x, y, z, 0, 0);
            }
            set(x, top, z, 2, 0);
        }
    }
    // a hedge of leaves (oak) and a patch of tall grass
    for x in cx - 3..=cx - 1 {
        for z in cz - 3..=cz + 3 {
            set(x, top + 1, z, 18, 0);
            set(x, top + 2, z, 18, 0);
        }
    }
    for z in cz - 3..=cz + 3 {
        set(cx + 1, top + 1, z, 31, 1);
    }
    // the pond
    for x in cx + 3..=cx + 9 {
        for z in cz - 3..=cz + 3 {
            set(x, top, z, 1, 0);
        }
    }
    for x in cx + 4..=cx + 8 {
        for z in cz - 2..=cz + 2 {
            set(x, top, z, 9, 0);
        }
    }
}

#[test]
#[ignore]
fn build_the_scene() {
    let Ok(dir) = std::env::var("WG_E2_SCENE_DIR") else { return };
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            let dir = std::path::PathBuf::from(dir);
            let cfg = HostConfig {
                seed: 43,
                generate_structures: false,
                worldgen: Some("tall-mountains".into()),
                worldgen_bounds: Some(WorldBounds::TALL),
                content_packs: false,
                ..HostConfig::integrated(dir.join("world"), "wge2", 1, 0, dir.clone())
            };
            let mut host = Host::open(cfg, |_, _| {}).expect("opens");
            let w = &mut host.server.world;
            for cx in -10..=-6 {
                for cz in 3..=7 {
                    w.load_chunk(cx, cz);
                }
            }
            // the peak of chunk (-8, 5)
            let (mut peak, mut top) = ((0, 0), 0);
            let c = w.chunk(-8, 5).expect("loaded");
            for x in 0..16 {
                for z in 0..16 {
                    let h = c.height_map[(z << 4 | x) as usize];
                    if h > top {
                        top = h;
                        peak = (-128 + x, 80 + z);
                    }
                }
            }
            assert!(top >= 230, "the peak is {top}");
            // the slope: the column near the peak whose surface is closest to 150
            let mut slope = (peak.0, 0, peak.1);
            let mut best = i32::MAX;
            for cx in -10..=-6 {
                for cz in 3..=7 {
                    let c = w.chunk(cx, cz).expect("loaded");
                    for x in (2..14).step_by(3) {
                        for z in (2..14).step_by(3) {
                            let h = c.height_map[(z << 4 | x) as usize];
                            let (bx, bz) = (cx * 16 + x, cz * 16 + z);
                            let d = (h - 150).abs() * 4 + ((bx - peak.0).abs() + (bz - peak.1).abs()) / 4;
                            if d < best && (bx - peak.0).abs() > 24 {
                                best = d;
                                slope = (bx, h, bz);
                            }
                        }
                    }
                }
            }
            platform(w, peak.0, top, peak.1);
            platform(w, slope.0, slope.1, slope.2);
            // the room in the Deep Caverns, under the peak: stone shell, air inside, the same platform on the floor
            let (rx, rz) = (peak.0 - 4, peak.1);
            for x in rx - 6..=rx + 14 {
                for z in rz - 8..=rz + 8 {
                    for y in -64..-48 {
                        let wall = x == rx - 6 || x == rx + 14 || z == rz - 8 || z == rz + 8 || y == -64 || y == -49;
                        w.set_block_with_metadata(x, y, z, if wall { 1 } else { 0 }, 0, 3);
                    }
                }
            }
            platform(w, rx, -60, rz);
            // a torch on the wall so that the room is lit
            for z in (rz - 7..=rz + 7).step_by(3) {
                w.set_block_with_metadata(rx - 5, -57, z, 50, 5, 3);
            }
            println!("[scene] peak platform: x {} y {} z {} (grass row {top}); slope platform: x {} y {} z {}; deep room: x {rx} y -60 z {rz}", peak.0, top, peak.1, slope.0, slope.1, slope.2);
            host.save(true);
        })
        .unwrap()
        .join()
        .unwrap();
}
