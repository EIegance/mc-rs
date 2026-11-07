//! DEEP-FOG-EDGE / DEEP-HOLE-VIEW: builds the world the screenshots of the Deep's fog and of a hole down into it are taken in. It does nothing unless
//! `WG_DV_SCENE_DIR` is set, so the normal test runs pass it by. A tall world (seed 7, preset `vanilla`) with
//! * a 9 x 9 shaft through the surface and the bedrock layer into the top of the Deep, in a column of a flat dry surface (looked into from 60 blocks
//!   up, where the server sends the Deep nothing), and
//! * a tunnel 12 high, 9 wide and 200 long in the Deep (floor y -104, ceiling y -91) along +x from x -8, with glowstone in the floor and the walls, to
//!   look down at eye heights round y -100, where the void fog begins.
//!
//! The world goes to `$WG_DV_SCENE_DIR/world`; the coordinates are printed (`[scene] ...`).
//! `WG_DV_SCENE_DIR=<dir> cargo test -p mc-server --release --test deep_view_scene -- --nocapture`

use mc_server::host::{Host, HostConfig};
use mc_worldgen_config::WorldBounds;

#[test]
fn build_the_scene() {
    let Ok(dir) = std::env::var("WG_DV_SCENE_DIR") else { return };
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            let dir = std::path::PathBuf::from(dir);
            let cfg = HostConfig {
                seed: 7,
                generate_structures: false,
                worldgen: Some("vanilla".into()),
                worldgen_bounds: Some(WorldBounds::TALL),
                content_packs: false,
                ..HostConfig::integrated(dir.join("world"), "dvscene", 1, 0, dir.clone())
            };
            let mut host = Host::open(cfg, |_, _| {}).expect("opens");
            let w = &mut host.server.world;
            for cx in -2..=14 {
                for cz in -2..=6 {
                    w.load_chunk(cx, cz);
                }
            }
            // the player spawns over the tunnel's start (the bench path teleports him down: the server takes it only where its chunks are loaded)
            w.spawn_point = (-6, 70, 8);
            // the tunnel: z 4..12 of chunk row 0
            let (z0, y_floor, y_roof) = (8, -104, -91);
            for x in -8..=192 {
                for z in z0 - 5..=z0 + 5 {
                    for y in y_floor..=y_roof {
                        let wall = z == z0 - 5 || z == z0 + 5 || y == y_floor || y == y_roof;
                        w.set_block_with_metadata(x, y, z, if wall { 1 } else { 0 }, 0, 3);
                    }
                }
                if x % 6 == 0 {
                    // glowstone in the floor and in both walls
                    w.set_block_with_metadata(x, y_floor, z0, 89, 0, 3);
                    w.set_block_with_metadata(x, -100, z0 - 5, 89, 0, 3);
                    w.set_block_with_metadata(x, -100, z0 + 5, 89, 0, 3);
                }
            }
            // the light by hand (the server's engine only runs for a player in the world): brightest at the glowstones, 10 .. 15 along the tunnel
            for x in -7i32..=191 {
                for z in z0 - 4..=z0 + 4 {
                    for y in y_floor + 1..y_roof {
                        let near = (x.rem_euclid(6)).min(6 - x.rem_euclid(6));
                        w.set_light(mc_core::world::LightType::Block, x, y, z, 14 - near * 2);
                    }
                }
            }
            // the shaft: the flat dry column nearest the middle of chunks 5..8 x 1..4
            let mut best: Option<(i32, i32, i32, i32)> = None;
            for cx in 5..=8 {
                for cz in 1..=4 {
                    let c = w.chunk(cx, cz).expect("loaded");
                    let (mut lo, mut hi) = (i32::MAX, i32::MIN);
                    for x in 3..13 {
                        for z in 3..13 {
                            let h = c.height_map[(z << 4 | x) as usize];
                            lo = lo.min(h);
                            hi = hi.max(h);
                        }
                    }
                    let wet = (3..13).any(|x| (3..13).any(|z| c.get_block(x, c.height_map[(z << 4 | x) as usize] - 1, z) == 9 || c.get_block(x, c.height_map[(z << 4 | x) as usize] - 1, z) == 8));
                    let flat = hi - lo;
                    if lo >= 64 && !wet && best.is_none_or(|(f, ..)| flat < f) {
                        best = Some((flat, cx, cz, hi));
                    }
                }
            }
            let (_, cx, cz, top) = best.expect("a dry flat column");
            let (hx, hz) = (cx * 16 + 8, cz * 16 + 8);
            for x in hx - 4..=hx + 4 {
                for z in hz - 4..=hz + 4 {
                    for y in -12..=top + 1 {
                        w.set_block_with_metadata(x, y, z, 0, 0, 3);
                    }
                }
            }
            let line = format!("shaft: x {hx} z {hz} surface {top}, down to y -12; tunnel: x -8..192, z {z0}, floor {y_floor}, roof {y_roof}");
            println!("[scene] {line}");
            std::fs::write(dir.join("scene.txt"), format!("{hx},{hz},{top}
{line}
")).expect("writes the coordinates");
            // the server's ticks run the light of the edits (glowstone, the shaft's sky) before the world is written
            for _ in 0..200 {
                host.tick(|_| {});
            }
            host.save(true);
        })
        .unwrap()
        .join()
        .unwrap();
}
