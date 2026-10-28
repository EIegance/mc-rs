//! WG-D5b: builds the world the screenshot of the deep band's light is taken in (run by hand, `#[ignore]`d): a tall vanilla-terrain world with a
//! room in the deep band (y -62..-44, crossing the section edge at -48) lit by torches on its west wall, and a pillar of torches on its floor. The
//! world is written to `$WG_D5B_SCENE_DIR/world`; the room's centre is printed (`[scene] ...`).
//!
//! `WG_D5B_SCENE_DIR=<dir> cargo test -p mc-server --release --test wg_d5b_scene -- --ignored --nocapture`

use mc_server::host::{Host, HostConfig};
use mc_worldgen_config::WorldBounds;

#[test]
#[ignore]
fn build_the_scene() {
    let Ok(dir) = std::env::var("WG_D5B_SCENE_DIR") else { return };
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            let dir = std::path::PathBuf::from(dir);
            let cfg = HostConfig {
                seed: 43,
                generate_structures: false,
                worldgen: Some("vanilla".into()),
                worldgen_bounds: Some(WorldBounds::TALL),
                content_packs: false,
                ..HostConfig::integrated(dir.join("world"), "wgd5b", 1, 0, dir.clone())
            };
            let mut host = Host::open(cfg, |_, _| {}).expect("opens");
            let w = &mut host.server.world;
            for cx in -2..=2 {
                for cz in -2..=2 {
                    w.load_chunk(cx, cz);
                }
            }
            // the room: stone walls, air inside (x -6..6, z -6..6, y -62..-44), a floor of stone
            for x in -7i32..=7 {
                for z in -7i32..=7 {
                    for y in -63..=-43 {
                        let inside = x.abs() <= 6 && z.abs() <= 6 && (-62..=-44).contains(&y);
                        w.set_block_with_metadata(x, y, z, if inside { 0 } else { 1 }, 0, 3);
                    }
                }
            }
            // torches on the west wall (standing on it: metadata 1 is the east face of the wall block at x -7), and a torch on a pillar
            for z in [-4, 0, 4] {
                w.set_block_with_metadata(-6, -58, z, 50, 1, 3);
            }
            for y in -62..=-60 {
                w.set_block_with_metadata(3, y, 0, 1, 0, 3);
            }
            w.set_block_with_metadata(3, -59, 0, 50, 5, 3);
            println!("[scene] room centre x 0 y -62 z 0; torches at x -6 y -58 z -4/0/4 and x 3 y -59 z 0");
            host.save(true);
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Reads the saved scene back (what the server shows a client after a restart).
#[test]
#[ignore]
fn inspect_the_scene() {
    let Ok(dir) = std::env::var("WG_D5B_SCENE_DIR") else { return };
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            use mc_core::world::LightType;
            let dir = std::path::PathBuf::from(dir);
            let cfg = HostConfig {
                seed: 43,
                generate_structures: false,
                worldgen: Some("vanilla".into()),
                worldgen_bounds: Some(WorldBounds::TALL),
                content_packs: false,
                ..HostConfig::integrated(dir.join("world"), "wgd5b", 1, 0, dir.clone())
            };
            let mut host = Host::open(cfg, |_, _| {}).expect("opens");
            let w = &mut host.server.world;
            w.load_chunk(0, 0);
            w.make_band_readable(0, 0, mc_core::chunk_bands::Band::Deep);
            for (x, y, z) in [(0, -55, 0), (-6, -58, 0), (3, -59, 0), (-5, -58, 0), (0, -50, 0), (0, -46, 0)] {
                println!("[inspect] {x} {y} {z}: block {} blight {} sky {}", w.get_block(x, y, z), w.get_light(LightType::Block, x, y, z), w.get_light(LightType::Sky, x, y, z));
            }
        })
        .unwrap()
        .join()
        .unwrap();
}
